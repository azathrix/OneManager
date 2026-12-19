//! 视觉能力：取色、色域占比、纯 Rust 模板匹配、调试绘制/UID 遮罩、PNG/JPEG 编解码、
//! Windows/PP-OCRv4 ONNX 识别与通用 ONNX 推理（检测 / 分类）。

mod draw;
mod ocr_onnx;
mod ocr_win;
mod onnx;
mod preprocess;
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
pub use preprocess::{
    apply_preprocess_bgra, apply_preprocess_rgba, rgb_in_hsv_range, rgb_in_range, ImagePreprocess,
};
pub use template::{
    MatchHit, PureRustTemplateMatcher, TemplateImage, TemplateMatchOptions, DEFAULT_REF_HEIGHT,
    DEFAULT_REF_WIDTH,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preprocess: Option<ImagePreprocess>,
}

/// 通用颜色过滤规格（RGB 或 OpenCV 口径 HSV）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorSpec {
    Rgb(ColorRange),
    Hsv {
        h: (u8, u8),
        s: (u8, u8),
        v: (u8, u8),
    },
}

impl ColorSpec {
    #[inline]
    pub fn matches(&self, r: u8, g: u8, b: u8) -> bool {
        match *self {
            Self::Rgb(range) => rgb_in_range(r, g, b, range),
            Self::Hsv { h, s, v } => rgb_in_hsv_range(r, g, b, h, s, v),
        }
    }
}

/// 连通色块矩形检测选项。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FindRectOptions {
    pub min_width: u32,
    pub min_height: u32,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub min_fill_ratio: f32,
    pub dilate_x: u32,
    pub dilate_y: u32,
    pub max_results: usize,
}

impl Default for FindRectOptions {
    fn default() -> Self {
        Self {
            min_width: 1,
            min_height: 1,
            max_width: None,
            max_height: None,
            min_fill_ratio: 0.0,
            dilate_x: 0,
            dilate_y: 0,
            max_results: 32,
        }
    }
}

/// 检测到的连通色块外接矩形（归一化坐标）。
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorRect {
    pub rect: NormRect,
    pub area: u64,
    pub fill_ratio: f32,
}

/// 区域灰度统计指标。
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrayStats {
    pub mean: f64,
    pub std_dev: f64,
    pub min: u8,
    pub max: u8,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class_id: Option<u32>,
}

impl Default for DetectOptions {
    fn default() -> Self {
        Self {
            threshold: 0.25,
            iou_threshold: 0.45,
            max_results: 100,
            labels: Vec::new(),
            class_id: None,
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

/// 计算归一化区域（可选中心圆环面积掩码）内命中 RGB 或 HSV 颜色规格的像素占比（0.0–1.0）。
pub fn color_percent_spec(
    frame: &Frame,
    rect: NormRect,
    spec: ColorSpec,
    ring: Option<(f32, f32)>,
) -> EngineResult<f64> {
    let pr = rect.to_pixel(frame.width, frame.height);
    if pr.w == 0 || pr.h == 0 {
        return Ok(0.0);
    }
    if let Some((inner_ratio, outer_ratio)) = ring {
        if !inner_ratio.is_finite()
            || !outer_ratio.is_finite()
            || inner_ratio < 0.0
            || outer_ratio <= inner_ratio
        {
            return Err(EngineError::validation(
                "color_percent 圆环参数 inner_ratio / outer_ratio 无效",
            ));
        }
    }
    let cx = (pr.w as f32 - 1.0) * 0.5;
    let cy = (pr.h as f32 - 1.0) * 0.5;
    let r_base = pr.w.min(pr.h) as f32;
    let right = (pr.x + pr.w).min(frame.width);
    let bottom = (pr.y + pr.h).min(frame.height);
    let mut total = 0u64;
    let mut hit = 0u64;
    for y in pr.y..bottom {
        let dy = (y - pr.y) as f32 - cy;
        for x in pr.x..right {
            if let Some((inner_ratio, outer_ratio)) = ring {
                let dx = (x - pr.x) as f32 - cx;
                let dist = dy.hypot(dx);
                if dist < r_base * inner_ratio || dist > r_base * outer_ratio {
                    continue;
                }
            }
            if let Some([r, g, b]) = frame.rgb_at(x, y) {
                total += 1;
                if spec.matches(r, g, b) {
                    hit += 1;
                }
            }
        }
    }
    if total == 0 {
        Ok(0.0)
    } else {
        Ok(hit as f64 / total as f64)
    }
}

/// 沿指定轴计算颜色掩码的一维密度投影（`horizontal_x = true` 时按列求平均，长度等于区域宽度）。
pub fn color_projection(
    frame: &Frame,
    rect: NormRect,
    spec: ColorSpec,
    along_x: bool,
) -> Vec<f64> {
    let pr = rect.to_pixel(frame.width, frame.height);
    if pr.w == 0 || pr.h == 0 {
        return Vec::new();
    }
    let right = (pr.x + pr.w).min(frame.width);
    let bottom = (pr.y + pr.h).min(frame.height);
    let w = (right - pr.x) as usize;
    let h = (bottom - pr.y) as usize;
    if w == 0 || h == 0 {
        return Vec::new();
    }
    if along_x {
        let mut sums = vec![0u64; w];
        for y in pr.y..bottom {
            for (ix, x) in (pr.x..right).enumerate() {
                if let Some([r, g, b]) = frame.rgb_at(x, y) {
                    if spec.matches(r, g, b) {
                        sums[ix] += 1;
                    }
                }
            }
        }
        sums.into_iter().map(|s| s as f64 / h as f64).collect()
    } else {
        let mut out = Vec::with_capacity(h);
        for y in pr.y..bottom {
            let mut sum = 0u64;
            for x in pr.x..right {
                if let Some([r, g, b]) = frame.rgb_at(x, y) {
                    if spec.matches(r, g, b) {
                        sum += 1;
                    }
                }
            }
            out.push(sum as f64 / w as f64);
        }
        out
    }
}

/// 在归一化区域内检测命中颜色规格的连通矩形外接框（按面积降序排列）。
pub fn find_color_rectangles(
    frame: &Frame,
    rect: NormRect,
    spec: ColorSpec,
    opts: &FindRectOptions,
) -> EngineResult<Vec<ColorRect>> {
    if opts.max_results == 0 || frame.width == 0 || frame.height == 0 {
        return Ok(Vec::new());
    }
    let pr = rect.to_pixel(frame.width, frame.height);
    let right = (pr.x + pr.w).min(frame.width);
    let bottom = (pr.y + pr.h).min(frame.height);
    let w = (right - pr.x) as usize;
    let h = (bottom - pr.y) as usize;
    if w == 0 || h == 0 {
        return Ok(Vec::new());
    }

    let mut mask = vec![false; w * h];
    for (iy, y) in (pr.y..bottom).enumerate() {
        for (ix, x) in (pr.x..right).enumerate() {
            if let Some([r, g, b]) = frame.rgb_at(x, y) {
                if spec.matches(r, g, b) {
                    mask[iy * w + ix] = true;
                }
            }
        }
    }

    if opts.dilate_x > 0 || opts.dilate_y > 0 {
        let dx = opts.dilate_x as usize;
        let dy = opts.dilate_y as usize;
        let mut h_dilated = vec![false; w * h];
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                if mask[row + x] {
                    let x0 = x.saturating_sub(dx);
                    let x1 = (x + dx).min(w - 1);
                    for nx in x0..=x1 {
                        h_dilated[row + nx] = true;
                    }
                }
            }
        }
        let mut v_dilated = vec![false; w * h];
        for y in 0..h {
            for x in 0..w {
                if h_dilated[y * w + x] {
                    let y0 = y.saturating_sub(dy);
                    let y1 = (y + dy).min(h - 1);
                    for ny in y0..=y1 {
                        v_dilated[ny * w + x] = true;
                    }
                }
            }
        }
        mask = v_dilated;
    }

    // 使用非递归栈式 4-连通区域标记，避免大图栈溢出。
    let mut visited = vec![false; w * h];
    let mut stack = Vec::new();
    let mut results = Vec::new();

    for sy in 0..h {
        for sx in 0..w {
            let start = sy * w + sx;
            if !mask[start] || visited[start] {
                continue;
            }
            visited[start] = true;
            stack.push((sx, sy));
            let mut min_x = sx;
            let mut max_x = sx;
            let mut min_y = sy;
            let mut max_y = sy;
            let mut count = 0u64;

            while let Some((cx, cy)) = stack.pop() {
                count += 1;
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);

                if cx > 0 {
                    let ni = cy * w + (cx - 1);
                    if mask[ni] && !visited[ni] {
                        visited[ni] = true;
                        stack.push((cx - 1, cy));
                    }
                }
                if cx + 1 < w {
                    let ni = cy * w + (cx + 1);
                    if mask[ni] && !visited[ni] {
                        visited[ni] = true;
                        stack.push((cx + 1, cy));
                    }
                }
                if cy > 0 {
                    let ni = (cy - 1) * w + cx;
                    if mask[ni] && !visited[ni] {
                        visited[ni] = true;
                        stack.push((cx, cy - 1));
                    }
                }
                if cy + 1 < h {
                    let ni = (cy + 1) * w + cx;
                    if mask[ni] && !visited[ni] {
                        visited[ni] = true;
                        stack.push((cx, cy + 1));
                    }
                }
            }

            let bw = (max_x - min_x + 1) as u32;
            let bh = (max_y - min_y + 1) as u32;
            if bw < opts.min_width || bh < opts.min_height {
                continue;
            }
            if opts.max_width.is_some_and(|mw| bw > mw)
                || opts.max_height.is_some_and(|mh| bh > mh)
            {
                continue;
            }
            let box_area = bw as u64 * bh as u64;
            let fill_ratio = count as f32 / box_area.max(1) as f32;
            if fill_ratio < opts.min_fill_ratio {
                continue;
            }
            let nr = NormRect::from_ref(
                (pr.x + min_x as u32) as f64,
                (pr.y + min_y as u32) as f64,
                bw as f64,
                bh as f64,
                frame.width as f64,
                frame.height as f64,
            )?;
            results.push(ColorRect {
                rect: nr,
                area: count,
                fill_ratio,
            });
        }
    }

    results.sort_by(|a, b| b.area.cmp(&a.area));
    results.truncate(opts.max_results);
    Ok(results)
}

/// 计算归一化区域（省略时为整帧）的 BT.601 灰度均值、标准差、最小与最大值。
pub fn gray_stats(frame: &Frame, rect: Option<NormRect>) -> GrayStats {
    let pr = match rect {
        Some(r) => r.to_pixel(frame.width, frame.height),
        None => crate::geometry::PixelRect {
            x: 0,
            y: 0,
            w: frame.width,
            h: frame.height,
        },
    };
    let right = (pr.x + pr.w).min(frame.width);
    let bottom = (pr.y + pr.h).min(frame.height);
    let mut count = 0u64;
    let mut sum = 0.0f64;
    let mut sum_sq = 0.0f64;
    let mut min_v = 255u8;
    let mut max_v = 0u8;
    for y in pr.y..bottom {
        for x in pr.x..right {
            if let Some([r, g, b]) = frame.rgb_at(x, y) {
                let gray = (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let gf = gray as f64;
                count += 1;
                sum += gf;
                sum_sq += gf * gf;
                min_v = min_v.min(gray);
                max_v = max_v.max(gray);
            }
        }
    }
    if count == 0 {
        return GrayStats {
            mean: 0.0,
            std_dev: 0.0,
            min: 0,
            max: 0,
        };
    }
    let mean = sum / count as f64;
    let var = (sum_sq / count as f64 - mean * mean).max(0.0);
    GrayStats {
        mean,
        std_dev: var.sqrt(),
        min: min_v,
        max: max_v,
    }
}

/// 判断区域（或整帧）是否为纯黑画面（默认最大亮度 <= 10）。
pub fn is_pure_black(frame: &Frame, rect: Option<NormRect>, max_threshold: u8) -> bool {
    let stats = gray_stats(frame, rect);
    stats.max <= max_threshold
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
