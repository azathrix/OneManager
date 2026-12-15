use super::assist::{clear_center, play_hud};
use super::benefits::{receipt_dismiss, reward_overlay};
use super::{compact, daily_page, has, points, same, Control, Line, Point};
use crate::vision::Image;

type View = (Vec<Line>, [bool; 5]);
type Views = (View, View);
type Outcome<T> = Result<T, (String, bool)>;

const GOAL_ROWS: [f32; 5] = [0.247, 0.377, 0.508, 0.638, 0.769];
const TRANSITION_SAMPLES: usize = 5;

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

fn guide_label(l: &Line) -> bool {
    l.x < 0.48
        && l.y < 0.2
        && matches!(
            compact(l).as_str(),
            "索拉指南" | "索拉指引" | "周期挑战" | "残象探寻" | "养成指南" | "日常活动"
        )
}

fn activity_tab(l: &Line) -> bool {
    (0.12..0.22).contains(&l.x)
        && (0.08..0.165).contains(&l.y)
        && l.width < 0.19
        && l.height < 0.075
        && matches!(compact(l).as_str(), "活跃度" | "日常活跃度" | "活跃任务")
}

fn require_safe(lines: &[Line]) -> Result<(), String> {
    if has(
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
            "邮箱",
            "兑换码",
            "领取附件",
        ],
    ) {
        return Err("识别到其他页面或确认、消耗提示，已停止。".into());
    }
    Ok(())
}

fn milestone_footer(lines: &[Line], markers: [bool; 5]) -> bool {
    // 档位分数紧邻勾选图标。指南其它页同样显示活动标签，但没有这排档位。
    markers.iter().any(|&checked| checked)
        || lines.iter().any(|l| {
            (0.88..0.945).contains(&l.y)
                && ["20", "40", "60", "80", "100"]
                    .into_iter()
                    .enumerate()
                    .any(|(i, score)| {
                        (l.x - (0.364 + i as f32 * 341.0 / 2560.0)).abs() < 0.035
                            && compact(l) == score
                    })
        })
}

#[derive(Debug)]
enum Page {
    World,
    Guide(Point),
    Daily(u32),
    Unknown,
}

fn page(lines: &[Line], markers: [bool; 5]) -> Page {
    if reward_overlay(lines) {
        return Page::Unknown;
    }
    let hud = play_hud(lines);
    let guide = lines.iter().any(guide_label);
    let mut tabs = lines.iter().filter(|l| activity_tab(l));
    let tab = tabs.next();
    let score = points(lines);
    if daily_page(lines) && milestone_footer(lines, markers) {
        return match score {
            Some(score) if !hud => Page::Daily(score),
            _ => Page::Unknown,
        };
    }
    if let Some(tab) = tab {
        return if guide && !hud && tabs.next().is_none() && score.is_none() {
            Page::Guide((tab.x, tab.y))
        } else {
            Page::Unknown
        };
    }
    if hud && !guide {
        return Page::World;
    }
    Page::Unknown
}

fn matching_page(a: (&[Line], [bool; 5]), b: (&[Line], [bool; 5])) -> Page {
    match (page(a.0, a.1), page(b.0, b.1)) {
        (Page::World, Page::World) => Page::World,
        (Page::Guide(a), Page::Guide(b)) if same(a, b) => Page::Guide(b),
        (Page::Daily(a), Page::Daily(b)) if a == b => Page::Daily(b),
        _ => Page::Unknown,
    }
}

fn confirmed_page(((a, a_markers), (b, b_markers)): &Views) -> Page {
    matching_page((a, *a_markers), (b, *b_markers))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReadyPage {
    World,
    Guide,
}

pub(super) fn confirmed_ready(a: &[Line], b: &[Line]) -> Option<ReadyPage> {
    require_safe(a).ok()?;
    require_safe(b).ok()?;
    match matching_page((a, [false; 5]), (b, [false; 5])) {
        Page::World if clear_center(a, &[]) && clear_center(b, &[]) => Some(ReadyPage::World),
        Page::Guide(_) | Page::Daily(_) => Some(ReadyPage::Guide),
        _ => None,
    }
}

pub(super) fn can_navigate_guide(a: &[Line], b: &[Line]) -> bool {
    daily_page(a) && daily_page(b)
        || matches!(
            matching_page((a, [false; 5]), (b, [false; 5])),
            Page::Guide(_)
        )
}

fn pair(io: &impl Control, ms: u64) -> Result<Views, String> {
    let first = io.daily()?;
    io.wait(ms)?;
    let second = io.daily()?;
    require_safe(&first.0)?;
    require_safe(&second.0)?;
    Ok((first, second))
}

fn wait_for(
    io: &impl Control,
    ms: u64,
    delay: u64,
    timeout: &str,
    confirmed: impl Fn(&Views) -> bool,
) -> Result<Views, String> {
    io.wait(delay)?;
    let mut first = io.daily()?;
    require_safe(&first.0)?;
    // 转场和结算期间允许暂时识别不到页面，只从相邻帧确认结果。
    for _ in 0..TRANSITION_SAMPLES {
        io.wait(ms)?;
        let second = io.daily()?;
        require_safe(&second.0)?;
        let views = (first, second);
        if confirmed(&views) {
            return Ok(views);
        }
        first = views.1;
    }
    Err(timeout.into())
}

pub(super) fn open_outcome(io: &impl Control, ms: u64, navigate: bool) -> Outcome<Views> {
    let mut screens = pair(io, ms).map_err(|e| (e, false))?;
    let mut at = confirmed_page(&screens);
    if matches!(at, Page::Daily(_)) {
        return Ok(screens);
    }
    if !navigate {
        return Err(("请先打开索拉指南的活跃度页并确认画面稳定。".into(), false));
    }
    if matches!(at, Page::World) {
        io.progress("打开索拉指南");
        let unknown = |e| (format!("未确认索拉指南已打开。{e}"), true);
        io.preflight().map_err(|e| (e, false))?;
        io.key(0x71).map_err(unknown)?;
        screens = wait_for(io, ms, 1100, "等待指南转场超时。", |v| {
            matches!(confirmed_page(v), Page::Guide(_) | Page::Daily(_))
        })
        .map_err(unknown)?;
        at = confirmed_page(&screens);
        if matches!(at, Page::Daily(_)) {
            return Ok(screens);
        }
    }
    let Page::Guide(target) = at else {
        return Err((
            "未连续确认大世界、指南的活跃度标签或活跃度页。".into(),
            false,
        ));
    };
    io.progress("进入活跃度页");
    let unknown = |e| (format!("切换后未确认活跃度页。{e}"), true);
    io.preflight().map_err(|e| (e, false))?;
    io.click(target).map_err(unknown)?;
    wait_for(io, ms, 900, "等待活跃度页转场超时。", |v| {
        matches!(confirmed_page(v), Page::Daily(_))
    })
    .map_err(unknown)
}

pub(super) fn open(io: &impl Control, ms: u64, navigate: bool) -> Result<Views, String> {
    open_outcome(io, ms, navigate).map_err(|(e, _)| e)
}

#[derive(Debug)]
struct Button(Point, String);

#[derive(Debug)]
enum Reward {
    Claim(Button),
    Taken,
    Pending,
}

fn action_text(l: &Line) -> bool {
    l.width < 0.19 && l.height < 0.075 && (0.81..0.985).contains(&l.x)
}

fn goal(view: &View, row: usize) -> Option<Reward> {
    let mut buttons = view
        .0
        .iter()
        .filter(|l| action_text(l) && (l.y - GOAL_ROWS[row]).abs() < 0.033);
    let l = buttons.next()?;
    if buttons.next().is_some() {
        return None;
    }
    let label = compact(l);
    match label.as_str() {
        "领取" | "领取奖励" => Some(Reward::Claim(Button((l.x, l.y), label))),
        "已领取" => Some(Reward::Taken),
        "前往" => Some(Reward::Pending),
        _ => None,
    }
}

fn goal_name(view: &View, row: usize) -> Option<String> {
    let mut names = view
        .0
        .iter()
        .filter(|l| (0.28..0.79).contains(&l.x) && (l.y - GOAL_ROWS[row]).abs() < 0.045)
        .map(compact)
        .filter(|text| {
            text.chars()
                .any(|ch| ('\u{3400}'..='\u{9fff}').contains(&ch))
        });
    let first = names.next()?;
    names.next().is_none().then_some(first)
}

fn milestone((lines, markers): &View, score: u32) -> Option<Reward> {
    let reached = (score / 20).min(5) as usize;
    if markers[reached..].iter().any(|&v| v) {
        return None;
    }
    let mut labels = lines
        .iter()
        .filter(|l| action_text(l) && (0.82..0.935).contains(&l.y))
        .filter_map(|l| {
            let label = compact(l);
            matches!(
                label.as_str(),
                "领取"
                    | "领取奖励"
                    | "一键领取"
                    | "全部领取"
                    | "领取全部"
                    | "已领取"
                    | "全部已领取"
                    | "已全部领取"
                    | "可领取"
                    | "领取中"
                    | "未领取"
            )
            .then_some((l, label))
        });
    let label = labels.next();
    if labels.next().is_some() {
        return None;
    }
    let checked = reached > 0 && markers[..reached].iter().all(|&v| v);
    match label {
        None if reached == 0 => Some(Reward::Pending),
        None if checked => Some(Reward::Taken),
        Some((l, label)) if reached > 0 => match label.as_str() {
            "全部已领取" | "已全部领取" => Some(Reward::Taken),
            // 单个「已领取」也可能只属于某一档，达到多档时仍须核对整排勾选。
            "已领取" if reached == 1 || checked => Some(Reward::Taken),
            "领取" | "领取奖励" | "一键领取" | "全部领取" | "领取全部" if !checked => {
                Some(Reward::Claim(Button((l.x, l.y), label)))
            }
            _ => None,
        },
        _ => None,
    }
}

fn same_reward(first: Option<Reward>, next: Option<Reward>) -> Option<Reward> {
    match (first?, next?) {
        (Reward::Claim(Button(p, label)), Reward::Claim(Button(q, next)))
            if same(p, q) && label == next =>
        {
            Some(Reward::Claim(Button(q, next)))
        }
        (Reward::Taken, Reward::Taken) => Some(Reward::Taken),
        (Reward::Pending, Reward::Pending) => Some(Reward::Pending),
        _ => None,
    }
}

#[derive(Debug)]
enum Action {
    Goal(usize, String),
    Milestone,
}

impl Action {
    fn repeats(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Goal(row, name), Self::Goal(other_row, other_name)) => {
                row == other_row || name == other_name
            }
            (Self::Milestone, Self::Milestone) => true,
            _ => false,
        }
    }

    fn verified(&self, screens: &Views, before: u32) -> bool {
        let Page::Daily(after) = confirmed_page(screens) else {
            return false;
        };
        let (a, b) = screens;
        match self {
            Self::Goal(row, name) => {
                after >= before
                    && goal_name(a, *row).as_ref() == Some(name)
                    && goal_name(b, *row).as_ref() == Some(name)
                    && match same_reward(goal(a, *row), goal(b, *row)) {
                        Some(Reward::Taken) => true,
                        Some(Reward::Pending) => after > before,
                        _ => false,
                    }
            }
            Self::Milestone => {
                after == before
                    && matches!(
                        same_reward(milestone(a, after), milestone(b, after)),
                        Some(Reward::Taken)
                    )
            }
        }
    }
}

#[derive(Debug)]
enum State {
    Claim(Action, Button),
    Done,
    NotReached,
}

fn stable(screens: &Views, goals: bool, milestones: bool) -> Result<(u32, State), String> {
    let Page::Daily(score) = confirmed_page(screens) else {
        return Err("活跃度页面或数值不稳定，已停止。".into());
    };
    let unknown = || format!("活跃度 {score}，无法确认奖励状态，请手动核对。");
    let (a, b) = screens;
    let mut target = None;
    if goals {
        for row in 0..GOAL_ROWS.len() {
            if let Reward::Claim(button) =
                same_reward(goal(a, row), goal(b, row)).ok_or_else(unknown)?
            {
                let name = goal_name(b, row)
                    .filter(|name| goal_name(a, row).as_ref() == Some(name))
                    .ok_or_else(unknown)?;
                target.get_or_insert(State::Claim(Action::Goal(row, name), button));
            }
        }
    }
    if let Some(target) = target {
        return Ok((score, target));
    }
    let state = if milestones {
        match same_reward(milestone(a, score), milestone(b, score)).ok_or_else(unknown)? {
            Reward::Claim(button) => State::Claim(Action::Milestone, button),
            Reward::Taken => State::Done,
            Reward::Pending => State::NotReached,
        }
    } else {
        State::Done
    };
    Ok((score, state))
}

pub(super) fn review(io: &impl Control, ms: u64, strict: bool) -> Result<String, String> {
    let views = open(io, ms, false)?;
    match stable(&views, true, true) {
        Ok((score, State::Done)) => Ok(format!(
            "日常活跃度 {score} · 已达成的 {} 档奖励均已领取，本次未操作。",
            (score / 20).min(5)
        )),
        Ok((score, State::Claim(_, Button(_, text)))) => Ok(format!(
            "日常活跃度 {score} · 检测到「{text}」，本次未点击。"
        )),
        Ok((score, State::NotReached)) => Ok(format!(
            "日常活跃度 {score} · 尚未达到首档奖励，本次未操作。"
        )),
        Err(e) => {
            let ((a, _), (b, _)) = views;
            if !strict
                && super::all_visible_goals_pending(&a)
                && super::all_visible_goals_pending(&b)
            {
                return Ok(
                    "可见的 5 项任务均显示「前往」 · 里程碑奖励请手动核对。本次未操作。".into(),
                );
            }
            Err(format!("{e}本次未操作。"))
        }
    }
}

pub(super) fn claim(
    io: &impl Control,
    ms: u64,
    navigate: bool,
    goals: bool,
    milestones: bool,
) -> Result<String, String> {
    claim_outcome(io, ms, navigate, goals, milestones)
        .map(|(text, _)| text)
        .map_err(|(text, _)| text)
}

pub(super) fn claim_outcome(
    io: &impl Control,
    ms: u64,
    navigate: bool,
    goals: bool,
    milestones: bool,
) -> Outcome<(String, bool)> {
    let mut screens = open_outcome(io, ms, navigate)
        .map_err(|(e, unknown)| (format!("本次已核实领取 0 次 · {e}"), unknown))?;
    let mut verified = Vec::new();
    loop {
        let count = verified.len();
        let (score, state) = stable(&screens, goals, milestones)
            .map_err(|e| (format!("本次已核实领取 {count} 次 · {e}"), false))?;
        let summary = format!("活跃度 {score} · 本次已核实领取 {count} 次");
        match state {
            State::NotReached => return Ok((format!("{summary} · 尚未达到首档奖励"), count == 0)),
            State::Done if milestones => {
                return Ok((
                    format!(
                        "{summary} · 已达成的 {} 档奖励均已领取",
                        (score / 20).min(5)
                    ),
                    count == 0,
                ));
            }
            State::Done => {
                return Ok((
                    format!("{summary} · 可见任务无待领取项，未检查里程碑"),
                    count == 0,
                ))
            }
            State::Claim(action, Button(point, label)) => {
                if verified.iter().any(|prior| action.repeats(prior)) {
                    return Err((
                        format!("{summary} · 已核实奖励再次显示可领，停止领取。"),
                        false,
                    ));
                }
                io.progress(&format!("活跃度 {score} · 已确认「{label}」"));
                io.preflight()
                    .map_err(|e| (format!("{summary} · {e}"), false))?;
                let unknown = |e| (format!("{summary} · 领奖结果不明，停止领取。{e}"), true);
                io.click(point).map_err(unknown)?;
                let dismiss = |((a, _), (b, _)): &Views| receipt_dismiss([a, b]);
                let verified_receipt = |v: &Views| action.verified(v, score);
                let timeout = "未能核实活跃度或领取标志的变化。";
                screens = wait_for(io, ms, 1100, timeout, |v| {
                    verified_receipt(v) || dismiss(v).is_some()
                })
                .map_err(unknown)?;
                if let Some(close) = dismiss(&screens) {
                    io.preflight().map_err(unknown)?;
                    io.click(close).map_err(unknown)?;
                    screens = wait_for(io, ms, 900, timeout, verified_receipt).map_err(unknown)?;
                }
                verified.push(action);
            }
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
    use std::cell::{Cell, RefCell};

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Scene {
        World,
        Guide,
        Goal,
        Milestone,
        Done,
    }

    impl Scene {
        fn frame(self) -> View {
            let mut lines = match self {
                Self::World => vec![
                    line("UID", 0.9, 0.96),
                    line("Lv.90", 0.4, 0.87),
                    line("12000/12000", 0.5, 0.94),
                ],
                Self::Guide => vec![
                    line("索拉指南", 0.09, 0.04),
                    line("活跃度", 0.17, 0.13),
                    line("周期挑战", 0.32, 0.13),
                ],
                _ => live_layout(),
            };
            if matches!(self, Self::Goal | Self::Milestone | Self::Done) {
                lines[6].text = if self == Self::Goal { "80" } else { "100" }.into();
                lines[7].text = if self == Self::Goal {
                    "领取"
                } else {
                    "已领取"
                }
                .into();
                if self != Self::Done {
                    lines.push(line("一键领取", 0.927, 0.881));
                }
            }
            (lines, [self == Self::Done; 5])
        }
    }

    struct DailyGame {
        scene: Cell<Scene>,
        transition: Cell<Option<(Scene, u8)>>,
        actions: RefCell<Vec<&'static str>>,
        cancel_after: Option<usize>,
    }

    impl DailyGame {
        fn new(scene: Scene) -> Self {
            Self {
                scene: Cell::new(scene),
                transition: Cell::new(None),
                actions: RefCell::new(Vec::new()),
                cancel_after: None,
            }
        }

        fn send(&self, expected: Scene, action: &'static str, next: Scene) -> Result<(), String> {
            self.wait(0)?;
            assert_eq!(self.scene.get(), expected);
            assert!(self.transition.get().is_none(), "input during a transition");
            self.actions.borrow_mut().push(action);
            self.transition.set(Some((next, 4)));
            Ok(())
        }
    }

    impl Control for DailyGame {
        fn preflight(&self) -> Result<(), String> {
            self.wait(0)
        }

        fn daily(&self) -> Result<View, String> {
            self.wait(0)?;
            if let Some((next, remaining)) = self.transition.get() {
                self.transition.set(Some((next, remaining - 1)));
                return Ok(match remaining {
                    4 | 3 => self.scene.get().frame(),
                    2 => (vec![], [false; 5]),
                    _ => {
                        let mut transient = next.frame();
                        self.transition.set(None);
                        self.scene.set(next);
                        if next == Scene::Guide {
                            transient.0[1].x = 0.195;
                        } else {
                            transient.0.push(line("获得奖励", 0.5, 0.21));
                        }
                        transient
                    }
                });
            }
            Ok(self.scene.get().frame())
        }

        fn read(&self, _: bool) -> Result<Vec<Line>, String> {
            self.daily().map(|v| v.0)
        }

        fn wait(&self, _: u64) -> Result<(), String> {
            if self.cancel_after == Some(self.actions.borrow().len()) {
                return Err("任务已取消".into());
            }
            Ok(())
        }

        fn key(&self, key: u16) -> Result<(), String> {
            assert_eq!(key, 0x71);
            self.send(Scene::World, "指南键", Scene::Guide)
        }

        fn click(&self, point: Point) -> Result<(), String> {
            if same(point, (0.17, 0.13)) {
                self.send(Scene::Guide, "活跃度标签", Scene::Goal)
            } else if same(point, (0.881, 0.247)) {
                self.send(Scene::Goal, "任务奖励", Scene::Milestone)
            } else {
                assert!(same(point, (0.927, 0.881)), "unexpected point {point:?}");
                self.send(Scene::Milestone, "档位奖励", Scene::Done)
            }
        }

        fn move_to(&self, _: Point) -> Result<(), String> {
            panic!("unexpected cursor movement")
        }

        fn progress(&self, _: &str) {}
    }

    #[test]
    fn full_button_flow_from_each_starting_page_and_same_day_replay() {
        let actions = ["指南键", "活跃度标签", "任务奖励", "档位奖励"];
        for (i, start) in [Scene::World, Scene::Guide, Scene::Goal]
            .into_iter()
            .enumerate()
        {
            let io = DailyGame::new(start);
            let (summary, skipped) = claim_outcome(&io, 300, true, true, true).unwrap();
            assert!(summary.contains("领取 2 次") && summary.contains("5 档"));
            assert!(!skipped);
            assert_eq!(*io.actions.borrow(), actions[i..]);
            let (summary, skipped) = claim_outcome(&io, 300, true, true, true).unwrap();
            assert!(summary.contains("领取 0 次") && summary.contains("均已领取"));
            assert!(skipped);
            assert_eq!(*io.actions.borrow(), actions[i..]);
        }
    }

    #[test]
    fn cancellation_stops_at_each_transition_and_preserves_verified_claims() {
        for (sent, verified) in [(0, 0), (1, 0), (2, 0), (3, 0), (4, 1)] {
            let mut io = DailyGame::new(Scene::World);
            io.cancel_after = Some(sent);
            let (summary, unknown) = claim_outcome(&io, 300, true, true, true).unwrap_err();
            assert!(summary.contains("任务已取消"));
            assert!(summary.contains(&format!("已核实领取 {verified} 次")));
            assert_eq!(unknown, sent > 0);
            assert_eq!(io.actions.borrow().len(), sent);
        }
    }

    #[test]
    fn ambiguous_pages_and_unresponsive_navigation_never_send_another_input() {
        let mut misleading = Scene::Guide.frame().0;
        misleading.push(line("80", 0.218, 0.861));
        let io = Screens::default();
        io.twice(misleading, false);
        let (_, unknown) = claim_outcome(&io, 300, true, true, true).unwrap_err();
        assert!(!unknown);
        assert!(io.actions.borrow().is_empty());
        let io = Screens::default();
        io.twice(Scene::Guide.frame().0, false);
        assert!(claim_outcome(&io, 300, false, true, true).is_err());
        assert!(io.actions.borrow().is_empty());
        for (start, expected) in [(Scene::World, "key 113"), (Scene::Guide, "click 0.17 0.13")] {
            let io = Screens::default();
            for _ in 0..4 {
                io.twice(start.frame().0, false);
            }
            let (summary, unknown) = claim_outcome(&io, 300, true, true, true).unwrap_err();
            assert!(summary.contains("超时"));
            assert!(unknown);
            assert_eq!(*io.actions.borrow(), [expected]);
        }
    }

    #[test]
    fn another_rows_update_or_incomplete_markers_cannot_verify_the_click() {
        let io = Screens::default();
        io.twice(Scene::Goal.frame().0, false);
        let mut wrong_row = Scene::Goal.frame().0;
        wrong_row[6].text = "100".into();
        wrong_row[8].text = "已领取".into();
        for _ in 0..3 {
            io.twice(wrong_row.clone(), false);
        }
        let (summary, unknown) = claim_outcome(&io, 300, true, true, true).unwrap_err();
        assert!(summary.contains("已核实领取 0 次"));
        assert!(unknown);
        assert_eq!(*io.actions.borrow(), ["click 0.881 0.247"]);

        let io = Screens::default();
        io.twice(Scene::Milestone.frame().0, false);
        let (mut partial, _) = Scene::Done.frame();
        partial.push(line("已领取", 0.927, 0.881));
        for _ in 0..6 {
            io.frames
                .borrow_mut()
                .push_back((partial.clone(), [true, true, false, true, true]));
        }
        let (summary, unknown) = claim_outcome(&io, 300, true, true, true).unwrap_err();
        assert!(summary.contains("已核实领取 0 次"));
        assert!(unknown);
        assert_eq!(*io.actions.borrow(), ["click 0.927 0.881"]);
    }

    #[test]
    fn review_does_not_infer_all_milestones_from_one_taken_label() {
        for strict in [true, false] {
            let io = Screens::default();
            let (mut partial, _) = Scene::Done.frame();
            partial.push(line("已领取", 0.927, 0.881));
            io.frames.borrow_mut().extend(
                [partial.clone(), partial].map(|lines| (lines, [true, true, false, true, true])),
            );
            assert!(review(&io, 300, strict)
                .unwrap_err()
                .contains("无法确认奖励状态"));
            assert!(io.actions.borrow().is_empty());
        }
        let io = Screens::default();
        io.twice(live_layout(), false);
        assert!(review(&io, 300, false)
            .unwrap()
            .contains("里程碑奖励请手动核对"));
        assert!(io.actions.borrow().is_empty());
    }

    #[test]
    fn explicit_goal_receipt_can_confirm_without_score_change() {
        let io = Screens::default();
        io.twice(Scene::Goal.frame().0, false);
        let mut receipt = Scene::Goal.frame().0;
        receipt[7].text = "已领取".into();
        io.twice(receipt, false);
        let (summary, skipped) = claim_outcome(&io, 300, true, true, false).unwrap();
        assert!(summary.contains("已核实领取 1 次"));
        assert!(!skipped);
        assert_eq!(*io.actions.borrow(), ["click 0.881 0.247"]);
    }

    #[test]
    fn goal_reward_overlay_requires_safe_dismissal_and_original_reward_state() {
        let mut taken = Scene::Goal.frame().0;
        taken[7].text = "已领取".into();
        let overlay = vec![
            line("获得奖励", 0.5, 0.21),
            line("点击空白处关闭", 0.50, 0.82),
        ];
        let io = Screens::default();
        io.twice(Scene::Goal.frame().0, false);
        io.twice(overlay.clone(), false);
        io.twice(taken, false);
        let (summary, skipped) = claim_outcome(&io, 300, true, true, false).unwrap();
        assert!(!skipped);
        assert!(summary.contains("已核实领取 1 次"));
        assert_eq!(
            *io.actions.borrow(),
            ["click 0.881 0.247", "click 0.5 0.82"]
        );

        let io = Screens::default();
        io.twice(Scene::Goal.frame().0, false);
        let mut trade = overlay;
        trade.push(line("是否消耗", 0.51, 0.56));
        io.twice(trade, false);
        let (summary, unknown) = claim_outcome(&io, 300, true, true, false).unwrap_err();
        assert!(unknown);
        assert!(summary.contains("已核实领取 0 次"));
        assert_eq!(*io.actions.borrow(), ["click 0.881 0.247"]);
    }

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
            false,
        );
        assert!(result.success, "{}", result.message);
        println!("{}", result.message);
    }
}
