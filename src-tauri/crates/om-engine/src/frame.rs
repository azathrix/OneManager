use crate::{
    error::{EngineError, EngineResult},
    geometry::PixelRect,
};
use std::time::{SystemTime, UNIX_EPOCH};

/// 一帧客户区画面，BGRA8 行优先、无行填充。
#[derive(Clone, Debug)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub timestamp_ms: u64,
    pub frame_id: u64,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

/// 每个通道的闭区间阈值，顺序为 R、G、B。
pub type ColorRange = [(u8, u8); 3];

impl Frame {
    pub fn new(width: u32, height: u32, bgra: Vec<u8>, frame_id: u64) -> EngineResult<Self> {
        if width == 0 || height == 0 || bgra.len() != width as usize * height as usize * 4 {
            return Err(EngineError::failed("画面尺寸与像素数据不一致"));
        }
        Ok(Self {
            width,
            height,
            bgra,
            timestamp_ms: now_ms(),
            frame_id,
        })
    }

    /// 单色帧，主要供虚拟采集与测试使用。
    pub fn solid(width: u32, height: u32, rgb: [u8; 3], frame_id: u64) -> Self {
        let pixel = [rgb[2], rgb[1], rgb[0], 255];
        let bgra = pixel.repeat(width as usize * height as usize);
        Self {
            width,
            height,
            bgra,
            timestamp_ms: now_ms(),
            frame_id,
        }
    }

    pub fn rgb_at(&self, x: u32, y: u32) -> Option<[u8; 3]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        Some([self.bgra[i + 2], self.bgra[i + 1], self.bgra[i]])
    }

    pub fn set_rgb(&mut self, x: u32, y: u32, rgb: [u8; 3]) {
        if x < self.width && y < self.height {
            let i = (y as usize * self.width as usize + x as usize) * 4;
            self.bgra[i..i + 4].copy_from_slice(&[rgb[2], rgb[1], rgb[0], 255]);
        }
    }

    /// 区域内落在颜色阈值内的像素占比，返回 0–1。
    pub fn color_ratio(&self, rect: PixelRect, range: ColorRange) -> f64 {
        let right = (rect.x + rect.w).min(self.width);
        let bottom = (rect.y + rect.h).min(self.height);
        let mut total = 0u64;
        let mut hit = 0u64;
        for y in rect.y..bottom {
            for x in rect.x..right {
                total += 1;
                let rgb = self.rgb_at(x, y).unwrap_or_default();
                if (0..3).all(|c| rgb[c] >= range[c].0 && rgb[c] <= range[c].1) {
                    hit += 1;
                }
            }
        }
        if total == 0 {
            0.0
        } else {
            hit as f64 / total as f64
        }
    }

    /// 最近邻缩放到不超过 `max_width` 的 RGB 缓冲，供预览编码。
    pub fn downscale_rgb(&self, max_width: u32) -> (u32, u32, Vec<u8>) {
        let scale = (self.width as f64 / max_width.max(1) as f64).max(1.0);
        let w = ((self.width as f64 / scale) as u32).max(1);
        let h = ((self.height as f64 / scale) as u32).max(1);
        let mut rgb = Vec::with_capacity(w as usize * h as usize * 3);
        for y in 0..h {
            let sy = ((y as f64 * scale) as u32).min(self.height - 1);
            for x in 0..w {
                let sx = ((x as f64 * scale) as u32).min(self.width - 1);
                rgb.extend_from_slice(&self.rgb_at(sx, sy).unwrap_or_default());
            }
        }
        (w, h, rgb)
    }
}
