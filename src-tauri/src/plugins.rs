#[cfg(test)]
mod descriptor;
#[cfg(test)]
mod desktop;
mod process;
mod protocol;
#[cfg(test)]
mod wuthering;
#[cfg(test)]
mod zenless;

#[cfg(test)]
use descriptor::{enabled_by_default, input_access, Plugin};
use process::Process;
#[cfg(test)]
use protocol::Task;
use protocol::{Action, Reply};
pub(crate) use protocol::{Diagnosis, Manifest};

use crate::scheduler::{Item, Progress, StepStatus, TaskResult};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
        Arc, LazyLock, Mutex,
    },
};

#[derive(Default)]
struct Workers {
    settings: Mutex<Option<Process>>,
    tasks: Mutex<Option<Process>>,
}

static WORKERS: LazyLock<Mutex<HashMap<String, Arc<Workers>>>> = LazyLock::new(Mutex::default);

pub fn is_available(game_id: &str) -> bool {
    #[cfg(test)]
    if test_plugin(game_id).is_some() {
        return true;
    }
    crate::repository::executable(game_id).is_ok()
}

pub fn can_launch(game_id: &str) -> bool {
    #[cfg(test)]
    if let Some(plugin) = test_plugin(game_id) {
        return plugin.can_launch;
    }
    with_process(game_id, false, |process| process.describe(game_id, false))
        .is_ok_and(|manifest| manifest.can_launch)
}

fn with_process<T>(
    game_id: &str,
    running_task: bool,
    action: impl FnOnce(&mut Process) -> Result<Result<T, String>, String>,
) -> Result<T, String> {
    let workers = WORKERS
        .lock()
        .map_err(|_| "插件进程状态异常，请重新打开管理器。".to_owned())?
        .entry(game_id.into())
        .or_default()
        .clone();
    // 任务执行可能持续较久。清单和配置校验可以由另一个只处理设置请求的进程完成。
    let slot = if running_task {
        &workers.tasks
    } else {
        &workers.settings
    };
    let mut process = slot
        .lock()
        .map_err(|_| "插件进程状态异常，请重新打开管理器。".to_owned())?;
    let path = match crate::repository::executable(game_id) {
        Ok(path) => path,
        Err(error) => {
            *process = None;
            return Err(error);
        }
    };
    if !process
        .as_mut()
        .is_some_and(|process| process.matches(&path))
    {
        *process = None;
        *process = Some(Process::spawn(&path)?);
    }
    match action(process.as_mut().expect("spawned plugin process")) {
        Ok(result) => result,
        Err(error) => {
            *process = None;
            Err(error)
        }
    }
}

pub(crate) fn release_workers(game_id: &str) {
    let removed = WORKERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(game_id);
    drop(removed);
}

pub(crate) fn describe_package(
    path: &Path,
    game_id: &str,
    items: &[Item],
) -> Result<Manifest, String> {
    let mut candidate = Process::spawn(path)?;
    let manifest = candidate.describe(game_id, true)??;
    for item in items {
        if item.game_id != game_id || item.task_id.as_deref() != Some(manifest.task_id.as_str()) {
            return Err("候选插件与已有任务表的游戏或任务入口不匹配。".into());
        }
        validate_task(&mut candidate, game_id, &manifest.task_id, &item.config)??;
    }
    Ok(manifest)
}

pub(crate) fn describe_installed(game_id: &str) -> Result<Manifest, String> {
    #[cfg(test)]
    if let Some(plugin) = test_plugin(game_id) {
        return plugin.describe(plugin.manifest, (plugin.defaults)());
    }
    with_process(game_id, false, |process| process.describe(game_id, true))
}

pub fn diagnose(game_id: &str, path: &str) -> Result<Diagnosis, String> {
    #[cfg(test)]
    if let Some(plugin) = test_plugin(game_id) {
        return (plugin.diagnose)(path);
    }
    let reply = with_process(game_id, false, |process| {
        process.call(
            game_id,
            Action::Diagnose { path: path.into() },
            None,
            |_| {},
        )
    })?;
    match reply {
        Reply::Diagnosis(report) => Ok(report),
        _ => Err("插件未返回后台诊断结果。".into()),
    }
}

pub fn validate(item: &Item) -> Result<(), String> {
    let game_id = &item.game_id;
    let task_id = item.task_id.as_deref().ok_or("游戏任务表缺少插件入口。")?;
    #[cfg(test)]
    if let Some(plugin) = test_plugin(game_id) {
        plugin.check_entry(task_id)?;
        return (plugin.validate)(&item.config);
    }
    with_process(game_id, false, |process| {
        validate_task(process, game_id, task_id, &item.config)
    })
}

fn validate_task(
    process: &mut Process,
    game_id: &str,
    task_id: &str,
    config: &Value,
) -> Result<Result<(), String>, String> {
    let action = Action::Validate {
        task_id: task_id.into(),
        config: config.clone(),
    };
    match process.call(game_id, action, None, |_| {})? {
        Ok(Reply::Valid) => Ok(Ok(())),
        Ok(_) => Err("插件未返回任务表校验结果。".into()),
        Err(error) => Ok(Err(error)),
    }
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
    let Some(task_id) = item.task_id else {
        return fail("游戏任务表缺少插件入口。");
    };
    let game_id = &item.game_id;
    #[cfg(test)]
    if let Some(plugin) = test_plugin(game_id) {
        if let Err(error) = plugin.check_entry(&task_id) {
            return fail(error);
        }
        if item.launch_on_demand && !plugin.can_launch {
            return fail("插件不支持按需启动。");
        }
        return (plugin.run)(&item.config, cancel, progress, item.launch_on_demand);
    }
    let action = Action::Run {
        task_id,
        config: item.config,
        launch_on_demand: item.launch_on_demand,
    };
    collect_task_reply(progress, |on_progress| {
        with_process(game_id, true, |process| {
            process.call(game_id, action, Some(&cancel), on_progress)
        })
    })
}

fn collect_task_reply(
    progress: Sender<Progress>,
    invoke: impl FnOnce(&mut dyn FnMut(Progress)) -> Result<Reply, String>,
) -> TaskResult {
    let mut active_steps = HashSet::new();
    let result = invoke(&mut |event| {
        if let Progress::Step { id, status, .. } = &event {
            if *status == StepStatus::Running {
                active_steps.insert(id.clone());
            } else {
                active_steps.remove(id);
            }
        }
        let _ = progress.send(event);
    });
    let unfinished = !active_steps.is_empty();
    for id in active_steps {
        let _ = progress.send(Progress::Step {
            id,
            status: StepStatus::Unknown,
            message: "插件任务未返回确认结果，请在游戏内核对。".into(),
        });
    }
    match result {
        Ok(Reply::Task(result)) if !unfinished => result,
        Ok(Reply::Task(_)) => fail("插件结束时仍有步骤缺少确认结果，请在游戏内核对。"),
        Ok(_) => fail("插件未返回任务结果。"),
        Err(error) => fail(error),
    }
}

#[cfg(test)]
fn test_plugin(game_id: &str) -> Option<&'static Plugin> {
    static PLUGINS: [Plugin; 2] = [wuthering::PLUGIN, zenless::PLUGIN];
    PLUGINS.iter().find(|plugin| plugin.game_id == game_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{encode_frame, read_frame, Output};
    use serde_json::json;
    use std::{io::Cursor, sync::mpsc};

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

    #[test]
    fn plugin_completion_requires_every_started_step_to_finish() {
        for (terminal_step, success, retryable) in [
            (None, true, false),
            (None, false, true),
            (Some(StepStatus::Success), true, false),
            (Some(StepStatus::Failed), false, true),
        ] {
            let status_event = |status| Output::Progress {
                id: 1,
                progress: Progress::Step {
                    id: "step".into(),
                    status,
                    message: String::new(),
                },
            };
            let mut frames = encode_frame(&status_event(StepStatus::Running)).unwrap();
            if let Some(status) = terminal_step {
                frames.extend(encode_frame(&status_event(status)).unwrap());
            }
            frames.extend(
                encode_frame(&Output::Complete {
                    id: 1,
                    result: Ok(Reply::Task(TaskResult {
                        success,
                        retryable,
                        message: "插件已结束。".into(),
                    })),
                })
                .unwrap(),
            );
            let (send, received) = mpsc::channel();
            let result = collect_task_reply(send, |on_progress| {
                let mut input = Cursor::new(frames);
                loop {
                    match read_frame(&mut input).unwrap().unwrap() {
                        Output::Progress { progress, .. } => on_progress(progress),
                        Output::Complete { result, .. } => break result,
                    }
                }
            });
            assert_eq!(result.success, terminal_step.is_some() && success);
            assert_eq!(result.retryable, terminal_step.is_some() && retryable);
            let statuses: Vec<_> = received
                .into_iter()
                .map(|event| match event {
                    Progress::Step { id, status, .. } => {
                        assert_eq!(id, "step");
                        status
                    }
                    Progress::Message(_) => panic!("expected step progress"),
                })
                .collect();
            assert_eq!(
                statuses,
                [
                    StepStatus::Running,
                    terminal_step.unwrap_or(StepStatus::Unknown)
                ]
            );
        }
    }
}
