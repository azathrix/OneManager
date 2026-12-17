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

fn bulk_frame(caption: &str) -> Vec<Line> {
    vec![
        line("邮件", 0.13, 0.08),
        line("邮件列表", 0.18, 0.18),
        line(caption, 0.78, 0.9),
    ]
}

#[test]
fn bulk_mail_is_opt_in_and_never_substituted_for_a_specific_subject() {
    let task = Benefits::ClaimAllMail {
        sample_interval_ms: 700,
    };
    let io = Screens::default();
    io.twice(bulk_frame("一键领取"), false);
    assert!(mail(SUBJECT).run(&io).is_err());
    assert!(io.actions.borrow().is_empty());
    io.twice(bulk_frame("一键领取"), false);
    io.twice(bulk_frame("附件已全部领取"), false);
    io.twice(world_frame(), false);
    assert_eq!(task.outcome(&io).0, StepStatus::Success);
    io.twice(bulk_frame("暂无可领取附件"), false);
    io.twice(world_frame(), false);
    assert_eq!(task.outcome(&io).0, StepStatus::Skipped);
    assert_eq!(*io.actions.borrow(), ["click 0.78 0.9", "key 27", "key 27"]);
    for screen in [
        mail_frame(SUBJECT, "领取附件"),
        bulk_frame("删除全部"),
        bulk_frame("确认领取"),
    ] {
        let io = Screens::default();
        io.twice(screen, false);
        assert_eq!(task.outcome(&io).0, StepStatus::Failed);
        assert!(io.actions.borrow().is_empty());
    }
}

fn world_frame() -> Vec<Line> {
    vec![
        line("UID", 0.9, 0.96),
        line("Lv.90", 0.4, 0.87),
        line("12000/12000", 0.5, 0.94),
    ]
}

fn terminal_frame(entry: &str) -> Vec<Line> {
    vec![
        line("终端", 0.12, 0.09),
        line("设置", 0.89, 0.91),
        line(entry, 0.74, 0.39),
    ]
}

fn pass_frame(scope: &str, action: &str) -> Vec<Line> {
    vec![
        line("先约电台", 0.13, 0.10),
        line(scope, 0.38, 0.32),
        line(action, 0.76, 0.86),
    ]
}

fn month_frame(action: &str) -> Vec<Line> {
    vec![
        line("月相观测卡", 0.49, 0.16),
        line("今日奖励", 0.49, 0.37),
        line("月相观测卡生效中", 0.49, 0.51),
        line(action, 0.49, 0.85),
    ]
}

fn reward_receipt() -> Vec<Line> {
    vec![
        line("获得奖励", 0.5, 0.21),
        line("点击空白处关闭", 0.50, 0.82),
    ]
}

#[test]
fn verified_reward_receipts_close_once_before_checking_each_source_again() {
    for (task, offer, taken, first_input) in [
        (
            mail(SUBJECT),
            mail_frame(SUBJECT, "领取附件"),
            mail_frame(SUBJECT, "附件已领取"),
            "click 0.82 0.87",
        ),
        (
            Benefits::ClaimAllMail {
                sample_interval_ms: 300,
            },
            bulk_frame("一键领取"),
            bulk_frame("附件已全部领取"),
            "click 0.78 0.9",
        ),
        (
            Benefits::ClaimMonthlyCard {
                card_start_hour: 0,
                card_end_hour: 0,
                sample_interval_ms: 300,
            },
            month_frame("领取今日奖励"),
            month_frame("今日奖励已领取"),
            "click 0.49 0.85",
        ),
        (
            Benefits::ClaimBattlePass {
                sample_interval_ms: 300,
            },
            pass_frame("基础奖励", "领取基础奖励"),
            pass_frame("基础奖励", "基础奖励已领取"),
            "click 0.76 0.86",
        ),
    ] {
        let io = Screens::default();
        io.twice(offer, false);
        io.twice(reward_receipt(), false);
        io.twice(taken, false);
        io.twice(world_frame(), false);
        assert_eq!(task.outcome(&io).0, StepStatus::Success);
        assert_eq!(
            *io.actions.borrow(),
            [first_input, "click 0.5 0.82", "key 27"]
        );
    }
}

#[test]
fn receipt_is_never_dismissed_without_own_claim_or_in_a_transaction() {
    let io = Screens::default();
    io.twice(reward_receipt(), false);
    assert_eq!(mail(SUBJECT).outcome(&io).0, StepStatus::Failed);
    assert!(io.actions.borrow().is_empty());

    for (offer, extra) in [
        ("获得奖励", "支付费用"),
        ("获得奖励", "确认"),
        ("获得奖励", "领取失败"),
        ("奖励预览", "今日可领取"),
        ("未知提示", "点击继续"),
    ] {
        let io = Screens::default();
        io.twice(mail_frame(SUBJECT, "领取附件"), false);
        let mut receipt = reward_receipt();
        receipt[0].text = offer.into();
        receipt.push(line(extra, 0.52, 0.60));
        io.twice(receipt, false);
        assert_eq!(mail(SUBJECT).outcome(&io).0, StepStatus::Unknown);
        assert_eq!(*io.actions.borrow(), ["click 0.82 0.87"]);
    }
}

#[test]
fn generic_receipt_alone_never_verifies_the_target_or_allows_a_second_close() {
    for next in [
        mail_frame("另外的邮件", "附件已领取"),
        mail_frame(SUBJECT, "领取附件"),
        world_frame(),
        reward_receipt(),
    ] {
        let io = Screens::default();
        io.twice(mail_frame(SUBJECT, "领取附件"), false);
        io.twice(reward_receipt(), false);
        for _ in 0..3 {
            io.twice(next.clone(), false);
        }
        assert_eq!(mail(SUBJECT).outcome(&io).0, StepStatus::Unknown);
        assert_eq!(*io.actions.borrow(), ["click 0.82 0.87", "click 0.5 0.82"]);
    }
}

#[test]
fn rewards_handoff_from_guide_and_report_unverified_return_separately() {
    let io = Screens::default();
    io.twice(daily_frame("1/1"), false);
    io.twice(world_frame(), false);
    io.twice(terminal_frame("邮件"), false);
    io.twice(mail_frame(SUBJECT, "领取附件"), false);
    io.twice(mail_frame(SUBJECT, "附件已领取"), false);
    let mut prompt = terminal_frame("邮件");
    prompt.push(line("取消", 0.5, 0.55));
    io.twice(prompt, false);

    let (status, summary) = mail(SUBJECT).outcome(&io);
    assert_eq!(status, StepStatus::Unknown);
    assert!(summary.contains("已核实领取成功") && summary.contains("未核实返回"));
    assert_eq!(
        *io.actions.borrow(),
        [
            "key 27",
            "key 27",
            "click 0.74 0.39",
            "click 0.82 0.87",
            "key 27"
        ]
    );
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
    io.twice(world_frame(), false);
    assert!(mail(SUBJECT).run(&io).unwrap().contains("已核实"));
    assert_eq!(*io.actions.borrow(), ["click 0.82 0.87", "key 27"]);

    for (label, status) in [("已领取", "已领取"), ("无附件", "无可领取项")] {
        let io = Screens::default();
        io.twice(mail_frame(SUBJECT, label), false);
        io.twice(world_frame(), false);
        assert!(mail(SUBJECT).run(&io).unwrap().contains(status));
        assert_eq!(*io.actions.borrow(), ["key 27"]);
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
fn outcomes_distinguish_skipped_success_failed_and_unverified_inputs() {
    let task = mail(SUBJECT);
    for label in ["附件已领取", "无附件"] {
        let io = Screens::default();
        io.twice(mail_frame(SUBJECT, label), false);
        io.twice(world_frame(), false);
        assert_eq!(task.outcome(&io).0, StepStatus::Skipped);
        assert_eq!(*io.actions.borrow(), ["key 27"]);
    }

    let io = Screens::default();
    io.twice(mail_frame(SUBJECT, "一键领取"), false);
    assert_eq!(task.outcome(&io).0, StepStatus::Failed);
    assert!(io.actions.borrow().is_empty());

    let io = Screens::default();
    io.twice(mail_frame(SUBJECT, "领取附件"), false);
    io.twice(mail_frame(SUBJECT, "附件已领取"), false);
    io.twice(world_frame(), false);
    assert_eq!(task.outcome(&io).0, StepStatus::Success);
    assert_eq!(*io.actions.borrow(), ["click 0.82 0.87", "key 27"]);

    let io = Screens::default();
    io.twice(mail_frame(SUBJECT, "领取附件"), false);
    for _ in 0..3 {
        io.twice(mail_frame(SUBJECT, "领取附件"), false);
    }
    assert_eq!(task.outcome(&io).0, StepStatus::Unknown);
    assert_eq!(*io.actions.borrow(), ["click 0.82 0.87"]);

    let io = Screens::default();
    for _ in 0..4 {
        io.twice(world_frame(), false);
    }
    assert_eq!(task.outcome(&io).0, StepStatus::Unknown);
    assert_eq!(*io.actions.borrow(), ["key 27"]);
}

#[test]
fn mail_can_open_from_world_choose_exact_list_item_and_wait_for_receipt() {
    let io = Screens::default();
    let mail_list = vec![
        line("邮件", 0.13, 0.08),
        line(SUBJECT, 0.22, 0.38),
        line("周年奖励补发", 0.22, 0.50),
        line("另外的邮件", 0.67, 0.23),
        line("领取附件", 0.82, 0.87),
    ];
    io.twice(world_frame(), false);
    io.twice(world_frame(), false);
    io.twice(terminal_frame("邮件"), false);
    io.twice(vec![], false);
    io.twice(mail_list.clone(), false);
    io.twice(mail_list, false);
    io.twice(mail_frame(SUBJECT, "领取附件"), false);
    io.twice(mail_frame(SUBJECT, "领取附件"), false);
    let receipt = mail_frame(SUBJECT, "附件已领取");
    let mut animation = receipt.clone();
    animation.push(line("获得奖励", 0.5, 0.4));
    io.twice(animation, false);
    io.twice(receipt.clone(), false);
    io.twice(terminal_frame("邮件"), false);
    io.twice(world_frame(), false);
    let name = mail(SUBJECT);
    assert!(name.run(&io).unwrap().contains("已核实领取成功"));
    let actions = [
        "key 27",
        "click 0.74 0.39",
        "click 0.22 0.38",
        "click 0.82 0.87",
        "key 27",
        "key 27",
    ];
    assert_eq!(*io.actions.borrow(), actions);

    io.twice(receipt, false);
    io.twice(world_frame(), false);
    assert!(name.run(&io).unwrap().contains("已领取"));
    assert_eq!(
        *io.actions.borrow(),
        [actions.as_slice(), &["key 27"]].concat()
    );
}

#[test]
fn mail_duplicates_and_ambiguous_terminal_entries_stop_before_clicking() {
    let io = Screens::default();
    let mut dup = mail_frame(SUBJECT, "领取附件");
    dup.extend([line(SUBJECT, 0.22, 0.38), line(SUBJECT, 0.22, 0.50)]);
    io.twice(dup, false);
    assert!(mail(SUBJECT).run(&io).is_err());
    assert!(io.actions.borrow().is_empty());

    let io = Screens::default();
    let mut dup = terminal_frame("邮件");
    dup.push(line("邮箱", 0.79, 0.68));
    io.twice(dup, false);
    assert!(mail(SUBJECT).run(&io).is_err());
    assert!(io.actions.borrow().is_empty());
}

#[test]
fn monthly_and_pass_require_distinct_free_claim_scope() {
    let card = Benefits::ClaimMonthlyCard {
        card_start_hour: 0,
        card_end_hour: 0,
        sample_interval_ms: 300,
    };
    let io = Screens::default();
    io.twice(month_frame("领取今日奖励"), false);
    io.twice(month_frame("今日奖励已领取"), false);
    io.twice(world_frame(), false);
    assert!(card.run(&io).unwrap().contains("已核实"));
    assert_eq!(*io.actions.borrow(), ["click 0.49 0.85", "key 27"]);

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
    let io = Screens::default();
    io.twice(pass_frame("基础奖励", "领取基础奖励"), false);
    io.twice(pass_frame("基础奖励", "基础奖励已领取"), false);
    io.twice(world_frame(), false);
    assert!(pass.run(&io).unwrap().contains("已核实"));
    assert_eq!(*io.actions.borrow(), ["click 0.76 0.86", "key 27"]);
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

#[test]
fn card_and_pass_open_only_verified_entries_and_keep_free_scope() {
    let card = Benefits::ClaimMonthlyCard {
        card_start_hour: 0,
        card_end_hour: 0,
        sample_interval_ms: 300,
    };
    let io = Screens::default();
    io.twice(terminal_frame("月相观测卡"), false);
    io.twice(month_frame("领取今日奖励"), false);
    io.twice(month_frame("今日奖励已领取"), false);
    io.twice(world_frame(), false);
    assert!(card.run(&io).unwrap().contains("已核实领取成功"));
    assert_eq!(
        *io.actions.borrow(),
        ["click 0.74 0.39", "click 0.49 0.85", "key 27"]
    );

    let io = Screens::default();
    io.twice(terminal_frame("商城"), false);
    assert!(card.run(&io).is_err());
    assert!(io.actions.borrow().is_empty());

    let pass = Benefits::ClaimBattlePass {
        sample_interval_ms: 300,
    };
    let io = Screens::default();
    io.twice(terminal_frame("先约电台"), false);
    io.twice(
        vec![line("先约电台", 0.13, 0.10), line("电台奖励", 0.42, 0.18)],
        false,
    );
    io.twice(pass_frame("基础奖励", "领取基础奖励"), false);
    io.twice(pass_frame("基础奖励", "基础奖励已领取"), false);
    io.twice(world_frame(), false);
    assert!(pass.run(&io).unwrap().contains("已核实领取成功"));
    assert_eq!(
        *io.actions.borrow(),
        [
            "click 0.74 0.39",
            "click 0.42 0.18",
            "click 0.76 0.86",
            "key 27"
        ]
    );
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

#[test]
fn echo_box_from_world_verifies_use_receipt_and_skips_completed_daily() {
    let io = Screens::default();
    io.twice(world_frame(), false);
    io.twice(
        vec![line("索拉指南", 0.09, 0.04), line("活跃度", 0.17, 0.13)],
        false,
    );
    io.twice(daily_frame("0/1"), false);
    io.twice(world_frame(), false);
    let before = bag_frame("持有数量：1", "使用数量：1");
    io.twice(before.clone(), false);
    io.twice(before, false);
    io.twice(
        vec![
            line("背包", 0.13, 0.07),
            line(&format!("已使用{BOX}×1"), 0.76, 0.57),
        ],
        false,
    );
    assert!(echo().run(&io).unwrap().contains("已核实使用 1 个"));
    let actions = [
        "key 113",
        "click 0.17 0.13",
        "key 27",
        "key 66",
        "click 0.82 0.91",
    ];
    assert_eq!(*io.actions.borrow(), actions);
    io.twice(daily_frame("1/1"), false);
    assert!(echo().run(&io).unwrap().contains("已完成"));
    assert_eq!(*io.actions.borrow(), actions);
}

#[test]
fn echo_outcome_skips_completed_daily_and_marks_uncertain_usage() {
    let io = Screens::default();
    io.twice(daily_frame("1/1"), false);
    assert_eq!(echo().outcome(&io).0, StepStatus::Skipped);
    assert!(io.actions.borrow().is_empty());

    let io = Screens::default();
    echo_world(&io);
    io.twice(bag_frame("持有数量：1", "使用数量：1"), false);
    let mut after = bag_frame("持有数量：1", "使用数量：1");
    after.push(line("确定", 0.62, 0.68));
    io.twice(after, false);
    assert_eq!(echo().outcome(&io).0, StepStatus::Unknown);
    assert_eq!(
        *io.actions.borrow(),
        ["key 27", "key 66", "click 0.82 0.91"]
    );
}

#[test]
fn close_only_terminal_and_verified_finished_views() {
    for lines in [
        terminal_frame("邮件"),
        mail_frame(SUBJECT, "附件已领取"),
        mail_frame(SUBJECT, "无附件"),
        month_frame("今日奖励已领取"),
        pass_frame("基础奖励", "基础奖励已领取"),
        vec![
            line("背包", 0.13, 0.07),
            line(&format!("已使用{BOX}×1"), 0.76, 0.57),
        ],
    ] {
        assert!(can_close(&lines));
        let mut modal = lines;
        modal.push(line("确认", 0.50, 0.63));
        assert!(!can_close(&modal));
    }
    for lines in [
        world_frame(),
        mail_frame(SUBJECT, "领取附件"),
        pass_frame("高级电台", "基础奖励已领取"),
        pass_frame("基础奖励", "领取基础奖励"),
        month_frame("领取今日奖励"),
        bag_frame("持有数量：1", "使用数量：1"),
    ] {
        assert!(!can_close(&lines));
    }
}
