//! PP-OCRv4 ONNX 识别后端（DBNet 检测 + CRNN/SVTR 识别 + CTC 贪心解码）与自动回退组合识别器。

use super::{
    apply_preprocess_bgra,
    ocr_win::{
        apply_color_mask_bgra, crop_frame_bgra, filter_digits_only, WindowsOcrRecognizer,
    },
    onnx::{bilinear_rgb_from_bgra, ensure_ort_env, resolve_ort_dll},
    OcrLine, OcrOptions, OcrRecognizer,
};
use crate::{
    error::{EngineError, EngineResult},
    frame::Frame,
    geometry::{NormRect, PixelRect},
};
use ort::{session::Session, value::Tensor};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

const DB_MAX_SIDE_LEN: u32 = 960;
const DB_THRESH: f32 = 0.3;
const DB_BOX_THRESH: f32 = 0.5;
const DB_UNCLIP_RATIO: f32 = 1.5;
const DB_MIN_BOX_SIZE: usize = 3;
const REC_IMG_HEIGHT: u32 = 48;
const REC_MAX_WIDTH: u32 = 3200;
const IMAGENET_MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const IMAGENET_STD: [f32; 3] = [0.229, 0.224, 0.225];

/// DBNet 检测输出的归一化文本框（相对于输入 ROI）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DbBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub score: f32,
}

struct LoadedPaddleOcr {
    det: Session,
    rec: Session,
    charset: Vec<String>,
}

/// PP-OCRv4 ONNX 识别器（动态加载 `onnxruntime.dll` 与 `det.onnx` / `rec.onnx` / `keys.txt`）。
pub struct OnnxPaddleOcrRecognizer {
    dll_path: PathBuf,
    model_dir: PathBuf,
    loaded: Mutex<Option<LoadedPaddleOcr>>,
}

impl OnnxPaddleOcrRecognizer {
    pub fn new(dll_path: PathBuf, model_dir: PathBuf) -> Self {
        Self {
            dll_path,
            model_dir,
            loaded: Mutex::new(None),
        }
    }

    /// 检查所需 DLL 与模型文件是否齐全，缺失时返回 `EngineError::dependency_missing`。
    pub fn check_dependencies(&self) -> EngineResult<(PathBuf, PathBuf, PathBuf)> {
        if !self.dll_path.is_file() {
            return Err(EngineError::dependency_missing(format!(
                "缺少 ONNX Runtime 动态库：{}",
                self.dll_path.display()
            )));
        }
        let det_path = self.model_dir.join("det.onnx");
        let rec_path = self.model_dir.join("rec.onnx");
        let keys_path = self.model_dir.join("keys.txt");
        if !det_path.is_file() {
            return Err(EngineError::dependency_missing(format!(
                "缺少 PP-OCR 检测模型：{}",
                det_path.display()
            )));
        }
        if !rec_path.is_file() {
            return Err(EngineError::dependency_missing(format!(
                "缺少 PP-OCR 识别模型：{}",
                rec_path.display()
            )));
        }
        if !keys_path.is_file() {
            return Err(EngineError::dependency_missing(format!(
                "缺少 PP-OCR 字符字典：{}",
                keys_path.display()
            )));
        }
        Ok((det_path, rec_path, keys_path))
    }

    fn ensure_loaded(&self) -> EngineResult<()> {
        let mut guard = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_some() {
            return Ok(());
        }
        let (det_path, rec_path, keys_path) = self.check_dependencies()?;
        let env = ensure_ort_env(&self.dll_path)?;

        let det = Session::builder(&env)
            .map_err(|e| EngineError::failed(format!("创建 DBNet SessionBuilder 失败：{e}")))?
            .commit_from_file(&det_path)
            .map_err(|e| EngineError::failed(format!("加载 det.onnx 失败：{e}")))?;

        let rec = Session::builder(&env)
            .map_err(|e| EngineError::failed(format!("创建 CRNN SessionBuilder 失败：{e}")))?
            .commit_from_file(&rec_path)
            .map_err(|e| EngineError::failed(format!("加载 rec.onnx 失败：{e}")))?;

        let keys_text = fs::read_to_string(&keys_path)
            .map_err(|e| EngineError::failed(format!("读取 keys.txt 失败：{e}")))?;
        let charset = parse_keys_dict(&keys_text);
        if charset.is_empty() {
            return Err(EngineError::validation("PP-OCR keys.txt 字典为空"));
        }

        *guard = Some(LoadedPaddleOcr { det, rec, charset });
        Ok(())
    }
}

impl OcrRecognizer for OnnxPaddleOcrRecognizer {
    fn recognize(&self, frame: &Frame, region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        self.recognize_with_options(frame, region, &OcrOptions::default())
    }

    fn recognize_with_options(
        &self,
        frame: &Frame,
        region: Option<NormRect>,
        opts: &OcrOptions,
    ) -> EngineResult<Vec<OcrLine>> {
        if frame.width == 0 || frame.height == 0 {
            return Err(EngineError::validation("输入画面尺寸无效"));
        }
        self.ensure_loaded()?;

        let (roi_px, mut bgra) = crop_frame_bgra(frame, region);
        if let Some(mask) = opts.color_mask {
            bgra = apply_color_mask_bgra(&bgra, roi_px.w, roi_px.h, mask);
        }
        if let Some(ref pre) = opts.preprocess {
            pre.validate()?;
            bgra = apply_preprocess_bgra(&bgra, roi_px.w, roi_px.h, pre);
        }

        let (det_nchw, det_w, det_h) =
            dbnet_preprocess_bgra(&bgra, roi_px.w, roi_px.h, DB_MAX_SIDE_LEN);

        let mut guard = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        let state = guard
            .as_mut()
            .ok_or_else(|| EngineError::failed("PP-OCR 状态未初始化"))?;

        // 1. DBNet 文本区域检测
        let det_input = Tensor::from_array(([1usize, 3, det_h as usize, det_w as usize], det_nchw))
            .map_err(|e| EngineError::failed(format!("构造 DBNet 输入张量失败：{e}")))?;
        let det_outputs = state
            .det
            .run(ort::inputs![det_input])
            .map_err(|e| EngineError::failed(format!("执行 DBNet 检测失败：{e}")))?;
        let (_, det_first) = det_outputs
            .iter()
            .next()
            .ok_or_else(|| EngineError::failed("DBNet 未返回输出张量"))?;
        let (det_shape, det_data) = det_first
            .try_extract_tensor::<f32>()
            .map_err(|e| EngineError::failed(format!("提取 DBNet 概率图失败：{e}")))?;
        let (map_h, map_w) = match det_shape.as_ref() {
            [1, 1, h, w] if *h > 0 && *w > 0 => (*h as usize, *w as usize),
            [1, h, w] if *h > 0 && *w > 0 => (*h as usize, *w as usize),
            [h, w] if *h > 0 && *w > 0 => (*h as usize, *w as usize),
            other => {
                return Err(EngineError::validation(format!(
                    "不支持的 DBNet 输出形状：{other:?}"
                )));
            }
        };
        let boxes = dbnet_extract_boxes(
            det_data,
            map_w,
            map_h,
            DB_THRESH,
            DB_BOX_THRESH,
            DB_UNCLIP_RATIO,
        );
        drop(det_outputs);

        // 2. 逐框运行 CRNN/SVTR 识别与 CTC 解码
        let frame_w = frame.width as f32;
        let frame_h = frame.height as f32;
        let mut results = Vec::with_capacity(boxes.len());

        for b in boxes {
            let crop_px = db_box_to_roi_pixel_rect(b, roi_px.w, roi_px.h);
            let (rec_nchw, rec_w) = crnn_preprocess_crop(&bgra, roi_px.w, roi_px.h, crop_px);
            let rec_input = Tensor::from_array((
                [1usize, 3, REC_IMG_HEIGHT as usize, rec_w as usize],
                rec_nchw,
            ))
            .map_err(|e| EngineError::failed(format!("构造 CRNN 输入张量失败：{e}")))?;
            let rec_outputs = state
                .rec
                .run(ort::inputs![rec_input])
                .map_err(|e| EngineError::failed(format!("执行 CRNN 识别失败：{e}")))?;
            let (_, rec_first) = rec_outputs
                .iter()
                .next()
                .ok_or_else(|| EngineError::failed("CRNN 未返回输出张量"))?;
            let (rec_shape, rec_data) = rec_first
                .try_extract_tensor::<f32>()
                .map_err(|e| EngineError::failed(format!("提取 CRNN 输出张量失败：{e}")))?;
            let (seq_len, num_classes) = match rec_shape.as_ref() {
                [1, t, c] if *t > 0 && *c > 0 => (*t as usize, *c as usize),
                [t, c] if *t > 0 && *c > 0 => (*t as usize, *c as usize),
                other => {
                    return Err(EngineError::validation(format!(
                        "不支持的 CRNN 输出形状：{other:?}"
                    )));
                }
            };
            let (raw_text, conf) = ctc_greedy_decode(rec_data, seq_len, num_classes, &state.charset);
            let text = if opts.digits_only {
                filter_digits_only(&raw_text)
            } else {
                raw_text.trim().to_string()
            };
            if text.is_empty() {
                continue;
            }
            let x = ((roi_px.x as f32 + b.x * roi_px.w as f32) / frame_w).clamp(0.0, 1.0);
            let y = ((roi_px.y as f32 + b.y * roi_px.h as f32) / frame_h).clamp(0.0, 1.0);
            let w = ((b.w * roi_px.w as f32) / frame_w)
                .max(1e-5)
                .min(1.0 - x);
            let h = ((b.h * roi_px.h as f32) / frame_h)
                .max(1e-5)
                .min(1.0 - y);
            if let Ok(rect) = NormRect::new(x, y, w, h) {
                results.push(OcrLine {
                    text,
                    rect,
                    confidence: conf.clamp(0.0, 1.0),
                });
            }
        }

        Ok(results)
    }
}

/// 统一 OCR 识别器：若 `runtime_paths` 中同时具备有效的 `onnxruntime` 与 `ocr-pack`
/// 目录（含 `det.onnx`/`rec.onnx`/`keys.txt`），优先使用 PP-OCRv4 ONNX；若加载失败则自动回退到 Windows OCR。
pub struct CompositeOcrRecognizer {
    onnx: Option<OnnxPaddleOcrRecognizer>,
    windows: WindowsOcrRecognizer,
    degraded: std::sync::atomic::AtomicBool,
}

impl CompositeOcrRecognizer {
    pub fn from_runtime_paths(runtime_paths: &HashMap<String, String>) -> Self {
        let onnx = match (
            resolve_ort_dll(runtime_paths),
            resolve_ocr_pack_dir(runtime_paths),
        ) {
            (Ok(dll_path), Some(model_dir)) => {
                let candidate = OnnxPaddleOcrRecognizer::new(dll_path, model_dir);
                candidate.check_dependencies().ok().map(|_| candidate)
            }
            _ => None,
        };
        Self {
            onnx,
            windows: WindowsOcrRecognizer::new(),
            degraded: std::sync::atomic::AtomicBool::new(false),
        }
    }

    pub fn backend_name(&self) -> &'static str {
        if self.onnx.is_some() && !self.degraded.load(std::sync::atomic::Ordering::Acquire) {
            "onnx-ppocr"
        } else {
            "windows-ocr"
        }
    }
}

impl OcrRecognizer for CompositeOcrRecognizer {
    fn recognize(&self, frame: &Frame, region: Option<NormRect>) -> EngineResult<Vec<OcrLine>> {
        self.recognize_with_options(frame, region, &OcrOptions::default())
    }

    fn recognize_with_options(
        &self,
        frame: &Frame,
        region: Option<NormRect>,
        opts: &OcrOptions,
    ) -> EngineResult<Vec<OcrLine>> {
        if let Some(ref onnx) = self.onnx {
            if !self.degraded.load(std::sync::atomic::Ordering::Acquire) {
                match onnx.recognize_with_options(frame, region, opts) {
                    Ok(lines) => return Ok(lines),
                    Err(err)
                        if err.kind != crate::error::ErrorKind::Validation
                            && onnx
                                .loaded
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .is_none() =>
                    {
                        self.degraded
                            .store(true, std::sync::atomic::Ordering::Release);
                    }
                    Err(err) => return Err(err),
                }
            }
        }
        self.windows.recognize_with_options(frame, region, opts)
    }
}

fn resolve_ocr_pack_dir(runtime_paths: &HashMap<String, String>) -> Option<PathBuf> {
    let raw = runtime_paths
        .get("ocr-pack")
        .or_else(|| runtime_paths.get("ocr_pack"))
        .or_else(|| runtime_paths.get("ppocr"))
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let dir = PathBuf::from(raw);
    if has_paddle_ocr_files(&dir) {
        Some(dir)
    } else {
        None
    }
}

fn has_paddle_ocr_files(dir: &Path) -> bool {
    dir.join("det.onnx").is_file()
        && dir.join("rec.onnx").is_file()
        && dir.join("keys.txt").is_file()
}

/// 解析 PP-OCR `keys.txt` 字典（每行一个字符，末尾追加空格以对齐官方实现）。
pub fn parse_keys_dict(content: &str) -> Vec<String> {
    let mut dict: Vec<String> = content
        .lines()
        .map(|line| line.trim_end_matches('\r').to_string())
        .filter(|line| !line.is_empty())
        .collect();
    if !dict.is_empty() {
        dict.push(" ".to_string());
    }
    dict
}

/// DBNet 检测前处理：缩放至长边不超过 `max_side_len` 且宽高对齐到 32 的倍数，
/// 并做 RGB ImageNet 归一化（NCHW）。
pub fn dbnet_preprocess_bgra(
    bgra: &[u8],
    src_w: u32,
    src_h: u32,
    max_side_len: u32,
) -> (Vec<f32>, u32, u32) {
    let sw = src_w.max(1);
    let sh = src_h.max(1);
    let max_side = sw.max(sh);
    let ratio = if max_side_len > 0 && max_side > max_side_len {
        max_side_len as f32 / max_side as f32
    } else {
        1.0
    };
    let resize_w = align32(((sw as f32 * ratio).round() as u32).max(32));
    let resize_h = align32(((sh as f32 * ratio).round() as u32).max(32));

    let plane = resize_w as usize * resize_h as usize;
    let mut nchw = vec![0.0f32; 3 * plane];
    let sx_scale = sw as f32 / resize_w as f32;
    let sy_scale = sh as f32 / resize_h as f32;

    for dy in 0..resize_h {
        let fy = (dy as f32 + 0.5) * sy_scale - 0.5;
        let y0 = fy.floor().clamp(0.0, (sh - 1) as f32) as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let wy = (fy - y0 as f32).clamp(0.0, 1.0);
        for dx in 0..resize_w {
            let fx = (dx as f32 + 0.5) * sx_scale - 0.5;
            let x0 = fx.floor().clamp(0.0, (sw - 1) as f32) as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let wx = (fx - x0 as f32).clamp(0.0, 1.0);
            let rgb = bilinear_rgb_from_bgra(bgra, sw, x0, y0, x1, y1, wx, wy);
            let idx = dy as usize * resize_w as usize + dx as usize;
            nchw[idx] = (rgb[0] / 255.0 - IMAGENET_MEAN[0]) / IMAGENET_STD[0];
            nchw[plane + idx] = (rgb[1] / 255.0 - IMAGENET_MEAN[1]) / IMAGENET_STD[1];
            nchw[2 * plane + idx] = (rgb[2] / 255.0 - IMAGENET_MEAN[2]) / IMAGENET_STD[2];
        }
    }
    (nchw, resize_w, resize_h)
}

fn align32(v: u32) -> u32 {
    let rounded = ((v + 16) / 32) * 32;
    rounded.max(32)
}

/// DBNet 后处理：概率图阈值二值化 + 4 邻域连通域外接矩形 + unclip padding 还原到 `[0, 1]` 归一化坐标。
pub fn dbnet_extract_boxes(
    prob_map: &[f32],
    map_w: usize,
    map_h: usize,
    thresh: f32,
    box_thresh: f32,
    unclip_ratio: f32,
) -> Vec<DbBox> {
    if map_w == 0 || map_h == 0 || prob_map.len() < map_w * map_h {
        return Vec::new();
    }
    let total = map_w * map_h;
    let mut visited = vec![false; total];
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut boxes = Vec::new();

    for sy in 0..map_h {
        for sx in 0..map_w {
            let start = sy * map_w + sx;
            if visited[start] || prob_map[start] < thresh {
                continue;
            }
            visited[start] = true;
            stack.push((sx, sy));

            let mut min_x = sx;
            let mut max_x = sx;
            let mut min_y = sy;
            let mut max_y = sy;
            let mut prob_sum = 0.0f32;
            let mut count = 0usize;

            while let Some((x, y)) = stack.pop() {
                let idx = y * map_w + x;
                prob_sum += prob_map[idx];
                count += 1;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);

                if x > 0 {
                    let ni = idx - 1;
                    if !visited[ni] && prob_map[ni] >= thresh {
                        visited[ni] = true;
                        stack.push((x - 1, y));
                    }
                }
                if x + 1 < map_w {
                    let ni = idx + 1;
                    if !visited[ni] && prob_map[ni] >= thresh {
                        visited[ni] = true;
                        stack.push((x + 1, y));
                    }
                }
                if y > 0 {
                    let ni = idx - map_w;
                    if !visited[ni] && prob_map[ni] >= thresh {
                        visited[ni] = true;
                        stack.push((x, y - 1));
                    }
                }
                if y + 1 < map_h {
                    let ni = idx + map_w;
                    if !visited[ni] && prob_map[ni] >= thresh {
                        visited[ni] = true;
                        stack.push((x, y + 1));
                    }
                }
            }

            let bw = max_x - min_x + 1;
            let bh = max_y - min_y + 1;
            if bw < DB_MIN_BOX_SIZE || bh < DB_MIN_BOX_SIZE || count == 0 {
                continue;
            }
            let score = prob_sum / count as f32;
            if score < box_thresh {
                continue;
            }

            // Vatti unclip 矩形近似扩张：distance = area * unclip_ratio / perimeter
            let w_f = bw as f32;
            let h_f = bh as f32;
            let perimeter = 2.0 * (w_f + h_f);
            let pad = if perimeter > 0.0 && unclip_ratio > 0.0 {
                (w_f * h_f * unclip_ratio) / perimeter
            } else {
                0.0
            };

            let x1 = ((min_x as f32 - pad).max(0.0)) / map_w as f32;
            let y1 = ((min_y as f32 - pad).max(0.0)) / map_h as f32;
            let x2 = (((max_x + 1) as f32 + pad).min(map_w as f32)) / map_w as f32;
            let y2 = (((max_y + 1) as f32 + pad).min(map_h as f32)) / map_h as f32;
            if x2 > x1 && y2 > y1 {
                boxes.push(DbBox {
                    x: x1,
                    y: y1,
                    w: (x2 - x1).min(1.0 - x1),
                    h: (y2 - y1).min(1.0 - y1),
                    score,
                });
            }
        }
    }

    // 按阅读顺序（大致同行先按 x，不同行按 y）排序
    boxes.sort_by(|a, b| {
        let line_tol = (a.h.min(b.h) * 0.5).max(0.01);
        if (a.y - b.y).abs() <= line_tol {
            a.x.total_cmp(&b.x)
        } else {
            a.y.total_cmp(&b.y)
        }
    });
    boxes
}

fn db_box_to_roi_pixel_rect(b: DbBox, roi_w: u32, roi_h: u32) -> PixelRect {
    let x = ((b.x * roi_w as f32).floor() as u32).min(roi_w.saturating_sub(1));
    let y = ((b.y * roi_h as f32).floor() as u32).min(roi_h.saturating_sub(1));
    let right = (((b.x + b.w) * roi_w as f32).ceil() as u32).clamp(x + 1, roi_w.max(1));
    let bottom = (((b.y + b.h) * roi_h as f32).ceil() as u32).clamp(y + 1, roi_h.max(1));
    PixelRect {
        x,
        y,
        w: right - x,
        h: bottom - y,
    }
}

/// CRNN/SVTR 识别前处理：裁剪文本框按高 48 等比缩放，RGB 归一化到 `[-1, 1]`（NCHW）。
pub fn crnn_preprocess_crop(
    bgra: &[u8],
    src_w: u32,
    src_h: u32,
    crop: PixelRect,
) -> (Vec<f32>, u32) {
    let cw = crop.w.max(1).min(src_w.saturating_sub(crop.x).max(1));
    let ch = crop.h.max(1).min(src_h.saturating_sub(crop.y).max(1));
    let ratio = cw as f32 / ch as f32;
    let target_h = REC_IMG_HEIGHT;
    let target_w = ((target_h as f32 * ratio).ceil() as u32).clamp(target_h, REC_MAX_WIDTH);
    let plane = target_w as usize * target_h as usize;
    let mut nchw = vec![0.0f32; 3 * plane];

    let sx_scale = cw as f32 / target_w as f32;
    let sy_scale = ch as f32 / target_h as f32;
    for dy in 0..target_h {
        let fy = (dy as f32 + 0.5) * sy_scale - 0.5;
        let y0 = crop.y + (fy.floor().clamp(0.0, (ch - 1) as f32) as u32);
        let y1 = (y0 + 1).min(crop.y + ch - 1);
        let wy = (fy - (y0 - crop.y) as f32).clamp(0.0, 1.0);
        for dx in 0..target_w {
            let fx = (dx as f32 + 0.5) * sx_scale - 0.5;
            let x0 = crop.x + (fx.floor().clamp(0.0, (cw - 1) as f32) as u32);
            let x1 = (x0 + 1).min(crop.x + cw - 1);
            let wx = (fx - (x0 - crop.x) as f32).clamp(0.0, 1.0);
            let rgb = bilinear_rgb_from_bgra(bgra, src_w, x0, y0, x1, y1, wx, wy);
            let idx = dy as usize * target_w as usize + dx as usize;
            nchw[idx] = (rgb[0] / 255.0 - 0.5) / 0.5;
            nchw[plane + idx] = (rgb[1] / 255.0 - 0.5) / 0.5;
            nchw[2 * plane + idx] = (rgb[2] / 255.0 - 0.5) / 0.5;
        }
    }
    (nchw, target_w)
}

/// CTC 贪心解码：跳过 blank（索引 0）、合并相邻重复类别索引，并计算有效字符平均置信度。
/// 输入 `logits` 形状为 `[seq_len, num_classes]`（既兼容已 softmax 概率也兼容原始 logits）。
pub fn ctc_greedy_decode(
    logits: &[f32],
    seq_len: usize,
    num_classes: usize,
    charset: &[String],
) -> (String, f32) {
    if seq_len == 0 || num_classes == 0 || logits.len() < seq_len * num_classes {
        return (String::new(), 0.0);
    }
    let mut text = String::new();
    let mut score_sum = 0.0f32;
    let mut score_count = 0usize;
    let mut prev_idx = 0usize;

    for t in 0..seq_len {
        let row = &logits[t * num_classes..(t + 1) * num_classes];
        let mut best_idx = 0usize;
        let mut best_val = f32::NEG_INFINITY;
        let mut sum = 0.0f32;
        let mut all_unit = true;
        for (c, &v) in row.iter().enumerate() {
            if v > best_val {
                best_val = v;
                best_idx = c;
            }
            if !(0.0..=1.0).contains(&v) {
                all_unit = false;
            }
            sum += v;
        }
        let prob = if all_unit && (sum - 1.0).abs() < 0.05 {
            best_val
        } else {
            let exp_sum: f32 = row.iter().map(|&v| (v - best_val).exp()).sum();
            if exp_sum > 0.0 {
                1.0 / exp_sum
            } else {
                0.0
            }
        };

        if best_idx != 0 && best_idx != prev_idx {
            if let Some(ch) = charset.get(best_idx - 1) {
                text.push_str(ch);
                score_sum += prob;
                score_count += 1;
            }
        }
        prev_idx = best_idx;
    }

    let avg_conf = if score_count == 0 {
        0.0
    } else {
        score_sum / score_count as f32
    };
    (text, avg_conf)
}
