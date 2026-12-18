use crate::error::{EngineError, EngineResult};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

/// 阻塞式等待的检查粒度：取消与暂停最迟在这个间隔内生效。
pub const POLL_INTERVAL: Duration = Duration::from_millis(25);

/// 任务执行控制：取消是粘滞的（一旦取消永不恢复），暂停可反复切换。
/// 所有阻塞 API、Lua 指令 Hook 与长按守卫共享同一实例。
#[derive(Clone, Default)]
pub struct ExecutionControl {
    cancelled: Arc<AtomicBool>,
    pause: Arc<(Mutex<bool>, Condvar)>,
}

impl ExecutionControl {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        // 唤醒处于暂停等待中的线程，让它立即看到取消。
        let (lock, wake) = &*self.pause;
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        wake.notify_all();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// 设置暂停状态，返回状态是否发生变化。
    pub fn set_paused(&self, paused: bool) -> bool {
        let (lock, wake) = &*self.pause;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        let changed = *state != paused;
        *state = paused;
        wake.notify_all();
        changed
    }

    pub fn is_paused(&self) -> bool {
        *self.pause.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 只检查取消，不因暂停阻塞（用于释放按键等必须立即完成的收尾操作）。
    pub fn check_cancelled(&self) -> EngineResult<()> {
        if self.is_cancelled() {
            Err(EngineError::cancelled())
        } else {
            Ok(())
        }
    }

    /// 检查取消；暂停时阻塞直到恢复或取消。
    pub fn check(&self) -> EngineResult<()> {
        self.check_cancelled()?;
        let (lock, wake) = &*self.pause;
        let mut paused = lock.lock().unwrap_or_else(|e| e.into_inner());
        while *paused && !self.is_cancelled() {
            paused = wake
                .wait_timeout(paused, Duration::from_millis(200))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        drop(paused);
        self.check_cancelled()
    }

    /// 可取消的休眠。暂停期间不消耗剩余时长，恢复后继续计时。
    pub fn sleep(&self, duration: Duration) -> EngineResult<()> {
        let mut left = duration;
        loop {
            self.check()?;
            if left.is_zero() {
                return Ok(());
            }
            let chunk = left.min(POLL_INTERVAL);
            let start = Instant::now();
            thread::sleep(chunk);
            left = left.saturating_sub(start.elapsed());
        }
    }
}
