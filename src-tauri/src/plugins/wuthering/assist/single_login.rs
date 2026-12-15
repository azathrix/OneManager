use super::super::daily::{confirmed_ready, ReadyPage};
use super::{blocked, compact, confirmed, has, login, requires_login_verification};
use super::{Action, Control, Line, StepStatus};
use std::time::{Duration, Instant};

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

fn obstacle(lines: &[Line]) -> Option<&'static str> {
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
    sent: &mut Option<Request>,
) -> Result<ReadyPage, String> {
    let start = Instant::now();
    let limit = Duration::from_secs(seconds);
    let interval = Duration::from_millis(interval_ms);
    let mut previous_lines = Vec::new();
    let mut previous_action = None;
    let mut waiting = None;

    io.progress(&format!("正在等待鸣潮登录并确认就绪，最长 {seconds} 秒"));
    for sample in 0..(seconds * 1000).div_ceil(interval_ms) {
        if sample > 0 {
            if limit.saturating_sub(start.elapsed()) <= interval {
                break;
            }
            io.wait(interval_ms)?;
        }
        let lines = io.read(true)?;
        if start.elapsed() >= limit {
            break;
        }
        if let Some(reason) = obstacle(&lines) {
            return Err(reason.into());
        }
        let next_wait = wait_reason(&lines);
        if let Some(reason) = next_wait.filter(|&r| Some(r) != waiting) {
            io.progress(reason);
        }
        if waiting.is_none() && next_wait.is_none() {
            if let Some(page) = confirmed_ready(&previous_lines, &lines) {
                io.wait(0)?;
                return Ok(page);
            }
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
        waiting = next_wait;
    }
    io.wait(0)?;
    if let Some(reason) = waiting {
        return Err(format!("等待登录就绪超时，{reason}。"));
    }
    Err("等待登录就绪超时，未连续确认大世界或索拉指南。".into())
}

pub(super) fn run(io: &impl Control, seconds: u64, interval_ms: u64) -> (StepStatus, String) {
    let mut sent = None;
    match observe(io, seconds, interval_ms, &mut sent) {
        Ok(page) => {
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
        Err(reason) if sent.is_some() => (
            StepStatus::Unknown,
            format!("登录操作可能已发送，未能核实游戏已就绪。{reason}"),
        ),
        Err(reason) => (StepStatus::Failed, reason),
    }
}
