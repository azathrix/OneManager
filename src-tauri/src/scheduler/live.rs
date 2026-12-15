use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread::{self, JoinHandle},
};

use super::{
    Attempt, AttemptStatus, Item, Progress, Result, Run, RunStatus, StepProgress, StepStatus,
    TaskResult,
};

pub(super) type TaskExecutor =
    dyn Fn(Item, Arc<AtomicBool>, Sender<Progress>) -> TaskResult + Send + Sync;

pub(super) struct LiveLaunch {
    run_id: String,
    item_index: usize,
    number: u8,
    item: Item,
}

impl LiveLaunch {
    pub(super) fn for_run(run: &Run) -> Result<Self> {
        let item_index = run.current_item_index()?;
        Ok(Self {
            run_id: run.id.clone(),
            item_index,
            number: run.attempts.last().unwrap().number,
            item: run.group.items[item_index].clone(),
        })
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
    pub(super) fn spawn(launch: LiveLaunch, execute: Arc<TaskExecutor>) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (send, progress) = mpsc::channel();
        let (thread, result) = match thread::Builder::new()
            .name("game-task".into())
            .spawn(move || execute(launch.item, worker_cancel, send))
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
