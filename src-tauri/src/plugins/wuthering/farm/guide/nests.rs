use super::*;

#[derive(PartialEq, Eq)]
struct Nest {
    name: String,
    progress: (u32, u32),
}

struct NestRow {
    nest: Nest,
    name_point: Point,
    progress_point: Point,
}

fn progress(text: &str) -> Option<(u32, u32)> {
    let (label, (current, total)) = labeled_quantity(text)?;
    // OK-WW 512112b7's NightmareNestTask checks these totals in both F2 lists.
    (matches!(label, "" | "巢穴进度" | "清剿进度")
        && matches!(total, 24 | 36 | 41 | 48)
        && current <= total)
        .then_some((current, total))
}

fn nest_rows(lines: &[Line], page: &str) -> Option<Vec<NestRow>> {
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    for line in lines
        .iter()
        .filter(|line| line.x >= 0.35 && (0.25..0.96).contains(&line.y))
    {
        let Some(progress) = progress(&compact(line)) else {
            continue;
        };
        let mut candidates = lines.iter().filter_map(|name| {
            if !(0.22..0.8).contains(&name.x)
                || name.x >= line.x
                || !(0.22..0.96).contains(&name.y)
                || !(-0.05..0.04).contains(&(name.y - line.y))
            {
                return None;
            }
            let text = compact(name);
            ((2..=40).contains(&text.chars().count())
                && text.chars().any(char::is_alphabetic)
                && !text.contains([',', '，'])
                && labeled_quantity(&text).is_none()
                && output(&text).is_none()
                && !material_label(&text)
                && weekly_label(&text).is_none()
                && !ROW_ACTIONS.contains(&text.as_str())
                && !names(page).contains(&text.as_str())
                && !has(
                    std::slice::from_ref(name),
                    &["推荐等级", "剩余次数", "完成进度", "已完成", "清剿完成"],
                ))
            .then_some((text, (name.x, name.y)))
        });
        let (name, name_point) = candidates.next()?;
        if candidates.next().is_some() || !seen.insert(name.clone()) {
            return None;
        }
        rows.push(NestRow {
            nest: Nest { name, progress },
            name_point,
            progress_point: (line.x, line.y),
        });
    }
    rows.sort_by(|a, b| a.progress_point.1.total_cmp(&b.progress_point.1));
    (!rows.is_empty()
        && rows
            .windows(2)
            .all(|p| p[1].progress_point.1 - p[0].progress_point.1 >= 0.045))
    .then_some(rows)
}

fn same_rows(first: &[NestRow], next: &[NestRow]) -> bool {
    first.len() == next.len()
        && first.iter().zip(next).all(|(a, b)| {
            a.nest == b.nest
                && same(a.name_point, b.name_point)
                && same(a.progress_point, b.progress_point)
        })
}

fn verified_nests(screen: &Pair, page: &str) -> Result<Vec<NestRow>, String> {
    if !screen.both(|lines| selected_page(lines, page)) {
        return Err(format!("无法确认仍在{page}页。"));
    }
    let (Some(first), Some(next)) = (nest_rows(&screen.0, page), nest_rows(&screen.1, page)) else {
        return Err(format!("无法核实{page}页的巢穴名称与对应进度。"));
    };
    if !same_rows(&first, &next) {
        return Err(format!("{page}页两帧的巢穴名称、进度或位置不一致。"));
    }
    Ok(next)
}

fn continuous_rows(first: &[NestRow], next: &[NestRow]) -> Result<usize, String> {
    (1..=first.len().min(next.len()))
        .rev()
        .find(|&count| {
            first[first.len() - count..]
                .iter()
                .zip(next)
                .all(|(a, b)| a.nest == b.nest)
        })
        .ok_or_else(|| "滚动后没有连续可核对的巢穴行。".into())
}

fn scroll_nests(
    io: &impl Control,
    rows: &[NestRow],
    page: &str,
    detents: i16,
) -> Result<Vec<NestRow>, String> {
    io.scroll(rows[rows.len() / 2].progress_point, detents)?;
    io.wait(500)?;
    verified_nests(&Pair::read(io)?, page)
}

pub(in crate::plugins::wuthering::farm) fn discover(
    io: &impl Control,
    screen: Pair,
    page: &str,
) -> Result<Vec<String>, String> {
    let mut rows = verified_nests(&screen, page)?;
    for _ in 0..MAX_SCROLLS {
        let next = scroll_nests(io, &rows, page, 1)?;
        if same_rows(&rows, &next) {
            return collect_nests(io, next, page);
        }
        continuous_rows(&next, &rows)?;
        rows = next;
    }
    Err("在最大翻页次数内未确认巢穴列表起点。".into())
}

fn collect_nests(
    io: &impl Control,
    mut rows: Vec<NestRow>,
    page: &str,
) -> Result<Vec<String>, String> {
    let mut seen = HashSet::new();
    let mut pending = Vec::new();
    let mut overlap = 0;
    for _ in 0..=MAX_SCROLLS {
        for row in &rows[overlap..] {
            if !seen.insert(row.nest.name.clone()) {
                return Err("跨页发现巢穴名称重复或滚动方向异常。".into());
            }
            if row.nest.progress.0 == 0 {
                pending.push(row.nest.name.clone());
            }
        }
        let next = scroll_nests(io, &rows, page, -1)?;
        if same_rows(&rows, &next) {
            return Ok(pending);
        }
        overlap = continuous_rows(&rows, &next)?;
        rows = next;
    }
    Err("在最大翻页次数内未确认巢穴列表终点。".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::wuthering::{fixtures::Screens, tests::line};

    #[derive(Default)]
    struct Scrolling(Screens);

    impl Control for Scrolling {
        fn read(&self, _: bool) -> Result<Vec<Line>, String> {
            self.0.read(false)
        }

        fn wait(&self, _: u64) -> Result<(), String> {
            Ok(())
        }

        fn key(&self, key: u16) -> Result<(), String> {
            panic!("unexpected key {key}");
        }

        fn click(&self, point: Point) -> Result<(), String> {
            panic!("unexpected click at {point:?}");
        }

        fn move_to(&self, point: Point) -> Result<(), String> {
            panic!("unexpected cursor movement to {point:?}");
        }

        fn scroll(&self, point: Point, detents: i16) -> Result<(), String> {
            assert_eq!(point.0, 0.85);
            self.0.actions.borrow_mut().push(detents.to_string());
            Ok(())
        }

        fn progress(&self, _: &str) {}
    }

    fn viewport(rows: [(&str, &str); 3]) -> Vec<Line> {
        let mut frame = vec![line("残象聚落", 0.3, 0.15)];
        for ((name, value), y) in rows.into_iter().zip([0.31, 0.55, 0.79]) {
            frame.push(line(name, 0.45, y));
            frame.push(line(value, 0.85, y + 0.02));
        }
        frame
    }

    #[test]
    fn discovers_untouched_nests_from_the_top_and_across_overlapping_pages() {
        let io = Scrolling::default();
        let first = [("甲聚落", "0/36"), ("乙聚落", "24/24"), ("丙聚落", "0/41")];
        let last = [("丙聚落", "0/41"), ("丁聚落", "0/48"), ("戊聚落", "1/36")];
        for rows in [last, first, first, last, last] {
            io.0.twice(viewport(rows), false);
        }

        let screen = Pair::read(&io).unwrap();
        let names = discover(&io, screen, "残象聚落").unwrap();
        assert_eq!(names, ["甲聚落", "丙聚落", "丁聚落"]);
        assert_eq!(*io.0.actions.borrow(), ["1", "1", "-1", "-1"]);
    }

    #[test]
    fn rejects_ambiguous_names_and_unstable_progress_before_scrolling() {
        let io = Scrolling::default();
        let first = viewport([("甲聚落", "0/36"), ("乙聚落", "24/24"), ("丙聚落", "0/41")]);
        let progress_changed =
            viewport([("甲聚落", "1/36"), ("乙聚落", "24/24"), ("丙聚落", "0/41")]);
        let mut ambiguous_name = first.clone();
        ambiguous_name.push(line("另一聚落", 0.51, 0.31));
        for next in [progress_changed, ambiguous_name] {
            let screen = Pair(first.clone().into(), next.into());
            assert!(discover(&io, screen, "残象聚落").is_err());
        }
        assert!(io.0.actions.borrow().is_empty());
    }

    #[test]
    fn rejects_a_gap_in_the_list_instead_of_returning_a_partial_result() {
        let io = Scrolling::default();
        let first = viewport([("甲聚落", "0/36"), ("乙聚落", "24/24"), ("丙聚落", "0/41")]);
        io.0.twice(first.clone(), false);
        io.0.twice(
            viewport([("丁聚落", "0/41"), ("戊聚落", "0/48"), ("己聚落", "0/36")]),
            false,
        );
        let screen = Pair(first.clone().into(), first.into());
        let error = discover(&io, screen, "残象聚落").unwrap_err();
        assert!(error.contains("连续可核对"));
        assert_eq!(*io.0.actions.borrow(), ["1", "-1"]);
    }
}
