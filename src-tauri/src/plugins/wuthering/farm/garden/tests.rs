use super::*;
use crate::plugins::wuthering::{
    fixtures::Screens,
    tests::{line, live_layout},
};

fn world_frame() -> Vec<Line> {
    vec![
        line("UID123456789", 0.92, 0.97),
        line("15000/15000", 0.5, 0.94),
    ]
}

fn guide_frame() -> Vec<Line> {
    vec![line("索拉指南", 0.12, 0.05), line("周度游历", 0.34, 0.13)]
}

fn garden_frame(points: u32) -> Vec<Line> {
    vec![
        line("幻梦游园・狂想", 0.21, 0.12),
        line(&format!("{points}/6000"), 0.2, 0.83),
        line("开始游戏", 0.72, 0.9),
        line("领取每周奖励", 0.51, 0.86),
    ]
}

#[test]
fn enters_garden_from_guide_and_exits_at_cap_without_starting_or_claiming() {
    let io = Screens::default();
    let guide = guide_frame();
    let mut daily = live_layout();
    daily.extend(guide.clone());
    daily.push(line("消耗180点结晶波片", 0.43, 0.51));
    let mut weekly = guide.clone();
    weekly.extend([
        line("幻梦游园・狂想", 0.43, 0.74),
        line("前往", 0.92, 0.74),
        line("千道门扉的异想", 0.43, 0.45),
        line("前往", 0.92, 0.45),
    ]);
    let details = vec![line("幻梦游园・狂想", 0.22, 0.1), line("前往", 0.92, 0.74)];
    for frame in [
        world_frame(),
        daily,
        weekly,
        details,
        garden_frame(CAP),
        guide,
        world_frame(),
    ] {
        io.twice(frame, false);
    }
    let (status, message) = run(&io, 2, false, "金色", &Cell::new(false)).unwrap();
    assert_eq!(status, StepStatus::Skipped);
    assert!(message.contains("已返回大世界"));
    assert_eq!(
        *io.actions.borrow(),
        [
            "key 113",
            "click 0.34 0.13",
            "click 0.92 0.74",
            "click 0.92 0.74",
            "key 27",
            "key 27"
        ]
    );
}

#[test]
fn blessing_preference_falls_back_only_to_a_consistently_recognized_card() {
    let cards = vec![
        line("普通祝福", 0.25, 0.45),
        line("紫色祝福", 0.5, 0.45),
        line("另一项祝福", 0.75, 0.45),
    ];
    let pair = Pair(cards.clone().into(), cards.clone().into());
    assert_eq!(blessing_card(&pair, "金色"), Some((0.5, 0.45)));
    assert_eq!(blessing_card(&pair, "第一项"), Some((0.25, 0.45)));

    let mut changed = cards.clone();
    changed[1].text = "另一项紫色祝福".into();
    let pair = Pair(cards.into(), changed.into());
    assert_eq!(blessing_card(&pair, "金色"), None);
}

#[test]
fn opens_and_confirms_blessing_in_the_lobby_before_starting() {
    let io = Screens::default();
    let mut lobby = garden_frame(5700);
    lobby.push(line("选择祝福", 0.5, 0.79));
    let mut picker = vec![
        line("选择祝福", 0.5, 0.18),
        line("紫色祝福", 0.36, 0.61),
        line("确认祝福", 0.81, 0.84),
    ];
    let result = vec![
        line("游园结算", 0.5, 0.19),
        line("周度游历值：6000/6000", 0.45, 0.49),
        line("返回主页", 0.55, 0.8),
    ];
    io.twice(lobby.clone(), false);
    io.twice(picker.clone(), false);
    io.twice(picker.clone(), false);
    picker.push(line("已选择祝福", 0.37, 0.67));
    for frame in [
        picker,
        lobby,
        result.clone(),
        result,
        garden_frame(CAP),
        world_frame(),
    ] {
        io.twice(frame, false);
    }
    assert_eq!(
        run(&io, 2, false, "金色", &Cell::new(false)).unwrap().0,
        StepStatus::Success
    );
    assert_eq!(
        *io.actions.borrow(),
        [
            "click 0.5 0.79",
            "click 0.36 0.61",
            "click 0.81 0.84",
            "click 0.72 0.9",
            "click 0.55 0.8",
            "key 27"
        ]
    );
}

#[test]
fn ambiguous_weekly_receipt_is_uncertain_and_never_clicked_again() {
    let io = Screens::default();
    io.twice(garden_frame(CAP), false);
    for _ in 0..WAIT_LIMIT {
        io.twice(
            vec![line("领取失败", 0.48, 0.18), line("全部领取完毕", 0.5, 0.4)],
            false,
        );
    }
    let pending = Cell::new(false);
    let error = run(&io, 2, true, "第一项", &pending).unwrap_err();
    assert!(error.contains("周常奖励状态不明"));
    assert!(pending.get());
    assert_eq!(*io.actions.borrow(), ["click 0.51 0.86"]);
}

#[test]
fn weekly_claim_does_not_click_buttons_in_mixed_reward_sections() {
    for (other_rewards, button) in [
        (true, "一键领取"),
        (true, "领取每周奖励"),
        (false, "一键领取"),
    ] {
        let io = Screens::default();
        let mut lobby = garden_frame(CAP);
        lobby.pop();
        lobby.push(line("每周奖励", 0.50, 0.24));
        if other_rewards {
            lobby.push(line("活动奖励", 0.50, 0.72));
        }
        lobby.push(line(button, 0.51, 0.86));
        io.twice(lobby, false);

        let pending = Cell::new(false);
        let error = run(&io, 2, true, "第一项", &pending).unwrap_err();
        assert!(error.contains("周奖励领取入口"));
        assert!(!pending.get());
        assert!(io.actions.borrow().is_empty());
    }
}

#[test]
fn no_point_gain_returns_to_the_world_without_restarting() {
    let io = Screens::default();
    let result = vec![
        line("游园结算", 0.5, 0.18),
        line("本周积分5700/6000", 0.2, 0.83),
        line("重新挑战", 0.35, 0.81),
        line("返回主页", 0.55, 0.81),
    ];
    for frame in [
        garden_frame(5700),
        result,
        garden_frame(5700),
        world_frame(),
    ] {
        io.twice(frame, false);
    }
    let error = run(&io, 2, false, "第一项", &Cell::new(false)).unwrap_err();
    assert!(error.contains("未核实新增周积分"));
    assert!(error.contains("已返回大世界"));
    assert_eq!(
        *io.actions.borrow(),
        ["click 0.72 0.9", "click 0.55 0.81", "key 27"]
    );
}

#[test]
fn expired_budget_prevents_opening_guide_or_claiming() {
    let io = Screens::default();
    io.twice(garden_frame(CAP), false);
    let pending = Cell::new(false);
    let error = run_until(&io, Instant::now(), true, "第一项", &pending).unwrap_err();
    assert_eq!(error, TIMEOUT);
    assert!(!pending.get());
    assert_eq!(io.frames.borrow().len(), 2);
    assert!(io.actions.borrow().is_empty());
}
