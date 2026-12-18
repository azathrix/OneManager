use om_engine::{
    capture::{CaptureBackend, PrintWindowCapture, VirtualCapture, VirtualFrames},
    control::ExecutionControl,
    error::ErrorKind,
    frame::Frame,
    geometry::{NormPoint, NormRect},
    input::{InputBackend, InputEvent, KeyMap, MouseButton, VirtualInput, WindowMessageInput},
    lua::{run_inline_script, EventSink, LuaRunRequest},
    package::{read_manifest_from_ompkg, LoadedPackage, PackManifest},
    protocol::{
        encode_frame, read_frame, Action, Input, LiveEvent, LuaContext, MigrateTarget, Output,
        Progress, Reply, StepStatus, PROTOCOL_VERSION,
    },
    runner::serve_io,
    storage::PluginStorage,
    target::WindowTarget,
    ENGINE_VERSION,
};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{self, BufReader, Cursor, Read, Write},
    path::Path,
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
        storage: PluginStorage::in_memory().unwrap(),
        target: WindowTarget::virtual_client(1280, 720),
        capture,
        input,
        keymap: KeyMap::default(),
        control,
        preview_enabled: Arc::new(AtomicBool::new(false)),
        sink,
        declared_retryable: true,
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

        local ok, err = pcall(om.vision.ocr)
        assert(not ok and err.kind == "not_implemented" and om.error_kind(err) == "not_implemented")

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
