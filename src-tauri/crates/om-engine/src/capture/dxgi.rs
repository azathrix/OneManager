use super::CaptureBackend;
use crate::{
    error::{EngineError, EngineResult},
    frame::Frame,
    target::WindowTarget,
};

/// DXGI 桌面复制后端。0.4.0 只保留接口，调用返回 not_implemented。
#[derive(Default)]
pub struct DxgiCapture;

impl DxgiCapture {
    pub fn new() -> Self {
        Self
    }
}

impl CaptureBackend for DxgiCapture {
    fn id(&self) -> &'static str {
        "dxgi"
    }
    fn open(&mut self, _target: &WindowTarget) -> EngineResult<()> {
        Err(EngineError::not_implemented("DXGI 桌面复制采集"))
    }
    fn capture(&mut self, _target: &WindowTarget) -> EngineResult<Frame> {
        Err(EngineError::not_implemented("DXGI 桌面复制采集"))
    }
    fn diagnose(&mut self, _target: &WindowTarget) -> EngineResult<String> {
        Err(EngineError::not_implemented("DXGI 桌面复制采集"))
    }
    fn close(&mut self) {}
}
