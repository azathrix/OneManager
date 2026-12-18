use crate::error::{EngineError, EngineResult};
use windows::Win32::{
    Foundation::{HWND, RECT},
    UI::{
        HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
        WindowsAndMessaging::{
            GetClientRect, GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW,
            GetWindowThreadProcessId, IsWindow, HWND_BROADCAST,
        },
    },
};

/// 任务操作的目标窗口。Win32 目标以 (HWND, 进程 ID, 线程 ID) 标识，
/// 句柄被系统复用给其他进程时，所有采集与输入都会拒绝执行。
#[derive(Clone, Debug, PartialEq)]
pub enum WindowTarget {
    /// 虚拟客户区，仅配合虚拟采集与虚拟输入使用，不触碰任何真实窗口。
    Virtual { width: u32, height: u32 },
    Win32 {
        hwnd: isize,
        pid: u32,
        thread_id: u32,
        width: u32,
        height: u32,
        title: String,
    },
}

/// 让当前线程按物理像素读取窗口坐标，与 WGC、DWM 以及消息坐标保持一致。
pub fn ensure_dpi_aware() {
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub(crate) fn read_window_title(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if copied <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..copied as usize])
}

impl WindowTarget {
    pub fn virtual_client(width: u32, height: u32) -> Self {
        Self::Virtual {
            width: width.max(1),
            height: height.max(1),
        }
    }

    /// 绑定一个真实窗口；`pid` 为宿主确认的游戏进程 ID。
    pub fn win32(hwnd: isize, pid: u32) -> EngineResult<Self> {
        let handle = HWND(hwnd as *mut _);
        if handle.0.is_null() || handle == HWND_BROADCAST {
            return Err(EngineError::window_lost("目标窗口句柄无效"));
        }
        let mut owner = 0;
        let thread_id = unsafe { GetWindowThreadProcessId(handle, Some(&mut owner)) };
        if thread_id == 0 || owner != pid || pid == 0 {
            return Err(EngineError::window_lost("目标窗口不属于指定进程"));
        }
        ensure_dpi_aware();
        let mut rect = RECT::default();
        let (width, height) = if unsafe { GetClientRect(handle, &mut rect) }.is_ok() {
            (
                (rect.right - rect.left).max(0) as u32,
                (rect.bottom - rect.top).max(0) as u32,
            )
        } else {
            (0, 0)
        };
        let title = read_window_title(handle);
        Ok(Self::Win32 {
            hwnd,
            pid,
            thread_id,
            width,
            height,
            title,
        })
    }

    /// 绑定一个真实窗口并写入已探测的客户区尺寸与窗口标题。
    pub fn win32_with_details(
        hwnd: isize,
        pid: u32,
        width: u32,
        height: u32,
        title: String,
    ) -> EngineResult<Self> {
        let handle = HWND(hwnd as *mut _);
        if handle.0.is_null() || handle == HWND_BROADCAST {
            return Err(EngineError::window_lost("目标窗口句柄无效"));
        }
        let mut owner = 0;
        let thread_id = unsafe { GetWindowThreadProcessId(handle, Some(&mut owner)) };
        if thread_id == 0 || owner != pid || pid == 0 {
            return Err(EngineError::window_lost("目标窗口不属于指定进程"));
        }
        Ok(Self::Win32 {
            hwnd,
            pid,
            thread_id,
            width,
            height,
            title,
        })
    }

    pub fn is_virtual(&self) -> bool {
        matches!(self, Self::Virtual { .. })
    }

    pub fn hwnd(&self) -> Option<HWND> {
        match self {
            Self::Win32 { hwnd, .. } => Some(HWND(*hwnd as *mut _)),
            Self::Virtual { .. } => None,
        }
    }

    pub fn pid(&self) -> Option<u32> {
        match self {
            Self::Win32 { pid, .. } => Some(*pid),
            Self::Virtual { .. } => None,
        }
    }

    pub fn width(&self) -> u32 {
        match self {
            Self::Virtual { width, .. } | Self::Win32 { width, .. } => *width,
        }
    }

    pub fn height(&self) -> u32 {
        match self {
            Self::Virtual { height, .. } | Self::Win32 { height, .. } => *height,
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::Virtual { .. } => "virtual",
            Self::Win32 { title, .. } => title.as_str(),
        }
    }

    /// 校验窗口仍存在且仍属于原进程与线程。
    pub fn check(&self) -> EngineResult<()> {
        let Self::Win32 {
            hwnd,
            pid,
            thread_id,
            ..
        } = self
        else {
            return Ok(());
        };
        let handle = HWND(*hwnd as *mut _);
        if !unsafe { IsWindow(Some(handle)) }.as_bool() {
            return Err(EngineError::window_lost("目标窗口已关闭"));
        }
        let mut owner = 0;
        let thread = unsafe { GetWindowThreadProcessId(handle, Some(&mut owner)) };
        if owner != *pid || thread != *thread_id {
            return Err(EngineError::window_lost("目标窗口身份已变化，拒绝继续操作"));
        }
        Ok(())
    }

    pub fn client_size(&self) -> EngineResult<(u32, u32)> {
        match self {
            Self::Virtual { width, height } => Ok((*width, *height)),
            Self::Win32 { hwnd, .. } => {
                self.check()?;
                ensure_dpi_aware();
                let mut rect = RECT::default();
                unsafe { GetClientRect(HWND(*hwnd as *mut _), &mut rect) }
                    .map_err(|e| EngineError::window_lost(format!("无法读取目标窗口客户区：{e}")))?;
                let w = rect.right - rect.left;
                let h = rect.bottom - rect.top;
                if w <= 0 || h <= 0 {
                    return Err(EngineError::window_lost("目标窗口客户区为空或已最小化"));
                }
                Ok((w as u32, h as u32))
            }
        }
    }

    /// 虚拟目标视为始终在前台。
    pub fn is_foreground(&self) -> bool {
        match self {
            Self::Virtual { .. } => true,
            Self::Win32 { hwnd, .. } => unsafe { GetForegroundWindow() }.0 as isize == *hwnd,
        }
    }
}
