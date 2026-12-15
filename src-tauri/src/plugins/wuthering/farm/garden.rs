use super::super::{benefits, daily_page};
use super::{
    assist, compact, exact, guide, has, no_charge, one, quantity, receipt, same, Control, Line,
    Pair, Point, StepStatus,
};
use std::cell::Cell;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

const PAGE: &str = "周常乐园";
const CAP: u32 = 6000;
const WAIT_LIMIT: usize = 10;
const TIMEOUT: &str = "达到乐园时长上限，已停止后续操作。";
const BACK: &[&str] = &["返回主页", "返回乐园"];
const RESTART: &[&str] = &["再来一次", "重新挑战"];
const CLAIMED: &[&str] = &["奖励已全部领取", "全部领取完毕", "本周奖励已领取"];
const WEEKLY_REWARDS: &[&str] = &["每周奖励", "本周奖励", "周度游历奖励", "周度奖励"];
const WEEKLY_CLAIM: &[&str] = &[
    "领取每周奖励",
    "领取本周奖励",
    "领取周度奖励",
    "领取周度游历奖励",
];
const START: &[&str] = &["开始游戏", "进入乐园", "继续游戏"];
const BLESSING: &[&str] = &["选择祝福", "更换祝福", "祝福"];

fn within(deadline: Instant) -> Result<(), String> {
    (Instant::now() < deadline)
        .then_some(())
        .ok_or_else(|| TIMEOUT.into())
}

fn pause(io: &impl Control, deadline: Instant, ms: u64) -> Result<(), String> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    let delay = remaining.as_millis().min(u128::from(ms)) as u64;
    if delay == 0 {
        return Err(TIMEOUT.into());
    }
    io.wait(delay)
}

fn click(io: &impl Control, deadline: Instant, point: Point) -> Result<(), String> {
    within(deadline)?;
    io.click(point)?;
    pause(io, deadline, 900)
}

fn key(io: &impl Control, deadline: Instant, key: u16) -> Result<(), String> {
    within(deadline)?;
    io.key(key)?;
    pause(io, deadline, 900)
}

fn read(io: &impl Control, deadline: Instant) -> Result<Pair, String> {
    within(deadline)?;
    let screen = Pair::read_encounter(io)?;
    within(deadline)?;
    if !screen.both(no_garden_charge) {
        return Err("乐园出现额外费用提示，已停止。".into());
    }
    Ok(screen)
}

fn no_garden_charge(lines: &[Line]) -> bool {
    let daily = daily_page(lines);
    lines.iter().all(|line| {
        if no_charge(std::slice::from_ref(line)) {
            return true;
        }
        daily
            && line.x < 0.60
            && (0.15..0.80).contains(&line.y)
            && compact(line)
                .strip_prefix("消耗")
                .and_then(|text| text.strip_suffix("点结晶波片"))
                .is_some_and(|number| number.parse::<u16>().is_ok())
    })
}

fn wait_for(
    io: &impl Control,
    deadline: Instant,
    ready: impl Fn(&Pair) -> bool,
    reason: &str,
) -> Result<Pair, String> {
    for _ in 0..WAIT_LIMIT {
        let screen = read(io, deadline)?;
        if ready(&screen) {
            return Ok(screen);
        }
        pause(io, deadline, 500)?;
    }
    Err(reason.into())
}

fn guide_page(lines: &[Line]) -> bool {
    daily_page(lines)
        || lines.iter().any(|line| {
            line.x < 0.40
                && line.y < 0.18
                && matches!(compact(line).as_str(), "索拉指南" | "索拉指引" | "周度游历")
        })
}

fn garden_name(text: &str) -> bool {
    guide::names(PAGE).contains(&text) || text == "幻梦游园・狂想"
}

fn garden_title(lines: &[Line]) -> bool {
    lines.iter().any(|line| {
        (line.y < 0.115 || (line.x >= 0.2 && line.y <= 0.21)) && garden_name(&compact(line))
    })
}

fn weekly_guide(lines: &[Line]) -> bool {
    guide_page(lines)
        && lines
            .iter()
            .any(|line| line.y < 0.25 && compact(line) == "周度游历")
        && (exact(lines, WEEKLY_REWARDS)
            || exact(lines, &["游历值"])
            || lines
                .iter()
                .any(|line| garden_name(&compact(line)) && line.y > 0.22))
}

fn front_page(lines: &[Line]) -> bool {
    weekly_guide(lines) || (!guide_page(lines) && garden_title(lines))
}

fn world(lines: &[Line]) -> bool {
    assist::play_hud(lines) && assist::clear_center(lines, &[])
}

fn weekly_points(lines: &[Line]) -> Option<u32> {
    const LABELS: &[&str] = &[
        "本周积分",
        "每周积分",
        "周度游历值",
        "本周游历值",
        "周度游历经验",
        "游历值",
    ];
    let mut values = lines.iter().filter_map(|label| {
        let text = compact(label);
        let rest = LABELS.iter().find_map(|name| {
            if *name == "游历值" && (!front_page(lines) || settlement(lines)) {
                return None;
            }
            text.strip_prefix(name)
        })?;
        let value = rest.trim_start_matches([':', '：']);
        Some(if value.is_empty() {
            let mut nearby = lines.iter().filter_map(|other| {
                (other.x > label.x && other.x - label.x < 0.18 && (other.y - label.y).abs() < 0.03)
                    .then(|| points_value(&compact(other)))?
            });
            nearby.next().filter(|_| nearby.next().is_none())
        } else {
            points_value(value)
        })
    });
    if let Some(first) = values.next() {
        return first.filter(|_| values.next().is_none());
    }

    // The standalone entrance can show the capped fraction without a text label.
    if !front_page(lines) {
        return None;
    }
    let mut footer = lines.iter().filter_map(|line| {
        ((0.10..0.29).contains(&line.x) && (0.79..0.96).contains(&line.y))
            .then(|| quantity(&compact(line)))?
            .filter(|&(points, cap)| cap == CAP && points <= cap)
            .map(|(points, _)| points)
    });
    let first = footer.next()?;
    footer.next().is_none().then_some(first)
}

fn points_value(text: &str) -> Option<u32> {
    let points = if let Some((points, total)) = quantity(text) {
        (total == CAP).then_some(points)?
    } else {
        text.parse().ok()?
    };
    (points <= CAP).then_some(points)
}

fn points(screen: &Pair) -> Option<u32> {
    weekly_points(&screen.0).filter(|&value| Some(value) == weekly_points(&screen.1))
}

fn entry(screen: &Pair) -> Option<Point> {
    const ENTRY: &[&str] = &["前往", "前往挑战", "进入乐园", "参与", "挑战"];
    screen.target(|lines| {
        if guide_page(lines) {
            let (_, title_y) = one(lines, |line| line.y > 0.22 && garden_name(&compact(line)))?;
            return one(lines, |line| {
                line.x > 0.55
                    && (line.y - title_y).abs() < 0.075
                    && ENTRY.contains(&compact(line).as_str())
            });
        }
        if garden_title(lines) {
            return one(lines, |line| {
                line.x > 0.62 && line.y > 0.70 && ENTRY.contains(&compact(line).as_str())
            });
        }
        None
    })
}

fn guide_action(screen: &Pair) -> Option<(bool, Point)> {
    let in_guide = guide_page(&screen.0);
    if in_guide != guide_page(&screen.1) {
        return None;
    }
    let target = entry(screen).or_else(|| in_guide.then(|| guide::tab(screen, PAGE)).flatten())?;
    Some((in_guide, target))
}

fn ready_to_start(screen: &Pair) -> bool {
    screen.both(front_page)
        && (points(screen) == Some(CAP)
            || (!screen.both(guide_page)
                && (screen.button(START).is_some() || entry(screen).is_none())))
}

fn open(io: &impl Control, deadline: Instant, mut screen: Pair) -> Result<Pair, String> {
    if screen.both(world) && !screen.both(front_page) {
        key(io, deadline, 0x71)?;
        screen = wait_for(
            io,
            deadline,
            |screen| screen.both(guide_page) || screen.both(front_page),
            "未确认索拉指南已经打开。",
        )?;
    }

    let mut visited = Vec::new();
    for _ in 0..5 {
        if screen.failed()? || settlement(&screen.0) || settlement(&screen.1) {
            return Err("未确认结算画面属于本次周常乐园。".into());
        }
        if ready_to_start(&screen) {
            return Ok(screen);
        }

        let (in_guide, point) = guide_action(&screen).ok_or("未连续确认指南中的周常乐园入口。")?;
        if visited
            .iter()
            .any(|&(same_page, old)| same_page == in_guide && same(old, point))
        {
            return Err("指南操作后未能打开周常乐园。".into());
        }
        visited.push((in_guide, point));
        click(io, deadline, point)?;
        screen = wait_for(
            io,
            deadline,
            |screen| {
                ready_to_start(screen)
                    || guide_action(screen)
                        .is_some_and(|(guide, next)| guide != in_guide || !same(next, point))
            },
            "未确认周常乐园入口已切换。",
        )?;
    }
    Err("未能在指南内打开周常乐园。".into())
}

fn day(lines: &[Line]) -> Option<u8> {
    let mut days = lines.iter().filter_map(|l| {
        compact(l)
            .strip_prefix('第')?
            .strip_suffix('天')?
            .parse()
            .ok()
    });
    let first = days.next()?;
    days.all(|value| value == first).then_some(first)
}

fn known_day(screen: &Pair) -> Option<u8> {
    day(&screen.0).filter(|&n| Some(n) == day(&screen.1))
}

fn blessing_card(screen: &Pair, preference: &str) -> Option<Point> {
    let choose = |lines: &[Line]| {
        let mut cards = lines
            .iter()
            .filter_map(|line| {
                let name = compact(line);
                let eligible = (0.22..0.78).contains(&line.y)
                    && line.height < 0.08
                    && line.width < 0.36
                    && !matches!(name.as_str(), "选择祝福" | "确认祝福" | "已选择祝福")
                    && name.contains("祝福");
                eligible.then(|| {
                    let priority = match preference {
                        "第一项" => 0,
                        color if name.contains(color) => 0,
                        _ if name.contains("金色") || name.contains("紫色") => 1,
                        _ => 2,
                    };
                    (priority, name, (line.x, line.y))
                })
            })
            .collect::<Vec<_>>();
        cards.sort_by(|a, b| a.2 .0.total_cmp(&b.2 .0));
        if cards
            .windows(2)
            .any(|pair| pair[1].2 .0 - pair[0].2 .0 < 0.05)
        {
            return None;
        }
        cards.into_iter().min_by_key(|(priority, _, _)| *priority)
    };
    let (_, name, first) = choose(&screen.0)?;
    let (_, observed, last) = choose(&screen.1)?;
    (name == observed && same(first, last)).then_some(last)
}

fn blessing_picker(screen: &Pair) -> bool {
    screen.both(|lines| {
        lines
            .iter()
            .any(|line| line.y < 0.35 && compact(line) == "选择祝福")
    })
}

fn playing(screen: &Pair) -> bool {
    known_day(screen).is_some()
        || screen.both(|lines| {
            exact(
                lines,
                &[
                    "乐园券",
                    "选择声骸",
                    "选择上场声骸",
                    "结算乐园券",
                    "选择珍品道具",
                    "奇缘异梦",
                ],
            )
        })
}

fn screen_action(
    p: &Pair,
    blessing: &str,
    previous: Option<&str>,
    confirm_before_selection: bool,
    ready: bool,
    blessing_opened: bool,
) -> Option<(&'static str, Point)> {
    if blessing_picker(p) {
        if previous == Some("确认祝福") {
            return None;
        }
        if previous == Some("选择祝福") {
            if confirm_before_selection && !p.both(|lines| exact(lines, &["已选择祝福"])) {
                return None;
            }
            return p.button(&["确认祝福"]).map(|point| ("确认祝福", point));
        }
        return blessing_card(p, blessing).map(|point| ("选择祝福", point));
    }
    if playing(p) {
        for label in [
            "确认跳过",
            "不感兴趣",
            "进入下一天",
            "下一天",
            "继续游戏",
            "继续挑战",
        ] {
            if let Some(point) = p.button(&[label]) {
                return Some((label, point));
            }
        }
    }
    if ready {
        if let Some(point) = (!blessing_opened).then(|| p.button(BLESSING)).flatten() {
            return Some(("打开祝福", point));
        }
        return p.button(START).map(|point| ("开始挑战", point));
    }
    None
}

fn settlement(lines: &[Line]) -> bool {
    exact(
        lines,
        &["本次结算", "游园结算", "挑战成功", "挑战完成", "挑战失败"],
    )
}

fn settled_home(screen: &Pair) -> bool {
    screen.both(|lines| front_page(lines) && !settlement(lines))
        && points(screen).is_some()
        && !blessing_picker(screen)
}

fn claim_weekly(
    io: &impl Control,
    deadline: Instant,
    screen: &Pair,
    pending_receipt: &Cell<bool>,
) -> Result<Option<Pair>, String> {
    if !screen.both(|lines| {
        lines.iter().map(compact).all(|text| {
            !text.ends_with("奖励")
                || WEEKLY_REWARDS.contains(&text.as_str())
                || WEEKLY_CLAIM.contains(&text.as_str())
        })
    }) {
        return Err("奖励区域混杂，无法核对周奖励领取入口。".into());
    }
    let scoped = screen.both(|lines| exact(lines, WEEKLY_REWARDS));
    if screen.both(|lines| exact(lines, &["本周奖励已领取"]))
        || (scoped && screen.both(|lines| exact(lines, CLAIMED)))
    {
        return Ok(None);
    }
    if [&screen.0, &screen.1]
        .into_iter()
        .any(|lines| exact(lines, CLAIMED) || receipt(lines))
    {
        return Err("未确认现有奖励提示属于周度奖励。".into());
    }
    let point = screen
        .button(WEEKLY_CLAIM)
        .ok_or("未确认唯一的周奖励领取入口。")?;

    within(deadline)?;
    pending_receipt.set(true);
    let unclear = |reason| format!("周常奖励状态不明，不会重试。{reason}");
    click(io, deadline, point).map_err(unclear)?;
    let received = wait_for(
        io,
        deadline,
        |screen| {
            screen.both(|lines| {
                !has(
                    lines,
                    &["未领取", "未获得", "领取失败", "确认领取", "奖励预览"],
                ) && (receipt(lines) || exact(lines, CLAIMED))
            })
        },
        "未核实周度奖励的回执。",
    )
    .map_err(unclear)?;
    pending_receipt.set(false);
    Ok(Some(received))
}

fn finish(
    io: &impl Control,
    deadline: Instant,
    screen: Pair,
    received: Option<Pair>,
) -> Result<(), String> {
    let current = if let Some(received) = received {
        if settled_home(&received) || received.both(world) {
            received
        } else {
            if let Some(point) = benefits::receipt_dismiss([&received.0, &received.1]) {
                click(io, deadline, point)?;
            }
            wait_for(
                io,
                deadline,
                |screen| settled_home(screen) || screen.both(guide_page) || screen.both(world),
                "未确认周奖励回执已关闭。",
            )?
        }
    } else {
        screen
    };
    if current.both(world) {
        return Ok(());
    }
    if !current.both(guide_page) {
        if !settled_home(&current) {
            return Err("未核实乐园主页，无法返回指南。".into());
        }
        if let Some(point) = current.button(&["退出乐园", "返回指南"]) {
            click(io, deadline, point)?;
        } else {
            key(io, deadline, 0x1b)?;
        }
        let guide = wait_for(
            io,
            deadline,
            |screen| screen.both(guide_page) || screen.both(world),
            "未确认退出乐园后返回索拉指南或大世界。",
        )?;
        if guide.both(world) {
            return Ok(());
        }
    }
    key(io, deadline, 0x1b)?;
    wait_for(
        io,
        deadline,
        |screen| screen.both(world),
        "未确认已返回大世界。",
    )?;
    Ok(())
}

pub(super) fn run(
    io: &impl Control,
    minutes: u64,
    claim: bool,
    blessing: &str,
    pending_receipt: &Cell<bool>,
) -> Result<(StepStatus, String), String> {
    let deadline = Instant::now() + Duration::from_secs(minutes * 60);
    run_until(io, deadline, claim, blessing, pending_receipt)
}

fn run_until(
    io: &impl Control,
    deadline: Instant,
    claim: bool,
    blessing: &str,
    pending_receipt: &Cell<bool>,
) -> Result<(StepStatus, String), String> {
    let mut p = open(io, deadline, read(io, deadline)?)?;
    let mut previous = None;
    let mut last_points = None;
    let mut failed_attempts = 0;
    let mut idle = 0;
    let mut started = false;
    let mut blessing_opened = false;
    let mut confirm_before_selection = false;
    loop {
        within(deadline)?;
        let lobby = p.both(front_page);
        let result = settlement(&p.0);
        let current_points = (lobby || result).then(|| points(&p)).flatten();
        if current_points
            .zip(last_points)
            .is_some_and(|(n, old)| n < old)
        {
            return Err("周常乐园的累计积分下降，已停止。".into());
        }
        let failed = p.failed()?;
        if result != settlement(&p.1) || (failed && !result) {
            return Err("未能连续核实同一乐园结算页。".into());
        }
        if lobby && !result && current_points.is_none() && !blessing_picker(&p) {
            return Err("无法连续核对乐园主页的本周积分。".into());
        }

        if result {
            let back = p.button(BACK).ok_or("未核实乐园结算页的返回入口。")?;
            failed_attempts = if failed { failed_attempts + 1 } else { 0 };
            let exhausted = failed_attempts > 2;
            let retry = !exhausted
                && current_points.is_some_and(|n| n < CAP)
                && (failed || current_points != last_points);
            if let Some(restart) = p.button(RESTART).filter(|_| retry) {
                click(io, deadline, restart)?;
                p = wait_for(
                    io,
                    deadline,
                    |next| {
                        settled_home(next)
                            || playing(next)
                            || blessing_picker(next)
                            || (next.both(settlement)
                                && points(next).is_some_and(|n| Some(n) != current_points))
                    },
                    "乐园重开后未确认界面进展。",
                )?;
            } else {
                click(io, deadline, back)?;
                p = wait_for(
                    io,
                    deadline,
                    settled_home,
                    "离开结算后未核实乐园主页和本周积分。",
                )?;
                let reached = points(&p);
                if reached != Some(CAP) && (exhausted || (!failed && reached == last_points)) {
                    let message = if exhausted {
                        "周常乐园已达到失败恢复上限。"
                    } else {
                        "本轮完成后未核实新增周积分，已停止。"
                    };
                    return match finish(io, deadline, p, None) {
                        Ok(()) => Err(format!("{message}已返回大世界。")),
                        Err(reason) => Err(format!("{message}{reason}")),
                    };
                }
                if p.both(guide_page) && reached.is_some_and(|n| n < CAP) {
                    p = open(io, deadline, p)?;
                }
            }
            last_points = current_points.or(last_points);
            previous = None;
            blessing_opened = false;
            idle = 0;
            continue;
        }

        if lobby && current_points == Some(CAP) {
            if !settled_home(&p) {
                return Err("周积分已满，当前界面未核实为可退出的乐园主页。".into());
            }
            let received = if claim {
                claim_weekly(io, deadline, &p, pending_receipt)?
            } else {
                None
            };
            let claimed = received.is_some();
            let summary = if claimed {
                "周常乐园积分已满，奖励已领取。"
            } else {
                "周常乐园积分已满。"
            };
            finish(io, deadline, p, received).map_err(|reason| format!("{summary}{reason}"))?;
            let status = if started || claimed {
                StepStatus::Success
            } else {
                StepStatus::Skipped
            };
            return Ok((status, format!("{summary}已返回大世界。")));
        }

        last_points = current_points.or(last_points);
        if let Some((action, point)) = screen_action(
            &p,
            blessing,
            previous.map(|(label, _)| label),
            confirm_before_selection,
            lobby && current_points.is_some_and(|n| n < CAP),
            blessing_opened,
        ) {
            let current_day = known_day(&p);
            if previous == Some((action, current_day)) {
                return Err("乐园操作后没有检测到界面进展。".into());
            }
            if action == "选择祝福" {
                confirm_before_selection = p.button(&["确认祝福"]).is_some();
            }
            blessing_opened |= action == "确认祝福";
            started |= action == "开始挑战";
            previous = Some((action, current_day));
            click(io, deadline, point)?;
            idle = 0;
        } else {
            idle += 1;
            if idle >= WAIT_LIMIT {
                return Err("无法确认周常乐园的操作阶段。".into());
            }
            pause(io, deadline, 500)?;
        }
        p = read(io, deadline)?;
    }
}
