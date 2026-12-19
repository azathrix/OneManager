//! 本地开发者调试桥接服务（仅监听 `127.0.0.1`，默认关闭，由用户在「设置 → 开发者工具」主动开启）。
//!
//! 职责（100% 游戏无关，不写任何游戏特例）：
//! 1. 热加载本地插件源码目录（`packDirOverrides`），无需反复打 `.ompkg` 包或重装；
//! 2. 调试免领奖开关（`skipClaimDebug`），将 `debugSkipClaim = true` 注入插件工作区配置；
//! 3. 记录最近 500 条 `LiveEvent::Log` 供外部 MCP / 调试脚本实时拉取；
//! 4. 通过已提权的 OneManager 进程暴露本地 JSON-RPC 调试接口（窗口列表、抓帧/保存/裁剪、OCR、模板匹配、
//!    键鼠输入、内联 Lua 执行、完整插件任务执行与取消），供 `scripts/om-debug-mcp.mjs` 桥接给编辑器 AI。

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use om_engine::{
    capture::create_capture,
    control::ExecutionControl,
    frame::ColorRange,
    geometry::{NormPoint, NormRect},
    input::{create_input, Held, HeldInputGuard, KeyMap, MouseButton},
    lua::{run_inline_script, run_package_task, EventSink, LuaRunRequest, Win32ClientConfig},
    package::{FeatureCatalog, LoadedPackage},
    protocol::{LiveEvent, Progress, StepStatus},
    storage::PluginStorage,
    target::{ensure_dpi_aware, WindowTarget},
    vision::{
        apply_mask, crop_frame_png, encode_png, recognize_text, CompositeOcrRecognizer, OcrOptions,
        PureRustTemplateMatcher, TemplateImage, DEFAULT_UID_MASK_RECT,
    },
    ENGINE_VERSION,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::GetWindowThreadProcessId,
};

fn window_target_from_hwnd(hwnd: isize) -> Result<WindowTarget, String> {
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid));
    }
    if pid == 0 {
        return Err(format!("窗口句柄 {hwnd} 无效或已关闭"));
    }
    WindowTarget::win32(hwnd, pid).map_err(|e| e.to_string())
}

pub const DEFAULT_DEBUG_PORT: u16 = 17420;
const MAX_RECENT_LOGS: usize = 500;
const MAX_HTTP_BODY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeLogEntry {
    pub seq: u64,
    pub ts_ms: i64,
    pub run_id: String,
    pub level: String,
    pub target: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugBridgeStatus {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub url: String,
    pub skip_claim_debug: bool,
    pub pack_dir_overrides: HashMap<String, String>,
    pub log_count: usize,
    pub app_version: String,
    pub engine_version: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct PersistedDebugBridgeConfig {
    enabled: bool,
    port: u16,
    skip_claim_debug: bool,
    pack_dir_overrides: HashMap<String, String>,
}

type UiEventSink = Arc<dyn Fn(String, LiveEvent) + Send + Sync>;

struct BridgeState {
    enabled: AtomicBool,
    running: AtomicBool,
    port: AtomicU16,
    skip_claim_debug: AtomicBool,
    pack_dir_overrides: Mutex<HashMap<String, String>>,
    recent_logs: Mutex<VecDeque<BridgeLogEntry>>,
    next_seq: AtomicU64,
    active_control: Mutex<Option<ExecutionControl>>,
    server_gen: AtomicU64,
    config_path: Mutex<Option<PathBuf>>,
    ui_sink: Mutex<Option<UiEventSink>>,
}

fn state() -> &'static Arc<BridgeState> {
    static STATE: OnceLock<Arc<BridgeState>> = OnceLock::new();
    STATE.get_or_init(|| {
        Arc::new(BridgeState {
            enabled: AtomicBool::new(false),
            running: AtomicBool::new(false),
            port: AtomicU16::new(DEFAULT_DEBUG_PORT),
            skip_claim_debug: AtomicBool::new(false),
            pack_dir_overrides: Mutex::new(HashMap::new()),
            recent_logs: Mutex::new(VecDeque::with_capacity(MAX_RECENT_LOGS)),
            next_seq: AtomicU64::new(1),
            active_control: Mutex::new(None),
            server_gen: AtomicU64::new(0),
            config_path: Mutex::new(None),
            ui_sink: Mutex::new(None),
        })
    })
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 由 `plugins.rs` 与本模块统一调用：将实时日志写入环形缓存，供控制台与 MCP 共同排查。
pub fn record_live_event(run_id: &str, event: &LiveEvent) {
    if let LiveEvent::Log {
        ts_ms,
        level,
        target,
        message,
    } = event
    {
        let st = state();
        let seq = st.next_seq.fetch_add(1, Ordering::Relaxed);
        let mut logs = st.recent_logs.lock().unwrap_or_else(|e| e.into_inner());
        if logs.len() >= MAX_RECENT_LOGS {
            logs.pop_front();
        }
        logs.push_back(BridgeLogEntry {
            seq,
            ts_ms: *ts_ms,
            run_id: run_id.to_string(),
            level: level.clone(),
            target: target.clone(),
            message: message.clone(),
        });
    }
}

/// 查询某款游戏是否配置了本地源码热加载目录。
pub fn pack_dir_override(game_id: &str) -> Option<String> {
    let st = state();
    st.pack_dir_overrides
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(game_id)
        .cloned()
        .filter(|p| !p.trim().is_empty())
}

/// 查询是否开启了「调试免领奖（跳过体力/波片消耗）」。
pub fn skip_claim_debug() -> bool {
    state().skip_claim_debug.load(Ordering::Acquire)
}

/// 注册前端事件转发器，使外部 MCP 调试运行的实时日志与变量也能同步显示在前端「运行日志」标签页。
pub fn set_ui_event_sink(sink: UiEventSink) {
    *state().ui_sink.lock().unwrap_or_else(|e| e.into_inner()) = Some(sink);
}

fn emit_to_ui(run_id: &str, event: &LiveEvent) {
    let sink = state()
        .ui_sink
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(cb) = sink {
        cb(run_id.to_string(), event.clone());
    }
}

fn save_persisted_config() {
    let st = state();
    let Some(path) = st
        .config_path
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    else {
        return;
    };
    let cfg = PersistedDebugBridgeConfig {
        enabled: st.enabled.load(Ordering::Acquire),
        port: st.port.load(Ordering::Acquire),
        skip_claim_debug: st.skip_claim_debug.load(Ordering::Acquire),
        pack_dir_overrides: st
            .pack_dir_overrides
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone(),
    };
    if let Ok(bytes) = serde_json::to_vec_pretty(&cfg) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, &bytes).is_ok() {
            let _ = fs::rename(&tmp, &path).or_else(|_| fs::write(&path, &bytes));
            let _ = fs::remove_file(&tmp);
        }
    }
}

/// 从应用数据目录恢复持久化的调试桥接与免领奖开关（桌面自动化测试环境下跳过文件持久化以防端口冲突）。
pub fn initialize(data_dir: &Path, testing: bool) {
    if testing {
        return;
    }
    let path = data_dir.join("debug_bridge.json");
    *state()
        .config_path
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(path.clone());
    let Ok(bytes) = fs::read(&path) else {
        return;
    };
    let Ok(cfg) = serde_json::from_slice::<PersistedDebugBridgeConfig>(&bytes) else {
        return;
    };
    let port = if cfg.port >= 1024 {
        cfg.port
    } else {
        DEFAULT_DEBUG_PORT
    };
    let _ = configure_bridge_inner(
        cfg.enabled,
        Some(port),
        Some(cfg.skip_claim_debug),
        Some(cfg.pack_dir_overrides),
        false,
    );
}

///若设置了 `ONEMANAGER_DEBUG_BRIDGE=1` 环境变量，启动时自动开启本地桥接（供自动化脚本使用）。
pub fn maybe_autostart_from_env() {
    let flag = std::env::var("ONEMANAGER_DEBUG_BRIDGE").unwrap_or_default();
    if flag == "1" || flag.eq_ignore_ascii_case("true") {
        let port = std::env::var("ONEMANAGER_DEBUG_PORT")
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(DEFAULT_DEBUG_PORT);
        let _ = configure_bridge_inner(true, Some(port), None, None, false);
    }
}

fn current_status() -> DebugBridgeStatus {
    let st = state();
    let port = st.port.load(Ordering::Acquire);
    let overrides = st
        .pack_dir_overrides
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let log_count = st
        .recent_logs
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .len();
    DebugBridgeStatus {
        enabled: st.enabled.load(Ordering::Acquire),
        running: st.running.load(Ordering::Acquire),
        port,
        url: format!("http://127.0.0.1:{port}"),
        skip_claim_debug: st.skip_claim_debug.load(Ordering::Acquire),
        pack_dir_overrides: overrides,
        log_count,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        engine_version: ENGINE_VERSION.to_string(),
    }
}

fn configure_bridge(
    enabled: bool,
    port: Option<u16>,
    skip_claim_debug: Option<bool>,
    pack_dir_overrides: Option<HashMap<String, String>>,
) -> Result<DebugBridgeStatus, String> {
    configure_bridge_inner(enabled, port, skip_claim_debug, pack_dir_overrides, true)
}

fn configure_bridge_inner(
    enabled: bool,
    port: Option<u16>,
    skip_claim_debug: Option<bool>,
    pack_dir_overrides: Option<HashMap<String, String>>,
    persist: bool,
) -> Result<DebugBridgeStatus, String> {
    let st = state();
    if let Some(skip) = skip_claim_debug {
        st.skip_claim_debug.store(skip, Ordering::Release);
    }
    if let Some(map) = pack_dir_overrides {
        let mut guard = st
            .pack_dir_overrides
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = map
            .into_iter()
            .filter(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty())
            .collect();
    }

    let target_port = port.unwrap_or_else(|| st.port.load(Ordering::Acquire));
    if target_port < 1024 {
        return Err("调试端口必须 >= 1024。".to_string());
    }

    let was_enabled = st.enabled.load(Ordering::Acquire);
    let old_port = st.port.load(Ordering::Acquire);

    if !enabled {
        st.enabled.store(false, Ordering::Release);
        st.port.store(target_port, Ordering::Release);
        st.server_gen.fetch_add(1, Ordering::AcqRel);
        st.running.store(false, Ordering::Release);
        if persist {
            save_persisted_config();
        }
        return Ok(current_status());
    }

    if was_enabled && old_port == target_port && st.running.load(Ordering::Acquire) {
        if persist {
            save_persisted_config();
        }
        return Ok(current_status());
    }

    let addr = SocketAddr::from(([127, 0, 0, 1], target_port));
    let listener = TcpListener::bind(addr)
        .map_err(|e| format!("无法在 127.0.0.1:{target_port} 启动本地调试服务：{e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("配置本地调试监听失败：{e}"))?;

    st.port.store(target_port, Ordering::Release);
    st.enabled.store(true, Ordering::Release);
    st.running.store(true, Ordering::Release);
    let gen = st.server_gen.fetch_add(1, Ordering::AcqRel) + 1;
    let st_arc = Arc::clone(st);

    thread::Builder::new()
        .name(format!("om-debug-bridge-{target_port}"))
        .spawn(move || {
            loop {
                if !st_arc.enabled.load(Ordering::Acquire)
                    || st_arc.server_gen.load(Ordering::Acquire) != gen
                {
                    break;
                }
                match listener.accept() {
                    Ok((stream, _peer)) => {
                        thread::spawn(move || handle_http_connection(stream));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(60));
                    }
                    Err(_) => {
                        thread::sleep(Duration::from_millis(120));
                    }
                }
            }
            if st_arc.server_gen.load(Ordering::Acquire) == gen {
                st_arc.running.store(false, Ordering::Release);
            }
        })
        .map_err(|e| format!("启动调试监听线程失败：{e}"))?;

    if persist {
        save_persisted_config();
    }
    Ok(current_status())
}

#[tauri::command]
pub fn dev_debug_bridge_logs(limit: Option<usize>) -> Vec<BridgeLogEntry> {
    let max_items = limit.unwrap_or(MAX_RECENT_LOGS).min(MAX_RECENT_LOGS);
    let logs = state()
        .recent_logs
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let start = logs.len().saturating_sub(max_items);
    logs.iter().skip(start).cloned().collect()
}

#[tauri::command]
pub fn dev_clear_debug_bridge_logs() {
    state()
        .recent_logs
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

#[tauri::command]
pub fn dev_debug_bridge_status() -> DebugBridgeStatus {
    current_status()
}

#[tauri::command]
pub fn dev_set_debug_bridge(
    enabled: bool,
    port: Option<u16>,
    skip_claim_debug: Option<bool>,
    pack_dir_overrides: Option<HashMap<String, String>>,
) -> Result<DebugBridgeStatus, String> {
    configure_bridge(enabled, port, skip_claim_debug, pack_dir_overrides)
}

fn handle_http_connection(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });

    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let parts: Vec<&str> = request_line.trim().split_whitespace().collect();
    if parts.len() < 2 {
        write_json_response(&mut stream, 400, &json!({ "ok": false, "error": "Bad Request" }));
        return;
    }
    let method = parts[0];
    let path = parts[1];

    let mut content_length: usize = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse::<usize>().unwrap_or(0);
            }
        }
    }

    if method == "GET" && path == "/health" {
        write_json_response(
            &mut stream,
            200,
            &json!({ "ok": true, "result": current_status() }),
        );
        return;
    }

    if method != "POST" || path != "/rpc" {
        write_json_response(
            &mut stream,
            404,
            &json!({ "ok": false, "error": "Not Found (use GET /health or POST /rpc)" }),
        );
        return;
    }

    if content_length > MAX_HTTP_BODY_BYTES {
        write_json_response(
            &mut stream,
            413,
            &json!({ "ok": false, "error": "Payload Too Large" }),
        );
        return;
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 && reader.read_exact(&mut body).is_err() {
        write_json_response(
            &mut stream,
            400,
            &json!({ "ok": false, "error": "Failed to read request body" }),
        );
        return;
    }

    let req: RpcRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => {
            write_json_response(
                &mut stream,
                400,
                &json!({ "ok": false, "error": format!("Invalid JSON: {e}") }),
            );
            return;
        }
    };

    match dispatch_rpc(&req.method, req.params.unwrap_or(Value::Object(Map::new()))) {
        Ok(result) => write_json_response(&mut stream, 200, &json!({ "ok": true, "result": result })),
        Err(err) => write_json_response(&mut stream, 200, &json!({ "ok": false, "error": err })),
    }
}

fn write_json_response(stream: &mut TcpStream, status: u16, body: &Value) {
    let payload = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        413 => "Payload Too Large",
        _ => "Internal Server Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(&payload);
    let _ = stream.flush();
}

#[derive(Deserialize)]
struct RpcRequest {
    method: String,
    #[serde(default)]
    params: Option<Value>,
}

fn dispatch_rpc(method: &str, params: Value) -> Result<Value, String> {
    match method {
        "status" => serde_json::to_value(current_status()).map_err(|e| e.to_string()),
        "windows" => {
            let list = crate::dev_tools::dev_list_windows()?;
            serde_json::to_value(list).map_err(|e| e.to_string())
        }
        "capture" => rpc_capture(params),
        "ocr" => rpc_ocr(params),
        "match" => rpc_match(params),
        "crop" => rpc_crop(params),
        "input" => rpc_input(params),
        "set_override" => rpc_set_override(params),
        "logs" => rpc_logs(params),
        "cancel" => rpc_cancel(),
        "run_lua" => rpc_run_lua(params),
        "run_task" => rpc_run_task(params),
        other => Err(format!("未知调试方法：{other}")),
    }
}

fn parse_rect_value(v: &Value) -> Result<NormRect, String> {
    let x = v.get("x").and_then(Value::as_f64).ok_or("box 缺少 x")? as f32;
    let y = v.get("y").and_then(Value::as_f64).ok_or("box 缺少 y")? as f32;
    let w = v.get("w").and_then(Value::as_f64).ok_or("box 缺少 w")? as f32;
    let h = v.get("h").and_then(Value::as_f64).ok_or("box 缺少 h")? as f32;
    NormRect::new(x, y, w, h).map_err(|e| e.to_string())
}

fn parse_color_range(v: &Value) -> Result<ColorRange, String> {
    let pair = |key: &str| -> Result<(u8, u8), String> {
        let arr = v
            .get(key)
            .and_then(Value::as_array)
            .ok_or_else(|| format!("colorMask 缺少 {key}"))?;
        if arr.len() != 2 {
            return Err(format!("colorMask.{key} 须为 2 元素数组"));
        }
        let lo = arr[0].as_u64().ok_or("色域值须为整数")? as u8;
        let hi = arr[1].as_u64().ok_or("色域值须为整数")? as u8;
        Ok((lo, hi))
    };
    Ok([pair("r")?, pair("g")?, pair("b")?])
}

fn resolve_target_hwnd(params: &Value) -> Result<isize, String> {
    if let Some(hwnd) = params.get("hwnd").and_then(Value::as_i64) {
        return Ok(hwnd as isize);
    }
    if let Some(proc_name) = params.get("processName").and_then(Value::as_str) {
        let list = crate::dev_tools::dev_list_windows()?;
        if let Some(w) = list
            .into_iter()
            .find(|w| w.process_name.eq_ignore_ascii_case(proc_name))
        {
            return Ok(w.hwnd);
        }
        return Err(format!("未找到进程 {proc_name} 的可见窗口"));
    }
    Err("请提供 hwnd 或 processName".to_string())
}

fn capture_hwnd_frame(hwnd: isize, backend: &str) -> Result<om_engine::frame::Frame, String> {
    ensure_dpi_aware();
    let target = window_target_from_hwnd(hwnd)?;
    let mut cap = create_capture(backend).map_err(|e| e.to_string())?;
    let res = cap.capture(&target).map_err(|e| e.to_string());
    cap.close();
    res
}

fn rpc_capture(params: Value) -> Result<Value, String> {
    let hwnd = resolve_target_hwnd(&params)?;
    let backend = params
        .get("backend")
        .and_then(Value::as_str)
        .unwrap_or("wgc");
    let mask_uid = params
        .get("maskUid")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let include_b64 = params
        .get("includeBase64")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let save_path = params.get("savePath").and_then(Value::as_str);

    let t0 = Instant::now();
    let mut frame = capture_hwnd_frame(hwnd, backend)?;
    if mask_uid {
        apply_mask(&mut frame, DEFAULT_UID_MASK_RECT);
    }
    let png = encode_png(&frame).map_err(|e| e.to_string())?;
    if let Some(path) = save_path {
        let p = PathBuf::from(path);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
        }
        fs::write(&p, &png).map_err(|e| format!("保存截图失败：{e}"))?;
    }
    let mut out = json!({
        "width": frame.width,
        "height": frame.height,
        "elapsedMs": t0.elapsed().as_millis() as u64,
        "bytes": png.len(),
    });
    if let Some(path) = save_path {
        out["savePath"] = json!(path);
    }
    if include_b64 {
        out["pngBase64"] = json!(BASE64.encode(&png));
    }
    Ok(out)
}

fn rpc_ocr(params: Value) -> Result<Value, String> {
    let hwnd = resolve_target_hwnd(&params)?;
    let backend = params
        .get("backend")
        .and_then(Value::as_str)
        .unwrap_or("wgc");
    let rect = match params.get("box") {
        Some(v) if !v.is_null() => Some(parse_rect_value(v)?),
        _ => None,
    };
    let color_mask = match params.get("colorMask") {
        Some(v) if !v.is_null() => Some(parse_color_range(v)?),
        _ => None,
    };
    let digits_only = params
        .get("digitsOnly")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let t0 = Instant::now();
    let frame = capture_hwnd_frame(hwnd, backend)?;
    let empty_paths = HashMap::new();
    let lines = recognize_text(
        &frame,
        rect,
        &OcrOptions {
            color_mask,
            digits_only,
            ..Default::default()
        },
        &empty_paths,
    )
    .map_err(|e| e.to_string())?;

    let rows: Vec<Value> = lines
        .into_iter()
        .map(|l| {
            json!({
                "text": l.text,
                "x": l.rect.x,
                "y": l.rect.y,
                "w": l.rect.w,
                "h": l.rect.h,
                "score": l.confidence,
            })
        })
        .collect();
    Ok(json!({
        "width": frame.width,
        "height": frame.height,
        "elapsedMs": t0.elapsed().as_millis() as u64,
        "lines": rows,
    }))
}

fn rpc_match(params: Value) -> Result<Value, String> {
    let hwnd = resolve_target_hwnd(&params)?;
    let backend = params
        .get("backend")
        .and_then(Value::as_str)
        .unwrap_or("wgc");
    let pack_dir = params
        .get("packDir")
        .and_then(Value::as_str)
        .ok_or("match 缺少 packDir")?;
    let names: Vec<String> = params
        .get("featureNames")
        .and_then(Value::as_array)
        .ok_or("match 缺少 featureNames 数组")?
        .iter()
        .filter_map(|v| v.as_str().map(String::from))
        .collect();
    let override_box = match params.get("box") {
        Some(v) if !v.is_null() => Some(parse_rect_value(v)?),
        _ => None,
    };
    let override_threshold = params
        .get("threshold")
        .and_then(Value::as_f64)
        .map(|v| v as f32);
    let max_results = params
        .get("maxResults")
        .and_then(Value::as_u64)
        .unwrap_or(5) as usize;

    let t0 = Instant::now();
    let frame = capture_hwnd_frame(hwnd, backend)?;
    let assets_dir = Path::new(pack_dir).join("assets");
    let catalog = FeatureCatalog::load_from_file(&assets_dir.join("features.json"))
        .map_err(|e| e.to_string())?;
    let matcher = PureRustTemplateMatcher::new();

    let mut all_hits = Vec::new();
    for name in &names {
        let Some(spec) = catalog.features.get(name) else {
            return Err(format!("features.json 中不存在特征：{name}"));
        };
        let tpl = TemplateImage::from_file_with_ref(
            &assets_dir.join(&spec.template),
            spec.ref_width.unwrap_or(catalog.reference_width),
            spec.ref_height.unwrap_or(catalog.reference_height),
        )
        .map_err(|e| e.to_string())?;
        let roi = override_box.or(spec.r#box);
        let threshold = override_threshold.unwrap_or(spec.threshold);
        let hits = matcher
            .match_image(&frame, &tpl, roi, threshold, max_results)
            .map_err(|e| e.to_string())?;
        for hit in hits {
            all_hits.push(json!({
                "name": name,
                "x": hit.rect.x,
                "y": hit.rect.y,
                "w": hit.rect.w,
                "h": hit.rect.h,
                "score": hit.score,
            }));
        }
    }
    all_hits.sort_by(|a, b| {
        let sa = a["score"].as_f64().unwrap_or(0.0);
        let sb = b["score"].as_f64().unwrap_or(0.0);
        sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
    });
    all_hits.truncate(max_results);
    Ok(json!({
        "width": frame.width,
        "height": frame.height,
        "elapsedMs": t0.elapsed().as_millis() as u64,
        "hits": all_hits,
    }))
}

fn rpc_crop(params: Value) -> Result<Value, String> {
    let hwnd = resolve_target_hwnd(&params)?;
    let backend = params
        .get("backend")
        .and_then(Value::as_str)
        .unwrap_or("wgc");
    let rect = parse_rect_value(params.get("box").ok_or("crop 缺少 box")?)?;
    let save_path = params
        .get("savePath")
        .and_then(Value::as_str)
        .ok_or("crop 缺少 savePath")?;

    let frame = capture_hwnd_frame(hwnd, backend)?;
    let png = crop_frame_png(&frame, rect).map_err(|e| e.to_string())?;
    let p = PathBuf::from(save_path);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
    }
    fs::write(&p, &png).map_err(|e| format!("保存裁剪模板失败：{e}"))?;
    Ok(json!({
        "savePath": save_path,
        "refWidth": frame.width,
        "refHeight": frame.height,
        "bytes": png.len(),
    }))
}

fn rpc_input(params: Value) -> Result<Value, String> {
    let hwnd = resolve_target_hwnd(&params)?;
    let backend_id = params
        .get("backend")
        .and_then(Value::as_str)
        .unwrap_or("window_message");
    let action = params
        .get("action")
        .and_then(Value::as_str)
        .ok_or("input 缺少 action")?;

    ensure_dpi_aware();
    let target = window_target_from_hwnd(hwnd)?;
    let input = create_input(backend_id).map_err(|e| e.to_string())?;
    input.preflight(&target).map_err(|e| e.to_string())?;
    let keymap = KeyMap::default();

    match action {
        "key_press" | "hold_key" => {
            let key = params
                .get("key")
                .and_then(Value::as_str)
                .ok_or("缺少 key")?;
            let vk = keymap.resolve(key).map_err(|e| e.to_string())?;
            let ms = params
                .get("ms")
                .and_then(Value::as_u64)
                .unwrap_or(if action == "key_press" { 40 } else { 300 });
            let guard = HeldInputGuard::press(input.as_ref(), &target, Held::Key(vk))
                .map_err(|e| e.to_string())?;
            thread::sleep(Duration::from_millis(ms.min(10_000)));
            guard.release().map_err(|e| e.to_string())?;
        }
        "click" | "hold_mouse" => {
            let x = params.get("x").and_then(Value::as_f64).unwrap_or(0.5) as f32;
            let y = params.get("y").and_then(Value::as_f64).unwrap_or(0.5) as f32;
            let pt = NormPoint::new(x, y).map_err(|e| e.to_string())?;
            let btn_str = params
                .get("button")
                .and_then(Value::as_str)
                .unwrap_or("left");
            let button = MouseButton::parse(btn_str).map_err(|e| e.to_string())?;
            let ms = params
                .get("ms")
                .and_then(Value::as_u64)
                .unwrap_or(if action == "click" { 30 } else { 500 });
            let guard = HeldInputGuard::press(input.as_ref(), &target, Held::mouse(button, pt))
                .map_err(|e| e.to_string())?;
            thread::sleep(Duration::from_millis(ms.min(10_000)));
            guard.release().map_err(|e| e.to_string())?;
        }
        "move" => {
            let x = params.get("x").and_then(Value::as_f64).unwrap_or(0.5) as f32;
            let y = params.get("y").and_then(Value::as_f64).unwrap_or(0.5) as f32;
            let pt = NormPoint::new(x, y).map_err(|e| e.to_string())?;
            input.mouse_move(&target, pt).map_err(|e| e.to_string())?;
        }
        "scroll" => {
            let x = params.get("x").and_then(Value::as_f64).unwrap_or(0.5) as f32;
            let y = params.get("y").and_then(Value::as_f64).unwrap_or(0.5) as f32;
            let pt = NormPoint::new(x, y).map_err(|e| e.to_string())?;
            let delta = params.get("delta").and_then(Value::as_i64).unwrap_or(-120) as i16;
            input
                .mouse_wheel(&target, pt, delta)
                .map_err(|e| e.to_string())?;
        }
        other => return Err(format!("不支持的 input action：{other}")),
    }

    Ok(json!({ "action": action, "backend": backend_id, "hwnd": hwnd }))
}

fn rpc_set_override(params: Value) -> Result<Value, String> {
    let st = state();
    if let Some(skip) = params.get("skipClaimDebug").and_then(Value::as_bool) {
        st.skip_claim_debug.store(skip, Ordering::Release);
    }
    if let Some(game_id) = params.get("gameId").and_then(Value::as_str) {
        let mut map = st
            .pack_dir_overrides
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match params.get("packDir").and_then(Value::as_str) {
            Some(dir) if !dir.trim().is_empty() => {
                map.insert(game_id.to_string(), dir.to_string());
            }
            _ => {
                map.remove(game_id);
            }
        }
    }
    save_persisted_config();
    serde_json::to_value(current_status()).map_err(|e| e.to_string())
}

fn rpc_logs(params: Value) -> Result<Value, String> {
    let limit = params.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
    let level_filter = params
        .get("level")
        .and_then(Value::as_str)
        .map(|s| s.to_ascii_lowercase());
    let since_seq = params.get("sinceSeq").and_then(Value::as_u64).unwrap_or(0);

    let logs = state()
        .recent_logs
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let filtered: Vec<BridgeLogEntry> = logs
        .iter()
        .filter(|e| e.seq > since_seq)
        .filter(|e| match &level_filter {
            Some(lv) if !lv.is_empty() => e.level.to_ascii_lowercase() == *lv,
            _ => true,
        })
        .cloned()
        .collect();
    let start = filtered.len().saturating_sub(limit);
    let slice = &filtered[start..];
    Ok(json!({
        "total": logs.len(),
        "logs": slice,
    }))
}

fn rpc_cancel() -> Result<Value, String> {
    let guard = state()
        .active_control
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(ctrl) = guard.as_ref() {
        ctrl.cancel();
        Ok(json!({ "cancelled": true }))
    } else {
        Ok(json!({ "cancelled": false }))
    }
}

struct BridgeSink {
    run_id: String,
    logs: Mutex<Vec<Value>>,
    vars: Mutex<HashMap<String, Value>>,
    steps: Mutex<Vec<Value>>,
}

impl BridgeSink {
    fn new(run_id: String) -> Self {
        Self {
            run_id,
            logs: Mutex::new(Vec::new()),
            vars: Mutex::new(HashMap::new()),
            steps: Mutex::new(Vec::new()),
        }
    }
}

impl EventSink for BridgeSink {
    fn progress(&self, progress: Progress) {
        if let Progress::Step {
            id,
            status,
            message,
        } = progress
        {
            let status_str = format!("{status:?}").to_ascii_lowercase();
            let level = match status {
                StepStatus::Failed => "error",
                StepStatus::Unknown | StepStatus::Cancelled | StepStatus::Interrupted => "warn",
                _ => "info",
            };
            let log_event = LiveEvent::Log {
                ts_ms: now_ms(),
                level: level.to_string(),
                target: format!("step:{id}"),
                message: message.clone(),
            };
            record_live_event(&self.run_id, &log_event);
            emit_to_ui(&self.run_id, &log_event);
            self.steps
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(json!({ "id": id, "status": status_str, "message": message }));
        }
    }

    fn event(&self, event: LiveEvent) {
        record_live_event(&self.run_id, &event);
        emit_to_ui(&self.run_id, &event);
        match event {
            LiveEvent::Log {
                ts_ms,
                level,
                target,
                message,
            } => {
                self.logs
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(json!({
                        "tsMs": ts_ms,
                        "level": level,
                        "target": target,
                        "message": message,
                    }));
            }
            LiveEvent::Var { key, value, label } => {
                self.vars
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(key, json!({ "value": value, "label": label }));
            }
            _ => {}
        }
    }
}

fn build_debug_lua_req(
    pack_dir: &Path,
    task_id: String,
    config: Value,
    mut workspace: Value,
    capture_backend: &str,
    input_backend: &str,
    skip_claim: bool,
    sink: Arc<BridgeSink>,
    control: ExecutionControl,
) -> Result<(LoadedPackage, LuaRunRequest), String> {
    let pkg = LoadedPackage::from_dir(pack_dir).map_err(|e| e.to_string())?;
    if skip_claim {
        if let Some(obj) = workspace.as_object_mut() {
            obj.insert("debugSkipClaim".to_string(), Value::Bool(true));
        }
    }
    let capture = create_capture(capture_backend).map_err(|e| e.to_string())?;
    let input = create_input(input_backend).map_err(|e| e.to_string())?;
    let win32_client = Some(Win32ClientConfig {
        client: pkg.manifest.client.clone(),
        configured_path: None,
        launch_on_demand: false,
        pack_root: Some(pkg.root_dir.clone()),
        allow_self_pid: false,
    });
    let empty_paths = HashMap::new();
    let req = LuaRunRequest {
        task_id,
        config,
        settings: workspace,
        run_id: Some(sink.run_id.clone()),
        last_scope: None,
        scripts_dir: Some(pkg.root_dir.join("scripts")),
        assets_dir: Some(pkg.root_dir.join("assets")),
        data_dir: None,
        runtime_paths: HashMap::new(),
        ocr: Some(Arc::new(CompositeOcrRecognizer::from_runtime_paths(
            &empty_paths,
        ))),
        model_runtime: None,
        storage: PluginStorage::in_memory().map_err(|e| e.to_string())?,
        target: None,
        win32_client,
        capture,
        input,
        keymap: KeyMap::default(),
        control,
        preview_enabled: Arc::new(AtomicBool::new(false)),
        sink,
        declared_retryable: false,
        is_test_mode: false,
        session_store: None,
    };
    Ok((pkg, req))
}

fn spawn_timeout_guard(control: ExecutionControl, timeout_ms: u64) -> Arc<AtomicBool> {
    let finished = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&finished);
    thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        while Instant::now() < deadline {
            if done.load(Ordering::Acquire) {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        if !done.load(Ordering::Acquire) {
            control.cancel();
        }
    });
    finished
}

fn rpc_run_lua(params: Value) -> Result<Value, String> {
    let pack_dir = params
        .get("packDir")
        .and_then(Value::as_str)
        .ok_or("run_lua 缺少 packDir")?;
    let script = params
        .get("script")
        .and_then(Value::as_str)
        .ok_or("run_lua 缺少 script")?;
    let capture_backend = params
        .get("captureBackend")
        .and_then(Value::as_str)
        .unwrap_or("wgc");
    let input_backend = params
        .get("inputBackend")
        .and_then(Value::as_str)
        .unwrap_or("window_message");
    let skip_claim = params
        .get("skipClaim")
        .and_then(Value::as_bool)
        .unwrap_or_else(skip_claim_debug);
    let timeout_ms = params
        .get("timeoutMs")
        .and_then(Value::as_u64)
        .unwrap_or(60_000)
        .min(300_000);
    let config = params
        .get("params")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    let workspace = params
        .get("workspace")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));

    let run_id = format!("debug-lua-{}", now_ms());
    let sink = Arc::new(BridgeSink::new(run_id));
    let control = ExecutionControl::new();
    {
        *state()
            .active_control
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(control.clone());
    }
    let done_flag = spawn_timeout_guard(control.clone(), timeout_ms);
    let t0 = Instant::now();
    let (_pkg, req) = build_debug_lua_req(
        Path::new(pack_dir),
        "debug-inline".to_string(),
        config,
        workspace,
        capture_backend,
        input_backend,
        skip_claim,
        Arc::clone(&sink),
        control,
    )?;
    let res = run_inline_script(script, req);
    done_flag.store(true, Ordering::Release);
    {
        *state()
            .active_control
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
    }

    let logs = sink.logs.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let vars = sink.vars.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match res {
        Ok(tr) => Ok(json!({
            "success": tr.success,
            "retryable": tr.retryable,
            "message": tr.message,
            "elapsedMs": t0.elapsed().as_millis() as u64,
            "logs": logs,
            "vars": vars,
        })),
        Err(e) => Ok(json!({
            "success": false,
            "retryable": false,
            "message": e.to_string(),
            "elapsedMs": t0.elapsed().as_millis() as u64,
            "logs": logs,
            "vars": vars,
        })),
    }
}

fn rpc_run_task(params: Value) -> Result<Value, String> {
    let game_id = params
        .get("gameId")
        .and_then(Value::as_str)
        .unwrap_or("wuthering-waves");
    let pack_dir = params
        .get("packDir")
        .and_then(Value::as_str)
        .map(String::from)
        .or_else(|| pack_dir_override(game_id))
        .ok_or("run_task 缺少 packDir（或未配置热加载目录）")?;
    let task_id = params
        .get("taskId")
        .and_then(Value::as_str)
        .unwrap_or("lua-flow-v2")
        .to_string();
    let capture_backend = params
        .get("captureBackend")
        .and_then(Value::as_str)
        .unwrap_or("wgc");
    let input_backend = params
        .get("inputBackend")
        .and_then(Value::as_str)
        .unwrap_or("window_message");
    let skip_claim = params
        .get("skipClaim")
        .and_then(Value::as_bool)
        .unwrap_or_else(skip_claim_debug);
    let timeout_ms = params
        .get("timeoutMs")
        .and_then(Value::as_u64)
        .unwrap_or(180_000)
        .min(600_000);
    let config = params
        .get("config")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    let workspace = params
        .get("workspace")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));

    let run_id = format!("debug-task-{}", now_ms());
    let sink = Arc::new(BridgeSink::new(run_id));
    let control = ExecutionControl::new();
    {
        *state()
            .active_control
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(control.clone());
    }
    let done_flag = spawn_timeout_guard(control.clone(), timeout_ms);
    let t0 = Instant::now();
    let (pkg, req) = build_debug_lua_req(
        Path::new(&pack_dir),
        task_id,
        config,
        workspace,
        capture_backend,
        input_backend,
        skip_claim,
        Arc::clone(&sink),
        control,
    )?;
    let res = run_package_task(&pkg, req);
    done_flag.store(true, Ordering::Release);
    {
        *state()
            .active_control
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
    }

    let logs = sink.logs.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let vars = sink.vars.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let steps = sink.steps.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match res {
        Ok(tr) => Ok(json!({
            "success": tr.success,
            "retryable": tr.retryable,
            "message": tr.message,
            "elapsedMs": t0.elapsed().as_millis() as u64,
            "steps": steps,
            "logs": logs,
            "vars": vars,
        })),
        Err(e) => Ok(json!({
            "success": false,
            "retryable": false,
            "message": e.to_string(),
            "elapsedMs": t0.elapsed().as_millis() as u64,
            "steps": steps,
            "logs": logs,
            "vars": vars,
        })),
    }
}
