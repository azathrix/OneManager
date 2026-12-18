use super::CaptureBackend;
use crate::{
    error::{EngineError, EngineResult},
    frame::{now_ms, Frame},
    target::WindowTarget,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

/// 虚拟采集的帧队列句柄。测试或宿主可在任务运行中继续注入帧。
#[derive(Clone, Default)]
pub struct VirtualFrames(Arc<Mutex<VecDeque<Frame>>>);

impl VirtualFrames {
    pub fn push(&self, frame: Frame) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push_back(frame);
    }
    pub fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn pop(&self) -> Option<Frame> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
    }
}

/// 虚拟采集：按顺序返回注入的帧；队列耗尽后重复最后一帧，
/// 从未注入时返回中性灰合成帧。不访问任何真实窗口。
pub struct VirtualCapture {
    width: u32,
    height: u32,
    frames: VirtualFrames,
    last: Option<Frame>,
    next_id: u64,
}

impl VirtualCapture {
    pub fn new(width: u32, height: u32) -> Self {
        Self::with_frames(width, height, VirtualFrames::default())
    }

    pub fn with_frames(width: u32, height: u32, frames: VirtualFrames) -> Self {
        Self {
            width: width.max(1),
            height: height.max(1),
            frames,
            last: None,
            next_id: 1,
        }
    }

    pub fn frames(&self) -> VirtualFrames {
        self.frames.clone()
    }
}

impl CaptureBackend for VirtualCapture {
    fn id(&self) -> &'static str {
        "virtual"
    }

    fn open(&mut self, target: &WindowTarget) -> EngineResult<()> {
        if !target.is_virtual() {
            return Err(EngineError::validation("虚拟采集只能用于虚拟客户区"));
        }
        Ok(())
    }

    fn capture(&mut self, target: &WindowTarget) -> EngineResult<Frame> {
        self.open(target)?;
        let mut frame = match self.frames.pop() {
            Some(frame) => frame,
            None => self
                .last
                .clone()
                .unwrap_or_else(|| Frame::solid(self.width, self.height, [128, 128, 128], 0)),
        };
        frame.frame_id = self.next_id;
        frame.timestamp_ms = now_ms();
        self.next_id += 1;
        self.last = Some(frame.clone());
        Ok(frame)
    }

    fn diagnose(&mut self, target: &WindowTarget) -> EngineResult<String> {
        let frame = self.capture(target)?;
        Ok(format!("虚拟采集可用，画面 {}×{}", frame.width, frame.height))
    }

    fn close(&mut self) {
        self.last = None;
    }
}
