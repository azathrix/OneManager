use super::{assist, compact, daily, has, same, Control, Line, Point};
use serde::Deserialize;
use std::time::{Duration, Instant};

#[derive(Debug, Deserialize, PartialEq)]
#[serde(
    tag = "taskId",
    content = "params",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Farm {
    Tacet {
        guide_index: u8,
        runs: u8,
        waveplate_limit: u16,
        until_daily: bool,
    },
    Forgery {
        guide_index: u8,
        runs: u8,
        waveplate_limit: u16,
        until_daily: bool,
    },
    Simulation {
        material: String,
        runs: u8,
        waveplate_limit: u16,
        until_daily: bool,
    },
    Cultivation {
        category: String,
        runs: u8,
        waveplate_limit: u16,
        until_daily: bool,
    },
    NightmareNest {
        nest_names: String,
        first_echo_only: bool,
        use_liberation: bool,
    },
    #[serde(rename = "farm-echo")]
    Boss {
        boss: String,
        travel_mode: String,
        guide_index: u8,
        boss_level: u8,
        runs: u8,
        respawn_seconds: u64,
        pick_up_echoes: bool,
        use_liberation: bool,
    },
    WeeklyGarden {
        max_minutes: u64,
        claim_rewards: bool,
        blessing: String,
    },
}

const MATERIALS: [&str; 3] = ["共鸣者经验", "武器经验", "贝币"];
const CATEGORIES: [&str; 4] = [
    "共鸣者突破材料",
    "技能升级材料",
    "声骸套装无音区",
    "声骸套装梦魇巢穴",
];

impl Farm {
    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::Tacet { .. } => "无音区",
            Self::Forgery { .. } => "凝素领域",
            Self::Simulation { .. } => "模拟领域",
            Self::Cultivation { .. } => "培养目标",
            Self::NightmareNest { .. } => "梦魇巢穴",
            Self::Boss { .. } => "刷取 4C 声骸",
            Self::WeeklyGarden { .. } => "周常乐园",
        }
    }
    pub(super) fn validate(&self) -> Result<(), String> {
        let index = |i: &u8| (1..=30).contains(i);
        let valid_name = |name: &str| {
            (1..=40).contains(&name.trim().chars().count()) && !name.chars().any(char::is_control)
        };
        let limit = |runs: &u8, budget: &u16, minimum| {
            (1..=20).contains(runs) && (minimum..=240).contains(budget)
        };
        let ok = match self {
            Self::Tacet {
                guide_index,
                runs,
                waveplate_limit,
                ..
            } => index(guide_index) && limit(runs, waveplate_limit, 60),
            Self::Forgery {
                guide_index,
                runs,
                waveplate_limit,
                ..
            } => index(guide_index) && limit(runs, waveplate_limit, 40),
            Self::Simulation {
                material,
                runs,
                waveplate_limit,
                ..
            } => MATERIALS.contains(&material.as_str()) && limit(runs, waveplate_limit, 40),
            Self::Cultivation {
                category,
                runs,
                waveplate_limit,
                ..
            } => {
                CATEGORIES.contains(&category.as_str())
                    && limit(
                        runs,
                        waveplate_limit,
                        if category == CATEGORIES[3] { 0 } else { 40 },
                    )
            }
            Self::Boss {
                boss,
                travel_mode,
                guide_index,
                boss_level,
                runs,
                respawn_seconds,
                ..
            } => {
                valid_name(boss)
                    && ["当前位置", "讨伐强敌", "周本挑战"].contains(&travel_mode.as_str())
                    && index(guide_index)
                    && *boss_level <= 100
                    && (1..=20).contains(runs)
                    && *respawn_seconds <= 300
            }
            Self::NightmareNest { nest_names, .. } => {
                let mut names = std::collections::HashSet::new();
                nest_names.chars().count() <= 200
                    && nest_names
                        .split([',', '，'])
                        .all(|n| valid_name(n) && names.insert(n.trim()))
                    && names.len() <= 10
            }
            Self::WeeklyGarden {
                max_minutes,
                blessing,
                ..
            } => {
                (1..=60).contains(max_minutes)
                    && ["金色", "紫色", "第一项"].contains(&blessing.as_str())
            }
        };
        if !ok {
            return Err(format!("{}的目标、次数或消耗上限有误", self.name()));
        }
        Ok(())
    }

    pub(super) fn run(&self, io: &impl Control) -> Result<String, String> {
        self.validate()?;
        let mut plan = Plan {
            page: self.name(),
            row: 1,
            selection: None,
            cost: Some(0),
            budget: 0,
            runs: 1,
            only_daily: false,
            level: 0,
            delay: 0,
            absorb: false,
            liberation: false,
        };
        match self {
            Self::WeeklyGarden {
                max_minutes,
                claim_rewards,
                blessing,
            } => return garden(io, *max_minutes, *claim_rewards, blessing),
            Self::NightmareNest {
                nest_names,
                first_echo_only,
                use_liberation,
            } => {
                plan.absorb = true;
                plan.liberation = *use_liberation;
                let mut done = 0;
                for nest in nest_names.split([',', '，']) {
                    plan.selection = Some(nest.trim());
                    plan.run(io).map_err(|e| format!("已完成 {done} 处。{e}"))?;
                    done += 1;
                    if *first_echo_only {
                        break;
                    }
                }
                return Ok(format!("已核实 {done} 处巢穴的声骸吸收"));
            }
            Self::Boss {
                boss,
                travel_mode,
                guide_index,
                boss_level,
                runs,
                respawn_seconds,
                pick_up_echoes,
                use_liberation,
            } => {
                plan.page = travel_mode;
                plan.selection = Some(boss.trim());
                plan.row = *guide_index;
                plan.level = *boss_level;
                plan.runs = *runs;
                plan.delay = *respawn_seconds;
                plan.absorb = *pick_up_echoes;
                plan.liberation = *use_liberation;
            }
            Self::Tacet {
                runs,
                waveplate_limit,
                until_daily,
                ..
            }
            | Self::Forgery {
                runs,
                waveplate_limit,
                until_daily,
                ..
            }
            | Self::Simulation {
                runs,
                waveplate_limit,
                until_daily,
                ..
            }
            | Self::Cultivation {
                runs,
                waveplate_limit,
                until_daily,
                ..
            } => {
                plan.runs = *runs;
                plan.budget = *waveplate_limit;
                plan.only_daily = *until_daily;
                match self {
                    Self::Tacet { guide_index, .. } => {
                        plan.cost = Some(60);
                        plan.row = *guide_index;
                    }
                    Self::Forgery { guide_index, .. } => {
                        plan.cost = Some(40);
                        plan.row = *guide_index;
                    }
                    Self::Simulation { material, .. } => {
                        plan.cost = Some(40);
                        plan.selection = Some(material)
                    }
                    Self::Cultivation { category, .. } => {
                        plan.selection = Some(category);
                        plan.absorb = category == CATEGORIES[3];
                        plan.cost = if plan.absorb { Some(0) } else { None };
                    }
                    _ => unreachable!(),
                }
            }
        }
        plan.run(io)
    }
}

struct Plan<'a> {
    page: &'a str,
    row: u8,
    selection: Option<&'a str>,
    cost: Option<u16>,
    budget: u16,
    runs: u8,
    only_daily: bool,
    level: u8,
    delay: u64,
    absorb: bool,
    liberation: bool,
}

fn safe(lines: &[Line]) -> bool {
    !has(
        lines,
        &[
            "购买",
            "补充",
            "是否使用",
            "复苏",
            "复活",
            "结晶波片不足",
            "体力不足",
            "星声",
            "月相",
            "备用波片",
            "结晶溶剂",
            "多人匹配",
            "退出游戏",
            "挑战失败",
            "消耗道具",
            "付费",
            "验证码",
        ],
    )
}

struct Pair(Vec<Line>, Vec<Line>);
impl Pair {
    fn read(io: &impl Control) -> Result<Self, String> {
        let a = io.read(false)?;
        io.wait(350)?;
        let b = io.read(false)?;
        if !safe(&a) || !safe(&b) {
            return Err("检测到资源不足、挑战失败或其他需人工处理的提示，已停止。".into());
        }
        Ok(Self(a, b))
    }
    fn both(&self, p: impl Fn(&[Line]) -> bool) -> bool {
        p(&self.0) && p(&self.1)
    }
    fn has(&self, terms: &[&str]) -> bool {
        self.both(|v| has(v, terms))
    }
    fn target(&self, find: impl Fn(&[Line]) -> Option<Point>) -> Option<Point> {
        let p = find(&self.0)?;
        find(&self.1).filter(|q| same(p, *q))
    }
    fn button(&self, names: &[&str]) -> Option<Point> {
        self.target(|v| one(v, |l| names.contains(&compact(l).as_str())))
    }
    fn act(&self, io: &impl Control, names: &[&str]) -> Result<(), String> {
        let point = self
            .button(names)
            .ok_or_else(|| format!("未确认唯一的「{}」，已停止。", names[0]))?;
        press(io, point)
    }
}

fn one(lines: &[Line], mut matches: impl FnMut(&Line) -> bool) -> Option<Point> {
    let mut found = lines
        .iter()
        .filter(|l| l.height < 0.08 && l.width < 0.36 && matches(l));
    let l = found.next()?;
    found.next().is_none().then_some((l.x, l.y))
}
fn press(io: &impl Control, p: Point) -> Result<(), String> {
    io.click(p)?;
    io.wait(900)
}

fn quantity(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once('/')?;
    let b = b.parse().ok()?;
    let a = a.parse().ok()?;
    (b > 0).then_some((a, b))
}
fn daily_left(lines: &[Line]) -> Option<u16> {
    if super::points(lines)? >= 100 {
        return Some(0);
    }
    let mut used = lines
        .iter()
        .filter(|l| l.x < 0.8 && (0.15..0.81).contains(&l.y))
        .filter_map(|l| {
            compact(l)
                .strip_suffix("/180")?
                .rsplit(|c: char| !c.is_ascii_digit())
                .next()?
                .parse::<u16>()
                .ok()
        });
    let first = used.next()?;
    if used.next().is_some() {
        return None;
    }
    180u16.checked_sub(first)
}
const RECEIPTS: &[&str] = &["获得奖励", "获得物品", "领取成功"];
fn charge(s: &str) -> bool {
    [
        "消耗",
        "扣除",
        "费用",
        "需支付",
        "周本次数",
        "花费",
        "支付",
        "需使用",
        "领取次数",
        "额外扣",
        "扣减",
    ]
    .iter()
    .any(|term| s.contains(term))
}
fn cost(lines: &[Line]) -> Option<u16> {
    if has(lines, RECEIPTS) || lines.iter().any(|l| compact(l).starts_with('F')) {
        return None;
    }
    let mut quoted = lines.iter().map(compact).filter(|s| charge(s));
    let quote = quoted.next()?;
    if quoted.next().is_some() {
        return None;
    }
    let n = quote
        .strip_prefix("领取奖励需消耗")
        .or_else(|| quote.strip_prefix("领取奖励将消耗"))?
        .strip_suffix("点结晶波片")?
        .parse()
        .ok()?;
    matches!(n, 40 | 60).then_some(n)
}

fn receipt(lines: &[Line]) -> bool {
    !lines.iter().any(|l| charge(&compact(l)))
        && !has(
            lines,
            &["未获得", "未领取", "失败", "确认领取", "未成功", "领取奖励"],
        )
        && one(lines, |l| RECEIPTS.contains(&compact(l).as_str())).is_some()
}
fn selected_page(lines: &[Line], page: &str) -> bool {
    !super::daily_page(lines)
        && lines
            .iter()
            .any(|l| (l.y < 0.115 || (l.x >= 0.2 && l.y <= 0.21)) && compact(l) == page)
}

fn guide(io: &impl Control, page: &str) -> Result<Pair, String> {
    let mut screen = Pair::read(io)?;
    if screen.both(assist::play_hud) {
        io.key(0x71)?;
        io.wait(1000)?;
        screen = Pair::read(io)?;
    }
    for _ in 0..3 {
        if screen.has(&[page]) {
            if screen.has(&["前往", "追踪", "挑战", "已击败", "传送", "本周", "培养进度"])
                && screen.both(|lines| selected_page(lines, page))
            {
                return Ok(screen);
            }
            if !screen.has(&["索拉指南", "索拉指引", "周期挑战", "养成指南", "残象探寻"])
            {
                return Err("无法核实指南目录和已选标签。".into());
            }
            screen.act(io, &[page])?;
        } else if screen.has(&[
            "索拉指南",
            "活跃度",
            "周期挑战",
            "残象探寻",
            "强敌讨伐",
            "养成指南",
        ]) {
            let labels: &[&str] = match page {
                "周常乐园" | "周本挑战" => &["周期挑战", "每周挑战"],
                "培养目标" => &["养成指南", "培养指南"],
                _ => &["残象探寻", "资源获取", "周期挑战"],
            };
            screen.act(io, labels)?;
        } else {
            return Err(format!("未识别到指南或{page}页。"));
        }
        screen = Pair::read(io)?;
    }
    if screen.both(|v| selected_page(v, page)) {
        Ok(screen)
    } else {
        Err(format!("未能打开{page}页。"))
    }
}

// A row index refers to the displayed list, not an arbitrary fixed screen coordinate.
impl Plan<'_> {
    fn row_point(&self, lines: &[Line]) -> Option<Point> {
        let mut buttons: Vec<_> = lines
            .iter()
            .filter(|l| {
                l.x > 0.62
                    && (0.17..0.95).contains(&l.y)
                    && matches!(
                        compact(l).as_str(),
                        "前往" | "传送" | "挑战" | "前往挑战" | "追踪"
                    )
            })
            .collect();
        buttons.sort_by(|a, b| a.y.total_cmp(&b.y));
        if buttons.windows(2).any(|p| p[1].y - p[0].y < 0.045) {
            return None;
        }
        let mut row = *buttons.get(usize::from(self.row) - 1)?;
        if let Some(target) = self.selection {
            let (_, y) = one(lines, |l| compact(l) == target)?;
            if matches!(self.page, "讨伐强敌" | "周本挑战") {
                if (row.y - y).abs() > 0.05 {
                    return None;
                }
            } else {
                let mut matches = buttons.into_iter().filter(|l| (l.y - y).abs() < 0.05);
                row = matches.next()?;
                if matches.next().is_some() {
                    return None;
                }
            }
        }
        Some((row.x, row.y))
    }

    fn focus(&self, io: &impl Control) -> Result<Option<String>, String> {
        if self.page == "当前位置" {
            let screen = Pair::read(io)?;
            if !screen.has(&[self.selection.ok_or("需要首领名")?]) || !screen.both(assist::play_hud)
            {
                return Err("无法确认当前位置和所选首领。".into());
            }
            return Ok(self.selection.map(str::to_owned));
        }
        let screen = guide(io, self.page)?;
        if self.page == "培养目标" {
            let deficit = |lines: &[Line]| {
                let (_, y) = one(lines, |l| Some(compact(l).as_str()) == self.selection)?;
                let counts: Vec<_> = lines
                    .iter()
                    .filter(|l| (l.y - y).abs() < 0.065)
                    .filter_map(|l| quantity(&compact(l)))
                    .collect();
                if counts.is_empty() {
                    return None;
                }
                Some(counts.iter().any(|(have, need)| have < need))
            };
            let a = deficit(&screen.0).ok_or("培养目标数量不明确")?;
            if Some(a) != deficit(&screen.1) {
                return Err("培养目标数量发生变化".into());
            }
            if !a || screen.has(&["本周剩余可收取次数0/", "本周剩余可收取次数：0/"])
            {
                return Ok(None);
            }
        }
        let p = screen
            .target(|l| self.row_point(l))
            .ok_or("未连续确认指南目标和同一行入口。请检查名称和可见列表序号。")?;
        // Carry the selected row into the separate challenge screen. Never pay on list position alone.
        let target = if let Some(name) = self.selection {
            name.to_owned()
        } else {
            let title = |v: &[Line]| {
                let mut labels = v
                    .iter()
                    .filter(|l| (0.22..0.65).contains(&l.x) && (l.y - p.1).abs() < 0.04);
                let label = compact(labels.next()?);
                (labels.next().is_none() && label.chars().count() >= 2).then_some(label)
            };
            title(&screen.0)
                .filter(|name| Some(name.clone()) == title(&screen.1))
                .ok_or("未核实所选行对应的关卡名称。")?
        };
        press(io, p)?;
        Ok(Some(target))
    }

    fn run(&self, io: &impl Control) -> Result<String, String> {
        let mut spent = 0;
        let mut done = 0;
        let mut runs = self.runs;
        let mut remaining_daily = None;
        let minimum = self.cost.unwrap_or(40);
        if self.only_daily {
            let ((a, _), (b, _)) = daily::open(io, 700, true)?;
            let left = daily_left(&a)
                .filter(|n| Some(*n) == daily_left(&b))
                .ok_or("无法连续确认日常体力进度，停止刷取。")?;
            if left == 0 {
                return Ok("今日活跃度或波片任务已达标，跳过刷取。".into());
            }
            if minimum > 0 {
                remaining_daily = Some(left);
                runs = runs.min(left.div_ceil(minimum) as u8)
            }
        }
        let Some(target) = self.focus(io)? else {
            return Ok("所选培养目标已满或周次数用尽，未刷取。".into());
        };
        for wave in 1..=runs {
            if spent + minimum > self.budget || remaining_daily.is_some_and(|left| spent >= left) {
                break;
            }
            let stopped = |reason: String| {
                format!("已核实 {done} 轮，已消耗 {spent} 波片。第 {wave} 轮停止，{reason}")
            };
            if wave > 1 && !self.restart(io, &target).map_err(stopped)? {
                break;
            }
            io.progress(&format!(
                "{} · 第 {wave}/{runs} 轮 · 已核实消耗 {spent} 波片",
                self.page
            ));
            let used = self
                .challenge(io, self.budget - spent, &target)
                .map_err(stopped)?;
            spent += used;
            done += 1;
        }
        Ok(format!(
            "已核实 {done} 轮，消耗 {spent}/{} 结晶波片",
            self.budget
        ))
    }

    fn restart(&self, io: &impl Control, target: &str) -> Result<bool, String> {
        io.wait(self.delay * 1000)?;
        if self.page == "当前位置" {
            return self.focus(io).map(|name| name.as_deref() == Some(target));
        }
        let p = Pair::read(io)?;
        if !p.both(|v| v.iter().all(|l| !charge(&compact(l))))
            || !p.both(|v| {
                receipt(v)
                    || one(v, |l| {
                        matches!(compact(l).as_str(), "挑战成功" | "挑战完成")
                    })
                    .is_some()
            })
        {
            return Err("不能核实再次挑战条件。".into());
        }
        if self.page == "培养目标" {
            if p.has(&["退出挑战"]) {
                p.act(io, &["退出挑战"])?;
            }
            return match self.focus(io)? {
                Some(name) if name == target => Ok(true),
                Some(_) => Err("培养目标已变化。".into()),
                None => Ok(false),
            };
        }
        p.act(io, &["再次挑战", "重新挑战"])?;
        Ok(true)
    }

    fn challenge(&self, io: &impl Control, remaining: u16, target: &str) -> Result<u16, String> {
        let start = Instant::now();
        let mut previous = String::new();
        let mut turns = 0;
        let mut idle = 0;
        let mut fought = false;
        let mut level_ok = self.level == 0;
        let mut completed = false;
        let mut confirmed_target = self.page == "当前位置";
        while start.elapsed() < Duration::from_secs(300) {
            let p = Pair::read(io)?;
            if p.both(|v| !selected_page(v, self.page) && v.iter().any(|l| compact(l) == target)) {
                confirmed_target = true;
            }
            if p.both(|v| {
                v.iter().any(|l| {
                    matches!(
                        compact(l).as_str(),
                        "挑战成功" | "挑战完成" | "挑战达成" | "挑战胜利" | "击败成功"
                    )
                })
            }) && fought
            {
                completed = true;
                if self.cost == Some(0) && !self.absorb {
                    return Ok(0);
                }
            }
            if completed && self.cost != Some(0) {
                if !p.both(|v| v.iter().all(|l| !charge(&compact(l)))) {
                    if !confirmed_target {
                        return Err("未核实目标名称，拒绝领取。".into());
                    }
                    let amount = cost(&p.0)
                        .filter(|c| Some(*c) == cost(&p.1))
                        .filter(|c| *c <= remaining && self.cost.is_none_or(|n| n == *c))
                        .ok_or("未确认单次结算费用或超出上限，未扣费。")?;
                    p.act(io, &["确认领取", "领取奖励"])?;
                    let result = Pair::read(io)?;
                    if !result.both(receipt) {
                        return Err("领取后结算不明，不重复领取。".into());
                    }
                    return Ok(amount);
                }
                if p.both(assist::play_hud)
                    && p.target(|v| {
                        let pt = one(v, |l| compact(l).starts_with('F'))?;
                        v.iter()
                            .any(|l| {
                                (l.x, l.y) == pt
                                    && (0.45..0.8).contains(&l.x)
                                    && matches!(compact(l).as_str(), "F领取奖励" | "F：领取奖励")
                            })
                            .then_some(pt)
                    })
                    .is_some()
                {
                    if previous == "settle" {
                        return Err("结算入口未响应，不重试。".into());
                    }
                    io.key(b'F'.into())?;
                    io.wait(850)?;
                    previous = "settle".into();
                    continue;
                }
                if p.has(&["领取奖励"]) && !p.has(&["消耗", "波片", "确认"]) {
                    return Err("未看到明确波片费用，停止领取。".into());
                }
            }
            if !p.both(|v| v.iter().all(|l| !charge(&compact(l)))) {
                return Err("发现未授权的消耗提示。".into());
            }
            if self.absorb
                && fought
                && p.both(assist::play_hud)
                && p.both(|v| {
                    if v.iter().any(|l| charge(&compact(l)))
                        || v.iter().filter(|l| compact(l).starts_with('F')).count() != 1
                    {
                        return false;
                    }
                    one(v, |l| {
                        matches!(compact(l).as_str(), "F吸收" | "F：吸收")
                            && (0.45..0.8).contains(&l.x)
                    })
                    .is_some()
                })
            {
                io.key(b'F'.into())?;
                io.wait(1200)?;
                let receipt = Pair::read(io)?;
                if !receipt.both(|v| {
                    v.iter().any(|l| {
                        matches!(
                            compact(l).as_str(),
                            "获得声骸" | "声骸吸收成功" | "已获得声骸"
                        )
                    })
                }) {
                    return Err("吸收结果不明确，不重试。".into());
                }
                return Ok(0);
            }
            if confirmed_target
                && level_ok
                && assist::combat_step(io, &p.0, &p.1, turns, true, self.liberation)?
            {
                turns += 1;
                fought = true;
                idle = 0;
                previous.clear();
                continue;
            }
            let action = if !fought
                && confirmed_target
                && p.has(&["传送信标", "快速旅行", "传送至", "地图"])
                && p.button(&["快速旅行", "传送"]).is_some()
            {
                Some(vec!["快速旅行", "传送"])
            } else if !fought && confirmed_target && !level_ok && p.has(&["挑战等级", "选择难度"])
            {
                let label = format!("Lv.{}", self.level);
                p.act(io, &[&label])?;
                let verify = Pair::read(io)?;
                if !verify.has(&[&format!("当前等级{label}"), &format!("已选择{label}")]) {
                    return Err("等级选择未确认。".into());
                }
                level_ok = true;
                continue;
            } else if !fought
                && confirmed_target
                && level_ok
                && p.has(&["队伍", "推荐等级", "推荐属性", "挑战目标"])
                && p.button(&["单人挑战", "开始挑战", "开启挑战"]).is_some()
            {
                Some(vec!["单人挑战", "开始挑战", "开启挑战"])
            } else {
                None
            };
            if let Some(labels) = action {
                if previous == labels[0] {
                    return Err("操作后页面未变化。".into());
                }
                previous = labels[0].to_owned();
                p.act(io, &labels)?;
                idle = 0;
            } else {
                idle += 1;
                if idle >= 12 {
                    return Err("没有识别到可操作的传送、战斗或结算界面。".into());
                }
                io.wait(600)?;
            }
        }
        Err("单轮超时，未确认结算。".into())
    }
}

fn garden(io: &impl Control, minutes: u64, claim: bool, blessing: &str) -> Result<String, String> {
    let mut p = guide(io, "周常乐园")?;
    let start = Instant::now();
    let mut previous = String::new();
    let mut turns = 0;
    while start.elapsed() < Duration::from_secs(minutes * 60) {
        if !p.both(|v| v.iter().all(|l| !charge(&compact(l)))) {
            return Err("乐园有额外费用，已停止。".into());
        }
        let full = |v: &[Line]| {
            v.iter().any(|l| {
                matches!(
                    compact(l).as_str(),
                    "6000/6000" | "本周积分6000/6000" | "每周积分6000/6000"
                ) || l.x < 0.29 && l.y > 0.79 && compact(l) == "6000"
            })
        };
        if p.both(full) && p.has(&["乐园", "本周积分", "每周积分"]) {
            if !claim || p.has(&["已领取", "全部领取完毕"]) {
                return Ok("周常乐园积分已满。".into());
            }
            p.act(io, &["领取每周奖励", "一键领取"])?;
            if !Pair::read(io)?.both(|v| receipt(v) || one(v, |l| compact(l) == "已领取").is_some())
            {
                return Err("周常奖励状态不明，不会重试。".into());
            }
            return Ok("周常乐园积分已满，奖励已领取。".into());
        }
        if assist::combat_step(io, &p.0, &p.1, turns, true, false)? {
            turns += 1;
            previous.clear();
        } else if p.has(&["乐园", "选择祝福", "本周积分", "每周积分"]) {
            let (key, point) = if p.has(&["选择祝福"]) {
                (
                    "选择祝福",
                    p.target(|v| {
                        let mut cards: Vec<_> = v
                            .iter()
                            .filter(|l| {
                                l.y > 0.22
                                    && l.y < 0.78
                                    && compact(l).contains("祝福")
                                    && (blessing == "第一项" || compact(l).contains(blessing))
                            })
                            .collect();
                        cards.sort_by(|a, b| a.x.total_cmp(&b.x));
                        cards.first().map(|l| (l.x, l.y))
                    }),
                )
            } else {
                let labels = [
                    "开始游戏",
                    "进入乐园",
                    "确认祝福",
                    "再来一次",
                    "继续挑战",
                    "返回主页",
                ];
                labels
                    .iter()
                    .find_map(|name| p.button(&[name]).map(|b| (*name, Some(b))))
                    .ok_or("未确认乐园可操作项。")?
            };
            if previous == key {
                return Err("乐园操作后页面未变化。".into());
            }
            previous = key.into();
            press(io, point.ok_or("未确认所选祝福。")?)?;
        } else {
            return Err("无法确认乐园状态。".into());
        }
        p = Pair::read(io)?;
    }
    Err("达到乐园时长上限，未确认周积分已满。".into())
}
#[cfg(test)]
mod tests {
    use super::super::{
        fixtures::Screens,
        tests::{line, live_layout},
    };
    use super::*;

    fn setup_simulation(io: &Screens, price: u16) {
        io.twice(
            vec![
                line("模拟领域", 0.2, 0.2),
                line("贝币", 0.46, 0.61),
                line("前往", 0.9, 0.61),
            ],
            false,
        );
        io.twice(
            vec![
                line("贝币", 0.35, 0.15),
                line("推荐等级", 0.2, 0.4),
                line("单人挑战", 0.83, 0.9),
            ],
            false,
        );
        io.twice(
            vec![
                line("UID", 0.9, 0.97),
                line("12000/12000", 0.5, 0.94),
                line("Lv.90 目标", 0.49, 0.08),
            ],
            false,
        );
        io.twice(
            vec![
                line("挑战成功", 0.52, 0.21),
                line(&format!("领取奖励需消耗{price}点结晶波片"), 0.5, 0.5),
                line("确认领取", 0.64, 0.7),
            ],
            false,
        );
    }

    #[test]
    fn material_target_confirmed_cost_and_limit() {
        let task = Farm::Simulation {
            material: "贝币".into(),
            runs: 3,
            waveplate_limit: 40,
            until_daily: false,
        };
        let io = Screens::default();
        setup_simulation(&io, 40);
        io.twice(vec![line("获得奖励", 0.5, 0.15)], false);
        assert!(task.run(&io).unwrap().contains("40/40"));
        assert_eq!(
            *io.actions.borrow(),
            [
                "click 0.9 0.61",
                "click 0.83 0.9",
                "click 0.5 0.5",
                "click 0.64 0.7"
            ]
        );
        let io = Screens::default();
        setup_simulation(&io, 60);
        assert!(task.run(&io).unwrap_err().contains("费用"));
        assert_eq!(io.actions.borrow().len(), 3);
        let io = Screens::default();
        setup_simulation(&io, 40);
        io.twice(vec![line("未识别", 0.5, 0.15)], false);
        assert!(task.run(&io).unwrap_err().contains("结算不明"));
        assert_eq!(io.actions.borrow().len(), 4);
    }

    #[test]
    fn interrupted_restart_preserves_verified_spend() {
        let task = Farm::Simulation {
            material: "贝币".into(),
            runs: 2,
            waveplate_limit: 80,
            until_daily: false,
        };
        let io = Screens::default();
        setup_simulation(&io, 40);
        io.twice(vec![line("获得奖励", 0.5, 0.15)], false);
        let outcome = task.run(&io).unwrap_err();
        assert!(outcome.starts_with("已核实 1 轮，已消耗 40 波片。第 2 轮停止"));
        assert_eq!(io.actions.borrow().len(), 4);
    }

    #[test]
    fn conflicting_costs_stale_results_and_wrong_target_are_never_accepted() {
        let task = Farm::Simulation {
            material: "贝币".into(),
            runs: 1,
            waveplate_limit: 40,
            until_daily: false,
        };
        let mut bad = live_layout();
        bad[6].text = "10".into();
        bad.push(line("181/180", 0.51, 0.47));
        assert_eq!(daily_left(&bad), None);
        assert!(!selected_page(
            &[line("模拟领域", 0.11, 0.5), line("前往", 0.9, 0.6)],
            "模拟领域"
        ));
        for extra in [
            "领取奖励需消耗80点结晶波片",
            "另需消耗1次周本次数",
            "获得奖励",
            "F领取奖励",
        ] {
            let io = Screens::default();
            setup_simulation(&io, 40);
            for (lines, _) in io.frames.borrow_mut().iter_mut().skip(6) {
                lines.push(line(extra, 0.55, 0.58));
            }
            assert!(task.run(&io).is_err());
            assert_eq!(io.actions.borrow().len(), 3);
        }
        for extra in ["未获得奖励", "未领取成功", "领取失败"] {
            let io = Screens::default();
            setup_simulation(&io, 40);
            io.twice(vec![line(extra, 0.5, 0.3)], false);
            assert!(task.run(&io).is_err());
            assert_eq!(io.actions.borrow().len(), 4);
        }
        let io = Screens::default();
        setup_simulation(&io, 40);
        for (lines, _) in io.frames.borrow_mut().iter_mut().skip(2).take(2) {
            lines[0].text = "其他挑战".into();
        }
        assert!(task.run(&io).is_err());
        assert!(io.actions.borrow().len() <= 2);
    }
    #[test]
    fn daily_stop_and_weekly_cap_avoid_spending() {
        let io = Screens::default();
        io.twice(live_layout(), true);
        let task = Farm::Tacet {
            guide_index: 1,
            runs: 4,
            waveplate_limit: 240,
            until_daily: true,
        };
        assert!(task.run(&io).unwrap().contains("跳过"));
        io.twice(
            vec![
                line("周常乐园", 0.21, 0.17),
                line("本周积分6000/6000", 0.2, 0.81),
            ],
            false,
        );
        assert!(garden(&io, 2, false, "金色").unwrap().contains("已满"));
        assert!(io.actions.borrow().is_empty());
    }

    #[test]
    fn cultivation_no_deficit_or_ambiguous_button() {
        let io = Screens::default();
        io.twice(
            vec![
                line("培养目标", 0.11, 0.06),
                line("技能升级材料", 0.32, 0.26),
                line("20/20", 0.61, 0.26),
                line("前往", 0.88, 0.26),
            ],
            false,
        );
        let task = Farm::Cultivation {
            category: "技能升级材料".into(),
            runs: 1,
            waveplate_limit: 40,
            until_daily: false,
        };
        assert!(task.run(&io).unwrap().contains("已满"));
        io.twice(
            vec![
                line("无音区", 0.11, 0.13),
                line("前往", 0.84, 0.3),
                line("传送", 0.93, 0.3),
            ],
            false,
        );
        let task = Farm::Tacet {
            guide_index: 1,
            runs: 1,
            waveplate_limit: 60,
            until_daily: false,
        };
        assert!(task.run(&io).is_err());
        assert!(io.actions.borrow().is_empty());
    }
}
