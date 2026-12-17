mod input_access;
mod launch;

use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    mem::size_of,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
};

use windows::{
    core::{BOOL, PCWSTR, PWSTR},
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, RECT, WAIT_TIMEOUT},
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
        Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives, FILE_SHARE_READ},
        System::{
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject,
                PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            },
        },
        UI::{
            HiDpi::{GetWindowDpiAwarenessContext, SetThreadDpiAwarenessContext},
            Input::KeyboardAndMouse::IsWindowEnabled,
            WindowsAndMessaging::{
                EnumWindows, GetAncestor, GetClientRect, GetForegroundWindow, GetWindow,
                GetWindowThreadProcessId, IsIconic, IsWindowVisible, GA_ROOT, GW_OWNER,
            },
        },
    },
};
use winreg::{enums::*, RegKey};

pub use launch::{connect_wuthering, connect_zenless};

const GAME_DIRECTORY: &str = "Wuthering Waves Game";
const LAUNCHER: &str = "Wuthering Waves.exe";
const CLIENT: &str = "Client-Win64-Shipping.exe";
const CLIENT_PATH: &str = r"Client\Binaries\Win64\Client-Win64-Shipping.exe";
const ZENLESS: &str = "ZenlessZoneZero.exe";
const ZENLESS_PUBLISHER: &str = "miHoYo Co.,Ltd.";
const PUBLISHER: &str = "广州库洛科技有限公司";
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

pub fn discover() -> String {
    discover_client(registry_candidates(), GAME_DIRECTORY, LAUNCHER, verify)
}

pub fn discover_zenless() -> String {
    discover_client(Vec::new(), "ZenlessZoneZero Game", ZENLESS, |path| {
        zenless_client(path).map(|_| ())
    })
}

fn discover_client(
    mut candidates: Vec<PathBuf>,
    directory: &str,
    name: &str,
    validate: fn(&str) -> Result<(), String>,
) -> String {
    let drives = unsafe { GetLogicalDrives() };
    for index in 0..26 {
        if drives & (1 << index) != 0 {
            let disk = b'A' + index;
            if drive_type(disk) == DRIVE_FIXED {
                candidates.push(drive_root(disk).join(directory).join(name));
            }
        }
    }

    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .filter(|path| seen.insert(path.clone()))
        .filter_map(|path| path.into_os_string().into_string().ok())
        .find(|path| validate(path).is_ok())
        .unwrap_or_default()
}

fn registry_candidates() -> Vec<PathBuf> {
    const APP_PATHS: &str =
        r"Software\Microsoft\Windows\CurrentVersion\App Paths\Wuthering Waves.exe";
    const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    let mut candidates = Vec::new();
    for (hive, view) in [
        (HKEY_CURRENT_USER, 0),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
    ] {
        let registry = RegKey::predef(hive);
        if let Ok(key) = registry.open_subkey_with_flags(APP_PATHS, KEY_READ | view) {
            if let Ok(value) = key.get_value::<OsString, _>("") {
                candidates.push(PathBuf::from(value));
            }
        }
        let Ok(uninstall) = registry.open_subkey_with_flags(UNINSTALL, KEY_READ | view) else {
            continue;
        };
        for name in uninstall.enum_keys().filter_map(Result::ok) {
            let Ok(entry) = uninstall.open_subkey_with_flags(&name, KEY_READ | view) else {
                continue;
            };
            let display = entry
                .get_value::<String, _>("DisplayName")
                .unwrap_or_default();
            if !name.eq_ignore_ascii_case("KRInstall Wuthering Waves")
                && !display.eq_ignore_ascii_case("Wuthering Waves")
                && display != "鸣潮"
            {
                continue;
            }
            if let Ok(location) = entry.get_value::<OsString, _>("InstallLocation") {
                add_install_roots(&mut candidates, Path::new(&location));
            }
            if let Ok(icon) = entry.get_value::<String, _>("DisplayIcon") {
                let icon = icon
                    .rsplit_once(',')
                    .filter(|(_, index)| index.trim().parse::<i32>().is_ok())
                    .map_or(icon.as_str(), |(path, _)| path);
                if let Some(parent) = Path::new(icon.trim().trim_matches('"')).parent() {
                    add_install_roots(&mut candidates, parent);
                }
            }
        }
    }
    candidates
}

fn add_install_roots(candidates: &mut Vec<PathBuf>, root: &Path) {
    candidates.push(root.join(LAUNCHER));
    candidates.push(root.join(GAME_DIRECTORY).join(LAUNCHER));
    if let Some(parent) = root.parent() {
        candidates.push(parent.join(GAME_DIRECTORY).join(LAUNCHER));
    }
}

pub fn verify(path: &str) -> Result<(), String> {
    Installation::resolve(path)?.trusted_files()?;
    Ok(())
}

struct Installation {
    launcher: PathBuf,
    client: PathBuf,
}

impl Installation {
    fn resolve(path: &str) -> Result<Self, String> {
        let launcher = local_executable(Path::new(path), LAUNCHER)?;
        let root = launcher.parent().expect("absolute executable path");
        let client = local_executable(&root.join(CLIENT_PATH), CLIENT)?;
        if !client
            .strip_prefix(root)
            .ok()
            .and_then(Path::to_str)
            .is_some_and(|relative| relative.eq_ignore_ascii_case(CLIENT_PATH))
        {
            return Err(
                "实际游戏程序必须位于所选鸣潮安装目录的 Client\\Binaries\\Win64 下。".into(),
            );
        }
        Ok(Self { launcher, client })
    }

    fn trusted_files(&self) -> Result<[File; 2], String> {
        Ok([
            trusted_file(&self.launcher, LAUNCHER, PUBLISHER)?,
            trusted_file(&self.client, CLIENT, PUBLISHER)?,
        ])
    }
}

fn disk_letter(path: &Path) -> Option<u8> {
    if !path.is_absolute() {
        return None;
    }
    match path.components().next()? {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::Disk(disk) | Prefix::VerbatimDisk(disk) => Some(disk),
            _ => None,
        },
        _ => None,
    }
}

fn drive_root(disk: u8) -> PathBuf {
    PathBuf::from(format!("{}:\\", char::from(disk)))
}

fn drive_type(disk: u8) -> u32 {
    let root = wide_nul(drive_root(disk).as_os_str());
    unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) }
}

fn local_executable(path: &Path, name: &str) -> Result<PathBuf, String> {
    let allowed = |candidate: &Path| {
        candidate
            .file_name()
            .is_some_and(|file_name| file_name.eq_ignore_ascii_case(name))
            && disk_letter(candidate)
                .is_some_and(|disk| matches!(drive_type(disk), DRIVE_FIXED | DRIVE_REMOVABLE))
    };
    if !allowed(path) {
        return Err(format!("请选择本地磁盘上的 {name}。"));
    }
    let path = fs::canonicalize(path).map_err(|error| format!("无法读取 {name}：{error}"))?;
    if !allowed(&path) || !path.is_file() {
        return Err(format!("{name} 必须解析到本地磁盘上的同名文件。"));
    }
    Ok(path)
}

fn wide_nul(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain([0]).collect()
}

fn trusted_file(path: &Path, name: &str, publisher: &str) -> Result<File, String> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(path)
        .map_err(|error| format!("无法打开 {name} 进行签名校验：{error}"))?;
    let path = wide_nul(path.as_os_str());
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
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
    let publisher_matches = status == 0 && signer_matches(trust.hWVTStateData, publisher);
    trust.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe {
        WinVerifyTrust(
            HWND::default(),
            &mut action,
            (&mut trust as *mut WINTRUST_DATA).cast(),
        )
    };
    if status != 0 {
        return Err(format!(
            "{name} 的 Windows 签名校验失败（0x{:08X}）。",
            status as u32
        ));
    }
    if !publisher_matches {
        return Err(format!("{name} 的签名发行商必须为{publisher}。"));
    }
    Ok(file)
}

fn signer_matches(state: HANDLE, publisher: &str) -> bool {
    // These pointers are owned by the verified WinTrust state and expire when it is closed.
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return false;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0);
        if signer.is_null() {
            return false;
        }
        let Some(cert) = WTHelperGetProvCertFromChain(signer, 0).as_ref() else {
            return false;
        };
        if cert.pCert.is_null() {
            return false;
        }
        let mut organization = [0u16; 128];
        let count = CertGetNameStringW(
            cert.pCert,
            CERT_NAME_ATTR_TYPE,
            0,
            Some(szOID_ORGANIZATION_NAME.as_ptr().cast()),
            Some(&mut organization),
        ) as usize;
        count > 1
            && count <= organization.len()
            && organization[..count - 1]
                .iter()
                .copied()
                .eq(publisher.encode_utf16())
    }
}

pub fn find(path: &str) -> Result<GameWindow, String> {
    let installation = Installation::resolve(path)?;
    let target = find_client(&installation.client, CLIENT)?;
    installation.trusted_files()?;
    target.check()?;
    Ok(target)
}

fn zenless_client(path: &str) -> Result<(PathBuf, File), String> {
    let client = local_executable(Path::new(path), ZENLESS)?;
    let file = trusted_file(&client, ZENLESS, ZENLESS_PUBLISHER)?;
    Ok((client, file))
}

pub fn find_zenless(path: &str) -> Result<GameWindow, String> {
    let (client, _signed) = zenless_client(path)?;
    let target = find_client(&client, ZENLESS)?;
    target.check()?;
    Ok(target)
}

fn find_client(client: &Path, filename: &str) -> Result<GameWindow, String> {
    scan_client(client, filename, current_session()?)?
        .ok_or_else(|| "未找到本次登录内已打开的游戏窗口。请先启动游戏并切回其他应用。".into())
}

fn scan_client(client: &Path, filename: &str, session: u32) -> Result<Option<GameWindow>, String> {
    let mut scan = WindowScan {
        client,
        filename,
        session,
        image: vec![0u16; 32_768],
        matches: Vec::new(),
    };
    // EnumWindows invokes the callback synchronously on the current desktop.
    unsafe {
        EnumWindows(
            Some(scan_window),
            LPARAM((&mut scan as *mut WindowScan<'_>) as isize),
        )
    }
    .map_err(|error| format!("无法枚举当前会话的窗口：{error}"))?;

    if scan.matches.len() > 1 {
        return Err("检测到多个游戏窗口，无法确定唯一的游戏窗口。".into());
    }
    Ok(scan.matches.pop())
}

struct WindowScan<'a> {
    filename: &'a str,
    client: &'a Path,
    session: u32,
    image: Vec<u16>,
    matches: Vec<GameWindow>,
}

unsafe extern "system" fn scan_window(hwnd: HWND, data: LPARAM) -> BOOL {
    let scan = unsafe { &mut *(data.0 as *mut WindowScan<'_>) };
    if let Some(candidate) = scan.candidate(hwnd) {
        scan.matches.push(candidate);
    }
    BOOL(1)
}

impl WindowScan<'_> {
    fn candidate(&mut self, hwnd: HWND) -> Option<GameWindow> {
        if !is_top_level(hwnd) || !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return None;
        }
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if thread == 0 || session_id(pid) != Some(self.session) {
            return None;
        }
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )
        }
        .ok()?;
        let process = unsafe { OwnedHandle::from_raw_handle(handle.0) };
        let image = process_image(handle, &mut self.image).ok()?;
        if local_executable(&image, self.filename).ok()?.as_path() != self.client {
            return None;
        }
        let window = GameWindow {
            started_here: false,
            hwnd: hwnd.0 as isize,
            pid,
            thread,
            process,
        };
        window.check_owner().ok()?;
        Some(window)
    }
}

fn session_id(pid: u32) -> Option<u32> {
    process_session(pid).ok()
}

fn process_session(pid: u32) -> windows::core::Result<u32> {
    let mut session = 0;
    unsafe { ProcessIdToSessionId(pid, &mut session) }?;
    Ok(session)
}

fn current_session() -> Result<u32, String> {
    session_id(unsafe { GetCurrentProcessId() })
        .filter(|id| *id != 0)
        .ok_or_else(|| "无法确认当前 Windows 交互会话。".into())
}

fn process_image(handle: HANDLE, image: &mut [u16]) -> windows::core::Result<PathBuf> {
    let mut length = image.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(image.as_mut_ptr()),
            &mut length,
        )
    }?;
    Ok(PathBuf::from(OsString::from_wide(
        &image[..length as usize],
    )))
}

fn is_top_level(hwnd: HWND) -> bool {
    !hwnd.0.is_null()
        && unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd
        && unsafe { GetWindow(hwnd, GW_OWNER) }.is_err()
}

pub struct GameWindow {
    pub(crate) started_here: bool,
    hwnd: isize,
    pid: u32,
    thread: u32,
    process: OwnedHandle,
}

impl GameWindow {
    pub(crate) fn same_client(&self, other: &Self) -> bool {
        self.pid == other.pid
            && self.hwnd == other.hwnd
            && self.check_owner().is_ok()
            && other.check_owner().is_ok()
    }

    pub(crate) fn request_close(&self) -> Result<(), String> {
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        self.check()?;
        unsafe {
            PostMessageW(
                Some(self.window_handle()),
                WM_CLOSE,
                Default::default(),
                Default::default(),
            )
        }
        .map_err(|_| "系统未接受退出请求。".to_owned())
    }

    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    fn window_handle(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }

    pub(crate) fn check_owner(&self) -> Result<(), String> {
        let hwnd = self.window_handle();
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid != self.pid
            || thread != self.thread
            || !is_top_level(hwnd)
            || unsafe { WaitForSingleObject(HANDLE(self.process.as_raw_handle()), 0) }
                != WAIT_TIMEOUT
        {
            return Err("游戏窗口或所属进程已变更。".into());
        }
        Ok(())
    }

    pub fn check(&self) -> Result<(), String> {
        self.check_owner()?;
        let hwnd = self.window_handle();
        if self.in_foreground_or_switching() {
            return Err("游戏在前台或系统正在切换窗口。请切回其他应用，不要最小化游戏。".into());
        }
        if unsafe { IsIconic(hwnd) }.as_bool() {
            return Err("请还原已最小化的游戏窗口。".into());
        }
        if !unsafe { IsWindowVisible(hwnd) }.as_bool()
            || !unsafe { IsWindowEnabled(hwnd) }.as_bool()
        {
            return Err("游戏窗口当前无法交互。".into());
        }
        crate::vision::check_visibility(hwnd)?;

        self.client_size().map(|_| ())
    }

    fn in_foreground_or_switching(&self) -> bool {
        let mut foreground = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut foreground)) };
        foreground == 0 || foreground == self.pid
    }

    /// Check window identity and the Windows message integrity requirement without sending input.
    pub fn check_input_access(&self) -> Result<(), String> {
        self.check_owner()?;
        input_access::check(HANDLE(self.process.as_raw_handle()))?;
        self.check()
    }

    pub(crate) fn client_size(&self) -> Result<(i32, i32), String> {
        let hwnd = self.window_handle();
        // Match the game's DPI context when validating its client aspect ratio.
        let previous = unsafe { SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd)) };
        if previous.0.is_null() {
            return Err("无法确认游戏窗口的 DPI 坐标系。".into());
        }
        let mut rect = RECT::default();
        let result = unsafe { GetClientRect(hwnd, &mut rect) };
        unsafe { SetThreadDpiAwarenessContext(previous) };
        result.map_err(|error| format!("无法读取游戏窗口客户区：{error}"))?;
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        if !supported_size(width, height) {
            return Err(format!("游戏客户区需为 16:9，当前为 {width} × {height}。"));
        }
        Ok((width, height))
    }
}

fn supported_size(width: i32, height: i32) -> bool {
    const MAX: i32 = i16::MAX as i32 + 1;
    // Allow one pixel of rounding when checking the client's aspect ratio.
    (16..=MAX).contains(&width)
        && (9..=MAX).contains(&height)
        && (width * 9 - height * 16).abs() <= 16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_relative_and_remote_executable_paths() {
        assert_eq!(
            disk_letter(Path::new(r"D:\Games\Wuthering Waves.exe")),
            Some(b'D')
        );
        assert_eq!(
            disk_letter(Path::new(r"\\?\E:\Games\Wuthering Waves.exe")),
            Some(b'E')
        );
        for path in [
            r"Wuthering Waves.exe",
            r"C:Wuthering Waves.exe",
            r"\\server\game\Wuthering Waves.exe",
            r"\\?\UNC\server\game\Wuthering Waves.exe",
            r"\\.\C:\Wuthering Waves.exe",
        ] {
            assert_eq!(disk_letter(Path::new(path)), None, "{path}");
            assert!(verify(path).is_err(), "{path}");
        }
    }

    #[test]
    fn zenless_requires_its_own_executable_and_signature() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(ZENLESS);
        fs::write(&path, b"unsigned").unwrap();
        assert!(zenless_client(path.to_str().unwrap())
            .unwrap_err()
            .contains("签名校验失败"));
        assert!(zenless_client(LAUNCHER).unwrap_err().contains(ZENLESS));
        assert!(verify(path.to_str().unwrap())
            .unwrap_err()
            .contains(LAUNCHER));
    }

    #[test]
    fn rejects_unsigned_programs_under_expected_names() {
        let root = tempfile::tempdir().unwrap();
        let launcher = root.path().join(LAUNCHER);
        let client = root.path().join(CLIENT_PATH);
        fs::create_dir_all(client.parent().unwrap()).unwrap();
        fs::write(&launcher, b"unsigned executable").unwrap();
        fs::write(client, b"unsigned executable").unwrap();
        let error = verify(launcher.to_str().unwrap()).unwrap_err();
        assert!(error.contains("签名校验失败"), "{error}");
    }

    #[test]
    #[ignore = "requires a local Wuthering Waves installation"]
    fn discovers_and_verifies_local_installation() {
        let path = discover();
        assert!(!path.is_empty(), "未找到签名有效的游戏安装");
        if let Ok(expected) = std::env::var("ONEMANAGER_TEST_GAME_INSTALLATION") {
            assert_eq!(
                fs::canonicalize(&path).unwrap(),
                fs::canonicalize(expected).unwrap()
            );
        }
        verify(&path).unwrap();
    }

    #[test]
    fn only_accepts_nondegenerate_16_by_9_client_areas() {
        assert!(supported_size(1920, 1080));
        assert!(supported_size(1366, 768));
        assert!(!supported_size(2560, 1080));
        assert!(!supported_size(1, 1));
        assert!(!supported_size(0, 0));
        assert!(!supported_size(65_536, 36_864));
    }
}
