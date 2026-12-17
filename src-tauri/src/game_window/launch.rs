mod package;

use super::{
    current_session, find, find_zenless, local_executable, process_image, process_session,
    scan_client, trusted_file, wide_nul, GameWindow, Installation, CLIENT, LAUNCHER, ZENLESS,
    ZENLESS_PUBLISHER,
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
    sync::{Mutex, TryLockError},
    time::{Duration, Instant},
};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::{
    Foundation::{
        ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_ELEVATION_REQUIRED, ERROR_INVALID_PARAMETER,
        ERROR_NO_MORE_FILES, HWND, WAIT_OBJECT_0,
    },
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        Threading::{
            CreateProcessW, OpenProcess, WaitForSingleObject, PROCESS_INFORMATION,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, STARTF_USESHOWWINDOW,
            STARTUPINFOW,
        },
    },
    UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        SetForegroundWindow, SW_SHOWNOACTIVATE,
    },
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

// Each game has its own handoff. A cancelled start must not block the next game.
static WUTHERING_START: Mutex<Option<ActiveStart>> = Mutex::new(None);
static ZENLESS_START: Mutex<Option<ActiveStart>> = Mutex::new(None);

enum Client {
    Wuthering(Installation),
    Zenless(PathBuf),
}

impl Client {
    fn executable(&self) -> &Path {
        match self {
            Self::Wuthering(installation) => &installation.launcher,
            Self::Zenless(client) => client,
        }
    }

    fn window_target(&self) -> (&Path, &'static str) {
        match self {
            Self::Wuthering(installation) => (&installation.client, CLIENT),
            Self::Zenless(client) => (client, ZENLESS),
        }
    }

    fn signed_files(&self) -> Result<Vec<fs::File>, String> {
        match self {
            Self::Wuthering(installation) => Ok(Vec::from(installation.trusted_files()?)),
            Self::Zenless(client) => Ok(vec![trusted_file(client, ZENLESS, ZENLESS_PUBLISHER)?]),
        }
    }

    fn argument(&self) -> Option<&'static str> {
        match self {
            Self::Wuthering(installation) => {
                package::launch_argument(installation.launcher.parent()?)
            }
            Self::Zenless(_) => None,
        }
    }
}

pub fn connect_wuthering(
    path: &str,
    allow_start: bool,
    check: impl Fn() -> Result<(), String>,
    wait: impl Fn(u64) -> Result<(), String>,
    progress: impl Fn(&str),
) -> Result<(GameWindow, bool), String> {
    check()?;
    if !allow_start {
        return find(path).map(|window| (window, false));
    }
    connect(
        Client::Wuthering(Installation::resolve(path)?),
        check,
        wait,
        progress,
    )
}

pub fn connect_zenless(
    path: &str,
    allow_start: bool,
    check: impl Fn() -> Result<(), String>,
    wait: impl Fn(u64) -> Result<(), String>,
    progress: impl Fn(&str),
) -> Result<(GameWindow, bool), String> {
    check()?;
    if !allow_start {
        return find_zenless(path).map(|window| (window, false));
    }
    connect(
        Client::Zenless(local_executable(Path::new(path), ZENLESS)?),
        check,
        wait,
        progress,
    )
}

fn connect(
    installation: Client,
    check: impl Fn() -> Result<(), String>,
    wait: impl Fn(u64) -> Result<(), String>,
    progress: impl Fn(&str),
) -> Result<(GameWindow, bool), String> {
    let (name, starts) = match installation {
        Client::Wuthering(_) => ("鸣潮", &WUTHERING_START),
        Client::Zenless(_) => ("绝区零", &ZENLESS_START),
    };
    let mut active = starts.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => "该游戏已有连接请求正在检查或等待启动。",
        TryLockError::Poisoned(_) => "游戏启动状态异常。请重新打开管理器。",
    })?;
    let session = current_session()?;
    let restore = std::cell::Cell::new(None);
    let probe = || observe(&installation, session, &restore);
    let spawned = std::cell::Cell::new(None);
    let (mut window, starting) = wait_ready(
        StartRequest {
            active: &mut active,
            target: StartTarget {
                launcher: installation.executable().to_owned(),
                session,
            },
        },
        Instant::now,
        probe,
        || {
            let _signed = installation.signed_files()?;
            let arg = installation.argument();
            // Recheck after verifying the files; a user may have started the game in the meantime.
            let observed = probe()?;
            if !matches!(observed, Observation::Absent) {
                return Ok(Start::Observed(observed));
            }
            progress(&format!("正在从已核验的安装目录启动{name}…"));
            check()?;
            restore.set(Focus::current());
            spawned.set(Some(spawn_client(installation.executable(), arg)?));
            Ok(Start::Launched)
        },
        &check,
        wait,
        &progress,
    )?;
    if let Some((pid, _handle)) = spawned.take() {
        // Retain the launcher handle until the direct child relationship is checked.
        window.started_here = window.pid == pid || direct_child(window.pid, pid);
    }
    Ok((window, starting))
}

fn direct_child(child: u32, parent: u32) -> bool {
    let Ok(raw) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return false;
    };
    let _owned = unsafe { OwnedHandle::from_raw_handle(raw.0) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut status = unsafe { Process32FirstW(raw, &mut entry) };
    while status.is_ok() {
        if entry.th32ProcessID == child {
            return entry.th32ParentProcessID == parent;
        }
        status = unsafe { Process32NextW(raw, &mut entry) };
    }
    false
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Focus {
    hwnd: HWND,
    pid: u32,
    thread: u32,
}

impl Focus {
    fn current() -> Option<Self> {
        Self::identify(unsafe { GetForegroundWindow() })
    }

    fn identify(hwnd: HWND) -> Option<Self> {
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        (thread != 0 && pid != 0).then_some(Self { hwnd, pid, thread })
    }

    // Only restore the displaced window when this launch took its place.
    // Never take focus away from a third app, unminimize a window or retry in a loop.
    fn after_launch(self, game: HWND) {
        if self.hwnd != game
            && Self::identify(self.hwnd) == Some(self)
            && unsafe {
                IsWindowVisible(self.hwnd).as_bool()
                    && !IsIconic(self.hwnd).as_bool()
                    && GetForegroundWindow() == game
            }
        {
            unsafe {
                let _ = SetForegroundWindow(self.hwnd);
            }
        }
    }
}

fn spawn_client(exe: &Path, argument: Option<&'static str>) -> Result<(u32, OwnedHandle), String> {
    let application = wide_nul(exe.as_os_str());
    let directory = wide_nul(exe.parent().ok_or("客户端缺少安装目录。")?.as_os_str());
    // Use an explicit executable and only the built-in resource quality flag. No shell.
    let mut command = OsString::from("\"");
    command.push(exe);
    command.push("\"");
    if let Some(flag) = argument {
        command.push(" ");
        command.push(flag);
    }
    let mut command = wide_nul(&command);
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        dwFlags: STARTF_USESHOWWINDOW,
        wShowWindow: SW_SHOWNOACTIVATE.0 as u16,
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(
            PCWSTR(application.as_ptr()),
            Some(PWSTR(command.as_mut_ptr())),
            None,
            None,
            false,
            Default::default(),
            None,
            PCWSTR(directory.as_ptr()),
            &startup,
            &mut info,
        )
        .map_err(|err| launch_error(io::Error::from_raw_os_error(err.code().0 & 0xffff)))?;
        let process = OwnedHandle::from_raw_handle(info.hProcess.0);
        let _thread = OwnedHandle::from_raw_handle(info.hThread.0);
        Ok((info.dwProcessId, process))
    }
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
            Self::LaunchHandoff => "已请求启动游戏，正在等待客户端窗口。",
            Self::Launcher => "游戏启动程序正在运行，正在等待客户端窗口。",
            Self::Client => "检测到游戏客户端进程，正在等待可用的游戏窗口。",
            Self::Foreground => "游戏仍在前台或 Windows 正在切换窗口，正在等待后台就绪。",
            Self::Window(reason) => reason,
            Self::Disappeared => "游戏窗口和进程暂时不可见。请检查游戏是否已关闭。",
        }
    }
}

fn timeout(state: Option<&Waiting>) -> String {
    let reason = state.map_or("未能在时限内确认游戏窗口。", Waiting::message);
    if matches!(state, Some(Waiting::Foreground)) {
        return "游戏就绪等待超时。系统未允许恢复原窗口，请切回管理器或其他应用并保持游戏未最小化。".into();
    }
    format!("游戏就绪等待超时。{reason}")
}

fn wait_ready<T>(
    request: StartRequest<'_>,
    now: impl Fn() -> Instant,
    probe: impl Fn() -> Result<Observation<T>, String>,
    start_if_absent: impl FnOnce() -> Result<Start<T>, String>,
    check: impl Fn() -> Result<(), String>,
    wait: impl Fn(u64) -> Result<(), String>,
    progress: impl Fn(&str),
) -> Result<(T, bool), String> {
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
                "其他 Windows 会话的游戏启动仍在等待确认。请等上次启动结束后重试。"
            } else {
                "原安装路径的游戏启动仍在等待确认。请等上次启动结束后重试。"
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

    let preparing = launch_in_progress
        || matches!(
            observed,
            Observation::Pending(Waiting::Client | Waiting::Launcher)
        );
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
                return Ok((window, preparing));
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

fn observe(
    installation: &Client,
    session: u32,
    restore: &std::cell::Cell<Option<Focus>>,
) -> Result<Observation<GameWindow>, String> {
    let (path, name) = installation.window_target();
    let Some(window) = scan_client(path, name, session)? else {
        return Ok(match running_program(installation, session)? {
            Some(state) => Observation::Pending(state),
            None => Observation::Absent,
        });
    };
    let hwnd = window.window_handle();
    window.check_owner()?;
    if unsafe { IsIconic(hwnd) }.as_bool() {
        return Err("请还原已最小化的游戏窗口。".into());
    }
    if let Some(original) = restore.take() {
        original.after_launch(hwnd);
    }
    if window.in_foreground_or_switching() {
        return Ok(Observation::Pending(Waiting::Foreground));
    }
    if let Err(reason) = window.check() {
        return Ok(Observation::Pending(Waiting::Window(reason)));
    }
    installation.signed_files()?;
    Ok(Observation::Ready(window))
}

fn running_program(installation: &Client, session: u32) -> Result<Option<Waiting>, String> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }
        .map_err(|error| format!("无法确认游戏进程是否已运行：{error}"))?;
    let _snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot.0) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let enumeration_error = |error| format!("无法枚举当前 Windows 会话的游戏进程：{error}");
    unsafe { Process32FirstW(snapshot, &mut entry) }.map_err(enumeration_error)?;
    let mut image = vec![0u16; 32_768];
    let (client, filename) = installation.window_target();
    let mut launcher_running = false;
    loop {
        let len = entry
            .szExeFile
            .iter()
            .position(|ch| *ch == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = OsString::from_wide(&entry.szExeFile[..len]);
        let pid = entry.th32ProcessID;
        if name.eq_ignore_ascii_case(filename)
            && matches_program(pid, session, filename, client, &mut image)?
        {
            return Ok(Some(Waiting::Client));
        }
        if matches!(installation, Client::Wuthering(_))
            && name.eq_ignore_ascii_case(LAUNCHER)
            && matches_program(
                pid,
                session,
                LAUNCHER,
                installation.executable(),
                &mut image,
            )?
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
            || name == ZENLESS
            || image
                .ancestors()
                .nth(4)
                .is_some_and(|root| root.join(LAUNCHER).is_file())
        {
            return Err("检测到其他安装目录中的游戏进程。请核对游戏设置。".into());
        }
        return Ok(false);
    }
    Ok(true)
}

fn launch_error(error: io::Error) -> String {
    match error.raw_os_error().map(|code| code as u32) {
        Some(code) if code == ERROR_ELEVATION_REQUIRED.0 || code == ERROR_CANCELLED.0 => {
            "Windows 要求 UAC 授权，本次未启动游戏。".into()
        }
        Some(code) if code == ERROR_ACCESS_DENIED.0 => {
            "Windows 拒绝启动游戏。请检查启动程序的访问权限。".into()
        }
        _ => format!("无法启动游戏：{error}"),
    }
}

#[cfg(test)]
mod tests;
