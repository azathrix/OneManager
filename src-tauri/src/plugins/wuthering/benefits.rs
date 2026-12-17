use super::{
    assist::play_hud,
    compact,
    daily::{self, ReadyPage},
    daily_page, same, world, Control, Line, Point,
};
use crate::scheduler::StepStatus;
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
    ClaimAllMail {
        sample_interval_ms: u64,
    },
    ClaimMail {
        sample_interval_ms: u64,
        mail_subject: String,
    },
    ClaimMonthlyCard {
        #[serde(default)]
        card_start_hour: u8,
        #[serde(default)]
        card_end_hour: u8,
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
const AFTER_ACTION: &str = "输入可能已发送，未能核实结果。请在游戏内核对。";
const TOP: Region = Region(0.015, 0.96, 0.025, 0.26);
const PANEL: Region = Region(0.36, 0.97, 0.09, 0.87);
const FOOTER: Region = Region(0.38, 0.98, 0.70, 0.97);
const CENTRE: Region = Region(0.23, 0.77, 0.10, 0.86);
const CENTRE_FOOTER: Region = Region(0.27, 0.73, 0.65, 0.97);
const RECEIPT_TITLE: Region = Region(0.25, 0.75, 0.10, 0.57);
const RECEIPT_TITLES: &[&str] = &["获得奖励", "获得道具", "获得物品", "领取成功"];
const RECEIPT_DISMISS: &[&str] = &[
    "点击任意位置关闭",
    "点击任意位置返回",
    "点击空白处关闭",
    "点击空白处返回",
];
const REWARD_PANEL: Region = Region(0.16, 0.96, 0.19, 0.95);
const ITEM_TITLE: Region = Region(0.58, 0.96, 0.10, 0.43);
const ITEM_LIST: Region = Region(0.06, 0.56, 0.19, 0.88);
const MENU_TITLE: Region = Region(0.02, 0.44, 0.02, 0.23);
const MENU_CONTENTS: Region = Region(0.01, 0.99, 0.23, 0.99);
const MAIL_LIST: Region = Region(0.04, 0.39, 0.18, 0.89);
type Frames = [Vec<Line>; 2];
type Outcome = Result<(StepStatus, String), Failure>;

enum Failure {
    Failed(String),
    Unknown(String),
}

impl From<String> for Failure {
    fn from(reason: String) -> Self {
        Self::Failed(reason)
    }
}

impl From<&str> for Failure {
    fn from(reason: &str) -> Self {
        Self::Failed(reason.into())
    }
}

fn after_action(reason: String) -> Failure {
    Failure::Unknown(format!("{AFTER_ACTION}{reason}"))
}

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
    entry: &'a [&'a str],
    rewards_tab: &'a [&'a str],
    scope: &'a [&'a str],
    scope_region: Region,
    action_region: Region,
    actions: &'a [&'a str],
    taken: &'a [&'a str],
    unavailable: &'a [&'a str],
    exact_scope: bool,
    require_active_card: bool,
}

const MAIL: ClaimPage<'static> = ClaimPage {
    titles: &["邮件"],
    entry: &["邮件", "邮箱"],
    rewards_tab: &[],
    scope: &[],
    scope_region: Region(0.39, 0.97, 0.10, 0.44),
    action_region: FOOTER,
    actions: &["领取附件"],
    taken: &["附件已领取", "已领取"],
    unavailable: &["无附件"],
    exact_scope: true,
    require_active_card: false,
};
// 批量入口独立于按标题匹配的邮件，限定列表工具栏和批量回执。
const ALL_MAIL: ClaimPage<'static> = ClaimPage {
    scope: &["全部邮件", "邮件列表", "删除已读", "删除已读邮件"],
    scope_region: Region(0.01, 0.54, 0.03, 0.99),
    action_region: Region(0.01, 0.97, 0.76, 0.99),
    actions: &["一键领取", "全部领取", "领取全部附件"],
    taken: &["全部已领取", "已全部领取", "附件已全部领取"],
    unavailable: &["暂无可领取附件", "没有可领取的附件"],
    exact_scope: false,
    ..MAIL
};
const CARD: ClaimPage<'static> = ClaimPage {
    titles: &["月相观测卡", "月相观测卡奖励"],
    entry: &["月相观测卡", "月相观测卡奖励"],
    rewards_tab: &[],
    scope: &["今日奖励", "每日奖励", "今日月相观测卡奖励"],
    scope_region: CENTRE,
    action_region: CENTRE_FOOTER,
    actions: &["领取今日奖励", "领取每日奖励", "领取奖励", "领取"],
    taken: &["今日已领取", "今日奖励已领取", "已领取"],
    unavailable: &["今日暂无可领取奖励"],
    exact_scope: false,
    require_active_card: true,
};
const PASS: ClaimPage<'static> = ClaimPage {
    titles: &["先约电台"],
    entry: &["先约电台"],
    rewards_tab: &["电台奖励", "奖励"],
    scope: &["基础奖励", "免费奖励", "基础电台"],
    scope_region: REWARD_PANEL,
    action_region: FOOTER,
    actions: &["领取基础奖励", "领取免费奖励"],
    taken: &["基础奖励已领取", "免费奖励已领取"],
    unavailable: &["基础奖励未达成", "免费奖励未达成", "暂无可领取的基础奖励"],
    exact_scope: false,
    require_active_card: false,
};

fn within_hours(hour: u8, start: u8, end: u8) -> bool {
    if start == end {
        true
    } else if start < end {
        (start..end).contains(&hour)
    } else {
        hour >= start || hour < end
    }
}

#[test]
fn card_hours_support_overnight_and_all_day() {
    assert!(within_hours(2, 22, 4));
    assert!(!within_hours(4, 22, 4));
    assert!(within_hours(23, 22, 4));
    assert!(within_hours(12, 0, 0));
    assert!(!within_hours(21, 6, 12));
}

impl Benefits {
    pub(super) fn can_start_from(&self, screens: &Frames) -> bool {
        match self {
            Self::ClaimMail { .. } | Self::ClaimAllMail { .. } => {
                terminal(screens) || claim_title(screens, &MAIL)
            }
            Self::ClaimBattlePass { .. } => terminal(screens) || claim_title(screens, &PASS),
            Self::ClaimMonthlyCard { .. } | Self::UseDailyEchoBox { .. } => false,
        }
    }

    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::ClaimMail { .. } => "领取指定邮件附件",
            Self::ClaimAllMail { .. } => "领取全部邮件附件",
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
            | Self::ClaimAllMail { sample_interval_ms }
            | Self::ClaimMonthlyCard {
                sample_interval_ms, ..
            }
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
        if let Self::ClaimMonthlyCard {
            card_start_hour,
            card_end_hour,
            ..
        } = self
        {
            if *card_start_hour > 23 || *card_end_hour > 23 {
                return Err("月卡时段应为 0 到 23 点".into());
            }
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
        let (status, text) = self.outcome(io);
        match status {
            StepStatus::Success | StepStatus::Skipped => Ok(text),
            _ => Err(text),
        }
    }

    pub(super) fn outcome(&self, io: &impl Control) -> (StepStatus, String) {
        match self.execute(io) {
            Ok(result) => result,
            Err(Failure::Failed(reason)) => (StepStatus::Failed, reason),
            Err(Failure::Unknown(reason)) => (StepStatus::Unknown, reason),
        }
    }

    fn execute(&self, io: &impl Control) -> Outcome {
        self.validate()?;
        let ms = self.interval();
        let identity;
        let spec = match self {
            Self::ClaimAllMail { .. } => ALL_MAIL,
            Self::ClaimMail { mail_subject, .. } => ClaimPage {
                scope: {
                    identity = [mail_subject.trim()];
                    &identity
                },
                ..MAIL
            },
            Self::ClaimMonthlyCard {
                card_start_hour,
                card_end_hour,
                ..
            } => {
                use chrono::Timelike;
                if !within_hours(
                    chrono::Local::now().hour() as u8,
                    *card_start_hour,
                    *card_end_hour,
                ) {
                    return Ok((StepStatus::Skipped, "当前不在月卡领取时段。".into()));
                }
                CARD
            }
            Self::ClaimBattlePass { .. } => PASS,
            Self::UseDailyEchoBox { box_name, .. } => return use_echo_box(io, ms, box_name.trim()),
        };
        claim(io, ms, self.name(), &spec)
    }
}

fn unsafe_screen(lines: &[Line]) -> bool {
    lines.iter().any(|line| {
        let label = compact(line);
        matches!(
            label.as_str(),
            "确定" | "确认" | "取消" | "同意" | "操作提示" | "系统提示" | "提示"
        ) || (CENTRE.contains(line) && (label.starts_with("是否") || label.starts_with("确定要")))
            || [
                "是否确认",
                "确认领取",
                "确认使用",
                "是否使用",
                "购买",
                "开通",
                "支付",
                "交易",
                "充值",
                "续费",
                "付费",
                "兑换",
                "补充结晶",
                "是否消耗",
                "将消耗",
                "消耗星声",
                "需消耗",
                "需要消耗",
                "扣除",
                "花费",
                "选择数量",
                "全部使用",
                "购买等级",
            ]
            .iter()
            .any(|phrase| label.contains(phrase))
    })
}

fn readable(lines: &[Line]) -> bool {
    !lines.is_empty() && !reward_overlay(lines)
}

pub(super) fn reward_overlay(lines: &[Line]) -> bool {
    lines.iter().any(|l| {
        let label = compact(l);
        (CENTRE.contains(l) && (RECEIPT_TITLES.contains(&label.as_str()) || label == "奖励预览"))
            || (CENTRE_FOOTER.contains(l) && RECEIPT_DISMISS.contains(&label.as_str()))
    })
}

fn pair(io: &impl Control, ms: u64) -> Result<Frames, String> {
    let first = io.read(false)?;
    if !readable(&first) || unsafe_screen(&first) {
        return Err("检测到支付、确认弹窗或无法识别的画面，已停止。".into());
    }
    io.wait(ms)?;
    let second = io.read(false)?;
    if !readable(&second) || unsafe_screen(&second) {
        return Err("检测到支付、确认弹窗或无法识别的画面，已停止。".into());
    }
    Ok([first, second])
}

fn wait_for(
    io: &impl Control,
    ms: u64,
    delay: u64,
    confirmed: impl Fn(&Frames) -> bool,
) -> Result<Frames, String> {
    wait_for_screen(io, ms, delay, |pair| {
        pair.iter().all(|lines| readable(lines)) && confirmed(pair)
    })
}

fn wait_for_screen(
    io: &impl Control,
    ms: u64,
    delay: u64,
    confirmed: impl Fn(&Frames) -> bool,
) -> Result<Frames, String> {
    io.wait(delay)?;
    let mut first = io.read(false)?;
    for _ in 0..5 {
        if unsafe_screen(&first) {
            return Err("识别到支付或确认弹窗，已停止。".into());
        }
        io.wait(ms)?;
        let second = io.read(false)?;
        if unsafe_screen(&second) {
            return Err("识别到支付或确认弹窗，已停止。".into());
        }
        let pair = [first, second];
        if confirmed(&pair) {
            return Ok(pair);
        }
        [_, first] = pair;
    }
    Err(UNKNOWN.into())
}

fn unique(lines: &[Line], region: Region, matches: impl Fn(&Line) -> bool) -> Option<&Line> {
    let mut hits = lines
        .iter()
        .filter(|line| region.contains(line) && matches(line));
    let first = hits.next()?;
    hits.next().is_none().then_some(first)
}

fn stable_line<'a>(
    [first, second]: [&'a [Line]; 2],
    region: Region,
    labels: &[&str],
    exact: bool,
) -> Option<&'a Line> {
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

fn stable(screens: &Frames, region: Region, labels: &[&str], exact: bool) -> Option<Point> {
    stable_line(screens.each_ref().map(Vec::as_slice), region, labels, exact)
        .map(|line| (line.x, line.y))
}

pub(super) fn receipt_dismiss(screens: [&[Line]; 2]) -> Option<Point> {
    if screens.iter().any(|lines| {
        unsafe_screen(lines)
            || lines.iter().any(|line| {
                let label = compact(line);
                ["奖励预览", "未获得", "未领取成功", "领取失败"]
                    .iter()
                    .any(|phrase| label.contains(phrase))
            })
    }) {
        return None;
    }
    stable_line(screens, RECEIPT_TITLE, RECEIPT_TITLES, false)?;
    stable_line(screens, CENTRE_FOOTER, RECEIPT_DISMISS, false).map(|line| (line.x, line.y))
}

fn terminal_screen(lines: &[Line]) -> bool {
    unique(lines, MENU_TITLE, |l| {
        matches!(compact(l).as_str(), "终端" | "菜单")
    })
    .is_some()
        && ["设置", "退出游戏"]
            .into_iter()
            .any(|text| unique(lines, MENU_CONTENTS, |l| compact(l) == text).is_some())
}

fn terminal(screens: &Frames) -> bool {
    screens
        .iter()
        .all(|screen| terminal_screen(screen) && !play_hud(screen))
        && stable(screens, MENU_TITLE, &["终端", "菜单"], false).is_some()
}

fn claim_title(screens: &Frames, spec: &ClaimPage<'_>) -> bool {
    !screens
        .iter()
        .any(|screen| terminal_screen(screen) || play_hud(screen))
        && stable(screens, TOP, spec.titles, false).is_some()
}

fn claim_scope(screens: &Frames, spec: &ClaimPage<'_>) -> bool {
    stable(screens, spec.scope_region, spec.scope, spec.exact_scope).is_some()
        && (!spec.exact_scope
            || screens.iter().all(|lines| {
                lines
                    .iter()
                    .filter(|l| MAIL_LIST.contains(l) && spec.scope.contains(&l.text.trim()))
                    .count()
                    <= 1
            }))
}

fn claim_state(screens: &Frames, spec: &ClaimPage<'_>) -> Result<Status, String> {
    if !claim_title(screens, spec) || !claim_scope(screens, spec) {
        return Err(UNKNOWN.into());
    }
    let labels = [spec.actions, spec.taken, spec.unavailable].concat();
    let selected = stable_line(
        screens.each_ref().map(Vec::as_slice),
        spec.action_region,
        &labels,
        false,
    )
    .ok_or(UNKNOWN)?;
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

pub(super) fn can_close(lines: &[Line]) -> bool {
    if !readable(lines) || unsafe_screen(lines) || play_hud(lines) {
        return false;
    }
    if terminal_screen(lines) {
        return true;
    }
    if unique(lines, TOP, |l| compact(l) == "背包").is_some() {
        return unique(lines, PANEL, |l| {
            compact(l)
                .strip_prefix("已使用")
                .and_then(|label| label.strip_suffix("×1"))
                .is_some_and(|item| item.contains("声骸") && item.contains('箱'))
        })
        .is_some();
    }
    [MAIL, ALL_MAIL, CARD, PASS].into_iter().any(|spec| {
        unique(lines, TOP, |l| spec.titles.contains(&compact(l).as_str())).is_some()
            && (spec.exact_scope
                || unique(lines, spec.scope_region, |l| {
                    spec.scope.contains(&compact(l).as_str())
                })
                .is_some())
            && unique(lines, spec.action_region, |l| {
                let label = compact(l);
                [spec.actions, spec.taken, spec.unavailable]
                    .iter()
                    .any(|status| status.contains(&label.as_str()))
            })
            .is_some_and(|l| !spec.actions.contains(&compact(l).as_str()))
    })
}

fn navigation_target(screens: &Frames, spec: &ClaimPage<'_>) -> Option<Point> {
    if spec.exact_scope {
        return stable(screens, MAIL_LIST, spec.scope, true);
    }
    stable(screens, TOP, spec.rewards_tab, false)
}

fn open_claim(io: &impl Control, ms: u64, spec: &ClaimPage<'_>) -> Result<Frames, Failure> {
    let mut screens = pair(io, ms)?;
    if ready(&screens) == Some(ReadyPage::Guide) {
        io.preflight()?;
        io.key(0x1b).map_err(after_action)?;
        screens = wait_for(io, ms, 900, |pair| ready(pair) == Some(ReadyPage::World))
            .map_err(|e| Failure::Unknown(format!("未核实退出指南后的大世界。{e}")))?;
    }
    if ready(&screens) == Some(ReadyPage::World) {
        io.preflight()?;
        io.key(0x1b).map_err(after_action)?;
        screens = wait_for(io, ms, 900, terminal)
            .map_err(|e| Failure::Unknown(format!("未核实终端已打开。{e}")))?;
    }
    if terminal(&screens) {
        let point = stable(&screens, MENU_CONTENTS, spec.entry, false)
            .ok_or("终端没有唯一可确认的目标入口。")?;
        io.preflight()?;
        io.click(point).map_err(after_action)?;
        screens = wait_for(io, ms, 900, |pair| {
            claim_title(pair, spec)
                && (claim_state(pair, spec).is_ok()
                    || (!claim_scope(pair, spec) && navigation_target(pair, spec).is_some()))
        })
        .map_err(|e| Failure::Unknown(format!("未核实奖励页面已打开。{e}")))?;
    }
    if claim_title(&screens, spec) && !claim_scope(&screens, spec) {
        let point = navigation_target(&screens, spec).ok_or(UNKNOWN)?;
        io.preflight()?;
        io.click(point).map_err(after_action)?;
        screens = wait_for(io, ms, 700, |pair| claim_state(pair, spec).is_ok())
            .map_err(|e| Failure::Unknown(format!("未核实选中的邮件或奖励页。{e}")))?;
    }
    Ok(screens)
}

fn ready(screens: &Frames) -> Option<ReadyPage> {
    if screens.iter().any(|lines| {
        terminal_screen(lines)
            || lines.iter().any(|line| {
                TOP.contains(line)
                    && matches!(
                        compact(line).as_str(),
                        "邮件" | "背包" | "月相观测卡" | "月相观测卡奖励" | "先约电台"
                    )
            })
    }) {
        return None;
    }
    daily::confirmed_ready(&screens[0], &screens[1])
}

fn result_pair(
    io: &impl Control,
    ms: u64,
    confirmed: impl Fn(&Frames) -> bool,
) -> Result<Frames, Failure> {
    wait_for(io, ms, 1100, confirmed).map_err(after_action)
}

fn claim(io: &impl Control, ms: u64, name: &str, spec: &ClaimPage<'_>) -> Outcome {
    let screens = open_claim(io, ms, spec)?;
    let (status, text) = match claim_state(&screens, spec)? {
        Status::Complete => (StepStatus::Skipped, format!("{name} · 已领取")),
        Status::Unavailable => (StepStatus::Skipped, format!("{name} · 当前无可领取项")),
        Status::Claimable(point) => {
            io.progress(&format!("{name} · 已核对领取按钮"));
            io.preflight()?;
            io.click(point).map_err(after_action)?;

            let complete = |pair: &Frames| {
                pair.iter().all(|lines| readable(lines))
                    && matches!(claim_state(pair, spec), Ok(Status::Complete))
            };
            let screens = wait_for_screen(io, ms, 1100, |pair| {
                complete(pair) || receipt_dismiss(pair.each_ref().map(Vec::as_slice)).is_some()
            })
            .map_err(after_action)?;
            if !complete(&screens) {
                let close = receipt_dismiss(screens.each_ref().map(Vec::as_slice))
                    .ok_or_else(|| after_action(UNKNOWN.into()))?;
                io.preflight().map_err(after_action)?;
                io.click(close).map_err(after_action)?;
                result_pair(io, ms, complete)?;
            }
            (StepStatus::Success, format!("{name} · 已核实领取成功"))
        }
    };

    let return_error = |e| Failure::Unknown(format!("{text} · 未核实返回可继续页面。{e}"));
    io.preflight().map_err(return_error)?;
    io.key(0x1b).map_err(return_error)?;
    let screens = wait_for(io, ms, 900, |pair| ready(pair).is_some() || terminal(pair))
        .map_err(return_error)?;
    if terminal(&screens) {
        io.preflight().map_err(return_error)?;
        io.key(0x1b).map_err(return_error)?;
        wait_for(io, ms, 900, |pair| ready(pair).is_some()).map_err(return_error)?;
    }
    Ok((status, text))
}

fn use_echo_box(io: &impl Control, ms: u64, box_name: &str) -> Outcome {
    let ((a, _), (b, _)) = daily::open_outcome(io, ms, true).map_err(|(reason, unknown)| {
        if unknown {
            Failure::Unknown(reason)
        } else {
            Failure::Failed(reason)
        }
    })?;
    let daily = [a, b];
    if daily
        .iter()
        .any(|lines| !readable(lines) || unsafe_screen(lines))
    {
        return Err("识别到支付或确认弹窗，未使用道具。".into());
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
    let status = stable_line(
        daily.each_ref().map(Vec::as_slice),
        progress,
        &["已完成", "已领取", "1/1", "0/1"],
        false,
    )
    .ok_or("未能核实声骸日常进度，未使用道具。")?;
    if compact(status) != "0/1" {
        return Ok((
            StepStatus::Skipped,
            "使用日常声骸箱 · 获得声骸的任务已完成".into(),
        ));
    }

    io.preflight()?;
    io.key(0x1B).map_err(after_action)?;
    wait_for(io, ms, 900, |pair| {
        pair.iter()
            .all(|view| world(view) && !daily_page(view) && !terminal_screen(view))
    })
    .map_err(|e| Failure::Unknown(format!("无法确认退出指南后的大世界画面，未打开背包。{e}")))?;
    io.preflight()?;
    io.key(0x42).map_err(after_action)?;
    let mut bag = wait_for(io, ms, 900, |pair| {
        stable(pair, TOP, &["背包"], false).is_some()
            && (stable(pair, ITEM_TITLE, &[box_name], true).is_some()
                || stable(pair, ITEM_LIST, &[box_name], true).is_some())
    })
    .map_err(|e| Failure::Unknown(format!("无法核实背包中的目标道具。{e}")))?;

    if stable(&bag, ITEM_TITLE, &[box_name], true).is_none() {
        let target = stable(&bag, ITEM_LIST, &[box_name], true)
            .ok_or("未找到唯一的目标道具，未使用道具。")?;
        io.preflight()?;
        io.click(target).map_err(after_action)?;
        bag = wait_for(io, ms, 700, |pair| {
            stable(pair, TOP, &["背包"], false).is_some()
                && stable(pair, ITEM_TITLE, &[box_name], true).is_some()
        })
        .map_err(|e| Failure::Unknown(format!("未核实所选道具，未使用道具。{e}")))?;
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
    io.preflight()?;
    io.click(target).map_err(after_action)?;
    result_pair(io, ms, |pair| {
        stable(pair, TOP, &["背包"], false).is_some()
            && stable(pair, PANEL, &[&expected], true).is_some()
    })?;
    Ok((
        StepStatus::Success,
        "使用日常声骸箱 · 已核实使用 1 个".into(),
    ))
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
