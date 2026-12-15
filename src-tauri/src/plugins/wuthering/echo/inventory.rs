use super::{
    click, compact, discard_state, echo_identity, echo_state, enhance_page, exact, label_value,
    level, lock_state, point, stable, unequipped, unmarked, Control, EchoIdentity, EchoState,
    Failure, Line, Point, RunResult, PRIMARY,
};

#[derive(PartialEq)]
pub(super) enum Start {
    Detail(EchoState),
    Bag(Bag),
}

#[derive(PartialEq)]
pub(super) struct Bag {
    pub(super) filter: String,
    identity: EchoIdentity,
}

fn bag_filter(lines: &[Line]) -> Option<String> {
    let header =
        exact(lines, &["声骸背包"]) || (exact(lines, &["背包"]) && exact(lines, &["声骸"]));
    if !header || exact(lines, &["声骸强化", "获得声骸", "确认"]) {
        return None;
    }
    label_value(lines, &["当前筛选", "筛选状态"])
        .filter(|filter| !matches!(filter.as_str(), "全部" | "无" | "未筛选"))
}

fn matches_primary_filter(filter: &str, primary: &str) -> bool {
    let mut attributes = filter
        .split(['、', ',', '，', '/'])
        .filter(|name| PRIMARY.contains(name));
    attributes
        .next()
        .is_none_or(|first| first == primary || attributes.any(|name| name == primary))
}

fn selected(lines: &[Line]) -> Option<(Bag, Option<Point>)> {
    let filter = bag_filter(lines)?;
    if level(&label_value(lines, &["等级", "当前等级"])?) != Some(0)
        || !unequipped(lines)
        || !unmarked(lines)
    {
        return None;
    }
    let identity = echo_identity(lines)?;
    if !matches_primary_filter(&filter, &identity.primary) {
        return None;
    }
    Some((Bag { filter, identity }, Some(point(lines, &["培养"])?)))
}

pub(super) fn start(lines: &[Line]) -> Option<(Start, Option<Point>)> {
    if let Some(state) = enhance_page(lines) {
        return Some((Start::Detail(state), point(lines, &["阶段放入"])));
    }
    selected(lines).map(|(bag, button)| (Start::Bag(bag), button))
}

pub(super) fn open(
    io: &impl Control,
    ms: u64,
    bag: Bag,
    button: Option<Point>,
) -> Result<(EchoState, Option<Point>), String> {
    click(io, button, "培养")?;
    io.wait(ms)?;
    stable(io, ms, "同一声骸的强化页", |lines| {
        let state = enhance_page(lines)?;
        (state.identity == bag.identity && state.level == 0)
            .then(|| (state, point(lines, &["阶段放入"])))
    })
}

pub(super) fn next(
    io: &impl Control,
    ms: u64,
    current: &EchoState,
    expected_filter: &mut Option<String>,
) -> Result<Option<(EchoState, Option<Point>)>, String> {
    let (_, back) = stable(io, ms, "同一声骸强化页的返回入口", |lines| {
        (echo_state(lines)? == *current && !exact(lines, &["确认", "获得声骸"]))
            .then(|| ((), point(lines, &["返回背包", "返回"])))
    })?;
    if let Some(back) = back {
        io.click(back)?;
    } else {
        io.key(0x1b)?;
    }
    io.wait(ms)?;
    let ((filter, empty), candidate) = stable(
        io,
        ms,
        "已筛选的声骸背包及下一枚 +0 声骸",
        |lines| {
            let filter = bag_filter(lines)?;
            if expected_filter
                .as_ref()
                .is_some_and(|original| *original != filter)
            {
                return None;
            }
            if exact(lines, &["没有符合筛选条件的声骸", "无可强化声骸"]) {
                return Some(((filter, true), None));
            }
            // The left inventory grid contains item levels. Select a visible candidate, then
            // independently verify its details on the right before leaving the inventory.
            let candidate = lines
                .iter()
                .filter(|line| {
                    compact(line) == "+0"
                        && (0.07..0.62).contains(&line.x)
                        && (0.13..0.82).contains(&line.y)
                        && line.width < 0.055
                        && line.height < 0.06
                })
                .min_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)))?;
            Some(((filter, false), Some((candidate.x, candidate.y))))
        },
    )?;
    if empty {
        return Ok(None);
    }
    *expected_filter = Some(filter.clone());
    click(io, candidate, "+0 声骸")?;
    io.wait(ms)?;
    let (bag, button) = stable(io, ms, "筛选内下一枚未锁定的 +0 声骸", |lines| {
        let (bag, button) = selected(lines)?;
        (bag.filter == filter).then_some((bag, button))
    })?;
    open(io, ms, bag, button).map(Some)
}

pub(super) enum Mark {
    Lock,
    Discard,
}

pub(super) fn mark(
    io: &impl Control,
    ms: u64,
    state: &EchoState,
    action: Mark,
) -> RunResult<&'static str> {
    let (button_labels, result) = match action {
        Mark::Lock => (&["锁定", "锁定声骸"][..], "，已锁定"),
        Mark::Discard => (&["弃置", "标记弃置"][..], "，已标记弃置"),
    };
    let (_, button) = stable(
        io,
        ms,
        "同一声骸处于未锁定且未弃置状态",
        |lines| {
            (enhance_page(lines)? == *state).then_some(((), Some(point(lines, button_labels)?)))
        },
    )?;
    let uncertain = |error| Failure::unknown(format!("声骸标记结果待核对，{error}"));
    click(io, button, button_labels[0]).map_err(uncertain)?;
    io.wait(ms).map_err(uncertain)?;
    stable(io, ms, "同一声骸的标记结果", |lines| {
        let (lock, discard, conflicts) = match action {
            Mark::Lock => ("已锁定", "未弃置", ["未锁定", "已弃置"]),
            Mark::Discard => ("未锁定", "已弃置", ["已锁定", "未弃置"]),
        };
        (echo_state(lines)? == *state
            && lock_state(lines).as_deref() == Some(lock)
            && discard_state(lines).as_deref() == Some(discard)
            && !exact(lines, &conflicts))
        .then_some(((), None))
    })
    .map_err(uncertain)?;
    Ok(result)
}

pub(super) fn enhance_result(
    io: &impl Control,
    ms: u64,
    original: &EchoState,
    target_level: u8,
) -> Result<EchoState, String> {
    let verify = |lines: &[Line]| {
        let result = enhance_page(lines)?;
        (result.identity == original.identity
            && result.level == target_level
            && result.stats.starts_with(&original.stats))
        .then_some((result, None))
    };
    let (result, dismiss) = stable(
        io,
        ms,
        "同一声骸的升级等级及新增辅音属性或调谐回执",
        |lines| {
            if let Some((result, _)) = verify(lines) {
                return Some((Some(result), None));
            }
            if exact(lines, &["调谐成功"]) {
                return Some((
                    None,
                    Some(point(lines, &["点击任意位置返回", "点击空白处关闭"])?),
                ));
            }
            None
        },
    )?;
    if let Some(result) = result {
        return Ok(result);
    }
    click(io, dismiss, "关闭调谐回执")?;
    io.wait(ms)?;
    stable(io, ms, "同一声骸的升级等级及新增辅音属性", verify).map(|(state, _)| state)
}
