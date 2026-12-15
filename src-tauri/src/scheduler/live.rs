use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread::{self, JoinHandle},
};

use super::{AttemptStatus, Item, Result, Run, RunStatus, TaskResult};

pub(super) type TaskExecutor =
    dyn Fn(Item, Arc<AtomicBool>, Sender<String>) -> TaskResult + Send + Sync;

pub(super) struct LiveLaunch {
    run_id: String,
    number: u8,
    item: Item,
}

impl LiveLaunch {
    pub(super) fn for_run(run: &Run) -> Result<Self> {
        let item = run.group.items[run.current_item_index()?].clone();
        Ok(Self {
            run_id: run.id.clone(),
            number: run.attempts.last().unwrap().number,
            item,
        })
    }
}

pub(super) struct LiveWorker {
    pub(super) run_id: String,
    game_id: String,
    number: u8,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<TaskResult>>,
    progress: Receiver<String>,
    pub(super) message: String,
    pub(super) result: Option<TaskResult>,
}

impl LiveWorker {
    pub(super) fn spawn(launch: LiveLaunch, execute: Arc<TaskExecutor>) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (send, progress) = mpsc::channel();
        let game_id = launch.item.game_id.clone();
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
            game_id,
            number: launch.number,
            cancel,
            thread,
            progress,
            message: String::new(),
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
        // 单次轮询限制读取量，避免插件连续上报时占用调度线程。
        if let Some(message) = self.progress.try_iter().take(64).last() {
            self.message = message;
        }
    }

    pub(super) fn matches(&self, run: &Run) -> bool {
        run.id == self.run_id
            && run.status == RunStatus::Running
            && run.attempts.last().is_some_and(|attempt| {
                attempt.game_id == self.game_id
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
