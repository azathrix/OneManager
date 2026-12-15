use super::{anchor, blocked, obscured, pure_preview, tab, text, unique, Line, Point, Screen};
use std::time::{Duration, Instant};

const SAMPLE_MS: u64 = 700;
const STARTUP_TIMEOUT: Duration = Duration::from_secs(120);
const EXISTING_WINDOW_TIMEOUT: Duration = Duration::from_secs(15);
const HANDBOOK_TIMEOUT: Duration = Duration::from_secs(10);

fn enter_game(lines: &[Line]) -> Option<Point> {
    // 国服启动页底部的入口与账号表单中的“进入游戏”按钮不同。
    unique(lines, &["点击进入游戏"], [0.40, 0.78, 0.60, 0.96])
}

fn loading(lines: &[Line], labels: &[&str]) -> bool {
    lines.iter().any(|line| {
        (0.36..0.64).contains(&line.x)
            && (0.75..0.97).contains(&line.y)
            && labels.iter().any(|label| text(line).contains(label))
    })
}

fn street(lines: &[Line]) -> Option<Point> {
    const DAYS: &[&str] = &[
        "星期一",
        "星期二",
        "星期三",
        "星期四",
        "星期五",
        "星期六",
        "星期日",
        "星期天",
    ];
    const TIMES: &[&str] = &["上午", "下午", "夜晚", "深夜", "凌晨"];
    let mut days = lines.iter().filter(|line| {
        (0.09..0.22).contains(&line.x)
            && (0.03..0.09).contains(&line.y)
            && DAYS.iter().any(|day| text(line).starts_with(day))
    });
    let day = days.next()?;
    if days.next().is_some() {
        return None;
    }
    // 街区左上角同时显示星期和时段，OCR 有时将二者识别为一行。
    let day_text = text(day);
    let time_with_day = DAYS.iter().any(|name| {
        day_text
            .strip_prefix(name)
            .is_some_and(|suffix| TIMES.contains(&suffix))
    });
    let same_row_time = unique(lines, TIMES, [day.x, day.y - 0.025, 0.24, day.y + 0.025]);
    let other_marker = unique(lines, &["F2", "快捷手册"], [0.74, 0.02, 0.89, 0.15]).or_else(|| {
        unique(
            lines,
            &["按自己的步调度过这一天"],
            [0.005, 0.10, 0.19, 0.28],
        )
    });
    (time_with_day || same_row_time.is_some() || other_marker.is_some()).then_some((day.x, day.y))
}

fn stop_reason(lines: &[Line]) -> Option<&'static str> {
    const PROMPTS: &[(&[&str], &str)] = &[
        (
            &["验证码", "安全验证", "人机验证", "实名认证", "滑动验证"],
            "绝区零需要人工完成安全验证。",
        ),
        (
            &["用户协议", "隐私政策", "服务条款", "个人信息保护"],
            "绝区零需要人工处理协议或隐私提示。",
        ),
        (
            &["购买", "支付", "充值", "月卡", "订阅"],
            "绝区零显示付费提示，请人工处理。",
        ),
        (
            &[
                "账号密码",
                "输入密码",
                "手机号",
                "点击登录",
                "点击登陆",
                "选择账号",
                "登录过期",
                "账号异常",
                "登录失败",
                "登陆失败",
                "登录/注册",
            ],
            "绝区零需要人工登录或检查当前账号。",
        ),
        (
            &[
                "游戏数据已更新",
                "更新资源",
                "网络错误",
                "网络异常",
                "连接失败",
                "重试",
            ],
            "绝区零显示更新或网络提示，请检查客户端。",
        ),
    ];
    for line in lines {
        let label = text(line);
        for (words, reason) in PROMPTS {
            if words.iter().any(|word| label.contains(word)) {
                return Some(reason);
            }
        }
        if (0.2..0.8).contains(&line.x)
            && (0.2..0.8).contains(&line.y)
            && ["切换账号", "退出登录", "进入游戏", "登录", "登陆"].contains(&label.as_str())
        {
            return Some("绝区零需要人工确认当前账号。");
        }
    }
    None
}

fn read(io: &impl Screen) -> Result<Vec<Line>, String> {
    match io.read() {
        // 转场时可能全黑。此时只等待，永远不使用上一帧的识别结果。
        Err(error) if error == "目标窗口返回黑屏或受保护画面" => Ok(Vec::new()),
        result => result,
    }
}

pub(super) fn prepare(
    io: &impl Screen,
    allow_login: bool,
    starting: bool,
    report: impl FnMut(&str),
) -> Result<(), String> {
    let timeout = if starting {
        STARTUP_TIMEOUT
    } else {
        EXISTING_WINDOW_TIMEOUT
    };
    prepare_until(io, allow_login, Instant::now() + timeout, report)
}

pub(super) fn prepare_until(
    io: &impl Screen,
    allow_login: bool,
    mut deadline: Instant,
    mut report: impl FnMut(&str),
) -> Result<(), String> {
    const CONFIG: &[&str] = &["加载配置数据中", "版本校对中"];
    const SERVER: &[&str] = &["登录游戏服务器中", "登录成功"];
    const LOADING: &[&str] = &["登录游戏服务器中", "登录成功", "资源下载中", "加载中"];
    let startup_deadline = Instant::now() + STARTUP_TIMEOUT;
    let mut login_clicks = 0;
    let mut loaded_config = false;
    let mut waiting_for_load = false;
    let mut sent_f2 = false;
    while Instant::now() < deadline {
        let first = read(io)?;
        if deadline.saturating_duration_since(Instant::now()) < Duration::from_millis(SAMPLE_MS) {
            break;
        }
        io.wait(SAMPLE_MS)?;
        let second = read(io)?;
        if Instant::now() >= deadline {
            break;
        }
        let frames = [first, second];
        if let Some(reason) = frames.iter().find_map(|lines| stop_reason(lines)) {
            return Err(reason.into());
        }

        if frames
            .iter()
            .all(|lines| loading(lines, CONFIG) || loading(lines, LOADING))
        {
            if !sent_f2 {
                deadline = deadline.max(startup_deadline);
            }
            if !waiting_for_load {
                report("正在等待绝区零加载…");
                waiting_for_load = true;
            }
            // 持续显示同一个入口不能重放点击。只有确认进入了配置加载阶段才允许第二次。
            if frames.iter().any(|lines| loading(lines, SERVER)) {
                loaded_config = false;
            } else if login_clicks == 1 && frames.iter().all(|lines| loading(lines, CONFIG)) {
                loaded_config = true;
            }
            continue;
        }

        let book_open = anchor(&frames, tab).is_some();
        if book_open && pure_preview(&frames) {
            return Ok(());
        }
        if frames.iter().any(|lines| {
            obscured(lines)
                || (blocked(lines) && !loading(lines, CONFIG) && !loading(lines, LOADING))
        }) {
            return Err("绝区零显示弹窗或登录提示，请检查游戏画面。".into());
        }
        if book_open {
            return Ok(());
        }

        if !sent_f2
            && frames
                .iter()
                .all(|lines| !loading(lines, CONFIG) && !loading(lines, LOADING))
        {
            let entry = anchor(&frames, enter_game);
            let street = anchor(&frames, street);
            if let (Some(point), None) = (entry, street) {
                if !allow_login {
                    return Err("绝区零停在登录入口，请先进入街区或启用按需启动。".into());
                }
                if login_clicks == 0 || (login_clicks == 1 && loaded_config) {
                    io.preflight()?;
                    io.click(point)?;
                    login_clicks += 1;
                    deadline = deadline.max(startup_deadline);
                    report("已点击绝区零进入入口，正在等待画面变化…");
                }
            } else if entry.is_none() && street.is_some() {
                io.preflight()?;
                io.open_handbook()?;
                sent_f2 = true;
                deadline = deadline.min(Instant::now() + HANDBOOK_TIMEOUT);
                report("已向绝区零窗口发送 F2，正在核对快捷手册…");
            }
        }
    }
    io.wait(0)?;
    let reason = if sent_f2 {
        "F2 后未核实快捷手册，超时停止。请确认游戏使用默认快捷键并可接收后台输入。"
    } else if login_clicks > 0 || waiting_for_load {
        "等待绝区零登录或加载超时，请检查游戏画面和后台输入响应。"
    } else {
        "未核实绝区零登录入口、街区或快捷手册，已超时停止。"
    };
    Err(reason.into())
}
