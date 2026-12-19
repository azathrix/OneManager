//! Lua 5.4 插件运行时：沙箱执行、任务调度、`migrate_config` 与 `resolve_launch_args` 钩子。

mod api;
mod sandbox;

pub use api::{EventSink, LuaFrame, NoopSink};
pub use sandbox::HOOK_INSTRUCTION_INTERVAL;

use crate::{
    capture::CaptureBackend,
    control::ExecutionControl,
    error::{EngineError, EngineResult, ErrorKind},
    input::{InputBackend, KeyMap},
    package::{ClientSpec, LoadedPackage},
    protocol::{MigrateTarget, TaskResult},
    storage::PluginStorage,
    target::WindowTarget,
    vision::{
        CompositeOcrRecognizer, ModelRuntime, OcrRecognizer, OrtModelRuntime,
        PureRustTemplateMatcher,
    },
};
use api::{install_om_api, RuntimeState};
use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use mlua::{Function, Lua, LuaSerdeExt, Table, Value};
use sandbox::{create_sandbox, extract_engine_error};
use serde_json::Value as JsonValue;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

/// 启动参数钩子允许读取的单文件最大字节数（4 MiB）。
const LAUNCH_HOOK_MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Win32 客户端绑定配置，供 `om.window.ensure_ready()` 在运行期解析或按需启动窗口。
#[derive(Clone, Debug)]
pub struct Win32ClientConfig {
    pub client: ClientSpec,
    pub configured_path: Option<PathBuf>,
    pub launch_on_demand: bool,
    pub pack_root: Option<PathBuf>,
    pub allow_self_pid: bool,
}

/// 执行单个 Lua 任务或内联脚本所需的运行时依赖集合。
pub struct LuaRunRequest {
    pub task_id: String,
    pub config: JsonValue,
    pub settings: JsonValue,
    pub run_id: Option<String>,
    pub last_scope: Option<JsonValue>,
    pub scripts_dir: Option<PathBuf>,
    pub assets_dir: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
    pub runtime_paths: HashMap<String, String>,
    pub ocr: Option<Arc<dyn OcrRecognizer>>,
    pub model_runtime: Option<Arc<dyn ModelRuntime>>,
    pub storage: PluginStorage,
    pub target: Option<WindowTarget>,
    pub win32_client: Option<Win32ClientConfig>,
    pub capture: Box<dyn CaptureBackend>,
    pub input: Arc<dyn InputBackend>,
    pub keymap: KeyMap,
    pub control: ExecutionControl,
    pub preview_enabled: Arc<AtomicBool>,
    pub sink: Arc<dyn EventSink>,
    /// 任务清单中声明的 `retryable` 标志；若执行过程中触发 `mark_unknown` 或 `UnknownOutcome`，最终会被强制置为 false。
    pub declared_retryable: bool,
    /// 显式测试模式标志（取代插件层以 `step_timeout_ms < 5000` 暗中猜测试模式）。
    pub is_test_mode: bool,
    /// 可选的同轮跨任务内存会话存储（供 `om.session` 在同一 `run_id` 内共享状态）。
    pub session_store: Option<Arc<Mutex<HashMap<String, JsonValue>>>>,
}

/// 在沙箱中执行内联 Lua 代码片段（供集成测试或快速脚本运行）。
pub fn run_inline_script(source: &str, req: LuaRunRequest) -> EngineResult<TaskResult> {
    let declared_retryable = req.declared_retryable;
    let control = req.control.clone();
    let (lua, state) = setup_vm(req)?;
    let exec = lua.load(source).set_name("=inline").eval::<Value>();
    finalize_task_result(&lua, &state, &control, declared_retryable, exec)
}

/// 加载插件包入口脚本并执行指定 `task_id`。
pub fn run_package_task(pkg: &LoadedPackage, mut req: LuaRunRequest) -> EngineResult<TaskResult> {
    let entry_path = pkg.entry_path()?;
    let source = fs::read_to_string(&entry_path)
        .map_err(|e| EngineError::failed(format!("读取插件入口脚本失败：{e}")))?;

    if req.scripts_dir.is_none() {
        let scripts = pkg.root_dir.join("scripts");
        if scripts.is_dir() {
            req.scripts_dir = Some(scripts);
        }
    }
    if req.assets_dir.is_none() {
        let assets = pkg.root_dir.join("assets");
        if assets.is_dir() {
            req.assets_dir = Some(assets);
        }
    }

    let task_id = req.task_id.clone();
    let config = req.config.clone();
    let manifest_entry_task_id = pkg.manifest.task_id.clone();
    let declared_retryable = req.declared_retryable;
    let control = req.control.clone();

    let (lua, state) = setup_vm(req)?;
    let chunk_name = format!("@{}", pkg.manifest.entry);
    let module_res = lua.load(&source).set_name(&chunk_name).eval::<Value>();
    let module = match module_res {
        Ok(v) => v,
        Err(err) => {
            return finalize_task_result(&lua, &state, &control, declared_retryable, Err(err));
        }
    };

    let exec = dispatch_task_entry(&lua, &module, &task_id, &manifest_entry_task_id, &config);
    finalize_task_result(&lua, &state, &control, declared_retryable, exec)
}

/// 调用插件包导出的 `migrate_config(old_ver, kind, data)` 进行配置迁移。
pub fn run_migrate_config(
    pkg: &LoadedPackage,
    from_version: u32,
    target_kind: MigrateTarget,
    data: &JsonValue,
    control: ExecutionControl,
) -> EngineResult<JsonValue> {
    let entry_path = pkg.entry_path()?;
    let source = fs::read_to_string(&entry_path)
        .map_err(|e| EngineError::failed(format!("读取插件入口脚本失败：{e}")))?;
    let scripts_dir = pkg.root_dir.join("scripts");
    let lua = create_sandbox(scripts_dir.is_dir().then_some(scripts_dir.as_path()), control)?;
    let chunk_name = format!("@{}", pkg.manifest.entry);
    let module: Value = lua
        .load(&source)
        .set_name(&chunk_name)
        .eval()
        .map_err(|e| extract_engine_error(&e))?;

    let func = find_exported_fn(&lua, &module, "migrate_config").ok_or_else(|| {
        EngineError::not_implemented("插件未导出 migrate_config(old_ver, kind, data)")
    })?;
    let lua_data = lua
        .to_value(data)
        .map_err(|e| EngineError::validation(format!("迁移输入数据无法转换：{e}")))?;
    let migrated: Value = func
        .call((from_version, target_kind.as_str(), lua_data))
        .map_err(|e| extract_engine_error(&e))?;
    lua.from_value(migrated)
        .map_err(|e| EngineError::validation(format!("迁移结果不是合法 JSON：{e}")))
}

/// 调用插件包导出的 `resolve_launch_args(install_dir, fs)` 获取启动参数。
///
/// 传入极简只读 `fs` 表（`read_text` / `read_base64_xor`），仅允许读取 `install_dir`
/// 或其直接父目录内的普通文件，单文件上限 4 MiB。
pub fn run_resolve_launch_args(
    pkg: &LoadedPackage,
    install_dir: &str,
    control: ExecutionControl,
) -> EngineResult<Vec<String>> {
    let entry_path = pkg.entry_path()?;
    let source = fs::read_to_string(&entry_path)
        .map_err(|e| EngineError::failed(format!("读取插件入口脚本失败：{e}")))?;
    let scripts_dir = pkg.root_dir.join("scripts");
    let lua = create_sandbox(scripts_dir.is_dir().then_some(scripts_dir.as_path()), control)?;
    let chunk_name = format!("@{}", pkg.manifest.entry);
    let module: Value = lua
        .load(&source)
        .set_name(&chunk_name)
        .eval()
        .map_err(|e| extract_engine_error(&e))?;

    let Some(func) = find_exported_fn(&lua, &module, "resolve_launch_args") else {
        return Ok(Vec::new());
    };
    let fs_table = build_launch_hook_fs(&lua, Path::new(install_dir))?;
    let args: Vec<String> = func
        .call((install_dir, fs_table))
        .map_err(|e| extract_engine_error(&e))?;
    Ok(args)
}

fn build_launch_hook_fs(lua: &Lua, install_dir: &Path) -> EngineResult<Table> {
    let tbl = lua
        .create_table()
        .map_err(|e| EngineError::failed(format!("创建启动钩子只读 fs 表失败：{e}")))?;

    let base_dir = Arc::new(install_dir.to_path_buf());

    {
        let dir = Arc::clone(&base_dir);
        let read_text = lua
            .create_function(move |_, rel_path: String| {
                let Some(data) = read_hook_file_bytes(&dir, &rel_path) else {
                    return Ok(None::<String>);
                };
                let stripped = data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data);
                Ok(std::str::from_utf8(stripped).ok().map(str::to_string))
            })
            .map_err(|e| EngineError::failed(format!("绑定 fs.read_text 失败：{e}")))?;
        tbl.set("read_text", read_text)
            .map_err(|e| EngineError::failed(format!("注册 fs.read_text 失败：{e}")))?;
    }

    {
        let dir = Arc::clone(&base_dir);
        let read_base64_xor = lua
            .create_function(move |_, (rel_path, xor_byte): (String, u8)| {
                let Some(data) = read_hook_file_bytes(&dir, &rel_path) else {
                    return Ok(None::<String>);
                };
                let compact: Vec<u8> = data
                    .into_iter()
                    .filter(|b| !b.is_ascii_whitespace())
                    .collect();
                let Ok(mut decoded) = BASE64_STANDARD.decode(&compact) else {
                    return Ok(None::<String>);
                };
                for byte in &mut decoded {
                    *byte ^= xor_byte;
                }
                let stripped = decoded.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&decoded);
                Ok(std::str::from_utf8(stripped).ok().map(str::to_string))
            })
            .map_err(|e| EngineError::failed(format!("绑定 fs.read_base64_xor 失败：{e}")))?;
        tbl.set("read_base64_xor", read_base64_xor)
            .map_err(|e| EngineError::failed(format!("注册 fs.read_base64_xor 失败：{e}")))?;
    }

    Ok(tbl)
}

fn read_hook_file_bytes(install_dir: &Path, rel_path: &str) -> Option<Vec<u8>> {
    let trimmed = rel_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    let rel = Path::new(trimmed);
    if rel.is_absolute() {
        return None;
    }

    let canonical_install = fs::canonicalize(install_dir).ok()?;
    let allowed_root = canonical_install
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| canonical_install.clone());

    let canonical_target = fs::canonicalize(canonical_install.join(rel)).ok()?;
    if !hook_path_within_root(&canonical_target, &allowed_root) {
        return None;
    }

    let file = File::open(&canonical_target).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }

    let mut data = Vec::new();
    file.take(LAUNCH_HOOK_MAX_FILE_BYTES + 1)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() as u64 > LAUNCH_HOOK_MAX_FILE_BYTES {
        return None;
    }
    Some(data)
}

fn hook_path_within_root(path: &Path, root: &Path) -> bool {
    let mut path_comps = path.components();
    for root_comp in root.components() {
        let Some(path_comp) = path_comps.next() else {
            return false;
        };
        if !path_comp
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&root_comp.as_os_str().to_string_lossy())
        {
            return false;
        }
    }
    true
}

fn setup_vm(req: LuaRunRequest) -> EngineResult<(Lua, Arc<RuntimeState>)> {
    let lua = create_sandbox(req.scripts_dir.as_deref(), req.control.clone())?;
    let ocr: Arc<dyn OcrRecognizer> = req
        .ocr
        .unwrap_or_else(|| Arc::new(CompositeOcrRecognizer::from_runtime_paths(&req.runtime_paths)));
    let model_runtime: Arc<dyn ModelRuntime> = req.model_runtime.unwrap_or_else(|| {
        Arc::new(OrtModelRuntime::from_paths(
            &req.runtime_paths,
            req.assets_dir.as_deref(),
        ))
    });
    let state = Arc::new(RuntimeState {
        task_id: req.task_id,
        config: req.config,
        settings: req.settings,
        run_id: req.run_id,
        last_scope: req.last_scope,
        assets_dir: req.assets_dir,
        data_dir: req.data_dir,
        control: req.control,
        preview_enabled: req.preview_enabled,
        sink: req.sink,
        storage: req.storage,
        target: Mutex::new(req.target),
        win32_client: req.win32_client,
        capture: Mutex::new(req.capture),
        input: req.input,
        keymap: Mutex::new(req.keymap),
        current_step: Mutex::new(None),
        unknown_occurred: AtomicBool::new(false),
        last_preview: Mutex::new(None),
        feature_catalog: Mutex::new(None),
        template_cache: Mutex::new(HashMap::new()),
        matcher: PureRustTemplateMatcher::new(),
        ocr,
        model_runtime,
        started_at: std::time::Instant::now(),
        is_test_mode: req.is_test_mode,
        session_store: req
            .session_store
            .unwrap_or_else(|| Arc::new(Mutex::new(HashMap::new()))),
        held_set: Mutex::new(api::HeldSet::default()),
        active_overlays: Mutex::new(Vec::new()),
    });
    install_om_api(&lua, Arc::clone(&state))?;
    Ok((lua, state))
}

fn dispatch_task_entry(
    lua: &Lua,
    module: &Value,
    task_id: &str,
    manifest_entry_task_id: &str,
    config: &JsonValue,
) -> mlua::Result<Value> {
    let lua_cfg = lua.to_value(config)?;

    // 1. 模块表 `tasks[task_id](config)`
    if let Value::Table(tbl) = module {
        if let Ok(Value::Table(tasks)) = tbl.get::<Value>("tasks") {
            if let Ok(Value::Function(func)) = tasks.get::<Value>(task_id) {
                return func.call(lua_cfg);
            }
            // 若调用的是入口 task_id 且 config.tasks 指定了子任务序列，按顺序执行。
            if task_id == manifest_entry_task_id {
                if let Some(list) = config.get("tasks").and_then(JsonValue::as_array) {
                    let options = config.get("options").and_then(JsonValue::as_object);
                    for item in list {
                        if let Some(sub_id) = item.as_str() {
                            if let Ok(Value::Function(func)) = tasks.get::<Value>(sub_id) {
                                let sub_cfg = options
                                    .and_then(|m| m.get(sub_id))
                                    .cloned()
                                    .unwrap_or_else(|| JsonValue::Object(Default::default()));
                                let _: Value = func.call(lua.to_value(&sub_cfg)?)?;
                            }
                        }
                    }
                    return Ok(Value::Nil);
                }
            }
        }
        // 2. 模块表 `run(task_id, config)`
        if let Ok(Value::Function(run_fn)) = tbl.get::<Value>("run") {
            return run_fn.call((task_id, lua_cfg));
        }
    }

    // 3. 全局 `run(task_id, config)`
    if let Ok(Value::Function(run_fn)) = lua.globals().get::<Value>("run") {
        return run_fn.call((task_id, lua_cfg));
    }

    Err(mlua::Error::external(EngineError::validation(format!(
        "插件入口脚本未导出任务 '{task_id}' 或 run(task_id, config) 函数"
    ))))
}

fn find_exported_fn(lua: &Lua, module: &Value, name: &str) -> Option<Function> {
    if let Value::Table(tbl) = module {
        if let Ok(Value::Function(f)) = tbl.get::<Value>(name) {
            return Some(f);
        }
    }
    if let Ok(Value::Function(f)) = lua.globals().get::<Value>(name) {
        return Some(f);
    }
    None
}

fn finalize_task_result(
    _lua: &Lua,
    state: &RuntimeState,
    control: &ExecutionControl,
    declared_retryable: bool,
    exec: mlua::Result<Value>,
) -> EngineResult<TaskResult> {
    // 结束时无条件释放所有尚未抬起的按键/鼠标按钮，并关闭采集会话。
    state.release_all_held();
    if let Ok(mut cap) = state.capture.lock() {
        cap.close();
    }

    let unknown = state.unknown_occurred.load(Ordering::Acquire);
    let cancelled = control.is_cancelled();

    if cancelled {
        return Ok(TaskResult {
            success: false,
            retryable: false,
            message: "任务已取消".to_string(),
        });
    }

    match exec {
        Ok(Value::Table(tbl)) => {
            let success = tbl.get::<Option<bool>>("success").ok().flatten().unwrap_or(true);
            let message = tbl
                .get::<Option<String>>("message")
                .ok()
                .flatten()
                .unwrap_or_default();
            let requested_retryable = tbl
                .get::<Option<bool>>("retryable")
                .ok()
                .flatten()
                .unwrap_or(true);
            let retryable = !success && declared_retryable && !unknown && requested_retryable;
            Ok(TaskResult {
                success,
                retryable,
                message,
            })
        }
        Ok(Value::String(s)) => Ok(TaskResult {
            success: true,
            retryable: false,
            message: s.to_str().map(|v| v.to_string()).unwrap_or_default(),
        }),
        Ok(_) => Ok(TaskResult {
            success: true,
            retryable: false,
            message: if unknown {
                "任务已结束，但包含结果未知步骤".to_string()
            } else {
                String::new()
            },
        }),
        Err(err) => {
            let engine_err = extract_engine_error(&err);
            let is_unknown = unknown || engine_err.kind == ErrorKind::UnknownOutcome;
            let is_cancelled = cancelled || engine_err.kind == ErrorKind::Cancelled;
            let retryable = declared_retryable && !is_unknown && !is_cancelled;
            Ok(TaskResult {
                success: false,
                retryable,
                message: engine_err.message,
            })
        }
    }
}
