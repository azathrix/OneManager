//! 通用 ONNX 模型推理运行时（基于 `ort` 动态加载 `onnxruntime.dll`）：
//! 支持 YOLOv8/v11 目标检测与通用图像分类，不绑定任何特定游戏或类别名。

use super::{ocr_win::crop_frame_bgra, DetectOptions, Detection, ModelRuntime};
use crate::{
    error::{EngineError, EngineResult},
    frame::Frame,
    geometry::{NormRect, PixelRect},
    package::validate_safe_rel_path,
};
use ort::{
    environment::Environment,
    session::Session,
    value::Tensor,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

const DEFAULT_YOLO_SIZE: u32 = 640;
const DEFAULT_CLS_SIZE: u32 = 224;
const LETTERBOX_PAD_VALUE: f32 = 114.0 / 255.0;
const IMAGENET_MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const IMAGENET_STD: [f32; 3] = [0.229, 0.224, 0.225];

/// 进程级 ONNX Runtime 环境缓存（允许首次缺少 DLL 失败后，后续补齐 DLL 再重试）。
static ORT_ENV_STATE: OnceLock<Mutex<Option<(PathBuf, Environment)>>> = OnceLock::new();

/// 从 `runtime_paths` 解析 `onnxruntime.dll` 路径。
/// 支持直接指向 `onnxruntime.dll` 文件，或指向包含该 DLL 的目录。
pub fn resolve_ort_dll(runtime_paths: &HashMap<String, String>) -> EngineResult<PathBuf> {
    let raw = runtime_paths
        .get("onnxruntime")
        .or_else(|| runtime_paths.get("onnxruntime_dll"))
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            EngineError::dependency_missing(
                "缺少 ONNX Runtime 依赖（runtime_paths 未配置 onnxruntime）",
            )
        })?;
    let path = PathBuf::from(raw);
    let dll = if path.is_dir() {
        path.join("onnxruntime.dll")
    } else {
        path
    };
    if !dll.is_file() {
        return Err(EngineError::dependency_missing(format!(
            "缺少 ONNX Runtime 动态库：{}",
            dll.display()
        )));
    }
    Ok(dll)
}

/// 动态加载 `onnxruntime.dll` 并获取共享 `ort::Environment`。
/// 若 DLL 文件不存在或加载失败，返回 `EngineError::dependency_missing`。
pub(crate) fn ensure_ort_env(dll_path: &Path) -> EngineResult<Environment> {
    if !dll_path.is_file() {
        return Err(EngineError::dependency_missing(format!(
            "缺少 ONNX Runtime 动态库：{}",
            dll_path.display()
        )));
    }
    let cell = ORT_ENV_STATE.get_or_init(|| Mutex::new(None));
    let mut guard = cell.lock().unwrap_or_else(|e| e.into_inner());
    let requested = fs_canonical_or_raw(dll_path);
    if let Some((existing, env)) = guard.as_ref() {
        let bound = fs_canonical_or_raw(existing);
        if bound != requested {
            return Err(EngineError::failed(format!(
                "ONNX Runtime 已绑定到动态库 '{}'，无法切换到 '{}'",
                existing.display(),
                dll_path.display()
            )));
        }
        return Ok(env.clone());
    }
    let env = ort::init_from(dll_path)
        .map_err(|e| {
            EngineError::dependency_missing(format!(
                "无法加载 ONNX Runtime 动态库（{}）：{e}",
                dll_path.display()
            ))
        })?
        .with_name("om-engine")
        .build()
        .map_err(|e| EngineError::failed(format!("初始化 ONNX Runtime 环境失败：{e}")))?;
    *guard = Some((requested, env.clone()));
    Ok(env)
}

fn fs_canonical_or_raw(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// 基于 `ort` 的通用 ONNX 模型推理运行时，按 `model_id` 缓存已加载的 `Session`。
pub struct OrtModelRuntime {
    dll_path: Option<PathBuf>,
    model_dirs: Vec<PathBuf>,
    runtime_paths: HashMap<String, String>,
    sessions: Mutex<HashMap<String, Arc<Mutex<Session>>>>,
}

impl OrtModelRuntime {
    /// 显式指定 `onnxruntime.dll` 路径与模型搜索目录。
    pub fn new(
        dll_path: Option<PathBuf>,
        model_dirs: Vec<PathBuf>,
        runtime_paths: HashMap<String, String>,
    ) -> Self {
        Self {
            dll_path,
            model_dirs,
            runtime_paths,
            sessions: Mutex::new(HashMap::new()),
        }
    }

    /// 根据 `runtime_paths` 和可选的插件 `assets_dir` 构造运行时。
    pub fn from_paths(
        runtime_paths: &HashMap<String, String>,
        assets_dir: Option<&Path>,
    ) -> Self {
        let dll_path = resolve_ort_dll(runtime_paths).ok();
        let mut model_dirs = Vec::new();
        if let Some(assets) = assets_dir {
            model_dirs.push(assets.to_path_buf());
            let models_sub = assets.join("models");
            if models_sub.is_dir() {
                model_dirs.push(models_sub);
            }
        }
        Self::new(dll_path, model_dirs, runtime_paths.clone())
    }

    /// 查找 `model_id` 对应的 `.onnx` 模型文件路径。
    pub fn resolve_model_path(&self, model_id: &str) -> EngineResult<PathBuf> {
        let id = model_id.trim();
        if id.is_empty() {
            return Err(EngineError::validation("模型标识 model_id 不能为空"));
        }

        // 1. 优先查 runtime_paths[model_id]
        if let Some(raw) = self.runtime_paths.get(id).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            let p = PathBuf::from(raw);
            if p.is_file() {
                return Ok(p);
            }
            if p.is_dir() {
                for candidate in [format!("{id}.onnx"), "model.onnx".to_string()] {
                    let f = p.join(candidate);
                    if f.is_file() {
                        return Ok(f);
                    }
                }
            }
        }

        // 2. 在受限模型目录（如插件 assets/）中按安全相对路径查找
        let safe_id = validate_safe_rel_path(id, "model_id")?;
        let with_ext = if id.ends_with(".onnx") {
            safe_id.clone()
        } else {
            PathBuf::from(format!("{}.onnx", safe_id.to_string_lossy()))
        };
        for dir in &self.model_dirs {
            for rel in [&with_ext, &safe_id] {
                let candidate = dir.join(rel);
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
            let in_models = dir.join("models").join(&with_ext);
            if in_models.is_file() {
                return Ok(in_models);
            }
        }

        Err(EngineError::dependency_missing(format!(
            "缺少 ONNX 模型文件：{id}"
        )))
    }

    fn require_dll(&self) -> EngineResult<PathBuf> {
        if let Some(dll) = &self.dll_path {
            if dll.is_file() {
                return Ok(dll.clone());
            }
            return Err(EngineError::dependency_missing(format!(
                "缺少 ONNX Runtime 动态库：{}",
                dll.display()
            )));
        }
        resolve_ort_dll(&self.runtime_paths)
    }

    fn get_or_load_session(&self, model_id: &str) -> EngineResult<Arc<Mutex<Session>>> {
        // 即使缓存命中也要求运行库存在；首次加载则必须通过 DLL + 模型文件校验。
        let dll = self.require_dll()?;
        {
            let guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(sess) = guard.get(model_id) {
                return Ok(Arc::clone(sess));
            }
        }
        let model_path = self.resolve_model_path(model_id)?;
        let env = ensure_ort_env(&dll)?;
        let session = Session::builder(&env)
            .map_err(|e| EngineError::failed(format!("创建 ONNX SessionBuilder 失败：{e}")))?
            .commit_from_file(&model_path)
            .map_err(|e| {
                EngineError::failed(format!(
                    "加载 ONNX 模型失败（{}）：{e}",
                    model_path.display()
                ))
            })?;
        let arc = Arc::new(Mutex::new(session));
        let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(model_id.to_string(), Arc::clone(&arc));
        Ok(arc)
    }

    /// 通用 YOLOv8/v11 ONNX 目标检测推理管道。
    pub fn infer_detect(
        &self,
        model_id: &str,
        frame: &Frame,
        roi: Option<NormRect>,
        opts: &DetectOptions,
    ) -> EngineResult<Vec<Detection>> {
        if frame.width == 0 || frame.height == 0 {
            return Err(EngineError::validation("输入画面尺寸无效"));
        }
        let session_arc = self.get_or_load_session(model_id)?;
        let mut session = session_arc.lock().unwrap_or_else(|e| e.into_inner());

        let (in_h, in_w) = infer_input_hw(&session, DEFAULT_YOLO_SIZE, DEFAULT_YOLO_SIZE);
        let (roi_px, bgra) = crop_frame_bgra(frame, roi);
        let (nchw, lb) = letterbox_bgra_to_nchw(&bgra, roi_px.w, roi_px.h, in_w, in_h);

        let input_tensor = Tensor::from_array(([1usize, 3, in_h as usize, in_w as usize], nchw))
            .map_err(|e| EngineError::failed(format!("构造 YOLO 输入张量失败：{e}")))?;

        let outputs = session
            .run(ort::inputs![input_tensor])
            .map_err(|e| EngineError::failed(format!("执行 YOLO 推理失败：{e}")))?;
        let (_, first_output) = outputs
            .iter()
            .next()
            .ok_or_else(|| EngineError::failed("YOLO 模型未返回任何输出张量"))?;
        let (shape, data) = first_output
            .try_extract_tensor::<f32>()
            .map_err(|e| EngineError::failed(format!("提取 YOLO 输出张量失败：{e}")))?;

        let raw_boxes = decode_yolo_output(
            shape,
            data,
            opts.threshold,
            opts.iou_threshold,
            opts.max_results,
        )?;

        let mut detections = Vec::with_capacity(raw_boxes.len());
        for b in raw_boxes {
            if opts.class_id.is_some_and(|cid| b.class_id != cid) {
                continue;
            }
            if let Some(rect) = letterbox_box_to_frame_rect(
                b.x1,
                b.y1,
                b.x2,
                b.y2,
                &lb,
                roi_px,
                frame.width,
                frame.height,
            ) {
                let label = opts
                    .labels
                    .get(b.class_id as usize)
                    .cloned()
                    .unwrap_or_default();
                detections.push(Detection {
                    class_id: b.class_id,
                    label,
                    rect,
                    confidence: b.score,
                });
            }
        }
        Ok(detections)
    }

    /// 通用图像分类推理，返回按概率降序排列的 `(class_id, prob)` Top-K 列表。
    pub fn infer_classify(
        &self,
        model_id: &str,
        frame: &Frame,
        roi: Option<NormRect>,
        top_k: usize,
    ) -> EngineResult<Vec<(u32, f32)>> {
        if frame.width == 0 || frame.height == 0 {
            return Err(EngineError::validation("输入画面尺寸无效"));
        }
        let session_arc = self.get_or_load_session(model_id)?;
        let mut session = session_arc.lock().unwrap_or_else(|e| e.into_inner());

        let (in_h, in_w) = infer_input_hw(&session, DEFAULT_CLS_SIZE, DEFAULT_CLS_SIZE);
        let (roi_px, bgra) = crop_frame_bgra(frame, roi);
        let nchw = resize_bgra_to_nchw_imagenet(&bgra, roi_px.w, roi_px.h, in_w, in_h);

        let input_tensor = Tensor::from_array(([1usize, 3, in_h as usize, in_w as usize], nchw))
            .map_err(|e| EngineError::failed(format!("构造分类输入张量失败：{e}")))?;

        let outputs = session
            .run(ort::inputs![input_tensor])
            .map_err(|e| EngineError::failed(format!("执行分类推理失败：{e}")))?;
        let (_, first_output) = outputs
            .iter()
            .next()
            .ok_or_else(|| EngineError::failed("分类模型未返回任何输出张量"))?;
        let (_, logits) = first_output
            .try_extract_tensor::<f32>()
            .map_err(|e| EngineError::failed(format!("提取分类输出张量失败：{e}")))?;

        Ok(softmax_topk(logits, top_k.max(1)))
    }
}

impl ModelRuntime for OrtModelRuntime {
    fn detect(
        &self,
        frame: &Frame,
        model_id: &str,
        region: Option<NormRect>,
        threshold: f32,
    ) -> EngineResult<Vec<Detection>> {
        let opts = DetectOptions {
            threshold,
            ..DetectOptions::default()
        };
        self.infer_detect(model_id, frame, region, &opts)
    }

    fn detect_with_options(
        &self,
        frame: &Frame,
        model_id: &str,
        region: Option<NormRect>,
        opts: &DetectOptions,
    ) -> EngineResult<Vec<Detection>> {
        self.infer_detect(model_id, frame, region, opts)
    }

    fn classify(
        &self,
        frame: &Frame,
        model_id: &str,
        region: Option<NormRect>,
        top_k: usize,
    ) -> EngineResult<Vec<(u32, f32)>> {
        self.infer_classify(model_id, frame, region, top_k)
    }
}

fn infer_input_hw(session: &Session, default_h: u32, default_w: u32) -> (u32, u32) {
    if let Some(outlet) = session.inputs().first() {
        if let Some(shape) = outlet.dtype().tensor_shape() {
            if shape.len() == 4 {
                let h = shape[2];
                let w = shape[3];
                if h > 0 && w > 0 {
                    return (h as u32, w as u32);
                }
            }
        }
    }
    (default_h, default_w)
}

/// Letterbox 几何变换参数，用于将模型输入空间的预测框还原回源图像坐标系。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LetterboxTransform {
    pub scale: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub src_w: u32,
    pub src_h: u32,
    pub dst_w: u32,
    pub dst_h: u32,
}

/// 将 BGRA8 图像做等比 letterbox 缩放到 `(dst_w, dst_h)` 并输出 RGB `[0, 1]` NCHW 张量。
pub fn letterbox_bgra_to_nchw(
    bgra: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> (Vec<f32>, LetterboxTransform) {
    let sw = src_w.max(1);
    let sh = src_h.max(1);
    let dw = dst_w.max(1);
    let dh = dst_h.max(1);

    let scale = (dw as f32 / sw as f32).min(dh as f32 / sh as f32);
    let new_w = ((sw as f32 * scale).round() as u32).clamp(1, dw);
    let new_h = ((sh as f32 * scale).round() as u32).clamp(1, dh);
    let pad_x = ((dw - new_w) as f32) * 0.5;
    let pad_y = ((dh - new_h) as f32) * 0.5;
    let pad_left = pad_x.floor() as u32;
    let pad_top = pad_y.floor() as u32;

    let plane = dw as usize * dh as usize;
    let mut nchw = vec![LETTERBOX_PAD_VALUE; 3 * plane];

    for dy in 0..new_h {
        let fy = (dy as f32 + 0.5) / scale - 0.5;
        let y0 = fy.floor().clamp(0.0, (sh - 1) as f32) as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let wy = (fy - y0 as f32).clamp(0.0, 1.0);
        let out_y = (pad_top + dy) as usize;
        if out_y >= dh as usize {
            continue;
        }

        for dx in 0..new_w {
            let fx = (dx as f32 + 0.5) / scale - 0.5;
            let x0 = fx.floor().clamp(0.0, (sw - 1) as f32) as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let wx = (fx - x0 as f32).clamp(0.0, 1.0);
            let out_x = (pad_left + dx) as usize;
            if out_x >= dw as usize {
                continue;
            }

            let rgb = bilinear_rgb_from_bgra(bgra, sw, x0, y0, x1, y1, wx, wy);
            let idx = out_y * dw as usize + out_x;
            nchw[idx] = rgb[0] / 255.0;
            nchw[plane + idx] = rgb[1] / 255.0;
            nchw[2 * plane + idx] = rgb[2] / 255.0;
        }
    }

    (
        nchw,
        LetterboxTransform {
            scale,
            pad_x: pad_left as f32,
            pad_y: pad_top as f32,
            src_w: sw,
            src_h: sh,
            dst_w: dw,
            dst_h: dh,
        },
    )
}

/// 将 letterbox 输入空间的 `(x1, y1, x2, y2)` 框还原为整帧归一化坐标 `NormRect`。
#[allow(clippy::too_many_arguments)]
pub fn letterbox_box_to_frame_rect(
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    lb: &LetterboxTransform,
    roi_px: PixelRect,
    frame_w: u32,
    frame_h: u32,
) -> Option<NormRect> {
    if lb.scale <= 0.0 || frame_w == 0 || frame_h == 0 {
        return None;
    }
    let rx1 = ((x1 - lb.pad_x) / lb.scale).clamp(0.0, lb.src_w as f32);
    let ry1 = ((y1 - lb.pad_y) / lb.scale).clamp(0.0, lb.src_h as f32);
    let rx2 = ((x2 - lb.pad_x) / lb.scale).clamp(0.0, lb.src_w as f32);
    let ry2 = ((y2 - lb.pad_y) / lb.scale).clamp(0.0, lb.src_h as f32);
    if rx2 <= rx1 || ry2 <= ry1 {
        return None;
    }
    let fx1 = ((roi_px.x as f32 + rx1) / frame_w as f32).clamp(0.0, 1.0);
    let fy1 = ((roi_px.y as f32 + ry1) / frame_h as f32).clamp(0.0, 1.0);
    let fx2 = ((roi_px.x as f32 + rx2) / frame_w as f32).clamp(0.0, 1.0);
    let fy2 = ((roi_px.y as f32 + ry2) / frame_h as f32).clamp(0.0, 1.0);
    let w = (fx2 - fx1).min(1.0 - fx1);
    let h = (fy2 - fy1).min(1.0 - fy1);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    NormRect::new(fx1, fy1, w, h).ok()
}

/// 模型输入空间内的原始 YOLO 预测框。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawYoloBox {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub class_id: u32,
    pub score: f32,
}

/// 解码 YOLOv8/v11 输出张量（支持 `[1, 4+nc, N]` 与 `[1, N, 4+nc]`）并执行置信度过滤与按类 NMS。
pub fn decode_yolo_output(
    shape: &[i64],
    data: &[f32],
    conf_threshold: f32,
    iou_threshold: f32,
    max_results: usize,
) -> EngineResult<Vec<RawYoloBox>> {
    if max_results == 0 {
        return Ok(Vec::new());
    }
    let (d1, d2) = match shape {
        [1, a, b] if *a > 0 && *b > 0 => (*a as usize, *b as usize),
        [a, b] if *a > 0 && *b > 0 => (*a as usize, *b as usize),
        _ => {
            return Err(EngineError::validation(format!(
                "不支持的 YOLO 输出张量形状：{shape:?}"
            )));
        }
    };
    if data.len() < d1 * d2 {
        return Err(EngineError::validation("YOLO 输出张量元素数量与形状不匹配"));
    }

    // YOLOv8/v11 默认导出为 [1, 4+nc, N]（通道维通常远小于锚点数 N）；
    // 通道数至少为 5（4 + nc），若有一维 < 5 则另一维必为通道维。
    let channels_first = if d2 < 5 && d1 >= 5 {
        true
    } else if d1 < 5 && d2 >= 5 {
        false
    } else {
        d1 < d2
    };
    let (num_channels, num_preds) = if channels_first { (d1, d2) } else { (d2, d1) };
    if num_channels < 5 {
        return Err(EngineError::validation(format!(
            "YOLO 输出通道数过小（{num_channels}），期望至少 5（4 + nc）"
        )));
    }
    let num_classes = num_channels - 4;
    let get = |ch: usize, idx: usize| -> f32 {
        if channels_first {
            data[ch * num_preds + idx]
        } else {
            data[idx * num_channels + ch]
        }
    };

    let mut candidates = Vec::new();
    for i in 0..num_preds {
        let mut best_cls = 0usize;
        let mut best_score = f32::NEG_INFINITY;
        for c in 0..num_classes {
            let s = get(4 + c, i);
            if s > best_score {
                best_score = s;
                best_cls = c;
            }
        }
        if !best_score.is_finite() || best_score < conf_threshold {
            continue;
        }
        let cx = get(0, i);
        let cy = get(1, i);
        let w = get(2, i);
        let h = get(3, i);
        if ![cx, cy, w, h].iter().all(|v| v.is_finite()) || w <= 0.0 || h <= 0.0 {
            continue;
        }
        candidates.push(RawYoloBox {
            x1: cx - w * 0.5,
            y1: cy - h * 0.5,
            x2: cx + w * 0.5,
            y2: cy + h * 0.5,
            class_id: best_cls as u32,
            score: best_score,
        });
    }

    Ok(nms_by_class(candidates, iou_threshold, max_results))
}

/// 计算两个轴对齐边界框的 IoU。
pub fn box_iou(a: &RawYoloBox, b: &RawYoloBox) -> f32 {
    let ix1 = a.x1.max(b.x1);
    let iy1 = a.y1.max(b.y1);
    let ix2 = a.x2.min(b.x2);
    let iy2 = a.y2.min(b.y2);
    let iw = (ix2 - ix1).max(0.0);
    let ih = (iy2 - iy1).max(0.0);
    let inter = iw * ih;
    if inter <= 0.0 {
        return 0.0;
    }
    let area_a = (a.x2 - a.x1).max(0.0) * (a.y2 - a.y1).max(0.0);
    let area_b = (b.x2 - b.x1).max(0.0) * (b.y2 - b.y1).max(0.0);
    let union = area_a + area_b - inter;
    if union <= 0.0 {
        0.0
    } else {
        inter / union
    }
}

/// 按类别独立执行非极大值抑制，并按置信度降序截断到 `max_results`。
pub fn nms_by_class(
    mut boxes: Vec<RawYoloBox>,
    iou_threshold: f32,
    max_results: usize,
) -> Vec<RawYoloBox> {
    boxes.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<RawYoloBox> = Vec::new();
    for candidate in boxes {
        let suppressed = kept.iter().any(|k| {
            k.class_id == candidate.class_id && box_iou(k, &candidate) > iou_threshold
        });
        if !suppressed {
            kept.push(candidate);
            if kept.len() >= max_results {
                break;
            }
        }
    }
    kept
}

/// 对分类模型输出 logits 计算数值稳定的 Softmax 并返回前 `top_k` 个 `(class_id, prob)`。
pub fn softmax_topk(logits: &[f32], top_k: usize) -> Vec<(u32, f32)> {
    if logits.is_empty() || top_k == 0 {
        return Vec::new();
    }
    let max_val = logits
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .fold(f32::NEG_INFINITY, f32::max);
    if !max_val.is_finite() {
        return Vec::new();
    }
    let exps: Vec<f32> = logits
        .iter()
        .map(|&v| if v.is_finite() { (v - max_val).exp() } else { 0.0 })
        .collect();
    let sum: f32 = exps.iter().sum();
    if sum <= 0.0 {
        return Vec::new();
    }
    let mut probs: Vec<(u32, f32)> = exps
        .into_iter()
        .enumerate()
        .map(|(i, e)| (i as u32, e / sum))
        .collect();
    probs.sort_by(|a, b| b.1.total_cmp(&a.1));
    probs.truncate(top_k);
    probs
}

/// 双线性插值采样 BGRA8 图像指定位置并输出 RGB `[0, 255]`。
#[allow(clippy::too_many_arguments)]
pub(crate) fn bilinear_rgb_from_bgra(
    bgra: &[u8],
    src_w: u32,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    wx: f32,
    wy: f32,
) -> [f32; 3] {
    let w = src_w as usize;
    let i00 = (y0 as usize * w + x0 as usize) * 4;
    let i10 = (y0 as usize * w + x1 as usize) * 4;
    let i01 = (y1 as usize * w + x0 as usize) * 4;
    let i11 = (y1 as usize * w + x1 as usize) * 4;

    let w00 = (1.0 - wx) * (1.0 - wy);
    let w10 = wx * (1.0 - wy);
    let w01 = (1.0 - wx) * wy;
    let w11 = wx * wy;

    let sample = |off: usize| -> f32 {
        bgra[i00 + off] as f32 * w00
            + bgra[i10 + off] as f32 * w10
            + bgra[i01 + off] as f32 * w01
            + bgra[i11 + off] as f32 * w11
    };
    // BGRA -> RGB
    [sample(2), sample(1), sample(0)]
}

fn resize_bgra_to_nchw_imagenet(
    bgra: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<f32> {
    let sw = src_w.max(1);
    let sh = src_h.max(1);
    let dw = dst_w.max(1);
    let dh = dst_h.max(1);
    let plane = dw as usize * dh as usize;
    let mut nchw = vec![0.0f32; 3 * plane];
    let sx_scale = sw as f32 / dw as f32;
    let sy_scale = sh as f32 / dh as f32;

    for dy in 0..dh {
        let fy = (dy as f32 + 0.5) * sy_scale - 0.5;
        let y0 = fy.floor().clamp(0.0, (sh - 1) as f32) as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let wy = (fy - y0 as f32).clamp(0.0, 1.0);
        for dx in 0..dw {
            let fx = (dx as f32 + 0.5) * sx_scale - 0.5;
            let x0 = fx.floor().clamp(0.0, (sw - 1) as f32) as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let wx = (fx - x0 as f32).clamp(0.0, 1.0);
            let rgb = bilinear_rgb_from_bgra(bgra, sw, x0, y0, x1, y1, wx, wy);
            let idx = dy as usize * dw as usize + dx as usize;
            nchw[idx] = (rgb[0] / 255.0 - IMAGENET_MEAN[0]) / IMAGENET_STD[0];
            nchw[plane + idx] = (rgb[1] / 255.0 - IMAGENET_MEAN[1]) / IMAGENET_STD[1];
            nchw[2 * plane + idx] = (rgb[2] / 255.0 - IMAGENET_MEAN[2]) / IMAGENET_STD[2];
        }
    }
    nchw
}
