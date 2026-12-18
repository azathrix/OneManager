//! 可插拔画面采集后端。所有后端只读取目标窗口客户区，输出 BGRA 帧。

mod dxgi;
mod print_window;
mod virtual_capture;
mod wgc;

pub use dxgi::DxgiCapture;
pub use print_window::PrintWindowCapture;
pub use virtual_capture::{VirtualCapture, VirtualFrames};
pub use wgc::WgcCapture;

use crate::{
    error::{EngineError, EngineResult},
    frame::Frame,
    target::WindowTarget,
};

/// 采集后端标识，与插件清单 `capabilities.capture` 的取值一致。
pub const CAPTURE_IDS: [&str; 4] = ["wgc", "print_window", "dxgi", "virtual"];

/// 有状态采集会话：`open` 建立会话（可重复调用），`capture` 读取最新帧，`close` 释放资源。
pub trait CaptureBackend: Send {
    fn id(&self) -> &'static str;
    fn open(&mut self, target: &WindowTarget) -> EngineResult<()>;
    fn capture(&mut self, target: &WindowTarget) -> EngineResult<Frame>;
    fn diagnose(&mut self, target: &WindowTarget) -> EngineResult<String>;
    fn close(&mut self);
}

/// 按标识创建采集后端。虚拟后端使用默认 1280×720 合成画面。
pub fn create_capture(id: &str) -> EngineResult<Box<dyn CaptureBackend>> {
    Ok(match id {
        "wgc" => Box::new(WgcCapture::new()),
        "print_window" => Box::new(PrintWindowCapture::new()),
        "dxgi" => Box::new(DxgiCapture::new()),
        "virtual" => Box::new(VirtualCapture::new(1280, 720)),
        other => return Err(EngineError::validation(format!("未知的采集方式：{other}"))),
    })
}

/// 判断画面是否几乎全黑（常见于受保护内容或最小化窗口）。
pub(crate) fn mostly_black(frame: &Frame) -> bool {
    let required = (frame.width as usize * frame.height as usize / 2_000).max(1);
    frame
        .bgra
        .chunks_exact(4)
        .filter(|p| p[0] > 8 || p[1] > 8 || p[2] > 8)
        .take(required)
        .count()
        < required
}
