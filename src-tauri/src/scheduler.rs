mod live;
mod profiles;
mod store;

use std::{
    cell::Cell,
    collections::{BTreeMap, HashSet},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use chrono::{Datelike, Local, TimeZone, Weekday};
use rusqlite::{Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use live::{LiveLaunch, LiveWorker, TaskExecutor};
pub use profiles::Profile;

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
    #[serde(default)]
    pub mode: RunMode,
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
            if !item.config.is_object() {
                return Err("游戏任务配置须为 JSON 对象。".into());
            }
        }
        Ok(())
    }

    fn invalid_live_item(&self, validate: fn(&Item) -> Result<()>) -> Option<(usize, String)> {
        if self.mode == RunMode::Rehearsal {
            return None;
        }
        self.items
            .iter()
            .enumerate()
            .find_map(|(index, item)| validate(item).err().map(|message| (index, message)))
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default = "empty_config")]
    pub config: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_name: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<String, String>,
}

fn empty_config() -> Value {
    Value::Object(Default::default())
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Success,
    FailOnce,
    Fail,
}

#[derive(Deserialize, Serialize)]
pub struct TaskResult {
    pub success: bool,
    pub retryable: bool,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct Snapshot {
    pub groups: Vec<Group>,
    pub runs: Vec<Run>,
    pub profiles: Vec<Profile>,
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
            mode: group.mode,
            group,
            trigger,
            status: RunStatus::Queued,
            created_at: now,
            finished_at: None,
            attempts: Vec::new(),
        }
    }

    fn advance_rehearsal(&mut self, now: i64) -> Result<()> {
        let now = self.event_time(now);
        let Some(attempt) = self.attempts.last() else {
            return self.start_attempt(0, 1, now).map(|_| ());
        };
        let failed = match self.group.items[self.current_item_index()?].outcome {
            Outcome::Success => false,
            Outcome::FailOnce => attempt.number == 1,
            Outcome::Fail => true,
        };
        self.advance_after_result(
            &TaskResult {
                success: !failed,
                retryable: failed,
                message: String::new(),
            },
            now,
        )
    }

    fn start_live(&mut self, validate: fn(&Item) -> Result<()>, now: i64) -> Result<()> {
        if self.status != RunStatus::Queued {
            return Err("真实任务缺少对应的后台执行记录。".into());
        }
        let now = self.event_time(now);
        if let Some((index, message)) = self.group.invalid_live_item(validate) {
            let attempt = self.start_attempt(index, 1, now)?;
            attempt.complete(
                &TaskResult {
                    success: false,
                    retryable: false,
                    message,
                },
                RunMode::Live,
                now,
            );
            self.status = RunStatus::Failed;
            self.finished_at = Some(now);
        } else {
            self.start_attempt(0, 1, now)?;
        }
        Ok(())
    }

    fn start_attempt(&mut self, item_index: usize, number: u8, now: i64) -> Result<&mut Attempt> {
        let item = self
            .group
            .items
            .get(item_index)
            .ok_or_else(|| "运行记录中的游戏缺少对应的任务组配置。".to_owned())?;
        self.status = RunStatus::Running;
        self.attempts.push(Attempt {
            game_id: item.game_id.clone(),
            number,
            status: AttemptStatus::Running,
            started_at: now,
            finished_at: None,
            message: String::new(),
            retryable: None,
        });
        Ok(self.attempts.last_mut().unwrap())
    }

    fn current_item_index(&self) -> Result<usize> {
        let attempt = self
            .attempts
            .last()
            .ok_or_else(|| "运行记录缺少正在执行的游戏。".to_owned())?;
        self.group
            .items
            .iter()
            .position(|item| item.game_id == attempt.game_id)
            .ok_or_else(|| "运行记录中的游戏缺少对应的任务组配置。".to_owned())
    }

    fn advance_after_result(&mut self, result: &TaskResult, now: i64) -> Result<()> {
        let now = self.event_time(now);
        let item_index = self.current_item_index()?;
        let attempt = self.attempts.last_mut().unwrap();
        attempt.complete(result, self.mode, now);
        if !result.success && result.retryable && attempt.number <= self.group.retries {
            let number = attempt.number + 1;
            self.start_attempt(item_index, number, now)?;
        } else if item_index + 1 < self.group.items.len() {
            self.start_attempt(item_index + 1, 1, now)?;
        } else {
            let failed = self.attempts.iter().enumerate().any(|(index, attempt)| {
                attempt.status == AttemptStatus::Failed
                    && self
                        .attempts
                        .get(index + 1)
                        .is_none_or(|next| next.game_id != attempt.game_id)
            });
            self.status = if failed {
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
                if self.mode == RunMode::Live {
                    attempt.message = match reason {
                        StopReason::Cancelled => "真实任务已取消。",
                        StopReason::Interrupted => "真实任务因应用退出而中断。",
                    }
                    .into();
                }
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
pub enum RunMode {
    #[default]
    Rehearsal,
    Live,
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
    #[serde(default)]
    message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retryable: Option<bool>,
}

impl Attempt {
    fn complete(&mut self, result: &TaskResult, mode: RunMode, now: i64) {
        self.status = if result.success {
            AttemptStatus::Success
        } else {
            AttemptStatus::Failed
        };
        self.finished_at = Some(now);
        self.message.clone_from(&result.message);
        self.retryable = (mode == RunMode::Live && !result.success).then_some(result.retryable);
    }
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
    rehearsal_started: Option<Duration>,
    live_worker: Option<LiveWorker>,
    validate_task: fn(&Item) -> Result<()>,
    execute_task: Arc<TaskExecutor>,
    shutting_down: Cell<bool>,
}

impl Scheduler {
    pub fn open(path: &Path, now: i64) -> Result<Self> {
        Self::open_with_plugins(
            path,
            now,
            crate::plugins::validate,
            Arc::new(crate::plugins::execute),
        )
    }

    fn open_with_plugins(
        path: &Path,
        now: i64,
        validate_task: fn(&Item) -> Result<()>,
        execute_task: Arc<TaskExecutor>,
    ) -> Result<Self> {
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
            rehearsal_started: None,
            live_worker: None,
            validate_task,
            execute_task,
            shutting_down: Cell::new(false),
        })
    }

    pub fn tick(&mut self, now: i64) -> Result<bool> {
        self.tick_at(now, self.clock_origin.elapsed())
    }

    fn tick_at(&mut self, now: i64, elapsed: Duration) -> Result<bool> {
        if self.shutting_down.get() {
            return Ok(false);
        }
        if let Some(worker) = &mut self.live_worker {
            worker.poll();
        }
        let local = Local
            .timestamp_millis_opt(now)
            .single()
            .ok_or_else(|| "当前时间超出可用范围。".to_owned())?;
        let time = local.format("%H:%M").to_string();
        let day = local.date_naive().to_string();
        let tx = self.db.transaction().map_err(error_message)?;
        let mut changed = false;
        for group in store::groups_due(&tx, &time, &day)? {
            // 已有活跃运行时仍记下当天触发，避免组结束后在同一分钟内重复入队。
            store::mark_scheduled(&tx, &group.id, &day)?;
            if !store::has_active_run(&tx, &group.id)? {
                let selection = profiles::select_for_day(&tx, group, local.weekday())?;
                store::insert_run(&tx, &Run::new(selection, Trigger::Scheduled, now))?;
                changed = true;
            }
        }

        let mut event_time = now;
        let mut launch = None;
        let mut rehearsal_started = self.rehearsal_started;
        let mut waiting = rehearsal_started
            .is_some_and(|started| elapsed.saturating_sub(started) < ATTEMPT_DURATION);
        if let Some(worker) = &self.live_worker {
            waiting = worker.result.is_none();
            if let Some(mut run) =
                store::run(&tx, &worker.run_id)?.filter(|run| worker.matches(run))
            {
                if let Some(result) = &worker.result {
                    run.advance_after_result(result, now)?;
                    if run.status == RunStatus::Running {
                        launch = Some(LiveLaunch::for_run(&run)?);
                    }
                    event_time = run.finished_at.unwrap_or(event_time);
                    store::update_run(&tx, &run)?;
                    changed = true;
                } else {
                    let attempt = run.attempts.last_mut().unwrap();
                    if attempt.message != worker.message {
                        attempt.message.clone_from(&worker.message);
                        store::update_run(&tx, &run)?;
                        changed = true;
                    }
                }
            }
        }
        if !waiting && launch.is_none() {
            while let Some(mut run) = store::next_run(&tx)? {
                match run.mode {
                    RunMode::Rehearsal => run.advance_rehearsal(event_time)?,
                    RunMode::Live => run.start_live(self.validate_task, event_time)?,
                }
                store::update_run(&tx, &run)?;
                changed = true;
                rehearsal_started = None;
                if run.status == RunStatus::Running {
                    match run.mode {
                        RunMode::Rehearsal => rehearsal_started = Some(elapsed),
                        RunMode::Live => launch = Some(LiveLaunch::for_run(&run)?),
                    }
                    break;
                }
                event_time = run.finished_at.unwrap_or(event_time);
            }
        }
        tx.commit().map_err(error_message)?;
        self.rehearsal_started = rehearsal_started;
        if self
            .live_worker
            .as_ref()
            .is_some_and(|worker| worker.result.is_some())
        {
            self.live_worker = None;
        }
        // 先持久化尝试，再执行插件。事务失败时保留后台结果供下次轮询重试写入。
        if let Some(launch) = launch {
            self.live_worker = Some(LiveWorker::spawn(launch, Arc::clone(&self.execute_task)));
        }
        Ok(changed)
    }

    pub fn snapshot(&self) -> Result<Snapshot> {
        let tx = self.db.unchecked_transaction().map_err(error_message)?;
        let groups = store::groups(&tx)?;
        let runs = store::recent_runs(&tx)?;
        let profiles = store::profiles(&tx)?;
        tx.commit().map_err(error_message)?;
        Ok(Snapshot {
            groups,
            runs,
            profiles,
        })
    }

    pub fn save_group(&mut self, group: Group) -> Result<Group> {
        self.save_group_with_confirmation(group, &[])
    }

    pub fn save_scheduled(&mut self, group: Group, confirmed_week: &[Group]) -> Result<Group> {
        self.save_group_with_confirmation(group, confirmed_week)
    }

    fn save_group_with_confirmation(
        &mut self,
        mut group: Group,
        confirmed_week: &[Group],
    ) -> Result<Group> {
        let confirm_new_group = group.id.is_empty();
        let submitted_name = group.name.clone();
        if confirm_new_group {
            group.id = Uuid::new_v4().to_string();
        }
        group.name = group.name.trim().to_owned();
        group.validate()?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        let saved = store::group(&tx, &group.id)?;
        if saved.as_ref().is_some_and(|saved| saved.mode != group.mode) {
            return Err("已有任务组的运行模式不可修改，请新建任务组。".into());
        }
        profiles::validate_group(&tx, &group, saved.as_ref())?;
        if let Some((_, message)) = group.invalid_live_item(self.validate_task) {
            // 插件下架或执行模式停用后，旧的定时仍应允许原样关闭。
            let disabling_only = saved.is_some_and(|mut original| {
                if !original.enabled || group.enabled {
                    return false;
                }
                original.enabled = false;
                original == group
            });
            if !disabling_only {
                return Err(message);
            }
        }
        if group.mode == RunMode::Live && group.enabled {
            let weekdays = [
                Weekday::Mon,
                Weekday::Tue,
                Weekday::Wed,
                Weekday::Thu,
                Weekday::Fri,
                Weekday::Sat,
                Weekday::Sun,
            ];
            let stale_week = "真实任务的定时安排和每日任务表需要重新确认。";
            if confirmed_week.len() != weekdays.len() {
                return Err(stale_week.into());
            }
            for (weekday, confirmed) in weekdays.into_iter().zip(confirmed_week) {
                let mut selection = profiles::select_for_day(&tx, group.clone(), weekday)?;
                if let Some((_, message)) = selection.invalid_live_item(self.validate_task) {
                    return Err(message);
                }
                if confirm_new_group {
                    selection.id.clear();
                }
                selection.name.clone_from(&submitted_name);
                if &selection != confirmed {
                    return Err(stale_week.into());
                }
            }
        }
        store::save_group(&tx, &group)?;
        tx.commit().map_err(error_message)?;
        Ok(group)
    }

    #[cfg(test)]
    fn group(&self, id: &str) -> Result<Group> {
        store::group(&self.db, id)?.ok_or_else(|| "任务组不存在。".to_owned())
    }

    pub fn delete_group(&mut self, id: &str) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        if store::has_active_run(&tx, id)? {
            return Err("任务组正在排队或运行，取消后才能删除。".into());
        }
        if !store::delete_group(&tx, id)? {
            return Err("任务组不存在。".into());
        }
        tx.commit().map_err(error_message)
    }

    #[cfg(test)]
    fn run_group(&mut self, id: &str, now: i64) -> Result<()> {
        let current = self.group(id)?;
        let weekday = Local.timestamp_millis_opt(now).single().unwrap().weekday();
        let selection = profiles::select_for_day(&self.db, current.clone(), weekday)?;
        self.enqueue_for_day(id, now, Some(&current), Some(&selection))
    }

    pub fn enqueue_for_day(
        &mut self,
        id: &str,
        now: i64,
        confirmed: Option<&Group>,
        confirmed_selection: Option<&Group>,
    ) -> Result<()> {
        if self.shutting_down.get() {
            return Err("调度器正在退出。".into());
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        let group = store::group(&tx, id)?.ok_or_else(|| "任务组不存在。".to_owned())?;
        // 分组和当天的实际配置分别校验，覆盖项内容修改后分组本身可能完全相同。
        if group.mode == RunMode::Live && confirmed != Some(&group) {
            return Err("真实任务未确认或分组设置已变化，请刷新后重新确认。".into());
        }
        if store::has_active_run(&tx, id)? {
            return Err("此任务组已排队或正在运行。".into());
        }
        let selection = if group.mode == RunMode::Live {
            let weekday = Local
                .timestamp_millis_opt(now)
                .single()
                .ok_or_else(|| "当前时间超出可用范围。".to_owned())?
                .weekday();
            let selection = profiles::select_for_day(&tx, group, weekday)?;
            if confirmed_selection != Some(&selection) {
                return Err("当天的实际任务表已变化或尚未确认，请刷新后重新确认。".into());
            }
            selection
        } else {
            group
        };
        if let Some((_, message)) = selection.invalid_live_item(self.validate_task) {
            return Err(message);
        }
        store::insert_run(&tx, &Run::new(selection, Trigger::Manual, now))?;
        tx.commit().map_err(error_message)
    }

    pub fn cancel_run(&mut self, id: &str, now: i64) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        let mut run = store::run(&tx, id)?.ok_or_else(|| "运行记录不存在。".to_owned())?;
        if !run.status.is_active() {
            return Err("此运行已经结束。".into());
        }
        let was_running = run.status == RunStatus::Running;
        run.stop(StopReason::Cancelled, now);
        store::update_run(&tx, &run)?;
        tx.commit().map_err(error_message)?;
        if was_running {
            self.rehearsal_started = None;
        }
        if let Some(worker) = self
            .live_worker
            .as_ref()
            .filter(|worker| worker.run_id == id)
        {
            worker.cancel();
        }
        Ok(())
    }

    pub fn shutdown(&self) {
        self.shutting_down.set(true);
        if let Some(worker) = &self.live_worker {
            worker.cancel();
        }
    }
}

impl Drop for Scheduler {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn error_message(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests;
