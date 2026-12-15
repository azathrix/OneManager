mod package;

use super::{
    current_session, find, process_image, process_session, scan_client, GameWindow, Installation,
    CLIENT, LAUNCHER,
};
use std::{
    ffi::OsString,
    fs, io,
    mem::size_of,
    os::windows::{
        ffi::OsStringExt,
        io::{FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, TryLockError},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{
        ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_ELEVATION_REQUIRED, ERROR_INVALID_PARAMETER,
        ERROR_NO_MORE_FILES, WAIT_OBJECT_0,
    },
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        Threading::{
            OpenProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SYNCHRONIZE,
        },
    },
    UI::WindowsAndMessaging::IsIconic,
};

const START_TIMEOUT: Duration = Duration::from_secs(120);
const POLL_MS: u64 = 750;

#[derive(Clone, PartialEq, Eq)]
struct StartTarget {
    launcher: PathBuf,
    session: u32,
}

struct ActiveStart {
    target: StartTarget,
    deadline: Instant,
}

struct StartRequest<'a> {
    active: &'a mut Option<ActiveStart>,
    target: StartTarget,
}

// Retain the target and deadline after cancellation while the launcher hands
// off to the client, even if the user changes the selected installation.
static ACTIVE_START: Mutex<Option<ActiveStart>> = Mutex::new(None);

pub fn connect_wuthering(
    path: &str,
    allow_start: bool,
    check: impl Fn() -> Result<(), String>,
    wait: impl Fn(u64) -> Result<(), String>,
    progress: impl Fn(&str),
) -> Result<GameWindow, String> {
    check()?;
    if !allow_start {
        return find(path);
    }

    let mut active = ACTIVE_START.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => "已有鸣潮连接请求正在检查或等待启动。",
        TryLockError::Poisoned(_) => "鸣潮启动状态异常。请重新打开管理器。",
    })?;
    let installation = Installation::resolve(path)?;
    let session = current_session()?;
    let probe = || observe(&installation, session);
    wait_ready(
        StartRequest {
            active: &mut active,
            target: StartTarget {
                launcher: installation.launcher.clone(),
                session,
            },
        },
        Instant::now,
        probe,
        || {
            let _signed = installation.trusted_files()?;
            let directory = installation.launcher.parent().expect("local executable");
            let mut command = Command::new(&installation.launcher);
            command.current_dir(directory);
            if let Some(argument) = package::launch_argument(directory) {
                command.arg(argument);
            }
            // Recheck after signature verification in case the user started the game.
            let observed = probe()?;
            if !matches!(observed, Observation::Absent) {
                return Ok(Start::Observed(observed));
            }
            progress("正在从已核验的鸣潮安装目录启动游戏…");
            check()?;
            command.spawn().map_err(launch_error)?;
            Ok(Start::Launched)
        },
        &check,
        wait,
        &progress,
    )
}

enum Observation<T> {
    Ready(T),
    Absent,
    Pending(Waiting),
}

enum Start<T> {
    Launched,
    Observed(Observation<T>),
}

#[derive(PartialEq)]
enum Waiting {
    LaunchHandoff,
    Launcher,
    Client,
    Foreground,
    Window(String),
    Disappeared,
}

impl Waiting {
    fn message(&self) -> &str {
        match self {
            Self::LaunchHandoff => {
                "已请求启动鸣潮，正在等待游戏窗口。请查看启动提示并处理需要确认的事项。"
            }
            Self::Launcher => {
                "鸣潮启动程序正在运行，正在等待客户端窗口。若启动器显示更新，请先完成更新。"
            }
            Self::Client => "检测到鸣潮客户端进程，正在等待可用的游戏窗口。",
            Self::Foreground => {
                "鸣潮在前台或 Windows 正在切换窗口。请切回管理器或其他应用，保持游戏窗口可见。"
            }
            Self::Window(reason) => reason,
            Self::Disappeared => "鸣潮窗口和进程暂时不可见。请检查游戏是否已关闭。",
        }
    }
}

fn timeout(state: Option<&Waiting>) -> String {
    let reason = state.map_or("未能在时限内确认游戏窗口。", Waiting::message);
    format!("鸣潮就绪等待超时。{reason}")
}

fn wait_ready<T>(
    request: StartRequest<'_>,
    now: impl Fn() -> Instant,
    probe: impl Fn() -> Result<Observation<T>, String>,
    start_if_absent: impl FnOnce() -> Result<Start<T>, String>,
    check: impl Fn() -> Result<(), String>,
    wait: impl Fn(u64) -> Result<(), String>,
    progress: impl Fn(&str),
) -> Result<T, String> {
    let StartRequest {
        active: active_start,
        target,
    } = request;
    check()?;
    let started_at = now();
    let mut observed = probe()?;
    let mut deadline = started_at + START_TIMEOUT;
    if now() >= deadline {
        return Err(timeout(None));
    }
    let mut launch_in_progress = false;
    let previous_start = active_start
        .as_ref()
        .filter(|active| active.deadline > started_at);
    if let Some(active) = previous_start.filter(|active| active.target == target) {
        deadline = active.deadline;
        launch_in_progress = true;
    } else if matches!(observed, Observation::Absent) {
        if let Some(active) = previous_start {
            let reason = if active.target.session != target.session {
                "其他 Windows 会话的鸣潮启动仍在等待确认。请等上次启动结束后重试。"
            } else {
                "原安装路径的鸣潮启动仍在等待确认。请等上次启动结束后重试。"
            };
            return Err(reason.into());
        }
        check()?;
        match start_if_absent()? {
            Start::Launched => {
                deadline = now() + START_TIMEOUT;
                *active_start = Some(ActiveStart {
                    target: target.clone(),
                    deadline,
                });
                launch_in_progress = true;
            }
            Start::Observed(current) => observed = current,
        }
    }

    let mut previous = None;
    loop {
        check()?;
        let state = match observed {
            Observation::Ready(window) => {
                if now() >= deadline {
                    return Err(timeout(previous.as_ref()));
                }
                if launch_in_progress {
                    *active_start = None;
                }
                return Ok(window);
            }
            Observation::Pending(state) => state,
            Observation::Absent if launch_in_progress => Waiting::LaunchHandoff,
            Observation::Absent => Waiting::Disappeared,
        };
        let remaining = deadline.saturating_duration_since(now());
        if remaining.is_zero() {
            return Err(timeout(Some(&state)));
        }
        if previous.as_ref() != Some(&state) {
            progress(state.message());
            previous = Some(state);
        }
        wait(POLL_MS.min(remaining.as_millis().max(1) as u64))?;
        check()?;
        if now() >= deadline {
            return Err(timeout(previous.as_ref()));
        }
        observed = probe()?;
    }
}

fn observe(installation: &Installation, session: u32) -> Result<Observation<GameWindow>, String> {
    let Some(window) = scan_client(&installation.client, CLIENT, session)? else {
        return Ok(match running_program(installation, session)? {
            Some(state) => Observation::Pending(state),
            None => Observation::Absent,
        });
    };
    let hwnd = window.window_handle();
    window.check_owner()?;
    if unsafe { IsIconic(hwnd) }.as_bool() {
        return Err("请还原已最小化的鸣潮窗口。".into());
    }
    if window.in_foreground_or_switching() {
        return Ok(Observation::Pending(Waiting::Foreground));
    }
    if let Err(reason) = window.check() {
        return Ok(Observation::Pending(Waiting::Window(reason)));
    }
    installation.trusted_files()?;
    Ok(Observation::Ready(window))
}

fn running_program(installation: &Installation, session: u32) -> Result<Option<Waiting>, String> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }
        .map_err(|error| format!("无法确认鸣潮进程是否已运行：{error}"))?;
    let _snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot.0) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let enumeration_error = |error| format!("无法枚举当前 Windows 会话的游戏进程：{error}");
    unsafe { Process32FirstW(snapshot, &mut entry) }.map_err(enumeration_error)?;
    let mut image = vec![0u16; 32_768];
    let mut launcher_running = false;
    loop {
        let len = entry
            .szExeFile
            .iter()
            .position(|ch| *ch == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = OsString::from_wide(&entry.szExeFile[..len]);
        let pid = entry.th32ProcessID;
        if name.eq_ignore_ascii_case(CLIENT)
            && matches_program(pid, session, CLIENT, &installation.client, &mut image)?
        {
            return Ok(Some(Waiting::Client));
        }
        if name.eq_ignore_ascii_case(LAUNCHER)
            && matches_program(pid, session, LAUNCHER, &installation.launcher, &mut image)?
        {
            launcher_running = true;
        }
        match unsafe { Process32NextW(snapshot, &mut entry) } {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_NO_MORE_FILES.to_hresult() => break,
            Err(error) => return Err(enumeration_error(error)),
        }
    }
    Ok(launcher_running.then_some(Waiting::Launcher))
}

fn matches_program(
    pid: u32,
    session: u32,
    name: &str,
    expected: &Path,
    image: &mut [u16],
) -> Result<bool, String> {
    let unknown = |error: &dyn std::fmt::Display| {
        format!("无法确认已运行的 {name} 的进程身份，请检查 Windows 访问权限：{error}")
    };
    match process_session(pid) {
        Ok(id) if id == session => {}
        Ok(_) => return Ok(false),
        Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(false),
        Err(error) => return Err(unknown(&error)),
    }
    let process = match unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
    } {
        Ok(process) => process,
        Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(false),
        Err(error) => return Err(unknown(&error)),
    };
    let _owned = unsafe { OwnedHandle::from_raw_handle(process.0) };
    let image = match process_image(process, image) {
        Ok(image) => image,
        Err(_) if unsafe { WaitForSingleObject(process, 0) } == WAIT_OBJECT_0 => return Ok(false),
        Err(error) => return Err(unknown(&error)),
    };
    if !image
        .file_name()
        .is_some_and(|file_name| file_name.eq_ignore_ascii_case(name))
    {
        // The snapshot's PID may have been reused since it was taken.
        return Ok(false);
    }
    let image = fs::canonicalize(image).map_err(|error| unknown(&error))?;
    if image != expected {
        if name == LAUNCHER
            || image
                .ancestors()
                .nth(4)
                .is_some_and(|root| root.join(LAUNCHER).is_file())
        {
            return Err("检测到其他安装目录中的鸣潮进程。请核对游戏设置。".into());
        }
        return Ok(false);
    }
    Ok(true)
}

fn launch_error(error: io::Error) -> String {
    match error.raw_os_error().map(|code| code as u32) {
        Some(code) if code == ERROR_ELEVATION_REQUIRED.0 || code == ERROR_CANCELLED.0 => {
            "鸣潮启动需要用户处理 Windows UAC 确认。请手动启动，再回到管理器。".into()
        }
        Some(code) if code == ERROR_ACCESS_DENIED.0 => {
            "Windows 拒绝启动鸣潮。请检查启动程序的访问权限。".into()
        }
        _ => format!("无法启动鸣潮：{error}"),
    }
}

#[cfg(test)]
mod tests;
