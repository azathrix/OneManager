//! 后台定向窗口消息输入：不切换前台、不移动真实光标，只向目标窗口投递消息。

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use super::{keymap::is_extended, uipi, InputBackend, MouseButton};
use crate::{
    error::{EngineError, EngineResult},
    geometry::NormPoint,
    target::{ensure_dpi_aware, WindowTarget},
};
use windows::Win32::{
    Foundation::{ERROR_ACCESS_DENIED, HWND, LPARAM, POINT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    UI::{
        Input::KeyboardAndMouse::{MapVirtualKeyW, MAPVK_VK_TO_VSC},
        WindowsAndMessaging::{
            GetCursorPos, GetForegroundWindow, IsWindow, PostMessageW, SetCursorPos, WA_ACTIVE,
            WM_ACTIVATE, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
            WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN,
            WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
        },
    },
};

const _: () = ();

struct CursorSnapGuard {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Drop for CursorSnapGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[derive(Default)]
pub struct WindowMessageInput {
    /// 记录最近一次投递过 WM_ACTIVATE(WA_ACTIVE) 的 `(目标 hwnd, 当时前台 hwnd)`，
    /// 仅在目标或前台切换时按需补发（1:1 参考 OK-WW PostMessageInteraction.try_activate），避免高频重复发送重置游戏输入状态。
    activated_pair: Mutex<(isize, isize)>,
    /// 是否启用后台防抢光标守卫（默认关闭，由插件按需通过 `om.window.set_cursor_guard(true)` 开启）。
    cursor_guard_enabled: AtomicBool,
    /// 后台防抢鼠标守卫：
    /// 部分 3D 引擎窗口在后台收到激活/点击消息后会自行调用 SetCursorPos 将光标拉到窗口中心，
    /// 若目标窗口不在前台且光标被突然拉向目标中心，立即恢复到用户原位置。
    cursor_guard: Mutex<Option<(isize, CursorSnapGuard)>>,
}

impl WindowMessageInput {
    pub fn new() -> Self {
        Self::default()
    }

    fn ensure_cursor_guard(&self, hwnd: HWND, (w, h): (u32, u32)) {
        if !self.cursor_guard_enabled.load(Ordering::Acquire) {
            return;
        }
        // 仅针对正常客户端尺寸启用，跳过小型测试窗口。
        if w < 640 || h < 360 {
            return;
        }
        let target_raw = hwnd.0 as isize;
        let mut guard = self
            .cursor_guard
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some((existing_hwnd, _)) = guard.as_ref() {
            if *existing_hwnd == target_raw {
                return;
            }
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let cx_rel = (w / 2) as i32;
        let cy_rel = (h / 2) as i32;
        let handle = thread::spawn(move || {
            let hwnd = HWND(target_raw as *mut _);
            let mut prev: Option<POINT> = None;
            while !stop_bg.load(Ordering::Acquire) {
                if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
                    break;
                }
                let mut cur = POINT::default();
                if unsafe { GetCursorPos(&mut cur) }.is_ok() {
                    let fg = unsafe { GetForegroundWindow() }.0 as isize;
                    if fg != target_raw {
                        if let Some(p) = prev {
                            let mut center = POINT { x: cx_rel, y: cy_rel };
                            if unsafe { ClientToScreen(hwnd, &mut center) }.as_bool() {
                                let d_center_sq =
                                    ((cur.x - center.x) as i64).pow(2) + ((cur.y - center.y) as i64).pow(2);
                                let d_jump_sq =
                                    ((cur.x - p.x) as i64).pow(2) + ((cur.y - p.y) as i64).pow(2);
                                if d_center_sq < 60 * 60 && d_jump_sq > 180 * 180 {
                                    let _ = unsafe { SetCursorPos(p.x, p.y) };
                                    thread::sleep(Duration::from_millis(8));
                                    continue;
                                }
                            }
                        }
                    }
                    prev = Some(cur);
                }
                thread::sleep(Duration::from_millis(4));
            }
        });
        *guard = Some((
            target_raw,
            CursorSnapGuard {
                stop,
                handle: Some(handle),
            },
        ));
    }

    fn ensure_activated(&self, target: &WindowTarget, hwnd: HWND) -> EngineResult<()> {
        if let Ok(size) = target.client_size() {
            self.ensure_cursor_guard(hwnd, size);
        }
        let fg = unsafe { GetForegroundWindow() }.0 as isize;
        let target_raw = hwnd.0 as isize;
        let mut guard = self
            .activated_pair
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if fg == target_raw {
            *guard = (0, 0);
            return Ok(());
        }
        if *guard != (target_raw, fg) {
            post(hwnd, WM_ACTIVATE, WPARAM(WA_ACTIVE as usize), LPARAM(0))?;
            *guard = (target_raw, fg);
        }
        Ok(())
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
        self.ensure_activated(target, hwnd)?;
        post(hwnd, WM_MOUSEMOVE, WPARAM(0), client_lparam(point, target.client_size()?))
    }

    fn mouse_button(
        &self,
        target: &WindowTarget,
        point: NormPoint,
        button: MouseButton,
        down: bool,
    ) -> EngineResult<()> {
        let hwnd = hwnd_of(target)?;
        let (down_msg, up_msg, down_wparam, up_wparam) = match button {
            MouseButton::Left => (WM_LBUTTONDOWN, WM_LBUTTONUP, 0x0001usize, 0usize),
            MouseButton::Right => (WM_RBUTTONDOWN, WM_RBUTTONUP, 0x0002usize, 0usize),
            MouseButton::Middle => (WM_MBUTTONDOWN, WM_MBUTTONUP, 0x0010usize, 0usize),
            MouseButton::XButton1 => (
                WM_XBUTTONDOWN,
                WM_XBUTTONUP,
                (0x0001usize << 16) | 0x0020usize,
                0x0001usize << 16,
            ),
            MouseButton::XButton2 => (
                WM_XBUTTONDOWN,
                WM_XBUTTONUP,
                (0x0002usize << 16) | 0x0040usize,
                0x0002usize << 16,
            ),
        };
        let lparam = client_lparam(point, target.client_size()?);
        if down {
            self.ensure_activated(target, hwnd)?;
            post(hwnd, WM_MOUSEMOVE, WPARAM(0), lparam)?;
            post(hwnd, down_msg, WPARAM(down_wparam), lparam)
        } else {
            post(hwnd, up_msg, WPARAM(up_wparam), lparam)
        }
    }

    fn mouse_wheel(&self, target: &WindowTarget, point: NormPoint, detents: i16) -> EngineResult<()> {
        let hwnd = hwnd_of(target)?;
        ensure_dpi_aware();
        self.ensure_activated(target, hwnd)?;
        let size = target.client_size()?;
        post(hwnd, WM_MOUSEMOVE, WPARAM(0), client_lparam(point, size))?;
        let (x, y) = point.to_pixel(size.0, size.1);
        let mut screen = POINT { x, y };
        if !unsafe { ClientToScreen(hwnd, &mut screen) }.as_bool() {
            return Err(EngineError::window_lost("无法确认滚动位置"));
        }
        let (delta, location) = wheel_params(screen, detents)?;
        post(hwnd, WM_MOUSEWHEEL, delta, location)
    }

    fn key_event(&self, target: &WindowTarget, vk: u16, down: bool) -> EngineResult<()> {
        let hwnd = hwnd_of(target)?;
        let scan = unsafe { MapVirtualKeyW(vk.into(), MAPVK_VK_TO_VSC) };
        if !(1..=255).contains(&scan) {
            return Err(EngineError::validation(format!("按键 {vk:#04x} 不受支持")));
        }
        if down {
            self.ensure_activated(target, hwnd)?;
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

    fn input_text(&self, target: &WindowTarget, text: &str) -> EngineResult<()> {
        let hwnd = hwnd_of(target)?;
        if text.is_empty() {
            return Ok(());
        }
        self.ensure_activated(target, hwnd)?;
        for unit in text.encode_utf16() {
            post(hwnd, WM_CHAR, WPARAM(unit as usize), LPARAM(1))?;
        }
        Ok(())
    }

    fn set_cursor_guard(&self, enabled: bool) {
        self.cursor_guard_enabled.store(enabled, Ordering::Release);
        if !enabled {
            let mut guard = self.cursor_guard.lock().unwrap_or_else(|e| e.into_inner());
            *guard = None;
        }
    }

    fn cursor_guard_enabled(&self) -> bool {
        self.cursor_guard_enabled.load(Ordering::Acquire)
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
