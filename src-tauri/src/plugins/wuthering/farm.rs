mod budget;
mod garden;
mod guide;
mod materials;
mod routes;

use super::{assist, compact, daily, has, same, Control, Line, Point, StepStatus};
use assist::combat::{self, Frame, RotationStep, Settings, State};
use serde::Deserialize;
use std::cell::Cell;
use std::time::{Duration, Instant};

use garden::run as garden;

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
        #[serde(default)]
        dungeon_name: String,
        #[serde(default)]
        by_output: bool,
        runs: u8,
        waveplate_limit: u16,
        until_daily: bool,
        #[serde(default)]
        use_available: bool,
        #[serde(default)]
        double_reward: bool,
        #[serde(default)]
        reserve_waveplates: u16,
        #[serde(default)]
        approach_target: bool,
        #[serde(default)]
        combat: FarmCombat,
    },
    Forgery {
        guide_index: u8,
        #[serde(default)]
        dungeon_name: String,
        #[serde(default)]
        by_output: bool,
        runs: u8,
        waveplate_limit: u16,
        until_daily: bool,
        #[serde(default)]
        use_available: bool,
        #[serde(default)]
        double_reward: bool,
        #[serde(default)]
        reserve_waveplates: u16,
        #[serde(default)]
        approach_target: bool,
        #[serde(default)]
        combat: FarmCombat,
    },
    Simulation {
        material: String,
        runs: u8,
        waveplate_limit: u16,
        until_daily: bool,
        #[serde(default)]
        use_available: bool,
        #[serde(default)]
        double_reward: bool,
        #[serde(default)]
        reserve_waveplates: u16,
        #[serde(default)]
        approach_target: bool,
        #[serde(default)]
        combat: FarmCombat,
    },
    Cultivation {
        category: String,
        #[serde(default)]
        target_character: String,
        #[serde(default)]
        select_target: bool,
        #[serde(default)]
        daily_limit: u16,
        #[serde(default)]
        preview_only: bool,
        runs: u8,
        waveplate_limit: u16,
        until_daily: bool,
        #[serde(default)]
        reserve_waveplates: u16,
        #[serde(default)]
        approach_target: bool,
        #[serde(default)]
        combat: FarmCombat,
    },
    NightmareNest {
        nest_names: String,
        #[serde(default)]
        all_nests: bool,
        first_echo_only: bool,
        use_liberation: bool,
        #[serde(default)]
        approach_target: bool,
        #[serde(default)]
        combat: FarmCombat,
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
        #[serde(default)]
        approach_target: bool,
        #[serde(default)]
        combat: FarmCombat,
    },
    WeeklyGarden {
        max_minutes: u64,
        claim_rewards: bool,
        blessing: String,
    },
}

#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct FarmCombat {
    use_resonance_skill: Option<bool>,
    use_liberation: Option<bool>,
    use_echo_skill: bool,
    rotate_team: bool,
    team_characters: String,
    auto_target: bool,
    use_profiles: bool,
    healer_slot: u8,
    heal_below_percent: Option<u8>,
    heavy_attack_ms: u64,
    rotation: Vec<RotationStep>,
}

impl FarmCombat {
    pub(super) fn settings(&self, use_liberation: bool) -> Result<Settings, String> {
        Settings::new(
            self.use_resonance_skill.unwrap_or(true),
            self.use_liberation.unwrap_or(use_liberation),
            self.use_echo_skill,
            self.rotate_team,
            &self.team_characters,
            self.healer_slot,
            self.heal_below_percent.unwrap_or(40),
        )?
        .with_auto_target(self.auto_target)
        .with_profiles(self.use_profiles)
        .with_heavy_attack(self.heavy_attack_ms)?
        .with_rotation(&self.rotation)
    }
}

const MATERIALS: [&str; 3] = ["共鸣者经验", "武器经验", "贝币"];
const CATEGORIES: [&str; 4] = [
    "共鸣者突破材料",
    "技能升级材料",
    "声骸套装无音区",
    "声骸套装梦魇巢穴",
];
const CULTIVATION_PLANS: [(&str, &[usize]); 3] = [
    ("突破 → 技能", &[0, 1]),
    ("聚落 → 突破 → 技能", &[3, 0, 1]),
    ("聚落 → 突破 → 技能 → 无音区", &[3, 0, 1, 2]),
];
fn directions(category: &str) -> Vec<&str> {
    CULTIVATION_PLANS
        .iter()
        .find(|(name, _)| *name == category)
        .map(|(_, ids)| ids.iter().map(|i| CATEGORIES[*i]).collect())
        .unwrap_or_else(|| vec![category])
}
const BOSS_GUIDES: &[&str] = &["讨伐强敌", "周本挑战", "特殊梦魇", "特异梦魇"];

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
        if let Self::Cultivation {
            target_character,
            select_target,
            daily_limit,
            ..
        } = self
        {
            if *daily_limit > 240 || *select_target && !combat::known_character(target_character) {
                return Err("请核对自动切换的共鸣者与每日培养预算。".into());
            }
        }
        let (reserve, name) = match self {
            Self::Tacet {
                reserve_waveplates,
                dungeon_name,
                ..
            }
            | Self::Forgery {
                reserve_waveplates,
                dungeon_name,
                ..
            } => (*reserve_waveplates, dungeon_name.as_str()),
            Self::Simulation {
                reserve_waveplates, ..
            } => (*reserve_waveplates, ""),
            Self::Cultivation {
                reserve_waveplates,
                target_character,
                ..
            } => (*reserve_waveplates, target_character.as_str()),
            _ => (0, ""),
        };
        if name.is_empty()
            && matches!(
                self,
                Self::Tacet {
                    by_output: true,
                    ..
                } | Self::Forgery {
                    by_output: true,
                    ..
                }
            )
        {
            return Err("请填写产出名称。".into());
        }
        if reserve > 240
            || name.chars().count() > 40
            || name.chars().any(char::is_control)
            || name.trim() != name
        {
            return Err("请检查目标名称与保留波片数量。".into());
        }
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
                directions(category)
                    .iter()
                    .all(|name| CATEGORIES.contains(name))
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
                    && (travel_mode == "当前位置" || BOSS_GUIDES.contains(&travel_mode.as_str()))
                    && index(guide_index)
                    && *boss_level <= 100
                    && (1..=20).contains(runs)
                    && *respawn_seconds <= 300
            }
            Self::NightmareNest {
                all_nests: true,
                approach_target,
                ..
            } => !approach_target,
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
        if let Some((combat, liberation)) = self.combat() {
            combat.settings(liberation)?;
        }
        routes::validate(self)?;
        Ok(())
    }

    fn combat(&self) -> Option<(&FarmCombat, bool)> {
        match self {
            Self::Tacet { combat, .. }
            | Self::Forgery { combat, .. }
            | Self::Simulation { combat, .. }
            | Self::Cultivation { combat, .. } => Some((combat, false)),
            Self::NightmareNest {
                combat,
                use_liberation,
                ..
            }
            | Self::Boss {
                combat,
                use_liberation,
                ..
            } => Some((combat, *use_liberation)),
            Self::WeeklyGarden { .. } => None,
        }
    }

    pub(super) fn run(&self, io: &impl Control) -> Result<String, String> {
        self.run_tracked(io, &Cell::new(false)).map(|(_, msg)| msg)
    }

    pub(super) fn outcome(&self, io: &impl Control) -> (StepStatus, String) {
        let pending_receipt = Cell::new(false);
        match self.run_tracked(io, &pending_receipt) {
            Ok(result) => result,
            Err(reason) if pending_receipt.get() => (StepStatus::Unknown, reason),
            Err(reason) => (StepStatus::Failed, reason),
        }
    }

    fn run_tracked(
        &self,
        io: &impl Control,
        pending_receipt: &Cell<bool>,
    ) -> Result<(StepStatus, String), String> {
        self.validate()?;
        if let Self::Cultivation {
            preview_only: true,
            target_character,
            category,
            ..
        } = self
        {
            let mut details = Vec::new();
            let mut failed = false;
            for dir in directions(category) {
                io.wait(0)?;
                match materials::preview(io, target_character, dir) {
                    Ok(info) => details.push(format!("{dir} · {info}")),
                    Err(reason) => {
                        io.preflight()?;
                        io.wait(0)?;
                        failed = true;
                        details.push(format!("{dir} · 识别失败：{reason}"));
                    }
                }
            }
            let report = details.join("；");
            if failed {
                return Err(report);
            }
            return Ok((StepStatus::Success, report));
        }
        let Some((combat, liberation)) = self.combat() else {
            let Self::WeeklyGarden {
                max_minutes,
                claim_rewards,
                blessing,
            } = self
            else {
                unreachable!()
            };
            return garden(io, *max_minutes, *claim_rewards, blessing, pending_receipt);
        };
        let mut plan = Plan {
            page: self.name(),
            row: 1,
            selection: None,
            cost: Some(0),
            budget: 0,
            reserve: 0,
            by_output: false,
            double_reward: false,
            use_available: false,
            character: "",
            shared: None,
            select_target: false,
            runs: 1,
            only_daily: false,
            level: 0,
            delay: 0,
            absorb: false,
            clear_nest: false,
            approach_target: false,
            combat,
            liberation,
            pending_receipt,
        };
        match self {
            Self::WeeklyGarden { .. } => unreachable!(),
            Self::NightmareNest {
                nest_names,
                all_nests,
                first_echo_only,
                approach_target,
                ..
            } => {
                plan.absorb = true;
                plan.clear_nest = !first_echo_only;
                plan.approach_target = *approach_target;
                let mut visited = 0;
                let mut skipped = 0;
                let mut echoes = 0;
                let mut targets = Vec::new();
                if *all_nests {
                    for page in ["残象聚落", "梦魇祓除"] {
                        let screen = guide(io, page)?;
                        for name in guide::nests::discover(io, screen, page)? {
                            if targets.contains(&name) {
                                return Err("不同巢穴页出现同名目标，已停止。".into());
                            }
                            targets.push(name);
                        }
                    }
                    if targets.is_empty() {
                        return Ok((StepStatus::Skipped, "未发现进度为零的巢穴。".into()));
                    }
                } else {
                    targets.extend(nest_names.split([',', '，']).map(|s| s.trim().to_owned()));
                }
                for nest in &targets {
                    let nest = nest.as_str();
                    plan.selection = Some(nest);
                    let prior = |e| {
                        format!("已核实 {visited} 处巢穴、吸收 {echoes} 次。「{nest}」停止，{e}")
                    };
                    let Some(target) = plan.focus(io).map_err(prior)? else {
                        skipped += 1;
                        continue;
                    };
                    let Some(round) = plan.play_round(io, 0, &target).map_err(prior)? else {
                        skipped += 1;
                        continue;
                    };
                    visited += 1;
                    echoes += u32::from(round.echoes);
                    return_from_route(io, round.final_screen, plan.page).map_err(|reason| {
                        format!(
                            "已核实 {visited} 处巢穴、吸收 {echoes} 次。「{nest}」停止，{reason}"
                        )
                    })?;
                    if *first_echo_only && round.echoes > 0 {
                        break;
                    }
                }
                let status = if visited == 0 {
                    StepStatus::Skipped
                } else {
                    StepStatus::Success
                };
                return Ok((
                    status,
                    format!(
                        "已核实 {visited} 处巢穴、吸收 {echoes} 次，跳过 {skipped} 处已完成巢穴。"
                    ),
                ));
            }
            Self::Boss {
                boss,
                travel_mode,
                guide_index,
                boss_level,
                runs,
                respawn_seconds,
                pick_up_echoes,
                approach_target,
                ..
            } => {
                plan.page = travel_mode;
                plan.selection = Some(boss.trim());
                plan.row = *guide_index;
                plan.level = *boss_level;
                plan.runs = *runs;
                plan.delay = *respawn_seconds;
                plan.absorb = *pick_up_echoes;
                plan.approach_target = *approach_target;
            }
            Self::Tacet {
                runs,
                waveplate_limit,
                until_daily,
                reserve_waveplates,
                approach_target,
                ..
            }
            | Self::Forgery {
                runs,
                waveplate_limit,
                until_daily,
                reserve_waveplates,
                approach_target,
                ..
            }
            | Self::Simulation {
                runs,
                waveplate_limit,
                until_daily,
                reserve_waveplates,
                approach_target,
                ..
            }
            | Self::Cultivation {
                runs,
                waveplate_limit,
                until_daily,
                reserve_waveplates,
                approach_target,
                ..
            } => {
                plan.runs = *runs;
                plan.budget = *waveplate_limit;
                plan.only_daily = *until_daily;
                plan.reserve = *reserve_waveplates;
                plan.double_reward = matches!(
                    self,
                    Self::Tacet {
                        double_reward: true,
                        ..
                    } | Self::Forgery {
                        double_reward: true,
                        ..
                    } | Self::Simulation {
                        double_reward: true,
                        ..
                    }
                );
                plan.by_output = matches!(
                    self,
                    Self::Tacet {
                        by_output: true,
                        ..
                    } | Self::Forgery {
                        by_output: true,
                        ..
                    }
                );
                plan.use_available = matches!(
                    self,
                    Self::Tacet {
                        use_available: true,
                        ..
                    } | Self::Forgery {
                        use_available: true,
                        ..
                    } | Self::Simulation {
                        use_available: true,
                        ..
                    }
                );
                match self {
                    Self::Tacet { dungeon_name, .. } | Self::Forgery { dungeon_name, .. }
                        if !dungeon_name.is_empty() =>
                    {
                        plan.selection = Some(dungeon_name)
                    }
                    Self::Cultivation {
                        target_character,
                        select_target,
                        ..
                    } => {
                        plan.character = target_character;
                        plan.select_target = *select_target
                    }
                    _ => {}
                }
                plan.approach_target = *approach_target;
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
                        plan.cost = match category.as_str() {
                            "声骸套装无音区" => Some(60),
                            "声骸套装梦魇巢穴" => Some(0),
                            _ => None,
                        };
                    }
                    _ => unreachable!(),
                }
            }
        }
        if let Self::Cultivation {
            category,
            daily_limit,
            ..
        } = self
        {
            if *daily_limit > 0 && category != CATEGORIES[3] {
                let shared = budget::Budget::open(*daily_limit)?;
                let remaining = shared.remaining()?;
                io.progress(&format!(
                    "今日共用培养预算剩余 {remaining}/{daily_limit} 波片"
                ));
                plan.budget = plan.budget.min(remaining);
                plan.shared = Some(shared);
            }
            let dirs = directions(category);
            if dirs.len() > 1 {
                let mut reports = Vec::new();
                let mut usage = Usage::default();
                let mut total = Usage::default();
                for dir in dirs {
                    plan.selection = Some(dir);
                    plan.absorb = dir == CATEGORIES[3];
                    plan.cost = if plan.absorb {
                        Some(0)
                    } else if dir == CATEGORIES[2] {
                        Some(60)
                    } else {
                        None
                    };
                    if plan.runs == 0 || plan.budget < plan.cost.unwrap_or(40) {
                        break;
                    }
                    let (_, report) = plan.run(io, &mut usage).map_err(|reason| {
                        format!(
                            "已核实 {} 轮，已消耗 {} 波片。{dir}停止，{reason}",
                            total.runs, total.spent
                        )
                    })?;
                    reports.push(report);
                    total.spent += usage.spent;
                    total.runs += usage.runs;
                    plan.budget -= usage.spent;
                    plan.runs -= usage.runs;
                    if usage.daily_done || usage.budget_limited {
                        break;
                    }
                }
                return Ok((
                    if total.runs == 0 {
                        StepStatus::Skipped
                    } else {
                        StepStatus::Success
                    },
                    format!(
                        "已核实 {} 轮，消耗 {}/{} 结晶波片。{}",
                        total.runs,
                        total.spent,
                        total.spent + plan.budget,
                        reports.join("；")
                    ),
                ));
            }
        }
        plan.run(io, &mut Usage::default())
    }
}

#[derive(Default)]
struct Usage {
    runs: u8,
    spent: u16,
    daily_done: bool,
    budget_limited: bool,
}

struct Plan<'a> {
    page: &'a str,
    row: u8,
    selection: Option<&'a str>,
    cost: Option<u16>,
    budget: u16,
    reserve: u16,
    by_output: bool,
    double_reward: bool,
    use_available: bool,
    character: &'a str,
    select_target: bool,
    shared: Option<budget::Budget>,
    runs: u8,
    only_daily: bool,
    level: u8,
    delay: u64,
    absorb: bool,
    clear_nest: bool,
    approach_target: bool,
    combat: &'a FarmCombat,
    liberation: bool,
    pending_receipt: &'a Cell<bool>,
}

struct Round {
    used: u16,
    echoes: u16,
    final_screen: Pair,
}

enum Encounter {
    Verified(Round),
    Recover,
    Exhausted,
}

const EXIT: &[&str] = &["退出挑战", "离开挑战"];
const SUCCESS: &[&str] = &["挑战成功", "挑战完成", "挑战达成", "挑战胜利", "击败成功"];

fn no_charge(lines: &[Line]) -> bool {
    lines.iter().all(|line| !charge_quote(&compact(line)))
}

fn exact(lines: &[Line], labels: &[&str]) -> bool {
    lines
        .iter()
        .any(|line| labels.contains(&compact(line).as_str()))
}

fn echo_receipt(lines: &[Line]) -> bool {
    exact(lines, &["获得声骸", "声骸吸收成功", "已获得声骸"])
}

fn nest_clear_status(line: &Line) -> bool {
    let text = compact(line);
    matches!(text.as_str(), "巢穴已清理" | "清剿完成")
        || routes::cleared(&text)
        || text
            .strip_prefix("巢穴进度")
            .or_else(|| text.strip_prefix("清剿进度"))
            .and_then(|s| quantity(s.trim_start_matches([':', '：'])))
            .is_some_and(|(current, total)| current == total)
}

fn completed_nest_row(lines: &[Line], name: &str) -> bool {
    one(lines, |line| compact(line) == name).is_some_and(|(_, y)| {
        lines.iter().any(|line| {
            if (line.y - y).abs() >= 0.06 {
                return false;
            }
            let label = compact(line);
            nest_clear_status(line)
                || matches!(label.as_str(), "今日已完成" | "已完成")
                || label
                    .strip_prefix("剩余残象")
                    .and_then(|value| quantity(value.trim_start_matches([':', '：'])))
                    .is_some_and(|(remaining, _)| remaining == 0)
        })
    })
}

fn f_prompt(lines: &[Line], expected: &[&str]) -> Option<Point> {
    if !assist::play_hud(lines) || lines.iter().filter(|l| compact(l).starts_with('F')).count() != 1
    {
        return None;
    }
    one(lines, |l| {
        (0.45..0.8).contains(&l.x)
            && (0.30..0.78).contains(&l.y)
            && compact(l).strip_prefix('F').is_some_and(|label| {
                if label.is_empty() {
                    let label = one(lines, |other| {
                        let gap = other.x - other.width / 2.0 - l.x - l.width / 2.0;
                        (0.0..0.16).contains(&gap) && (l.y - other.y).abs() < 0.024
                    });
                    return label.is_some_and(|point| {
                        lines.iter().any(|other| {
                            (other.x, other.y) == point
                                && expected.contains(&compact(other).as_str())
                        })
                    });
                }
                expected.contains(&label.trim_start_matches([':', '：']))
            })
    })
}

fn target_in_view(lines: &[Line], target: &str) -> bool {
    lines.iter().any(|l| {
        let text = compact(l);
        text == target || route_target(&text) == Some(target)
    }) || boss_enemy(lines).as_deref() == Some(target)
}

fn boss_enemy(lines: &[Line]) -> Option<String> {
    let mut labels = lines.iter().filter_map(|line| {
        if !(0.28..0.72).contains(&line.x) || !(0.025..0.19).contains(&line.y) {
            return None;
        }
        let label = compact(line);
        let suffix = label.strip_prefix("Lv.")?;
        let name = suffix.trim_start_matches(|ch: char| ch.is_ascii_digit());
        if name.len() == suffix.len() {
            return None;
        }
        if !name.is_empty() {
            return Some(name.to_owned());
        }
        let mut nearby = lines.iter().filter_map(|other| {
            let text = compact(other);
            (other.x > line.x
                && other.x - line.x < 0.17
                && (other.y - line.y).abs() < 0.025
                && text.chars().any(char::is_alphabetic))
            .then_some(text)
        });
        nearby.next().filter(|_| nearby.next().is_none())
    });
    let name = labels.next()?;
    labels.next().is_none().then_some(name)
}

fn different_route(lines: &[Line], target: &str) -> bool {
    lines
        .iter()
        .any(|line| route_target(&compact(line)).is_some_and(|name| name != target))
}

fn route_target(text: &str) -> Option<&str> {
    ["挑战目标", "确认传送至", "传送至", "已到达"]
        .iter()
        .find_map(|label| {
            text.strip_prefix(label)
                .and_then(|rest| rest.strip_prefix([':', '：']))
                .filter(|name| !name.is_empty())
        })
}

fn return_from_route(io: &impl Control, mut pair: Pair, page: &str) -> Result<(), String> {
    if !pair.both(no_charge) {
        return Err("离场条件不明确。".into());
    }
    if pair.button(EXIT).is_some()
        && pair.both(|v| v.iter().any(nest_clear_status) || exact(v, SUCCESS))
    {
        pair.act(io, EXIT)?;
        pair = Pair::read(io)?;
        if pair.button(EXIT).is_some() {
            return Err("退出操作后仍能看到原挑战出口。".into());
        }
    }
    if !pair.both(|v| {
        no_charge(v)
            && !exact(v, EXIT)
            && (selected_page(v, page)
                || (assist::play_hud(v)
                    && !has(
                        v,
                        &[
                            "副本内",
                            "挑战中",
                            "是否退出",
                            "退出副本",
                            "继续挑战",
                            "再次挑战",
                        ],
                    )))
    }) {
        return Err("无法核实出口或已返回大世界。".into());
    }
    Ok(())
}

fn reconnecting(lines: &[Line]) -> bool {
    !lines.is_empty()
        && lines.iter().all(|l| {
            matches!(
                compact(l).trim_end_matches(['.', '…']),
                "正在重新连接" | "正在重连" | "网络异常，正在重新连接"
            )
        })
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
            "匹配中",
            "正在匹配",
            "匹配成功",
            "是否加入队伍",
            "退出游戏",
            "消耗道具",
            "付费",
            "验证码",
            "网络异常",
            "正在重连",
            "正在重新连接",
            "连接中断",
            "断开连接",
            "角色已倒下",
            "全队阵亡",
        ],
    )
}

struct Pair(Frame, Frame);
impl Pair {
    fn read(io: &impl Control) -> Result<Self, String> {
        let pair = Self::read_encounter(io)?;
        if pair.failed()? {
            return Err("检测到挑战失败提示，已停止。".into());
        }
        Ok(pair)
    }
    fn read_encounter(io: &impl Control) -> Result<Self, String> {
        Self::read_for_combat(io, false, false, None)
    }
    fn read_for_combat(
        io: &impl Control,
        team: bool,
        fighting: bool,
        resume: Option<&str>,
    ) -> Result<Self, String> {
        let read = || {
            if team {
                io.read_combat_frame()
            } else {
                io.read(false).map(Into::into)
            }
        };
        let mut a = read()?;
        // Wait only for a standalone reconnect overlay. Never press a recovery button.
        let interrupted = reconnecting(&a);
        if interrupted && resume.is_some() {
            for _ in 0..3 {
                if !reconnecting(&a) {
                    break;
                }
                io.progress("等待游戏自动重连…");
                io.wait(1500)?;
                a = read()?;
            }
        }
        io.wait(if fighting { 150 } else { 350 })?;
        let b = read()?;
        if !safe(&a) || !safe(&b) {
            return Err("检测到资源不足、挑战失败或其他需人工处理的提示，已停止。".into());
        }
        let pair = Self(a, b);
        if interrupted
            && !resume.is_some_and(|name| {
                pair.both(|v| {
                    target_in_view(v, name)
                        && no_charge(v)
                        && !has(v, SUCCESS)
                        && assist::play_hud(v)
                })
            })
        {
            return Err("重连后无法复核战斗目标，已停止。".into());
        }
        Ok(pair)
    }
    fn failed(&self) -> Result<bool, String> {
        let failed = |v: &[Line]| has(v, &["挑战失败"]);
        let before = failed(&self.0);
        if before != failed(&self.1) {
            return Err("画面中的挑战失败状态不一致，已停止。".into());
        }
        Ok(before)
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

    fn weekly_remaining(&self) -> Result<Option<u32>, String> {
        self.verified_weekly_remaining(None)
    }

    fn verified_weekly_remaining(&self, row: Option<Point>) -> Result<Option<u32>, String> {
        let first = weekly_remaining(&self.0, row)?;
        let last = weekly_remaining(&self.1, row)?;
        if first != last {
            return Err("两帧本周剩余次数不一致，已停止。".into());
        }
        Ok(last)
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

fn labeled_quantity(text: &str) -> Option<(&str, (u32, u32))> {
    let text = text.trim_end_matches([')', '）']);
    let (left, _) = text.split_once('/')?;
    let number_start = left.trim_end_matches(|ch: char| ch.is_ascii_digit()).len();
    let prefix = text[..number_start].trim_end_matches([':', '：', '(', '（']);
    Some((prefix, quantity(&text[number_start..])?))
}

fn material_label(text: &str) -> bool {
    matches!(
        text,
        "材料"
            | "材料数量"
            | "所需材料"
            | "需求材料"
            | "持有数量"
            | "已拥有"
            | "已持有"
            | "声骸进度"
            | "培养进度"
    )
}

fn material_counts(lines: &[Line], name: &str, button: Point) -> Option<Vec<(String, u32, u32)>> {
    let (x, y) = one(lines, |line| compact(line) == name)?;
    let material_panel = exact(lines, &["所需材料", "声骸培养"]);
    let row: Vec<_> = lines
        .iter()
        .filter(|line| {
            line.x < button.0
                && (line.x > x && (line.y - y).abs() < 0.06
                    || material_panel && line.x > 0.35 && (0.01..0.075).contains(&(line.y - y)))
        })
        .map(|line| (line, compact(line)))
        .collect();
    let mut counts: Vec<_> = row
        .iter()
        .filter_map(|(line, text)| labeled_quantity(text).map(|value| (*line, value)))
        .collect();
    counts.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    let single = counts.len() == 1 && row.iter().all(|(_, text)| !text.contains("次数"));
    let mut details = Vec::new();
    for (slot, (line, (mut label, (have, need)))) in counts.into_iter().enumerate() {
        if label.is_empty() {
            let nearest = row
                .iter()
                .filter(|(other, _)| {
                    other.x < line.x && line.x - other.x <= 0.16 && (other.y - line.y).abs() < 0.025
                })
                .max_by(|(a, _), (b, _)| a.x.total_cmp(&b.x));
            label = match nearest.map(|(_, text)| text.as_str()) {
                Some(label) if material_label(label) || label.contains("次数") => label,
                // Older guide layouts may split off a single full count. Use it only to skip.
                None if single && have >= need => name,
                None if material_panel && (0.01..0.075).contains(&(line.y - y)) => {
                    details.push((format!("材料{}", slot + 1), have, need));
                    continue;
                }
                _ => return None,
            };
        }
        if label != name && !material_label(label) && !label.contains("次数") {
            return None;
        }
        if details.iter().any(|(known, _, _)| known == label) {
            return None;
        }
        details.push((label.to_owned(), have, need));
    }
    details
        .iter()
        .any(|(label, _, _)| !label.contains("次数"))
        .then_some(details)
}

fn daily_left(lines: &[Line]) -> Option<u16> {
    if super::points(lines)? >= 100 {
        return Some(0);
    }
    let waveplate =
        |text: &str| text.contains("结晶波片") && (text.contains("消耗") || text.contains("使用"));
    let mut used = lines
        .iter()
        .filter(|l| l.x < 0.8 && (0.15..0.81).contains(&l.y))
        .filter_map(|l| {
            let text = compact(l);
            let (label, (used, total)) = labeled_quantity(&text)?;
            let bound = waveplate(label)
                || label.is_empty()
                    && lines.iter().any(|title| {
                        title.x < l.x && (title.y - l.y).abs() < 0.04 && waveplate(&compact(title))
                    });
            (total == 180 && used <= total && bound).then_some(used as u16)
        });
    let first = used.next()?;
    if used.next().is_some() {
        return None;
    }
    180u16.checked_sub(first)
}

fn checked_daily_left(io: &impl Control) -> Result<u16, String> {
    let ((a, _), (b, _)) = daily::open(io, 700, true)?;
    daily_left(&a)
        .filter(|n| Some(*n) == daily_left(&b))
        .ok_or_else(|| "无法连续确认日常体力进度，停止刷取。".into())
}
const RECEIPTS: &[&str] = &["获得奖励", "获得物品", "领取成功"];
const WEEKLY_REMAINING: &[&str] = &[
    "本周剩余可收取次数",
    "本周剩余领取次数",
    "本周剩余次数",
    "剩余周本次数",
];

fn weekly_label(text: &str) -> Option<&str> {
    WEEKLY_REMAINING.iter().find_map(|label| {
        text.strip_prefix(label)
            .map(|rest| rest.trim_start_matches([':', '：']))
    })
}

fn remaining_count(text: &str) -> Option<u32> {
    quantity(text)
        .filter(|(remaining, total)| remaining <= total)
        .map(|(remaining, _)| remaining)
        .or_else(|| text.parse().ok())
}

fn weekly_remaining(lines: &[Line], row: Option<Point>) -> Result<Option<u32>, String> {
    let mut fields = lines.iter().filter_map(|line| {
        if row.is_some_and(|(x, y)| line.x >= x || (line.y - y).abs() >= 0.06) {
            return None;
        }
        let text = compact(line);
        let value = weekly_label(&text)?;
        Some(if value.is_empty() {
            let mut nearby = lines.iter().filter_map(|other| {
                (other.x > line.x && other.x - line.x < 0.16 && (other.y - line.y).abs() < 0.03)
                    .then(|| remaining_count(&compact(other)))?
            });
            nearby.next().filter(|_| nearby.next().is_none())
        } else {
            remaining_count(value)
        })
    });
    match fields.next() {
        None => Ok(None),
        Some(Some(remaining)) if fields.next().is_none() => Ok(Some(remaining)),
        _ => Err("无法核实本周剩余次数，已停止。".into()),
    }
}

fn charge_quote(s: &str) -> bool {
    // A labeled balance is informational. Any deduction quoted alongside it remains a cost.
    let s = weekly_label(s).unwrap_or(s);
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
fn current_balance(screen: &Pair) -> Result<u16, String> {
    let balance = |lines: &[Line]| {
        let mut values = lines.iter().filter_map(|l| {
            let text = compact(l);
            let (label, (have, max)) = labeled_quantity(&text)?;
            (matches!(label, "结晶波片" | "当前结晶波片") && max == 240 && have <= max)
                .then_some(have)
        });
        values.next().filter(|_| values.next().is_none())
    };
    balance(&screen.0)
        .filter(|a| Some(*a) == balance(&screen.1))
        .map(|n| n as u16)
        .ok_or_else(|| "无法核实当前结晶波片余额，未领取。".to_owned())
}
fn verify_reserve(screen: &Pair, amount: u16, reserve: u16) -> Result<(), String> {
    if reserve == 0 {
        return Ok(());
    }
    let have = current_balance(screen)?;
    if have < amount + reserve {
        return Err(format!(
            "当前 {have} 波片，领取后将低于保留量 {reserve}，未领取。"
        ));
    }
    Ok(())
}

fn cost(lines: &[Line]) -> Option<u16> {
    if has(lines, RECEIPTS) || lines.iter().any(|l| compact(l).starts_with('F')) {
        return None;
    }
    let mut quoted = lines.iter().map(compact).filter(|s| charge_quote(s));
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
    no_charge(lines)
        && !has(
            lines,
            &["未获得", "未领取", "失败", "确认领取", "未成功", "领取奖励"],
        )
        && one(lines, |l| RECEIPTS.contains(&compact(l).as_str())).is_some()
}
fn selected_page(lines: &[Line], page: &str) -> bool {
    !super::daily_page(lines)
        && lines.iter().any(|l| {
            (l.y < 0.115
                || (l.x >= 0.2 && l.y <= 0.21)
                || (page == "培养目标"
                    && (0.1..0.7).contains(&l.x)
                    && l.y <= 0.26
                    && exact(lines, &["所需材料", "已完成共鸣者培养", "声骸培养"])))
                && guide::names(page).contains(&compact(l).as_str())
        })
}

fn guide(io: &impl Control, page: &str) -> Result<Pair, String> {
    guide_from(io, page, Pair::read(io)?)
}

fn guide_from(io: &impl Control, page: &str, mut screen: Pair) -> Result<Pair, String> {
    if screen.both(assist::play_hud) && !screen.both(|v| selected_page(v, page)) {
        io.key(0x71)?;
        io.wait(1000)?;
        screen = Pair::read(io)?;
    }
    let mut clicked = Vec::new();
    for _ in 0..4 {
        if screen.both(|lines| selected_page(lines, page))
            && screen.has(&[
                "前往",
                "追踪",
                "挑战",
                "已击败",
                "传送",
                "本周",
                "每周",
                "培养进度",
                "开始游戏",
                "进入乐园",
                "已完成共鸣者培养",
                "未设置培养目标",
                "请设置培养目标",
                "切换培养目标",
                "直接挑战",
            ])
        {
            return Ok(screen);
        }
        let point =
            guide::tab(&screen, page).ok_or_else(|| format!("未连续确认指南目录或{page}标签。"))?;
        if clicked.iter().any(|&before| same(before, point)) {
            return Err(format!("指南标签操作后没有打开{page}页。"));
        }
        clicked.push(point);
        press(io, point)?;
        screen = Pair::read(io)?;
    }
    if screen.both(|v| selected_page(v, page)) {
        Ok(screen)
    } else {
        Err(format!("未能打开{page}页。"))
    }
}

impl Plan<'_> {
    fn focus(&self, io: &impl Control) -> Result<Option<String>, String> {
        self.focus_target(io, None)
    }

    fn focus_target(
        &self,
        io: &impl Control,
        expected: Option<&str>,
    ) -> Result<Option<String>, String> {
        if self.page == "当前位置" {
            let screen = Pair::read(io)?;
            let name = self.selection.ok_or("需要首领名")?;
            if !screen.both(|v| target_in_view(v, name)) || !screen.both(assist::play_hud) {
                return Err("无法确认当前位置和所选首领。".into());
            }
            return Ok(self.selection.map(str::to_owned));
        }
        let screen = guide(io, self.page)?;
        if self.material_route() {
            return self.focus_material(io, screen, expected);
        }
        if self.page == "梦魇巢穴"
            && self
                .selection
                .is_some_and(|name| screen.both(|v| completed_nest_row(v, name)))
        {
            return Ok(None);
        }
        let ordinal = (!self.approach_target
            && expected.is_none()
            && (self.selection.is_none() || BOSS_GUIDES.contains(&self.page)))
        .then_some(usize::from(self.row));
        let mut search =
            guide::find_row(io, screen, self.page, expected.or(self.selection), ordinal)?;
        if self.page == "梦魇巢穴" {
            search = match search {
                guide::Search::Missing(screen) => {
                    let name = self.selection.ok_or("需要巢穴名称。")?;
                    if screen.both(|v| completed_nest_row(v, name)) {
                        return Ok(None);
                    }
                    if let Some((page, point)) = guide::other_nest_tab(&screen) {
                        press(io, point)?;
                        let screen = Pair::read(io)?;
                        if screen.both(|v| selected_page(v, page) && completed_nest_row(v, name)) {
                            return Ok(None);
                        }
                        guide::find_row(io, screen, page, self.selection, None)?
                    } else {
                        guide::Search::Missing(screen)
                    }
                }
                found => found,
            };
        }
        let guide::Search::Found(screen, row) = search else {
            return Err("未在已核实的指南列表内定位所选名称或序号。".into());
        };
        if self.cost != Some(0) && screen.verified_weekly_remaining(Some(row.point))? == Some(0) {
            return Ok(None);
        }
        // Keep the selected name for checking the destination and its separate reward screen.
        press(io, row.point)?;
        Ok(Some(row.name))
    }

    fn run(&self, io: &impl Control, usage: &mut Usage) -> Result<(StepStatus, String), String> {
        *usage = Usage::default();
        let mut spent = 0;
        let mut done = 0;
        let mut echoes = 0;
        let mut remaining_daily = None;
        let mut last_round: Option<Round> = None;
        let mut minimum = self.cost.unwrap_or(40);
        let mut budget = self.budget;
        if minimum > budget {
            return Ok((
                StepStatus::Skipped,
                "波片预算不足以结算一轮，未刷取。".into(),
            ));
        }
        if self.only_daily {
            let left = checked_daily_left(io)?;
            if left == 0 {
                usage.daily_done = true;
                return Ok((
                    StepStatus::Skipped,
                    "今日活跃度或波片任务已达标，跳过刷取。".into(),
                ));
            }
            remaining_daily = Some(left);
        }
        let audit = self.page == "培养目标"
            && !self.character.is_empty()
            && self
                .selection
                .is_some_and(|dir| CATEGORIES[..2].contains(&dir));
        let mut inventory = materials::Inventory::default();
        let mut receipts = Vec::new();
        let initial = if self.use_available {
            let screen = guide(io, self.page)?;
            budget = budget.min(current_balance(&screen)?.saturating_sub(self.reserve));
            if budget < minimum {
                return Ok((StepStatus::Skipped, "扣除保留量后不足一轮，未挑战。".into()));
            }
            self.focus_material(io, screen, None)?
        } else if audit {
            self.select_material(io, guide(io, self.page)?, None, Some(&mut inventory))?
        } else {
            self.focus(io)?
        };
        let Some(target) = initial else {
            return Ok((
                StepStatus::Skipped,
                "所选目标材料已满或周次数用尽，未刷取。".into(),
            ));
        };
        let mut exhausted = false;
        let mut daily_done = false;
        for wave in 1..=self.runs {
            if spent + minimum > budget {
                break;
            }
            let stopped = |reason: String| {
                format!("已核实 {done} 轮，已消耗 {spent} 波片。第 {wave} 轮停止，{reason}")
            };
            let mut entry = "";
            if let Some(settled) = last_round.take() {
                if self.only_daily {
                    self.leave_material(io, settled.final_screen)
                        .map_err(stopped)?;
                    let left = checked_daily_left(io).map_err(stopped)?;
                    if left == 0 {
                        daily_done = true;
                        break;
                    }
                    if remaining_daily.is_some_and(|old| left > old.saturating_sub(settled.used)) {
                        return Err(stopped("日常进度与已核实消耗不一致，已停止。".into()));
                    }
                    remaining_daily = Some(left);
                    if self
                        .focus_target(io, Some(&target))
                        .map_err(stopped)?
                        .is_none()
                    {
                        break;
                    }
                } else if self.page == "培养目标" && !self.character.is_empty() {
                    self.leave_material(io, settled.final_screen)
                        .map_err(stopped)?;
                    if self
                        .focus_target(io, Some(&target))
                        .map_err(stopped)?
                        .is_none()
                    {
                        break;
                    }
                } else if self.material_route() {
                    let Some(next) = self.restart_material(io, &target).map_err(stopped)? else {
                        break;
                    };
                    entry = next;
                } else if !self.restart(io, &target).map_err(stopped)? {
                    last_round = Some(settled);
                    break;
                }
            }
            io.progress(&format!(
                "{} · 第 {wave}/{} 轮 · 已核实消耗 {spent} 波片",
                self.page, self.runs
            ));
            let Some(round) = self
                .play_round_from(io, budget - spent, &target, entry)
                .map_err(stopped)?
            else {
                exhausted = true;
                break;
            };
            spent += round.used;
            minimum = self.cost.unwrap_or(round.used);
            echoes += u32::from(round.echoes);
            done += 1;
            if self.cost != Some(0) {
                let remaining = round
                    .final_screen
                    .weekly_remaining()
                    .map_err(|reason| format!("已核实 {done} 轮，已消耗 {spent} 波片。{reason}"))?;
                exhausted = remaining == Some(0);
            }
            if audit {
                let stop = |reason: String| {
                    format!("已核实 {done} 轮，已消耗 {spent} 波片。材料复核停止，{reason}")
                };
                self.leave_material(io, round.final_screen).map_err(stop)?;
                let (after, detail) = self.verify_reward(io, &target, &inventory).map_err(stop)?;
                io.progress(&detail);
                receipts.push(format!("第 {wave} 轮 {detail}"));
                if exhausted || wave == self.runs || spent + minimum > budget {
                    break;
                }
                if self.only_daily {
                    let left = checked_daily_left(io).map_err(stop)?;
                    if left == 0 {
                        daily_done = true;
                        break;
                    }
                    if remaining_daily.is_some_and(|old| left > old.saturating_sub(round.used)) {
                        return Err(stop("日常进度与已核实消耗不一致。".into()));
                    }
                    remaining_daily = Some(left);
                }
                inventory = after;
                if self
                    .select_material(
                        io,
                        guide(io, self.page).map_err(stop)?,
                        Some(&target),
                        Some(&mut inventory),
                    )
                    .map_err(stop)?
                    .is_none()
                {
                    break;
                }
                continue;
            }
            last_round = Some(round);
            if exhausted {
                break;
            }
        }
        *usage = Usage {
            runs: done,
            spent,
            daily_done,
            budget_limited: !exhausted && spent + minimum > budget,
        };
        let mut report = format!("已核实 {done} 轮，消耗 {spent}/{} 结晶波片", budget);
        if self.absorb {
            report.push_str(&format!("，吸收 {echoes} 次声骸"));
        }
        if self.material_route() {
            report.push_str(&format!("，目标「{target}」"));
        }
        if exhausted {
            report.push_str("，本周可领取次数已用尽。");
        } else if daily_done {
            report.push_str("，日常进度已达标。");
        } else if self.material_route() {
            if done == self.runs {
                report.push_str("，已到配置轮数。");
            } else if spent + minimum > budget {
                report.push_str("，剩余预算不足一轮。");
            } else {
                report.push_str("，已达到培养目标或周次数上限。");
            }
        }
        if !receipts.is_empty() {
            report.push_str(&receipts.join("；"));
        }
        if let Some(round) = last_round {
            if self.material_route() {
                self.leave_material(io, round.final_screen)
                    .map_err(|reason| {
                        format!("{}。离场停止，{reason}", report.trim_end_matches('。'))
                    })?;
            } else if self.boss_route() {
                return_from_route(io, round.final_screen, self.page)
                    .map_err(|reason| format!("{report}。离场停止，{reason}"))?;
            }
        }
        Ok((
            if done == 0 {
                StepStatus::Skipped
            } else {
                StepStatus::Success
            },
            report,
        ))
    }

    fn boss_route(&self) -> bool {
        self.page == "当前位置" || BOSS_GUIDES.contains(&self.page)
    }

    fn play_round(
        &self,
        io: &impl Control,
        remaining: u16,
        target: &str,
    ) -> Result<Option<Round>, String> {
        self.play_round_from(io, remaining, target, "")
    }

    fn play_round_from(
        &self,
        io: &impl Control,
        remaining: u16,
        target: &str,
        mut entry: &str,
    ) -> Result<Option<Round>, String> {
        let mut recoveries = 0;
        let mut echoes = 0;
        loop {
            match self
                .challenge(io, remaining, target, entry, recoveries < 2, &mut echoes)
                .map_err(|reason| {
                    if echoes > 0 {
                        format!("本轮已核实吸收 {echoes} 次声骸。{reason}")
                    } else {
                        reason
                    }
                })? {
                Encounter::Verified(result) => return Ok(Some(result)),
                Encounter::Exhausted => return Ok(None),
                Encounter::Recover => {
                    recoveries += 1;
                    entry = "";
                    io.progress(&format!(
                        "「{target}」挑战失败，已离开并准备第 {recoveries} 次恢复。"
                    ));
                    if self.focus_target(io, Some(target))?.as_deref() != Some(target) {
                        return Err("无法重新确认原挑战目标。".into());
                    }
                }
            }
        }
    }

    fn restart(&self, io: &impl Control, target: &str) -> Result<bool, String> {
        io.wait(self.delay * 1000)?;
        if self.page == "当前位置" {
            return self.focus(io).map(|name| name.as_deref() == Some(target));
        }
        let p = Pair::read(io)?;
        if !p.both(no_charge) {
            return Err("不能核实再次挑战条件。".into());
        }
        if self.cost != Some(0) && p.weekly_remaining()? == Some(0) {
            io.progress("本周可领取次数已用尽，停止再战。");
            return Ok(false);
        }
        let result = p.both(|v| receipt(v) || exact(v, SUCCESS) || self.absorb && echo_receipt(v));
        if !result && !p.both(assist::play_hud) {
            return Err("不能核实再次挑战的结算或大世界状态。".into());
        }
        if self.page != "培养目标" && result && p.button(&["再次挑战", "重新挑战"]).is_some()
        {
            p.act(io, &["再次挑战", "重新挑战"])?;
            return Ok(true);
        }
        if result && p.button(EXIT).is_some() {
            p.act(io, EXIT)?;
        } else if !p.both(assist::play_hud) {
            return Err("未确认原挑战的再战或退出入口。".into());
        }
        if self.cost == Some(0) && p.both(|v| target_in_view(v, target)) {
            // A world boss can respawn in place without reopening the guide.
            if self.page == "讨伐强敌" && p.both(assist::play_hud) {
                return Ok(true);
            }
        }
        match self.focus_target(io, Some(target))? {
            Some(name) if name == target => Ok(true),
            Some(_) => Err("指南返回后原目标已变化。".into()),
            None => Ok(false),
        }
    }

    fn challenge(
        &self,
        io: &impl Control,
        remaining: u16,
        target: &str,
        entry: &str,
        can_recover: bool,
        echoes: &mut u16,
    ) -> Result<Encounter, String> {
        let start = Instant::now();
        let deadline = start + Duration::from_secs(300);
        let mut combat = State::new(self.combat.settings(self.liberation)?);
        let mut previous = entry.to_owned();
        let mut idle = 0;
        let mut fought = false;
        let mut level_ok = self.level == 0;
        let mut completed = false;
        let mut confirmed_target = self.page == "当前位置";
        let material = self.material_route();
        let mut route = routes::Approach::default();
        let mut arena = materials::Approach::default();
        while Instant::now() < deadline {
            let p = Pair::read_for_combat(
                io,
                combat.uses_team(),
                combat.profile_engaged(),
                (fought && !completed && !self.pending_receipt.get()).then_some(target),
            )?;
            if self.approach_target && !material && !fought {
                route.check(&p, target)?;
            }
            if [&p.0, &p.1].into_iter().any(|lines| {
                if !material {
                    return different_route(lines, target);
                }
                materials::different_target(
                    self.page,
                    lines,
                    target,
                    fought || !previous.is_empty(),
                )
            }) {
                return Err("画面所示目的地或挑战目标已变化，已停止。".into());
            }
            if self.boss_route()
                && [&p.0, &p.1].into_iter().any(|lines| {
                    assist::play_hud(lines) && boss_enemy(lines).is_some_and(|name| name != target)
                })
            {
                return Err("当前战斗对象与所选首领不一致，已停止。".into());
            }
            if p.both(|v| {
                if material {
                    materials::target_title(self.page, v, target)
                        && (!selected_page(v, self.page)
                            || has(v, &["推荐等级", "单人挑战", "挑战目标", "编队出战"])
                            || assist::play_hud(v))
                } else {
                    !selected_page(v, self.page) && target_in_view(v, target)
                }
            }) {
                confirmed_target = true;
            }
            if p.failed()? {
                combat.confirm_exit()?;
                if !can_recover
                    || !confirmed_target
                    || !fought
                    || completed
                    || *echoes > 0
                    || !p.both(no_charge)
                {
                    return Err("挑战失败，无法安全恢复该轮。".into());
                }
                if material {
                    self.leave_material(io, p)?;
                } else {
                    p.act(io, EXIT)?;
                }
                return Ok(Encounter::Recover);
            }
            combat::check_fault(&p.0, &p.1)?;
            if confirmed_target
                && self.cost != Some(0)
                && !self.pending_receipt.get()
                && p.weekly_remaining()? == Some(0)
            {
                combat.confirm_exit()?;
                if material {
                    self.leave_material(io, p)?;
                }
                return Ok(Encounter::Exhausted);
            }
            if p.both(|v| exact(v, SUCCESS)) && fought {
                combat.confirm_exit()?;
                completed = true;
                if self.cost == Some(0) && !self.absorb && p.both(no_charge) {
                    return Ok(Encounter::Verified(Round {
                        used: 0,
                        echoes: *echoes,
                        final_screen: p,
                    }));
                }
            }
            if completed && self.cost != Some(0) {
                if !p.both(no_charge) {
                    if !confirmed_target {
                        return Err("未核实目标名称，拒绝领取。".into());
                    }
                    let amount = cost(&p.0).filter(|c| Some(*c) == cost(&p.1));
                    if amount.is_some() {
                        self.pending_receipt.set(false);
                        if p.weekly_remaining()? == Some(0) {
                            if material {
                                self.leave_material(io, p)?;
                            }
                            return Ok(Encounter::Exhausted);
                        }
                    }
                    let amount = amount
                        .filter(|c| *c <= remaining && self.cost.is_none_or(|n| n == *c))
                        .ok_or("未确认单次结算费用或超出上限，未确认扣费。")?;
                    if self.use_available
                        && current_balance(&p)?.saturating_sub(self.reserve) < amount
                    {
                        return Err("余额不足，停止领取。".into());
                    }
                    verify_reserve(&p, amount, self.reserve)?;
                    let double = p.button(&["双倍领取"]);
                    let single = p.button(&["单倍领取", "领取一次"]);
                    if double.zip(single).is_some_and(|(a, b)| same(a, b))
                        || (double.is_none()
                            && [&p.0, &p.1].iter().any(|v| exact(v, &["双倍领取"])))
                    {
                        return Err("两帧领取按钮不一致或位置重叠，未扣费。".into());
                    }
                    let can_double = self.double_reward
                        && !self.only_daily
                        && amount * 2 <= remaining
                        && double.is_some()
                        && single.is_some()
                        && p.weekly_remaining()?.is_none();
                    let balance = if can_double {
                        Some(current_balance(&p)?)
                    } else {
                        None
                    };
                    let (amount, point, expected_balance) = match (balance, double) {
                        (Some(have), Some(point)) if have >= amount * 2 + self.reserve => {
                            (amount * 2, point, Some(have - amount * 2))
                        }
                        _ => {
                            let point = if double.is_some() {
                                single
                            } else {
                                p.button(&["确认领取", "领取奖励", "单倍领取", "领取一次"])
                            };
                            (amount, point.ok_or("未确认唯一的领取按钮，未扣费。")?, None)
                        }
                    };
                    let unclear = |reason| {
                        format!("领取后结算不明，本轮 {amount} 波片是否扣除待核对，不重复领取。{reason}")
                    };
                    let ticket = self
                        .shared
                        .as_ref()
                        .map(|ledger| ledger.reserve(amount))
                        .transpose()?;
                    self.pending_receipt.set(true);
                    press(io, point).map_err(unclear)?;
                    let result = Pair::read(io).map_err(unclear)?;
                    if !result.both(receipt) {
                        return Err(unclear(String::new()));
                    }
                    if let Some(expected) = expected_balance {
                        if current_balance(&result).ok() != Some(expected) {
                            return Err(unclear("双倍领取后余额变化未核实。".into()));
                        }
                        io.progress(&format!("双倍领取已核实，消耗 {amount} 波片。"));
                    }
                    if let (Some(ledger), Some(id)) = (&self.shared, ticket) {
                        ledger.confirm(id)?;
                    }
                    self.pending_receipt.set(false);
                    return Ok(Encounter::Verified(Round {
                        used: amount,
                        echoes: *echoes,
                        final_screen: result,
                    }));
                }
                if p.target(|v| f_prompt(v, &["领取奖励", "领取挑战奖励"]))
                    .is_some()
                {
                    if previous == "settle" {
                        return Err("结算入口未响应，不重试。".into());
                    }
                    self.pending_receipt.set(true);
                    let unclear = |reason| format!("结算入口后的扣费状态待核对，{reason}");
                    io.key(b'F'.into()).map_err(unclear)?;
                    io.wait(850).map_err(unclear)?;
                    previous = "settle".into();
                    idle = 0;
                    continue;
                }
                if self.pending_receipt.get() {
                    if idle < 4 && p.both(|lines| lines.is_empty() || exact(lines, &["加载中"]))
                    {
                        idle += 1;
                        io.wait(600)?;
                        continue;
                    }
                    return Err("未核实结算入口打开了确认页，波片状态待核对。".into());
                }
            }
            if !p.both(no_charge) {
                return Err("发现未授权的消耗提示。".into());
            }
            if material && !fought {
                if let Some((label, point)) =
                    self.material_entry(&p, target, &previous, confirmed_target)?
                {
                    if previous == label {
                        return Err("进入挑战的操作后页面未变化。".into());
                    }
                    press(io, point)?;
                    previous = label.into();
                    idle = 0;
                    continue;
                }
                if confirmed_target
                    && p.target(|v| f_prompt(v, &["开启挑战", "开始挑战", "启动挑战", "开始战斗"]))
                        .is_some()
                {
                    if previous == "场地入口" {
                        return Err("场地入口未响应，已停止。".into());
                    }
                    io.key(b'F'.into())?;
                    io.wait(1000)?;
                    previous = "场地入口".into();
                    idle = 0;
                    continue;
                }
            }
            let can_absorb = p.target(|v| f_prompt(v, &["吸收", "吸收声骸"])).is_some();
            let previous_receipt = echo_receipt(&p.0) || echo_receipt(&p.1);
            if self.absorb
                && fought
                && can_absorb
                && !previous_receipt
                && p.both(|v| target_in_view(v, target))
            {
                combat.confirm_exit()?;
                let unclear = |reason| format!("吸收结果不明确，不重试。{reason}");
                self.pending_receipt.set(true);
                io.key(b'F'.into()).map_err(unclear)?;
                io.wait(1200).map_err(unclear)?;
                let receipt = Pair::read(io).map_err(unclear)?;
                if !receipt.both(no_charge) || !receipt.both(echo_receipt) {
                    return Err("吸收结果不明确，不重试。".into());
                }
                self.pending_receipt.set(false);
                *echoes += 1;
                if !self.clear_nest {
                    return Ok(Encounter::Verified(Round {
                        used: 0,
                        echoes: *echoes,
                        final_screen: receipt,
                    }));
                }
                idle = 0;
                continue;
            }
            if self.clear_nest
                && confirmed_target
                && fought
                && !can_absorb
                && p.both(|v| target_in_view(v, target) && v.iter().any(nest_clear_status))
            {
                combat.confirm_exit()?;
                return Ok(Encounter::Verified(Round {
                    used: 0,
                    echoes: *echoes,
                    final_screen: p,
                }));
            }
            if confirmed_target
                && level_ok
                && (!completed || self.clear_nest)
                && (!self.boss_route() || p.both(|v| boss_enemy(v).as_deref() == Some(target)))
                && (self.page != "梦魇巢穴"
                    || fought
                    || previous == "场地入口"
                    || p.both(|v| target_in_view(v, target)))
            {
                if let Some(input) = combat.next_frame(io, &p.0, &p.1, start.elapsed())? {
                    input.send_combat(io, deadline)?;
                    fought = true;
                    idle = 0;
                    previous.clear();
                    continue;
                }
                if combat.rotation_engaged() || combat.profile_engaged() {
                    continue;
                }
            }
            let action = if !fought
                && confirmed_target
                && previous == "快速旅行"
                && p.has(&["确认传送至", "是否传送", "是否前往"])
                && p.button(&["确认传送", "确认"]).is_some()
            {
                Some(vec!["确认传送", "确认"])
            } else if !fought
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
            } else if !fought
                && confirmed_target
                && level_ok
                && p.both(|v| target_in_view(v, target))
                && p.target(|v| f_prompt(v, &["进入巢穴", "开启挑战", "开始挑战"]))
                    .is_some()
            {
                if previous == "场地入口" {
                    return Err("场地入口未响应，已停止。".into());
                }
                io.key(b'F'.into())?;
                io.wait(1000)?;
                previous = "场地入口".into();
                idle = 0;
                continue;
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
            } else if self.approach_target
                && confirmed_target
                && level_ok
                && if material {
                    (!fought || completed && self.cost != Some(0))
                        && arena.advance(io, &p, completed, deadline)?
                } else {
                    !fought && route.advance(io, self.page, target, &p, deadline)?
                }
            {
                idle = 0;
            } else {
                idle += 1;
                if idle >= 12 {
                    combat.confirm_exit()?;
                    return Err("没有识别到可操作的传送、战斗或结算界面。".into());
                }
                io.wait(600)?;
            }
        }
        combat.confirm_exit()?;
        Err("单轮超时，未确认结算。".into())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        fixtures::Screens,
        flows,
        tests::{line, live_layout},
        Check,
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

    fn world_frame() -> Vec<Line> {
        vec![
            line("UID123456789", 0.92, 0.97),
            line("15000/15000", 0.5, 0.94),
        ]
    }

    fn paid_receipt() -> Vec<Line> {
        vec![line("获得奖励", 0.5, 0.15), line("退出副本", 0.36, 0.84)]
    }

    fn simulate_paid_exit(io: &Screens) {
        io.twice(paid_receipt(), false);
        io.twice(world_frame(), false);
    }

    #[test]
    fn paid_material_handoff_waits_for_receipt_and_exit_before_opening_daily() {
        let material = Check::Farm(Farm::Simulation {
            double_reward: false,
            use_available: false,
            material: "贝币".into(),
            runs: 1,
            waveplate_limit: 40,
            until_daily: false,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
        });
        let daily = Check::ClaimDaily {
            sample_interval_ms: 700,
            auto_navigate: true,
            claim_goals: true,
            claim_milestones: true,
        };
        for receipt in [false, true] {
            let io = Screens::default();
            io.twice(vec![line("模拟领域", 0.2, 0.2)], false);
            setup_simulation(&io, 40);
            if receipt {
                simulate_paid_exit(&io);
                io.twice(world_frame(), false);
                io.twice(world_frame(), false);
                io.twice(world_frame(), false);
                io.twice(live_layout(), true);
                io.twice(live_layout(), true);
                io.twice(world_frame(), false);
            }
            let (status, report) = flows::execute_step(&io, &material, Some(&daily));
            if receipt {
                assert_eq!(status, StepStatus::Success, "{report}");
                assert!(report.contains("已核实 1 轮，消耗 40/40"));
                let (status, report) = flows::execute_step(&io, &daily, None);
                assert_eq!(status, StepStatus::Skipped, "{report}");
                assert!(io.actions.borrow().ends_with(&[
                    "click 0.36 0.84".into(),
                    "key 113".into(),
                    "key 27".into()
                ]));
            } else {
                assert_eq!(status, StepStatus::Unknown, "{report}");
                assert_eq!(
                    io.actions.borrow().last().map(String::as_str),
                    Some("click 0.64 0.7")
                );
            }
            assert_eq!(
                io.actions
                    .borrow()
                    .iter()
                    .filter(|a| *a == "click 0.64 0.7")
                    .count(),
                1,
            );
        }
    }

    #[test]
    fn simulation_confirms_rotation_slot_before_action_and_settlement() {
        let io = Screens::default();
        setup_simulation(&io, 40);
        let mut frames = io.frames.borrow_mut();
        let slot = |number: &str, y| Line {
            width: 0.01,
            ..line(number, 0.909, y)
        };
        let fight = &mut frames[4].0;
        fight.extend([slot("2", 0.328), slot("3", 0.450)]);
        let first = frames[4].clone();
        frames[5] = first.clone();
        let mut switched = first.clone();
        switched.0[3] = slot("1", 0.206);
        frames.insert(6, first);
        frames.insert(7, switched.clone()); // The first pair disagrees on the active slot.
        frames.insert(8, switched.clone());
        frames.insert(9, switched);
        drop(frames);
        simulate_paid_exit(&io);

        let task: Farm =
            serde_json::from_value(serde_json::json!({"taskId":"simulation","params":{
                "material":"贝币","runs":1,"waveplateLimit":40,"untilDaily":false,
                "combat":{"rotation":[{"slot":2,"action":"skill","ms":80}]}
            }}))
            .unwrap();
        assert!(task.run(&io).unwrap().contains("已核实 1 轮，消耗 40/40"));
        assert_eq!(
            *io.actions.borrow(),
            [
                "click 0.9 0.61",
                "click 0.83 0.9",
                "key 50",
                "key 69",
                "click 0.64 0.7",
                "click 0.36 0.84"
            ]
        );
    }

    #[test]
    fn paid_domains_match_guide_row_and_stop_after_verified_exit() {
        for (page, id, target, cost) in [
            ("凝素领域", "forgery", "测试凝素", 40),
            ("无音区", "tacet", "测试无音区", 60),
            ("培养目标", "cultivation", "共鸣者突破材料", 60),
        ] {
            let mut params = serde_json::json!({"runs":1,"waveplateLimit":cost,"untilDaily":false});
            let mut guide = vec![
                line(page, 0.23, 0.1),
                line(target, 0.35, 0.51),
                line("前往", 0.91, 0.51),
            ];
            if id == "cultivation" {
                params["category"] = target.into();
                guide.extend([line("材料", 0.48, 0.51), line("2/10", 0.59, 0.51)]);
            } else {
                params["guideIndex"] = 2.into();
                guide.extend([line("其他区域", 0.35, 0.32), line("前往", 0.91, 0.32)]);
            }
            let task: Farm =
                serde_json::from_value(serde_json::json!({"taskId":id,"params":params})).unwrap();
            let io = Screens::default();
            for frame in [
                guide,
                vec![
                    line(&format!("传送至：{target}"), 0.45, 0.3),
                    line("快速旅行", 0.82, 0.86),
                ],
                boss_hud("Lv.90 敌人", None),
                vec![
                    line("挑战成功", 0.5, 0.2),
                    line(&format!("领取奖励需消耗{cost}点结晶波片"), 0.5, 0.4),
                    line("确认领取", 0.64, 0.7),
                ],
                if id == "tacet" {
                    vec![line("获得奖励", 0.5, 0.18)]
                } else {
                    paid_receipt()
                },
                world_frame(),
            ] {
                io.twice(frame, false);
            }
            let (status, report) = task.outcome(&io);
            assert_eq!(status, StepStatus::Success, "{page}: {report}");
            assert!(report.contains(&format!("消耗 {cost}/{cost}")), "{report}");
            assert!(io.frames.borrow().is_empty());
            let actions = io.actions.borrow();
            assert_eq!(actions[0], "click 0.91 0.51");
            assert!(!actions.iter().any(|item| item == "walk"));
            assert_eq!(
                actions
                    .iter()
                    .filter(|item| *item == "click 0.64 0.7")
                    .count(),
                1
            );
        }
    }

    #[test]
    fn shell_credit_runs_from_guide_via_material_picker_team_arena_and_exit() {
        let task = Farm::Simulation {
            double_reward: false,
            use_available: false,
            material: "贝币".into(),
            runs: 1,
            waveplate_limit: 40,
            until_daily: false,
            reserve_waveplates: 0,
            approach_target: true,
            combat: FarmCombat::default(),
        };
        let io = Screens::default();
        let mut start_marker = world_frame();
        start_marker.push(line("开启挑战", 0.5, 0.46));
        start_marker.push(line("4米", 0.5, 0.50));
        let mut start_prompt = world_frame();
        start_prompt.push(line("F", 0.60, 0.5));
        start_prompt.push(line("开启挑战", 0.69, 0.5));
        let mut reward_marker = world_frame();
        reward_marker.push(line("挑战成功", 0.5, 0.20));
        reward_marker.push(line("奖励宝箱", 0.5, 0.46));
        reward_marker.push(line("3米", 0.5, 0.50));
        let mut claim_prompt = world_frame();
        claim_prompt.push(line("F：领取奖励", 0.63, 0.5));
        let choices = vec![
            line("模拟领域", 0.5, 0.17),
            line("选择挑战奖励", 0.5, 0.30),
            line("共鸣者经验", 0.898, 0.53),
            line("武器经验", 0.898, 0.67),
            line("贝币", 0.898, 0.81),
            line("当前选择：共鸣者经验", 0.42, 0.40),
        ];
        let mut selected = choices.clone();
        selected.pop();
        selected.extend([
            line("当前选择：贝币", 0.42, 0.40),
            line("单人挑战", 0.93, 0.9),
        ]);
        for screen in [
            world_frame(),
            vec![line("索拉指南", 0.12, 0.08), line("模拟领域", 0.24, 0.30)],
            vec![line("模拟领域", 0.5, 0.15), line("前往", 0.973, 0.88)],
            choices,
            selected,
            vec![
                line("队伍配置", 0.22, 0.20),
                line("开始挑战", 0.85, 0.90),
                line("多人匹配", 0.65, 0.90),
            ],
            start_marker,
            start_prompt,
            boss_hud("Lv.90 目标", None),
            reward_marker,
            claim_prompt,
            vec![
                line("领取奖励需消耗40点结晶波片", 0.5, 0.50),
                line("单倍领取", 0.43, 0.72),
                line("双倍领取", 0.65, 0.72),
            ],
            paid_receipt(),
            vec![line("是否退出副本", 0.5, 0.40), line("确定", 0.65, 0.65)],
            world_frame(),
        ] {
            io.twice(screen, false);
        }
        let (status, report) = task.outcome(&io);
        assert_eq!(status, StepStatus::Success, "{report}");
        assert!(report.contains("已核实 1 轮，消耗 40/40"));
        assert_eq!(
            *io.actions.borrow(),
            [
                "key 113",
                "click 0.24 0.3",
                "click 0.973 0.88",
                "click 0.898 0.81",
                "click 0.93 0.9",
                "click 0.85 0.9",
                "walk",
                "key 70",
                "click 0.5 0.5",
                "walk",
                "key 70",
                "click 0.43 0.72",
                "click 0.36 0.84",
                "click 0.65 0.65"
            ]
        );
    }

    #[test]
    fn searches_echo_set_by_named_cultivation_row_without_spending_on_unclear_deficits() {
        let task = Farm::Cultivation {
            target_character: String::new(),
            select_target: false,
            daily_limit: 0,
            preview_only: false,
            category: "声骸套装无音区".into(),
            runs: 1,
            waveplate_limit: 60,
            until_daily: false,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        for (count, status) in [
            (None, StepStatus::Failed),
            (Some("4/4"), StepStatus::Skipped),
        ] {
            let io = Screens::default();
            let mut frame = vec![
                line("培养目标", 0.22, 0.14),
                line("声骸培养", 0.41, 0.22),
                line("紫珊瑚无音区", 0.45, 0.56),
                line("直接挑战", 0.92, 0.56),
            ];
            if let Some(count) = count {
                frame.push(line(count, 0.55, 0.61));
            }
            io.twice(frame, false);
            assert_eq!(task.outcome(&io).0, status);
            assert!(io.actions.borrow().is_empty());
        }
    }

    #[test]
    fn cultivation_preview_reports_missing_units_without_entering_challenge() {
        let io = Screens::default();
        io.twice(
            vec![
                line("培养目标", 0.22, 0.14),
                line("声骸培养", 0.41, 0.22),
                line("紫珊瑚无音区", 0.45, 0.56),
                line("直接挑战", 0.92, 0.56),
                line("2/4", 0.55, 0.61),
            ],
            false,
        );
        let task:Farm=serde_json::from_value(serde_json::json!({"taskId":"cultivation","params":{"category":"声骸套装无音区","runs":1,"waveplateLimit":60,"untilDaily":false,"previewOnly":true}})).unwrap();
        assert!(task.run(&io).unwrap().contains("缺 2"));
        assert!(io.actions.borrow().is_empty());
    }
    #[test]
    fn combined_cultivation_skips_completed_directions_and_shares_limits() {
        let task: Farm=serde_json::from_value(serde_json::json!({"taskId":"cultivation","params":{"category":"突破 → 技能","runs":2,"waveplateLimit":80,"untilDaily":false}})).unwrap();
        let io = Screens::default();
        for category in &CATEGORIES[..2] {
            io.twice(
                cultivation_frame(category, vec![line("已完成共鸣者培养", 0.46, 0.23)]),
                false,
            );
        }
        let (state, report) = task.outcome(&io);
        assert_eq!(state, StepStatus::Skipped, "{report}");
        assert!(report.contains("消耗 0/80"));
        assert!(io.actions.borrow().is_empty());
    }

    #[test]
    fn cultivation_switch_needs_a_unique_visible_character_and_final_confirmation() {
        let initial = || {
            let frame = cultivation_frame(
                CATEGORIES[0],
                vec![
                    line("切换培养目标", 0.7, 0.2),
                    line("当前共鸣者：安可", 0.5, 0.15),
                ],
            );
            Pair(frame.clone().into(), frame.into())
        };
        let list = vec![line("选择培养共鸣者", 0.5, 0.1), line("今汐", 0.3, 0.3)];
        for bad in ["今汐", "未解锁", "确认购买"] {
            let mut choices = list.clone();
            choices.push(line(bad, 0.6, 0.4));
            let io = Screens::default();
            io.twice(choices, false);
            assert!(materials::switch_character(&io, initial(), "今汐").is_err());
            assert_eq!(io.actions.borrow().len(), 1);
        }
        for who in ["安可", "今汐"] {
            let io = Screens::default();
            io.twice(list.clone(), false);
            io.twice(
                cultivation_frame(
                    CATEGORIES[0],
                    vec![line(&format!("当前共鸣者：{who}"), 0.5, 0.16)],
                ),
                false,
            );
            assert_eq!(
                materials::switch_character(&io, initial(), "今汐").is_ok(),
                who == "今汐"
            );
            assert_eq!(io.actions.borrow().len(), 2);
        }
    }

    #[test]
    fn preview_keeps_each_result_without_changing_the_selected_character() {
        let task:Farm=serde_json::from_value(serde_json::json!({"taskId":"cultivation","params":{"category":"突破 → 技能","selectTarget":true,"targetCharacter":"今汐","previewOnly":true,"runs":1,"waveplateLimit":60,"untilDaily":true}})).unwrap();
        let io = Screens::default();
        io.twice(
            cultivation_frame(CATEGORIES[0], vec![line("当前共鸣者：安可", 0.4, 0.23)]),
            false,
        );
        io.twice(
            cultivation_frame(
                CATEGORIES[1],
                vec![
                    line("当前共鸣者：今汐", 0.4, 0.2),
                    line("材料4/7", 0.56, 0.31),
                ],
            ),
            false,
        );
        let msg = task.run(&io).unwrap_err();
        assert!(
            msg.contains("识别失败") && msg.contains("今汐") && msg.contains("缺 3"),
            "{msg}"
        );
        assert!(io.actions.borrow().is_empty());
    }

    #[test]
    fn cultivation_needs_unique_active_character() {
        let mut lines = vec![line("当前培养目标：安可", 0.3, 0.2)];
        assert!(materials::selected_character(&lines, "安可"));
        assert!(!materials::selected_character(&lines, "安"));
        lines.push(line("当前共鸣者：散华", 0.3, 0.3));
        assert!(!materials::selected_character(&lines, "安可"));
    }

    #[test]
    fn reserve_requires_two_equal_current_balances() {
        let frame = |s| vec![line(s, 0.9, 0.1)].into();
        let p = Pair(frame("结晶波片100/240"), frame("结晶波片100/240"));
        assert!(verify_reserve(&p, 40, 60).is_ok());
        assert!(verify_reserve(&p, 40, 61).is_err());
        assert!(verify_reserve(&Pair(p.0, frame("结晶波片101/240")), 40, 60).is_err());
        assert!(verify_reserve(
            &Pair(frame("备用波片240/240"), frame("备用波片240/240")),
            40,
            60
        )
        .is_err());
    }

    #[test]
    fn double_rewards_need_opt_in_a_matching_balance_and_two_distinct_buttons() {
        for (enabled, limit, after, paid) in [
            (false, 80, 120, 40),
            (true, 40, 120, 40),
            (true, 80, 80, 80),
            (true, 80, 120, 0),
        ] {
            let task = Farm::Simulation {
                double_reward: enabled,
                use_available: false,
                material: "贝币".into(),
                runs: 1,
                waveplate_limit: limit,
                until_daily: false,
                reserve_waveplates: 0,
                approach_target: false,
                combat: FarmCombat::default(),
            };
            let io = Screens::default();
            setup_simulation(&io, 40);
            simulate_paid_exit(&io);
            for (i, (lines, _)) in io.frames.borrow_mut().iter_mut().enumerate() {
                if (6..8).contains(&i) {
                    lines.pop();
                    lines.extend([
                        line("单倍领取", 0.33, 0.71),
                        line("双倍领取", 0.64, 0.71),
                        line("结晶波片160/240", 0.9, 0.1),
                    ]);
                } else if (8..10).contains(&i) {
                    lines.push(line(&format!("结晶波片{after}/240"), 0.9, 0.1));
                }
            }
            let result = task.run(&io);
            if paid == 0 {
                assert!(result.unwrap_err().contains("双倍"));
            } else {
                assert!(result.unwrap().contains(&format!("{paid}/")))
            }
            assert_eq!(
                io.actions.borrow()[3],
                if paid == 40 {
                    "click 0.33 0.71"
                } else {
                    "click 0.64 0.71"
                }
            );
        }
    }
    #[test]
    fn available_budget_stops_before_entry_and_rechecks_at_claim() {
        let task = Farm::Simulation {
            double_reward: false,
            use_available: true,
            material: "贝币".into(),
            runs: 6,
            waveplate_limit: 240,
            until_daily: false,
            reserve_waveplates: 60,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        for (start, end, expected) in [(99, 99, 0), (100, 99, 3), (100, 100, 5)] {
            let io = Screens::default();
            setup_simulation(&io, 40);
            simulate_paid_exit(&io);
            for (i, (lines, _)) in io.frames.borrow_mut().iter_mut().enumerate() {
                lines.push(line(
                    &format!("结晶波片{}/240", if i < 2 { start } else { end }),
                    0.88,
                    0.1,
                ));
            }
            let result = task.run(&io);
            assert_eq!(io.actions.borrow().len(), expected, "{result:?}");
            assert_eq!(result.is_err(), expected == 3, "{result:?}");
        }
    }

    #[test]
    fn reconnect_rejects_settlement_without_resuming_the_original_battle() {
        for target in [None, Some("目标甲")] {
            let io = Screens::default();
            io.twice(vec![line("正在重连", 0.5, 0.4)], false);
            io.twice(
                vec![
                    line("挑战成功", 0.5, 0.2),
                    line("领取奖励需消耗40点结晶波片", 0.5, 0.6),
                ],
                false,
            );
            assert!(Pair::read_for_combat(&io, false, true, target).is_err());
            assert!(io.actions.borrow().is_empty());
        }
    }
    #[test]
    fn passive_reconnect_never_clicks_and_rejects_extra_prompts() {
        for prompt in [false, true] {
            let io = Screens::default();
            let mut lines = vec![line("正在重新连接…", 0.5, 0.4)];
            if prompt {
                lines.push(line("复苏", 0.5, 0.8));
            }
            io.twice(lines, false);
            let mut restored = world_frame();
            restored.push(line("目标甲", 0.5, 0.1));
            io.twice(restored, false);
            assert_eq!(
                Pair::read_for_combat(&io, false, true, Some("目标甲")).is_ok(),
                !prompt
            );
            assert!(io.actions.borrow().is_empty());
        }
    }

    #[test]
    fn material_target_confirmed_cost_and_limit() {
        let task = Farm::Simulation {
            double_reward: false,
            use_available: false,
            material: "贝币".into(),
            runs: 3,
            waveplate_limit: 40,
            until_daily: false,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        let io = Screens::default();
        setup_simulation(&io, 40);
        simulate_paid_exit(&io);
        assert!(task.run(&io).unwrap().contains("40/40"));
        assert_eq!(
            *io.actions.borrow(),
            [
                "click 0.9 0.61",
                "click 0.83 0.9",
                "click 0.5 0.5",
                "click 0.64 0.7",
                "click 0.36 0.84"
            ]
        );
        let io = Screens::default();
        setup_simulation(&io, 60);
        assert!(task.run(&io).unwrap_err().contains("费用"));
        assert_eq!(io.actions.borrow().len(), 3);
        let io = Screens::default();
        setup_simulation(&io, 40);
        io.twice(vec![line("未识别", 0.5, 0.15)], false);
        let (status, report) = task.outcome(&io);
        assert_eq!(status, StepStatus::Unknown);
        assert!(report.contains("本轮 40 波片是否扣除待核对"));
        assert_eq!(io.actions.borrow().len(), 4);
    }

    #[test]
    fn checks_weekly_remaining_before_submitting_the_round() {
        let task = Farm::Simulation {
            double_reward: false,
            use_available: false,
            material: "贝币".into(),
            runs: 2,
            waveplate_limit: 80,
            until_daily: false,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        for (readings, expected) in [
            (["0/3", "0/3"], StepStatus::Skipped),
            (["1/3", "0/3"], StepStatus::Failed),
            (["4/3", "4/3"], StepStatus::Failed),
        ] {
            let io = Screens::default();
            setup_simulation(&io, 40);
            for ((frame, _), count) in io.frames.borrow_mut().iter_mut().skip(6).zip(readings) {
                frame.push(line(&format!("本周剩余领取次数：{count}"), 0.5, 0.61));
                frame.push(line("取消领取", 0.45, 0.7));
            }
            if expected == StepStatus::Skipped {
                io.twice(
                    vec![line("挑战成功", 0.52, 0.21), line("退出副本", 0.36, 0.84)],
                    false,
                );
                io.twice(world_frame(), false);
            }
            assert_eq!(task.outcome(&io).0, expected);
            assert_eq!(
                io.actions.borrow().len(),
                if expected == StepStatus::Skipped {
                    5
                } else {
                    3
                }
            );
        }
    }

    #[test]
    fn checks_weekly_remaining_after_receipt_and_before_restarting() {
        let task = Farm::Simulation {
            double_reward: false,
            use_available: false,
            material: "贝币".into(),
            runs: 2,
            waveplate_limit: 80,
            until_daily: false,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        let with_counts = |io: &Screens, counts: [Option<&str>; 2]| {
            for count in counts {
                let mut frame = paid_receipt();
                frame.push(line("再次挑战", 0.18, 0.9));
                if let Some(value) = count {
                    frame.push(line(&format!("本周剩余领取次数：{value}"), 0.5, 0.61));
                }
                io.frames.borrow_mut().push_back((frame, [false; 5]));
            }
        };
        for (receipt_counts, restart_counts, expected) in [
            ([Some("0/3"); 2], [Some("0/3"); 2], StepStatus::Success),
            ([None; 2], [Some("0/3"); 2], StepStatus::Success),
            ([Some("1/3"), Some("0/3")], [None; 2], StepStatus::Failed),
            ([None; 2], [Some("1/3"), Some("0/3")], StepStatus::Failed),
        ] {
            let io = Screens::default();
            setup_simulation(&io, 40);
            with_counts(&io, receipt_counts);
            if receipt_counts != [Some("0/3"); 2] {
                with_counts(&io, restart_counts);
            }
            if expected == StepStatus::Success {
                io.twice(world_frame(), false);
            }
            let (status, report) = task.outcome(&io);
            assert_eq!(status, expected, "{report}");
            assert!(report.contains("已核实 1 轮"));
            assert!(report.contains("消耗 40"));
            assert_eq!(
                io.actions.borrow().len(),
                if expected == StepStatus::Success {
                    5
                } else {
                    4
                }
            );
        }
    }

    #[test]
    fn material_combat_confirms_the_healer_and_switch_back_before_payment() {
        let task: Farm = serde_json::from_value(serde_json::json!({
            "taskId": "simulation",
            "params": {
                "material": "贝币", "runs": 1, "waveplateLimit": 40, "untilDaily": false,
                "combat": {"teamCharacters": "通用，通用，通用", "healerSlot": 2}
            }
        }))
        .unwrap();
        for returned in [true, false] {
            let io = Screens::default();
            setup_simulation(&io, 40);
            let mut queue = io.frames.borrow_mut();
            let settlement = queue.split_off(6);
            queue.truncate(4);
            drop(queue);
            let party = |active, hp| {
                let mut frame = boss_hud("Lv.90 目标", None);
                frame[1].text = hp;
                for (slot, y) in [0.206, 0.328, 0.450].into_iter().enumerate() {
                    if slot + 1 != active {
                        let mut indicator = line(&(slot + 1).to_string(), 0.909, y);
                        indicator.width = 0.015;
                        frame.push(indicator);
                    }
                }
                frame
            };
            io.twice(party(1, "2000/12000".into()), false);
            if returned {
                io.twice(party(2, "12000/12000".into()), false);
                io.twice(party(2, "12000/12000".into()), false);
                io.twice(party(1, "9000/12000".into()), false);
            }
            io.frames.borrow_mut().extend(settlement);
            simulate_paid_exit(&io);
            let (status, report) = task.outcome(&io);
            let actions = io.actions.borrow();
            assert_eq!(actions[2], "key 50");
            if returned {
                assert_eq!(status, StepStatus::Success, "{report}");
                assert_eq!(
                    &actions[3..],
                    [
                        "key 69",
                        "key 49",
                        "click 0.5 0.5",
                        "click 0.64 0.7",
                        "click 0.36 0.84"
                    ]
                );
            } else {
                assert_eq!(status, StepStatus::Failed, "{report}");
                assert!(report.contains("队伍切换"));
                assert_eq!(actions.len(), 3);
            }
        }
    }

    #[test]
    fn interrupted_restart_preserves_verified_spend() {
        let task = Farm::Simulation {
            double_reward: false,
            use_available: false,
            material: "贝币".into(),
            runs: 2,
            waveplate_limit: 80,
            until_daily: false,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        let io = Screens::default();
        setup_simulation(&io, 40);
        io.twice(vec![line("获得奖励", 0.5, 0.15)], false);
        let outcome = task.run(&io).unwrap_err();
        assert!(outcome.starts_with("已核实 1 轮，已消耗 40 波片。第 2 轮停止"));
        assert_eq!(io.actions.borrow().len(), 4);
    }

    #[test]
    fn confirms_restart_and_rechecks_the_same_material_before_a_second_claim() {
        let task = Farm::Simulation {
            double_reward: false,
            use_available: false,
            material: "贝币".into(),
            runs: 2,
            waveplate_limit: 80,
            until_daily: false,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        for (name, expected) in [
            ("贝币", StepStatus::Success),
            ("武器经验", StepStatus::Failed),
        ] {
            let io = Screens::default();
            setup_simulation(&io, 40);
            let mut result = paid_receipt();
            result.push(line("再次挑战", 0.65, 0.84));
            io.twice(result.clone(), false);
            io.twice(result, false);
            io.twice(
                vec![line("是否再次挑战", 0.5, 0.40), line("确定", 0.66, 0.70)],
                false,
            );
            io.twice(boss_hud("Lv.90 目标", Some(line(name, 0.2, 0.2))), false);
            io.twice(
                vec![
                    line("挑战成功", 0.52, 0.21),
                    line("领取奖励需消耗40点结晶波片", 0.5, 0.5),
                    line("确认领取", 0.64, 0.7),
                ],
                false,
            );
            simulate_paid_exit(&io);
            let (status, report) = task.outcome(&io);
            assert_eq!(status, expected, "{report}");
            let actions = io.actions.borrow();
            assert!(actions.iter().any(|action| action == "click 0.66 0.7"));
            if expected == StepStatus::Success {
                assert!(report.contains("已核实 2 轮，消耗 80/80"));
                assert_eq!(actions.iter().filter(|a| *a == "click 0.64 0.7").count(), 2);
            } else {
                assert!(report.contains("已核实 1 轮，已消耗 40 波片"));
                assert_eq!(actions.iter().filter(|a| *a == "click 0.64 0.7").count(), 1);
            }
        }
    }

    #[test]
    fn cancellation_after_the_next_claim_keeps_the_first_round_and_leaves_the_second_unknown() {
        #[derive(Default)]
        struct CancelAfterSecondClaim(Screens, Cell<u8>);

        impl Control for CancelAfterSecondClaim {
            fn read(&self, score: bool) -> Result<Vec<Line>, String> {
                self.0.read(score)
            }

            fn wait(&self, ms: u64) -> Result<(), String> {
                if self.1.get() >= 2 {
                    return Err("任务已取消".into());
                }
                self.0.wait(ms)
            }

            fn click(&self, point: Point) -> Result<(), String> {
                if point == (0.64, 0.7) {
                    self.1.set(self.1.get() + 1);
                }
                self.0.click(point)
            }

            fn key(&self, key: u16) -> Result<(), String> {
                self.0.key(key)
            }

            fn move_to(&self, point: Point) -> Result<(), String> {
                self.0.move_to(point)
            }

            fn progress(&self, message: &str) {
                self.0.progress(message);
            }
        }

        let task = Farm::Simulation {
            double_reward: false,
            use_available: false,
            material: "贝币".into(),
            runs: 2,
            waveplate_limit: 80,
            until_daily: false,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        let io = CancelAfterSecondClaim::default();
        setup_simulation(&io.0, 40);
        io.0.twice(vec![line("获得奖励", 0.5, 0.15)], false);
        io.0.twice(
            vec![line("挑战成功", 0.52, 0.21), line("再次挑战", 0.18, 0.9)],
            false,
        );
        io.0.twice(boss_hud("Lv.90 目标", Some(line("贝币", 0.2, 0.2))), false);
        io.0.twice(
            vec![
                line("挑战成功", 0.52, 0.21),
                line("领取奖励需消耗40点结晶波片", 0.5, 0.5),
                line("确认领取", 0.64, 0.7),
            ],
            false,
        );
        let (status, report) = task.outcome(&io);
        assert_eq!(status, StepStatus::Unknown);
        assert!(report.contains("已核实 1 轮，已消耗 40 波片"));
        assert!(report.contains("任务已取消"));
        assert_eq!(io.1.get(), 2);
    }

    #[test]
    fn retries_a_confirmed_failure_before_any_spend() {
        let task = Farm::Simulation {
            double_reward: false,
            use_available: false,
            material: "贝币".into(),
            runs: 1,
            waveplate_limit: 40,
            until_daily: false,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        let io = Screens::default();
        setup_simulation(&io, 40);
        io.frames.borrow_mut().truncate(6);
        io.twice(
            vec![line("挑战失败", 0.5, 0.2), line("退出挑战", 0.5, 0.8)],
            false,
        );
        io.twice(world_frame(), false);
        setup_simulation(&io, 40);
        simulate_paid_exit(&io);
        assert!(task.run(&io).unwrap().contains("已核实 1 轮，消耗 40/40"));
        let actions = io.actions.borrow();
        assert_eq!(actions.iter().filter(|a| *a == "click 0.5 0.8").count(), 1);
        assert_eq!(actions.iter().filter(|a| *a == "click 0.64 0.7").count(), 1);
    }

    fn boss_hud(name: &str, extra: Option<Line>) -> Vec<Line> {
        let mut lines = vec![
            line("UID", 0.9, 0.97),
            line("12000/12000", 0.5, 0.94),
            line(name, 0.49, 0.08),
        ];
        lines.extend(extra);
        lines
    }

    #[test]
    fn world_boss_verifies_each_respawn_and_echo_receipt() {
        let name = "目标首领";
        let task = Farm::Boss {
            boss: name.into(),
            travel_mode: "当前位置".into(),
            guide_index: 1,
            boss_level: 0,
            runs: 2,
            respawn_seconds: 10,
            pick_up_echoes: true,
            use_liberation: false,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        let io = Screens::default();
        for _ in 0..2 {
            io.twice(boss_hud("Lv.90 目标首领", None), false);
            io.twice(boss_hud("Lv.90 目标首领", None), false);
            io.twice(boss_hud(name, Some(line("F：吸收", 0.62, 0.5))), false);
            io.twice(boss_hud(name, Some(line("获得声骸", 0.2, 0.45))), false);
        }
        let report = task.run(&io).unwrap();
        assert!(report.contains("已核实 2 轮"));
        assert!(report.contains("吸收 2 次声骸"));
        assert_eq!(
            *io.actions.borrow(),
            ["click 0.5 0.5", "key 70", "click 0.5 0.5", "key 70"]
        );
    }

    #[test]
    fn stops_when_a_different_boss_enters_view_after_the_first_attack() {
        let task = Farm::Boss {
            boss: "目标首领".into(),
            travel_mode: "当前位置".into(),
            guide_index: 1,
            boss_level: 0,
            runs: 1,
            respawn_seconds: 0,
            pick_up_echoes: true,
            use_liberation: false,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        let io = Screens::default();
        io.twice(boss_hud("Lv.90 目标首领", None), false);
        io.twice(boss_hud("Lv.90 目标首领", None), false);
        io.twice(
            boss_hud("Lv.90 其他首领", Some(line("目标首领", 0.2, 0.2))),
            false,
        );
        assert!(task.run(&io).unwrap_err().contains("所选首领不一致"));
        assert_eq!(*io.actions.borrow(), ["click 0.5 0.5"]);
    }

    #[test]
    fn follows_the_named_weekly_boss_route_and_leaves_without_claiming() {
        let task = Farm::Boss {
            boss: "目标首领".into(),
            travel_mode: "周本挑战".into(),
            guide_index: 1,
            boss_level: 0,
            runs: 1,
            respawn_seconds: 0,
            pick_up_echoes: true,
            use_liberation: false,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        let io = Screens::default();
        for lines in [
            vec![
                line("周本挑战", 0.3, 0.13),
                line("目标首领", 0.46, 0.60),
                line("前往", 0.9, 0.60),
            ],
            vec![
                line("传送至：目标首领", 0.45, 0.3),
                line("快速旅行", 0.82, 0.86),
            ],
            vec![
                line("确认传送至：目标首领", 0.45, 0.3),
                line("确认传送", 0.62, 0.68),
            ],
            boss_hud("Lv.90 目标首领", None),
            boss_hud("目标首领", Some(line("F：吸收", 0.62, 0.5))),
            boss_hud("目标首领", Some(line("获得声骸", 0.2, 0.45))),
        ] {
            io.twice(lines, false);
        }
        assert!(task.run(&io).unwrap().contains("消耗 0/0"));
        assert_eq!(
            *io.actions.borrow(),
            [
                "click 0.9 0.6",
                "click 0.82 0.86",
                "click 0.62 0.68",
                "click 0.5 0.5",
                "key 70"
            ]
        );
    }

    #[test]
    fn nest_checks_multiple_receipts_and_completion() {
        let task = Farm::NightmareNest {
            all_nests: false,
            nest_names: "石径巢穴".into(),
            first_echo_only: false,
            use_liberation: false,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        let io = Screens::default();
        io.twice(
            vec![
                line("梦魇巢穴", 0.31, 0.13),
                line("石径巢穴", 0.46, 0.60),
                line("前往", 0.9, 0.60),
            ],
            false,
        );
        io.twice(
            boss_hud("石径巢穴", Some(line("F：进入巢穴", 0.63, 0.5))),
            false,
        );
        for _ in 0..2 {
            io.twice(boss_hud("Lv.90 巢穴残象", None), false);
            io.twice(
                boss_hud("石径巢穴", Some(line("F：吸收", 0.62, 0.5))),
                false,
            );
            io.twice(
                boss_hud("石径巢穴", Some(line("获得声骸", 0.2, 0.45))),
                false,
            );
        }
        io.twice(
            boss_hud("石径巢穴", Some(line("巢穴已清理", 0.4, 0.42))),
            false,
        );
        let report = task.run(&io).unwrap();
        assert!(report.contains("已核实 1 处巢穴、吸收 2 次"));
        assert_eq!(
            io.actions
                .borrow()
                .iter()
                .filter(|a| *a == "key 70")
                .count(),
            3
        );
    }

    #[test]
    fn conflicting_costs_stale_results_and_wrong_target_are_never_accepted() {
        let task = Farm::Simulation {
            double_reward: false,
            use_available: false,
            material: "贝币".into(),
            runs: 1,
            waveplate_limit: 40,
            until_daily: false,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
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
            double_reward: false,
            use_available: false,
            dungeon_name: String::new(),
            by_output: false,
            guide_index: 1,
            runs: 4,
            waveplate_limit: 240,
            until_daily: true,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        assert!(task.run(&io).unwrap().contains("跳过"));
        io.twice(
            vec![
                line("周常乐园", 0.21, 0.17),
                line("本周积分6000/6000", 0.2, 0.81),
                line("开始游戏", 0.72, 0.9),
                line("领取每周奖励", 0.51, 0.86),
            ],
            false,
        );
        let task = Farm::WeeklyGarden {
            max_minutes: 2,
            claim_rewards: false,
            blessing: "金色".into(),
        };
        io.twice(world_frame(), false);
        let (status, report) = task.outcome(&io);
        assert_eq!(status, StepStatus::Skipped);
        assert!(report.contains("已满"));
        assert_eq!(*io.actions.borrow(), ["key 27"]);
    }

    #[test]
    fn garden_requires_weekly_reward_scope_and_reports_a_missing_receipt() {
        let task = Farm::WeeklyGarden {
            max_minutes: 2,
            claim_rewards: true,
            blessing: "紫色".into(),
        };
        let lobby = |action| {
            vec![
                line("幻梦游园", 0.2, 0.12),
                line("本周积分6000/6000", 0.2, 0.81),
                line(action, 0.51, 0.86),
            ]
        };
        let io = Screens::default();
        io.twice(lobby("一键领取"), false);
        assert_eq!(task.outcome(&io).0, StepStatus::Failed);
        assert!(io.actions.borrow().is_empty());

        let io = Screens::default();
        io.twice(lobby("领取每周奖励"), false);
        io.twice(vec![line("未识别", 0.5, 0.15)], false);
        assert_eq!(task.outcome(&io).0, StepStatus::Unknown);
        assert_eq!(*io.actions.borrow(), ["click 0.51 0.86"]);
    }

    #[test]
    fn garden_selects_blessing_progresses_a_day_and_verifies_weekly_claim() {
        let io = Screens::default();
        for screen in [
            vec![
                line("幻梦游园", 0.2, 0.12),
                line("本周积分5600/6000", 0.2, 0.81),
                line("开始游戏", 0.72, 0.9),
            ],
            vec![
                line("选择祝福", 0.5, 0.18),
                line("金色祝福", 0.3, 0.45),
                line("紫色祝福", 0.6, 0.45),
            ],
            vec![line("选择祝福", 0.5, 0.18), line("确认祝福", 0.75, 0.84)],
            vec![
                line("第1天", 0.2, 0.10),
                line("乐园券", 0.32, 0.1),
                line("下一天", 0.82, 0.85),
            ],
            vec![
                line("挑战失败", 0.5, 0.2),
                line("本周积分5700/6000", 0.2, 0.81),
                line("再来一次", 0.75, 0.8),
                line("返回主页", 0.25, 0.8),
            ],
            vec![
                line("游园结算", 0.5, 0.16),
                line("本周积分6000/6000", 0.2, 0.81),
                line("返回主页", 0.25, 0.8),
            ],
            vec![
                line("幻梦游园", 0.2, 0.12),
                line("本周积分6000/6000", 0.2, 0.81),
                line("领取每周奖励", 0.51, 0.86),
            ],
            vec![line("全部领取完毕", 0.5, 0.4)],
            vec![
                line("幻梦游园", 0.2, 0.12),
                line("本周积分6000/6000", 0.2, 0.81),
                line("本周奖励已领取", 0.51, 0.86),
            ],
            world_frame(),
        ] {
            io.twice(screen, false);
        }
        let task = Farm::WeeklyGarden {
            max_minutes: 2,
            claim_rewards: true,
            blessing: "金色".into(),
        };
        assert!(task.run(&io).unwrap().contains("奖励已领取"));
        assert_eq!(
            *io.actions.borrow(),
            [
                "click 0.72 0.9",
                "click 0.3 0.45",
                "click 0.75 0.84",
                "click 0.82 0.85",
                "click 0.75 0.8",
                "click 0.25 0.8",
                "click 0.51 0.86",
                "key 27"
            ]
        );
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
            target_character: String::new(),
            select_target: false,
            daily_limit: 0,
            preview_only: false,
            category: "技能升级材料".into(),
            runs: 1,
            waveplate_limit: 40,
            until_daily: false,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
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
            double_reward: false,
            use_available: false,
            dungeon_name: String::new(),
            by_output: false,
            guide_index: 1,
            runs: 1,
            waveplate_limit: 60,
            until_daily: false,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        assert!(task.run(&io).is_err());
        assert!(io.actions.borrow().is_empty());
    }

    fn cultivation_frame(material: &str, extra: Vec<Line>) -> Vec<Line> {
        let mut frame = vec![
            line("培养目标", 0.12, 0.06),
            line(material, 0.31, 0.31),
            line("前往", 0.91, 0.31),
        ];
        frame.extend(extra);
        frame
    }

    #[test]
    fn cultivation_does_not_treat_remaining_runs_as_a_material_shortage() {
        let task = Farm::Cultivation {
            target_character: String::new(),
            select_target: false,
            daily_limit: 0,
            preview_only: false,
            category: "技能升级材料".into(),
            runs: 3,
            waveplate_limit: 120,
            until_daily: false,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        let io = Screens::default();
        io.twice(
            cultivation_frame(
                "技能升级材料",
                vec![
                    line("材料", 0.42, 0.31),
                    line("10/10", 0.53, 0.31),
                    line("剩余次数", 0.65, 0.31),
                    line("1/3", 0.76, 0.31),
                ],
            ),
            false,
        );
        assert!(task.run(&io).unwrap().contains("已满"));
        assert!(io.actions.borrow().is_empty());
        io.twice(
            cultivation_frame(
                "技能升级材料",
                vec![line("10/10", 0.53, 0.31), line("1/3", 0.76, 0.31)],
            ),
            false,
        );
        assert!(task.run(&io).unwrap_err().contains("材料数量不明确"));
        assert!(io.actions.borrow().is_empty());
        io.twice(
            cultivation_frame("技能升级材料", vec![line("1/3", 0.76, 0.31)]),
            false,
        );
        assert!(task.run(&io).unwrap_err().contains("材料数量不明确"));
        assert!(io.actions.borrow().is_empty());
    }

    #[test]
    fn cultivation_stops_after_first_charge_when_inventory_does_not_move() {
        for (label, expected) in [("材料8/10", true), ("材料7/10", false)] {
            let task:Farm=serde_json::from_value(serde_json::json!({"taskId":"cultivation","params":{"targetCharacter":"今汐","category":"共鸣者突破材料","runs":if expected{1}else{2},"waveplateLimit":120,"untilDaily":false}})).unwrap();
            let io = Screens::default();
            let guide = |s: &str| {
                cultivation_frame(
                    CATEGORIES[0],
                    vec![line(s, 0.53, 0.31), line("当前培养目标：今汐", 0.43, 0.18)],
                )
            };
            io.twice(guide("材料7/10"), false);
            io.twice(
                vec![
                    line(CATEGORIES[0], 0.35, 0.15),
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
                    line("领取奖励需消耗60点结晶波片", 0.5, 0.5),
                    line("确认领取", 0.64, 0.7),
                ],
                false,
            );
            simulate_paid_exit(&io);
            io.twice(guide(label), false);
            let result = task.run(&io);
            if expected {
                assert!(result.unwrap().contains("材料 +1"));
            } else {
                let error = result.unwrap_err();
                assert!(
                    error.contains("没有增加") && error.contains("消耗 60"),
                    "{error}"
                );
            }
            assert_eq!(
                io.actions
                    .borrow()
                    .iter()
                    .filter(|a| *a == "click 0.64 0.7")
                    .count(),
                1
            );
        }
    }

    #[test]
    fn cultivation_receipts_reconcile_inventory_and_weekly_limit() {
        let read = |count: &str| {
            let lines = cultivation_frame("技能升级材料", vec![line(count, 0.53, 0.31)]);
            let row = guide::Row {
                outputs: vec![],
                name: "技能升级材料".into(),
                point: (0.91, 0.31),
            };
            materials::Inventory::read(&Pair(lines.clone().into(), lines.into()), &row).unwrap()
        };
        let before = read("材料7/10");
        assert!(before
            .reconcile(&read("材料9/10"))
            .unwrap()
            .contains("+2，现有 9/10，缺 1"));
        for bad in ["材料6/10", "材料7/10", "材料9/11", "已持有9/10"] {
            assert!(before.reconcile(&read(bad)).is_err());
        }
    }

    #[test]
    fn cultivation_compares_material_counts_even_if_both_frames_show_a_deficit() {
        let task = Farm::Cultivation {
            target_character: String::new(),
            select_target: false,
            daily_limit: 0,
            preview_only: false,
            category: "技能升级材料".into(),
            runs: 3,
            waveplate_limit: 120,
            until_daily: false,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        let io = Screens::default();
        io.frames.borrow_mut().push_back((
            cultivation_frame("技能升级材料", vec![line("材料7/10", 0.53, 0.31)]),
            [false; 5],
        ));
        io.frames.borrow_mut().push_back((
            cultivation_frame("技能升级材料", vec![line("材料8/10", 0.53, 0.31)]),
            [false; 5],
        ));
        assert!(task.run(&io).unwrap_err().contains("材料明细不一致"));
        assert!(io.actions.borrow().is_empty());
    }

    fn pending_daily(io: &Screens) {
        let mut frame = live_layout();
        frame[6].text = "90".into();
        frame.push(line("消耗结晶波片0/180", 0.51, 0.51));
        io.twice(frame, true);
    }

    #[test]
    fn until_daily_rechecks_completion_before_another_paid_round() {
        let io = Screens::default();
        let task = Farm::Simulation {
            double_reward: false,
            use_available: false,
            material: "贝币".into(),
            runs: 3,
            waveplate_limit: 120,
            until_daily: true,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        pending_daily(&io);
        setup_simulation(&io, 40);
        simulate_paid_exit(&io);
        io.twice(live_layout(), true);
        assert!(task.run(&io).unwrap().contains("已核实 1 轮，消耗 40/120"));
        assert_eq!(
            io.actions
                .borrow()
                .iter()
                .filter(|action| *action == "click 0.64 0.7")
                .count(),
            1
        );
    }

    #[test]
    fn until_daily_rechecks_completion_before_another_free_echo_round() {
        let io = Screens::default();
        let name = "声骸套装梦魇巢穴";
        let task = Farm::Cultivation {
            target_character: String::new(),
            select_target: false,
            daily_limit: 0,
            preview_only: false,
            category: name.into(),
            runs: 3,
            waveplate_limit: 0,
            until_daily: true,
            reserve_waveplates: 0,
            approach_target: false,
            combat: FarmCombat::default(),
        };
        pending_daily(&io);
        io.twice(
            cultivation_frame(name, vec![line("材料0/1", 0.57, 0.31)]),
            false,
        );
        io.twice(boss_hud("Lv.90 残象", Some(line(name, 0.2, 0.2))), false);
        io.twice(boss_hud(name, Some(line("F：吸收", 0.62, 0.5))), false);
        io.twice(boss_hud(name, Some(line("获得声骸", 0.2, 0.45))), false);
        io.twice(live_layout(), true);
        assert!(task
            .run(&io)
            .unwrap()
            .contains("已核实 1 轮，消耗 0/0 结晶波片，吸收 1 次"));
        assert_eq!(
            io.actions
                .borrow()
                .iter()
                .filter(|action| *action == "key 70")
                .count(),
            1
        );
    }
}
