use super::{compact, has, same, world, Control, Line, Point};
use crate::scheduler::StepStatus;
use serde::Deserialize;
use std::time::{Duration, Instant};

pub(super) mod combat;
mod single_login;

const ASSIST_HEARTBEAT: Duration = Duration::from_secs(60);

pub(super) fn prepare_login(io: &impl Control, starting: bool) -> Result<(), String> {
    single_login::prepare(io, starting)
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(
    tag = "taskId",
    content = "params",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Assist {
    AutoLogin {
        duration_seconds: u64,
        sample_interval_ms: u64,
    },
    SkipDialog {
        duration_seconds: u64,
        sample_interval_ms: u64,
    },
    FastTravel {
        duration_seconds: u64,
        sample_interval_ms: u64,
        destination: String,
    },
    AutoPickup {
        duration_seconds: u64,
        sample_interval_ms: u64,
        pick_up_echoes: bool,
        allow_list: String,
        block_list: String,
    },
    AutoCombat {
        duration_seconds: u64,
        sample_interval_ms: u64,
        use_resonance_skill: bool,
        use_liberation: bool,
        #[serde(default)]
        use_echo_skill: bool,
        #[serde(default)]
        rotate_team: bool,
        #[serde(default)]
        heavy_attack_ms: u64,
        #[serde(default)]
        team_characters: String,
        #[serde(default)]
        use_profiles: bool,
        #[serde(default)]
        auto_target: bool,
        #[serde(default)]
        healer_slot: u8,
        #[serde(default = "default_heal_percent")]
        heal_below_percent: u8,
        #[serde(default)]
        rotation: Vec<combat::RotationStep>,
    },
    ResetMouse {
        duration_seconds: u64,
        sample_interval_ms: u64,
    },
    #[serde(rename = "continuous-assist")]
    Combined {
        duration_seconds: u64,
        sample_interval_ms: u64,
        auto_login: bool,
        skip_dialog: bool,
        fast_travel: bool,
        auto_pickup: bool,
        auto_combat: bool,
        reset_mouse: bool,
        destination: String,
        pick_up_echoes: bool,
        allow_list: String,
        block_list: String,
        use_resonance_skill: bool,
        use_liberation: bool,
        #[serde(default)]
        use_echo_skill: bool,
        #[serde(default)]
        rotate_team: bool,
        #[serde(default)]
        heavy_attack_ms: u64,
        #[serde(default)]
        team_characters: String,
        #[serde(default)]
        use_profiles: bool,
        #[serde(default)]
        auto_target: bool,
        #[serde(default)]
        healer_slot: u8,
        #[serde(default = "default_heal_percent")]
        heal_below_percent: u8,
        #[serde(default)]
        rotation: Vec<combat::RotationStep>,
    },
}

#[derive(Default)]
struct Options<'a> {
    login: bool,
    dialog: bool,
    travel: Option<&'a str>,
    pickup: Option<Pickup<'a>>,
    mouse: bool,
}

#[derive(Clone, Copy)]
struct Pickup<'a> {
    echoes: bool,
    allow: &'a str,
    block: &'a str,
}

fn default_heal_percent() -> u8 {
    40
}

impl Assist {
    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::AutoLogin { .. } => "自动登录",
            Self::SkipDialog { .. } => "跳过对话",
            Self::FastTravel { .. } => "快速旅行",
            Self::AutoPickup { .. } => "自动拾取",
            Self::AutoCombat { .. } => "自动战斗",
            Self::ResetMouse { .. } => "鼠标复位",
            Self::Combined { .. } => "持续辅助",
        }
    }

    fn timing(&self) -> (u64, u64) {
        match *self {
            Self::AutoLogin {
                duration_seconds,
                sample_interval_ms,
            }
            | Self::SkipDialog {
                duration_seconds,
                sample_interval_ms,
            }
            | Self::FastTravel {
                duration_seconds,
                sample_interval_ms,
                ..
            }
            | Self::AutoPickup {
                duration_seconds,
                sample_interval_ms,
                ..
            }
            | Self::AutoCombat {
                duration_seconds,
                sample_interval_ms,
                ..
            }
            | Self::ResetMouse {
                duration_seconds,
                sample_interval_ms,
            }
            | Self::Combined {
                duration_seconds,
                sample_interval_ms,
                ..
            } => (duration_seconds, sample_interval_ms),
        }
    }

    fn options(&self) -> Options<'_> {
        let mut options = Options::default();
        match self {
            Self::AutoLogin { .. } | Self::AutoCombat { .. } => {}
            Self::SkipDialog { .. } => options.dialog = true,
            Self::FastTravel { destination, .. } => options.travel = Some(destination),
            Self::AutoPickup {
                pick_up_echoes,
                allow_list,
                block_list,
                ..
            } => {
                options.pickup = Some(Pickup {
                    echoes: *pick_up_echoes,
                    allow: allow_list,
                    block: block_list,
                });
            }
            Self::ResetMouse { .. } => options.mouse = true,
            Self::Combined {
                auto_login,
                skip_dialog,
                fast_travel,
                auto_pickup,
                reset_mouse,
                destination,
                pick_up_echoes,
                allow_list,
                block_list,
                ..
            } => {
                options.login = *auto_login;
                options.dialog = *skip_dialog;
                options.travel = fast_travel.then_some(destination.as_str());
                options.pickup = auto_pickup.then_some(Pickup {
                    echoes: *pick_up_echoes,
                    allow: allow_list,
                    block: block_list,
                });
                options.mouse = *reset_mouse;
            }
        }
        options
    }

    fn combat_options(&self) -> Result<Option<combat::Settings>, String> {
        let (Self::AutoCombat {
            use_resonance_skill,
            use_liberation,
            use_echo_skill,
            rotate_team,
            heavy_attack_ms,
            team_characters,
            use_profiles,
            auto_target,
            healer_slot,
            heal_below_percent,
            rotation,
            ..
        }
        | Self::Combined {
            use_resonance_skill,
            use_liberation,
            use_echo_skill,
            rotate_team,
            heavy_attack_ms,
            team_characters,
            use_profiles,
            auto_target,
            healer_slot,
            heal_below_percent,
            rotation,
            ..
        }) = self
        else {
            return Ok(None);
        };
        let settings = combat::Settings::new(
            *use_resonance_skill,
            *use_liberation,
            *use_echo_skill,
            *rotate_team,
            team_characters,
            *healer_slot,
            *heal_below_percent,
        )?
        .with_auto_target(*auto_target)
        .with_profiles(*use_profiles)
        .with_heavy_attack(*heavy_attack_ms)?
        .with_rotation(rotation)?;
        Ok((!matches!(
            self,
            Self::Combined {
                auto_combat: false,
                ..
            }
        ))
        .then_some(settings))
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        let (seconds, interval) = self.timing();
        let combined = matches!(self, Self::Combined { .. });
        if !(combined && seconds == 0 || (2..=3600).contains(&seconds)) {
            return Err(if combined {
                "持续辅助时长须为 0（直到取消）或 2 至 3600 秒".into()
            } else {
                "辅助时长须为 2 至 3600 秒".into()
            });
        }
        if !(300..=3000).contains(&interval) || (seconds != 0 && interval >= seconds * 1000) {
            return Err("识别间隔须为 300 至 3000 毫秒，且短于辅助时长".into());
        }
        match self {
            Self::FastTravel { destination, .. } | Self::Combined { destination, .. }
                if !valid_text(destination, 40) =>
            {
                return Err("旅行目标最多 40 字，不能含控制字符".into());
            }
            _ => {}
        }
        match self {
            Self::AutoPickup {
                allow_list,
                block_list,
                ..
            }
            | Self::Combined {
                allow_list,
                block_list,
                ..
            } if !valid_text(allow_list, 200) || !valid_text(block_list, 200) => {
                return Err("每份拾取名单最多 200 字，不能含控制字符".into());
            }
            _ => {}
        }
        if matches!(
            self,
            Self::Combined {
                auto_login: false,
                skip_dialog: false,
                fast_travel: false,
                auto_pickup: false,
                auto_combat: false,
                reset_mouse: false,
                ..
            }
        ) {
            return Err("持续辅助须至少启用一项".into());
        }
        self.combat_options()?;
        Ok(())
    }

    pub(super) fn run(&self, io: &impl Control) -> Result<String, String> {
        self.validate()?;
        let (seconds, interval_ms) = self.timing();
        if matches!(self, Self::AutoLogin { .. }) {
            return match single_login::run(io, seconds, interval_ms) {
                (StepStatus::Success | StepStatus::Skipped, text) => Ok(text),
                (_, text) => Err(text),
            };
        }
        let start = Instant::now();
        let deadline = (seconds > 0).then(|| start + Duration::from_secs(seconds));
        let options = self.options();
        let mut combat = self.combat_options()?.map(combat::State::new);
        let mut sample_budget = deadline.map(|_| seconds * 1000);
        let team_ocr = combat.as_ref().is_some_and(combat::State::uses_team);
        let read = || {
            if team_ocr {
                io.read_combat_frame()
            } else {
                io.read(false).map(combat::Frame::from)
            }
        };
        let mut counts = [0_u64; Kind::NAMES.len()];
        let mut last: Option<Action> = None;
        let mut dialog_requested = None;
        let mut last_heartbeat = start;
        if deadline.is_some() {
            io.progress(&format!("正在观察辅助画面，最长 {seconds} 秒"));
        } else {
            io.progress("正在持续观察辅助画面，直到取消");
        }
        let mut previous_lines = read()?;
        let mut previous = options.observe(&previous_lines, false)?;

        loop {
            let interval_ms = if combat.as_ref().is_some_and(combat::State::profile_engaged) {
                interval_ms.min(150)
            } else {
                interval_ms
            };
            let interval = Duration::from_millis(interval_ms);
            if let Some(left) = &mut sample_budget {
                if *left < interval_ms {
                    break;
                }
                *left -= interval_ms;
            }
            if deadline.is_some_and(|end| end.saturating_duration_since(Instant::now()) <= interval)
            {
                break;
            }
            io.wait(interval_ms)?;
            if deadline.is_some_and(|end| Instant::now() >= end) {
                break;
            }
            let current_lines = read()?;
            let sampled_at = Instant::now();
            let elapsed = sampled_at.duration_since(start);
            if deadline.is_some_and(|end| sampled_at >= end) {
                break;
            }
            if deadline.is_none() && sampled_at.duration_since(last_heartbeat) >= ASSIST_HEARTBEAT {
                io.progress("持续辅助仍在观察画面");
                last_heartbeat = sampled_at;
            }
            let skip_requested = dialog_requested.is_some_and(|requested| {
                elapsed.saturating_sub(requested) < Duration::from_secs(8)
            });
            let current = options.observe(&current_lines, skip_requested)?;
            let combat_input = match &mut combat {
                Some(state) => state.next_frame(io, &previous_lines, &current_lines, elapsed)?,
                None => None,
            };
            if let Some(input) = combat_input {
                input.send_combat(io, deadline)?;
                if counts[Kind::Combat as usize] == 0 {
                    io.progress("已向游戏窗口发送战斗输入");
                }
                counts[Kind::Combat as usize] += 1;
                last = None;
            } else if !combat.as_ref().is_some_and(combat::State::engaged) {
                if let Some(action) = confirmed(&previous, &current)
                    .filter(|action| !last.as_ref().is_some_and(|old| action.matches(old)))
                {
                    action.send(io)?;
                    if action.kind == Kind::Dialog {
                        dialog_requested =
                            (action.evidence != DIALOG_CONFIRMATION).then_some(elapsed);
                    }
                    let count = &mut counts[action.kind as usize];
                    if *count == 0 {
                        io.progress(&format!("已向游戏窗口发送{}操作", action.kind.name()));
                    }
                    *count += 1;
                    last = Some(action.clone());
                } else if previous.is_none() && current.is_none() {
                    // 单帧 OCR 漏读不解除一次性操作锁定。
                    last = None;
                }
            }
            previous = current;
            previous_lines = current_lines;
        }
        io.wait(0)?;
        if let Some(state) = combat {
            state.finish()?;
        }

        let summary: Vec<_> = counts
            .into_iter()
            .zip(Kind::NAMES)
            .filter(|(count, _)| *count > 0)
            .map(|(count, name)| format!("{name} {count} 次"))
            .collect();
        if summary.is_empty() {
            return Ok("辅助时段结束，未连续识别到可操作状态".into());
        }
        Ok(format!("辅助时段结束，已发送{}", summary.join("、")))
    }

    pub(super) fn outcome(&self, io: &impl Control) -> (StepStatus, String) {
        if let Self::AutoLogin {
            duration_seconds,
            sample_interval_ms,
        } = *self
        {
            return match self.validate() {
                Ok(()) => single_login::run(io, duration_seconds, sample_interval_ms),
                Err(error) => (StepStatus::Failed, error),
            };
        }
        match self.run(io) {
            Ok(text) => (StepStatus::Success, text),
            Err(error) => (StepStatus::Failed, format!("失败，{error}")),
        }
    }
}

fn valid_text(text: &str, limit: usize) -> bool {
    text.chars().count() <= limit && !text.chars().any(char::is_control)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Login,
    Dialog,
    Travel,
    Pickup,
    Combat,
    Mouse,
}

impl Kind {
    const NAMES: [&str; 6] = [
        "登录",
        "跳过对话",
        "快速旅行",
        "拾取",
        "战斗输入",
        "鼠标复位",
    ];

    fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }
}

#[derive(Clone, Copy)]
pub(super) enum Input {
    LockTarget,
    Click(Point),
    HoldLeft(Point, Duration),
    RotationHeavy(Point, Duration),
    HoldAbility(u16, Duration),
    HeavySkill(u16, Duration),
    Key(u16),
    Move(Point),
}

impl Input {
    fn send(self, io: &impl Control) -> Result<(), String> {
        match self {
            Self::LockTarget => io.lock_target(),
            Self::Click(point) => io.click(point),
            Self::HoldLeft(point, duration) | Self::RotationHeavy(point, duration) => {
                io.hold_left(point, duration, combat::watch_hold)
            }
            Self::Key(key) => io.key(key),
            Self::HoldAbility(key, duration) => io.hold_ability(key, duration, combat::watch_hold),
            Self::HeavySkill(key, duration) => io.heavy_skill(key, duration, combat::watch_hold),
            Self::Move(point) => io.move_to(point),
        }
    }

    pub(super) fn send_combat(
        self,
        io: &impl Control,
        deadline: impl Into<Option<Instant>>,
    ) -> Result<(), String> {
        self.send_combat_guarded(io, deadline, |_| Ok(()))
    }

    pub(super) fn send_combat_guarded(
        self,
        io: &impl Control,
        deadline: impl Into<Option<Instant>>,
        mut observe: impl FnMut(&[Line]) -> Result<(), String>,
    ) -> Result<(), String> {
        let remaining = deadline
            .into()
            .map(|end| end.saturating_duration_since(Instant::now()));
        if remaining == Some(Duration::ZERO) {
            return Err("战斗观察时限已到。".into());
        }
        match self {
            Self::HeavySkill(_, duration) if remaining.is_some_and(|left| left < duration) => {
                Err("剩余时间不足以完成组合重击。".into())
            }
            Self::HeavySkill(key, duration) => io.heavy_skill(key, duration, |lines| {
                combat::watch_hold(lines)?;
                observe(lines)
            }),
            Self::HoldAbility(_, duration) if remaining.is_some_and(|left| left < duration) => {
                Err("战斗观察时限不足以完成技能长按。".into())
            }
            Self::HoldAbility(key, duration) => io.hold_ability(key, duration, |lines| {
                combat::watch_hold(lines)?;
                observe(lines)
            }),
            Self::HoldLeft(point, duration) if remaining.is_some_and(|left| left < duration) => {
                io.click(point)
            }
            Self::RotationHeavy(_, duration) if remaining.is_some_and(|left| left < duration) => {
                Err("战斗观察时限不足以完成战斗轴重击，未按下鼠标。".into())
            }
            Self::HoldLeft(point, duration) | Self::RotationHeavy(point, duration) => {
                io.hold_left(point, duration, |lines| {
                    combat::watch_hold(lines)?;
                    observe(lines)
                })
            }
            _ => self.send(io),
        }
    }
}

#[derive(Clone)]
struct Action {
    kind: Kind,
    position: Point,
    evidence: String,
    input: Input,
}

impl Action {
    fn matches(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.evidence == other.evidence
            && same(self.position, other.position)
    }

    fn send(&self, io: &impl Control) -> Result<(), String> {
        self.input.send(io)
    }
}

fn confirmed<'a>(previous: &Option<Action>, current: &'a Option<Action>) -> Option<&'a Action> {
    current
        .as_ref()
        .filter(|action| previous.as_ref().is_some_and(|old| action.matches(old)))
}

fn point(line: &Line) -> Point {
    (line.x, line.y)
}

fn button(kind: Kind, line: &Line, evidence: String) -> Action {
    Action {
        kind,
        position: point(line),
        evidence,
        input: Input::Click(point(line)),
    }
}

fn unique<T>(mut candidates: impl Iterator<Item = T>) -> Option<T> {
    let first = candidates.next()?;
    candidates.next().is_none().then_some(first)
}

fn find_button<'a>(
    lines: &'a [Line],
    labels: &[&str],
    x: std::ops::Range<f32>,
    y: std::ops::Range<f32>,
) -> Option<&'a Line> {
    unique(lines.iter().filter(|line| {
        x.contains(&line.x)
            && y.contains(&line.y)
            && line.width < 0.22
            && line.height < 0.075
            && labels.contains(&compact(line).as_str())
    }))
}

pub(super) fn blocked(lines: &[Line]) -> bool {
    has(
        lines,
        &[
            "购买",
            "交易",
            "支付",
            "充值",
            "商城",
            "商店",
            "月卡",
            "兑换",
            "唤取",
            "消耗",
            "凭证",
            "密码",
            "验证码",
            "实名认证",
            "安全验证",
            "使用条款",
            "用户协议",
            "隐私",
            "网络异常",
            "断开连接",
            "公告",
            "更新",
            "弹窗",
            "重启",
            "同意",
            "是否",
            "确定要",
            "确认",
            "复苏",
            "结算",
            "无法传送",
        ],
    ) || lines
        .iter()
        .any(|line| matches!(compact(line).as_str(), "确定" | "取消" | "关闭" | "继续"))
}

pub(super) fn clear_center(lines: &[Line], allowed: &[&Line]) -> bool {
    lines.iter().all(|line| {
        !(0.34..0.67).contains(&line.x)
            || !(0.28..0.74).contains(&line.y)
            || allowed.iter().any(|known| std::ptr::eq(*known, line))
    })
}

// 只关闭已经发放的月卡回执，领取按钮由独立福利任务处理。
fn monthly_receipt(lines: &[Line]) -> Option<Action> {
    if play_hud(lines)
        || has(
            lines,
            &[
                "购买", "支付", "充值", "续费", "确认", "领取", "开通", "取消", "交易", "授权",
                "选择", "兑换",
            ],
        )
    {
        return None;
    }
    let exact = |names: &[&str], low: f32, high: f32| {
        unique(lines.iter().filter(|l| {
            (0.25..0.75).contains(&l.x)
                && (low..high).contains(&l.y)
                && names.contains(&compact(l).as_str())
        }))
    };
    exact(
        &["月相观测卡", "月相观测卡奖励", "今日月相观测卡奖励"],
        0.05,
        0.70,
    )?;
    exact(&["获得奖励", "已获得奖励"], 0.05, 0.65)?;
    let close = exact(&["点击空白处关闭", "点击空白处返回"], 0.68, 0.98)?;
    Some(button(Kind::Login, close, compact(close)))
}

fn login_screen(lines: &[Line]) -> bool {
    !world(lines)
        && lines.iter().any(|line| {
            let text = compact(line);
            (text == "鸣潮" && line.y < 0.40)
                || (line.y > 0.70
                    && matches!(text.as_str(), "切换账号" | "切换账户" | "选择服务器"))
        })
}

fn login(lines: &[Line]) -> Option<Action> {
    const LABELS: &[&str] = &["点击连接", "点击进入", "进入游戏", "开始游戏", "登录"];
    let target = find_button(lines, LABELS, 0.34..0.95, 0.42..0.98)?;
    (login_screen(lines) && clear_center(lines, &[target]))
        .then(|| button(Kind::Login, target, compact(target)))
}

fn dialog(lines: &[Line]) -> Option<Action> {
    let labels = &["跳过", "跳过剧情", "跳过对话"];
    let target = unique(lines.iter().filter(|line| {
        ((0.015..0.24).contains(&line.x) || (0.77..0.99).contains(&line.x))
            && (0.015..0.16).contains(&line.y)
            && line.width < 0.22
            && line.height < 0.075
            && labels.contains(&compact(line).as_str())
    }))?;
    let subtitle = lines.iter().any(|line| {
        (0.32..0.67).contains(&line.x) && (0.77..0.95).contains(&line.y) && line.width > 0.12
    });
    let choices = lines
        .iter()
        .any(|line| (0.68..0.94).contains(&line.x) && (0.38..0.81).contains(&line.y));
    (subtitle && !choices && !world(lines) && clear_center(lines, &[]))
        .then(|| button(Kind::Dialog, target, compact(target)))
}

const DIALOG_CONFIRMATION: &str = "跳过剧情确认";

fn dialog_confirmation(lines: &[Line]) -> Option<Action> {
    let question = unique(lines.iter().filter(|line| {
        (0.37..0.63).contains(&line.x)
            && (0.28..0.6).contains(&line.y)
            && matches!(
                compact(line).trim_end_matches(['?', '？', '。']),
                "是否跳过剧情" | "是否跳过当前剧情" | "确定跳过剧情" | "确定要跳过剧情"
            )
    }))?;
    let accept = find_button(lines, &["确认", "确定", "跳过"], 0.51..0.72, 0.53..0.78)?;
    let cancel = find_button(lines, &["取消", "返回"], 0.28..0.49, 0.53..0.78)?;
    let known = [question, accept, cancel];
    (!world(lines)
        && (accept.y - cancel.y).abs() < 0.04
        && clear_center(lines, &known)
        && lines.iter().all(|line| {
            known.iter().any(|known| std::ptr::eq(line, *known))
                || !blocked(std::slice::from_ref(line))
        }))
    .then(|| button(Kind::Dialog, accept, DIALOG_CONFIRMATION.into()))
}

fn without_space(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_whitespace()).collect()
}

fn travel(lines: &[Line], destination: &str) -> Option<Action> {
    let header = find_button(
        lines,
        &["世界地图", "大地图", "地图"],
        0.03..0.35,
        0.02..0.16,
    )?;
    let marker = find_button(
        lines,
        &["共鸣信标", "小型信标", "传送信标", "中枢信标", "大型信标"],
        0.70..0.98,
        0.08..0.54,
    )?;
    let target = find_button(lines, &["快速旅行", "传送"], 0.73..0.98, 0.82..0.98)?;
    let destination = without_space(destination);
    let matches_destination = destination.is_empty()
        || lines.iter().any(|line| {
            !std::ptr::eq(line, marker)
                && !std::ptr::eq(line, target)
                && (0.70..0.98).contains(&line.x)
                && (0.06..0.54).contains(&line.y)
                && compact(line) == destination
        });
    (matches_destination && clear_center(lines, &[header, marker, target])).then(|| {
        button(
            Kind::Travel,
            target,
            format!("{}·{}", compact(marker), compact(target)),
        )
    })
}

fn health_number(text: &str) -> Option<(u32, u32)> {
    let (left, right) = text.split_once('/')?;
    let (current, total): (u32, u32) = (left.parse().ok()?, right.parse().ok()?);
    (current <= total && total >= 100).then_some((current, total))
}

pub(super) fn health_readings(lines: &[Line]) -> impl Iterator<Item = (u32, u32)> + '_ {
    lines.iter().filter_map(|line| {
        if !(0.32..0.68).contains(&line.x) || !(0.83..0.995).contains(&line.y) {
            return None;
        }
        health_number(&compact(line).replace(',', ""))
    })
}

pub(super) fn play_hud(lines: &[Line]) -> bool {
    world(lines) && health_readings(lines).any(|(current, _)| current > 0)
}

fn name_in(list: &str, item: &str) -> bool {
    !item.is_empty()
        && list
            .split([',', '，'])
            .any(|name| without_space(name) == item)
}

pub(super) fn is_f_key(line: &Line) -> bool {
    (0.49..0.79).contains(&(line.x - line.width / 2.0))
        && (0.30..0.74).contains(&line.y)
        && line.height < 0.075
        && line.text.trim().strip_prefix('F').is_some_and(|rest| {
            let next = rest.trim_start().chars().next();
            next.is_none_or(|ch| matches!(ch, ':' | '：' | '\u{3400}'..='\u{9fff}'))
                || rest.starts_with(char::is_whitespace)
        })
}

pub(super) fn f_prompt(lines: &[Line]) -> Option<(&Line, &Line, String)> {
    let key = unique(lines.iter().filter(|line| is_f_key(line)))?;
    let combined = compact(key);
    if combined != "F" {
        return Some((
            key,
            key,
            combined[1..].trim_start_matches([':', '：']).to_owned(),
        ));
    }
    let label = unique(lines.iter().filter(|line| {
        let gap = line.x - line.width / 2.0 - (key.x + key.width / 2.0);
        (0.0..0.16).contains(&gap) && (line.y - key.y).abs() < 0.024 && line.height < 0.075
    }))?;
    Some((key, label, compact(label)))
}

fn pickup(lines: &[Line], options: Pickup<'_>) -> Option<Action> {
    let (key, label, prompt) = f_prompt(lines)?;
    if has(
        lines,
        &[
            "领取", "开启", "合成", "烹饪", "对话", "机关", "调查", "挑战", "进入", "传送", "使用",
            "交互", "阅读", "查看", "切换", "搭乘",
        ],
    ) || !clear_center(lines, &[key, label])
    {
        return None;
    }
    let verb = ["拾取", "采集", "捡起", "吸收"]
        .into_iter()
        .find(|verb| prompt.starts_with(verb));
    let item = verb.map_or(prompt.as_str(), |verb| {
        prompt[verb.len()..].trim_start_matches([':', '：'])
    });
    let named = !item.is_empty();
    let allowed_name = name_in(options.allow, item);
    let allowed_prompt = match verb {
        Some("吸收") => options.echoes,
        Some(_) => true,
        None => allowed_name,
    };
    if !allowed_prompt
        || (!options.allow.trim().is_empty() && !allowed_name)
        || (!options.block.trim().is_empty() && !named)
        || name_in(options.block, item)
    {
        return None;
    }
    Some(Action {
        kind: Kind::Pickup,
        position: point(key),
        evidence: prompt,
        input: Input::Key(b'F' as u16),
    })
}

fn enemy_level(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let Some((_, level)) = lower.split_once("lv") else {
        return false;
    };
    let level = level.trim_start_matches(['.', '．']);
    let digits: String = level.chars().take_while(char::is_ascii_digit).collect();
    digits
        .parse::<u16>()
        .is_ok_and(|level| (1..=200).contains(&level))
}

fn enemy_label(line: &Line) -> bool {
    (0.28..0.72).contains(&line.x)
        && (0.025..0.19).contains(&line.y)
        && line.height < 0.075
        && enemy_level(&compact(line))
}

pub(super) fn validate_heavy_attack_ms(ms: u64) -> Result<(), String> {
    if ms != 0 && !(200..=1500).contains(&ms) {
        return Err("重击时长须为 0（关闭）或 200 至 1500 毫秒。".into());
    }
    Ok(())
}

/// `true` 只表示已发送这一拍战斗输入。调用方需独立核验挑战结果，并限定自己的观察时长。
#[cfg(test)]
pub(super) fn combat_step(
    io: &impl Control,
    previous: &[Line],
    current: &[Line],
    turn: usize,
    use_resonance_skill: bool,
    use_liberation: bool,
) -> Result<bool, String> {
    combat::check_fault(previous, current)?;
    if !combat::enemy_confirmed(previous, current) {
        return Ok(false);
    }
    combat::basic_input(
        previous,
        current,
        turn,
        use_resonance_skill,
        use_liberation,
        false,
        Duration::ZERO,
    )
    .send(io)?;
    Ok(true)
}

fn requires_login_verification(lines: &[Line]) -> bool {
    has(
        lines,
        &[
            "验证码",
            "输入密码",
            "密码登录",
            "人工验证",
            "人机验证",
            "安全验证",
            "实名认证",
            "授权登录",
            "需要授权",
            "请求授权",
            "同意授权",
            "扫码登录",
            "新设备验证",
        ],
    ) || lines
        .iter()
        .any(|line| matches!(compact(line).trim_end_matches([':', '：']), "密码" | "授权"))
}

impl Options<'_> {
    fn observe(&self, lines: &[Line], skip_requested: bool) -> Result<Option<Action>, String> {
        if self.login && requires_login_verification(lines) {
            return Err("登录需要人工验证、凭据或授权，辅助已停止".into());
        }
        Ok(self.action(lines, skip_requested))
    }

    fn action(&self, lines: &[Line], skip_requested: bool) -> Option<Action> {
        if self.login {
            if let Some(receipt) = monthly_receipt(lines) {
                return Some(receipt);
            }
        }
        if self.dialog && skip_requested {
            if let Some(action) = dialog_confirmation(lines) {
                return Some(action);
            }
        }
        if blocked(lines) {
            return None;
        }
        if play_hud(lines) {
            if lines.iter().any(enemy_label) {
                return None;
            }
            if let Some(options) = self.pickup {
                if let Some(action) = pickup(lines, options) {
                    return Some(action);
                }
            }
            let center = (0.5, 0.5);
            return (self.mouse && !lines.iter().any(is_f_key) && clear_center(lines, &[])).then(
                || Action {
                    kind: Kind::Mouse,
                    position: center,
                    evidence: String::new(),
                    input: Input::Move(center),
                },
            );
        }
        self.login
            .then(|| login(lines))
            .flatten()
            .or_else(|| self.dialog.then(|| dialog(lines)).flatten())
            .or_else(|| {
                self.travel
                    .and_then(|destination| travel(lines, destination))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::{cell::RefCell, collections::VecDeque};

    #[derive(Default)]
    struct Fake {
        frames: RefCell<VecDeque<Vec<Line>>>,
        initial_capture_error: std::cell::Cell<bool>,
        sent: RefCell<Vec<Input>>,
        messages: RefCell<Vec<String>>,
        cancel_on_wait: bool,
        cancel_during_hold: bool,
        held_frames: Vec<Vec<Line>>,
        released: std::cell::Cell<usize>,
    }

    impl Control for Fake {
        fn read(&self, _: bool) -> Result<Vec<Line>, String> {
            if self.initial_capture_error.replace(false) {
                return Err("目标窗口返回黑屏或受保护画面".into());
            }
            Ok(self.frames.borrow_mut().pop_front().unwrap_or_default())
        }

        fn wait(&self, ms: u64) -> Result<(), String> {
            if self.cancel_on_wait && ms > 0 {
                return Err("任务已取消".into());
            }
            Ok(())
        }

        fn key(&self, key: u16) -> Result<(), String> {
            self.sent.borrow_mut().push(Input::Key(key));
            Ok(())
        }

        fn click(&self, point: Point) -> Result<(), String> {
            self.sent.borrow_mut().push(Input::Click(point));
            Ok(())
        }

        fn hold_ability(
            &self,
            key: u16,
            duration: Duration,
            mut observe: impl FnMut(&[Line]) -> Result<(), String>,
        ) -> Result<(), String> {
            self.sent
                .borrow_mut()
                .push(Input::HoldAbility(key, duration));
            let result = self.held_frames.iter().try_for_each(|frame| observe(frame));
            self.released.set(self.released.get() + 1);
            result
        }

        fn hold_left(
            &self,
            point: Point,
            duration: Duration,
            mut observe: impl FnMut(&[Line]) -> Result<(), String>,
        ) -> Result<(), String> {
            self.sent
                .borrow_mut()
                .push(Input::HoldLeft(point, duration));
            let result = self.held_frames.iter().try_for_each(|frame| observe(frame));
            self.released.set(self.released.get() + 1);
            result?;
            if self.cancel_during_hold {
                return Err("任务已取消".into());
            }
            Ok(())
        }

        fn move_to(&self, point: Point) -> Result<(), String> {
            self.sent.borrow_mut().push(Input::Move(point));
            Ok(())
        }

        fn progress(&self, message: &str) {
            self.messages.borrow_mut().push(message.into());
        }
    }

    fn line(text: &str, x: f32, y: f32) -> Line {
        Line {
            text: text.into(),
            x,
            y,
            width: 0.04,
            height: 0.025,
        }
    }

    fn hud() -> Vec<Line> {
        vec![
            line("UID: 123456789", 0.91, 0.97),
            line("12000/12000", 0.5, 0.94),
        ]
    }

    fn combo() -> Value {
        json!({"taskId":"continuous-assist","params":{
            "durationSeconds":2,"sampleIntervalMs":400,"autoLogin":true,"skipDialog":true,
            "fastTravel":false,"autoPickup":true,"autoCombat":false,"resetMouse":false,
            "destination":"","pickUpEchoes":false,"allowList":"","blockList":"",
            "useResonanceSkill":true,"useLiberation":false
        }})
    }

    fn fight(active: u8, health: &str) -> Vec<Line> {
        let mut frame = hud();
        frame[1].text = health.into();
        frame.push(line("Lv. 90 敌人示例", 0.49, 0.08));
        for (number, y) in [(1, 0.206), (2, 0.328), (3, 0.450)] {
            if number != active {
                frame.push(Line {
                    width: 0.008,
                    ..line(&number.to_string(), 0.909, y)
                });
            }
        }
        frame
    }

    #[test]
    fn profile_burst_waits_for_confirmation_and_hands_off_to_the_next_slot() {
        let io = Fake::default();
        let mut data = combo();
        data["params"]["autoCombat"] = json!(true);
        data["params"]["teamCharacters"] = json!("忌炎，尤诺·6链，莉莉");
        data["params"]["useLiberation"] = json!(true);
        data["params"]["rotateTeam"] = json!(true);
        data["params"]["useProfiles"] = json!(true);
        let task: Assist = serde_json::from_value(data).unwrap();
        let mut state = combat::State::new(task.combat_options().unwrap().unwrap());
        let live = combat::Frame::from(fight(1, "12000/12000"));
        let mut burst = live.clone();
        burst.lines.push(line("14.0", 0.94, 0.90));
        let mut tick = |a: &combat::Frame, b: &combat::Frame, t| {
            state
                .next_frame(&io, a, b, Duration::from_millis(t))
                .unwrap()
        };
        assert!(matches!(tick(&live, &live, 0), Some(Input::Key(82))));
        assert!(tick(&live, &burst, 180).is_none());
        assert!(matches!(tick(&burst, &burst, 360), Some(Input::Key(69))));
        let mut cd = burst.clone();
        cd.lines.push(line("3.0", 0.84, 0.90));
        assert!(matches!(tick(&cd, &cd, 620), Some(Input::Click(_))));
        assert!(matches!(tick(&cd, &cd, 12500), Some(Input::Key(50))));
        let next = combat::Frame::from(fight(2, "12000/12000"));
        assert!(tick(&cd, &next, 12800).is_none());
        tick(&next, &next, 13000);
        assert!(io.messages.borrow().iter().any(|s| s.contains("尤诺·6链")));
        assert!(io
            .messages
            .borrow()
            .iter()
            .any(|s| s.contains("忌炎") && s.contains("技能冷却 1 次") && s.contains("解放 1 次")));
    }

    #[test]
    fn lock_once_only_for_two_unlocked_enemy_frames() {
        let io = Fake::default();
        let make = |auto| {
            combat::State::new(
                combat::Settings::new(true, true, false, false, "通用，通用，通用", 0, 40)
                    .unwrap()
                    .with_auto_target(auto),
            )
        };
        let mut live = combat::Frame::from(fight(1, "12000/12000"));
        let initial = live.clone();
        live.unlocked = true;
        let mut state = make(true);
        assert!(!matches!(
            make(false)
                .next_frame(&io, &live, &live, Duration::ZERO)
                .unwrap(),
            Some(Input::LockTarget)
        ));
        assert!(!matches!(
            state
                .next_frame(&io, &initial, &live, Duration::ZERO)
                .unwrap(),
            Some(Input::LockTarget)
        ));
        assert!(matches!(
            state
                .next_frame(&io, &live, &live, Duration::from_secs(1))
                .unwrap(),
            Some(Input::LockTarget)
        ));
        assert!(!matches!(
            state
                .next_frame(&io, &live, &live, Duration::from_secs(2))
                .unwrap(),
            Some(Input::LockTarget)
        ));
        let mut menu = live.clone();
        menu.lines.push(line("索拉指南", 0.1, 0.1));
        assert!(make(true)
            .next_frame(&io, &menu, &menu, Duration::ZERO)
            .unwrap()
            .is_none());
        let world = combat::Frame::from(hud());
        state
            .next_frame(&io, &world, &world, Duration::from_secs(3))
            .unwrap();
        assert!(matches!(
            state
                .next_frame(&io, &live, &live, Duration::from_secs(4))
                .unwrap(),
            Some(Input::LockTarget)
        ));
    }

    #[test]
    fn portraits_require_agreement_before_using_a_strategy() {
        let io = Fake::default();
        let config = || {
            combat::Settings::new(true, true, true, true, "自动识别，尤诺·6链，莉莉", 0, 40)
                .unwrap()
                .with_profiles(true)
        };
        let mut state = combat::State::new(config());
        let mut live = combat::Frame::from(fight(1, "12000/12000"));
        let blank = live.clone();
        live.portraits = [Some("忌炎"), Some("尤诺"), Some("莉莉")];
        assert!(state
            .next_frame(&io, &blank, &live, Duration::ZERO)
            .unwrap()
            .is_none());
        assert!(matches!(
            state.next_frame(&io, &live, &live, Duration::from_secs(1)),
            Ok(Some(Input::Key(82)))
        ));
        assert!(io.messages.borrow().iter().any(|s| s.contains("忌炎")));
        for name in ["漂泊者", "莉莉"] {
            live.portraits[0] = Some(name);
            assert!(combat::State::new(config())
                .next_frame(&io, &live, &live, Duration::ZERO)
                .is_err());
        }
        live.portraits = [Some("忌炎"), Some("安可"), Some("莉莉")];
        assert!(state
            .next_frame(&io, &live, &live, Duration::from_secs(2))
            .is_err());
        let mut unknown = combat::State::new(config());
        assert!(unknown
            .next_frame(&io, &blank, &blank, Duration::ZERO)
            .unwrap()
            .is_none());
        assert!(unknown
            .next_frame(&io, &blank, &blank, Duration::from_secs(11))
            .is_err());
    }

    #[test]
    fn party_name_mismatch_stops_before_cast_and_menus_interrupt_holds() {
        let io = Fake::default();
        let settings = combat::Settings::new(true, true, true, true, "忌炎，尤诺·6链，莉莉", 0, 40)
            .unwrap()
            .with_profiles(true);
        let mut state = combat::State::new(settings);
        let mut live = combat::Frame::from(fight(1, "12000/12000"));
        live.lines.push(line("散华", 0.84, 0.328));
        assert!(
            matches!(state.next_frame(&io,&live,&live,Duration::ZERO),Err(s) if s.contains("2 号位"))
        );
        assert!(combat::watch_hold(&[line("索拉指南", 0.1, 0.1)]).is_err());
        assert!(combat::watch_hold(&[line("放下控物", 0.8, 0.6)]).is_err());
    }

    #[test]
    fn ability_hold_observes_the_same_stage_guard_as_heavy_attacks() {
        let io = Fake {
            held_frames: vec![fight(1, "12000/12000")],
            ..Default::default()
        };
        let result =
            Input::HoldAbility(69, Duration::from_secs(1))
                .send_combat_guarded(&io, None, |_| Err("场次已切换".into()));
        assert_eq!(result, Err("场次已切换".into()));
        assert_eq!(io.released.get(), 1);
    }

    #[test]
    fn custom_rotation_takes_precedence_over_new_profiles() {
        let io = Fake::default();
        let settings = combat::Settings::new(
            true,
            true,
            true,
            true,
            "今汐，千咲·主输出，漂泊者·气动",
            0,
            40,
        )
        .unwrap()
        .with_profiles(true)
        .with_rotation(
            &serde_json::from_value::<Vec<combat::RotationStep>>(
                json!([{"slot":1,"action":"jump","ms":450}]),
            )
            .unwrap(),
        )
        .unwrap();
        let mut state = combat::State::new(settings);
        let live = combat::Frame::from(fight(1, "12000/12000"));
        assert!(matches!(
            state.next_frame(&io, &live, &live, Duration::ZERO).unwrap(),
            Some(Input::Key(32))
        ));
        assert!(state
            .next_frame(&io, &live, &live, Duration::from_millis(160))
            .unwrap()
            .is_none());
        assert!(Input::HoldAbility(69, Duration::from_secs(1))
            .send_combat(&io, Instant::now() + Duration::from_millis(100))
            .unwrap_err()
            .contains("时限不足"));
    }

    #[test]
    fn validates_combinations_and_parameter_bounds() {
        let mut config = combo();
        let parse = |value| serde_json::from_value::<Assist>(value).unwrap().validate();
        assert!(parse(config.clone()).is_ok());
        config["params"]["durationSeconds"] = json!(3600);
        assert!(parse(config.clone()).is_ok());
        config["params"]["durationSeconds"] = json!(3601);
        assert!(parse(config.clone()).is_err());
        config = combo();
        config["params"]["sampleIntervalMs"] = json!(2000);
        assert!(parse(config.clone()).is_err());
        config = combo();
        config["params"]["destination"] = json!("路\n线");
        assert!(parse(config.clone()).is_err());
        config = combo();
        config["params"]["allowList"] = json!("草".repeat(201));
        assert!(parse(config.clone()).is_err());
        for (field, value) in [
            ("healBelowPercent", json!(0)),
            ("healerSlot", json!(4)),
            ("teamCharacters", json!("通用,维里奈")),
            ("teamCharacters", json!("通用,未支持角色,维里奈")),
        ] {
            let mut config = combo();
            config["params"][field] = value;
            assert!(parse(config).is_err(), "{field}");
        }
        config = combo();
        config["params"]["healerSlot"] = json!(3);
        config["params"]["useResonanceSkill"] = json!(false);
        assert!(parse(config).is_err());
        config = combo();
        for key in ["autoLogin", "skipDialog", "autoPickup"] {
            config["params"][key] = json!(false);
        }
        assert!(parse(config.clone()).is_err());
        config["params"]["unexpected"] = json!(true);
        assert!(serde_json::from_value::<Assist>(config).is_err());
    }

    #[test]
    fn only_combined_assist_can_observe_until_cancelled() {
        let mut config = combo();
        config["params"]["durationSeconds"] = json!(0);
        let task: Assist = serde_json::from_value(config).unwrap();
        let io = Fake {
            cancel_on_wait: true,
            ..Default::default()
        };
        assert_eq!(task.run(&io), Err("任务已取消".into()));
        assert_eq!(*io.messages.borrow(), ["正在持续观察辅助画面，直到取消"]);
        assert!(io.sent.borrow().is_empty());

        let single: Assist = serde_json::from_value(json!({"taskId":"auto-combat","params":{
            "durationSeconds":0,"sampleIntervalMs":400,"useResonanceSkill":true,"useLiberation":false
        }}))
        .unwrap();
        assert!(single.validate().is_err());
    }

    #[test]
    fn custom_rotation_checks_bounds_and_keeps_empty_rotation_optional() {
        let parse = |rotation| {
            let mut config = combo();
            config["params"]["autoCombat"] = json!(true);
            config["params"]["rotation"] = rotation;
            serde_json::from_value::<Assist>(config)
                .map_err(|error| error.to_string())?
                .combat_options()
                .map(|settings| combat::State::new(settings.unwrap()).uses_team())
        };
        let step = json!({"slot":1,"action":"basic","ms":80});
        assert_eq!(parse(json!([])), Ok(false));
        assert_eq!(
            parse(json!([{"slot":3,"action":"wait","ms":5000}])),
            Ok(true)
        );
        assert_eq!(parse(json!(vec![step.clone(); 32])), Ok(true));
        assert!(parse(json!(vec![step; 33])).is_err());
        for step in [
            json!({"slot":0,"action":"basic","ms":80}),
            json!({"slot":4,"action":"basic","ms":80}),
            json!({"slot":1,"action":"basic","ms":79}),
            json!({"slot":1,"action":"basic","ms":5001}),
            json!({"slot":1,"action":"attack","ms":80}),
            json!({"slot":1,"action":"basic","ms":80,"extra":true}),
        ] {
            assert!(parse(json!([step])).is_err());
        }
    }

    #[test]
    fn custom_rotation_waits_for_confirmed_switch_and_loops_at_configured_intervals() {
        let task: Assist = serde_json::from_value(json!({"taskId":"auto-combat","params":{
            "durationSeconds":10,"sampleIntervalMs":400,"useResonanceSkill":false,"useLiberation":false,
            "rotation":[{"slot":2,"action":"wait","ms":500},{"slot":2,"action":"skill","ms":80},
                {"slot":2,"action":"echo","ms":80},{"slot":2,"action":"ultimate","ms":80},
                {"slot":2,"action":"jump","ms":80},{"slot":2,"action":"dodge","ms":80},
                {"slot":2,"action":"heavy","ms":750},{"slot":2,"action":"basic","ms":80}]
        }}))
        .unwrap();
        let io = Fake::default();
        let mut state = combat::State::new(task.combat_options().unwrap().unwrap());
        let first = fight(1, "12000/12000");
        let second = fight(2, "12000/12000");
        let mut cooling = second.clone();
        cooling.push(line("3.2", 0.84, 0.9));
        let mut next = |before: &[Line], after: &[Line], ms| {
            state
                .next(&io, before, after, Duration::from_millis(ms))
                .unwrap()
        };
        assert!(next(&hud(), &first, 0).is_none());
        assert!(matches!(next(&first, &first, 100), Some(Input::Key(50))));
        assert!(next(&first, &second, 200).is_none());
        assert!(next(&second, &second, 300).is_none()); // wait step
        assert!(next(&second, &second, 799).is_none());
        assert!(next(&cooling, &second, 800).is_none()); // confirmed skill cooldown in one frame
        assert!(next(&second, &second, 879).is_none());
        assert!(matches!(next(&second, &second, 880), Some(Input::Key(81))));
        assert!(matches!(next(&second, &second, 960), Some(Input::Key(82))));
        assert!(matches!(next(&second, &second, 1040), Some(Input::Key(32))));
        assert!(matches!(
            next(&second, &second, 1120),
            Some(Input::Key(0xA0))
        ));
        let heavy = next(&second, &second, 1200).unwrap();
        assert!(
            matches!(heavy, Input::RotationHeavy(_, duration) if duration == Duration::from_millis(750))
        );
        assert!(next(&second, &second, 1949).is_none());
        assert!(matches!(
            next(&second, &second, 1950),
            Some(Input::Click(_))
        ));
        assert!(next(&second, &second, 2030).is_none()); // returned to wait step
        assert!(matches!(next(&second, &second, 2530), Some(Input::Key(69))));
    }

    #[test]
    fn custom_heavy_respects_deadlines_and_releases_on_cancel_or_guard() {
        let heavy = Input::RotationHeavy((0.5, 0.5), Duration::from_millis(750));
        let io = Fake::default();
        assert!(heavy
            .send_combat(&io, Instant::now() + Duration::from_millis(500))
            .is_err());
        assert!(io.sent.borrow().is_empty());

        let io = Fake {
            cancel_during_hold: true,
            ..Default::default()
        };
        assert_eq!(heavy.send_combat(&io, None), Err("任务已取消".into()));
        assert_eq!(io.released.get(), 1);

        let io = Fake {
            held_frames: vec![hud()],
            ..Default::default()
        };
        assert_eq!(
            heavy.send_combat_guarded(&io, None, |_| Err("已切换场次".into())),
            Err("已切换场次".into())
        );
        assert_eq!(io.released.get(), 1);
    }

    #[test]
    fn confirmed_arena_still_needs_positive_health_and_unambiguous_slots() {
        let rotation = serde_json::from_value::<Vec<combat::RotationStep>>(
            json!([{"slot":1,"action":"basic","ms":80}]),
        )
        .unwrap();
        let settings = combat::Settings::new(false, false, false, false, "", 0, 40)
            .unwrap()
            .with_rotation(&rotation)
            .unwrap();
        let mut state = combat::State::new(settings);
        let io = Fake::default();
        let mut lines = fight(1, "12000/12000");
        lines[0].text = "特征码：123456789".into();
        lines.remove(2); // Unlike field combat, the caller verifies arena-specific markers.
        let valid = combat::Frame::from(lines.clone());
        let mut zero_hp = lines.clone();
        zero_hp[1].text = "0/12000".into();
        let zero_hp = combat::Frame::from(zero_hp);
        lines.pop();
        let missing_slot = combat::Frame::from(lines);
        assert!(state
            .next_confirmed_arena(&io, &valid, &zero_hp, Duration::ZERO)
            .unwrap()
            .is_none());
        assert!(state
            .next_confirmed_arena(&io, &valid, &missing_slot, Duration::ZERO)
            .unwrap()
            .is_none());
        assert!(matches!(
            state.next_confirmed_arena(&io, &valid, &valid, Duration::ZERO),
            Ok(Some(Input::Click(_)))
        ));
    }

    #[test]
    fn only_combines_stable_actions_and_does_not_click_confirmation() {
        let login = vec![line("鸣潮", 0.5, 0.15), line("点击连接", 0.5, 0.62)];
        let caption = Line {
            width: 0.25,
            ..line("对话字幕示例", 0.5, 0.87)
        };
        let dialog = vec![line("跳过", 0.9, 0.05), caption];
        let mut confirmation = dialog.clone();
        confirmation.push(line("确认", 0.56, 0.58));
        let io = Fake {
            frames: RefCell::new(VecDeque::from([
                login.clone(),
                login.clone(),
                login,
                dialog.clone(),
                dialog,
                confirmation,
            ])),
            ..Default::default()
        };
        let task = serde_json::from_value::<Assist>(combo()).unwrap();
        assert!(task.run(&io).unwrap().contains("登录 1 次、跳过对话 1 次"));
        assert!(
            matches!(io.sent.borrow().as_slice(), [Input::Click(a), Input::Click(b)]
            if same(*a, (0.5, 0.62)) && same(*b, (0.9, 0.05)))
        );
    }

    #[test]
    fn only_confirms_explicit_dialog_skip_after_own_request() {
        let caption = Line {
            width: 0.25,
            ..line("对话字幕示例", 0.5, 0.87)
        };
        let dialog = vec![line("跳过", 0.9, 0.05), caption];
        let confirmation = vec![
            line("是否跳过当前剧情？", 0.5, 0.40),
            line("取消", 0.42, 0.61),
            line("确定", 0.58, 0.61),
        ];
        let task = Assist::SkipDialog {
            duration_seconds: 2,
            sample_interval_ms: 400,
        };
        let io = Fake {
            frames: RefCell::new(VecDeque::from([
                dialog.clone(),
                dialog,
                confirmation.clone(),
                confirmation.clone(),
                confirmation.clone(),
            ])),
            ..Default::default()
        };
        assert!(task.run(&io).unwrap().contains("跳过对话 2 次"));
        assert!(
            matches!(io.sent.borrow().as_slice(), [Input::Click(skip), Input::Click(accept)]
            if same(*skip, (0.9, 0.05)) && same(*accept, (0.58, 0.61)))
        );

        let io = Fake {
            frames: RefCell::new(VecDeque::from([confirmation.clone(), confirmation])),
            ..Default::default()
        };
        task.run(&io).unwrap();
        assert!(io.sent.borrow().is_empty());
    }

    #[test]
    fn unrecognized_and_cancelled_frames_do_not_send_login_input() {
        let login = vec![line("鸣潮", 0.5, 0.15), line("点击连接", 0.5, 0.62)];
        let task = Assist::AutoLogin {
            duration_seconds: 2,
            sample_interval_ms: 400,
        };
        let io = Fake {
            frames: RefCell::new(VecDeque::from([login.clone()])),
            ..Default::default()
        };
        assert!(task.run(&io).unwrap_err().contains("未连续确认"));
        assert!(io.sent.borrow().is_empty());

        let io = Fake {
            frames: RefCell::new(VecDeque::from([login.clone(), login])),
            cancel_on_wait: true,
            ..Default::default()
        };
        assert_eq!(task.run(&io).unwrap_err(), "任务已取消");
        assert!(io.sent.borrow().is_empty());
    }

    #[test]
    fn standalone_login_finishes_once_two_ready_frames_agree() {
        let task = Assist::AutoLogin {
            duration_seconds: 30,
            sample_interval_ms: 400,
        };
        let connect = vec![line("鸣潮", 0.5, 0.15), line("点击连接", 0.5, 0.62)];
        let enter = vec![line("鸣潮", 0.5, 0.15), line("进入游戏", 0.5, 0.62)];
        let guide = vec![line("索拉指南", 0.09, 0.04), line("活跃度", 0.17, 0.13)];
        for (ready, page) in [(hud(), "大世界"), (guide, "索拉指南")] {
            let io = Fake {
                frames: RefCell::new(VecDeque::from([
                    connect.clone(),
                    connect.clone(),
                    vec![line("正在连接", 0.5, 0.53)],
                    enter.clone(),
                    enter.clone(),
                    ready.clone(),
                    ready.clone(),
                    vec![],
                ])),
                ..Default::default()
            };
            let (status, summary) = task.outcome(&io);
            assert_eq!(status, StepStatus::Success);
            assert!(summary.contains(page));
            assert_eq!(io.sent.borrow().len(), 2);
            assert_eq!(io.frames.borrow().len(), 1);

            let already_ready = Fake {
                frames: RefCell::new(VecDeque::from([ready.clone(), ready, vec![]])),
                ..Default::default()
            };
            assert_eq!(task.outcome(&already_ready).0, StepStatus::Skipped);
            assert!(already_ready.sent.borrow().is_empty());
            assert_eq!(already_ready.frames.borrow().len(), 1);
        }
    }

    #[test]
    fn monthly_receipt_needs_two_frames_and_never_claims_or_purchases() {
        let receipt = vec![
            line("月相观测卡奖励", 0.5, 0.15),
            line("获得奖励", 0.5, 0.31),
            line("点击空白处关闭", 0.5, 0.85),
        ];
        for warning in ["领取今日奖励", "确认购买", "开通", "充值"] {
            let mut danger = receipt.clone();
            danger.push(line(warning, 0.5, 0.6));
            assert!(monthly_receipt(&danger).is_none());
        }
        for n in 1..=4 {
            let mut frames = VecDeque::from(vec![receipt.clone(); n]);
            frames.extend([hud(), hud()]);
            let io = Fake {
                frames: RefCell::new(frames),
                ..Default::default()
            };
            prepare_login(&io, true).unwrap();
            assert_eq!(io.sent.borrow().len(), usize::from(n >= 2));
        }
    }

    #[test]
    fn launch_preparation_reaches_world_before_the_first_probe() {
        let login = vec![line("鸣潮", 0.5, 0.15), line("点击进入", 0.5, 0.62)];
        let loading = vec![line("正在加载", 0.5, 0.53)];
        for starting in [true, false] {
            let io = Fake {
                initial_capture_error: std::cell::Cell::new(starting),
                frames: RefCell::new(VecDeque::from([
                    vec![],
                    login.clone(),
                    login.clone(),
                    loading.clone(),
                    hud(),
                    hud(),
                    hud(),
                ])),
                ..Default::default()
            };
            prepare_login(&io, starting).unwrap();
            assert!(
                matches!(io.sent.borrow().as_slice(), [Input::Click(p)] if same(*p, (0.5, 0.62)))
            );
            assert_eq!(io.frames.borrow().len(), 1);
            assert!(super::super::probe(&io, false).unwrap().contains("大世界"));
            assert!(io
                .messages
                .borrow()
                .iter()
                .any(|msg| msg.contains("登录或加载")));
        }
    }

    #[test]
    fn launch_preparation_preserves_existing_task_pages() {
        let mail = vec![line("邮件", 0.11, 0.12), line("公告", 0.53, 0.48)];
        let mut battle = hud();
        battle.push(line("无冠者", 0.5, 0.45));
        for page in [mail, battle] {
            let io = Fake {
                frames: RefCell::new(VecDeque::from([page.clone(), page, vec![]])),
                ..Default::default()
            };
            prepare_login(&io, false).unwrap();
            assert!(io.sent.borrow().is_empty());
            assert_eq!(io.frames.borrow().len(), 1);
        }
    }

    #[test]
    fn standalone_login_reports_obstacles_and_never_replays_unverified_input() {
        let task = Assist::AutoLogin {
            duration_seconds: 3,
            sample_interval_ms: 400,
        };
        let login = vec![line("鸣潮", 0.5, 0.15), line("点击进入", 0.5, 0.62)];
        for (reason, detail, stop) in [
            ("请输入验证码", "验证", true),
            ("请输入手机号", "凭据", true),
            ("用户协议", "授权", true),
            ("确认支付", "付费", true),
            ("正在更新资源", "更新", true),
            ("服务器维护中", "服务器", true),
            ("正在排队", "排队", false),
            ("正在加载", "加载", false),
        ] {
            let prompt = vec![line(reason, 0.5, 0.52)];
            let io = Fake {
                frames: RefCell::new(VecDeque::from(vec![prompt.clone(); 8])),
                ..Default::default()
            };
            let (status, summary) = task.outcome(&io);
            assert_eq!(status, StepStatus::Failed);
            assert!(summary.contains(detail), "{summary}");
            assert_eq!(io.frames.borrow().len(), if stop { 7 } else { 0 });
            assert!(io.sent.borrow().is_empty());

            let io = Fake {
                frames: RefCell::new(VecDeque::from(
                    [login.clone(), login.clone()]
                        .into_iter()
                        .chain(std::iter::repeat_n(prompt, 6))
                        .collect::<Vec<_>>(),
                )),
                ..Default::default()
            };
            let (status, summary) = task.outcome(&io);
            assert_eq!(status, StepStatus::Unknown);
            assert!(summary.contains(detail), "{summary}");
            assert_eq!(io.sent.borrow().len(), 1);
        }

        let io = Fake {
            frames: RefCell::new(VecDeque::from([
                login.clone(),
                login.clone(),
                hud(),
                vec![],
                vec![],
                login.clone(),
                login.clone(),
                login,
            ])),
            ..Default::default()
        };
        let (status, summary) = task.outcome(&io);
        assert_eq!(status, StepStatus::Unknown);
        assert!(summary.contains("超时"));
        assert_eq!(io.sent.borrow().len(), 1);
    }

    #[test]
    fn login_stops_at_manual_verification_instead_of_resuming_later() {
        let login = vec![line("鸣潮", 0.5, 0.15), line("点击连接", 0.5, 0.62)];
        let task = serde_json::from_value::<Assist>(combo()).unwrap();
        for text in ["请输入验证码", "请输入密码", "需要授权"] {
            let mut prompt = login.clone();
            prompt.push(line(text, 0.5, 0.50));
            let io = Fake {
                frames: RefCell::new(VecDeque::from([
                    login.clone(),
                    prompt,
                    login.clone(),
                    login.clone(),
                ])),
                ..Default::default()
            };
            assert!(task.run(&io).unwrap_err().contains("辅助已停止"));
            assert!(io.sent.borrow().is_empty());
            assert_eq!(io.frames.borrow().len(), 2);
        }
    }

    #[test]
    fn travel_requires_the_selected_beacon_and_a_specific_travel_button() {
        let options = Options {
            travel: Some(" 北侧 信标 "),
            ..Default::default()
        };
        let mut map = vec![
            line("世界地图", 0.11, 0.07),
            line("北侧信标", 0.82, 0.14),
            line("共鸣信标", 0.80, 0.21),
            line("快速旅行", 0.91, 0.92),
        ];
        assert!(
            matches!(options.action(&map, false).unwrap().input, Input::Click(p) if same(p, (0.91, 0.92)))
        );
        map[1].text = "南侧信标".into();
        assert!(options.action(&map, false).is_none());
        map[1].text = "北侧信标".into();
        map[3].text = "前往".into();
        assert!(options.action(&map, false).is_none());
        map[3].text = "快速旅行".into();
        map.push(line("刚收到一条消息", 0.5, 0.45));
        assert!(options.action(&map, false).is_none());
    }

    #[test]
    fn pickup_respects_named_permissions_and_disallows_other_interactions() {
        let mut lines = hud();
        lines.push(line("F采集药草", 0.69, 0.52));
        let permitted = Pickup {
            echoes: false,
            allow: "菌菇，药草",
            block: "",
        };
        assert!(
            matches!(pickup(&lines, permitted).unwrap().input, Input::Key(key) if key == b'F' as u16)
        );
        assert!(pickup(
            &lines,
            Pickup {
                block: "药草",
                ..permitted
            }
        )
        .is_none());
        lines[2].text = "F购买药草".into();
        assert!(Options {
            pickup: Some(permitted),
            ..Default::default()
        }
        .action(&lines, false)
        .is_none());
        lines[2].text = "F 调查".into();
        assert!(pickup(
            &lines,
            Pickup {
                allow: "调查",
                ..permitted
            }
        )
        .is_none());
        lines[2].text = "F".into();
        lines.push(line("吸收", 0.77, 0.52));
        assert!(pickup(
            &lines,
            Pickup {
                allow: "",
                ..permitted
            }
        )
        .is_none());
        assert!(pickup(
            &lines,
            Pickup {
                echoes: true,
                allow: "",
                block: ""
            }
        )
        .is_some());
        lines.push(line("领取", 0.78, 0.54));
        assert!(pickup(
            &lines,
            Pickup {
                echoes: true,
                allow: "",
                block: ""
            }
        )
        .is_none());
    }

    #[test]
    fn combat_requires_the_same_enemy_hud_and_valid_frame_on_each_input() {
        let io = Fake::default();
        let mut enemy = hud();
        enemy.push(line("Lv. 90 敌人示例", 0.49, 0.08));
        assert!(!combat_step(&io, &hud(), &enemy, 0, true, true).unwrap());
        assert!(combat_step(&io, &enemy, &enemy, 0, true, true).unwrap());
        assert!(combat_step(&io, &enemy, &enemy, 2, true, true).unwrap());
        assert!(combat_step(&io, &enemy, &enemy, 7, true, true).unwrap());
        let mut changed = enemy.clone();
        changed[2].text = "Lv. 91 其他敌人".into();
        assert!(!combat_step(&io, &enemy, &changed, 4, true, true).unwrap());
        let mut alert = enemy.clone();
        alert.push(line("额外选项", 0.54, 0.5));
        assert!(!combat_step(&io, &enemy, &alert, 4, true, true).unwrap());
        assert!(
            matches!(io.sent.borrow().as_slice(), [Input::Click(p), Input::Key(69), Input::Key(82)]
            if same(*p, (0.5, 0.5)))
        );
    }

    #[test]
    fn heavy_attack_is_opt_in_for_independent_and_combined_combat() {
        let auto_combat = json!({"taskId":"auto-combat","params":{
            "durationSeconds": 4, "sampleIntervalMs": 500,
            "useResonanceSkill": true, "useLiberation": false
        }});
        let mut combined = combo();
        combined["params"]["autoCombat"] = json!(true);
        for mut config in [auto_combat, combined] {
            let fight = fight(1, "12000/12000");
            let parse = |value| serde_json::from_value::<Assist>(value).unwrap();
            let game = || Fake {
                frames: RefCell::new(VecDeque::from(vec![fight.clone(); 11])),
                ..Default::default()
            };
            let io = game();
            parse(config.clone()).run(&io).unwrap();
            assert_eq!(io.released.get(), 0);
            assert!(matches!(io.sent.borrow().get(3), Some(Input::Click(_))));
            for ms in [0, 200, 1500] {
                config["params"]["heavyAttackMs"] = json!(ms);
                assert!(parse(config.clone()).validate().is_ok());
            }
            for ms in [1, 199, 1501] {
                config["params"]["heavyAttackMs"] = json!(ms);
                assert!(parse(config.clone()).validate().is_err());
            }
            config["params"]["heavyAttackMs"] = json!(450);
            let io = game();
            parse(config).run(&io).unwrap();
            let sent = io.sent.borrow();
            assert!(matches!(sent.get(2), Some(Input::Key(69))));
            assert!(matches!(sent.get(3), Some(Input::HoldLeft(point, hold))
                if same(*point, (0.5, 0.5)) && *hold == Duration::from_millis(450)));
            assert_eq!(io.released.get(), 1);
        }
    }

    #[test]
    fn heavy_attack_releases_on_fault_and_respects_remaining_combat_time() {
        let input = Input::HoldLeft((0.5, 0.5), Duration::from_millis(750));
        for (fault, message) in [
            (fight(1, "0/12000"), "角色死亡"),
            (vec![line("连接中断", 0.5, 0.5)], "连接异常"),
        ] {
            let io = Fake {
                held_frames: vec![fault],
                ..Default::default()
            };
            let result = input.send_combat(&io, Instant::now() + Duration::from_secs(2));
            assert!(result.unwrap_err().contains(message));
            assert_eq!(io.sent.borrow().len(), 1);
            assert_eq!(io.released.get(), 1);
        }
        let io = Fake::default();
        assert!(input.send_combat(&io, Instant::now()).is_err());
        assert!(io.sent.borrow().is_empty());
        input
            .send_combat(&io, Instant::now() + Duration::from_millis(200))
            .unwrap();
        assert!(matches!(io.sent.borrow().as_slice(), [Input::Click(_)]));
        assert_eq!(io.released.get(), 0);

        let io = Fake {
            cancel_during_hold: true,
            ..Default::default()
        };
        assert_eq!(
            input.send_combat(&io, Instant::now() + Duration::from_secs(2)),
            Err("任务已取消".into())
        );
        assert_eq!(io.released.get(), 1);
    }

    #[test]
    fn rotation_keeps_skill_and_switch_inputs_while_replacing_a_planned_attack() {
        let io = Fake::default();
        let settings = combat::Settings::new(true, true, true, true, "维里奈,守岸人,白芷", 0, 40)
            .unwrap()
            .with_heavy_attack(600)
            .unwrap();
        let mut state = combat::State::new(settings);
        let first = fight(1, "12000/12000");
        let mut actions = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(8);
        for tick in 0..10 {
            let input = state
                .next(&io, &first, &first, Duration::from_millis(tick * 400))
                .unwrap()
                .unwrap();
            input.send_combat(&io, deadline).unwrap();
            actions.push(input);
        }
        assert!(matches!(
            actions.as_slice(),
            [
                Input::Click(_),
                Input::Click(_),
                Input::HoldLeft(_, _),
                Input::Key(82),
                Input::Key(69),
                Input::Key(81),
                Input::Key(32),
                Input::Click(_),
                Input::Click(_),
                Input::Key(50)
            ]
        ));
        assert_eq!(io.released.get(), 1);
        assert!(state.confirm_exit().is_err());
        let second = fight(2, "12000/12000");
        assert!(state
            .next(&io, &first, &second, Duration::from_secs(4))
            .unwrap()
            .is_none());
        assert!(matches!(
            state
                .next(&io, &second, &second, Duration::from_secs(4))
                .unwrap(),
            Some(Input::Key(81))
        ));
        assert!(state.confirm_exit().is_ok());
    }

    #[test]
    fn configured_rotation_sends_its_own_combo_only_after_two_frames_confirm_the_swap() {
        let settings =
            combat::Settings::new(true, true, true, true, "维里奈，守岸人，白芷", 0, 40).unwrap();
        let io = Fake::default();
        let mut state = combat::State::new(settings);
        let first = fight(1, "12000/12000");
        let second = fight(2, "16000/16000");
        let mut actions = Vec::new();
        for tick in 0..10 {
            actions.push(
                state
                    .next(&io, &first, &first, Duration::from_millis(tick * 400))
                    .unwrap()
                    .unwrap(),
            );
        }
        assert!(matches!(
            actions.as_slice(),
            [
                Input::Click(_),
                Input::Click(_),
                Input::Click(_),
                Input::Key(82),
                Input::Key(69),
                Input::Key(81),
                Input::Key(32),
                Input::Click(_),
                Input::Click(_),
                Input::Key(50)
            ]
        ));
        let at = Duration::from_secs(4);
        assert!(state.next(&io, &first, &first, at).unwrap().is_none());
        assert!(state.next(&io, &first, &second, at).unwrap().is_none());
        assert!(matches!(
            state.next(&io, &second, &second, at).unwrap(),
            Some(Input::Key(81))
        ));
        let mut cooldown = second.clone();
        cooldown.push(line("3.7", 0.94, 0.90));
        assert!(matches!(
            state.next(&io, &second, &cooldown, at).unwrap(),
            Some(Input::Key(69))
        ));
    }

    #[test]
    fn dedicated_team_rotates_from_encore_burst_to_verina_and_sanhua() {
        use combat::{Element, Frame};

        let io = Fake::default();
        let settings = combat::Settings::new(true, true, true, true, "安可，维里奈，散华", 2, 40)
            .unwrap()
            .with_heavy_attack(900)
            .unwrap();
        let mut state = combat::State::new(settings);
        let frame = |slot| Frame::from(fight(slot, "12000/12000"));
        let encore = frame(1);
        let mut burst = encore.clone();
        burst.lines.push(line("16.4", 0.94, 0.90));
        let verina = frame(2);
        let verina_full = Frame {
            concerto: Some(Element::Spectro),
            ..verina.clone()
        };
        let sanhua = frame(3);
        let mut ice = Frame {
            concerto: Some(Element::Glacio),
            ..sanhua.clone()
        };
        ice.lines.push(line("14.9", 0.94, 0.90));

        let mut next = |before: &Frame, now: &Frame, millis| {
            state
                .next_frame(&io, before, now, Duration::from_millis(millis))
                .unwrap()
        };
        assert!(matches!(next(&encore, &encore, 0), Some(Input::Key(82))));
        assert!(next(&encore, &burst, 500).is_none());
        assert!(matches!(next(&burst, &burst, 1000), Some(Input::Key(69))));
        assert!(matches!(next(&burst, &burst, 1500), Some(Input::Click(_))));
        assert!(matches!(next(&burst, &burst, 9500), Some(Input::Key(50))));

        assert!(next(&burst, &verina_full, 10_000).is_none());
        assert!(matches!(
            next(&verina, &verina_full, 10_500),
            Some(Input::Click(_))
        ));
        assert!(matches!(
            next(&verina_full, &verina_full, 11_000),
            Some(Input::Key(51))
        ));

        assert!(next(&verina_full, &sanhua, 11_500).is_none());
        assert!(matches!(
            next(&sanhua, &sanhua, 12_000),
            Some(Input::Key(82))
        ));
        assert!(next(&sanhua, &ice, 12_500).is_none());
        let heavy = next(&ice, &ice, 13_000).unwrap();
        assert!(matches!(heavy, Input::HoldLeft(_, hold) if hold == Duration::from_millis(900)));
        heavy
            .send_combat(&io, Instant::now() + Duration::from_secs(3))
            .unwrap();
        assert_eq!(io.released.get(), 1);

        ice.lines.push(line("7.0", 0.84, 0.90));
        assert!(matches!(next(&ice, &ice, 14_500), Some(Input::Key(81))));
        assert!(matches!(next(&ice, &ice, 15_000), Some(Input::Click(_))));
        assert!(matches!(next(&ice, &ice, 15_500), Some(Input::Key(49))));
        assert!(next(&ice, &burst, 16_000).is_none());
        assert!(matches!(next(&burst, &burst, 16_500), Some(Input::Key(69))));
        assert!(state.confirm_exit().is_ok());
        let messages = io.messages.borrow();
        for expected in ["进入爆发窗口", "已确认协奏满", "尝试长按破冰", "栏位 3 → 1"]
        {
            assert!(messages.iter().any(|message| message.contains(expected)));
        }
    }

    #[test]
    fn missing_or_single_frame_cooldown_does_not_trigger_character_followup() {
        for (slot, fallback) in [(1, b'E'), (3, b'E')] {
            let io = Fake::default();
            let settings =
                combat::Settings::new(true, true, false, true, "安可,维里奈,散华", 0, 40)
                    .unwrap()
                    .with_heavy_attack(900)
                    .unwrap();
            let mut state = combat::State::new(settings);
            let view = fight(slot, "12000/12000");
            let mut spurious = view.clone();
            spurious.push(line("7.6", 0.94, 0.90));
            assert!(matches!(
                state.next(&io, &view, &view, Duration::ZERO).unwrap(),
                Some(Input::Key(82))
            ));
            assert!(state
                .next(&io, &view, &spurious, Duration::from_millis(500))
                .unwrap()
                .is_none());
            assert!(matches!(
                state.next(&io, &spurious, &view, Duration::from_secs(4)).unwrap(),
                Some(Input::Key(key)) if key == u16::from(fallback)
            ));
            assert!(io
                .messages
                .borrow()
                .iter()
                .any(|message| message.contains("未确认共鸣解放")));
        }
    }

    #[test]
    fn combat_heals_only_stable_low_health_and_waits_for_a_verified_return() {
        let io = Fake::default();
        let settings = combat::Settings::new(true, true, false, false, "", 3, 40).unwrap();
        let mut state = combat::State::new(settings);
        let healthy = fight(1, "12000/12000");
        let wounded = fight(1, "4000/12000");
        let healer = fight(3, "15000/15000");
        let restored = fight(1, "7000/12000");
        let elapsed = Duration::ZERO;
        let mut next = |previous: &[Line], current: &[Line]| {
            state.next(&io, previous, current, elapsed).unwrap()
        };
        assert!(matches!(next(&healthy, &wounded), Some(Input::Click(_))));
        assert!(matches!(next(&wounded, &wounded), Some(Input::Key(51))));
        assert!(next(&wounded, &healer).is_none());
        assert!(matches!(next(&healer, &healer), Some(Input::Key(69))));
        assert!(matches!(next(&healer, &healer), Some(Input::Key(82))));
        assert!(matches!(next(&healer, &healer), Some(Input::Key(49))));
        assert!(next(&healer, &restored).is_none());
        assert!(matches!(next(&restored, &restored), Some(Input::Click(_))));
        assert!(state.finish().is_ok());
    }

    #[test]
    fn verina_treats_low_health_before_resuming_the_dedicated_rotation() {
        use combat::{Element, Frame};

        let io = Fake::default();
        let settings =
            combat::Settings::new(true, true, true, true, "安可,维里奈,散华", 2, 40).unwrap();
        let mut state = combat::State::new(settings);
        let healthy = Frame::from(fight(1, "12000/12000"));
        let wounded = Frame::from(fight(1, "4000/12000"));
        let restored = Frame::from(fight(1, "7200/12000"));
        let mut healer = Frame {
            concerto: Some(Element::Spectro),
            ..fight(2, "16000/16000").into()
        };
        healer.lines.push(line("5.0", 0.94, 0.90));
        let mut next = |before: &Frame, now: &Frame, tick: u64| {
            state
                .next_frame(&io, before, now, Duration::from_millis(tick * 500))
                .unwrap()
        };

        assert!(matches!(next(&healthy, &healthy, 0), Some(Input::Key(82))));
        assert!(next(&healthy, &wounded, 1).is_none());
        assert!(matches!(next(&wounded, &wounded, 2), Some(Input::Key(50))));
        assert!(next(&wounded, &healer, 3).is_none());
        assert!(matches!(next(&healer, &healer, 4), Some(Input::Key(69))));
        assert!(matches!(next(&healer, &healer, 5), Some(Input::Key(32))));
        assert!(matches!(next(&healer, &healer, 6), Some(Input::Click(_))));
        assert!(matches!(next(&healer, &healer, 7), Some(Input::Click(_))));
        assert!(matches!(next(&healer, &healer, 8), Some(Input::Key(49))));
        assert!(next(&healer, &restored, 9).is_none());
        assert!(matches!(
            next(&restored, &restored, 10),
            Some(Input::Key(82))
        ));
        assert!(state.confirm_exit().is_ok());
        assert!(io
            .messages
            .borrow()
            .iter()
            .any(|message| message.contains("血量 33% → 60%")));
    }

    #[test]
    fn uncertain_party_and_unacknowledged_swap_send_no_more_inputs() {
        let io = Fake::default();
        let settings = || combat::Settings::new(true, false, false, false, "", 3, 40).unwrap();
        let mut state = combat::State::new(settings());
        let first = fight(1, "4000/12000");
        let mut unreadable = first.clone();
        unreadable.pop();
        assert!(state
            .next(&io, &unreadable, &unreadable, Duration::ZERO)
            .unwrap()
            .is_none());
        assert!(state
            .next(&io, &unreadable, &unreadable, Duration::from_secs(12))
            .err()
            .unwrap()
            .contains("队伍栏"));

        let mut state = combat::State::new(settings());
        assert!(matches!(
            state.next(&io, &first, &first, Duration::ZERO).unwrap(),
            Some(Input::Key(51))
        ));
        assert!(state
            .next(&io, &first, &first, Duration::from_secs(4))
            .unwrap()
            .is_none());
        assert!(state
            .next(&io, &first, &first, Duration::from_secs(8))
            .err()
            .unwrap()
            .contains("切至 3"));
    }

    #[test]
    fn combat_stops_before_further_input_on_death_or_abnormal_screen() {
        let enemy = fight(1, "12000/12000");
        let mut defeat = fight(1, "0/12000");
        let io = Fake::default();
        for (frame, reason) in [
            (defeat.as_slice(), "角色死亡"),
            (&[line("连接中断", 0.5, 0.50)][..], "连接异常"),
        ] {
            assert!(!combat_step(&io, &enemy, frame, 2, true, false).unwrap());
            assert!(combat_step(&io, frame, frame, 2, true, false)
                .unwrap_err()
                .contains(reason));
        }
        defeat[1].text = "3000/12000".into();
        defeat.push(line("是否复苏该角色？", 0.5, 0.45));
        assert!(combat_step(&io, &defeat, &defeat, 2, true, false).is_err());
        assert!(io.sent.borrow().is_empty());
    }

    #[test]
    fn combat_reports_unverified_switch_or_return_when_the_encounter_ends() {
        let io = Fake::default();
        let wounded = fight(1, "4000/12000");
        let healer = fight(3, "15000/15000");
        let outside = hud();
        let elapsed = Duration::ZERO;
        for at_healer in [false, true] {
            let settings = combat::Settings::new(true, false, false, false, "", 3, 40).unwrap();
            let mut state = combat::State::new(settings);
            assert!(matches!(
                state.next(&io, &wounded, &wounded, elapsed).unwrap(),
                Some(Input::Key(51))
            ));
            let last_battle = if at_healer {
                assert!(matches!(
                    state.next(&io, &healer, &healer, elapsed).unwrap(),
                    Some(Input::Key(69))
                ));
                &healer
            } else {
                &wounded
            };
            assert!(state
                .next(&io, last_battle, &outside, elapsed)
                .unwrap()
                .is_none());
            assert!(state
                .next(&io, &outside, &outside, elapsed)
                .err()
                .unwrap()
                .contains("请手动核对当前队伍栏位"));
            assert!(state.finish().is_err());
        }
    }

    #[test]
    fn mouse_reset_sends_one_window_move_on_a_stable_world() {
        let mut modal = hud();
        modal.push(line("未知提示", 0.5, 0.55));
        let io = Fake {
            frames: RefCell::new(VecDeque::from([modal.clone(), modal, hud(), hud(), hud()])),
            ..Default::default()
        };
        let task = Assist::ResetMouse {
            duration_seconds: 2,
            sample_interval_ms: 400,
        };
        assert!(task.run(&io).unwrap().contains("鼠标复位 1 次"));
        assert!(matches!(io.sent.borrow().as_slice(), [Input::Move(p)] if same(*p, (0.5, 0.5))));
    }
}
