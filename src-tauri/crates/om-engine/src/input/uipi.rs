//! UIPI 预检：低完整性级别进程向高完整性窗口发送的消息会被系统静默丢弃，
//! 因此在发送前比较两个进程的完整性级别，及早给出明确错误。

use crate::error::{EngineError, EngineResult};
use std::{
    mem::size_of,
    os::windows::io::{FromRawHandle, OwnedHandle},
};
use windows::Win32::{
    Foundation::HANDLE,
    Security::{
        GetSidIdentifierAuthority, GetSidSubAuthority, GetSidSubAuthorityCount,
        GetTokenInformation, IsValidSid, TokenIntegrityLevel, SECURITY_MANDATORY_LABEL_AUTHORITY,
        SECURITY_MAX_SID_SIZE, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
    },
    System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    },
};

/// 校验当前进程可以向 `pid` 进程的窗口发送输入。
pub(crate) fn check_pid(pid: u32) -> EngineResult<()> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.map_err(
        |e| EngineError::input_denied(format!("无法打开目标进程以确认权限级别：{e}")),
    )?;
    let _owned = unsafe { OwnedHandle::from_raw_handle(process.0) };
    check(process)
}

pub(crate) fn check(target: HANDLE) -> EngineResult<()> {
    let own = integrity_level(unsafe { GetCurrentProcess() }).map_err(|error| {
        EngineError::input_denied(format!("无法确认当前进程的 Windows 完整性级别：{error}"))
    })?;
    let other = integrity_level(target).map_err(|error| {
        EngineError::input_denied(format!("无法确认目标进程的 Windows 完整性级别：{error}"))
    })?;
    require_compatible(own, other)
}

pub(crate) fn require_compatible(own: u32, target: u32) -> EngineResult<()> {
    if own < target {
        return Err(EngineError::input_denied(
            "目标进程的 Windows 完整性级别高于当前进程，后台输入会被系统拦截。请以相同权限运行。",
        ));
    }
    Ok(())
}

fn integrity_level(process: HANDLE) -> Result<u32, String> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }
        .map_err(|error| error.to_string())?;
    let _owned_token = unsafe { OwnedHandle::from_raw_handle(token.0) };

    // Win32 把 SID 写在标签结构之后的同一缓冲区中。
    #[repr(C)]
    struct IntegrityBuffer {
        label: TOKEN_MANDATORY_LABEL,
        sid_storage: [u8; SECURITY_MAX_SID_SIZE as usize],
    }

    let mut buffer = IntegrityBuffer {
        label: TOKEN_MANDATORY_LABEL::default(),
        sid_storage: [0; SECURITY_MAX_SID_SIZE as usize],
    };
    let mut written = 0;
    unsafe {
        GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some((&mut buffer as *mut IntegrityBuffer).cast()),
            size_of::<IntegrityBuffer>() as u32,
            &mut written,
        )
    }
    .map_err(|error| error.to_string())?;

    let sid = buffer.label.Label.Sid;
    // 完整性 SID 只有一个子授权，即完整性 RID。
    unsafe {
        if sid.0.is_null()
            || !IsValidSid(sid).as_bool()
            || *GetSidIdentifierAuthority(sid) != SECURITY_MANDATORY_LABEL_AUTHORITY
            || *GetSidSubAuthorityCount(sid) != 1
        {
            return Err("Windows 返回了无效的完整性标签。".into());
        }
        Ok(*GetSidSubAuthority(sid, 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denies_only_higher_target_integrity() {
        assert!(require_compatible(0x2000, 0x2000).is_ok());
        assert!(require_compatible(0x3000, 0x2000).is_ok());
        assert!(require_compatible(0x2000, 0x2100).is_err());
    }

    #[test]
    fn current_process_passes_and_invalid_handle_fails_closed() {
        assert!(check(unsafe { GetCurrentProcess() }).is_ok());
        assert!(check(HANDLE::default()).is_err());
        assert!(check_pid(std::process::id()).is_ok());
    }
}
