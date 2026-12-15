use super::protocol::{Diagnosis, Manifest, Task};
use crate::scheduler::{Progress, TaskResult};
use serde_json::Value;
use std::sync::{atomic::AtomicBool, mpsc::Sender, Arc};

pub(super) struct Plugin {
    pub(super) game_id: &'static str,
    pub(super) can_launch: bool,
    pub(super) entry: &'static str,
    pub(super) manifest: &'static str,
    pub(super) defaults: fn() -> Value,
    pub(super) diagnose: fn(&str) -> Result<Diagnosis, String>,
    pub(super) validate_manifest: fn(&[Task]) -> Result<(), String>,
    pub(super) validate: fn(&Value) -> Result<(), String>,
    pub(super) run: fn(&Value, Arc<AtomicBool>, Sender<Progress>, bool) -> TaskResult,
}

impl Plugin {
    pub(super) fn describe(&self, source: &str, defaults: Value) -> Result<Manifest, String> {
        let mut manifest: Manifest = serde_json::from_str(source).map_err(|e| e.to_string())?;
        manifest.can_launch = self.can_launch;
        manifest.default_config = defaults;
        manifest.check(self.game_id)?;
        self.check_entry(&manifest.task_id)?;
        (self.validate_manifest)(&manifest.tasks)?;
        (self.validate)(&manifest.default_config)?;
        Ok(manifest)
    }

    pub(super) fn check_entry(&self, task_id: &str) -> Result<(), String> {
        if task_id != self.entry {
            return Err("任务入口已不可用，请重新选择游戏任务表。".into());
        }
        Ok(())
    }
}

pub(super) fn input_access(result: Result<(), String>) -> Result<String, String> {
    result.map(|()| "窗口和权限检查通过，未发送输入，游戏响应仍需实际任务确认。".into())
}

pub(super) fn enabled_by_default() -> bool {
    true
}
