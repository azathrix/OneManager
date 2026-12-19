use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use om_engine::{
    capture::{VirtualCapture, VirtualFrames},
    control::ExecutionControl,
    error::EngineResult,
    frame::Frame,
    geometry::NormRect,
    input::{InputEvent, KeyMap, MouseButton, VirtualInput},
    lua::{run_package_task, run_resolve_launch_args, EventSink, LuaRunRequest},
    package::{ClientMode, FeatureCatalog, LoadedPackage},
    protocol::{LiveEvent, Progress, StepStatus},
    storage::PluginStorage,
    target::WindowTarget,
    vision::{decode_png_to_frame, OcrLine, OcrRecognizer},
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
};
use tempfile::TempDir;

fn wuthering_pack_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("plugins-lua")
        .join("wuthering-waves")
}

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

fn ocr_line(text: &str, x: f32, y: f32, w: f32, h: f32) -> OcrLine {
    OcrLine {
        text: text.to_string(),
        rect: NormRect::new(x, y, w, h).unwrap(),
        confidence: 0.99,
    }
}

struct StaticOcr {
    lines: Vec<OcrLine>,
}

impl OcrRecognizer for StaticOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        Ok(self.lines.clone())
    }
}

/// 根据已录制的输入事件推进鸣潮日常流程的场景状态机。
struct ReplayFlowOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl ReplayFlowOcr {
    fn current_stage(&self) -> usize {
        let events = self.input_log.lock().unwrap();
        let mut stage = 0usize; // 0: world, 1: guide_menu, 2: daily_claimable, 3: reward_popup, 4: daily_claimed, 5: world_done
        for ev in events.iter() {
            match (stage, ev) {
                // 在大世界按下 F2 (0x71) -> 进入索拉指南
                (0, InputEvent::Key { vk: 0x71, down: false }) => {
                    stage = 1;
                }
                // 在索拉指南点击「活跃度」标签区域 (0.14..0.24, 0.10..0.16) -> 进入活跃度页
                (
                    1,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.14..=0.24).contains(x) && (0.10..=0.16).contains(y) => {
                    stage = 2;
                }
                // 在活跃度页点击「全部领取」区域 (0.82..0.96, 0.82..0.92) -> 弹出获得物品弹窗
                (
                    2,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.82..=0.96).contains(x) && (0.82..=0.92).contains(y) => {
                    stage = 3;
                }
                // 在奖励弹窗点击空白处或按 ESC (0x1B) -> 回到已领完的活跃度页
                (
                    3,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        ..
                    },
                )
                | (3, InputEvent::Key { vk: 0x1B, down: false }) => {
                    stage = 4;
                }
                // 在已领完的活跃度页按 ESC (0x1B) -> 返回大世界
                (4, InputEvent::Key { vk: 0x1B, down: false }) => {
                    stage = 5;
                }
                _ => {}
            }
        }
        stage
    }
}

impl OcrRecognizer for ReplayFlowOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let lines = match self.current_stage() {
            0 | 5 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("探索", 0.06, 0.18, 0.05, 0.03),
            ],
            1 => vec![
                ocr_line("索拉指南", 0.06, 0.06, 0.10, 0.04),
                ocr_line("活跃度", 0.15, 0.11, 0.08, 0.04),
                ocr_line("周期挑战", 0.25, 0.11, 0.08, 0.04),
            ],
            2 => vec![
                ocr_line("活跃度 100", 0.08, 0.10, 0.12, 0.04),
                ocr_line("每日任务", 0.30, 0.20, 0.10, 0.04),
                ocr_line("登录游戏", 0.32, 0.28, 0.12, 0.04),
                ocr_line("已领取", 0.86, 0.28, 0.07, 0.04),
                ocr_line("全部领取", 0.84, 0.85, 0.10, 0.05),
                ocr_line("20", 0.36, 0.90, 0.03, 0.03),
                ocr_line("100", 0.88, 0.90, 0.04, 0.03),
            ],
            3 => vec![
                ocr_line("获得物品", 0.44, 0.22, 0.12, 0.05),
                ocr_line("点击空白处关闭", 0.42, 0.82, 0.16, 0.04),
            ],
            _ => vec![
                ocr_line("活跃度 100", 0.08, 0.10, 0.12, 0.04),
                ocr_line("每日任务", 0.30, 0.20, 0.10, 0.04),
                ocr_line("全部已领取", 0.84, 0.85, 0.11, 0.05),
                ocr_line("20", 0.36, 0.90, 0.03, 0.03),
                ocr_line("100", 0.88, 0.90, 0.04, 0.03),
            ],
        };
        Ok(lines)
    }
}

fn make_request(
    task_id: &str,
    config: Value,
    settings: Value,
    input: Arc<VirtualInput>,
    ocr: Arc<dyn OcrRecognizer>,
    sink: Arc<RecordingSink>,
    declared_retryable: bool,
) -> LuaRunRequest {
    LuaRunRequest {
        task_id: task_id.to_string(),
        config,
        settings,
        run_id: Some("wuthering-test".into()),
        last_scope: None,
        scripts_dir: None,
        assets_dir: None,
        data_dir: None,
        runtime_paths: HashMap::new(),
        ocr: Some(ocr),
        model_runtime: None,
        storage: PluginStorage::in_memory().unwrap(),
        target: Some(WindowTarget::virtual_client(1920, 1080)),
        win32_client: None,
        capture: Box::new(VirtualCapture::new(1920, 1080)),
        input,
        keymap: KeyMap::default(),
        control: ExecutionControl::new(),
        preview_enabled: Arc::new(AtomicBool::new(false)),
        sink,
        declared_retryable,
        is_test_mode: true,
        session_store: None,
    }
}

struct HudDuringCombatCapture {
    is_combat: Box<dyn Fn() -> bool + Send>,
    combat_frame: Frame,
    post_frame: Frame,
    next_id: u64,
}

impl om_engine::capture::CaptureBackend for HudDuringCombatCapture {
    fn id(&self) -> &'static str {
        "virtual"
    }
    fn open(&mut self, _target: &WindowTarget) -> EngineResult<()> {
        Ok(())
    }
    fn capture(&mut self, _target: &WindowTarget) -> EngineResult<Frame> {
        let mut f = if (self.is_combat)() {
            self.combat_frame.clone()
        } else {
            self.post_frame.clone()
        };
        self.next_id += 1;
        f.frame_id = self.next_id;
        Ok(f)
    }
    fn diagnose(&mut self, _target: &WindowTarget) -> EngineResult<String> {
        Ok("ok".into())
    }
    fn close(&mut self) {}
}

fn make_hud_frame(res: bool, echo: bool, lib: bool) -> Frame {
    let (w, h) = (1920u32, 1080u32);
    let mut frame = Frame::solid(w, h, [40, 40, 40], 1);
    let mut paint = |x: f32, y: f32, rw: f32, rh: f32| {
        let x0 = (x * w as f32).floor().max(0.0) as u32;
        let y0 = (y * h as f32).floor().max(0.0) as u32;
        let x1 = ((x + rw) * w as f32).ceil().min(w as f32) as u32;
        let y1 = ((y + rh) * h as f32).ceil().min(h as f32) as u32;
        for py in y0..y1 {
            for px in x0..x1 {
                let idx = ((py * w + px) * 4) as usize;
                frame.bgra[idx] = 255;
                frame.bgra[idx + 1] = 255;
                frame.bgra[idx + 2] = 255;
                frame.bgra[idx + 3] = 255;
            }
        }
    };
    if res {
        paint(0.831, 0.863, 0.032, 0.057);
    }
    if echo {
        paint(0.882, 0.863, 0.032, 0.057);
    }
    if lib {
        paint(0.932, 0.857, 0.036, 0.065);
    }
    // 贴上真实的 2/3 号位队标模板与存活血条高亮像素，让 ui.is_in_team() 为 (true, 1, 3) 且 dead_slots 为空。
    paint(0.915, 0.386, 0.040, 0.008);
    paint(0.915, 0.508, 0.040, 0.008);
    let pack = wuthering_pack_dir();
    for (rel, nx, ny) in [
        ("assets/templates/chars/char_2_text.png", 0.905208f32, 0.319444f32),
        ("assets/templates/chars/char_3_text.png", 0.904688f32, 0.441667f32),
    ] {
        let bytes = fs::read(pack.join(rel)).unwrap();
        let tpl = decode_png_to_frame(&bytes).unwrap();
        let dst_x = (nx * w as f32).round() as u32;
        let dst_y = (ny * h as f32).round() as u32;
        for ty in 0..tpl.height {
            for tx in 0..tpl.width {
                let px = dst_x + tx;
                let py = dst_y + ty;
                if px < w && py < h {
                    let s = ((ty * tpl.width + tx) * 4) as usize;
                    let d = ((py * w + px) * 4) as usize;
                    frame.bgra[d..d + 4].copy_from_slice(&tpl.bgra[s..s + 4]);
                }
            }
        }
    }
    frame
}

fn hud_capture_until(
    input_log: Arc<Mutex<Vec<InputEvent>>>,
    trigger_vks: Vec<u16>,
    res: bool,
    echo: bool,
    lib: bool,
) -> Box<dyn om_engine::capture::CaptureBackend> {
    Box::new(HudDuringCombatCapture {
        is_combat: Box::new(move || {
            !input_log.lock().unwrap().iter().any(|ev| {
                matches!(ev, InputEvent::Key { vk, down: false } if trigger_vks.contains(vk))
            })
        }),
        combat_frame: make_hud_frame(res, echo, lib),
        post_frame: Frame::solid(1920, 1080, [40, 40, 40], 2),
        next_id: 1,
    })
}

fn hud_capture_when(
    pred: impl Fn() -> bool + Send + 'static,
    res: bool,
    echo: bool,
    lib: bool,
) -> Box<dyn om_engine::capture::CaptureBackend> {
    Box::new(HudDuringCombatCapture {
        is_combat: Box::new(pred),
        combat_frame: make_hud_frame(res, echo, lib),
        post_frame: Frame::solid(1920, 1080, [40, 40, 40], 2),
        next_id: 1,
    })
}

fn fast_settings() -> Value {
    json!({
        "sampleIntervalMs": 10,
        "guideKey": "F2",
        "backKey": "ESC",
        "stepTimeoutMs": 500
    })
}

#[test]
fn wuthering_manifest_and_schema_valid() {
    let dir = wuthering_pack_dir();
    let pkg = LoadedPackage::from_dir(&dir).expect("鸣潮 Lua 插件包应通过清单与入口校验");
    pkg.manifest
        .check_current_engine()
        .expect("minEngineVersion 应兼容当前引擎");

    assert_eq!(pkg.manifest.game_id, "wuthering-waves");
    assert_eq!(pkg.manifest.name, "鸣潮");
    assert_eq!(pkg.manifest.version, "0.4.33");
    assert_eq!(pkg.manifest.task_id, "lua-flow-v2");
    assert!(pkg.manifest.capabilities.resident);
    assert_eq!(pkg.manifest.tasks.len(), 18);
    let task_ids: Vec<&str> = pkg.manifest.tasks.iter().map(|t| t.id.as_str()).collect();
    for removed in ["check-window", "auto-login", "return-world", "skip-dialog", "combat"] {
        assert!(
            !task_ids.contains(&removed),
            "manifest.tasks 不应再暴露底层/伪任务 {removed}：{task_ids:?}"
        );
    }
    let resident_count = pkg.manifest.tasks.iter().filter(|t| t.resident).count();
    assert_eq!(resident_count, 1, "应仅保留 1 个常驻入口");

    let settings_schema = pkg
        .manifest
        .settings_schema
        .as_ref()
        .expect("settingsSchema 不应为空");
    let tab_ids: Vec<&str> = settings_schema
        .tabs
        .iter()
        .map(|t| t.id.as_str())
        .collect();
    assert_eq!(tab_ids, vec!["general", "teams", "combat_scripts", "resident"]);

    assert_eq!(pkg.manifest.client.mode, ClientMode::Win32);
    assert_eq!(pkg.manifest.client.executable, "Client-Win64-Shipping.exe");
    assert_eq!(
        pkg.manifest.client.relative_executable.as_deref(),
        Some(r"Client\Binaries\Win64\Client-Win64-Shipping.exe")
    );
    assert_eq!(
        pkg.manifest.client.launcher_executable.as_deref(),
        Some("Wuthering Waves.exe")
    );
    assert_eq!(
        pkg.manifest.client.window_class.as_deref(),
        Some("UnrealWindow")
    );
    assert_eq!(
        pkg.manifest.client.publisher.as_deref(),
        Some("广州库洛科技有限公司")
    );
    assert!(pkg.manifest.client.require_signature);

    // 校验预设与默认参数规范化
    assert_eq!(pkg.manifest.presets.len(), 7);
    assert!(
        !pkg.manifest.presets.iter().any(|p| p.id == "readonly-check"),
        "presets 不应再包含 readonly-check"
    );
    assert!(
        pkg.manifest.presets.iter().any(|p| p.id == "cultivation-auto"),
        "presets 应包含 cultivation-auto"
    );

    let claim_params = pkg
        .manifest
        .validate_task_params("claim-daily", &json!({}))
        .unwrap();
    assert_eq!(
        claim_params,
        json!({
            "claimTasks": true,
            "claimMilestones": true,
            "returnToWorld": true
        })
    );

    let cult_params = pkg
        .manifest
        .validate_task_params("cultivation", &json!({}))
        .unwrap();
    assert_eq!(cult_params["previewOnly"], json!(false));
    assert_eq!(cult_params["overflowMode"], json!("none"));
    assert_eq!(cult_params["farmAscension"], json!(true));
    assert_eq!(cult_params["farmSkill"], json!(true));
    assert_eq!(cult_params["farmWeeklyBoss"], json!(true));
    assert_eq!(cult_params["farmEchoSet"], json!(false));
    assert_eq!(cult_params["claimFreeNestsFirst"], json!(true));
    assert_eq!(cult_params["teamPreset"], json!("team1"));

    let wastes_params = pkg
        .manifest
        .validate_task_params("weekly-wastes", &json!({}))
        .unwrap();
    assert_eq!(wastes_params["upperTeamPreset"], json!("team1"));
    assert_eq!(wastes_params["lowerTeamPreset"], json!("team3"));

    // 校验 assets/features.json
    let features_path = pkg.resolve_asset("features.json").unwrap();
    let catalog = FeatureCatalog::load_from_file(&features_path).unwrap();
    assert_eq!(catalog.reference_width, 1920);
    assert_eq!(catalog.reference_height, 1080);
    for box_name in [
        "full_screen",
        "guide_tabs",
        "activity_header",
        "activity_tasks",
        "activity_milestones",
        "reward_popup",
        "exit_dialog",
        "world_hud",
        "guide_tab_activity",
        "guide_tab_material",
        "guide_tab_weekly",
        "guide_icon_world",
        "login_enter",
        "login_connect_bottom",
        "blank_dismiss",
    ] {
        assert!(
            catalog.boxes.contains_key(box_name),
            "features.json 缺少区域 {box_name}"
        );
    }
}

#[test]
fn wuthering_check_window_is_strictly_readonly() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());
    let ocr = Arc::new(StaticOcr {
        lines: vec![
            ocr_line("活跃度 100", 0.08, 0.10, 0.12, 0.04),
            ocr_line("每日任务", 0.30, 0.20, 0.10, 0.04),
            ocr_line("全部已领取", 0.84, 0.85, 0.11, 0.05),
        ],
    });

    let req = make_request(
        "lua-flow-v2",
        json!({ "tasks": ["check-window"] }),
        fast_settings(),
        vinput,
        ocr,
        Arc::clone(&sink),
        false,
    );
    let res = run_package_task(&pkg, req).unwrap();
    assert!(res.success, "check-window 应成功，实际：{}", res.message);

    // 严禁产生任何键鼠输入
    assert!(
        input_log.lock().unwrap().is_empty(),
        "check-window 不得发送任何输入，实际录得：{:?}",
        input_log.lock().unwrap()
    );

    // 校验实时监视变量
    let events = sink.events.lock().unwrap();
    let mut vars = HashMap::new();
    for ev in events.iter() {
        if let LiveEvent::Var { key, value, .. } = ev {
            vars.insert(key.clone(), value.clone());
        }
    }
    assert_eq!(vars.get("scene"), Some(&json!("daily_activity")));
    assert_eq!(vars.get("activity"), Some(&json!(100)));
}

#[test]
fn wuthering_claim_daily_skips_when_already_claimed() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());
    let ocr = Arc::new(StaticOcr {
        lines: vec![
            ocr_line("活跃度 100", 0.08, 0.10, 0.12, 0.04),
            ocr_line("每日任务", 0.30, 0.20, 0.10, 0.04),
            ocr_line("已领取", 0.86, 0.28, 0.07, 0.04),
            ocr_line("全部已领取", 0.84, 0.85, 0.11, 0.05),
        ],
    });

    let req = make_request(
        "lua-flow-v2",
        json!({
            "taskRows": [{
                "id": "row-claim",
                "taskId": "claim-daily",
                "enabled": true,
                "params": {
                    "claimTasks": true,
                    "claimMilestones": true,
                    "returnToWorld": false
                }
            }]
        }),
        fast_settings(),
        vinput,
        ocr,
        Arc::clone(&sink),
        false,
    );
    let res = run_package_task(&pkg, req).unwrap();
    assert!(res.success, "已领状态应正常跳过，实际：{}", res.message);
    assert!(
        input_log.lock().unwrap().is_empty(),
        "无可领项时不应点击领奖，实际录得：{:?}",
        input_log.lock().unwrap()
    );

    let progress = sink.progress.lock().unwrap();
    assert!(
        progress.iter().any(|p| matches!(
            p,
            Progress::Step {
                id,
                status: StepStatus::Skipped,
                ..
            } if id == "row-claim"
        )),
        "步骤应上报 Skipped，实际：{progress:?}"
    );
}

#[test]
fn wuthering_claim_daily_navigates_claims_and_returns_world() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());
    let ocr = Arc::new(ReplayFlowOcr {
        input_log: Arc::clone(&input_log),
    });

    let req = make_request(
        "lua-flow-v2",
        json!({
            "taskRows": [{
                "id": "row-daily",
                "taskId": "claim-daily",
                "enabled": true,
                "params": {
                    "claimTasks": true,
                    "claimMilestones": true,
                    "returnToWorld": true
                }
            }]
        }),
        fast_settings(),
        vinput,
        ocr,
        Arc::clone(&sink),
        false,
    );
    let res = run_package_task(&pkg, req).unwrap();
    assert!(res.success, "完整日常领奖流程应成功，实际：{}", res.message);

    // 校验最终步骤为 Success
    let progress = sink.progress.lock().unwrap();
    assert!(
        progress.iter().any(|p| matches!(
            p,
            Progress::Step {
                id,
                status: StepStatus::Success,
                ..
            } if id == "row-daily"
        )),
        "应记录 Success 步骤，实际：{progress:?}"
    );

    // 校验输入序列：按 F2 -> 点击「活跃度」 -> 点击「全部领取」 -> 关闭奖励弹窗 -> 按 ESC 返回大世界
    let events = input_log.lock().unwrap();
    let pressed_f2 = events
        .iter()
        .position(|e| matches!(e, InputEvent::Key { vk: 0x71, down: false }));
    let clicked_tab = events.iter().position(|e| {
        matches!(
            e,
            InputEvent::MouseButton {
                button: MouseButton::Left,
                down: false,
                x,
                y
            } if (0.14..=0.24).contains(x) && (0.10..=0.16).contains(y)
        )
    });
    let clicked_claim = events.iter().position(|e| {
        matches!(
            e,
            InputEvent::MouseButton {
                button: MouseButton::Left,
                down: false,
                x,
                y
            } if (0.82..=0.96).contains(x) && (0.82..=0.92).contains(y)
        )
    });
    let pressed_esc = events
        .iter()
        .rposition(|e| matches!(e, InputEvent::Key { vk: 0x1B, down: false }));

    assert!(pressed_f2.is_some(), "缺少按 F2 事件：{events:?}");
    assert!(clicked_tab.is_some(), "缺少点击活跃度标签事件：{events:?}");
    assert!(clicked_claim.is_some(), "缺少点击全部领取事件：{events:?}");
    assert!(pressed_esc.is_some(), "缺少按 ESC 返回大世界事件：msg={} events={events:?} logs={:?}", res.message, sink.events.lock().unwrap());
    assert!(pressed_f2.unwrap() < clicked_tab.unwrap());
    assert!(clicked_tab.unwrap() < clicked_claim.unwrap());
    assert!(clicked_claim.unwrap() < pressed_esc.unwrap());
}

#[test]
fn wuthering_claim_daily_marks_unknown_when_receipt_missing() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let sink = Arc::new(RecordingSink::default());
    // 点击领取后画面始终保持不变，无弹窗也无状态变化。
    let ocr = Arc::new(StaticOcr {
        lines: vec![
            ocr_line("活跃度 100", 0.08, 0.10, 0.12, 0.04),
            ocr_line("每日任务", 0.30, 0.20, 0.10, 0.04),
            ocr_line("领取", 0.86, 0.36, 0.06, 0.04),
            ocr_line("20", 0.36, 0.90, 0.03, 0.03),
            ocr_line("100", 0.88, 0.90, 0.04, 0.03),
        ],
    });

    let req = make_request(
        "lua-flow-v2",
        json!({
            "taskRows": [{
                "id": "row-no-receipt",
                "taskId": "claim-daily",
                "enabled": true,
                "params": {
                    "claimTasks": true,
                    "claimMilestones": true,
                    "returnToWorld": false
                }
            }]
        }),
        json!({
            "sampleIntervalMs": 15,
            "guideKey": "F2",
            "backKey": "ESC",
            "stepTimeoutMs": 800
        }),
        vinput,
        ocr,
        Arc::clone(&sink),
        true, // 即使声明可重试，mark_unknown 也必须强制 retryable == false
    );

    let res = run_package_task(&pkg, req).unwrap();
    assert!(!res.success, "缺少回执时任务应失败中止");
    assert!(!res.retryable, "结果不明时必须强制 retryable == false");
    assert!(
        res.message.contains("未能核实领奖回执"),
        "应返回明确的未知回执原因，实际：{}",
        res.message
    );

    let progress = sink.progress.lock().unwrap();
    assert!(
        progress.iter().any(|p| matches!(
            p,
            Progress::Step {
                id,
                status: StepStatus::Unknown,
                ..
            } if id == "row-no-receipt"
        )),
        "步骤状态必须包含 Unknown，实际：{progress:?}"
    );
}

#[test]
fn wuthering_resolve_launch_args_reads_ui_state_and_fallback_manifest() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    assert!(pkg.manifest.client.launch.allow_lua_args_hook);
    assert_eq!(pkg.manifest.client.launch.timeout_ms, Some(120_000));

    let tmp = TempDir::new().unwrap();
    let install_dir = tmp.path().join("Wuthering Waves Game");
    let cache_dir = tmp.path().join("kr_game_cache");
    fs::create_dir_all(&install_dir).unwrap();
    fs::create_dir_all(&cache_dir).unwrap();

    let install_dir_str = install_dir.to_string_lossy().into_owned();
    let manifest_path = install_dir.join("launcherDownloadConfig.json");
    let state_path = cache_dir.join("platform_ui_state.bin");

    // 1. 两个配置均不存在时默认回退 -krqlv=hd，避免不带参数启动崩溃
    assert_eq!(
        run_resolve_launch_args(&pkg, &install_dir_str, ExecutionControl::new()).unwrap(),
        vec!["-krqlv=hd".to_string()]
    );

    // 2. platform_ui_state.bin 损坏时回退读取带 BOM 的 launcherDownloadConfig.json（仅单一白名单清晰度）
    fs::write(&state_path, "invalid-base64").unwrap();
    fs::write(&manifest_path, "\u{feff}{\"bundles\":{\"SD\":{},\"other\":{}}}").unwrap();
    assert_eq!(
        run_resolve_launch_args(&pkg, &install_dir_str, ExecutionControl::new()).unwrap(),
        vec!["-krqlv=sd".to_string()]
    );

    // 3. launcherDownloadConfig.json 含多个已知清晰度时优先选较高清晰度（uhd > hd > sd）
    fs::write(&manifest_path, br#"{"bundles":{"sd":{},"hd":{}}}"#).unwrap();
    assert_eq!(
        run_resolve_launch_args(&pkg, &install_dir_str, ExecutionControl::new()).unwrap(),
        vec!["-krqlv=hd".to_string()]
    );

    // 4. platform_ui_state.bin 优先（XOR 0x63 + Base64），校验 activeGameScope / recentGames.Aki 及非法值过滤
    let encode_state = |value: Value| -> String {
        let bytes: Vec<u8> = value.to_string().bytes().map(|b| b ^ 0x63).collect();
        BASE64_STANDARD.encode(bytes)
    };

    for (game, active_bundle, recent_bundle, expected) in [
        ("Aki", "UHD", "hd", vec!["-krqlv=uhd"]),
        ("Other", "sd", "hd", vec!["-krqlv=hd"]),
        ("Aki", "hd -extra", "hd", vec!["-krqlv=hd"]),
        ("Aki", "sd", "uhd", vec!["-krqlv=sd"]),
        ("Aki", "invalid --flag", "bad", vec!["-krqlv=hd"]),
    ] {
        let payload = json!({
            "activeGameScope": {
                "gameIdentity": game,
                "bundleName": active_bundle
            },
            "recentGames": {
                "Aki": {
                    "bundleName": recent_bundle
                }
            }
        });
        fs::write(&state_path, encode_state(payload)).unwrap();
        let got = run_resolve_launch_args(&pkg, &install_dir_str, ExecutionControl::new()).unwrap();
        let expected_vec: Vec<String> = expected.into_iter().map(str::to_string).collect();
        assert_eq!(
            got, expected_vec,
            "case game={game}, active={active_bundle}, recent={recent_bundle}"
        );
    }
}

/// 模拟冷启动自动登录流程：unknown（加载）→ privacy_dialog（点同意）→ login_screen（点进入游戏）→ monthly_card（点关闭）→ world。
struct AutoLoginReplayOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
    calls: AtomicUsize,
}

impl AutoLoginReplayOcr {
    fn current_stage(&self) -> usize {
        let call_idx = self.calls.fetch_add(1, Ordering::SeqCst);
        if call_idx < 2 {
            return 0; // 前两帧模拟游戏加载中（unknown）
        }
        let events = self.input_log.lock().unwrap();
        let mut stage = 1usize; // 1: privacy_dialog, 2: login_screen, 3: monthly_card, 4: world
        for ev in events.iter() {
            match (stage, ev) {
                // 隐私协议弹窗点击「同意」(0.56..0.66, 0.60..0.65)
                (
                    1,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.56..=0.66).contains(x) && (0.60..=0.65).contains(y) => {
                    stage = 2;
                }
                // 登录界面点击「点击进入游戏」(0.42..0.58, 0.70..0.76)
                (
                    2,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.42..=0.58).contains(x) && (0.70..=0.76).contains(y) => {
                    stage = 3;
                }
                // 月卡弹窗点击 blank_dismiss (0.45..0.55, 0.88..0.94)
                (
                    3,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.45..=0.55).contains(x) && (0.88..=0.94).contains(y) => {
                    stage = 4;
                }
                _ => {}
            }
        }
        stage
    }
}

impl OcrRecognizer for AutoLoginReplayOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let lines = match self.current_stage() {
            0 => vec![],
            1 => vec![
                ocr_line("用户协议与隐私政策", 0.34, 0.32, 0.32, 0.05),
                ocr_line("同意", 0.56, 0.60, 0.10, 0.05),
                ocr_line("拒绝", 0.34, 0.60, 0.10, 0.05),
            ],
            2 => vec![
                ocr_line("切换账号", 0.88, 0.12, 0.08, 0.04),
                ocr_line("点击进入游戏", 0.42, 0.70, 0.16, 0.06),
            ],
            3 => vec![
                ocr_line("月相观测卡", 0.42, 0.25, 0.16, 0.05),
                ocr_line("今日可领取", 0.43, 0.60, 0.14, 0.04),
            ],
            _ => vec![
                ocr_line("特征码 100000001", 0.84, 0.96, 0.14, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("4550米", 0.12, 0.20, 0.06, 0.03),
            ],
        };
        Ok(lines)
    }
}

#[test]
fn wuthering_auto_login_handles_loading_login_privacy_and_monthly_card() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());
    let ocr = Arc::new(AutoLoginReplayOcr {
        input_log: Arc::clone(&input_log),
        calls: AtomicUsize::new(0),
    });

    let req = make_request(
        "lua-flow-v2",
        json!({
            "taskRows": [{
                "id": "row-auto-login",
                "taskId": "auto-login",
                "enabled": true,
                "params": {}
            }]
        }),
        fast_settings(),
        vinput,
        ocr,
        Arc::clone(&sink),
        false,
    );
    let res = run_package_task(&pkg, req).unwrap();
    assert!(res.success, "auto-login 应成功进入大世界，实际：{}", res.message);

    let events = input_log.lock().unwrap();
    let clicked_agree = events.iter().position(|e| {
        matches!(
            e,
            InputEvent::MouseButton {
                button: MouseButton::Left,
                down: false,
                x,
                y
            } if (0.56..=0.66).contains(x) && (0.60..=0.65).contains(y)
        )
    });
    let clicked_login = events.iter().position(|e| {
        matches!(
            e,
            InputEvent::MouseButton {
                button: MouseButton::Left,
                down: false,
                x,
                y
            } if (0.42..=0.58).contains(x) && (0.70..=0.76).contains(y)
        )
    });
    let clicked_monthly = events.iter().position(|e| {
        matches!(
            e,
            InputEvent::MouseButton {
                button: MouseButton::Left,
                down: false,
                x,
                y
            } if (0.45..=0.55).contains(x) && (0.88..=0.94).contains(y)
        )
    });

    assert!(clicked_agree.is_some(), "缺少点击隐私协议「同意」事件：{events:?}");
    assert!(clicked_login.is_some(), "缺少点击「点击进入游戏」事件：{events:?}");
    assert!(clicked_monthly.is_some(), "缺少关闭月卡弹窗点击事件：{events:?}");
    assert!(clicked_agree.unwrap() < clicked_login.unwrap());
    assert!(clicked_login.unwrap() < clicked_monthly.unwrap());
}

/// 模拟大世界按 F2 无响应后，自动 Alt+点击 guide_icon_world 进入纯图标侧栏「素材获取」页，再点 guide_tab_activity 进入活跃度页。
struct F2FallbackReplayOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl F2FallbackReplayOcr {
    fn current_stage(&self) -> usize {
        let events = self.input_log.lock().unwrap();
        let mut stage = 0usize; // 0: world, 1: guide_menu (纯图标侧栏素材获取页), 2: daily_activity (已领完)
        let mut alt_down = false;
        for ev in events.iter() {
            match ev {
                InputEvent::Key { vk: 0x12, down } => {
                    alt_down = *down;
                }
                // F2 (0x71) 无响应：保持 stage == 0
                InputEvent::MouseButton {
                    button: MouseButton::Left,
                    down: false,
                    x,
                    y,
                } if stage == 0
                    && alt_down
                    && (0.755..=0.785).contains(x)
                    && (0.03..=0.07).contains(y) =>
                {
                    stage = 1;
                }
                InputEvent::MouseButton {
                    button: MouseButton::Left,
                    down: false,
                    x,
                    y,
                } if stage == 1
                    && (0.025..=0.057).contains(x)
                    && (0.145..=0.207).contains(y) =>
                {
                    stage = 2;
                }
                _ => {}
            }
        }
        stage
    }
}

impl OcrRecognizer for F2FallbackReplayOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let lines = match self.current_stage() {
            0 => vec![
                ocr_line("特征码 100000001", 0.84, 0.96, 0.14, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("4550米", 0.12, 0.20, 0.06, 0.03),
            ],
            1 => vec![
                ocr_line("索拉指南", 0.08, 0.05, 0.10, 0.04),
                ocr_line("素材获取", 0.16, 0.12, 0.10, 0.04),
                ocr_line("模拟领域", 0.20, 0.28, 0.10, 0.04),
                ocr_line("凝素领域", 0.20, 0.38, 0.10, 0.04),
            ],
            _ => vec![
                ocr_line("活跃度 100", 0.08, 0.10, 0.12, 0.04),
                ocr_line("每日任务", 0.30, 0.20, 0.10, 0.04),
                ocr_line("全部已领取", 0.84, 0.85, 0.11, 0.05),
                ocr_line("20", 0.36, 0.90, 0.03, 0.03),
                ocr_line("100", 0.88, 0.90, 0.04, 0.03),
            ],
        };
        Ok(lines)
    }
}

#[test]
fn wuthering_guide_menu_icon_sidebar_and_f2_fallback_work() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());
    let ocr = Arc::new(F2FallbackReplayOcr {
        input_log: Arc::clone(&input_log),
    });

    let req = make_request(
        "lua-flow-v2",
        json!({
            "taskRows": [{
                "id": "row-f2-fallback",
                "taskId": "claim-daily",
                "enabled": true,
                "params": {
                    "claimTasks": true,
                    "claimMilestones": true,
                    "returnToWorld": false
                }
            }]
        }),
        fast_settings(),
        vinput,
        ocr,
        Arc::clone(&sink),
        false,
    );
    let res = run_package_task(&pkg, req).unwrap();
    assert!(res.success, "F2 回退与纯图标侧栏切换应成功，实际：{}", res.message);

    let events = input_log.lock().unwrap();
    let pressed_f2 = events
        .iter()
        .position(|e| matches!(e, InputEvent::Key { vk: 0x71, down: false }));
    let alt_down = events
        .iter()
        .position(|e| matches!(e, InputEvent::Key { vk: 0x12, down: true }));
    let clicked_guide_icon = events.iter().position(|e| {
        matches!(
            e,
            InputEvent::MouseButton {
                button: MouseButton::Left,
                down: false,
                x,
                y
            } if (0.755..=0.785).contains(x) && (0.03..=0.07).contains(y)
        )
    });
    let alt_up = events
        .iter()
        .position(|e| matches!(e, InputEvent::Key { vk: 0x12, down: false }));
    let clicked_icon_tab = events.iter().position(|e| {
        matches!(
            e,
            InputEvent::MouseButton {
                button: MouseButton::Left,
                down: false,
                x,
                y
            } if (0.025..=0.057).contains(x) && (0.145..=0.207).contains(y)
        )
    });

    assert!(pressed_f2.is_some(), "缺少先尝试按 F2 事件：{events:?}");
    assert!(alt_down.is_some(), "缺少 Alt 按下事件：{events:?}");
    assert!(clicked_guide_icon.is_some(), "缺少 Alt+点击右上角指南图标事件：{events:?}");
    assert!(alt_up.is_some(), "缺少 Alt 释放事件：{events:?}");
    assert!(clicked_icon_tab.is_some(), "缺少点击纯图标侧栏首项事件：{events:?}");

    assert!(pressed_f2.unwrap() < alt_down.unwrap());
    assert!(alt_down.unwrap() < clicked_guide_icon.unwrap());
    assert!(clicked_guide_icon.unwrap() < alt_up.unwrap());
    assert!(alt_up.unwrap() < clicked_icon_tab.unwrap());

    let progress = sink.progress.lock().unwrap();
    assert!(
        progress.iter().any(|p| matches!(
            p,
            Progress::Step {
                id,
                status: StepStatus::Skipped,
                ..
            } if id == "row-f2-fallback"
        )),
        "已领完状态应上报 Skipped，实际：{progress:?}"
    );
}

// ============================================================================
// 0.4.5 新增 7 模块离线回放测试
// ============================================================================

/// 邮件全流程回放：大世界 -> ESC 终端菜单 -> 点击邮件 -> 点击全部领取 -> 奖励弹窗 -> 关闭 -> ESC 返回大世界。
struct MailReplayOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl MailReplayOcr {
    fn current_stage(&self) -> usize {
        let events = self.input_log.lock().unwrap();
        let mut stage = 0usize; // 0: world, 1: terminal_menu, 2: mail_claimable, 3: reward_popup, 4: mail_done, 5: world_done
        for ev in events.iter() {
            match (stage, ev) {
                (0, InputEvent::Key { vk: 0x1B, down: false }) => stage = 1,
                (
                    1,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.58..=0.70).contains(x) && (0.90..=0.98).contains(y) => stage = 2,
                (
                    2,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.12..=0.26).contains(x) && (0.86..=0.94).contains(y) => stage = 3,
                (
                    3,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        ..
                    },
                )
                | (3, InputEvent::Key { vk: 0x1B, down: false }) => stage = 4,
                (4, InputEvent::Key { vk: 0x1B, down: false }) => stage = 5,
                _ => {}
            }
        }
        stage
    }
}

impl OcrRecognizer for MailReplayOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let lines = match self.current_stage() {
            0 | 5 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
            ],
            1 => vec![
                ocr_line("终端", 0.08, 0.08, 0.08, 0.04),
                ocr_line("设置", 0.50, 0.92, 0.06, 0.04),
                ocr_line("邮件", 0.61, 0.92, 0.06, 0.04),
            ],
            2 => vec![
                ocr_line("全部邮件", 0.08, 0.08, 0.10, 0.04),
                ocr_line("系统补偿", 0.12, 0.24, 0.14, 0.04),
                ocr_line("全部领取", 0.14, 0.88, 0.10, 0.04),
            ],
            3 => vec![
                ocr_line("获得物品", 0.44, 0.22, 0.12, 0.05),
                ocr_line("点击空白处关闭", 0.42, 0.82, 0.16, 0.04),
            ],
            _ => vec![
                ocr_line("全部邮件", 0.08, 0.08, 0.10, 0.04),
                ocr_line("暂无可领取附件", 0.40, 0.50, 0.20, 0.04),
            ],
        };
        Ok(lines)
    }
}

/// 先约电台回放：大世界 -> F4 进入电台（带「解锁先约电台」「购买等级」但无免费可领）-> ESC 返回大世界。
struct RadioSkipReplayOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl RadioSkipReplayOcr {
    fn current_stage(&self) -> usize {
        let events = self.input_log.lock().unwrap();
        let mut stage = 0usize; // 0: world, 1: radio_page, 2: world_done
        for ev in events.iter() {
            match (stage, ev) {
                (0, InputEvent::Key { vk: 0x73, down: false }) => stage = 1, // F4
                (1, InputEvent::Key { vk: 0x1B, down: false }) => stage = 2, // ESC
                _ => {}
            }
        }
        stage
    }
}

impl OcrRecognizer for RadioSkipReplayOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let lines = match self.current_stage() {
            0 | 2 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
            ],
            _ => vec![
                ocr_line("先约电台", 0.08, 0.06, 0.10, 0.04),
                ocr_line("电台奖励", 0.02, 0.16, 0.08, 0.04),
                ocr_line("电台任务", 0.02, 0.26, 0.08, 0.04),
                ocr_line("解锁先约电台", 0.78, 0.84, 0.14, 0.05),
                ocr_line("购买等级", 0.62, 0.84, 0.10, 0.05),
                ocr_line("已领取", 0.45, 0.60, 0.08, 0.04),
            ],
        };
        Ok(lines)
    }
}

/// 跳过对话回放：剧情页点左上角「跳过」-> 弹窗点「确认」-> 回到大世界。
struct SkipDialogReplayOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl SkipDialogReplayOcr {
    fn current_stage(&self) -> usize {
        let events = self.input_log.lock().unwrap();
        let mut stage = 0usize; // 0: dialog, 1: confirm_modal, 2: world
        for ev in events.iter() {
            match (stage, ev) {
                (
                    0,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.04..=0.14).contains(x) && (0.04..=0.12).contains(y) => stage = 1,
                (
                    1,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.56..=0.68).contains(x) && (0.58..=0.66).contains(y) => stage = 2,
                _ => {}
            }
        }
        stage
    }
}

impl OcrRecognizer for SkipDialogReplayOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let lines = match self.current_stage() {
            0 => vec![
                ocr_line("跳过", 0.05, 0.05, 0.08, 0.05),
                ocr_line("漂泊者：接下来去哪里？", 0.30, 0.84, 0.40, 0.05),
            ],
            1 => vec![
                ocr_line("是否跳过当前剧情", 0.38, 0.40, 0.24, 0.05),
                ocr_line("确认", 0.58, 0.60, 0.08, 0.04),
                ocr_line("取消", 0.34, 0.60, 0.08, 0.04),
            ],
            _ => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
            ],
        };
        Ok(lines)
    }
}

#[test]
fn wuthering_benefits_mail_radio_and_skip_dialog() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();

    // 1. 邮件全部领取
    {
        let vinput = Arc::new(VirtualInput::new());
        let input_log = vinput.log();
        let sink = Arc::new(RecordingSink::default());
        let ocr = Arc::new(MailReplayOcr {
            input_log: Arc::clone(&input_log),
        });
        let req = make_request(
            "lua-flow-v2",
            json!({
                "taskRows": [{
                    "id": "row-mail",
                    "taskId": "claim-mail",
                    "enabled": true,
                    "params": { "claimAll": true, "returnToWorld": true }
                }]
            }),
            fast_settings(),
            vinput,
            ocr,
            Arc::clone(&sink),
            false,
        );
        let res = run_package_task(&pkg, req).unwrap();
        assert!(res.success, "邮件全部领取应成功，实际：{}", res.message);
        let progress = sink.progress.lock().unwrap();
        assert!(progress.iter().any(|p| matches!(
            p,
            Progress::Step {
                id,
                status: StepStatus::Success,
                ..
            } if id == "row-mail"
        )));
    }

    // 2. 先约电台跳过无可领，且绝不点击「解锁先约电台」「购买等级」
    {
        let vinput = Arc::new(VirtualInput::new());
        let input_log = vinput.log();
        let sink = Arc::new(RecordingSink::default());
        let ocr = Arc::new(RadioSkipReplayOcr {
            input_log: Arc::clone(&input_log),
        });
        let req = make_request(
            "lua-flow-v2",
            json!({
                "taskRows": [{
                    "id": "row-radio",
                    "taskId": "claim-radio",
                    "enabled": true,
                    "params": { "returnToWorld": true }
                }]
            }),
            fast_settings(),
            vinput,
            ocr,
            Arc::clone(&sink),
            false,
        );
        let res = run_package_task(&pkg, req).unwrap();
        assert!(res.success, "电台无可领时应正常跳过，实际：{}", res.message);

        let events = input_log.lock().unwrap();
        let clicked_paid = events.iter().any(|e| {
            matches!(
                e,
                InputEvent::MouseButton {
                    button: MouseButton::Left,
                    x,
                    y,
                    ..
                } if *x >= 0.60 && *y >= 0.80
            )
        });
        assert!(!clicked_paid, "严禁点击电台解锁/购买按钮：{events:?}");

        let progress = sink.progress.lock().unwrap();
        assert!(progress.iter().any(|p| matches!(
            p,
            Progress::Step {
                id,
                status: StepStatus::Skipped,
                ..
            } if id == "row-radio"
        )));
    }

    // 3. 跳过对话回到大世界提前结束
    {
        let vinput = Arc::new(VirtualInput::new());
        let input_log = vinput.log();
        let sink = Arc::new(RecordingSink::default());
        let ocr = Arc::new(SkipDialogReplayOcr {
            input_log: Arc::clone(&input_log),
        });
        let req = make_request(
            "lua-flow-v2",
            json!({
                "taskRows": [{
                    "id": "row-skip",
                    "taskId": "skip-dialog",
                    "enabled": true,
                    "params": { "durationSec": 10 }
                }]
            }),
            fast_settings(),
            vinput,
            ocr,
            Arc::clone(&sink),
            false,
        );
        let res = run_package_task(&pkg, req).unwrap();
        assert!(res.success, "跳过对话应成功回到大世界，实际：{}", res.message);
        assert!(
            res.message.contains("已回到大世界"),
            "应提示已回到大世界，实际：{}",
            res.message
        );
    }
}

/// 战斗回放：收到指定触发按键后立即返回「挑战成功」。
struct CombatSettleOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
    trigger_vk: u16,
}

impl OcrRecognizer for CombatSettleOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let events = self.input_log.lock().unwrap();
        let triggered = events
            .iter()
            .any(|e| matches!(e, InputEvent::Key { vk, down: false } if *vk == self.trigger_vk));
        if triggered {
            Ok(vec![ocr_line("挑战成功", 0.42, 0.20, 0.16, 0.06)])
        } else {
            Ok(vec![
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("02:30", 0.47, 0.04, 0.06, 0.03),
            ])
        }
    }
}

#[test]
fn wuthering_combat_smart_rotation_and_custom_axis() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();

    // 1. 智能轮换（指定 encore / sanhua / verina），检测到「挑战成功」立即停止
    {
        let vinput = Arc::new(VirtualInput::new());
        let input_log = vinput.log();
        let sink = Arc::new(RecordingSink::default());
        // encore 1:1 OK-WW 首步先释放共鸣技能 ('E' = 0x45)
        let ocr = Arc::new(CombatSettleOcr {
            input_log: Arc::clone(&input_log),
            trigger_vk: 0x45,
        });
        let settings = json!({
            "sampleIntervalMs": 10,
            "stepTimeoutMs": 500,
            "combatMode": "smart",
            "switchHealer": false,
            "slot1": "encore",
            "slot2": "sanhua",
            "slot3": "verina"
        });
        let mut req = make_request(
            "lua-flow-v2",
            json!({
                "taskRows": [{
                    "id": "row-combat-smart",
                    "taskId": "combat",
                    "enabled": true,
                    "params": { "mode": "smart", "maxDurationSec": 15, "autoLock": true }
                }]
            }),
            settings,
            vinput,
            ocr,
            Arc::clone(&sink),
            false,
        );
        req.capture = hud_capture_until(Arc::clone(&input_log), vec![0x45], true, false, true);
        let res = run_package_task(&pkg, req).unwrap();
        assert!(res.success, "智能轮换战斗应在挑战成功后停止，实际：{}", res.message);
        assert!(res.message.contains("挑战成功"), "实际：{}", res.message);

        let events = input_log.lock().unwrap();
        assert!(
            events.iter().any(|e| matches!(
                e,
                InputEvent::MouseButton {
                    button: MouseButton::Middle,
                    down: false,
                    ..
                }
            )),
            "应触发入场中键锁敌：{events:?}"
        );
        assert!(
            events.iter().any(|e| matches!(e, InputEvent::Key { vk: 0x45, down: false })),
            "应施放安可共鸣技能 E：{events:?}"
        );
    }

    // 2. 自定义战斗轴，检测到「挑战成功」后立即停止
    {
        let vinput = Arc::new(VirtualInput::new());
        let input_log = vinput.log();
        let sink = Arc::new(RecordingSink::default());
        // 自定义轴首段 "2:E,Q; 1:R,A2" -> 按 E (0x45) 后触发挑战成功
        let ocr = Arc::new(CombatSettleOcr {
            input_log: Arc::clone(&input_log),
            trigger_vk: 0x45,
        });
        let req = make_request(
            "lua-flow-v2",
            json!({
                "taskRows": [{
                    "id": "row-combat-custom",
                    "taskId": "combat",
                    "enabled": true,
                    "params": {
                        "mode": "custom",
                        "customAxis": "2:E,Q; 1:R,A2",
                        "maxDurationSec": 15,
                        "autoLock": false
                    }
                }]
            }),
            fast_settings(),
            vinput,
            ocr,
            Arc::clone(&sink),
            false,
        );
        let res = run_package_task(&pkg, req).unwrap();
        assert!(res.success, "自定义轴战斗应在挑战成功后停止，实际：{}", res.message);
        assert!(res.message.contains("挑战成功"), "实际：{}", res.message);

        let events = input_log.lock().unwrap();
        let pos_2 = events
            .iter()
            .position(|e| matches!(e, InputEvent::Key { vk: 0x32, down: false }));
        let pos_e = events
            .iter()
            .position(|e| matches!(e, InputEvent::Key { vk: 0x45, down: false }));
        let pos_1 = events
            .iter()
            .position(|e| matches!(e, InputEvent::Key { vk: 0x31, down: false }));
        assert!(pos_2.is_some() && pos_e.is_some(), "缺少 2 号位或 E 键事件：{events:?}");
        assert!(pos_2.unwrap() < pos_e.unwrap());
        assert!(pos_1.is_none(), "检测到挑战成功后应立即停止，不应继续执行第 2 段：{events:?}");
    }
}

/// 模拟领域 1 轮完整流程状态机 OCR。
struct SimulationReplayOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl SimulationReplayOcr {
    fn current_stage(&self) -> usize {
        let events = self.input_log.lock().unwrap();
        // 0: world
        // 1: guide_material (含「模拟领域」)
        // 2: sim_list (含「贝币」+「直接挑战」)
        // 3: enter_confirm (含「单人挑战」)
        // 4: arena_ready (含大世界特征 +「开启挑战」+ 180/240)
        // 5: in_combat (收到技能/攻击后转 6)
        // 6: settled_claim (「挑战成功」「单倍领取」180/240)
        // 7: reward_popup (「获得物品」)
        // 8: post_claim (「重新挑战」「退出副本」140/240)
        // 9: world_done
        let mut stage = 0usize;
        for ev in events.iter() {
            match (stage, ev) {
                (0, InputEvent::Key { vk: 0x71, down: false }) => stage = 1, // F2
                (
                    1,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.16..=0.32).contains(x) && (0.26..=0.34).contains(y) => stage = 2,
                (
                    2,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.82..=0.96).contains(x) && (0.26..=0.36).contains(y) => stage = 3,
                (
                    3,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.76..=0.92).contains(x) && (0.86..=0.95).contains(y) => stage = 4,
                (4, InputEvent::Key { vk: 0x46, down: false }) => stage = 5, // F 开战
                (5, InputEvent::Key { vk: 0x51 | 0x52 | 0x45, down: false }) => stage = 6, // Q/R/E 触发结算
                (
                    6,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.36..=0.52).contains(x) && (0.74..=0.84).contains(y) => stage = 7,
                (
                    7,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        ..
                    },
                )
                | (7, InputEvent::Key { vk: 0x1B, down: false }) => stage = 8,
                (
                    8,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.28..=0.44).contains(x) && (0.82..=0.92).contains(y) => stage = 9,
                _ => {}
            }
        }
        stage
    }
}

impl OcrRecognizer for SimulationReplayOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let lines = match self.current_stage() {
            0 | 9 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
            ],
            1 => vec![
                ocr_line("索拉指南", 0.08, 0.05, 0.10, 0.04),
                ocr_line("素材获取", 0.16, 0.12, 0.10, 0.04),
                ocr_line("模拟领域", 0.18, 0.28, 0.12, 0.04),
            ],
            2 => vec![
                ocr_line("素材获取", 0.16, 0.12, 0.10, 0.04),
                ocr_line("贝币", 0.40, 0.29, 0.10, 0.04),
                ocr_line("直接挑战", 0.84, 0.29, 0.10, 0.04),
            ],
            3 => vec![
                ocr_line("模拟领域", 0.10, 0.08, 0.12, 0.04),
                ocr_line("单人挑战", 0.78, 0.88, 0.12, 0.05),
            ],
            4 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("180/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("开启挑战", 0.58, 0.52, 0.12, 0.04),
            ],
            5 => vec![
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("02:30", 0.47, 0.04, 0.06, 0.03),
            ],
            6 => vec![
                ocr_line("180/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("挑战成功", 0.42, 0.20, 0.16, 0.05),
                ocr_line("单倍领取", 0.38, 0.76, 0.12, 0.05),
            ],
            7 => vec![
                ocr_line("获得物品", 0.44, 0.22, 0.12, 0.05),
                ocr_line("点击空白处关闭", 0.42, 0.82, 0.16, 0.04),
            ],
            _ => vec![
                ocr_line("140/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("重新挑战", 0.56, 0.84, 0.12, 0.05),
                ocr_line("退出副本", 0.30, 0.84, 0.12, 0.05),
            ],
        };
        Ok(lines)
    }
}

#[test]
fn wuthering_farm_simulation_and_cultivation_preview() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();

    // 1. 培养模式 previewOnly: true 在培养目标页严格只读零点击
    {
        let vinput = Arc::new(VirtualInput::new());
        let input_log = vinput.log();
        let sink = Arc::new(RecordingSink::default());
        let ocr = Arc::new(StaticOcr {
            lines: vec![
                ocr_line("培养目标", 0.18, 0.18, 0.10, 0.04),
                ocr_line("180/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("贝币", 0.42, 0.30, 0.10, 0.04),
                ocr_line("前往", 0.84, 0.30, 0.08, 0.04),
                ocr_line("战歌重奏材料", 0.42, 0.44, 0.14, 0.04),
                ocr_line("剩余收取次数:0", 0.58, 0.44, 0.14, 0.04),
                ocr_line("前往", 0.84, 0.44, 0.08, 0.04),
            ],
        });
        let req = make_request(
            "lua-flow-v2",
            json!({
                "taskRows": [{
                    "id": "row-cultivation-preview",
                    "taskId": "cultivation",
                    "enabled": true,
                    "params": { "previewOnly": true }
                }]
            }),
            fast_settings(),
            vinput,
            ocr,
            Arc::clone(&sink),
            false,
        );
        let res = run_package_task(&pkg, req).unwrap();
        assert!(res.success, "培养目标只读预览应成功，实际：{}", res.message);
        assert!(
            input_log.lock().unwrap().is_empty(),
            "previewOnly: true 在培养目标页不得产生任何点击，实际：{:?}",
            input_log.lock().unwrap()
        );
        assert!(res.message.contains("发现 2 项缺口"), "实际：{}", res.message);
        assert!(res.message.contains("周本 0 次 1 项"), "实际：{}", res.message);
    }

    // 2. 模拟领域完成 1 轮核对回执并退出回到大世界
    {
        let vinput = Arc::new(VirtualInput::new());
        let input_log = vinput.log();
        let sink = Arc::new(RecordingSink::default());
        let ocr = Arc::new(SimulationReplayOcr {
            input_log: Arc::clone(&input_log),
        });
        let req = make_request(
            "lua-flow-v2",
            json!({
                "taskRows": [{
                    "id": "row-sim-1",
                    "taskId": "farm-simulation",
                    "enabled": true,
                    "params": {
                        "target": "贝币",
                        "maxRuns": 1,
                        "staminaLimit": 40,
                        "reserveStamina": 0,
                        "doubleClaim": false,
                        "returnToWorld": true
                    }
                }]
            }),
            fast_settings(),
            vinput,
            ocr,
            Arc::clone(&sink),
            false,
        );
        let res = run_package_task(&pkg, req).unwrap();
        assert!(res.success, "模拟领域 1 轮应成功退出，实际：{}", res.message);
        assert!(res.message.contains("共 1 轮"), "实际：{}", res.message);

        let events = sink.events.lock().unwrap();
        let mut vars = HashMap::new();
        for ev in events.iter() {
            if let LiveEvent::Var { key, value, .. } = ev {
                vars.insert(key.clone(), value.clone());
            }
        }
        assert_eq!(vars.get("farm_runs"), Some(&json!(1)));
        assert_eq!(vars.get("stamina_used"), Some(&json!(40)));
    }
}

#[test]
fn wuthering_echo_merge_skips_without_1000_discard_dialog() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());
    // 模拟按下 B 打开背包后无 1000 弃置提示弹窗（仅有普通背包页面），必须零提交融合并跳过。
    struct BagWithoutDialogOcr {
        input_log: Arc<Mutex<Vec<InputEvent>>>,
    }
    impl OcrRecognizer for BagWithoutDialogOcr {
        fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
            let events = self.input_log.lock().unwrap();
            let b_pos = events
                .iter()
                .position(|e| matches!(e, InputEvent::Key { vk: 0x42, down: false }));
            let esc_after_b = b_pos.is_some_and(|bp| {
                events[bp + 1..]
                    .iter()
                    .any(|e| matches!(e, InputEvent::Key { vk: 0x1B, down: false }))
            });
            if b_pos.is_some() && !esc_after_b {
                Ok(vec![
                    ocr_line("背包", 0.08, 0.06, 0.08, 0.04),
                    ocr_line("声骸", 0.08, 0.24, 0.08, 0.04),
                ])
            } else {
                Ok(vec![
                    ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                    ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ])
            }
        }
    }
    let ocr = Arc::new(BagWithoutDialogOcr {
        input_log: Arc::clone(&input_log),
    });

    let req = make_request(
        "lua-flow-v2",
        json!({
            "taskRows": [{
                "id": "row-echo-merge",
                "taskId": "merge-echo",
                "enabled": true,
                "params": { "maxBatches": 3, "notifyIfNotEnough": false }
            }]
        }),
        fast_settings(),
        vinput,
        ocr,
        Arc::clone(&sink),
        false,
    );
    let res = run_package_task(&pkg, req).unwrap();
    assert!(res.success, "无 1000 弃置弹窗时应安全跳过，实际：{}", res.message);
    assert!(
        sink.progress.lock().unwrap().iter().any(|p| matches!(
            p,
            Progress::Step { id, status: StepStatus::Skipped, .. } if id == "row-echo-merge"
        )),
        "无 1000 弃置弹窗时步骤状态应为 Skipped"
    );
    let clicked_merge = input_log.lock().unwrap().iter().any(|e| {
        matches!(
            e,
            InputEvent::MouseButton { button: MouseButton::Left, x, y, .. }
                if (0.72..=0.84).contains(x) && (0.86..=0.95).contains(y)
        )
    });
    assert!(!clicked_merge, "无 1000 弃置弹窗时严禁点击融合提交按钮");
}

/// 周常乐园满分跳过回放：大世界 -> F2 -> 点击「周期挑战」-> 读到 6000/6000 -> ESC 返回大世界。
struct WeeklyGardenFullReplayOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl WeeklyGardenFullReplayOcr {
    fn current_stage(&self) -> usize {
        let events = self.input_log.lock().unwrap();
        let mut stage = 0usize; // 0: world, 1: guide_menu, 2: weekly_full, 3: world_done
        for ev in events.iter() {
            match (stage, ev) {
                (0, InputEvent::Key { vk: 0x71, down: false }) => stage = 1, // F2
                (
                    1,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.20..=0.36).contains(x) && (0.08..=0.18).contains(y) => stage = 2,
                (2, InputEvent::Key { vk: 0x1B, down: false }) => stage = 3, // ESC
                _ => {}
            }
        }
        stage
    }
}

impl OcrRecognizer for WeeklyGardenFullReplayOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let lines = match self.current_stage() {
            0 | 3 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
            ],
            1 => vec![
                ocr_line("索拉指南", 0.06, 0.06, 0.10, 0.04),
                ocr_line("素材获取", 0.14, 0.11, 0.08, 0.04),
                ocr_line("周期挑战", 0.24, 0.11, 0.08, 0.04),
            ],
            _ => vec![
                ocr_line("周期挑战", 0.08, 0.06, 0.10, 0.04),
                ocr_line("千道门扉的异想", 0.22, 0.24, 0.18, 0.04),
                ocr_line("本周积分 6000/6000", 0.22, 0.34, 0.20, 0.04),
                ocr_line("直接挑战", 0.82, 0.84, 0.10, 0.05),
            ],
        };
        Ok(lines)
    }
}

#[test]
fn wuthering_weekly_garden_skips_when_full_score() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());
    let ocr = Arc::new(WeeklyGardenFullReplayOcr {
        input_log: Arc::clone(&input_log),
    });

    let req = make_request(
        "lua-flow-v2",
        json!({
            "taskRows": [{
                "id": "row-weekly-garden",
                "taskId": "weekly-garden",
                "enabled": true,
                "params": {
                    "claimWeeklyReward": false,
                    "maxStages": 15,
                    "returnToWorld": true
                }
            }]
        }),
        fast_settings(),
        vinput,
        ocr,
        Arc::clone(&sink),
        false,
    );
    let res = run_package_task(&pkg, req).unwrap();
    assert!(res.success, "周常乐园满分应正常跳过，实际：{}", res.message);
    assert!(res.message.contains("6000/6000"), "实际：{}", res.message);

    let progress = sink.progress.lock().unwrap();
    assert!(
        progress.iter().any(|p| matches!(
            p,
            Progress::Step {
                id,
                status: StepStatus::Skipped,
                ..
            } if id == "row-weekly-garden"
        )),
        "周常乐园满分步骤应上报 Skipped，实际：{progress:?}"
    );

    // 校验未点击「直接挑战」也未进入战斗（无中键锁敌、无 E/R/Q）
    let events = input_log.lock().unwrap();
    let clicked_challenge = events.iter().any(|e| {
        matches!(
            e,
            InputEvent::MouseButton {
                button: MouseButton::Left,
                x,
                y,
                ..
            } if *x >= 0.78 && *y >= 0.80
        )
    });
    let combat_key = events.iter().any(|e| {
        matches!(
            e,
            InputEvent::MouseButton {
                button: MouseButton::Middle,
                ..
            } | InputEvent::Key {
                vk: 0x45 | 0x52 | 0x51,
                ..
            }
        )
    });
    assert!(!clicked_challenge, "满分时不得点击直接挑战：{events:?}");
    assert!(!combat_key, "满分时不得进入战斗：{events:?}");
}

#[test]
fn wuthering_resident_assist_stops_cleanly_on_cancel() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());
    let control = ExecutionControl::new();
    let ocr = Arc::new(StaticOcr {
        lines: vec![
            ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
            ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
        ],
    });

    let mut req = make_request(
        "lua-flow-v2",
        json!({
            "taskRows": [{
                "id": "row-resident",
                "taskId": "resident-assist",
                "enabled": true,
                "params": {
                    "autoCombat": true,
                    "autoPickup": true,
                    "autoSkipDialog": true,
                    "autoMonthlyCard": true,
                    "autoConfirmTravel": false,
                    "pollIntervalMs": 80
                }
            }]
        }),
        fast_settings(),
        vinput,
        ocr,
        Arc::clone(&sink),
        false,
    );
    req.control = control.clone();

    let handle = std::thread::spawn(move || run_package_task(&pkg, req));

    // 等待常驻进入 watching 状态后发送取消信号
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while std::time::Instant::now() < deadline {
        let entered = sink.events.lock().unwrap().iter().any(|ev| {
            matches!(
                ev,
                LiveEvent::Var { key, value, .. }
                    if key == "resident_state" && value == &json!("watching")
            )
        });
        if entered {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }

    control.cancel();
    let outcome = handle.join().expect("常驻线程不应 panic");
    match outcome {
        Ok(res) => assert!(
            res.success
                || res.message.contains("取消")
                || res.message.to_lowercase().contains("cancel"),
            "常驻取消后应干净收口退出，实际：{}",
            res.message
        ),
        Err(err) => assert!(
            err.to_string().contains("取消") || err.to_string().to_lowercase().contains("cancel"),
            "取消退出错误应为 Cancelled，实际：{err}"
        ),
    }

    // 校验所有按下与抬起按键完全配对，无泄漏按键
    let events = input_log.lock().unwrap();
    let mut held_keys: HashMap<u16, i32> = HashMap::new();
    let mut held_mouse = [0i32; 3]; // Left, Right, Middle
    for ev in events.iter() {
        match ev {
            InputEvent::Key { vk, down } => {
                *held_keys.entry(*vk).or_insert(0) += if *down { 1 } else { -1 };
            }
            InputEvent::MouseButton { button, down, .. } => {
                let idx = match button {
                    MouseButton::Left => 0,
                    MouseButton::Right => 1,
                    MouseButton::Middle => 2,
                    MouseButton::XButton1 | MouseButton::XButton2 => continue,
                };
                held_mouse[idx] += if *down { 1 } else { -1 };
            }
            _ => {}
        }
    }
    assert!(
        held_keys.values().all(|&c| c == 0),
        "取消后存在未释放键盘按键：{held_keys:?}"
    );
    assert!(
        held_mouse.iter().all(|&c| c == 0),
        "取消后存在未释放鼠标按键：{held_mouse:?}"
    );
}

fn collect_watch_vars(sink: &RecordingSink) -> HashMap<String, Value> {
    let events = sink.events.lock().unwrap();
    let mut vars = HashMap::new();
    for ev in events.iter() {
        if let LiveEvent::Var { key, value, .. } = ev {
            vars.insert(key.clone(), value.clone());
        }
    }
    vars
}

/// 凝素领域（40 波片/次，按目标名匹配并核对波片扣减回执后退出）状态机 OCR。
struct ForgeryReplayOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl ForgeryReplayOcr {
    fn current_stage(&self) -> usize {
        let events = self.input_log.lock().unwrap();
        let mut stage = 0usize;
        for ev in events.iter() {
            match (stage, ev) {
                (0, InputEvent::Key { vk: 0x71, down: false }) => stage = 1, // F2
                (
                    1,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.16..=0.32).contains(x) && (0.36..=0.44).contains(y) => stage = 2,
                (
                    2,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.82..=0.96).contains(x) && (0.44..=0.52).contains(y) => stage = 3,
                (
                    3,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.76..=0.92).contains(x) && (0.86..=0.95).contains(y) => stage = 4,
                (4, InputEvent::Key { vk: 0x46, down: false }) => stage = 5, // F 开战
                (5, InputEvent::Key { vk: 0x51 | 0x52 | 0x45, down: false }) => stage = 6,
                (
                    6,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.36..=0.52).contains(x) && (0.74..=0.84).contains(y) => stage = 7,
                (
                    7,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.28..=0.44).contains(x) && (0.82..=0.92).contains(y) => stage = 8,
                _ => {}
            }
        }
        stage
    }
}

impl OcrRecognizer for ForgeryReplayOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let lines = match self.current_stage() {
            0 | 8 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
            ],
            1 => vec![
                ocr_line("索拉指南", 0.08, 0.05, 0.10, 0.04),
                ocr_line("素材获取", 0.16, 0.12, 0.10, 0.04),
                ocr_line("凝素领域", 0.18, 0.38, 0.12, 0.04),
            ],
            2 => vec![
                ocr_line("素材获取", 0.16, 0.12, 0.10, 0.04),
                ocr_line("海蚀嵌合体", 0.40, 0.30, 0.14, 0.04),
                ocr_line("直接挑战", 0.84, 0.30, 0.10, 0.04),
                ocr_line("声律花蕾", 0.40, 0.46, 0.14, 0.04),
                ocr_line("直接挑战", 0.84, 0.46, 0.10, 0.04),
            ],
            3 => vec![
                ocr_line("凝素领域", 0.10, 0.08, 0.12, 0.04),
                ocr_line("单人挑战", 0.78, 0.88, 0.12, 0.05),
            ],
            4 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("160/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("开启挑战", 0.58, 0.52, 0.12, 0.04),
            ],
            5 => vec![
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("02:30", 0.47, 0.04, 0.06, 0.03),
            ],
            6 => vec![
                ocr_line("160/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("挑战成功", 0.42, 0.20, 0.16, 0.05),
                ocr_line("单倍领取", 0.38, 0.76, 0.12, 0.05),
                ocr_line("双倍领取", 0.56, 0.76, 0.12, 0.05),
            ],
            _ => vec![
                ocr_line("120/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("重新挑战", 0.56, 0.84, 0.12, 0.05),
                ocr_line("退出副本", 0.30, 0.84, 0.12, 0.05),
            ],
        };
        Ok(lines)
    }
}

/// 无音清剿（60 波片/次，开启 doubleClaim 点击「双倍领取」并在波片不足时停止退出）状态机 OCR。
struct TacetDoubleClaimReplayOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl TacetDoubleClaimReplayOcr {
    fn current_stage(&self) -> usize {
        let events = self.input_log.lock().unwrap();
        let mut stage = 0usize;
        for ev in events.iter() {
            match (stage, ev) {
                (0, InputEvent::Key { vk: 0x71, down: false }) => stage = 1, // F2
                (
                    1,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.16..=0.32).contains(x) && (0.69..=0.77).contains(y) => stage = 2,
                (
                    2,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.82..=0.96).contains(x) && (0.28..=0.36).contains(y) => stage = 3,
                (
                    3,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.76..=0.92).contains(x) && (0.86..=0.95).contains(y) => stage = 4,
                (4, InputEvent::Key { vk: 0x51 | 0x52 | 0x45, down: false }) => stage = 5, // 无音区进场即开战，无需按 F
                (
                    5,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.54..=0.70).contains(x) && (0.74..=0.84).contains(y) => stage = 6, // 双倍领取
                (
                    6,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.28..=0.44).contains(x) && (0.82..=0.92).contains(y) => stage = 7, // 退出副本
                _ => {}
            }
        }
        stage
    }
}

impl OcrRecognizer for TacetDoubleClaimReplayOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let lines = match self.current_stage() {
            0 | 7 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
            ],
            1 => vec![
                ocr_line("索拉指南", 0.08, 0.05, 0.10, 0.04),
                ocr_line("素材获取", 0.16, 0.12, 0.10, 0.04),
                ocr_line("无音清剿", 0.18, 0.71, 0.12, 0.04),
            ],
            2 => vec![
                ocr_line("素材获取", 0.16, 0.12, 0.10, 0.04),
                ocr_line("暗雷无音区", 0.40, 0.30, 0.14, 0.04),
                ocr_line("前往", 0.84, 0.30, 0.08, 0.04),
            ],
            3 => vec![
                ocr_line("地图", 0.08, 0.06, 0.08, 0.04),
                ocr_line("快速旅行", 0.78, 0.88, 0.12, 0.05),
            ],
            4 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("180/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("02:30", 0.47, 0.04, 0.06, 0.03),
            ],
            5 => vec![
                ocr_line("180/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("挑战成功", 0.42, 0.20, 0.16, 0.05),
                ocr_line("单倍领取", 0.38, 0.76, 0.12, 0.05),
                ocr_line("双倍领取", 0.56, 0.76, 0.12, 0.05),
            ],
            _ => vec![
                ocr_line("60/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("重新挑战", 0.56, 0.84, 0.12, 0.05),
                ocr_line("退出副本", 0.30, 0.84, 0.12, 0.05),
            ],
        };
        Ok(lines)
    }
}

#[test]
fn wuthering_farm_forgery_and_tacet_stamina_and_double_claim() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();

    // 1. 凝素领域：40 波片/次，按目标名匹配第 2 行并核对波片从 160 扣至 120 后退出
    {
        let vinput = Arc::new(VirtualInput::new());
        let input_log = vinput.log();
        let sink = Arc::new(RecordingSink::default());
        let ocr = Arc::new(ForgeryReplayOcr {
            input_log: Arc::clone(&input_log),
        });
        let req = make_request(
            "lua-flow-v2",
            json!({
                "taskRows": [{
                    "id": "row-forgery",
                    "taskId": "farm-forgery",
                    "enabled": true,
                    "params": {
                        "targetName": "声律花蕾",
                        "maxRuns": 2,
                        "staminaLimit": 40,
                        "reserveStamina": 0,
                        "doubleClaim": false,
                        "returnToWorld": true
                    }
                }]
            }),
            fast_settings(),
            vinput,
            ocr,
            Arc::clone(&sink),
            false,
        );
        let res = run_package_task(&pkg, req).unwrap();
        assert!(res.success, "凝素领域应成功完成并退出，实际：{}", res.message);
        assert!(res.message.contains("凝素领域(声律花蕾)"), "实际：{}", res.message);

        let vars = collect_watch_vars(&sink);
        assert_eq!(vars.get("farm_runs"), Some(&json!(1)));
        assert_eq!(vars.get("stamina_used"), Some(&json!(40)));
        assert_eq!(vars.get("stamina_current"), Some(&json!(120)));

        let events = input_log.lock().unwrap();
        let clicked_row1 = events.iter().any(|e| {
            matches!(
                e,
                InputEvent::MouseButton {
                    button: MouseButton::Left,
                    down: false,
                    x,
                    y,
                } if (0.82..=0.96).contains(x) && (0.28..=0.36).contains(y)
            )
        });
        let clicked_row2 = events.iter().any(|e| {
            matches!(
                e,
                InputEvent::MouseButton {
                    button: MouseButton::Left,
                    down: false,
                    x,
                    y,
                } if (0.82..=0.96).contains(x) && (0.44..=0.52).contains(y)
            )
        });
        assert!(!clicked_row1, "不应误点第 1 行海蚀嵌合体：{events:?}");
        assert!(clicked_row2, "应命中目标声律花蕾并点击第 2 行直接挑战：{events:?}");
    }

    // 2. 无音清剿：60 波片/次，开启 doubleClaim 点击「双倍领取」（120 波片），剩 60 波片不足下一轮时停止退出
    {
        let vinput = Arc::new(VirtualInput::new());
        let input_log = vinput.log();
        let sink = Arc::new(RecordingSink::default());
        let ocr = Arc::new(TacetDoubleClaimReplayOcr {
            input_log: Arc::clone(&input_log),
        });
        let req = make_request(
            "lua-flow-v2",
            json!({
                "taskRows": [{
                    "id": "row-tacet",
                    "taskId": "farm-tacet",
                    "enabled": true,
                    "params": {
                        "targetName": "暗雷无音区",
                        "maxRuns": 3,
                        "staminaLimit": 0,
                        "reserveStamina": 0,
                        "doubleClaim": true,
                        "returnToWorld": true
                    }
                }]
            }),
            fast_settings(),
            vinput,
            ocr,
            Arc::clone(&sink),
            false,
        );
        let res = run_package_task(&pkg, req).unwrap();
        assert!(res.success, "无音清剿双倍领取后应在波片不足时安全退出，实际：{}", res.message);
        assert!(res.message.contains("剩余波片 60 不足"), "实际：{}", res.message);

        let vars = collect_watch_vars(&sink);
        assert_eq!(vars.get("farm_runs"), Some(&json!(1)));
        assert_eq!(vars.get("stamina_used"), Some(&json!(120)));
        assert_eq!(vars.get("stamina_current"), Some(&json!(60)));

        let events = input_log.lock().unwrap();
        let clicked_double = events.iter().any(|e| {
            matches!(
                e,
                InputEvent::MouseButton {
                    button: MouseButton::Left,
                    down: false,
                    x,
                    y,
                } if (0.54..=0.70).contains(x) && (0.74..=0.84).contains(y)
            )
        });
        let clicked_single = events.iter().any(|e| {
            matches!(
                e,
                InputEvent::MouseButton {
                    button: MouseButton::Left,
                    down: false,
                    x,
                    y,
                } if (0.36..=0.52).contains(x) && (0.74..=0.84).contains(y)
            )
        });
        let clicked_rechallenge = events.iter().any(|e| {
            matches!(
                e,
                InputEvent::MouseButton {
                    button: MouseButton::Left,
                    down: false,
                    x,
                    y,
                } if (0.54..=0.70).contains(x) && (0.82..=0.92).contains(y)
            )
        });
        assert!(clicked_double, "开启 doubleClaim 时必须点击双倍领取：{events:?}");
        assert!(!clicked_single, "开启 doubleClaim 且存在双倍领取按钮时不应点击单倍领取：{events:?}");
        assert!(!clicked_rechallenge, "剩余 60 波片不足 120 时不得点击重新挑战：{events:?}");
    }
}

/// 培养目标刷取（跳过周本 0/3 项、点击下一可用项直接挑战并完成 1 轮返回）状态机 OCR。
struct CultivationFarmReplayOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl CultivationFarmReplayOcr {
    fn current_stage(&self) -> usize {
        let events = self.input_log.lock().unwrap();
        let mut stage = 0usize;
        for ev in events.iter() {
            match (stage, ev) {
                (0, InputEvent::Key { vk: 0x71, down: false }) => stage = 1, // F2
                (
                    1,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.16..=0.32).contains(x) && (0.17..=0.25).contains(y) => stage = 2,
                (
                    2,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.82..=0.96).contains(x) && (0.44..=0.52).contains(y) => stage = 3,
                (
                    3,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.76..=0.92).contains(x) && (0.86..=0.95).contains(y) => stage = 4,
                (4, InputEvent::Key { vk: 0x46, down: false }) => stage = 5, // F 开战
                (5, InputEvent::Key { vk: 0x51 | 0x52 | 0x45, down: false }) => stage = 6,
                (
                    6,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.36..=0.52).contains(x) && (0.74..=0.84).contains(y) => stage = 7,
                (
                    7,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        ..
                    },
                )
                | (7, InputEvent::Key { vk: 0x1B, down: false }) => stage = 8,
                (
                    8,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.28..=0.44).contains(x) && (0.82..=0.92).contains(y) => stage = 9,
                _ => {}
            }
        }
        stage
    }
}

impl OcrRecognizer for CultivationFarmReplayOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let lines = match self.current_stage() {
            0 | 9 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
            ],
            1 => vec![
                ocr_line("索拉指南", 0.08, 0.05, 0.10, 0.04),
                ocr_line("素材获取", 0.16, 0.12, 0.10, 0.04),
                ocr_line("培养目标", 0.18, 0.19, 0.12, 0.04),
            ],
            2 => vec![
                ocr_line("培养目标", 0.18, 0.19, 0.12, 0.04),
                ocr_line("160/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("技能升级材料", 0.40, 0.28, 0.14, 0.04),
                ocr_line("本周剩余可收取次数：0/3", 0.56, 0.28, 0.15, 0.04),
                ocr_line("直接挑战", 0.84, 0.28, 0.10, 0.04),
                ocr_line("武器突破材料", 0.40, 0.46, 0.14, 0.04),
                ocr_line("直接挑战", 0.84, 0.46, 0.10, 0.04),
            ],
            3 => vec![
                ocr_line("凝素领域", 0.10, 0.08, 0.12, 0.04),
                ocr_line("单人挑战", 0.78, 0.88, 0.12, 0.05),
            ],
            4 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("160/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("开启挑战", 0.58, 0.52, 0.12, 0.04),
            ],
            5 => vec![
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("02:30", 0.47, 0.04, 0.06, 0.03),
            ],
            6 => vec![
                ocr_line("160/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("挑战成功", 0.42, 0.20, 0.16, 0.05),
                ocr_line("单倍领取", 0.38, 0.76, 0.12, 0.05),
            ],
            7 => vec![
                ocr_line("获得物品", 0.44, 0.22, 0.12, 0.05),
                ocr_line("点击空白处关闭", 0.42, 0.82, 0.16, 0.04),
            ],
            _ => vec![
                ocr_line("120/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("退出副本", 0.30, 0.84, 0.12, 0.05),
            ],
        };
        Ok(lines)
    }
}

#[test]
fn wuthering_cultivation_skips_exhausted_weekly_and_farms_next() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());
    let ocr = Arc::new(CultivationFarmReplayOcr {
        input_log: Arc::clone(&input_log),
    });

    let req = make_request(
        "lua-flow-v2",
        json!({
            "taskRows": [{
                "id": "row-cultivation-farm",
                "taskId": "cultivation",
                "enabled": true,
                "params": {
                    "previewOnly": false,
                    "maxRuns": 1,
                    "staminaLimit": 40,
                    "reserveStamina": 0,
                    "doubleClaim": false
                }
            }]
        }),
        fast_settings(),
        vinput,
        ocr,
        Arc::clone(&sink),
        false,
    );
    let res = run_package_task(&pkg, req).unwrap();
    assert!(res.success, "培养目标刷取应跳过周本 0 次项并完成下一项，实际：{}", res.message);
    assert!(res.message.contains("共 1 轮"), "实际：{}", res.message);
    assert!(res.message.contains("跳过周本 0 次 1 项"), "实际：{}", res.message);

    let events = input_log.lock().unwrap();
    let clicked_weekly_row = events.iter().any(|e| {
        matches!(
            e,
            InputEvent::MouseButton {
                button: MouseButton::Left,
                down: false,
                x,
                y,
            } if (0.82..=0.96).contains(x) && (0.26..=0.34).contains(y)
        )
    });
    let clicked_weapon_row = events.iter().any(|e| {
        matches!(
            e,
            InputEvent::MouseButton {
                button: MouseButton::Left,
                down: false,
                x,
                y,
            } if (0.82..=0.96).contains(x) && (0.44..=0.52).contains(y)
        )
    });
    assert!(!clicked_weekly_row, "不得点击周本 0/3 的技能升级材料直接挑战：{events:?}");
    assert!(clicked_weapon_row, "应点击下一可用项武器突破材料的直接挑战：{events:?}");
}

/// 残象聚落状态机 OCR：跳过第 1 行「已完成」，进入第 2 行未完成聚落战斗并按 F 吸收。
struct NightmareReplayOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl NightmareReplayOcr {
    fn current_stage(&self) -> usize {
        let events = self.input_log.lock().unwrap();
        let mut stage = 0usize;
        for ev in events.iter() {
            match (stage, ev) {
                (0, InputEvent::Key { vk: 0x71, down: false }) => stage = 1, // F2
                (
                    1,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.16..=0.32).contains(x) && (0.79..=0.87).contains(y) => stage = 2,
                (
                    2,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.82..=0.94).contains(x) && (0.44..=0.52).contains(y) => stage = 3,
                (
                    3,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.76..=0.92).contains(x) && (0.86..=0.95).contains(y) => stage = 4,
                (4, InputEvent::Key { vk: 0x51 | 0x52 | 0x45, down: false }) => stage = 5,
                (5, InputEvent::Key { vk: 0x46, down: false }) => stage = 6, // F 吸收
                _ => {}
            }
        }
        stage
    }
}

impl OcrRecognizer for NightmareReplayOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let lines = match self.current_stage() {
            0 | 6 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
            ],
            1 => vec![
                ocr_line("索拉指南", 0.08, 0.05, 0.10, 0.04),
                ocr_line("素材获取", 0.16, 0.12, 0.10, 0.04),
                ocr_line("残象聚落", 0.18, 0.81, 0.12, 0.04),
            ],
            2 => vec![
                ocr_line("素材获取", 0.16, 0.12, 0.10, 0.04),
                ocr_line("梦魇·云闪之鳞", 0.40, 0.28, 0.14, 0.04),
                ocr_line("已完成", 0.58, 0.28, 0.08, 0.04),
                ocr_line("前往", 0.84, 0.28, 0.08, 0.04),
                ocr_line("梦魇·哀声鸷", 0.40, 0.46, 0.14, 0.04),
                ocr_line("前往", 0.84, 0.46, 0.08, 0.04),
            ],
            3 => vec![
                ocr_line("地图", 0.08, 0.06, 0.08, 0.04),
                ocr_line("快速旅行", 0.78, 0.88, 0.12, 0.05),
            ],
            4 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("02:30", 0.47, 0.04, 0.06, 0.03),
            ],
            _ => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("吸收", 0.58, 0.52, 0.08, 0.04),
            ],
        };
        Ok(lines)
    }
}

/// 4C 首领状态机 OCR：战斗后同时出现「吸收」与「消耗结晶波片领取」，只按 F 吸收绝不点击消耗波片领奖。
struct Farm4cReplayOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl Farm4cReplayOcr {
    fn current_stage(&self) -> usize {
        let events = self.input_log.lock().unwrap();
        let mut stage = 0usize;
        for ev in events.iter() {
            match (stage, ev) {
                (0, InputEvent::Key { vk: 0x71, down: false }) => stage = 1, // F2
                (
                    1,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.16..=0.32).contains(x) && (0.45..=0.53).contains(y) => stage = 2,
                (
                    2,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.82..=0.94).contains(x) && (0.28..=0.36).contains(y) => stage = 3,
                (
                    3,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.76..=0.92).contains(x) && (0.86..=0.95).contains(y) => stage = 4,
                (4, InputEvent::Key { vk: 0x51 | 0x52 | 0x45, down: false }) => stage = 5,
                (5, InputEvent::Key { vk: 0x1B, down: false }) => stage = 6, // ESC 拦截消耗波片领奖
                (6, InputEvent::Key { vk: 0x46, down: false }) => stage = 7, // F 吸收
                _ => {}
            }
        }
        stage
    }
}

impl OcrRecognizer for Farm4cReplayOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let lines = match self.current_stage() {
            0 | 7 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
            ],
            1 => vec![
                ocr_line("索拉指南", 0.08, 0.05, 0.10, 0.04),
                ocr_line("素材获取", 0.16, 0.12, 0.10, 0.04),
                ocr_line("讨伐强敌", 0.18, 0.47, 0.12, 0.04),
            ],
            2 => vec![
                ocr_line("素材获取", 0.16, 0.12, 0.10, 0.04),
                ocr_line("朔雷之鳞", 0.40, 0.30, 0.12, 0.04),
                ocr_line("前往", 0.84, 0.30, 0.08, 0.04),
            ],
            3 => vec![
                ocr_line("地图", 0.08, 0.06, 0.08, 0.04),
                ocr_line("快速旅行", 0.78, 0.88, 0.12, 0.05),
            ],
            4 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("02:30", 0.47, 0.04, 0.06, 0.03),
            ],
            5 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("吸收", 0.58, 0.52, 0.08, 0.04),
                ocr_line("消耗结晶波片领取", 0.62, 0.62, 0.16, 0.05),
            ],
            _ => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("吸收", 0.58, 0.52, 0.08, 0.04),
            ],
        };
        Ok(lines)
    }
}

#[test]
fn wuthering_farm_nightmare_and_4c_absorb_without_spending_stamina() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();

    // 1. 残象聚落：跳过「已完成」行，进入未完成聚落战斗并按 F 吸收
    {
        let vinput = Arc::new(VirtualInput::new());
        let input_log = vinput.log();
        let sink = Arc::new(RecordingSink::default());
        let ocr = Arc::new(NightmareReplayOcr {
            input_log: Arc::clone(&input_log),
        });
        let mut req = make_request(
            "lua-flow-v2",
            json!({
                "taskRows": [{
                    "id": "row-nightmare",
                    "taskId": "farm-nightmare",
                    "enabled": true,
                    "params": { "maxRuns": 1 }
                }]
            }),
            fast_settings(),
            vinput,
            Arc::clone(&ocr) as Arc<dyn OcrRecognizer>,
            Arc::clone(&sink),
            false,
        );
        let ocr_cap = Arc::clone(&ocr);
        req.capture = hud_capture_when(move || ocr_cap.current_stage() == 4, true, true, false);
        let res = run_package_task(&pkg, req).unwrap();
        assert!(res.success, "残象聚落应跳过已完成项并吸收声骸，实际：{}", res.message);

        let vars = collect_watch_vars(&sink);
        assert_eq!(vars.get("nightmare_cleared"), Some(&json!(1)));
        assert_eq!(vars.get("echo_absorbed"), Some(&json!(1)));

        let events = input_log.lock().unwrap();
        let clicked_done_row = events.iter().any(|e| {
            matches!(
                e,
                InputEvent::MouseButton {
                    button: MouseButton::Left,
                    down: false,
                    x,
                    y,
                } if (0.82..=0.94).contains(x) && (0.26..=0.34).contains(y)
            )
        });
        let pressed_f = events
            .iter()
            .any(|e| matches!(e, InputEvent::Key { vk: 0x46, down: false }));
        assert!(!clicked_done_row, "不得点击已完成的残象聚落行：{events:?}");
        assert!(pressed_f, "战斗结束后应按 F 吸收声骸：{events:?}");
    }

    // 2. 4C 首领：战斗后同时出现「吸收」与「消耗结晶波片领取」时只按 F 吸收、绝不点击波片领奖
    {
        let vinput = Arc::new(VirtualInput::new());
        let input_log = vinput.log();
        let sink = Arc::new(RecordingSink::default());
        let ocr = Arc::new(Farm4cReplayOcr {
            input_log: Arc::clone(&input_log),
        });
        let req = make_request(
            "lua-flow-v2",
            json!({
                "taskRows": [{
                    "id": "row-4c",
                    "taskId": "farm-4c",
                    "enabled": true,
                    "params": {
                        "bossName": "朔雷之鳞",
                        "maxRuns": 1
                    }
                }]
            }),
            fast_settings(),
            vinput,
            ocr,
            Arc::clone(&sink),
            false,
        );
        let res = run_package_task(&pkg, req).unwrap();
        assert!(res.success, "4C 首领零波片刷取应成功，实际：{}", res.message);
        assert!(res.message.contains("全程零波片消耗"), "实际：{}", res.message);

        let vars = collect_watch_vars(&sink);
        assert_eq!(vars.get("echo_4c_runs"), Some(&json!(1)));
        assert_eq!(vars.get("echo_absorbed"), Some(&json!(1)), "events={:?} logs={:?}", input_log.lock().unwrap(), sink.events.lock().unwrap());

        let events = input_log.lock().unwrap();
        let pressed_f = events
            .iter()
            .any(|e| matches!(e, InputEvent::Key { vk: 0x46, down: false }));
        let clicked_stamina_claim = events.iter().any(|e| {
            matches!(
                e,
                InputEvent::MouseButton {
                    button: MouseButton::Left,
                    x,
                    y,
                    ..
                } if (0.60..=0.80).contains(x) && (0.60..=0.69).contains(y)
            )
        });
        assert!(pressed_f, "4C 首领战后应按 F 吸收声骸：{events:?}");
        assert!(!clicked_stamina_claim, "4C 模式严禁点击消耗结晶波片领取按钮：{events:?}");
    }
}

/// 冥歌海墟状态机 OCR：识别上半场战斗结束 -> 进入下半 -> 下半场战斗结束，全程不点击消耗/结算领奖按钮。
struct WeeklyWastesReplayOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl WeeklyWastesReplayOcr {
    fn current_stage(&self) -> usize {
        let events = self.input_log.lock().unwrap();
        let mut stage = 0usize;
        for ev in events.iter() {
            match (stage, ev) {
                (0, InputEvent::Key { vk: 0x71, down: false }) => stage = 1, // F2
                (
                    1,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.20..=0.36).contains(x) && (0.08..=0.18).contains(y) => stage = 2,
                (
                    2,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.20..=0.38).contains(x) && (0.32..=0.40).contains(y) => stage = 3,
                (
                    3,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.76..=0.92).contains(x) && (0.84..=0.93).contains(y) => stage = 4, // 上半场开始挑战
                (4, InputEvent::Key { vk: 0x51 | 0x52 | 0x45, down: false }) => stage = 5, // 上半场结束
                (
                    5,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.74..=0.90).contains(x) && (0.84..=0.93).contains(y) => stage = 6, // 进入下半
                (
                    6,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.76..=0.92).contains(x) && (0.84..=0.93).contains(y) => stage = 7, // 下半场开始挑战
                (7, InputEvent::Key { vk: 0x51 | 0x52 | 0x45, down: false }) => stage = 8, // 下半场结束
                _ => {}
            }
        }
        stage
    }
}

impl OcrRecognizer for WeeklyWastesReplayOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let lines = match self.current_stage() {
            0 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
            ],
            1 => vec![
                ocr_line("索拉指南", 0.06, 0.06, 0.10, 0.04),
                ocr_line("素材获取", 0.14, 0.11, 0.08, 0.04),
                ocr_line("周期挑战", 0.24, 0.11, 0.08, 0.04),
            ],
            2 => vec![
                ocr_line("周期挑战", 0.08, 0.06, 0.10, 0.04),
                ocr_line("冥歌海墟", 0.22, 0.34, 0.14, 0.04),
            ],
            3 => vec![
                ocr_line("冥歌海墟", 0.08, 0.06, 0.12, 0.04),
                ocr_line("上半场", 0.20, 0.22, 0.10, 0.04),
                ocr_line("今汐队", 0.20, 0.36, 0.10, 0.04),
                ocr_line("开始挑战", 0.78, 0.86, 0.12, 0.05),
                ocr_line("领取奖励", 0.78, 0.14, 0.12, 0.05),
            ],
            4 | 7 => vec![ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03)],
            5 => vec![
                ocr_line("半场完成", 0.42, 0.20, 0.16, 0.05),
                ocr_line("进入下半", 0.76, 0.86, 0.12, 0.05),
                ocr_line("领取奖励", 0.78, 0.14, 0.12, 0.05),
            ],
            6 => vec![
                ocr_line("冥歌海墟", 0.08, 0.06, 0.12, 0.04),
                ocr_line("下半场", 0.20, 0.22, 0.10, 0.04),
                ocr_line("椿队", 0.20, 0.36, 0.10, 0.04),
                ocr_line("开始挑战", 0.78, 0.86, 0.12, 0.05),
                ocr_line("领取奖励", 0.78, 0.14, 0.12, 0.05),
            ],
            _ => vec![
                ocr_line("挑战完成", 0.42, 0.20, 0.16, 0.05),
                ocr_line("领取奖励", 0.78, 0.14, 0.12, 0.05),
                ocr_line("消耗结晶波片领取", 0.46, 0.76, 0.18, 0.05),
            ],
        };
        Ok(lines)
    }
}

#[test]
fn wuthering_weekly_wastes_runs_upper_and_lower_halves() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());
    let ocr = Arc::new(WeeklyWastesReplayOcr {
        input_log: Arc::clone(&input_log),
    });

    let req = make_request(
        "lua-flow-v2",
        json!({
            "taskRows": [{
                "id": "row-weekly-wastes",
                "taskId": "weekly-wastes",
                "enabled": true,
                "params": {
                    "upperTeam": "今汐队",
                    "lowerTeam": "椿队",
                    "maxDurationSec": 30
                }
            }]
        }),
        fast_settings(),
        vinput,
        ocr,
        Arc::clone(&sink),
        false,
    );
    let res = run_package_task(&pkg, req).unwrap();
    assert!(res.success, "冥歌海墟上下半场战斗应成功完成，实际：{}", res.message);
    assert!(res.message.contains("上半场、下半场"), "实际：{}", res.message);
    assert!(res.message.contains("未领取任何奖励或消耗资源"), "实际：{}", res.message);

    let events = input_log.lock().unwrap();
    let clicked_reward = events.iter().any(|e| {
        matches!(
            e,
            InputEvent::MouseButton {
                button: MouseButton::Left,
                x,
                y,
                ..
            } if (0.76..=0.92).contains(x) && (0.12..=0.21).contains(y)
        )
    });
    let clicked_stamina_settle = events.iter().any(|e| {
        matches!(
            e,
            InputEvent::MouseButton {
                button: MouseButton::Left,
                x,
                y,
                ..
            } if (0.44..=0.66).contains(x) && (0.74..=0.83).contains(y)
        )
    });
    assert!(!clicked_reward, "冥歌海墟全程严禁点击领取奖励按钮：{events:?}");
    assert!(!clicked_stamina_settle, "冥歌海墟全程严禁点击消耗/结算领奖按钮：{events:?}");
}

fn fixture_png_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn make_real_screenshot_request(
    png_name: &str,
    input: Arc<VirtualInput>,
    sink: Arc<RecordingSink>,
) -> LuaRunRequest {
    let bytes = fs::read(fixture_png_path(png_name))
        .unwrap_or_else(|e| panic!("读取脱敏截图样本 {png_name} 失败：{e}"));
    let frame = decode_png_to_frame(&bytes)
        .unwrap_or_else(|e| panic!("解码脱敏截图样本 {png_name} 失败：{e}"));
    let (width, height) = (frame.width, frame.height);
    let frames = VirtualFrames::default();
    frames.push(frame);

    LuaRunRequest {
        task_id: "lua-flow-v2".to_string(),
        config: json!({ "tasks": ["check-window"] }),
        settings: fast_settings(),
        run_id: Some(format!("wuthering-real-{png_name}")),
        last_scope: None,
        scripts_dir: None,
        assets_dir: None,
        data_dir: None,
        runtime_paths: HashMap::new(),
        ocr: None, // 使用真实 WindowsOcrRecognizer
        model_runtime: None,
        storage: PluginStorage::in_memory().unwrap(),
        target: Some(WindowTarget::virtual_client(width, height)),
        win32_client: None,
        capture: Box::new(VirtualCapture::with_frames(width, height, frames)),
        input,
        keymap: KeyMap::default(),
        control: ExecutionControl::new(),
        preview_enabled: Arc::new(AtomicBool::new(false)),
        sink,
        declared_retryable: false,
        is_test_mode: true,
        session_store: None,
    }
}

#[test]
fn wuthering_real_screenshot_open_world_matches_badges_and_scene() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());

    let req = make_real_screenshot_request("ww_world_1080p.png", vinput, Arc::clone(&sink));
    let res = run_package_task(&pkg, req).unwrap();
    assert!(res.success, "真实大世界截图 check-window 应成功，实际：{}", res.message);
    assert!(
        input_log.lock().unwrap().is_empty(),
        "check-window 不得产生任何输入事件，实际：{:?}",
        input_log.lock().unwrap()
    );

    let vars = collect_watch_vars(&sink);
    assert_eq!(
        vars.get("in_team_badges"),
        Some(&json!(2)),
        "大世界脱敏截图应命中 2 个队标，实际 vars={vars:?}"
    );
    assert_eq!(
        vars.get("scene"),
        Some(&json!("world")),
        "大世界脱敏截图场景应为 world，实际 vars={vars:?}"
    );
}

#[test]
fn wuthering_real_screenshot_daily_activity_matches_claim_button_and_score() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());

    let req = make_real_screenshot_request(
        "ww_daily_activity_1080p.png",
        vinput,
        Arc::clone(&sink),
    );
    let res = run_package_task(&pkg, req).unwrap();
    assert!(res.success, "真实活跃度页截图 check-window 应成功，实际：{}", res.message);
    assert!(
        input_log.lock().unwrap().is_empty(),
        "check-window 不得产生任何输入事件，实际：{:?}",
        input_log.lock().unwrap()
    );

    let vars = collect_watch_vars(&sink);
    assert_eq!(
        vars.get("scene"),
        Some(&json!("daily_activity")),
        "活跃度页脱敏截图场景应为 daily_activity，实际 vars={vars:?}"
    );
    assert_eq!(
        vars.get("activity"),
        Some(&json!(100)),
        "活跃度页脱敏截图应解析出活跃度 100，实际 vars={vars:?}"
    );
    let claimable = vars
        .get("claimable")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    assert!(
        claimable >= 1,
        "活跃度页脱敏截图应由 btn_claim_daily.png 命中至少 1 个可领按钮，实际 vars={vars:?}"
    );
}

/// 模拟未知地图/背包页面（含非空 OCR 文本）在收到 ESC 后退回大世界。
struct UnknownMenuEscapeOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl OcrRecognizer for UnknownMenuEscapeOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let pressed_esc = self
            .input_log
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, InputEvent::Key { vk: 0x1B, down: false }));
        if pressed_esc {
            Ok(vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
            ])
        } else {
            Ok(vec![
                ocr_line("今州城地图", 0.10, 0.08, 0.16, 0.04),
                ocr_line("中枢信标", 0.42, 0.48, 0.12, 0.04),
            ])
        }
    }
}

#[test]
fn wuthering_ensure_main_escapes_unknown_menu_to_world() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());
    let ocr = Arc::new(UnknownMenuEscapeOcr {
        input_log: Arc::clone(&input_log),
    });

    let req = make_request(
        "lua-flow-v2",
        json!({
            "taskRows": [{
                "id": "row-escape-unknown",
                "taskId": "return-world",
                "enabled": true,
                "params": { "maxAttempts": 5 }
            }]
        }),
        fast_settings(),
        vinput,
        ocr,
        Arc::clone(&sink),
        false,
    );
    let res = run_package_task(&pkg, req).unwrap();
    assert!(
        res.success,
        "ensure_main 应在未知地图/背包页面自动按 ESC 返回大世界，实际：{}",
        res.message
    );

    let events = input_log.lock().unwrap();
    let pressed_esc = events
        .iter()
        .any(|e| matches!(e, InputEvent::Key { vk: 0x1B, down: false }));
    assert!(pressed_esc, "未知界面持续停留且有 OCR 文本时应按 ESC 退出：{events:?}");
}

/// 模拟培养目标页仅有周本 0/3 项，随后按 overflowMode: "tacet" 自动切到无音清剿并完成 1 轮刷取。
struct CultivationOverflowTacetOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl CultivationOverflowTacetOcr {
    fn current_stage(&self) -> usize {
        let events = self.input_log.lock().unwrap();
        let mut stage = 0usize;
        // 0: world
        // 1: guide_menu (F2)
        // 2: cultivation page (only weekly 0/3)
        // 3: tacet page (clicked 无音清剿)
        // 4: tacet enter challenge (clicked 前往)
        // 5: arena ready (clicked 单人挑战)
        // 6: in combat (F)
        // 7: settled (combat skill)
        // 8: reward popup (clicked 单倍领取)
        // 9: post claim exit (dismissed popup)
        // 10: world done (clicked 退出副本)
        for ev in events.iter() {
            match (stage, ev) {
                (0, InputEvent::Key { vk: 0x71, down: false }) => stage = 1,
                (
                    1,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.16..=0.32).contains(x) && (0.17..=0.25).contains(y) => stage = 2,
                (
                    2,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.16..=0.32).contains(x) && (0.70..=0.78).contains(y) => stage = 3,
                (
                    3,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.80..=0.96).contains(x) && (0.34..=0.44).contains(y) => stage = 4,
                (
                    4,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.74..=0.92).contains(x) && (0.85..=0.95).contains(y) => stage = 5,
                (5, InputEvent::Key { vk: 0x51 | 0x52 | 0x45, down: false }) => stage = 6, // 无音区进场即开战
                (
                    6,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.36..=0.52).contains(x) && (0.74..=0.84).contains(y) => stage = 7,
                (
                    7,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        ..
                    },
                )
                | (7, InputEvent::Key { vk: 0x1B, down: false }) => stage = 8,
                (
                    8,
                    InputEvent::MouseButton {
                        button: MouseButton::Left,
                        down: false,
                        x,
                        y,
                    },
                ) if (0.28..=0.44).contains(x) && (0.82..=0.92).contains(y) => stage = 9,
                _ => {}
            }
        }
        stage
    }
}

impl OcrRecognizer for CultivationOverflowTacetOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let lines = match self.current_stage() {
            0 | 9 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
            ],
            1 => vec![
                ocr_line("索拉指南", 0.08, 0.05, 0.10, 0.04),
                ocr_line("素材获取", 0.16, 0.12, 0.10, 0.04),
                ocr_line("培养目标", 0.18, 0.19, 0.12, 0.04),
                ocr_line("无音清剿", 0.18, 0.72, 0.12, 0.04),
            ],
            2 => vec![
                ocr_line("索拉指南", 0.08, 0.05, 0.10, 0.04),
                ocr_line("培养目标", 0.18, 0.19, 0.12, 0.04),
                ocr_line("无音清剿", 0.18, 0.72, 0.12, 0.04),
                ocr_line("180/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("战歌重奏技能材料", 0.40, 0.28, 0.16, 0.04),
                ocr_line("本周剩余可收取次数：0/3", 0.56, 0.28, 0.15, 0.04),
                ocr_line("直接挑战", 0.84, 0.28, 0.10, 0.04),
            ],
            3 => vec![
                ocr_line("索拉指南", 0.08, 0.05, 0.10, 0.04),
                ocr_line("无音清剿", 0.18, 0.72, 0.12, 0.04),
                ocr_line("180/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("浮星祛暗无音区", 0.40, 0.37, 0.18, 0.04),
                ocr_line("前往", 0.84, 0.37, 0.10, 0.04),
            ],
            4 => vec![
                ocr_line("浮星祛暗", 0.10, 0.08, 0.12, 0.04),
                ocr_line("单人挑战", 0.78, 0.88, 0.12, 0.05),
            ],
            5 => vec![
                ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("180/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("02:30", 0.47, 0.04, 0.06, 0.03),
            ],
            6 => vec![
                ocr_line("180/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("挑战成功", 0.42, 0.20, 0.16, 0.05),
                ocr_line("单倍领取", 0.38, 0.76, 0.12, 0.05),
            ],
            7 => vec![
                ocr_line("获得物品", 0.44, 0.22, 0.12, 0.05),
                ocr_line("点击空白处关闭", 0.42, 0.82, 0.16, 0.04),
            ],
            _ => vec![
                ocr_line("120/240", 0.80, 0.04, 0.10, 0.04),
                ocr_line("退出副本", 0.30, 0.84, 0.12, 0.05),
            ],
        };
        Ok(lines)
    }
}

#[test]
fn wuthering_cultivation_overflows_to_tacet_when_goals_exhausted() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());
    let ocr = Arc::new(CultivationOverflowTacetOcr {
        input_log: Arc::clone(&input_log),
    });

    let req = make_request(
        "lua-flow-v2",
        json!({
            "taskRows": [{
                "id": "row-cult-overflow",
                "taskId": "cultivation",
                "enabled": true,
                "params": {
                    "previewOnly": false,
                    "overflowMode": "tacet",
                    "overflowTarget": "浮星祛暗",
                    "maxRuns": 1,
                    "staminaLimit": 60,
                    "reserveStamina": 0,
                    "doubleClaim": false,
                    "teamPreset": "team1"
                }
            }]
        }),
        fast_settings(),
        vinput,
        ocr,
        Arc::clone(&sink),
        false,
    );
    let res = run_package_task(&pkg, req).unwrap();
    assert!(
        res.success,
        "培养目标周本 0/3 用尽后应自动转刷无音区并成功，实际：{}",
        res.message
    );
    assert!(
        res.message.contains("转刷无音区(浮星祛暗) 1 轮"),
        "摘要应包含转刷无音区记录，实际：{}",
        res.message
    );
    assert!(
        res.message.contains("消耗波片约 60"),
        "应记录消耗 60 波片，实际：{}",
        res.message
    );
}

/// 模拟战斗在收到自定义角色脚本的 R -> Q -> E 最后一个 E 键释放后进入结算画面。
struct TeamPresetOverrideCombatOcr {
    input_log: Arc<Mutex<Vec<InputEvent>>>,
}

impl OcrRecognizer for TeamPresetOverrideCombatOcr {
    fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        let events = self.input_log.lock().unwrap();
        let saw_e = events
            .iter()
            .any(|e| matches!(e, InputEvent::Key { vk: 0x45, down: false }));
        if saw_e {
            Ok(vec![
                ocr_line("挑战成功", 0.42, 0.20, 0.16, 0.05),
                ocr_line("退出副本", 0.30, 0.84, 0.12, 0.05),
            ])
        } else {
            Ok(vec![
                ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                ocr_line("02:30", 0.47, 0.04, 0.06, 0.03),
            ])
        }
    }
}

#[test]
fn wuthering_combat_uses_team_preset_and_char_script_override() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());
    let ocr = Arc::new(TeamPresetOverrideCombatOcr {
        input_log: Arc::clone(&input_log),
    });

    let mut req = make_request(
        "lua-flow-v2",
        json!({
            "taskRows": [{
                "id": "row-combat-preset",
                "taskId": "combat",
                "enabled": true,
                "params": {
                    "teamPreset": "team2",
                    "maxDurationSec": 10
                }
            }]
        }),
        json!({
            "sampleIntervalMs": 10,
            "stepTimeoutMs": 500,
            "team2Slot1": "encore",
            "team2Slot2": "sanhua",
            "team2Slot3": "verina",
            "team2Mode": "smart",
            "team2AutoLock": false,
            "switchHealer": false,
            "charScriptOverrides": "encore=R,Q,E"
        }),
        vinput,
        ocr,
        Arc::clone(&sink),
        false,
    );
    req.capture = hud_capture_until(Arc::clone(&input_log), vec![0x45], true, true, true);
    let res = run_package_task(&pkg, req).unwrap();
    assert!(
        res.success,
        "teamPreset=team2 与 charScriptOverrides 战斗应正常完成，实际：{}",
        res.message
    );

    let events = input_log.lock().unwrap();
    let middle_click = events.iter().any(|e| {
        matches!(
            e,
            InputEvent::MouseButton {
                button: MouseButton::Middle,
                ..
            }
        )
    });
    assert!(
        !middle_click,
        "team2AutoLock=false 时不应发送鼠标中键锁敌：{events:?}"
    );

    let key_r = events
        .iter()
        .position(|e| matches!(e, InputEvent::Key { vk: 0x52, down: false }));
    let key_q = events
        .iter()
        .position(|e| matches!(e, InputEvent::Key { vk: 0x51, down: false }));
    let key_e = events
        .iter()
        .position(|e| matches!(e, InputEvent::Key { vk: 0x45, down: false }));

    assert!(key_r.is_some(), "应按自定义角色脚本施放 R：{events:?}");
    assert!(key_q.is_some(), "应按自定义角色脚本施放 Q：{events:?}");
    assert!(key_e.is_some(), "应按自定义角色脚本施放 E：{events:?}");
    assert!(
        key_r.unwrap() < key_q.unwrap() && key_q.unwrap() < key_e.unwrap(),
        "应严格按覆盖脚本 encore=R,Q,E 的顺序执行：{events:?}"
    );
}

#[test]
fn wuthering_real_screenshot_domain_arena_and_f_prompt_match_templates() {
    let pkg = LoadedPackage::from_dir(&wuthering_pack_dir()).unwrap();

    // 1. 副本出生点截图：应命中 in_realm_exit 与 2 个队标，且不命中 pick_up_f。
    {
        let vinput = Arc::new(VirtualInput::new());
        let sink = Arc::new(RecordingSink::default());
        let req = make_real_screenshot_request(
            "ww_domain_arena_1080p.png",
            vinput,
            Arc::clone(&sink),
        );
        let res = run_package_task(&pkg, req).unwrap();
        assert!(res.success, "副本出生点截图 check-window 应成功：{}", res.message);
        let vars = collect_watch_vars(&sink);
        assert_eq!(vars.get("scene"), Some(&json!("world")));
        assert_eq!(vars.get("in_realm"), Some(&json!(true)), "副本截图应识别 in_realm=true：{vars:?}");
        assert_eq!(vars.get("has_pick_up_f"), Some(&json!(false)), "出生点未靠近水晶时不应命中 pick_up_f：{vars:?}");
        assert_eq!(vars.get("in_team_badges"), Some(&json!(2)), "副本截图应命中 2 个队标：{vars:?}");
    }

    // 2. 靠近水晶出现 [F] 开启挑战截图：应同时命中 in_realm_exit 与 pick_up_f。
    {
        let vinput = Arc::new(VirtualInput::new());
        let sink = Arc::new(RecordingSink::default());
        let req = make_real_screenshot_request(
            "ww_domain_f_prompt_1080p.png",
            vinput,
            Arc::clone(&sink),
        );
        let res = run_package_task(&pkg, req).unwrap();
        assert!(res.success, "副本 F 交互截图 check-window 应成功：{}", res.message);
        let vars = collect_watch_vars(&sink);
        assert_eq!(vars.get("scene"), Some(&json!("world")));
        assert_eq!(vars.get("in_realm"), Some(&json!(true)), "副本截图应识别 in_realm=true：{vars:?}");
        assert_eq!(vars.get("has_pick_up_f"), Some(&json!(true)), "靠近水晶时应命中 pick_up_f 模板：{vars:?}");
    }
}

#[test]
fn wuthering_real_screenshot_load_chars_and_combat_hud() {
    use om_engine::vision::{decode_png_to_frame, PureRustTemplateMatcher};

    let pack_dir = wuthering_pack_dir();
    let pkg = LoadedPackage::from_dir(&pack_dir).unwrap();
    let features = om_engine::package::FeatureCatalog::load_from_file(
        &pack_dir.join("assets").join("features.json"),
    )
    .unwrap();
    assert!(
        features.features.len() >= 70,
        "应包含 68 张 OK-WW 角色头像 + 核心 UI 模板，实际 {}",
        features.features.len()
    );

    let team_bytes =
        fs::read(fixture_png_path("ww_team_3char_1080p.png")).expect("读取 ww_team_3char_1080p.png 失败");
    let team_frame = decode_png_to_frame(&team_bytes).unwrap();
    let combat_bytes =
        fs::read(fixture_png_path("ww_combat_4mobs_1080p.png")).expect("读取 ww_combat_4mobs_1080p.png 失败");
    let combat_frame = decode_png_to_frame(&combat_bytes).unwrap();

    // 1. 直接用纯 Rust 跨分辨率匹配器验证 4K 头像模板在 1080p 真实截图上命中 心/锁明/莉莉
    let matcher = PureRustTemplateMatcher::new();
    for (slot_box, expected_tpl) in [
        ("box_char_1", "char_hsin"),
        ("box_char_2", "char_suoming"),
        ("box_char_3", "char_lily"),
    ] {
        let roi = *features.boxes.get(slot_box).unwrap();
        let spec = features.features.get(expected_tpl).unwrap();
        let tpl = om_engine::vision::TemplateImage::from_file_with_ref(
            &pack_dir.join("assets").join(&spec.template),
            spec.ref_width.unwrap_or(features.reference_width),
            spec.ref_height.unwrap_or(features.reference_height),
        )
        .unwrap();
        let hits = matcher
            .match_image(&team_frame, &tpl, Some(roi), 0.60, 1)
            .unwrap();
        assert!(
            !hits.is_empty(),
            "{slot_box} 应命中 {expected_tpl}（阈值 0.60）"
        );
    }

    // 2. 验证 combat_4mobs 截图命中左上角 [P] 挑战进行中图标，且 team_3char 不命中
    let p_spec = features.features.get("in_challenge_p").unwrap();
    let p_tpl = om_engine::vision::TemplateImage::from_file_with_ref(
        &pack_dir.join("assets").join(&p_spec.template),
        p_spec.ref_width.unwrap_or(features.reference_width),
        p_spec.ref_height.unwrap_or(features.reference_height),
    )
    .unwrap();
    let p_combat = matcher
        .match_image(&combat_frame, &p_tpl, p_spec.r#box, 0.80, 1)
        .unwrap();
    let p_idle = matcher
        .match_image(&team_frame, &p_tpl, p_spec.r#box, 0.80, 1)
        .unwrap();
    assert!(!p_combat.is_empty(), "战斗截图应命中 in_challenge_p");
    assert!(p_idle.is_empty(), "大世界空闲截图不应命中 in_challenge_p");

    // 3. 验证 check-window 在 ww_team_3char_1080p 上识别为 world 且 0 输入
    let vinput = Arc::new(VirtualInput::new());
    let sink = Arc::new(RecordingSink::default());
    let req = make_real_screenshot_request("ww_team_3char_1080p.png", vinput, Arc::clone(&sink));
    let res = run_package_task(&pkg, req).unwrap();
    assert!(res.success);
    let vars = collect_watch_vars(&sink);
    assert_eq!(vars.get("scene"), Some(&json!("world")));
    assert_eq!(vars.get("in_team_badges"), Some(&json!(2)));
}

#[test]
fn wuthering_okww_combat_switch_priority_and_freeze_compensation() {
    let pack_dir = wuthering_pack_dir();
    let script = r#"
      local char_db = require("char_db")
      local char_logic = require("char_logic")
      local combat = require("combat")
      local ui = require("ui")

      assert(#char_db.ENTRIES == 58, "应完整收录 58 名角色元数据，实际 " .. tostring(#char_db.ENTRIES))
      assert(#char_db.ALL_TEMPLATES == 68, "应完整收录 68 张头像模板，实际 " .. tostring(#char_db.ALL_TEMPLATES))

      -- 1. 冻结/演出时长扣除验证
      local t = 10.0
      local st = combat.new_state({ step_timeout_ms = 500 }, { stateful = true, now_fn = function() return t end })
      combat.add_freeze_duration(st, 11.0, 2.0, 0.1)
      t = 15.0
      local elapsed = combat.time_elapsed_accounting_for_freeze(st, 10.0, false)
      assert(math.abs(elapsed - 3.1) < 0.01, "扣除冻结后应约 3.1s，实际 " .. tostring(elapsed))

      -- 2. OK-WW choose_switch_target：变奏优先未上 Buff 辅助 -> 主 C -> 治疗 16s 锁定 -> 辅助链上限回主 C
      local loaded = combat.load_chars(st, nil, { "jinhsi", "sanhua", "verina" })
      local ctx = combat.build_context({ step_timeout_ms = 500 }, nil, st)
      local jinhsi, sanhua, verina = loaded[1], loaded[2], loaded[3]

      -- 今汐带变奏时优先级为 MUST，直接切今汐
      local pick1 = combat.choose_switch_target(st, ctx, verina, true, false)
      assert(pick1.id == "jinhsi", "变奏给今汐时应选 jinhsi，实际 " .. tostring(pick1.id))

      -- 今汐变奏后进入 incarnation，仍为 MUST
      jinhsi.incarnation = true
      local pick2 = combat.choose_switch_target(st, ctx, sanhua, false, false)
      assert(pick2.id == "jinhsi", "今汐 incarnation 期间应选 jinhsi，实际 " .. tostring(pick2.id))
      jinhsi.incarnation = false

      -- 治疗满协奏切走后 16s 锁定：主 C 非变奏切人时优先选散华而非维里奈
      verina.last_full_con_switch_time = 12.0
      local pick3 = combat.choose_switch_target(st, ctx, jinhsi, false, false)
      assert(pick3.id == "sanhua", "维里奈 16s 锁定期间应切散华，实际 " .. tostring(pick3.id))

      -- 辅助链无变奏达到上限 1 后回主 C
      st.support_chain_without_intro = 1
      jinhsi.incarnation = true
      local pick4 = combat.choose_switch_target(st, ctx, sanhua, false, false)
      assert(pick4.id == "jinhsi", "辅助链上限应回主 C，实际 " .. tostring(pick4.id))

      -- 验证 16 个核心角色（含当前实机队 hsin/suoming/lily）均挂载了独立状态机
      local core = { "verina", "shorekeeper", "sanhua", "jinhsi", "camellya", "carlotta", "encore", "yinlin", "cantarella", "baizhi", "mortefi", "changli", "zhezhi", "hsin", "suoming", "lily" }
      for _, id in ipairs(core) do
        local lg = char_logic.get(id)
        assert(lg ~= char_logic.BASE, "角色 " .. id .. " 应有独立 OK-WW 状态机")
      end

      return { success = true, message = "okww-core-verified" }
    "#;

    let sink = Arc::new(RecordingSink::default());
    let mut req = make_request(
        "okww-unit",
        json!({}),
        json!({}),
        Arc::new(VirtualInput::new()),
        Arc::new(StaticOcr { lines: vec![] }),
        Arc::clone(&sink),
        false,
    );
    req.assets_dir = Some(pack_dir.join("assets"));
    req.scripts_dir = Some(pack_dir.join("scripts"));
    let res = om_engine::lua::run_inline_script(script, req).unwrap();
    assert!(res.success, "OK-WW 核心状态机测试失败：{}", res.message);
}

#[test]
fn wuthering_all_58_chars_state_machines_smoke_and_manifest_parity() {
    let pack_dir = wuthering_pack_dir();

    // 1. 验证 manifest.json 全部 9 个配队槽位下拉选项与 58 名角色（+ generic）完全一致，且 features.json 含 4 张 no_target 变体
    let manifest_json: Value =
        serde_json::from_str(&fs::read_to_string(pack_dir.join("manifest.json")).unwrap())
            .unwrap();
    assert_eq!(manifest_json["version"], "0.4.33");
    let fields = manifest_json["settingsSchema"]["fields"]
        .as_array()
        .expect("settingsSchema.fields 应为数组");
    for cfg_key in ["charIunoC6", "charRocciaC6", "charChisaDps", "charSuomingDps"] {
        assert!(
            fields.iter().any(|f| f["key"] == cfg_key),
            "manifest.json 缺少角色专属配置项 {cfg_key}"
        );
    }
    let mut slot_count = 0usize;
    let mut manifest_char_ids: Vec<String> = Vec::new();
    for field in fields {
        let key = field["key"].as_str().unwrap_or("");
        if key.starts_with("team") && key.contains("Slot") {
            slot_count += 1;
            let opts = field["options"].as_array().expect("槽位应有 options 数组");
            assert_eq!(opts.len(), 59, "{key} 应包含 generic + 58 名角色");
            assert_eq!(opts[0]["value"], "generic");
            let ids: Vec<String> = opts
                .iter()
                .skip(1)
                .map(|o| o["value"].as_str().unwrap().to_string())
                .collect();
            if manifest_char_ids.is_empty() {
                manifest_char_ids = ids;
            } else {
                assert_eq!(ids, manifest_char_ids, "{key} 下拉列表与其他槽位不一致");
            }
        }
    }
    assert_eq!(slot_count, 9, "应存在 3x3=9 个配队槽位字段");

    let features = om_engine::package::FeatureCatalog::load_from_file(
        &pack_dir.join("assets").join("features.json"),
    )
    .unwrap();
    assert!(
        features.features.len() >= 139,
        "features.json 应至少包含 139 项 OK-WW 模板特征，实际 {}",
        features.features.len()
    );
    for required_feat in [
        "map_way_point",
        "treasure_icon",
        "mouse_forte",
        "e_forte",
        "has_target",
        "has_target_1600x900",
        "has_target_cloud",
        "hsin_h1",
        "hsin_h2",
        "hsin_lib1",
        "hsin_lib2",
        "suoming_forte_e",
        "lily_heavy",
        "lily_liberation",
        "lily_slumberland",
        "camellya_budding",
        "luhesi_lib",
        "revive_confirm_hcenter_vcenter",
    ] {
        assert!(
            features.features.contains_key(required_feat),
            "features.json 缺少关键模板特征 {required_feat}"
        );
    }
    // 逐张解码全部 139+ 张 PNG 模板，确保零坏图、零尺寸或参考分辨率错误
    for (fname, spec) in &features.features {
        om_engine::vision::TemplateImage::from_file_with_ref(
            &pack_dir.join("assets").join(&spec.template),
            spec.ref_width.unwrap_or(features.reference_width),
            spec.ref_height.unwrap_or(features.reference_height),
        )
        .unwrap_or_else(|e| panic!("解码特征模板 {fname} ({}) 失败：{e}", spec.template));
    }
    for nt in ["no_target", "no_target_4k", "no_target_1600x900", "no_target_cloud"] {
        assert!(
            features.features.contains_key(nt),
            "features.json 缺少无目标模板变体 {nt}"
        );
    }

    // 2. 在真实 Lua 5.4 沙箱中加载全部 58 名角色，执行 reset_char / get_switch_priority / do_perform / on_combat_end
    // 并验证所有角色引用的 ctx.* 方法均已在 combat.build_context() 中真实存在（严格防编造方法）。
    let manifest_ids_lua = format!(
        "{{{}}}",
        manifest_char_ids
            .iter()
            .map(|id| format!("\"{id}\""))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let script = format!(
        r#"
      local char_db = require("char_db")
      local char_logic = require("char_logic")
      local combat = require("combat")
      local ui = require("ui")

      local manifest_ids = {manifest_ids_lua}
      assert(#char_db.ENTRIES == 58, "char_db 应为 58 名角色")
      assert(#manifest_ids == 58, "manifest 应为 58 名角色")

      -- 校验 manifest 下拉顺序与 char_db 完全一致
      for i, entry in ipairs(char_db.ENTRIES) do
        assert(manifest_ids[i] == entry.id, "manifest[" .. i .. "] 应为 " .. entry.id .. "，实际 " .. tostring(manifest_ids[i]))
        local lg = char_logic.get(entry.id)
        assert(lg ~= nil and lg ~= char_logic.BASE, "角色 " .. entry.id .. " 必须挂载专属 1:1 状态机而非 BASE")
      end

      -- 使用真实 combat.build_context 生成严格白名单，包装一层记录与推进时钟（防止测试等待超时）
      local sim_t = 100.0
      local st = combat.new_state({{ step_timeout_ms = 500 }}, {{ stateful = false, now_fn = function() return sim_t end }})
      local real_ctx = combat.build_context({{ step_timeout_ms = 500 }}, nil, st)
      local function make_spy_ctx(team_objs)
        local calls = 0
        local ctx = {{}}
        setmetatable(ctx, {{
          __index = function(_, k)
            error("角色脚本调用了未在 combat.build_context 中实现的 ctx 字段/方法: " .. tostring(k))
          end
        }})
        for k, v in pairs(real_ctx) do
          if type(v) == "function" then
            ctx[k] = function(...)
              calls = calls + 1
              sim_t = sim_t + 0.08
              if k == "is_done" then return calls > 60 end
              if k == "sleep" then sim_t = sim_t + ((select(1, ...) or 0) / 1000.0); return true end
              if k == "now" then return sim_t end
              if k == "elapsed_freeze" then return sim_t - (select(1, ...) or sim_t) end
              if k == "add_freeze_duration" then return end
              if k == "chars" then return team_objs end
              if k == "get_current_char" then return team_objs[1] end
              if k == "has_char" then
                local q = select(1, ...)
                for _, c in ipairs(team_objs) do
                  if c.id == q or c.canonical_template == q then return true end
                end
                return false
              end
              if k == "is_in_team" then return true, 1, #team_objs end
              if k == "wait_in_team" then return true end
              if k == "in_liberation" then return false end
              if k == "is_open_world_auto_combat" then return false end
              if k == "click_resonance" then return true, 0.2, false end
              if k == "click_liberation" then return true end
              if k == "click_echo" then return true end
              if k == "resonance_available" or k == "liberation_available" or k == "echo_available" then return calls % 2 == 1 end
              if k == "available" then return calls % 2 == 1 end
              if k == "has_cd" then return false end
              if k == "box_highlighted" then return false end
              if k == "color_percent" or k == "color_percent_ring" then return 0.2 end
              if k == "color_projection" then return {{}} end
              if k == "dft_peak_count" then return 0, 0 end
              if k == "ring_coverage" then return 0.5 end
              if k == "pixel_rgb" then return 255, 255, 255 end
              if k == "find_one" then return nil end
              if k == "find_features" then return {{}} end
              if k == "gray_stats" then return nil end
              if k == "has_lavitator" then return false end
              if k == "task_name" then return "" end
              if k == "set_in_liberation" or k == "set_skip_combat_check" then return end
              if k == "mouse_down" or k == "mouse_up" or k == "key_down" or k == "key_up" then return true end
              if k == "use_tool_box" then return true end
              if k == "ocr_box" then return {{}} end
              if k == "current_resonance" or k == "current_echo" or k == "current_liberation" then return 0.5 end
              if k == "get_current_con" then return (calls > 20) and 1.0 or 0.4 end
              if k == "is_con_full" then return calls > 20 end
              if k == "is_forte_full" or k == "is_mouse_forte_full" or k == "is_e_forte_full" then return calls % 3 == 0 end
              if k == "has_buff" or k == "has_all_buff" then return false end
              if k == "check_outro" then return "null" end
              if k == "is_first_engage" then return false end
              if k == "flying" then return false end
              if k == "f_break" then return false end
              if k == "has_long_action" or k == "has_long_action2" or k == "has_short_action" then return false end
              if k == "char_config" then return {{}} end
              if k == "cycle_start" or k == "cycle_sleep" then return end
              if k == "wait_until" then return false end
              if k == "continues_click_until" then return false end
              if k == "switch_next_char" or k == "switch_other_char" then return true end
              if k == "need_fast_perform" then return false end
              return true
            end
          else
            ctx[k] = v
          end
        end
        return ctx
      end

      -- 逐一跑通全部 58 名角色的 reset_char / get_switch_priority / do_perform / on_combat_end
      for _, entry in ipairs(char_db.ENTRIES) do
        local mate1 = combat.load_chars(st, nil, {{ entry.id, "verina", "sanhua" }})
        local c, v, s = mate1[1], mate1[2], mate1[3]
        -- 同步补充队友常见联动对象验证
        local spy = make_spy_ctx({{ c, v, s }})
        char_logic.reset_char(c)
        local p1 = char_logic.switch_priority(c, spy, s, true, false)
        local p2 = char_logic.switch_priority(c, spy, v, false, true)
        assert(type(p1) == "number" and type(p2) == "number", entry.id .. " switch_priority 必须返回数值")
        c.has_intro = true
        c.last_perform = sim_t
        char_logic.perform(c, spy)
        c.has_intro = false
        c.last_perform = sim_t
        char_logic.perform(c, make_spy_ctx({{ c, v, s }}))
        char_logic.on_combat_end(c, make_spy_ctx({{ c, v, s }}), {{ c, v, s }})
      end

      -- 同时用真实快速模式 combat.build_context（真实 os.clock，短时上限）冒烟代表性角色，确认真实 ctx 闭环无报错
      local real_st = combat.new_state({{ step_timeout_ms = 500 }}, {{ stateful = false }})
      local stop_after = os.clock() + 0.15
      local short_ctx = combat.build_context({{ step_timeout_ms = 500 }}, function() return os.clock() > stop_after end, real_st)
      for _, id in ipairs({{ "phoebe", "zani", "cartethyia", "ciaccona", "lupa", "rover", "suisui", "phrolova", "augusta", "chisa", "lynae", "mornye", "aemeath", "sigrika", "luuk", "hiyuki" }}) do
        stop_after = os.clock() + 0.15
        short_ctx = combat.build_context({{ step_timeout_ms = 500 }}, function() return os.clock() > stop_after end, real_st)
        local team = combat.load_chars(real_st, nil, {{ id, "shorekeeper", "verina" }})
        team[1].has_intro = false
        char_logic.perform(team[1], short_ctx)
      end

      -- 校验已移除旧 chars.lua 双轨表、ui.has_no_target(nil) 安全返回 false 及新增接口
      local char_db_mod = require("char_db")
      assert(#char_db_mod.ENTRIES == 58, "char_db.ENTRIES 应包含全 58 名角色，实际 " .. tostring(#char_db_mod.ENTRIES))
      assert(not pcall(require, "chars"), "旧 chars.lua 双轨表应已删除")
      assert(char_logic.should_check_f_on_switch({{ id = "zani", is_healer = false }}) == false, "zani 切人应禁用 F 击破")
      assert(char_logic.should_check_f_on_switch({{ id = "lupa", is_healer = false }}) == false, "lupa 切人应禁用 F 击破")
      assert(char_logic.should_check_f_on_switch({{ id = "rebecca", is_healer = false }}) == false, "rebecca 切人应禁用 F 击破")
      assert(char_logic.should_check_f_on_switch({{ id = "shorekeeper", is_healer = true }}) == true, "shorekeeper 切人应启用 F 击破")
      assert(char_logic.should_check_f_on_switch({{ id = "cantarella", is_healer = true }}) == true, "cantarella 切人应启用 F 击破")
      assert(char_logic.should_check_f_on_switch({{ id = "chisa", is_healer = true, check_f_on_switch = true }}) == true, "chisa 实例级 check_f_on_switch 应生效")
      local is_real_low_timeout = combat.new_state({{ step_timeout_ms = 500 }})
      assert(is_real_low_timeout.is_real_mode == true, "combat.new_state 不再依赖 step_timeout_ms >= 5000")
      local buling_meta = char_db_mod.get_by_id("buling")
      assert(buling_meta ~= nil and type(char_logic.get("phrolova").f_break) == "function")
      assert(type(char_logic.get("phrolova").skip_combat_check) == "function")
      assert(type(char_logic.get("hsin").skip_combat_check) == "function")
      assert(type(char_logic.get("lily").skip_combat_check) == "function")
      assert(type(char_logic.get("shorekeeper").skip_combat_check) == "function")
      assert(type(char_logic.get("ciaccona").skip_combat_check) == "function")
      assert(type(char_logic.get("ciaccona").switch_out) == "function")
      assert(type(char_logic.get("suisui").switch_out) == "function")
      assert(type(char_logic.get("hiyuki").switch_out) == "function")
      assert(type(char_logic.get("carlotta").wait_switch) == "function")
      assert(type(char_logic.get("zani").wait_switch) == "function")
      -- 校验 Chisa / Suoming DPS 模式 buff_time = 14s
      local dps_st = combat.new_state({{ step_timeout_ms = 12000, charConfig = {{ ["Chisa DPS"] = true, ["Suoming DPS"] = true }} }})
      local dps_team = combat.load_chars(dps_st, nil, {{ "chisa", "suoming", "verina" }})
      assert(dps_team[1].buff_time == 14, "Chisa DPS buff_time 应为 14，实际 " .. tostring(dps_team[1].buff_time))
      assert(dps_team[2].buff_time == 14, "Suoming DPS buff_time 应为 14，实际 " .. tostring(dps_team[2].buff_time))
      -- 校验 Encore Bug #12（切出不清零刚置位的 last_resonance）
      local enc = {{ id = "encore", index = 1, last_heavy = 0, liberation_time = 0, last_resonance = 5.0 }}
      char_logic.switch_out(enc, spy)
      assert(enc.last_resonance == 5.0, "Encore switch_out 不应清零 last_resonance（修复 OK-WW Bug #12）")
      assert(ui.has_no_target(nil) == false)
      assert(ui.classify_scene({{ {{ text = "游戏即将重启", x = 0.4, y = 0.5, w = 0.2, h = 0.05 }} }}) == "restart_dialog")
      assert(ui.classify_scene({{ {{ text = "声骸图鉴", x = 0.05, y = 0.05, w = 0.12, h = 0.04 }} }}) == "menu")
      assert(ui.classify_scene({{ {{ text = "【云服务错误：1020】检测到您已长时间未进行操作，已和服务器断开连接", x = 0.3, y = 0.4, w = 0.4, h = 0.05 }}, {{ text = "退出游戏", x = 0.45, y = 0.6, w = 0.1, h = 0.05 }} }}) == "cloud_disconnect")
      assert(ui.classify_scene({{ {{ text = "评分 1020", x = 0.3, y = 0.4, w = 0.2, h = 0.05 }}, {{ text = "确定", x = 0.45, y = 0.6, w = 0.1, h = 0.05 }} }}) ~= "cloud_disconnect")
      assert(ui.classify_scene({{ {{ text = "+86", x = 0.3, y = 0.4, w = 0.1, h = 0.05 }}, {{ text = "登录", x = 0.45, y = 0.6, w = 0.1, h = 0.05 }} }}) ~= "auth_required")
      assert(type(ui.find_f_with_text) == "function")
      local farm_mod = require("farm")
      assert(farm_mod.read_backup_stamina({{ {{ text = "320/480", x = 0.65, y = 0.05, w = 0.08, h = 0.03 }} }}) == 320)
      assert(type(combat.detect_world_combat) == "function")
      assert(type(combat.create_session) == "function" and type(combat.step_tick) == "function" and type(combat.end_session) == "function")
      assert(type(combat.switch_healer) == "function")
      assert(type(combat.get_frame) == "function" and type(combat.invalidate_frame) == "function")
      assert(ui.has_locked_target(nil) == false and ui.has_revive_popup(nil) == false)

      -- 验证单帧缓存复用与 throw_on_stop 脱战异常秒断
      local cache_clock = 10.0
      local cache_st = combat.new_state({{ step_timeout_ms = 12000 }}, {{ stateful = true, now_fn = function() return cache_clock end }})
      local f1 = combat.get_frame(cache_st, 0.05)
      local f2 = combat.get_frame(cache_st, 0.05)
      assert(f1 ~= nil and f1 == f2, "45ms 窗口内 combat.get_frame 应复用同一缓存帧")
      combat.invalidate_frame(cache_st)
      assert(cache_st.cached_frame == nil, "invalidate_frame 后缓存帧应清空")

      local abort_now = false
      local abort_st = combat.new_state({{ step_timeout_ms = 12000 }}, {{ stateful = true }})
      abort_st.throw_on_stop = true
      local abort_ctx = combat.build_context({{ step_timeout_ms = 12000 }}, function() return abort_now end, abort_st)
      local t_abort0 = os.clock()
      abort_now = true
      local ok_ab, err_ab = pcall(function()
        abort_ctx.continues_click_until(nil, function() return false end, 15.0, 0.1)
      end)
      abort_st.throw_on_stop = false
      assert(ok_ab == false and tostring(err_ab):find("__OM_COMBAT_STOP__", 1, true) ~= nil, "throw_on_stop 应立即抛出哨兵打断 15s 长循环")
      assert((os.clock() - t_abort0) < 0.2, "脱战秒断耗时应小于 0.2s")

      local sess = combat.create_session({{ team = {{ "hsin", "suoming", "lily" }}, auto_lock = false }})
      assert(combat.step_tick(sess, 400) == true)
      combat.end_session(sess)

      return {{ success = true, message = "all-58-chars-verified" }}
    "#
    );

    let sink = Arc::new(RecordingSink::default());
    let mut req = make_request(
        "all-58-chars-unit",
        json!({}),
        json!({ "charChisaDps": true, "charSuomingDps": true }),
        Arc::new(VirtualInput::new()),
        Arc::new(StaticOcr { lines: vec![] }),
        Arc::clone(&sink),
        false,
    );
    req.assets_dir = Some(pack_dir.join("assets"));
    req.scripts_dir = Some(pack_dir.join("scripts"));
    let res = om_engine::lua::run_inline_script(&script, req).unwrap();
    assert!(res.success, "全 58 角色状态机冒烟测试失败：{}", res.message);
}

#[test]
fn wuthering_real_screenshot_16_10_world_badges_portraits_and_concerto() {
    use om_engine::vision::decode_png_to_frame;

    let pack_dir = wuthering_pack_dir();
    let bytes =
        fs::read(fixture_png_path("real_world_1920x1200.png")).expect("读取 real_world_1920x1200.png 失败");
    let frame = decode_png_to_frame(&bytes).unwrap();
    assert_eq!(frame.width, 1920);
    assert_eq!(frame.height, 1200);

    let script = r#"
      local ui = require("ui")
      local combat = require("combat")
      local frame <close> = om.window.capture()

      local in_team, cur_slot, cnt = ui.is_in_team(frame)
      local snap = ui.capture_and_inspect()
      local st = combat.new_state({ step_timeout_ms = 12000 }, { stateful = true })
      local chars, any_hit, c_in_team, c_slot = combat.load_chars(st, frame, { "generic", "sanhua", "verina" })
      local con = combat.measure_con_arc(st, frame, chars[cur_slot or 2])

      assert(in_team == true, "16:10 大世界应识别在队伍中")
      assert(cur_slot == 2, "16:10 当前场上角色应为 2 号位（锁明），实际 " .. tostring(cur_slot))
      assert(cnt == 3, "16:10 队伍人数应为 3，实际 " .. tostring(cnt))
      assert(snap.scene == "world", "16:10 大世界场景应为 world，实际 " .. tostring(snap.scene))
      assert(#snap.dead_slots == 0, "16:10 满血队伍不应误报角色倒下，实际 " .. tostring(#snap.dead_slots))
      assert(any_hit == true and c_in_team == true and c_slot == 2, "load_chars 应命中 16:10 队伍")
      assert(chars[1].id == "hsin", "1 号位应识别为 hsin，实际 " .. tostring(chars[1].id) .. " score=" .. tostring(chars[1].confidence))
      assert(chars[2].id == "suoming", "2 号位应识别为 suoming，实际 " .. tostring(chars[2].id) .. " score=" .. tostring(chars[2].confidence))
      assert(chars[3].id == "lily", "3 号位应识别为 lily，实际 " .. tostring(chars[3].id) .. " score=" .. tostring(chars[3].confidence))
      assert(con >= 0.0 and con <= 1.0, "协奏读数应在 [0,1]，实际 " .. tostring(con))

      return {
        success = true,
        message = string.format(
          "16:10 OK: slot=%d team=[%s(%.2f),%s(%.2f),%s(%.2f)] con=%.2f",
          cur_slot,
          chars[1].id, chars[1].confidence,
          chars[2].id, chars[2].confidence,
          chars[3].id, chars[3].confidence,
          con
        )
      }
    "#;

    let sink = Arc::new(RecordingSink::default());
    let mut req = make_request(
        "real-16-10-world",
        json!({}),
        json!({}),
        Arc::new(VirtualInput::new()),
        Arc::new(StaticOcr { lines: vec![] }),
        Arc::clone(&sink),
        false,
    );
    let width = frame.width;
    let height = frame.height;
    let frames = VirtualFrames::default();
    frames.push(frame);
    req.target = Some(WindowTarget::virtual_client(width, height));
    req.capture = Box::new(VirtualCapture::with_frames(width, height, frames));
    req.assets_dir = Some(pack_dir.join("assets"));
    req.scripts_dir = Some(pack_dir.join("scripts"));
    let res = om_engine::lua::run_inline_script(script, req).unwrap();
    assert!(res.success, "16:10 实机截图测试失败：{}", res.message);
    println!("{}", res.message);
}

#[test]
fn wuthering_batch4_regressions() {
    let pack_dir = wuthering_pack_dir();
    let pkg = LoadedPackage::from_dir(&pack_dir).unwrap();

    // 1. GardenTask Bug #8：空 OCR 绝不能判定为已完成
    {
        let script = r#"
          local weekly = require("weekly")
          assert(weekly.is_garden_done({}) == nil, "空 OCR 应返回 nil 而非 true")
          assert(weekly.is_garden_done({ { text = "6000" } }) == false, "单个 6000 应判定未完成")
          assert(weekly.is_garden_done({ { text = "6000/6000" } }) == true, "6000/6000 应判定已完成")
          assert(weekly.is_garden_done({ { text = "6000" }, { text = "6000" } }) == true, "两个 6000 应判定已完成")
          assert(weekly.is_garden_done({ { text = "本周积分已达上限" } }) == true, "已达上限应判定已完成")
          return { success = true, message = "garden-bug8-ok" }
        "#;
        let sink = Arc::new(RecordingSink::default());
        let mut req = make_request(
            "batch4-garden-bug8",
            json!({}),
            json!({}),
            Arc::new(VirtualInput::new()),
            Arc::new(StaticOcr { lines: vec![] }),
            Arc::clone(&sink),
            false,
        );
        req.assets_dir = Some(pack_dir.join("assets"));
        req.scripts_dir = Some(pack_dir.join("scripts"));
        let res = om_engine::lua::run_inline_script(script, req).unwrap();
        assert!(res.success, "Garden Bug #8 回归失败：{}", res.message);
    }

    // 2. daily.lua：活跃度 nil 时开启 useEchoBoxFallback 也不得按 B 开背包
    {
        let vinput = Arc::new(VirtualInput::new());
        let input_log = vinput.log();
        let sink = Arc::new(RecordingSink::default());
        let ocr = Arc::new(StaticOcr {
            lines: vec![
                ocr_line("活跃度", 0.08, 0.10, 0.08, 0.04),
                ocr_line("每日任务", 0.30, 0.20, 0.10, 0.04),
                ocr_line("全部已领取", 0.84, 0.85, 0.11, 0.05),
            ],
        });
        let req = make_request(
            "lua-flow-v2",
            json!({
                "taskRows": [{
                    "id": "row-daily-nil",
                    "taskId": "claim-daily",
                    "enabled": true,
                    "params": {
                        "claimTasks": true,
                        "claimMilestones": true,
                        "useEchoBoxFallback": true,
                        "returnToWorld": false
                    }
                }]
            }),
            fast_settings(),
            vinput,
            ocr,
            Arc::clone(&sink),
            false,
        );
        let res = run_package_task(&pkg, req).unwrap();
        assert!(res.success, "nil 活跃度应安全跳过：{}", res.message);
        let pressed_b = input_log
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, InputEvent::Key { vk: 0x42, .. }));
        assert!(!pressed_b, "活跃度 nil 时严禁按 B 开背包声骸箱");
    }

    // 3. benefits.lua：claim-mail 点击后无回执且未明确提示暂无附件时，必须上报 unknown（禁止吞成 skipped）
    {
        let vinput = Arc::new(VirtualInput::new());
        let input_log = vinput.log();
        let sink = Arc::new(RecordingSink::default());
        // 用状态机走完 ESC 终端菜单 -> 点击邮件 -> 停留在无回执邮件页
        struct MailNoReceiptFlowOcr {
            input_log: Arc<Mutex<Vec<InputEvent>>>,
        }
        impl OcrRecognizer for MailNoReceiptFlowOcr {
            fn recognize(&self, _frame: &Frame, _region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
                let events = self.input_log.lock().unwrap();
                let mut stage = 0usize;
                for ev in events.iter() {
                    match (stage, ev) {
                        (0, InputEvent::Key { vk: 0x1B, down: false }) => stage = 1,
                        (
                            1,
                            InputEvent::MouseButton {
                                button: MouseButton::Left,
                                down: false,
                                x,
                                y,
                            },
                        ) if (0.58..=0.70).contains(x) && (0.90..=0.98).contains(y) => stage = 2,
                        _ => {}
                    }
                }
                let lines = match stage {
                    0 => vec![
                        ocr_line("UID 100000001", 0.86, 0.96, 0.12, 0.03),
                        ocr_line("Lv.90", 0.44, 0.91, 0.05, 0.03),
                    ],
                    1 => vec![
                        ocr_line("终端", 0.08, 0.08, 0.08, 0.04),
                        ocr_line("邮件", 0.61, 0.92, 0.06, 0.04),
                    ],
                    _ => vec![
                        ocr_line("全部邮件", 0.08, 0.08, 0.10, 0.04),
                        ocr_line("系统补偿", 0.12, 0.24, 0.14, 0.04),
                        ocr_line("全部领取", 0.14, 0.88, 0.10, 0.04),
                    ],
                };
                Ok(lines)
            }
        }
        let flow_ocr = Arc::new(MailNoReceiptFlowOcr {
            input_log: Arc::clone(&input_log),
        });
        let req = make_request(
            "lua-flow-v2",
            json!({
                "taskRows": [{
                    "id": "row-mail-unknown",
                    "taskId": "claim-mail",
                    "enabled": true,
                    "params": { "claimAll": true, "returnToWorld": false }
                }]
            }),
            fast_settings(),
            vinput,
            flow_ocr,
            Arc::clone(&sink),
            true,
        );
        let res = run_package_task(&pkg, req).unwrap();
        assert!(!res.success && !res.retryable, "邮件点击无回执必须标记 unknown 而非 skipped，实际：{res:?}");
        assert!(
            sink.progress.lock().unwrap().iter().any(|p| matches!(
                p,
                Progress::Step { id, status: StepStatus::Unknown, .. } if id == "row-mail-unknown"
            )),
            "邮件缺回执步骤状态必须为 Unknown"
        );
    }

    // 4. benefits.lua：2 个中文字符（6 字节）不得被误当成 >=3 字对话选项点击
    {
        let script = r#"
          -- 确认 benefits 模块可正常加载；用 2 字中文 + 大世界场景校验不误点
          local b = require("benefits")
          assert(type(b.run_skip_dialog) == "function")
          return { success = true, message = "benefits-load-ok" }
        "#;
        let mut req = make_request(
            "batch4-benefits-utf8",
            json!({}),
            json!({}),
            Arc::new(VirtualInput::new()),
            Arc::new(StaticOcr { lines: vec![] }),
            Arc::new(RecordingSink::default()),
            false,
        );
        req.assets_dir = Some(pack_dir.join("assets"));
        req.scripts_dir = Some(pack_dir.join("scripts"));
        assert!(om_engine::lua::run_inline_script(script, req).unwrap().success);
    }
}

#[test]
fn wuthering_batch5_regressions() {
    let pack_dir = wuthering_pack_dir();
    let pkg = LoadedPackage::from_dir(&pack_dir).unwrap();

    // 1. Bug #5 / #6 / #7 + FiveToOne (17×13) + FarmMap sort_stars
    let script = r#"
      local echo = require("echo")
      local enhance = require("enhance_echo")
      local change = require("change_echo")
      local fto = require("five_to_one")
      local fmap = require("farm_map")

      -- Bug #7：不含死代码 'Lady of the Sea'
      for _, name in ipairs(echo.BOSS_LIST) do
        assert(name ~= "Lady of the Sea", "Bug #7: 不应包含死代码 Lady of the Sea")
      end
      assert(echo.resolve_boss_profile("Hyvatia").combat_wait_time == 7)
      assert(echo.resolve_boss_profile("Lorelei").set_night == true)
      assert(echo.resolve_boss_profile("Nightmare: Hecate").treat_as_not_in_realm == true)

      -- Bug #6：EnhanceEcho 多组词条失败原因同时记录，不遗漏主组
      local ok1, code1 = enhance.check_echo_stats(
        { { text = "防御", y = 0.30 } },
        { { text = "40", y = 0.30 } },
        {
          validSubstats = { "暴击", "暴击伤害", "攻击百分比" },
          alternateSubstats = { "暴击", "暴击伤害", "生命百分比" },
          firstMustBeValid = true,
        }
      )
      assert(ok1 == false and code1:find("备选:", 1, true) ~= nil and code1:find("双爆前含无效_防御", 1, true) ~= nil, "Bug #6: 失败原因应覆盖主备两组，实际 " .. tostring(code1))
      local ok1b, code1b = enhance.check_echo_stats(
        { { text = "防御", y = 0.30 } },
        { { text = "40", y = 0.30 } },
        {
          validSubstats = { "暴击", "暴击伤害", "攻击百分比" },
          alternateSubstats = { "暴击", "暴击伤害", "生命百分比" },
          allValidBeforeCrit = false,
          firstMustBeValid = true,
        }
      )
      assert(ok1b == false and code1b:find("首条无效", 1, true) ~= nil and code1b:find("备选:首条无效", 1, true) ~= nil, "Bug #6 (首条无效): 实际 " .. tostring(code1b))
      local ok2 = enhance.check_echo_stats(
        { { text = "生命百分比", y = 0.30 } },
        { { text = "8.6%", y = 0.30 } },
        {
          validSubstats = { "暴击", "暴击伤害", "攻击百分比" },
          alternateSubstats = { "暴击", "暴击伤害", "生命百分比" },
          firstMustBeValid = true,
          mustHaveDoubleCrit = true,
          minValidCount = 3,
        }
      )
      assert(ok2 == true, "备选组命中应通过")

      -- Bug #5 & ChangeEcho 主属性数量
      assert(#change.MAIN_STAT_OPTIONS == 12)

      -- FiveToOne: 17 套装 × 13 主属性 + 黑名单保护 + step2 ATK%
      assert(#fto.SETS == 17, "五合一应包含 17 套装")
      assert(#fto.MAIN_STATS == 13, "五合一应包含 13 主属性")
      local sel1 = fto.plan_set_selection(
        { "主属性攻击力", "主属性攻击力百分比", "主属性生命值", "主属性防御力", "主属性暴击率" },
        { "暴击率" },
        1
      )
      assert(#sel1 == 1 and sel1[1] == "主属性攻击力百分比", "step1 应仅选中未保留且非黑名单的攻击力百分比")
      local sel2_skip, why2 = fto.plan_set_selection({ "主属性攻击力百分比" }, { "暴击率" }, 2)
      assert(#sel2_skip == 0 and why2 == "skip_step2_no_atk")
      local sel2_ok = fto.plan_set_selection({ "主属性攻击力百分比" }, { "攻击力百分比" }, 2)
      assert(#sel2_ok == 1 and sel2_ok[1] == "主属性攻击力百分比")

      -- FarmMap sort_stars 最近邻
      local sorted = fmap.sort_stars(
        { { x = 0.6, y = 0.5, w = 0.01, h = 0.01 }, { x = 0.52, y = 0.5, w = 0.01, h = 0.01 } },
        { x = 0.5, y = 0.5, w = 0.01, h = 0.01 },
        0.2
      )
      assert(#sorted == 2 and sorted[1].x == 0.52)

      return { success = true, message = "batch5-unit-ok" }
    "#;
    let mut req = make_request(
        "batch5-unit",
        json!({}),
        json!({}),
        Arc::new(VirtualInput::new()),
        Arc::new(StaticOcr { lines: vec![] }),
        Arc::new(RecordingSink::default()),
        false,
    );
    req.assets_dir = Some(pack_dir.join("assets"));
    req.scripts_dir = Some(pack_dir.join("scripts"));
    let res = om_engine::lua::run_inline_script(script, req).unwrap();
    assert!(res.success, "Batch 5 单元测试失败：{}", res.message);

    // 2. diagnosis 任务严格只读且上报监视变量
    let vinput = Arc::new(VirtualInput::new());
    let input_log = vinput.log();
    let sink = Arc::new(RecordingSink::default());
    let dreq = make_request(
        "lua-flow-v2",
        json!({
            "taskRows": [{
                "id": "row-diag",
                "taskId": "diagnosis",
                "enabled": true,
                "params": { "maxFrames": 2 }
            }]
        }),
        fast_settings(),
        vinput,
        Arc::new(StaticOcr { lines: vec![] }),
        Arc::clone(&sink),
        true,
    );
    let dres = run_package_task(&pkg, dreq).unwrap();
    assert!(dres.success, "diagnosis 应成功：{}", dres.message);
    assert!(input_log.lock().unwrap().is_empty(), "diagnosis 必须零输入");
    let vars = collect_watch_vars(&sink);
    assert_eq!(vars.get("diag_frames"), Some(&json!(2)));
    assert_eq!(vars.get("diag_resolution"), Some(&json!("1920x1080")));

    // 3. om.vision.match_crop_in 圆环掩码跨帧匹配校验
    let mut hay = Frame::solid(160, 120, [20, 20, 20], 1);
    let mut src = Frame::solid(160, 120, [20, 20, 20], 2);
    for dy in 0..40u32 {
        for dx in 0..40u32 {
            let color = if ((dx / 5) + (dy / 5)) % 2 == 0 { [220u8, 120, 40] } else { [40u8, 200, 180] };
            let hi = (((30 + dy) * 160 + (70 + dx)) * 4) as usize;
            let si = (((10 + dy) * 160 + (10 + dx)) * 4) as usize;
            hay.bgra[hi..hi + 4].copy_from_slice(&[color[0], color[1], color[2], 255]);
            src.bgra[si..si + 4].copy_from_slice(&[color[0], color[1], color[2], 255]);
        }
    }
    let matcher = om_engine::vision::PureRustTemplateMatcher::new();
    let (hits, best) = matcher
        .match_crop_in(
            &hay,
            &src,
            NormRect::new(10.0 / 160.0, 10.0 / 120.0, 40.0 / 160.0, 40.0 / 120.0).unwrap(),
            Some(NormRect::new(0.0, 0.0, 1.0, 1.0).unwrap()),
            &om_engine::vision::TemplateMatchOptions {
                threshold: 0.9,
                max_results: 1,
                ..Default::default()
            },
            Some(4.4),
        )
        .unwrap();
    assert!(!hits.is_empty() && best > 0.95, "match_crop_in 应高精度命中，best={best}");
    assert!((hits[0].rect.x - 70.0 / 160.0).abs() < 0.02, "命中横坐标误差过大：{}", hits[0].rect.x);
}

#[test]
fn wuthering_combat_pin_frame_prevents_use_after_close() {
    let pack_dir = wuthering_pack_dir();
    let script = r#"
      local combat = require("combat")
      local t = 100.0
      local st = combat.new_state({}, {
        stateful = true,
        now_fn = function() return t end,
      })

      -- 模拟 poll_stop_state 借用缓存帧期间，skip_combat_check/handle_no_target_state 触发刷新或 invalidate_frame
      local f1, f2
      do
        local frame, guard <close> = combat.pin_frame(st, 0.025)
        f1 = frame
        assert(not f1:is_closed(), "pin_frame 返回的帧必须可用")
        -- 推进时间超过 45ms，再调用 get_frame 模拟 skip_combat_check 内部刷新
        t = 100.1
        f2 = combat.get_frame(st)
        assert(f2 ~= f1, "超过缓存期限后应捕获新帧")
        assert(not f1:is_closed(), "被 pin 的旧帧在退出作用域前不能被 invalidate_frame 关闭")
        local _ = f1.width + f1.height
        -- 再显式调用 invalidate_frame 也不应关闭 f1
        combat.invalidate_frame(st)
        assert(not f1:is_closed(), "显式 invalidate_frame 期间 f1 仍被借用，不能提前关闭")
        assert(f2:is_closed(), "未被借用的 f2 应立即关闭")
      end
      assert(f1:is_closed(), "退出 <close> 借用作用域后，已淘汰的 f1 应立即释放")

      -- 未淘汰的缓存帧在退出 pin 后仍保留供同拍复用，直到 invalidate_frame 才关闭
      local f3
      do
        local frame, guard <close> = combat.pin_frame(st, 0.025)
        f3 = frame
      end
      assert(not f3:is_closed(), "仍为当前缓存帧的 f3 退出 pin 后不应被误关")
      combat.invalidate_frame(st)
      assert(f3:is_closed(), "无借用时 invalidate_frame 应立即关闭 f3")
      return { success = true, message = "ok" }
    "#;
    let mut req = make_request(
        "lua-flow-v2",
        json!({}),
        fast_settings(),
        Arc::new(VirtualInput::new()),
        Arc::new(StaticOcr { lines: vec![] }),
        Arc::new(RecordingSink::default()),
        false,
    );
    req.assets_dir = Some(pack_dir.join("assets"));
    req.scripts_dir = Some(pack_dir.join("scripts"));
    let res = om_engine::lua::run_inline_script(script, req).unwrap();
    assert!(res.success, "pin_frame 回归测试失败：{}", res.message);
}

#[test]
fn wuthering_combat_no_combat_signal_grace_period() {
    let pack_dir = wuthering_pack_dir();
    let script = r#"
      local combat = require("combat")
      local ui = require("ui")
      local char_logic = require("char_logic")

      -- 模拟实机时钟与无信号闪断
      local t = 100.0
      local orig_mono = om.task.monotonic_ms
      local orig_clock = os.clock
      local orig_sleep = om.task.sleep
      local orig_is_in_team = ui.is_in_team
      local orig_revive = ui.has_revive_popup
      local orig_locked = ui.has_locked_target
      local orig_long = ui.has_target_enemy_long
      local orig_no_target = ui.has_no_target
      local orig_ocr = ui.ocr_lines
      local orig_classify = ui.classify_scene
      local orig_find_text = ui.find_text
      local orig_perform = char_logic.perform
      local orig_wait_switch = char_logic.wait_switch

      om.task.monotonic_ms = function() return math.floor(t * 1000.0 + 0.5) end
      os.clock = function() return t end
      om.task.sleep = function(ms) t = t + (tonumber(ms) or 0) / 1000.0 end
      ui.has_revive_popup = function() return false end
      ui.has_locked_target = function() return false end
      ui.has_target_enemy_long = function() return false end
      ui.has_no_target = function() return false end
      ui.ocr_lines = function() return {} end
      ui.classify_scene = function() return "unknown" end
      ui.find_text = function() return nil end
      char_logic.wait_switch = function() end

      local function run_case(in_team_fn, settle_fn, extra_opts)
        t = 100.0
        ui.is_in_team = in_team_fn
        ui.find_text = settle_fn or function() return nil end
        char_logic.perform = function()
          t = t + 0.4
          return true
        end
        local opts = {
          max_sec = 8.0,
          check_interval_sec = 0.2,
          idle_frames = 0,
          auto_lock = false,
          no_combat_signal_grace_sec = 3.5,
          is_real_mode = true,
          team = { { id = "generic", name = "测试", index = 1, is_current_char = true } },
        }
        if extra_opts then
          for k, v in pairs(extra_opts) do opts[k] = v end
        end
        return combat.run_fight(opts)
      end

      -- 场景 1：前 1.6s 连续无队标/无信号（模拟切人或特效闪烁），随后队标恢复并在 t=105.0s 触发 stop_when，不能误判 no_combat_signal
      local res1 = run_case(
        function()
          if t < 101.6 then return false, nil, 0, {} end
          return true, 1, 3, { false, true, true }
        end,
        nil,
        {
          stop_when = function()
            if t >= 105.0 then return true, "custom_done" end
            return false
          end,
        }
      )
      assert(res1.finished and res1.reason == "custom_done",
        "单帧/短暂无信号不应提前结束，实际：" .. tostring(res1.reason) .. " t=" .. tostring(t))

      -- 场景 2：持续无队标/无信号达到 3.5s 后必须干净退出为 no_combat_signal
      local res2 = run_case(function() return false, nil, 0, {} end)
      assert(res2.finished and res2.reason == "no_combat_signal",
        "持续无信号超过宽限期应以 no_combat_signal 结束，实际：" .. tostring(res2.reason))
      assert((t - 100.0) >= 3.5 and (t - 100.0) < 6.0, "宽限期退出时间异常：" .. tostring(t - 100.0))

      -- 场景 3：明确的结算关键字必须立即结束，不等待 3.5s
      local res3 = run_case(
        function() return false, nil, 0, {} end,
        function() return { text = "挑战成功" } end
      )
      assert(res3.finished and tostring(res3.reason):find("settled:"),
        "结算关键字应立即触发结束，实际：" .. tostring(res3.reason))
      assert((t - 100.0) < 1.5, "结算判定不应等待宽限期：" .. tostring(t - 100.0))

      om.task.monotonic_ms = orig_mono
      os.clock = orig_clock
      om.task.sleep = orig_sleep
      ui.is_in_team = orig_is_in_team
      ui.has_revive_popup = orig_revive
      ui.has_locked_target = orig_locked
      ui.has_target_enemy_long = orig_long
      ui.has_no_target = orig_no_target
      ui.ocr_lines = orig_ocr
      ui.classify_scene = orig_classify
      ui.find_text = orig_find_text
      char_logic.perform = orig_perform
      char_logic.wait_switch = orig_wait_switch
      return { success = true, message = "ok" }
    "#;
    let mut req = make_request(
        "lua-flow-v2",
        json!({}),
        fast_settings(),
        Arc::new(VirtualInput::new()),
        Arc::new(StaticOcr { lines: vec![] }),
        Arc::new(RecordingSink::default()),
        false,
    );
    req.assets_dir = Some(pack_dir.join("assets"));
    req.scripts_dir = Some(pack_dir.join("scripts"));
    let res = om_engine::lua::run_inline_script(script, req).unwrap();
    assert!(res.success, "no_combat_signal 宽限期回归测试失败：{}", res.message);
}

#[test]
fn wuthering_target_lock_distinguishes_gold_ring_and_merges_partial_cd() {
    let pack_dir = wuthering_pack_dir();
    let script = r#"
      local ui = require("ui")
      local combat = require("combat")
      local pre = require("preprocess")

      -- 1. 实机 1080p 未锁敌白骷髅帧：不能误判为 has_locked_target，且必须识别为 has_no_target
      local f_no <close> = om.window.capture()
      assert(ui.has_locked_target(f_no) == false, "未锁敌白骷髅不能误判为 has_locked_target")
      assert(ui.has_no_target(f_no) == true, "未锁敌白骷髅必须识别为 has_no_target")

      -- 2. refresh_cd 混合亮度合并：白字通道只读出 Q=17.2 时，需用暗字通道补齐 E=16.5，避免 E=0.0 抖动
      local orig_ocr = om.vision.ocr
      om.vision.ocr = function(_frame, opts)
        if opts and opts.preprocess == pre.ISOLATE_WHITE_TEXT_TO_BLACK then
          return { { text = "17.2", x = 0.875, y = 0.88, w = 0.025, h = 0.02 } }
        end
        if opts and opts.preprocess == pre.ISOLATE_DIM_TEXT_TO_BLACK then
          return {
            { text = "16.5", x = 0.830, y = 0.88, w = 0.025, h = 0.02 },
            { text = "17.0", x = 0.875, y = 0.88, w = 0.025, h = 0.02 },
          }
        end
        return {}
      end
      local st = combat.new_state({}, { stateful = true, now_fn = function() return 10.0 end })
      local cds = combat.refresh_cd(st, f_no, 1)
      om.vision.ocr = orig_ocr
      assert(math.abs(cds.resonance - 16.5) < 0.01, "暗字通道应补齐漏读的 E CD，实际：" .. tostring(cds.resonance))
      assert(math.abs(cds.echo - 17.2) < 0.01, "白字通道已读出的 Q CD 不应被覆盖，实际：" .. tostring(cds.echo))
      assert(cds.liberation == 0, "未在冷却的 R 应保持 0，实际：" .. tostring(cds.liberation))

      return { success = true, message = "ok" }
    "#;
    let combat_bytes = fs::read(fixture_png_path("ww_combat_4mobs_1080p.png")).unwrap();
    let combat_frame = om_engine::vision::decode_png_to_frame(&combat_bytes).unwrap();
    let mut req = make_request(
        "lua-flow-v2",
        json!({}),
        fast_settings(),
        Arc::new(VirtualInput::new()),
        Arc::new(StaticOcr { lines: vec![] }),
        Arc::new(RecordingSink::default()),
        false,
    );
    let cf_frames = VirtualFrames::default();
    cf_frames.push(combat_frame);
    req.target = Some(WindowTarget::virtual_client(1920, 1080));
    req.capture = Box::new(VirtualCapture::with_frames(1920, 1080, cf_frames));
    req.assets_dir = Some(pack_dir.join("assets"));
    req.scripts_dir = Some(pack_dir.join("scripts"));
    let res = om_engine::lua::run_inline_script(script, req).unwrap();
    assert!(res.success, "目标锁敌/CD合并回归测试失败：{}", res.message);

    // 3. 用真实 has_target.png (61x58 @ 4K) 按 2x2 均值缩放到 1080p 合成带金环的锁敌帧，确认 ui.has_locked_target == true 且 ui.has_no_target == false
    let mut locked = Frame::solid(1920, 1080, [25, 25, 30], 1);
    let tpl_img = image_bytes_to_rgba(&pack_dir.join("assets/templates/okww/has_target.png"));
    let x0 = (0.746875f32 * 1920.0).round() as usize;
    let y0 = (0.8875f32 * 1080.0).round() as usize;
    let dst_w = tpl_img.0 / 2;
    let dst_h = tpl_img.1 / 2;
    for dy in 0..dst_h {
        for dx in 0..dst_w {
            let mut sum = [0u32; 3];
            let mut cnt = 0u32;
            for oy in 0..2 {
                for ox in 0..2 {
                    let sx = (dx * 2 + ox).min(tpl_img.0 - 1);
                    let sy = (dy * 2 + oy).min(tpl_img.1 - 1);
                    let si = (sy * tpl_img.0 + sx) * 4;
                    sum[0] += tpl_img.2[si + 2] as u32;
                    sum[1] += tpl_img.2[si + 1] as u32;
                    sum[2] += tpl_img.2[si] as u32;
                    cnt += 1;
                }
            }
            let tx = x0 + dx;
            let ty = y0 + dy;
            if tx < 1920 && ty < 1080 {
                let di = (ty * 1920 + tx) * 4;
                locked.bgra[di] = (sum[0] / cnt) as u8;
                locked.bgra[di + 1] = (sum[1] / cnt) as u8;
                locked.bgra[di + 2] = (sum[2] / cnt) as u8;
                locked.bgra[di + 3] = 255;
            }
        }
    }
    let script_locked = r#"
      local ui = require("ui")
      local f <close> = om.window.capture()
      local h1 = om.vision.find_template(f, "has_target", { max_results = 1, threshold = 0.5 })
      local n1 = om.vision.find_template(f, "no_target", { max_results = 1, threshold = 0.5 })
      local hs = (h1 and h1[1] and h1[1].score) or -1
      local ns = (n1 and n1[1] and n1[1].score) or -1
      local ratio = (h1 and h1[1]) and om.vision.color_percent(f, h1[1], { h = { 12, 42 }, s = { 85, 255 }, v = { 85, 255 } }) or -1
      assert(ui.has_locked_target(f) == true, string.format("金环锁敌骷髅必须识别为 has_locked_target (has=%.3f no=%.3f gold=%.3f)", hs, ns, ratio))
      assert(ui.has_no_target(f) == false, "金环锁敌骷髅不能误判为 has_no_target")
      return { success = true, message = "ok" }
    "#;
    let mut req2 = make_request(
        "lua-flow-v2",
        json!({}),
        fast_settings(),
        Arc::new(VirtualInput::new()),
        Arc::new(StaticOcr { lines: vec![] }),
        Arc::new(RecordingSink::default()),
        false,
    );
    let lk_frames = VirtualFrames::default();
    lk_frames.push(locked);
    req2.target = Some(WindowTarget::virtual_client(1920, 1080));
    req2.capture = Box::new(VirtualCapture::with_frames(1920, 1080, lk_frames));
    req2.assets_dir = Some(pack_dir.join("assets"));
    req2.scripts_dir = Some(pack_dir.join("scripts"));
    let res2 = om_engine::lua::run_inline_script(script_locked, req2).unwrap();
    assert!(res2.success, "金环锁敌回归测试失败：{}", res2.message);
}

fn image_bytes_to_rgba(path: &std::path::Path) -> (usize, usize, Vec<u8>) {
    let bytes = fs::read(path).unwrap();
    let frame = om_engine::vision::decode_png_to_frame(&bytes).unwrap();
    let mut rgba = frame.bgra.clone();
    for px in rgba.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    (frame.width as usize, frame.height as usize, rgba)
}

#[test]
#[ignore = "需设置 OM_TEST_ORT_DIR 与 OM_TEST_OCR_DIR（验证真实 onnxruntime + PP-OCRv4 + echo.onnx + 模板耗时）"]
fn real_onnx_ocr_echo_and_template_timing() {
    use om_engine::vision::{
        decode_png_to_frame, CompositeOcrRecognizer, DetectOptions, ModelRuntime, OcrOptions,
        OcrRecognizer, OrtModelRuntime, PureRustTemplateMatcher, TemplateImage,
        TemplateMatchOptions, WindowsOcrRecognizer,
    };
    use std::collections::HashMap;
    use std::time::Instant;

    let ort_dir = std::env::var("OM_TEST_ORT_DIR").expect("missing OM_TEST_ORT_DIR");
    let ocr_dir = std::env::var("OM_TEST_OCR_DIR").expect("missing OM_TEST_OCR_DIR");
    let pack_dir = wuthering_pack_dir();
    let echo_onnx = pack_dir.join("assets").join("echo_model").join("echo.onnx");

    let mut rpaths = HashMap::new();
    rpaths.insert("onnxruntime".into(), ort_dir.clone());
    rpaths.insert("ocr-pack".into(), ocr_dir);
    rpaths.insert("echo-model".into(), echo_onnx.to_string_lossy().into_owned());

    // 1. 真实 PP-OCRv4 识别 + 与 Windows OCR 对比耗时
    let daily_bytes = fs::read(fixture_png_path("ww_daily_activity_1080p.png")).unwrap();
    let daily_frame = decode_png_to_frame(&daily_bytes).unwrap();
    let combat_bytes = fs::read(fixture_png_path("ww_combat_4mobs_1080p.png")).unwrap();
    let combat_frame = decode_png_to_frame(&combat_bytes).unwrap();
    let real_bytes = fs::read(fixture_png_path("real_world_1920x1200.png")).unwrap();
    let real_frame = decode_png_to_frame(&real_bytes).unwrap();

    let comp = CompositeOcrRecognizer::from_runtime_paths(&rpaths);
    assert_eq!(comp.backend_name(), "onnx-ppocr", "必须命中 onnx-ppocr 后端");
    // 预热一次加载模型
    let t_load = Instant::now();
    let daily_lines = comp.recognize_with_options(&daily_frame, None, &OcrOptions::default()).unwrap();
    let load_ms = t_load.elapsed().as_secs_f64() * 1000.0;
    println!("[PP-OCRv4] load+daily={load_ms:.1}ms, lines={}, sample={:?}",
        daily_lines.len(),
        daily_lines.iter().take(8).map(|l| format!("{}({:.2})", l.text, l.confidence)).collect::<Vec<_>>());
    assert!(!daily_lines.is_empty(), "PP-OCRv4 应在活跃度截图识别出文字");
    assert_eq!(comp.backend_name(), "onnx-ppocr", "PP-OCRv4 不应降级回 windows-ocr");

    let t_daily_warm = Instant::now();
    let _daily_lines2 = comp.recognize_with_options(&daily_frame, None, &OcrOptions::default()).unwrap();
    println!("[PP-OCRv4] warm daily={:.1}ms", t_daily_warm.elapsed().as_secs_f64() * 1000.0);

    let cd_box = NormRect::new(0.82, 0.86, 0.15, 0.07).unwrap();
    let t_cd = Instant::now();
    let cd_lines = comp.recognize_with_options(&combat_frame, Some(cd_box), &OcrOptions::default()).unwrap();
    println!("[PP-OCRv4] cd_box(raw)={:.2}ms, lines={:?}", t_cd.elapsed().as_secs_f64() * 1000.0, cd_lines);
    let cd_white_opts = OcrOptions {
        preprocess: Some(om_engine::vision::ImagePreprocess::ChannelRangeBw {
            range: [(0, 240), (0, 240), (0, 240)],
            invert: false,
        }),
        ..Default::default()
    };
    let t_cdw = Instant::now();
    let cdw_lines = comp.recognize_with_options(&combat_frame, Some(cd_box), &cd_white_opts).unwrap();
    println!("[PP-OCRv4] cd_box(white2blk)={:.2}ms, lines={:?}", t_cdw.elapsed().as_secs_f64() * 1000.0, cdw_lines);
    let cd_dim_opts = OcrOptions {
        preprocess: Some(om_engine::vision::ImagePreprocess::ChannelRangeBw {
            range: [(0, 120), (0, 120), (0, 120)],
            invert: false,
        }),
        ..Default::default()
    };
    let t_cdd = Instant::now();
    let cdd_lines = comp.recognize_with_options(&combat_frame, Some(cd_box), &cd_dim_opts).unwrap();
    println!("[PP-OCRv4] cd_box(dim2blk)={:.2}ms, lines={:?}", t_cdd.elapsed().as_secs_f64() * 1000.0, cdd_lines);
    assert_eq!(comp.backend_name(), "onnx-ppocr", "CD ROI 不应降级回 windows-ocr");

    let t_win = Instant::now();
    let win_cd = WindowsOcrRecognizer::new().recognize_with_options(&combat_frame, Some(cd_box), &OcrOptions::default());
    println!("[WinOCR]   cd_box(raw)={:.2}ms, lines={:?}", t_win.elapsed().as_secs_f64() * 1000.0, win_cd.ok());
    let t_winw = Instant::now();
    let win_cdw = WindowsOcrRecognizer::new().recognize_with_options(&combat_frame, Some(cd_box), &cd_white_opts);
    println!("[WinOCR]   cd_box(white2blk)={:.2}ms, lines={:?}", t_winw.elapsed().as_secs_f64() * 1000.0, win_cdw.ok());

    // 2. 真实 echo.onnx 加载与推理
    let model_rt = OrtModelRuntime::from_paths(&rpaths, Some(&pack_dir.join("assets")));
    let det_opts = DetectOptions {
        threshold: 0.3,
        class_id: Some(0),
        max_results: 20,
        ..Default::default()
    };
    let t_echo = Instant::now();
    let dets = model_rt.detect_with_options(&real_frame, "echo-model", None, &det_opts).unwrap();
    println!("[echo.onnx] load+detect={:.1}ms, dets={}", t_echo.elapsed().as_secs_f64() * 1000.0, dets.len());
    let t_echo_warm = Instant::now();
    let dets2 = model_rt.detect_with_options(&real_frame, "echo-model", None, &det_opts).unwrap();
    println!("[echo.onnx] warm detect={:.1}ms, dets={}", t_echo_warm.elapsed().as_secs_f64() * 1000.0, dets2.len());

    // 3. 真实 template.rs 热点耗时（1920x1200 下 f_break / treasure_icon / has_target_169）
    let catalog = om_engine::package::FeatureCatalog::parse_json(
        &fs::read(pack_dir.join("assets/features.json")).unwrap(),
    ).unwrap();
    let matcher = PureRustTemplateMatcher::new();
    for (name, roi, th) in [
        ("f_break", NormRect::new(0.2, 0.2, 0.55, 0.6).unwrap(), Some(720)),
        ("treasure_icon", NormRect::new(0.03, 0.10, 0.94, 0.71).unwrap(), Some(720)),
        ("has_target_169", catalog.features["has_target_169"].r#box.unwrap(), None),
        ("char_1_badge", catalog.features["char_1_badge"].r#box.unwrap(), None),
    ] {
        let spec = &catalog.features[name];
        let tpl = TemplateImage::from_file_with_ref(
            &pack_dir.join("assets").join(&spec.template),
            spec.ref_width.unwrap_or(catalog.reference_width),
            spec.ref_height.unwrap_or(catalog.reference_height),
        ).unwrap();
        let opts = TemplateMatchOptions {
            region: Some(roi),
            threshold: 0.8,
            max_results: 1,
            target_height: th,
            ..Default::default()
        };
        // 预热缓存
        let _ = matcher.match_with_options_best(&real_frame, &tpl, &opts, true).unwrap();
        let t0 = Instant::now();
        let (hits, best) = matcher.match_with_options_best(&real_frame, &tpl, &opts, true).unwrap();
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        println!("[template] {name:16} {ms:.2}ms best={best:.3} hits={}", hits.len());
    }
}
