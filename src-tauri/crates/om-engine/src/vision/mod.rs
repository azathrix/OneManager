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
