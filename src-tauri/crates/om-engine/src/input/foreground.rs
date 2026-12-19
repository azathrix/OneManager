//! 前台 SendInput 输入：只在目标窗口已经位于前台时发送，绝不主动抢占焦点。
//! 适用于不接受后台消息的客户端；用户切走窗口时立即以 input_denied 停止。

use super::{keymap::is_extended, uipi, InputBackend, MouseButton};
use crate::{
    error::{EngineError, EngineResult},
    geometry::NormPoint,
    target::{ensure_dpi_aware, WindowTarget},
};
use std::mem::size_of;
use windows::Win32::{
    Foundation::POINT,
    Graphics::Gdi::ClientToScreen,
    UI::{
        Input::KeyboardAndMouse::{
            MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
            KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE,
            KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
            MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
            MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
            MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, MOUSE_EVENT_FLAGS,
        },
        WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
        },
    },
};

#[derive(Default)]
pub struct ForegroundSendInput;

impl ForegroundSendInput {
    pub fn new() -> Self {
        Self
    }
}

fn require_foreground(target: &WindowTarget) -> EngineResult<()> {
    target.check()?;
    if target.hwnd().is_none() {
        return Err(EngineError::validation("前台输入需要真实窗口"));
    }
    if !target.is_foreground() {
        return Err(EngineError::input_denied(
            "目标窗口不在前台，前台输入已停止（不会自动切换窗口）",
        ));
    }
    Ok(())
}

fn send(inputs: &[INPUT]) -> EngineResult<()> {
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        return Err(EngineError::input_denied("SendInput 被系统拒绝或拦截"));
    }
    Ok(())
}

/// 客户区归一化坐标 → 虚拟桌面 0–65535 绝对坐标。
fn absolute(target: &WindowTarget, point: NormPoint) -> EngineResult<(i32, i32)> {
    ensure_dpi_aware();
    let (w, h) = target.client_size()?;
    let (x, y) = point.to_pixel(w, h);
    let mut screen = POINT { x, y };
    let hwnd = target.hwnd().expect("已校验真实窗口");
    if !unsafe { ClientToScreen(hwnd, &mut screen) }.as_bool() {
        return Err(EngineError::window_lost("无法换算目标窗口坐标"));
    }
    let (vx, vy, vw, vh) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
            GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
        )
    };
    let ax = ((screen.x - vx) as i64 * 65535 / (vw - 1).max(1) as i64) as i32;
    let ay = ((screen.y - vy) as i64 * 65535 / (vh - 1).max(1) as i64) as i32;
    Ok((ax, ay))
}

fn mouse(dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

impl InputBackend for ForegroundSendInput {
    fn id(&self) -> &'static str {
        "foreground_send_input"
    }

    fn preflight(&self, target: &WindowTarget) -> EngineResult<()> {
        require_foreground(target)?;
        uipi::check_pid(target.pid().unwrap_or_default())
    }

    fn mouse_move(&self, target: &WindowTarget, point: NormPoint) -> EngineResult<()> {
        require_foreground(target)?;
        let (x, y) = absolute(target, point)?;
        send(&[mouse(
            x,
            y,
            0,
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
        )])
    }

    fn mouse_button(
        &self,
        target: &WindowTarget,
        point: NormPoint,
        button: MouseButton,
        down: bool,
    ) -> EngineResult<()> {
        // 抬起时不再要求前台：窗口失焦后仍需释放按键，系统会把抬起交给当前焦点。
        if down {
            require_foreground(target)?;
        } else {
            target.check()?;
        }
        let (flag, data) = match (button, down) {
            (MouseButton::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
            (MouseButton::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
            (MouseButton::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
            (MouseButton::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
            (MouseButton::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
            (MouseButton::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
            (MouseButton::XButton1, true) => (MOUSEEVENTF_XDOWN, 1),
            (MouseButton::XButton1, false) => (MOUSEEVENTF_XUP, 1),
            (MouseButton::XButton2, true) => (MOUSEEVENTF_XDOWN, 2),
            (MouseButton::XButton2, false) => (MOUSEEVENTF_XUP, 2),
        };
        if down {
            let (x, y) = absolute(target, point)?;
            send(&[
                mouse(x, y, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK),
                mouse(0, 0, data, flag),
            ])
        } else {
            send(&[mouse(0, 0, data, flag)])
        }
    }

    fn mouse_wheel(&self, target: &WindowTarget, point: NormPoint, detents: i16) -> EngineResult<()> {
        require_foreground(target)?;
        let delta = (detents as i32) * 120;
        if delta == 0 {
            return Err(EngineError::validation("无效滚动幅度"));
        }
        let (x, y) = absolute(target, point)?;
        send(&[
            mouse(x, y, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK),
            mouse(0, 0, delta, MOUSEEVENTF_WHEEL),
        ])
    }

    fn key_event(&self, target: &WindowTarget, vk: u16, down: bool) -> EngineResult<()> {
        if down {
            require_foreground(target)?;
        } else {
            target.check()?;
        }
        let scan = unsafe { MapVirtualKeyW(vk.into(), MAPVK_VK_TO_VSC) };
        if !(1..=255).contains(&scan) {
            return Err(EngineError::validation(format!("按键 {vk:#04x} 不受支持")));
        }
        let mut flags = KEYEVENTF_SCANCODE;
        if is_extended(vk) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        send(&[INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: Default::default(),
                    wScan: scan as u16,
                    dwFlags: KEYBD_EVENT_FLAGS(flags.0),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }])
    }

    fn input_text(&self, target: &WindowTarget, text: &str) -> EngineResult<()> {
        require_foreground(target)?;
        if text.is_empty() {
            return Ok(());
        }
        let mut inputs = Vec::with_capacity(text.encode_utf16().count() * 2);
        for unit in text.encode_utf16() {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: Default::default(),
                        wScan: unit,
                        dwFlags: KEYEVENTF_UNICODE,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: Default::default(),
                        wScan: unit,
                        dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
        send(&inputs)
    }
}
