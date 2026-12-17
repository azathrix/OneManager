use super::{
    compact, has, labeled_quantity, material_label, same, selected_page, weekly_label, Control,
    Line, Pair, Point,
};
use std::collections::HashSet;

pub(super) mod nests;

const ROW_ACTIONS: &[&str] = &["前往", "传送", "挑战", "前往挑战", "直接挑战", "追踪"];
const MAX_SCROLLS: usize = 30;

pub(super) fn names(page: &str) -> &'static [&'static str] {
    match page {
        "模拟领域" => &["模拟领域", "模拟训练"],
        "凝素领域" => &["凝素领域"],
        "无音区" => &["无音区", "无音清剿"],
        "培养目标" => &["培养目标"],
        "讨伐强敌" => &["讨伐强敌", "强敌讨伐"],
        "周本挑战" => &["周本挑战", "战歌重奏"],
        "梦魇巢穴" => &["梦魇巢穴", "梦魇祓除", "梦魇残象", "残象聚落"],
        "梦魇祓除" => &["梦魇祓除", "梦魇残象"],
        "残象聚落" => &["残象聚落"],
        "特殊梦魇" | "特异梦魇" => &["特异梦魇", "特殊梦魇"],
        "周常乐园" => &["周常乐园", "幻梦游园", "幻梦游园·狂想"],
        _ => &[],
    }
}

pub(super) fn tab(screen: &Pair, page: &str) -> Option<Point> {
    if !screen.has(&[
        "索拉指南",
        "索拉指引",
        "活跃度",
        "周期挑战",
        "残象探寻",
        "养成指南",
        "素材获取",
        "资源获取",
        "梦魇祓除",
    ]) {
        return None;
    }
    let pick = |labels: &[&str]| {
        screen.target(|lines| {
            super::one(lines, |l| {
                (l.x < 0.44 || l.y < 0.22) && labels.contains(&compact(l).as_str())
            })
        })
    };
    if let Some(point) = pick(names(page)) {
        return Some(point);
    }
    let sections: &[&[&str]] = match page {
        "周常乐园" => &[&["周度游历"], &["周期挑战", "每周挑战"], &["活跃度"]],
        "培养目标" => &[&["养成指南", "培养指南"]],
        "特殊梦魇" | "特异梦魇" => &[&["梦魇祓除"], &["周期挑战"], &["素材获取"]],
        _ => &[
            &["素材获取", "资源获取", "强化资源"],
            &["残象探寻"],
            &["周期挑战"],
        ],
    };
    sections.iter().find_map(|labels| pick(labels))
}

pub(super) struct Row {
    pub(super) outputs: Vec<String>,
    pub(super) name: String,
    pub(super) point: Point,
}

pub(super) enum Search {
    Found(Pair, Row),
    Missing(Pair),
}

pub(super) fn simulation_entry(screen: &Pair) -> Option<Point> {
    if !screen.both(|lines| selected_page(lines, "模拟领域")) {
        return None;
    }
    screen.target(|lines| {
        let (x, y) = super::one(lines, |line| {
            line.x > 0.62 && ROW_ACTIONS.contains(&compact(line).as_str())
        })?;
        (x > 0.87 && y > 0.81).then_some((x, y))
    })
}

pub(super) fn other_nest_tab(screen: &Pair) -> Option<(&'static str, Point)> {
    ["梦魇祓除", "残象聚落"].into_iter().find_map(|name| {
        if !screen.both(|lines| !selected_page(lines, name)) {
            return None;
        }
        let point = screen.target(|lines| {
            super::one(lines, |l| {
                l.x < 0.42 && l.y > 0.21 && names(name).contains(&compact(l).as_str())
            })
        })?;
        Some((name, point))
    })
}

fn output(text: &str) -> Option<&str> {
    let (kind, value) = text.split_once(['：', ':'])?;
    (matches!(kind, "套装" | "材料" | "产出" | "区域") && !value.is_empty()).then_some(value)
}

fn rows(lines: &[Line], by_output: bool) -> Option<Vec<Row>> {
    let mut actions: Vec<_> = lines
        .iter()
        .filter(|l| {
            l.x > 0.62 && (0.17..0.95).contains(&l.y) && ROW_ACTIONS.contains(&compact(l).as_str())
        })
        .collect();
    actions.sort_by(|a, b| a.y.total_cmp(&b.y));
    if actions.is_empty() || actions.windows(2).any(|p| p[1].y - p[0].y < 0.045) {
        return None;
    }
    let mut outputs = vec![Vec::new(); actions.len()];
    for line in lines
        .iter()
        .filter(|l| by_output && (0.22..0.8).contains(&l.x))
    {
        let text = compact(line);
        if let Some(value) = output(&text) {
            let mut near = actions
                .iter()
                .enumerate()
                .filter(|(_, a)| (a.y - line.y).abs() < 0.047);
            let (i, _) = near.next()?;
            if near.next().is_some() {
                return None;
            }
            outputs[i].push(value.to_owned());
        }
    }
    actions
        .into_iter()
        .zip(outputs)
        .map(|(action, mut outputs)| {
            let mut labels = lines.iter().filter_map(|l| {
                if !(0.22..0.68).contains(&l.x) || (l.y - action.y).abs() >= 0.047 {
                    return None;
                }
                let label = compact(l);
                (label.chars().count() >= 2
                    && label.chars().any(|ch| ch.is_alphabetic())
                    && output(&label).is_none()
                    && labeled_quantity(&label).is_none()
                    && !material_label(&label)
                    && weekly_label(&label).is_none()
                    && !ROW_ACTIONS.contains(&label.as_str())
                    && !has(
                        std::slice::from_ref(l),
                        &["推荐等级", "剩余次数", "完成进度"],
                    ))
                .then_some(label)
            });
            let name = labels.next()?;
            outputs.sort_unstable();
            outputs.dedup();
            labels.next().is_none().then_some(Row {
                outputs,
                name,
                point: (action.x, action.y),
            })
        })
        .collect()
}

fn verified_rows(screen: &Pair, page: &str, by_output: bool) -> Result<Vec<Row>, String> {
    if !screen.both(|lines| selected_page(lines, page)) {
        return Err(format!("翻动列表后无法确认仍在{page}页。"));
    }
    let (Some(first), Some(last)) = (rows(&screen.0, by_output), rows(&screen.1, by_output)) else {
        return Err("指南行名称或入口不可读，无法核对列表顺序。".into());
    };
    if !names_equal(&first, &last)
        || first
            .iter()
            .zip(&last)
            .any(|(a, b)| !same(a.point, b.point))
        || first
            .iter()
            .map(|row| &row.name)
            .collect::<HashSet<_>>()
            .len()
            != first.len()
    {
        return Err("指南行的位置、顺序或名称不唯一。".into());
    }
    Ok(last)
}

fn names_equal(a: &[Row], b: &[Row]) -> bool {
    a.iter()
        .map(|row| (&row.name, &row.outputs))
        .eq(b.iter().map(|row| (&row.name, &row.outputs)))
}

fn overlap(a: &[Row], b: &[Row]) -> Option<usize> {
    (1..=a.len().min(b.len()))
        .rev()
        .find(|&count| names_equal(&a[a.len() - count..], &b[..count]))
}

fn scroll(io: &impl Control, rows: &[Row], detents: i16) -> Result<Pair, String> {
    io.scroll(rows[rows.len() / 2].point, detents)?;
    io.wait(500)?;
    Pair::read(io)
}

fn verified_name(screen: &Pair, page: &str, matches: &impl Fn(&str) -> bool) -> Option<Row> {
    if !screen.both(|lines| selected_page(lines, page)) {
        return None;
    }
    let locate = |lines: &[Line]| {
        let (x, y) = super::one(lines, |line| {
            let text = compact(line);
            (0.22..0.8).contains(&line.x) && output(&text).is_none() && matches(&text)
        })?;
        let name = lines
            .iter()
            .find(|line| (line.x, line.y) == (x, y))
            .map(compact)?;
        let point = super::one(lines, |line| {
            line.x > 0.62
                && (0.17..0.95).contains(&line.y)
                && (line.y - y).abs() < 0.06
                && ROW_ACTIONS.contains(&compact(line).as_str())
        })?;
        Some(Row {
            name,
            point,
            outputs: vec![],
        })
    };
    let first = locate(&screen.0)?;
    let last = locate(&screen.1)?;
    (first.name == last.name && same(first.point, last.point)).then_some(last)
}

fn top(
    io: &impl Control,
    page: &str,
    mut rows: Vec<Row>,
    by_output: bool,
) -> Result<(Pair, Vec<Row>), String> {
    for _ in 0..MAX_SCROLLS {
        let screen = scroll(io, &rows, 1)?;
        let next = verified_rows(&screen, page, by_output)?;
        if names_equal(&rows, &next) {
            return Ok((screen, next));
        }
        if overlap(&next, &rows).is_none() {
            return Err("向上滚动后没有连续可核对的指南行。".into());
        }
        rows = next;
    }
    Err("在最大翻页次数内未确认指南列表起点。".into())
}

pub(super) fn find_row(
    io: &impl Control,
    screen: Pair,
    page: &str,
    wanted: Option<&str>,
    ordinal: Option<usize>,
) -> Result<Search, String> {
    if let Some(ordinal) = ordinal {
        return find(
            io,
            screen,
            page,
            |name| wanted.is_none_or(|w| name == w),
            Some(ordinal),
        );
    }
    find_matching_row(io, screen, page, |name| wanted == Some(name))
}

pub(super) fn find_matching_row(
    io: &impl Control,
    screen: Pair,
    page: &str,
    matches: impl Fn(&str) -> bool,
) -> Result<Search, String> {
    find(io, screen, page, matches, None)
}

pub(super) fn find_output_row(
    io: &impl Control,
    screen: Pair,
    page: &str,
    wanted: &str,
) -> Result<Search, String> {
    let rows = verified_rows(&screen, page, true)?;
    let (_, mut rows) = top(io, page, rows, true)?;
    let mut seen: HashSet<_> = rows.iter().map(|row| row.name.clone()).collect();
    let mut scanned: Vec<Row> = Vec::new();
    for _ in 0..MAX_SCROLLS {
        let screen = scroll(io, &rows, -1)?;
        let next = verified_rows(&screen, page, true)?;
        if names_equal(&rows, &next) {
            let first = scanned.len();
            scanned.extend(rows);
            let mut candidates = scanned
                .iter()
                .enumerate()
                .filter(|(_, row)| row.outputs.iter().any(|value| value == wanted));
            let Some((index, _)) = candidates.next() else {
                return Ok(Search::Missing(screen));
            };
            if candidates.next().is_some() {
                return Err("产出对应多个副本，请填写完整副本名。".into());
            }
            return relocate_output_row(io, page, &scanned, first, index);
        }
        let count = overlap(&rows, &next).ok_or("向下滚动后没有连续可核对的指南行。")?;
        if next[count..]
            .iter()
            .any(|row| !seen.insert(row.name.clone()))
        {
            return Err("跨页发现名称重复或滚动方向异常。".into());
        }
        let new_rows = rows.len() - count;
        scanned.extend(rows.into_iter().take(new_rows));
        rows = next;
    }
    Err("在最大翻页次数内未确认指南列表末尾。".into())
}

fn relocate_output_row(
    io: &impl Control,
    page: &str,
    scanned: &[Row],
    mut first: usize,
    index: usize,
) -> Result<Search, String> {
    let mut screen = Pair::read(io)?;
    let mut rows = verified_rows(&screen, page, true)?;
    for _ in 0..=MAX_SCROLLS {
        let expected = scanned
            .get(first..first + rows.len())
            .filter(|expected| names_equal(expected, &rows))
            .ok_or("重新定位时副本名称或产出发生变化。")?;
        if let Some(offset) = index
            .checked_sub(first)
            .filter(|&offset| offset < expected.len())
        {
            return Ok(Search::Found(screen, rows.swap_remove(offset)));
        }
        screen = scroll(io, &rows, 1)?;
        let next = verified_rows(&screen, page, true)?;
        let count = overlap(&next, &rows).ok_or("重新定位时没有连续可核对的指南行。")?;
        let moved = next.len() - count;
        first = first
            .checked_sub(moved)
            .filter(|_| moved > 0)
            .ok_or("重新定位时无法核对向上滚动。")?;
        rows = next;
    }
    Err("在最大翻页次数内未重新定位所选产出。".into())
}

fn find(
    io: &impl Control,
    mut screen: Pair,
    page: &str,
    matches: impl Fn(&str) -> bool,
    ordinal: Option<usize>,
) -> Result<Search, String> {
    if ordinal.is_none() {
        if let Some(row) = verified_name(&screen, page, &matches) {
            return Ok(Search::Found(screen, row));
        }
    }
    let mut rows = verified_rows(&screen, page, false)?;
    // A saved guide ordinal is relative to the visible list where the task starts.
    if ordinal.is_none() {
        (screen, rows) = top(io, page, rows, false)?;
    }
    let mut seen: HashSet<_> = rows.iter().map(|row| row.name.clone()).collect();
    let mut first = 1;
    for _ in 0..=MAX_SCROLLS {
        let index = if let Some(ordinal) = ordinal {
            ordinal.checked_sub(first).filter(|&i| i < rows.len())
        } else {
            let mut positions = rows
                .iter()
                .enumerate()
                .filter(|(_, row)| matches(&row.name));
            let first = positions.next().map(|(index, _)| index);
            if positions.next().is_some() {
                return Err("指南中有多个符合所选条件的目标，已停止。".into());
            }
            first
        };
        if let Some(index) = index {
            let row = rows.swap_remove(index);
            if !matches(&row.name) {
                return Err(format!(
                    "指南第 {} 行为「{}」，与指定首领名称不一致。",
                    first + index,
                    row.name
                ));
            }
            return Ok(Search::Found(screen, row));
        }

        screen = scroll(io, &rows, -1)?;
        let next = verified_rows(&screen, page, false)?;
        if names_equal(&rows, &next) {
            break;
        }
        let count = overlap(&rows, &next).ok_or("向下滚动后没有连续可核对的指南行。")?;
        if next[count..]
            .iter()
            .any(|row| !seen.insert(row.name.clone()))
        {
            return Err("跨页发现名称重复或滚动方向异常。".into());
        }
        first += rows.len() - count;
        rows = next;
    }
    Ok(Search::Missing(screen))
}

#[cfg(test)]
mod tests {
    use super::super::super::{fixtures::Screens, tests::line};
    use super::*;

    #[derive(Default)]
    struct Scrolling(Screens);

    impl Control for Scrolling {
        fn read(&self, _: bool) -> Result<Vec<Line>, String> {
            self.0.read(false)
        }
        fn wait(&self, ms: u64) -> Result<(), String> {
            self.0.wait(ms)
        }
        fn click(&self, point: Point) -> Result<(), String> {
            self.0.click(point)
        }
        fn key(&self, key: u16) -> Result<(), String> {
            self.0.key(key)
        }
        fn move_to(&self, point: Point) -> Result<(), String> {
            self.0.move_to(point)
        }
        fn scroll(&self, point: Point, detents: i16) -> Result<(), String> {
            assert_eq!(point.0, 0.9);
            self.0
                .actions
                .borrow_mut()
                .push(format!("scroll {detents}"));
            Ok(())
        }
        fn progress(&self, _msg: &str) {}
    }

    fn viewport(names: [&str; 3]) -> Vec<Line> {
        let mut frame = vec![line("无音区", 0.3, 0.15)];
        for (name, y) in names.into_iter().zip([0.3, 0.55, 0.8]) {
            frame.push(line(name, 0.45, y));
            frame.push(line("前往", 0.9, y));
        }
        frame
    }

    #[test]
    fn named_search_keeps_the_full_name_when_another_row_labels_it_as_output() {
        let io = Scrolling::default();
        let mut frame = viewport(["凝夜白霜", "乙区", "丙区"]);
        frame.push(line("套装：凝夜白霜", 0.4, 0.58));
        io.0.twice(frame, false);
        let screen = Pair::read(&io).unwrap();
        let Search::Found(_, row) =
            find_row(&io, screen, "无音区", Some("凝夜白霜"), None).unwrap()
        else {
            panic!("未找到完整副本名");
        };
        assert_eq!(row.point, (0.9, 0.3));
        assert!(io.0.actions.borrow().is_empty());
    }

    #[test]
    fn output_search_deduplicates_overlapping_rows_and_relocates_the_match() {
        let io = Scrolling::default();
        let mut top = viewport(["凝夜白霜", "乙区", "丙区"]);
        top.extend([
            line("套装：凝夜白霜", 0.4, 0.58),
            line("产出:凝夜白霜", 0.4, 0.56),
        ]);
        let mut middle = viewport(["乙区", "丙区", "丁区"]);
        middle.push(line("套装：凝夜白霜", 0.4, 0.32));
        let bottom = viewport(["丙区", "丁区", "戊区"]);
        for frame in [&top, &top, &middle, &bottom, &bottom, &bottom, &middle] {
            io.0.twice(frame.clone(), false);
        }
        let screen = Pair::read(&io).unwrap();
        let Search::Found(_, row) = find_output_row(&io, screen, "无音区", "凝夜白霜").unwrap()
        else {
            panic!("未找到唯一产出");
        };
        assert_eq!(row.name, "乙区");
        assert_eq!(row.point, (0.9, 0.3));
        assert_eq!(
            *io.0.actions.borrow(),
            [
                "scroll 1",
                "scroll -1",
                "scroll -1",
                "scroll -1",
                "scroll 1"
            ]
        );
    }

    #[test]
    fn output_search_rejects_matches_on_different_pages() {
        let io = Scrolling::default();
        let mut top = viewport(["甲区", "乙区", "丙区"]);
        top.push(line("套装：凝夜白霜", 0.4, 0.32));
        let mut bottom = viewport(["丙区", "丁区", "戊区"]);
        bottom.push(line("产出:凝夜白霜", 0.4, 0.82));
        for frame in [&bottom, &top, &top, &bottom, &bottom] {
            io.0.twice(frame.clone(), false);
        }
        let screen = Pair::read(&io).unwrap();
        let result = find_output_row(&io, screen, "无音区", "凝夜白霜");
        assert!(matches!(result, Err(ref error) if error.contains("多个副本")));
        assert_eq!(
            *io.0.actions.borrow(),
            ["scroll 1", "scroll 1", "scroll -1", "scroll -1"]
        );
    }

    #[test]
    fn output_search_rejects_a_label_that_changes_when_relocated() {
        let io = Scrolling::default();
        let mut top = viewport(["甲区", "乙区", "丙区"]);
        top.push(line("套装：凝夜白霜", 0.4, 0.32));
        let bottom = viewport(["乙区", "丙区", "丁区"]);
        let changed = viewport(["甲区", "乙区", "丙区"]);
        for frame in [&top, &top, &bottom, &bottom, &bottom, &changed] {
            io.0.twice(frame.clone(), false);
        }
        let screen = Pair::read(&io).unwrap();
        let result = find_output_row(&io, screen, "无音区", "凝夜白霜");
        assert!(matches!(result, Err(ref error) if error.contains("产出发生变化")));
    }

    #[test]
    fn output_search_requires_two_frames_to_agree_on_row_labels() {
        let io = Scrolling::default();
        let before = viewport(["甲区", "乙区", "丙区"]);
        let mut after = before.clone();
        after.push(line("套装：凝夜白霜", 0.4, 0.58));
        let screen = Pair(before.into(), after.into());
        assert!(find_output_row(&io, screen, "无音区", "凝夜白霜").is_err());
        assert!(io.0.actions.borrow().is_empty());
    }

    #[test]
    fn counts_fifth_row_from_the_current_list_using_shared_names() {
        let io = Scrolling::default();
        for names in [
            ["乙区", "丙区", "丁区"],
            ["丙区", "丁区", "戊区"],
            ["丁区", "戊区", "己区"],
        ] {
            io.0.twice(viewport(names), false);
        }
        let screen = Pair::read(&io).unwrap();
        let Search::Found(_, row) = find_row(&io, screen, "无音区", None, Some(5)).unwrap()
        else {
            panic!("第 5 行未找到");
        };
        assert_eq!(row.name, "己区");
        assert_eq!(row.point, (0.9, 0.8));
        assert_eq!(*io.0.actions.borrow(), ["scroll -1", "scroll -1"]);
    }

    #[test]
    fn visible_ordinal_keeps_the_current_first_row_without_scrolling() {
        let io = Scrolling::default();
        io.0.twice(viewport(["乙区", "丙区", "丁区"]), false);
        let screen = Pair::read(&io).unwrap();
        let Search::Found(_, row) = find_row(&io, screen, "无音区", None, Some(1)).unwrap()
        else {
            panic!("当前可见的第 1 行未找到");
        };
        assert_eq!(row.name, "乙区");
        assert!(io.0.actions.borrow().is_empty());
    }

    #[test]
    fn rejects_scrolls_that_skip_the_verified_anchor() {
        let io = Scrolling::default();
        io.0.twice(viewport(["甲区", "乙区", "丙区"]), false);
        io.0.twice(viewport(["辛区", "壬区", "癸区"]), false);
        let screen = Pair::read(&io).unwrap();
        let result = find_row(&io, screen, "无音区", None, Some(5));
        assert!(matches!(result, Err(ref error) if error.contains("连续可核对")));
        assert_eq!(*io.0.actions.borrow(), ["scroll -1"]);
    }

    #[test]
    fn named_search_may_locate_a_row_above_the_current_viewport() {
        let io = Scrolling::default();
        io.0.twice(viewport(["乙区", "丙区", "丁区"]), false);
        io.0.twice(viewport(["甲区", "乙区", "丙区"]), false);
        io.0.twice(viewport(["甲区", "乙区", "丙区"]), false);
        let screen = Pair::read(&io).unwrap();
        let Search::Found(_, row) = find_row(&io, screen, "无音区", Some("甲区"), None).unwrap()
        else {
            panic!("列表上方的指定名称未找到");
        };
        assert_eq!(row.name, "甲区");
        assert_eq!(*io.0.actions.borrow(), ["scroll 1", "scroll 1"]);
    }
}
