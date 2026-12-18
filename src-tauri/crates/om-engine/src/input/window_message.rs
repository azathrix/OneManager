//! 后台定向窗口消息输入：不切换前台、不移动真实光标，只向目标窗口投递消息。

use super::{keymap::is_extended, uipi, InputBackend, MouseButton};
use crate::{
    error::{EngineError, EngineResult},
    geometry::NormPoint,
    target::{ensure_dpi_aware, WindowTarget},
};
use windows::Win32::{
    Foundation::{GetLastError, SetLastError, ERROR_ACCESS_DENIED, ERROR_SUCCESS, HWND, LPARAM, POINT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    UI::{
        Input::KeyboardAndMouse::{MapVirtualKeyW, MAPVK_VK_TO_VSC},
        WindowsAndMessaging::{
            PostMessageW, SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SMTO_ERRORONEXIT,
            WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
            WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
        },
    },
};

const SEND_TIMEOUT_MS: u32 = 500;

#[derive(Default)]
pub struct WindowMessageInput;

impl WindowMessageInput {
    pub fn new() -> Self {
        Self
    }
}

fn denied(code: u32) -> EngineError {
    if code == ERROR_ACCESS_DENIED.0 {
        EngineError::input_denied("Windows 拒绝向目标窗口发送输入，请检查两个进程的权限级别是否一致")
    } else {
        EngineError::input_denied(format!("窗口输入超时或被拒绝（Windows {code}）"))
    }
}

/// 客户区像素坐标打包为鼠标消息的 lParam（低 16 位 x，高 16 位 y）。
pub(crate) fn client_lparam(point: NormPoint, (w, h): (u32, u32)) -> LPARAM {
    let (x, y) = point.to_pixel(w, h);
    LPARAM((((y as u32 & 0xffff) << 16) | (x as u32 & 0xffff)) as isize)
}

/// WM_MOUSEWHEEL 使用屏幕坐标，保留负值以支持左侧或上方副屏。
pub(crate) fn wheel_params(screen: POINT, detents: i16) -> EngineResult<(WPARAM, LPARAM)> {
    let x = i16::try_from(screen.x).map_err(|_| EngineError::validation("滚动位置超出屏幕坐标范围"))?;
    let y = i16::try_from(screen.y).map_err(|_| EngineError::validation("滚动位置超出屏幕坐标范围"))?;
    let delta = detents
        .checked_mul(120)
        .filter(|d| *d != 0)
        .ok_or_else(|| EngineError::validation("无效滚动幅度"))?;
    Ok((
        WPARAM((delta as u16 as usize) << 16),
        LPARAM((((y as u16 as u32) << 16) | x as u16 as u32) as isize),
    ))
}

fn hwnd_of(target: &WindowTarget) -> EngineResult<HWND> {
    target.check()?;
    target
        .hwnd()
        .ok_or_else(|| EngineError::validation("窗口消息输入需要真实窗口"))
}

fn send(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> EngineResult<()> {
    let result = unsafe {
        SetLastError(ERROR_SUCCESS);
        SendMessageTimeoutW(
            hwnd,
            message,
            wparam,
            lparam,
            SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
            SEND_TIMEOUT_MS,
            None,
        )
    };
    if result.0 == 0 {
        return Err(denied(unsafe { GetLastError() }.0));
    }
    Ok(())
}

fn post(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> EngineResult<()> {
    unsafe { PostMessageW(Some(hwnd), message, wparam, lparam) }
        .map_err(|error| denied(error.code().0 as u32 & 0xffff))
}

/// 键盘消息的 lParam：重复次数 1、扫描码、扩展键标志，抬起时置前态与转换位。
pub(crate) fn key_lparam(scan: u32, extended: bool, down: bool) -> LPARAM {
    let mut value = (scan << 16) | 1;
    if extended {
        value |= 1 << 24;
    }
    if !down {
        value |= 0xC000_0000;
    }
    LPARAM(value as isize)
}

impl InputBackend for WindowMessageInput {
    fn id(&self) -> &'static str {
        "window_message"
    }

    fn preflight(&self, target: &WindowTarget) -> EngineResult<()> {
        hwnd_of(target)?;
        uipi::check_pid(target.pid().unwrap_or_default())
    }

    fn mouse_move(&self, target: &WindowTarget, point: NormPoint) -> EngineResult<()> {
        let hwnd = hwnd_of(target)?;
        send(hwnd, WM_MOUSEMOVE, WPARAM(0), client_lparam(point, target.client_size()?))
    }

    fn mouse_button(
        &self,
        target: &WindowTarget,
        point: NormPoint,
        button: MouseButton,
        down: bool,
    ) -> EngineResult<()> {
        let hwnd = hwnd_of(target)?;
        let (down_msg, up_msg, mask) = match button {
            MouseButton::Left => (WM_LBUTTONDOWN, WM_LBUTTONUP, 0x0001),
            MouseButton::Right => (WM_RBUTTONDOWN, WM_RBUTTONUP, 0x0002),
            MouseButton::Middle => (WM_MBUTTONDOWN, WM_MBUTTONUP, 0x0010),
        };
        let lparam = client_lparam(point, target.client_size()?);
        if down {
            send(hwnd, down_msg, WPARAM(mask), lparam)
        } else {
            // 抬起用投递而非同步发送：即使目标窗口暂时无响应也能入队，避免按键卡住。
            post(hwnd, up_msg, WPARAM(0), lparam)
        }
    }

    fn mouse_wheel(&self, target: &WindowTarget, point: NormPoint, detents: i16) -> EngineResult<()> {
        let hwnd = hwnd_of(target)?;
        ensure_dpi_aware();
        let (x, y) = point.to_pixel(target.client_size()?.0, target.client_size()?.1);
        let mut screen = POINT { x, y };
        if !unsafe { ClientToScreen(hwnd, &mut screen) }.as_bool() {
            return Err(EngineError::window_lost("无法确认滚动位置"));
        }
        let (delta, location) = wheel_params(screen, detents)?;
        send(hwnd, WM_MOUSEWHEEL, delta, location)
    }

    fn key_event(&self, target: &WindowTarget, vk: u16, down: bool) -> EngineResult<()> {
        let hwnd = hwnd_of(target)?;
        let scan = unsafe { MapVirtualKeyW(vk.into(), MAPVK_VK_TO_VSC) };
        if !(1..=255).contains(&scan) {
            return Err(EngineError::validation(format!("按键 {vk:#04x} 不受支持")));
        }
        // Alt 键族需要使用系统键消息，否则目标窗口不会把它识别为 Alt。
        let is_alt = matches!(vk, 0x12 | 0xA4 | 0xA5);
        let message = match (down, is_alt) {
            (true, false) => WM_KEYDOWN,
            (false, false) => WM_KEYUP,
            (true, true) => WM_SYSKEYDOWN,
            (false, true) => WM_SYSKEYUP,
        };
        post(hwnd, message, WPARAM(vk.into()), key_lparam(scan, is_extended(vk), down))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_preserves_signed_screen_coordinates_and_direction() {
        let (delta, position) = wheel_params(POINT { x: -33, y: 318 }, -1).unwrap();
        assert_eq!((delta.0 >> 16) as i16, -120);
        assert_eq!(position.0 as i16, -33);
        assert_eq!((position.0 >> 16) as i16, 318);
        assert!(wheel_params(POINT { x: 40000, y: 0 }, 1).is_err());
        assert!(wheel_params(POINT::default(), i16::MAX).is_err());
        assert!(wheel_params(POINT::default(), 0).is_err());
    }

    #[test]
    fn mouse_lparam_uses_client_pixels() {
        let lp = client_lparam(NormPoint::new(0.5, 0.25).unwrap(), (1920, 1080));
        assert_eq!(lp.0, (270 << 16) | 960);
    }

    #[test]
    fn key_lparam_marks_release_and_extended() {
        assert_eq!(key_lparam(0x12, false, true).0, (0x12 << 16) | 1);
        assert_eq!(
            key_lparam(0x48, true, false).0 as u32,
            (0x48 << 16) | 1 | (1 << 24) | 0xC000_0000
        );
    }
}
