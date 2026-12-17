use sha2::{Digest, Sha256};
use std::{
    env,
    fmt::Write,
    fs,
    io::{self, Read},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
use windows::{
    core::{PCWSTR, PWSTR},
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, FILETIME, HANDLE,
            WAIT_OBJECT_0, WAIT_TIMEOUT,
        },
        Storage::FileSystem::{
            FileDispositionInfoEx, MoveFileExW, SetFileInformationByHandle, DELETE,
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_FLAG_DELETE,
            FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO_EX,
            FILE_DISPOSITION_INFO_EX_FLAGS, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        },
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        System::Threading::{
            CreateEventW, GetCurrentProcess, GetProcessTimes, OpenEventW, OpenProcess,
            QueryFullProcessImageNameW, SetEvent, WaitForSingleObject, CREATE_NO_WINDOW,
            EVENT_MODIFY_STATE, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SYNCHRONIZE, SYNCHRONIZATION_SYNCHRONIZE,
        },
    },
};

const HELPER_ARG: &str = "--onemanager-update-helper";
const READY_ENV: &str = "ONEMANAGER_UPDATE_READY";
const NOTICE_ENV: &str = "ONEMANAGER_UPDATE_NOTICE";
const PREFIX: &str = ".onemanager-update-";
const HELPER: &str = "helper.exe";
const STAGED: &str = "next.exe";
const BACKUP: &str = "previous.exe";
const READY_TIMEOUT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(50);

pub fn dispatch() -> bool {
    dispatch_args(env::args_os().skip(1), command, READY_TIMEOUT)
}

fn dispatch_args(
    mut args: impl Iterator<Item = std::ffi::OsString>,
    launch: fn(&Path) -> Command,
    timeout: Duration,
) -> bool {
    if args.next().as_deref() != Some(HELPER_ARG.as_ref()) {
        return false;
    }
    let args: Vec<_> = args.collect();
    if let [pid, created, sha] = args.as_slice() {
        if let Some((pid, created, sha)) = pid
            .to_str()
            .and_then(|pid| pid.parse().ok())
            .zip(created.to_str().and_then(|created| created.parse().ok()))
            .zip(sha.to_str().filter(|sha| valid_sha(sha)))
            .map(|((pid, created), sha)| (pid, created, sha))
        {
            let _ = run_helper(pid, created, sha, launch, timeout);
        }
    }
    true
}

pub fn prepare(path: &Path, sha: &str) -> Result<(), String> {
    prepare_helper(path, sha, command)
}

fn prepare_helper(path: &Path, sha: &str, launch: fn(&Path) -> Command) -> Result<(), String> {
    if !valid_sha(sha) {
        return Err("管理器更新校验值无效。".into());
    }
    let install = (|| {
        let target = env::current_exe()?.canonicalize()?;
        let directory = parent_dir(&target)?;
        let id = Uuid::new_v4();
        let work = directory.join(format!("{PREFIX}{id}"));
        fs::create_dir(&work)?;
        let prepared = (|| {
            copy_synced(path, &work.join(STAGED))?;
            verify(&work.join(STAGED), sha)?;
            copy_synced(&target, &work.join(HELPER))?;
            let accepted = create_event(id, "accepted")?;
            let created = creation_time(unsafe { GetCurrentProcess() })?;
            let mut helper = launch(&work.join(HELPER))
                .arg(HELPER_ARG)
                .arg(std::process::id().to_string())
                .arg(created.to_string())
                .arg(sha)
                .spawn()?;
            let until = Instant::now() + READY_TIMEOUT;
            loop {
                if signaled(handle(&accepted), POLL)? {
                    return Ok(());
                }
                if helper.try_wait()?.is_some() {
                    return Err(io::Error::other("更新进程在接管前退出"));
                }
                if Instant::now() >= until {
                    stop_child(&mut helper)?;
                    return Err(io::Error::other("等待更新进程接管超时"));
                }
            }
        })();
        if prepared.is_err() {
            cleanup(&work, false);
        }
        prepared
    })();
    install.map_err(|err| format!("无法准备管理器更新。{err}"))
}

pub fn awaiting_ready() -> bool {
    ready_event().is_some_and(|event| !signaled(handle(&event), Duration::ZERO).unwrap_or(false))
}

pub fn ready() {
    if let Some(event) = ready_event() {
        let _ = unsafe { SetEvent(handle(&event)) };
    }
}

pub fn startup_notice() -> Option<String> {
    env::var(NOTICE_ENV).ok()
}

fn ready_event() -> Option<OwnedHandle> {
    let id = env::var(READY_ENV).ok()?.parse().ok()?;
    open_event(id, "ready").ok()
}

fn run_helper(
    pid: u32,
    created: u64,
    sha: &str,
    launch: fn(&Path) -> Command,
    timeout: Duration,
) -> io::Result<()> {
    let this = env::current_exe()?.canonicalize()?;
    let work = parent_dir(&this)?;
    let id = work
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(PREFIX))
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| io::Error::other("更新工作目录无效"))?;
    let parent = owned(unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
    }?);
    let target = process_image(handle(&parent))?.canonicalize()?;
    if this != work.join(HELPER)
        || parent_pid()? != pid
        || creation_time(handle(&parent))? != created
        || parent_dir(&target)? != parent_dir(work)?
        || !regular_entry(&target)?
    {
        return Err(io::Error::other("更新进程与当前管理器不匹配"));
    }
    let accepted = open_event(id, "accepted")?;
    let ready = create_event(id, "ready")?;
    let staged = work.join(STAGED);
    let backup = work.join(BACKUP);
    verify(&staged, sha)?;
    copy_synced(&target, &backup)?;
    let previous_sha = checksum(&backup)?;
    verify(&this, &previous_sha)?;
    unsafe { SetEvent(handle(&accepted)) }?;

    if !signaled(handle(&parent), READY_TIMEOUT)? {
        cleanup(work, false);
        return Err(io::Error::other("等待当前管理器退出超时"));
    }

    let attempt = verify(&target, &previous_sha).and_then(|()| {
        activate(&target, &staged, &backup, sha, &ready, timeout, || {
            launch(&target).env(READY_ENV, id.to_string()).spawn()
        })
    });
    match attempt {
        Ok(()) => cleanup(work, false),
        Err(error) => {
            // 只有目标仍为旧版本时才重启；恢复失败时保留可手动启动的备份。
            let recovery = verify(&target, &previous_sha).and_then(|()| {
                launch(&target)
                    .env(NOTICE_ENV, format!("管理器更新失败，已恢复旧版本。{error}"))
                    .spawn()
            });
            if let Err(recovery_error) = recovery {
                let _ = fs::write(
                    work.join("error.txt"),
                    format!("管理器更新失败。{error}\n旧版本恢复或启动失败。{recovery_error}"),
                );
                cleanup(work, true);
            } else {
                cleanup(work, false);
            }
        }
    }
    Ok(())
}

fn activate(
    target: &Path,
    staged: &Path,
    backup: &Path,
    sha: &str,
    ready: &OwnedHandle,
    timeout: Duration,
    launch: impl FnOnce() -> io::Result<Child>,
) -> io::Result<()> {
    verify(staged, sha)?;
    replace(staged, target)?;
    let result = launch().and_then(|mut child| {
        let result = wait_ready(&mut child, ready, timeout);
        if result.is_err() {
            stop_child(&mut child)?;
        }
        result
    });
    if let Err(err) = result {
        replace(backup, target)
            .map_err(|restore| io::Error::other(format!("{err}；恢复旧版文件失败：{restore}")))?;
        return Err(err);
    }
    Ok(())
}

fn wait_ready(child: &mut Child, ready: &OwnedHandle, timeout: Duration) -> io::Result<()> {
    let until = Instant::now() + timeout;
    loop {
        if child.try_wait()?.is_some() {
            return Err(io::Error::other("新版本在界面就绪前退出"));
        }
        if signaled(handle(ready), POLL)? && child.try_wait()?.is_none() {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(io::Error::other("新版本界面未能及时就绪"));
        }
    }
}

fn stop_child(child: &mut Child) -> io::Result<()> {
    if child.try_wait()?.is_none() {
        if let Err(error) = child.kill() {
            if child.try_wait()?.is_none() {
                return Err(error);
            }
        }
        child.wait()?;
    }
    Ok(())
}

fn command(path: &Path) -> Command {
    let mut command = Command::new(path);
    command.env_remove(READY_ENV).env_remove(NOTICE_ENV);
    command.creation_flags(CREATE_NO_WINDOW.0);
    command
}

fn copy_synced(from: &Path, to: &Path) -> io::Result<()> {
    let mut from = fs::File::open(from)?;
    let mut to = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)?;
    io::copy(&mut from, &mut to)?;
    to.sync_all()
}

fn valid_sha(sha: &str) -> bool {
    sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn checksum(path: &Path) -> io::Result<String> {
    if !regular_entry(path)? {
        return Err(io::Error::other("更新文件类型无效"));
    }
    let mut file = fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    let mut hash = String::with_capacity(64);
    for byte in digest.finalize() {
        write!(hash, "{byte:02x}").expect("writing to String");
    }
    Ok(hash)
}

fn verify(path: &Path, sha: &str) -> io::Result<()> {
    if checksum(path)?.eq_ignore_ascii_case(sha) {
        Ok(())
    } else {
        Err(io::Error::other("管理器更新文件 SHA-256 校验未通过"))
    }
}

fn regular_entry(path: &Path) -> io::Result<bool> {
    let metadata = fs::symlink_metadata(path)?;
    Ok(metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0)
}

fn parent_dir(path: &Path) -> io::Result<&Path> {
    path.parent()
        .ok_or_else(|| io::Error::other("管理器安装目录无效"))
}

fn replace(source: &Path, target: &Path) -> io::Result<()> {
    let source = wide(source.as_os_str());
    let target = wide(target.as_os_str());
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        let error = match unsafe {
            MoveFileExW(
                PCWSTR(source.as_ptr()),
                PCWSTR(target.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } {
            Ok(()) => return Ok(()),
            Err(error) => error,
        };
        // 进程退出后，系统或安全软件可能短暂保留文件句柄。
        let retryable = [
            ERROR_ACCESS_DENIED,
            ERROR_SHARING_VIOLATION,
            ERROR_LOCK_VIOLATION,
        ]
        .iter()
        .any(|code| code.to_hresult() == error.code());
        if !retryable || Instant::now() >= until {
            return Err(error.into());
        }
        thread::sleep(POLL);
    }
}

fn process_image(process: HANDLE) -> io::Result<PathBuf> {
    let mut path = vec![0; 32768];
    let mut length = path.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        )
    }?;
    Ok(std::ffi::OsString::from_wide(&path[..length as usize]).into())
}

fn parent_pid() -> io::Result<u32> {
    let snapshot = owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }?);
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let pid = std::process::id();
    unsafe { Process32FirstW(handle(&snapshot), &mut entry) }?;
    while entry.th32ProcessID != pid {
        unsafe { Process32NextW(handle(&snapshot), &mut entry) }?;
    }
    Ok(entry.th32ParentProcessID)
}

fn creation_time(process: HANDLE) -> io::Result<u64> {
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) }?;
    let FILETIME {
        dwLowDateTime,
        dwHighDateTime,
    } = created;
    Ok(u64::from(dwHighDateTime) << 32 | u64::from(dwLowDateTime))
}

fn wide(value: &std::ffi::OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

fn event_name(id: Uuid, kind: &str) -> Vec<u16> {
    wide(format!("Local\\OneManager-update-{id}-{kind}").as_ref())
}

fn create_event(id: Uuid, kind: &str) -> io::Result<OwnedHandle> {
    let name = event_name(id, kind);
    Ok(owned(unsafe {
        CreateEventW(None, true, false, PCWSTR(name.as_ptr()))
    }?))
}

fn open_event(id: Uuid, kind: &str) -> io::Result<OwnedHandle> {
    let name = event_name(id, kind);
    Ok(owned(unsafe {
        OpenEventW(
            EVENT_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE,
            false,
            PCWSTR(name.as_ptr()),
        )
    }?))
}

fn owned(handle: HANDLE) -> OwnedHandle {
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

fn handle(owned: &OwnedHandle) -> HANDLE {
    HANDLE(owned.as_raw_handle())
}

fn signaled(handle: HANDLE, timeout: Duration) -> io::Result<bool> {
    match unsafe { WaitForSingleObject(handle, timeout.as_millis() as u32) } {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        _ => Err(io::Error::last_os_error()),
    }
}

fn cleanup(work: &Path, keep_backup: bool) {
    let _ = fs::remove_file(work.join(STAGED));
    if !keep_backup {
        let _ = fs::remove_file(work.join(BACKUP));
    }
    let helper = work.join(HELPER);
    if fs::remove_file(&helper).is_err() {
        // NTFS 可解除运行中映像的目录链接，进程退出前仍能使用已映射的内容。
        if let Ok(file) = fs::OpenOptions::new().access_mode(DELETE.0).open(&helper) {
            let disposition = FILE_DISPOSITION_INFO_EX {
                Flags: FILE_DISPOSITION_INFO_EX_FLAGS(
                    FILE_DISPOSITION_FLAG_DELETE.0 | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0,
                ),
            };
            let _ = unsafe {
                SetFileInformationByHandle(
                    HANDLE(file.as_raw_handle()),
                    FileDispositionInfoEx,
                    std::ptr::from_ref(&disposition).cast(),
                    std::mem::size_of_val(&disposition) as u32,
                )
            };
        }
    }
    let _ = fs::remove_dir(work);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write as _, process::Stdio};

    const MODE: &str = "ONEMANAGER_UPDATE_TEST_MODE";
    const SOURCE: &str = "ONEMANAGER_UPDATE_TEST_SOURCE";
    const RESULT: &str = "result.txt";

    fn test_command(path: &Path) -> Command {
        let mut cmd = command(path);
        cmd.args(["--exact", "updater::tests::update_child", "--"])
            .env_remove(SOURCE)
            .stdout(Stdio::null());
        cmd
    }

    // 同一测试二进制作为无头启动探针，只执行此用例，不进入桌面入口。
    #[test]
    fn update_child() {
        let Ok(mode) = env::var(MODE) else {
            return;
        };
        if dispatch_args(env::args_os().skip(4), test_command, Duration::from_secs(2)) {
            return;
        }
        if let Some(source) = env::var_os(SOURCE).map(PathBuf::from) {
            prepare_helper(&source, &checksum(&source).unwrap(), test_command).unwrap();
            return;
        }
        let target = env::current_exe().unwrap();
        let result = target.parent().unwrap().join(RESULT);
        if let Some(notice) = startup_notice() {
            assert!(notice.contains("未能及时就绪"));
            fs::write(result, "restored").unwrap();
            return;
        }
        assert!(awaiting_ready());
        if mode == "ready" {
            ready();
            assert!(!awaiting_ready());
            fs::write(result, "updated").unwrap();
            thread::sleep(Duration::from_millis(500));
        } else {
            thread::sleep(Duration::from_secs(10));
            panic!("timeout child should be stopped by the helper");
        }
    }

    fn run_update(mode: &str, expected: &str) {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("manager.exe");
        let source = dir.path().join("download.exe");
        copy_synced(&env::current_exe().unwrap(), &target).unwrap();
        copy_synced(&target, &source).unwrap();
        // PE 映像末尾可带数据，便于两个探针用相同代码跑出不同摘要。
        fs::OpenOptions::new()
            .append(true)
            .open(&source)
            .unwrap()
            .write_all(b"new manager")
            .unwrap();
        let old_hash = checksum(&target).unwrap();
        let new_hash = checksum(&source).unwrap();
        let status = test_command(&target)
            .env(MODE, mode)
            .env(SOURCE, &source)
            .stdout(Stdio::inherit())
            .status()
            .unwrap();
        assert!(status.success());
        let until = Instant::now() + Duration::from_secs(15);
        while !fs::read_to_string(dir.path().join(RESULT)).is_ok_and(|result| result == expected)
            && Instant::now() < until
        {
            thread::sleep(POLL);
        }
        assert_eq!(
            fs::read_to_string(dir.path().join(RESULT)).unwrap(),
            expected
        );
        assert_eq!(
            checksum(&target).unwrap(),
            if mode == "ready" { new_hash } else { old_hash }
        );
        thread::sleep(Duration::from_millis(600));
        dir.close().unwrap();
    }

    #[test]
    fn keeps_new_executable_after_ready() {
        run_update("ready", "updated");
    }

    #[test]
    fn restores_old_executable_after_ready_timeout() {
        run_update("timeout", "restored");
    }

    #[test]
    fn checksum_mismatch_leaves_current_executable_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("manager.exe");
        let staged = dir.path().join(STAGED);
        let backup = dir.path().join(BACKUP);
        fs::write(&target, b"old manager").unwrap();
        fs::write(&staged, b"tampered manager").unwrap();
        let ready = create_event(Uuid::new_v4(), "ready").unwrap();
        let result = activate(
            &target,
            &staged,
            &backup,
            &"0".repeat(64),
            &ready,
            Duration::ZERO,
            || panic!("checksum failure must prevent launch"),
        );
        assert!(result.unwrap_err().to_string().contains("校验未通过"));
        assert_eq!(fs::read(&target).unwrap(), b"old manager");
    }
}
