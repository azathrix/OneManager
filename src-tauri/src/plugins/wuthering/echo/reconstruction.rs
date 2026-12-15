use super::{
    click, compact, exact, label_value, number, point, selected_fraction, stable,
    unique_label_value, Control, Line, Point,
};

fn cost(text: &[Line], limit: u8) -> Option<u32> {
    if exact(text, &["已锁定", "装备中", "已装备", "已弃置"]) {
        return None;
    }
    let count = selected_fraction(text, &["已选"], "10")?;
    let unlocked = label_value(text, &["已选锁定数"]).as_deref() == Some("0");
    let equipped = unique_label_value(text, &["已选装备数"]).ok()?;
    let consume = label_value(text, &["消耗", "消耗材料"])?;
    let quantity = consume
        .strip_prefix("调频仪")?
        .strip_prefix(['x', '×', '*'])?;
    (count > 0
        && count <= u32::from(limit)
        && unlocked
        && equipped.as_deref().is_none_or(|count| count == "0")
        && number(quantity) == Some(count))
    .then_some(count)
}

fn page(text: &[Line]) -> bool {
    exact(text, &["可对首条主音属性数据重构", "主音属性数据重构"])
        && !exact(
            text,
            &["可选主音属性", "确认", "已锁定", "装备中", "获得声骸"],
        )
}

fn target_label(text: &[Line]) -> Result<Option<String>, ()> {
    unique_label_value(text, &["目标主属性", "目标主音属性", "已选主音属性"])
}

fn target_matches(text: &[Line], target: &str) -> bool {
    target_label(text).ok().flatten().as_deref() == Some(target)
}

fn receipt(text: &[Line], count: u32, target: &str) -> bool {
    if !exact(text, &["获得声骸", "重构成功"]) {
        return false;
    }
    let Ok(total) = unique_label_value(text, &["重构成功数量", "已重构数量", "获得声骸数量"])
    else {
        return false;
    };
    if total
        .as_ref()
        .is_some_and(|total| number(total.trim_end_matches('个')) != Some(count))
    {
        return false;
    }
    let stat_rows = text.iter().filter(|line| compact(line) == target).count();
    stat_rows == count as usize || (total.is_some() && target_matches(text, target))
}

fn select_target(
    io: &impl Control,
    ms: u64,
    opening: Option<Point>,
    target: &str,
    count: u32,
    limit: u8,
) -> Result<Option<Point>, String> {
    click(io, opening, "选择主音属性")?;
    io.wait(ms)?;
    let is_picker = |text: &[Line]| exact(text, &["可选主音属性", "选择主音属性"]);
    let (_, option) = stable(io, ms, "主音属性面板内的目标词条", |text| {
        is_picker(text).then_some(((), Some(point(text, &[target])?)))
    })?;
    click(io, option, "目标主音属性")?;
    io.wait(ms)?;
    let committed = |text: &[Line]| {
        (page(text) && cost(text, limit) == Some(count) && target_matches(text, target))
            .then_some(((), Some(point(text, &["数据重构"])?)))
    };
    let (direct, button) = stable(
        io,
        ms,
        "已应用的主音属性或已选属性的确认",
        |text| {
            if let Some(((), button)) = committed(text) {
                return Some((true, button));
            }
            (is_picker(text) && target_matches(text, target))
                .then_some((false, Some(point(text, &["确认", "确认主音属性"])?)))
        },
    )?;
    if direct {
        return Ok(button);
    }
    click(io, button, "确认主音属性")?;
    io.wait(ms)?;
    stable(io, ms, "已应用的目标主属性与原材料预览", committed).map(|(_, button)| button)
}

pub(super) fn run(io: &impl Control, ms: u64, target: &str, limit: u8) -> Result<String, String> {
    let ((count, ready), mut action) = stable(
        io,
        ms,
        "主音重构页、所选声骸、调频仪消耗和主属性入口",
        |text| {
            if !page(text) {
                return None;
            }
            let count = cost(text, limit)?;
            let selected = target_label(text).ok()?;
            let ready = selected.as_deref() == Some(target);
            let button = if ready {
                point(text, &["数据重构"])
            } else {
                point(text, &["选择主音属性", "选择主属性"])
            }?;
            Some(((count, ready), Some(button)))
        },
    )?;
    if !ready {
        action = select_target(io, ms, action, target, count, limit)?;
    }
    io.progress(&format!(
        "核对 {count} 个未锁定声骸，目标主属性为{target}，消耗 {count} 个调频仪"
    ));
    click(io, action, "数据重构")?;
    io.wait(ms)?;
    let confirmed = |text: &[Line]| receipt(text, count, target).then_some(((), None));
    let uncertain = |error| format!("主属性重构结果待核对，{error}");
    let (complete, confirm) = stable(
        io,
        ms,
        "重构回执或原数量、属性与费用的确认",
        |text| {
            if confirmed(text).is_some() {
                return Some((true, None));
            }
            (exact(text, &["确认数据重构", "数据重构确认"])
                && cost(text, limit) == Some(count)
                && target_matches(text, target))
            .then_some((false, Some(point(text, &["确认"])?)))
        },
    )
    .map_err(uncertain)?;
    if !complete {
        click(io, confirm, "确认数据重构")?;
        io.wait(ms)?;
        stable(io, ms, "重构数量与所得主属性", confirmed).map_err(uncertain)?;
    }
    Ok(format!("提交 {count} 个声骸，已核对主属性为{target}"))
}
