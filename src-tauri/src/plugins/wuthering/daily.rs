use super::assist::play_hud;
use super::{compact, daily_page, has, points, same, Control, Line, Point};
use crate::vision::Image;

type View = (Vec<Line>, [bool; 5]);

// Each completed milestone has the same light check mark on a dark disc.
// Normalize geometry against a 2560 x 1440 client, not the desktop DPI.
pub(super) fn checks(image: &Image) -> [bool; 5] {
    let sample = |x: usize, y: usize| {
        let p = 4 * ((y * image.height / 1440) * image.width + x * image.width / 2560);
        image.bgra[p..p + 3].iter().copied().min().unwrap()
    };
    std::array::from_fn(|i| {
        let x = 1005 + 341 * i;
        let y = 1278;
        let bright = [
            (x - 17, y - 3),
            (x - 10, y),
            (x - 4, y + 5),
            (x, y + 12),
            (x + 8, y + 3),
            (x + 16, y - 8),
            (x + 22, y - 16),
        ];
        let dark = [
            (x, y - 18),
            (x - 22, y + 9),
            (x + 15, y + 13),
            (x + 2, y + 30),
            (x - 28, y - 18),
            (x + 30, y),
        ];
        bright.iter().filter(|&&(x, y)| sample(x, y) > 205).count() >= 6
            && dark.iter().all(|&(x, y)| sample(x, y) < 155)
    })
}

fn tab(lines: &[Line]) -> Option<Point> {
    let mut targets = lines.iter().filter(|l| {
        (0.12..0.22).contains(&l.x)
            && (0.08..0.165).contains(&l.y)
            && matches!(compact(l).as_str(), "活跃度" | "日常活跃度" | "活跃任务")
    });
    let first = targets.next()?;
    (targets.next().is_none()
        && has(
            lines,
            &[
                "索拉指南",
                "索拉指引",
                "周期挑战",
                "残象探寻",
                "养成指南",
                "日常活动",
            ],
        ))
    .then_some((first.x, first.y))
}

fn safe(lines: &[Line]) -> bool {
    !lines.is_empty()
        && !has(
            lines,
            &[
                "购买",
                "消耗星声",
                "是否消耗",
                "将消耗",
                "需消耗",
                "需要消耗",
                "消耗道具",
                "支付",
                "确认",
                "是否使用",
                "充值",
                "补充结晶",
                "前往商城",
                "解锁高级",
                "确定",
                "取消",
                "邮件",
                "兑换码",
                "领取附件",
            ],
        )
}

fn pair(io: &impl Control, ms: u64) -> Result<(View, View), String> {
    let first = io.daily()?;
    io.wait(ms)?;
    let second = io.daily()?;
    if !safe(&first.0) || !safe(&second.0) {
        return Err("活跃度页面不明或有其他弹窗，已停止。".into());
    }
    Ok((first, second))
}

pub(super) fn open(io: &impl Control, ms: u64, navigate: bool) -> Result<(View, View), String> {
    let mut screens = pair(io, ms)?;
    let ready = |((first, _), (second, _)): &(View, View)| {
        daily_page(first)
            && daily_page(second)
            && points(first).is_some()
            && points(second).is_some()
    };
    if ready(&screens) {
        return Ok(screens);
    }
    if !navigate {
        return Err("请先打开索拉指南的活跃度页。".into());
    }
    if play_hud(&screens.0 .0) && play_hud(&screens.1 .0) {
        io.progress("打开索拉指南");
        io.key(0x71)?;
        io.wait(1100)?;
        screens = pair(io, ms)?;
        if ready(&screens) {
            return Ok(screens);
        }
    }
    let target = tab(&screens.0 .0)
        .zip(tab(&screens.1 .0))
        .filter(|&(a, b)| same(a, b))
        .ok_or("没有连续识别到大世界或指南的活跃度标签，未点击。")?;
    io.progress("进入活跃度页");
    io.click(target.1)?;
    io.wait(900)?;
    screens = pair(io, ms)?;
    if !ready(&screens) {
        return Err("切换后未能确认活跃度页。".into());
    }
    Ok(screens)
}

#[derive(Debug, PartialEq)]
enum State {
    Claim(Point, String),
    Done,
    NotReached,
    Unknown,
}

fn state(view: &View, goals: bool, milestones: bool) -> State {
    let (lines, markers) = view;
    if !daily_page(lines) || !safe(lines) {
        return State::Unknown;
    }
    let Some(score) = points(lines) else {
        return State::Unknown;
    };
    let actionable = |l: &&Line| l.width < 0.19 && l.height < 0.075 && (0.81..0.985).contains(&l.x);
    let mut goal = None;
    if goals {
        for y in [0.247, 0.377, 0.508, 0.638, 0.769] {
            let mut row = lines
                .iter()
                .filter(actionable)
                .filter(|l| (l.y - y).abs() < 0.033);
            match (row.next(), row.next()) {
                (Some(l), None) => match compact(l).as_str() {
                    "领取" | "领取奖励" => {
                        goal.get_or_insert_with(|| State::Claim((l.x, l.y), compact(l)));
                    }
                    "前往" | "已领取" => (),
                    _ => return State::Unknown,
                },
                _ => return State::Unknown,
            }
        }
    }
    if let Some(action) = goal {
        return action;
    }
    if milestones {
        let reached = (score / 20).min(5) as usize;
        let mut buttons = lines.iter().filter(actionable).filter(|l| {
            (0.82..0.935).contains(&l.y)
                && matches!(
                    compact(l).as_str(),
                    "领取" | "领取奖励" | "一键领取" | "全部领取" | "领取全部"
                )
        });
        let taken = lines.iter().any(|l| {
            l.x > 0.8
                && l.y > 0.8
                && matches!(compact(l).as_str(), "已领取" | "全部已领取" | "已全部领取")
        });
        let checked = reached > 0 && markers[..reached].iter().all(|v| *v);
        if let Some(l) = buttons.next() {
            if buttons.next().is_some() || checked || taken || reached == 0 {
                return State::Unknown;
            }
            return State::Claim((l.x, l.y), compact(l));
        }
        if reached == 0 {
            return State::NotReached;
        }
        if taken || checked {
            return State::Done;
        }
        return State::Unknown;
    }
    State::Done
}

fn stable(screens: &(View, View), goals: bool, milestones: bool) -> Result<(u32, State), String> {
    let (a, b) = screens;
    let score = points(&a.0)
        .filter(|s| Some(*s) == points(&b.0))
        .ok_or("活跃度数值不稳定，已停止。")?;
    let first = state(a, goals, milestones);
    let next = state(b, goals, milestones);
    let confirmed = match (&first, &next) {
        (State::Claim(p, s), State::Claim(q, t)) => same(*p, *q) && s == t,
        _ => first == next && first != State::Unknown,
    };
    if !confirmed {
        return Err(format!("活跃度 {score}，无法确认奖励状态，请手动核对。"));
    }
    Ok((score, next))
}

pub(super) fn review(io: &impl Control, ms: u64, strict: bool) -> Result<String, String> {
    let views = open(io, ms, false)?;
    if let Ok((score, State::Done)) = stable(&views, true, true) {
        return Ok(format!(
            "日常活跃度 {score} · 已达成的 {} 档奖励均已领取，本次未操作。",
            (score / 20).min(5)
        ));
    }
    if let Ok((score, State::Claim(_, text))) = stable(&views, true, true) {
        return Ok(format!(
            "日常活跃度 {score} · 检测到「{text}」，本次未点击。"
        ));
    }
    let ((a, _), (b, _)) = views;
    super::review_daily(&a, &b, strict)
}

pub(super) fn claim(
    io: &impl Control,
    ms: u64,
    navigate: bool,
    goals: bool,
    milestones: bool,
) -> Result<String, String> {
    let mut screens = open(io, ms, navigate)?;
    let mut completed = 0;
    let mut previous = None;
    loop {
        let (score, state) = stable(&screens, goals, milestones).map_err(|e| {
            if previous.is_some() {
                format!("领奖后结果不明，不会重试。{e}")
            } else {
                e
            }
        })?;
        if let Some((old, milestone)) = previous {
            if (milestone && (score != old || state != State::Done)) || (!milestone && score <= old)
            {
                return Err("领奖后未确认进度，停止且不重试。".into());
            }
            completed += 1;
        }
        let summary = format!("活跃度 {score} · 本次已核实领取 {completed} 次");
        match state {
            State::NotReached => return Ok(format!("{summary} · 尚未达到首档奖励")),
            State::Done if milestones => {
                return Ok(format!(
                    "{summary} · 已达成的 {} 档奖励均已领取",
                    (score / 20).min(5)
                ))
            }
            State::Done => return Ok(format!("{summary} · 可见任务无待领取项，未检查里程碑")),
            State::Claim(p, label) if completed < 6 => {
                io.progress(&format!("活跃度 {score} · 已确认「{label}」"));
                io.click(p)?;
                previous = Some((score, p.1 >= 0.8));
                io.wait(1100)?;
                screens = pair(io, ms).map_err(|e| format!("领奖后结果不明，不会重试。{e}"))?;
                if p.1 < 0.8 && !points(&screens.1 .0).is_some_and(|v| v > score) {
                    return Err("任务领取后未能核实活跃度增加，不会重试。".into());
                }
            }
            _ => return Err("已到达领取上限或结果未知，停止。".into()),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::{
        fixtures::Screens,
        tests::{line, live_layout},
    };
    use super::*;
    #[test]
    fn no_repeat_on_taken_rewards_unknown_or_inconsistent_frame() {
        let preview = Screens::default();
        preview.twice(live_layout(), true);
        assert!(review(&preview, 300, true).unwrap().contains("5 档"));
        assert!(preview.actions.borrow().is_empty());
        let io = Screens::default();
        io.twice(live_layout(), true);
        assert!(claim(&io, 300, true, true, true).unwrap().contains("5 档"));
        io.twice(live_layout(), false);
        assert!(claim(&io, 300, true, true, true).is_err());
        let mut button = live_layout();
        button.push(line("一键领取", 0.927, 0.881));
        io.twice(button.clone(), false);
        io.frames.borrow_mut()[1].1 = [true; 5];
        assert!(claim(&io, 300, true, true, true).is_err());
        assert!(io.actions.borrow().is_empty());
        io.twice(button.clone(), false);
        io.twice(button, false);
        assert!(claim(&io, 300, true, true, true).is_err());
        assert_eq!(io.actions.borrow().len(), 1);
    }
    #[test]
    fn never_accept_cost_or_replay_a_milestone_when_score_changes() {
        let io = Screens::default();
        let mut button = live_layout();
        button.push(line("一键领取", 0.927, 0.881));
        for warning in ["领取奖励需消耗40点结晶波片", "是否确认", "将消耗道具"]
        {
            let mut overlay = button.clone();
            overlay.push(line(warning, 0.48, 0.54));
            io.twice(overlay, false);
            assert!(claim(&io, 300, true, true, true).is_err());
        }
        let mut missing = button.clone();
        missing.remove(7);
        io.twice(missing, false);
        assert!(claim(&io, 300, true, true, true).is_err());
        assert!(io.actions.borrow().is_empty());
        io.twice(button.clone(), false);
        button[6].text = "125".into();
        io.twice(button, false);
        assert!(claim(&io, 300, true, true, true).is_err());
        assert_eq!(io.actions.borrow().len(), 1);
    }
    #[test]
    fn verified_navigation_and_milestone_claim() {
        let io = Screens::default();
        io.twice(
            vec![
                line("UID", 0.9, 0.96),
                line("Lv.90", 0.4, 0.87),
                line("12000/12000", 0.5, 0.94),
            ],
            false,
        );
        io.twice(
            vec![
                line("活跃度", 0.17, 0.13),
                line("索拉指南", 0.15, 0.01),
                line("指南", 0.5, 0.3),
            ],
            false,
        );
        let mut button = live_layout();
        button.push(line("一键领取", 0.927, 0.881));
        io.twice(button, false);
        io.twice(live_layout(), true);
        assert!(claim(&io, 300, true, true, true)
            .unwrap()
            .contains("领取 1 次"));
        assert_eq!(
            *io.actions.borrow(),
            ["key 113", "click 0.17 0.13", "click 0.927 0.881"]
        );
    }
    #[test]
    fn goal_requires_progress_no_spend_and_cannot_click_go_to() {
        let io = Screens::default();
        let mut row = live_layout();
        row[7].text = "领取".into();
        row[6].text = "0".into();
        io.twice(row.clone(), false);
        let mut after = live_layout();
        after[6].text = "10".into();
        io.twice(after, false);
        assert!(claim(&io, 300, false, true, true)
            .unwrap()
            .contains("尚未达到"));
        assert_eq!(*io.actions.borrow(), ["click 0.881 0.247"]);
        row.push(line("是否消耗", 0.5, 0.5));
        io.twice(row, false);
        assert!(claim(&io, 300, true, true, true).is_err());
        assert_eq!(io.actions.borrow().len(), 1);
    }
    #[test]
    fn flat_regions_are_not_check_marks() {
        for c in [0, 120, 255] {
            let frame = Image {
                width: 640,
                height: 360,
                bgra: vec![c; 640 * 360 * 4],
            };
            assert_eq!(checks(&frame), [false; 5]);
        }
    }
    #[test]
    #[ignore = "requires explicit authorization and an open Wuthering Waves window"]
    fn accept_daily_rewards() {
        assert_eq!(
            std::env::var("ONEMANAGER_ACCEPT_DAILY").as_deref(),
            Ok("claim-daily")
        );
        let (tx, _) = std::sync::mpsc::channel();
        let result = super::super::run(
            &serde_json::json!({"gamePath":crate::game_window::discover(),"tasks":[{"id":"accept","taskId":"claim-daily","params":{"sampleIntervalMs":700,"autoNavigate":true,"claimGoals":true,"claimMilestones":true}}]}),
            std::sync::Arc::default(),
            tx,
        );
        assert!(result.success, "{}", result.message);
        println!("{}", result.message);
    }
}
