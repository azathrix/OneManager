use om_engine::{
    capture::{CaptureBackend, PrintWindowCapture, VirtualCapture, VirtualFrames},
    client::{
        check_aspect_ratio, discover_client_path, find_client_window,
        find_client_window_with_options, resolve_launch_executable, ClientManifest,
    },
    control::ExecutionControl,
    error::{EngineResult, ErrorKind},
    frame::Frame,
    geometry::{NormPoint, NormRect, PixelRect},
    input::{InputBackend, InputEvent, KeyMap, MouseButton, VirtualInput, WindowMessageInput},
    lua::{run_inline_script, EventSink, LuaRunRequest},
    package::{
        read_manifest_from_ompkg, AspectRatioSpec, ClientMode, DiscoverSpec, FeatureCatalog,
        FeatureSpec, LaunchSpec, LoadedPackage, PackManifest, ReadySpec,
    },
    protocol::{
        encode_frame, read_frame, Action, Input, LiveEvent, LuaContext, MigrateTarget, Output,
        OverlayBox, Progress, Reply, StepStatus, PROTOCOL_VERSION,
    },
    runner::{serve_io, serve_io_with_options, RunnerOptions},
    storage::PluginStorage,
    target::WindowTarget,
    vision::{
        apply_color_mask_bgra, apply_mask, crop_frame_png, ctc_greedy_decode, dbnet_extract_boxes,
        dbnet_preprocess_bgra, decode_png_to_frame, decode_yolo_output, draw_overlays, encode_png,
        filter_digits_only, letterbox_bgra_to_nchw, letterbox_box_to_frame_rect, parse_keys_dict,
        recognize_text, softmax_topk, windows_ocr_available, CompositeOcrRecognizer, DetectOptions,
        Detection, ModelRuntime, OcrLine, OcrOptions, OcrRecognizer, OnnxPaddleOcrRecognizer,
        OrtModelRuntime, PureRustTemplateMatcher, TemplateImage, TemplateMatcher,
        DEFAULT_UID_MASK_RECT,
    },
    ENGINE_VERSION,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufReader, Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use zip::{write::SimpleFileOptions, ZipWriter};

#[derive(Default)]
struct RecordingSink {
    progress: Mutex<Vec<Progress>>,
    events: Mutex<Vec<LiveEvent>>,
}

impl EventSink for RecordingSink {
    fn progress(&self, progress: Progress) {
        self.progress.lock().unwrap().push(progress);
    }
    fn event(&self, event: LiveEvent) {
        self.events.lock().unwrap().push(event);
    }
}

fn make_inline_req(
    capture: Box<dyn CaptureBackend>,
    input: Arc<dyn InputBackend>,
    control: ExecutionControl,
    sink: Arc<dyn EventSink>,
) -> LuaRunRequest {
    LuaRunRequest {
        task_id: "test-task".into(),
        config: json!({ "count": 3 }),
        settings: json!({ "theme": "dark" }),
        run_id: Some("run-1".into()),
        last_scope: None,
        scripts_dir: None,
        assets_dir: None,
        data_dir: None,
        runtime_paths: HashMap::new(),
        ocr: None,
        model_runtime: None,
        storage: PluginStorage::in_memory().unwrap(),
        target: Some(WindowTarget::virtual_client(1280, 720)),
        win32_client: None,
        capture,
        input,
        keymap: KeyMap::default(),
        control,
        preview_enabled: Arc::new(AtomicBool::new(false)),
        sink,
        declared_retryable: true,
        is_test_mode: false,
        session_store: None,
    }
}

fn sample_manifest_json() -> Value {
    json!({
        "schemaVersion": 1,
        "gameId": "sandbox-demo",
        "name": "沙盒示例插件",
        "version": "0.4.0",
        "minEngineVersion": "0.4.0",
        "configVersion": 1,
        "entry": "scripts/main.lua",
        "taskId": "lua-flow",
        "description": "通用引擎无头示例",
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
            "mode": "virtual",
            "executable": ""
        },
        "dependencies": [
            {
                "id": "demo-data",
                "kind": "data",
                "version": "1.0.0",
                "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "sizeBytes": 128,
                "url": "https://example.com/demo.bin",
                "required": false
            }
        ],
        "tasks": [
            {
                "id": "demo-counter",
                "name": "计数任务",
                "category": "测试",
                "description": "计数并休眠",
                "retryable": true,
                "needsGame": false,
                "resident": false,
                "paramsSchema": [
                    {
                        "key": "steps",
                        "label": "步数",
                        "type": "integer",
                        "default": 3,
                        "min": 1,
                        "max": 20
                    },
                    {
                        "key": "mode",
                        "label": "模式",
                        "type": "select",
                        "default": "fast",
                        "options": [
                            { "value": "fast", "label": "快速" },
                            { "value": "slow", "label": "慢速" }
                        ]
                    },
                    {
                        "key": "hotkey",
                        "label": "热键",
                        "type": "hotkey",
                        "default": "E",
                        "forbidden": ["ESC"]
                    }
                ],
                "defaults": {}
            },
            {
                "id": "demo-long",
                "name": "长任务",
                "category": "测试",
                "description": "用于暂停与取消测试",
                "retryable": true,
                "needsGame": false,
                "resident": false,
                "paramsSchema": [],
                "defaults": {}
            }
        ],
        "presets": [
            {
                "id": "default",
                "name": "默认预设",
                "tasks": ["demo-counter"]
            }
        ]
    })
}

fn create_demo_pack(dir: &Path, main_lua: &str) {
    fs::create_dir_all(dir.join("scripts")).unwrap();
    fs::create_dir_all(dir.join("assets")).unwrap();
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&sample_manifest_json()).unwrap(),
    )
    .unwrap();
    fs::write(dir.join("scripts/main.lua"), main_lua).unwrap();
    fs::write(dir.join("assets/info.json"), r#"{"ok":true,"n":42}"#).unwrap();
}

#[test]
fn sandbox_blocks_dangerous_globals_and_keeps_safe_os() {
    let sink = Arc::new(RecordingSink::default());
    let req = make_inline_req(
        Box::new(VirtualCapture::new(64, 64)),
        Arc::new(VirtualInput::new()),
        ExecutionControl::new(),
        sink,
    );
    let script = r#"
        assert(io == nil, "io must be nil")
        assert(package == nil, "package must be nil")
        assert(debug == nil, "debug must be nil")
        assert(dofile == nil, "dofile must be nil")
        assert(loadfile == nil, "loadfile must be nil")
        assert(load == nil, "load must be nil")
        assert(os.execute == nil, "os.execute must be nil")
        assert(os.remove == nil, "os.remove must be nil")
        assert(os.getenv == nil, "os.getenv must be nil")
        assert(type(os.clock()) == "number")
        assert(type(os.time()) == "number")
        assert(type(os.date("%Y")) == "string")
        assert(type(os.difftime(10, 5)) == "number")
        return { success = true, message = "sandbox ok" }
    "#;
    let res = run_inline_script(script, req).unwrap();
    assert!(res.success, "expected success, got: {}", res.message);
}

#[test]
fn restricted_require_caches_and_rejects_escape() {
    let tmp = TempDir::new().unwrap();
    let scripts = tmp.path().join("scripts");
    fs::create_dir_all(scripts.join("sub")).unwrap();
    fs::write(tmp.path().join("outside.lua"), "return 'escaped'").unwrap();
    fs::write(
        scripts.join("counter.lua"),
        "local M = { hits = (rawget(_G, '_h') or 0) + 1 }; _G._h = M.hits; return M",
    )
    .unwrap();
    fs::write(scripts.join("sub/init.lua"), "return { name = 'sub' }").unwrap();

    let mut req = make_inline_req(
        Box::new(VirtualCapture::new(64, 64)),
        Arc::new(VirtualInput::new()),
        ExecutionControl::new(),
        Arc::new(RecordingSink::default()),
    );
    req.scripts_dir = Some(scripts);

    let script = r#"
        local a = require("counter")
        local b = require("counter")
        assert(a == b and a.hits == 1, "require must cache module")
        assert(require("sub").name == "sub", "require must resolve init.lua")

        for _, bad in ipairs({"../outside", "..\\outside", "/etc/passwd", "C:/Windows/win.ini", "evil.dll"}) do
            local ok, err = pcall(require, bad)
            assert(not ok, "must reject: " .. bad)
            assert(om.error_kind(err) == "validation", "expected validation for " .. bad)
            assert(err.kind == "validation", "err.kind must be validation")
        end
        return { success = true, message = "require ok" }
    "#;
    let res = run_inline_script(script, req).unwrap();
    assert!(res.success, "require test failed: {}", res.message);
}

#[test]
fn hook_cancellation_breaks_infinite_loop_even_with_pcall() {
    let control = ExecutionControl::new();
    let cancel_handle = control.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(60));
        cancel_handle.cancel();
    });

    let req = make_inline_req(
        Box::new(VirtualCapture::new(64, 64)),
        Arc::new(VirtualInput::new()),
        control,
        Arc::new(RecordingSink::default()),
    );
    // 故意用 pcall 吞掉取消错误，验证后续 Hook 与 om.* 调用仍会强制终止。
    let script = r#"
        local swallowed = 0
        while swallowed < 5 do
            local ok, err = pcall(function()
                while true do
                    local x = 1 + 1
                end
            end)
            if not ok and om.error_kind(err) == "cancelled" then
                swallowed = swallowed + 1
                -- 吞错后调用 om.* 必须立即再次抛 cancelled
                local ok2, err2 = pcall(om.task.log, "info", "after cancel")
                assert(not ok2 and om.error_kind(err2) == "cancelled")
            end
        end
        while true do end
    "#;
    let start = Instant::now();
    let res = run_inline_script(script, req).unwrap();
    assert!(!res.success);
    assert!(!res.retryable);
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "cancellation took too long"
    );
}

#[test]
fn pause_and_resume_blocks_until_resumed() {
    let control = ExecutionControl::new();
    control.set_paused(true);

    let resume_handle = control.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(120));
        resume_handle.set_paused(false);
    });

    let req = make_inline_req(
        Box::new(VirtualCapture::new(64, 64)),
        Arc::new(VirtualInput::new()),
        control,
        Arc::new(RecordingSink::default()),
    );
    let start = Instant::now();
    let res = run_inline_script("om.task.sleep(20); return { success = true }", req).unwrap();
    assert!(res.success);
    assert!(
        start.elapsed() >= Duration::from_millis(100),
        "expected pause to hold execution"
    );
}

#[test]
fn held_input_guard_releases_on_cancel_and_lua_error() {
    // 1. 取消时补发 KEY_UP
    let vinput = Arc::new(VirtualInput::new());
    let log = vinput.log();
    let control = ExecutionControl::new();
    let cancel_handle = control.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(70));
        cancel_handle.cancel();
    });
    let req = make_inline_req(
        Box::new(VirtualCapture::new(64, 64)),
        vinput,
        control,
        Arc::new(RecordingSink::default()),
    );
    let res = run_inline_script(r#"om.input.hold_key("E", 5000)"#, req).unwrap();
    assert!(!res.success);
    let events = log.lock().unwrap().clone();
    assert_eq!(
        events,
        vec![
            InputEvent::Key {
                vk: b'E' as u16,
                down: true
            },
            InputEvent::Key {
                vk: b'E' as u16,
                down: false
            },
        ]
    );

    // 2. inspect 回调抛错时补发 KEY_UP
    let vinput2 = Arc::new(VirtualInput::new());
    let log2 = vinput2.log();
    let req2 = make_inline_req(
        Box::new(VirtualCapture::new(64, 64)),
        vinput2,
        ExecutionControl::new(),
        Arc::new(RecordingSink::default()),
    );
    let res2 = run_inline_script(
        r#"om.input.hold_key("SPACE", 2000, function() error("inspect failed") end)"#,
        req2,
    )
    .unwrap();
    assert!(!res2.success);
    let events2 = log2.lock().unwrap().clone();
    assert_eq!(
        events2,
        vec![
            InputEvent::Key {
                vk: 0x20,
                down: true
            },
            InputEvent::Key {
                vk: 0x20,
                down: false
            },
        ]
    );

    // 3. inspect 返回 false 提前松开
    let vinput3 = Arc::new(VirtualInput::new());
    let log3 = vinput3.log();
    let req3 = make_inline_req(
        Box::new(VirtualCapture::new(64, 64)),
        vinput3,
        ExecutionControl::new(),
        Arc::new(RecordingSink::default()),
    );
    let start = Instant::now();
    let res3 = run_inline_script(
        r#"
        local n = 0
        om.input.hold_mouse(0.5, 0.5, 5000, function()
            n = n + 1
            return n < 2
        end)
        return { success = true }
        "#,
        req3,
    )
    .unwrap();
    assert!(res3.success);
    assert!(start.elapsed() < Duration::from_secs(1));
    let events3 = log3.lock().unwrap().clone();
    assert_eq!(
        events3,
        vec![
            InputEvent::MouseButton {
                button: MouseButton::Left,
                down: true,
                x: 0.5,
                y: 0.5
            },
            InputEvent::MouseButton {
                button: MouseButton::Left,
                down: false,
                x: 0.5,
                y: 0.5
            },
        ]
    );
}

#[test]
fn geometry_coordinate_mapping_and_validation() {
    let pt = NormPoint::from_ref(960.0, 540.0, 1920.0, 1080.0).unwrap();
    assert_eq!(pt.to_pixel(1280, 720), (640, 360));
    assert_eq!(NormPoint::new(1.0, 0.5).unwrap_err().kind, ErrorKind::Validation);
    assert_eq!(NormPoint::new(-0.1, 0.5).unwrap_err().kind, ErrorKind::Validation);

    let rect = NormRect::from_ref(192.0, 108.0, 384.0, 216.0, 1920.0, 1080.0).unwrap();
    let px = rect.to_pixel(1000, 1000);
    assert_eq!((px.x, px.y, px.w, px.h), (100, 100, 200, 200));
    assert_eq!(
        NormRect::new(0.8, 0.0, 0.3, 0.5).unwrap_err().kind,
        ErrorKind::Validation
    );
}

#[test]
fn manifest_validation_positive_negative_and_ompkg_zip() {
    let good_bytes = serde_json::to_vec(&sample_manifest_json()).unwrap();
    let manifest = PackManifest::parse_json(&good_bytes).unwrap();
    manifest.check_engine_version(ENGINE_VERSION).unwrap();
    assert_eq!(
        manifest.check_engine_version("0.3.9").unwrap_err().kind,
        ErrorKind::Validation
    );

    // paramsSchema 补默认值与类型校验
    let normalized = manifest.validate_task_params("demo-counter", &json!({})).unwrap();
    assert_eq!(normalized["steps"], 3);
    assert_eq!(normalized["mode"], "fast");
    assert_eq!(normalized["hotkey"], "E");

    assert!(manifest
        .validate_task_params("demo-counter", &json!({ "steps": 999 }))
        .is_err());
    assert!(manifest
        .validate_task_params("demo-counter", &json!({ "mode": "invalid" }))
        .is_err());
    assert!(manifest
        .validate_task_params("demo-counter", &json!({ "hotkey": "ESC" }))
        .is_err());

    // 反例：非法 gameId / 非法 SemVer / 非 HTTPS 依赖 / recommendedCapture 不在列表中
    for mutate in [
        Box::new(|v: &mut Value| v["gameId"] = json!("Bad_ID")) as Box<dyn Fn(&mut Value)>,
        Box::new(|v: &mut Value| v["version"] = json!("not-semver")),
        Box::new(|v: &mut Value| v["schemaVersion"] = json!(2)),
        Box::new(|v: &mut Value| v["capabilities"]["recommendedCapture"] = json!("wgc")),
        Box::new(|v: &mut Value| v["dependencies"][0]["url"] = json!("http://insecure.example/a")),
        Box::new(|v: &mut Value| v["entry"] = json!("../evil.lua")),
    ] {
        let mut bad = sample_manifest_json();
        mutate(&mut bad);
        let bytes = serde_json::to_vec(&bad).unwrap();
        assert!(PackManifest::parse_json(&bytes).is_err());
    }

    // 打包为 .ompkg 并加载
    let tmp = TempDir::new().unwrap();
    let pkg_path = tmp.path().join("demo.ompkg");
    {
        let file = File::create(&pkg_path).unwrap();
        let mut zip = ZipWriter::new(file);
        let opts = SimpleFileOptions::default();
        zip.start_file("manifest.json", opts).unwrap();
        zip.write_all(&good_bytes).unwrap();
        zip.start_file("scripts/main.lua", opts).unwrap();
        zip.write_all(b"return { tasks = {} }").unwrap();
        zip.finish().unwrap();
    }
    let peeked = read_manifest_from_ompkg(&pkg_path).unwrap();
    assert_eq!(peeked.game_id, "sandbox-demo");
    let loaded = LoadedPackage::from_ompkg(&pkg_path, &tmp.path().join("unpacked")).unwrap();
    assert_eq!(loaded.manifest.version, "0.4.0");
}

#[test]
fn virtual_capture_and_input_full_lua_workflow() {
    let frames = VirtualFrames::default();
    let mut frame = Frame::solid(200, 100, [10, 200, 30], 1);
    frame.set_rgb(100, 50, [250, 10, 20]);
    frames.push(frame);

    let vcap = VirtualCapture::with_frames(200, 100, frames);
    let vinput = Arc::new(VirtualInput::new());
    let log = vinput.log();
    let sink = Arc::new(RecordingSink::default());

    let req = make_inline_req(
        Box::new(vcap),
        vinput,
        ExecutionControl::new(),
        Arc::clone(&sink) as Arc<dyn EventSink>,
    );
    req.preview_enabled.store(true, Ordering::Release);

    let script = r#"
        local info = om.window.ensure_ready()
        assert(info.width == 1280 and info.capture_backend == "virtual" and info.input_backend == "virtual")
        assert(om.window.is_foreground() == true)

        om.task.watch("count", 1, "计数")
        om.task.log("info", "开始采样")
        om.task.progress("准备完成")

        local skipped = om.task.step("optional", function()
            return "skipped"
        end)
        assert(skipped == "skipped")

        om.task.step("inspect", function()
            local f <close> = om.window.capture()
            assert(f.width == 200 and f.height == 100)
            local r, g, b = om.vision.pixel_rgb(f, 0.5, 0.5)
            assert(r == 250 and g == 10 and b == 20)
            local box = om.vision.box(0, 0, 0.4, 1.0)
            local pct = om.vision.color_percent(f, box, { r = {0, 20}, g = {190, 210}, b = {20, 40} })
            assert(pct > 0.99)
        end)

        om.input.set_keymap({ interact = "F" })
        om.input.key_press("interact", 1)
        om.input.click_box(om.vision.box(0.2, 0.2, 0.2, 0.2), { hold_ms = 0 })

        om.storage.set("demo:k1", { v = 42 })
        om.storage.set("demo:k2", "hello")
        assert(om.storage.get("demo:k1").v == 42)
        assert(#om.storage.keys("demo:") == 2)
        assert(om.storage.delete("demo:k1") == true)

        local f2 <close> = om.window.capture()
        local ok, err = pcall(om.vision.yolo_detect, f2, "missing-model")
        assert(not ok and err.kind == "dependency_missing" and om.error_kind(err) == "dependency_missing")

        return { success = true, message = "all green" }
    "#;
    let res = run_inline_script(script, req).unwrap();
    assert!(res.success, "workflow failed: {}", res.message);

    // 验证输入事件
    let events = log.lock().unwrap().clone();
    assert!(events.iter().any(|e| matches!(e, InputEvent::Key { vk, down: true } if *vk == b'F' as u16)));
    assert!(events.iter().any(|e| matches!(e, InputEvent::Key { vk, down: false } if *vk == b'F' as u16)));

    // 验证进度与实时事件（含 FramePreview）
    let progress = sink.progress.lock().unwrap().clone();
    assert!(progress.iter().any(|p| matches!(
        p,
        Progress::Step { id, status: StepStatus::Skipped, .. } if id == "optional"
    )));
    let live = sink.events.lock().unwrap().clone();
    assert!(live.iter().any(|e| matches!(e, LiveEvent::Var { key, .. } if key == "count")));
    assert!(live.iter().any(|e| matches!(e, LiveEvent::FramePreview { jpeg_base64, .. } if !jpeg_base64.is_empty())));
}

#[test]
fn mark_unknown_forces_retryable_false() {
    let req = make_inline_req(
        Box::new(VirtualCapture::new(64, 64)),
        Arc::new(VirtualInput::new()),
        ExecutionControl::new(),
        Arc::new(RecordingSink::default()),
    );
    let res = run_inline_script(
        r#"
        om.task.mark_unknown("已提交但结果未确认")
        error("after unknown")
        "#,
        req,
    )
    .unwrap();
    assert!(!res.success);
    assert!(!res.retryable, "mark_unknown must force retryable = false");
}

/// 通道驱动的 `BufRead` / `Write`，供 runner 无头并发测试（run / pause / cancel）。
struct ChannelReader {
    rx: mpsc::Receiver<Vec<u8>>,
    buf: Vec<u8>,
    pos: usize,
}

impl Read for ChannelReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.pos >= self.buf.len() {
            match self.rx.recv() {
                Ok(chunk) => {
                    self.buf = chunk;
                    self.pos = 0;
                }
                Err(_) => return Ok(0),
            }
        }
        let n = (self.buf.len() - self.pos).min(out.len());
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

struct ChannelWriter {
    tx: mpsc::Sender<Output>,
    pending: Vec<u8>,
}

impl Write for ChannelWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(buf);
        while let Some(idx) = self.pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=idx).collect();
            let mut cursor = Cursor::new(line);
            if let Some(msg) = read_frame::<Output>(&mut cursor)? {
                let _ = self.tx.send(msg);
            }
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn runner_pipe_handles_describe_validate_run_pause_cancel_and_migrate() {
    let tmp = TempDir::new().unwrap();
    let main_lua = r#"
        local M = { tasks = {} }
        M.tasks["demo-counter"] = function(cfg)
            om.task.watch("steps", cfg.steps, "步数")
            local info = om.asset.read_json("info.json")
            assert(info.ok and info.n == 42)
            return { success = true, message = "done:" .. tostring(cfg.steps) }
        end
        M.tasks["demo-long"] = function(_cfg)
            om.task.watch("phase", "started")
            om.task.sleep(5000)
            return { success = true, message = "never" }
        end
        function M.migrate_config(old_ver, kind, data)
            data.migratedFrom = old_ver
            data.targetKind = kind
            return data
        end
        return M
    "#;
    create_demo_pack(tmp.path(), main_lua);

    let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>();
    let (out_tx, out_rx) = mpsc::channel::<Output>();

    let server = thread::spawn(move || {
        let reader = BufReader::new(ChannelReader {
            rx: in_rx,
            buf: Vec::new(),
            pos: 0,
        });
        let writer = ChannelWriter {
            tx: out_tx,
            pending: Vec::new(),
        };
        serve_io(reader, writer)
    });

    let ctx = LuaContext {
        pack_dir: tmp.path().to_string_lossy().to_string(),
        data_dir: Some(tmp.path().join("data").to_string_lossy().to_string()),
        ..Default::default()
    };

    let send = |msg: Input| in_tx.send(encode_frame(&msg).unwrap()).unwrap();
    let recv_complete = |expected_id: u64| -> Result<Reply, String> {
        loop {
            let msg = out_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            if let Output::Complete { id, result } = msg {
                assert_eq!(id, expected_id);
                return result;
            }
        }
    };

    // 1. Describe
    send(Input::Request {
        id: 1,
        protocol: PROTOCOL_VERSION,
        game_id: "sandbox-demo".into(),
        context: ctx.clone(),
        action: Action::Describe,
    });
    assert!(matches!(recv_complete(1).unwrap(), Reply::Manifest(m) if m.game_id == "sandbox-demo"));

    // 2. Validate & Run demo-counter
    send(Input::Request {
        id: 2,
        protocol: PROTOCOL_VERSION,
        game_id: "sandbox-demo".into(),
        context: ctx.clone(),
        action: Action::Validate {
            task_id: "demo-counter".into(),
            config: json!({ "steps": 5 }),
        },
    });
    assert!(matches!(recv_complete(2).unwrap(), Reply::Valid));

    send(Input::Request {
        id: 3,
        protocol: PROTOCOL_VERSION,
        game_id: "sandbox-demo".into(),
        context: ctx.clone(),
        action: Action::Run {
            task_id: "demo-counter".into(),
            config: json!({ "steps": 5 }),
            launch_on_demand: false,
            preview_enabled: false,
        },
    });
    match recv_complete(3).unwrap() {
        Reply::Task(r) => {
            assert!(r.success, "demo-counter failed: {}", r.message);
            assert_eq!(r.message, "done:5");
        }
        other => panic!("unexpected reply: {other:?}"),
    }

    // 3. Run demo-long -> Pause -> Resume -> Cancel
    send(Input::Request {
        id: 4,
        protocol: PROTOCOL_VERSION,
        game_id: "sandbox-demo".into(),
        context: ctx.clone(),
        action: Action::Run {
            task_id: "demo-long".into(),
            config: json!({}),
            launch_on_demand: false,
            preview_enabled: false,
        },
    });
    // 等待脚本启动事件
    loop {
        let msg = out_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if matches!(
            msg,
            Output::Event {
                id: 4,
                event: LiveEvent::Var { ref key, .. }
            } if key == "phase"
        ) {
            break;
        }
    }

    send(Input::Pause {
        id: 4,
        paused: true,
    });
    let paused_evt = out_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(
        paused_evt,
        Output::Event {
            id: 4,
            event: LiveEvent::Paused { paused: true }
        }
    );

    send(Input::Pause {
        id: 4,
        paused: false,
    });
    let resumed_evt = out_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(
        resumed_evt,
        Output::Event {
            id: 4,
            event: LiveEvent::Paused { paused: false }
        }
    );

    send(Input::Cancel { id: 4 });
    match recv_complete(4).unwrap() {
        Reply::Task(r) => {
            assert!(!r.success);
            assert!(!r.retryable);
        }
        other => panic!("unexpected reply: {other:?}"),
    }

    // 4. Migrate
    send(Input::Request {
        id: 5,
        protocol: PROTOCOL_VERSION,
        game_id: "sandbox-demo".into(),
        context: ctx,
        action: Action::Migrate {
            from_version: 1,
            target_kind: MigrateTarget::Profile,
            data: json!({ "a": 1 }),
        },
    });
    match recv_complete(5).unwrap() {
        Reply::Migrated(v) => {
            assert_eq!(v["migratedFrom"], 1);
            assert_eq!(v["targetKind"], "profile");
            assert_eq!(v["a"], 1);
        }
        other => panic!("unexpected reply: {other:?}"),
    }

    drop(in_tx);
    assert_eq!(server.join().unwrap(), 0);
}

#[test]
fn live_event_json_matches_frontend_camel_case_schema() {
    let log = serde_json::to_value(LiveEvent::Log {
        ts_ms: 123,
        level: "info".into(),
        target: "demo".into(),
        message: "hi".into(),
    })
    .unwrap();
    assert_eq!(log["kind"], "log");
    assert_eq!(log["tsMs"], 123);

    let frame = serde_json::to_value(LiveEvent::FramePreview {
        ts_ms: 456,
        width: 320,
        height: 180,
        jpeg_base64: "abc".into(),
        overlays: vec![],
    })
    .unwrap();
    assert_eq!(frame["kind"], "framePreview");
    assert_eq!(frame["tsMs"], 456);
    assert_eq!(frame["jpegBase64"], "abc");

    let paused = serde_json::to_value(LiveEvent::Paused { paused: true }).unwrap();
    assert_eq!(paused["kind"], "paused");
    assert_eq!(paused["paused"], true);
}

#[test]
fn hidden_unfocusable_win32_window_print_window_and_message_input() {
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, WPARAM},
            Graphics::Gdi::{BeginPaint, CreateSolidBrush, EndPaint, FillRect, PAINTSTRUCT},
            System::LibraryLoader::GetModuleHandleW,
            UI::WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
                PostMessageW, PostQuitMessage, RegisterClassW, TranslateMessage, MSG, WM_CLOSE,
                WM_KEYDOWN, WM_KEYUP, WM_PAINT, WNDCLASSW, WS_DISABLED, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_POPUP,
            },
        },
    };

    static GOT_KEYDOWN: AtomicBool = AtomicBool::new(false);
    static GOT_KEYUP: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let brush = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00336699));
                let _ = FillRect(hdc, &ps.rcPaint, brush);
                let _ = windows::Win32::Graphics::Gdi::DeleteObject(brush.into());
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_KEYDOWN => {
                if wparam.0 == b'A' as usize {
                    GOT_KEYDOWN.store(true, Ordering::Release);
                }
                LRESULT(0)
            }
            WM_KEYUP => {
                if wparam.0 == b'A' as usize {
                    GOT_KEYUP.store(true, Ordering::Release);
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    let (tx, rx) = mpsc::channel::<isize>();
    let ui_thread = thread::spawn(move || unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        let class_name: Vec<u16> = "OmEngineHiddenTestWnd\0".encode_utf16().collect();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
        // 不设 WS_VISIBLE、设 WS_DISABLED + WS_EX_NOACTIVATE + WS_EX_TOOLWINDOW：不可见且绝不抢焦点。
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(class_name.as_ptr()),
            WS_POPUP | WS_DISABLED,
            -32000,
            -32000,
            160,
            120,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .unwrap();
        tx.send(hwnd.0 as isize).unwrap();

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });

    let hwnd_raw = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let target = WindowTarget::win32(hwnd_raw, std::process::id()).unwrap();

    // 验证 PrintWindowCapture 可抓取该不可见测试窗口
    let mut cap = PrintWindowCapture::new();
    cap.open(&target).unwrap();
    let frame = cap.capture(&target).unwrap();
    assert_eq!((frame.width, frame.height), (160, 120));
    cap.close();

    // 验证 WindowMessageInput 定向投递按键消息
    let input = WindowMessageInput::new();
    input.preflight(&target).unwrap();
    input.key_event(&target, b'A' as u16, true).unwrap();
    input.key_event(&target, b'A' as u16, false).unwrap();

    let deadline = Instant::now() + Duration::from_secs(2);
    while !(GOT_KEYDOWN.load(Ordering::Acquire) && GOT_KEYUP.load(Ordering::Acquire))
        && Instant::now() < deadline
    {
        thread::sleep(Duration::from_millis(10));
    }

    unsafe {
        let _ = PostMessageW(
            Some(HWND(hwnd_raw as *mut _)),
            WM_CLOSE,
            WPARAM(0),
            LPARAM(0),
        );
    }
    ui_thread.join().unwrap();

    assert!(GOT_KEYDOWN.load(Ordering::Acquire), "expected WM_KEYDOWN");
    assert!(GOT_KEYUP.load(Ordering::Acquire), "expected WM_KEYUP");
}

/// 生成带有明显纹理图案的测试帧并在指定坐标按归一化比例绘制特征图案（模拟不同分辨率下的同一 UI 图标）。
fn draw_pattern(frame: &mut Frame, ox: u32, oy: u32, w: u32, h: u32) {
    for dy in 0..h {
        for dx in 0..w {
            let u = (dx as f32 + 0.5) / w as f32;
            let v = (dy as f32 + 0.5) / h as f32;
            let du = u - 0.5;
            let dv = v - 0.5;
            let dist = (du * du + dv * dv).sqrt();
            let rgb = if dist < 0.24 {
                [240, 200, 40]
            } else if (((u * 6.0) as u32) + ((v * 6.0) as u32)) % 2 == 0 {
                [40, 150, 230]
            } else {
                [220, 60, 90]
            };
            frame.set_rgb(ox + dx, oy + dy, rgb);
        }
    }
}

fn make_textured_bg(width: u32, height: u32) -> Frame {
    let mut bgra = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let r = ((x * 7 + y * 3) % 60 + 20) as u8;
            let g = ((x * 5 + y * 11) % 60 + 25) as u8;
            let b = ((x * 13 + y * 7) % 60 + 30) as u8;
            bgra.extend_from_slice(&[b, g, r, 255]);
        }
    }
    Frame::new(width, height, bgra, 1).unwrap()
}

#[test]
fn pure_rust_template_matching_1080p_and_1440p_roi_accuracy_and_speed() {
    let matcher = PureRustTemplateMatcher::new();

    // 1. 1080p ROI 匹配
    let mut frame_1080 = make_textured_bg(1920, 1080);
    draw_pattern(&mut frame_1080, 1020, 460, 48, 48);
    let tpl_rect = NormRect::from_ref(1020.0, 460.0, 48.0, 48.0, 1920.0, 1080.0).unwrap();
    let tpl_png = crop_frame_png(&frame_1080, tpl_rect).unwrap();
    let tpl = TemplateImage::from_png_bytes(&tpl_png).unwrap();

    let roi_1080 = NormRect::from_ref(860.0, 340.0, 360.0, 280.0, 1920.0, 1080.0).unwrap();
    let start_1080 = Instant::now();
    let hits_1080 = matcher
        .match_image(&frame_1080, &tpl, Some(roi_1080), 0.92, 5)
        .unwrap();
    let elapsed_1080 = start_1080.elapsed();
    assert_eq!(hits_1080.len(), 1);
    assert!(hits_1080[0].score > 0.99, "score={}", hits_1080[0].score);
    let px = hits_1080[0].rect.to_pixel(1920, 1080);
    assert!(px.x.abs_diff(1020) <= 1 && px.y.abs_diff(460) <= 1);
    // 也验证 TemplateMatcher trait 接口
    let trait_hit = matcher
        .match_template(&frame_1080, &tpl_png, Some(roi_1080), 0.92)
        .unwrap()
        .unwrap();
    assert!(trait_hit.score > 0.99);

    // 2. 1440p 跨分辨率自动缩放匹配（模板仍为 1080p 基准，帧为 2560×1440，缩放比 4/3 -> 64×64）
    let mut frame_1440 = make_textured_bg(2560, 1440);
    let target_x = 1360u32;
    let target_y = 613u32;
    draw_pattern(&mut frame_1440, target_x, target_y, 64, 64);

    let roi_1440 = NormRect::from_ref(1140.0, 460.0, 480.0, 360.0, 2560.0, 1440.0).unwrap();
    let start_1440 = Instant::now();
    let hits_1440 = matcher
        .match_image(&frame_1440, &tpl, Some(roi_1440), 0.80, 5)
        .unwrap();
    let elapsed_1440 = start_1440.elapsed();
    assert!(!hits_1440.is_empty(), "1440p 跨分辨率缩放未命中");
    assert!(
        hits_1440[0].score > 0.85,
        "1440p score too low: {}",
        hits_1440[0].score
    );
    let px_1440 = hits_1440[0].rect.to_pixel(2560, 1440);
    assert!(
        px_1440.x.abs_diff(target_x) <= 2 && px_1440.y.abs_diff(target_y) <= 2,
        "1440p mismatch: got ({}, {}), expected ({target_x}, {target_y})",
        px_1440.x,
        px_1440.y
    );

    // 输出耗时便于核对性能（debug 模式较慢，release 模式一般在数毫秒内）
    eprintln!(
        "[bench] 1080p ROI match: {:?}, 1440p scaled ROI match: {:?}",
        elapsed_1080, elapsed_1440
    );
}

#[test]
fn template_matching_alpha_mask_and_multi_target_nms() {
    let matcher = PureRustTemplateMatcher::new();

    // 1. Alpha 掩码忽略测试：制作 32×32 模板，外围边框透明（alpha=0），中心 20×20 不透明
    let mut frame = make_textured_bg(320, 240);
    draw_pattern(&mut frame, 100, 80, 32, 32);

    let mut rgba_masked = Vec::with_capacity(32 * 32 * 4);
    let mut rgba_opaque = Vec::with_capacity(32 * 32 * 4);
    for dy in 0..32u32 {
        for dx in 0..32u32 {
            let rgb = frame.rgb_at(100 + dx, 80 + dy).unwrap();
            let in_center = (6..26).contains(&dx) && (6..26).contains(&dy);
            rgba_masked.extend_from_slice(&[rgb[0], rgb[1], rgb[2], if in_center { 255 } else { 0 }]);
            rgba_opaque.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    // 破坏帧中模板外围边框区域（用截然不同的反色），保留中心 20×20
    for dy in 0..32u32 {
        for dx in 0..32u32 {
            let in_center = (6..26).contains(&dx) && (6..26).contains(&dy);
            if !in_center {
                frame.set_rgb(100 + dx, 80 + dy, [10, 250, 10]);
            }
        }
    }

    let tpl_masked = TemplateImage::from_rgba(32, 32, rgba_masked, 320, 240).unwrap();
    let tpl_opaque = TemplateImage::from_rgba(32, 32, rgba_opaque, 320, 240).unwrap();

    let hits_masked = matcher
        .match_image(&frame, &tpl_masked, None, 0.95, 3)
        .unwrap();
    assert_eq!(hits_masked.len(), 1);
    assert!(hits_masked[0].score > 0.99);

    let hits_opaque = matcher
        .match_image(&frame, &tpl_opaque, None, 0.95, 3)
        .unwrap();
    assert!(hits_opaque.is_empty(), "无掩码时外围变化应导致高阈值不命中");

    // 2. 多目标 NMS 测试：同帧放置 3 个相同图案
    let mut multi_frame = make_textured_bg(400, 300);
    let positions = [(30u32, 40u32), (180, 90), (300, 200)];
    for &(px, py) in &positions {
        draw_pattern(&mut multi_frame, px, py, 32, 32);
    }
    let tpl_png = crop_frame_png(
        &multi_frame,
        NormRect::from_ref(30.0, 40.0, 32.0, 32.0, 400.0, 300.0).unwrap(),
    )
    .unwrap();
    let multi_tpl = TemplateImage::from_png_bytes_with_ref(&tpl_png, 400, 300).unwrap();
    let hits = matcher
        .match_image(&multi_frame, &multi_tpl, None, 0.95, 5)
        .unwrap();
    assert_eq!(hits.len(), 3, "应命中 3 个不重叠目标，实际命中 {}", hits.len());
    for win in hits.windows(2) {
        assert!(win[0].score >= win[1].score, "结果必须按分数降序");
    }
    for &(ex, ey) in &positions {
        assert!(
            hits.iter().any(|h| {
                let p = h.rect.to_pixel(400, 300);
                p.x.abs_diff(ex) <= 1 && p.y.abs_diff(ey) <= 1
            }),
            "缺少目标 ({ex}, {ey})"
        );
    }
}

#[test]
fn uid_mask_blacks_out_only_masked_region_and_overlay_draws_border() {
    let original = make_textured_bg(200, 100);
    let mut masked = original.clone();
    apply_mask(&mut masked, DEFAULT_UID_MASK_RECT);

    let px_rect = DEFAULT_UID_MASK_RECT.to_pixel(200, 100);
    for y in 0..100u32 {
        for x in 0..200u32 {
            let in_mask = x >= px_rect.x
                && x < px_rect.x + px_rect.w
                && y >= px_rect.y
                && y < px_rect.y + px_rect.h;
            let got = masked.rgb_at(x, y).unwrap();
            if in_mask {
                assert_eq!(got, [0, 0, 0], "遮罩区域 ({x},{y}) 必须为纯黑");
            } else {
                assert_eq!(
                    got,
                    original.rgb_at(x, y).unwrap(),
                    "遮罩外像素 ({x},{y}) 不应被修改"
                );
            }
        }
    }

    // 叠加框与 PNG 编解码往返
    let drawn = draw_overlays(
        &original,
        &[OverlayBox {
            x: 0.25,
            y: 0.2,
            w: 0.5,
            h: 0.5,
            label: Some("target".into()),
            color: Some("#ff3366".into()),
        }],
    );
    assert_eq!(drawn.rgb_at(50, 20).unwrap(), [0xff, 0x33, 0x66]);
    assert_eq!(
        drawn.rgb_at(100, 45).unwrap(),
        original.rgb_at(100, 45).unwrap(),
        "框内部不应被填充"
    );

    let png = encode_png(&drawn).unwrap();
    let decoded = decode_png_to_frame(&png).unwrap();
    assert_eq!((decoded.width, decoded.height), (200, 100));
    assert_eq!(decoded.rgb_at(50, 20).unwrap(), [0xff, 0x33, 0x66]);
}

#[test]
fn features_json_roundtrip_and_lua_vision_end_to_end() {
    let tmp = TempDir::new().unwrap();
    let assets_dir = tmp.path().join("assets");
    let templates_dir = assets_dir.join("templates");
    let data_dir = tmp.path().join("data");
    fs::create_dir_all(&templates_dir).unwrap();

    // 准备 320×180 测试帧与模板文件
    let mut frame = make_textured_bg(320, 180);
    draw_pattern(&mut frame, 96, 54, 32, 32);
    let feat_rect = NormRect::from_ref(96.0, 54.0, 32.0, 32.0, 320.0, 180.0).unwrap();
    let roi_rect = NormRect::from_ref(64.0, 36.0, 128.0, 90.0, 320.0, 180.0).unwrap();
    let tpl_png = crop_frame_png(&frame, feat_rect).unwrap();
    fs::write(templates_dir.join("btn_claim.png"), &tpl_png).unwrap();

    let mut catalog = FeatureCatalog {
        reference_width: 320,
        reference_height: 180,
        ..Default::default()
    };
    catalog.boxes.insert("claim_roi".into(), roi_rect);
    catalog.features.insert(
        "btn_claim".into(),
        FeatureSpec {
            template: "templates/btn_claim.png".into(),
            r#box: Some(roi_rect),
            threshold: 0.9,
            ref_width: None,
            ref_height: None,
            preprocess: None,
            h_variance: None,
            v_variance: None,
            h_center: None,
            v_center: None,
            description: "领取按钮".into(),
        },
    );
    let features_path = assets_dir.join("features.json");
    catalog.save_to_file(&features_path).unwrap();

    // 校验读写往返
    let reloaded = FeatureCatalog::load_from_file(&features_path).unwrap();
    assert_eq!(reloaded, catalog);

    let frames = VirtualFrames::default();
    frames.push(frame);
    let vcap = VirtualCapture::with_frames(320, 180, frames);
    let sink = Arc::new(RecordingSink::default());

    let mut req = make_inline_req(
        Box::new(vcap),
        Arc::new(VirtualInput::new()),
        ExecutionControl::new(),
        Arc::clone(&sink) as Arc<dyn EventSink>,
    );
    req.assets_dir = Some(assets_dir);
    req.data_dir = Some(data_dir.clone());

    let script = r##"
        local b = om.asset.box("claim_roi")
        assert(b.w > 0.39 and b.h > 0.49)

        local feat = om.asset.feature("btn_claim")
        assert(feat.name == "btn_claim")
        assert(feat.template == "templates/btn_claim.png")
        assert(feat.threshold > 0.89)
        assert(feat.description == "领取按钮")
        assert(feat.box ~= nil)

        local f <close> = om.window.capture()

        -- 单个特征名匹配（自动使用特征自带 box 与 threshold）
        local hits1 = om.vision.find_template(f, "btn_claim")
        assert(#hits1 == 1, "expected 1 hit, got " .. tostring(#hits1))
        assert(hits1[1].name == "btn_claim")
        assert(hits1[1].score > 0.99)

        -- 数组形式 + 显式 opts（命中内存缓存）
        local hits2 = om.vision.find_template(f, { "btn_claim" }, { box = b, threshold = 0.95, max_results = 2 })
        assert(#hits2 == 1 and hits2[1].score > 0.99)

        -- 保存带叠加框调试截图
        local saved = om.vision.save_debug(f, "claim_check", {
            { x = hits1[1].x, y = hits1[1].y, w = hits1[1].w, h = hits1[1].h, label = "btn_claim", color = "#00ff88" }
        })
        assert(type(saved) == "string" and #saved > 0)
        return { success = true, message = saved }
    "##;

    let res = run_inline_script(script, req).unwrap();
    assert!(res.success, "Lua vision workflow failed: {}", res.message);

    // 验证调试 PNG 已落盘并包含绘制的绿色边框
    let saved_path = Path::new(&res.message);
    assert!(saved_path.is_file(), "debug PNG not found: {}", res.message);
    assert!(saved_path.starts_with(data_dir.join("debug")));
    let saved_bytes = fs::read(saved_path).unwrap();
    let saved_frame = decode_png_to_frame(&saved_bytes).unwrap();
    assert_eq!((saved_frame.width, saved_frame.height), (320, 180));

    // 验证同时推送了 LiveEvent::FramePreview
    let live = sink.events.lock().unwrap().clone();
    assert!(live.iter().any(|e| matches!(
        e,
        LiveEvent::FramePreview { overlays, jpeg_base64, .. }
            if !jpeg_base64.is_empty() && overlays.len() == 1 && overlays[0].label.as_deref() == Some("btn_claim")
    )));
}

#[test]
fn ocr_color_mask_and_digits_only_preprocessing() {
    // 2x2 BGRA 图像：
    // (0,0) RGB=(240, 245, 250) -> 落在范围内，保留
    // (1,0) RGB=(10, 20, 30)    -> 超出范围，涂黑
    // (0,1) RGB=(200, 200, 200) -> 边界命中，保留
    // (1,1) RGB=(255, 100, 100) -> G/B 超出范围，涂黑
    let bgra = vec![
        250, 245, 240, 255, // (0,0)
        30, 20, 10, 255, // (1,0)
        200, 200, 200, 255, // (0,1)
        100, 100, 255, 255, // (1,1)
    ];
    let range = [(200, 255), (200, 255), (200, 255)];
    let masked = apply_color_mask_bgra(&bgra, 2, 2, range);
    assert_eq!(masked.len(), 16);
    assert_eq!(&masked[0..4], &[250, 245, 240, 255]);
    assert_eq!(&masked[4..8], &[0, 0, 0, 255]);
    assert_eq!(&masked[8..12], &[200, 200, 200, 255]);
    assert_eq!(&masked[12..16], &[0, 0, 0, 255]);

    assert_eq!(filter_digits_only("活跃度 100/100"), "100/100");
    assert_eq!(filter_digits_only("剩余 04:30:12 (98.5%)"), "04:30:1298.5");
    assert_eq!(filter_digits_only("纯中文无数字"), "");
}

#[test]
fn dbnet_boxes_and_ctc_greedy_decode() {
    // 1. 验证 DBNet 尺寸 32 对齐前处理
    let f = Frame::solid(100, 50, [128, 128, 128], 1);
    let (nchw, rw, rh) = dbnet_preprocess_bgra(&f.bgra, f.width, f.height, 960);
    assert_eq!(rw % 32, 0);
    assert_eq!(rh % 32, 0);
    assert_eq!(nchw.len(), 3 * rw as usize * rh as usize);

    // 2. 验证 DBNet 概率图连通域提框与过滤
    let (mw, mh) = (64usize, 32usize);
    let mut prob = vec![0.05f32; mw * mh];
    // 有效文本框 1: x=[6..22], y=[4..12], prob=0.9
    for y in 4..12 {
        for x in 6..22 {
            prob[y * mw + x] = 0.9;
        }
    }
    // 有效文本框 2: x=[30..50], y=[18..26], prob=0.8
    for y in 18..26 {
        for x in 30..50 {
            prob[y * mw + x] = 0.8;
        }
    }
    // 低分噪声块（均值 0.4 < box_thresh 0.5）应被过滤
    for y in 20..26 {
        for x in 4..12 {
            prob[y * mw + x] = 0.4;
        }
    }
    // 过小噪点 2x2 应被过滤
    for y in 1..3 {
        for x in 55..57 {
            prob[y * mw + x] = 0.95;
        }
    }

    let boxes = dbnet_extract_boxes(&prob, mw, mh, 0.3, 0.5, 0.5);
    assert_eq!(boxes.len(), 2, "expected 2 valid text boxes, got {boxes:?}");
    assert!(boxes[0].y < boxes[1].y, "boxes should be sorted top-to-bottom");
    assert!(boxes[0].score > 0.85);
    assert!(boxes[1].score > 0.75);
    // 验证 unclip 扩张覆盖原块范围
    assert!(boxes[0].x <= 6.0 / mw as f32);
    assert!(boxes[0].x + boxes[0].w >= 22.0 / mw as f32);

    // 3. 验证 CTC 贪心解码（blank=0、重复合并、blank 分隔同字符）
    let charset = parse_keys_dict("A\nB\nC\n");
    assert_eq!(charset, vec!["A", "B", "C", " "]);
    let num_classes = 5; // 0=blank, 1=A, 2=B, 3=C, 4=' '
    // 序列索引: [0(blank), 1(A), 1(A), 0(blank), 1(A), 2(B), 2(B), 3(C)] -> "AABC"
    let seq = [0usize, 1, 1, 0, 1, 2, 2, 3];
    let mut logits = vec![0.01f32; seq.len() * num_classes];
    for (t, &cls) in seq.iter().enumerate() {
        logits[t * num_classes + cls] = 0.96;
    }
    let (decoded, conf) = ctc_greedy_decode(&logits, seq.len(), num_classes, &charset);
    assert_eq!(decoded, "AABC");
    assert!(conf > 0.9, "expected high confidence, got {conf}");
}

#[test]
fn yolo_letterbox_decode_nms_and_softmax() {
    // 1. Letterbox 坐标还原：源 ROI 1600x800（位于 1920x1080 帧的 (160, 140) 处）映射到 640x640
    let src = Frame::solid(1600, 800, [20, 40, 60], 1);
    let (nchw, lb) = letterbox_bgra_to_nchw(&src.bgra, 1600, 800, 640, 640);
    assert_eq!(nchw.len(), 3 * 640 * 640);
    assert!((lb.scale - 0.4).abs() < 1e-5);
    assert!((lb.pad_x - 0.0).abs() < 1e-5);
    assert!((lb.pad_y - 160.0).abs() < 1e-5);

    // 在 640x640 letterbox 中，完整对应原 ROI 中心 [160..480, 240..400]
    let roi_px = PixelRect {
        x: 160,
        y: 140,
        w: 1600,
        h: 800,
    };
    let rect = letterbox_box_to_frame_rect(160.0, 240.0, 480.0, 400.0, &lb, roi_px, 1920, 1080)
        .expect("should map back to frame rect");
    // 原 ROI 内 x=[400..1200], y=[200..600] -> 整帧 x=[560..1360]/1920, y=[340..740]/1080
    assert!((rect.x - 560.0 / 1920.0).abs() < 1e-4);
    assert!((rect.y - 340.0 / 1080.0).abs() < 1e-4);
    assert!((rect.w - 800.0 / 1920.0).abs() < 1e-4);
    assert!((rect.h - 400.0 / 1080.0).abs() < 1e-4);

    // 2. [1, 4+nc, N] (channels-first) 解码 + 按类 NMS
    // nc = 2 (6 channels), N = 4 predictions:
    //   pred 0: cls 0, score 0.9, box center=(100,100), w=40, h=40 -> [80,80,120,120]
    //   pred 1: cls 0, score 0.7, box center=(102,102), w=40, h=40 (高重叠，应被抑制)
    //   pred 2: cls 1, score 0.8, box center=(100,100), w=40, h=40 (不同类，应保留)
    //   pred 3: cls 0, score 0.1 (低于阈值 0.25，过滤)
    let shape_cf = [1i64, 6, 4];
    let data_cf: Vec<f32> = vec![
        100.0, 102.0, 100.0, 200.0, // cx
        100.0, 102.0, 100.0, 200.0, // cy
        40.0, 40.0, 40.0, 40.0, // w
        40.0, 40.0, 40.0, 40.0, // h
        0.9, 0.7, 0.1, 0.1, // cls 0
        0.05, 0.1, 0.8, 0.05, // cls 1
    ];
    let kept_cf = decode_yolo_output(&shape_cf, &data_cf, 0.25, 0.45, 10).unwrap();
    assert_eq!(kept_cf.len(), 2);
    assert_eq!(kept_cf[0].class_id, 0);
    assert!((kept_cf[0].score - 0.9).abs() < 1e-5);
    assert_eq!(kept_cf[1].class_id, 1);
    assert!((kept_cf[1].score - 0.8).abs() < 1e-5);

    // 3. [1, N, 4+nc] (channels-last) 同样正确解码（N=8 > 6）
    let shape_cl = [1i64, 8, 6];
    let mut data_cl = vec![0.0f32; 8 * 6];
    // 第 0 条预测：cls 1, score 0.85
    data_cl[0..6].copy_from_slice(&[50.0, 60.0, 20.0, 30.0, 0.1, 0.85]);
    let kept_cl = decode_yolo_output(&shape_cl, &data_cl, 0.5, 0.45, 10).unwrap();
    assert_eq!(kept_cl.len(), 1);
    assert_eq!(kept_cl[0].class_id, 1);
    assert!((kept_cl[0].x1 - 40.0).abs() < 1e-5);
    assert!((kept_cl[0].y1 - 45.0).abs() < 1e-5);

    // 4. 分类 softmax_topk
    let top2 = softmax_topk(&[1.0, 3.0, 2.0], 2);
    assert_eq!(top2.len(), 2);
    assert_eq!(top2[0].0, 1);
    assert_eq!(top2[1].0, 2);
    assert!(top2[0].1 > top2[1].1 && top2[0].1 > 0.6);
}

#[test]
fn onnx_runtime_and_paddle_ocr_report_dependency_missing() {
    let tmp = TempDir::new().unwrap();
    let frame = Frame::solid(64, 64, [100, 100, 100], 1);

    // 1. OrtModelRuntime 缺少 onnxruntime.dll 时精确返回 dependency_missing
    let runtime = OrtModelRuntime::from_paths(&HashMap::new(), Some(tmp.path()));
    let err = runtime
        .infer_detect("echo_yolo", &frame, None, &DetectOptions::default())
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::DependencyMissing);

    let err_cls = runtime
        .infer_classify("icon_cls", &frame, None, 3)
        .unwrap_err();
    assert_eq!(err_cls.kind, ErrorKind::DependencyMissing);

    // 即使提供了假 DLL 路径（文件存在），找不到模型文件也返回 dependency_missing
    let fake_dll = tmp.path().join("onnxruntime.dll");
    fs::write(&fake_dll, b"not-a-real-dll").unwrap();
    let mut paths = HashMap::new();
    paths.insert(
        "onnxruntime".to_string(),
        fake_dll.to_string_lossy().to_string(),
    );
    let runtime_with_dll = OrtModelRuntime::from_paths(&paths, Some(tmp.path()));
    let err_model = runtime_with_dll
        .infer_detect("nonexistent_model", &frame, None, &DetectOptions::default())
        .unwrap_err();
    assert_eq!(err_model.kind, ErrorKind::DependencyMissing);

    // 2. OnnxPaddleOcrRecognizer 缺 DLL 或缺模型文件均精确返回 dependency_missing
    let ocr_no_dll = OnnxPaddleOcrRecognizer::new(
        PathBuf::from(tmp.path().join("missing.dll")),
        tmp.path().join("ocr-pack"),
    );
    assert_eq!(
        ocr_no_dll.recognize(&frame, None).unwrap_err().kind,
        ErrorKind::DependencyMissing
    );

    let model_dir = tmp.path().join("ocr-pack");
    fs::create_dir_all(&model_dir).unwrap();
    let ocr_no_models = OnnxPaddleOcrRecognizer::new(fake_dll, model_dir);
    assert_eq!(
        ocr_no_models.recognize(&frame, None).unwrap_err().kind,
        ErrorKind::DependencyMissing
    );

    // 3. CompositeOcrRecognizer 在缺少完整 ONNX 依赖时自动回退到 windows-ocr
    let composite = CompositeOcrRecognizer::from_runtime_paths(&HashMap::new());
    assert_eq!(composite.backend_name(), "windows-ocr");

    // 4. windows_ocr_available 可安全调用（不 panic）
    let _ = windows_ocr_available("zh-Hans");
}

struct MockOcrRecognizer {
    seen: Mutex<Vec<(Option<NormRect>, OcrOptions)>>,
}

impl OcrRecognizer for MockOcrRecognizer {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        Ok(Vec::new())
    }

    fn recognize_with_options(
        &self,
        _frame: &Frame,
        region: Option<NormRect>,
        opts: &OcrOptions,
    ) -> EngineResult<Vec<OcrLine>> {
        self.seen.lock().unwrap().push((region, opts.clone()));
        let text = if opts.digits_only {
            filter_digits_only("活跃度 100/100")
        } else {
            "活跃度 100/100".to_string()
        };
        Ok(vec![OcrLine {
            text,
            rect: region.unwrap_or_else(|| NormRect::new(0.1, 0.2, 0.3, 0.1).unwrap()),
            confidence: 0.98,
        }])
    }
}

struct MockModelRuntime;

impl ModelRuntime for MockModelRuntime {
    fn detect(
        &self,
        _frame: &Frame,
        _model_id: &str,
        _region: Option<NormRect>,
        _threshold: f32,
    ) -> EngineResult<Vec<Detection>> {
        Ok(Vec::new())
    }

    fn detect_with_options(
        &self,
        _frame: &Frame,
        model_id: &str,
        _region: Option<NormRect>,
        opts: &DetectOptions,
    ) -> EngineResult<Vec<Detection>> {
        assert_eq!(model_id, "demo_detector");
        let label = opts.labels.first().cloned().unwrap_or_default();
        Ok(vec![Detection {
            class_id: 0,
            label,
            rect: NormRect::new(0.25, 0.25, 0.2, 0.2).unwrap(),
            confidence: 0.91,
        }])
    }
}

#[test]
fn lua_vision_ocr_and_yolo_detect_integration() {
    // 1. 注入自定义 OcrRecognizer + MockModelRuntime，验证全部 Lua 参数与返回字段
    let mock_ocr = Arc::new(MockOcrRecognizer {
        seen: Mutex::new(Vec::new()),
    });
    let mut req = make_inline_req(
        Box::new(VirtualCapture::new(320, 180)),
        Arc::new(VirtualInput::new()),
        ExecutionControl::new(),
        Arc::new(RecordingSink::default()),
    );
    req.ocr = Some(Arc::clone(&mock_ocr) as Arc<dyn OcrRecognizer>);
    req.model_runtime = Some(Arc::new(MockModelRuntime));

    let script = r#"
        local f <close> = om.window.capture()
        local lines = om.vision.ocr(f, {
            box = om.vision.box(0.1, 0.2, 0.5, 0.2),
            lang = "zh-Hans",
            digits_only = true,
            color_mask = { r = { min = 200, max = 255 }, g = { min = 200, max = 255 }, b = { min = 200, max = 255 } }
        })
        assert(#lines == 1)
        assert(lines[1].text == "100/100")
        assert(lines[1].score > 0.95)
        assert(math.abs(lines[1].x - 0.1) < 1e-4)

        local dets = om.vision.yolo_detect(f, "demo_detector", {
            threshold = 0.5,
            labels = { "target_a" }
        })
        assert(#dets == 1)
        assert(dets[1].class_id == 0)
        assert(dets[1].label == "target_a")
        assert(dets[1].score > 0.9)
        return { success = true }
    "#;
    let res = run_inline_script(script, req).unwrap();
    assert!(res.success, "mock vision test failed: {}", res.message);

    let seen = mock_ocr.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].1.lang.as_deref(), Some("zh-Hans"));
    assert!(seen[0].1.digits_only);
    assert_eq!(seen[0].1.color_mask, Some([(200, 255), (200, 255), (200, 255)]));

    // 2. 默认运行时（无 onnxruntime）：om.vision.yolo_detect 必须抛出 dependency_missing
    let req_missing = make_inline_req(
        Box::new(VirtualCapture::new(128, 128)),
        Arc::new(VirtualInput::new()),
        ExecutionControl::new(),
        Arc::new(RecordingSink::default()),
    );
    let script_missing = r#"
        local f <close> = om.window.capture()
        local ok, err = pcall(om.vision.yolo_detect, f, "missing_yolo")
        assert(not ok, "yolo_detect should fail without onnxruntime")
        assert(om.error_kind(err) == "dependency_missing", "expected dependency_missing, got " .. tostring(om.error_kind(err)))
        return { success = true }
    "#;
    let res2 = run_inline_script(script_missing, req_missing).unwrap();
    assert!(res2.success, "missing dependency test failed: {}", res2.message);

    // 3. 若本机安装了 Windows OCR 语言包，额外验证默认回退路径可正常执行空图识别（不报错）
    if windows_ocr_available("zh-Hans") || windows_ocr_available("en-US") {
        let blank = Frame::solid(160, 64, [255, 255, 255], 1);
        let lines = recognize_text(&blank, None, &OcrOptions::default(), &HashMap::new()).unwrap();
        assert!(lines.is_empty());
    }
}

#[test]
fn discover_client_path_uses_fixed_dirs_and_relative_executable() {
    let tmp = TempDir::new().unwrap();
    let missing_dir = tmp.path().join("NotInstalled");
    let install_dir = tmp.path().join("SampleClient");
    let exe_path = install_dir
        .join("Bin")
        .join("Win64")
        .join("SampleApp-Shipping.exe");
    fs::create_dir_all(exe_path.parent().unwrap()).unwrap();
    fs::write(&exe_path, b"dummy").unwrap();

    let client = ClientManifest {
        mode: ClientMode::Win32,
        executable: "SampleApp-Shipping.exe".into(),
        relative_executable: Some(r"Bin\Win64\SampleApp-Shipping.exe".into()),
        launcher_executable: None,
        window_class: None,
        title_pattern: None,
        publisher: None,
        require_signature: false,
        aspect_ratio: None,
        uid_mask_rect: None,
        discover: DiscoverSpec {
            fixed_dirs: vec![
                missing_dir.to_string_lossy().into_owned(),
                install_dir.to_string_lossy().into_owned(),
            ],
            registry_app_paths: Vec::new(),
            uninstall_names: Vec::new(),
        },
        launch: LaunchSpec::default(),
        ready: ReadySpec::default(),
    };

    let found = discover_client_path(&client).expect("should discover executable in fixed_dirs");
    assert_eq!(found, exe_path);

    let mut virtual_client = client.clone();
    virtual_client.mode = ClientMode::Virtual;
    assert_eq!(discover_client_path(&virtual_client), None);
}

#[test]
fn discover_client_path_prefers_launcher_executable_over_relative_executable() {
    let tmp = TempDir::new().unwrap();
    let install_dir = tmp.path().join("Wuthering Waves Game");
    let launcher_path = install_dir.join("Wuthering Waves.exe");
    let shipping_path = install_dir
        .join("Client")
        .join("Binaries")
        .join("Win64")
        .join("Client-Win64-Shipping.exe");
    fs::create_dir_all(shipping_path.parent().unwrap()).unwrap();
    fs::write(&launcher_path, b"launcher").unwrap();
    fs::write(&shipping_path, b"shipping").unwrap();

    let client = ClientManifest {
        mode: ClientMode::Win32,
        executable: "Client-Win64-Shipping.exe".into(),
        relative_executable: Some(r"Client\Binaries\Win64\Client-Win64-Shipping.exe".into()),
        launcher_executable: Some("Wuthering Waves.exe".into()),
        window_class: None,
        title_pattern: None,
        publisher: None,
        require_signature: false,
        aspect_ratio: None,
        uid_mask_rect: None,
        discover: DiscoverSpec {
            fixed_dirs: vec![install_dir.to_string_lossy().into_owned()],
            registry_app_paths: Vec::new(),
            uninstall_names: Vec::new(),
        },
        launch: LaunchSpec::default(),
        ready: ReadySpec::default(),
    };

    let found = discover_client_path(&client).expect("should prefer launcher_executable");
    assert_eq!(found, launcher_path);

    fs::remove_file(&launcher_path).unwrap();
    let fallback = discover_client_path(&client).expect("should fallback to relative_executable");
    assert_eq!(fallback, shipping_path);
}

#[test]
fn resolve_launch_executable_walks_up_from_shipping_binary_to_launcher() {
    let tmp = TempDir::new().unwrap();
    let install_dir = tmp.path().join("Wuthering Waves Game");
    let launcher_path = install_dir.join("Wuthering Waves.exe");
    let shipping_path = install_dir
        .join("Client")
        .join("Binaries")
        .join("Win64")
        .join("Client-Win64-Shipping.exe");
    fs::create_dir_all(shipping_path.parent().unwrap()).unwrap();
    fs::write(&launcher_path, b"launcher").unwrap();
    fs::write(&shipping_path, b"shipping").unwrap();

    let client = ClientManifest {
        mode: ClientMode::Win32,
        executable: "Client-Win64-Shipping.exe".into(),
        relative_executable: Some(r"Client\Binaries\Win64\Client-Win64-Shipping.exe".into()),
        launcher_executable: Some("Wuthering Waves.exe".into()),
        window_class: None,
        title_pattern: None,
        publisher: None,
        require_signature: false,
        aspect_ratio: None,
        uid_mask_rect: None,
        discover: DiscoverSpec::default(),
        launch: LaunchSpec::default(),
        ready: ReadySpec::default(),
    };

    // 从深层子目录主程序路径向上解析到根目录启动器
    let resolved_from_shipping = resolve_launch_executable(&client, &shipping_path).unwrap();
    assert_eq!(resolved_from_shipping, launcher_path);

    // 已配置启动器路径时直接返回自身
    let resolved_from_launcher = resolve_launch_executable(&client, &launcher_path).unwrap();
    assert_eq!(resolved_from_launcher, launcher_path);

    // 缺少启动器时返回明确报错
    fs::remove_file(&launcher_path).unwrap();
    let err = resolve_launch_executable(&client, &shipping_path).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
    assert!(
        err.message.contains("未在安装目录找到启动程序 Wuthering Waves.exe"),
        "unexpected error message: {}",
        err.message
    );

    // 未声明 launcher_executable 时直接返回原配置路径
    let mut no_launcher = client.clone();
    no_launcher.launcher_executable = None;
    assert_eq!(
        resolve_launch_executable(&no_launcher, &shipping_path).unwrap(),
        shipping_path
    );
}

#[test]
fn aspect_ratio_validation_accepts_16_by_9_and_rejects_mismatch() {
    let ratio_strict = AspectRatioSpec {
        width: 16,
        height: 9,
        tolerance_px: 0,
    };
    assert!(check_aspect_ratio(1920, 1080, &ratio_strict).is_ok());
    assert!(check_aspect_ratio(1600, 900, &ratio_strict).is_ok());

    let err = check_aspect_ratio(1280, 1024, &ratio_strict).unwrap_err();
    assert_eq!(err.kind, ErrorKind::WindowLost);
    assert!(
        err.message.contains("1280×1024"),
        "error should include actual resolution: {}",
        err.message
    );

    let ratio_tolerant = AspectRatioSpec {
        width: 16,
        height: 9,
        tolerance_px: 2,
    };
    assert!(check_aspect_ratio(1366, 768, &ratio_tolerant).is_ok());
    assert!(check_aspect_ratio(1280, 1024, &ratio_tolerant).is_err());
}

#[test]
fn win32_client_window_discovery_diagnose_and_run_lifecycle() {
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM},
            Graphics::Gdi::{
                BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, UpdateWindow, HDC,
                PAINTSTRUCT,
            },
            System::LibraryLoader::GetModuleHandleW,
            UI::WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
                GetMessageW, PostQuitMessage, RegisterClassW, ShowWindow, TranslateMessage,
                SW_SHOWNOACTIVATE, WM_CLOSE, WM_PAINT, WNDCLASSW, WS_DISABLED, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_POPUP,
            },
        },
    };

    const WM_PRINT: u32 = 0x0317;
    const WM_PRINTCLIENT: u32 = 0x0318;

    static GOT_CLOSE: AtomicBool = AtomicBool::new(false);
    GOT_CLOSE.store(false, Ordering::Release);

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rect = RECT::default();
                let _ = GetClientRect(hwnd, &mut rect);
                let brush = CreateSolidBrush(COLORREF(0x00C87828));
                FillRect(hdc, &rect, brush);
                let _ = DeleteObject(brush.into());
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_PRINT | WM_PRINTCLIENT => {
                let hdc = HDC(wparam.0 as *mut _);
                let mut rect = RECT::default();
                let _ = GetClientRect(hwnd, &mut rect);
                let brush = CreateSolidBrush(COLORREF(0x00C87828));
                FillRect(hdc, &rect, brush);
                let _ = DeleteObject(brush.into());
                LRESULT(0)
            }
            WM_CLOSE => {
                GOT_CLOSE.store(true, Ordering::Release);
                let _ = DestroyWindow(hwnd);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    let unique_title = format!("OmEngineWin32LifecycleTest-{}", std::process::id());
    let title_for_thread = unique_title.clone();
    let (tx, rx) = mpsc::channel::<isize>();

    let ui_thread = thread::spawn(move || unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        let class_name: Vec<u16> = "OmEngineWin32ClientTestWnd\0".encode_utf16().collect();
        let title_wide: Vec<u16> = title_for_thread
            .encode_utf16()
            .chain([0])
            .collect();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
        // 离屏（-32000, -32000）、无任务栏、不可聚焦的 16:9（320×180）窗口，绝不打扰用户桌面。
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title_wide.as_ptr()),
            WS_POPUP | WS_DISABLED,
            -32000,
            -32000,
            320,
            180,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .unwrap();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = UpdateWindow(hwnd);
        tx.send(hwnd.0 as isize).unwrap();

        let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });

    let hwnd_raw = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let current_exe = std::env::current_exe().unwrap();
    let exe_name = current_exe
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();

    let client = ClientManifest {
        mode: ClientMode::Win32,
        executable: exe_name.clone(),
        relative_executable: None,
        launcher_executable: None,
        window_class: Some("OmEngineWin32ClientTestWnd".into()),
        title_pattern: Some(format!("^{}$", regex::escape(&unique_title))),
        publisher: None,
        require_signature: false,
        aspect_ratio: Some(AspectRatioSpec {
            width: 16,
            height: 9,
            tolerance_px: 0,
        }),
        uid_mask_rect: None,
        discover: DiscoverSpec::default(),
        launch: LaunchSpec::default(),
        ready: ReadySpec {
            require_visible: false,
            allow_shell_cloaked: true,
            require_frame_update: false,
        },
    };

    // 1. 生产路径默认排除当前进程自身窗口
    assert!(find_client_window(&client, None).is_err());

    // 2. 测试路径开启 allow_self_pid 能精准找到自建测试窗口
    let found = find_client_window_with_options(&client, Some(&current_exe), true).unwrap();
    assert_eq!(found.hwnd().unwrap().0 as isize, hwnd_raw);
    assert_eq!(found.pid(), Some(std::process::id()));
    assert_eq!((found.width(), found.height()), (320, 180));
    assert_eq!(found.title(), unique_title);

    // 3. 通过 runner 跑通 Diagnose + Run（ensure_ready + PrintWindow capture + request_close）
    let tmp = TempDir::new().unwrap();
    fs::create_dir_all(tmp.path().join("scripts")).unwrap();
    let manifest_json = json!({
        "schemaVersion": 1,
        "gameId": "win32-headless-test",
        "name": "Win32无头测试包",
        "version": "0.4.0",
        "minEngineVersion": "0.4.0",
        "configVersion": 1,
        "entry": "scripts/main.lua",
        "taskId": "win32-flow",
        "capabilities": {
            "capture": ["print_window"],
            "recommendedCapture": "print_window",
            "input": ["window_message"],
            "recommendedInput": "window_message",
            "launchOnDemand": false,
            "resident": false
        },
        "client": {
            "mode": "win32",
            "executable": exe_name,
            "windowClass": "OmEngineWin32ClientTestWnd",
            "titlePattern": format!("^{}$", regex::escape(&unique_title)),
            "requireSignature": false,
            "aspectRatio": { "width": 16, "height": 9, "tolerancePx": 0 },
            "ready": { "requireVisible": false, "allowShellCloaked": true }
        },
        "tasks": [
            {
                "id": "probe-and-close",
                "name": "探测并关闭",
                "retryable": false,
                "needsGame": true,
                "defaults": {}
            }
        ]
    });
    fs::write(
        tmp.path().join("manifest.json"),
        serde_json::to_vec_pretty(&manifest_json).unwrap(),
    )
    .unwrap();
    fs::write(
        tmp.path().join("scripts/main.lua"),
        r#"
local M = { tasks = {} }
M.tasks["probe-and-close"] = function(_cfg)
    local info = om.window.ensure_ready()
    assert(info.width == 320 and info.height == 180, "unexpected size")
    assert(info.capture_backend == "print_window", "unexpected capture_backend")
    assert(info.input_backend == "window_message", "unexpected input_backend")
    assert(info.can_input == true, "expected can_input == true")
    local frame <close> = om.window.capture()
    assert(frame.width == 320 and frame.height == 180, "unexpected frame size")
    local closed = om.window.request_close()
    assert(closed == true, "expected request_close == true")
    return { success = true, message = "win32 ok" }
end
return M
"#,
    )
    .unwrap();

    let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>();
    let (out_tx, out_rx) = mpsc::channel::<Output>();
    let server = thread::spawn(move || {
        serve_io_with_options(
            BufReader::new(ChannelReader {
                rx: in_rx,
                buf: Vec::new(),
                pos: 0,
            }),
            ChannelWriter {
                tx: out_tx,
                pending: Vec::new(),
            },
            RunnerOptions {
                allow_self_pid: true,
            },
        )
    });

    let ctx = LuaContext {
        pack_dir: tmp.path().to_string_lossy().into_owned(),
        ..Default::default()
    };

    // 先发 Diagnose，收到 Complete 后再发 Run（Run 会关闭测试窗口）。
    in_tx
        .send(
            encode_frame(&Input::Request {
                id: 1,
                protocol: PROTOCOL_VERSION,
                game_id: "win32-headless-test".into(),
                context: ctx.clone(),
                action: Action::Diagnose {
                    path: current_exe.to_string_lossy().into_owned(),
                },
            })
            .unwrap(),
        )
        .unwrap();

    let diag_msg = out_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    match diag_msg {
        Output::Complete {
            id: 1,
            result: Ok(Reply::Diagnosis(diag)),
        } => {
            assert!(diag.capture.is_ok(), "capture diagnose failed: {:?}", diag.capture);
            assert!(
                diag.input_access.is_ok(),
                "input diagnose failed: {:?}",
                diag.input_access
            );
        }
        other => panic!("unexpected diagnose output: {other:?}"),
    }

    in_tx
        .send(
            encode_frame(&Input::Request {
                id: 2,
                protocol: PROTOCOL_VERSION,
                game_id: "win32-headless-test".into(),
                context: ctx,
                action: Action::Run {
                    task_id: "probe-and-close".into(),
                    config: json!({}),
                    launch_on_demand: false,
                    preview_enabled: false,
                },
            })
            .unwrap(),
        )
        .unwrap();

    let run_msg = out_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    match run_msg {
        Output::Complete {
            id: 2,
            result: Ok(Reply::Task(res)),
        } => {
            assert!(res.success, "win32 run failed: {}", res.message);
            assert_eq!(res.message, "win32 ok");
        }
        other => panic!("unexpected run output: {other:?}"),
    }

    drop(in_tx);
    assert_eq!(server.join().unwrap(), 0);

    ui_thread.join().unwrap();
    assert!(GOT_CLOSE.load(Ordering::Acquire), "expected WM_CLOSE to close test window");
}

#[test]
fn ring_color_coverage_measures_full_partial_bridged_and_empty_rings() {
    use om_engine::vision::{rgb_to_hsv_ocv, ring_color_coverage, RingCoverageOptions};

    let (hr, sr, vr) = rgb_to_hsv_ocv(230, 50, 50);
    assert!(hr <= 5 || hr >= 175, "红色色相应在 0/179 附近，实际 {hr}");
    assert!(sr > 180 && vr > 200);

    let (hy, sy, vy) = rgb_to_hsv_ocv(220, 206, 110);
    assert!((20..=35).contains(&hy), "金黄色相范围异常：{hy}");
    assert!(sy >= 100 && vy >= 170);

    // 构造 64x64 居中画布，绘制圆环（半径 0.35..0.42 * 64 ≈ 22.4..26.9）
    let build_ring = |fill_deg: f32, gap_deg: Option<f32>, rgb: [u8; 3]| -> Frame {
        let mut frame = Frame::solid(64, 64, [40, 42, 46], 1);
        let c = 31.5f32;
        for y in 0..64u32 {
            for x in 0..64u32 {
                let d = ((y as f32 - c).powi(2) + (x as f32 - c).powi(2)).sqrt();
                if (22.4..=27.5).contains(&d) {
                    let mut ang = (x as f32 - c).atan2(c - y as f32).to_degrees() + 360.0;
                    if ang >= 360.0 {
                        ang -= 360.0;
                    }
                    let in_gap = gap_deg.is_some_and(|g| (ang - g).abs() < 1.8);
                    if ang <= fill_deg && !in_gap {
                        frame.set_rgb(x, y, rgb);
                    } else if in_gap {
                        frame.set_rgb(x, y, [250, 250, 250]);
                    } else {
                        // 灰色空轨道（低饱和度/低亮度）
                        frame.set_rgb(x, y, [120, 122, 126]);
                    }
                }
            }
        }
        frame
    };

    let full_box = NormRect::new(0.0, 0.0, 1.0, 1.0).unwrap();
    let opts = RingCoverageOptions {
        hue: hy,
        hue_tolerance: 8,
        min_saturation: 100,
        min_value: 170,
        inner_ratio: 0.35119,
        outer_ratio: 0.42261,
        bins: 72,
        min_pixels_per_bin: 3,
        bridge_single_gap: true,
    };

    let full = build_ring(360.0, None, [220, 206, 110]);
    assert_eq!(ring_color_coverage(&full, full_box, &opts).unwrap(), 1.0);

    let bridged = build_ring(360.0, Some(90.0), [220, 206, 110]);
    assert_eq!(
        ring_color_coverage(&bridged, full_box, &opts).unwrap(),
        1.0,
        "单格白色刻度线缺口应自动桥接为满环"
    );

    let half = build_ring(180.0, None, [220, 206, 110]);
    let cov = ring_color_coverage(&half, full_box, &opts).unwrap();
    assert!((0.45..=0.56).contains(&cov), "半环覆盖率应约 0.5，实际 {cov}");

    let empty = build_ring(0.0, None, [220, 206, 110]);
    assert_eq!(ring_color_coverage(&empty, full_box, &opts).unwrap(), 0.0);

    // 红色 0/179 环绕匹配
    let red_ring = build_ring(360.0, None, [230, 50, 50]);
    let red_opts = RingCoverageOptions { hue: 179, ..opts };
    assert_eq!(ring_color_coverage(&red_ring, full_box, &red_opts).unwrap(), 1.0);
}

#[test]
fn feature_catalog_validates_and_scales_per_feature_ref_size() {
    // 只设置 refWidth 必须报错
    let invalid = json!({
        "referenceWidth": 1920,
        "referenceHeight": 1080,
        "features": {
            "bad": { "template": "templates/bad.png", "refWidth": 3840 }
        }
    });
    assert!(FeatureCatalog::parse_json(invalid.to_string().as_bytes()).is_err());

    // 在 1920x1080 画布上用 refWidth=3840, refHeight=2160 的 2x 模板执行 Lua find_template
    let dir = TempDir::new().unwrap();
    let assets_dir = dir.path().join("assets");
    let tpl_dir = assets_dir.join("templates");
    fs::create_dir_all(&tpl_dir).unwrap();

    let mut frame_4k = make_textured_bg(3840, 2160);
    draw_pattern(&mut frame_4k, 1600, 800, 96, 96);
    let tpl_4k_rect = NormRect::from_ref(1600.0, 800.0, 96.0, 96.0, 3840.0, 2160.0).unwrap();
    fs::write(
        tpl_dir.join("pat4k.png"),
        crop_frame_png(&frame_4k, tpl_4k_rect).unwrap(),
    )
    .unwrap();

    let features = json!({
        "referenceWidth": 1920,
        "referenceHeight": 1080,
        "boxes": {
            "ring": { "x": 0.0, "y": 0.0, "w": 0.1, "h": 0.1 }
        },
        "features": {
            "pat4k": {
                "template": "templates/pat4k.png",
                "refWidth": 3840,
                "refHeight": 2160,
                "threshold": 0.85
            }
        }
    });
    fs::write(assets_dir.join("features.json"), features.to_string()).unwrap();

    let mut frame_1080 = make_textured_bg(1920, 1080);
    draw_pattern(&mut frame_1080, 800, 400, 48, 48);

    let frames = VirtualFrames::default();
    frames.push(frame_1080);
    let vcap = VirtualCapture::with_frames(1920, 1080, frames);
    let sink = Arc::new(RecordingSink::default());
    let mut req = make_inline_req(
        Box::new(vcap),
        Arc::new(VirtualInput::new()),
        ExecutionControl::new(),
        Arc::clone(&sink) as Arc<dyn EventSink>,
    );
    req.assets_dir = Some(assets_dir);
    req.target = Some(WindowTarget::virtual_client(1920, 1080));

    let script = r#"
      local f <close> = om.window.capture()
      local hits = om.vision.find_template(f, "pat4k", { max_results = 1 })
      assert(#hits == 1, "expected 4k template to match 1080p frame")
      local cov = om.vision.ring_color_coverage(f, om.asset.box("ring"), { hue = 25, min_saturation = 100, min_value = 170 })
      return { success = true, message = string.format("%.3f:%.2f", hits[1].score, cov) }
    "#;
    let res = om_engine::lua::run_inline_script(script, req).unwrap();
    assert!(res.success, "expected cross-res match to succeed: {}", res.message);
}

#[test]
fn held_set_releases_all_concurrent_inputs_on_error() {
    let vinput = Arc::new(VirtualInput::new());
    let log = vinput.log();
    let req = make_inline_req(
        Box::new(VirtualCapture::new(320, 180)),
        vinput,
        ExecutionControl::new(),
        Arc::new(RecordingSink::default()),
    );
    let script = r#"
      om.input.key_down("W")
      om.input.mouse_down(0.5, 0.5, { button = "mouse4" })
      error("simulated failure while holding")
    "#;
    let res = run_inline_script(script, req).unwrap();
    assert!(!res.success);
    let events = log.lock().unwrap();
    assert!(events.iter().any(|e| matches!(e, InputEvent::Key { vk: 0x57, down: true })));
    assert!(events.iter().any(|e| matches!(e, InputEvent::Key { vk: 0x57, down: false })));
    assert!(events.iter().any(|e| matches!(
        e,
        InputEvent::MouseButton { button: MouseButton::XButton1, down: true, .. }
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        InputEvent::MouseButton { button: MouseButton::XButton1, down: false, .. }
    )));
}

#[test]
fn input_swipe_text_and_cursor_guard_toggle() {
    let wm = WindowMessageInput::new();
    assert!(!wm.cursor_guard_enabled(), "cursor guard must default to disabled");
    wm.set_cursor_guard(true);
    assert!(wm.cursor_guard_enabled());
    wm.set_cursor_guard(false);
    assert!(!wm.cursor_guard_enabled());

    assert_eq!(MouseButton::parse("mouse4").unwrap(), MouseButton::XButton1);
    assert_eq!(MouseButton::parse("mouse5").unwrap(), MouseButton::XButton2);

    let vinput = Arc::new(VirtualInput::new());
    let log = vinput.log();
    let vinput_ref = Arc::clone(&vinput);
    let req = make_inline_req(
        Box::new(VirtualCapture::new(320, 180)),
        vinput,
        ExecutionControl::new(),
        Arc::new(RecordingSink::default()),
    );
    let script = r#"
      om.window.set_cursor_guard(true)
      om.input.swipe(0.1, 0.2, 0.8, 0.2, 20, { steps = 4 })
      om.input.input_text("Hello123")
      return { success = true, message = om.window.title() .. ":" .. tostring(om.window.is_virtual()) }
    "#;
    let res = run_inline_script(script, req).unwrap();
    assert!(res.success, "{}", res.message);
    assert_eq!(res.message, "virtual:true");
    assert!(vinput_ref.cursor_guard_enabled());
    let events = log.lock().unwrap();
    let move_count = events.iter().filter(|e| matches!(e, InputEvent::MouseMove { .. })).count();
    assert_eq!(move_count, 4);
    assert!(events.iter().any(|e| matches!(e, InputEvent::Text { text } if text == "Hello123")));
}

#[test]
fn session_monotonic_test_mode_notify_and_frame_helpers() {
    let shared = Arc::new(Mutex::new(HashMap::new()));
    let sink = Arc::new(RecordingSink::default());

    let mut req1 = make_inline_req(
        Box::new(VirtualCapture::new(160, 90)),
        Arc::new(VirtualInput::new()),
        ExecutionControl::new(),
        Arc::clone(&sink) as Arc<dyn EventSink>,
    );
    req1.is_test_mode = true;
    req1.session_store = Some(Arc::clone(&shared));
    let r1 = run_inline_script(
        r#"
          assert(om.task.is_test_mode() == true)
          local t0 = om.task.monotonic_ms()
          om.task.sleep(10)
          local t1 = om.task.monotonic_ms()
          assert(t1 >= t0)
          om.session.set("logged_in", true)
          om.notify("warn", "alert", "hello notify")
          local f = om.window.capture()
          local f2 = f:clone()
          assert(f:is_closed() == false and f2:is_closed() == false)
          assert(f:age_ms() >= 0)
          f:close()
          assert(f:is_closed() == true and f2:is_closed() == false)
          f2:close()
          return { success = true }
        "#,
        req1,
    )
    .unwrap();
    assert!(r1.success, "{}", r1.message);

    let mut req2 = make_inline_req(
        Box::new(VirtualCapture::new(160, 90)),
        Arc::new(VirtualInput::new()),
        ExecutionControl::new(),
        Arc::clone(&sink) as Arc<dyn EventSink>,
    );
    req2.session_store = Some(shared);
    let r2 = run_inline_script(
        r#"
          assert(om.task.is_test_mode() == false)
          assert(om.session.get("logged_in") == true)
          om.session.delete("logged_in")
          assert(om.session.get("logged_in") == nil)
          return { success = true }
        "#,
        req2,
    )
    .unwrap();
    assert!(r2.success, "{}", r2.message);
    assert!(sink.events.lock().unwrap().iter().any(|e| matches!(
        e,
        LiveEvent::Log { target, message, .. } if target == "notify:alert" && message == "hello notify"
    )));
}

#[test]
fn vision_preprocess_color_rects_projection_and_stats() {
    use om_engine::vision::{
        apply_preprocess_bgra, color_percent_spec, color_projection, find_color_rectangles,
        gray_stats, is_pure_black, ColorSpec, FindRectOptions, ImagePreprocess,
    };

    // 验证 white/dim 文字提取（严格等价 cv2.inRange([0,0,0],[T,T,T])）与 BinaryThreshold 严格 >
    let bgra = vec![
        100, 100, 100, 255, // 暗背景
        137, 137, 137, 255, // 暗态 CD 灰白文字
        244, 244, 244, 255, // 边界 244（BinaryThreshold 244 应为 0）
        245, 245, 245, 255, // 245（应为 255）
    ];
    let white_inv = apply_preprocess_bgra(
        &bgra,
        4,
        1,
        &ImagePreprocess::ChannelRangeBw {
            range: [(0, 240), (0, 240), (0, 240)],
            invert: false,
        },
    );
    assert_eq!(white_inv[0], 255); // 100 -> 白底
    assert_eq!(white_inv[4], 255); // 137 -> 白底
    assert_eq!(white_inv[8], 0); // 244 -> 黑字
    assert_eq!(white_inv[12], 0); // 245 -> 黑字

    let dim_inv = apply_preprocess_bgra(
        &bgra,
        4,
        1,
        &ImagePreprocess::ChannelRangeBw {
            range: [(0, 120), (0, 120), (0, 120)],
            invert: false,
        },
    );
    assert_eq!(dim_inv[0], 255); // 100 -> 白底
    assert_eq!(dim_inv[4], 0); // 137 -> 黑字
    assert_eq!(dim_inv[8], 0); // 244 -> 黑字（无上限截断）
    assert_eq!(dim_inv[12], 0);

    let bin = apply_preprocess_bgra(
        &bgra,
        4,
        1,
        &ImagePreprocess::BinaryThreshold {
            threshold: 244,
            invert: false,
        },
    );
    assert_eq!(bin[8], 0);
    assert_eq!(bin[12], 255);

    // 验证细亮笔画 Top-Hat：大面积亮块被抑制，1px 细亮线被保留
    let mut th_bgra = vec![0u8; 21 * 21 * 4];
    for y in 0..21 {
        for x in 0..21 {
            let idx = (y * 21 + x) * 4;
            let v = if y < 12 && x < 12 {
                200 // 大亮块
            } else if x == 17 && (4..=16).contains(&y) {
                240 // 1px 细亮线
            } else {
                20
            };
            th_bgra[idx..idx + 4].copy_from_slice(&[v, v, v, 255]);
        }
    }
    let th = apply_preprocess_bgra(
        &th_bgra,
        21,
        21,
        &ImagePreprocess::ChannelMinTophat {
            kernel_size: 9,
            invert: false,
        },
    );
    assert_eq!(th[(5 * 21 + 5) * 4], 0);
    assert!(th[(10 * 21 + 17) * 4] >= 200);

    // 验证矩形色块、投影、灰度统计与纯黑判断
    let mut frame = Frame::solid(100, 60, [0, 0, 0], 1);
    assert!(is_pure_black(&frame, None, 5));
    for y in 10..20 {
        for x in 20..70 {
            frame.set_rgb(x, y, [220, 40, 40]);
        }
    }
    assert!(!is_pure_black(&frame, None, 5));
    let stats = gray_stats(&frame, None);
    assert!(stats.mean > 0.0 && stats.std_dev > 0.0 && stats.max > 50);

    let red = ColorSpec::Rgb([(180, 255), (0, 80), (0, 80)]);
    let rects = find_color_rectangles(
        &frame,
        NormRect::new(0.0, 0.0, 1.0, 1.0).unwrap(),
        red,
        &FindRectOptions {
            min_width: 30,
            min_height: 8,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(rects.len(), 1);
    assert_eq!(rects[0].area, 500);
    assert!((rects[0].fill_ratio - 1.0).abs() < 1e-4);

    let proj_x = color_projection(&frame, NormRect::new(0.0, 0.0, 1.0, 1.0).unwrap(), red, true);
    assert_eq!(proj_x.len(), 100);
    assert!((proj_x[25] - 10.0 / 60.0).abs() < 1e-4);
    assert_eq!(proj_x[5], 0.0);

    let hsv_ratio = color_percent_spec(
        &frame,
        NormRect::from_ref(20.0, 10.0, 50.0, 10.0, 100.0, 60.0).unwrap(),
        ColorSpec::Hsv {
            h: (170, 10),
            s: (150, 255),
            v: (150, 255),
        },
        None,
    )
    .unwrap();
    assert!((hsv_ratio - 1.0).abs() < 1e-4);
}

#[test]
fn template_matcher_supports_gray_crop_rotation_and_best_score() {
    use om_engine::vision::{PureRustTemplateMatcher, TemplateMatchOptions};

    let mut frame = make_textured_bg(200, 160);
    draw_pattern(&mut frame, 80, 50, 24, 24);
    // 叠加非对称亮标，确保旋转 90/180 度后不会产生同分歧义。
    for dy in 0..7 {
        for dx in 0..7 {
            frame.set_rgb(80 + dx, 50 + dy, [255, 255, 255]);
        }
    }
    let tpl_rect = NormRect::from_ref(80.0, 50.0, 24.0, 24.0, 200.0, 160.0).unwrap();
    let tpl = TemplateImage::from_png_bytes_with_ref(
        &crop_frame_png(&frame, tpl_rect).unwrap(),
        200,
        160,
    )
    .unwrap();
    let matcher = PureRustTemplateMatcher::new();

    // 灰度 + 容差扩展匹配
    let small_region = NormRect::from_ref(86.0, 56.0, 12.0, 12.0, 200.0, 160.0).unwrap();
    let (hits, best) = matcher
        .match_with_options_best(
            &frame,
            &tpl,
            &TemplateMatchOptions {
                region: Some(small_region),
                threshold: 0.9,
                max_results: 1,
                use_gray_scale: true,
                h_variance: 0.08,
                v_variance: 0.08,
                ..Default::default()
            },
            true,
        )
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert!(best > 0.98);

    // 模板裁切上半 50% 匹配
    let crop_hits = matcher
        .match_with_options(
            &frame,
            &tpl,
            &TemplateMatchOptions {
                threshold: 0.95,
                max_results: 1,
                template_crop: Some(NormRect::new(0.0, 0.0, 1.0, 0.5).unwrap()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(crop_hits.len(), 1);

    // 旋转角列表匹配
    let rot_hits = matcher
        .match_with_options(
            &frame,
            &tpl,
            &TemplateMatchOptions {
                threshold: 0.9,
                max_results: 1,
                angles: Some(vec![0.0, 90.0, 180.0]),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(rot_hits.len(), 1);
    assert_eq!(rot_hits[0].angle, Some(0.0));

    // 动态裁切自匹配
    let (dyn_hits, dyn_best) = matcher
        .match_crop(
            &frame,
            tpl_rect,
            None,
            &TemplateMatchOptions::basic(None, 0.95, 1),
        )
        .unwrap();
    assert_eq!(dyn_hits.len(), 1);
    assert!(dyn_best > 0.98);
}

#[test]
fn target_height_downscales_frame_roi_instead_of_blowing_up_template() {
    let fw = 1920u32;
    let fh = 1200u32;
    let mut frame = Frame::solid(fw, fh, [24, 24, 30], 1);
    let tw = 36u32;
    let th = 43u32;
    let mut tpl_rgba = Vec::with_capacity((tw * th * 4) as usize);
    let px_x = 900u32;
    let px_y = 600u32;
    for dy in 0..th {
        for dx in 0..tw {
            // 平滑双色圆环图案（贴近真实 UI 图标，避免 2.4px 锯齿棋盘格亚像素混叠）。
            let fx = (dx as f32 - tw as f32 * 0.5) / (tw as f32 * 0.5);
            let fy = (dy as f32 - th as f32 * 0.5) / (th as f32 * 0.5);
            let d = (fx * fx + fy * fy).sqrt();
            let ring = (1.0 - ((d - 0.6).abs() * 3.0)).clamp(0.0, 1.0);
            let color = [
                (40.0 + 200.0 * ring) as u8,
                (60.0 + 160.0 * (1.0 - fx.abs()).clamp(0.0, 1.0)) as u8,
                (210.0 - 150.0 * ring) as u8,
            ];
            let idx = (((px_y + dy) * fw + (px_x + dx)) * 4) as usize;
            frame.bgra[idx..idx + 4].copy_from_slice(&[color[2], color[1], color[0], 255]);
            tpl_rgba.extend_from_slice(&[color[0], color[1], color[2], 255]);
        }
    }
    let tpl = TemplateImage::from_rgba(tw, th, tpl_rgba, fw, fh).unwrap();
    let matcher = PureRustTemplateMatcher::new();
    let t0 = std::time::Instant::now();
    let (hits, best) = matcher
        .match_with_options_best(
            &frame,
            &tpl,
            &om_engine::vision::TemplateMatchOptions {
                region: Some(NormRect::new(0.2, 0.2, 0.55, 0.6).unwrap()),
                threshold: 0.75,
                max_results: 1,
                target_height: Some(720),
                ..Default::default()
            },
            true,
        )
        .unwrap();
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(hits.len(), 1, "应精准命中缩小后的 36x43 模板，best={best}");
    assert!(best > 0.85, "降采样后置信度应 > 0.85，实际 {best}");
    assert!(
        (hits[0].rect.x - px_x as f32 / fw as f32).abs() < 0.01,
        "横坐标应精确映射回原帧：{}",
        hits[0].rect.x
    );
    assert!(
        (hits[0].rect.y - px_y as f32 / fh as f32).abs() < 0.01,
        "纵坐标应精确映射回原帧：{}",
        hits[0].rect.y
    );
    assert!(
        (hits[0].rect.w - tw as f32 / fw as f32).abs() < 0.01,
        "宽度应精确映射回原帧：{}",
        hits[0].rect.w
    );
    assert!(elapsed_ms < 2000.0, "target_height=720 不应退化为放大模板全扫，耗时 {elapsed_ms:.1}ms");
}
