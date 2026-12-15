use super::{compact, same, Control, Line, Point};
use serde::Deserialize;
use std::collections::HashSet;

const PRIMARY: &[&str] = &[
    "攻击",
    "暴击伤害",
    "暴击",
    "生命",
    "防御",
    "共鸣效率",
    "冷凝伤害加成",
    "热熔伤害加成",
    "导电伤害加成",
    "气动伤害加成",
    "衍射伤害加成",
    "湮灭伤害加成",
    "治疗效果加成",
];
const SECONDARY: &[&str] = &[
    "暴击",
    "暴击伤害",
    "攻击百分比",
    "生命百分比",
    "防御百分比",
    "攻击",
    "生命",
    "防御",
    "共鸣效率",
    "普攻伤害加成",
    "重击伤害加成",
    "共鸣解放伤害加成",
    "共鸣技能伤害加成",
];
const BATCH_SIZE: u32 = 100;
const MAX_LEVEL: u8 = 25;
const LEVELS_PER_STAGE: u8 = 5;

#[derive(Debug, Deserialize, PartialEq)]
#[serde(
    tag = "taskId",
    content = "params",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Echo {
    MergeDiscardedEchoes {
        sample_interval_ms: u64,
        minimum_discarded: u32,
        max_batches: u8,
    },
    EnhanceEchoes {
        sample_interval_ms: u64,
        max_stages: u8,
        minimum_effective_stats: u8,
        effective_stats: String,
        require_double_crit: bool,
        minimum_combined_crit_tenths: u32,
        minimum_first_crit_tenths: u32,
    },
    ReconstructEchoPrimary {
        sample_interval_ms: u64,
        target_primary_stat: String,
        max_attempts: u8,
    },
}

impl Echo {
    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::MergeDiscardedEchoes { .. } => "合并已弃置声骸",
            Self::EnhanceEchoes { .. } => "声骸强化筛选",
            Self::ReconstructEchoPrimary { .. } => "声骸主属性重构",
        }
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        let interval = match *self {
            Self::MergeDiscardedEchoes {
                sample_interval_ms, ..
            }
            | Self::EnhanceEchoes {
                sample_interval_ms, ..
            }
            | Self::ReconstructEchoPrimary {
                sample_interval_ms, ..
            } => sample_interval_ms,
        };
        if !(300..=3000).contains(&interval) {
            return Err("两次识别间隔须为 300 至 3000 毫秒".into());
        }
        match self {
            Self::MergeDiscardedEchoes {
                minimum_discarded,
                max_batches,
                ..
            } => {
                if !(BATCH_SIZE..=9999).contains(minimum_discarded)
                    || !(1..=10).contains(max_batches)
                {
                    return Err("弃置门槛须为 100 至 9999，最多融合批数须为 1 至 10".into());
                }
            }
            Self::EnhanceEchoes {
                max_stages,
                minimum_effective_stats,
                effective_stats,
                minimum_combined_crit_tenths,
                minimum_first_crit_tenths,
                ..
            } => {
                if !(1..=5).contains(max_stages) || !(1..=5).contains(minimum_effective_stats) {
                    return Err("强化阶段和最低有效词条数须为 1 至 5".into());
                }
                if *minimum_combined_crit_tenths > 1000 || *minimum_first_crit_tenths > 1000 {
                    return Err("暴击阈值须为 0 至 1000（十分位）".into());
                }
                let stats = configured_stats(effective_stats)?;
                if stats.len() < usize::from(*minimum_effective_stats) {
                    return Err("有效词条名单的种类少于最低有效词条数".into());
                }
            }
            Self::ReconstructEchoPrimary {
                target_primary_stat,
                max_attempts,
                ..
            } => {
                if !PRIMARY.contains(&target_primary_stat.as_str())
                    || !(1..=5).contains(max_attempts)
                {
                    return Err("请选择受支持的声骸主属性，重构上限须为 1 至 5".into());
                }
            }
        }
        Ok(())
    }

    pub(super) fn run(&self, io: &impl Control) -> Result<String, String> {
        self.validate()?;
        match self {
            Self::MergeDiscardedEchoes {
                sample_interval_ms,
                minimum_discarded,
                max_batches,
            } => merge(io, *sample_interval_ms, *minimum_discarded, *max_batches),
            Self::EnhanceEchoes {
                sample_interval_ms,
                max_stages,
                minimum_effective_stats,
                effective_stats,
                require_double_crit,
                minimum_combined_crit_tenths,
                minimum_first_crit_tenths,
            } => enhance(
                io,
                *sample_interval_ms,
                *max_stages,
                &EnhanceRules {
                    effective: configured_stats(effective_stats)?,
                    minimum_effective: usize::from(*minimum_effective_stats),
                    double_crit: *require_double_crit,
                    combined_crit: *minimum_combined_crit_tenths,
                    first_crit: *minimum_first_crit_tenths,
                },
            ),
            Self::ReconstructEchoPrimary {
                sample_interval_ms,
                target_primary_stat,
                max_attempts,
            } => reconstruct(io, *sample_interval_ms, target_primary_stat, *max_attempts),
        }
    }
}

fn configured_stats(text: &str) -> Result<HashSet<&str>, String> {
    let mut names = HashSet::new();
    for name in text.split(['、', ',', '，']).map(str::trim) {
        if !SECONDARY.contains(&name) || !names.insert(name) {
            return Err("有效词条须使用受支持的属性名称，且不能重复".into());
        }
    }
    Ok(names)
}

fn exact(text: &[Line], expected: &[&str]) -> bool {
    text.iter()
        .any(|line| expected.contains(&compact(line).as_str()))
}

fn point(text: &[Line], labels: &[&str]) -> Option<Point> {
    let mut matches = text.iter().filter(|line| {
        labels.contains(&compact(line).as_str())
            && (0.0..1.0).contains(&line.x)
            && (0.0..1.0).contains(&line.y)
            && (0.0..0.35).contains(&line.width)
            && (0.0..0.10).contains(&line.height)
            && line.width > 0.0
            && line.height > 0.0
    });
    let line = matches.next()?;
    matches.next().is_none().then_some((line.x, line.y))
}

fn unique_label_value(text: &[Line], labels: &[&str]) -> Result<Option<String>, ()> {
    let mut values = text.iter().filter_map(|line| {
        let line = compact(line);
        let (label, value) = line.split_once([':', '：'])?;
        labels.contains(&label).then(|| value.to_owned())
    });
    let value = values.next();
    if value.as_ref().is_some_and(String::is_empty) || values.next().is_some() {
        return Err(());
    }
    Ok(value)
}

fn label_value(text: &[Line], labels: &[&str]) -> Option<String> {
    unique_label_value(text, labels).ok().flatten()
}

fn number(text: &str) -> Option<u32> {
    (!text.is_empty() && text.bytes().all(|c| c.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

fn safe(text: &[Line]) -> Result<(), String> {
    if super::has(
        text,
        &[
            "购买",
            "付费",
            "星声",
            "月相",
            "充值",
            "材料不足",
            "自动补充",
            "使用其他声骸",
        ],
    ) {
        return Err("发现付费、补充材料或额外消耗提示，已停止".into());
    }
    Ok(())
}

fn stable<T: PartialEq>(
    io: &impl Control,
    ms: u64,
    describe: &str,
    read: impl Fn(&[Line]) -> Option<(T, Option<Point>)>,
) -> Result<(T, Option<Point>), String> {
    let first = io.read(false)?;
    safe(&first)?;
    let (first, first_point) = read(&first).ok_or_else(|| format!("未确认{describe}"))?;
    io.wait(ms)?;
    let second = io.read(false)?;
    safe(&second)?;
    let (second, second_point) = read(&second).ok_or_else(|| format!("未连续确认{describe}"))?;
    let same_point = match (first_point, second_point) {
        (None, None) => true,
        (Some(a), Some(b)) => same(a, b),
        _ => false,
    };
    if first != second || !same_point {
        return Err(format!("{describe}在两次识别间发生变化"));
    }
    Ok((second, second_point))
}

fn click(io: &impl Control, target: Option<Point>, label: &str) -> Result<(), String> {
    io.click(target.ok_or_else(|| format!("未确认唯一的{label}按钮"))?)
}

fn selected_fraction(text: &[Line], labels: &[&str], denominator: &str) -> Option<u32> {
    let mut counts = text.iter().filter_map(|line| {
        let line = compact(line);
        let value = labels.iter().find_map(|label| line.strip_prefix(label))?;
        let delimiters = [':', '：', '(', ')', '（', '）'];
        value
            .starts_with(delimiters)
            .then(|| value.trim_matches(delimiters).to_owned())
    });
    let count = counts.next()?;
    let (actual, total) = count.split_once('/')?;
    if counts.next().is_some() || total != denominator {
        return None;
    }
    number(actual)
}

fn discarded_stock(text: &[Line]) -> Result<Option<u32>, ()> {
    unique_label_value(text, &["已弃置声骸数量", "已弃置数量"])?
        .map(|count| number(count.trim_end_matches('个')).ok_or(()))
        .transpose()
}

#[derive(PartialEq)]
struct Selection {
    stock: Option<u32>,
    count: u32,
}

fn merge_page(text: &[Line]) -> Option<(Selection, Option<Point>)> {
    if !matches!(
        label_value(text, &["当前筛选", "筛选状态"]).as_deref(),
        Some("已弃置" | "仅已弃置")
    ) || !exact(text, &["标准融合"])
        || !super::has(text, &["数据融合次数"])
        || exact(text, &["定向融合", "确认", "获得声骸"])
    {
        return None;
    }
    if unique_label_value(text, &["已选锁定数"])
        .ok()?
        .is_some_and(|locked| locked != "0")
    {
        return None;
    }
    let count = selected_fraction(text, &["已选择融合材料"], "100")?;
    if count != 0 && number(&label_value(text, &["已选弃置数量", "已选弃置材料"])?)? != count
    {
        return None;
    }
    let button = match count {
        0 => point(text, &["全选"]),
        BATCH_SIZE => point(text, &["标准融合"]),
        _ => None,
    };
    Some((
        Selection {
            stock: discarded_stock(text).ok()?,
            count,
        },
        button,
    ))
}

#[derive(PartialEq)]
enum FusionOutcome {
    Complete,
    Confirm,
    HighQualityWarning,
}

fn high_quality_warning(text: &[Line]) -> bool {
    let message: String = text.iter().map(compact).collect();
    message.contains("品质较高的声骸") || message.contains("高品质声骸")
}

fn merge_result(text: &[Line]) -> Option<(FusionOutcome, Option<Point>)> {
    (exact(text, &["获得声骸", "融合成功"]) && !high_quality_warning(text)).then(|| {
        (
            FusionOutcome::Complete,
            point(
                text,
                &[
                    "点击任意位置关闭",
                    "点击任意位置返回",
                    "点击空白处关闭",
                    "关闭",
                ],
            ),
        )
    })
}

fn merge_prompt_or_result(text: &[Line]) -> Option<(FusionOutcome, Option<Point>)> {
    if high_quality_warning(text) {
        return Some((FusionOutcome::HighQualityWarning, None));
    }
    if let Some(result) = merge_result(text) {
        return Some(result);
    }
    (exact(text, &["确认标准融合", "标准融合确认"])
        && selected_fraction(text, &["已选择融合材料"], "100") == Some(BATCH_SIZE)
        && label_value(text, &["已选弃置数量", "已选弃置材料"]).as_deref() == Some("100")
        && label_value(text, &["消耗"]).as_deref() == Some("仅已弃置声骸"))
    .then(|| (FusionOutcome::Confirm, point(text, &["确认"])))
}

fn merge(io: &impl Control, ms: u64, minimum: u32, max_batches: u8) -> Result<String, String> {
    #[derive(PartialEq)]
    enum Start {
        Inventory(u32),
        Selection(u32, u32),
    }

    let describe = "标准融合页的已弃置筛选和已选数量";
    let (start, button) = stable(io, ms, "弃置总数和标准融合入口", |text| {
        if let Some((selection, button)) = merge_page(text) {
            return Some((Start::Selection(selection.stock?, selection.count), button));
        }
        if super::has(text, &["声骸背包已满", "声骸处理建议"]) {
            let stock = discarded_stock(text).ok().flatten()?;
            let button = point(text, &["前往数据融合"])?;
            return Some((Start::Inventory(stock), Some(button)));
        }
        None
    })?;
    let mut stock = match start {
        Start::Inventory(stock) | Start::Selection(stock, _) => stock,
    };
    if stock < minimum {
        return Ok(format!("已弃置 {stock} 个，未达到启动门槛 {minimum} 个"));
    }
    let (mut selected, mut select_all) = match start {
        Start::Inventory(_) => {
            click(io, button, "前往数据融合")?;
            io.wait(ms)?;
            stable(io, ms, describe, merge_page)?
        }
        Start::Selection(_, count) => (
            Selection {
                stock: Some(stock),
                count,
            },
            button,
        ),
    };
    for completed in 0..max_batches {
        if selected.stock.is_some_and(|visible| visible != stock) {
            return Err(format!("已确认 {completed} 批，剩余弃置数量不符，已停止"));
        }
        if selected.count != 0 {
            return Err("请先清空选中项，再从已弃置筛选中全选满批".into());
        }
        click(io, select_all, "全选")?;
        io.wait(ms)?;
        let (preview, button) = stable(io, ms, describe, merge_page)?;
        if preview.stock.is_some_and(|visible| visible != stock) || preview.count != BATCH_SIZE {
            return Err("全选后未确认 100/100 个已弃置融合材料，已停止".into());
        }
        io.progress(&format!("正在核对第 {} 批标准融合的结果", completed + 1));
        click(io, button, "标准融合")?;
        io.wait(ms)?;
        let uncertain = |error| format!("标准融合结果待核对，{error}，此前确认 {completed} 批");
        let (outcome, button) =
            stable(io, ms, "标准融合提示或结果", merge_prompt_or_result).map_err(uncertain)?;
        let close = match outcome {
            FusionOutcome::Complete => button,
            FusionOutcome::HighQualityWarning => {
                return Err(format!(
                    "融合提示含高品质声骸，请手动核对。此前确认 {completed} 批"
                ));
            }
            FusionOutcome::Confirm => {
                click(io, button, "确认融合")?;
                io.wait(ms)?;
                let (_, close) = stable(io, ms, "标准融合结果", merge_result).map_err(uncertain)?;
                close
            }
        };
        stock -= BATCH_SIZE;
        if completed + 1 == max_batches || stock < BATCH_SIZE {
            return Ok(format!(
                "确认融合 {} 批，共消耗 {} 个弃置声骸",
                completed + 1,
                u32::from(completed + 1) * BATCH_SIZE
            ));
        }
        click(io, close, "关闭融合结果")?;
        io.wait(ms)?;
        (selected, select_all) = stable(io, ms, describe, merge_page)?;
    }
    Err("未执行融合".into())
}

#[derive(Clone, PartialEq)]
struct Stat {
    name: &'static str,
    tenths: u32,
}

struct EnhanceRules<'a> {
    effective: HashSet<&'a str>,
    minimum_effective: usize,
    double_crit: bool,
    combined_crit: u32,
    first_crit: u32,
}

#[derive(PartialEq, Debug)]
enum Screening {
    Continue,
    Meets,
    Reject(&'static str),
}

impl EnhanceRules<'_> {
    fn screen(&self, stats: &[Stat]) -> Screening {
        let remaining = 5 - stats.len();
        let effective = stats
            .iter()
            .filter(|stat| self.effective.contains(stat.name))
            .count();
        if effective + remaining < self.minimum_effective {
            return Screening::Reject("有效词条数量已无法满足设定");
        }
        let crit = stats.iter().find(|stat| stat.name == "暴击");
        let crit_damage = stats.iter().find(|stat| stat.name == "暴击伤害");
        if let Some(first) = stats
            .iter()
            .find(|stat| matches!(stat.name, "暴击" | "暴击伤害"))
        {
            let score = if first.name == "暴击" {
                2 * first.tenths
            } else {
                first.tenths
            };
            if score < 2 * self.first_crit {
                return Screening::Reject("首条暴击或暴击伤害低于设定");
            }
        }
        if let (Some(rate), Some(damage)) = (crit, crit_damage) {
            if 2 * rate.tenths + damage.tenths < 2 * self.combined_crit {
                return Screening::Reject("暴击与半额暴击伤害之和低于设定");
            }
        }
        if self.double_crit
            && remaining < usize::from(crit.is_none()) + usize::from(crit_damage.is_none())
        {
            return Screening::Reject("剩余词条无法同时出现暴击和暴击伤害");
        }
        if effective >= self.minimum_effective
            && (!self.double_crit || (crit.is_some() && crit_damage.is_some()))
        {
            Screening::Meets
        } else {
            Screening::Continue
        }
    }
}

fn stat_value(text: &str) -> Option<(u32, bool)> {
    let text = text.strip_prefix(['+', ':', '：']).unwrap_or(text);
    let value = text.strip_suffix(['%', '％']).unwrap_or(text);
    let percent = value != text;
    let (whole, fractional) = if let Some((whole, decimal)) = value.split_once('.') {
        if !percent || decimal.len() != 1 {
            return None;
        }
        (number(whole)?, number(decimal)?)
    } else {
        (number(value)?, 0)
    };
    if whole > if percent { 100 } else { 9999 } || whole == 0 && fractional == 0 {
        return None;
    }
    Some((whole * 10 + fractional, percent))
}

fn stats_on_screen(text: &[Line], level: u8) -> Option<Vec<Stat>> {
    let mut sections = text
        .iter()
        .filter(|line| matches!(compact(line).as_str(), "辅音属性" | "副词条"));
    let heading = sections.next()?;
    if sections.next().is_some() {
        return None;
    }
    let mut parsed = Vec::new();
    let mut seen = HashSet::new();
    for line in text
        .iter()
        .filter(|line| line.y > heading.y && (line.x - heading.x).abs() < 0.12)
    {
        let content = compact(line);
        let Some(&label) = SECONDARY
            .iter()
            .filter(|name| !name.ends_with("百分比"))
            .filter(|name| content.starts_with(**name))
            .max_by_key(|name| name.len())
        else {
            continue;
        };
        let amount = &content[label.len()..];
        let amount = if amount.is_empty() {
            let mut same_row = text
                .iter()
                .filter(|value| {
                    value.x > line.x && value.x - line.x < 0.4 && (value.y - line.y).abs() < 0.014
                })
                .filter_map(|value| stat_value(&compact(value)));
            let amount = same_row.next()?;
            if same_row.next().is_some() {
                return None;
            }
            amount
        } else {
            stat_value(amount)?
        };
        let name = match (label, amount.1) {
            ("攻击", true) => "攻击百分比",
            ("生命", true) => "生命百分比",
            ("防御", true) => "防御百分比",
            ("攻击" | "生命" | "防御", false) | (_, true) => label,
            _ => return None,
        };
        if !seen.insert(name) {
            return None;
        }
        parsed.push((
            line.y,
            Stat {
                name,
                tenths: amount.0,
            },
        ));
    }
    parsed.sort_by(|a, b| a.0.total_cmp(&b.0));
    if parsed.len() != usize::from(level / LEVELS_PER_STAGE)
        || parsed
            .windows(2)
            .any(|pair| (pair[0].0 - pair[1].0).abs() < 0.014)
    {
        return None;
    }
    Some(parsed.into_iter().map(|(_, stat)| stat).collect())
}

#[derive(PartialEq)]
struct EchoState {
    name: String,
    level: u8,
    stats: Vec<Stat>,
}

fn level(text: &str) -> Option<u8> {
    let text = text.strip_prefix('+').unwrap_or(text);
    let normalized = text.strip_suffix("/25").unwrap_or(text);
    let value = u8::try_from(number(normalized)?).ok()?;
    (value <= MAX_LEVEL && value % LEVELS_PER_STAGE == 0).then_some(value)
}

fn enhance_page(text: &[Line]) -> Option<EchoState> {
    if !exact(text, &["声骸强化"])
        || label_value(text, &["当前声骸锁定状态", "锁定状态"]).as_deref() != Some("未锁定")
        || exact(text, &["已锁定", "装备中", "已装备", "已弃置"])
    {
        return None;
    }
    let name = label_value(text, &["声骸名称", "当前声骸"])?;
    let level = level(&label_value(text, &["等级", "当前等级"])?)?;
    Some(EchoState {
        name,
        level,
        stats: stats_on_screen(text, level)?,
    })
}

fn enhance_cost(text: &[Line]) -> Option<Vec<(String, u32)>> {
    let allowed = [
        "贝币",
        "初级密音筒",
        "中级密音筒",
        "高级密音筒",
        "特级密音筒",
        "初级调谐器",
        "中级调谐器",
        "高级调谐器",
    ];
    let consume = label_value(text, &["消耗材料", "消耗"])?;
    let mut amounts = Vec::new();
    for item in consume.split(['、', ',', '，']) {
        let (name, quantity) = item.split_once(['x', '×', '*'])?;
        let quantity = number(quantity)?;
        if !allowed.contains(&name) || quantity == 0 || amounts.iter().any(|(n, _)| n == name) {
            return None;
        }
        amounts.push((name.to_owned(), quantity));
    }
    amounts.sort_unstable();
    Some(amounts)
}

fn enhance(
    io: &impl Control,
    ms: u64,
    max_stages: u8,
    rules: &EnhanceRules,
) -> Result<String, String> {
    let describe = "声骸强化页的目标、未锁定状态、当前等级和全部辅音属性";
    let mut expected = None;
    for stages in 0..=max_stages {
        let (current, add) = stable(io, ms, describe, |text| {
            Some((enhance_page(text)?, point(text, &["阶段放入"])))
        })?;
        if let Some(previous) = &expected {
            if &current != previous {
                return Err("结果已核对，但声骸目标或词条随后变化，已停止".into());
            }
        }
        match rules.screen(&current.stats) {
            Screening::Reject(reason) => {
                return Ok(format!(
                    "{} · 已确认 {stages} 阶，筛选未通过：{reason}",
                    current.name
                ));
            }
            Screening::Meets => {
                return Ok(format!(
                    "{} · 已确认 {stages} 阶，词条符合设定",
                    current.name
                ));
            }
            Screening::Continue if stages == max_stages || current.level >= MAX_LEVEL => {
                return Ok(format!(
                    "{} · 已确认 {stages} 阶，达到上限时尚未满足筛选",
                    current.name
                ));
            }
            Screening::Continue => {}
        }
        let target_level = current.level + LEVELS_PER_STAGE;
        click(io, add, "阶段放入")?;
        io.wait(ms)?;
        let (cost, action) = stable(
            io,
            ms,
            "原声骸、下一阶等级和普通强化材料消耗",
            |text| {
                if enhance_page(text)? != current
                    || level(&label_value(text, &["预览等级", "强化后等级"])?)? != target_level
                {
                    return None;
                }
                Some((enhance_cost(text)?, point(text, &["强化并调谐"])))
            },
        )?;
        let materials = cost
            .iter()
            .map(|(name, amount)| format!("{name}×{amount}"))
            .collect::<Vec<_>>()
            .join("、");
        io.progress(&format!(
            "{} · 强化到 +{target_level}，消耗 {materials}",
            current.name
        ));
        click(io, action, "强化并调谐")?;
        io.wait(ms)?;
        let (result, _) = stable(
            io,
            ms,
            "同一声骸的升级等级及新增辅音属性",
            |text| {
                let result = enhance_page(text)?;
                (result.name == current.name
                    && result.level == target_level
                    && result.stats.starts_with(&current.stats))
                .then_some((result, None))
            },
        )
        .map_err(|error| format!("强化结果待核对，{error}，此前确认 {stages} 阶"))?;
        expected = Some(result);
    }
    Err("未执行强化".into())
}

fn reconstruct(io: &impl Control, ms: u64, target: &str, limit: u8) -> Result<String, String> {
    let (count, action) = stable(
        io,
        ms,
        "主音重构页、选定的主属性、未锁定声骸数量和调频仪消耗",
        |text| {
            if !exact(text, &["可对首条主音属性数据重构", "主音属性数据重构"])
                || exact(
                    text,
                    &["可选主音属性", "确认", "已锁定", "装备中", "获得声骸"],
                )
            {
                return None;
            }
            let count = selected_fraction(text, &["已选"], "10")?;
            let unlocked = label_value(text, &["已选锁定数"]).as_deref() == Some("0");
            let consume = label_value(text, &["消耗", "消耗材料"])?;
            let cost = consume
                .strip_prefix("调频仪")?
                .strip_prefix(['x', '×', '*'])?;
            let shown_target = label_value(text, &["目标主属性", "目标主音属性"]);
            (count > 0
                && count <= u32::from(limit)
                && unlocked
                && number(cost) == Some(count)
                && shown_target.as_deref() == Some(target))
            .then(|| (count, point(text, &["数据重构"])))
        },
    )?;
    io.progress(&format!(
        "核对 {count} 个未锁定声骸，目标主属性为{target}，消耗 {count} 个调频仪"
    ));
    click(io, action, "数据重构")?;
    io.wait(ms)?;
    stable(io, ms, "重构完成及所得主属性", |text| {
        (exact(text, &["获得声骸", "重构成功"]) && exact(text, &[target])).then_some(((), None))
    })
    .map_err(|error| format!("主属性重构结果待核对，{error}"))?;
    Ok(format!("提交 {count} 个声骸，结果显示主属性为{target}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::wuthering::{fixtures::Screens, tests::line};
    use serde_json::{json, Value};

    fn scene(rows: &[&str]) -> Vec<Line> {
        rows.iter()
            .enumerate()
            .map(|(index, text)| line(text, 0.24, 0.12 + index as f32 * 0.05))
            .collect()
    }

    fn queue(io: &Screens, rows: &[&str]) {
        io.twice(scene(rows), false);
    }

    fn parse(task_id: &str, params: Value) -> Result<Echo, String> {
        let task: Echo = serde_json::from_value(json!({ "taskId": task_id, "params": params }))
            .map_err(|error| error.to_string())?;
        task.validate()?;
        Ok(task)
    }

    fn merge_task(max_batches: u8) -> Echo {
        Echo::MergeDiscardedEchoes {
            sample_interval_ms: 800,
            minimum_discarded: 1000,
            max_batches,
        }
    }

    fn enhance_task(max_stages: u8) -> Echo {
        Echo::EnhanceEchoes {
            sample_interval_ms: 800,
            max_stages,
            minimum_effective_stats: 1,
            effective_stats: "暴击、暴击伤害".into(),
            require_double_crit: false,
            minimum_combined_crit_tenths: 138,
            minimum_first_crit_tenths: 69,
        }
    }

    fn reconstruct_task(limit: u8) -> Echo {
        Echo::ReconstructEchoPrimary {
            sample_interval_ms: 800,
            target_primary_stat: "暴击".into(),
            max_attempts: limit,
        }
    }

    #[test]
    fn parameter_limits_and_task_lists_are_checked() {
        let merge = json!({ "sampleIntervalMs":800, "minimumDiscarded":1000, "maxBatches":1 });
        let enhance = json!({
            "sampleIntervalMs":800, "maxStages":1, "minimumEffectiveStats":3,
            "effectiveStats":"暴击、暴击伤害、攻击百分比", "requireDoubleCrit":true,
            "minimumCombinedCritTenths":138, "minimumFirstCritTenths":69,
        });
        let reconstruct =
            json!({ "sampleIntervalMs":800, "targetPrimaryStat":"治疗效果加成", "maxAttempts":1 });
        assert!(parse("merge-discarded-echoes", merge.clone()).is_ok());
        assert!(parse("enhance-echoes", enhance.clone()).is_ok());
        assert!(parse("reconstruct-echo-primary", reconstruct.clone()).is_ok());
        for (task, mut params, key, value) in [
            (
                "merge-discarded-echoes",
                merge.clone(),
                "minimumDiscarded",
                json!(99),
            ),
            ("merge-discarded-echoes", merge, "maxBatches", json!(11)),
            (
                "enhance-echoes",
                enhance.clone(),
                "sampleIntervalMs",
                json!(299),
            ),
            (
                "enhance-echoes",
                enhance.clone(),
                "minimumFirstCritTenths",
                json!(1001),
            ),
            (
                "enhance-echoes",
                enhance.clone(),
                "effectiveStats",
                json!("暴击、暴击、其他"),
            ),
            ("enhance-echoes", enhance, "autoDiscard", json!(true)),
            (
                "reconstruct-echo-primary",
                reconstruct.clone(),
                "targetPrimaryStat",
                json!("攻击百分比"),
            ),
            (
                "reconstruct-echo-primary",
                reconstruct,
                "maxAttempts",
                json!(6),
            ),
        ] {
            params[key] = value;
            assert!(parse(task, params).is_err(), "{task} {key}");
        }
    }

    fn merge_screen(io: &Screens, discarded: &str, selected: &str) {
        let count = selected
            .split_once('（')
            .unwrap()
            .1
            .split_once('/')
            .unwrap()
            .0;
        let selected_discarded = format!("已选弃置数量：{count}");
        queue(
            io,
            &[
                "当前筛选：已弃置",
                discarded,
                selected,
                &selected_discarded,
                "数据融合次数：20",
                "全选",
                "标准融合",
            ],
        );
    }

    fn merge_confirmation(io: &Screens) {
        queue(
            io,
            &[
                "确认标准融合",
                "已选择融合材料（100/100）",
                "已选弃置数量：100",
                "消耗：仅已弃置声骸",
                "取消",
                "确认",
            ],
        );
    }

    #[test]
    fn merge_checks_discarded_threshold_full_batches_and_result_before_continuing() {
        let io = Screens::default();
        merge_screen(&io, "已弃置数量：1000", "已选择融合材料（0/100）");
        merge_screen(&io, "已弃置数量：1000", "已选择融合材料（100/100）");
        merge_confirmation(&io);
        queue(&io, &["获得声骸", "点击任意位置关闭"]);
        merge_screen(&io, "已弃置数量：900", "已选择融合材料（0/100）");
        merge_screen(&io, "已弃置数量：900", "已选择融合材料（100/100）");
        queue(&io, &["获得声骸"]);
        let result = merge_task(2).run(&io).unwrap();
        assert!(result.contains("确认融合 2 批，共消耗 200"));
        assert_eq!(io.actions.borrow().len(), 6);
        assert!(io.frames.borrow().is_empty());
    }

    #[test]
    fn merge_can_confirm_stock_in_inventory_notice_before_opening_fusion_page() {
        let io = Screens::default();
        queue(
            &io,
            &["声骸背包已满", "已弃置声骸数量：1000", "前往数据融合"],
        );
        merge_screen(&io, "", "已选择融合材料（0/100）");
        merge_screen(&io, "", "已选择融合材料（100/100）");
        merge_confirmation(&io);
        queue(&io, &["获得声骸"]);
        assert!(merge_task(1).run(&io).unwrap().contains("共消耗 100"));
        assert_eq!(io.actions.borrow().len(), 4);
    }

    #[test]
    fn merge_stops_on_low_stock_partial_selection_paid_dialog_and_unknown_result() {
        let io = Screens::default();
        merge_screen(&io, "已弃置数量：999", "已选择融合材料（0/100）");
        assert!(merge_task(1).run(&io).unwrap().contains("未达到启动门槛"));
        assert!(io.actions.borrow().is_empty());

        merge_screen(&io, "已弃置数量：1000", "已选择融合材料（99/100）");
        assert!(merge_task(1).run(&io).is_err());
        assert!(io.actions.borrow().is_empty());

        merge_screen(&io, "已弃置数量：1000", "已选择融合材料（0/100）");
        merge_screen(&io, "已弃置数量：1000", "已选择融合材料（100/100）");
        queue(
            &io,
            &["标准融合", "已弃置", "融合材料数量：100", "确认购买"],
        );
        assert!(merge_task(1).run(&io).is_err());
        assert_eq!(io.actions.borrow().len(), 2);
        let io = Screens::default();
        merge_screen(&io, "已弃置数量：1000", "已选择融合材料（0/100）");
        merge_screen(&io, "已弃置数量：1000", "已选择融合材料（100/100）");
        merge_confirmation(&io);
        io.frames
            .borrow_mut()
            .push_back((scene(&["结果不明"]), [false; 5]));
        assert!(merge_task(2).run(&io).unwrap_err().contains("结果待核对"));
        assert_eq!(io.actions.borrow().len(), 3);
    }

    #[test]
    fn merge_never_uses_an_unselected_filter_mixed_materials_or_high_quality_confirm() {
        for label in ["已弃置", "当前筛选：全部"] {
            let io = Screens::default();
            io.frames.borrow_mut().push_back((
                scene(&[
                    label,
                    "已弃置数量：1000",
                    "已选择融合材料（0/100）",
                    "数据融合次数：20",
                    "全选",
                    "标准融合",
                ]),
                [false; 5],
            ));
            assert!(merge_task(1).run(&io).is_err());
            assert!(io.actions.borrow().is_empty());
        }

        for (discarded, locked) in [
            ("已选弃置数量：99", "已选锁定数：0"),
            ("已选弃置数量：100", "已选锁定数：1"),
        ] {
            let io = Screens::default();
            merge_screen(&io, "已弃置数量：1000", "已选择融合材料（0/100）");
            io.frames.borrow_mut().push_back((
                scene(&[
                    "当前筛选：已弃置",
                    "已弃置数量：1000",
                    "已选择融合材料（100/100）",
                    discarded,
                    locked,
                    "数据融合次数：20",
                    "标准融合",
                ]),
                [false; 5],
            ));
            assert!(merge_task(1).run(&io).is_err());
            assert_eq!(io.actions.borrow().len(), 1);
        }

        let io = Screens::default();
        merge_screen(&io, "已弃置数量：1000", "已选择融合材料（0/100）");
        merge_screen(&io, "已弃置数量：1000", "已选择融合材料（100/100）");
        queue(
            &io,
            &[
                "提示",
                "消耗材料中包含品质较高的声骸，请确认是否继续？",
                "取消",
                "确认",
            ],
        );
        assert!(merge_task(1).run(&io).unwrap_err().contains("高品质声骸"));
        assert_eq!(io.actions.borrow().len(), 2);
    }

    #[test]
    fn screen_respects_first_crit_combined_crit_and_remaining_slots() {
        let rules = EnhanceRules {
            effective: configured_stats("暴击、暴击伤害、攻击百分比").unwrap(),
            minimum_effective: 3,
            double_crit: true,
            combined_crit: 138,
            first_crit: 69,
        };
        let rate = Stat {
            name: "暴击",
            tenths: 69,
        };
        let damage = Stat {
            name: "暴击伤害",
            tenths: 138,
        };
        let atk = Stat {
            name: "攻击百分比",
            tenths: 78,
        };
        assert_eq!(rules.screen(&[]), Screening::Continue);
        assert_eq!(
            rules.screen(&[rate.clone(), damage.clone(), atk.clone()]),
            Screening::Meets
        );
        let weak = Stat {
            name: "暴击伤害",
            tenths: 137,
        };
        assert_eq!(
            rules.screen(std::slice::from_ref(&weak)),
            Screening::Reject("首条暴击或暴击伤害低于设定")
        );
        assert_eq!(
            rules.screen(&[rate, weak, atk]),
            Screening::Reject("暴击与半额暴击伤害之和低于设定")
        );
        let bad = Stat {
            name: "生命",
            tenths: 100,
        };
        let bad_stats = vec![bad; 3];
        assert_eq!(
            rules.screen(&bad_stats),
            Screening::Reject("有效词条数量已无法满足设定")
        );
        assert_eq!(stat_value("+6.9%"), Some((69, true)));
        assert_eq!(stat_value("6.9"), None);
        assert_eq!(stat_value("7.2%%"), None);
    }

    #[test]
    fn enhance_reads_stable_known_costs_and_screens_the_observed_new_stage() {
        let io = Screens::default();
        queue(
            &io,
            &[
                "声骸强化",
                "当前声骸：临时选中声骸",
                "等级：+0",
                "当前声骸锁定状态：未锁定",
                "辅音属性",
                "阶段放入",
            ],
        );
        queue(
            &io,
            &[
                "声骸强化",
                "当前声骸：临时选中声骸",
                "等级：+0",
                "当前声骸锁定状态：未锁定",
                "辅音属性",
                "强化后等级：+5",
                "消耗材料：特级密音筒×2、贝币×400",
                "强化并调谐",
            ],
        );
        let result = [
            "声骸强化",
            "当前声骸：临时选中声骸",
            "等级：+5",
            "当前声骸锁定状态：未锁定",
            "辅音属性",
            "暴击+6.9%",
        ];
        queue(&io, &result);
        queue(&io, &result);
        assert!(enhance_task(3)
            .run(&io)
            .unwrap()
            .contains("已确认 1 阶，词条符合"));
        assert_eq!(io.actions.borrow().len(), 2);
    }

    #[test]
    fn enhance_never_commits_ambiguous_or_locked_targets() {
        let io = Screens::default();
        io.frames.borrow_mut().push_back((
            scene(&[
                "声骸强化",
                "当前声骸：A",
                "等级：+0",
                "当前声骸锁定状态：已锁定",
                "辅音属性",
                "阶段放入",
            ]),
            [false; 5],
        ));
        assert!(enhance_task(1).run(&io).is_err());
        assert!(io.actions.borrow().is_empty());

        queue(
            &io,
            &[
                "声骸强化",
                "当前声骸：A",
                "等级：+0",
                "当前声骸锁定状态：未锁定",
                "辅音属性",
                "阶段放入",
            ],
        );
        queue(
            &io,
            &[
                "声骸强化",
                "当前声骸：B",
                "等级：+0",
                "当前声骸锁定状态：未锁定",
                "辅音属性",
                "强化后等级：+5",
                "消耗材料：特级密音筒×2、贝币×400",
                "强化并调谐",
            ],
        );
        assert!(enhance_task(1).run(&io).is_err());
        assert_eq!(io.actions.borrow().len(), 1);
        // OCR 未拿到暴击数值时不能按 0 分筛掉该声骸。
        assert!(enhance_page(&scene(&[
            "声骸强化",
            "当前声骸：A",
            "等级：+5",
            "当前声骸锁定状态：未锁定",
            "辅音属性",
            "暴击"
        ]))
        .is_none());
    }

    #[test]
    fn reconstruct_requires_target_unlocked_count_and_matching_cost() {
        let io = Screens::default();
        let page = [
            "已选：2/10",
            "已选锁定数：0",
            "可对首条主音属性数据重构",
            "目标主音属性：暴击",
            "消耗：调频仪×2",
            "数据重构",
        ];
        io.frames.borrow_mut().push_back((scene(&page), [false; 5]));
        assert!(reconstruct_task(1).run(&io).is_err());
        assert!(io.actions.borrow().is_empty());

        queue(&io, &page);
        queue(&io, &["获得声骸", "暴击"]);
        assert!(reconstruct_task(2).run(&io).unwrap().contains("提交 2 个"));
        assert_eq!(io.actions.borrow().len(), 1);

        queue(&io, &page);
        io.frames
            .borrow_mut()
            .push_back((scene(&["获得声骸", "暴击伤害"]), [false; 5]));
        assert!(reconstruct_task(2)
            .run(&io)
            .unwrap_err()
            .contains("结果待核对"));
        assert_eq!(io.actions.borrow().len(), 2);
    }

    #[test]
    fn reconstruct_never_infers_cost_target_or_lock_state_from_unrelated_or_conflicting_text() {
        let good = [
            "已选：1/10",
            "已选锁定数：0",
            "主音属性数据重构",
            "目标主属性：暴击",
            "消耗：调频仪×1",
            "数据重构",
        ];
        for (index, replacement) in [
            (1, "未锁定"),
            (3, "暴击"),
            (4, "消耗：1"),
            (4, "消耗：1调频仪"),
            (4, "消耗：频整器×1"),
        ] {
            let mut page = good;
            page[index] = replacement;
            let io = Screens::default();
            io.frames.borrow_mut().push_back((scene(&page), [false; 5]));
            assert!(reconstruct_task(1).run(&io).is_err(), "{replacement}");
            assert!(io.actions.borrow().is_empty());
        }
        for conflict in [
            "目标主音属性：攻击",
            "已选锁定数：1",
            "消耗材料：",
            "已选：错误",
        ] {
            let mut page = good.to_vec();
            page.push(conflict);
            let io = Screens::default();
            io.frames.borrow_mut().push_back((scene(&page), [false; 5]));
            assert!(reconstruct_task(1).run(&io).is_err(), "{conflict}");
            assert!(io.actions.borrow().is_empty());
        }
    }
}
