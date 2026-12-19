#![windows_subsystem = "windows"]

mod debug_bridge;
mod dev_tools;
#[cfg(test)]
mod game_window;
mod plugins;
mod repository;
mod runtimes;
mod scheduler;
mod updater;
#[cfg(test)]
mod vision;

use chrono::Utc;
use scheduler::game_settings::GameSettings;
use scheduler::{
    ArchivedPluginData, Group, InstallImpact, Profile, RunMode, Scheduler, Snapshot,
};
use serde::Serialize;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tauri::{Emitter, Manager, State};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RunLiveEventPayload {
    run_id: String,
    event: om_engine::protocol::LiveEvent,
}

struct Engine(Arc<Mutex<Scheduler>>);

impl Engine {
    fn lock(&self) -> Result<MutexGuard<'_, Scheduler>, String> {
        self.0
            .lock()
            .map_err(|_| "调度器异常，请重新启动应用".into())
    }
}

fn now() -> i64 {
    Utc::now().timestamp_millis()
}

#[tauri::command]
fn snapshot(engine: State<Engine>) -> Result<Snapshot, String> {
    engine.lock()?.snapshot()
}

#[tauri::command]
fn game_settings(engine: State<Engine>) -> Result<Vec<GameSettings>, String> {
    engine.lock()?.game_settings()
}

#[tauri::command]
async fn diagnose_game(
    engine: State<'_, Engine>,
    game_id: String,
) -> Result<plugins::Diagnosis, String> {
    let (path, capture_backend, input_backend, workspace) =
        engine.lock()?.diagnostic_info(&game_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        plugins::diagnose(&game_id, &path, capture_backend, input_backend, workspace)
    })
    .await
    .map_err(|_| "后台诊断异常结束。".to_string())?
}

#[tauri::command]
async fn inspect_install_impact(
    engine: State<'_, Engine>,
    game_id: String,
    sha256: String,
) -> Result<InstallImpact, String> {
    let shared = engine.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        repository::inspect_install_impact(&game_id, &sha256, &Engine(shared))
    })
    .await
    .map_err(|_| "检查安装影响时发生异常。".to_string())?
}

#[tauri::command]
async fn install_game(
    engine: State<'_, Engine>,
    game_id: String,
    sha256: String,
    ui_sha256: Option<String>,
    automatic: Option<bool>,
    confirm_archive: Option<bool>,
) -> Result<(), String> {
    let shared = engine.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        repository::install(
            &game_id,
            automatic.unwrap_or(false),
            &sha256,
            ui_sha256.as_deref(),
            confirm_archive.unwrap_or(false),
            &Engine(shared),
        )
    })
    .await
    .map_err(|_| "下载插件时发生异常。".to_string())?
}

#[tauri::command]
fn archived_plugin_data(
    engine: State<Engine>,
    game_id: Option<String>,
) -> Result<Vec<ArchivedPluginData>, String> {
    engine.lock()?.archived_plugin_data(game_id.as_deref())
}

#[tauri::command]
async fn disable_game(engine: State<'_, Engine>, game_id: String) -> Result<(), String> {
    let shared = engine.0.clone();
    tauri::async_runtime::spawn_blocking(move || repository::disable(&game_id, &Engine(shared)))
        .await
        .map_err(|_| "停用插件失败。".to_string())?
}

#[tauri::command]
fn save_game_path(
    engine: State<Engine>,
    game_id: String,
    game_path: String,
    confirmed_groups: Vec<String>,
    launch_on_demand: bool,
    capture_backend: Option<String>,
    input_backend: Option<String>,
) -> Result<(), String> {
    engine.lock()?.save_game_path_with_backends(
        &game_id,
        &game_path,
        &confirmed_groups,
        launch_on_demand,
        capture_backend.as_deref(),
        input_backend.as_deref(),
    )
}

#[tauri::command]
fn order_profiles(engine: State<Engine>, game_id: String, ids: Vec<String>) -> Result<(), String> {
    engine.lock()?.order_profiles(&game_id, &ids)
}

#[tauri::command]
fn save_group(
    engine: State<Engine>,
    group: Group,
    confirmed_week: Option<Vec<Group>>,
) -> Result<Group, String> {
    if group.mode == RunMode::Live && group.enabled {
        let week = confirmed_week.ok_or("请确认各日任务表后再启用定时")?;
        return engine.lock()?.save_scheduled(group, &week);
    }
    engine.lock()?.save_group(group)
}

#[tauri::command]
fn save_profile(
    engine: State<Engine>,
    profile: Profile,
    confirmed_groups: Vec<String>,
) -> Result<Profile, String> {
    engine.lock()?.save_profile(profile, &confirmed_groups)
}

#[tauri::command]
fn delete_profile(engine: State<Engine>, id: String) -> Result<(), String> {
    engine.lock()?.delete_profile(&id)
}

#[tauri::command]
fn delete_group(engine: State<Engine>, id: String) -> Result<(), String> {
    engine.lock()?.delete_group(&id)
}

#[tauri::command]
fn save_workspace(
    engine: State<Engine>,
    game_id: String,
    expected: Option<serde_json::Value>,
    workspace: serde_json::Value,
    changes: Vec<(Profile, serde_json::Value)>,
    confirmed_groups: Vec<String>,
) -> Result<(), String> {
    engine
        .lock()?
        .save_workspace(&game_id, expected, workspace, changes, &confirmed_groups)
}
#[tauri::command]
fn start_resident(engine: State<Engine>, item: scheduler::Item) -> Result<(), String> {
    engine.lock()?.start_resident(item, now())
}
#[tauri::command]
fn run_manual(engine: State<Engine>, confirmed_items: Vec<scheduler::Item>) -> Result<(), String> {
    engine.lock()?.enqueue_manual(&confirmed_items, now())
}

#[tauri::command]
fn run_profile(engine: State<Engine>, confirmed_item: scheduler::Item) -> Result<(), String> {
    engine.lock()?.enqueue_profile(&confirmed_item, now())
}

#[tauri::command]
fn run_group(
    engine: State<Engine>,
    id: String,
    confirmed_group: Option<Group>,
    confirmed_selection: Option<Group>,
) -> Result<(), String> {
    engine.lock()?.enqueue_for_day(
        &id,
        now(),
        confirmed_group.as_ref(),
        confirmed_selection.as_ref(),
    )
}

#[tauri::command]
async fn local_plugin_catalog(engine: State<'_, Engine>) -> Result<repository::Catalog, String> {
    let shared = engine.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        repository::catalog(&Engine(shared), repository::CatalogMode::Local)
    })
    .await
    .map_err(|_| "读取本地插件失败".to_string())?
}

#[tauri::command]
async fn plugin_catalog(
    engine: State<'_, Engine>,
    cached: Option<bool>,
    detect: Option<bool>,
) -> Result<repository::Catalog, String> {
    let shared = engine.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mode = match (cached, detect) {
            (Some(true), Some(true)) => repository::CatalogMode::Detect,
            (Some(true), _) => repository::CatalogMode::Local,
            _ => repository::CatalogMode::Online,
        };
        repository::catalog(&Engine(shared), mode)
    })
    .await
    .map_err(|_| "读取插件清单失败".to_string())?
}

#[tauri::command]
async fn plugin_ui(
    engine: State<'_, Engine>,
    game_id: String,
    digest: String,
) -> Result<String, String> {
    let shared = engine.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        repository::read_plugin_ui(&game_id, &digest, &Engine(shared))
    })
    .await
    .map_err(|_| "读取插件界面失败。".to_string())?
}

#[tauri::command]
fn set_paused(engine: State<Engine>, paused: bool) -> Result<(), String> {
    engine.lock()?.set_paused(paused, now())
}

#[tauri::command]
fn cancel_run(engine: State<Engine>, id: String) -> Result<(), String> {
    engine.lock()?.cancel_run(&id, now())
}

#[tauri::command]
fn pause_run(engine: State<Engine>, id: String, paused: bool) -> Result<(), String> {
    engine.lock()?.pause_run(&id, paused)
}

#[tauri::command]
fn list_plugin_dependencies(game_id: String) -> Result<Vec<runtimes::DependencyStatus>, String> {
    let data_dir = repository::data_dir().ok_or("插件仓库尚未初始化。")?;
    let deps = repository::plugin_dependencies(&game_id)?;
    Ok(runtimes::inspect_dependencies(&data_dir, &deps))
}

#[tauri::command]
async fn download_plugin_dependencies(
    game_id: String,
    dep_id: Option<String>,
) -> Result<Vec<runtimes::DependencyStatus>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let data_dir = repository::data_dir().ok_or("插件仓库尚未初始化。")?;
        let deps = repository::plugin_dependencies(&game_id)?;
        let settings = repository::repository_settings()?;
        let dev_repo = repository::test_repo_dir();
        if let Some(target_id) = dep_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let dep = deps
                .iter()
                .find(|d| d.id == target_id)
                .ok_or_else(|| format!("插件 '{game_id}' 未声明依赖 '{target_id}'。"))?;
            runtimes::ensure_dependency(
                &data_dir,
                dep,
                &settings.sources,
                &settings.proxy,
                dev_repo.as_deref(),
            )?;
        } else {
            for dep in &deps {
                runtimes::ensure_dependency(
                    &data_dir,
                    dep,
                    &settings.sources,
                    &settings.proxy,
                    dev_repo.as_deref(),
                )?;
            }
        }
        Ok(runtimes::inspect_dependencies(&data_dir, &deps))
    })
    .await
    .map_err(|_| "下载运行依赖时发生异常。".to_string())?
}

#[tauri::command]
async fn check_environment() -> Result<runtimes::EnvironmentReport, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let data_dir = repository::data_dir().ok_or("插件仓库尚未初始化。")?;
        Ok(runtimes::check_environment(&data_dir))
    })
    .await
    .map_err(|_| "检测运行环境时发生异常。".to_string())?
}

#[tauri::command]
fn set_live_preview(enabled: bool) -> Result<(), String> {
    plugins::set_live_preview(enabled)
}

#[tauri::command]
fn report_ids(engine: State<Engine>, filter: String) -> Result<Vec<String>, String> {
    engine.lock()?.report_ids(&filter)
}

#[tauri::command]
fn clear_reports(engine: State<Engine>, ids: Vec<String>) -> Result<(), String> {
    engine.lock()?.clear_reports(&ids)
}

#[tauri::command]
fn update_ready() -> Option<String> {
    updater::ready();
    updater::startup_notice()
}

#[tauri::command]
async fn apply_manager_update(
    app: tauri::AppHandle,
    engine: State<'_, Engine>,
    sha256: String,
) -> Result<(), String> {
    if cfg!(debug_assertions) {
        return Err("调试实例不执行程序替换。".into());
    }
    let shared = engine.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        repository::prepare_manager(&sha256, &Engine(shared))
    })
    .await
    .map_err(|_| "更新进程异常结束。".to_owned())??;
    app.exit(0);
    Ok(())
}

fn main() {
    if updater::dispatch() {
        return;
    }
    if let Some(code) = om_engine::runner::dispatch_args(std::env::args()) {
        std::process::exit(code);
    }
    // 已停用的子会话启动参数也不能落入正常的桌面调度器。
    if matches!(
        std::env::args().nth(1).as_deref(),
        Some("--session-worker" | "--join-pending")
    ) {
        std::process::exit(2);
    }
    let mut builder = tauri::Builder::default();
    let mut context = tauri::generate_context!();
    // 桌面测试使用单独的数据库与 WebView，不能把测试请求转发给正常运行的实例。
    let test_dir = if cfg!(debug_assertions) {
        std::env::var_os("ONEMANAGER_DEV_DATA_DIR").map(PathBuf::from)
    } else {
        None
    };
    let testing = test_dir.is_some();
    if testing {
        // 建窗前就隐藏并禁用焦点，避免原生窗口短暂出现、抢占桌面。
        for window in &mut context.config_mut().app.windows {
            window.visible = false;
            window.focus = false;
            window.focusable = false;
            window.skip_taskbar = true;
        }
    } else {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }));
    }
    builder
        .invoke_handler(tauri::generate_handler![
            snapshot,
            game_settings,
            diagnose_game,
            inspect_install_impact,
            install_game,
            archived_plugin_data,
            disable_game,
            save_game_path,
            order_profiles,
            local_plugin_catalog,
            plugin_catalog,
            plugin_ui,
            repository::plugin_image,
            repository::repository_settings,
            repository::save_repository_settings,
            repository::download_manager,
            report_ids,
            clear_reports,
            update_ready,
            apply_manager_update,
            run_manual,
            save_workspace,
            start_resident,
            save_profile,
            delete_profile,
            save_group,
            delete_group,
            run_group,
            run_profile,
            set_paused,
            cancel_run,
            pause_run,
            set_live_preview,
            list_plugin_dependencies,
            download_plugin_dependencies,
            check_environment,
            dev_tools::dev_list_windows,
            dev_tools::dev_capture_window,
            dev_tools::dev_load_image,
            dev_tools::dev_preview_match,
            dev_tools::dev_preview_ocr,
            dev_tools::dev_preview_color,
            dev_tools::dev_export_feature,
            debug_bridge::dev_debug_bridge_status,
            debug_bridge::dev_set_debug_bridge,
            debug_bridge::dev_debug_bridge_logs,
            debug_bridge::dev_clear_debug_bridge_logs
        ])
        .setup(move |app| {
            if testing {
                let window = app.get_webview_window("main").ok_or("找不到桌面测试窗口")?;
                if window.is_visible()? || window.is_focused()? {
                    return Err("测试窗口不应可见或取得焦点".into());
                }
            }
            let dir = test_dir.unwrap_or(app.path().app_local_data_dir()?);
            std::fs::create_dir_all(&dir)?;
            debug_bridge::initialize(&dir, testing);
            debug_bridge::maybe_autostart_from_env();
            repository::initialize(&dir, testing)?;
            let mut scheduler = Scheduler::open(&dir.join("groups.sqlite3"), now())
                .map_err(std::io::Error::other)?;
            let live_handle = app.handle().clone();
            let bridge_handle = app.handle().clone();
            debug_bridge::set_ui_event_sink(Arc::new(move |run_id, event| {
                let _ = bridge_handle.emit("run-live-event", RunLiveEventPayload { run_id, event });
            }));
            scheduler.set_live_event_sink(Arc::new(move |run_id, event| {
                let _ = live_handle.emit("run-live-event", RunLiveEventPayload { run_id, event });
            }));
            let engine = Arc::new(Mutex::new(scheduler));
            app.manage(Engine(engine.clone()));
            let handle = app.handle().clone();
            // 由桌面进程驱动时钟，WebView 在后台降频也不影响定时与串行执行。
            std::thread::Builder::new()
                .name("group-clock".into())
                .spawn(move || {
                    let engine = Engine(engine);
                    let mut problem = None;
                    loop {
                        if updater::awaiting_ready() {
                            std::thread::sleep(Duration::from_millis(100));
                            continue;
                        }
                        match engine.lock().and_then(|mut s| s.tick(now())) {
                            Ok(changed) => {
                                let recovered = problem.take().is_some();
                                if changed || recovered {
                                    let _ = handle.emit("scheduler-changed", ());
                                }
                            }
                            Err(message) => {
                                if problem.as_ref() != Some(&message) {
                                    let _ = handle.emit("scheduler-error", message.clone());
                                    problem = Some(message);
                                }
                            }
                        }
                        std::thread::sleep(Duration::from_millis(300));
                    }
                })?;
            Ok(())
        })
        .build(context)
        .expect("OneManager 启动失败")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                if let Ok(engine) = app.state::<Engine>().lock() {
                    engine.shutdown();
                }
            }
        });
}
