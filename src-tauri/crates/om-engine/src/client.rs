//! 通用 Win32 客户端路径探测、签名校验、窗口发现、按需启动与关闭请求。
//! 完全由插件清单的 [`ClientSpec`] 驱动，不包含任何游戏特例。

use crate::{
    control::ExecutionControl,
    error::{EngineError, EngineResult},
    package::{AspectRatioSpec, ClientMode, ClientSpec},
    target::{ensure_dpi_aware, read_window_title, WindowTarget},
};
use regex::Regex;
use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs::{self, OpenOptions},
    io,
    mem::size_of,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use windows::{
    core::{BOOL, PCWSTR, PWSTR},
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_ELEVATION_REQUIRED, HANDLE, HWND, LPARAM,
            RECT, WPARAM,
        },
        Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
        Security::{
            Cryptography::{szOID_ORGANIZATION_NAME, CertGetNameStringW, CERT_NAME_ATTR_TYPE},
            WinTrust::{
                WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain,
                WTHelperProvDataFromStateData, WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2,
                WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL,
                WTD_CHOICE_FILE, WTD_DISABLE_MD2_MD4, WTD_STATEACTION_CLOSE,
                WTD_STATEACTION_VERIFY, WTD_UI_NONE,
            },
        },
        Storage::FileSystem::FILE_SHARE_READ,
        System::{
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetAncestor, GetClassNameW, GetClientRect, GetWindow,
            GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW, GA_ROOT, GW_OWNER,
            WM_CLOSE,
        },
    },
};
use winreg::{
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY},
    RegKey,
};

/// 与 `package::ClientSpec` 对应的客户端清单别名。
pub type ClientManifest = ClientSpec;

const DEFAULT_LAUNCH_TIMEOUT_MS: u64 = 60_000;
const LAUNCH_POLL_INTERVAL: Duration = Duration::from_millis(500);

/// 按插件清单声明的固定目录、注册表 `App Paths` 与 `Uninstall` 顺序探测客户端可执行文件路径。
///
/// 返回首个存在的可执行文件路径；若为虚拟模式或未找到则返回 `None`。
pub fn discover_client_path(client: &ClientManifest) -> Option<PathBuf> {
    if client.mode == ClientMode::Virtual {
        return None;
    }

    let mut seen = HashSet::new();

    // 1. 固定安装目录
    for dir in &client.discover.fixed_dirs {
        let trimmed = dir.trim();
        if trimmed.is_empty() {
            continue;
        }
        let root = Path::new(trimmed);
        if let Some(found) = resolve_executable_in_dir(root, client, &mut seen) {
            return Some(found);
        }
    }

    // 2. Windows 注册表 App Paths
    if !client.discover.registry_app_paths.is_empty() {
        for candidate in query_app_paths(&client.discover.registry_app_paths, client) {
            if seen.insert(candidate.clone()) && candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    // 3. Windows 注册表 Uninstall
    if !client.discover.uninstall_names.is_empty() {
        for candidate in query_uninstall_paths(&client.discover.uninstall_names, client) {
            if seen.insert(candidate.clone()) && candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

fn candidate_rel_paths(client: &ClientManifest) -> Vec<&str> {
    let mut rels = Vec::new();
    // 若清单声明了独立启动器（如游戏根目录的 launcher），优先探测并返回该启动器路径。
    if let Some(launcher) = client
        .launcher_executable
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        rels.push(launcher);
    }
    if let Some(rel) = client
        .relative_executable
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !rels.iter().any(|r| r.eq_ignore_ascii_case(rel)) {
            rels.push(rel);
        }
    }
    let exe = client.executable.trim();
    if !exe.is_empty() && !rels.iter().any(|r| r.eq_ignore_ascii_case(exe)) {
        rels.push(exe);
    }
    rels
}

/// 根据清单的 `launcherExecutable` 与 `relativeExecutable` 解析真正要拉起的启动可执行文件。
///
/// - 若 `client.launcher_executable` 非空：
///   - `configured_path` 本身已是该启动程序且存在，直接返回；
///   - 否则尝试剥离 `relative_executable` 后在安装根目录查找，或从 `configured_path` 向上最多 5 层祖先目录查找；
///   - 找不到时返回明确校验错误。
/// - 若 `client.launcher_executable` 为空，直接返回 `configured_path`。
pub fn resolve_launch_executable(
    client: &ClientManifest,
    configured_path: &Path,
) -> EngineResult<PathBuf> {
    let Some(launcher) = client
        .launcher_executable
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(configured_path.to_path_buf());
    };

    if configured_path
        .file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| name.eq_ignore_ascii_case(launcher))
        && configured_path.is_file()
    {
        return Ok(configured_path.to_path_buf());
    }

    if let Some(rel) = client
        .relative_executable
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(root) = strip_relative_suffix(configured_path, rel) {
            let candidate = root.join(launcher);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    if configured_path.is_dir() {
        let candidate = configured_path.join(launcher);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    for ancestor in configured_path.ancestors().skip(1).take(5) {
        let candidate = ancestor.join(launcher);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    Err(EngineError::validation(format!(
        "未在安装目录找到启动程序 {launcher}"
    )))
}

fn strip_relative_suffix(path: &Path, rel: &str) -> Option<PathBuf> {
    let rel_parts: Vec<&str> = rel
        .split(['\\', '/'])
        .filter(|seg| !seg.is_empty())
        .collect();
    if rel_parts.is_empty() {
        return None;
    }
    let mut cur = path;
    for expected in rel_parts.iter().rev() {
        let name = cur.file_name()?.to_str()?;
        if !name.eq_ignore_ascii_case(expected) {
            return None;
        }
        cur = cur.parent()?;
    }
    Some(cur.to_path_buf())
}

fn resolve_executable_in_dir(
    root: &Path,
    client: &ClientManifest,
    seen: &mut HashSet<PathBuf>,
) -> Option<PathBuf> {
    if root.is_file() {
        let p = root.to_path_buf();
        if seen.insert(p.clone()) {
            return Some(p);
        }
        return None;
    }
    if !root.is_dir() {
        return None;
    }
    for rel in candidate_rel_paths(client) {
        let candidate = root.join(rel);
        if seen.insert(candidate.clone()) && candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn query_app_paths(app_paths: &[String], client: &ClientManifest) -> Vec<PathBuf> {
    const PREFIX: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths";
    let mut out = Vec::new();
    for (hive, view) in [
        (HKEY_CURRENT_USER, 0),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
    ] {
        let root_key = RegKey::predef(hive);
        for entry in app_paths {
            let entry = entry.trim();
            if entry.is_empty() {
                continue;
            }
            let subkey_path = format!(r"{PREFIX}\{entry}");
            let Ok(key) = root_key.open_subkey_with_flags(&subkey_path, KEY_READ | view) else {
                continue;
            };
            if let Ok(raw) = key.get_value::<OsString, _>("") {
                let text = raw.to_string_lossy();
                let cleaned = text.trim().trim_matches('"');
                if !cleaned.is_empty() {
                    let path = PathBuf::from(cleaned);
                    if path.is_dir() {
                        for rel in candidate_rel_paths(client) {
                            out.push(path.join(rel));
                        }
                    } else {
                        out.push(path);
                    }
                }
            }
            if let Ok(raw_dir) = key.get_value::<OsString, _>("Path") {
                let text = raw_dir.to_string_lossy();
                let cleaned = text.trim().trim_matches('"');
                if !cleaned.is_empty() {
                    let dir = PathBuf::from(cleaned);
                    for rel in candidate_rel_paths(client) {
                        out.push(dir.join(rel));
                    }
                }
            }
        }
    }
    out
}

fn query_uninstall_paths(uninstall_names: &[String], client: &ClientManifest) -> Vec<PathBuf> {
    const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    let wanted: Vec<&str> = uninstall_names
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if wanted.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for (hive, view) in [
        (HKEY_CURRENT_USER, 0),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
    ] {
        let root_key = RegKey::predef(hive);
        let Ok(uninstall) = root_key.open_subkey_with_flags(UNINSTALL, KEY_READ | view) else {
            continue;
        };
        for key_name in uninstall.enum_keys().filter_map(Result::ok) {
            let Ok(entry) = uninstall.open_subkey_with_flags(&key_name, KEY_READ | view) else {
                continue;
            };
            let display = entry
                .get_value::<String, _>("DisplayName")
                .unwrap_or_default();
            let matched = wanted.iter().any(|target| {
                key_name.eq_ignore_ascii_case(target) || display.eq_ignore_ascii_case(target)
            });
            if !matched {
                continue;
            }
            if let Ok(location) = entry.get_value::<OsString, _>("InstallLocation") {
                let text = location.to_string_lossy();
                let cleaned = text.trim().trim_matches('"');
                if !cleaned.is_empty() {
                    push_dir_candidates(&mut out, Path::new(cleaned), client);
                }
            }
            if let Ok(icon) = entry.get_value::<String, _>("DisplayIcon") {
                let stripped = icon
                    .rsplit_once(',')
                    .filter(|(_, idx)| idx.trim().parse::<i32>().is_ok())
                    .map_or(icon.as_str(), |(p, _)| p)
                    .trim()
                    .trim_matches('"');
                if !stripped.is_empty() {
                    let icon_path = Path::new(stripped);
                    if let Some(parent) = icon_path.parent() {
                        push_dir_candidates(&mut out, parent, client);
                    }
                }
            }
        }
    }
    out
}

fn push_dir_candidates(out: &mut Vec<PathBuf>, root: &Path, client: &ClientManifest) {
    for rel in candidate_rel_paths(client) {
        out.push(root.join(rel));
    }
}

fn wide_nul(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain([0]).collect()
}

/// 校验客户端可执行文件的 Windows Authenticode 签名及签发者组织名。
///
/// 当 `client.require_signature == false` 时直接返回 `Ok(())`。
pub fn verify_client_signature(path: &Path, client: &ClientManifest) -> EngineResult<()> {
    if !client.require_signature {
        return Ok(());
    }
    if !path.is_file() {
        return Err(EngineError::validation(format!(
            "签名校验失败：文件不存在（{}）",
            path.display()
        )));
    }

    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(path)
        .map_err(|e| EngineError::validation(format!("无法打开文件进行签名校验：{e}")))?;

    let wide_path = wide_nul(path.as_os_str());
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(wide_path.as_ptr()),
        hFile: HANDLE(file.as_raw_handle()),
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let mut trust = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut file_info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_DISABLE_MD2_MD4,
        ..Default::default()
    };

    let status = unsafe {
        WinVerifyTrust(
            HWND::default(),
            &mut action,
            (&mut trust as *mut WINTRUST_DATA).cast(),
        )
    };

    let required_publisher = client
        .publisher
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let signer_org = if status == 0 {
        read_signer_organization(trust.hWVTStateData)
    } else {
        None
    };

    trust.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe {
        WinVerifyTrust(
            HWND::default(),
            &mut action,
            (&mut trust as *mut WINTRUST_DATA).cast(),
        );
    }

    if status != 0 {
        return Err(EngineError::validation(format!(
            "文件 Windows 签名校验失败（0x{:08X}）",
            status as u32
        )));
    }

    if let Some(expected) = required_publisher {
        let matched = signer_org
            .as_deref()
            .is_some_and(|org| org.contains(expected));
        if !matched {
            return Err(EngineError::validation(format!(
                "文件签名发行商不匹配（期望包含「{expected}」，实际为「{}」）",
                signer_org.as_deref().unwrap_or("未知")
            )));
        }
    }

    Ok(())
}

fn read_signer_organization(state: HANDLE) -> Option<String> {
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0);
        if signer.is_null() {
            return None;
        }
        let cert = WTHelperGetProvCertFromChain(signer, 0).as_ref()?;
        if cert.pCert.is_null() {
            return None;
        }
        let mut org = [0u16; 256];
        let count = CertGetNameStringW(
            cert.pCert,
            CERT_NAME_ATTR_TYPE,
            0,
            Some(szOID_ORGANIZATION_NAME.as_ptr().cast()),
            Some(&mut org),
        ) as usize;
        if count <= 1 || count > org.len() {
            return None;
        }
        Some(String::from_utf16_lossy(&org[..count - 1]))
    }
}

/// 校验客户区分辨率是否符合清单声明的宽高比与像素容差。
pub fn check_aspect_ratio(width: u32, height: u32, spec: &AspectRatioSpec) -> EngineResult<()> {
    if width == 0 || height == 0 {
        return Err(EngineError::window_lost("目标窗口客户区为空或已最小化"));
    }
    if spec.width == 0 || spec.height == 0 {
        return Err(EngineError::validation("client.aspectRatio 的宽高必须大于 0"));
    }
    let diff = (width as i64 * spec.height as i64 - height as i64 * spec.width as i64).abs();
    let max_side = spec.width.max(spec.height) as i64;
    let limit = spec.tolerance_px as i64 * max_side;
    if diff > limit {
        return Err(EngineError::window_lost(format!(
            "目标窗口客户区比例不符合要求（期望 {}:{}，当前 {}×{}）",
            spec.width, spec.height, width, height
        )));
    }
    Ok(())
}

/// 在当前桌面查找并校验唯一匹配的 Win32 客户端窗口（生产路径默认排除当前进程自身窗口）。
pub fn find_client_window(
    client: &ClientManifest,
    configured_path: Option<&Path>,
) -> EngineResult<WindowTarget> {
    find_client_window_with_options(client, configured_path, false)
}

/// 带 `allow_self_pid` 选项的窗口发现接口；`allow_self_pid = true` 仅用于无头单元测试定位自建窗口。
pub fn find_client_window_with_options(
    client: &ClientManifest,
    configured_path: Option<&Path>,
    allow_self_pid: bool,
) -> EngineResult<WindowTarget> {
    try_find_client_window_with_options(client, configured_path, allow_self_pid)?
        .ok_or_else(|| EngineError::window_lost("未检测到已打开的目标窗口"))
}

fn try_find_client_window_with_options(
    client: &ClientManifest,
    configured_path: Option<&Path>,
    allow_self_pid: bool,
) -> EngineResult<Option<WindowTarget>> {
    if client.mode == ClientMode::Virtual {
        return Err(EngineError::validation("虚拟客户端不支持 Win32 窗口发现"));
    }

    let expected_exe = resolve_expected_executable(client, configured_path)?;
    let title_regex = match client
        .title_pattern
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(pat) => Some(
            Regex::new(pat)
                .map_err(|e| EngineError::validation(format!("client.titlePattern 不是合法正则：{e}")))?,
        ),
        None => None,
    };
    let expected_class = client
        .window_class
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let canonical_configured = configured_path
        .filter(|p| p.exists())
        .and_then(|p| fs::canonicalize(p).ok());

    let current_pid = unsafe { GetCurrentProcessId() };
    let current_session = process_session_id(current_pid);

    let mut scan = WindowScan {
        expected_exe: &expected_exe,
        expected_class,
        title_regex: title_regex.as_ref(),
        canonical_configured: canonical_configured.as_deref(),
        current_pid,
        current_session,
        allow_self_pid,
        image_buf: vec![0u16; 32_768],
        matches: Vec::new(),
    };

    ensure_dpi_aware();
    unsafe {
        EnumWindows(
            Some(enum_window_callback),
            LPARAM((&mut scan as *mut WindowScan<'_>) as isize),
        )
    }
    .map_err(|e| EngineError::failed(format!("无法枚举当前桌面窗口：{e}")))?;

    if scan.matches.is_empty() {
        return Ok(None);
    }

    // 区分可见/最小化的主窗口候选与不可见/被系统隐藏的候选，避免进程内 0×0 隐藏辅助窗口误触发多窗口报错。
    let active: Vec<&CandidateWindow> = scan
        .matches
        .iter()
        .filter(|c| c.is_iconic || (c.is_visible && (!c.is_cloaked || client.ready.allow_shell_cloaked)))
        .collect();

    let selected: Vec<&CandidateWindow> = if !active.is_empty() {
        active
    } else {
        // 没有常规可见/最小化窗口时，仅纳入非零客户区尺寸的隐藏/cloaked 候选窗口。
        let non_empty_hidden: Vec<&CandidateWindow> = scan
            .matches
            .iter()
            .filter(|c| c.width > 0 && c.height > 0)
            .collect();
        if non_empty_hidden.is_empty() {
            return Ok(None);
        }
        non_empty_hidden
    };

    if selected.len() > 1 {
        return Err(EngineError::window_lost(
            "检测到多个匹配的窗口，请只保留一个",
        ));
    }

    let chosen = selected[0];
    if chosen.is_iconic {
        return Err(EngineError::window_lost(
            "目标窗口已最小化，请保持窗口打开且未最小化",
        ));
    }
    if chosen.is_cloaked && !client.ready.allow_shell_cloaked {
        return Err(EngineError::window_lost(
            "目标窗口被系统隐藏或位于其他虚拟桌面，请保持窗口可见",
        ));
    }
    if !chosen.is_visible && client.ready.require_visible && !client.ready.allow_shell_cloaked {
        return Err(EngineError::window_lost(
            "目标窗口当前不可见，请保持窗口打开且可见",
        ));
    }
    if chosen.width == 0 || chosen.height == 0 {
        return Err(EngineError::window_lost("目标窗口客户区为空或已最小化"));
    }

    if let Some(ratio) = &client.aspect_ratio {
        check_aspect_ratio(chosen.width, chosen.height, ratio)?;
    }

    let target = WindowTarget::win32_with_details(
        chosen.hwnd,
        chosen.pid,
        chosen.width,
        chosen.height,
        chosen.title.clone(),
    )?;
    Ok(Some(target))
}

fn resolve_expected_executable(
    client: &ClientManifest,
    configured_path: Option<&Path>,
) -> EngineResult<String> {
    let from_manifest = client.executable.trim();
    if !from_manifest.is_empty() {
        return Ok(from_manifest.to_string());
    }
    if let Some(name) = configured_path
        .and_then(Path::file_name)
        .and_then(OsStr::to_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(name.to_string());
    }
    Err(EngineError::validation(
        "未配置目标客户端可执行文件名（client.executable）",
    ))
}

struct CandidateWindow {
    hwnd: isize,
    pid: u32,
    width: u32,
    height: u32,
    title: String,
    is_iconic: bool,
    is_visible: bool,
    is_cloaked: bool,
}

struct WindowScan<'a> {
    expected_exe: &'a str,
    expected_class: Option<&'a str>,
    title_regex: Option<&'a Regex>,
    canonical_configured: Option<&'a Path>,
    current_pid: u32,
    current_session: Option<u32>,
    allow_self_pid: bool,
    image_buf: Vec<u16>,
    matches: Vec<CandidateWindow>,
}

unsafe extern "system" fn enum_window_callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let scan = unsafe { &mut *(lparam.0 as *mut WindowScan<'_>) };
    if let Some(candidate) = scan.inspect(hwnd) {
        scan.matches.push(candidate);
    }
    BOOL(1)
}

impl WindowScan<'_> {
    fn inspect(&mut self, hwnd: HWND) -> Option<CandidateWindow> {
        if !is_top_level(hwnd) {
            return None;
        }
        let mut pid = 0u32;
        let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if thread == 0 || pid == 0 {
            return None;
        }
        if !self.allow_self_pid && pid == self.current_pid {
            return None;
        }
        if let Some(cur_sess) = self.current_session {
            if process_session_id(pid) != Some(cur_sess) {
                return None;
            }
        }

        // 1. 窗口类名匹配（最快，优先过滤）
        if let Some(expected_cls) = self.expected_class {
            let actual_cls = read_window_class(hwnd);
            if !actual_cls.eq_ignore_ascii_case(expected_cls) {
                return None;
            }
        }

        // 2. 窗口标题正则匹配
        let title = read_window_title(hwnd);
        if let Some(re) = self.title_regex {
            if !re.is_match(&title) {
                return None;
            }
        }

        // 3. 进程可执行文件名与安装树核对
        let image_path = read_process_image(pid, &mut self.image_buf)?;
        let actual_name = image_path.file_name()?.to_str()?;
        if !actual_name.eq_ignore_ascii_case(self.expected_exe) {
            return None;
        }
        if let Some(cfg_path) = self.canonical_configured {
            if !matches_configured_tree(&image_path, cfg_path) {
                return None;
            }
        }

        let is_iconic = unsafe { IsIconic(hwnd) }.as_bool();
        let is_visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
        let is_cloaked = is_dwm_cloaked(hwnd);
        let mut rect = RECT::default();
        let (width, height) = if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
            (
                (rect.right - rect.left).max(0) as u32,
                (rect.bottom - rect.top).max(0) as u32,
            )
        } else {
            (0, 0)
        };

        Some(CandidateWindow {
            hwnd: hwnd.0 as isize,
            pid,
            width,
            height,
            title,
            is_iconic,
            is_visible,
            is_cloaked,
        })
    }
}

fn matches_configured_tree(image_path: &Path, canonical_configured: &Path) -> bool {
    let Ok(canonical_image) = fs::canonicalize(image_path) else {
        return true;
    };
    if canonical_image == canonical_configured {
        return true;
    }
    if canonical_configured.is_dir() {
        return path_starts_with_ignore_ascii_case(&canonical_image, canonical_configured);
    }
    // 当 configured_path 为游戏根目录下的启动器（如 launcherExecutable）时，
    // 实际游戏进程位于其子目录树内，因此按 configured_path.parent() 校验同安装树。
    if let Some(cfg_dir) = canonical_configured.parent() {
        if path_starts_with_ignore_ascii_case(&canonical_image, cfg_dir) {
            return true;
        }
    }
    false
}

fn path_starts_with_ignore_ascii_case(path: &Path, base: &Path) -> bool {
    let mut path_comps = path.components();
    for base_comp in base.components() {
        let Some(path_comp) = path_comps.next() else {
            return false;
        };
        if !path_comp
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&base_comp.as_os_str().to_string_lossy())
        {
            return false;
        }
    }
    true
}

fn is_top_level(hwnd: HWND) -> bool {
    !hwnd.0.is_null()
        && unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd
        && unsafe { GetWindow(hwnd, GW_OWNER) }.is_err()
}

fn is_dwm_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    let res = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
    };
    res.is_ok() && cloaked != 0
}

fn read_window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn process_session_id(pid: u32) -> Option<u32> {
    let mut session = 0u32;
    unsafe { ProcessIdToSessionId(pid, &mut session) }.ok()?;
    Some(session)
}

fn read_process_image(pid: u32, buf: &mut [u16]) -> Option<PathBuf> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let _owned = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    let mut len = buf.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;
    Some(PathBuf::from(OsString::from_wide(&buf[..len as usize])))
}

/// 校验窗口身份后发送 `WM_CLOSE` 请求优雅关闭窗口（不强杀进程）。
///
/// 虚拟目标直接返回 `Ok(false)`；真实窗口投递成功返回 `Ok(true)`。
pub fn request_close_window(target: &WindowTarget) -> EngineResult<bool> {
    let Some(hwnd) = target.hwnd() else {
        return Ok(false);
    };
    target.check()?;
    unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }
        .map_err(|e| EngineError::failed(format!("无法向目标窗口发送关闭请求：{e}")))?;
    Ok(true)
}

/// 按需启动客户端：若已存在匹配窗口则直接复用；否则校验路径与签名后启动并轮询等待窗口就绪。
pub fn launch_client_if_needed(
    client: &ClientManifest,
    configured_path: &Path,
    extra_args: &[String],
    control: &ExecutionControl,
) -> EngineResult<WindowTarget> {
    launch_client_if_needed_with_options(client, configured_path, extra_args, control, false)
}

/// 带 `allow_self_pid` 选项的按需启动接口。
pub fn launch_client_if_needed_with_options(
    client: &ClientManifest,
    configured_path: &Path,
    extra_args: &[String],
    control: &ExecutionControl,
    allow_self_pid: bool,
) -> EngineResult<WindowTarget> {
    control.check()?;
    if let Some(existing) =
        try_find_client_window_with_options(client, Some(configured_path), allow_self_pid)?
    {
        return Ok(existing);
    }

    let launch_exe = resolve_launch_executable(client, configured_path)?;
    if !launch_exe.is_file() {
        return Err(EngineError::validation(format!(
            "配置的客户端路径不存在或不是可执行文件：{}",
            launch_exe.display()
        )));
    }
    verify_client_signature(&launch_exe, client)?;

    let mut cmd = Command::new(&launch_exe);
    if let Some(dir) = launch_exe.parent() {
        cmd.current_dir(dir);
    }
    // 必须重定向标准流为空，防止被启动的游戏/启动器向 --lua-worker 的 stdout 写入输出破坏 JSON 协议。
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.args(&client.launch.args);
    cmd.args(extra_args);
    cmd.spawn().map_err(map_spawn_error)?;

    let timeout_ms = client
        .launch
        .timeout_ms
        .unwrap_or(DEFAULT_LAUNCH_TIMEOUT_MS);
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);

    loop {
        control.check()?;
        let last_reason =
            match find_client_window_with_options(client, Some(&launch_exe), allow_self_pid) {
                Ok(target) => return Ok(target),
                Err(err) => err.message,
            };
        let now = Instant::now();
        if now >= deadline {
            return Err(EngineError::timeout(format!(
                "等待客户端窗口就绪超时（{timeout_ms} ms）：{last_reason}"
            )));
        }
        let wait = LAUNCH_POLL_INTERVAL.min(deadline - now);
        control.sleep(wait)?;
    }
}

fn map_spawn_error(err: io::Error) -> EngineError {
    match err.raw_os_error().map(|code| code as u32) {
        Some(code) if code == ERROR_ELEVATION_REQUIRED.0 || code == ERROR_CANCELLED.0 => {
            EngineError::failed("Windows 要求 UAC 授权，本次未启动客户端")
        }
        Some(code) if code == ERROR_ACCESS_DENIED.0 => {
            EngineError::failed("Windows 拒绝启动客户端，请检查可执行文件访问权限")
        }
        _ => EngineError::failed(format!("无法启动客户端：{err}")),
    }
}
