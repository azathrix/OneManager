use super::*;
use std::cell::RefCell;
use std::collections::VecDeque;

#[test]
fn disabled_rows_do_not_run_or_bypass_parameter_checks() {
    let mut config = json!({"gamePath":"","tasks":[
        {"id":"off","enabled":false,"taskId":"open-errands","params":{"sampleIntervalMs":700}},
        {"id":"on","taskId":"check-window","params":{"sampleIntervalMs":700,"requireHandbook":false}}
    ]});
    let (_, steps) = parse(&config).unwrap();
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].0, "on");
    assert!(!needs_handbook(&steps));
    config["tasks"][0]["enabled"] = json!(true);
    assert!(needs_handbook(&parse(&config).unwrap().1));
    config["tasks"][0]["enabled"] = json!(false);
    config["tasks"][1]["enabled"] = json!(false);
    assert!(parse(&config).is_err());
    config["tasks"][1]["enabled"] = json!(true);
    config["tasks"][0]["params"]["sampleIntervalMs"] = json!(1);
    assert!(parse(&config).is_err());
}

#[derive(Default)]
struct Mock {
    frames: RefCell<VecDeque<Vec<Line>>>,
    clicks: RefCell<Vec<Point>>,
    handbook_keys: std::cell::Cell<usize>,
    cancel_on_wait: bool,
}
impl Screen for Mock {
    fn read(&self) -> Result<Vec<Line>, String> {
        self.frames
            .borrow_mut()
            .pop_front()
            .ok_or("画面中断".into())
    }
    fn click(&self, p: Point) -> Result<(), String> {
        self.clicks.borrow_mut().push(p);
        Ok(())
    }
    fn open_handbook(&self) -> Result<(), String> {
        self.handbook_keys.set(self.handbook_keys.get() + 1);
        Ok(())
    }
    fn wait(&self, _: u64) -> Result<(), String> {
        if self.cancel_on_wait {
            return Err("任务已取消".into());
        }
        Ok(())
    }
}
impl Mock {
    fn twice(&self, lines: Vec<Line>) {
        self.frames.borrow_mut().extend([lines.clone(), lines]);
    }
}
fn line(s: &str, x: f32, y: f32) -> Line {
    Line {
        text: s.into(),
        x,
        y,
        width: 0.08,
        height: 0.03,
    }
}
fn book() -> Vec<Line> {
    vec![
        line("目标", 0.43, 0.16),
        line("日常", 0.55, 0.16),
        line("作战", 0.65, 0.16),
    ]
}
fn daily() -> Vec<Line> {
    let mut v = book();
    v.push(line("今日最大活跃度", 0.28, 0.27));
    v
}
fn claim() -> Action {
    Action::ClaimEngagement {
        sample_interval_ms: 700,
    }
}
#[test]
fn handbook_navigation_then_verified_reward() {
    let io = Mock::default();
    io.twice(book());
    io.twice(daily());
    let open = Action::OpenErrands {
        sample_interval_ms: 500,
    };
    assert_eq!(execute(&io, &open).unwrap().0, StepStatus::Success);
    io.twice(daily());
    assert_eq!(execute(&io, &open).unwrap().0, StepStatus::Skipped);
    io.twice(daily());
    io.twice(vec![line("获得奖励", 0.5, 0.3), line("确认", 0.51, 0.67)]);
    assert_eq!(execute(&io, &claim()).unwrap().0, StepStatus::Success);
    assert_eq!(
        *io.clicks.borrow(),
        [(0.55, 0.16), (0.28, 0.27), (0.51, 0.67)]
    );
}
#[test]
fn preview_is_not_a_claim_and_missing_receipts_are_never_replayed() {
    for (result, status) in [
        (vec![line("奖励预览", 0.3, 0.22)], StepStatus::Skipped),
        (
            vec![line("奖励预览", 0.3, 0.22), line("获得奖励", 0.5, 0.3)],
            StepStatus::Unknown,
        ),
        (vec![line("确认", 0.51, 0.67)], StepStatus::Unknown),
        (
            vec![
                line("购买", 0.5, 0.4),
                line("获得奖励", 0.5, 0.3),
                line("确认", 0.51, 0.67),
            ],
            StepStatus::Unknown,
        ),
    ] {
        let io = Mock::default();
        io.twice(daily());
        io.twice(result);
        assert_eq!(execute(&io, &claim()).unwrap().0, status);
        assert_eq!(io.clicks.borrow().len(), 1)
    }
}
#[test]
fn handbook_errands_are_not_transactions_and_preview_replay_is_read_only() {
    let io = Mock::default();
    let mut scene = daily();
    scene.extend([
        line("登录游戏", 0.74, 0.43),
        line("消耗60点电量", 0.72, 0.59),
    ]);
    io.twice(scene.clone());
    scene.push(line("奖励预览", 0.3, 0.22));
    io.twice(scene.clone());
    io.twice(scene);
    for _ in 0..2 {
        assert_eq!(execute(&io, &claim()).unwrap().0, StepStatus::Skipped);
    }
    assert_eq!(io.clicks.borrow().len(), 1);
}
#[test]
fn no_input_for_ambiguous_wrong_or_blocked_pages() {
    for extra in ["确认", "今日最大活跃度", "登录", "使用道具"] {
        let io = Mock::default();
        let mut scene = daily();
        scene.push(line(extra, 0.27, 0.26));
        io.twice(scene);
        assert!(execute(&io, &claim()).is_err());
        assert!(io.clicks.borrow().is_empty());
    }
    let io = Mock::default();
    io.twice(book());
    assert_eq!(
        execute(
            &io,
            &Action::CheckWindow {
                sample_interval_ms: 700,
                require_handbook: true
            }
        )
        .unwrap()
        .0,
        StepStatus::Success
    );
    io.frames.borrow_mut().extend([book(), daily()]);
    assert!(execute(&io, &claim()).is_err());
    assert!(io.clicks.borrow().is_empty());
}
#[test]
fn strict_manifest_and_task_boundaries() {
    PLUGIN
        .describe(PLUGIN.manifest, (PLUGIN.defaults)())
        .unwrap();
    let row = json!({"id":"a","taskId":"claim-engagement","params":{"sampleIntervalMs":700}});
    assert!(parse(&json!({"gamePath":"","tasks":[row,row]})).is_err());
    for bad in [
        json!({"sampleIntervalMs":299}),
        json!({"sampleIntervalMs":700,"command":"test"}),
    ] {
        assert!(parse_action("claim-engagement", &bad).is_err())
    }
    assert!(parse_action("claim-daily", &json!({"sampleIntervalMs":700})).is_err());
    let (tx, _) = std::sync::mpsc::channel();
    let result = run(
        &json!({"gamePath":"invalid","tasks":[row]}),
        Arc::new(AtomicBool::new(true)),
        tx,
        true,
    );
    assert!(!result.success && !result.retryable && result.message.contains("取消"));
}

fn entry() -> Vec<Line> {
    vec![line("点击进入游戏", 0.5, 0.88)]
}

fn street() -> Vec<Line> {
    vec![line("星期一", 0.12, 0.06), line("F2", 0.81, 0.10)]
}

#[test]
fn preparation_crosses_login_and_loading_without_replaying_unchanged_input() {
    let io = Mock::default();
    io.twice(entry());
    io.twice(entry());
    io.twice(vec![line("加载配置数据中", 0.5, 0.88)]);
    io.twice(entry());
    io.twice(entry());
    io.twice(vec![line("登录游戏服务器中", 0.5, 0.88)]);
    io.twice(Vec::new());
    io.twice(street());
    io.twice(street());
    io.twice(book());
    startup::prepare(&io, true, true, |_| {}).unwrap();
    assert_eq!(*io.clicks.borrow(), [(0.5, 0.88), (0.5, 0.88)]);
    assert_eq!(io.handbook_keys.get(), 1);
}

#[test]
fn preparation_reuses_open_handbook_and_connect_only_can_open_it_from_street() {
    let io = Mock::default();
    io.twice(book());
    startup::prepare(&io, false, false, |_| {}).unwrap();
    assert!(io.clicks.borrow().is_empty());
    assert_eq!(io.handbook_keys.get(), 0);

    let io = Mock::default();
    io.twice(street());
    io.twice(daily());
    startup::prepare(&io, false, false, |_| {}).unwrap();
    assert!(io.clicks.borrow().is_empty());
    assert_eq!(io.handbook_keys.get(), 1);

    let io = Mock::default();
    io.twice(entry());
    assert!(startup::prepare(&io, false, false, |_| {})
        .unwrap_err()
        .contains("登录入口"));
    assert!(io.clicks.borrow().is_empty());
    assert_eq!(io.handbook_keys.get(), 0);
}

#[test]
fn preparation_stops_on_one_frame_of_a_sensitive_prompt_even_with_entry_in_both() {
    for (prompt, reason) in [
        ("验证码", "安全验证"),
        ("用户协议", "协议"),
        ("购买月卡", "付费"),
        ("账号密码", "账号"),
        ("游戏数据已更新", "更新"),
    ] {
        let io = Mock::default();
        let mut modal = entry();
        modal.push(line(prompt, 0.5, 0.4));
        io.frames.borrow_mut().extend([entry(), modal]);
        assert!(startup::prepare(&io, true, true, |_| {})
            .unwrap_err()
            .contains(reason));
        assert!(io.clicks.borrow().is_empty());
        assert_eq!(io.handbook_keys.get(), 0);
    }
}

#[test]
fn preparation_rejects_unstable_evidence_and_honors_cancellation_and_timeout() {
    let io = Mock::default();
    io.frames.borrow_mut().extend([entry(), street()]);
    io.twice(vec![line("点击进入游戏", 0.50, 0.58)]);
    io.twice(vec![line("星期一", 0.12, 0.06)]);
    io.twice(book());
    startup::prepare(&io, true, true, |_| {}).unwrap();
    assert!(io.clicks.borrow().is_empty());
    assert_eq!(io.handbook_keys.get(), 0);

    let io = Mock {
        cancel_on_wait: true,
        ..Default::default()
    };
    io.twice(entry());
    assert_eq!(
        startup::prepare(&io, true, true, |_| {}).unwrap_err(),
        "任务已取消"
    );
    assert!(io.clicks.borrow().is_empty());

    let io = Mock::default();
    io.twice(entry());
    assert!(
        startup::prepare_until(&io, true, std::time::Instant::now(), |_| {})
            .unwrap_err()
            .contains("超时")
    );
    assert!(io.clicks.borrow().is_empty());
}
