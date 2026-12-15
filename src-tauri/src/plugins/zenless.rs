//! 国服快捷手册。后台输入以连续两帧确认的界面和目标为前提。
mod startup;

use super::{
    desktop::{Job, Session},
    fail, input_access, Diagnosis, Plugin, Task,
};
use crate::{
    game_window::{connect_zenless, discover_zenless, find_zenless},
    scheduler::{Progress, StepStatus, TaskResult},
    vision::Line,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    sync::{atomic::AtomicBool, mpsc::Sender, Arc},
};

pub(super) const PLUGIN: Plugin = Plugin {
    game_id: "zenless-zone-zero",
    can_launch: true,
    entry: "handbook",
    manifest: include_str!("zenless.json"),
    defaults: || json!({"gamePath":discover_zenless(),"tasks":[{"id":"start","taskId":"check-window","params":{"sampleIntervalMs":700,"requireHandbook":false}}]}),
    diagnose,
    validate_manifest: |tasks: &[Task]| {
        if tasks.len() != 3 {
            return Err("绝区零任务定义不完整".into());
        }
        for task in tasks {
            parse_action(&task.id, &task.defaults)?;
        }
        Ok(())
    },
    validate: |v| parse(v).map(|_| ()),
    run,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Table {
    game_path: String,
    tasks: Vec<Row>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Row {
    id: String,
    #[serde(default = "super::enabled_by_default")]
    enabled: bool,
    task_id: String,
    params: Value,
}
#[derive(Deserialize)]
#[serde(
    tag = "taskId",
    content = "params",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Action {
    CheckWindow {
        require_handbook: bool,
        sample_interval_ms: u64,
    },
    OpenErrands {
        sample_interval_ms: u64,
    },
    ClaimEngagement {
        sample_interval_ms: u64,
    },
}
impl Action {
    fn interval(&self) -> u64 {
        match *self {
            Self::CheckWindow {
                sample_interval_ms, ..
            }
            | Self::OpenErrands { sample_interval_ms }
            | Self::ClaimEngagement { sample_interval_ms } => sample_interval_ms,
        }
    }
    fn name(&self) -> &'static str {
        match self {
            Self::CheckWindow { .. } => "检查后台画面",
            Self::OpenErrands { .. } => "切换到日常",
            Self::ClaimEngagement { .. } => "领取活跃度奖励",
        }
    }
}
fn parse_action(id: &str, params: &Value) -> Result<Action, String> {
    let action: Action = serde_json::from_value(json!({"taskId":id,"params":params}))
        .map_err(|_| "不支持的绝区零任务或参数")?;
    if !(300..=3000).contains(&action.interval()) {
        return Err("识别间隔须为 300 至 3000 毫秒".into());
    }
    Ok(action)
}
type Plan = (String, Vec<(String, Action)>);
fn parse(v: &Value) -> Result<Plan, String> {
    let table: Table = serde_json::from_value(v.clone()).map_err(|_| "绝区零任务表格式不正确")?;
    if table.game_path.len() > 1024
        || table.game_path.contains(char::is_control)
        || !(1..=32).contains(&table.tasks.len())
    {
        return Err("路径或任务表长度不正确".into());
    }
    let mut ids = HashSet::new();
    let mut tasks = Vec::new();
    for row in table.tasks {
        if row.id.trim().is_empty()
            || row.id.len() > 128
            || row.id.contains(char::is_control)
            || !ids.insert(row.id.clone())
        {
            return Err("任务行标识无效或重复".into());
        }
        let action = parse_action(&row.task_id, &row.params)?;
        if row.enabled {
            tasks.push((row.id, action));
        }
    }
    if tasks.is_empty() {
        return Err("请至少启用一项任务。".into());
    }
    Ok((table.game_path, tasks))
}

type Point = (f32, f32);
trait Screen {
    fn read(&self) -> Result<Vec<Line>, String>;
    fn wait(&self, ms: u64) -> Result<(), String>;
    fn click(&self, point: Point) -> Result<(), String>;
    fn open_handbook(&self) -> Result<(), String>;
    fn preflight(&self) -> Result<(), String> {
        Ok(())
    }
}
impl Screen for Session<'_> {
    fn read(&self) -> Result<Vec<Line>, String> {
        self.0.read(self.1, None)
    }
    fn wait(&self, ms: u64) -> Result<(), String> {
        self.0.wait(ms)
    }
    fn click(&self, point: Point) -> Result<(), String> {
        self.mouse(point, true)
    }
    fn open_handbook(&self) -> Result<(), String> {
        use windows::Win32::UI::Input::KeyboardAndMouse::VK_F2;
        self.send_key(VK_F2.0)
    }
    fn preflight(&self) -> Result<(), String> {
        self.target().map(|_| ())
    }
}
fn text(l: &Line) -> String {
    l.text.split_whitespace().collect()
}
fn unique(lines: &[Line], names: &[&str], rect: [f32; 4]) -> Option<Point> {
    let [x1, y1, x2, y2] = rect;
    let mut matches = lines.iter().filter(|l| {
        (x1..x2).contains(&l.x)
            && (y1..y2).contains(&l.y)
            && l.width < 0.25
            && l.height < 0.09
            && names.contains(&text(l).as_str())
    });
    let first = matches.next()?;
    matches.next().is_none().then_some((first.x, first.y))
}
fn stable(a: Option<Point>, b: Option<Point>) -> Option<Point> {
    let (a, b) = (a?, b?);
    ((a.0 - b.0).abs() < 0.012 && (a.1 - b.1).abs() < 0.012).then_some(b)
}
fn tab(lines: &[Line]) -> Option<Point> {
    const BAR: [f32; 4] = [0.34, 0.10, 0.89, 0.23];
    let count = ["训练", "目标", "作战", "战术"]
        .iter()
        .filter(|name| unique(lines, &[name], BAR).is_some())
        .count();
    if count < 2 {
        return None;
    }
    unique(lines, &["日常"], BAR)
}
fn reward(lines: &[Line]) -> Option<Point> {
    tab(lines)?;
    unique(lines, &["今日最大活跃度"], [0.20, 0.21, 0.36, 0.32])
}
fn blocked(lines: &[Line]) -> bool {
    lines.iter().any(|l| {
        let label = text(l);
        // Normal errands are displayed to the right of the reward panel.
        if l.x > 0.5
            && (0.25..0.91).contains(&l.y)
            && (label == "登录游戏"
                || label
                    .strip_prefix("消耗")
                    .and_then(|v| v.strip_suffix("电量"))
                    .is_some_and(|n| n.trim_end_matches('点').parse::<u16>().is_ok()))
        {
            return false;
        }
        [
            "购买",
            "支付",
            "充值",
            "消耗",
            "使用道具",
            "验证码",
            "登录",
            "授权",
            "更新资源",
            "退出游戏",
            "网络错误",
            "取消",
            "重试",
            "解锁等级",
        ]
        .iter()
        .any(|s| label.contains(s))
    })
}
type Pair = [Vec<Line>; 2];
fn pair(io: &impl Screen, ms: u64) -> Result<Pair, String> {
    let first = io.read()?;
    io.wait(ms)?;
    let second = io.read()?;
    if first.is_empty() || second.is_empty() {
        return Err("未连续识别到文字，请保持游戏正常渲染".into());
    }
    Ok([first, second])
}
fn anchor(frames: &Pair, find: fn(&[Line]) -> Option<Point>) -> Option<Point> {
    stable(find(&frames[0]), find(&frames[1]))
}
fn probe(frames: &Pair, require: bool) -> Result<String, String> {
    let scene = if anchor(frames, reward).is_some() {
        "快捷手册 · 日常"
    } else if anchor(frames, tab).is_some() {
        "快捷手册"
    } else if require {
        return Err("请打开快捷手册并保持标签栏可见".into());
    } else {
        "当前页面未识别"
    };
    Ok(format!("后台画面可读 · {scene} · 未发送输入"))
}
pub(super) fn diagnose(path: &str) -> Result<Diagnosis, String> {
    let window = find_zenless(path)?;
    let (messages, _) = std::sync::mpsc::channel();
    let job = Job {
        cancelled: Arc::default(),
        messages,
    };
    let capture = pair(&Session(&job, &window), 700).and_then(|frames| probe(&frames, false));
    Ok(Diagnosis {
        capture,
        input_access: input_access(window.check_input_access()),
    })
}
fn preview(lines: &[Line]) -> Option<Point> {
    unique(lines, &["奖励预览"], [0.19, 0.15, 0.38, 0.31])
}
const RECEIPTS: &[&str] = &["获得奖励", "获得物品", "奖励领取成功", "恭喜获得"];
fn pure_preview(frames: &Pair) -> bool {
    anchor(frames, preview).is_some()
        && frames.iter().all(|lines| {
            !blocked(lines)
                && !lines.iter().any(|l| {
                    let title = text(l);
                    RECEIPTS.contains(&title.as_str()) || matches!(title.as_str(), "确认" | "确定")
                })
        })
}
fn receipt(lines: &[Line]) -> Option<Point> {
    unique(lines, RECEIPTS, [0.16, 0.08, 0.84, 0.58])?;
    unique(lines, &["确认"], [0.44, 0.63, 0.59, 0.73])
}
fn obscured(lines: &[Line]) -> bool {
    lines.iter().any(|l| {
        RECEIPTS.contains(&text(l).as_str())
            || matches!(text(l).as_str(), "确认" | "确定" | "奖励预览" | "关闭")
    })
}
type Outcome = Result<(StepStatus, String), String>;
fn execute(io: &impl Screen, action: &Action) -> Outcome {
    use StepStatus::{Skipped, Success, Unknown};
    let ms = action.interval();
    let frames = pair(io, ms)?;
    if let Action::CheckWindow {
        require_handbook, ..
    } = action
    {
        return Ok((Success, probe(&frames, *require_handbook)?));
    }
    if pure_preview(&frames) && anchor(&frames, reward).is_some() {
        return Ok((Skipped, "日常页已显示奖励预览，没有重复操作".into()));
    }
    if frames.iter().any(|v| blocked(v) || obscured(v)) {
        return Err("识别到弹窗、登录或交易提示，未操作".into());
    }
    if matches!(action, Action::OpenErrands { .. }) {
        if anchor(&frames, reward).is_some() {
            return Ok((Skipped, "已在日常页".into()));
        }
        let target = anchor(&frames, tab).ok_or("未能核实快捷手册的日常标签")?;
        io.preflight()?;
        io.click(target)?;
        for _ in 0..3 {
            io.wait(600)?;
            let after = pair(io, ms)?;
            if after.iter().any(|v| blocked(v) || obscured(v)) {
                break;
            }
            if anchor(&after, reward).is_some() {
                return Ok((Success, "已确认日常页活跃度入口".into()));
            }
        }
        return Err("没有确认切换成功，请检查游戏画面".into());
    }
    let target =
        anchor(&frames, reward).ok_or("请先打开快捷手册的日常页，未核实今日最大活跃度入口")?;
    io.preflight()?;
    // The initial click can apply a reward before the receipt is visible. Never replay it.
    let check = || -> Outcome {
        io.click(target)?;
        for _ in 0..3 {
            io.wait(800)?;
            let after = pair(io, ms)?;
            if after.iter().any(|v| blocked(v)) {
                break;
            }
            if pure_preview(&after) {
                return Ok((
                    Skipped,
                    "出现奖励预览，可能已领或活跃度不足，未计入领取".into(),
                ));
            }
            if after.iter().any(|v| preview(v).is_some()) {
                break;
            }
            if let Some(ok) = anchor(&after, receipt) {
                io.click(ok)?;
                return Ok((Success, "已核实活跃度奖励回执".into()));
            }
        }
        Err("未核实活跃度奖励回执".into())
    };
    Ok(check()
        .unwrap_or_else(|error| (Unknown, format!("领取结果不明，已停止，不会重试。{error}"))))
}

fn run(
    value: &Value,
    cancelled: Arc<AtomicBool>,
    messages: Sender<Progress>,
    allow_start: bool,
) -> TaskResult {
    let job = Job {
        cancelled,
        messages,
    };
    let perform = || -> Result<String, String> {
        let (path, steps) = parse(value)?;
        job.check()?;
        job.progress("正在核对绝区零客户端和后台窗口…");
        let (window, starting) = connect_zenless(
            &path,
            allow_start,
            || job.check(),
            |ms| job.wait(ms),
            |note| job.progress(note),
        )?;
        let io = Session(&job, &window);
        if needs_handbook(&steps) {
            startup::prepare(&io, allow_start, starting, |note| job.progress(note))?;
        }
        let mut results = Vec::new();
        for (id, action) in steps {
            job.check()?;
            job.step_progress(&id, StepStatus::Running, action.name());
            let (mut status, note) =
                execute(&io, &action).unwrap_or_else(|e| (StepStatus::Failed, e));
            if job.check().is_err() {
                status = StepStatus::Cancelled
            }
            job.step_progress(&id, status, &note);
            results.push(format!("{} · {note}", action.name()));
            if !matches!(status, StepStatus::Success | StepStatus::Skipped) {
                return Err(results.join("\n"));
            }
        }
        Ok(results.join("\n"))
    };
    match perform() {
        Ok(message) => TaskResult {
            success: true,
            retryable: false,
            message,
        },
        Err(e) => fail(e),
    }
}

fn needs_handbook(steps: &[(String, Action)]) -> bool {
    steps
        .iter()
        .any(|(_, action)| !matches!(action, Action::CheckWindow { .. }))
}

#[cfg(test)]
mod tests;
