use crate::error::{EngineError, EngineResult};
use serde::{Deserialize, Serialize};

/// 客户区内的归一化坐标，取值范围 [0,1)，与窗口实际分辨率无关。
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct NormPoint {
    pub x: f32,
    pub y: f32,
}

/// 客户区内的归一化矩形，要求完整落在 [0,1] 区间内且宽高为正。
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct NormRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

// 浮点换算的容差，允许参考像素换算后出现极小的越界误差。
const EPSILON: f32 = 1e-6;

fn ratio(value: f64, reference: f64, what: &str) -> EngineResult<f32> {
    if !reference.is_finite() || reference < 1.0 {
        return Err(EngineError::validation(format!("{what}的参考尺寸无效")));
    }
    if !value.is_finite() {
        return Err(EngineError::validation(format!("{what}不是有限数值")));
    }
    Ok((value / reference) as f32)
}

impl NormPoint {
    pub fn new(x: f32, y: f32) -> EngineResult<Self> {
        if !(0.0..1.0).contains(&x) || !(0.0..1.0).contains(&y) {
            return Err(EngineError::validation(format!(
                "坐标 ({x}, {y}) 超出客户区，归一化坐标须在 [0,1) 内"
            )));
        }
        Ok(Self { x, y })
    }

    /// 由参考画面像素坐标（如 1920×1080 基准）换算。
    pub fn from_ref(x: f64, y: f64, ref_w: f64, ref_h: f64) -> EngineResult<Self> {
        Self::new(ratio(x, ref_w, "横坐标")?, ratio(y, ref_h, "纵坐标")?)
    }

    /// 映射到客户区像素，结果保证落在 [0,w) × [0,h) 内。
    pub fn to_pixel(&self, client_w: u32, client_h: u32) -> (i32, i32) {
        let px = ((client_w as f32 * self.x) as i64).clamp(0, client_w.max(1) as i64 - 1);
        let py = ((client_h as f32 * self.y) as i64).clamp(0, client_h.max(1) as i64 - 1);
        (px as i32, py as i32)
    }
}

impl NormRect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> EngineResult<Self> {
        let finite = [x, y, w, h].iter().all(|v| v.is_finite());
        if !finite
            || x < 0.0
            || y < 0.0
            || w <= 0.0
            || h <= 0.0
            || x + w > 1.0 + EPSILON
            || y + h > 1.0 + EPSILON
        {
            return Err(EngineError::validation(format!(
                "区域 ({x}, {y}, {w}, {h}) 无效，须为客户区内宽高为正的归一化矩形"
            )));
        }
        Ok(Self {
            x,
            y,
            w: w.min(1.0 - x),
            h: h.min(1.0 - y),
        })
    }

    pub fn from_ref(x: f64, y: f64, w: f64, h: f64, ref_w: f64, ref_h: f64) -> EngineResult<Self> {
        Self::new(
            ratio(x, ref_w, "区域横坐标")?,
            ratio(y, ref_h, "区域纵坐标")?,
            ratio(w, ref_w, "区域宽度")?,
            ratio(h, ref_h, "区域高度")?,
        )
    }

    pub fn center(&self) -> NormPoint {
        // 中心点必然在矩形内部，而矩形在客户区内，因此无需再次校验。
        NormPoint {
            x: (self.x + self.w / 2.0).min(1.0 - EPSILON),
            y: (self.y + self.h / 2.0).min(1.0 - EPSILON),
        }
    }

    /// 映射到客户区像素，至少保留 1×1 像素且不越界。
    pub fn to_pixel(&self, client_w: u32, client_h: u32) -> PixelRect {
        let cw = client_w.max(1);
        let ch = client_h.max(1);
        let x = ((cw as f32 * self.x).floor() as u32).min(cw - 1);
        let y = ((ch as f32 * self.y).floor() as u32).min(ch - 1);
        let right = ((cw as f32 * (self.x + self.w)).ceil() as u32).clamp(x + 1, cw);
        let bottom = ((ch as f32 * (self.y + self.h)).ceil() as u32).clamp(y + 1, ch);
        PixelRect {
            x,
            y,
            w: right - x,
            h: bottom - y,
        }
    }
}
