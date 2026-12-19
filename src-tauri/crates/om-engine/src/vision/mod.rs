//! 视觉能力：取色、色域占比、纯 Rust 模板匹配、调试绘制/UID 遮罩、PNG/JPEG 编解码、
//! Windows/PP-OCRv4 ONNX 识别与通用 ONNX 推理（检测 / 分类）。

mod draw;
mod ocr_onnx;
mod ocr_win;
mod onnx;
mod template;

pub use draw::{
    apply_mask, crop_frame_png, decode_png_to_frame, draw_overlays, encode_png,
    DEFAULT_UID_MASK_RECT,
};
pub use ocr_onnx::{
    crnn_preprocess_crop, ctc_greedy_decode, dbnet_extract_boxes, dbnet_preprocess_bgra,
    parse_keys_dict, CompositeOcrRecognizer, DbBox, OnnxPaddleOcrRecognizer,
};
pub use ocr_win::{
    apply_color_mask_bgra, filter_digits_only, windows_ocr_available, WindowsOcrRecognizer,
};
pub use onnx::{
    box_iou, decode_yolo_output, letterbox_bgra_to_nchw, letterbox_box_to_frame_rect,
    nms_by_class, resolve_ort_dll, softmax_topk, LetterboxTransform, OrtModelRuntime, RawYoloBox,
};
pub use template::{
    MatchHit, PureRustTemplateMatcher, TemplateImage, DEFAULT_REF_HEIGHT, DEFAULT_REF_WIDTH,
};

use crate::{
    error::{EngineError, EngineResult},
    frame::{ColorRange, Frame},
    geometry::{NormPoint, NormRect},
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use jpeg_encoder::{ColorType, Encoder};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 模板匹配结果（与 `MatchHit` 同义，保留兼容名称）。
pub type TemplateMatch = MatchHit;

/// OCR 识别行。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrLine {
    pub text: String,
    pub rect: NormRect,
    pub confidence: f32,
}

/// OCR 识别可选参数。
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrOptions {
    #[serde(default)]
    pub lang: Option<String>,
    #[serde(default)]
    pub digits_only: bool,
    #[serde(default)]
    pub color_mask: Option<ColorRange>,
}

/// 目标检测框。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detection {
    pub class_id: u32,
    pub label: String,
    pub rect: NormRect,
    pub confidence: f32,
}

/// 通用 YOLO 目标检测选项。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectOptions {
    pub threshold: f32,
    pub iou_threshold: f32,
    pub max_results: usize,
    #[serde(default)]
    pub labels: Vec<String>,
}

impl Default for DetectOptions {
    fn default() -> Self {
        Self {
            threshold: 0.25,
            iou_threshold: 0.45,
            max_results: 100,
            labels: Vec::new(),
        }
    }
}

/// 模板匹配后端 trait。
pub trait TemplateMatcher: Send + Sync {
    fn match_template(
        &self,
        frame: &Frame,
        template_bytes: &[u8],
        region: Option<NormRect>,
        threshold: f32,
    ) -> EngineResult<Option<TemplateMatch>>;
}

/// OCR 识别后端 trait。
pub trait OcrRecognizer: Send + Sync {
    fn recognize(&self, frame: &Frame, region: Option<NormRect>) -> EngineResult<Vec<OcrLine>>;

    fn recognize_with_options(
        &self,
        frame: &Frame,
        region: Option<NormRect>,
        _opts: &OcrOptions,
    ) -> EngineResult<Vec<OcrLine>> {
        self.recognize(frame, region)
    }
}

/// 通用模型推理后端 trait（如 ONNX 目标检测与图像分类）。
pub trait ModelRuntime: Send + Sync {
    fn detect(
        &self,
        frame: &Frame,
        model_id: &str,
        region: Option<NormRect>,
        threshold: f32,
    ) -> EngineResult<Vec<Detection>>;

    fn detect_with_options(
        &self,
        frame: &Frame,
        model_id: &str,
        region: Option<NormRect>,
        opts: &DetectOptions,
    ) -> EngineResult<Vec<Detection>> {
        self.detect(frame, model_id, region, opts.threshold)
    }

    fn classify(
        &self,
        _frame: &Frame,
        _model_id: &str,
        _region: Option<NormRect>,
        _top_k: usize,
    ) -> EngineResult<Vec<(u32, f32)>> {
        Err(EngineError::not_implemented("ModelRuntime::classify"))
    }
}

/// 便捷 OCR 识别入口：优先使用 `runtime_paths` 中的 PP-OCRv4 ONNX，否则自动回退到 Windows OCR。
pub fn recognize_text(
    frame: &Frame,
    roi: Option<NormRect>,
    opts: &OcrOptions,
    runtime_paths: &HashMap<String, String>,
) -> EngineResult<Vec<OcrLine>> {
    let recognizer = CompositeOcrRecognizer::from_runtime_paths(runtime_paths);
    recognizer.recognize_with_options(frame, roi, opts)
}

/// 读取归一化坐标处的 RGB 三通道值。
pub fn pixel_rgb(frame: &Frame, point: NormPoint) -> EngineResult<[u8; 3]> {
    let (px, py) = point.to_pixel(frame.width, frame.height);
    frame
        .rgb_at(px as u32, py as u32)
        .ok_or_else(|| EngineError::validation("采样像素超出帧范围"))
}

/// 计算归一化区域内落在指定 RGB 阈值区间内的像素占比（0.0–1.0）。
pub fn color_percent(frame: &Frame, rect: NormRect, range: ColorRange) -> f64 {
    let pixel_rect = rect.to_pixel(frame.width, frame.height);
    frame.color_ratio(pixel_rect, range)
}

/// 环形色域覆盖率测量参数（HSV 采用与 OpenCV 一致的范围：H 0..179，S/V 0..255）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingCoverageOptions {
    pub hue: u8,
    pub hue_tolerance: u8,
    pub min_saturation: u8,
    pub min_value: u8,
    pub inner_ratio: f32,
    pub outer_ratio: f32,
    pub bins: usize,
    pub min_pixels_per_bin: u32,
    pub bridge_single_gap: bool,
}

impl Default for RingCoverageOptions {
    fn default() -> Self {
        Self {
            hue: 0,
            hue_tolerance: 8,
            min_saturation: 100,
            min_value: 170,
            inner_ratio: 0.35,
            outer_ratio: 0.43,
            bins: 72,
            min_pixels_per_bin: 3,
            bridge_single_gap: true,
        }
    }
}

/// 将 RGB8 转换为 OpenCV 口径 HSV（H 0..=179，S 0..=255，V 0..=255）。
pub fn rgb_to_hsv_ocv(r: u8, g: u8, b: u8) -> (u8, u8, u8) {
    let rf = r as f32;
    let gf = g as f32;
    let bf = b as f32;
    let max_c = rf.max(gf).max(bf);
    let min_c = rf.min(gf).min(bf);
    let delta = max_c - min_c;
    let v = max_c.round().clamp(0.0, 255.0) as u8;
    if max_c <= 0.0 || delta <= 0.0 {
        return (0, 0, v);
    }
    let s = ((delta / max_c) * 255.0).round().clamp(0.0, 255.0) as u8;
    let mut h_deg = if (max_c - rf).abs() < f32::EPSILON {
        60.0 * ((gf - bf) / delta)
    } else if (max_c - gf).abs() < f32::EPSILON {
        60.0 * ((bf - rf) / delta + 2.0)
    } else {
        60.0 * ((rf - gf) / delta + 4.0)
    };
    if h_deg < 0.0 {
        h_deg += 360.0;
    }
    let h = ((h_deg / 2.0).round() as i32).rem_euclid(180) as u8;
    (h, s, v)
}

/// 计算归一化区域中心圆环内指定色相的角度覆盖率（0.0–1.0）。
/// 适用于测量各类圆形能量环/冷却环的填充进度；整圈覆盖时返回 1.0，否则不超过 0.99。
pub fn ring_color_coverage(
    frame: &Frame,
    rect: NormRect,
    opts: &RingCoverageOptions,
) -> EngineResult<f64> {
    if opts.bins == 0 || opts.bins > 720 {
        return Err(EngineError::validation("ring_color_coverage 的 bins 必须在 1..=720 之间"));
    }
    if !opts.inner_ratio.is_finite()
        || !opts.outer_ratio.is_finite()
        || opts.inner_ratio < 0.0
        || opts.outer_ratio <= opts.inner_ratio
    {
        return Err(EngineError::validation("ring_color_coverage 的 inner_ratio / outer_ratio 无效"));
    }
    if opts.min_pixels_per_bin == 0 {
        return Err(EngineError::validation("ring_color_coverage 的 min_pixels_per_bin 必须大于 0"));
    }

    let pr = rect.to_pixel(frame.width, frame.height);
    if pr.w == 0 || pr.h == 0 {
        return Ok(0.0);
    }
    let cx = (pr.w as f32 - 1.0) * 0.5;
    let cy = (pr.h as f32 - 1.0) * 0.5;
    let inner_r = pr.h as f32 * opts.inner_ratio;
    let outer_r = pr.h as f32 * opts.outer_ratio + 1.0;
    let target_h = (opts.hue % 180) as i32;
    let tol = opts.hue_tolerance as i32;
    let bin_size = 360.0 / opts.bins as f32;
    let mut counts = vec![0u32; opts.bins];

    for dy in 0..pr.h {
        let fy = dy as f32;
        let py = (pr.y + dy).min(frame.height - 1);
        for dx in 0..pr.w {
            let fx = dx as f32;
            let dist = (fy - cy).hypot(fx - cx);
            if dist < inner_r || dist > outer_r {
                continue;
            }
            let px = (pr.x + dx).min(frame.width - 1);
            let Some([r, g, b]) = frame.rgb_at(px, py) else {
                continue;
            };
            let (h, s, v) = rgb_to_hsv_ocv(r, g, b);
            if s < opts.min_saturation || v < opts.min_value {
                continue;
            }
            let diff = (h as i32 - target_h).abs();
            let circ_diff = diff.min(180 - diff);
            if circ_diff > tol {
                continue;
            }
            let mut angle = (fx - cx).atan2(cy - fy).to_degrees() + 360.0;
            if angle >= 360.0 {
                angle -= 360.0;
            }
            let idx = ((angle / bin_size) as usize) % opts.bins;
            counts[idx] = counts[idx].saturating_add(1);
        }
    }

    let covered: Vec<bool> = counts.iter().map(|&c| c >= opts.min_pixels_per_bin).collect();
    if covered.iter().all(|&c| c) {
        return Ok(1.0);
    }
    if !covered.iter().any(|&c| c) {
        return Ok(0.0);
    }

    let bridged = if opts.bridge_single_gap {
        let n = covered.len();
        (0..n)
            .map(|i| covered[i] || (covered[(i + n - 1) % n] && covered[(i + 1) % n]))
            .collect::<Vec<bool>>()
    } else {
        covered
    };
    if bridged.iter().all(|&c| c) {
        return Ok(1.0);
    }
    let hit = bridged.iter().filter(|&&c| c).count();
    Ok((hit as f64 / opts.bins as f64).min(0.99))
}

/// 缩放并编码帧为 Base64 JPEG，供实时监视预览使用。
/// 返回 `(预览宽, 预览高, base64_jpeg)`。
pub fn encode_preview_jpeg(
    frame: &Frame,
    max_width: u32,
    quality: u8,
) -> EngineResult<(u32, u32, String)> {
    let (w, h, rgb) = frame.downscale_rgb(max_width.max(1));
    let w16 = u16::try_from(w)
        .map_err(|_| EngineError::validation("预览宽度超出 JPEG 编码限制"))?;
    let h16 = u16::try_from(h)
        .map_err(|_| EngineError::validation("预览高度超出 JPEG 编码限制"))?;
    let mut buf = Vec::new();
    let encoder = Encoder::new(&mut buf, quality.clamp(1, 100));
    encoder
        .encode(&rgb, w16, h16, ColorType::Rgb)
        .map_err(|e| EngineError::failed(format!("预览帧 JPEG 编码失败：{e}")))?;
    Ok((w, h, BASE64.encode(&buf)))
}
