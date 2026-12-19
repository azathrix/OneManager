//! 通用图像预处理管线：灰度化、二值阈值、RGB/HSV 区间掩码、反色、
//! 最小通道椭圆形态学 Top-Hat 及链式组合。不包含任何游戏特例。

use crate::{error::{EngineError, EngineResult}, frame::ColorRange};
use serde::{Deserialize, Serialize};
use super::rgb_to_hsv_ocv;

/// 通用图像预处理步骤（可序列化至 `features.json` 或由 Lua 运行期传入）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ImagePreprocess {
    /// 转为 BT.601 灰度并写入 RGB 三通道（与 OpenCV `COLOR_BGR2GRAY` 一致）。
    Grayscale,
    /// 灰度二值阈值（严格大于 `threshold` 为 255，否则为 0；`invert=true` 时互换，对齐 `cv2.THRESH_BINARY`）。
    BinaryThreshold {
        threshold: u8,
        #[serde(default)]
        invert: bool,
    },
    /// RGB 闭区间二值化（命中区间为 255，否则为 0；`invert=true` 时互换，对齐 `cv2.inRange`）。
    ChannelRangeBw {
        range: ColorRange,
        #[serde(default)]
        invert: bool,
    },
    /// OpenCV 口径 HSV 闭区间二值化（H 0..=179，若 `h.0 > h.1` 则按跨 0 度环绕匹配）。
    HsvRangeBw {
        h: (u8, u8),
        s: (u8, u8),
        v: (u8, u8),
        #[serde(default)]
        invert: bool,
    },
    /// 按最小通道反色输出白底黑字（用于亮白/暗白文字提取）。
    /// 当 `min(R,G,B) > threshold`（且若提供 `max_threshold`，同时 `max(R,G,B) <= max_threshold`）时输出黑色，否则输出白色。
    MinChannelInvert {
        threshold: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_threshold: Option<u8>,
    },
    /// 取 `min(R,G,B)` 单通道后执行椭圆核形态学 Top-Hat（`src - open(src)`），突出细亮笔画并去除平滑光晕。
    ChannelMinTophat {
        kernel_size: u32,
        #[serde(default)]
        invert: bool,
    },
    /// RGB 反色（`255 - c`）。
    Negative,
    /// 颜色掩码：保留 RGB 闭区间内像素，区间外像素填充为 `background`（默认纯黑）。
    ColorMask {
        range: ColorRange,
        #[serde(default)]
        background: [u8; 3],
    },
    /// 链式顺序执行多步预处理。
    Pipeline { steps: Vec<ImagePreprocess> },
}

impl ImagePreprocess {
    /// 校验预处理参数合法性。
    pub fn validate(&self) -> EngineResult<()> {
        match self {
            Self::Grayscale | Self::BinaryThreshold { .. } | Self::Negative => Ok(()),
            Self::ChannelRangeBw { range, .. } | Self::ColorMask { range, .. } => {
                for (idx, (lo, hi)) in range.iter().enumerate() {
                    if lo > hi {
                        return Err(EngineError::validation(format!(
                            "预处理颜色通道 {idx} 下界({lo})大于上界({hi})"
                        )));
                    }
                }
                Ok(())
            }
            Self::HsvRangeBw { h, s, v, .. } => {
                if h.0 > 179 || h.1 > 179 {
                    return Err(EngineError::validation("HSV 色相 H 必须在 0..=179 范围内"));
                }
                if s.0 > s.1 {
                    return Err(EngineError::validation("HSV 饱和度 S 下界大于上界"));
                }
                if v.0 > v.1 {
                    return Err(EngineError::validation("HSV 明度 V 下界大于上界"));
                }
                Ok(())
            }
            Self::MinChannelInvert {
                threshold,
                max_threshold,
            } => {
                if let Some(max_t) = max_threshold {
                    if *max_t < *threshold {
                        return Err(EngineError::validation(
                            "MinChannelInvert 的 max_threshold 不能小于 threshold",
                        ));
                    }
                }
                Ok(())
            }
            Self::ChannelMinTophat { kernel_size, .. } => {
                if *kernel_size == 0 || *kernel_size > 31 {
                    return Err(EngineError::validation(
                        "ChannelMinTophat 的 kernel_size 必须在 1..=31 范围内",
                    ));
                }
                Ok(())
            }
            Self::Pipeline { steps } => {
                for step in steps {
                    step.validate()?;
                }
                Ok(())
            }
        }
    }

    /// 供模板缓存键使用的稳定字符串表示。
    pub fn cache_key(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// 判断 RGB 像素是否落在 RGB 闭区间内。
#[inline]
pub fn rgb_in_range(r: u8, g: u8, b: u8, range: ColorRange) -> bool {
    r >= range[0].0
        && r <= range[0].1
        && g >= range[1].0
        && g <= range[1].1
        && b >= range[2].0
        && b <= range[2].1
}

/// 判断 RGB 像素是否落在 OpenCV 口径 HSV 闭区间内（支持 `h.0 > h.1` 跨 0 度环绕）。
#[inline]
pub fn rgb_in_hsv_range(r: u8, g: u8, b: u8, h: (u8, u8), s: (u8, u8), v: (u8, u8)) -> bool {
    let (ph, ps, pv) = rgb_to_hsv_ocv(r, g, b);
    let h_ok = if h.0 <= h.1 {
        ph >= h.0 && ph <= h.1
    } else {
        ph >= h.0 || ph <= h.1
    };
    h_ok && ps >= s.0 && ps <= s.1 && pv >= v.0 && pv <= v.1
}

/// 对 BGRA8 缓冲执行预处理并返回新的 BGRA8 缓冲（保留 Alpha）。
pub fn apply_preprocess_bgra(bgra: &[u8], width: u32, height: u32, spec: &ImagePreprocess) -> Vec<u8> {
    apply_preprocess_impl(bgra, width, height, spec, true)
}

/// 对 RGBA8 缓冲执行预处理并返回新的 RGBA8 缓冲（保留 Alpha）。
pub fn apply_preprocess_rgba(rgba: &[u8], width: u32, height: u32, spec: &ImagePreprocess) -> Vec<u8> {
    apply_preprocess_impl(rgba, width, height, spec, false)
}

fn apply_preprocess_impl(
    src: &[u8],
    width: u32,
    height: u32,
    spec: &ImagePreprocess,
    is_bgra: bool,
) -> Vec<u8> {
    let count = (width as usize).saturating_mul(height as usize);
    let len = count.saturating_mul(4).min(src.len());
    let pixels = &src[..len];

    match spec {
        ImagePreprocess::Pipeline { steps } => {
            let mut buf = pixels.to_vec();
            for step in steps {
                buf = apply_preprocess_impl(&buf, width, height, step, is_bgra);
            }
            buf
        }
        ImagePreprocess::Grayscale => {
            let mut out = Vec::with_capacity(len);
            for px in pixels.as_chunks::<4>().0 {
                let (r, g, b, a) = unpack_rgb_a(px, is_bgra);
                let gray = luma_rounded(r, g, b);
                out.extend_from_slice(&[gray, gray, gray, a]);
            }
            out
        }
        ImagePreprocess::BinaryThreshold { threshold, invert } => {
            let mut out = Vec::with_capacity(len);
            for px in pixels.as_chunks::<4>().0 {
                let (r, g, b, a) = unpack_rgb_a(px, is_bgra);
                let gray = luma_rounded(r, g, b);
                let hit = gray > *threshold;
                let v = if hit ^ *invert { 255 } else { 0 };
                out.extend_from_slice(&[v, v, v, a]);
            }
            out
        }
        ImagePreprocess::ChannelRangeBw { range, invert } => {
            let mut out = Vec::with_capacity(len);
            for px in pixels.as_chunks::<4>().0 {
                let (r, g, b, a) = unpack_rgb_a(px, is_bgra);
                let hit = rgb_in_range(r, g, b, *range);
                let v = if hit ^ *invert { 255 } else { 0 };
                out.extend_from_slice(&[v, v, v, a]);
            }
            out
        }
        ImagePreprocess::HsvRangeBw { h, s, v, invert } => {
            let mut out = Vec::with_capacity(len);
            for px in pixels.as_chunks::<4>().0 {
                let (r, g, b, a) = unpack_rgb_a(px, is_bgra);
                let hit = rgb_in_hsv_range(r, g, b, *h, *s, *v);
                let val = if hit ^ *invert { 255 } else { 0 };
                out.extend_from_slice(&[val, val, val, a]);
            }
            out
        }
        ImagePreprocess::MinChannelInvert {
            threshold,
            max_threshold,
        } => {
            let mut out = Vec::with_capacity(len);
            for px in pixels.as_chunks::<4>().0 {
                let (r, g, b, a) = unpack_rgb_a(px, is_bgra);
                let min_c = r.min(g).min(b);
                let max_c = r.max(g).max(b);
                let is_fg = min_c > *threshold
                    && max_threshold.is_none_or(|cap| max_c <= cap);
                let val = if is_fg { 0 } else { 255 };
                out.extend_from_slice(&[val, val, val, a]);
            }
            out
        }
        ImagePreprocess::ChannelMinTophat {
            kernel_size,
            invert,
        } => {
            let w = width as usize;
            let h = height as usize;
            let actual_count = pixels.len() / 4;
            let mut gray = vec![0u8; w.saturating_mul(h)];
            for (i, px) in pixels.as_chunks::<4>().0.iter().enumerate() {
                let (r, g, b, _) = unpack_rgb_a(px, is_bgra);
                if i < gray.len() {
                    gray[i] = r.min(g).min(b);
                }
            }
            let offsets = ellipse_kernel_offsets((*kernel_size).clamp(1, 31) as usize);
            let eroded = morph_gray(&gray, w, h, &offsets, false);
            let opened = morph_gray(&eroded, w, h, &offsets, true);
            let mut out = Vec::with_capacity(actual_count * 4);
            for (i, px) in pixels.as_chunks::<4>().0.iter().enumerate() {
                let raw = gray.get(i).copied().unwrap_or(0);
                let op = opened.get(i).copied().unwrap_or(0);
                let diff = raw.saturating_sub(op);
                let v = if *invert { 255 - diff } else { diff };
                out.extend_from_slice(&[v, v, v, px[3]]);
            }
            out
        }
        ImagePreprocess::Negative => {
            let mut out = Vec::with_capacity(len);
            for px in pixels.as_chunks::<4>().0 {
                out.extend_from_slice(&[255 - px[0], 255 - px[1], 255 - px[2], px[3]]);
            }
            out
        }
        ImagePreprocess::ColorMask { range, background } => {
            let mut out = Vec::with_capacity(len);
            let bg = if is_bgra {
                [background[2], background[1], background[0]]
            } else {
                *background
            };
            for px in pixels.as_chunks::<4>().0 {
                let (r, g, b, a) = unpack_rgb_a(px, is_bgra);
                if rgb_in_range(r, g, b, *range) {
                    out.extend_from_slice(&[px[0], px[1], px[2], a]);
                } else {
                    out.extend_from_slice(&[bg[0], bg[1], bg[2], a]);
                }
            }
            out
        }
    }
}

#[inline]
fn unpack_rgb_a(px: &[u8; 4], is_bgra: bool) -> (u8, u8, u8, u8) {
    if is_bgra {
        (px[2], px[1], px[0], px[3])
    } else {
        (px[0], px[1], px[2], px[3])
    }
}

#[inline]
fn luma_rounded(r: u8, g: u8, b: u8) -> u8 {
    (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32)
        .round()
        .clamp(0.0, 255.0) as u8
}

/// 生成与 OpenCV `getStructuringElement(MORPH_ELLIPSE, (k, k))` 一致的偏移列表。
fn ellipse_kernel_offsets(k: usize) -> Vec<(isize, isize)> {
    if k <= 1 {
        return vec![(0, 0)];
    }
    let rx = (k / 2) as f64;
    let ry = (k / 2) as f64;
    let c = k / 2;
    let inv_ry2 = if ry > 0.0 { 1.0 / (ry * ry) } else { 0.0 };
    let mut offsets = Vec::new();
    for y in 0..k {
        let dy = y as f64 - ry;
        let dx_max = if ry > 0.0 {
            let term = 1.0 - dy * dy * inv_ry2;
            if term >= 0.0 {
                (rx * term.sqrt()).round() as isize
            } else {
                -1
            }
        } else {
            rx.round() as isize
        };
        for dx in -dx_max..=dx_max {
            offsets.push((dx, y as isize - c as isize));
        }
    }
    offsets
}

/// 单通道灰度腐蚀（`is_dilate=false`）或膨胀（`is_dilate=true`），越界像素按边界复制处理。
fn morph_gray(
    src: &[u8],
    w: usize,
    h: usize,
    offsets: &[(isize, isize)],
    is_dilate: bool,
) -> Vec<u8> {
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let mut out = vec![0u8; w * h];
    let max_x = (w - 1) as isize;
    let max_y = (h - 1) as isize;
    for y in 0..h {
        let yi = y as isize;
        for x in 0..w {
            let xi = x as isize;
            let mut acc = if is_dilate { 0u8 } else { 255u8 };
            for &(dx, dy) in offsets {
                let nx = (xi + dx).clamp(0, max_x) as usize;
                let ny = (yi + dy).clamp(0, max_y) as usize;
                let v = src[ny * w + nx];
                acc = if is_dilate { acc.max(v) } else { acc.min(v) };
            }
            out[y * w + x] = acc;
        }
    }
    out
}
