use super::{
    assist::{combat, play_hud, Assist},
    compact, daily, daily_page,
    farm::Farm,
    has, run_check, same, Check, Control, Line, Point,
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::HashSet,
    fmt,
    time::{Duration, Instant},
};

const INTERVAL_MS: u64 = 700;

#[derive(Debug, Deserialize, PartialEq)]
#[serde(
    tag = "taskId",
    content = "params",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Accounts {
    MultiAccountDaily {
        switch_timeout_seconds: u64,
        claim_goals: bool,
        claim_milestones: bool,
        accounts: Vec<AccountCard>,
    },
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct AccountCard {
    login_hint: String,
    uid_suffix: String,
    use_shared: bool,
    claim_goals: bool,
    claim_milestones: bool,
    tasks: Vec<AccountTask>,
}

impl fmt::Debug for AccountCard {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountCard")
            .field("tasks", &self.tasks.len())
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AccountTask {
    id: String,
    task_id: String,
    params: Value,
}

struct AccountPlan<'a> {
    hint: String,
    suffix: &'a str,
    goals: bool,
    milestones: bool,
    tasks: Vec<Check>,
}

fn compatible(check: &Check) -> bool {
    match check {
        Check::ProbeWindow { .. }
        | Check::InspectDaily { .. }
        | Check::ReviewRewards { .. }
        | Check::ClaimDaily {
            auto_navigate: true,
            ..
        }
        | Check::Assist(
            Assist::SkipDialog { .. }
            | Assist::AutoPickup { .. }
            | Assist::AutoCombat { .. }
            | Assist::ResetMouse { .. }
            | Assist::Combined {
                duration_seconds: 1..,
                auto_login: false,
                fast_travel: false,
                ..
            },
        ) => true,
        Check::Farm(Farm::Boss {
            travel_mode,
            approach_target,
            ..
        }) => !approach_target && travel_mode != "当前位置",
        Check::Farm(
            Farm::NightmareNest {
                approach_target, ..
            }
            | Farm::Tacet {
                approach_target, ..
            }
            | Farm::Forgery {
                approach_target, ..
            }
            | Farm::Simulation {
                approach_target, ..
            }
            | Farm::Cultivation {
                approach_target, ..
            },
        ) => !approach_target,
        Check::Farm(Farm::WeeklyGarden { .. }) => true,
        _ => false,
    }
}

impl Accounts {
    pub(super) fn name(&self) -> &'static str {
        "多账号日常"
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        self.prepare(false).map(|_| ())
    }

    pub(super) fn validate_template(&self) -> Result<(), String> {
        self.prepare(true).map(|_| ())
    }

    fn prepare(&self, template: bool) -> Result<(u64, Vec<AccountPlan<'_>>), String> {
        let Self::MultiAccountDaily {
            switch_timeout_seconds,
            claim_goals,
            claim_milestones,
            accounts,
        } = self;
        if !(20..=120).contains(switch_timeout_seconds) {
            return Err("每个账号的切换时限须为 20 至 120 秒".into());
        }
        if accounts.len() > 8 || (!template && accounts.is_empty()) {
            return Err("多账号日常须配置 1 至 8 张账号卡".into());
        }
        let mut seen_hints = HashSet::new();
        let mut seen_suffixes = HashSet::new();
        let mut plans = Vec::with_capacity(accounts.len());
        for (index, card) in accounts.iter().enumerate() {
            let label = format!("账号卡 {}", index + 1);
            let hint = masked_hint(&card.login_hint)
                .ok_or_else(|| format!("{label}须填写客户端显示的脱敏手机号或邮箱"))?;
            if !seen_hints.insert(hint.to_ascii_lowercase()) {
                return Err(format!("{label}的脱敏账号与前面的账号重复"));
            }
            if card.uid_suffix.len() != 6 || !card.uid_suffix.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!("{label}的 UID 尾号须填写 6 位数字"));
            }
            if !seen_suffixes.insert(card.uid_suffix.as_str()) {
                return Err(format!("{label}的 UID 尾号与前面的账号重复"));
            }
            let (goals, milestones) = if card.use_shared {
                (*claim_goals, *claim_milestones)
            } else {
                (card.claim_goals, card.claim_milestones)
            };
            if !(goals || milestones || !card.tasks.is_empty()) {
                return Err(format!("{label}须启用一种日常奖励或添加任务"));
            }
            if card.tasks.len() > 8 {
                return Err(format!("{label}最多可添加 8 个任务"));
            }
            let mut tasks = Vec::with_capacity(card.tasks.len());
            let mut ids = HashSet::new();
            for (task_index, task) in card.tasks.iter().enumerate() {
                let row = format!("{label}的第 {} 项附加任务", task_index + 1);
                if task.task_id == "multi-account-daily" {
                    return Err(format!("{row}不能嵌套多账号日常"));
                }
                if task.id.trim().is_empty()
                    || task.id.len() > 128
                    || task.id.chars().any(char::is_control)
                    || !ids.insert(task.id.as_str())
                {
                    return Err(format!("{row}的行标识无效或重复"));
                }
                let check = Check::parse(&task.task_id, &task.params)
                    .map_err(|_| format!("{row}的类型或参数无效"))?;
                if !compatible(&check) {
                    return Err(format!(
                        "{row}的类型或参数无法在切号后独立运行，请选择可从大世界开始的设置"
                    ));
                }
                tasks.push(check);
            }
            plans.push(AccountPlan {
                hint,
                suffix: &card.uid_suffix,
                goals,
                milestones,
                tasks,
            });
        }
        Ok((*switch_timeout_seconds, plans))
    }

    pub(super) fn run(&self, io: &impl Control) -> Result<String, String> {
        let (seconds, plans) = self.prepare(false)?;
        let mut results = Vec::with_capacity(plans.len());
        for (index, plan) in plans.iter().enumerate() {
            let label = format!("账号 {}/{}", index + 1, plans.len());
            io.progress(&format!("{label} 正在核对身份"));
            let result = run_account(io, plan, seconds, &label, index + 1 < plans.len());
            match result {
                Ok(summary) => results.push(format!("{label} · {summary}")),
                Err(error) => {
                    results.push(format!("{label} · {error}"));
                    return Err(results.join("\n"));
                }
            }
        }
        Ok(results.join("\n"))
    }
}

fn masked_hint(text: &str) -> Option<String> {
    if text.chars().count() > 60 || text.chars().any(char::is_control) {
        return None;
    }
    let clean: String = text
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .map(|ch| if ch == '＊' { '*' } else { ch })
        .collect();
    let (prefix, rest) = clean.split_once('*')?;
    let suffix = rest.trim_start_matches('*');
    if rest.len() - suffix.len() < 2 || suffix.contains('*') {
        return None;
    }
    let phone = prefix.len() == 3
        && suffix.len() == 4
        && prefix
            .bytes()
            .chain(suffix.bytes())
            .all(|b| b.is_ascii_digit());
    let email = suffix.split_once('@').is_some_and(|(suffix, domain)| {
        !prefix.is_empty()
            && prefix.len() <= 4
            && suffix.len() <= 4
            && prefix
                .bytes()
                .chain(suffix.bytes())
                .all(|b| b.is_ascii_alphanumeric())
            && domain
                .split_once('.')
                .is_some_and(|(name, ending)| !name.is_empty() && !ending.is_empty())
            && domain
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    });
    (phone || email).then_some(clean)
}

fn observed_uid(lines: &[Line]) -> Result<Option<String>, String> {
    let mut readings = lines.iter().filter_map(|line| {
        if line.x < 0.71 || line.y < 0.84 {
            return None;
        }
        let text = compact(line).to_ascii_uppercase();
        text.strip_prefix("UID")
            .map(|number| number.trim_start_matches([':', '：']).to_owned())
    });
    let Some(value) = readings.next() else {
        return Ok(None);
    };
    if !(8..=12).contains(&value.len())
        || !value.bytes().all(|b| b.is_ascii_digit())
        || readings.any(|other| other != value)
    {
        return Err("无法严格识别游戏内 UID".into());
    }
    Ok(Some(value[value.len() - 6..].to_owned()))
}

fn restricted(lines: &[Line]) -> bool {
    has(
        lines,
        &[
            "密码",
            "验证码",
            "安全验证",
            "人机验证",
            "短信验证",
            "人工验证",
            "扫码",
            "二维码",
            "实名认证",
            "人脸识别",
            "手机号",
            "邮箱地址",
            "请输入账号",
            "请输入邮箱",
            "绑定",
            "授权",
            "新设备",
            "注册账号",
            "隐私",
            "用户协议",
            "服务条款",
            "同意",
            "交易",
            "支付",
            "购买",
            "充值",
            "错误",
            "登录失败",
            "异常登录",
            "断开连接",
            "资源更新",
            "公告",
        ],
    )
}

fn select_label<'a>(
    lines: &'a [Line],
    labels: &[&str],
    x: std::ops::Range<f32>,
    y: std::ops::Range<f32>,
) -> Option<&'a Line> {
    let mut matches = lines.iter().filter(|line| {
        x.contains(&line.x)
            && y.contains(&line.y)
            && line.height < 0.08
            && line.width < 0.30
            && labels.contains(&compact(line).trim_end_matches(['?', '？', '。']))
    });
    let target = matches.next()?;
    matches.next().is_none().then_some(target)
}

fn no_unknown_center(lines: &[Line], allowed: impl Fn(&Line) -> bool) -> bool {
    lines.iter().all(|line| {
        !(0.30..0.70).contains(&line.x) || !(0.29..0.76).contains(&line.y) || allowed(line)
    })
}

const RETURN_LABELS: &[&str] = &["返回登录界面", "返回登录页", "返回登录画面"];
const PICKER_HEADERS: &[&str] = &[
    "已登录账号",
    "已保存账号",
    "历史账号",
    "选择已登录账号",
    "选择已保存账号",
];
const LOGIN_LABELS: &[&str] = &[
    "登录",
    "登入",
    "点击连接",
    "点击进入",
    "开始游戏",
    "进入游戏",
];

fn point(line: &Line) -> Point {
    (line.x, line.y)
}

fn return_confirmation(lines: &[Line]) -> Option<Point> {
    let title = select_label(
        lines,
        &[
            "返回登录界面",
            "是否返回登录界面",
            "确定返回登录界面",
            "确认返回登录界面",
            "返回登录页",
            "是否返回登录页",
            "确定返回登录页",
        ],
        0.32..0.68,
        0.29..0.55,
    )?;
    let submit = select_label(lines, &["确认", "确定"], 0.51..0.73, 0.49..0.76)?;
    let cancel = select_label(lines, &["取消"], 0.27..0.50, 0.49..0.76)?;
    if (submit.y - cancel.y).abs() > 0.035
        || submit.y <= title.y
        || !no_unknown_center(lines, |line| {
            [title, submit, cancel]
                .iter()
                .any(|known| std::ptr::eq(*known, line))
        })
    {
        return None;
    }
    Some(point(submit))
}

fn modal_buttons(lines: &[Line]) -> bool {
    lines.iter().any(|line| {
        (0.26..0.74).contains(&line.x)
            && (0.33..0.79).contains(&line.y)
            && matches!(
                compact(line).as_str(),
                "同意" | "确认" | "确定" | "取消" | "继续" | "关闭"
            )
    })
}

fn picker(lines: &[Line], hint: &str) -> Option<State> {
    let header = select_label(lines, PICKER_HEADERS, 0.24..0.76, 0.15..0.54)?;
    let saved_row = |line: &Line| {
        (line.x - header.x).abs() <= 0.22
            && line.y > header.y + 0.035
            && line.y < 0.90
            && line.height < 0.08
            && line.width < 0.31
    };
    if !no_unknown_center(lines, |line| {
        std::ptr::eq(line, header)
            || saved_row(line) && masked_hint(&line.text).is_some()
            || matches!(
                compact(line).as_str(),
                "切换账号" | "添加账号" | "登录其他账号"
            )
    }) {
        return Some(State::Restricted);
    }
    let mut targets = lines
        .iter()
        .filter(|line| saved_row(line) && masked_hint(&line.text).as_deref() == Some(hint));
    let Some(target) = targets.next() else {
        return Some(State::Missing);
    };
    if targets.next().is_some() {
        return Some(State::Missing);
    }
    Some(State::Action(Route::Select, Some(point(target))))
}

fn current_hint(line: &Line) -> Option<String> {
    let text = compact(line);
    let display = text
        .strip_prefix("当前账号")
        .or_else(|| text.strip_prefix("当前账户"));
    masked_hint(display.unwrap_or(&text).trim_start_matches([':', '：']))
}

fn login(lines: &[Line], hint: &str, after_select: bool) -> Option<State> {
    let enter = select_label(lines, LOGIN_LABELS, 0.31..0.95, 0.44..0.98)?;
    let switch = select_label(
        lines,
        &["切换账号", "切换账户", "历史账号", "已保存账号"],
        0.22..0.95,
        0.35..0.98,
    );
    if switch.is_none() && !has(lines, &["鸣潮", "当前账号", "当前账户"]) {
        return None;
    }
    let mut selected = lines.iter().filter_map(|line| {
        if !(0.27..0.75).contains(&line.x)
            || !(0.26..0.84).contains(&line.y)
            || line.y > enter.y + 0.14
        {
            return None;
        }
        current_hint(line).map(|mask| (line, mask))
    });
    let (selected_line, selected_hint) = selected.next()?;
    if selected.next().is_some()
        || !no_unknown_center(lines, |line| {
            std::ptr::eq(line, enter)
                || std::ptr::eq(line, selected_line)
                || switch.is_some_and(|known| std::ptr::eq(line, known))
                || matches!(
                    compact(line).as_str(),
                    "鸣潮" | "当前账号" | "当前账户" | "服务器"
                )
        })
    {
        return Some(State::Restricted);
    }
    if selected_hint == hint {
        return Some(State::Action(Route::Enter, Some(point(enter))));
    }
    if after_select {
        return Some(State::Missing);
    }
    switch.map(|button| State::Action(Route::Choose, Some(point(button))))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    BackFromGuide,
    BackFromBenefit,
    BackFromTerminal,
    LeaveChallenge,
    OpenTerminal,
    ReturnToLogin,
    ConfirmReturn,
    Choose,
    Select,
    Enter,
}

enum State {
    Waiting,
    Restricted,
    Missing,
    World(String),
    Action(Route, Option<Point>),
}

fn scene(
    lines: &[Line],
    hint: &str,
    after_select: bool,
    after_enter: bool,
) -> Result<State, String> {
    if restricted(lines) {
        return Ok(State::Restricted);
    }
    if let Some(point) = return_confirmation(lines) {
        return Ok(State::Action(Route::ConfirmReturn, Some(point)));
    }
    if modal_buttons(lines) {
        return Ok(State::Restricted);
    }
    if daily_page(lines) {
        return Ok(State::Action(Route::BackFromGuide, None));
    }
    let return_link = select_label(lines, RETURN_LABELS, 0.01..0.46, 0.64..0.99);
    if let Some(link) = return_link {
        if select_label(lines, &["终端", "菜单"], 0.02..0.44, 0.02..0.23).is_some()
            && has(lines, &["设置", "退出游戏"])
            && no_unknown_center(lines, |line| {
                matches!(compact(line).as_str(), "设置" | "终端" | "菜单")
            })
        {
            return Ok(State::Action(Route::ReturnToLogin, Some(point(link))));
        }
    }
    if let Some(state) = picker(lines, hint).or_else(|| login(lines, hint, after_select)) {
        return Ok(state);
    }
    if play_hud(lines) {
        if !no_unknown_center(lines, |_| false) {
            return Ok(State::Restricted);
        }
        if after_enter {
            if let Some(suffix) = observed_uid(lines)? {
                return Ok(State::World(suffix));
            }
        } else if observed_uid(lines)?.is_some() {
            return Ok(State::Action(Route::OpenTerminal, None));
        }
    }
    Ok(State::Waiting)
}

fn stable_action(previous: &State, current: &State) -> Option<(Route, Option<Point>)> {
    let (State::Action(old, before), State::Action(new, after)) = (previous, current) else {
        return None;
    };
    let stable_location = match (before, after) {
        (Some(a), Some(b)) => same(*a, *b),
        (None, None) => true,
        _ => false,
    };
    (*old == *new && stable_location).then_some((*new, *after))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Menu {
    Guide,
    Benefit,
    Terminal,
}

fn return_menu(lines: &[Line], flow: bool) -> Option<Menu> {
    let guide_title = select_label(lines, &["索拉指南", "索拉指引"], 0.02..0.39, 0.02..0.18);
    let guide_section = has(
        lines,
        &[
            "活跃度",
            "周期挑战",
            "残象探寻",
            "养成指南",
            "周常乐园",
            "无音区",
            "凝素领域",
            "模拟领域",
        ],
    ) || flow
        && has(
            lines,
            &[
                "素材获取",
                "资源获取",
                "强化资源",
                "周度游历",
                "培养目标",
                "梦魇祓除",
            ],
        );
    if (!flow || !play_hud(lines)) && (daily_page(lines) || guide_title.is_some() && guide_section)
    {
        return Some(Menu::Guide);
    }
    if super::benefits::can_close(lines) {
        return Some(
            if select_label(lines, &["终端", "菜单"], 0.02..0.44, 0.02..0.23).is_some() {
                Menu::Terminal
            } else {
                Menu::Benefit
            },
        );
    }
    None
}

pub(super) fn flow_menu(first: &[Line], second: &[Line]) -> Option<Menu> {
    let menu = return_menu(first, true)?;
    (return_menu(second, true) == Some(menu)).then_some(menu)
}

fn return_path(lines: &[Line], flow: bool) -> Result<State, String> {
    if modal_buttons(lines)
        || has(
            lines,
            &[
                "挑战失败",
                "挑战进行中",
                "尚未完成",
                "未获得奖励",
                "放弃挑战",
                "是否退出",
                "消耗波片",
                "确认消耗",
            ],
        )
    {
        return Ok(State::Restricted);
    }
    if !play_hud(lines)
        && select_label(
            lines,
            &[
                "挑战成功",
                "挑战完成",
                "挑战达成",
                "挑战胜利",
                "击败成功",
                "领取成功",
                "获得奖励",
                "获得物品",
            ],
            0.16..0.84,
            0.03..0.52,
        )
        .is_some()
    {
        if let Some(exit) = select_label(
            lines,
            &["退出挑战", "离开挑战", "返回大世界"],
            0.02..0.98,
            0.55..0.99,
        ) {
            return Ok(State::Action(Route::LeaveChallenge, Some(point(exit))));
        }
    }
    if let Some(menu) = return_menu(lines, flow) {
        let route = match menu {
            Menu::Guide => Route::BackFromGuide,
            Menu::Benefit => Route::BackFromBenefit,
            Menu::Terminal => Route::BackFromTerminal,
        };
        return Ok(State::Action(route, None));
    }
    if play_hud(lines) {
        if !no_unknown_center(lines, |_| false) || flow && flow_challenge_hud(lines) {
            return Ok(State::Restricted);
        }
        if let Some(suffix) = observed_uid(lines)? {
            return Ok(State::World(suffix));
        }
    }
    Ok(State::Waiting)
}

fn return_to_world(io: &impl Control, suffix: &str, seconds: u64) -> Result<(), String> {
    restore_world(io, Some(suffix), seconds)
}

pub(super) fn restore_world(
    io: &impl Control,
    suffix: Option<&str>,
    seconds: u64,
) -> Result<(), String> {
    restore(io, suffix, seconds, false)
}

pub(super) fn flow_challenge_hud(lines: &[Line]) -> bool {
    has(
        lines,
        &[
            "副本内",
            "挑战中",
            "挑战进度",
            "继续挑战",
            "再次挑战",
            "挑战成功",
            "退出挑战",
            "领取挑战奖励",
            "前往下半海域",
        ],
    )
}

pub(super) fn restore_flow_world(io: &impl Control, seconds: u64) -> Result<(), String> {
    restore(io, None, seconds, true)
}

fn restore(
    io: &impl Control,
    suffix: Option<&str>,
    seconds: u64,
    flow: bool,
) -> Result<(), String> {
    let started = Instant::now();
    let limit = Duration::from_secs(seconds);
    let interval = Duration::from_millis(INTERVAL_MS);
    let mut previous = State::Waiting;
    let mut left_challenge = false;
    let mut closed_guide = false;
    let mut closed_benefit = false;
    let mut closed_terminal = false;
    for _ in 0..=seconds * 1000 / INTERVAL_MS {
        if started.elapsed() >= limit {
            break;
        }
        let lines = io.read(false)?;
        if restricted(&lines) {
            return Err("返回大世界时遇到登录、更新或交易提示，已停止".into());
        }
        let current = return_path(&lines, flow)?;
        if matches!(current, State::Restricted) {
            return Err("返回大世界时遇到未核对的提示，已暂停后续任务".into());
        }
        if flow && matches!(current, State::Action(Route::LeaveChallenge, _)) {
            return Err("当前仍在挑战结算，请在游戏中核对奖励和退出条件".into());
        }
        if started.elapsed() >= limit {
            break;
        }
        if let State::World(value) = &current {
            if suffix.is_some_and(|expected| value != expected) {
                return Err("返回大世界时核对到不同的 UID 尾号".into());
            }
            if matches!(&previous, State::World(old) if old == value) {
                return Ok(());
            }
        }
        match stable_action(&previous, &current) {
            Some((Route::LeaveChallenge, Some(point))) if !left_challenge => {
                io.click(point)?;
                left_challenge = true;
            }
            Some((Route::BackFromGuide, None)) if !closed_guide => {
                if flow {
                    io.preflight()?;
                }
                io.key(0x1b)?;
                closed_guide = true;
            }
            Some((Route::BackFromBenefit, None)) if !closed_benefit => {
                if flow {
                    io.preflight()?;
                }
                io.key(0x1b)?;
                closed_benefit = true;
            }
            Some((Route::BackFromTerminal, None)) if !closed_terminal => {
                if flow {
                    io.preflight()?;
                }
                io.key(0x1b)?;
                closed_terminal = true;
            }
            _ => {}
        }
        previous = current;
        if limit.saturating_sub(started.elapsed()) <= interval {
            break;
        }
        io.wait(INTERVAL_MS)?;
    }
    Err("未能确认当前账号已返回大世界，后续任务已停止".into())
}

fn switch_account(io: &impl Control, plan: &AccountPlan<'_>, seconds: u64) -> Result<(), String> {
    let started = Instant::now();
    let limit = Duration::from_secs(seconds);
    let interval = Duration::from_millis(INTERVAL_MS);
    let mut sent = [false; Route::Enter as usize + 1];
    let mut previous = State::Waiting;
    for _ in 0..=seconds * 1000 / INTERVAL_MS {
        if started.elapsed() >= limit {
            break;
        }
        let lines = io.read(false)?;
        let entered = sent[Route::Enter as usize];
        let current = scene(&lines, &plan.hint, sent[Route::Select as usize], entered)?;
        if matches!(current, State::Restricted) {
            return Err("检测到验证、授权或无法核对的弹窗，需手动检查".into());
        }
        if matches!((&previous, &current), (State::Missing, State::Missing)) {
            return Err("已保存的目标账号缺失、重复，或切换后身份不一致".into());
        }
        if started.elapsed() >= limit {
            break;
        }
        if let (State::World(a), State::World(b)) = (&previous, &current) {
            if a == b {
                return if b == plan.suffix {
                    Ok(())
                } else {
                    Err("游戏内 UID 尾号与账号卡不一致".into())
                };
            }
        }
        if let Some((route, point)) = stable_action(&previous, &current) {
            if entered && route != Route::Enter {
                return Err("进入游戏后出现其他界面，无法确认登录状态".into());
            }
            if !sent[route as usize] {
                if route == Route::ConfirmReturn && !sent[Route::ReturnToLogin as usize] {
                    return Err("登录返回提示的来源不明，需手动检查".into());
                }
                match point {
                    Some(point) => io.click(point)?,
                    None => io.key(0x1b)?,
                }
                sent[route as usize] = true;
            }
        }
        previous = current;
        if limit.saturating_sub(started.elapsed()) <= interval {
            break;
        }
        io.wait(INTERVAL_MS)?;
    }
    Err("切换时限内未能确认目标账号及游戏内 UID，请检查客户端是否显示已保存账号".into())
}

struct Verified<'a, C> {
    io: &'a C,
    suffix: &'a str,
}

impl<C: Control> Verified<'_, C> {
    fn check(&self, lines: &[Line]) -> Result<(), String> {
        if restricted(lines)
            || lines.iter().any(|line| current_hint(line).is_some())
            || has(
                lines,
                &["切换账号", "切换账户", "选择服务器", "点击连接", "开始游戏"],
            )
        {
            return Err("检测到新的登录或验证状态，请重新核对身份".into());
        }
        if observed_uid(lines)?.is_some_and(|suffix| suffix != self.suffix) {
            return Err("观察到游戏内账号变化，账号任务已中止".into());
        }
        Ok(())
    }
}

impl<C: Control> Control for Verified<'_, C> {
    fn preflight(&self) -> Result<(), String> {
        self.io.preflight()
    }
    fn read_combat(&self) -> Result<Vec<Line>, String> {
        Ok(self.read_combat_frame()?.lines)
    }
    fn read_combat_frame(&self) -> Result<combat::Frame, String> {
        let frame = self.io.read_combat_frame()?;
        self.check(&frame.lines)?;
        Ok(frame)
    }
    fn heavy_skill(
        &self,
        key: u16,
        duration: Duration,
        mut observe: impl FnMut(&[Line]) -> Result<(), String>,
    ) -> Result<(), String> {
        self.io.heavy_skill(key, duration, |lines| {
            self.check(lines)?;
            observe(lines)
        })
    }
    fn hold_ability(
        &self,
        key: u16,
        duration: Duration,
        mut observe: impl FnMut(&[Line]) -> Result<(), String>,
    ) -> Result<(), String> {
        self.io.hold_ability(key, duration, |lines| {
            self.check(lines)?;
            observe(lines)
        })
    }
    fn hold_left(
        &self,
        point: Point,
        duration: Duration,
        mut observe: impl FnMut(&[Line]) -> Result<(), String>,
    ) -> Result<(), String> {
        self.io.hold_left(point, duration, |lines| {
            self.check(lines)?;
            observe(lines)
        })
    }
    fn read(&self, score: bool) -> Result<Vec<Line>, String> {
        let lines = self.io.read(score)?;
        self.check(&lines)?;
        Ok(lines)
    }

    fn daily(&self) -> Result<(Vec<Line>, [bool; 5]), String> {
        let (lines, checks) = self.io.daily()?;
        self.check(&lines)?;
        Ok((lines, checks))
    }

    fn wait(&self, ms: u64) -> Result<(), String> {
        self.io.wait(ms)
    }

    fn key(&self, key: u16) -> Result<(), String> {
        self.io.key(key)
    }

    fn click(&self, point: Point) -> Result<(), String> {
        self.io.click(point)
    }
    fn lock_target(&self) -> Result<(), String> {
        self.io.lock_target()
    }

    fn move_to(&self, point: Point) -> Result<(), String> {
        self.io.move_to(point)
    }

    fn scroll(&self, point: Point, detents: i16) -> Result<(), String> {
        self.io.scroll(point, detents)
    }

    fn progress(&self, _: &str) {}
}

fn required_daily_interval(task: &Check) -> Option<u64> {
    match *task {
        Check::ProbeWindow {
            require_daily_page: true,
        } => Some(INTERVAL_MS),
        Check::InspectDaily {
            sample_interval_ms, ..
        }
        | Check::ReviewRewards {
            sample_interval_ms, ..
        } => Some(sample_interval_ms),
        _ => None,
    }
}

fn spends_waveplates(task: &Check) -> bool {
    matches!(
        task,
        Check::Farm(
            Farm::Tacet { .. }
                | Farm::Forgery { .. }
                | Farm::Simulation { .. }
                | Farm::Cultivation { .. }
        )
    )
}

fn verified_spend(outcome: &Result<String, String>) -> Option<String> {
    // 任务结果可能包含可配置的名字或识别文本，只将固定格式中的已核实数字写入账号日志。
    let (source, interrupted) = match outcome {
        Ok(source) => (source, false),
        Err(source) => (source, true),
    };
    let (rounds, rest) = source.strip_prefix("已核实 ")?.split_once(" 轮，")?;
    let rounds = rounds.parse::<u16>().ok().filter(|count| *count <= 20)?;
    let spent = if interrupted {
        rest.strip_prefix("已消耗 ")?.split_once(" 波片。")?.0
    } else {
        let (spent, limit) = rest
            .strip_prefix("消耗 ")?
            .strip_suffix(" 结晶波片")?
            .split_once('/')?;
        if spent.parse::<u16>().ok()? > limit.parse::<u16>().ok().filter(|n| *n <= 240)? {
            return None;
        }
        spent
    };
    let spent = spent
        .parse::<u16>()
        .ok()
        .filter(|amount| *amount <= 240 && *amount <= rounds * 60)?;
    let subtotal = format!("已核实完成 {rounds} 轮，消耗 {spent} 结晶波片");
    Some(if interrupted {
        format!("{subtotal}，中止轮次的结算需核对")
    } else {
        subtotal
    })
}

fn run_account(
    io: &impl Control,
    plan: &AccountPlan<'_>,
    seconds: u64,
    label: &str,
    next_account: bool,
) -> Result<String, String> {
    switch_account(io, plan, seconds)?;
    let verified = Verified {
        io,
        suffix: plan.suffix,
    };
    let mut result = String::from("已核对脱敏账号及 UID 尾号");
    let restore = || return_to_world(&verified, plan.suffix, seconds);
    if plan.goals || plan.milestones {
        io.progress(&format!("{label} 正在核对日常奖励"));
        let summary = daily::claim(&verified, INTERVAL_MS, true, plan.goals, plan.milestones)?;
        result.push_str(" · ");
        result.push_str(&summary);
        if !plan.tasks.is_empty() || next_account {
            restore().map_err(|error| format!("{result} · {error}"))?;
        }
    }
    for (index, task) in plan.tasks.iter().enumerate() {
        let row = format!(
            "附加任务 {}/{} {}",
            index + 1,
            plan.tasks.len(),
            task.name()
        );
        io.progress(&format!("{label} {row}"));
        if let Some(interval) = required_daily_interval(task) {
            daily::open(&verified, interval, true)
                .map_err(|_| format!("{result} · {row}无法核对活跃度页"))?;
        }
        let outcome = run_check(&verified, task);
        if spends_waveplates(task) {
            if let Some(summary) = verified_spend(&outcome) {
                result.push_str(&format!(" · {row}，{summary}"));
            } else if outcome.is_err() {
                result.push_str(&format!(" · {row}未取得可核实的波片消耗数字"));
            }
        }
        if outcome.is_err() {
            return Err(format!("{result} · {row}中止，请核对游戏状态"));
        }
        if index + 1 < plan.tasks.len() || next_account {
            restore().map_err(|error| format!("{result} · {row}已执行，{error}"))?;
        }
    }
    if !plan.tasks.is_empty() {
        result.push_str(&format!(" · 已完成 {} 个附加任务", plan.tasks.len()));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::super::{fixtures::Screens, tests::line};
    use super::*;
    use serde_json::json;

    fn world(identity: &str) -> Vec<Line> {
        vec![line(identity, 0.92, 0.97), line("15000/15000", 0.5, 0.94)]
    }

    fn login_page(hint: &str) -> Vec<Line> {
        vec![
            line("鸣潮", 0.4, 0.13),
            line(hint, 0.50, 0.46),
            line("开始游戏", 0.54, 0.62),
            line("切换账号", 0.52, 0.81),
        ]
    }

    fn picker_page() -> Vec<Line> {
        vec![
            line("已保存账号", 0.5, 0.20),
            line("138****0011", 0.5, 0.39),
            line("139****0022", 0.5, 0.52),
            line("添加账号", 0.5, 0.69),
        ]
    }

    fn return_prompt() -> Vec<Line> {
        vec![
            line("是否返回登录界面？", 0.5, 0.37),
            line("确定", 0.62, 0.63),
            line("取消", 0.39, 0.63),
        ]
    }

    fn task_value() -> Value {
        json!({"taskId":"multi-account-daily","params":{
            "switchTimeoutSeconds":60,"claimGoals":true,"claimMilestones":true,"accounts":[
                {"loginHint":"138****0011","uidSuffix":"111111","useShared":true,
                 "claimGoals":false,"claimMilestones":false,"tasks":[]},
                {"loginHint":"139****0022","uidSuffix":"222222","useShared":false,
                 "claimGoals":false,"claimMilestones":false,"tasks":[
                    {"id":"probe","taskId":"probe-window","params":{"requireDailyPage":false}}
                ]}
            ]
        }})
    }

    #[test]
    fn validates_redacted_cards_configuration_and_prevents_recursive_steps() {
        let mut value = task_value();
        let parse = |value| serde_json::from_value::<Accounts>(value).unwrap();
        let task = parse(value.clone());
        let (_, plans) = task.prepare(false).unwrap();
        assert!(plans[0].goals && plans[0].milestones);
        assert!(!plans[1].goals && !plans[1].milestones && plans[1].tasks.len() == 1);
        assert!(!format!("{task:?}").contains("138****0011"));
        assert_eq!(
            masked_hint("a***z@example.com").as_deref(),
            Some("a***z@example.com")
        );
        assert!(masked_hint("raw@example.com").is_none());
        value["params"]["accounts"][1]["loginHint"] = json!("138＊＊＊＊0011");
        assert!(parse(value.clone())
            .validate()
            .unwrap_err()
            .contains("重复"));
        value = task_value();
        value["params"]["accounts"][1]["uidSuffix"] = json!("111111");
        assert!(parse(value.clone())
            .validate()
            .unwrap_err()
            .contains("重复"));
        value = task_value();
        value["params"]["accounts"][1]["tasks"][0]["taskId"] = json!("multi-account-daily");
        assert!(parse(value.clone())
            .validate()
            .unwrap_err()
            .contains("不能嵌套"));
        value["params"]["accounts"] = json!([]);
        let empty = parse(value);
        assert!(empty.validate_template().is_ok());
        assert!(empty.validate().is_err());
    }

    #[test]
    fn switches_through_known_screens_then_checks_uid_before_any_account_tasks() {
        let io = Screens::default();
        io.twice(world("UID:123111111"), false);
        io.twice(
            vec![
                line("终端", 0.12, 0.10),
                line("设置", 0.89, 0.91),
                line("返回登录界面", 0.13, 0.93),
            ],
            false,
        );
        io.twice(return_prompt(), false);
        io.twice(login_page("138****0011"), false);
        io.twice(picker_page(), false);
        io.twice(login_page("当前账号：139****0022"), false);
        io.twice(world("UID:987222222"), false);
        io.twice(world("UID:987222222"), false);
        let task = serde_json::from_value::<Accounts>(task_value()).unwrap();
        let (_, plans) = task.prepare(false).unwrap();
        let result = run_account(&io, &plans[1], 20, "账号 2/2", false).unwrap();
        assert!(result.contains("已完成 1 个附加任务"));
        assert!(!result.contains("222222"));
        assert_eq!(
            *io.actions.borrow(),
            [
                "key 27",
                "click 0.13 0.93",
                "click 0.62 0.63",
                "click 0.52 0.81",
                "click 0.5 0.52",
                "click 0.54 0.62"
            ]
        );
    }

    #[test]
    fn stops_before_unknown_prompts_missing_accounts_and_ambiguous_labels() {
        let task = serde_json::from_value::<Accounts>(task_value()).unwrap();
        let (_, plans) = task.prepare(false).unwrap();
        let plan = &plans[1];
        let io = Screens::default();
        io.twice(return_prompt(), false);
        assert!(switch_account(&io, plan, 20)
            .unwrap_err()
            .contains("来源不明"));
        assert!(io.actions.borrow().is_empty());

        let io = Screens::default();
        let mut picker = picker_page();
        picker.push(line("139****0022", 0.5, 0.56));
        io.twice(picker, false);
        assert!(switch_account(&io, plan, 20)
            .unwrap_err()
            .contains("缺失、重复"));
        assert!(io.actions.borrow().is_empty());

        let io = Screens::default();
        let mut login = login_page("139****0022");
        login.push(line("请输入验证码", 0.53, 0.53));
        io.twice(login, false);
        assert!(switch_account(&io, plan, 20).unwrap_err().contains("验证"));
        assert!(io.actions.borrow().is_empty());
    }

    #[test]
    fn verified_combat_preserves_hud_and_guards_holds() {
        struct TestControl;
        impl Control for TestControl {
            fn read(&self, _: bool) -> Result<Vec<Line>, String> {
                Ok(world("UID:987222222"))
            }
            fn read_combat_frame(&self) -> Result<combat::Frame, String> {
                Ok(combat::Frame {
                    unlocked: false,
                    portraits: [None; 3],
                    lines: self.read(false)?,
                    concerto: None,
                    ring: Some((combat::Element::Glacio, 3)),
                    forte: true,
                })
            }
            fn hold_ability(
                &self,
                key: u16,
                _: Duration,
                mut observe: impl FnMut(&[Line]) -> Result<(), String>,
            ) -> Result<(), String> {
                assert_eq!(key, 69);
                observe(&self.read(false)?)?;
                observe(&world("UID:987111111"))
            }
            fn wait(&self, _: u64) -> Result<(), String> {
                unreachable!()
            }
            fn key(&self, _: u16) -> Result<(), String> {
                unreachable!()
            }
            fn click(&self, _: Point) -> Result<(), String> {
                unreachable!()
            }
            fn move_to(&self, _: Point) -> Result<(), String> {
                unreachable!()
            }
            fn progress(&self, _: &str) {}
        }
        let verified = Verified {
            io: &TestControl,
            suffix: "222222",
        };
        let frame = verified.read_combat_frame().unwrap();
        assert!(frame.forte);
        assert_eq!(frame.ring, Some((combat::Element::Glacio, 3)));
        let mut inspected = 0;
        let error = verified
            .hold_ability(69, Duration::from_millis(1400), |_| {
                inspected += 1;
                Ok(())
            })
            .unwrap_err();
        assert_eq!(inspected, 1);
        assert!(error.contains("账号变化"));
    }

    #[test]
    fn refuses_to_dispatch_on_a_different_uid_or_a_new_login_prompt() {
        let io = Screens::default();
        io.twice(login_page("139****0022"), false);
        io.twice(world("UID:987111111"), false);
        let task = serde_json::from_value::<Accounts>(task_value()).unwrap();
        let (_, plans) = task.prepare(false).unwrap();
        let error = run_account(&io, &plans[1], 20, "账号 2/2", false).unwrap_err();
        assert!(error.contains("UID 尾号与账号卡不一致"));
        assert!(!error.contains("111111"));
        assert_eq!(*io.actions.borrow(), ["click 0.54 0.62"]);

        let verified = Verified {
            io: &io,
            suffix: "222222",
        };
        io.twice(login_page("138****0011"), false);
        assert!(verified.read(false).unwrap_err().contains("登录或验证"));
    }

    #[test]
    fn account_extras_require_self_contained_navigation_and_selected_parameters() {
        let card = |id: &str, params| {
            let mut value = task_value();
            value["params"]["accounts"][1]["tasks"][0] =
                json!({"id":"test","taskId":id,"params":params});
            serde_json::from_value::<Accounts>(value)
                .unwrap()
                .validate()
        };
        for (id, params) in [
            (
                "claim-mail",
                json!({"sampleIntervalMs":700,"mailSubject":"示例邮件"}),
            ),
            ("claim-monthly-card", json!({"sampleIntervalMs":700})),
            ("claim-battle-pass", json!({"sampleIntervalMs":700})),
            (
                "merge-discarded-echoes",
                json!({"sampleIntervalMs":800,"minimumDiscarded":1000,"maxBatches":1}),
            ),
            (
                "claim-daily",
                json!({"sampleIntervalMs":700,"autoNavigate":false,"claimGoals":true,"claimMilestones":true}),
            ),
        ] {
            assert!(card(id, params).unwrap_err().contains("独立运行"), "{id}");
        }
        assert!(card(
            "inspect-daily",
            json!({"sampleIntervalMs":700,"minimumScore":0})
        )
        .is_ok());
        assert!(card(
            "tacet",
            json!({"guideIndex":1,"runs":1,"waveplateLimit":60,"untilDaily":false})
        )
        .is_ok());
        let mut boss = json!({"boss":"示例","travelMode":"当前位置","guideIndex":1,"bossLevel":0,
            "runs":1,"respawnSeconds":15,"pickUpEchoes":false,"useLiberation":false});
        assert!(card("farm-echo", boss.clone())
            .unwrap_err()
            .contains("独立运行"));
        boss["travelMode"] = json!("讨伐强敌");
        assert!(card("farm-echo", boss).is_ok());
    }

    #[test]
    fn do_not_leave_unfinished_or_ambiguous_challenges() {
        for caption in ["挑战完成后获得奖励", "尚未获得奖励", "挑战失败", "挑战结束"]
        {
            let io = Screens::default();
            io.twice(
                vec![line(caption, 0.50, 0.30), line("退出挑战", 0.22, 0.84)],
                false,
            );
            assert!(restore_world(&io, None, 10).is_err());
            assert!(io.actions.borrow().is_empty());
        }
    }

    #[test]
    fn account_handoff_exits_only_known_screens_and_rechecks_same_world_identity() {
        let exit = vec![line("挑战完成", 0.50, 0.30), line("退出挑战", 0.22, 0.84)];
        let guide = vec![line("索拉指南", 0.14, 0.05), line("无音区", 0.20, 0.31)];
        let io = Screens::default();
        io.twice(exit.clone(), false);
        io.twice(guide, false);
        io.twice(world("UID:123111111"), false);
        let verified = Verified {
            io: &io,
            suffix: "111111",
        };
        return_to_world(&verified, "111111", 20).unwrap();
        assert_eq!(*io.actions.borrow(), ["click 0.22 0.84", "key 27"]);

        let io = Screens::default();
        let mut covered = exit;
        covered.push(line("确定", 0.50, 0.62));
        io.twice(covered, false);
        let verified = Verified {
            io: &io,
            suffix: "111111",
        };
        assert!(return_to_world(&verified, "111111", 20).is_err());
        assert!(io.actions.borrow().is_empty());
    }

    #[test]
    fn account_logs_keep_verified_spending_without_raw_task_messages() {
        let success = Ok("已核实 2 轮，消耗 120/120 结晶波片".into());
        assert_eq!(
            verified_spend(&success).as_deref(),
            Some("已核实完成 2 轮，消耗 120 结晶波片")
        );
        let partial =
            Err("已核实 1 轮，已消耗 60 波片。第 2 轮停止，识别文本包含用户提供的名字".into());
        let report = verified_spend(&partial).unwrap();
        assert!(report.contains("消耗 60 结晶波片"));
        assert!(!report.contains("用户提供的名字"));
        assert!(verified_spend(&Ok("UID:123111111".into())).is_none());
    }
}
