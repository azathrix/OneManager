use super::{mostly_black, CaptureBackend};
use crate::{
    error::{EngineError, EngineResult},
    frame::Frame,
    target::WindowTarget,
};
use std::mem::size_of;
use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
        ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
        HDC, HGDIOBJ,
    },
    Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS, PW_CLIENTONLY},
};

// PW_RENDERFULLCONTENT：让 DWM 合成的内容（如 DirectX 画面）也写入位图。
const PW_RENDERFULLCONTENT: u32 = 0x2;
const MAX_PIXELS: u64 = 32 * 1024 * 1024;

/// PrintWindow + GetDIBits 采集。无会话状态，每次直接读取客户区；
/// 对硬件加速窗口优先使用完整内容模式，失败时退回仅客户区的 WM_PRINT 路径。
#[derive(Default)]
pub struct PrintWindowCapture {
    next_id: u64,
}

impl PrintWindowCapture {
    pub fn new() -> Self {
        Self { next_id: 1 }
    }
}

/// 释放 GDI 资源的守卫，保证任何错误路径都不泄漏句柄。
struct Gdi {
    hwnd: HWND,
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
}

impl Drop for Gdi {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_invalid() {
                SelectObject(self.memory, self.previous);
            }
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap.into());
            }
            if !self.memory.is_invalid() {
                let _ = DeleteDC(self.memory);
            }
            if !self.screen.is_invalid() {
                ReleaseDC(Some(self.hwnd), self.screen);
            }
        }
    }
}

fn read(hwnd: HWND, width: u32, height: u32, id: u64) -> EngineResult<Frame> {
    if width as u64 * height as u64 > MAX_PIXELS {
        return Err(EngineError::failed("目标窗口客户区过大"));
    }
    let mut gdi = Gdi {
        hwnd,
        screen: unsafe { GetDC(Some(hwnd)) },
        memory: HDC::default(),
        bitmap: HBITMAP::default(),
        previous: HGDIOBJ::default(),
    };
    if gdi.screen.is_invalid() {
        return Err(EngineError::window_lost("无法获取目标窗口绘图上下文"));
    }
    gdi.memory = unsafe { CreateCompatibleDC(Some(gdi.screen)) };
    gdi.bitmap = unsafe { CreateCompatibleBitmap(gdi.screen, width as i32, height as i32) };
    if gdi.memory.is_invalid() || gdi.bitmap.is_invalid() {
        return Err(EngineError::failed("无法创建采集位图"));
    }
    gdi.previous = unsafe { SelectObject(gdi.memory, gdi.bitmap.into()) };
    let full = PRINT_WINDOW_FLAGS(PW_CLIENTONLY.0 | PW_RENDERFULLCONTENT);
    let used_full = unsafe { PrintWindow(hwnd, gdi.memory, full) }.as_bool();
    let printed = used_full || unsafe { PrintWindow(hwnd, gdi.memory, PW_CLIENTONLY) }.as_bool();
    if !printed {
        return Err(EngineError::failed("PrintWindow 未能绘制目标窗口"));
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            // 负高度表示自上而下的行序，与 Frame 一致。
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgra = vec![0u8; width as usize * height as usize * 4];
    let read_bits = |buf: &mut [u8], info: &mut BITMAPINFO| -> EngineResult<()> {
        let lines = unsafe {
            GetDIBits(
                gdi.memory,
                gdi.bitmap,
                0,
                height,
                Some(buf.as_mut_ptr().cast()),
                info,
                DIB_RGB_COLORS,
            )
        };
        if lines != height as i32 {
            return Err(EngineError::failed("无法读取采集位图像素"));
        }
        // GDI 不保证 Alpha 通道有效，统一视为不透明。
        for pixel in buf.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
        Ok(())
    };
    read_bits(&mut bgra, &mut info)?;
    let frame = Frame::new(width, height, bgra, id)?;
    if used_full && mostly_black(&frame) && unsafe { PrintWindow(hwnd, gdi.memory, PW_CLIENTONLY) }.as_bool() {
        let mut fallback = vec![0u8; width as usize * height as usize * 4];
        read_bits(&mut fallback, &mut info)?;
        return Frame::new(width, height, fallback, id);
    }
    Ok(frame)
}

impl CaptureBackend for PrintWindowCapture {
    fn id(&self) -> &'static str {
        "print_window"
    }

    fn open(&mut self, target: &WindowTarget) -> EngineResult<()> {
        if target.hwnd().is_none() {
            return Err(EngineError::validation("PrintWindow 采集需要真实窗口"));
        }
        target.check()
    }

    fn capture(&mut self, target: &WindowTarget) -> EngineResult<Frame> {
        self.open(target)?;
        let hwnd = target.hwnd().expect("open 已校验句柄");
        let (width, height) = target.client_size()?;
        let frame = read(hwnd, width, height, self.next_id)?;
        self.next_id += 1;
        // 读取期间窗口可能被关闭并复用句柄，读取后再次校验身份。
        target.check()?;
        Ok(frame)
    }

    fn diagnose(&mut self, target: &WindowTarget) -> EngineResult<String> {
        let frame = self.capture(target)?;
        if mostly_black(&frame) {
            return Err(EngineError::failed(
                "PrintWindow 返回黑屏，目标窗口可能不支持该采集方式",
            ));
        }
        Ok(format!("PrintWindow 采集可用，画面 {}×{}", frame.width, frame.height))
    }

    fn close(&mut self) {}
}
