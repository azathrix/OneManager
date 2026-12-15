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
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

pub(super) fn check(game: HANDLE) -> Result<(), String> {
    let manager = integrity_level(unsafe { GetCurrentProcess() })
        .map_err(|error| format!("无法确认管理器进程的 Windows 完整性级别：{error}"))?;
    let game = integrity_level(game)
        .map_err(|error| format!("无法确认游戏进程的 Windows 完整性级别：{error}"))?;
    require_compatible_integrity(manager, game)
}

fn require_compatible_integrity(manager: u32, game: u32) -> Result<(), String> {
    // UIPI restricts window messages sent from a process with a lower integrity level.
    if manager < game {
        return Err("游戏进程的 Windows 完整性级别高于管理器，后台输入已停止。".into());
    }
    Ok(())
}

fn integrity_level(process: HANDLE) -> Result<u32, String> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }
        .map_err(|error| error.to_string())?;
    let _owned_token = unsafe { OwnedHandle::from_raw_handle(token.0) };

    // Win32 writes the SID into the same buffer as the label that points to it.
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
    // A mandatory integrity SID has one subauthority containing the integrity RID.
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
    fn denies_only_higher_target_integrity_with_known_levels() {
        const MEDIUM: u32 = 0x2000;
        const MEDIUM_PLUS: u32 = 0x2100;
        const HIGH: u32 = 0x3000;

        assert!(require_compatible_integrity(MEDIUM, MEDIUM).is_ok());
        assert!(require_compatible_integrity(HIGH, MEDIUM).is_ok());
        let error = require_compatible_integrity(MEDIUM, MEDIUM_PLUS).unwrap_err();
        assert!(error.contains("完整性级别高于管理器"));
    }

    #[test]
    fn queries_the_current_process_and_fails_closed_for_an_invalid_handle() {
        assert!(check(unsafe { GetCurrentProcess() }).is_ok());
        let error = check(HANDLE::default()).unwrap_err();
        assert!(error.contains("无法确认游戏进程的 Windows 完整性级别"));
    }
}
