use super::{
    compact, exact, guide_from, no_charge, press, quantity, receipt, selected_page, Control, Line,
    Pair, Point, StepStatus,
};
use std::cell::Cell;
use std::time::{Duration, Instant};

const BACK: &[&str] = &["返回主页", "返回乐园"];
const RESTART: &[&str] = &["再来一次", "重新挑战"];
const CLAIMED: &[&str] = &["奖励已全部领取", "全部领取完毕", "本周奖励已领取"];

fn weekly_points(lines: &[Line]) -> Option<u32> {
    const LABELS: &[&str] = &[
        "本周积分",
        "每周积分",
        "周度游历值",
        "本周游历值",
        "周度游历经验",
    ];
    let mut values = lines.iter().filter_map(|label| {
        let text = compact(label);
        let rest = LABELS.iter().find_map(|name| text.strip_prefix(name))?;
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
    let first = values.next()??;
    values.next().is_none().then_some(first)
}

fn points_value(text: &str) -> Option<u32> {
    let points = if let Some((points, total)) = quantity(text) {
        (total == 6000).then_some(points)?
    } else {
        text.parse().ok()?
    };
    (points <= 6000).then_some(points)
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

fn blessing_card(screen: &Pair, preference: &str) -> Option<Point> {
    screen.target(|lines| {
        let mut cards = lines
            .iter()
            .filter(|l| {
                let text = compact(l);
                (0.22..0.78).contains(&l.y)
                    && l.height < 0.08
                    && !matches!(text.as_str(), "选择祝福" | "确认祝福" | "已选择祝福")
                    && text.contains("祝福")
                    && (preference == "第一项" || text.contains(preference))
            })
            .collect::<Vec<_>>();
        cards.sort_by(|l, r| l.x.total_cmp(&r.x));
        let first = cards.first()?;
        if cards.get(1).is_some_and(|next| next.x - first.x < 0.05) {
            return None;
        }
        Some((first.x, first.y))
    })
}

fn screen_action(
    p: &Pair,
    blessing: &str,
    previous: Option<&str>,
    confirm_before_selection: bool,
    ready: bool,
) -> Option<(&'static str, Point)> {
    if p.has(&["选择祝福"]) {
        if previous == Some("选择祝福") {
            if confirm_before_selection && !p.has(&["已选择祝福"]) {
                return None;
            }
            return p.button(&["确认祝福"]).map(|point| ("确认祝福", point));
        }
        return blessing_card(p, blessing).map(|point| ("选择祝福", point));
    }
    if p.has(&[
        "乐园券",
        "选择声骸",
        "选择上场声骸",
        "结算乐园券",
        "选择祝福",
    ]) {
        for label in ["确认跳过", "进入下一天", "下一天", "继续游戏", "继续挑战"]
        {
            if let Some(point) = p.button(&[label]) {
                return Some((label, point));
            }
        }
    }
    if ready {
        for label in ["开始游戏", "进入乐园", "继续游戏"] {
            if let Some(point) = p.button(&[label]) {
                return Some((label, point));
            }
        }
    }
    None
}

pub(super) fn run(
    io: &impl Control,
    minutes: u64,
    claim: bool,
    blessing: &str,
    pending_receipt: &Cell<bool>,
) -> Result<(StepStatus, String), String> {
    let deadline = Instant::now() + Duration::from_secs(minutes * 60);
    let first = Pair::read_encounter(io)?;
    let mut p = if first.both(|v| selected_page(v, "周常乐园")) {
        first
    } else {
        if first.failed()? {
            return Err("未确认失败结果属于周常乐园。".into());
        }
        guide_from(io, "周常乐园", first)?
    };
    let mut previous = None;
    let mut last_points = None;
    let mut result_wait = false;
    let mut failed_attempts = 0;
    let mut idle = 0;
    let mut started = false;
    let mut confirm_before_selection = false;
    while Instant::now() < deadline {
        if !p.both(no_charge) {
            return Err("乐园有额外费用，已停止。".into());
        }
        let points = weekly_points(&p.0).filter(|&n| Some(n) == weekly_points(&p.1));
        let lobby = p.both(|v| selected_page(v, "周常乐园"));
        if points.zip(last_points).is_some_and(|(n, old)| n < old) {
            return Err("周常乐园的累计积分下降，已停止。".into());
        }
        let failed = p.failed()?;
        let result = p.has(&["本次结算", "游园结算", "挑战成功", "挑战完成", "挑战失败"]);
        if result_wait && (result || !lobby || points.is_none()) {
            return Err("离开结算后未核实乐园主页和本周积分。".into());
        }
        if lobby && !result && points.is_none() {
            return Err("无法连续核对乐园主页的本周积分。".into());
        }
        let (key, point) = if points == Some(6000) {
            if result {
                let back = p
                    .button(BACK)
                    .ok_or("积分已满，未核实返回乐园主页的入口。")?;
                result_wait = true;
                ("返回主页", Some(back))
            } else {
                if !lobby {
                    return Err("积分已满，未核实乐园主页。".into());
                }
                let status = if started {
                    StepStatus::Success
                } else {
                    StepStatus::Skipped
                };
                if !claim || p.both(|v| exact(v, CLAIMED)) {
                    return Ok((status, "周常乐园积分已满。".into()));
                }
                let point = p
                    .button(&["领取每周奖励"])
                    .or_else(|| {
                        p.both(|v| exact(v, &["每周奖励", "本周奖励", "周度游历奖励"]))
                            .then(|| p.button(&["一键领取"]))?
                    })
                    .ok_or("未确认唯一的周奖励领取入口。")?;
                if Instant::now() >= deadline {
                    break;
                }
                pending_receipt.set(true);
                let unclear = |reason| format!("周常奖励状态不明，不会重试。{reason}");
                press(io, point).map_err(unclear)?;
                let received = Pair::read(io).map_err(unclear)?;
                if !received.both(|v| no_charge(v) && (receipt(v) || exact(v, CLAIMED))) {
                    return Err(unclear(String::new()));
                }
                pending_receipt.set(false);
                return Ok((StepStatus::Success, "周常乐园积分已满，奖励已领取。".into()));
            }
        } else if result {
            let can_continue = points.is_some_and(|n| n < 6000);
            if can_continue && p.button(RESTART).is_some() && p.button(BACK).is_some() {
                if failed {
                    failed_attempts += 1;
                    if failed_attempts > 2 {
                        return Err("周常乐园已达到失败恢复上限。".into());
                    }
                } else {
                    if points.zip(last_points).is_some_and(|(now, old)| now <= old) {
                        return Err("本轮完成后未核实新增周积分，已停止。".into());
                    }
                    failed_attempts = 0;
                }
                ("重新开始", p.button(RESTART))
            } else if !result_wait && p.button(BACK).is_some() {
                result_wait = true;
                ("返回主页", p.button(BACK))
            } else {
                return Err("无法核对乐园结算积分和下一步入口。".into());
            }
        } else {
            result_wait = false;
            screen_action(
                &p,
                blessing,
                previous.map(|(label, _)| label),
                confirm_before_selection,
                lobby && points.is_some_and(|n| n < 6000),
            )
            .map_or(("", None), |(label, point)| (label, Some(point)))
        };
        last_points = points.or(last_points);
        if let Some(point) = point {
            let current_day = day(&p.0).filter(|&n| Some(n) == day(&p.1));
            if previous == Some((key, current_day)) {
                return Err("乐园操作后没有检测到界面进展。".into());
            }
            if Instant::now() >= deadline {
                break;
            }
            if key == "选择祝福" {
                confirm_before_selection = p.button(&["确认祝福"]).is_some();
            }
            started = true;
            previous = Some((key, current_day));
            press(io, point)?;
            idle = 0;
        } else {
            idle += 1;
            if idle >= 10 {
                return Err("无法确认周常乐园的操作阶段。".into());
            }
            io.wait(500)?;
        }
        p = Pair::read_encounter(io)?;
    }
    Err("达到乐园时长上限，未确认周积分已满。".into())
}
