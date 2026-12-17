use super::super::daily::{confirmed_ready, ReadyPage};
use super::{blocked, compact, confirmed, has, login, login_screen, requires_login_verification};
use super::{Action, Control, Line, StepStatus};
use std::time::{Duration, Instant};

const STARTUP_TIMEOUT_SECONDS: u64 = 120;
const STARTUP_INTERVAL_MS: u64 = 1000;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Request {
    Connect,
    Enter,
}

impl Request {
    fn for_action(action: &Action) -> Self {
        match action.evidence.as_str() {
            "点击连接" | "登录" => Self::Connect,
            _ => Self::Enter,
        }
    }
}

fn obstacle(lines: &[Line], login_context: bool) -> Option<&'static str> {
    if requires_login_verification(lines)
        || has(
            lines,
            &[
                "请输入账号",
                "请输入手机号",
                "请输入邮箱",
                "请先登录",
                "登录已过期",
                "选择登录方式",
                "选择已登录账号",
                "选择已保存账号",
                "短信验证",
                "滑块验证",
                "人脸识别",
                "服务条款",
                "使用条款",
                "用户协议",
                "隐私政策",
                "同意协议",
            ],
        )
    {
        return Some("登录需要人工选择账号、验证、凭据或授权，已停止。");
    }
    if has(
        lines,
        &[
            "确认支付",
            "支付确认",
            "支付方式",
            "是否购买",
            "确认购买",
            "购买确认",
            "充值确认",
        ],
    ) || login_context && has(lines, &["购买", "交易", "支付", "充值"])
    {
        return Some("识别到付费提示，已停止登录操作。");
    }
    if !login_context {
        return None;
    }
    if has(
        lines,
        &[
            "资源更新",
            "版本更新",
            "客户端更新",
            "下载资源",
            "版本过低",
            "版本不一致",
            "更新失败",
            "更新完成",
            "重新启动",
            "重启游戏",
            "正在更新",
            "立即更新",
            "检查更新",
        ],
    ) || lines.iter().any(|l| {
        (0.26..0.74).contains(&l.x)
            && (0.10..0.90).contains(&l.y)
            && matches!(compact(l).as_str(), "更新" | "重启")
    }) {
        return Some("客户端要求更新、下载或重启，登录已停止。");
    }
    if has(
        lines,
        &[
            "登录失败",
            "连接失败",
            "登录超时",
            "连接超时",
            "网络异常",
            "网络错误",
            "断开连接",
            "服务器维护",
            "强制下线",
        ],
    ) {
        return Some("客户端显示登录、网络或服务器障碍，已停止。");
    }
    if lines.iter().any(|l| {
        (0.26..0.74).contains(&l.x)
            && (0.16..0.84).contains(&l.y)
            && matches!(
                compact(l).as_str(),
                "公告" | "游戏公告" | "系统提示" | "确定" | "确认" | "取消" | "同意"
            )
    }) {
        return Some("登录画面有公告或待确认提示，请在客户端处理。");
    }
    None
}

fn wait_reason(lines: &[Line]) -> Option<&'static str> {
    if has(lines, &["正在排队", "排队中", "排队人数", "队列位置"]) {
        return Some("客户端正在排队");
    }
    has(
        lines,
        &[
            "正在连接",
            "连接中",
            "登录中",
            "正在登录",
            "正在加载",
            "加载中",
        ],
    )
    .then_some("客户端正在连接、登录或加载")
}

fn observe(
    io: &impl Control,
    seconds: u64,
    interval_ms: u64,
    use_current_page: bool,
    sent: &mut Option<Request>,
) -> Result<Option<ReadyPage>, String> {
    let start = Instant::now();
    let limit = Duration::from_secs(seconds);
    let interval = Duration::from_millis(interval_ms);
    let mut previous_lines = Vec::new();
    let mut previous_action = None;
    let mut previous_current_page = false;
    let mut dismissed = false;
    let mut waiting = None;

    if use_current_page {
        io.progress("正在检查鸣潮当前画面及登录状态");
    } else {
        io.progress(&format!("正在等待鸣潮登录并确认就绪，最长 {seconds} 秒"));
    }
    for sample in 0..(seconds * 1000).div_ceil(interval_ms) {
        if sample > 0 {
            if limit.saturating_sub(start.elapsed()) <= interval {
                break;
            }
            io.wait(interval_ms)?;
        }
        let lines = match io.read(true) {
            Ok(lines) => lines,
            Err(error)
                if (!use_current_page || waiting.is_some() || sent.is_some())
                    && matches!(
                        error.as_str(),
                        "目标窗口返回黑屏或受保护画面"
                            | "采集目标窗口画面超时"
                            | "读取目标窗口客户区画面超时"
                    ) =>
            {
                if waiting != Some("客户端尚未提供可识别的画面") {
                    io.progress("客户端尚未提供可识别的画面，正在等待加载");
                }
                waiting = Some("客户端尚未提供可识别的画面");
                previous_lines.clear();
                previous_action = None;
                previous_current_page = false;
                continue;
            }
            Err(error) => return Err(error),
        };
        if start.elapsed() >= limit {
            break;
        }
        let login_context = !use_current_page
            || sent.is_some()
            || login_screen(&previous_lines)
            || login_screen(&lines);
        if let Some(reason) = obstacle(&lines, login_context) {
            return Err(reason.into());
        }
        if let Some(receipt) = super::monthly_receipt(&lines) {
            if !dismissed
                && super::monthly_receipt(&previous_lines).is_some_and(|a| a.matches(&receipt))
            {
                io.preflight()?;
                receipt.send(io)?;
                dismissed = true;
                io.progress("已关闭月相观测卡奖励回执，正在核对游戏画面");
            }
            previous_current_page = false;
            previous_action = None;
            previous_lines = lines;
            continue;
        }
        let next_wait = wait_reason(&lines);
        if let Some(reason) = next_wait.filter(|&r| Some(r) != waiting) {
            io.progress(reason);
        }
        if waiting.is_none() && next_wait.is_none() {
            if let Some(page) = confirmed_ready(&previous_lines, &lines) {
                io.wait(0)?;
                return Ok(Some(page));
            }
        }
        let current_page = !login_context && next_wait.is_none() && !lines.is_empty();
        if previous_current_page && current_page {
            io.wait(0)?;
            return Ok(None);
        }
        let action = if next_wait.is_some() || blocked(&lines) {
            None
        } else {
            login(&lines)
        };
        if let Some(action) = confirmed(&previous_action, &action) {
            let request = Request::for_action(action);
            if sent.is_none_or(|last| request > last) {
                io.preflight()?;
                *sent = Some(request);
                action.send(io)?;
                io.progress("已向游戏窗口发送登录操作，正在核实就绪画面");
            }
        }
        previous_lines = lines;
        previous_action = action;
        previous_current_page = current_page;
        waiting = next_wait;
    }
    io.wait(0)?;
    if let Some(reason) = waiting {
        return Err(format!("等待登录就绪超时，{reason}。"));
    }
    Err("等待登录就绪超时，未连续确认大世界或索拉指南。".into())
}

fn outcome(
    io: &impl Control,
    seconds: u64,
    interval_ms: u64,
    use_current_page: bool,
) -> (StepStatus, String) {
    let mut sent = None;
    match observe(io, seconds, interval_ms, use_current_page, &mut sent) {
        Ok(Some(page)) => {
            let page = match page {
                ReadyPage::World => "大世界",
                ReadyPage::Guide => "索拉指南",
            };
            if sent.is_some() {
                (StepStatus::Success, format!("已登录并连续核实{page}画面"))
            } else {
                (
                    StepStatus::Skipped,
                    format!("已连续核实{page}画面，游戏已就绪"),
                )
            }
        }
        Ok(None) => (
            StepStatus::Skipped,
            "已确认鸣潮当前画面，继续执行任务".into(),
        ),
        Err(reason) if sent.is_some() => (
            StepStatus::Unknown,
            format!("登录操作可能已发送，未能核实游戏已就绪。{reason}"),
        ),
        Err(reason) => (StepStatus::Failed, reason),
    }
}

pub(super) fn run(io: &impl Control, seconds: u64, interval_ms: u64) -> (StepStatus, String) {
    outcome(io, seconds, interval_ms, false)
}

pub(super) fn prepare(io: &impl Control, starting: bool) -> Result<(), String> {
    let (status, text) = outcome(io, STARTUP_TIMEOUT_SECONDS, STARTUP_INTERVAL_MS, !starting);
    match status {
        StepStatus::Success | StepStatus::Skipped => {
            io.progress(&text);
            Ok(())
        }
        _ => Err(text),
    }
}
