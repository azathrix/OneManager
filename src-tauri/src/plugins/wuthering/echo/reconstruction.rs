use super::{
    click, compact, exact, label_value, number, point, selected_fraction,
    selection_protection_matches, stable, unique_label_value, Control, EchoIdentity, Failure, Line,
    Point, RunResult, ECHO_NAME, MAIN_STAT, PRIMARY,
};

fn identities(text: &[Line], count: usize) -> Option<Vec<EchoIdentity>> {
    let mut rows: Vec<_> = text
        .iter()
        .filter_map(|line| {
            let content = compact(line);
            let (label, value) = content.split_once([':', '：'])?;
            (ECHO_NAME.contains(&label) || MAIN_STAT.contains(&label))
                .then(|| (line, ECHO_NAME.contains(&label), value.to_owned()))
        })
        .collect();
    if rows.len() != 2 * count
        || rows
            .iter()
            .any(|(line, _, _)| !line.x.is_finite() || !line.y.is_finite())
    {
        return None;
    }
    rows.sort_by(|(a, _, _), (b, _, _)| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    let mut echoes = Vec::with_capacity(count);
    for pair in rows.as_chunks::<2>().0 {
        let [(name_row, true, name), (stat_row, false, primary)] = pair else {
            return None;
        };
        if name_row.x == stat_row.x && name_row.y == stat_row.y
            || name.is_empty()
            || !PRIMARY.contains(&primary.as_str())
        {
            return None;
        }
        echoes.push(EchoIdentity {
            name: name.clone(),
            primary: primary.clone(),
        });
    }
    echoes.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    // With the same visible name, the result cannot be assigned to the original object.
    if echoes.windows(2).any(|pair| pair[0].name == pair[1].name) {
        return None;
    }
    Some(echoes)
}

fn selected(text: &[Line], limit: u8) -> Option<Vec<EchoIdentity>> {
    if !selection_protection_matches(text, "未弃置") {
        return None;
    }
    let count = selected_fraction(text, &["已选"], "10")?;
    let consume = label_value(text, &["消耗", "消耗材料"])?;
    let quantity = consume
        .strip_prefix("调频仪")?
        .strip_prefix(['x', '×', '*'])?;
    if count == 0
        || count > u32::from(limit)
        || number(quantity) != Some(count)
        || ![
            &["已选锁定数"][..],
            &["已选装备数"],
            &["已选弃置数", "已选弃置数量"],
        ]
        .into_iter()
        .all(|labels| label_value(text, labels).as_deref() == Some("0"))
    {
        return None;
    }
    identities(text, count as usize)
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

fn receipt(text: &[Line], echoes: &[EchoIdentity], target: &str) -> Option<Vec<EchoIdentity>> {
    if !exact(text, &["获得声骸", "重构成功"])
        || exact(text, &["确认数据重构", "数据重构确认"])
        || target_label(text)
            .ok()?
            .is_some_and(|shown| shown != target)
    {
        return None;
    }
    let total = label_value(text, &["重构成功数量", "已重构数量", "获得声骸数量"])?;
    let total = number(total.trim_end_matches('个'))? as usize;
    if total == 0 || total > echoes.len() {
        return None;
    }
    let result = identities(text, total)?;
    result
        .iter()
        .all(|entry| {
            entry.primary == target && echoes.iter().any(|before| before.name == entry.name)
        })
        .then_some(result)
}

fn select_target(
    io: &impl Control,
    ms: u64,
    opening: Option<Point>,
    target: &str,
    echoes: &[EchoIdentity],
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
        (page(text) && selected(text, limit)?.as_slice() == echoes && target_matches(text, target))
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

pub(super) fn run(io: &impl Control, ms: u64, target: &str, limit: u8) -> RunResult<String> {
    let ((echoes, ready), mut action) = stable(
        io,
        ms,
        "主音重构页、所选声骸、调频仪消耗和主属性入口",
        |text| {
            if !page(text) {
                return None;
            }
            let echoes = selected(text, limit)?;
            let ready = target_label(text).ok()?.as_deref() == Some(target);
            if echoes.iter().any(|echo| echo.primary == target) {
                return Some(((echoes, ready), None));
            }
            let button = if ready {
                point(text, &["数据重构"])
            } else {
                point(text, &["选择主音属性", "选择主属性"])
            }?;
            Some(((echoes, ready), Some(button)))
        },
    )?;
    let count = echoes.len();
    let already_matches = echoes.iter().filter(|echo| echo.primary == target).count();
    if already_matches == count {
        return Ok(format!(
            "已核实 {count} 个声骸的主属性均为{target}，无需重构"
        ));
    }
    if already_matches > 0 {
        return Err(format!(
            "选中的 {count} 个声骸中有 {already_matches} 个已达标，请移除后再重构"
        )
        .into());
    }
    if !ready {
        action = select_target(io, ms, action, target, &echoes, limit)?;
    }
    io.progress(&format!(
        "核对 {count} 个未锁定声骸，目标主属性为{target}，消耗 {count} 个调频仪"
    ));
    let uncertain = |error| {
        Failure::unknown(format!(
            "主属性重构结果待核对，已确认 0/{count} 个，{error}"
        ))
    };
    click(io, action, "数据重构").map_err(uncertain)?;
    io.wait(ms).map_err(uncertain)?;
    let confirmed = |text: &[Line]| receipt(text, &echoes, target).map(|result| (result, None));
    let (result, confirm) = stable(
        io,
        ms,
        "重构回执或原数量、属性与费用的确认",
        |text| {
            if let Some((result, _)) = confirmed(text) {
                return Some((Some(result), None));
            }
            (exact(text, &["确认数据重构", "数据重构确认"])
                && !exact(text, &["获得声骸", "重构成功"])
                && selected(text, limit)? == echoes
                && target_matches(text, target))
            .then_some((None, Some(point(text, &["确认"])?)))
        },
    )
    .map_err(uncertain)?;
    let verified = match result {
        Some(result) => result,
        None => {
            click(io, confirm, "确认数据重构").map_err(uncertain)?;
            io.wait(ms).map_err(uncertain)?;
            stable(io, ms, "重构数量与逐件所得主属性", confirmed)
                .map_err(uncertain)?
                .0
        }
    };
    if verified.len() != count {
        return Err(Failure::unknown(format!(
            "主属性重构结果待核对，已确认 {}/{count} 个为{target}",
            verified.len()
        )));
    }
    Ok(format!("已确认重构 {count} 个声骸，已核对主属性为{target}"))
}
