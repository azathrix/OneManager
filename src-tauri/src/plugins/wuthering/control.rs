use super::{GameWindow, Job, Line, Point};
use windows::Win32::{
    Foundation::{
        GetLastError, SetLastError, ERROR_ACCESS_DENIED, ERROR_SUCCESS, HWND, LPARAM, WPARAM,
    },
    UI::{
        Input::KeyboardAndMouse::{MapVirtualKeyW, MAPVK_VK_TO_VSC},
        WindowsAndMessaging::{
            PostMessageW, SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, SMTO_BLOCK,
            SMTO_ERRORONEXIT, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
        },
    },
};

pub(super) trait Control {
    fn read(&self, score: bool) -> Result<Vec<Line>, String>;
    fn wait(&self, ms: u64) -> Result<(), String>;
    fn key(&self, key: u16) -> Result<(), String>;
    fn click(&self, point: Point) -> Result<(), String>;
    fn move_to(&self, point: Point) -> Result<(), String>;
    fn progress(&self, msg: &str);
    fn daily(&self) -> Result<(Vec<Line>, [bool; 5]), String> {
        Ok((self.read(true)?, [false; 5]))
    }
}

pub(super) struct Session<'a>(pub &'a Job, pub &'a GameWindow);

fn coords((x, y): Point, (width, height): (i32, i32)) -> Result<LPARAM, String> {
    if !(0.0..1.0).contains(&x) || !(0.0..1.0).contains(&y) {
        return Err("操作坐标超出游戏客户区".into());
    }
    let px = (width as f32 * x) as i32;
    let py = (height as f32 * y) as i32;
    Ok(LPARAM(((py << 16) | px) as isize))
}

fn denied(code: u32) -> String {
    if code == ERROR_ACCESS_DENIED.0 {
        "Windows 拒绝向鸣潮发送输入。请检查管理器与游戏的权限级别是否一致。未切换前台。".into()
    } else {
        format!("窗口输入超时或被拒绝（Windows {code}），请核对游戏状态。")
    }
}

impl Session<'_> {
    fn target(&self) -> Result<HWND, String> {
        self.0.check()?;
        self.1.check()?;
        let hwnd = HWND(self.1.hwnd() as *mut _);
        if hwnd.0.is_null() || hwnd == HWND_BROADCAST {
            return Err("无效窗口".into());
        }
        Ok(hwnd)
    }
    fn mouse(&self, point: Point, click: bool) -> Result<(), String> {
        let hwnd = self.target()?;
        let point = coords(point, self.1.client_size()?)?;
        let send = |message, buttons| {
            let result = unsafe {
                SetLastError(ERROR_SUCCESS);
                SendMessageTimeoutW(
                    hwnd,
                    message,
                    WPARAM(buttons),
                    point,
                    SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                    500,
                    None,
                )
            };
            if result.0 == 0 {
                return Err(denied(unsafe { GetLastError() }.0));
            }
            Ok(())
        };
        if !click {
            return send(WM_MOUSEMOVE, 0);
        }
        send(WM_LBUTTONDOWN, 1)?;
        // Once pressed, release even if cancellation came in. Never release on a reused HWND.
        self.1.check_owner()?;
        send(WM_LBUTTONUP, 0)?;
        self.0.check()
    }
}

impl Control for Session<'_> {
    fn read(&self, score: bool) -> Result<Vec<Line>, String> {
        self.0.read(self.1, score)
    }
    fn daily(&self) -> Result<(Vec<Line>, [bool; 5]), String> {
        self.0.check()?;
        self.1.check()?;
        let result = crate::vision::read_frame(
            self.1.hwnd(),
            Some(super::score_region()),
            super::daily::checks,
        )?;
        self.0.check()?;
        self.1.check()?;
        Ok(result)
    }
    fn wait(&self, ms: u64) -> Result<(), String> {
        self.0.wait(ms)
    }
    fn progress(&self, msg: &str) {
        let _ = self.0.messages.send(msg.to_owned());
    }
    fn key(&self, key: u16) -> Result<(), String> {
        let hwnd = self.target()?;
        let scan = unsafe { MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC) };
        if !(1..=255).contains(&scan) {
            return Err("按键不受支持".into());
        }
        let down = (scan << 16) | 1;
        let post = |message, param: u32| {
            unsafe {
                PostMessageW(
                    Some(hwnd),
                    message,
                    WPARAM(key.into()),
                    LPARAM(param as isize),
                )
            }
            .map_err(|e| denied(e.code().0 as u32 & 0xffff))
        };
        post(WM_KEYDOWN, down)?;
        self.1.check_owner()?;
        post(WM_KEYUP, down | 0xc0000000)?;
        self.0.check()
    }
    fn click(&self, point: Point) -> Result<(), String> {
        self.mouse(point, true)
    }
    fn move_to(&self, point: Point) -> Result<(), String> {
        self.mouse(point, false)
    }
}

#[test]
fn coordinates_are_normalized_and_local() {
    assert_eq!(
        coords((0.5, 0.25), (1920, 1080)).unwrap().0,
        (270 << 16) | 960
    );
    for v in [-0.1, 1.0, f32::NAN, f32::INFINITY] {
        assert!(coords((v, 0.2), (1920, 1080)).is_err())
    }
}
