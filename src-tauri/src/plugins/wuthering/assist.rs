use super::{compact, has, same, world, Control, Line, Point};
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
    },
}

#[derive(Default)]
struct Options<'a> {
    login: bool,
    dialog: bool,
    travel: Option<&'a str>,
    pickup: Option<Pickup<'a>>,
    combat: Option<Combat>,
    mouse: bool,
}

#[derive(Clone, Copy)]
struct Pickup<'a> {
    echoes: bool,
    allow: &'a str,
    block: &'a str,
}

#[derive(Clone, Copy)]
struct Combat {
    skill: bool,
    liberation: bool,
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
            Self::AutoLogin { .. } => options.login = true,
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
            Self::AutoCombat {
                use_resonance_skill,
                use_liberation,
                ..
            } => {
                options.combat = Some(Combat {
                    skill: *use_resonance_skill,
                    liberation: *use_liberation,
                });
            }
            Self::ResetMouse { .. } => options.mouse = true,
            Self::Combined {
                auto_login,
                skip_dialog,
                fast_travel,
                auto_pickup,
                auto_combat,
                reset_mouse,
                destination,
                pick_up_echoes,
                allow_list,
                block_list,
                use_resonance_skill,
                use_liberation,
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
                options.combat = auto_combat.then_some(Combat {
                    skill: *use_resonance_skill,
                    liberation: *use_liberation,
                });
                options.mouse = *reset_mouse;
            }
        }
        options
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        let (seconds, interval) = self.timing();
        if !(2..=3600).contains(&seconds) {
            return Err("辅助时长须为 2 至 3600 秒".into());
        }
        if !(300..=3000).contains(&interval) || interval >= seconds * 1000 {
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
        Ok(())
    }

    pub(super) fn run(&self, io: &impl Control) -> Result<String, String> {
        self.validate()?;
        let (seconds, interval_ms) = self.timing();
        let interval = Duration::from_millis(interval_ms);
        let start = Instant::now();
        let limit = Duration::from_secs(seconds);
        let options = self.options();
        let mut counts = [0; Kind::NAMES.len()];
        let mut last = None;
        io.progress(&format!("正在观察辅助画面，最长 {seconds} 秒"));
        let mut previous = options.observe(&io.read(false)?, 0)?;

        for _ in 0..(seconds * 1000 / interval_ms) {
            if limit.saturating_sub(start.elapsed()) <= interval {
                break;
            }
            io.wait(interval_ms)?;
            if start.elapsed() >= limit {
                break;
            }
            let turn = counts[Kind::Combat as usize] as usize;
            let current = options.observe(&io.read(false)?, turn)?;
            if start.elapsed() >= limit {
                break;
            }
            if let Some(action) = confirmed(&previous, &current) {
                if action.kind == Kind::Combat
                    || !last.as_ref().is_some_and(|old| action.matches(old))
                {
                    action.send(io)?;
                    let count = &mut counts[action.kind as usize];
                    if *count == 0 {
                        io.progress(&format!("已向游戏窗口发送{}操作", action.kind.name()));
                    }
                    *count += 1;
                    last = Some(action.clone());
                }
            } else if previous.is_none() && current.is_none() {
                // 让短暂的 OCR 漏读保持一次性操作锁定，等界面确实离开再重新触发。
                last = None;
            }
            previous = current;
        }
        io.wait(0)?;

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
enum Input {
    Click(Point),
    Key(u16),
    Move(Point),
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
        match self.input {
            Input::Click(point) => io.click(point),
            Input::Key(key) => io.key(key),
            Input::Move(point) => io.move_to(point),
        }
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

fn blocked(lines: &[Line]) -> bool {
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

fn clear_center(lines: &[Line], allowed: &[&Line]) -> bool {
    lines.iter().all(|line| {
        !(0.34..0.67).contains(&line.x)
            || !(0.28..0.74).contains(&line.y)
            || allowed.iter().any(|known| std::ptr::eq(*known, line))
    })
}

fn login(lines: &[Line]) -> Option<Action> {
    const LABELS: &[&str] = &["点击连接", "点击进入", "进入游戏", "开始游戏", "登录"];
    let target = find_button(lines, LABELS, 0.34..0.95, 0.42..0.98)?;
    let screen = lines.iter().any(|line| {
        let text = compact(line);
        (text == "鸣潮" && line.y < 0.40)
            || (line.y > 0.70 && matches!(text.as_str(), "切换账号" | "切换账户" | "选择服务器"))
    });
    (screen && !world(lines) && clear_center(lines, &[target]))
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

fn health_number(text: &str) -> Option<u32> {
    let (left, right) = text.split_once('/')?;
    let (current, total): (u32, u32) = (left.parse().ok()?, right.parse().ok()?);
    (current <= total && total >= 100).then_some(current)
}

pub(super) fn play_hud(lines: &[Line]) -> bool {
    world(lines)
        && lines.iter().any(|line| {
            (0.32..0.68).contains(&line.x)
                && (0.83..0.995).contains(&line.y)
                && health_number(&compact(line).replace(',', "")).is_some_and(|hp| hp > 0)
        })
}

fn name_in(list: &str, item: &str) -> bool {
    !item.is_empty()
        && list
            .split([',', '，'])
            .any(|name| without_space(name) == item)
}

fn is_f_key(line: &Line) -> bool {
    (0.49..0.79).contains(&(line.x - line.width / 2.0))
        && (0.30..0.74).contains(&line.y)
        && line.height < 0.075
        && line.text.trim().strip_prefix('F').is_some_and(|rest| {
            let next = rest.trim_start().chars().next();
            next.is_none_or(|ch| matches!(ch, ':' | '：' | '\u{3400}'..='\u{9fff}'))
                || rest.starts_with(char::is_whitespace)
        })
}

fn f_prompt(lines: &[Line]) -> Option<(&Line, &Line, String)> {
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

fn combat_action(lines: &[Line], combat: Combat, turn: usize) -> Option<Action> {
    let target = unique(lines.iter().filter(|line| enemy_label(line)))?;
    if !clear_center(lines, &[]) {
        return None;
    }
    // 每拍最多输入一次，重新确认敌方 HUD 后再继续，防止战斗结束后将技能送到其他界面。
    let input = if combat.liberation && turn % 12 == 7 {
        Input::Key(b'R' as u16)
    } else if combat.skill && turn % 4 == 2 {
        Input::Key(b'E' as u16)
    } else {
        Input::Click((0.5, 0.5))
    };
    Some(Action {
        kind: Kind::Combat,
        position: point(target),
        evidence: compact(target),
        input,
    })
}

/// `true` 只表示已发送这一拍战斗输入。调用方需独立核验挑战结果，并限定自己的观察时长。
pub(super) fn combat_step(
    io: &impl Control,
    previous: &[Line],
    current: &[Line],
    turn: usize,
    use_resonance_skill: bool,
    use_liberation: bool,
) -> Result<bool, String> {
    let action = |lines| {
        if blocked(lines) || !play_hud(lines) {
            return None;
        }
        combat_action(
            lines,
            Combat {
                skill: use_resonance_skill,
                liberation: use_liberation,
            },
            turn,
        )
    };
    let previous = action(previous);
    let current = action(current);
    let Some(action) = confirmed(&previous, &current) else {
        return Ok(false);
    };
    action.send(io)?;
    Ok(true)
}

impl Options<'_> {
    fn observe(&self, lines: &[Line], turn: usize) -> Result<Option<Action>, String> {
        if self.login
            && (has(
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
                .any(|line| matches!(compact(line).trim_end_matches([':', '：']), "密码" | "授权")))
        {
            return Err("登录需要人工验证、凭据或授权，辅助已停止".into());
        }
        Ok(self.action(lines, turn))
    }

    fn action(&self, lines: &[Line], turn: usize) -> Option<Action> {
        if blocked(lines) {
            return None;
        }
        if play_hud(lines) {
            if lines.iter().any(enemy_label) {
                return self
                    .combat
                    .and_then(|options| combat_action(lines, options, turn));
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
        sent: RefCell<Vec<Input>>,
        cancel_on_wait: bool,
    }

    impl Control for Fake {
        fn read(&self, _: bool) -> Result<Vec<Line>, String> {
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

        fn move_to(&self, point: Point) -> Result<(), String> {
            self.sent.borrow_mut().push(Input::Move(point));
            Ok(())
        }

        fn progress(&self, _: &str) {}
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
        config = combo();
        for key in ["autoLogin", "skipDialog", "autoPickup"] {
            config["params"][key] = json!(false);
        }
        assert!(parse(config.clone()).is_err());
        config["params"]["unexpected"] = json!(true);
        assert!(serde_json::from_value::<Assist>(config).is_err());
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
        assert!(task.run(&io).unwrap().contains("未连续识别"));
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
            matches!(options.action(&map, 0).unwrap().input, Input::Click(p) if same(p, (0.91, 0.92)))
        );
        map[1].text = "南侧信标".into();
        assert!(options.action(&map, 0).is_none());
        map[1].text = "北侧信标".into();
        map[3].text = "前往".into();
        assert!(options.action(&map, 0).is_none());
        map[3].text = "快速旅行".into();
        map.push(line("刚收到一条消息", 0.5, 0.45));
        assert!(options.action(&map, 0).is_none());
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
        .action(&lines, 0)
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
