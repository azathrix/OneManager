mod desktop;
mod wuthering;
mod zenless;
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Diagnosis {
    pub(super) capture: Result<String, String>,
    pub(super) input_access: Result<String, String>,
}

pub(super) fn input_access(result: Result<(), String>) -> Result<String, String> {
    result.map(|()| "窗口和权限检查通过，未发送输入，游戏响应仍需实际任务确认。".into())
}

pub fn diagnose(game_id: &str, path: &str) -> Result<Diagnosis, String> {
    match game_id {
        "wuthering-waves" => wuthering::diagnose(path),
        "zenless-zone-zero" => zenless::diagnose(path),
        _ => Err("该游戏暂无后台诊断。".into()),
    }
}

use crate::scheduler::{Item, Progress, TaskResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashSet,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
        Arc,
    },
};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    protocol: u32,
    game_id: String,
    name: String,
    version: String,
    #[serde(skip_deserializing)]
    can_launch: bool,
    #[serde(default)]
    release_notes: String,
    description: String,
    task_id: String,
    tasks: Vec<Task>,
    #[serde(skip_deserializing)]
    default_config: Value,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Task {
    id: String,
    name: String,
    description: String,
    defaults: Value,
    #[serde(default)]
    category: String,
}

/// Only compiled-in implementations are executable. A manifest cannot supply a command.
struct Plugin {
    game_id: &'static str,
    can_launch: bool,
    entry: &'static str,
    manifest: &'static str,
    defaults: fn() -> Value,
    validate_manifest: fn(&[Task]) -> Result<(), String>,
    validate: fn(&Value) -> Result<(), String>,
    run: fn(&Value, Arc<AtomicBool>, Sender<Progress>, bool) -> TaskResult,
}

const BUILTINS: &[Plugin] = &[wuthering::PLUGIN, zenless::PLUGIN];

pub fn is_available(id: &str) -> bool {
    BUILTINS.iter().any(|plugin| plugin.game_id == id)
}

pub fn can_launch(id: &str) -> bool {
    BUILTINS.iter().any(|p| p.game_id == id && p.can_launch)
}

fn enabled_by_default() -> bool {
    true
}

impl Plugin {
    fn describe(&self, source: &str, defaults: Value) -> Result<Manifest, String> {
        let mut manifest: Manifest = serde_json::from_str(source).map_err(|e| e.to_string())?;
        if manifest.protocol != 1
            || manifest.game_id != self.game_id
            || manifest.task_id != self.entry
        {
            return Err("插件标识、入口或协议版本不匹配".into());
        }
        let mut ids = HashSet::new();
        if manifest.tasks.is_empty()
            || manifest
                .tasks
                .iter()
                .any(|t| t.id.is_empty() || t.name.is_empty() || !ids.insert(t.id.as_str()))
        {
            return Err("插件任务定义缺失或标识重复".into());
        }
        (self.validate_manifest)(&manifest.tasks)?;
        (self.validate)(&defaults)?;
        manifest.default_config = defaults;
        manifest.can_launch = self.can_launch;
        Ok(manifest)
    }
}

pub fn catalog() -> Result<Vec<Manifest>, String> {
    let mut seen = HashSet::new();
    BUILTINS
        .iter()
        .map(|p| {
            if !seen.insert(p.game_id) {
                return Err(format!("重复的插件标识 {}", p.game_id));
            }
            p.describe(p.manifest, (p.defaults)())
        })
        .collect()
}

fn resolve(item: &Item) -> Result<&'static Plugin, String> {
    BUILTINS
        .iter()
        .find(|p| p.game_id == item.game_id && Some(p.entry) == item.task_id.as_deref())
        .ok_or_else(|| "游戏或任务已不可用，请在游戏插件中保存任务表后重新选择。".into())
}

pub fn validate(item: &Item) -> Result<(), String> {
    (resolve(item)?.validate)(&item.config)
}

fn fail(message: impl Into<String>) -> TaskResult {
    TaskResult {
        success: false,
        retryable: false,
        message: message.into(),
    }
}

pub fn execute(item: Item, cancel: Arc<AtomicBool>, progress: Sender<Progress>) -> TaskResult {
    if cancel.load(Ordering::Acquire) {
        return fail("已取消");
    }
    match resolve(&item) {
        Ok(plugin) if !item.launch_on_demand || plugin.can_launch => {
            (plugin.run)(&item.config, cancel, progress, item.launch_on_demand)
        }
        Ok(_) => fail("插件不支持按需启动"),
        Err(reason) => fail(reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn manifest_must_match_actual_handlers() {
        let p = &wuthering::PLUGIN;
        let defaults = json!({"gamePath":"","tasks":[{"id":"start","taskId":"probe-window","params":{"requireDailyPage":false}}]});
        assert!(p.describe(p.manifest, defaults.clone()).is_ok());
        for change in [
            p.manifest.replace("review-rewards", "inspect-daily"),
            p.manifest.replace("\"protocol\": 1", "\"protocol\": 42"),
            p.manifest.replace(p.entry, "unknown"),
        ] {
            assert!(p.describe(&change, defaults.clone()).is_err());
        }
        assert!(p.describe(p.manifest, json!({})).is_err());
    }

    #[test]
    fn deny_unknown_tasks_and_launch_options() {
        let mut item: Item = serde_json::from_value(json!({
            "gameId":"wuthering-waves","outcome":"success","taskId":"daily-checks",
            "config":{"gamePath":"","tasks":[{"id":"start","taskId":"probe-window","params":{"requireDailyPage":false}}]}
        })).unwrap();
        validate(&item).unwrap();
        for key in ["command", "childSession", "otherDesktopOnly", "autoLaunch"] {
            item.config[key] = json!(true);
            assert!(validate(&item).is_err());
            item.config.as_object_mut().unwrap().remove(key);
        }
        item.task_id = Some("unknown".into());
        assert!(validate(&item).is_err());
    }
}
