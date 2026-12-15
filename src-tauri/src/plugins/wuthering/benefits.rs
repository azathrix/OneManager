use super::{compact, daily_page, same, world, Control, Line, Point};
use serde::Deserialize;

#[derive(Debug, Deserialize, PartialEq)]
#[serde(
    tag = "taskId",
    content = "params",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Benefits {
    ClaimMail {
        sample_interval_ms: u64,
        mail_subject: String,
    },
    ClaimMonthlyCard {
        sample_interval_ms: u64,
    },
    ClaimBattlePass {
        sample_interval_ms: u64,
    },
    UseDailyEchoBox {
        sample_interval_ms: u64,
        box_name: String,
    },
}

const UNKNOWN: &str = "无法连续确认页面、目标和状态，已停止。";
const AFTER_ACTION: &str = "输入已发送，未能核实结果。请在游戏内核对。";
const TOP: Region = Region(0.015, 0.96, 0.025, 0.26);
const PANEL: Region = Region(0.36, 0.97, 0.09, 0.87);
const FOOTER: Region = Region(0.38, 0.98, 0.70, 0.97);
const CENTRE: Region = Region(0.23, 0.77, 0.10, 0.86);
const CENTRE_FOOTER: Region = Region(0.27, 0.73, 0.65, 0.97);
const REWARD_PANEL: Region = Region(0.16, 0.96, 0.19, 0.95);
const ITEM_TITLE: Region = Region(0.58, 0.96, 0.10, 0.43);
const ITEM_LIST: Region = Region(0.06, 0.56, 0.19, 0.88);

#[derive(Clone, Copy)]
struct Region(f32, f32, f32, f32);

impl Region {
    fn contains(self, line: &Line) -> bool {
        let (half_width, half_height) = (line.width / 2.0, line.height / 2.0);
        (0.0..0.78).contains(&line.width)
            && line.width > 0.0
            && (0.0..0.085).contains(&line.height)
            && line.height > 0.0
            && line.x - half_width >= self.0
            && line.x + half_width <= self.1
            && line.y - half_height >= self.2
            && line.y + half_height <= self.3
    }
}

enum Status {
    Claimable(Point),
    Complete,
    Unavailable,
}

struct ClaimPage<'a> {
    titles: &'a [&'a str],
    scope: &'a [&'a str],
    scope_region: Region,
    action_region: Region,
    actions: &'a [&'a str],
    taken: &'a [&'a str],
    unavailable: &'a [&'a str],
    exact_scope: bool,
    require_active_card: bool,
}

impl Benefits {
    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::ClaimMail { .. } => "领取指定邮件附件",
            Self::ClaimMonthlyCard { .. } => "领取月卡奖励",
            Self::ClaimBattlePass { .. } => "领取先约电台奖励",
            Self::UseDailyEchoBox { .. } => "使用日常声骸箱",
        }
    }

    fn interval(&self) -> u64 {
        match self {
            Self::ClaimMail {
                sample_interval_ms, ..
            }
            | Self::ClaimMonthlyCard { sample_interval_ms }
            | Self::ClaimBattlePass { sample_interval_ms }
            | Self::UseDailyEchoBox {
                sample_interval_ms, ..
            } => *sample_interval_ms,
        }
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        if !(300..=3000).contains(&self.interval()) {
            return Err("两次识别间隔须为 300 至 3000 毫秒。".into());
        }
        let (name, label) = match self {
            Self::ClaimMail { mail_subject, .. } => (mail_subject, "邮件标题"),
            Self::UseDailyEchoBox { box_name, .. } => (box_name, "道具名称"),
            _ => return Ok(()),
        };
        if name.trim().is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control)
        {
            return Err(format!("{label}须为 1 至 80 字，且不能含控制字符。"));
        }
        if matches!(self, Self::UseDailyEchoBox { .. })
            && !(name.contains("声骸") && name.contains('箱'))
        {
            return Err("须填写含「声骸」和「箱」的目标道具全名。".into());
        }
        Ok(())
    }

    pub(super) fn run(&self, io: &impl Control) -> Result<String, String> {
        self.validate()?;
        let ms = self.interval();
        let identity;
        let spec = match self {
            Self::ClaimMail { mail_subject, .. } => ClaimPage {
                titles: &["邮件"],
                scope: {
                    identity = [mail_subject.trim()];
                    &identity
                },
                scope_region: Region(0.39, 0.97, 0.10, 0.44),
                action_region: FOOTER,
                actions: &["领取附件"],
                taken: &["附件已领取", "已领取"],
                unavailable: &["无附件"],
                exact_scope: true,
                require_active_card: false,
            },
            Self::ClaimMonthlyCard { .. } => ClaimPage {
                titles: &["月相观测卡", "月相观测卡奖励"],
                scope: &["今日奖励", "每日奖励", "今日月相观测卡奖励"],
                scope_region: CENTRE,
                action_region: CENTRE_FOOTER,
                actions: &["领取今日奖励", "领取每日奖励", "领取奖励", "领取"],
                taken: &["今日已领取", "今日奖励已领取", "已领取"],
                unavailable: &["今日暂无可领取奖励"],
                exact_scope: false,
                require_active_card: true,
            },
            Self::ClaimBattlePass { .. } => ClaimPage {
                titles: &["先约电台"],
                scope: &["基础奖励", "免费奖励", "基础电台"],
                scope_region: REWARD_PANEL,
                action_region: FOOTER,
                actions: &["领取基础奖励", "领取免费奖励"],
                taken: &["基础奖励已领取", "免费奖励已领取", "暂无可领取的基础奖励"],
                unavailable: &["基础奖励未达成", "免费奖励未达成"],
                exact_scope: false,
                require_active_card: false,
            },
            Self::UseDailyEchoBox { box_name, .. } => return use_echo_box(io, ms, box_name.trim()),
        };
        claim(io, ms, self.name(), &spec)
    }
}

fn unsafe_screen(lines: &[Line]) -> bool {
    lines.is_empty()
        || lines.iter().any(|line| {
            let label = compact(line);
            matches!(
                label.as_str(),
                "确定" | "确认" | "取消" | "同意" | "操作提示" | "系统提示" | "提示"
            ) || [
                "是否确认",
                "确认领取",
                "确认使用",
                "是否使用",
                "购买",
                "开通",
                "充值",
                "续费",
                "付费",
                "兑换",
                "补充结晶",
                "是否消耗",
                "将消耗",
                "消耗星声",
                "需消耗",
                "选择数量",
                "全部使用",
                "购买等级",
            ]
            .iter()
            .any(|phrase| label.contains(phrase))
        })
}

fn pair(io: &impl Control, ms: u64) -> Result<[Vec<Line>; 2], String> {
    let first = io.read(false)?;
    if unsafe_screen(&first) {
        return Err("检测到支付、确认弹窗或无法识别的画面，已停止。".into());
    }
    io.wait(ms)?;
    let second = io.read(false)?;
    if unsafe_screen(&second) {
        return Err("检测到支付、确认弹窗或无法识别的画面，已停止。".into());
    }
    Ok([first, second])
}

fn unique(lines: &[Line], region: Region, matches: impl Fn(&Line) -> bool) -> Option<&Line> {
    let mut hits = lines
        .iter()
        .filter(|line| region.contains(line) && matches(line));
    let first = hits.next()?;
    hits.next().is_none().then_some(first)
}

fn stable_line<'a>(
    screens: &'a [Vec<Line>; 2],
    region: Region,
    labels: &[&str],
    exact: bool,
) -> Option<&'a Line> {
    let [first, second] = screens;
    let text = |line: &Line| {
        if exact {
            line.text.trim().to_owned()
        } else {
            compact(line)
        }
    };
    let matches = |line: &Line| labels.contains(&text(line).as_str());
    let a = unique(first, region, matches)?;
    let b = unique(second, region, matches)?;
    (text(a) == text(b) && same((a.x, a.y), (b.x, b.y))).then_some(b)
}

fn stable(screens: &[Vec<Line>; 2], region: Region, labels: &[&str], exact: bool) -> Option<Point> {
    stable_line(screens, region, labels, exact).map(|line| (line.x, line.y))
}

fn claim_state(screens: &[Vec<Line>; 2], spec: &ClaimPage<'_>) -> Result<Status, String> {
    stable(screens, TOP, spec.titles, false).ok_or(UNKNOWN)?;
    stable(screens, spec.scope_region, spec.scope, spec.exact_scope).ok_or(UNKNOWN)?;
    let labels = [spec.actions, spec.taken, spec.unavailable].concat();
    let selected = stable_line(screens, spec.action_region, &labels, false).ok_or(UNKNOWN)?;
    let label = compact(selected);
    if spec.taken.contains(&label.as_str()) {
        return Ok(Status::Complete);
    }
    if spec.unavailable.contains(&label.as_str()) {
        return Ok(Status::Unavailable);
    }
    if spec.require_active_card {
        stable(
            screens,
            CENTRE,
            &["生效中", "月相观测卡生效中", "权益生效中"],
            false,
        )
        .ok_or("未识别到已生效的月卡，未点击领取。")?;
    }
    Ok(Status::Claimable((selected.x, selected.y)))
}

fn result_pair(io: &impl Control, ms: u64) -> Result<[Vec<Line>; 2], String> {
    io.wait(1_100).map_err(|e| format!("{AFTER_ACTION}{e}"))?;
    pair(io, ms).map_err(|e| format!("{AFTER_ACTION}{e}"))
}

fn claim(io: &impl Control, ms: u64, name: &str, spec: &ClaimPage<'_>) -> Result<String, String> {
    let screens = pair(io, ms)?;
    match claim_state(&screens, spec)? {
        Status::Complete => return Ok(format!("{name} · 已领取")),
        Status::Unavailable => return Ok(format!("{name} · 当前无可领取项")),
        Status::Claimable(point) => {
            io.progress(&format!("{name} · 已核对领取按钮"));
            io.click(point).map_err(|e| format!("{AFTER_ACTION}{e}"))?;
        }
    }
    let result = result_pair(io, ms)?;
    if matches!(claim_state(&result, spec), Ok(Status::Complete)) {
        return Ok(format!("{name} · 已核实领取成功"));
    }
    Err(AFTER_ACTION.into())
}

fn use_echo_box(io: &impl Control, ms: u64, box_name: &str) -> Result<String, String> {
    let daily = pair(io, ms)?;
    if !daily.iter().all(|view| daily_page(view)) {
        return Err("请先打开活跃度页，显示获得声骸的日常任务。".into());
    }
    let row = stable(
        &daily,
        Region(0.20, 0.75, 0.17, 0.81),
        &[
            "获得1个声骸",
            "获得一个声骸",
            "获得任意1个声骸",
            "吸收1个声骸",
        ],
        false,
    )
    .ok_or("无法确认获得声骸的日常任务，未使用道具。")?;
    let progress = Region(0.45, 0.97, row.1 - 0.031, row.1 + 0.031);
    let status = stable_line(&daily, progress, &["已完成", "已领取", "1/1", "0/1"], false)
        .ok_or("未能核实声骸日常进度，未使用道具。")?;
    if compact(status) != "0/1" {
        return Ok("使用日常声骸箱 · 获得声骸的任务已完成".into());
    }

    io.key(0x1B)?;
    io.wait(900)?;
    let main = pair(io, ms)?;
    if !main.iter().all(|view| world(view) && !daily_page(view)) {
        return Err("无法确认退出指南后的大世界画面，未打开背包。".into());
    }
    io.key(0x42)?;
    io.wait(900)?;
    let mut bag = pair(io, ms)?;
    stable(&bag, TOP, &["背包"], false).ok_or("无法确认背包已打开。")?;

    if stable(&bag, ITEM_TITLE, &[box_name], true).is_none() {
        let target = stable(&bag, ITEM_LIST, &[box_name], true)
            .ok_or("未找到唯一的目标道具，未使用道具。")?;
        io.click(target)?;
        io.wait(700)?;
        bag = pair(io, ms)?;
        stable(&bag, TOP, &["背包"], false).ok_or(UNKNOWN)?;
        stable(&bag, ITEM_TITLE, &[box_name], true).ok_or("未核实所选道具，未使用道具。")?;
    }
    if !single_unit(&bag, PANEL, &["持有数量", "拥有数量"]) {
        return Err("未核实目标道具库存恰好为 1，未使用道具。".into());
    }
    if !single_unit(&bag, FOOTER, &["使用数量"]) {
        return Err("未核实操作只使用 1 个道具，未点击使用。".into());
    }
    let target = stable(&bag, FOOTER, &["使用", "使用1个", "使用一个"], false).ok_or(UNKNOWN)?;
    let expected = format!("已使用{box_name}×1");
    if bag
        .iter()
        .any(|screen| screen.iter().any(|line| line.text.trim() == expected))
    {
        return Err("画面仍有旧的道具使用提示，未使用道具。".into());
    }

    io.progress("使用日常声骸箱 · 已核对道具名、库存和数量");
    io.click(target).map_err(|e| format!("{AFTER_ACTION}{e}"))?;
    let result = result_pair(io, ms)?;
    if stable(&result, TOP, &["背包"], false).is_some()
        && stable(&result, PANEL, &[&expected], true).is_some()
    {
        Ok("使用日常声骸箱 · 已核实使用 1 个".into())
    } else {
        Err(AFTER_ACTION.into())
    }
}

fn single_unit(screens: &[Vec<Line>; 2], region: Region, captions: &[&str]) -> bool {
    let caption = |line: &Line| {
        let label = compact(line);
        captions.iter().any(|text| label.starts_with(text))
    };
    let [first, second] = screens;
    unique(first, region, caption)
        .zip(unique(second, region, caption))
        .is_some_and(|(a, b)| {
            let label = compact(b);
            same((a.x, a.y), (b.x, b.y))
                && compact(a) == label
                && captions.iter().any(|text| {
                    label
                        .strip_prefix(text)
                        .is_some_and(|n| n.trim_start_matches([':', '：']) == "1")
                })
        })
}

#[cfg(test)]
#[path = "benefits_tests.rs"]
mod tests;
