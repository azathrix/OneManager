mod accounts;
mod assist;
mod benefits;
mod control;
mod daily;
mod echo;
mod farm;
#[cfg(test)]
mod fixtures;
mod flows;
mod wastes;
use super::desktop::{Job, Session};
use super::{fail, input_access, Diagnosis, Plugin, Task};
use crate::{
    game_window::find,
    scheduler::{Progress, StepStatus, TaskResult},
    vision::{Line, TextRegion},
};
use control::Control;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{atomic::AtomicBool, mpsc::Sender, Arc};

pub(super) const PLUGIN: Plugin = Plugin {
    game_id: "wuthering-waves",
    can_launch: true,
    entry: "daily-checks",
    manifest: include_str!("wuthering.json"),
    defaults: || {
        json!({
            "gamePath": crate::game_window::discover(),
            "tasks": [{"id":"start","taskId":"probe-window","params":{"requireDailyPage":false}}]
        })
    },
    diagnose,
    validate_manifest,
    validate: |value| parse(value).map(|_| ()),
    run,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExecutionScope {
    run_id: String,
    last: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Settings {
    execution_scope: Option<ExecutionScope>,
    #[serde(default)]
    close_after_run: bool,
    #[serde(default)]
    deduplicate_extras: bool,
    game_path: String,
    tasks: Vec<Step>,
    flow_version: Option<u8>,
    hotkeys: Option<String>,
    #[serde(default)]
    resident: bool,
    #[serde(rename = "teamBindings")]
    _team_bindings: Option<Value>,
}

struct Table {
    scope: Option<ExecutionScope>,
    close: bool,
    once: std::collections::HashMap<String, String>,
    path: String,
    checks: Vec<(String, Check)>,
    automatic_handoff: bool,
    keys: control::Keys,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Step {
    id: String,
    #[serde(default = "super::enabled_by_default")]
    enabled: bool,
    task_id: String,
    params: Value,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(
    tag = "taskId",
    content = "params",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Check {
    #[serde(skip)]
    Accounts(accounts::Accounts),
    #[serde(skip)]
    Benefits(benefits::Benefits),
    #[serde(skip)]
    Echo(echo::Echo),
    #[serde(skip)]
    Farm(farm::Farm),
    #[serde(skip)]
    Assist(assist::Assist),
    ProbeWindow {
        require_daily_page: bool,
    },
    ReturnWorld {
        timeout_seconds: u64,
    },
    InspectDaily {
        sample_interval_ms: u64,
        minimum_score: u32,
    },
    ClaimDaily {
        sample_interval_ms: u64,
        auto_navigate: bool,
        claim_goals: bool,
        claim_milestones: bool,
    },
    WhimperingWastes {
        max_minutes: u64,
        first_combat: farm::FarmCombat,
        second_combat: farm::FarmCombat,
    },
    ReviewRewards {
        sample_interval_ms: u64,
        require_explicit_status: bool,
    },
}

impl Check {
    fn parse(id: &str, params: &Value) -> Result<Self, String> {
        let value = json!({"taskId":id,"params":params});
        let check: Self = Self::deserialize(&value)
            .or_else(|_| Deserialize::deserialize(&value).map(Self::Accounts))
            .or_else(|_| Deserialize::deserialize(&value).map(Self::Benefits))
            .or_else(|_| Deserialize::deserialize(&value).map(Self::Echo))
            .or_else(|_| Deserialize::deserialize(&value).map(Self::Farm))
            .or_else(|_| Deserialize::deserialize(&value).map(Self::Assist))
            .map_err(|_| "任务类型或参数不受支持，请重新配置".to_owned())?;
        match check {
            Self::ReturnWorld { timeout_seconds } if !(5..=60).contains(&timeout_seconds) => {
                Err("返回大世界的等待时限须为 5 至 60 秒".into())
            }
            Self::Accounts(ref a) => {
                a.validate()?;
                Ok(check)
            }
            Self::Benefits(ref a) => {
                a.validate()?;
                Ok(check)
            }
            Self::Echo(ref a) => {
                a.validate()?;
                Ok(check)
            }
            Self::Farm(ref a) => {
                a.validate()?;
                Ok(check)
            }
            Self::Assist(ref a) => {
                a.validate()?;
                Ok(check)
            }
            Self::WhimperingWastes {
                max_minutes,
                ref first_combat,
                ref second_combat,
            } => {
                wastes::validate(max_minutes, first_combat, second_combat)?;
                Ok(check)
            }
            Self::ClaimDaily {
                claim_goals: false,
                claim_milestones: false,
                ..
            } => Err("请至少选择一种日常奖励".into()),
            Self::InspectDaily { minimum_score, .. } if minimum_score > 999 => {
                Err("最低活跃度须为 0 至 999".into())
            }
            Self::InspectDaily {
                sample_interval_ms, ..
            }
            | Self::ClaimDaily {
                sample_interval_ms, ..
            }
            | Self::ReviewRewards {
                sample_interval_ms, ..
            } if !(300..=3000).contains(&sample_interval_ms) => {
                Err("两次识别间隔须为 300 至 3000 毫秒".into())
            }
            _ => Ok(check),
        }
    }
    fn name(&self) -> &'static str {
        match self {
            Self::Accounts(a) => a.name(),
            Self::Benefits(a) => a.name(),
            Self::Echo(a) => a.name(),
            Self::Farm(a) => a.name(),
            Self::Assist(a) => a.name(),
            Self::ClaimDaily { .. } => "领取日常奖励",
            Self::WhimperingWastes { .. } => "冥歌海墟",
            Self::ReturnWorld { .. } => "返回大世界",
            Self::ProbeWindow { .. } => "检查后台画面",
            Self::InspectDaily { .. } => "检查日常活跃度",
            Self::ReviewRewards { .. } => "检查领奖状态",
        }
    }

    fn read_only(&self) -> bool {
        matches!(
            self,
            Self::ProbeWindow { .. } | Self::InspectDaily { .. } | Self::ReviewRewards { .. }
        )
    }
}

fn automatic_launch_login(checks: &[(String, Check)]) -> bool {
    if needs_open_challenge(checks) {
        return false;
    }
    let mut needs_login = false;
    for (_, check) in checks {
        match check {
            Check::Accounts(_)
            | Check::Assist(
                assist::Assist::AutoLogin { .. }
                | assist::Assist::Combined {
                    auto_login: true, ..
                },
            ) => return false,
            _ => needs_login |= !check.read_only(),
        }
    }
    needs_login
}

fn needs_open_challenge(checks: &[(String, Check)]) -> bool {
    checks
        .iter()
        .find(|(_, check)| !check.read_only())
        .is_some_and(|(_, check)| matches!(check, Check::WhimperingWastes { .. }))
}

fn validate_manifest(tasks: &[Task]) -> Result<(), String> {
    if tasks.len() != 29 {
        return Err("鸣潮插件缺少任务类型".into());
    }
    for task in tasks {
        let mut example = task.defaults.clone();
        // Required user choices deliberately start blank in a new task.
        match task.id.as_str() {
            "nightmare-nest" => example["nestNames"] = json!("巢穴名称"),
            "multi-account-daily" => {
                let template: accounts::Accounts =
                    serde_json::from_value(json!({"taskId":task.id,"params":example}))
                        .map_err(|_| "账号卡模板参数不合法")?;
                template.validate_template()?;
                continue;
            }
            "claim-mail" => example["mailSubject"] = json!("邮件标题"),
            "use-daily-echo-box" => example["boxName"] = json!("声骸箱"),
            "farm-echo" => example["boss"] = json!("首领名称"),
            _ => {}
        }
        Check::parse(&task.id, &example)?;
    }
    Ok(())
}

fn parse(value: &Value) -> Result<Table, String> {
    let settings: Settings = serde_json::from_value(value.clone())
        .map_err(|_| "鸣潮任务表参数无效，请在插件页重新保存".to_owned())?;
    let automatic_handoff = match settings.flow_version {
        None => false,
        Some(1) => true,
        Some(_) => return Err("鸣潮任务表的流程版本不受支持".into()),
    };
    if settings.game_path.chars().any(char::is_control) || settings.game_path.len() > 1024 {
        return Err("客户端路径格式无效".into());
    }
    if !(1..=32).contains(&settings.tasks.len()) {
        return Err("每张鸣潮任务表须包含 1 至 32 项任务".into());
    }
    if settings.resident && (settings.tasks.len() != 1 || !settings.tasks[0].enabled) {
        return Err("常驻辅助任务表须包含一项已启用的持续辅助".into());
    }
    let mut ids = std::collections::HashSet::new();
    let mut checks = Vec::with_capacity(settings.tasks.len());
    for (index, step) in settings.tasks.iter().enumerate() {
        if step.id.trim().is_empty()
            || step.id.len() > 128
            || step.id.chars().any(char::is_control)
            || !ids.insert(step.id.as_str())
        {
            return Err("任务行标识无效或重复".into());
        }
        let check = Check::parse(&step.task_id, &step.params)
            .map_err(|e| format!("第 {} 项任务，{e}", index + 1))?;
        let indefinite = matches!(
            check,
            Check::Assist(assist::Assist::Combined {
                duration_seconds: 0,
                ..
            })
        );
        if indefinite != settings.resident {
            return Err("仅常驻辅助任务表可使用不限时的持续辅助".into());
        }
        if step.enabled {
            checks.push((step.id.clone(), check));
        }
    }
    if checks.is_empty() {
        return Err("请至少启用一项任务。".into());
    }
    let once = settings
        .tasks
        .iter()
        .filter(|step| {
            settings.deduplicate_extras
                && step.enabled
                && matches!(
                    step.task_id.as_str(),
                    "claim-daily"
                        | "claim-monthly-card"
                        | "claim-all-mail"
                        | "claim-battle-pass"
                        | "weekly-garden"
                        | "nightmare-nest"
                        | "farm-echo"
                        | "merge-discarded-echoes"
                )
        })
        .map(|s| (s.id.clone(), format!("{}:{}", s.task_id, s.params)))
        .collect();
    Ok(Table {
        scope: settings.execution_scope,
        close: settings.close_after_run,
        once,
        keys: control::Keys::parse(settings.hotkeys.as_deref())?,
        path: settings.game_path,
        checks,
        automatic_handoff,
    })
}

type Point = (f32, f32);

fn compact(line: &Line) -> String {
    line.text.chars().filter(|c| !c.is_whitespace()).collect()
}

fn has(lines: &[Line], terms: &[&str]) -> bool {
    lines
        .iter()
        .any(|line| terms.iter().any(|term| compact(line).contains(term)))
}

fn daily_page(lines: &[Line]) -> bool {
    let daily = lines.iter().any(|line| {
        line.x < 0.5
            && (line.y < 0.22 || line.y > 0.72)
            && ["活跃度", "活跃任务", "日常活跃"]
                .iter()
                .any(|w| compact(line).contains(w))
    });
    let goals = lines
        .iter()
        .filter(|line| {
            line.x < 0.79
                && (0.15..0.8).contains(&line.y)
                && [
                    "完成",
                    "登录",
                    "消耗",
                    "累计",
                    "声骸",
                    "进行",
                    "任意",
                    "击败",
                    "次",
                    "共鸣者",
                    "委托",
                ]
                .iter()
                .any(|w| compact(line).contains(w))
        })
        .count();
    daily && (goals >= 2 || has(lines, &["索拉指南", "索拉指引", "每日任务", "结晶波片"]))
}

// 客户区左下角的黄色总分。避开下方的文字、右侧档位和进度条图标。
fn score_region() -> TextRegion {
    TextRegion {
        left: 0.188,
        top: 0.825,
        right: 0.30,
        bottom: 0.887,
        foreground_rgb: |r, g, b| r > 210 && g > 185 && r.saturating_sub(b) > 70,
    }
}

fn points(lines: &[Line]) -> Option<u32> {
    let mut values = lines
        .iter()
        .filter(|l| (0.188..0.30).contains(&l.x) && (0.825..0.887).contains(&l.y))
        .filter_map(|l| {
            let clean = compact(l);
            let number = clean
                .trim_start_matches("今日活跃度")
                .trim_start_matches("活跃度")
                .trim_start_matches([':', '：']);
            // 活跃度可以超过 100。只读取页面上的分数，不推定上限或已领奖。
            let digits = number.strip_suffix("/100").unwrap_or(number);
            if !(1..=3).contains(&digits.len()) || !digits.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            digits.parse::<u32>().ok()
        });
    let value = values.next()?;
    values.all(|v| v == value).then_some(value)
}

#[cfg(test)]
fn claim_button(lines: &[Line]) -> Option<(Point, String)> {
    if !daily_page(lines)
        || !(points(lines).is_some_and(|n| n >= 20) || has(lines, &["可领取", "已达成", "已完成"]))
        || has(
            lines,
            &["购买", "是否消耗", "补充结晶", "前往商城", "消耗星声"],
        )
    {
        return None;
    }
    // 仅接受活跃度页右侧独立的领取文字，不猜测图标、任务跳转或确认按钮。
    let mut buttons = lines.iter().filter(|l| {
        let text = compact(l);
        l.width < 0.19
            && l.height < 0.075
            && (((0.835..0.988).contains(&l.x)
                && (0.81..0.945).contains(&l.y)
                && matches!(
                    text.as_str(),
                    "一键领取" | "领取全部" | "领取奖励" | "全部领取" | "领取"
                ))
                || ((0.81..0.958).contains(&l.x)
                    && (0.185..0.32).contains(&l.y)
                    && matches!(text.as_str(), "领取" | "领取奖励")))
    });
    let first = buttons.next()?;
    if buttons.next().is_some() {
        return None;
    }
    Some(((first.x, first.y), compact(first)))
}

fn same(a: Point, b: Point) -> bool {
    (a.0 - b.0).abs() < 0.012 && (a.1 - b.1).abs() < 0.012
}

fn probe(io: &impl Control, require_daily: bool) -> Result<String, String> {
    let lines = io.read(false)?;
    if lines.is_empty() {
        return Err("已捕获游戏窗口，尚未识别到文字。未发送输入。".into());
    }
    if require_daily && !daily_page(&lines) {
        return Err("没有识别到活跃度页，请在游戏里打开后重试。".into());
    }
    let scene = if daily_page(&lines) {
        "活跃度页"
    } else if has(
        &lines,
        &["索拉指南", "索拉指引", "周期挑战", "残象探寻", "养成指南"],
    ) {
        "索拉指南"
    } else if assist::play_hud(&lines) {
        "大世界"
    } else if has(
        &lines,
        &["登录", "正在连接", "点击进入", "开始游戏", "点击连接"],
    ) {
        "登录或连接页面"
    } else if has(&lines, &["更新", "版本过低", "下载资源"]) {
        "更新提示"
    } else {
        "游戏页面待确认"
    };
    Ok(format!(
        "后台窗口 · 连续画面采集成功，识别到 {} 行文字 · {scene} · 本步骤未发送输入",
        lines.len()
    ))
}

pub(crate) fn diagnose(path: &str) -> Result<Diagnosis, String> {
    let window = find(path)?;
    let (messages, _) = std::sync::mpsc::channel();
    let job = Job {
        cancelled: Arc::default(),
        messages,
    };
    let capture = probe(
        &control::Bound {
            session: Session(&job, &window),
            keys: control::Keys::parse(None)?,
        },
        false,
    );
    let input_access = input_access(window.check_input_access());
    Ok(Diagnosis {
        capture,
        input_access,
    })
}

fn execute_step(io: &impl Control, check: &Check) -> (StepStatus, String) {
    if let Check::ClaimDaily {
        sample_interval_ms,
        auto_navigate,
        claim_goals,
        claim_milestones,
    } = *check
    {
        return match daily::claim_outcome(
            io,
            sample_interval_ms,
            auto_navigate,
            claim_goals,
            claim_milestones,
        ) {
            Ok((text, true)) => (StepStatus::Skipped, text),
            Ok((text, false)) => (StepStatus::Success, text),
            Err((text, true)) => (StepStatus::Unknown, text),
            Err((text, false)) => (StepStatus::Failed, text),
        };
    }
    let result = match check {
        Check::Benefits(task) => return task.outcome(io),
        Check::Assist(task) => return task.outcome(io),
        Check::Echo(task) => return task.outcome(io),
        Check::Farm(task) => return task.outcome(io),
        Check::WhimperingWastes {
            max_minutes,
            first_combat,
            second_combat,
        } => return wastes::run(io, *max_minutes, first_combat, second_combat),
        Check::Accounts(accounts) => accounts.run(io),
        _ => run_check(io, check),
    };
    match result {
        Ok(text) => (StepStatus::Success, text),
        Err(error) => (StepStatus::Failed, format!("失败，{error}")),
    }
}
fn inspect(io: &impl Control, interval: u64) -> Result<(Vec<Line>, Vec<Line>), String> {
    let first = io.read(true)?;
    if !daily_page(&first) {
        return Err("未识别活跃度页。请在鸣潮内打开索拉指南的活跃度页，再切回其他应用。".into());
    }
    io.wait(interval)?;
    let second = io.read(true)?;
    Ok((first, second))
}

fn run_check(io: &impl Control, check: &Check) -> Result<String, String> {
    match *check {
        Check::Accounts(_) => Err("附加任务不能嵌套多账号".into()),
        Check::Benefits(ref a) => a.run(io),
        Check::Echo(ref a) => a.run(io),
        Check::Farm(ref a) => a.run(io),
        Check::Assist(ref a) => a.run(io),
        Check::WhimperingWastes { .. } => Err("冥歌海墟须从主任务表运行".into()),
        Check::ClaimDaily {
            sample_interval_ms,
            auto_navigate,
            claim_goals,
            claim_milestones,
        } => daily::claim(
            io,
            sample_interval_ms,
            auto_navigate,
            claim_goals,
            claim_milestones,
        ),
        Check::ProbeWindow { require_daily_page } => probe(io, require_daily_page),
        Check::ReturnWorld { timeout_seconds } => {
            accounts::restore_world(io, None, timeout_seconds)?;
            Ok("已连续核实大世界画面和游戏内身份标识".into())
        }
        Check::InspectDaily {
            sample_interval_ms,
            minimum_score,
        } => {
            let (a, b) = inspect(io, sample_interval_ms)?;
            check_score(&a, &b, minimum_score)
        }
        Check::ReviewRewards {
            sample_interval_ms,
            require_explicit_status,
        } => daily::review(io, sample_interval_ms, require_explicit_status),
    }
}

fn all_visible_goals_pending(lines: &[Line]) -> bool {
    // 只报告这五行的可见文字，不能由此推断里程碑是否已领取。
    if has(
        lines,
        &["领取", "购买", "确认", "补充结晶", "已达成", "已完成"],
    ) {
        return false;
    }
    [0.247, 0.377, 0.508, 0.638, 0.769].iter().all(|y| {
        let mut row = lines
            .iter()
            .filter(|l| (0.81..0.96).contains(&l.x) && (l.y - y).abs() < 0.035);
        row.next().is_some_and(|l| compact(l) == "前往") && row.next().is_none()
    })
}

fn check_score(first: &[Line], second: &[Line], minimum: u32) -> Result<String, String> {
    if !daily_page(first) || !daily_page(second) {
        return Err("未连续确认日常活跃度页。".into());
    }
    let score = points(first)
        .filter(|n| Some(*n) == points(second))
        .ok_or("无法连续确认活跃度数值。")?;
    if score < minimum {
        return Err(format!("日常活跃度 {score}，低于设定的 {minimum}。"));
    }
    Ok(format!("日常活跃度 {score}"))
}

#[cfg(test)]
fn review_daily(first: &[Line], second: &[Line], strict: bool) -> Result<String, String> {
    let io = fixtures::Screens::default();
    io.frames
        .borrow_mut()
        .extend([(first.to_vec(), [false; 5]), (second.to_vec(), [false; 5])]);
    daily::review(&io, 700, strict)
}

fn world(lines: &[Line]) -> bool {
    lines
        .iter()
        .any(|l| l.y > 0.84 && compact(l).to_ascii_uppercase().contains("UID"))
        && lines.iter().any(|l| {
            l.y > 0.7
                && (compact(l).to_ascii_lowercase().starts_with("lv") || compact(l).contains('/'))
        })
}

struct Round {
    id: String,
    window: crate::game_window::GameWindow,
    close: bool,
    done: std::collections::HashSet<String>,
}

static ROUND: std::sync::Mutex<Option<Round>> = std::sync::Mutex::new(None);

fn run(
    value: &Value,
    cancel: Arc<AtomicBool>,
    progress: Sender<Progress>,
    allow_start: bool,
) -> TaskResult {
    let job = Job {
        cancelled: cancel,
        messages: progress,
    };
    let mut retryable = false;
    let mut execute = || -> Result<String, String> {
        // Consume the handoff before validation and connection, so any failure invalidates it.
        let handoff = ROUND.lock().map_err(|_| "轮次记录异常")?.take();
        let Table {
            scope,
            close,
            once,
            path,
            checks,
            automatic_handoff,
            keys,
        } = parse(value)?;
        job.check()?;
        job.progress("正在核对游戏安装、签名和后台窗口…");
        let (w, starting) = crate::game_window::connect_wuthering(
            &path,
            allow_start && !needs_open_challenge(&checks),
            || job.check(),
            |ms| job.wait(ms),
            |note| job.progress(note),
        )?;
        let previous = handoff.filter(|r| {
            scope.as_ref().is_some_and(|s| s.run_id == r.id) && r.window.same_client(&w)
        });
        let owned = w.started_here || previous.as_ref().is_some_and(|r| r.window.started_here);
        let close = close || previous.as_ref().is_some_and(|r| r.close);
        let mut done = previous.map(|r| r.done).unwrap_or_default();
        let mut completed = Vec::new();
        let io = control::Bound {
            session: Session(&job, &w),
            keys,
        };
        let prepare_login = allow_start && automatic_launch_login(&checks);
        if prepare_login {
            assist::prepare_login(&io, starting)?;
        } else if starting && checks.iter().all(|(_, check)| check.read_only()) {
            job.progress(
                "只读检查将读取当前画面。如需检查日常，请先登录，或将检查加入可操作任务表。",
            );
        }
        let mut results = Vec::new();
        for (index, (id, check)) in checks.iter().enumerate() {
            job.check()?;
            let title = format!("{}/{} {}", index + 1, checks.len(), check.name());
            job.step_progress(id, StepStatus::Running, &title);
            // The scheduler retries the entire table. Only a failed initial screen
            // probe can be repeated without repeating an earlier side effect.
            retryable = !starting
                && !prepare_login
                && index == 0
                && matches!(
                    check,
                    Check::ProbeWindow {
                        require_daily_page: false
                    }
                );
            let (mut status, mut text) = if once.get(id).is_some_and(|key| done.contains(key)) {
                (
                    StepStatus::Skipped,
                    "本轮其他任务表已完成同一目标与配置。".into(),
                )
            } else if automatic_handoff {
                flows::execute_step(&io, check, checks.get(index + 1).map(|(_, check)| check))
            } else {
                execute_step(&io, check)
            };
            if matches!(check, Check::ProbeWindow { .. }) && status == StepStatus::Success {
                let access = input_access(w.check_input_access())
                    .unwrap_or_else(|reason| format!("受限，{reason}"));
                text.push_str(&format!(" · 操作权限：{access}"));
            }
            if status == StepStatus::Success {
                if let Some(key) = once.get(id) {
                    completed.push(key.clone());
                }
            }
            let failed = !matches!(status, StepStatus::Success | StepStatus::Skipped);
            if failed && status != StepStatus::Unknown && job.check().is_err() {
                status = StepStatus::Cancelled;
            }
            job.step_progress(id, status, &text);
            results.push(format!("{title} · {text}"));
            if failed {
                return Err(results.join("\n"));
            }
        }
        job.check()?;
        match scope {
            Some(s) if !s.last => {
                done.extend(completed);
                let mut window = w;
                window.started_here = owned;
                *ROUND.lock().map_err(|_| "轮次记录异常")? = Some(Round {
                    id: s.run_id,
                    window,
                    close,
                    done,
                });
            }
            Some(_) if close && owned => {
                job.check()?;
                results.push(match w.request_close() {
                    Ok(()) => "已向本轮启动的鸣潮发送退出请求。".into(),
                    Err(reason) => format!("已保留客户端，{reason}"),
                });
            }
            Some(_) if close => results.push("未确认客户端由本轮启动，已保留窗口。".into()),
            None if close || !once.is_empty() => {
                results.push("当前管理器未提供轮次信息，已跳过去重和退出。".into())
            }
            _ => {}
        }
        Ok(results.join("\n"))
    };
    match execute() {
        Ok(message) => TaskResult {
            success: true,
            retryable: false,
            message,
        },
        Err(message) => TaskResult {
            retryable: retryable && job.check().is_ok(),
            ..fail(message)
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn implicit_login_only_prepares_tables_that_send_input_without_own_login() {
        let probe =
            json!({"id":"probe","taskId":"probe-window","params":{"requireDailyPage":false}});
        let inspect = json!({"id":"inspect","taskId":"inspect-daily","params":{
            "sampleIntervalMs":700,"minimumScore":0
        }});
        let claim = json!({"id":"claim","taskId":"claim-daily","params":{
            "sampleIntervalMs":700,"autoNavigate":true,"claimGoals":true,"claimMilestones":true
        }});
        let mut login = json!({"id":"login","taskId":"auto-login","params":{
            "durationSeconds":10,"sampleIntervalMs":500
        }});
        let prepares = |tasks: Vec<Value>| {
            let Table { checks, .. } = parse(&json!({"gamePath":"","tasks":tasks})).unwrap();
            automatic_launch_login(&checks)
        };
        assert!(!prepares(vec![probe.clone(), inspect]));
        assert!(prepares(vec![probe.clone(), claim.clone()]));
        assert!(!prepares(vec![probe.clone(), login.clone(), claim.clone()]));
        login["enabled"] = json!(false);
        assert!(prepares(vec![probe, login, claim]));
    }

    #[test]
    fn disabled_steps_are_validated_but_excluded_from_execution() {
        let mut config = json!({"gamePath":"","tasks":[
            {"id":"off","enabled":false,"taskId":"probe-window","params":{"requireDailyPage":true}},
            {"id":"on","taskId":"probe-window","params":{"requireDailyPage":false}}
        ]});
        let Table { checks: steps, .. } = parse(&config).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].0, "on");
        config["tasks"][1]["enabled"] = json!(false);
        assert!(parse(&config).is_err());
        config["tasks"][1]["enabled"] = json!(true);
        config["tasks"][0]["params"]["requireDailyPage"] = json!("invalid");
        assert!(parse(&config).is_err());
    }

    #[test]
    fn run_options_only_apply_to_explicitly_selected_goals() {
        let manifest: Value = serde_json::from_str(PLUGIN.manifest).unwrap();
        let tasks: Vec<_> = ["claim-daily", "tacet", "claim-daily"]
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let t = manifest["tasks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|t| t["id"] == *id)
                    .unwrap();
                json!({"id":index.to_string(),"taskId":id,"params":t["defaults"]})
            })
            .collect();
        let mut cfg = json!({"tasks":tasks,"gamePath":"","flowVersion":1,"executionScope":null});
        let original = parse(&cfg).unwrap();
        assert!(original.once.is_empty() && !original.close && original.scope.is_none());
        cfg["deduplicateExtras"] = json!(true);
        cfg["closeAfterRun"] = json!(true);
        cfg["executionScope"] = json!({"runId":"a","last":false});
        let t = parse(&cfg).unwrap();
        assert!(t.close && !t.scope.unwrap().last);
        assert_eq!(t.once.len(), 2);
        assert_eq!(t.once["0"], t.once["2"]);
        assert!(!t.once.contains_key("1"));
    }

    #[test]
    fn flow_version_and_resident_are_validated_independently_of_team_references() {
        let manifest: Value = serde_json::from_str(PLUGIN.manifest).unwrap();
        let continuous = manifest["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|task| task["id"] == "continuous-assist")
            .unwrap();
        let mut config = json!({
            "gamePath":"","flowVersion":1,"teamBindings":{"assist":"test-team"},
            "tasks":[{"id":"assist","taskId":"continuous-assist","params":continuous["defaults"]}]
        });
        assert!(parse(&config).unwrap().automatic_handoff);
        config["flowVersion"] = json!(2);
        assert!(parse(&config).is_err());
        config.as_object_mut().unwrap().remove("flowVersion");
        assert!(!parse(&config).unwrap().automatic_handoff);
        config["resident"] = json!(true);
        assert!(parse(&config).is_err());
        config["tasks"][0]["params"]["durationSeconds"] = json!(0);
        assert!(parse(&config).is_ok());
        config["resident"] = json!(false);
        assert!(parse(&config).is_err());
        config["resident"] = json!(true);
        config["tasks"][0]["enabled"] = json!(false);
        assert!(parse(&config).is_err());
    }

    #[test]
    fn ordered_instances_keep_their_individual_parameters() {
        let mut v = json!({"gamePath":"","tasks":[
            {"id":"a","taskId":"inspect-daily","params":{"sampleIntervalMs":400,"minimumScore":0}},
            {"id":"b","taskId":"inspect-daily","params":{"sampleIntervalMs":1500,"minimumScore":120}}
        ]});
        let Table { checks: tasks, .. } = parse(&v).unwrap();
        assert_eq!(
            tasks,
            [
                (
                    "a".into(),
                    Check::InspectDaily {
                        sample_interval_ms: 400,
                        minimum_score: 0
                    }
                ),
                (
                    "b".into(),
                    Check::InspectDaily {
                        sample_interval_ms: 1500,
                        minimum_score: 120
                    }
                )
            ]
        );
        v["tasks"][1]["id"] = json!("a");
        assert!(parse(&v).is_err());
        let params = json!({"sampleIntervalMs":400,"minimumScore":0,"unknown":true});
        assert!(Check::parse("inspect-daily", &params).is_err());
        for ms in [0, 299, 3001] {
            assert!(Check::parse(
                "review-rewards",
                &json!({"sampleIntervalMs":ms,"requireExplicitStatus":false})
            )
            .is_err());
        }
        assert!(parse(&json!({"gamePath":"","tasks":[]})).is_err());
        let lines = live_layout();
        assert!(check_score(&lines, &lines, 110).is_ok());
        assert!(check_score(&lines, &lines, 111).is_err());
        assert!(review_daily(&lines, &lines, true).is_err());
    }

    pub(super) fn line(s: &str, x: f32, y: f32) -> Line {
        Line {
            text: s.into(),
            x,
            y,
            width: 0.06,
            height: 0.02,
        }
    }
    #[test]
    fn recognizes_daily_target_from_real_ocr_without_clicking() {
        let lines = crate::vision::daily_sample();
        assert!(daily_page(&lines));
        assert_eq!(points(&lines), Some(80));
        let (position, label) = claim_button(&lines).unwrap();
        assert!(same(position, (0.924, 0.88)));
        assert_eq!(label, "一键领取");
    }
    #[test]
    fn reward_requires_daily_page_and_safe_target() {
        let mut scene = vec![line("一 键 领 取", 0.928, 0.883)];
        assert_eq!(claim_button(&scene), None);
        scene.extend([
            line("活 跃 度", 0.17, 0.11),
            line("索拉指南", 0.1, 0.05),
            line("80/100", 0.235, 0.881),
        ]);
        assert!(daily_page(&scene));
        assert_eq!(points(&scene), Some(80));
        assert_eq!(
            claim_button(&scene),
            Some(((0.928, 0.883), "一键领取".into()))
        );
        assert_eq!(claim_button(&scene[..2]), None);
        assert_eq!(claim_button(&scene[..3]), None);
        scene.push(line("领取", 0.865, 0.25));
        assert_eq!(claim_button(&scene), None);
        scene.pop();
        scene.push(line("是否消耗", 0.2, 0.2));
        assert_eq!(claim_button(&scene), None);
        scene.pop();
        scene[0].text = "前往".into();
        assert_eq!(claim_button(&scene), None);
    }
    #[test]
    fn invalid_scores_and_unstable_buttons_are_not_confirmations() {
        assert_eq!(points(&[line("120/180", 0.23, 0.86)]), None);
        assert_eq!(
            points(&[line("20", 0.22, 0.86), line("30", 0.25, 0.86)]),
            None
        );
        assert!(!same((0.92, 0.88), (0.93, 0.63)));
    }

    pub(super) fn live_layout() -> Vec<Line> {
        let mut lines = vec![
            line("活跃度", 0.173, 0.130),
            line("完成一次日常任务", 0.43, 0.247),
            line("击败敌人", 0.43, 0.377),
            line("活稣度一", 0.237, 0.911),
            line("20", 0.363, 0.911),
            line("0", 0.39, 0.888),
            line("110", 0.218, 0.861),
        ];
        for y in [0.247, 0.377, 0.508, 0.638, 0.769] {
            lines.push(line("前 往", 0.881, y));
        }
        lines
    }

    #[test]
    fn daily_step_distinguishes_skipped_uncertain_and_failed() {
        let io = fixtures::Screens::default();
        let task = Check::ClaimDaily {
            sample_interval_ms: 500,
            auto_navigate: true,
            claim_goals: true,
            claim_milestones: true,
        };
        io.twice(live_layout(), true);
        assert_eq!(execute_step(&io, &task).0, StepStatus::Skipped);
        io.twice(live_layout(), false);
        assert_eq!(execute_step(&io, &task).0, StepStatus::Failed);
        assert!(io.actions.borrow().is_empty());
        let mut pending = live_layout();
        pending.push(line("一键领取", 0.927, 0.881));
        io.twice(pending, false);
        assert_eq!(execute_step(&io, &task).0, StepStatus::Unknown);
        assert_eq!(io.actions.borrow().len(), 1);
    }

    #[test]
    fn daily_to_world_handoff_checks_destination_and_stops_at_prompts() {
        let io = fixtures::Screens::default();
        let task = Check::parse("return-world", &json!({"timeoutSeconds": 15})).unwrap();
        assert!(Check::parse("return-world", &json!({"timeoutSeconds": 61})).is_err());
        io.twice(live_layout(), true);
        io.twice(
            vec![
                line("UID:123456789", 0.92, 0.97),
                line("15000/15000", 0.5, 0.94),
            ],
            false,
        );
        assert_eq!(execute_step(&io, &task).0, StepStatus::Success);
        assert_eq!(*io.actions.borrow(), ["key 27"]);
        let mut prompt = live_layout();
        prompt.push(line("购买", 0.5, 0.5));
        io.twice(prompt, false);
        assert_eq!(execute_step(&io, &task).0, StepStatus::Failed);
        assert_eq!(io.actions.borrow().len(), 1);
    }

    #[test]
    fn score_can_exceed_100_and_milestones_are_not_scores() {
        let a = live_layout();
        let mut b = live_layout();
        assert_eq!(check_score(&a, &b, 0).unwrap(), "日常活跃度 110");
        b[6].text = "10".into();
        assert!(check_score(&a, &b, 0).is_err());
        b.remove(6);
        assert_eq!(points(&b), None);
        assert!(check_score(&a, &b, 0).is_err());
    }

    #[test]
    fn five_visible_goals_do_not_confirm_milestone_rewards() {
        let a = live_layout();
        let mut b = live_layout();
        let message = review_daily(&a, &b, false).unwrap();
        assert!(message.contains("5 项任务") && message.contains("手动核对"));
        assert!(!message.contains("已领取"));
        b.push(line("领取", 0.881, 0.377));
        assert!(review_daily(&a, &b, false).is_err());
        b.pop();
        b.pop();
        assert!(review_daily(&a, &b, false).is_err());
        b.push(line("前往", 0.881, 0.247));
        assert!(review_daily(&a, &b, false).is_err());
        b.push(line("确认购买", 0.52, 0.54));
        assert!(review_daily(&b, &b, false).is_err());
    }
}
