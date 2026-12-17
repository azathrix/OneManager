use super::*;

const LEAVE: &[&str] = &["退出挑战", "离开挑战", "退出副本", "离开副本", "返回大世界"];
const AGAIN: &[&str] = &["再次挑战", "重新挑战"];
const LEAVE_CONFIRM: &[&str] = &["确认退出", "确认离开", "确定", "确认"];
const START: &[&str] = &["开始挑战", "开启挑战", "开始战斗", "启动挑战"];
const TEAM: &[&str] = &["队伍", "队伍配置", "队伍编成", "编队", "挑战队伍"];
const PREPARE: &str = "确认编队";
const SIM_CHOICE: &str = "选择模拟材料";
const SIM_ENTER: &str = "进入模拟挑战";
pub(super) const RESTART: &str = "再次挑战";

fn simulation_name(text: &str) -> Option<&'static str> {
    match text {
        "共鸣者经验" | "角色经验" | "共鸣者经验材料" => Some(MATERIALS[0]),
        "武器经验" | "武器经验材料" => Some(MATERIALS[1]),
        "贝币" | "贝币奖励" => Some(MATERIALS[2]),
        _ => None,
    }
}

fn current_character(lines: &[Line]) -> Option<String> {
    let mut names = lines.iter().map(compact).filter_map(|s| {
        ["当前培养目标", "培养共鸣者", "当前共鸣者"]
            .iter()
            .find_map(|prefix| {
                s.strip_prefix(prefix)
                    .map(|n| n.trim_start_matches([':', '：']).to_owned())
            })
    });
    let name = names.next()?;
    (!name.is_empty() && names.next().is_none()).then_some(name)
}

pub(super) fn selected_character(lines: &[Line], expected: &str) -> bool {
    current_character(lines).as_deref() == Some(expected)
}

pub(super) fn switch_character(
    io: &impl Control,
    screen: Pair,
    name: &str,
) -> Result<Pair, String> {
    if name.is_empty() || screen.both(|lines| selected_character(lines, name)) {
        return Ok(screen);
    }
    if !combat::known_character(name) {
        return Err("请填写准确的共鸣者名称。".into());
    }
    if !screen.both(|lines| exact(lines, &["培养目标"]) && safe(lines)) {
        return Err("未确认培养页。".into());
    }
    screen.act(io, &["切换培养目标", "更换培养共鸣者", "设置培养目标"])?;
    let list = Pair::read(io)?;
    let pick = list
        .target(|lines| {
            if !exact(lines, &["选择培养共鸣者", "选择培养目标"])
                || has(lines, &["确认", "消耗", "购买", "是否", "未解锁", "未获得"])
            {
                return None;
            }
            one(lines, |l| (0.14..0.85).contains(&l.y) && compact(l) == name)
        })
        .ok_or("培养选择页的共鸣者不唯一、未解锁或不可见。")?;
    press(io, pick)?;
    let mut selected = Pair::read(io)?;
    if selected.both(|lines| {
        exact(lines, &["选择培养共鸣者", "选择培养目标"])
            && exact(
                lines,
                &[&format!("已选择：{name}"), &format!("已选择:{name}")],
            )
            && !has(lines, &["消耗", "购买", "重置", "未解锁", "未获得"])
    }) {
        selected.act(io, &["确认培养目标", "确认选择"])?;
        selected = Pair::read(io)?;
    }
    if !selected.both(|lines| {
        exact(lines, &["培养目标"])
            && selected_character(lines, name)
            && !has(lines, &["选择培养共鸣者", "选择培养目标", "是否", "消耗"])
    }) {
        return Err("选择后无法确认培养目标，未进入挑战。".into());
    }
    io.progress(&format!("已核实培养目标为{name}"));
    Ok(selected)
}

fn cultivation_name(text: &str, choice: &str) -> bool {
    text == choice
        || match choice {
            "声骸套装无音区" => text.ends_with("无音区") && text != "无音区",
            "声骸套装梦魇巢穴" => {
                (text.ends_with("聚落") || text.ends_with("巢穴"))
                    && !text.starts_with("产出")
                    && !["残象聚落", "梦魇巢穴"].contains(&text)
            }
            _ => false,
        }
}

pub(super) fn preview(
    io: &impl Control,
    character: &str,
    category: &str,
) -> Result<String, String> {
    let screen = guide(io, "培养目标")?;
    if screen.has(&["未设置培养目标", "请设置培养目标"]) {
        return Ok("指南未设置培养目标。".into());
    }
    let who = match (current_character(&screen.0), current_character(&screen.1)) {
        (Some(a), Some(b)) if a == b && (character.is_empty() || a == character) => a,
        (None, None) if character.is_empty() => "指南当前目标".to_owned(),
        _ => return Err("当前培养共鸣者与所选角色不一致或无法识别。".into()),
    };
    if screen.has(&["已完成共鸣者培养"]) && CATEGORIES[..2].contains(&category) {
        return Ok(format!("{who} · 共鸣者培养已完成。"));
    }
    let guide::Search::Found(screen, row) =
        guide::find_matching_row(io, screen, "培养目标", |name| {
            cultivation_name(name, category)
        })?
    else {
        return Err("未找到所选培养方向，未进入挑战。".into());
    };
    if screen.verified_weekly_remaining(Some(row.point))? == Some(0) {
        return Ok(format!("{who} · {} · 本周次数已用尽", row.name));
    }
    let done = cultivation_complete(&screen, &row, category)?;
    let mut text = format!(
        "{who} · {} · {}",
        row.name,
        if done {
            "已达到目标或次数上限"
        } else {
            "仍有缺口"
        }
    );
    if let Some(counts) = material_counts(&screen.0, &row.name, row.point)
        .filter(|a| material_counts(&screen.1, &row.name, row.point).as_ref() == Some(a))
    {
        for (name, have, need) in counts {
            if !name.contains("次数") {
                text.push_str(&format!(
                    " · {name} {have}/{need}，缺 {}",
                    need.saturating_sub(have)
                ))
            }
        }
    }
    Ok(text)
}

#[derive(Default, PartialEq)]
pub(super) struct Inventory {
    counts: Vec<(String, u32, u32)>,
    weekly: Option<u32>,
}

impl Inventory {
    pub(super) fn read(screen: &Pair, row: &guide::Row) -> Result<Self, String> {
        let mut counts = material_counts(&screen.0, &row.name, row.point)
            .filter(|a| material_counts(&screen.1, &row.name, row.point).as_ref() == Some(a))
            .ok_or("无法核实两帧材料明细。")?;
        counts.retain(|(name, _, _)| !name.contains("次数"));
        Ok(Self {
            counts,
            weekly: screen.verified_weekly_remaining(Some(row.point))?,
        })
    }

    pub(super) fn reconcile(&self, after: &Self) -> Result<String, String> {
        if self.weekly.map(|n| n.checked_sub(1)) != after.weekly.map(Some) {
            return Err("本周余次与本轮领取不一致。".into());
        }
        if self.counts.len() != after.counts.len() {
            return Err("材料种类发生变化。".into());
        }
        let mut progress = false;
        let mut details = Vec::new();
        for (label, have, need) in &self.counts {
            let (_, now, _) = after
                .counts
                .iter()
                .find(|(name, _, target)| name == label && need == target)
                .ok_or("材料或需求数量发生变化。")?;
            let delta = now.checked_sub(*have).ok_or("材料库存减少。")?;
            progress |= delta > 0 && have < need;
            details.push(format!(
                "{label} +{delta}，现有 {now}/{need}，缺 {}",
                need.saturating_sub(*now)
            ));
        }
        if !progress {
            return Err("缺少的材料没有增加，已停止后续领取。".into());
        }
        if let Some(n) = after.weekly {
            details.push(format!("周余次 {n}"))
        }
        Ok(details.join("，"))
    }
}

fn cultivation_complete(screen: &Pair, row: &guide::Row, choice: &str) -> Result<bool, String> {
    if screen.verified_weekly_remaining(Some(row.point))? == Some(0) {
        return Ok(true);
    }
    if choice == CATEGORIES[3] && row.name != choice {
        let progress = |lines: &[Line]| {
            let mut readings = lines.iter().filter_map(|line| {
                let text = compact(line);
                let (label, count) = labeled_quantity(&text)?;
                ((0.35..0.86).contains(&line.x)
                    && (-0.02..0.08).contains(&(line.y - row.point.1))
                    && label == "已击败残象"
                    && count.0 <= count.1)
                    .then_some(count)
            });
            readings.next().filter(|_| readings.next().is_none())
        };
        return match (progress(&screen.0), progress(&screen.1)) {
            (Some(a), Some(b)) if a == b => Ok(a.0 == a.1),
            _ => Err("无法核实培养目标的巢穴击败进度。".into()),
        };
    }
    let counts =
        material_counts(&screen.0, &row.name, row.point).ok_or("培养目标的材料数量不明确。")?;
    if material_counts(&screen.1, &row.name, row.point).as_ref() != Some(&counts) {
        return Err("两帧培养目标的材料明细不一致。".into());
    }
    if counts
        .iter()
        .filter(|(label, _, _)| !label.contains("次数"))
        .all(|(_, have, need)| have >= need)
        || counts.iter().any(|(label, count, _)| {
            label.contains("剩余") && label.contains("次数") && *count == 0
        })
    {
        return Ok(true);
    }
    if choice == CATEGORIES[1]
        && screen.has(&["所需材料"])
        && screen.verified_weekly_remaining(Some(row.point))?.is_none()
        && !counts
            .iter()
            .any(|(label, _, _)| label.contains("剩余") && label.contains("次数"))
    {
        return Err("未核实技能升级材料的本周剩余次数。".into());
    }
    Ok(false)
}

fn open_world(lines: &[Line]) -> bool {
    assist::play_hud(lines)
        && no_charge(lines)
        && !has(lines, &["挑战中", "副本内", "挑战进度", "是否退出"])
        && !exact(lines, LEAVE)
        && !exact(lines, SUCCESS)
        && !receipt(lines)
        && f_prompt(lines, START).is_none()
}

fn settled(lines: &[Line]) -> bool {
    receipt(lines) || exact(lines, SUCCESS) || echo_receipt(lines)
}

fn leave_dialog(lines: &[Line]) -> bool {
    has(
        lines,
        &[
            "是否退出副本",
            "是否离开副本",
            "是否退出挑战",
            "是否离开挑战",
            "确认返回大世界",
        ],
    )
}

fn center_button(screen: &Pair, labels: &[&str]) -> Option<Point> {
    screen.target(|lines| {
        one(lines, |line| {
            (0.35..0.82).contains(&line.x)
                && (0.45..0.85).contains(&line.y)
                && labels.contains(&compact(line).as_str())
        })
    })
}

fn matches_target(page: &str, observed: &str, target: &str) -> bool {
    observed == target || page == "模拟领域" && simulation_name(observed) == Some(target)
}

pub(super) fn different_target(
    page: &str,
    lines: &[Line],
    target: &str,
    verify_selection: bool,
) -> bool {
    let selection_screen = page == "模拟领域" && simulation_choices(lines);
    lines.iter().any(|line| {
        let label = compact(line);
        route_target(&label)
            .or_else(|| {
                if page == "模拟领域" && verify_selection {
                    selected_material_label(&label).or_else(|| {
                        if !selection_screen && (0.08..0.78).contains(&line.x) && line.y < 0.31 {
                            simulation_name(&label)
                        } else {
                            None
                        }
                    })
                } else {
                    None
                }
            })
            .is_some_and(|name| !matches_target(page, name, target))
    })
}

fn selected_material_label(text: &str) -> Option<&'static str> {
    ["已选择", "当前选择", "挑战奖励"]
        .into_iter()
        .find_map(|prefix| {
            text.strip_prefix(prefix)
                .map(|label| label.trim_start_matches([':', '：']))
                .and_then(simulation_name)
        })
}

pub(super) fn target_title(page: &str, lines: &[Line], name: &str) -> bool {
    if lines.iter().any(|line| {
        let text = compact(line);
        route_target(&text).is_some_and(|target| matches_target(page, target, name))
    }) {
        return true;
    }
    if page == "模拟领域"
        && one(lines, |line| {
            selected_material_label(&compact(line)) == Some(name)
        })
        .is_some()
    {
        return true;
    }
    one(lines, |line| {
        (0.08..0.78).contains(&line.x)
            && line.y < 0.31
            && matches_target(page, &compact(line), name)
    })
    .is_some()
}

pub(super) fn restart_dialog(lines: &[Line]) -> bool {
    has(
        lines,
        &[
            "是否重新挑战",
            "是否再次挑战",
            "确认重新挑战",
            "确认再次挑战",
        ],
    )
}

pub(super) fn confirm_restart(screen: &Pair) -> Option<Point> {
    if !screen.both(restart_dialog) {
        return None;
    }
    center_button(screen, &["确认再战", "确认挑战", "确认", "确定"])
}

fn simulation_choices(lines: &[Line]) -> bool {
    exact(lines, &["选择奖励", "选择挑战奖励", "选择材料"])
        || MATERIALS
            .iter()
            .filter(|&&name| {
                lines.iter().any(|line| {
                    line.x > 0.58 && line.y > 0.35 && simulation_name(&compact(line)) == Some(name)
                })
            })
            .count()
            >= 2
}

#[derive(Default)]
pub(super) struct Approach {
    start_distance: Option<u16>,
    reward_distance: Option<u16>,
}

impl Approach {
    pub(super) fn advance(
        &mut self,
        io: &impl Control,
        screen: &Pair,
        reward: bool,
        deadline: Instant,
    ) -> Result<bool, String> {
        let labels = if reward {
            &["领取奖励", "挑战奖励", "奖励宝箱"][..]
        } else {
            START
        };
        let locate = |lines: &[Line]| {
            if !assist::play_hud(lines)
                || lines.iter().any(|line| compact(line).starts_with('F'))
                || has(lines, &["Lv.", "确认", "退出", "吸收", "匹配", "是否"])
            {
                return None;
            }
            let (x, y) = one(lines, |line| {
                (0.44..0.56).contains(&line.x)
                    && (0.24..0.68).contains(&line.y)
                    && labels.contains(&compact(line).as_str())
            })?;
            let mut distances = lines.iter().filter_map(|line| {
                let text = compact(line);
                let value = text.strip_suffix(['m', 'M', '米'])?.parse::<u16>().ok()?;
                ((line.x - x).abs() < 0.045 && (line.y - y).abs() < 0.095).then_some(value)
            });
            let distance = distances.next()?;
            distances.next().is_none().then_some((distance, (x, y)))
        };
        let (Some((a, before)), Some((b, after))) = (locate(&screen.0), locate(&screen.1)) else {
            return Ok(false);
        };
        if a != b || !same(before, after) || !(1..=15).contains(&b) {
            return Err("挑战场地标记位置或距离不明确，已停止移动。".into());
        }
        let last = if reward {
            &mut self.reward_distance
        } else {
            &mut self.start_distance
        };
        if last.is_some_and(|distance| b >= distance) {
            return Err("挑战场地标记未接近，已停止移动。".into());
        }
        let end = Instant::now() + Duration::from_millis(360);
        if end >= deadline {
            return Err("本轮即将超时，已停止移动。".into());
        }
        io.walk_forward(end)?;
        *last = Some(b);
        io.wait(250)?;
        Ok(true)
    }
}

impl Plan<'_> {
    fn in_world_after_tacet(&self, screen: &Pair) -> bool {
        (self.page == "无音区" || self.selection == Some("声骸套装无音区"))
            && screen.both(|lines| {
                open_world(lines) && !has(lines, &["Lv.", "确认", "领取", "再次挑战", "重新挑战"])
            })
    }
    pub(super) fn material_route(&self) -> bool {
        matches!(self.page, "无音区" | "凝素领域" | "模拟领域" | "培养目标")
    }

    pub(super) fn focus_material(
        &self,
        io: &impl Control,
        screen: Pair,
        expected: Option<&str>,
    ) -> Result<Option<String>, String> {
        self.select_material(io, screen, expected, None)
    }

    pub(super) fn select_material(
        &self,
        io: &impl Control,
        screen: Pair,
        expected: Option<&str>,
        audit: Option<&mut Inventory>,
    ) -> Result<Option<String>, String> {
        let screen = if self.select_target && self.page == "培养目标" && expected.is_none() {
            switch_character(io, screen, self.character)?
        } else {
            screen
        };
        let choice = self.selection;
        if !self.character.is_empty()
            && !screen.both(|lines| selected_character(lines, self.character))
        {
            return Err(format!(
                "无法确认指南当前培养的是「{}」，未进入挑战。",
                self.character
            ));
        }
        if self.page == "培养目标"
            && screen.has(&["已完成共鸣者培养"])
            && choice.is_some_and(|name| CATEGORIES[..2].contains(&name))
        {
            return Ok(None);
        }
        if self.page == "模拟领域" {
            if let Some(point) = guide::simulation_entry(&screen) {
                if !screen.both(|lines| {
                    lines
                        .iter()
                        .any(|line| simulation_name(&compact(line)).is_some())
                }) {
                    if screen.weekly_remaining()? == Some(0) {
                        return Ok(None);
                    }
                    press(io, point)?;
                    return Ok(choice.map(str::to_owned));
                }
            }
        }
        let search = match (self.page, choice, expected) {
            ("模拟领域", Some(name), _) => {
                guide::find_matching_row(io, screen, self.page, |text| {
                    simulation_name(text) == Some(name)
                })?
            }
            (_, _, Some(name)) => guide::find_row(io, screen, self.page, Some(name), None)?,
            ("培养目标", Some(name), _) => {
                guide::find_matching_row(io, screen, self.page, |text| {
                    cultivation_name(text, name)
                })?
            }
            ("无音区" | "凝素领域", Some(name), _) if self.by_output && expected.is_none() => {
                guide::find_output_row(io, screen, self.page, name)?
            }
            ("无音区" | "凝素领域", Some(name), _) => {
                guide::find_row(io, screen, self.page, Some(name), None)?
            }
            _ => guide::find_row(io, screen, self.page, None, Some(usize::from(self.row)))?,
        };
        let guide::Search::Found(screen, row) = search else {
            return Err("未在已核实的指南列表内定位所选材料或序号。".into());
        };
        if self.page == "培养目标" {
            if cultivation_complete(&screen, &row, choice.ok_or("需要培养类别。")?)? {
                return Ok(None);
            }
        } else if screen.verified_weekly_remaining(Some(row.point))? == Some(0) {
            return Ok(None);
        }
        if let Some(snapshot) = audit {
            if !screen.both(|lines| selected_character(lines, self.character)) {
                return Err("翻页后无法核实培养角色。".into());
            }
            let current = Inventory::read(&screen, &row)?;
            if !snapshot.counts.is_empty() && current != *snapshot {
                return Err("再次进入前材料或周余次发生变化。".into());
            }
            *snapshot = current;
        }
        press(io, row.point)?;
        Ok(Some(if self.page == "模拟领域" {
            choice.ok_or("需要模拟领域的材料名称。")?.to_owned()
        } else {
            row.name
        }))
    }

    pub(super) fn verify_reward(
        &self,
        io: &impl Control,
        target: &str,
        before: &Inventory,
    ) -> Result<(Inventory, String), String> {
        let screen = guide(io, self.page)?;
        let guide::Search::Found(screen, row) =
            guide::find_row(io, screen, self.page, Some(target), None)?
        else {
            return Err("领取后找不到原培养材料。".into());
        };
        if !screen.both(|lines| selected_character(lines, self.character)) {
            return Err("领取后无法核实原培养角色。".into());
        }
        let after = Inventory::read(&screen, &row)?;
        let report = before.reconcile(&after)?;
        Ok((after, report))
    }

    pub(super) fn material_entry(
        &self,
        screen: &Pair,
        name: &str,
        previous: &str,
        confirmed: bool,
    ) -> Result<Option<(&'static str, Point)>, String> {
        if previous == RESTART && screen.both(restart_dialog) {
            return confirm_restart(screen)
                .map(|point| Some(("确认再战", point)))
                .ok_or_else(|| "未核实唯一的再次挑战确认按钮。".into());
        }
        if self.page == "模拟领域" && screen.both(simulation_choices) {
            if !confirmed && previous != SIM_CHOICE {
                let point = screen.target(|lines| {
                    one(lines, |line| {
                        line.x > 0.58
                            && (0.35..0.9).contains(&line.y)
                            && simulation_name(&compact(line)) == Some(name)
                    })
                });
                return point
                    .map(|point| Some((SIM_CHOICE, point)))
                    .ok_or_else(|| "模拟领域的指定材料不唯一或位置变化。".into());
            }
            if screen.both(|lines| target_title(self.page, lines, name)) {
                if let Some(point) =
                    screen.button(&["前往挑战", "单人挑战", "进入挑战", "开始挑战", "挑战"])
                {
                    return Ok(Some((SIM_ENTER, point)));
                }
            }
        }
        if confirmed
            && previous != PREPARE
            && screen.both(|lines| exact(lines, TEAM) || exact(lines, &["编队出战"]))
        {
            if let Some(point) = screen.button(&["开始挑战", "确认出战", "出战", "编队出战"])
            {
                return Ok(Some((PREPARE, point)));
            }
        }
        Ok(None)
    }

    pub(super) fn leave_material(&self, io: &impl Control, mut screen: Pair) -> Result<(), String> {
        // A free cultivation nest can finish with an echo receipt over the world HUD.
        if self.absorb
            && screen
                .both(|lines| assist::play_hud(lines) && echo_receipt(lines) && no_charge(lines))
            && screen.button(LEAVE).is_none()
        {
            return Ok(());
        }
        if !screen.both(no_charge) {
            if !screen.both(|lines| cost(lines).is_some()) {
                return Err("未核实离场前的结算报价。".into());
            }
            let cancel = center_button(&screen, &["取消领取", "取消"])
                .ok_or("未核实退出扣费弹窗的取消入口。")?;
            press(io, cancel)?;
            screen = Pair::read_encounter(io)?;
        }
        for _ in 0..8 {
            if self.in_world_after_tacet(&screen) {
                return Ok(());
            }
            if !screen.both(no_charge) {
                return Err("离场时发现新的消耗提示，已停止。".into());
            }
            if screen.both(|lines| settled(lines) || has(lines, &["挑战失败"])) {
                if let Some(point) = screen.button(LEAVE) {
                    press(io, point)?;
                    return finish_leave(io);
                }
                let close = &["关闭奖励", "关闭"];
                if let Some(point) = screen.button(close).filter(|_| screen.both(receipt)) {
                    press(io, point)?;
                    screen = Pair::read_encounter(io)?;
                    if screen.button(close).is_some() {
                        return Err("关闭奖励后仍停在同一弹窗。".into());
                    }
                    continue;
                }
            }
            // ESC is scoped to a verified completed arena with a visible reward interaction.
            if screen.both(|lines| {
                exact(lines, SUCCESS) && f_prompt(lines, &["领取奖励", "领取挑战奖励"]).is_some()
            }) {
                io.key(0x1b)?;
                io.wait(900)?;
                return finish_leave(io);
            }
            io.wait(500)?;
            screen = Pair::read_encounter(io)?;
        }
        Err("未核实挑战结算页的退出入口。".into())
    }

    pub(super) fn restart_material(
        &self,
        io: &impl Control,
        target: &str,
    ) -> Result<Option<&'static str>, String> {
        let screen = Pair::read(io)?;
        if self.absorb && screen.both(open_world) || self.in_world_after_tacet(&screen) {
            return self
                .focus_target(io, Some(target))
                .map(|found| found.as_deref().filter(|name| *name == target).map(|_| ""));
        }
        if !screen.both(no_charge) || !screen.both(settled) {
            return Err("不能核实再次挑战的结算状态。".into());
        }
        if screen.weekly_remaining()? == Some(0) {
            self.leave_material(io, screen)?;
            return Ok(None);
        }
        if self.page != "培养目标" && screen.button(AGAIN).is_some() {
            screen.act(io, AGAIN)?;
            return Ok(Some(RESTART));
        }
        self.leave_material(io, screen)?;
        if self.focus_target(io, Some(target))?.as_deref() == Some(target) {
            Ok(Some(""))
        } else {
            Ok(None)
        }
    }
}

fn finish_leave(io: &impl Control) -> Result<(), String> {
    let mut acted = false;
    for _ in 0..16 {
        let screen = Pair::read_encounter(io)?;
        if !screen.both(no_charge) {
            return Err("离场确认时出现了消耗提示。".into());
        }
        if screen.both(leave_dialog) {
            if acted {
                return Err("退出确认后页面未变化。".into());
            }
            let confirm = center_button(&screen, LEAVE_CONFIRM).ok_or("未核实退出确认按钮。")?;
            press(io, confirm)?;
            acted = true;
        } else if screen.both(|lines| open_world(lines) && !leave_dialog(lines)) {
            return Ok(());
        } else {
            io.wait(500)?;
        }
    }
    Err("未能核实退出后已返回大世界。".into())
}
