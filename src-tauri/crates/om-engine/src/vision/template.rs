//! 纯 Rust 模板匹配：支持 ROI 裁剪、跨分辨率双线性缩放、Alpha 掩码、粗精两级 NCC 与 NMS。

use super::{
    preprocess::{apply_preprocess_bgra, apply_preprocess_rgba, ImagePreprocess},
    TemplateMatcher,
};
use crate::{
    error::{EngineError, EngineResult},
    frame::Frame,
    geometry::{NormRect, PixelRect},
};
use image::ImageFormat;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};

/// 模板匹配命中结果（归一化坐标）。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchHit {
    pub rect: NormRect,
    pub score: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f32>,
}

/// 模板匹配高级选项（完全与游戏无关）。
#[derive(Clone, Debug, Default)]
pub struct TemplateMatchOptions {
    pub region: Option<NormRect>,
    pub threshold: f32,
    pub max_results: usize,
    pub use_gray_scale: bool,
    pub h_variance: f32,
    pub v_variance: f32,
    pub scale: Option<f32>,
    pub target_height: Option<u32>,
    pub template_crop: Option<NormRect>,
    pub frame_preprocess: Option<ImagePreprocess>,
    pub template_preprocess: Option<ImagePreprocess>,
    pub angles: Option<Vec<f32>>,
}

impl TemplateMatchOptions {
    pub fn basic(region: Option<NormRect>, threshold: f32, max_results: usize) -> Self {
        Self {
            region,
            threshold,
            max_results,
            ..Default::default()
        }
    }
}

static NEXT_TEMPLATE_ID: AtomicU64 = AtomicU64::new(1);
const MAX_PREPARED_CACHE: usize = 512;

/// 内存中的模板图像（RGBA8 像素、参考分辨率与缓存 ID）。
#[derive(Clone, Debug)]
pub struct TemplateImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub ref_width: u32,
    pub ref_height: u32,
    cache_id: u64,
}

impl TemplateImage {
    /// 从 PNG 字节流加载模板，默认参考分辨率为 1920×1080。
    pub fn from_png_bytes(bytes: &[u8]) -> EngineResult<Self> {
        Self::from_png_bytes_with_ref(bytes, DEFAULT_REF_WIDTH, DEFAULT_REF_HEIGHT)
    }

    /// 从 PNG 字节流加载模板，并指定参考分辨率。
    pub fn from_png_bytes_with_ref(
        bytes: &[u8],
        ref_width: u32,
        ref_height: u32,
    ) -> EngineResult<Self> {
        let img = image::load_from_memory_with_format(bytes, ImageFormat::Png)
            .map_err(|e| EngineError::validation(format!("模板 PNG 解码失败：{e}")))?;
        let rgba = img.into_rgba8();
        let (width, height) = rgba.dimensions();
        Self::from_rgba(width, height, rgba.into_raw(), ref_width, ref_height)
    }

    /// 从本地 PNG 文件加载模板，默认参考分辨率为 1920×1080。
    pub fn from_file(path: &Path) -> EngineResult<Self> {
        Self::from_file_with_ref(path, DEFAULT_REF_WIDTH, DEFAULT_REF_HEIGHT)
    }

    /// 从本地 PNG 文件加载模板，并指定参考分辨率。
    pub fn from_file_with_ref(path: &Path, ref_width: u32, ref_height: u32) -> EngineResult<Self> {
        let bytes = fs::read(path)
            .map_err(|e| EngineError::validation(format!("读取模板文件失败：{e}")))?;
        Self::from_png_bytes_with_ref(&bytes, ref_width, ref_height)
    }

    /// 由原始 RGBA8 像素构造模板图像。
    pub fn from_rgba(
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        ref_width: u32,
        ref_height: u32,
    ) -> EngineResult<Self> {
        if width == 0 || height == 0 || rgba.len() != width as usize * height as usize * 4 {
            return Err(EngineError::validation("模板尺寸与 RGBA 数据不一致"));
        }
        if ref_width == 0 || ref_height == 0 {
            return Err(EngineError::validation("模板参考分辨率必须大于 0"));
        }
        Ok(Self {
            width,
            height,
            rgba,
            ref_width,
            ref_height,
            cache_id: NEXT_TEMPLATE_ID.fetch_add(1, Ordering::Relaxed),
        })
    }

    /// 返回设置了新参考分辨率的副本。
    pub fn with_ref_size(mut self, ref_width: u32, ref_height: u32) -> EngineResult<Self> {
        if ref_width == 0 || ref_height == 0 {
            return Err(EngineError::validation("模板参考分辨率必须大于 0"));
        }
        self.ref_width = ref_width;
        self.ref_height = ref_height;
        Ok(self)
    }

    /// 从当前模板裁切出子区域（用于仅匹配图标局部，如上半部分）。
    pub fn crop_norm(&self, crop: NormRect) -> EngineResult<Self> {
        let px = crop.to_pixel(self.width, self.height);
        if px.w == 0 || px.h == 0 {
            return Err(EngineError::validation("模板裁剪区域为空"));
        }
        let mut out = Vec::with_capacity(px.w as usize * px.h as usize * 4);
        for y in px.y..(px.y + px.h) {
            let start = (y as usize * self.width as usize + px.x as usize) * 4;
            let row_len = px.w as usize * 4;
            out.extend_from_slice(&self.rgba[start..start + row_len]);
        }
        Self::from_rgba(px.w, px.h, out, self.ref_width, self.ref_height)
    }

    fn compute_target_size(
        &self,
        frame_w: u32,
        frame_h: u32,
        explicit_scale: Option<f32>,
    ) -> (u32, u32) {
        let scale = if let Some(s) = explicit_scale.filter(|s| s.is_finite() && *s > 0.0) {
            s as f64
        } else {
            (frame_w as f64 / self.ref_width as f64)
                .min(frame_h as f64 / self.ref_height as f64)
        };
        let target_w = (self.width as f64 * scale).round().max(1.0) as u32;
        let target_h = (self.height as f64 * scale).round().max(1.0) as u32;
        if target_w.abs_diff(self.width) <= 1 && target_h.abs_diff(self.height) <= 1 {
            (self.width, self.height)
        } else {
            (target_w, target_h)
        }
    }
}

/// 默认参考分辨率宽度（16:9 1080p）。
pub const DEFAULT_REF_WIDTH: u32 = 1920;
/// 默认参考分辨率高度（16:9 1080p）。
pub const DEFAULT_REF_HEIGHT: u32 = 1080;

/// 有效模板像素的最低 Alpha 阈值（小于 128 视为透明掩码，跳过匹配计算）。
const ALPHA_MASK_THRESHOLD: u8 = 128;
/// NMS 重叠抑制 IoU 阈值。
const NMS_IOU_THRESHOLD: f32 = 0.3;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct PreparedCacheKey {
    template_id: u64,
    src_w: u32,
    src_h: u32,
    target_w: u32,
    target_h: u32,
    crop_bits: Option<[u32; 4]>,
    preprocess_key: String,
    use_gray_scale: bool,
    angle_bits: Option<u32>,
}

struct CachedPrepared {
    tpl_rgba: Vec<u8>,
    rgb_tpl: Option<PreparedTemplate>,
    luma_tpl: Option<PreparedLumaTemplate>,
    width: usize,
    height: usize,
}

/// 纯 Rust 粗精两级 NCC 模板匹配器（带缩放/预处理模板缓存，无 OpenCV 依赖）。
#[derive(Clone, Default)]
pub struct PureRustTemplateMatcher {
    cache: Arc<Mutex<HashMap<PreparedCacheKey, Arc<CachedPrepared>>>>,
}

impl std::fmt::Debug for PureRustTemplateMatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let len = self.cache.lock().map(|m| m.len()).unwrap_or(0);
        f.debug_struct("PureRustTemplateMatcher")
            .field("cached_templates", &len)
            .finish()
    }
}

impl PureRustTemplateMatcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// 兼容入口：对 `TemplateImage` 执行基础模板匹配。
    pub fn match_image(
        &self,
        frame: &Frame,
        template: &TemplateImage,
        region: Option<NormRect>,
        threshold: f32,
        max_results: usize,
    ) -> EngineResult<Vec<MatchHit>> {
        self.match_with_options(
            frame,
            template,
            &TemplateMatchOptions::basic(region, threshold, max_results),
        )
    }

    /// 带完整选项执行模板匹配（支持灰度、容差扩展、显式缩放、预处理、旋转与缓存）。
    pub fn match_with_options(
        &self,
        frame: &Frame,
        template: &TemplateImage,
        opts: &TemplateMatchOptions,
    ) -> EngineResult<Vec<MatchHit>> {
        let (hits, _) = self.match_with_options_best(frame, template, opts, true)?;
        Ok(hits)
    }

    /// 同 `match_with_options`，并额外返回最高匹配分数（即使低于阈值）。
    pub fn match_with_options_best(
        &self,
        frame: &Frame,
        template: &TemplateImage,
        opts: &TemplateMatchOptions,
        use_cache: bool,
    ) -> EngineResult<(Vec<MatchHit>, f32)> {
        if !opts.threshold.is_finite() || !(0.0..=1.0).contains(&opts.threshold) {
            return Err(EngineError::validation("匹配阈值必须在 [0.0, 1.0] 范围内"));
        }
        if opts.h_variance < 0.0
            || opts.v_variance < 0.0
            || !opts.h_variance.is_finite()
            || !opts.v_variance.is_finite()
        {
            return Err(EngineError::validation("模板容差 variance 必须为非负有限数"));
        }
        if let Some(ref pre) = opts.frame_preprocess {
            pre.validate()?;
        }
        if let Some(ref pre) = opts.template_preprocess {
            pre.validate()?;
        }
        if opts.max_results == 0 || frame.width == 0 || frame.height == 0 {
            return Ok((Vec::new(), 0.0));
        }

        let roi_px = resolve_roi_with_variance(
            frame.width,
            frame.height,
            opts.region,
            opts.h_variance,
            opts.v_variance,
        );
        if roi_px.w == 0 || roi_px.h == 0 {
            return Ok((Vec::new(), 0.0));
        }

        // 仅提取并预处理一次搜索 ROI；当 target_height < frame.height 时按帧高比例等比缩小
        // 搜索 ROI 与模板坐标空间（而非把小模板放大到 target_height 像素）。
        let raw_roi_rgb = extract_roi_rgb_with_preprocess(
            frame,
            roi_px,
            opts.frame_preprocess.as_ref(),
        );
        let (eff_frame_w, eff_frame_h, roi_rgb, roi_w, roi_h) =
            if let Some(th) = opts.target_height.filter(|h| *h > 0 && *h < frame.height) {
                let down = th as f64 / frame.height as f64;
                let efw = (frame.width as f64 * down).round().max(1.0) as u32;
                let dw = (roi_px.w as f64 * down).round().max(1.0) as u32;
                let dh = (roi_px.h as f64 * down).round().max(1.0) as u32;
                let scaled = if dw == roi_px.w && dh == roi_px.h {
                    raw_roi_rgb
                } else {
                    resize_bilinear_rgb(&raw_roi_rgb, roi_px.w, roi_px.h, dw, dh)
                };
                (efw, th, scaled, dw as usize, dh as usize)
            } else {
                (
                    frame.width,
                    frame.height,
                    raw_roi_rgb,
                    roi_px.w as usize,
                    roi_px.h as usize,
                )
            };
        let roi_luma = if opts.use_gray_scale {
            Some(rgb_to_luma(&roi_rgb))
        } else {
            None
        };

        let angle_list: Vec<Option<f32>> = match opts.angles.as_ref() {
            Some(list) if !list.is_empty() => list.iter().copied().map(Some).collect(),
            _ => vec![None],
        };

        let mut all_hits: Vec<(usize, usize, usize, usize, f32, Option<f32>)> = Vec::new();
        let mut best_overall = 0.0f32;

        for angle in angle_list {
            let cached =
                self.get_or_prepare_template(template, eff_frame_w, eff_frame_h, opts, angle, use_cache)?;
            if cached.width > roi_w || cached.height > roi_h {
                continue;
            }
            let (raw_hits, best) = if opts.use_gray_scale {
                let Some(ref luma_tpl) = cached.luma_tpl else {
                    continue;
                };
                let luma_img = roi_luma.as_deref().expect("luma prepared");
                match_luma_roi(luma_img, roi_w, roi_h, luma_tpl, opts.threshold)
            } else {
                let Some(ref rgb_tpl) = cached.rgb_tpl else {
                    continue;
                };
                let search_w = roi_w - rgb_tpl.width + 1;
                let search_h = roi_h - rgb_tpl.height + 1;
                if should_use_coarse_to_fine(search_w, search_h, rgb_tpl.width, rgb_tpl.height) {
                    match_coarse_to_fine_with_best(
                        &roi_rgb,
                        roi_w,
                        roi_h,
                        &cached.tpl_rgba,
                        rgb_tpl,
                        opts.threshold,
                        opts.max_results,
                    )
                } else {
                    match_full_roi_with_best(&roi_rgb, roi_w, roi_h, rgb_tpl, opts.threshold)
                }
            };
            if best > best_overall {
                best_overall = best;
            }
            for (rx, ry, score) in raw_hits {
                all_hits.push((rx, ry, cached.width, cached.height, score, angle));
            }
        }

        let suppressed = apply_nms_ex(all_hits, opts.max_results);
        let inv_x = roi_px.w as f64 / roi_w as f64;
        let inv_y = roi_px.h as f64 / roi_h as f64;
        let mut out = Vec::with_capacity(suppressed.len());
        for (rx, ry, w, h, score, angle) in suppressed {
            let abs_x = roi_px.x as f64 + rx as f64 * inv_x;
            let abs_y = roi_px.y as f64 + ry as f64 * inv_y;
            let rect = NormRect::from_ref(
                abs_x,
                abs_y,
                w as f64 * inv_x,
                h as f64 * inv_y,
                frame.width as f64,
                frame.height as f64,
            )?;
            out.push(MatchHit { rect, score, angle });
        }
        Ok((out, best_overall))
    }

    /// 直接从帧内裁切 `src_box` 作为动态模板并在 `search_box` 内匹配。
    pub fn match_crop(
        &self,
        frame: &Frame,
        src_box: NormRect,
        search_box: Option<NormRect>,
        opts: &TemplateMatchOptions,
    ) -> EngineResult<(Vec<MatchHit>, f32)> {
        self.match_crop_in(frame, frame, src_box, search_box, opts, None)
    }

    /// 从 `src_frame` 裁切 `src_box` 作为动态模板，在 `haystack_frame` 的 `search_box` 内匹配。
    /// `circle_hole_ratio` 为 `Some(r)`（`r > 1.0`）时，仅保留内接圆且挖除中心 `(w/r, h/r)` 矩形的 Alpha 掩码区域。
    pub fn match_crop_in(
        &self,
        haystack_frame: &Frame,
        src_frame: &Frame,
        src_box: NormRect,
        search_box: Option<NormRect>,
        opts: &TemplateMatchOptions,
        circle_hole_ratio: Option<f32>,
    ) -> EngineResult<(Vec<MatchHit>, f32)> {
        let px = src_box.to_pixel(src_frame.width, src_frame.height);
        if px.w == 0 || px.h == 0 {
            return Ok((Vec::new(), 0.0));
        }
        let mut rgba = Vec::with_capacity(px.w as usize * px.h as usize * 4);
        let use_ring_mask = circle_hole_ratio.filter(|r| r.is_finite() && *r > 1.0);
        let cx = (px.w / 2) as f32;
        let cy = (px.h / 2) as f32;
        let radius = (px.w.min(px.h) / 2) as f32;
        let r2 = radius * radius;
        let (hx1, hx2, hy1, hy2) = if let Some(ratio) = use_ring_mask {
            let rw = ((px.w as f32) / ratio).round().max(0.0) as i32;
            let rh = ((px.h as f32) / ratio).round().max(0.0) as i32;
            let x1 = (px.w / 2) as i32 - rw / 2;
            let y1 = (px.h / 2) as i32 - rh / 2;
            (x1, x1 + rw, y1, y1 + rh)
        } else {
            (0, 0, 0, 0)
        };
        for dy in 0..px.h {
            let y = px.y + dy;
            let row = y as usize * src_frame.width as usize * 4;
            for dx in 0..px.w {
                let x = px.x + dx;
                let idx = row + x as usize * 4;
                let alpha = if use_ring_mask.is_some() {
                    let fx = dx as f32 - cx;
                    let fy = dy as f32 - cy;
                    let in_circle = (fx * fx + fy * fy) <= r2;
                    let ix = dx as i32;
                    let iy = dy as i32;
                    let in_hole = ix >= hx1 && ix <= hx2 && iy >= hy1 && iy <= hy2;
                    if in_circle && !in_hole {
                        255
                    } else {
                        0
                    }
                } else {
                    255
                };
                rgba.extend_from_slice(&[
                    src_frame.bgra[idx + 2],
                    src_frame.bgra[idx + 1],
                    src_frame.bgra[idx],
                    alpha,
                ]);
            }
        }
        let tpl = TemplateImage::from_rgba(px.w, px.h, rgba, src_frame.width, src_frame.height)?;
        let mut effective = opts.clone();
        if effective.region.is_none() {
            effective.region = search_box;
        }
        // 动态裁切模板不写入缓存，避免无限增长。
        self.match_with_options_best(haystack_frame, &tpl, &effective, false)
    }

    fn get_or_prepare_template(
        &self,
        template: &TemplateImage,
        frame_w: u32,
        frame_h: u32,
        opts: &TemplateMatchOptions,
        angle: Option<f32>,
        use_cache: bool,
    ) -> EngineResult<Arc<CachedPrepared>> {
        let effective_tpl = match opts.template_crop {
            Some(c) => Some(template.crop_norm(c)?),
            None => None,
        };
        let src = effective_tpl.as_ref().unwrap_or(template);
        let (target_w, target_h) = src.compute_target_size(
            frame_w,
            frame_h,
            opts.scale,
        );
        let preprocess_key = opts
            .template_preprocess
            .as_ref()
            .map(ImagePreprocess::cache_key)
            .unwrap_or_default();
        let key = PreparedCacheKey {
            template_id: template.cache_id,
            src_w: src.width,
            src_h: src.height,
            target_w,
            target_h,
            crop_bits: opts
                .template_crop
                .map(|c| [c.x.to_bits(), c.y.to_bits(), c.w.to_bits(), c.h.to_bits()]),
            preprocess_key,
            use_gray_scale: opts.use_gray_scale,
            angle_bits: angle.map(|a| a.rem_euclid(360.0).to_bits()),
        };

        if use_cache {
            let guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(hit) = guard.get(&key) {
                return Ok(Arc::clone(hit));
            }
        }

        let (mut cur_w, mut cur_h, mut rgba) = if target_w == src.width && target_h == src.height {
            (src.width, src.height, src.rgba.clone())
        } else {
            (
                target_w,
                target_h,
                resize_bilinear_rgba(&src.rgba, src.width, src.height, target_w, target_h),
            )
        };

        if let Some(deg) = angle {
            if deg.rem_euclid(360.0).abs() > 1e-3 && (360.0 - deg.rem_euclid(360.0)).abs() > 1e-3 {
                let (rw, rh, rotated) = rotate_rgba_bilinear(&rgba, cur_w, cur_h, deg);
                cur_w = rw;
                cur_h = rh;
                rgba = rotated;
            }
        }

        if let Some(ref pre) = opts.template_preprocess {
            rgba = apply_preprocess_rgba(&rgba, cur_w, cur_h, pre);
        }

        let (rgb_tpl, luma_tpl) = if opts.use_gray_scale {
            (
                None,
                PreparedLumaTemplate::from_rgba(cur_w as usize, cur_h as usize, &rgba),
            )
        } else {
            (
                Some(PreparedTemplate::from_rgba(cur_w as usize, cur_h as usize, &rgba)?),
                None,
            )
        };

        let prepared = Arc::new(CachedPrepared {
            tpl_rgba: rgba,
            rgb_tpl,
            luma_tpl,
            width: cur_w as usize,
            height: cur_h as usize,
        });

        if use_cache {
            let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if guard.len() >= MAX_PREPARED_CACHE {
                guard.clear();
            }
            guard.insert(key, Arc::clone(&prepared));
        }

        Ok(prepared)
    }

    /// 直接从 PNG 字节流执行多目标模板匹配。
    pub fn match_png_bytes(
        &self,
        frame: &Frame,
        png_bytes: &[u8],
        ref_size: Option<(u32, u32)>,
        region: Option<NormRect>,
        threshold: f32,
        max_results: usize,
    ) -> EngineResult<Vec<MatchHit>> {
        let (rw, rh) = ref_size.unwrap_or((DEFAULT_REF_WIDTH, DEFAULT_REF_HEIGHT));
        let tpl = TemplateImage::from_png_bytes_with_ref(png_bytes, rw, rh)?;
        self.match_image(frame, &tpl, region, threshold, max_results)
    }
}

impl TemplateMatcher for PureRustTemplateMatcher {
    fn match_template(
        &self,
        frame: &Frame,
        template_bytes: &[u8],
        region: Option<NormRect>,
        threshold: f32,
    ) -> EngineResult<Option<MatchHit>> {
        let hits = self.match_png_bytes(frame, template_bytes, None, region, threshold, 1)?;
        Ok(hits.into_iter().next())
    }
}

/// 带 Alpha 掩码的稀疏有效像素。
struct SparsePixel {
    dx: usize,
    dy: usize,
    tr: f32,
    tg: f32,
    tb: f32,
    r: f32,
    g: f32,
    b: f32,
}

/// 预处理的模板数据结构（已去均值与掩码过滤）。
struct PreparedTemplate {
    width: usize,
    height: usize,
    /// 是否所有像素均不透明（无掩码时走连续行扫描快路径）。
    dense: bool,
    /// 有效像素数量。
    count: usize,
    /// 模板去均值后的 RGB 向量（当 `dense == true` 时长度为 `width * height * 3`）。
    dense_zero_mean: Vec<f32>,
    /// 稀疏有效像素（当 `dense == false` 时使用）。
    sparse: Vec<SparsePixel>,
    /// 模板能量 `sqrt(sum(t^2))`。
    norm_t: f32,
    /// 模板平均 RGB（供低方差纯色模板退化匹配使用）。
    mean_rgb: [f32; 3],
}

impl PreparedTemplate {
    fn from_rgba(width: usize, height: usize, rgba: &[u8]) -> EngineResult<Self> {
        let total = width * height;
        let mut count = 0usize;
        let mut sum_r = 0.0f64;
        let mut sum_g = 0.0f64;
        let mut sum_b = 0.0f64;

        for px in rgba.as_chunks::<4>().0 {
            if px[3] >= ALPHA_MASK_THRESHOLD {
                count += 1;
                sum_r += px[0] as f64;
                sum_g += px[1] as f64;
                sum_b += px[2] as f64;
            }
        }
        if count == 0 {
            return Err(EngineError::validation("模板所有像素均被 Alpha 掩码忽略"));
        }

        let mean_r = (sum_r / count as f64) as f32;
        let mean_g = (sum_g / count as f64) as f32;
        let mean_b = (sum_b / count as f64) as f32;
        let dense = count == total;

        let mut energy = 0.0f64;
        let mut dense_zero_mean = Vec::new();
        let mut sparse = Vec::new();

        if dense {
            dense_zero_mean.reserve(total * 3);
            for px in rgba.as_chunks::<4>().0 {
                let tr = px[0] as f32 - mean_r;
                let tg = px[1] as f32 - mean_g;
                let tb = px[2] as f32 - mean_b;
                energy += (tr * tr + tg * tg + tb * tb) as f64;
                dense_zero_mean.push(tr);
                dense_zero_mean.push(tg);
                dense_zero_mean.push(tb);
            }
        } else {
            sparse.reserve(count);
            for dy in 0..height {
                let row = dy * width;
                for dx in 0..width {
                    let idx = (row + dx) * 4;
                    if rgba[idx + 3] >= ALPHA_MASK_THRESHOLD {
                        let r = rgba[idx] as f32;
                        let g = rgba[idx + 1] as f32;
                        let b = rgba[idx + 2] as f32;
                        let tr = r - mean_r;
                        let tg = g - mean_g;
                        let tb = b - mean_b;
                        energy += (tr * tr + tg * tg + tb * tb) as f64;
                        sparse.push(SparsePixel {
                            dx,
                            dy,
                            tr,
                            tg,
                            tb,
                            r,
                            g,
                            b,
                        });
                    }
                }
            }
        }

        Ok(Self {
            width,
            height,
            dense,
            count,
            dense_zero_mean,
            sparse,
            norm_t: energy.sqrt() as f32,
            mean_rgb: [mean_r, mean_g, mean_b],
        })
    }

    /// 计算 ROI 中 `(ox, oy)` 位置的精确 3 通道 ZNCC 分数（[-1, 1]，截断至 [0, 1]）。
    #[inline]
    fn score_rgb(&self, roi_rgb: &[u8], roi_w: usize, ox: usize, oy: usize) -> f32 {
        let inv_n = 1.0f32 / self.count as f32;
        // 低方差纯色模板：退化为平均绝对色差相似度，避免除零。
        if self.norm_t < 1e-3 {
            let mut diff_sum = 0.0f32;
            if self.dense {
                for dy in 0..self.height {
                    let row_start = ((oy + dy) * roi_w + ox) * 3;
                    let row = &roi_rgb[row_start..row_start + self.width * 3];
                    for px in row.as_chunks::<3>().0 {
                        diff_sum += (px[0] as f32 - self.mean_rgb[0]).abs()
                            + (px[1] as f32 - self.mean_rgb[1]).abs()
                            + (px[2] as f32 - self.mean_rgb[2]).abs();
                    }
                }
            } else {
                for sp in &self.sparse {
                    let idx = ((oy + sp.dy) * roi_w + (ox + sp.dx)) * 3;
                    diff_sum += (roi_rgb[idx] as f32 - sp.r).abs()
                        + (roi_rgb[idx + 1] as f32 - sp.g).abs()
                        + (roi_rgb[idx + 2] as f32 - sp.b).abs();
                }
            }
            let mad = diff_sum / (self.count as f32 * 3.0);
            return (1.0 - mad / 255.0).clamp(0.0, 1.0);
        }

        let mut dot = 0.0f32;
        let mut sr = 0.0f32;
        let mut sg = 0.0f32;
        let mut sb = 0.0f32;
        let mut sq = 0.0f32;

        if self.dense {
            let row_bytes = self.width * 3;
            for dy in 0..self.height {
                let img_off = ((oy + dy) * roi_w + ox) * 3;
                let tpl_off = dy * row_bytes;
                let img_row = &roi_rgb[img_off..img_off + row_bytes];
                let tpl_row = &self.dense_zero_mean[tpl_off..tpl_off + row_bytes];
                let mut i = 0;
                while i < row_bytes {
                    let r = img_row[i] as f32;
                    let g = img_row[i + 1] as f32;
                    let b = img_row[i + 2] as f32;
                    sr += r;
                    sg += g;
                    sb += b;
                    sq += r * r + g * g + b * b;
                    dot += r * tpl_row[i] + g * tpl_row[i + 1] + b * tpl_row[i + 2];
                    i += 3;
                }
            }
        } else {
            for sp in &self.sparse {
                let idx = ((oy + sp.dy) * roi_w + (ox + sp.dx)) * 3;
                let r = roi_rgb[idx] as f32;
                let g = roi_rgb[idx + 1] as f32;
                let b = roi_rgb[idx + 2] as f32;
                sr += r;
                sg += g;
                sb += b;
                sq += r * r + g * g + b * b;
                dot += r * sp.tr + g * sp.tg + b * sp.tb;
            }
        }

        let var_i = (sq - (sr * sr + sg * sg + sb * sb) * inv_n).max(0.0);
        let denom = self.norm_t * var_i.sqrt();
        if denom < 1e-6 {
            return 0.0;
        }
        (dot / denom).clamp(0.0, 1.0)
    }
}

/// 仅在搜索空间足够大时启用 2x 降采样粗搜 + 原图 ±2px 精搜。
fn should_use_coarse_to_fine(
    search_w: usize,
    search_h: usize,
    tpl_w: usize,
    tpl_h: usize,
) -> bool {
    tpl_w >= 8 && tpl_h >= 8 && search_w * search_h >= 256
}

fn match_luma_roi(
    roi_luma: &[f32],
    roi_w: usize,
    roi_h: usize,
    prepared: &PreparedLumaTemplate,
    threshold: f32,
) -> (Vec<(usize, usize, f32)>, f32) {
    let search_w = roi_w - prepared.width + 1;
    let search_h = roi_h - prepared.height + 1;
    let mut hits = Vec::new();
    let mut best = 0.0f32;
    for oy in 0..search_h {
        for ox in 0..search_w {
            let score = prepared.score(roi_luma, roi_w, ox, oy);
            if score > best {
                best = score;
            }
            if score >= threshold {
                hits.push((ox, oy, score));
            }
        }
    }
    (hits, best)
}

fn match_full_roi_with_best(
    roi_rgb: &[u8],
    roi_w: usize,
    roi_h: usize,
    prepared: &PreparedTemplate,
    threshold: f32,
) -> (Vec<(usize, usize, f32)>, f32) {
    let search_w = roi_w - prepared.width + 1;
    let search_h = roi_h - prepared.height + 1;
    let mut hits = Vec::new();
    let mut best = 0.0f32;
    for oy in 0..search_h {
        for ox in 0..search_w {
            let score = prepared.score_rgb(roi_rgb, roi_w, ox, oy);
            if score > best {
                best = score;
            }
            if score >= threshold {
                hits.push((ox, oy, score));
            }
        }
    }
    (hits, best)
}

/// 粗精两级 NCC（返回命中列表与精搜最高分）。
fn match_coarse_to_fine_with_best(
    roi_rgb: &[u8],
    roi_w: usize,
    roi_h: usize,
    tpl_rgba: &[u8],
    prepared: &PreparedTemplate,
    threshold: f32,
    max_results: usize,
) -> (Vec<(usize, usize, f32)>, f32) {
    let (c_roi_w, c_roi_h, c_roi_rgb) = downsample_2x_rgb(roi_rgb, roi_w, roi_h);
    let (c_tpl_w, c_tpl_h, c_tpl_rgba) = downsample_2x_rgba(tpl_rgba, prepared.width, prepared.height);
    if c_tpl_w == 0 || c_tpl_h == 0 || c_tpl_w > c_roi_w || c_tpl_h > c_roi_h {
        return match_full_roi_with_best(roi_rgb, roi_w, roi_h, prepared, threshold);
    }

    let c_search_w = c_roi_w - c_tpl_w + 1;
    let c_search_h = c_roi_h - c_tpl_h + 1;

    // 决定粗搜用灰度（快 3 倍）还是 RGB（当模板主要靠色相区分、灰度方差很小时）。
    let coarse_scores = match PreparedLumaTemplate::from_rgba(c_tpl_w, c_tpl_h, &c_tpl_rgba) {
        Some(luma_tpl) if luma_tpl.std_dev >= 4.0 => {
            let c_roi_luma = rgb_to_luma(&c_roi_rgb);
            let mut grid = vec![0.0f32; c_search_w * c_search_h];
            for cy in 0..c_search_h {
                for cx in 0..c_search_w {
                    grid[cy * c_search_w + cx] = luma_tpl.score(&c_roi_luma, c_roi_w, cx, cy);
                }
            }
            grid
        }
        _ => {
            let Ok(c_prep) = PreparedTemplate::from_rgba(c_tpl_w, c_tpl_h, &c_tpl_rgba) else {
                return match_full_roi_with_best(roi_rgb, roi_w, roi_h, prepared, threshold);
            };
            let mut grid = vec![0.0f32; c_search_w * c_search_h];
            for cy in 0..c_search_h {
                for cx in 0..c_search_w {
                    grid[cy * c_search_w + cx] = c_prep.score_rgb(&c_roi_rgb, c_roi_w, cx, cy);
                }
            }
            grid
        }
    };

    // 粗搜阈值适当放宽，防止 2x 降采样高频衰减导致漏检。
    let coarse_threshold = (threshold - 0.20).clamp(0.30, 0.85);
    let mut peaks: Vec<(usize, usize, f32)> = Vec::new();
    for cy in 0..c_search_h {
        for cx in 0..c_search_w {
            let s = coarse_scores[cy * c_search_w + cx];
            if s < coarse_threshold {
                continue;
            }
            // 3×3 局部极大值筛选，避免单个目标占据全部候选名额。
            let y0 = cy.saturating_sub(1);
            let y1 = (cy + 1).min(c_search_h - 1);
            let x0 = cx.saturating_sub(1);
            let x1 = (cx + 1).min(c_search_w - 1);
            let mut is_peak = true;
            'nbr: for ny in y0..=y1 {
                for nx in x0..=x1 {
                    if coarse_scores[ny * c_search_w + nx] > s {
                        is_peak = false;
                        break 'nbr;
                    }
                }
            }
            if is_peak {
                peaks.push((cx, cy, s));
            }
        }
    }

    peaks.sort_by(|a, b| b.2.total_cmp(&a.2));
    let max_candidates = (max_results.saturating_mul(16)).clamp(64, 512);
    peaks.truncate(max_candidates);

    // 原图 ±2px 邻域精搜，用 visited 去重。
    let search_w = roi_w - prepared.width + 1;
    let search_h = roi_h - prepared.height + 1;
    let mut visited = vec![false; search_w * search_h];
    let mut best = 0.0f32;
    let mut hits = Vec::new();

    for (cx, cy, _) in peaks {
        let base_x = cx * 2;
        let base_y = cy * 2;
        let x0 = base_x.saturating_sub(2);
        let y0 = base_y.saturating_sub(2);
        let x1 = (base_x + 2).min(search_w - 1);
        let y1 = (base_y + 2).min(search_h - 1);
        for oy in y0..=y1 {
            for ox in x0..=x1 {
                let idx = oy * search_w + ox;
                if visited[idx] {
                    continue;
                }
                visited[idx] = true;
                let score = prepared.score_rgb(roi_rgb, roi_w, ox, oy);
                if score > best {
                    best = score;
                }
                if score >= threshold {
                    hits.push((ox, oy, score));
                }
            }
        }
    }
    (hits, best)
}

/// 粗搜阶段使用的单通道灰度 ZNCC 模板。
struct PreparedLumaTemplate {
    width: usize,
    height: usize,
    dense: bool,
    count: usize,
    dense_zero_mean: Vec<f32>,
    sparse: Vec<(usize, usize, f32)>,
    norm_t: f32,
    std_dev: f32,
}

impl PreparedLumaTemplate {
    fn from_rgba(width: usize, height: usize, rgba: &[u8]) -> Option<Self> {
        let total = width * height;
        let mut count = 0usize;
        let mut sum = 0.0f64;
        for px in rgba.as_chunks::<4>().0 {
            if px[3] >= ALPHA_MASK_THRESHOLD {
                count += 1;
                sum += luma_u8(px[0], px[1], px[2]) as f64;
            }
        }
        if count < 4 {
            return None;
        }
        let mean = (sum / count as f64) as f32;
        let dense = count == total;
        let mut energy = 0.0f64;
        let mut dense_zero_mean = Vec::new();
        let mut sparse = Vec::new();

        if dense {
            dense_zero_mean.reserve(total);
            for px in rgba.as_chunks::<4>().0 {
                let t = luma_u8(px[0], px[1], px[2]) - mean;
                energy += (t * t) as f64;
                dense_zero_mean.push(t);
            }
        } else {
            sparse.reserve(count);
            for dy in 0..height {
                for dx in 0..width {
                    let idx = (dy * width + dx) * 4;
                    if rgba[idx + 3] >= ALPHA_MASK_THRESHOLD {
                        let t = luma_u8(rgba[idx], rgba[idx + 1], rgba[idx + 2]) - mean;
                        energy += (t * t) as f64;
                        sparse.push((dx, dy, t));
                    }
                }
            }
        }
        let std_dev = (energy / count as f64).sqrt() as f32;
        Some(Self {
            width,
            height,
            dense,
            count,
            dense_zero_mean,
            sparse,
            norm_t: energy.sqrt() as f32,
            std_dev,
        })
    }

    #[inline]
    fn score(&self, roi_luma: &[f32], roi_w: usize, ox: usize, oy: usize) -> f32 {
        let inv_n = 1.0f32 / self.count as f32;
        let mut dot = 0.0f32;
        let mut sum = 0.0f32;
        let mut sq = 0.0f32;

        if self.dense {
            for dy in 0..self.height {
                let img_off = (oy + dy) * roi_w + ox;
                let tpl_off = dy * self.width;
                let img_row = &roi_luma[img_off..img_off + self.width];
                let tpl_row = &self.dense_zero_mean[tpl_off..tpl_off + self.width];
                for i in 0..self.width {
                    let v = img_row[i];
                    sum += v;
                    sq += v * v;
                    dot += v * tpl_row[i];
                }
            }
        } else {
            for &(dx, dy, t) in &self.sparse {
                let v = roi_luma[(oy + dy) * roi_w + (ox + dx)];
                sum += v;
                sq += v * v;
                dot += v * t;
            }
        }

        let var_i = (sq - sum * sum * inv_n).max(0.0);
        let denom = self.norm_t * var_i.sqrt();
        if denom < 1e-6 {
            return 0.0;
        }
        (dot / denom).clamp(0.0, 1.0)
    }
}

#[inline]
fn luma_u8(r: u8, g: u8, b: u8) -> f32 {
    0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32
}

fn rgb_to_luma(rgb: &[u8]) -> Vec<f32> {
    let mut out = Vec::with_capacity(rgb.len() / 3);
    for px in rgb.as_chunks::<3>().0 {
        out.push(luma_u8(px[0], px[1], px[2]));
    }
    out
}

fn resolve_roi_with_variance(
    frame_w: u32,
    frame_h: u32,
    region: Option<NormRect>,
    h_variance: f32,
    v_variance: f32,
) -> PixelRect {
    let base = match region {
        Some(r) => r.to_pixel(frame_w, frame_h),
        None => PixelRect {
            x: 0,
            y: 0,
            w: frame_w,
            h: frame_h,
        },
    };
    if h_variance <= 0.0 && v_variance <= 0.0 {
        return base;
    }
    let dx = (frame_w as f32 * h_variance).round() as u32;
    let dy = (frame_h as f32 * v_variance).round() as u32;
    let x0 = base.x.saturating_sub(dx);
    let y0 = base.y.saturating_sub(dy);
    let x1 = base.x.saturating_add(base.w).saturating_add(dx).min(frame_w);
    let y1 = base.y.saturating_add(base.h).saturating_add(dy).min(frame_h);
    PixelRect {
        x: x0,
        y: y0,
        w: x1.saturating_sub(x0),
        h: y1.saturating_sub(y0),
    }
}

fn extract_roi_rgb_with_preprocess(
    frame: &Frame,
    roi: PixelRect,
    preprocess: Option<&ImagePreprocess>,
) -> Vec<u8> {
    let fw = frame.width as usize;
    if let Some(pre) = preprocess {
        let mut bgra = Vec::with_capacity(roi.w as usize * roi.h as usize * 4);
        for y in roi.y..(roi.y + roi.h) {
            let row_start = y as usize * fw * 4 + roi.x as usize * 4;
            let row_len = roi.w as usize * 4;
            bgra.extend_from_slice(&frame.bgra[row_start..row_start + row_len]);
        }
        let processed = apply_preprocess_bgra(&bgra, roi.w, roi.h, pre);
        let mut rgb = Vec::with_capacity(roi.w as usize * roi.h as usize * 3);
        for px in processed.as_chunks::<4>().0 {
            rgb.push(px[2]);
            rgb.push(px[1]);
            rgb.push(px[0]);
        }
        rgb
    } else {
        let mut rgb = Vec::with_capacity(roi.w as usize * roi.h as usize * 3);
        for y in roi.y..(roi.y + roi.h) {
            let row_start = y as usize * fw * 4;
            for x in roi.x..(roi.x + roi.w) {
                let idx = row_start + x as usize * 4;
                rgb.push(frame.bgra[idx + 2]);
                rgb.push(frame.bgra[idx + 1]);
                rgb.push(frame.bgra[idx]);
            }
        }
        rgb
    }
}

fn downsample_2x_rgb(rgb: &[u8], w: usize, h: usize) -> (usize, usize, Vec<u8>) {
    let dw = w / 2;
    let dh = h / 2;
    let mut out = Vec::with_capacity(dw * dh * 3);
    for y in 0..dh {
        let sy = y * 2;
        for x in 0..dw {
            let sx = x * 2;
            let i00 = (sy * w + sx) * 3;
            let i01 = i00 + 3;
            let i10 = ((sy + 1) * w + sx) * 3;
            let i11 = i10 + 3;
            for c in 0..3 {
                let v = (rgb[i00 + c] as u16
                    + rgb[i01 + c] as u16
                    + rgb[i10 + c] as u16
                    + rgb[i11 + c] as u16
                    + 2)
                    / 4;
                out.push(v as u8);
            }
        }
    }
    (dw, dh, out)
}

fn downsample_2x_rgba(rgba: &[u8], w: usize, h: usize) -> (usize, usize, Vec<u8>) {
    let dw = w / 2;
    let dh = h / 2;
    let mut out = Vec::with_capacity(dw * dh * 4);
    for y in 0..dh {
        let sy = y * 2;
        for x in 0..dw {
            let sx = x * 2;
            let indices = [
                (sy * w + sx) * 4,
                (sy * w + sx + 1) * 4,
                ((sy + 1) * w + sx) * 4,
                ((sy + 1) * w + sx + 1) * 4,
            ];
            let mut sr = 0u16;
            let mut sg = 0u16;
            let mut sb = 0u16;
            let mut valid = 0u16;
            for idx in indices {
                if rgba[idx + 3] >= ALPHA_MASK_THRESHOLD {
                    sr += rgba[idx] as u16;
                    sg += rgba[idx + 1] as u16;
                    sb += rgba[idx + 2] as u16;
                    valid += 1;
                }
            }
            if valid >= 2 {
                out.push((sr / valid) as u8);
                out.push((sg / valid) as u8);
                out.push((sb / valid) as u8);
                out.push(255);
            } else {
                out.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    (dw, dh, out)
}

/// 支持不同宽高与角度候选的非极大值抑制（NMS）。
fn apply_nms_ex(
    mut hits: Vec<(usize, usize, usize, usize, f32, Option<f32>)>,
    max_results: usize,
) -> Vec<(usize, usize, usize, usize, f32, Option<f32>)> {
    hits.sort_by(|a, b| b.4.total_cmp(&a.4));
    let mut kept: Vec<(usize, usize, usize, usize, f32, Option<f32>)> =
        Vec::with_capacity(max_results.min(hits.len()));
    for cand in hits {
        if kept.len() >= max_results {
            break;
        }
        let area_c = (cand.2 * cand.3) as f32;
        let overlaps = kept.iter().any(|k| {
            let ix0 = cand.0.max(k.0);
            let iy0 = cand.1.max(k.1);
            let ix1 = (cand.0 + cand.2).min(k.0 + k.2);
            let iy1 = (cand.1 + cand.3).min(k.1 + k.3);
            if ix1 <= ix0 || iy1 <= iy0 {
                return false;
            }
            let inter = ((ix1 - ix0) * (iy1 - iy0)) as f32;
            let union = area_c + (k.2 * k.3) as f32 - inter;
            union > 0.0 && (inter / union) >= NMS_IOU_THRESHOLD
        });
        if !overlaps {
            kept.push(cand);
        }
    }
    kept
}

/// 围绕模板中心旋转 RGBA 图像（保持输出画布与原尺寸一致，越界区域 Alpha 置 0 作为掩码）。
fn rotate_rgba_bilinear(src: &[u8], w: u32, h: u32, angle_deg: f32) -> (u32, u32, Vec<u8>) {
    let rad = angle_deg.to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let cx = (w as f32 - 1.0) * 0.5;
    let cy = (h as f32 - 1.0) * 0.5;
    let max_x = (w - 1) as f32;
    let max_y = (h - 1) as f32;
    let mut dst = vec![0u8; w as usize * h as usize * 4];
    for dy in 0..h {
        let fy = dy as f32 - cy;
        for dx in 0..w {
            let fx = dx as f32 - cx;
            // 反向映射：顺时针旋转 angle_deg
            let sx = fx * cos_a + fy * sin_a + cx;
            let sy = -fx * sin_a + fy * cos_a + cy;
            if sx < 0.0 || sy < 0.0 || sx > max_x || sy > max_y {
                continue;
            }
            let x0 = sx.floor() as u32;
            let y0 = sy.floor() as u32;
            let x1 = (x0 + 1).min(w - 1);
            let y1 = (y0 + 1).min(h - 1);
            let tx = sx - x0 as f32;
            let ty = sy - y0 as f32;
            let w00 = (1.0 - tx) * (1.0 - ty);
            let w01 = tx * (1.0 - ty);
            let w10 = (1.0 - tx) * ty;
            let w11 = tx * ty;
            let i00 = (y0 as usize * w as usize + x0 as usize) * 4;
            let i01 = (y0 as usize * w as usize + x1 as usize) * 4;
            let i10 = (y1 as usize * w as usize + x0 as usize) * 4;
            let i11 = (y1 as usize * w as usize + x1 as usize) * 4;
            let out_i = (dy as usize * w as usize + dx as usize) * 4;
            for c in 0..4 {
                let v = src[i00 + c] as f32 * w00
                    + src[i01 + c] as f32 * w01
                    + src[i10 + c] as f32 * w10
                    + src[i11 + c] as f32 * w11;
                dst[out_i + c] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    (w, h, dst)
}

/// 双线性插值缩放 RGBA 图像。
fn resize_bilinear_rgba(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let sw_f = sw as f32;
    let sh_f = sh as f32;
    let dw_f = dw as f32;
    let dh_f = dh as f32;
    let max_x = (sw - 1) as f32;
    let max_y = (sh - 1) as f32;
    let mut dst = Vec::with_capacity(dw as usize * dh as usize * 4);

    for dy in 0..dh {
        let sy = (((dy as f32 + 0.5) * sh_f / dh_f) - 0.5).clamp(0.0, max_y);
        let y0 = sy.floor() as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy - y0 as f32;
        let iy = 1.0 - fy;

        for dx in 0..dw {
            let sx = (((dx as f32 + 0.5) * sw_f / dw_f) - 0.5).clamp(0.0, max_x);
            let x0 = sx.floor() as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx - x0 as f32;
            let ix = 1.0 - fx;

            let i00 = (y0 as usize * sw as usize + x0 as usize) * 4;
            let i01 = (y0 as usize * sw as usize + x1 as usize) * 4;
            let i10 = (y1 as usize * sw as usize + x0 as usize) * 4;
            let i11 = (y1 as usize * sw as usize + x1 as usize) * 4;

            let w00 = ix * iy;
            let w01 = fx * iy;
            let w10 = ix * fy;
            let w11 = fx * fy;

            for c in 0..4 {
                let v = src[i00 + c] as f32 * w00
                    + src[i01 + c] as f32 * w01
                    + src[i10 + c] as f32 * w10
                    + src[i11 + c] as f32 * w11;
                dst.push(v.round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    dst
}

/// 双线性插值缩放 RGB 图像（用于 `target_height` 帧坐标空间降采样）。
fn resize_bilinear_rgb(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let sw_f = sw as f32;
    let sh_f = sh as f32;
    let dw_f = dw as f32;
    let dh_f = dh as f32;
    let max_x = (sw - 1) as f32;
    let max_y = (sh - 1) as f32;
    let mut dst = Vec::with_capacity(dw as usize * dh as usize * 3);

    for dy in 0..dh {
        let sy = (((dy as f32 + 0.5) * sh_f / dh_f) - 0.5).clamp(0.0, max_y);
        let y0 = sy.floor() as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy - y0 as f32;
        let iy = 1.0 - fy;

        for dx in 0..dw {
            let sx = (((dx as f32 + 0.5) * sw_f / dw_f) - 0.5).clamp(0.0, max_x);
            let x0 = sx.floor() as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx - x0 as f32;
            let ix = 1.0 - fx;

            let i00 = (y0 as usize * sw as usize + x0 as usize) * 3;
            let i01 = (y0 as usize * sw as usize + x1 as usize) * 3;
            let i10 = (y1 as usize * sw as usize + x0 as usize) * 3;
            let i11 = (y1 as usize * sw as usize + x1 as usize) * 3;

            let w00 = ix * iy;
            let w01 = fx * iy;
            let w10 = ix * fy;
            let w11 = fx * fy;

            for c in 0..3 {
                let v = src[i00 + c] as f32 * w00
                    + src[i01 + c] as f32 * w01
                    + src[i10 + c] as f32 * w10
                    + src[i11 + c] as f32 * w11;
                dst.push(v.round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    dst
}
