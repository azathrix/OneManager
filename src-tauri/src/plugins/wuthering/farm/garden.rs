use super::{
    compact, guide, guide_from, has, no_charge, press, quantity, receipt, Control, Line, Pair,
    Point,
};
use std::time::{Duration, Instant};

const BACK: &[&str] = &["返回主页", "返回乐园"];
const RESTART: &[&str] = &["再来一次", "重新挑战"];
const CLAIM: &[&str] = &["领取每周奖励", "一键领取"];

fn weekly_points(lines: &[Line]) -> Option<u32> {
    const LABELS: &[&str] = &[
        "本周积分",
        "每周积分",
        "周度游历值",
        "本周游历值",
        "周度游历经验",
    ];
    let mut values = lines.iter().filter_map(|l| {
        let text = compact(l);
        let label = LABELS.iter().find_map(|label| text.strip_prefix(label));
        let value = label.unwrap_or(&text).trim_start_matches([':', '：']);
        if let Some((points, total)) = quantity(value) {
            return (total == 6000 && points <= total && (label.is_some() || has(lines, LABELS)))
                .then_some(points);
        }
        let points = value.parse().ok()?;
        (points <= 6000 && label.is_some()).then_some(points)
    });
    let first = values.next()?;
    values.all(|value| value == first).then_some(first)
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
) -> Option<(&'static str, Point)> {
    if p.has(&["选择祝福"]) {
        if previous == Some("选择祝福") {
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
    if p.has(guide::names("周常乐园")) || p.both(|v| weekly_points(v).is_some()) {
        for label in ["开始游戏", "进入乐园", "继续游戏", "确认祝福"] {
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
) -> Result<String, String> {
    let first = Pair::read_encounter(io)?;
    let mut p = if first.has(guide::names("周常乐园")) {
        first
    } else {
        if first.failed()? {
            return Err("未确认失败结果属于周常乐园。".into());
        }
        guide_from(io, "周常乐园", first)?
    };
    let start = Instant::now();
    let mut previous = None;
    let mut last_points = None;
    let mut result_wait = false;
    let mut failed_attempts = 0;
    let mut idle = 0;
    while start.elapsed() < Duration::from_secs(minutes * 60) {
        if !p.both(no_charge) {
            return Err("乐园有额外费用，已停止。".into());
        }
        let points = weekly_points(&p.0).filter(|&n| Some(n) == weekly_points(&p.1));
        if points.zip(last_points).is_some_and(|(n, old)| n < old) {
            return Err("周常乐园的累计积分下降，已停止。".into());
        }
        last_points = points.or(last_points);
        let failed = p.failed()?;
        let result = p.has(&["本次结算", "游园结算", "挑战成功", "挑战完成", "挑战失败"]);
        let (key, point) = if points == Some(6000) {
            if result && p.button(BACK).is_some() {
                ("返回主页", p.button(BACK))
            } else {
                if !claim || p.has(&["奖励已全部领取", "全部领取完毕", "本周奖励已领取"])
                {
                    return Ok("周常乐园积分已满。".into());
                }
                p.act(io, CLAIM)?;
                let received = Pair::read(io)?;
                if !received.both(receipt)
                    && !received.has(&["奖励已全部领取", "全部领取完毕", "本周奖励已领取"])
                {
                    return Err("周常奖励状态不明，不会重试。".into());
                }
                return Ok("周常乐园积分已满，奖励已领取。".into());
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
            if result_wait && points.is_none() {
                return Err("已离开乐园结算，仍无法核对本周积分。".into());
            }
            result_wait = false;
            screen_action(&p, blessing, previous.map(|(label, _)| label))
                .map_or(("", None), |(label, point)| (label, Some(point)))
        };
        if let Some(point) = point {
            let current_day = day(&p.0).filter(|&n| Some(n) == day(&p.1));
            if previous == Some((key, current_day)) {
                return Err("乐园操作后没有检测到界面进展。".into());
            }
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
