use super::super::{fixtures::Screens, tests::line};
use super::*;
use serde_json::json;

const BOX: &str = "每日声骸箱";
const SUBJECT: &str = "周年奖励";

fn mail(subject: &str) -> Benefits {
    Benefits::ClaimMail {
        sample_interval_ms: 300,
        mail_subject: subject.into(),
    }
}

fn echo() -> Benefits {
    Benefits::UseDailyEchoBox {
        sample_interval_ms: 300,
        box_name: BOX.into(),
    }
}

fn mail_frame(subject: &str, action: &str) -> Vec<Line> {
    vec![
        line("邮件", 0.13, 0.08),
        line(subject, 0.67, 0.23),
        line(action, 0.82, 0.87),
    ]
}

#[test]
fn accepts_only_supported_parameters_and_exact_target_names() {
    let build = |task_id: &str, params| {
        serde_json::from_value::<Benefits>(json!({ "taskId": task_id, "params": params }))
    };
    for id in ["claim-monthly-card", "claim-battle-pass"] {
        assert!(build(id, json!({ "sampleIntervalMs": 700 }))
            .unwrap()
            .validate()
            .is_ok());
        assert!(build(id, json!({ "sampleIntervalMs": 299 }))
            .unwrap()
            .validate()
            .is_err());
        assert!(build(id, json!({ "sampleIntervalMs": 3001 }))
            .unwrap()
            .validate()
            .is_err());
        assert!(build(id, json!({ "sampleIntervalMs": 700, "extra": false })).is_err());
    }
    for subject in ["", "   ", "季度\n邮件", &"邮件".repeat(41)] {
        assert!(mail(subject).validate().is_err());
    }
    assert_eq!(
        build(
            "claim-mail",
            json!({ "sampleIntervalMs": 300, "mailSubject": SUBJECT })
        )
        .unwrap(),
        mail(SUBJECT)
    );
    assert_eq!(
        build(
            "use-daily-echo-box",
            json!({ "sampleIntervalMs": 300, "boxName": BOX })
        )
        .unwrap(),
        echo()
    );
    assert!(build(
        "use-daily-echo-box",
        json!({ "sampleIntervalMs": 300, "boxName": "其他消耗品" })
    )
    .unwrap()
    .validate()
    .is_err());
}

#[test]
fn mail_claim_is_scoped_to_the_exact_open_message_and_checks_result() {
    let io = Screens::default();
    io.twice(mail_frame(SUBJECT, "领取附件"), false);
    io.twice(mail_frame(SUBJECT, "附件已领取"), false);
    assert!(mail(SUBJECT).run(&io).unwrap().contains("已核实"));
    assert_eq!(*io.actions.borrow(), ["click 0.82 0.87"]);

    for (label, status) in [("已领取", "已领取"), ("无附件", "无可领取项")] {
        let io = Screens::default();
        io.twice(mail_frame(SUBJECT, label), false);
        assert!(mail(SUBJECT).run(&io).unwrap().contains(status));
        assert!(io.actions.borrow().is_empty());
    }
    for (subject, label) in [
        ("周年奖励补发", "领取附件"),
        ("周年 奖励", "领取附件"),
        (SUBJECT, "一键领取"),
        (SUBJECT, "全部领取"),
    ] {
        let io = Screens::default();
        io.twice(mail_frame(subject, label), false);
        assert!(mail(SUBJECT).run(&io).is_err());
        assert!(io.actions.borrow().is_empty());
    }
}

#[test]
fn conflicting_buttons_motion_and_payment_block_claims() {
    let lead = mail_frame(SUBJECT, "领取附件");
    let scenarios = [
        line("购买", 0.54, 0.42),
        line("是否消耗星声", 0.55, 0.42),
        line("确认", 0.51, 0.42),
        line("已领取", 0.76, 0.88),
        line("领取附件", 0.78, 0.94),
    ];
    for extra in scenarios {
        let io = Screens::default();
        let mut next = lead.clone();
        next.push(extra);
        io.frames
            .borrow_mut()
            .extend([(lead.clone(), [false; 5]), (next, [false; 5])]);
        assert!(mail(SUBJECT).run(&io).is_err());
        assert!(io.actions.borrow().is_empty());
    }
    let io = Screens::default();
    let mut moved = lead.clone();
    moved[2].x += 0.021;
    io.frames
        .borrow_mut()
        .extend([(lead, [false; 5]), (moved, [false; 5])]);
    assert!(mail(SUBJECT).run(&io).is_err());
    assert!(io.actions.borrow().is_empty());
}

#[test]
fn unknown_claim_result_does_not_repeat_the_action() {
    for after in [
        mail_frame(SUBJECT, "领取附件"),
        mail_frame("另外的邮件", "已领取"),
        mail_frame(SUBJECT, "确认领取"),
    ] {
        let io = Screens::default();
        io.twice(mail_frame(SUBJECT, "领取附件"), false);
        io.twice(after, false);
        assert!(mail(SUBJECT).run(&io).unwrap_err().contains("未能核实"));
        assert_eq!(*io.actions.borrow(), ["click 0.82 0.87"]);
    }
}

#[test]
fn monthly_and_pass_require_distinct_free_claim_scope() {
    let card = Benefits::ClaimMonthlyCard {
        sample_interval_ms: 300,
    };
    let month_frame = |action| {
        vec![
            line("月相观测卡", 0.49, 0.16),
            line("今日奖励", 0.49, 0.37),
            line("月相观测卡生效中", 0.49, 0.51),
            line(action, 0.49, 0.85),
        ]
    };
    let io = Screens::default();
    io.twice(month_frame("领取今日奖励"), false);
    io.twice(month_frame("今日奖励已领取"), false);
    assert!(card.run(&io).unwrap().contains("已核实"));
    assert_eq!(*io.actions.borrow(), ["click 0.49 0.85"]);

    for label in ["未生效", "开通月卡"] {
        let io = Screens::default();
        let mut frame = month_frame("领取今日奖励");
        frame[2].text = label.into();
        io.twice(frame, false);
        assert!(card.run(&io).is_err());
        assert!(io.actions.borrow().is_empty());
    }

    let pass = Benefits::ClaimBattlePass {
        sample_interval_ms: 300,
    };
    let pass_frame = |scope, action| {
        vec![
            line("先约电台", 0.13, 0.10),
            line(scope, 0.38, 0.32),
            line(action, 0.76, 0.86),
        ]
    };
    let io = Screens::default();
    io.twice(pass_frame("基础奖励", "领取基础奖励"), false);
    io.twice(pass_frame("基础奖励", "基础奖励已领取"), false);
    assert!(pass.run(&io).unwrap().contains("已核实"));
    assert_eq!(*io.actions.borrow(), ["click 0.76 0.86"]);
    for (scope, label) in [
        ("基础奖励", "购买等级"),
        ("高级电台", "领取基础奖励"),
        ("基础奖励", "一键领取"),
    ] {
        let io = Screens::default();
        io.twice(pass_frame(scope, label), false);
        assert!(pass.run(&io).is_err());
        assert!(io.actions.borrow().is_empty());
    }
}

fn daily_frame(progress: &str) -> Vec<Line> {
    let mut daily = super::super::tests::live_layout();
    daily.extend([
        line("获得1个声骸", 0.34, 0.58),
        line(progress, 0.65, 0.58),
        line("消耗180点结晶波片", 0.37, 0.77),
    ]);
    daily
}

fn echo_world(io: &Screens) {
    io.twice(daily_frame("0/1"), false);
    io.twice(
        vec![line("UID", 0.91, 0.96), line("Lv.90", 0.34, 0.89)],
        false,
    );
}

fn bag_frame(owned: &str, quantity: &str) -> Vec<Line> {
    vec![
        line("背包", 0.13, 0.07),
        line(BOX, 0.73, 0.22),
        line(owned, 0.76, 0.61),
        line(quantity, 0.75, 0.82),
        line("使用", 0.82, 0.91),
    ]
}

#[test]
fn echo_box_checks_daily_progress_and_uses_one_verified_item() {
    let io = Screens::default();
    echo_world(&io);
    io.twice(vec![line("背包", 0.13, 0.07), line(BOX, 0.37, 0.39)], false);
    io.twice(bag_frame("持有数量：1", "使用数量：1"), false);
    io.twice(
        vec![
            line("背包", 0.13, 0.07),
            line(&format!("已使用{BOX}×1"), 0.76, 0.57),
        ],
        false,
    );
    assert!(echo().run(&io).unwrap().contains("已核实使用 1 个"));
    assert_eq!(
        *io.actions.borrow(),
        ["key 27", "key 66", "click 0.37 0.39", "click 0.82 0.91"]
    );

    let io = Screens::default();
    io.twice(daily_frame("1/1"), false);
    assert!(echo().run(&io).unwrap().contains("已完成"));
    assert!(io.actions.borrow().is_empty());
}

#[test]
fn echo_box_never_guesses_quantity_or_confirms_a_popup() {
    for frame in [
        bag_frame("持有数量：2", "使用数量：1"),
        bag_frame("持有数量：1", "使用数量：2"),
        bag_frame("持有数量：1", "1"),
        bag_frame("持有数量：1", "确认使用"),
        {
            let mut frame = bag_frame("持有数量：1", "使用数量：1");
            frame.push(line("使用数量：2", 0.74, 0.78));
            frame
        },
    ] {
        let io = Screens::default();
        echo_world(&io);
        io.twice(frame, false);
        assert!(echo().run(&io).is_err());
        assert_eq!(*io.actions.borrow(), ["key 27", "key 66"]);
    }

    let io = Screens::default();
    echo_world(&io);
    io.twice(bag_frame("持有数量：1", "使用数量：1"), false);
    let mut confirm = bag_frame("持有数量：1", "使用数量：1");
    confirm.push(line("确定", 0.62, 0.68));
    io.twice(confirm, false);
    assert!(echo().run(&io).unwrap_err().contains("未能核实"));
    assert_eq!(
        *io.actions.borrow(),
        ["key 27", "key 66", "click 0.82 0.91"]
    );
}
