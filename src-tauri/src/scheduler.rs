#[path = "plugins/events.rs"]
mod events;
#[path = "game_settings.rs"]
pub(crate) mod game_settings;
mod live;
mod profiles;
mod store;

use std::{
    cell::Cell,
    collections::{BTreeMap, HashSet},
    path::Path,
    sync::Arc,
};

use chrono::{Datelike, Local, TimeZone, Weekday};
use rusqlite::{Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

pub use events::{Progress, StepStatus, TaskResult};
pub use live::{LiveEventSink, RunContext};
use live::{ContextTaskExecutor, LiveLaunch, LiveWorker, TaskExecutor};
pub use profiles::Profile;
pub use store::{ArchivedPluginData, InstallImpact};

const MAX_RETRIES: u8 = 5;
const WEEKDAYS: [Weekday; 7] = [
    Weekday::Mon,
    Weekday::Tue,
    Weekday::Wed,
    Weekday::Thu,
    Weekday::Fri,
    Weekday::Sat,
    Weekday::Sun,
];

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
        if self.enabled
            && self
                .items
                .iter()
                .all(|item| item.rules.as_ref().is_some_and(Vec::is_empty))
        {
            return Err("启用定时前，请至少安排一张任务表。".into());
        }
        let mut game_ids = HashSet::new();
        for item in &self.items {
            if !valid_id(&item.game_id) {
                return Err("游戏 ID 只能使用小写字母、数字和连字符。".into());
            }
            if !game_ids.insert(&item.game_id) {
                return Err("同一任务组不能重复添加同一款游戏。".into());
            }
            if item.config["resident"] == true {
                return Err("请从插件页独立开启常驻辅助。".into());
            }
            if !item.config.is_object() {
                return Err("游戏任务配置须为 JSON 对象。".into());
            }
        }
        Ok(())
    }

    fn invalid_live_item(&self, validate: fn(&Item) -> Result<()>) -> Option<(usize, String)> {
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
    // 只在解析本轮计划时由游戏设置赋值，不能从用户编排的调度行指定。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub launch_on_demand: bool,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<ProfileRule>>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileRule {
    pub profile_id: String,
    pub days: u8,
}

fn empty_config() -> Value {
    Value::Object(Default::default())
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct StepProgress {
    id: String,
    status: StepStatus,
    message: String,
}

#[derive(Debug, Serialize)]
pub struct Snapshot {
    pub paused: bool,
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
    mode: RunMode,
    status: RunStatus,
    created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local_day: Option<String>,
    finished_at: Option<i64>,
    attempts: Vec<Attempt>,
}

impl Run {
    fn new(group: Group, trigger: Trigger, now: i64, day: String) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            mode: RunMode::Live,
            group,
            trigger,
            status: RunStatus::Queued,
            created_at: now,
            local_day: Some(day),
            finished_at: None,
            attempts: Vec::new(),
        }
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
            .ok_or_else(|| "运行记录缺少对应的任务表快照。".to_owned())?;
        self.status = RunStatus::Running;
        self.attempts.push(Attempt {
            game_id: item.game_id.clone(),
            item_index: Some(item_index),
            profile_id: item.profile_id.clone(),
            number,
            status: AttemptStatus::Running,
            started_at: now,
            finished_at: None,
            message: String::new(),
            retryable: None,
            steps: Vec::new(),
        });
        Ok(self.attempts.last_mut().unwrap())
    }

    fn current_item_index(&self) -> Result<usize> {
        let attempt = self
            .attempts
            .last()
            .ok_or_else(|| "运行记录缺少正在执行的任务表。".to_owned())?;
        let index = match attempt.item_index {
            Some(index) => self
                .group
                .items
                .get(index)
                .filter(|item| {
                    item.game_id == attempt.game_id && item.profile_id == attempt.profile_id
                })
                .map(|_| index),
            None => self
                .group
                .items
                .iter()
                .position(|item| item.game_id == attempt.game_id),
        };
        index.ok_or_else(|| "运行记录缺少对应的任务表快照。".to_owned())
    }

    fn advance_after_result(&mut self, result: &TaskResult, now: i64) -> Result<()> {
        let now = self.event_time(now);
        let item_index = self.current_item_index()?;
        let game_id = &self.group.items[item_index].game_id;
        let retries_used = self
            .attempts
            .iter()
            .rev()
            .take_while(|attempt| &attempt.game_id == game_id)
            .filter(|attempt| attempt.number > 1)
            .count();
        let attempt = self.attempts.last_mut().unwrap();
        attempt.complete(result, now);
        let number = attempt.number;
        let failed = attempt.status == AttemptStatus::Failed;
        let retryable = attempt.retryable == Some(true);
        if retryable && retries_used < usize::from(self.group.retries) {
            self.start_attempt(item_index, number + 1, now)?;
            return Ok(());
        }

        let mut next = item_index + 1;
        if failed && !retryable {
            // 需要人工处理的失败可能已经产生副作用，跳过该游戏的剩余任务表。
            while self
                .group
                .items
                .get(next)
                .is_some_and(|item| &item.game_id == game_id)
            {
                next += 1;
            }
        }
        if next < self.group.items.len() {
            self.start_attempt(next, 1, now)?;
        } else {
            let failed = self.attempts.iter().enumerate().any(|(index, attempt)| {
                attempt.status == AttemptStatus::Failed
                    && self
                        .attempts
                        .get(index + 1)
                        .is_none_or(|next| !attempt.same_item(next))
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
        let (run_status, attempt_status, step_status, message) = match reason {
            StopReason::Cancelled => (
                RunStatus::Cancelled,
                AttemptStatus::Cancelled,
                StepStatus::Cancelled,
                "真实任务已取消。",
            ),
            StopReason::Interrupted => (
                RunStatus::Interrupted,
                AttemptStatus::Interrupted,
                StepStatus::Interrupted,
                "真实任务因应用退出而中断。",
            ),
        };
        if let Some(attempt) = self.attempts.last_mut() {
            if attempt.status == AttemptStatus::Running {
                attempt.status = attempt_status;
                attempt.finished_at = Some(now);
                attempt.message = message.into();
                attempt.close_running_steps(step_status, message);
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
    // 旧任务组和缺省模式的请求只用于识别和拒绝。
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    item_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile_id: Option<String>,
    number: u8,
    status: AttemptStatus,
    started_at: i64,
    finished_at: Option<i64>,
    #[serde(default)]
    message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retryable: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    steps: Vec<StepProgress>,
}

impl Attempt {
    fn same_item(&self, other: &Self) -> bool {
        self.game_id == other.game_id && self.item_index == other.item_index
    }

    fn complete(&mut self, result: &TaskResult, now: i64) {
        let outcome_unknown = self
            .steps
            .iter()
            .any(|step| step.status == StepStatus::Unknown);
        let failed = !result.success || outcome_unknown;
        self.status = if failed {
            AttemptStatus::Failed
        } else {
            AttemptStatus::Success
        };
        self.finished_at = Some(now);
        self.message.clone_from(&result.message);
        self.retryable = failed.then_some(result.retryable && !outcome_unknown);
        self.close_running_steps(StepStatus::Interrupted, "插件已退出，本步骤缺少结果。");
    }

    fn close_running_steps(&mut self, status: StepStatus, message: &str) {
        for step in self
            .steps
            .iter_mut()
            .filter(|step| step.status == StepStatus::Running)
        {
            step.status = status;
            if !step.message.is_empty() {
                step.message.push('\n');
            }
            step.message.push_str(message);
        }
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
    live_worker: Option<LiveWorker>,
    validate_task: fn(&Item) -> Result<()>,
    execute_task: Arc<ContextTaskExecutor>,
    live_event_sink: Option<LiveEventSink>,
    paused: bool,
    shutting_down: Cell<bool>,
}

impl Scheduler {
    pub fn open(path: &Path, now: i64) -> Result<Self> {
        let mut scheduler = Self::open_with_context_plugins(
            path,
            now,
            crate::plugins::validate,
            Arc::new(crate::plugins::execute_with_context),
        )?;
        scheduler.initialize_games()?;
        Ok(scheduler)
    }

    pub fn set_live_event_sink(&mut self, sink: LiveEventSink) {
        self.live_event_sink = Some(sink);
    }

    pub fn pause_run(&self, id: &str, paused: bool) -> Result<()> {
        if !self
            .live_worker
            .as_ref()
            .is_some_and(|worker| worker.run_id == id && worker.result.is_none())
        {
            return Err("当前没有正在执行的对应任务。".into());
        }
        crate::plugins::pause_run(id, paused)
    }

    #[allow(dead_code)]
    fn open_with_plugins(
        path: &Path,
        now: i64,
        validate_task: fn(&Item) -> Result<()>,
        execute_task: Arc<TaskExecutor>,
    ) -> Result<Self> {
        let wrapped: Arc<ContextTaskExecutor> =
            Arc::new(move |item, _ctx, cancel, progress| execute_task(item, cancel, progress));
        Self::open_with_context_plugins(path, now, validate_task, wrapped)
    }

    fn open_with_context_plugins(
        path: &Path,
        now: i64,
        validate_task: fn(&Item) -> Result<()>,
        execute_task: Arc<ContextTaskExecutor>,
    ) -> Result<Self> {
        let mut db = store::open(path)?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS schedule_pause (id INTEGER PRIMARY KEY CHECK(id=1));",
        )
        .map_err(error_message)?;
        let paused = tx
            .query_row("SELECT EXISTS(SELECT 1 FROM schedule_pause)", [], |r| {
                r.get(0)
            })
            .map_err(error_message)?;
        store::archive_rehearsal_runs(&tx, now)?;
        for mut run in store::active_runs(&tx)? {
            run.stop(StopReason::Interrupted, now);
            store::update_run(&tx, &run)?;
        }
        tx.commit().map_err(error_message)?;
        Ok(Self {
            db,
            live_worker: None,
            validate_task,
            execute_task,
            live_event_sink: None,
            paused,
            shutting_down: Cell::new(false),
        })
    }

    pub fn tick(&mut self, now: i64) -> Result<bool> {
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
        for group in if self.paused {
            Vec::new()
        } else {
            store::groups_due(&tx, &time, &day)?
        } {
            // 已有活跃运行时仍记下当天触发，避免组结束后在同一分钟内重复入队。
            store::mark_scheduled(&tx, &group.id, &day)?;
            if !store::has_active_run(&tx, &group.id)? {
                let selection = profiles::select_for_day(&tx, group, local.weekday())?;
                if !selection.items.is_empty() {
                    store::insert_run(
                        &tx,
                        &Run::new(selection, Trigger::Scheduled, now, day.clone()),
                    )?;
                    changed = true;
                }
            }
        }

        let mut event_time = now;
        let mut launch = None;
        let mut waiting = false;
        if let Some(worker) = &self.live_worker {
            waiting = worker.result.is_none();
            let mut worker_run = store::run(&tx, &worker.run_id)?;
            if let Some(run) = worker_run.as_mut().filter(|run| worker.matches(run)) {
                let progress_changed = worker.record_progress(run.attempts.last_mut().unwrap());
                if let Some(result) = &worker.result {
                    run.advance_after_result(result, now)?;
                    if run.status == RunStatus::Running {
                        launch = Some(LiveLaunch::for_run_with_db(
                            &tx,
                            run,
                            self.live_event_sink.clone(),
                        )?);
                    }
                    event_time = run.finished_at.unwrap_or(event_time);
                    store::update_run(&tx, run)?;
                    changed = true;
                } else if progress_changed {
                    store::update_run(&tx, run)?;
                    changed = true;
                }
            } else if let Some(mut run) = worker_run {
                if worker.record_cancelled_risk(&mut run) {
                    store::update_run(&tx, &run)?;
                    changed = true;
                }
            }
        }
        // Process the last progress/failure before yielding. Never launch a second worker
        // until the cancelled plugin has released its input and returned a result.
        let mut yield_resident = false;
        if let Some(mut resident) =
            store::next_run(&tx)?.filter(|run| run.group.id.starts_with("resident:"))
        {
            if store::active_runs(&tx)?
                .iter()
                .any(|r| !r.group.id.starts_with("resident:"))
            {
                yield_resident = self
                    .live_worker
                    .as_ref()
                    .is_some_and(|worker| worker.run_id == resident.id);
                resident.stop(StopReason::Cancelled, now);
                store::update_run(&tx, &resident)?;
                changed = true;
            }
        }
        if !waiting && launch.is_none() {
            while let Some(mut run) = store::next_run(&tx)? {
                run.start_live(self.validate_task, event_time)?;
                store::update_run(&tx, &run)?;
                changed = true;
                if run.status == RunStatus::Running {
                    launch = Some(LiveLaunch::for_run_with_db(
                        &tx,
                        &run,
                        self.live_event_sink.clone(),
                    )?);
                    break;
                }
                event_time = run.finished_at.unwrap_or(event_time);
            }
        }
        tx.commit().map_err(error_message)?;
        if yield_resident {
            if let Some(worker) = &self.live_worker {
                worker.cancel();
            }
        }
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

    pub(crate) fn require_idle(&self) -> Result<()> {
        if self.shutting_down.get()
            || self.live_worker.is_some()
            || store::next_run(&self.db)?.is_some()
        {
            return Err("调度正在运行或排队，请等全部任务结束后再更新。".into());
        }
        Ok(())
    }

    // The dashboard shows only 30 finished runs. Confirm a stable set across the whole history.
    pub fn report_ids(&self, filter: &str) -> Result<Vec<String>> {
        let condition = match filter {
            "all" => "1",
            "cancelled" => "status='cancelled'",
            "errors" => {
                "(status IN ('failed','interrupted') OR EXISTS (
                SELECT 1 FROM json_each(runs.data,'$.attempts') a, json_each(a.value,'$.steps') s
                WHERE json_extract(s.value,'$.status')='unknown'))"
            }
            _ => return Err("未知的报告筛选条件。".into()),
        };
        let sql=format!("SELECT id FROM runs WHERE status NOT IN ('queued','running')
            AND json_extract(data,'$.mode')='live' AND json_extract(data,'$.group.mode')='live' AND {condition}");
        let mut stmt = self.db.prepare(&sql).map_err(error_message)?;
        let rows = stmt.query_map([], |r| r.get(0)).map_err(error_message)?;
        rows.collect::<rusqlite::Result<Vec<String>>>()
            .map_err(error_message)
    }

    pub fn clear_reports(&mut self, ids: &[String]) -> Result<()> {
        let tx = self.db.transaction().map_err(error_message)?;
        {
            let mut stmt=tx.prepare("DELETE FROM runs WHERE id=?1 AND status NOT IN ('queued','running')
                AND json_extract(data,'$.mode')='live' AND json_extract(data,'$.group.mode')='live'").map_err(error_message)?;
            for id in ids {
                if stmt.execute([id]).map_err(error_message)? != 1 {
                    return Err("报告已变化或任务尚未结束，请刷新后再试。".into());
                }
            }
        }
        tx.commit().map_err(error_message)
    }

    pub fn snapshot(&self) -> Result<Snapshot> {
        let tx = self.db.unchecked_transaction().map_err(error_message)?;
        let groups = store::groups(&tx)?;
        let runs = store::recent_runs(&tx)?;
        let profiles = store::profiles(&tx)?;
        tx.commit().map_err(error_message)?;
        Ok(Snapshot {
            paused: self.paused,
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
        if group.mode != RunMode::Live {
            return Err("任务组须明确使用真实运行模式。".into());
        }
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
        if saved.is_none() && store::group_exists(&tx, &group.id)? {
            return Err("此任务组已归档，不能用于真实运行。".into());
        }
        profiles::validate_group(&tx, &group, saved.as_ref())?;
        if let Some(message) = group
            .items
            .iter()
            .filter(|item| item.rules.is_none())
            .find_map(|item| (self.validate_task)(item).err())
        {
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
        if group.enabled {
            let stale_week = "真实任务的定时安排和每日任务表需要重新确认。";
            if confirmed_week.len() != WEEKDAYS.len() {
                return Err(stale_week.into());
            }
            for (weekday, confirmed) in WEEKDAYS.into_iter().zip(confirmed_week) {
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
        self.ensure_dispatch()?;
        if self.shutting_down.get() {
            return Err("调度器正在退出。".into());
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        let group = store::group(&tx, id)?.ok_or_else(|| "任务组不存在。".to_owned())?;
        // 分组和当天的实际配置分别校验，覆盖项内容修改后分组本身可能完全相同。
        if confirmed != Some(&group) {
            return Err("真实任务未确认或分组设置已变化，请刷新后重新确认。".into());
        }
        if store::has_active_run(&tx, id)? {
            return Err("此任务组已排队或正在运行。".into());
        }
        let local = Local
            .timestamp_millis_opt(now)
            .single()
            .ok_or_else(|| "当前时间超出可用范围。".to_owned())?;
        let selection = profiles::select_for_day(&tx, group, local.weekday())?;
        if selection.items.is_empty() {
            return Err("此任务组当天没有安排任务表。".into());
        }
        if confirmed_selection != Some(&selection) {
            return Err("当天的实际任务表已变化或尚未确认，请刷新后重新确认。".into());
        }
        if let Some((_, message)) = selection.invalid_live_item(self.validate_task) {
            return Err(message);
        }
        store::insert_run(
            &tx,
            &Run::new(
                selection,
                Trigger::Manual,
                now,
                local.date_naive().to_string(),
            ),
        )?;
        tx.commit().map_err(error_message)
    }

    fn ensure_dispatch(&self) -> Result<()> {
        if self.paused {
            return Err("调度已暂停，请先在顶栏恢复调度。".into());
        }
        Ok(())
    }

    pub fn set_paused(&mut self, paused: bool, now: i64) -> Result<()> {
        if paused {
            if let Some(worker) = &self.live_worker {
                worker.cancel();
            }
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        if paused {
            tx.execute("INSERT OR IGNORE INTO schedule_pause VALUES(1)", [])
                .map_err(error_message)?;
            for mut run in store::active_runs(&tx)? {
                if let Some(worker) = self
                    .live_worker
                    .as_mut()
                    .filter(|worker| worker.matches(&run))
                {
                    worker.drain_progress();
                    worker.record_progress(run.attempts.last_mut().unwrap());
                }
                run.stop(StopReason::Cancelled, now);
                store::update_run(&tx, &run)?;
            }
        } else {
            tx.execute("DELETE FROM schedule_pause", [])
                .map_err(error_message)?;
        }
        tx.commit().map_err(error_message)?;
        self.paused = paused;
        Ok(())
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
        if let Some(worker) = self
            .live_worker
            .as_mut()
            .filter(|worker| worker.matches(&run))
        {
            worker.drain_progress();
            worker.record_progress(run.attempts.last_mut().unwrap());
        }
        run.stop(StopReason::Cancelled, now);
        store::update_run(&tx, &run)?;
        tx.commit().map_err(error_message)?;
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
