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
use om_engine::protocol::{
    encode_frame as encode_lua_frame, Action as LuaAction, Input as LuaInput, LiveEvent,
    LuaContext, LuaPrefs, Reply as LuaReply,
};
use process::{convert_diagnosis, convert_task_result, LuaProcess, Process};
#[cfg(test)]
use protocol::Task;
use protocol::{Action, Reply};
pub(crate) use protocol::{Diagnosis, Manifest, PluginKind};

use crate::{
    repository::InstalledPlugin,
    scheduler::{Item, Progress, RunContext, StepStatus, TaskResult},
};
use serde_json::{Map, Value};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
        Arc, LazyLock, Mutex,
    },
};

enum WorkerProcess {
    Native(Process),
    Lua(LuaProcess),
}

#[derive(Default)]
struct Workers {
    settings: Mutex<Option<WorkerProcess>>,
    tasks: Mutex<Option<WorkerProcess>>,
}

enum ActiveControl {
    Native,
    Lua { req_id: u64, input: Sender<Vec<u8>> },
}

struct ActiveRun {
    run_id: String,
    control: ActiveControl,
}

struct ActiveRunGuard {
    run_id: String,
}

impl ActiveRunGuard {
    fn register(run_id: &str, control: ActiveControl) -> Self {
        let mut active = ACTIVE_RUN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *active = Some(ActiveRun {
            run_id: run_id.to_owned(),
            control,
        });
        Self {
            run_id: run_id.to_owned(),
        }
    }
}

impl Drop for ActiveRunGuard {
    fn drop(&mut self) {
        let mut active = ACTIVE_RUN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if active
            .as_ref()
            .is_some_and(|current| current.run_id == self.run_id)
        {
            *active = None;
        }
    }
}

static WORKERS: LazyLock<Mutex<HashMap<String, Arc<Workers>>>> = LazyLock::new(Mutex::default);
static ACTIVE_RUN: LazyLock<Mutex<Option<ActiveRun>>> = LazyLock::new(Mutex::default);
static LIVE_PREVIEW: AtomicBool = AtomicBool::new(false);

pub fn pause_run(run_id: &str, paused: bool) -> Result<(), String> {
    let active = ACTIVE_RUN
        .lock()
        .map_err(|_| "运行控制状态异常，请重新打开管理器。".to_owned())?;
    let Some(current) = active.as_ref().filter(|run| run.run_id == run_id) else {
        return Err("当前没有正在执行的对应任务。".into());
    };
    match &current.control {
        ActiveControl::Native => Err("当前插件不支持暂停。".into()),
        ActiveControl::Lua { req_id, input } => {
            let frame = encode_lua_frame(&LuaInput::Pause {
                id: *req_id,
                paused,
            })
            .map_err(|e| format!("无法编码暂停指令：{e}"))?;
            input
                .send(frame)
                .map_err(|_| "Lua 插件控制管道已关闭。".into())
        }
    }
}

pub fn set_live_preview(enabled: bool) -> Result<(), String> {
    LIVE_PREVIEW.store(enabled, Ordering::Release);
    let active = ACTIVE_RUN
        .lock()
        .map_err(|_| "运行控制状态异常，请重新打开管理器。".to_owned())?;
    if let Some(ActiveRun {
        control: ActiveControl::Lua { input, .. },
        ..
    }) = active.as_ref()
    {
        let frame = encode_lua_frame(&LuaInput::SetPreview { enabled })
            .map_err(|e| format!("无法编码预览开关指令：{e}"))?;
        let _ = input.send(frame);
    }
    Ok(())
}

pub fn is_available(game_id: &str) -> bool {
    #[cfg(test)]
    if test_plugin(game_id).is_some() {
        return true;
    }
    crate::repository::resolve_installed(game_id).is_ok()
}

pub fn can_launch(game_id: &str) -> bool {
    #[cfg(test)]
    if let Some(plugin) = test_plugin(game_id) {
        return plugin.can_launch;
    }
    with_worker(game_id, false, |worker, installed| match worker {
        WorkerProcess::Native(process) => process.describe(game_id, false),
        WorkerProcess::Lua(process) => {
            let ctx = build_lua_context(game_id, installed.pack_dir_or_empty(), None);
            process.describe(game_id, ctx, false)
        }
    })
    .is_ok_and(|manifest| manifest.can_launch)
}

fn with_worker<T>(
    game_id: &str,
    running_task: bool,
    action: impl FnOnce(&mut WorkerProcess, &InstalledPlugin) -> Result<Result<T, String>, String>,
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
    let installed = match crate::repository::resolve_installed(game_id) {
        Ok(installed) => installed,
        Err(error) => {
            *process = None;
            return Err(error);
        }
    };
    let reusable = match (process.as_mut(), &installed) {
        (Some(WorkerProcess::Native(p)), InstalledPlugin::Native(path)) => p.matches(path),
        (Some(WorkerProcess::Lua(p)), InstalledPlugin::LuaPack { pack_dir, .. }) => {
            p.matches(pack_dir)
        }
        _ => false,
    };
    if !reusable {
        *process = None;
        *process = Some(match &installed {
            InstalledPlugin::Native(path) => WorkerProcess::Native(Process::spawn(path)?),
            InstalledPlugin::LuaPack { pack_dir, .. } => {
                WorkerProcess::Lua(LuaProcess::spawn(pack_dir)?)
            }
        });
    }
    match action(
        process.as_mut().expect("spawned plugin process"),
        &installed,
    ) {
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

fn extract_keymap(workspace: &Value) -> HashMap<String, String> {
    let mut keymap = HashMap::new();
    if let Some(obj) = workspace.get("keymap").and_then(Value::as_object) {
        for (logical, key) in obj {
            if let Some(key_str) = key.as_str() {
                if !key_str.trim().is_empty() {
                    keymap.insert(logical.clone(), key_str.to_owned());
                }
            }
        }
    }
    keymap
}

fn build_lua_context(
    game_id: &str,
    pack_dir: &Path,
    run_ctx: Option<&RunContext>,
) -> LuaContext {
    let effective_pack_dir = crate::debug_bridge::pack_dir_override(game_id)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| pack_dir.to_path_buf());
    let pack_dir = effective_pack_dir.as_path();
    let app_data_dir = crate::repository::data_dir();
    let data_dir = app_data_dir
        .as_ref()
        .map(|base| base.join("plugin-data").join(game_id))
        .map(|path| path.to_string_lossy().into_owned());
    let runtime_paths = match app_data_dir.as_deref() {
        Some(base) if !pack_dir.as_os_str().is_empty() => {
            om_engine::package::LoadedPackage::from_dir(pack_dir)
                .map(|pkg| crate::runtimes::resolve_runtime_paths(base, &pkg.manifest.dependencies))
                .unwrap_or_default()
        }
        _ => HashMap::new(),
    };
    let mut workspace = run_ctx
        .map(|ctx| ctx.workspace.clone())
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Map::new()));
    if crate::debug_bridge::skip_claim_debug() {
        if let Some(obj) = workspace.as_object_mut() {
            obj.insert("debugSkipClaim".to_string(), Value::Bool(true));
        }
    }
    let prefs = LuaPrefs {
        capture_backend: run_ctx.and_then(|ctx| ctx.capture_backend.clone()),
        input_backend: run_ctx.and_then(|ctx| ctx.input_backend.clone()),
        keymap: extract_keymap(&workspace),
    };
    let run_id = run_ctx
        .map(|ctx| ctx.run_id.clone())
        .filter(|id| !id.is_empty());
    let last_scope = run_ctx
        .filter(|ctx| !ctx.run_id.is_empty())
        .map(|ctx| serde_json::json!({ "runId": ctx.run_id, "last": ctx.last_for_game }));
    LuaContext {
        pack_dir: pack_dir.to_string_lossy().into_owned(),
        data_dir,
        runtime_paths,
        prefs,
        workspace,
        run_id,
        last_scope,
    }
}

/// 将前端通用任务表 `tasks: [{ id, taskId, enabled?, params }]` 适配为 `om-engine` 入口格式。
/// 若 `config.tasks` 已是字符串数组或非对象数组，则原样透传。
fn adapt_lua_config(config: &Value) -> Result<(Value, Vec<(String, Value)>), String> {
    let Some(obj) = config.as_object() else {
        return Ok((config.clone(), Vec::new()));
    };
    let Some(rows) = obj.get("tasks").and_then(Value::as_array) else {
        return Ok((config.clone(), Vec::new()));
    };
    if rows.is_empty() || !rows.iter().all(Value::is_object) {
        return Ok((config.clone(), Vec::new()));
    }
    let mut row_ids = HashSet::new();
    let mut selected_ids = Vec::new();
    let mut options = obj
        .get("options")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut row_checks = Vec::new();
    for row in rows {
        let row_obj = row.as_object().expect("checked object");
        let id = row_obj
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if id.is_empty() || !row_ids.insert(id.to_owned()) {
            return Err("任务行缺少唯一标识。".into());
        }
        let task_id = row_obj
            .get("taskId")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| "任务行缺少 taskId。".to_owned())?;
        let params = row_obj
            .get("params")
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()));
        if !params.is_object() {
            return Err(format!("任务 '{task_id}' 的参数必须为 JSON 对象。"));
        }
        let enabled = row_obj
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        row_checks.push((task_id.to_owned(), params.clone()));
        if enabled {
            selected_ids.push(Value::String(task_id.to_owned()));
            options.insert(task_id.to_owned(), params);
        }
    }
    let mut adapted = obj.clone();
    adapted.insert("taskRows".to_owned(), Value::Array(rows.clone()));
    adapted.insert("tasks".to_owned(), Value::Array(selected_ids));
    adapted.insert("options".to_owned(), Value::Object(options));
    Ok((Value::Object(adapted), row_checks))
}

pub(crate) fn describe_package(
    path: &Path,
    kind: PluginKind,
    game_id: &str,
    items: &[Item],
) -> Result<Manifest, String> {
    match kind {
        PluginKind::Native => {
            let mut candidate = Process::spawn(path)?;
            let manifest = candidate.describe(game_id, true)??;
            for item in items {
                if item.game_id != game_id
                    || item.task_id.as_deref() != Some(manifest.task_id.as_str())
                {
                    return Err("候选插件与已有任务表的游戏或任务入口不匹配。".into());
                }
                validate_native_task(&mut candidate, game_id, &manifest.task_id, &item.config)??;
            }
            Ok(manifest)
        }
        PluginKind::LuaPack => {
            let mut candidate = LuaProcess::spawn(path)?;
            let ctx = build_lua_context(game_id, path, None);
            let manifest = candidate.describe(game_id, ctx.clone(), true)??;
            for item in items {
                if item.game_id != game_id
                    || item.task_id.as_deref() != Some(manifest.task_id.as_str())
                {
                    return Err("候选插件与已有任务表的游戏或任务入口不匹配。".into());
                }
                validate_lua_task(
                    &mut candidate,
                    game_id,
                    &ctx,
                    &manifest.task_id,
                    &item.config,
                )??;
            }
            Ok(manifest)
        }
    }
}

pub(crate) fn describe_installed(game_id: &str) -> Result<Manifest, String> {
    #[cfg(test)]
    if let Some(plugin) = test_plugin(game_id) {
        return plugin.describe(plugin.manifest, (plugin.defaults)());
    }
    with_worker(game_id, false, |worker, installed| match worker {
        WorkerProcess::Native(process) => process.describe(game_id, true),
        WorkerProcess::Lua(process) => {
            let ctx = build_lua_context(game_id, installed.pack_dir_or_empty(), None);
            process.describe(game_id, ctx, true)
        }
    })
}

pub fn diagnose(
    game_id: &str,
    path: &str,
    capture_backend: Option<String>,
    input_backend: Option<String>,
    workspace: Option<Value>,
) -> Result<Diagnosis, String> {
    #[cfg(test)]
    if let Some(plugin) = test_plugin(game_id) {
        return (plugin.diagnose)(path);
    }
    let diag_ctx = RunContext {
        run_id: String::new(),
        last_for_game: true,
        workspace: workspace.unwrap_or_else(|| Value::Object(Map::new())),
        capture_backend,
        input_backend,
        on_live_event: None,
    };
    with_worker(game_id, false, |worker, installed| match worker {
        WorkerProcess::Native(process) => {
            match process.call(
                game_id,
                Action::Diagnose { path: path.into() },
                None,
                |_| {},
            )? {
                Ok(Reply::Diagnosis(report)) => Ok(Ok(report)),
                Ok(_) => Err("插件未返回后台诊断结果。".into()),
                Err(error) => Ok(Err(error)),
            }
        }
        WorkerProcess::Lua(process) => {
            let ctx = build_lua_context(game_id, installed.pack_dir_or_empty(), Some(&diag_ctx));
            match process.call(
                game_id,
                ctx,
                LuaAction::Diagnose { path: path.into() },
                None,
                |_, _| {},
                |_| {},
                |_| {},
            )? {
                Ok(LuaReply::Diagnosis(report)) => Ok(Ok(convert_diagnosis(report))),
                Ok(_) => Err("Lua 插件未返回后台诊断结果。".into()),
                Err(error) => Ok(Err(error)),
            }
        }
    })
}

pub fn validate(item: &Item) -> Result<(), String> {
    let game_id = &item.game_id;
    let task_id = item.task_id.as_deref().ok_or("游戏任务表缺少插件入口。")?;
    #[cfg(test)]
    if let Some(plugin) = test_plugin(game_id) {
        plugin.check_entry(task_id)?;
        return (plugin.validate)(&item.config);
    }
    with_worker(game_id, false, |worker, installed| match worker {
        WorkerProcess::Native(process) => {
            validate_native_task(process, game_id, task_id, &item.config)
        }
        WorkerProcess::Lua(process) => {
            let ctx = build_lua_context(game_id, installed.pack_dir_or_empty(), None);
            validate_lua_task(process, game_id, &ctx, task_id, &item.config)
        }
    })
}

fn validate_native_task(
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

fn validate_lua_task(
    process: &mut LuaProcess,
    game_id: &str,
    context: &LuaContext,
    task_id: &str,
    config: &Value,
) -> Result<Result<(), String>, String> {
    let (adapted, row_checks) = match adapt_lua_config(config) {
        Ok(res) => res,
        Err(error) => return Ok(Err(error)),
    };
    for (sub_task_id, params) in row_checks {
        let action = LuaAction::Validate {
            task_id: sub_task_id,
            config: params,
        };
        match process.call(
            game_id,
            context.clone(),
            action,
            None,
            |_, _| {},
            |_| {},
            |_| {},
        )? {
            Ok(LuaReply::Valid) => {}
            Ok(_) => return Err("Lua 插件未返回任务表校验结果。".into()),
            Err(error) => return Ok(Err(error)),
        }
    }
    let action = LuaAction::Validate {
        task_id: task_id.into(),
        config: adapted,
    };
    match process.call(
        game_id,
        context.clone(),
        action,
        None,
        |_, _| {},
        |_| {},
        |_| {},
    )? {
        Ok(LuaReply::Valid) => Ok(Ok(())),
        Ok(_) => Err("Lua 插件未返回任务表校验结果。".into()),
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

#[allow(dead_code)]
pub fn execute(item: Item, cancel: Arc<AtomicBool>, progress: Sender<Progress>) -> TaskResult {
    execute_with_context(item, RunContext::default(), cancel, progress)
}

pub fn execute_with_context(
    item: Item,
    run_ctx: RunContext,
    cancel: Arc<AtomicBool>,
    progress: Sender<Progress>,
) -> TaskResult {
    if cancel.load(Ordering::Acquire) {
        return fail("已取消");
    }
    let Some(task_id) = item.task_id else {
        return fail("游戏任务表缺少插件入口。");
    };
    let game_id = &item.game_id;
    #[cfg(test)]
    if let Some(plugin) = test_plugin(game_id) {
        let _guard = (!run_ctx.run_id.is_empty())
            .then(|| ActiveRunGuard::register(&run_ctx.run_id, ActiveControl::Native));
        if let Err(error) = plugin.check_entry(&task_id) {
            return fail(error);
        }
        if item.launch_on_demand && !plugin.can_launch {
            return fail("插件不支持按需启动。");
        }
        return (plugin.run)(&item.config, cancel, progress, item.launch_on_demand);
    }
    let run_id = run_ctx.run_id.clone();
    let on_live_event = run_ctx.on_live_event.clone();
    collect_task_reply(progress, |on_progress| {
        with_worker(game_id, true, |worker, installed| match worker {
            WorkerProcess::Native(process) => {
                let _guard = (!run_id.is_empty())
                    .then(|| ActiveRunGuard::register(&run_id, ActiveControl::Native));
                let action = Action::Run {
                    task_id,
                    config: item.config,
                    launch_on_demand: item.launch_on_demand,
                };
                process.call(game_id, action, Some(&cancel), on_progress)
            }
            WorkerProcess::Lua(process) => {
                let (adapted, _) = match adapt_lua_config(&item.config) {
                    Ok(res) => res,
                    Err(error) => return Ok(Err(error)),
                };
                let ctx = build_lua_context(game_id, installed.pack_dir_or_empty(), Some(&run_ctx));
                let preview_enabled = LIVE_PREVIEW.load(Ordering::Acquire);
                let action = LuaAction::Run {
                    task_id,
                    config: adapted,
                    launch_on_demand: item.launch_on_demand,
                    preview_enabled,
                };
                let mut active_guard: Option<ActiveRunGuard> = None;
                let run_id_for_start = run_id.clone();
                let run_id_for_event = run_id.clone();
                let on_live_for_step = on_live_event.clone();
                let run_id_for_step = run_id.clone();
                let on_live_for_end = on_live_event.clone();
                let run_id_for_end = run_id.clone();
                let mut progress_with_log = |event: Progress| {
                    if let (Some(sink), Progress::Step { id, status, message }) =
                        (&on_live_for_step, &event)
                    {
                        if !message.trim().is_empty() {
                            let (level, tag) = match status {
                                StepStatus::Failed => ("error", "步骤失败"),
                                StepStatus::Unknown => ("warn", "步骤未知"),
                                StepStatus::Cancelled => ("warn", "步骤取消"),
                                StepStatus::Interrupted => ("warn", "步骤中断"),
                                StepStatus::Skipped => ("info", "步骤跳过"),
                                StepStatus::Success => ("info", "步骤完成"),
                                StepStatus::Running => ("info", "步骤开始"),
                            };
                            let ts_ms = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_millis() as i64)
                                .unwrap_or(0);
                            let log_ev = LiveEvent::Log {
                                ts_ms,
                                level: level.to_string(),
                                target: format!("step:{id}"),
                                message: format!("[{tag}] {message}"),
                            };
                            crate::debug_bridge::record_live_event(&run_id_for_step, &log_ev);
                            sink(run_id_for_step.clone(), log_ev);
                        }
                    }
                    on_progress(event);
                };
                let result = process.call(
                    game_id,
                    ctx,
                    action,
                    Some(&cancel),
                    |req_id, input| {
                        if !run_id_for_start.is_empty() {
                            active_guard = Some(ActiveRunGuard::register(
                                &run_id_for_start,
                                ActiveControl::Lua { req_id, input },
                            ));
                        }
                    },
                    &mut progress_with_log,
                    |event: LiveEvent| {
                        crate::debug_bridge::record_live_event(&run_id_for_event, &event);
                        if let Some(sink) = &on_live_event {
                            sink(run_id_for_event.clone(), event);
                        }
                    },
                )?;
                drop(active_guard);
                if let Some(sink) = &on_live_for_end {
                    let ts_ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    match &result {
                        Ok(LuaReply::Task(tr)) if !tr.success => {
                            let ev = LiveEvent::Log {
                                ts_ms,
                                level: "error".to_string(),
                                target: game_id.to_string(),
                                message: format!("[任务失败] {}", tr.message),
                            };
                            crate::debug_bridge::record_live_event(&run_id_for_end, &ev);
                            sink(run_id_for_end.clone(), ev);
                        }
                        Err(err_msg) => {
                            let ev = LiveEvent::Log {
                                ts_ms,
                                level: "error".to_string(),
                                target: game_id.to_string(),
                                message: format!("[运行报错] {err_msg}"),
                            };
                            crate::debug_bridge::record_live_event(&run_id_for_end, &ev);
                            sink(run_id_for_end.clone(), ev);
                        }
                        _ => {}
                    }
                }
                Ok(result.map(|reply| match reply {
                    LuaReply::Task(task_result) => Reply::Task(convert_task_result(task_result)),
                    _ => Reply::Valid,
                }))
            }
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

    fn write_lua_demo_pack(dir: &Path, script: &str) {
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        let manifest = json!({
            "schemaVersion": 1,
            "gameId": "lua-demo",
            "name": "Lua 示例插件",
            "version": "0.1.0",
            "minEngineVersion": "0.4.0",
            "configVersion": 1,
            "entry": "scripts/main.lua",
            "taskId": "lua-flow",
            "description": "用于宿主协议共存与实时事件测试",
            "releaseNotes": "初始版本",
            "capabilities": {
                "capture": ["virtual"],
                "recommendedCapture": "virtual",
                "input": ["virtual"],
                "recommendedInput": "virtual",
                "launchOnDemand": false,
                "resident": false
            },
            "client": {
                "mode": "virtual"
            },
            "tasks": [{
                "id": "demo-counter",
                "name": "计数演示",
                "category": "测试",
                "description": "发出日志、变量与进度",
                "retryable": true,
                "needsGame": false,
                "resident": false,
                "page": "测试页",
                "effects": "写入测试变量",
                "limits": "无副作用",
                "paramsSchema": [{
                    "key": "loops",
                    "label": "循环次数",
                    "type": "integer",
                    "default": 2,
                    "min": 1,
                    "max": 100
                }],
                "defaults": { "loops": 2 }
            }],
            "settingsSchema": {
                "tabs": [{ "id": "general", "label": "基础", "fields": ["tag"] }],
                "fields": [{
                    "key": "tag",
                    "label": "标签",
                    "type": "string",
                    "default": "default-tag"
                }]
            },
            "presets": [{
                "id": "quick",
                "name": "快速测试",
                "tasks": ["demo-counter"],
                "page": "测试页",
                "effects": "计数",
                "limits": "无"
            }],
            "defaultConfig": {
                "gamePath": "virtual",
                "tasks": ["demo-counter"]
            }
        });
        std::fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        std::fs::write(dir.join("scripts/main.lua"), script).unwrap();
    }

    #[test]
    fn protocol_1_native_and_protocol_2_lua_coexist_with_describe_validate_and_run() {
        // 原生 protocol 1 插件保持兼容
        let native = describe_installed("zenless-zone-zero").unwrap();
        assert_eq!(native.protocol, 1);
        assert_eq!(native.game_id, "zenless-zone-zero");

        // Lua protocol 2 插件完整走 Describe / Validate / Run
        let dir = tempfile::tempdir().unwrap();
        let pack_dir = dir.path().join("pack");
        let data_dir = dir.path().join("plugin-data").join("lua-demo");
        write_lua_demo_pack(
            &pack_dir,
            r#"
function run()
    local cfg = om.task.config()
    local settings = om.task.settings()
    local loops = (cfg.options and cfg.options["demo-counter"] and cfg.options["demo-counter"].loops) or cfg.loops or 1
    om.task.log("info", "tag=" .. tostring(settings.tag or ""))
    om.task.watch("loops", loops, "循环次数")
    om.storage.set("last_tag", tostring(settings.tag or ""))
    om.task.step("count", function()
        om.task.progress("counting " .. tostring(loops))
    end)
    return { success = true, message = "done:" .. tostring(loops) }
end
"#,
        );

        let manifest = describe_package(&pack_dir, PluginKind::LuaPack, "lua-demo", &[]).unwrap();
        assert_eq!(manifest.protocol, 2);
        assert_eq!(manifest.kind, Some(PluginKind::LuaPack));
        assert_eq!(manifest.min_engine_version.as_deref(), Some("0.4.0"));
        assert_eq!(manifest.presets.as_ref().map(Vec::len), Some(1));
        let schema = manifest.settings_schema.as_ref().unwrap();
        let tabs = schema.tabs.as_ref().unwrap();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].fields.len(), 1);
        assert_eq!(tabs[0].fields[0].key, "tag");
        assert!(schema.fields.is_none());

        // 验证前端 TaskRow 格式适配与标准格式校验
        let frontend_row_config = json!({
            "gamePath": "virtual",
            "tasks": [{
                "id": "row-1",
                "taskId": "demo-counter",
                "enabled": true,
                "params": { "loops": 3 }
            }]
        });
        let mut proc = LuaProcess::spawn_in_process(&pack_dir).unwrap();
        let ctx = LuaContext {
            pack_dir: pack_dir.to_string_lossy().into_owned(),
            data_dir: Some(data_dir.to_string_lossy().into_owned()),
            runtime_paths: HashMap::new(),
            prefs: LuaPrefs {
                capture_backend: Some("virtual".into()),
                input_backend: Some("virtual".into()),
                keymap: HashMap::new(),
            },
            workspace: json!({ "tag": "alpha" }),
            run_id: Some("run-coexist".into()),
            last_scope: Some(json!({ "runId": "run-coexist", "last": true })),
        };
        validate_lua_task(&mut proc, "lua-demo", &ctx, "lua-flow", &frontend_row_config)
            .unwrap()
            .unwrap();

        let (adapted, _) = adapt_lua_config(&frontend_row_config).unwrap();
        let mut events = Vec::new();
        let mut progresses = Vec::new();
        let reply = proc
            .call(
                "lua-demo",
                ctx,
                LuaAction::Run {
                    task_id: "lua-flow".into(),
                    config: adapted,
                    launch_on_demand: false,
                    preview_enabled: false,
                },
                None,
                |_, _| {},
                |p| progresses.push(p),
                |ev| events.push(ev),
            )
            .unwrap()
            .unwrap();

        match reply {
            LuaReply::Task(res) => {
                assert!(res.success, "unexpected failure: {}", res.message);
                assert_eq!(res.message, "done:3");
            }
            other => panic!("expected Task reply, got {other:?}"),
        }
        assert!(events
            .iter()
            .any(|e| matches!(e, LiveEvent::Log { message, .. } if message == "tag=alpha")));
        assert!(events
            .iter()
            .any(|e| matches!(e, LiveEvent::Var { key, value, .. } if key == "loops" && value == &json!(3))));
        assert!(data_dir.join("kv.sqlite3").is_file());
    }

    #[test]
    fn live_event_forwarding_pause_resume_and_cancel_work_for_lua_and_reject_native_pause() {
        // 原生插件暂停返回可读错误
        let _native_guard = ActiveRunGuard::register("native-run-1", ActiveControl::Native);
        assert!(pause_run("native-run-1", true)
            .unwrap_err()
            .contains("不支持暂停"));
        drop(_native_guard);

        let dir = tempfile::tempdir().unwrap();
        let pack_dir = dir.path().join("pack");
        write_lua_demo_pack(
            &pack_dir,
            r#"
function run()
    om.task.log("info", "started")
    om.task.watch("state", "running", "状态")
    for i = 1, 200 do
        om.task.sleep(25)
    end
    return { success = true, message = "finished" }
end
"#,
        );

        let mut proc = LuaProcess::spawn_in_process(&pack_dir).unwrap();
        let ctx = LuaContext {
            pack_dir: pack_dir.to_string_lossy().into_owned(),
            data_dir: None,
            runtime_paths: HashMap::new(),
            prefs: LuaPrefs::default(),
            workspace: json!({}),
            run_id: Some("lua-run-pause".into()),
            last_scope: None,
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_driver = Arc::clone(&cancel);
        let events = Arc::new(Mutex::new(Vec::<LiveEvent>::new()));
        let events_sink = Arc::clone(&events);
        let (started_tx, started_rx) = mpsc::channel::<()>();

        let driver = std::thread::spawn(move || {
            started_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(40));
            pause_run("lua-run-pause", true).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(60));
            pause_run("lua-run-pause", false).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(40));
            cancel_driver.store(true, Ordering::Release);
        });

        let mut guard: Option<ActiveRunGuard> = None;
        let reply = proc
            .call(
                "lua-demo",
                ctx,
                LuaAction::Run {
                    task_id: "demo-counter".into(),
                    config: json!({ "loops": 1 }),
                    launch_on_demand: false,
                    preview_enabled: false,
                },
                Some(&cancel),
                |req_id, input| {
                    guard = Some(ActiveRunGuard::register(
                        "lua-run-pause",
                        ActiveControl::Lua { req_id, input },
                    ));
                    let _ = started_tx.send(());
                },
                |_| {},
                |ev| {
                    events_sink.lock().unwrap().push(ev);
                },
            )
            .unwrap();
        drop(guard);
        driver.join().unwrap();

        // 取消后任务返回失败/取消
        match reply {
            Ok(LuaReply::Task(res)) => assert!(!res.success),
            Err(_) => {}
            Ok(other) => panic!("unexpected reply: {other:?}"),
        }

        let captured = events.lock().unwrap();
        assert!(captured
            .iter()
            .any(|e| matches!(e, LiveEvent::Log { message, .. } if message == "started")));
        assert!(captured
            .iter()
            .any(|e| matches!(e, LiveEvent::Var { key, .. } if key == "state")));
        assert!(captured
            .iter()
            .any(|e| matches!(e, LiveEvent::Paused { paused: true })));
        assert!(captured
            .iter()
            .any(|e| matches!(e, LiveEvent::Paused { paused: false })));
    }
}
