//! Protocol 2 Worker 进程循环：支持 `serve_stdio()`、`serve_io()`（测试管道）与 `--lua-worker` 参数派发。

use crate::{
    capture::create_capture,
    client::{discover_client_path, find_client_window_with_options, verify_client_signature},
    control::ExecutionControl,
    error::{EngineError, EngineResult},
    input::{create_input, KeyMap},
    lua::{run_migrate_config, run_package_task, EventSink, LuaRunRequest, Win32ClientConfig},
    package::{ClientMode, LoadedPackage},
    protocol::{
        read_frame, write_frame, Action, Diagnosis, Input, LiveEvent, LuaContext, Output, Progress,
        Reply, PROTOCOL_VERSION,
    },
    storage::PluginStorage,
    target::WindowTarget,
};
use std::{
    collections::HashMap,
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
};

/// 主程序派发 Lua Worker 模式的命令行参数。
pub const WORKER_ARG: &str = "--lua-worker";

/// 检查命令行参数：若 `args[1] == "--lua-worker"` 则进入 stdio Worker 循环并返回退出码；
/// 否则返回 `None`，由调用方继续正常启动流程。
pub fn dispatch_args<I, S>(args: I) -> Option<i32>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut iter = args.into_iter();
    let _exe = iter.next()?;
    let first = iter.next()?;
    if first.as_ref() == WORKER_ARG {
        Some(serve_stdio())
    } else {
        None
    }
}

/// 标准 stdin/stdout 服务入口。
pub fn serve_stdio() -> i32 {
    let stdin = io::stdin();
    let stdout = io::stdout();
    serve_io(stdin.lock(), stdout)
}

struct IoSink<W: Write + Send + 'static> {
    id: u64,
    writer: Arc<Mutex<W>>,
}

impl<W: Write + Send + 'static> EventSink for IoSink<W> {
    fn progress(&self, progress: Progress) {
        let mut out = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let _ = write_frame(&mut *out, &Output::Progress { id: self.id, progress });
    }

    fn event(&self, event: LiveEvent) {
        let mut out = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let _ = write_frame(&mut *out, &Output::Event { id: self.id, event });
    }
}

/// Worker 运行选项（默认禁用本进程自检，仅在无头单元测试中按需开启）。
#[derive(Clone, Copy, Debug, Default)]
pub struct RunnerOptions {
    pub allow_self_pid: bool,
}

/// 在任意 `BufRead` / `Write` 管道上运行 protocol 2 Worker（便于内存管道无头测试）。
pub fn serve_io<R, W>(reader: R, writer: W) -> i32
where
    R: BufRead,
    W: Write + Send + 'static,
{
    serve_io_with_options(reader, writer, RunnerOptions::default())
}

/// 带自定义选项的 protocol 2 Worker 服务循环。
pub fn serve_io_with_options<R, W>(mut reader: R, writer: W, options: RunnerOptions) -> i32
where
    R: BufRead,
    W: Write + Send + 'static,
{
    let writer = Arc::new(Mutex::new(writer));
    let active: Arc<Mutex<HashMap<u64, ExecutionControl>>> = Arc::new(Mutex::new(HashMap::new()));
    let preview_enabled = Arc::new(AtomicBool::new(false));
    let sessions: Arc<Mutex<HashMap<String, Arc<Mutex<HashMap<String, serde_json::Value>>>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let mut workers: Vec<JoinHandle<()>> = Vec::new();
    let mut exit_code = 0;

    loop {
        match read_frame::<Input>(&mut reader) {
            Ok(None) => break,
            Err(_) => {
                exit_code = 2;
                break;
            }
            Ok(Some(Input::Cancel { id })) => {
                if let Some(ctrl) = active.lock().unwrap_or_else(|e| e.into_inner()).get(&id) {
                    ctrl.cancel();
                }
            }
            Ok(Some(Input::Pause { id, paused })) => {
                let changed = active
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&id)
                    .is_some_and(|ctrl| ctrl.set_paused(paused));
                if changed {
                    let mut out = writer.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = write_frame(
                        &mut *out,
                        &Output::Event {
                            id,
                            event: LiveEvent::Paused { paused },
                        },
                    );
                }
            }
            Ok(Some(Input::SetPreview { enabled })) => {
                preview_enabled.store(enabled, Ordering::Release);
            }
            Ok(Some(Input::Request {
                id,
                protocol,
                game_id,
                context,
                action,
            })) => {
                if protocol != PROTOCOL_VERSION {
                    let mut out = writer.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = write_frame(
                        &mut *out,
                        &Output::Complete {
                            id,
                            result: Err(format!(
                                "不支持的协议版本：{protocol}（期望 {PROTOCOL_VERSION}）"
                            )),
                        },
                    );
                    continue;
                }

                if let Action::Run {
                    preview_enabled: true,
                    ..
                } = &action
                {
                    preview_enabled.store(true, Ordering::Release);
                }

                let control = ExecutionControl::new();
                active
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(id, control.clone());

                let writer_clone = Arc::clone(&writer);
                let active_clone = Arc::clone(&active);
                let preview_clone = Arc::clone(&preview_enabled);
                let session_store = context.run_id.as_deref().map(|rid| {
                    let mut map = sessions.lock().unwrap_or_else(|e| e.into_inner());
                    Arc::clone(
                        map.entry(rid.to_string())
                            .or_insert_with(|| Arc::new(Mutex::new(HashMap::new()))),
                    )
                });

                workers.push(thread::spawn(move || {
                    let sink: Arc<dyn EventSink> = Arc::new(IoSink {
                        id,
                        writer: Arc::clone(&writer_clone),
                    });
                    let result = handle_request(
                        &game_id,
                        &context,
                        action,
                        control,
                        preview_clone,
                        session_store,
                        sink,
                        options,
                    )
                    .map_err(|e| e.message);

                    active_clone
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&id);

                    let mut out = writer_clone.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = write_frame(&mut *out, &Output::Complete { id, result });
                }));
            }
        }
    }

    // 输入流结束或异常时，取消所有仍在执行的任务并等待其安全退出（确保 HeldInputGuard 补发抬键）。
    for ctrl in active.lock().unwrap_or_else(|e| e.into_inner()).values() {
        ctrl.cancel();
    }
    for handle in workers {
        let _ = handle.join();
    }
    exit_code
}

fn load_and_verify_pack(game_id: &str, context: &LuaContext) -> EngineResult<LoadedPackage> {
    if context.pack_dir.trim().is_empty() {
        return Err(EngineError::validation("请求上下文缺少 packDir"));
    }
    let pkg = LoadedPackage::from_dir(Path::new(&context.pack_dir))?;
    if pkg.manifest.game_id != game_id {
        return Err(EngineError::validation(format!(
            "插件包 gameId '{}' 与请求 '{}' 不匹配",
            pkg.manifest.game_id, game_id
        )));
    }
    pkg.manifest.check_current_engine()?;
    Ok(pkg)
}

fn handle_request(
    game_id: &str,
    context: &LuaContext,
    action: Action,
    control: ExecutionControl,
    preview_enabled: Arc<AtomicBool>,
    session_store: Option<Arc<Mutex<HashMap<String, serde_json::Value>>>>,
    sink: Arc<dyn EventSink>,
    options: RunnerOptions,
) -> EngineResult<Reply> {
    let pkg = load_and_verify_pack(game_id, context)?;

    match action {
        Action::Describe => Ok(Reply::Manifest(Box::new(pkg.manifest))),

        Action::Detect => {
            if pkg.manifest.client.mode == ClientMode::Virtual {
                return Ok(Reply::Path("virtual".to_string()));
            }
            let found = discover_client_path(&pkg.manifest.client)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            Ok(Reply::Path(found))
        }

        Action::Diagnose { path } => {
            let capture_id = select_backend(
                context.prefs.capture_backend.as_deref(),
                &pkg.manifest.capabilities.recommended_capture,
                &pkg.manifest.capabilities.capture,
                "采集方式",
            )?;
            let input_id = select_backend(
                context.prefs.input_backend.as_deref(),
                &pkg.manifest.capabilities.recommended_input,
                &pkg.manifest.capabilities.input,
                "输入方式",
            )?;

            if pkg.manifest.client.mode == ClientMode::Virtual || path == "virtual" {
                let target = WindowTarget::virtual_client(1280, 720);
                let mut cap = create_capture(&capture_id)?;
                let capture = cap.diagnose(&target).map_err(|e| e.message);
                cap.close();
                let input = create_input(&input_id)?;
                let input_access = input
                    .preflight(&target)
                    .map(|()| format!("输入后端 {input_id} 可用"))
                    .map_err(|e| e.message);
                return Ok(Reply::Diagnosis(Diagnosis {
                    capture,
                    input_access,
                }));
            }

            let configured_path = {
                let trimmed = path.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(trimmed))
                }
            };

            if let Some(cfg_path) = configured_path.as_deref() {
                if !cfg_path.exists() {
                    let msg = format!("配置的客户端路径不存在：{}", cfg_path.display());
                    return Ok(Reply::Diagnosis(Diagnosis {
                        capture: Err(msg.clone()),
                        input_access: Err(msg),
                    }));
                }
                let sig_target = resolve_signature_target(cfg_path, &pkg.manifest.client);
                if let Err(err) = verify_client_signature(&sig_target, &pkg.manifest.client) {
                    return Ok(Reply::Diagnosis(Diagnosis {
                        capture: Err(err.message.clone()),
                        input_access: Err(err.message),
                    }));
                }
            }

            let target = match find_client_window_with_options(
                &pkg.manifest.client,
                configured_path.as_deref(),
                options.allow_self_pid,
            ) {
                Ok(t) => t,
                Err(err) => {
                    return Ok(Reply::Diagnosis(Diagnosis {
                        capture: Err(err.message.clone()),
                        input_access: Err(err.message),
                    }));
                }
            };

            let mut cap = create_capture(&capture_id)?;
            let capture = cap.diagnose(&target).map_err(|e| e.message);
            cap.close();

            let input = create_input(&input_id)?;
            let input_access = input
                .preflight(&target)
                .map(|()| format!("输入后端 {input_id} 可用"))
                .map_err(|e| e.message);

            Ok(Reply::Diagnosis(Diagnosis {
                capture,
                input_access,
            }))
        }

        Action::Validate { task_id, config } => {
            pkg.manifest.validate_task_params(&task_id, &config)?;
            Ok(Reply::Valid)
        }

        Action::Run {
            task_id,
            config,
            launch_on_demand,
            preview_enabled: _,
        } => {
            let normalized_config = pkg.manifest.validate_task_params(&task_id, &config)?;
            let capture_id = select_backend(
                context.prefs.capture_backend.as_deref(),
                &pkg.manifest.capabilities.recommended_capture,
                &pkg.manifest.capabilities.capture,
                "采集方式",
            )?;
            let input_id = select_backend(
                context.prefs.input_backend.as_deref(),
                &pkg.manifest.capabilities.recommended_input,
                &pkg.manifest.capabilities.input,
                "输入方式",
            )?;

            let (target, win32_client) = match pkg.manifest.client.mode {
                ClientMode::Virtual => (Some(WindowTarget::virtual_client(1280, 720)), None),
                ClientMode::Win32 => {
                    let configured_path = extract_configured_path(&normalized_config, &context.workspace);
                    (
                        None,
                        Some(Win32ClientConfig {
                            client: pkg.manifest.client.clone(),
                            configured_path,
                            launch_on_demand,
                            pack_root: Some(pkg.root_dir.clone()),
                            allow_self_pid: options.allow_self_pid,
                        }),
                    )
                }
            };

            let capture = create_capture(&capture_id)?;
            let input = create_input(&input_id)?;

            let data_dir = context
                .data_dir
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from);
            let storage = match data_dir.as_deref() {
                Some(dir) => PluginStorage::open_in_dir(dir)?,
                None => PluginStorage::in_memory()?,
            };

            let mut keymap = KeyMap::default();
            for (logical, key) in &context.prefs.keymap {
                keymap.set_alias(logical, key)?;
            }

            let declared_retryable = compute_declared_retryable(&pkg, &task_id, &normalized_config);

            let req = LuaRunRequest {
                task_id,
                config: normalized_config,
                settings: if context.workspace.is_object() {
                    context.workspace.clone()
                } else {
                    serde_json::json!({})
                },
                run_id: context.run_id.clone(),
                last_scope: context.last_scope.clone(),
                scripts_dir: None,
                assets_dir: None,
                data_dir,
                runtime_paths: context.runtime_paths.clone(),
                ocr: None,
                model_runtime: None,
                storage,
                target,
                win32_client,
                capture,
                input,
                keymap,
                control,
                preview_enabled,
                sink,
                declared_retryable,
                is_test_mode: false,
                session_store,
            };
            let result = run_package_task(&pkg, req)?;
            Ok(Reply::Task(result))
        }

        Action::Migrate {
            from_version,
            target_kind,
            data,
        } => {
            let migrated = run_migrate_config(&pkg, from_version, target_kind, &data, control)?;
            Ok(Reply::Migrated(migrated))
        }
    }
}

fn select_backend(
    preferred: Option<&str>,
    recommended: &str,
    supported: &[String],
    what: &str,
) -> EngineResult<String> {
    let chosen = preferred
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(recommended);
    if !supported.iter().any(|s| s == chosen) {
        return Err(EngineError::validation(format!(
            "插件不支持指定的{what}：{chosen}"
        )));
    }
    Ok(chosen.to_string())
}

fn compute_declared_retryable(
    pkg: &LoadedPackage,
    task_id: &str,
    config: &serde_json::Value,
) -> bool {
    if let Some(task) = pkg.manifest.find_task(task_id) {
        return task.retryable;
    }
    if task_id == pkg.manifest.task_id {
        if let Some(selected) = config.get("tasks").and_then(|v| v.as_array()) {
            return !selected.is_empty()
                && selected.iter().all(|item| {
                    item.as_str()
                        .and_then(|id| pkg.manifest.find_task(id))
                        .is_some_and(|t| t.retryable)
                });
        }
    }
    false
}

fn resolve_signature_target(path: &Path, client: &crate::package::ClientSpec) -> PathBuf {
    if path.is_file() {
        return path.to_path_buf();
    }
    if let Some(rel) = client
        .relative_executable
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let candidate = path.join(rel);
        if candidate.is_file() {
            return candidate;
        }
    }
    let exe = client.executable.trim();
    if !exe.is_empty() {
        let candidate = path.join(exe);
        if candidate.is_file() {
            return candidate;
        }
    }
    path.to_path_buf()
}

fn extract_configured_path(
    config: &serde_json::Value,
    workspace: &serde_json::Value,
) -> Option<PathBuf> {
    let from_cfg = config
        .get("gamePath")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let from_ws = workspace
        .get("gamePath")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    from_cfg.or(from_ws).map(PathBuf::from)
}
