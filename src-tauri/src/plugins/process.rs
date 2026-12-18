use super::protocol::{encode_frame, read_frame, Action, Input, Manifest, Output, Reply, VERSION};
use crate::scheduler::{Progress, StepStatus, TaskResult};
use om_engine::protocol::{
    encode_frame as encode_lua_frame, read_frame as read_lua_frame, Action as LuaAction,
    Diagnosis as LuaDiagnosis, Input as LuaInput, LiveEvent, LuaContext, Output as LuaOutput,
    Progress as LuaProgress, Reply as LuaReply, StepStatus as LuaStepStatus,
    TaskResult as LuaTaskResult, PROTOCOL_VERSION as LUA_PROTOCOL_VERSION,
};
use std::{
    io::{BufReader, Write},
    mem::size_of,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::HANDLE,
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
                SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
            },
            Threading::CREATE_NO_WINDOW,
        },
    },
};

const CONTROL_TIMEOUT: Duration = Duration::from_secs(30);
// 游戏任务允许单步辅助最多一小时。每条进度消息重新开始计算静默时间。
const RUN_SILENCE: Duration = Duration::from_secs(75 * 60);
const RUN_TIMEOUT: Duration = Duration::from_secs(48 * 60 * 60);
const CANCEL_GRACE: Duration = Duration::from_secs(8);
const POLL_INTERVAL: Duration = Duration::from_millis(50);

enum Event {
    Output(Output),
    ReadFailed,
    WriteFailed,
    Exit,
}

pub(super) struct Process {
    child: Child,
    _job: OwnedHandle,
    path: PathBuf,
    input: Sender<Vec<u8>>,
    events: Receiver<Event>,
    next_id: u64,
    manifest: Option<Manifest>,
}

impl Process {
    pub(super) fn spawn(path: &Path) -> Result<Self, String> {
        let job = create_job().map_err(|e| format!("无法建立插件进程的退出清理：{e}"))?;
        let mut child = Command::new(path)
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("无法启动游戏插件进程：{e}"))?;
        if let Err(error) = unsafe {
            AssignProcessToJobObject(HANDLE(job.as_raw_handle()), HANDLE(child.as_raw_handle()))
        } {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("无法登记游戏插件进程的退出清理：{error}"));
        }
        let (input, commands) = mpsc::channel::<Vec<u8>>();
        let (send, events) = mpsc::sync_channel(64);
        let mut process = Self {
            child,
            _job: job,
            path: path.to_owned(),
            input,
            events,
            next_id: 1,
            manifest: None,
        };
        let mut stdin = process.child.stdin.take().expect("piped plugin stdin");
        let stdout = process.child.stdout.take().expect("piped plugin stdout");
        let report = send.clone();
        thread::Builder::new()
            .name("plugin-stdin".into())
            .spawn(move || {
                for data in commands {
                    if stdin.write_all(&data).is_err() {
                        let _ = report.send(Event::WriteFailed);
                        break;
                    }
                }
            })
            .map_err(|e| format!("无法启动插件输入管道：{e}"))?;
        thread::Builder::new()
            .name("plugin-stdout".into())
            .spawn(move || {
                let mut stdout = BufReader::new(stdout);
                loop {
                    let event = match read_frame(&mut stdout) {
                        Ok(Some(output)) => Event::Output(output),
                        Ok(None) => Event::Exit,
                        Err(_) => Event::ReadFailed,
                    };
                    let terminal = matches!(event, Event::Exit | Event::ReadFailed);
                    if send.send(event).is_err() || terminal {
                        break;
                    }
                }
            })
            .map_err(|e| format!("无法启动插件输出管道：{e}"))?;
        Ok(process)
    }

    pub(super) fn matches(&mut self, path: &Path) -> bool {
        self.path == path && matches!(self.child.try_wait(), Ok(None))
    }

    pub(super) fn describe(
        &mut self,
        game_id: &str,
        refresh: bool,
    ) -> Result<Result<Manifest, String>, String> {
        if let Some(manifest) = self.manifest.as_ref().filter(|_| !refresh) {
            return Ok(Ok(manifest.clone()));
        }
        match self.call(game_id, Action::Describe, None, |_| {})? {
            Ok(Reply::Manifest(manifest)) => {
                manifest.check(game_id)?;
                self.manifest = Some((*manifest).clone());
                Ok(Ok(*manifest))
            }
            Ok(_) => Err("插件未返回所请求的清单。".into()),
            Err(e) => Ok(Err(e)),
        }
    }

    pub(super) fn call(
        &mut self,
        game_id: &str,
        action: Action,
        cancel: Option<&AtomicBool>,
        mut progress: impl FnMut(Progress),
    ) -> Result<Result<Reply, String>, String> {
        if cancel.is_some_and(|cancel| cancel.load(Ordering::Acquire)) {
            return Ok(Err("已取消。".into()));
        }
        let running = matches!(&action, Action::Run { .. });
        let resident = matches!(&action, Action::Run { config, .. } if config["resident"] == true);
        let id = self.next_id;
        self.next_id += 1;
        self.send(Input::Request {
            id,
            protocol: VERSION,
            game_id: game_id.to_owned(),
            action,
        })?;
        let started = Instant::now();
        let mut latest_progress = started;
        let mut cancel_sent = None;
        loop {
            if cancel_sent.is_none() && cancel.is_some_and(|cancel| cancel.load(Ordering::Acquire))
            {
                self.send(Input::Cancel { id })?;
                cancel_sent = Some(Instant::now());
            }
            if cancel_sent.is_some_and(|sent| sent.elapsed() >= CANCEL_GRACE) {
                return Err("插件未及时响应取消，进程已终止。".into());
            }
            if if running {
                (!resident && started.elapsed() >= RUN_TIMEOUT)
                    || latest_progress.elapsed() >= RUN_SILENCE
            } else {
                started.elapsed() >= CONTROL_TIMEOUT
            } {
                return Err("插件响应超时，进程已终止。".into());
            }
            match self.events.recv_timeout(POLL_INTERVAL) {
                Ok(Event::Output(Output::Progress {
                    id: from,
                    progress: item,
                })) if running && from == id => {
                    latest_progress = Instant::now();
                    progress(item);
                }
                Ok(Event::Output(Output::Complete { id: from, result })) if from == id => {
                    return Ok(result);
                }
                Ok(Event::Output(_)) | Ok(Event::ReadFailed) => {
                    return Err("插件返回了无效的进程协议消息。".into());
                }
                Ok(Event::WriteFailed) => return Err("无法将请求发送到游戏插件。".into()),
                Ok(Event::Exit) | Err(RecvTimeoutError::Disconnected) => {
                    return Err("游戏插件异常退出，未返回结果。".into());
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    fn send(&self, input: Input) -> Result<(), String> {
        let frame = encode_frame(&input).map_err(|e| format!("无法编码插件请求：{e}"))?;
        self.input
            .send(frame)
            .map_err(|_| "插件输入管道已关闭。".into())
    }
}

fn create_job() -> windows::core::Result<OwnedHandle> {
    unsafe {
        let handle = CreateJobObjectW(None, PCWSTR::null())?;
        let job = OwnedHandle::from_raw_handle(handle.0);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // 宿主退出会终止插件。用户已允许启动的游戏客户端可以继续运行。
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
        SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )?;
        Ok(job)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(super) fn convert_step_status(status: LuaStepStatus) -> StepStatus {
    match status {
        LuaStepStatus::Running => StepStatus::Running,
        LuaStepStatus::Success => StepStatus::Success,
        LuaStepStatus::Failed => StepStatus::Failed,
        LuaStepStatus::Cancelled => StepStatus::Cancelled,
        LuaStepStatus::Interrupted => StepStatus::Interrupted,
        LuaStepStatus::Unknown => StepStatus::Unknown,
        LuaStepStatus::Skipped => StepStatus::Skipped,
    }
}

pub(super) fn convert_progress(progress: LuaProgress) -> Progress {
    match progress {
        LuaProgress::Message(message) => Progress::Message(message),
        LuaProgress::Step {
            id,
            status,
            message,
        } => Progress::Step {
            id,
            status: convert_step_status(status),
            message,
        },
    }
}

pub(super) fn convert_task_result(result: LuaTaskResult) -> TaskResult {
    TaskResult {
        success: result.success,
        retryable: result.retryable,
        message: result.message,
    }
}

pub(super) fn convert_diagnosis(report: LuaDiagnosis) -> super::protocol::Diagnosis {
    super::protocol::Diagnosis {
        capture: report.capture,
        input_access: report.input_access,
    }
}

enum LuaEvent {
    Output(LuaOutput),
    ReadFailed,
    WriteFailed,
    Exit,
}

enum LuaBackend {
    Child {
        child: Child,
        _job: OwnedHandle,
    },
    #[cfg(test)]
    InProcess {
        alive: std::sync::Arc<AtomicBool>,
        handle: Option<thread::JoinHandle<()>>,
    },
}

pub(super) struct LuaProcess {
    backend: LuaBackend,
    pack_dir: PathBuf,
    input: Sender<Vec<u8>>,
    events: Receiver<LuaEvent>,
    next_id: u64,
    manifest: Option<Manifest>,
}

impl LuaProcess {
    pub(super) fn spawn(pack_dir: &Path) -> Result<Self, String> {
        #[cfg(test)]
        {
            return Self::spawn_in_process(pack_dir);
        }
        #[cfg(not(test))]
        {
            let exe = std::env::current_exe().map_err(|e| format!("无法定位主程序路径：{e}"))?;
            Self::spawn_child(&exe, &[om_engine::runner::WORKER_ARG], pack_dir)
        }
    }

    #[allow(dead_code)]
    pub(super) fn spawn_child(exe: &Path, args: &[&str], pack_dir: &Path) -> Result<Self, String> {
        let job = create_job().map_err(|e| format!("无法建立 Lua 插件进程的退出清理：{e}"))?;
        let mut child = Command::new(exe)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("无法启动 Lua 插件进程：{e}"))?;
        if let Err(error) = unsafe {
            AssignProcessToJobObject(HANDLE(job.as_raw_handle()), HANDLE(child.as_raw_handle()))
        } {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("无法登记 Lua 插件进程的退出清理：{error}"));
        }
        let (input, commands) = mpsc::channel::<Vec<u8>>();
        let (send, events) = mpsc::sync_channel(128);
        let mut stdin = child.stdin.take().expect("piped lua plugin stdin");
        let stdout = child.stdout.take().expect("piped lua plugin stdout");
        let report = send.clone();
        thread::Builder::new()
            .name("lua-plugin-stdin".into())
            .spawn(move || {
                for data in commands {
                    if stdin.write_all(&data).is_err() || stdin.flush().is_err() {
                        let _ = report.send(LuaEvent::WriteFailed);
                        break;
                    }
                }
            })
            .map_err(|e| format!("无法启动 Lua 插件输入管道：{e}"))?;
        thread::Builder::new()
            .name("lua-plugin-stdout".into())
            .spawn(move || {
                let mut stdout = BufReader::new(stdout);
                loop {
                    let event = match read_lua_frame::<LuaOutput>(&mut stdout) {
                        Ok(Some(output)) => LuaEvent::Output(output),
                        Ok(None) => LuaEvent::Exit,
                        Err(_) => LuaEvent::ReadFailed,
                    };
                    let terminal = matches!(event, LuaEvent::Exit | LuaEvent::ReadFailed);
                    if send.send(event).is_err() || terminal {
                        break;
                    }
                }
            })
            .map_err(|e| format!("无法启动 Lua 插件输出管道：{e}"))?;
        Ok(Self {
            backend: LuaBackend::Child { child, _job: job },
            pack_dir: pack_dir.to_owned(),
            input,
            events,
            next_id: 1,
            manifest: None,
        })
    }

    #[cfg(test)]
    pub(super) fn spawn_in_process(pack_dir: &Path) -> Result<Self, String> {
        use std::io::{self, BufRead, Read};
        use std::sync::Arc;

        struct ChannelReader {
            rx: Receiver<Vec<u8>>,
            buf: Vec<u8>,
            pos: usize,
        }

        impl Read for ChannelReader {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                let avail = self.fill_buf()?;
                if avail.is_empty() {
                    return Ok(0);
                }
                let n = avail.len().min(out.len());
                out[..n].copy_from_slice(&avail[..n]);
                self.consume(n);
                Ok(n)
            }
        }

        impl BufRead for ChannelReader {
            fn fill_buf(&mut self) -> io::Result<&[u8]> {
                if self.pos >= self.buf.len() {
                    self.buf.clear();
                    self.pos = 0;
                    if let Ok(chunk) = self.rx.recv() {
                        self.buf = chunk;
                    }
                }
                Ok(&self.buf[self.pos..])
            }

            fn consume(&mut self, amt: usize) {
                self.pos = (self.pos + amt).min(self.buf.len());
            }
        }

        struct ChannelWriter {
            tx: mpsc::SyncSender<LuaEvent>,
            pending: Vec<u8>,
        }

        impl Write for ChannelWriter {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.pending.extend_from_slice(buf);
                while let Some(pos) = self.pending.iter().position(|&b| b == b'\n') {
                    let line: Vec<u8> = self.pending.drain(..=pos).collect();
                    let event = match serde_json::from_slice::<LuaOutput>(&line) {
                        Ok(output) => LuaEvent::Output(output),
                        Err(_) => LuaEvent::ReadFailed,
                    };
                    if self.tx.send(event).is_err() {
                        return Err(io::Error::new(io::ErrorKind::BrokenPipe, "receiver closed"));
                    }
                }
                Ok(buf.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let (input, rx) = mpsc::channel::<Vec<u8>>();
        let (send, events) = mpsc::sync_channel(128);
        let alive = Arc::new(AtomicBool::new(true));
        let alive_worker = Arc::clone(&alive);
        let exit_send = send.clone();
        let handle = thread::Builder::new()
            .name("lua-plugin-inproc".into())
            .spawn(move || {
                let reader = ChannelReader {
                    rx,
                    buf: Vec::new(),
                    pos: 0,
                };
                let writer = ChannelWriter {
                    tx: send,
                    pending: Vec::new(),
                };
                let _ = om_engine::runner::serve_io(reader, writer);
                alive_worker.store(false, Ordering::Release);
                let _ = exit_send.send(LuaEvent::Exit);
            })
            .map_err(|e| format!("无法启动内存 Lua 插件线程：{e}"))?;

        Ok(Self {
            backend: LuaBackend::InProcess {
                alive,
                handle: Some(handle),
            },
            pack_dir: pack_dir.to_owned(),
            input,
            events,
            next_id: 1,
            manifest: None,
        })
    }

    pub(super) fn matches(&mut self, pack_dir: &Path) -> bool {
        if self.pack_dir != pack_dir {
            return false;
        }
        match &mut self.backend {
            LuaBackend::Child { child, .. } => matches!(child.try_wait(), Ok(None)),
            #[cfg(test)]
            LuaBackend::InProcess { alive, .. } => alive.load(Ordering::Acquire),
        }
    }

    pub(super) fn describe(
        &mut self,
        game_id: &str,
        context: LuaContext,
        refresh: bool,
    ) -> Result<Result<Manifest, String>, String> {
        if let Some(manifest) = self.manifest.as_ref().filter(|_| !refresh) {
            return Ok(Ok(manifest.clone()));
        }
        match self.call(
            game_id,
            context,
            LuaAction::Describe,
            None,
            |_, _| {},
            |_| {},
            |_| {},
        )? {
            Ok(LuaReply::Manifest(pack)) => {
                pack.check_current_engine().map_err(|e| e.message)?;
                let manifest = Manifest::from_pack_manifest(&pack);
                manifest.check(game_id)?;
                self.manifest = Some(manifest.clone());
                Ok(Ok(manifest))
            }
            Ok(_) => Err("Lua 插件未返回所请求的清单。".into()),
            Err(e) => Ok(Err(e)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn call(
        &mut self,
        game_id: &str,
        context: LuaContext,
        action: LuaAction,
        cancel: Option<&AtomicBool>,
        on_start: impl FnOnce(u64, Sender<Vec<u8>>),
        mut on_progress: impl FnMut(Progress),
        mut on_event: impl FnMut(LiveEvent),
    ) -> Result<Result<LuaReply, String>, String> {
        if cancel.is_some_and(|cancel| cancel.load(Ordering::Acquire)) {
            return Ok(Err("已取消。".into()));
        }
        let running = matches!(&action, LuaAction::Run { .. });
        let resident =
            matches!(&action, LuaAction::Run { config, .. } if config["resident"] == true);
        let id = self.next_id;
        self.next_id += 1;
        on_start(id, self.input.clone());
        self.send(&LuaInput::Request {
            id,
            protocol: LUA_PROTOCOL_VERSION,
            game_id: game_id.to_owned(),
            context,
            action,
        })?;
        let started = Instant::now();
        let mut latest_progress = started;
        let mut cancel_sent = None;
        let mut paused = false;
        loop {
            if cancel_sent.is_none() && cancel.is_some_and(|cancel| cancel.load(Ordering::Acquire))
            {
                self.send(&LuaInput::Cancel { id })?;
                cancel_sent = Some(Instant::now());
            }
            if cancel_sent.is_some_and(|sent| sent.elapsed() >= CANCEL_GRACE) {
                return Err("Lua 插件未及时响应取消，进程已终止。".into());
            }
            if if running {
                (!resident && !paused && started.elapsed() >= RUN_TIMEOUT)
                    || (!paused && latest_progress.elapsed() >= RUN_SILENCE)
            } else {
                started.elapsed() >= CONTROL_TIMEOUT
            } {
                return Err("Lua 插件响应超时，进程已终止。".into());
            }
            match self.events.recv_timeout(POLL_INTERVAL) {
                Ok(LuaEvent::Output(LuaOutput::Progress {
                    id: from,
                    progress: item,
                })) if running && from == id => {
                    latest_progress = Instant::now();
                    on_progress(convert_progress(item));
                }
                Ok(LuaEvent::Output(LuaOutput::Event { id: from, event })) if from == id => {
                    if let LiveEvent::Paused { paused: next } = &event {
                        paused = *next;
                    }
                    latest_progress = Instant::now();
                    on_event(event);
                }
                Ok(LuaEvent::Output(LuaOutput::Complete { id: from, result })) if from == id => {
                    return Ok(result);
                }
                Ok(LuaEvent::Output(_)) | Ok(LuaEvent::ReadFailed) => {
                    return Err("Lua 插件返回了无效的进程协议消息。".into());
                }
                Ok(LuaEvent::WriteFailed) => return Err("无法将请求发送到 Lua 插件。".into()),
                Ok(LuaEvent::Exit) | Err(RecvTimeoutError::Disconnected) => {
                    return Err("Lua 插件异常退出，未返回结果。".into());
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    fn send(&self, input: &LuaInput) -> Result<(), String> {
        let frame = encode_lua_frame(input).map_err(|e| format!("无法编码 Lua 插件请求：{e}"))?;
        self.input
            .send(frame)
            .map_err(|_| "Lua 插件输入管道已关闭。".into())
    }
}

impl Drop for LuaProcess {
    fn drop(&mut self) {
        match &mut self.backend {
            LuaBackend::Child { child, .. } => {
                let _ = child.kill();
                let _ = child.wait();
            }
            #[cfg(test)]
            LuaBackend::InProcess { handle, .. } => {
                // 通过替换 input 发送端来关闭通道，让 serve_io 立即收到 EOF 并取消任务。
                let (dummy, _) = mpsc::channel();
                self.input = dummy;
                if let Some(h) = handle.take() {
                    let _ = h.join();
                }
            }
        }
    }
}
