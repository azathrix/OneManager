use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread::{self, JoinHandle},
};

use om_engine::protocol::LiveEvent;
use rusqlite::Connection;
use serde_json::{Map, Value};

use super::{
    Attempt, AttemptStatus, Item, Progress, Result, Run, RunStatus, StepProgress, StepStatus,
    TaskResult,
};

pub type LiveEventSink = Arc<dyn Fn(String, LiveEvent) + Send + Sync>;

#[derive(Clone)]
pub struct RunContext {
    pub run_id: String,
    pub last_for_game: bool,
    pub workspace: Value,
    pub capture_backend: Option<String>,
    pub input_backend: Option<String>,
    pub on_live_event: Option<LiveEventSink>,
}

impl Default for RunContext {
    fn default() -> Self {
        Self {
            run_id: String::new(),
            last_for_game: true,
            workspace: Value::Object(Map::new()),
            capture_backend: None,
            input_backend: None,
            on_live_event: None,
        }
    }
}

#[allow(dead_code)]
pub(super) type TaskExecutor =
    dyn Fn(Item, Arc<AtomicBool>, Sender<Progress>) -> TaskResult + Send + Sync;

pub(super) type ContextTaskExecutor =
    dyn Fn(Item, RunContext, Arc<AtomicBool>, Sender<Progress>) -> TaskResult + Send + Sync;

pub(super) struct LiveLaunch {
    run_id: String,
    item_index: usize,
    number: u8,
    item: Item,
    context: RunContext,
}

impl LiveLaunch {
    #[cfg(test)]
    pub(super) fn for_run(run: &Run) -> Result<Self> {
        Self::build(run, Value::Object(Map::new()), None, None, None)
    }

    pub(super) fn for_run_with_db(
        db: &Connection,
        run: &Run,
        on_live_event: Option<LiveEventSink>,
    ) -> Result<Self> {
        let item_index = run.current_item_index()?;
        let game_id = &run.group.items[item_index].game_id;
        let workspace = super::profiles::workspace(db, game_id)?
            .unwrap_or_else(|| Value::Object(Map::new()));
        let (capture_backend, input_backend) = super::game_settings::backend_prefs(db, game_id)?;
        Self::build(run, workspace, capture_backend, input_backend, on_live_event)
    }

    fn build(
        run: &Run,
        workspace: Value,
        capture_backend: Option<String>,
        input_backend: Option<String>,
        on_live_event: Option<LiveEventSink>,
    ) -> Result<Self> {
        let item_index = run.current_item_index()?;
        let mut item = run.group.items[item_index].clone();
        let last = !run.group.items[item_index + 1..]
            .iter()
            .any(|next| next.game_id == item.game_id);
        // Opt-in runtime metadata is written on the worker copy only.
        if item.config.is_object()
            && run
                .group
                .items
                .iter()
                .any(|i| i.game_id == item.game_id && i.config.get("executionScope").is_some())
        {
            item.config["executionScope"] = serde_json::json!({"runId":run.id,"last":last});
        }
        if run.attempts.last().unwrap().number > 1 {
            item.launch_on_demand = false;
        }
        Ok(Self {
            run_id: run.id.clone(),
            item_index,
            number: run.attempts.last().unwrap().number,
            item,
            context: RunContext {
                run_id: run.id.clone(),
                last_for_game: last,
                workspace,
                capture_backend,
                input_backend,
                on_live_event,
            },
        })
    }
}

#[cfg(test)]
#[test]
fn retry_never_restarts_the_game_or_changes_the_confirmed_snapshot() {
    let group = serde_json::from_value(serde_json::json!({
        "id":"daily","name":"daily","mode":"live","time":"06:00","enabled":false,"retries":1,
        "items":[{"gameId":"test","launchOnDemand":true}]
    }))
    .unwrap();
    let mut run = Run::new(group, super::Trigger::Manual, 1, "2031-01-01".into());
    run.start_attempt(0, 1, 1).unwrap();
    assert!(LiveLaunch::for_run(&run).unwrap().item.launch_on_demand);
    run.start_attempt(0, 2, 2).unwrap();
    assert!(!LiveLaunch::for_run(&run).unwrap().item.launch_on_demand);
    assert!(run.group.items[0].launch_on_demand);
}

#[test]
fn runtime_scope_is_per_game_and_does_not_change_the_snapshot() {
    let group:super::Group=serde_json::from_value(serde_json::json!({
        "id":"daily","name":"daily","mode":"live","time":"06:00","enabled":false,"retries":0,
        "items":[{"gameId":"a","config":{"executionScope":null}},{"gameId":"b","config":{"executionScope":null}},{"gameId":"a","config":{}}]
    })).unwrap();
    for index in 0..3 {
        let mut run = Run::new(
            group.clone(),
            super::Trigger::Manual,
            1,
            "2031-01-01".into(),
        );
        run.start_attempt(index, 1, 1).unwrap();
        let item = LiveLaunch::for_run(&run).unwrap().item;
        assert_eq!(item.config["executionScope"]["last"], index != 0);
        assert_eq!(item.config["executionScope"]["runId"], run.id);
        assert!(run.group.items[index].config["executionScope"].is_null());
    }
}

pub(super) struct LiveWorker {
    pub(super) run_id: String,
    item_index: usize,
    number: u8,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<TaskResult>>,
    progress: Receiver<Progress>,
    message: String,
    steps: Vec<StepProgress>,
    pub(super) result: Option<TaskResult>,
}

impl LiveWorker {
    pub(super) fn spawn(launch: LiveLaunch, execute: Arc<ContextTaskExecutor>) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (send, progress) = mpsc::channel();
        let context = launch.context;
        let (thread, result) = match thread::Builder::new()
            .name("game-task".into())
            .spawn(move || execute(launch.item, context, worker_cancel, send))
        {
            Ok(thread) => (Some(thread), None),
            Err(error) => (
                None,
                Some(worker_failure(format!("无法启动任务线程：{error}"))),
            ),
        };
        Self {
            run_id: launch.run_id,
            item_index: launch.item_index,
            number: launch.number,
            cancel,
            thread,
            progress,
            message: String::new(),
            steps: Vec::new(),
            result,
        }
    }

    pub(super) fn poll(&mut self) {
        if let Some(thread) = self.thread.take_if(|thread| thread.is_finished()) {
            self.result = Some(
                thread
                    .join()
                    .unwrap_or_else(|_| worker_failure("任务插件异常退出。".into())),
            );
        }
        // 插件仍在运行时限制读取量。退出后先收齐进度，再写入最终结果。
        if self.result.is_some() {
            self.drain_progress();
        } else {
            self.read_progress(64);
        }
    }

    pub(super) fn drain_progress(&mut self) {
        self.read_progress(usize::MAX);
    }

    fn read_progress(&mut self, limit: usize) {
        for _ in 0..limit {
            let Ok(progress) = self.progress.try_recv() else {
                break;
            };
            match progress {
                Progress::Message(message) => {
                    if let Some(step) = self
                        .steps
                        .last_mut()
                        .filter(|step| step.status == StepStatus::Running)
                    {
                        step.message.clone_from(&message);
                    }
                    self.message = message;
                }
                Progress::Step {
                    id,
                    status: StepStatus::Running,
                    message,
                } => {
                    if !self.steps.iter().any(|step| step.id == id) {
                        self.message.clone_from(&message);
                        self.steps.push(StepProgress {
                            id,
                            status: StepStatus::Running,
                            message,
                        });
                    }
                }
                Progress::Step {
                    id,
                    status,
                    message,
                } => {
                    if let Some(step) = self
                        .steps
                        .iter_mut()
                        .find(|step| step.id == id && step.status == StepStatus::Running)
                    {
                        step.status = status;
                        step.message = message;
                    }
                }
            }
        }
    }

    pub(super) fn record_progress(&self, attempt: &mut Attempt) -> bool {
        let changed = attempt.message != self.message || attempt.steps != self.steps;
        if changed {
            attempt.message.clone_from(&self.message);
            attempt.steps.clone_from(&self.steps);
        }
        changed
    }

    pub(super) fn matches(&self, run: &Run) -> bool {
        run.id == self.run_id
            && run.status == RunStatus::Running
            && run.attempts.last().is_some_and(|attempt| {
                attempt.item_index == Some(self.item_index)
                    && attempt.number == self.number
                    && attempt.status == AttemptStatus::Running
            })
    }

    // 取消先写库，插件随后才可能发现扣费或领取缺少回执。仅补充风险，不恢复执行。
    pub(super) fn record_cancelled_risk(&self, run: &mut Run) -> bool {
        if run.id != self.run_id || run.status != RunStatus::Cancelled || self.result.is_none() {
            return false;
        }
        let Some(attempt) = run.attempts.last_mut().filter(|a| {
            a.status == AttemptStatus::Cancelled
                && a.item_index == Some(self.item_index)
                && a.number == self.number
        }) else {
            return false;
        };
        let mut changed = false;
        for step in self
            .steps
            .iter()
            .filter(|s| s.status == StepStatus::Unknown)
        {
            match attempt.steps.iter_mut().find(|old| old.id == step.id) {
                Some(old) if old.status == StepStatus::Cancelled => {
                    old.status = StepStatus::Unknown;
                    old.message.push('\n');
                    old.message.push_str(&step.message);
                }
                Some(_) => continue,
                None => attempt.steps.push(step.clone()),
            }
            changed = true;
        }
        changed
    }

    pub(super) fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
}

fn worker_failure(message: String) -> TaskResult {
    TaskResult {
        success: false,
        retryable: false,
        message,
    }
}
