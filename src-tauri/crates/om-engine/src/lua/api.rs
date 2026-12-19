//! `om.*` Lua API 绑定：task / window / input / asset / storage / event / vision。

use super::{
    run_resolve_launch_args,
    sandbox::{extract_engine_error, to_lua_err, value_error_kind},
    Win32ClientConfig,
};
use crate::{
    capture::CaptureBackend,
    client::{
        find_client_window_with_options, launch_client_if_needed_with_options,
        request_close_window, resolve_launch_executable,
    },
    control::{ExecutionControl, POLL_INTERVAL},
    error::{EngineError, EngineResult, ErrorKind},
    frame::{now_ms, ColorRange, Frame},
    geometry::{NormPoint, NormRect},
    input::{Held, HeldInputGuard, InputBackend, KeyMap, MouseButton},
    package::{validate_safe_rel_path, FeatureCatalog, LoadedPackage},
    protocol::{LiveEvent, OverlayBox, Progress, StepStatus},
    storage::PluginStorage,
    target::WindowTarget,
    vision::{
        self, DetectOptions, ModelRuntime, OcrOptions, OcrRecognizer, PureRustTemplateMatcher,
        TemplateImage,
    },
};
use mlua::{
    AnyUserData, Function, Lua, LuaSerdeExt, MetaMethod, MultiValue, Table, UserData,
    UserDataFields, UserDataMethods, Value,
};
use serde_json::Value as JsonValue;
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

/// 预览帧最小推送间隔（5 fps），避免占满 IPC 带宽。
const PREVIEW_MIN_INTERVAL: Duration = Duration::from_millis(200);
const PREVIEW_MAX_WIDTH: u32 = 960;
const PREVIEW_JPEG_QUALITY: u8 = 72;

/// 实时进度与监视事件的输出通道。
pub trait EventSink: Send + Sync {
    fn progress(&self, progress: Progress);
    fn event(&self, event: LiveEvent);
}

/// 空输出通道（供不需要监听事件的调用方或单元测试使用）。
pub struct NoopSink;

impl EventSink for NoopSink {
    fn progress(&self, _progress: Progress) {}
    fn event(&self, _event: LiveEvent) {}
}

/// Lua 运行时共享状态，由 `om.*` 各子模块共同持有。
pub(crate) struct RuntimeState {
    pub task_id: String,
    pub config: JsonValue,
    pub settings: JsonValue,
    pub run_id: Option<String>,
    pub last_scope: Option<JsonValue>,
    pub assets_dir: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
    pub control: ExecutionControl,
    pub preview_enabled: Arc<AtomicBool>,
    pub sink: Arc<dyn EventSink>,
    pub storage: PluginStorage,
    pub target: Mutex<Option<WindowTarget>>,
    pub win32_client: Option<Win32ClientConfig>,
    pub capture: Mutex<Box<dyn CaptureBackend>>,
    pub input: Arc<dyn InputBackend>,
    pub keymap: Mutex<KeyMap>,
    pub current_step: Mutex<Option<String>>,
    pub unknown_occurred: AtomicBool,
    pub last_preview: Mutex<Option<Instant>>,
    pub feature_catalog: Mutex<Option<FeatureCatalog>>,
    pub template_cache: Mutex<HashMap<String, Arc<TemplateImage>>>,
    pub matcher: PureRustTemplateMatcher,
    pub ocr: Arc<dyn OcrRecognizer>,
    pub model_runtime: Arc<dyn ModelRuntime>,
}

impl RuntimeState {
    pub fn require_target(&self) -> EngineResult<WindowTarget> {
        self.target
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| {
                EngineError::window_lost("目标窗口未就绪，请先调用 om.window.ensure_ready()")
            })
    }

    pub fn resolve_or_bind_target(&self) -> EngineResult<WindowTarget> {
        if let Some(existing) = self
            .target
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            if existing.check().is_ok() {
                return Ok(existing);
            }
            if self.win32_client.is_none() {
                existing.check()?;
            }
        }

        let Some(cfg) = &self.win32_client else {
            return Err(EngineError::window_lost("目标窗口未就绪"));
        };

        let target = if cfg.launch_on_demand {
            match find_client_window_with_options(
                &cfg.client,
                cfg.configured_path.as_deref(),
                cfg.allow_self_pid,
            ) {
                Ok(found) => found,
                Err(err)
                    if err.kind == ErrorKind::WindowLost
                        && err.message == "未检测到已打开的目标窗口" =>
                {
                    let configured = cfg.configured_path.as_deref().ok_or_else(|| {
                        EngineError::validation("未配置客户端路径，无法按需启动")
                    })?;
                    let extra_args = if cfg.client.launch.allow_lua_args_hook {
                        if let Some(pack_root) = cfg.pack_root.as_deref() {
                            let pkg = LoadedPackage::from_dir(pack_root)?;
                            let launch_exe = resolve_launch_executable(&cfg.client, configured)?;
                            let install_dir = launch_exe
                                .parent()
                                .unwrap_or(&launch_exe)
                                .to_string_lossy()
                                .into_owned();
                            run_resolve_launch_args(&pkg, &install_dir, self.control.clone())?
                        } else {
                            Vec::new()
                        }
                    } else {
                        Vec::new()
                    };
                    launch_client_if_needed_with_options(
                        &cfg.client,
                        configured,
                        &extra_args,
                        &self.control,
                        cfg.allow_self_pid,
                    )?
                }
                Err(err) => return Err(err),
            }
        } else {
            find_client_window_with_options(
                &cfg.client,
                cfg.configured_path.as_deref(),
                cfg.allow_self_pid,
            )?
        };

        *self.target.lock().unwrap_or_else(|e| e.into_inner()) = Some(target.clone());
        Ok(target)
    }

    pub fn load_feature_catalog(&self) -> EngineResult<FeatureCatalog> {
        let mut guard = self
            .feature_catalog
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = guard.as_ref() {
            return Ok(cached.clone());
        }
        let path = resolve_asset_path(&self.assets_dir, "features.json")?;
        let catalog = FeatureCatalog::load_from_file(&path)?;
        *guard = Some(catalog.clone());
        Ok(catalog)
    }

    pub fn load_template_cached(
        &self,
        rel_path: &str,
        ref_w: u32,
        ref_h: u32,
    ) -> EngineResult<Arc<TemplateImage>> {
        let cache_key = format!("{rel_path}@{ref_w}x{ref_h}");
        {
            let guard = self
                .template_cache
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(tpl) = guard.get(&cache_key) {
                return Ok(Arc::clone(tpl));
            }
        }
        let path = resolve_asset_path(&self.assets_dir, rel_path)?;
        let tpl = Arc::new(TemplateImage::from_file_with_ref(&path, ref_w, ref_h)?);
        let mut guard = self
            .template_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.insert(cache_key, Arc::clone(&tpl));
        Ok(tpl)
    }
    pub fn emit_log(&self, level: &str, target: &str, message: impl Into<String>) {
        self.sink.event(LiveEvent::Log {
            ts_ms: now_ms() as i64,
            level: level.to_string(),
            target: target.to_string(),
            message: message.into(),
        });
    }

    pub fn maybe_emit_preview(&self, frame: &Frame) {
        if !self.preview_enabled.load(Ordering::Acquire) {
            return;
        }
        let mut last = self.last_preview.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if last.is_some_and(|prev| now.duration_since(prev) < PREVIEW_MIN_INTERVAL) {
            return;
        }
        *last = Some(now);
        drop(last);

        if let Ok((width, height, jpeg_base64)) =
            vision::encode_preview_jpeg(frame, PREVIEW_MAX_WIDTH, PREVIEW_JPEG_QUALITY)
        {
            self.sink.event(LiveEvent::FramePreview {
                ts_ms: frame.timestamp_ms as i64,
                width,
                height,
                jpeg_base64,
                overlays: Vec::new(),
            });
        }
    }
}

/// 暴露给 Lua 的画面帧 UserData，支持 `frame:close()` 与 Lua 5.4 `<close>`。
pub struct LuaFrame {
    inner: Mutex<Option<Frame>>,
}

impl LuaFrame {
    fn new(frame: Frame) -> Self {
        Self {
            inner: Mutex::new(Some(frame)),
        }
    }

    fn close(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        *guard = None;
    }

    fn with_frame<R>(&self, f: impl FnOnce(&Frame) -> EngineResult<R>) -> EngineResult<R> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let frame = guard
            .as_ref()
            .ok_or_else(|| EngineError::validation("画面帧已关闭，不能继续访问"))?;
        f(frame)
    }
}

impl UserData for LuaFrame {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("width", |_, this| {
            this.with_frame(|f| Ok(f.width)).map_err(to_lua_err)
        });
        fields.add_field_method_get("height", |_, this| {
            this.with_frame(|f| Ok(f.height)).map_err(to_lua_err)
        });
        fields.add_field_method_get("frame_id", |_, this| {
            this.with_frame(|f| Ok(f.frame_id)).map_err(to_lua_err)
        });
        fields.add_field_method_get("timestamp_ms", |_, this| {
            this.with_frame(|f| Ok(f.timestamp_ms)).map_err(to_lua_err)
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("close", |_, this, ()| {
            this.close();
            Ok(())
        });
        methods.add_meta_method(MetaMethod::Close, |_, this, _: Value| {
            this.close();
            Ok(())
        });
    }
}

/// 将完整 `om` 命名空间挂载到 Lua 全局环境。
pub(crate) fn install_om_api(lua: &Lua, state: Arc<RuntimeState>) -> EngineResult<()> {
    let om = lua
        .create_table()
        .map_err(|e| EngineError::failed(format!("创建 om 表失败：{e}")))?;

    om.set(
        "error_kind",
        lua.create_function(|_, val: Value| Ok(value_error_kind(&val)))
            .map_err(|e| EngineError::failed(format!("绑定 om.error_kind 失败：{e}")))?,
    )
    .map_err(|e| EngineError::failed(format!("注册 om.error_kind 失败：{e}")))?;

    om.set("task", build_task_table(lua, Arc::clone(&state))?)
        .map_err(|e| EngineError::failed(format!("注册 om.task 失败：{e}")))?;
    om.set("window", build_window_table(lua, Arc::clone(&state))?)
        .map_err(|e| EngineError::failed(format!("注册 om.window 失败：{e}")))?;
    om.set("input", build_input_table(lua, Arc::clone(&state))?)
        .map_err(|e| EngineError::failed(format!("注册 om.input 失败：{e}")))?;
    om.set("asset", build_asset_table(lua, Arc::clone(&state))?)
        .map_err(|e| EngineError::failed(format!("注册 om.asset 失败：{e}")))?;
    om.set("storage", build_storage_table(lua, Arc::clone(&state))?)
        .map_err(|e| EngineError::failed(format!("注册 om.storage 失败：{e}")))?;
    om.set("event", build_event_table(lua, Arc::clone(&state))?)
        .map_err(|e| EngineError::failed(format!("注册 om.event 失败：{e}")))?;
    om.set("vision", build_vision_table(lua, state)?)
        .map_err(|e| EngineError::failed(format!("注册 om.vision 失败：{e}")))?;

    lua.globals()
        .set("om", om)
        .map_err(|e| EngineError::failed(format!("挂载全局 om 失败：{e}")))?;
    Ok(())
}

fn build_task_table(lua: &Lua, state: Arc<RuntimeState>) -> EngineResult<Table> {
    let tbl = lua
        .create_table()
        .map_err(|e| EngineError::failed(format!("创建 om.task 失败：{e}")))?;

    // id()
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "id", move |_, ()| {
            st.control.check().map_err(to_lua_err)?;
            Ok(st.task_id.clone())
        })?;
    }

    // step_id()
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "step_id", move |_, ()| {
            st.control.check().map_err(to_lua_err)?;
            let step = st.current_step.lock().unwrap_or_else(|e| e.into_inner());
            Ok(step.clone())
        })?;
    }

    // config()
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "config", move |lua, ()| {
            st.control.check().map_err(to_lua_err)?;
            lua.to_value(&st.config)
        })?;
    }

    // settings()
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "settings", move |lua, ()| {
            st.control.check().map_err(to_lua_err)?;
            lua.to_value(&st.settings)
        })?;
    }

    // scope() -> { run_id, last } | nil
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "scope", move |lua, ()| {
            st.control.check().map_err(to_lua_err)?;
            if st.run_id.is_none() && st.last_scope.is_none() {
                return Ok(Value::Nil);
            }
            let scope = lua.create_table()?;
            if let Some(run_id) = &st.run_id {
                scope.set("run_id", run_id.as_str())?;
            }
            if let Some(last) = &st.last_scope {
                scope.set("last", lua.to_value(last)?)?;
            }
            Ok(Value::Table(scope))
        })?;
    }

    // log(level, msg)
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "log", move |_, (level, msg): (String, String)| {
            st.control.check().map_err(to_lua_err)?;
            let target = st
                .current_step
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .unwrap_or_else(|| st.task_id.clone());
            st.emit_log(&level, &target, msg);
            Ok(())
        })?;
    }

    // progress(msg)
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "progress", move |_, msg: String| {
            st.control.check().map_err(to_lua_err)?;
            st.sink.progress(Progress::Message(msg));
            Ok(())
        })?;
    }

    // watch(key, value, label?)
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "watch",
            move |lua, (key, value, label): (String, Value, Option<String>)| {
                st.control.check().map_err(to_lua_err)?;
                let json: JsonValue = lua
                    .from_value(value)
                    .map_err(|e| to_lua_err(EngineError::validation(format!("watch 值无法序列化：{e}"))))?;
                st.sink.event(LiveEvent::Var {
                    key,
                    value: json,
                    label,
                });
                Ok(())
            },
        )?;
    }

    // step_begin(id, msg?)
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "step_begin",
            move |_, (id, msg): (String, Option<String>)| {
                st.control.check().map_err(to_lua_err)?;
                *st.current_step.lock().unwrap_or_else(|e| e.into_inner()) = Some(id.clone());
                st.sink.progress(Progress::Step {
                    id,
                    status: StepStatus::Running,
                    message: msg.unwrap_or_default(),
                });
                Ok(())
            },
        )?;
    }

    // step_end(id, status, msg?)
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "step_end",
            move |_, (id, status_str, msg): (String, String, Option<String>)| {
                st.control.check().map_err(to_lua_err)?;
                let status = StepStatus::parse(&status_str).ok_or_else(|| {
                    to_lua_err(EngineError::validation(format!("未知步骤状态：{status_str}")))
                })?;
                if status == StepStatus::Unknown {
                    st.unknown_occurred.store(true, Ordering::Release);
                }
                let mut cur = st.current_step.lock().unwrap_or_else(|e| e.into_inner());
                if cur.as_deref() == Some(id.as_str()) {
                    *cur = None;
                }
                drop(cur);
                st.sink.progress(Progress::Step {
                    id,
                    status,
                    message: msg.unwrap_or_default(),
                });
                Ok(())
            },
        )?;
    }

    // step(id, fn)
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "step", move |_, (id, func): (String, Function)| {
            st.control.check().map_err(to_lua_err)?;
            let prev = {
                let mut cur = st.current_step.lock().unwrap_or_else(|e| e.into_inner());
                cur.replace(id.clone())
            };
            st.sink.progress(Progress::Step {
                id: id.clone(),
                status: StepStatus::Running,
                message: String::new(),
            });

            let result: mlua::Result<Value> = func.call(());

            *st.current_step.lock().unwrap_or_else(|e| e.into_inner()) = prev;

            match result {
                Ok(val) => {
                    let is_skipped = matches!(&val, Value::String(s) if s.to_str().ok().as_deref() == Some("skipped"));
                    let status = if is_skipped {
                        StepStatus::Skipped
                    } else if st.control.is_cancelled() {
                        StepStatus::Cancelled
                    } else {
                        StepStatus::Success
                    };
                    st.sink.progress(Progress::Step {
                        id,
                        status,
                        message: String::new(),
                    });
                    if st.control.is_cancelled() {
                        return Err(to_lua_err(EngineError::cancelled()));
                    }
                    Ok(val)
                }
                Err(err) => {
                    let engine_err = extract_engine_error(&err);
                    let status = match engine_err.kind {
                        ErrorKind::Cancelled => StepStatus::Cancelled,
                        ErrorKind::UnknownOutcome => {
                            st.unknown_occurred.store(true, Ordering::Release);
                            StepStatus::Unknown
                        }
                        _ => {
                            if st.control.is_cancelled() {
                                StepStatus::Cancelled
                            } else {
                                StepStatus::Failed
                            }
                        }
                    };
                    st.sink.progress(Progress::Step {
                        id,
                        status,
                        message: engine_err.message,
                    });
                    Err(err)
                }
            }
        })?;
    }

    // mark_unknown(msg?)
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "mark_unknown", move |_, msg: Option<String>| {
            st.control.check().map_err(to_lua_err)?;
            st.unknown_occurred.store(true, Ordering::Release);
            let message = msg.unwrap_or_else(|| "执行结果未知，禁止自动重放".to_string());
            let step = st
                .current_step
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(id) = step {
                st.sink.progress(Progress::Step {
                    id,
                    status: StepStatus::Unknown,
                    message: message.clone(),
                });
            }
            st.emit_log("warn", &st.task_id, message);
            Ok(())
        })?;
    }

    // is_cancelled()
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "is_cancelled", move |_, ()| {
            Ok(st.control.is_cancelled())
        })?;
    }

    // check_cancelled()
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "check_cancelled", move |_, ()| {
            st.control.check().map_err(to_lua_err)
        })?;
    }

    // sleep(ms)
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "sleep", move |_, ms: f64| {
            if !ms.is_finite() || ms < 0.0 {
                return Err(to_lua_err(EngineError::validation("sleep 时长必须为非负数")));
            }
            st.control
                .sleep(Duration::from_millis(ms.round() as u64))
                .map_err(to_lua_err)
        })?;
    }

    // wait_until(pred, opts?) -> (bool, any)
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "wait_until",
            move |_, (pred, opts): (Function, Option<Table>)| {
                st.control.check().map_err(to_lua_err)?;
                let timeout_ms: u64 = opts
                    .as_ref()
                    .and_then(|t| t.get::<Option<u64>>("timeout_ms").ok().flatten())
                    .unwrap_or(5_000);
                let interval_ms: u64 = opts
                    .as_ref()
                    .and_then(|t| t.get::<Option<u64>>("interval_ms").ok().flatten())
                    .unwrap_or(100)
                    .max(1);
                let stable_frames: u32 = opts
                    .as_ref()
                    .and_then(|t| t.get::<Option<u32>>("stable_frames").ok().flatten())
                    .unwrap_or(1)
                    .max(1);

                let deadline = Instant::now() + Duration::from_millis(timeout_ms);
                let mut consecutive = 0u32;
                loop {
                    st.control.check().map_err(to_lua_err)?;
                    let val: Value = pred.call(())?;
                    let truthy = !matches!(val, Value::Nil | Value::Boolean(false));
                    if truthy {
                        consecutive += 1;
                        if consecutive >= stable_frames {
                            return Ok((true, val));
                        }
                    } else {
                        consecutive = 0;
                    }
                    let now = Instant::now();
                    if now >= deadline {
                        return Ok((false, Value::Nil));
                    }
                    let wait = Duration::from_millis(interval_ms).min(deadline - now);
                    st.control.sleep(wait).map_err(to_lua_err)?;
                }
            },
        )?;
    }

    Ok(tbl)
}

fn build_window_table(lua: &Lua, state: Arc<RuntimeState>) -> EngineResult<Table> {
    let tbl = lua
        .create_table()
        .map_err(|e| EngineError::failed(format!("创建 om.window 失败：{e}")))?;

    // ensure_ready() -> { width, height, capture_backend, input_backend, can_input }
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "ensure_ready", move |lua, ()| {
            st.control.check().map_err(to_lua_err)?;
            let target = st.resolve_or_bind_target().map_err(to_lua_err)?;
            target.check().map_err(to_lua_err)?;
            let (width, height) = target.client_size().map_err(to_lua_err)?;
            let capture_id = {
                let mut cap = st.capture.lock().unwrap_or_else(|e| e.into_inner());
                cap.open(&target).map_err(to_lua_err)?;
                cap.id()
            };
            // 只读任务不应因无法后台输入而阻塞 ensure_ready；真实输入前在 om.input.* 中执行 preflight。
            let can_input = st.input.preflight(&target).is_ok();
            let out = lua.create_table()?;
            out.set("width", width)?;
            out.set("height", height)?;
            out.set("capture_backend", capture_id)?;
            out.set("input_backend", st.input.id())?;
            out.set("can_input", can_input)?;
            Ok(out)
        })?;
    }

    // client_size() -> { width, height }
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "client_size", move |lua, ()| {
            st.control.check().map_err(to_lua_err)?;
            let target = st.require_target().map_err(to_lua_err)?;
            let (width, height) = target.client_size().map_err(to_lua_err)?;
            let out = lua.create_table()?;
            out.set("width", width)?;
            out.set("height", height)?;
            Ok(out)
        })?;
    }

    // is_foreground() -> bool
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "is_foreground", move |_, ()| {
            st.control.check().map_err(to_lua_err)?;
            let target = st.require_target().map_err(to_lua_err)?;
            Ok(target.is_foreground())
        })?;
    }

    // capture() -> LuaFrame
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "capture", move |_, ()| {
            st.control.check().map_err(to_lua_err)?;
            let target = st.require_target().map_err(to_lua_err)?;
            let frame = {
                let mut cap = st.capture.lock().unwrap_or_else(|e| e.into_inner());
                cap.capture(&target).map_err(to_lua_err)?
            };
            st.maybe_emit_preview(&frame);
            Ok(LuaFrame::new(frame))
        })?;
    }

    // request_close() -> bool
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "request_close", move |_, ()| {
            st.control.check().map_err(to_lua_err)?;
            let target = st.require_target().map_err(to_lua_err)?;
            request_close_window(&target).map_err(to_lua_err)
        })?;
    }

    Ok(tbl)
}

fn build_input_table(lua: &Lua, state: Arc<RuntimeState>) -> EngineResult<Table> {
    let tbl = lua
        .create_table()
        .map_err(|e| EngineError::failed(format!("创建 om.input 失败：{e}")))?;

    // set_keymap(map)
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "set_keymap", move |_, map: Table| {
            st.control.check().map_err(to_lua_err)?;
            let mut km = st.keymap.lock().unwrap_or_else(|e| e.into_inner());
            for pair in map.pairs::<String, String>() {
                let (logical, key) = pair?;
                km.set_alias(&logical, &key).map_err(to_lua_err)?;
            }
            Ok(())
        })?;
    }

    // lock_target()
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "lock_target", move |_, ()| {
            st.control.check().map_err(to_lua_err)?;
            let target = st.require_target().map_err(to_lua_err)?;
            target.check().map_err(to_lua_err)?;
            st.input.preflight(&target).map_err(to_lua_err)
        })?;
    }

    // move(x, y, opts?)
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "move",
            move |_, (x, y, opts): (f64, f64, Option<Table>)| {
                st.control.check().map_err(to_lua_err)?;
                let pt = parse_point(x, y, opts.as_ref()).map_err(to_lua_err)?;
                let target = st.require_target().map_err(to_lua_err)?;
                st.input.preflight(&target).map_err(to_lua_err)?;
                st.input.mouse_move(&target, pt).map_err(to_lua_err)
            },
        )?;
    }

    // click(x, y, opts?)
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "click",
            move |_, (x, y, opts): (f64, f64, Option<Table>)| {
                st.control.check().map_err(to_lua_err)?;
                let pt = parse_point(x, y, opts.as_ref()).map_err(to_lua_err)?;
                let button = parse_button(opts.as_ref()).map_err(to_lua_err)?;
                let hold_ms = opts
                    .as_ref()
                    .and_then(|t| t.get::<Option<u64>>("hold_ms").ok().flatten())
                    .unwrap_or(20);
                let target = st.require_target().map_err(to_lua_err)?;
                st.input.preflight(&target).map_err(to_lua_err)?;
                let guard = HeldInputGuard::press(
                    st.input.as_ref(),
                    &target,
                    Held::Mouse(button, pt),
                )
                .map_err(to_lua_err)?;
                if hold_ms > 0 {
                    st.control
                        .sleep(Duration::from_millis(hold_ms))
                        .map_err(to_lua_err)?;
                }
                guard.release().map_err(to_lua_err)
            },
        )?;
    }

    // click_box(box, opts?)
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "click_box",
            move |_, (box_tbl, opts): (Table, Option<Table>)| {
                st.control.check().map_err(to_lua_err)?;
                let rect = parse_rect(&box_tbl).map_err(to_lua_err)?;
                let center = rect.center();
                let dx = opts
                    .as_ref()
                    .and_then(|t| t.get::<Option<f32>>("dx").ok().flatten())
                    .unwrap_or(0.0);
                let dy = opts
                    .as_ref()
                    .and_then(|t| t.get::<Option<f32>>("dy").ok().flatten())
                    .unwrap_or(0.0);
                let pt = NormPoint::new(center.x + dx, center.y + dy).map_err(to_lua_err)?;
                let button = parse_button(opts.as_ref()).map_err(to_lua_err)?;
                let hold_ms = opts
                    .as_ref()
                    .and_then(|t| t.get::<Option<u64>>("hold_ms").ok().flatten())
                    .unwrap_or(20);
                let target = st.require_target().map_err(to_lua_err)?;
                st.input.preflight(&target).map_err(to_lua_err)?;
                let guard = HeldInputGuard::press(
                    st.input.as_ref(),
                    &target,
                    Held::Mouse(button, pt),
                )
                .map_err(to_lua_err)?;
                if hold_ms > 0 {
                    st.control
                        .sleep(Duration::from_millis(hold_ms))
                        .map_err(to_lua_err)?;
                }
                guard.release().map_err(to_lua_err)
            },
        )?;
    }

    // scroll(x, y, detents, opts?)
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "scroll",
            move |_, (x, y, detents, opts): (f64, f64, i16, Option<Table>)| {
                st.control.check().map_err(to_lua_err)?;
                let pt = parse_point(x, y, opts.as_ref()).map_err(to_lua_err)?;
                let target = st.require_target().map_err(to_lua_err)?;
                st.input.preflight(&target).map_err(to_lua_err)?;
                st.input
                    .mouse_wheel(&target, pt, detents)
                    .map_err(to_lua_err)
            },
        )?;
    }

    // key_press(key, hold_ms?)
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "key_press",
            move |_, (key, hold_ms): (String, Option<u64>)| {
                st.control.check().map_err(to_lua_err)?;
                let vk = st
                    .keymap
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .resolve(&key)
                    .map_err(to_lua_err)?;
                let target = st.require_target().map_err(to_lua_err)?;
                st.input.preflight(&target).map_err(to_lua_err)?;
                let guard = HeldInputGuard::press(st.input.as_ref(), &target, Held::Key(vk))
                    .map_err(to_lua_err)?;
                let hold = hold_ms.unwrap_or(20);
                if hold > 0 {
                    st.control
                        .sleep(Duration::from_millis(hold))
                        .map_err(to_lua_err)?;
                }
                guard.release().map_err(to_lua_err)
            },
        )?;
    }

    // hold_key(key, ms, inspect_fn?)
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "hold_key",
            move |_, (key, ms, inspect): (String, f64, Option<Function>)| {
                st.control.check().map_err(to_lua_err)?;
                if !ms.is_finite() || ms < 0.0 {
                    return Err(to_lua_err(EngineError::validation("hold_key 时长必须为非负数")));
                }
                let vk = st
                    .keymap
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .resolve(&key)
                    .map_err(to_lua_err)?;
                let target = st.require_target().map_err(to_lua_err)?;
                st.input.preflight(&target).map_err(to_lua_err)?;
                let guard = HeldInputGuard::press(st.input.as_ref(), &target, Held::Key(vk))
                    .map_err(to_lua_err)?;
                hold_loop(&st.control, Duration::from_millis(ms.round() as u64), inspect)?;
                guard.release().map_err(to_lua_err)
            },
        )?;
    }

    // hold_mouse(x, y, ms, opts_or_inspect?, inspect_fn?)
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "hold_mouse", move |_, args: MultiValue| {
            st.control.check().map_err(to_lua_err)?;
            let mut iter = args.into_iter();
            let x = match iter.next() {
                Some(Value::Number(n)) => n,
                Some(Value::Integer(n)) => n as f64,
                _ => return Err(to_lua_err(EngineError::validation("hold_mouse 缺少横坐标 x"))),
            };
            let y = match iter.next() {
                Some(Value::Number(n)) => n,
                Some(Value::Integer(n)) => n as f64,
                _ => return Err(to_lua_err(EngineError::validation("hold_mouse 缺少纵坐标 y"))),
            };
            let ms = match iter.next() {
                Some(Value::Number(n)) if n.is_finite() && n >= 0.0 => n,
                Some(Value::Integer(n)) if n >= 0 => n as f64,
                _ => return Err(to_lua_err(EngineError::validation("hold_mouse 时长必须为非负数"))),
            };
            let (opts, inspect) = match (iter.next(), iter.next()) {
                (Some(Value::Function(f)), _) => (None, Some(f)),
                (Some(Value::Table(t)), Some(Value::Function(f))) => (Some(t), Some(f)),
                (Some(Value::Table(t)), _) => (Some(t), None),
                _ => (None, None),
            };
            let pt = parse_point(x, y, opts.as_ref()).map_err(to_lua_err)?;
            let button = parse_button(opts.as_ref()).map_err(to_lua_err)?;
            let target = st.require_target().map_err(to_lua_err)?;
            st.input.preflight(&target).map_err(to_lua_err)?;
            let guard = HeldInputGuard::press(
                st.input.as_ref(),
                &target,
                Held::Mouse(button, pt),
            )
            .map_err(to_lua_err)?;
            hold_loop(&st.control, Duration::from_millis(ms.round() as u64), inspect)?;
            guard.release().map_err(to_lua_err)
        })?;
    }

    Ok(tbl)
}

fn hold_loop(
    control: &ExecutionControl,
    duration: Duration,
    inspect: Option<Function>,
) -> mlua::Result<()> {
    let mut left = duration;
    loop {
        control.check().map_err(to_lua_err)?;
        let iter_start = Instant::now();
        if let Some(ref pred) = inspect {
            let keep: Value = pred.call(())?;
            if matches!(keep, Value::Boolean(false)) {
                return Ok(());
            }
            left = left.saturating_sub(iter_start.elapsed());
        }
        if left.is_zero() {
            return Ok(());
        }
        let step = left.min(POLL_INTERVAL);
        let sleep_start = Instant::now();
        control.sleep(step).map_err(to_lua_err)?;
        left = left.saturating_sub(sleep_start.elapsed());
    }
}

fn build_asset_table(lua: &Lua, state: Arc<RuntimeState>) -> EngineResult<Table> {
    let tbl = lua
        .create_table()
        .map_err(|e| EngineError::failed(format!("创建 om.asset 失败：{e}")))?;

    // read_text(rel)
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "read_text", move |_, rel: String| {
            st.control.check().map_err(to_lua_err)?;
            let path = resolve_asset_path(&st.assets_dir, &rel).map_err(to_lua_err)?;
            fs::read_to_string(&path)
                .map_err(|e| to_lua_err(EngineError::failed(format!("读取资源失败：{e}"))))
        })?;
    }

    // read_json(rel)
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "read_json", move |lua, rel: String| {
            st.control.check().map_err(to_lua_err)?;
            let path = resolve_asset_path(&st.assets_dir, &rel).map_err(to_lua_err)?;
            let bytes = fs::read(&path)
                .map_err(|e| to_lua_err(EngineError::failed(format!("读取资源失败：{e}"))))?;
            let json: JsonValue = serde_json::from_slice(&bytes)
                .map_err(|e| to_lua_err(EngineError::validation(format!("JSON 资源解析失败：{e}"))))?;
            lua.to_value(&json)
        })?;
    }

    // exists(rel)
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "exists", move |_, rel: String| {
            st.control.check().map_err(to_lua_err)?;
            Ok(resolve_asset_path(&st.assets_dir, &rel).is_ok())
        })?;
    }

    // box(name) -> { x, y, w, h }
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "box", move |lua, name: String| {
            st.control.check().map_err(to_lua_err)?;
            let catalog = st.load_feature_catalog().map_err(to_lua_err)?;
            let rect = catalog.boxes.get(&name).copied().ok_or_else(|| {
                to_lua_err(EngineError::validation(format!(
                    "features.json 中不存在命名区域 '{name}'"
                )))
            })?;
            rect_to_lua_table(lua, rect)
        })?;
    }

    // feature(name) -> { name, template, box?, threshold, description? }
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "feature", move |lua, name: String| {
            st.control.check().map_err(to_lua_err)?;
            let catalog = st.load_feature_catalog().map_err(to_lua_err)?;
            let spec = catalog.features.get(&name).ok_or_else(|| {
                to_lua_err(EngineError::validation(format!(
                    "features.json 中不存在特征 '{name}'"
                )))
            })?;
            let out = lua.create_table()?;
            out.set("name", name)?;
            out.set("template", spec.template.as_str())?;
            if let Some(rect) = spec.r#box {
                out.set("box", rect_to_lua_table(lua, rect)?)?;
            }
            out.set("threshold", spec.threshold)?;
            if !spec.description.is_empty() {
                out.set("description", spec.description.as_str())?;
            }
            Ok(out)
        })?;
    }

    Ok(tbl)
}

fn resolve_asset_path(assets_dir: &Option<PathBuf>, rel: &str) -> EngineResult<PathBuf> {
    let root = assets_dir
        .as_ref()
        .ok_or_else(|| EngineError::validation("当前插件包没有 assets 目录"))?;
    let canonical_root = fs::canonicalize(root)
        .map_err(|e| EngineError::validation(format!("无法访问 assets 目录：{e}")))?;
    let safe = validate_safe_rel_path(rel, "asset")?;
    let candidate = canonical_root.join(safe);
    let canonical = fs::canonicalize(&candidate)
        .map_err(|e| EngineError::validation(format!("资源 '{rel}' 不存在：{e}")))?;
    if !canonical.starts_with(&canonical_root) || !canonical.is_file() {
        return Err(EngineError::validation("资源路径越出 assets 目录"));
    }
    Ok(canonical)
}

fn build_storage_table(lua: &Lua, state: Arc<RuntimeState>) -> EngineResult<Table> {
    let tbl = lua
        .create_table()
        .map_err(|e| EngineError::failed(format!("创建 om.storage 失败：{e}")))?;

    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "get", move |lua, key: String| {
            st.control.check().map_err(to_lua_err)?;
            match st.storage.get(&key).map_err(to_lua_err)? {
                Some(v) => lua.to_value(&v),
                None => Ok(Value::Nil),
            }
        })?;
    }
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "set", move |lua, (key, val): (String, Value)| {
            st.control.check().map_err(to_lua_err)?;
            let json: JsonValue = lua
                .from_value(val)
                .map_err(|e| to_lua_err(EngineError::validation(format!("存储值无法序列化：{e}"))))?;
            st.storage.set(&key, &json).map_err(to_lua_err)
        })?;
    }
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "delete", move |_, key: String| {
            st.control.check().map_err(to_lua_err)?;
            st.storage.delete(&key).map_err(to_lua_err)
        })?;
    }
    {
        let st = Arc::clone(&state);
        set_fn(lua, &tbl, "keys", move |_, prefix: Option<String>| {
            st.control.check().map_err(to_lua_err)?;
            st.storage.keys(prefix.as_deref()).map_err(to_lua_err)
        })?;
    }

    Ok(tbl)
}

fn build_event_table(lua: &Lua, state: Arc<RuntimeState>) -> EngineResult<Table> {
    let tbl = lua
        .create_table()
        .map_err(|e| EngineError::failed(format!("创建 om.event 失败：{e}")))?;

    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "emit",
            move |lua, (kind, payload): (String, Value)| {
                st.control.check().map_err(to_lua_err)?;
                let json: JsonValue = lua.from_value(payload).map_err(|e| {
                    to_lua_err(EngineError::validation(format!("事件载荷无法序列化：{e}")))
                })?;
                match kind.as_str() {
                    "log" => {
                        let level = json
                            .get("level")
                            .and_then(JsonValue::as_str)
                            .unwrap_or("info")
                            .to_string();
                        let target = json
                            .get("target")
                            .and_then(JsonValue::as_str)
                            .unwrap_or(&st.task_id)
                            .to_string();
                        let message = json
                            .get("message")
                            .and_then(JsonValue::as_str)
                            .map(str::to_string)
                            .unwrap_or_else(|| json.to_string());
                        st.emit_log(&level, &target, message);
                    }
                    "var" => {
                        let key = json
                            .get("key")
                            .and_then(JsonValue::as_str)
                            .ok_or_else(|| to_lua_err(EngineError::validation("var 事件缺少 key")))?
                            .to_string();
                        let value = json.get("value").cloned().unwrap_or(JsonValue::Null);
                        let label = json
                            .get("label")
                            .and_then(JsonValue::as_str)
                            .map(str::to_string);
                        st.sink.event(LiveEvent::Var { key, value, label });
                    }
                    "framePreview" | "frame_preview" => {
                        let width = json.get("width").and_then(JsonValue::as_u64).unwrap_or(0) as u32;
                        let height =
                            json.get("height").and_then(JsonValue::as_u64).unwrap_or(0) as u32;
                        let jpeg_base64 = json
                            .get("jpegBase64")
                            .or_else(|| json.get("jpeg_base64"))
                            .and_then(JsonValue::as_str)
                            .unwrap_or("")
                            .to_string();
                        let overlays: Vec<OverlayBox> = json
                            .get("overlays")
                            .cloned()
                            .and_then(|v| serde_json::from_value(v).ok())
                            .unwrap_or_default();
                        st.sink.event(LiveEvent::FramePreview {
                            ts_ms: now_ms() as i64,
                            width,
                            height,
                            jpeg_base64,
                            overlays,
                        });
                    }
                    other => {
                        st.sink.event(LiveEvent::Var {
                            key: format!("event.{other}"),
                            value: json,
                            label: None,
                        });
                    }
                }
                Ok(())
            },
        )?;
    }

    Ok(tbl)
}

fn build_vision_table(lua: &Lua, state: Arc<RuntimeState>) -> EngineResult<Table> {
    let tbl = lua
        .create_table()
        .map_err(|e| EngineError::failed(format!("创建 om.vision 失败：{e}")))?;

    // box(x, y, w, h, ref_w?, ref_h?)
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "box",
            move |lua, (x, y, w, h, ref_w, ref_h): (f64, f64, f64, f64, Option<f64>, Option<f64>)| {
                st.control.check().map_err(to_lua_err)?;
                let rect = match (ref_w, ref_h) {
                    (Some(rw), Some(rh)) => NormRect::from_ref(x, y, w, h, rw, rh),
                    (None, None) => NormRect::new(x as f32, y as f32, w as f32, h as f32),
                    _ => Err(EngineError::validation("ref_w 与 ref_h 必须同时提供或同时省略")),
                }
                .map_err(to_lua_err)?;
                let out = lua.create_table()?;
                out.set("x", rect.x)?;
                out.set("y", rect.y)?;
                out.set("w", rect.w)?;
                out.set("h", rect.h)?;
                Ok(out)
            },
        )?;
    }

    // pixel_rgb(frame, x, y, ref_w?, ref_h?) -> r, g, b
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "pixel_rgb",
            move |_, (ud, x, y, ref_w, ref_h): (AnyUserData, f64, f64, Option<f64>, Option<f64>)| {
                st.control.check().map_err(to_lua_err)?;
                let pt = match (ref_w, ref_h) {
                    (Some(rw), Some(rh)) => NormPoint::from_ref(x, y, rw, rh),
                    (None, None) => NormPoint::new(x as f32, y as f32),
                    _ => Err(EngineError::validation("ref_w 与 ref_h 必须同时提供或同时省略")),
                }
                .map_err(to_lua_err)?;
                let frame = ud.borrow::<LuaFrame>()?;
                let rgb = frame
                    .with_frame(|f| vision::pixel_rgb(f, pt))
                    .map_err(to_lua_err)?;
                Ok((rgb[0], rgb[1], rgb[2]))
            },
        )?;
    }

    // color_percent(frame, box, range) -> f64
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "color_percent",
            move |_, (ud, box_tbl, range_tbl): (AnyUserData, Table, Table)| {
                st.control.check().map_err(to_lua_err)?;
                let rect = parse_rect(&box_tbl).map_err(to_lua_err)?;
                let range = parse_color_range(&range_tbl).map_err(to_lua_err)?;
                let frame = ud.borrow::<LuaFrame>()?;
                let ratio = frame
                    .with_frame(|f| Ok(vision::color_percent(f, rect, range)))
                    .map_err(to_lua_err)?;
                Ok(ratio)
            },
        )?;
    }

    // ring_color_coverage(frame, box, opts) -> f64
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "ring_color_coverage",
            move |_, (ud, box_tbl, opts_tbl): (AnyUserData, Table, Table)| {
                st.control.check().map_err(to_lua_err)?;
                let rect = parse_rect(&box_tbl).map_err(to_lua_err)?;
                let mut opts = vision::RingCoverageOptions::default();
                if let Some(hue) = opts_tbl.get::<Option<u8>>("hue").ok().flatten() {
                    opts.hue = hue;
                }
                if let Some(tol) = opts_tbl.get::<Option<u8>>("hue_tolerance").ok().flatten() {
                    opts.hue_tolerance = tol;
                }
                if let Some(sat) = opts_tbl.get::<Option<u8>>("min_saturation").ok().flatten() {
                    opts.min_saturation = sat;
                }
                if let Some(val) = opts_tbl.get::<Option<u8>>("min_value").ok().flatten() {
                    opts.min_value = val;
                }
                if let Some(inner) = opts_tbl.get::<Option<f32>>("inner_ratio").ok().flatten() {
                    opts.inner_ratio = inner;
                }
                if let Some(outer) = opts_tbl.get::<Option<f32>>("outer_ratio").ok().flatten() {
                    opts.outer_ratio = outer;
                }
                if let Some(bins) = opts_tbl.get::<Option<usize>>("bins").ok().flatten() {
                    opts.bins = bins;
                }
                if let Some(mp) = opts_tbl
                    .get::<Option<u32>>("min_pixels_per_bin")
                    .ok()
                    .flatten()
                {
                    opts.min_pixels_per_bin = mp;
                }
                if let Some(bridge) = opts_tbl
                    .get::<Option<bool>>("bridge_single_gap")
                    .ok()
                    .flatten()
                {
                    opts.bridge_single_gap = bridge;
                }
                let frame = ud.borrow::<LuaFrame>()?;
                let cov = frame
                    .with_frame(|f| vision::ring_color_coverage(f, rect, &opts))
                    .map_err(to_lua_err)?;
                Ok(cov)
            },
        )?;
    }

    // find_template(frame, name_or_list, opts?) -> { { name, x, y, w, h, score }, ... }
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "find_template",
            move |lua, (ud, name_or_list, opts): (AnyUserData, Value, Option<Table>)| {
                st.control.check().map_err(to_lua_err)?;
                let names = parse_name_or_list(&name_or_list).map_err(to_lua_err)?;
                let override_box = match opts
                    .as_ref()
                    .and_then(|t| t.get::<Option<Table>>("box").ok().flatten())
                {
                    Some(b) => Some(parse_rect(&b).map_err(to_lua_err)?),
                    None => None,
                };
                let override_threshold = opts
                    .as_ref()
                    .and_then(|t| t.get::<Option<f32>>("threshold").ok().flatten());
                let max_results = opts
                    .as_ref()
                    .and_then(|t| t.get::<Option<usize>>("max_results").ok().flatten())
                    .unwrap_or(10);

                let catalog = st.load_feature_catalog().map_err(to_lua_err)?;
                let frame = ud.borrow::<LuaFrame>()?;

                let mut combined: Vec<(String, vision::MatchHit)> = Vec::new();
                frame
                    .with_frame(|f| {
                        for name in &names {
                            let spec = catalog.features.get(name).ok_or_else(|| {
                                EngineError::validation(format!(
                                    "features.json 中不存在特征 '{name}'"
                                ))
                            })?;
                            let tpl_ref_w = spec.ref_width.unwrap_or(catalog.reference_width);
                            let tpl_ref_h = spec.ref_height.unwrap_or(catalog.reference_height);
                            let tpl = st.load_template_cached(
                                &spec.template,
                                tpl_ref_w,
                                tpl_ref_h,
                            )?;
                            let roi = override_box.or(spec.r#box);
                            let threshold = override_threshold.unwrap_or(spec.threshold);
                            let hits = st.matcher.match_image(f, &tpl, roi, threshold, max_results)?;
                            for hit in hits {
                                combined.push((name.clone(), hit));
                            }
                        }
                        Ok(())
                    })
                    .map_err(to_lua_err)?;

                combined.sort_by(|a, b| b.1.score.total_cmp(&a.1.score));
                combined.truncate(max_results);

                let out = lua.create_table()?;
                for (idx, (name, hit)) in combined.into_iter().enumerate() {
                    let row = lua.create_table()?;
                    row.set("name", name)?;
                    row.set("x", hit.rect.x)?;
                    row.set("y", hit.rect.y)?;
                    row.set("w", hit.rect.w)?;
                    row.set("h", hit.rect.h)?;
                    row.set("score", hit.score)?;
                    out.set(idx + 1, row)?;
                }
                Ok(out)
            },
        )?;
    }

    // save_debug(frame, tag, overlays?) -> string
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "save_debug",
            move |_, (ud, tag, overlays_tbl): (AnyUserData, String, Option<Table>)| {
                st.control.check().map_err(to_lua_err)?;
                let data_dir = st.data_dir.as_ref().ok_or_else(|| {
                    to_lua_err(EngineError::validation(
                        "当前运行上下文未配置 data_dir，无法保存调试截图",
                    ))
                })?;
                let overlays = match overlays_tbl.as_ref() {
                    Some(t) => parse_overlays(t).map_err(to_lua_err)?,
                    None => Vec::new(),
                };
                let safe_tag: String = tag
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .take(64)
                    .collect();
                let safe_tag = if safe_tag.is_empty() {
                    "debug".to_string()
                } else {
                    safe_tag
                };

                let frame = ud.borrow::<LuaFrame>()?;
                let (png_bytes, preview_frame) = frame
                    .with_frame(|f| {
                        let annotated = if overlays.is_empty() {
                            f.clone()
                        } else {
                            vision::draw_overlays(f, &overlays)
                        };
                        let png = vision::encode_png(&annotated)?;
                        Ok((png, annotated))
                    })
                    .map_err(to_lua_err)?;

                let debug_dir = data_dir.join("debug");
                fs::create_dir_all(&debug_dir).map_err(|e| {
                    to_lua_err(EngineError::failed(format!("创建调试截图目录失败：{e}")))
                })?;
                let ts = now_ms();
                let file_path = debug_dir.join(format!("{ts}_{safe_tag}.png"));
                fs::write(&file_path, &png_bytes).map_err(|e| {
                    to_lua_err(EngineError::failed(format!("写入调试截图失败：{e}")))
                })?;

                if let Ok((width, height, jpeg_base64)) = vision::encode_preview_jpeg(
                    &preview_frame,
                    PREVIEW_MAX_WIDTH,
                    PREVIEW_JPEG_QUALITY,
                ) {
                    st.sink.event(LiveEvent::FramePreview {
                        ts_ms: ts as i64,
                        width,
                        height,
                        jpeg_base64,
                        overlays,
                    });
                }

                Ok(file_path.to_string_lossy().to_string())
            },
        )?;
    }

    // ocr(frame, opts?) -> { { text, x, y, w, h, score }, ... }
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "ocr",
            move |lua, (ud, opts): (AnyUserData, Option<Table>)| {
                st.control.check().map_err(to_lua_err)?;
                let roi = match opts
                    .as_ref()
                    .and_then(|t| t.get::<Option<Table>>("box").ok().flatten())
                {
                    Some(b) => Some(parse_rect(&b).map_err(to_lua_err)?),
                    None => None,
                };
                let lang = opts
                    .as_ref()
                    .and_then(|t| t.get::<Option<String>>("lang").ok().flatten());
                let digits_only = opts
                    .as_ref()
                    .and_then(|t| t.get::<Option<bool>>("digits_only").ok().flatten())
                    .unwrap_or(false);
                let color_mask = match opts
                    .as_ref()
                    .and_then(|t| t.get::<Option<Table>>("color_mask").ok().flatten())
                {
                    Some(cm) => Some(parse_color_range(&cm).map_err(to_lua_err)?),
                    None => None,
                };
                let ocr_opts = OcrOptions {
                    lang,
                    digits_only,
                    color_mask,
                };

                let frame = ud.borrow::<LuaFrame>()?;
                let lines = frame
                    .with_frame(|f| st.ocr.recognize_with_options(f, roi, &ocr_opts))
                    .map_err(to_lua_err)?;

                let out = lua.create_table()?;
                for (idx, line) in lines.into_iter().enumerate() {
                    let row = lua.create_table()?;
                    row.set("text", line.text)?;
                    row.set("x", line.rect.x)?;
                    row.set("y", line.rect.y)?;
                    row.set("w", line.rect.w)?;
                    row.set("h", line.rect.h)?;
                    row.set("score", line.confidence)?;
                    out.set(idx + 1, row)?;
                }
                Ok(out)
            },
        )?;
    }

    // yolo_detect(frame, model_id, opts?) -> { { class_id, label?, x, y, w, h, score }, ... }
    {
        let st = Arc::clone(&state);
        set_fn(
            lua,
            &tbl,
            "yolo_detect",
            move |lua, (ud, model_id, opts): (AnyUserData, String, Option<Table>)| {
                st.control.check().map_err(to_lua_err)?;
                let roi = match opts
                    .as_ref()
                    .and_then(|t| t.get::<Option<Table>>("box").ok().flatten())
                {
                    Some(b) => Some(parse_rect(&b).map_err(to_lua_err)?),
                    None => None,
                };
                let mut detect_opts = DetectOptions::default();
                if let Some(t) = opts.as_ref() {
                    if let Some(th) = t.get::<Option<f32>>("threshold").ok().flatten() {
                        detect_opts.threshold = th;
                    }
                    if let Some(iou) = t.get::<Option<f32>>("iou_threshold").ok().flatten() {
                        detect_opts.iou_threshold = iou;
                    }
                    if let Some(max) = t.get::<Option<usize>>("max_results").ok().flatten() {
                        detect_opts.max_results = max;
                    }
                    if let Some(labels_tbl) = t.get::<Option<Table>>("labels").ok().flatten() {
                        let mut labels = Vec::new();
                        for item in labels_tbl.sequence_values::<String>() {
                            labels.push(item.map_err(|_| {
                                to_lua_err(EngineError::validation("labels 元素必须为字符串"))
                            })?);
                        }
                        detect_opts.labels = labels;
                    }
                }

                let frame = ud.borrow::<LuaFrame>()?;
                let detections = frame
                    .with_frame(|f| {
                        st.model_runtime
                            .detect_with_options(f, &model_id, roi, &detect_opts)
                    })
                    .map_err(to_lua_err)?;

                let out = lua.create_table()?;
                for (idx, det) in detections.into_iter().enumerate() {
                    let row = lua.create_table()?;
                    row.set("class_id", det.class_id)?;
                    if !det.label.is_empty() {
                        row.set("label", det.label)?;
                    }
                    row.set("x", det.rect.x)?;
                    row.set("y", det.rect.y)?;
                    row.set("w", det.rect.w)?;
                    row.set("h", det.rect.h)?;
                    row.set("score", det.confidence)?;
                    out.set(idx + 1, row)?;
                }
                Ok(out)
            },
        )?;
    }

    Ok(tbl)
}

fn parse_point(x: f64, y: f64, opts: Option<&Table>) -> EngineResult<NormPoint> {
    let ref_w = opts.and_then(|t| t.get::<Option<f64>>("ref_w").ok().flatten());
    let ref_h = opts.and_then(|t| t.get::<Option<f64>>("ref_h").ok().flatten());
    match (ref_w, ref_h) {
        (Some(rw), Some(rh)) => NormPoint::from_ref(x, y, rw, rh),
        (None, None) => NormPoint::new(x as f32, y as f32),
        _ => Err(EngineError::validation("ref_w 与 ref_h 必须同时提供或同时省略")),
    }
}

fn parse_button(opts: Option<&Table>) -> EngineResult<MouseButton> {
    match opts.and_then(|t| t.get::<Option<String>>("button").ok().flatten()) {
        Some(b) => MouseButton::parse(&b),
        None => Ok(MouseButton::Left),
    }
}

fn parse_rect(tbl: &Table) -> EngineResult<NormRect> {
    let x: f32 = tbl
        .get("x")
        .map_err(|_| EngineError::validation("区域对象缺少 x"))?;
    let y: f32 = tbl
        .get("y")
        .map_err(|_| EngineError::validation("区域对象缺少 y"))?;
    let w: f32 = tbl
        .get("w")
        .map_err(|_| EngineError::validation("区域对象缺少 w"))?;
    let h: f32 = tbl
        .get("h")
        .map_err(|_| EngineError::validation("区域对象缺少 h"))?;
    NormRect::new(x, y, w, h)
}

fn rect_to_lua_table(lua: &Lua, rect: NormRect) -> mlua::Result<Table> {
    let out = lua.create_table()?;
    out.set("x", rect.x)?;
    out.set("y", rect.y)?;
    out.set("w", rect.w)?;
    out.set("h", rect.h)?;
    Ok(out)
}

fn parse_name_or_list(val: &Value) -> EngineResult<Vec<String>> {
    match val {
        Value::String(s) => {
            let text = s
                .to_str()
                .map_err(|_| EngineError::validation("特征名称必须为有效 UTF-8 字符串"))?;
            Ok(vec![text.to_string()])
        }
        Value::Table(tbl) => {
            let mut out = Vec::new();
            for item in tbl.sequence_values::<String>() {
                let name = item
                    .map_err(|_| EngineError::validation("特征列表元素必须为字符串"))?;
                out.push(name);
            }
            if out.is_empty() {
                return Err(EngineError::validation("特征名称列表不能为空"));
            }
            Ok(out)
        }
        _ => Err(EngineError::validation("特征参数必须为字符串或字符串数组")),
    }
}

fn parse_overlays(tbl: &Table) -> EngineResult<Vec<OverlayBox>> {
    let mut out = Vec::new();
    for item in tbl.sequence_values::<Table>() {
        let row = item.map_err(|_| EngineError::validation("overlays 元素必须为表"))?;
        let rect = parse_rect(&row)?;
        let label = row.get::<Option<String>>("label").ok().flatten();
        let color = row.get::<Option<String>>("color").ok().flatten();
        out.push(OverlayBox {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            label,
            color,
        });
    }
    Ok(out)
}

fn parse_channel_range(tbl: &Table, name: &str) -> EngineResult<(u8, u8)> {
    let Ok(val) = tbl.get::<Value>(name) else {
        return Ok((0, 255));
    };
    let Value::Table(ch) = val else {
        return Ok((0, 255));
    };
    let min: u8 = ch
        .get::<Option<u8>>("min")
        .ok()
        .flatten()
        .or_else(|| ch.get::<Option<u8>>(1).ok().flatten())
        .unwrap_or(0);
    let max: u8 = ch
        .get::<Option<u8>>("max")
        .ok()
        .flatten()
        .or_else(|| ch.get::<Option<u8>>(2).ok().flatten())
        .unwrap_or(255);
    if min > max {
        return Err(EngineError::validation(format!(
            "颜色通道 {name} 的最小值({min})大于最大值({max})"
        )));
    }
    Ok((min, max))
}

fn parse_color_range(tbl: &Table) -> EngineResult<ColorRange> {
    Ok([
        parse_channel_range(tbl, "r")?,
        parse_channel_range(tbl, "g")?,
        parse_channel_range(tbl, "b")?,
    ])
}

fn set_fn<F, A, R>(lua: &Lua, tbl: &Table, name: &str, func: F) -> EngineResult<()>
where
    F: Fn(&Lua, A) -> mlua::Result<R> + Send + 'static,
    A: mlua::FromLuaMulti,
    R: mlua::IntoLuaMulti,
{
    let f = lua
        .create_function(func)
        .map_err(|e| EngineError::failed(format!("创建函数 {name} 失败：{e}")))?;
    tbl.set(name, f)
        .map_err(|e| EngineError::failed(format!("注册函数 {name} 失败：{e}")))
}
