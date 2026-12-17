use super::{
    assist::{self, combat},
    compact,
    farm::FarmCombat,
    same, Control, Line, Point, StepStatus,
};
use std::ops::Range;
use std::time::{Duration, Instant};

const SAMPLE_MS: u64 = 500;
const SCENE_TIMEOUT: Duration = Duration::from_secs(20);
const APPROACH_TIME: Duration = Duration::from_millis(330);

// The chapter names and objectives come from the game's 3.8 Chinese text map.
// The HUD and transition regions follow the PC recording of 「再生海域-海隙Ⅶ」.
const STAGES: &[&str] = &[
    "海妖葬地",
    "无光祸墟",
    "湮雾深巢",
    "哀潮雾廊",
    "陨星流海",
    "沉骨回湾",
    "险滩",
    "涡流",
    "急潮",
    "狂澜",
    "海魇",
    "无尽湍渊",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Half {
    First,
    Second,
}

impl Half {
    fn objective(self) -> &'static str {
        match self {
            Self::First => "完成上半挑战",
            Self::Second => "完成下半挑战",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::First => "上半场",
            Self::Second => "下半场",
        }
    }
}

pub(super) fn validate(
    max_minutes: u64,
    first: &FarmCombat,
    second: &FarmCombat,
) -> Result<(), String> {
    battle_states(max_minutes, first, second).map(|_| ())
}

fn battle_states(
    max_minutes: u64,
    first: &FarmCombat,
    second: &FarmCombat,
) -> Result<[combat::State; 2], String> {
    if !(1..=60).contains(&max_minutes) {
        return Err("冥歌海墟的运行时限须为 1 至 60 分钟".into());
    }
    Ok([
        combat::State::new(
            first
                .settings(false)
                .map_err(|error| format!("上半场，{error}"))?,
        ),
        combat::State::new(
            second
                .settings(false)
                .map_err(|error| format!("下半场，{error}"))?,
        ),
    ])
}

fn only<T>(mut candidates: impl Iterator<Item = T>) -> Option<T> {
    let result = candidates.next()?;
    candidates.next().is_none().then_some(result)
}

fn integer(text: &str) -> Option<u32> {
    ((1..=6).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

fn label(line: &Line, expected: &str, x: std::ops::Range<f32>, y: std::ops::Range<f32>) -> bool {
    x.contains(&line.x) && y.contains(&line.y) && compact(line) == expected
}

fn objective(line: &Line, text: &str) -> bool {
    label(line, text, 0.025..0.23, 0.22..0.31)
}

fn meter(line: &Line, name: &str, y: std::ops::Range<f32>) -> bool {
    (0.025..0.25).contains(&line.x)
        && y.contains(&line.y)
        && compact(line).strip_prefix(name).is_some_and(|suffix| {
            let value = suffix.trim_start_matches(['：', ':']);
            value.is_empty() || integer(value.split('/').next().unwrap_or_default()).is_some()
        })
}

fn identity(lines: &[Line]) -> Option<String> {
    only(lines.iter().filter_map(|line| {
        if line.x < 0.80 || line.y < 0.89 {
            return None;
        }
        let text = compact(line).to_ascii_uppercase();
        let digits = text
            .strip_prefix("UID")
            .or_else(|| text.strip_prefix("特征码"))?
            .trim_start_matches(['：', ':']);
        ((7..=12).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()))
            .then(|| digits.to_owned())
    }))
}

fn hud(lines: &[Line]) -> bool {
    identity(lines).is_some()
        && only(assist::health_readings(lines)).is_some_and(|(hp, _)| hp > 0)
        && !assist::blocked(lines)
}

fn countdown(lines: &[Line]) -> Option<u32> {
    let timer = |line: &&Line| (0.445..0.575).contains(&line.x) && (0.08..0.185).contains(&line.y);
    let title = lines
        .iter()
        .filter(timer)
        .any(|line| compact(line) == "倒计时");
    only(lines.iter().filter(timer).filter_map(|line| {
        let text = compact(line).replace(['：', '．', '.'], ":");
        let digits = text
            .strip_prefix("倒计时")
            .or_else(|| title.then_some(text.as_str()))?;
        let mut parts = digits.trim_start_matches(':').split(':');
        let number = |part: &str| (part.len() == 2).then(|| integer(part)).flatten();
        let minutes = number(parts.next()?)?;
        let seconds = number(parts.next()?)?;
        let centiseconds = match parts.next() {
            Some(part) => number(part)?,
            None => 0,
        };
        let count = minutes * 6000 + seconds * 100 + centiseconds;
        (parts.next().is_none() && seconds < 60 && count > 0).then_some(count)
    }))
}

fn battle(lines: &[Line]) -> Option<(Half, u32)> {
    if !hud(lines)
        || !lines.iter().any(|line| meter(line, "累计积分", 0.28..0.35))
        || !lines.iter().any(|line| meter(line, "轮次", 0.32..0.40))
        || lines.iter().any(|line| objective(line, "前往下半海域"))
    {
        return None;
    }
    let half = only(lines.iter().flat_map(|line| {
        [Half::First, Half::Second]
            .into_iter()
            .filter(|half| objective(line, half.objective()))
    }))?;
    Some((half, countdown(lines)?))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Scores {
    first: u32,
    second: u32,
    total: u32,
}

fn settlement(lines: &[Line]) -> Option<Scores> {
    let heading = |text| {
        only(
            lines
                .iter()
                .filter(|line| label(line, text, 0.27..0.74, 0.18..0.42)),
        )
    };
    heading("挑战结束")?;
    only(
        lines
            .iter()
            .filter(|line| label(line, "返回海墟", 0.19..0.48, 0.74..0.96)),
    )?;
    let half_score = |half: Half, band: Range<f32>| {
        let name = only(
            lines
                .iter()
                .filter(|line| label(line, half.name(), 0.22..0.43, band.clone())),
        )?;
        only(lines.iter().filter_map(|line| {
            ((0.56..0.79).contains(&line.x) && (line.y - name.y).abs() < 0.018)
                .then(|| integer(&compact(line)))
                .flatten()
        }))
    };
    let first = half_score(Half::First, 0.30_f32..0.48)?;
    let second = half_score(Half::Second, 0.47_f32..0.64)?;
    let total = only(lines.iter().filter_map(|line| {
        ((0.44..0.56).contains(&line.x) && (0.69..0.86).contains(&line.y))
            .then(|| integer(&compact(line)))
            .flatten()
    }))?;
    (first + second == total).then_some(Scores {
        first,
        second,
        total,
    })
}

#[derive(Clone, Copy)]
enum Route {
    Approach(usize, u32),
    Start(Point),
}

fn approach_distance(lines: &[Line], x: std::ops::Range<f32>) -> Option<u32> {
    let (point, metres) = only(lines.iter().filter_map(|line| {
        if !(0.20..0.77).contains(&line.y) {
            return None;
        }
        let distance = integer(compact(line).strip_suffix('米')?)?;
        Some((line.x, distance))
    }))?;
    (x.contains(&point) && (1..=12).contains(&metres)).then_some(metres)
}

fn handoff(lines: &[Line]) -> Option<Route> {
    if !hud(lines) || countdown(lines).is_some() {
        return None;
    }
    if lines.iter().any(|line| objective(line, "前往下半海域"))
        && lines.iter().any(|line| meter(line, "上半得分", 0.28..0.35))
    {
        return approach_distance(lines, 0.43..0.57).map(|distance| Route::Approach(0, distance));
    }

    only(lines.iter().filter_map(|line| {
        let title = compact(line);
        let chapter = title.strip_suffix("-下半")?;
        ((0.025..0.23).contains(&line.x)
            && (0.22..0.31).contains(&line.y)
            && STAGES.contains(&chapter))
        .then_some(chapter.to_owned())
    }))?;
    let instructions = "与回音之钥交互开启挑战";
    if !lines
        .iter()
        .any(|line| label(line, instructions, 0.025..0.25, 0.28..0.36))
    {
        return None;
    }
    if let Some((key, prompt, text)) = assist::f_prompt(lines) {
        return (text == "开启挑战").then_some(Route::Start(((key.x + prompt.x) / 2.0, prompt.y)));
    }
    approach_distance(lines, 0.46..0.60).map(|distance| Route::Approach(1, distance))
}

pub(super) fn run(
    io: &impl Control,
    max_minutes: u64,
    first: &FarmCombat,
    second: &FarmCombat,
) -> (StepStatus, String) {
    let mut sent = false;
    let result = battle_states(max_minutes, first, second)
        .and_then(|states| fight(io, states, Duration::from_secs(max_minutes * 60), &mut sent));
    match result {
        Ok(report) => (StepStatus::Success, report),
        Err(error) if error == "任务已取消" => (StepStatus::Cancelled, error),
        Err(error) if sent => (StepStatus::Unknown, error),
        Err(error) => (StepStatus::Failed, error),
    }
}

fn fight(
    io: &impl Control,
    mut states: [combat::State; 2],
    limit: Duration,
    sent: &mut bool,
) -> Result<String, String> {
    let started = Instant::now();
    let deadline = started + limit;
    let team_ocr = states.iter().any(combat::State::uses_team);
    let read = || {
        if team_ocr {
            io.read_combat_frame()
        } else {
            io.read(false).map(combat::Frame::from)
        }
    };
    let mut previous = read()?;
    let mut last_confirmed = None;
    let mut last_evidence = started;
    let mut walked = [None; 2];
    let mut started_second = false;
    let mut announced_transition = false;
    let mut sent_second = false;
    let mut observed_id = None;
    while Instant::now() < deadline {
        let fighting = last_confirmed
            .is_some_and(|half| states[usize::from(half == Half::Second)].profile_engaged());
        io.wait(if fighting { 150 } else { SAMPLE_MS })?;
        let current = read()?;
        combat::check_fault(&previous, &current)?;
        if Instant::now() >= deadline {
            break;
        }
        if let Some(scores) =
            settlement(&current).filter(|scores| settlement(&previous) == Some(*scores))
        {
            if !sent_second {
                return Err("已识别海墟结算，未核实本次下半场战斗辅助".into());
            }
            let report = format!(
                "已核实冥歌海墟结算 · 上半场 {} 分 · 下半场 {} 分 · 合计 {} 分",
                scores.first, scores.second, scores.total
            );
            states[1]
                .confirm_exit()
                .map_err(|error| format!("{report} · {error}"))?;
            return Ok(report);
        }
        if let Some(uid) = identity(&current) {
            if observed_id.as_ref().is_some_and(|prior| *prior != uid) {
                return Err("海墟战斗期间识别到不同的游戏内身份标识，已停止".into());
            }
            if identity(&previous) == Some(uid.clone()) {
                observed_id.get_or_insert(uid);
            }
        }
        if let (Some((old_half, old_time)), Some((half, time))) =
            (battle(&previous), battle(&current))
        {
            if observed_id.is_some() && half == old_half && old_time > time {
                if last_confirmed == Some(Half::Second) && half == Half::First {
                    return Err("已识别到新的上半场，本轮战斗辅助已停止".into());
                }
                if last_confirmed != Some(half) {
                    io.progress(&format!("已确认冥歌海墟{}，使用对应战斗方案", half.name()));
                    last_confirmed = Some(half);
                }
                last_evidence = Instant::now();
                let state = &mut states[usize::from(half == Half::Second)];
                // Leave enough time for the longest configured press before the half expires.
                let input = if time > 250 {
                    state.next_confirmed_arena(io, &previous, &current, started.elapsed())?
                } else {
                    None
                };
                if let Some(input) = input {
                    let mut released = false;
                    *sent = true;
                    let input_deadline = deadline
                        .min(Instant::now() + Duration::from_millis(u64::from(time - 100) * 10));
                    let result = input.send_combat_guarded(io, input_deadline, |lines| {
                        if identity(lines) == observed_id
                            && battle(lines).is_some_and(|(seen, time)| seen == half && time > 100)
                        {
                            Ok(())
                        } else {
                            released = true;
                            Err("海墟战斗画面变化，已松开重击".into())
                        }
                    });
                    if released {
                        previous = combat::Frame::from(Vec::new());
                        continue;
                    }
                    result?;
                    sent_second |= half == Half::Second;
                }
            }
        } else if last_confirmed == Some(Half::First) {
            match (handoff(&previous), handoff(&current)) {
                (
                    Some(Route::Approach(old_section, old)),
                    Some(Route::Approach(section, metres)),
                ) if section == old_section
                    && old == metres
                    && !started_second
                    && walked[section].is_none_or(|last| metres < last) =>
                {
                    if !announced_transition {
                        io.progress("上半场已结束，正在进入下半场");
                        announced_transition = true;
                    }
                    last_evidence = Instant::now();
                    walked[section] = Some(metres);
                    io.preflight()?;
                    *sent = true;
                    io.walk_forward(deadline.min(Instant::now() + APPROACH_TIME))?;
                }
                (Some(Route::Start(old)), Some(Route::Start(point)))
                    if !started_second && same(old, point) =>
                {
                    io.progress("已核实下半场的开启挑战提示");
                    last_evidence = Instant::now();
                    started_second = true;
                    io.preflight()?;
                    *sent = true;
                    io.key(b'F'.into())?;
                }
                _ => {}
            }
        }
        if last_evidence.elapsed() >= SCENE_TIMEOUT {
            return Err(
                "无法持续核实海墟场次、转场目标或结算，战斗辅助已停止。请检查当前画面。".into(),
            );
        }
        previous = current;
    }
    Err("已达到冥歌海墟运行时限，尚未核实结算".into())
}

#[cfg(test)]
mod tests {
    use super::super::{fixtures::Screens, tests::line};
    use super::*;
    use serde_json::json;

    fn health() -> Vec<Line> {
        vec![
            line("特征码：123456789", 0.94, 0.98),
            line("12000/12000", 0.49, 0.955),
        ]
    }

    fn battle_frame(half: Half, second: u32) -> Vec<Line> {
        let mut lines = health();
        lines.extend([
            line(half.objective(), 0.09, 0.264),
            line("累计积分：70", 0.092, 0.306),
            line("轮次：1/4", 0.070, 0.351),
            line("倒计时", 0.483, 0.112),
            line(&format!("01:{second:02}:00"), 0.50, 0.140),
        ]);
        lines
    }

    fn result_frame() -> Vec<Line> {
        vec![
            line("挑战结束", 0.50, 0.309),
            line("上半场", 0.324, 0.383),
            line("1410", 0.652, 0.386),
            line("下半场", 0.324, 0.549),
            line("1490", 0.651, 0.546),
            line("2900", 0.502, 0.796),
            line("返回海墟", 0.355, 0.874),
            line("继续挑战", 0.642, 0.874),
        ]
    }

    #[test]
    fn two_halves_use_independent_plans_and_leave_the_settlement_visible() {
        let io = Screens::default();
        let first: FarmCombat = serde_json::from_value(json!({
            "useResonanceSkill":false,"useEchoSkill":true
        }))
        .unwrap();
        let second: FarmCombat =
            serde_json::from_value(json!({"useResonanceSkill":false})).unwrap();
        let mut portal = health();
        portal.extend([
            line("前往下半海域", 0.09, 0.264),
            line("上半得分：1410", 0.09, 0.306),
            line("3米", 0.50, 0.38),
        ]);
        let mut prompt = health();
        prompt.extend([
            line("险滩-下半", 0.08, 0.264),
            line("与回音之钥交互开启挑战", 0.12, 0.306),
            line("F 开启挑战", 0.64, 0.52),
        ]);
        for second in (45..51).rev() {
            io.frames
                .borrow_mut()
                .push_back((battle_frame(Half::First, second), [false; 5]));
        }
        io.twice(portal, false);
        io.twice(prompt, false);
        for time in (45..51).rev() {
            io.frames
                .borrow_mut()
                .push_back((battle_frame(Half::Second, time), [false; 5]));
        }
        io.twice(result_frame(), false);
        let (status, message) = run(&io, 1, &first, &second);
        assert_eq!(status, StepStatus::Success, "{message}");
        assert!(message.contains("合计 2900 分"));
        assert_eq!(
            io.actions.borrow().as_slice(),
            [
                "click 0.5 0.5",
                "click 0.5 0.5",
                "click 0.5 0.5",
                "click 0.5 0.5",
                "key 81",
                "walk",
                "key 70",
                "click 0.5 0.5",
                "click 0.5 0.5",
                "click 0.5 0.5",
                "click 0.5 0.5",
                "click 0.5 0.5"
            ],
        );
    }

    #[test]
    fn ambiguous_conflicting_or_paid_scenes_are_input_free() {
        let one = battle_frame(Half::First, 50);
        let other = battle_frame(Half::Second, 49);
        let mut blocked = battle_frame(Half::First, 49);
        blocked.push(line("是否消耗结晶波片", 0.50, 0.52));
        let mut both = battle_frame(Half::First, 49);
        both.push(line(Half::Second.objective(), 0.09, 0.264));
        let mut stopped = battle_frame(Half::First, 49);
        stopped.pop();
        stopped.push(line("00:00:00", 0.50, 0.14));
        for current in [other, blocked, both, stopped, one.clone()] {
            let io = Screens::default();
            io.frames
                .borrow_mut()
                .extend([(one.clone(), [false; 5]), (current, [false; 5])]);
            let (status, _) = run(&io, 1, &FarmCombat::default(), &FarmCombat::default());
            assert_eq!(status, StepStatus::Failed);
            assert!(io.actions.borrow().is_empty());
        }
    }

    #[test]
    fn result_arithmetic_or_menu_prompts_cannot_substitute_for_actual_settlement() {
        let mut incorrect = result_frame();
        incorrect[5] = line("3000", 0.502, 0.796);
        assert!(settlement(&incorrect).is_none());
        let io = Screens::default();
        io.twice(result_frame(), false);
        let (status, _) = run(&io, 1, &FarmCombat::default(), &FarmCombat::default());
        assert_eq!(status, StepStatus::Failed);
        assert!(io.actions.borrow().is_empty());
    }
}
