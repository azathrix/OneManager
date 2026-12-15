mod store;

use std::{
    collections::HashSet,
    path::Path,
    time::{Duration, Instant},
};

use chrono::{Local, TimeZone};
use rusqlite::{Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const ATTEMPT_DURATION: Duration = Duration::from_millis(2_200);
const MAX_RETRIES: u8 = 5;

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    pub name: String,
    pub time: String,
    pub enabled: bool,
    pub retries: u8,
    pub items: Vec<Item>,
}

impl Group {
    fn validate(&self) -> Result<()> {
        if !valid_id(&self.id) {
            return Err("任务组 ID 只能使用小写字母、数字和连字符。".into());
        }
        if !(1..=24).contains(&self.name.chars().count()) {
            return Err("任务组名称须为 1 至 24 个字符。".into());
        }
        if !valid_time(&self.time) {
            return Err("执行时间须使用 24 小时制的 HH:mm 格式。".into());
        }
        if self.retries > MAX_RETRIES {
            return Err("额外重试次数须在 0 至 5 之间。".into());
        }
        if self.items.is_empty() {
            return Err("任务组至少需要一款游戏。".into());
        }
        let mut game_ids = HashSet::new();
        for item in &self.items {
            if !valid_id(&item.game_id) {
                return Err("游戏 ID 只能使用小写字母、数字和连字符。".into());
            }
            if !game_ids.insert(&item.game_id) {
                return Err("同一任务组不能重复添加同一款游戏。".into());
            }
        }
        Ok(())
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn valid_time(time: &str) -> bool {
    match time.as_bytes() {
        [hour_tens @ b'0'..=b'2', hour_ones @ b'0'..=b'9', b':', b'0'..=b'5', b'0'..=b'9'] => {
            *hour_tens < b'2' || *hour_ones <= b'3'
        }
        _ => false,
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub game_id: String,
    pub outcome: Outcome,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Success,
    FailOnce,
    Fail,
}

#[derive(Debug, Serialize)]
pub struct Snapshot {
    pub groups: Vec<Group>,
    pub runs: Vec<Run>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    id: String,
    group: Group,
    trigger: Trigger,
    #[serde(default)]
    mode: RunMode,
    status: RunStatus,
    created_at: i64,
    finished_at: Option<i64>,
    attempts: Vec<Attempt>,
}

impl Run {
    fn new(group: Group, trigger: Trigger, now: i64) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            group,
            trigger,
            mode: RunMode::Rehearsal,
            status: RunStatus::Queued,
            created_at: now,
            finished_at: None,
            attempts: Vec::new(),
        }
    }

    fn advance(&mut self, now: i64) -> Result<()> {
        let now = self.event_time(now);
        let (item_index, number) = if let Some(attempt) = self.attempts.last_mut() {
            let item_index = self
                .group
                .items
                .iter()
                .position(|item| item.game_id == attempt.game_id)
                .ok_or_else(|| "演练记录中的游戏缺少对应的任务组配置。".to_owned())?;
            let failed = match self.group.items[item_index].outcome {
                Outcome::Success => false,
                Outcome::FailOnce => attempt.number == 1,
                Outcome::Fail => true,
            };
            attempt.status = if failed {
                AttemptStatus::Failed
            } else {
                AttemptStatus::Success
            };
            attempt.finished_at = Some(now);

            if failed && attempt.number <= self.group.retries {
                (item_index, attempt.number + 1)
            } else {
                (item_index + 1, 1)
            }
        } else {
            (0, 1)
        };

        if let Some(item) = self.group.items.get(item_index) {
            self.status = RunStatus::Running;
            self.attempts.push(Attempt {
                game_id: item.game_id.clone(),
                number,
                status: AttemptStatus::Running,
                started_at: now,
                finished_at: None,
            });
        } else {
            let exhausted = self.attempts.iter().any(|attempt| {
                attempt.status == AttemptStatus::Failed && attempt.number > self.group.retries
            });
            self.status = if exhausted {
                RunStatus::Failed
            } else {
                RunStatus::Success
            };
            self.finished_at = Some(now);
        }
        Ok(())
    }

    fn stop(&mut self, reason: StopReason, now: i64) {
        let now = self.event_time(now);
        let (run_status, attempt_status) = match reason {
            StopReason::Cancelled => (RunStatus::Cancelled, AttemptStatus::Cancelled),
            StopReason::Interrupted => (RunStatus::Interrupted, AttemptStatus::Interrupted),
        };
        if let Some(attempt) = self.attempts.last_mut() {
            if attempt.status == AttemptStatus::Running {
                attempt.status = attempt_status;
                attempt.finished_at = Some(now);
            }
        }
        self.status = run_status;
        self.finished_at = Some(now);
    }

    fn event_time(&self, now: i64) -> i64 {
        // 系统时间回拨时，同一条记录内的时间戳仍按实际执行顺序排列。
        let last_event = self.attempts.last().map_or(self.created_at, |attempt| {
            attempt.finished_at.unwrap_or(attempt.started_at)
        });
        now.max(last_event)
    }
}

enum StopReason {
    Cancelled,
    Interrupted,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Trigger {
    Manual,
    Scheduled,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum RunMode {
    #[default]
    Rehearsal,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum RunStatus {
    Queued,
    Running,
    Success,
    Failed,
    Cancelled,
    Interrupted,
}

impl RunStatus {
    fn is_active(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Success => "success",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Attempt {
    game_id: String,
    number: u8,
    status: AttemptStatus,
    started_at: i64,
    finished_at: Option<i64>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum AttemptStatus {
    Running,
    Success,
    Failed,
    Cancelled,
    Interrupted,
}

pub struct Scheduler {
    db: Connection,
    clock_origin: Instant,
    attempt_started: Option<Duration>,
}

impl Scheduler {
    pub fn open(path: &Path, now: i64) -> Result<Self> {
        let mut db = store::open(path)?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        for mut run in store::active_runs(&tx)? {
            run.stop(StopReason::Interrupted, now);
            store::update_run(&tx, &run)?;
        }
        tx.commit().map_err(error_message)?;
        Ok(Self {
            db,
            clock_origin: Instant::now(),
            attempt_started: None,
        })
    }

    pub fn tick(&mut self, now: i64) -> Result<bool> {
        self.tick_at(now, self.clock_origin.elapsed())
    }

    fn tick_at(&mut self, now: i64, elapsed: Duration) -> Result<bool> {
        let local = Local
            .timestamp_millis_opt(now)
            .single()
            .ok_or_else(|| "当前时间超出可用范围。".to_owned())?;
        let time = local.format("%H:%M").to_string();
        let day = local.date_naive().to_string();
        let tx = self.db.transaction().map_err(error_message)?;
        let mut changed = false;
        for group in store::groups_due(&tx, &time, &day)? {
            // 已有活跃演练时仍记下当天触发，避免组结束后在同一分钟内重复入队。
            store::mark_scheduled(&tx, &group.id, &day)?;
            if !store::has_active_run(&tx, &group.id)? {
                store::insert_run(&tx, &Run::new(group, Trigger::Scheduled, now))?;
                changed = true;
            }
        }

        let mut attempt_started = self.attempt_started;
        let waiting = attempt_started
            .is_some_and(|started| elapsed.saturating_sub(started) < ATTEMPT_DURATION);
        if !waiting {
            let mut event_time = now;
            while let Some(mut run) = store::next_run(&tx)? {
                run.advance(event_time)?;
                store::update_run(&tx, &run)?;
                changed = true;
                attempt_started = run.status.is_active().then_some(elapsed);
                if attempt_started.is_some() {
                    break;
                }
                event_time = run.finished_at.unwrap_or(event_time);
            }
        }
        tx.commit().map_err(error_message)?;
        self.attempt_started = attempt_started;
        Ok(changed)
    }

    pub fn snapshot(&self) -> Result<Snapshot> {
        let tx = self.db.unchecked_transaction().map_err(error_message)?;
        let groups = store::groups(&tx)?;
        let runs = store::recent_runs(&tx)?;
        tx.commit().map_err(error_message)?;
        Ok(Snapshot { groups, runs })
    }

    pub fn save_group(&mut self, mut group: Group) -> Result<Group> {
        if group.id.is_empty() {
            group.id = Uuid::new_v4().to_string();
        }
        group.name = group.name.trim().to_owned();
        group.validate()?;
        store::save_group(&self.db, &group)?;
        Ok(group)
    }

    pub fn delete_group(&mut self, id: &str) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        if store::has_active_run(&tx, id)? {
            return Err("任务组正在排队或演练，取消后才能删除。".into());
        }
        if !store::delete_group(&tx, id)? {
            return Err("任务组不存在。".into());
        }
        tx.commit().map_err(error_message)
    }

    pub fn run_group(&mut self, id: &str, now: i64) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        let group = store::group(&tx, id)?.ok_or_else(|| "任务组不存在。".to_owned())?;
        if store::has_active_run(&tx, id)? {
            return Err("此任务组已排队或正在演练。".into());
        }
        store::insert_run(&tx, &Run::new(group, Trigger::Manual, now))?;
        tx.commit().map_err(error_message)
    }

    pub fn cancel_run(&mut self, id: &str, now: i64) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        let mut run = store::run(&tx, id)?.ok_or_else(|| "演练记录不存在。".to_owned())?;
        if !run.status.is_active() {
            return Err("此演练已经结束。".into());
        }
        let was_running = run.status == RunStatus::Running;
        run.stop(StopReason::Cancelled, now);
        store::update_run(&tx, &run)?;
        tx.commit().map_err(error_message)?;
        if was_running {
            self.attempt_started = None;
        }
        Ok(())
    }
}

fn error_message(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests;
