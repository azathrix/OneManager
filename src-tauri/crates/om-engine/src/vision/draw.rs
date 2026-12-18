//! 图像调试绘制、UID 遮罩、PNG 编解码与区域裁剪。

use crate::{
    error::{EngineError, EngineResult},
    frame::Frame,
    geometry::NormRect,
    protocol::OverlayBox,
};
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder, ImageFormat};

/// 默认 UID 遮罩区域（左下角 18% × 6%）。
pub const DEFAULT_UID_MASK_RECT: NormRect = NormRect {
    x: 0.0,
    y: 0.94,
    w: 0.18,
    h: 0.06,
};

/// 将指定归一化区域内的像素涂黑（用于隐藏 UID 等敏感信息）。
pub fn apply_mask(frame: &mut Frame, rect: NormRect) {
    let px = rect.to_pixel(frame.width, frame.height);
    let right = (px.x + px.w).min(frame.width);
    let bottom = (px.y + px.h).min(frame.height);
    for y in px.y..bottom {
        let row_start = y as usize * frame.width as usize * 4;
        for x in px.x..right {
            let idx = row_start + x as usize * 4;
            frame.bgra[idx..idx + 4].copy_from_slice(&[0, 0, 0, 255]);
        }
    }
}

/// 在帧副本上绘制归一化叠加框（2px 宽边框，颜色支持 `#rrggbb` 或 `#rgb`，默认绿色）。
pub fn draw_overlays(frame: &Frame, overlays: &[OverlayBox]) -> Frame {
    let mut out = frame.clone();
    if overlays.is_empty() || out.width == 0 || out.height == 0 {
        return out;
    }
    for item in overlays {
        let Ok(rect) = NormRect::new(item.x, item.y, item.w, item.h) else {
            continue;
        };
        let color = parse_hex_color(item.color.as_deref());
        let px = rect.to_pixel(out.width, out.height);
        draw_rect_border(&mut out, px.x, px.y, px.w, px.h, 2, color);
    }
    out
}

fn parse_hex_color(raw: Option<&str>) -> [u8; 3] {
    const DEFAULT_GREEN: [u8; 3] = [0, 220, 80];
    let Some(s) = raw.map(str::trim) else {
        return DEFAULT_GREEN;
    };
    let hex = s.strip_prefix('#').unwrap_or(s);
    match hex.len() {
        6 => {
            let Ok(r) = u8::from_str_radix(&hex[0..2], 16) else {
                return DEFAULT_GREEN;
            };
            let Ok(g) = u8::from_str_radix(&hex[2..4], 16) else {
                return DEFAULT_GREEN;
            };
            let Ok(b) = u8::from_str_radix(&hex[4..6], 16) else {
                return DEFAULT_GREEN;
            };
            [r, g, b]
        }
        3 => {
            let mut bytes = [0u8; 3];
            for (i, ch) in hex.chars().enumerate() {
                let Some(d) = ch.to_digit(16) else {
                    return DEFAULT_GREEN;
                };
                bytes[i] = (d as u8) * 17;
            }
            bytes
        }
        _ => DEFAULT_GREEN,
    }
}

fn draw_rect_border(
    frame: &mut Frame,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    thickness: u32,
    rgb: [u8; 3],
) {
    let x1 = (x + w).min(frame.width);
    let y1 = (y + h).min(frame.height);
    if x >= x1 || y >= y1 {
        return;
    }
    let t = thickness.max(1);
    // 上下两条边
    for dy in 0..t {
        let top_y = y + dy;
        if top_y < y1 {
            for px in x..x1 {
                frame.set_rgb(px, top_y, rgb);
            }
        }
        if let Some(bot_y) = y1.checked_sub(1 + dy) {
            if bot_y >= y {
                for px in x..x1 {
                    frame.set_rgb(px, bot_y, rgb);
                }
            }
        }
    }
    // 左右两条边
    for dx in 0..t {
        let left_x = x + dx;
        if left_x < x1 {
            for py in y..y1 {
                frame.set_rgb(left_x, py, rgb);
            }
        }
        if let Some(right_x) = x1.checked_sub(1 + dx) {
            if right_x >= x {
                for py in y..y1 {
                    frame.set_rgb(right_x, py, rgb);
                }
            }
        }
    }
}

/// 将 `Frame`（BGRA）编码为 PNG 字节流。
pub fn encode_png(frame: &Frame) -> EngineResult<Vec<u8>> {
    let mut rgba = Vec::with_capacity(frame.bgra.len());
    for px in frame.bgra.as_chunks::<4>().0 {
        rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    encode_rgba_png(&rgba, frame.width, frame.height)
}

/// 将 PNG 字节流解码为 `Frame`（BGRA）。
pub fn decode_png_to_frame(bytes: &[u8]) -> EngineResult<Frame> {
    let img = image::load_from_memory_with_format(bytes, ImageFormat::Png)
        .map_err(|e| EngineError::validation(format!("PNG 解码失败：{e}")))?;
    let rgba = img.into_rgba8();
    let (width, height) = rgba.dimensions();
    let raw = rgba.into_raw();
    let mut bgra = Vec::with_capacity(raw.len());
    for px in raw.as_chunks::<4>().0 {
        bgra.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    Frame::new(width, height, bgra, 0)
}

/// 裁剪帧中指定归一化区域并编码为 PNG 字节流。
pub fn crop_frame_png(frame: &Frame, rect: NormRect) -> EngineResult<Vec<u8>> {
    let px = rect.to_pixel(frame.width, frame.height);
    let mut rgba = Vec::with_capacity(px.w as usize * px.h as usize * 4);
    for y in px.y..(px.y + px.h) {
        let row_start = y as usize * frame.width as usize * 4;
        for x in px.x..(px.x + px.w) {
            let idx = row_start + x as usize * 4;
            rgba.extend_from_slice(&[
                frame.bgra[idx + 2],
                frame.bgra[idx + 1],
                frame.bgra[idx],
                frame.bgra[idx + 3],
            ]);
        }
    }
    encode_rgba_png(&rgba, px.w, px.h)
}

fn encode_rgba_png(rgba: &[u8], width: u32, height: u32) -> EngineResult<Vec<u8>> {
    let mut buf = Vec::new();
    let encoder = PngEncoder::new(&mut buf);
    encoder
        .write_image(rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(|e| EngineError::failed(format!("PNG 编码失败：{e}")))?;
    Ok(buf)
}
