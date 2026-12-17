use crate::{
    game_window::GameWindow,
    scheduler::{Progress, StepStatus},
    vision::{read_window, Line, TextRegion},
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
type Point = (f32, f32);
use windows::Win32::{
    Foundation::{
        GetLastError, SetLastError, ERROR_ACCESS_DENIED, ERROR_SUCCESS, HWND, LPARAM, POINT, WPARAM,
    },
    Graphics::Gdi::ClientToScreen,
    UI::{
        HiDpi::{GetWindowDpiAwarenessContext, SetThreadDpiAwarenessContext},
        Input::KeyboardAndMouse::{MapVirtualKeyW, MAPVK_VK_TO_VSC},
        WindowsAndMessaging::{
            PostMessageW, SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, SMTO_BLOCK,
            SMTO_ERRORONEXIT, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
            WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
        },
    },
};

pub(super) struct Job {
    pub(super) cancelled: Arc<AtomicBool>,
    pub(super) messages: Sender<Progress>,
}
impl Job {
    pub(super) fn progress(&self, message: &str) {
        let _ = self.messages.send(Progress::Message(message.to_owned()));
    }

    pub(super) fn step_progress(&self, id: &str, status: StepStatus, message: &str) {
        let _ = self.messages.send(Progress::Step {
            id: id.to_owned(),
            status,
            message: message.to_owned(),
        });
    }

    pub(super) fn check(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err("任务已取消".into());
        }
        Ok(())
    }
    pub(super) fn wait(&self, ms: u64) -> Result<(), String> {
        let mut left = ms;
        while left > 0 {
            self.check()?;
            let step = left.min(100);
            thread::sleep(Duration::from_millis(step));
            left -= step;
        }
        self.check()
    }
    pub(super) fn read(
        &self,
        w: &GameWindow,
        detail: Option<TextRegion>,
    ) -> Result<Vec<Line>, String> {
        self.check()?;
        w.check()?;
        let lines = read_window(w.hwnd(), detail)?;
        self.check()?;
        w.check()?;
        Ok(lines)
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

fn wheel_params(screen: POINT, detents: i16) -> Result<(WPARAM, LPARAM), String> {
    let x = i16::try_from(screen.x).map_err(|_| "滚动位置超出屏幕坐标范围")?;
    let y = i16::try_from(screen.y).map_err(|_| "滚动位置超出屏幕坐标范围")?;
    let delta = detents
        .checked_mul(120)
        .filter(|d| *d != 0)
        .ok_or("无效滚动幅度")?;
    Ok((
        WPARAM((delta as u16 as usize) << 16),
        LPARAM(((y as u16 as u32) << 16 | x as u16 as u32) as isize),
    ))
}

fn denied(code: u32) -> String {
    if code == ERROR_ACCESS_DENIED.0 {
        "Windows 拒绝向游戏发送输入。请检查管理器与游戏的权限级别是否一致。未切换前台。".into()
    } else {
        format!("窗口输入超时或被拒绝（Windows {code}），请核对游戏状态。")
    }
}

struct ButtonRelease<F: FnOnce() -> Result<(), String>>(Option<F>);

impl<F: FnOnce() -> Result<(), String>> ButtonRelease<F> {
    fn finish(&mut self) -> Result<(), String> {
        self.0.take().map_or(Ok(()), |release| release())
    }
}

impl<F: FnOnce() -> Result<(), String>> Drop for ButtonRelease<F> {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

fn hold_with_release(
    press: impl FnOnce() -> Result<(), String>,
    hold: impl FnOnce() -> Result<(), String>,
    release: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let mut release = ButtonRelease(Some(release));
    let result = press().and_then(|()| hold());
    match (result, release.finish()) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(reason), Ok(())) => Err(reason),
        (Ok(()), Err(release)) => Err(format!("未能释放游戏窗口按键。{release}")),
        (Err(reason), Err(release)) => Err(format!("{reason} 未能释放游戏窗口按键。{release}")),
    }
}

impl Session<'_> {
    pub(super) fn target(&self) -> Result<HWND, String> {
        self.0.check()?;
        self.1.check_input_access()?;
        let hwnd = HWND(self.1.hwnd() as *mut _);
        if hwnd.0.is_null() || hwnd == HWND_BROADCAST {
            return Err("无效窗口".into());
        }
        Ok(hwnd)
    }
    pub(super) fn mouse(&self, point: Point, click: bool) -> Result<(), String> {
        self.mouse_button(point, click.then_some((WM_LBUTTONDOWN, WM_LBUTTONUP, 1)))
    }
    pub(super) fn lock_target(&self) -> Result<(), String> {
        self.mouse_button((0.5, 0.5), Some((WM_MBUTTONDOWN, WM_MBUTTONUP, 0x10)))
    }
    fn mouse_button(&self, point: Point, button: Option<(u32, u32, usize)>) -> Result<(), String> {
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
        let Some((down, up, mask)) = button else {
            return send(WM_MOUSEMOVE, 0);
        };
        send(down, mask)?;
        // Once pressed, release even if cancellation came in. Never release on a reused HWND.
        self.1.check_owner()?;
        send(up, 0)?;
        self.0.check()
    }

    pub(super) fn hold_mouse(
        &self,
        point: Point,
        duration: Duration,
        mut inspect: impl FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
        let release_at = Instant::now() + duration;
        let hwnd = self.target()?;
        let point = coords(point, self.1.client_size()?)?;
        self.1.check_owner()?;
        self.0.check()?;
        if Instant::now() >= release_at {
            return Err("重击按下前已超过预定释放时间。".into());
        }
        let post = |message, buttons| {
            unsafe { PostMessageW(Some(hwnd), message, WPARAM(buttons), point) }
                .map_err(|error| denied(error.code().0 as u32 & 0xffff))
        };
        hold_with_release(
            || post(WM_LBUTTONDOWN, 1),
            || loop {
                self.0.check()?;
                self.1.check()?;
                if Instant::now() >= release_at {
                    return Ok(());
                }
                inspect()?;
                thread::sleep(
                    release_at
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(25)),
                );
            },
            || {
                // Queue the release even if the original window is hung or no longer interactive.
                self.1.check_owner()?;
                post(WM_LBUTTONUP, 0)
            },
        )?;
        self.0.check()
    }
}

impl Session<'_> {
    pub(super) fn send_key(&self, key: u16) -> Result<(), String> {
        self.post_key(key, None, || Ok(()))
    }
    pub(super) fn walk_forward_until(&self, release_at: Instant) -> Result<(), String> {
        self.post_key(b'W'.into(), Some(release_at), || Ok(()))
    }
    pub(super) fn hold_ability_until(
        &self,
        logical: u16,
        key: u16,
        until: Instant,
        inspect: impl FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
        if !matches!(logical, 69 | 82)
            || !(65..=90).contains(&key)
            || until.saturating_duration_since(Instant::now())
                > Duration::from_secs(if logical == 82 { 8 } else { 5 })
        {
            return Err("长按技能或持续时间无效。".into());
        }
        self.post_key(key, Some(until), inspect)
    }
    fn post_key(
        &self,
        key: u16,
        release_at: Option<Instant>,
        mut inspect: impl FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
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
        let release = || {
            self.1.check_owner()?;
            post(WM_KEYUP, down | 0xc0000000)
        };
        if let Some(end) = release_at {
            self.0.check()?;
            self.1.check_owner()?;
            if Instant::now() >= end {
                return Err("按键前已超时。".into());
            }
            hold_with_release(
                || post(WM_KEYDOWN, down),
                || {
                    while Instant::now() < end {
                        self.0.check()?;
                        self.1.check()?;
                        inspect()?;
                        thread::sleep(
                            end.saturating_duration_since(Instant::now())
                                .min(Duration::from_millis(25)),
                        );
                    }
                    Ok(())
                },
                release,
            )?;
        } else {
            post(WM_KEYDOWN, down)?;
            release()?;
        }
        self.0.check()
    }
    pub(super) fn wheel(&self, point: Point, detents: i16) -> Result<(), String> {
        let hwnd = self.target()?;
        let client = coords(point, self.1.client_size()?)?.0;
        let mut screen = POINT {
            x: (client & 0xffff) as i32,
            y: (client >> 16) as i32,
        };
        // WM_MOUSEWHEEL 使用屏幕坐标，保留负坐标以支持左侧副屏。
        let previous = unsafe { SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd)) };
        if previous.0.is_null() {
            return Err("无法确定窗口 DPI。".into());
        }
        let converted = unsafe { ClientToScreen(hwnd, &mut screen) };
        unsafe { SetThreadDpiAwarenessContext(previous) };
        if !converted.as_bool() {
            return Err("无法确认滚动位置。".into());
        }
        let (delta, location) = wheel_params(screen, detents)?;
        self.1.check_owner()?;
        self.0.check()?;
        let ok = unsafe {
            SetLastError(ERROR_SUCCESS);
            SendMessageTimeoutW(
                hwnd,
                WM_MOUSEWHEEL,
                delta,
                location,
                SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                500,
                None,
            )
        };
        if ok.0 == 0 {
            return Err(denied(unsafe { GetLastError() }.0));
        }
        self.0.check()
    }
}

#[test]
fn wheel_preserves_signed_screen_coordinates_and_direction() {
    let (delta, position) = wheel_params(POINT { x: -33, y: 318 }, -1).unwrap();
    assert_eq!((delta.0 >> 16) as i16, -120);
    assert_eq!(position.0 as i16, -33);
    assert_eq!((position.0 >> 16) as i16, 318);
    assert!(wheel_params(POINT { x: 40000, y: 0 }, 1).is_err());
    assert!(wheel_params(POINT::default(), i16::MAX).is_err());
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

#[test]
fn left_button_release_runs_once_on_success_timeout_or_cancellation() {
    use std::cell::RefCell;

    for result in [Ok(()), Err("任务已取消".into()), Err("画面超时".into())] {
        let calls = RefCell::new(Vec::new());
        let outcome = hold_with_release(
            || {
                calls.borrow_mut().push("按下");
                Ok(())
            },
            || {
                calls.borrow_mut().push("保持");
                result.clone()
            },
            || {
                calls.borrow_mut().push("释放");
                Ok(())
            },
        );
        assert_eq!(outcome, result);
        assert_eq!(*calls.borrow(), ["按下", "保持", "释放"]);
    }

    let changed = hold_with_release(
        || Ok(()),
        || Err("窗口身份变更".into()),
        || Err("禁止向替换窗口发送输入".into()),
    )
    .unwrap_err();
    assert!(changed.contains("窗口身份变更") && changed.contains("未能释放"));
}
