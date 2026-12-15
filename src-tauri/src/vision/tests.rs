use super::{chinese_ocr, read_window, recognize, Image, Line, Runtime};
use std::{mem::size_of, ptr, slice};
use windows::{
    core::w,
    Win32::{
        Foundation::COLORREF,
        Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, GdiFlush,
            SelectObject, SetBkMode, SetTextColor, TextOutW, ANTIALIASED_QUALITY, BITMAPINFO,
            BITMAPINFOHEADER, BI_RGB, CLIP_DEFAULT_PRECIS, DEFAULT_PITCH, DIB_RGB_COLORS,
            FONT_WEIGHT, FW_BOLD, FW_NORMAL, GB2312_CHARSET, OUT_DEFAULT_PRECIS, TRANSPARENT,
        },
    },
};

#[test]
fn capture_rejects_a_missing_window_handle() {
    assert!(read_window(0, None).is_err());
}

#[test]
fn remove_progress_lines_but_keep_padded_glyphs() {
    let mut bgra = vec![255; 9 * 8 * 4];
    for (x, y) in [
        (0, 4),
        (1, 4),
        (2, 3),
        (2, 4),
        (4, 2),
        (4, 3),
        (4, 4),
        (4, 5),
        (7, 6),
        (8, 7),
    ] {
        bgra[4 * (x + 9 * y)] = 0;
    }
    super::clear_border_components(&mut bgra, 9, 8);
    let dark: Vec<_> = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter_map(|(i, p)| (p[0] == 0).then_some(i))
        .collect();
    assert_eq!(dark, [22, 31, 40, 49]);
}

#[test]
fn detail_ocr_returns_original_client_coordinates() {
    let _runtime = Runtime::initialize().unwrap();
    let engine = chinese_ocr().unwrap();
    let mut image = synthetic_image(
        1920,
        1080,
        &[(378, 911, -24, "110"), (676, 910, -24, "20")],
        FW_BOLD,
    );
    for pixel in image.bgra.as_chunks_mut::<4>().0 {
        *pixel = if pixel[0] < 128 {
            [40, 215, 245, 255]
        } else {
            [28, 28, 28, 255]
        };
    }
    let mut region = super::TextRegion {
        left: 0.188,
        top: 0.825,
        right: 0.30,
        bottom: 0.887,
        foreground_rgb: |r, g, b| r > 210 && g > 185 && r.saturating_sub(b) > 70,
    };
    let lines = region.read(&engine, &image).unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(compact(&lines[0].text), "110");
    assert!((0.197..0.23).contains(&lines[0].x), "{lines:?}");
    assert!((0.84..0.87).contains(&lines[0].y), "{lines:?}");
    region.foreground_rgb = |_, _, _| false;
    assert!(region.read(&engine, &image).unwrap().is_empty());
    region.left = 0.5;
    assert!(region.read(&engine, &image).is_err());
    region.left = f32::NAN;
    assert!(region.read(&engine, &image).is_err());
}

#[test]
fn chinese_ocr_reads_heading_and_number_from_memory() {
    let _runtime = Runtime::initialize().unwrap();
    let engine = chinese_ocr().unwrap();
    let image = synthetic_image(
        700,
        240,
        &[(68, 15, -54, "星海远航"), (500, 133, -34, "120/240")],
        FW_NORMAL,
    );
    let lines = recognize(&engine, image).unwrap();
    let heading = lines
        .iter()
        .find(|line| compact(&line.text).contains("星海远航"))
        .unwrap_or_else(|| panic!("测试图像的识别结果缺少中文标题 {lines:?}"));
    let number = lines
        .iter()
        .find(|line| compact(&line.text).contains("120/240"))
        .unwrap_or_else(|| panic!("测试图像的识别结果缺少数值 {lines:?}"));
    assert!((0.15..0.35).contains(&heading.x));
    assert!((0.10..0.31).contains(&heading.y));
    assert!((0.25..0.42).contains(&heading.width));
    assert!((0.12..0.25).contains(&heading.height));
    assert!((0.70..0.88).contains(&number.x));
    assert!((0.56..0.78).contains(&number.y));
    assert!((0.06..0.16).contains(&number.height));
}

#[test]
fn chinese_ocr_reads_daily_sample_at_expected_positions() {
    let lines = super::daily_sample();
    assert_eq!(lines.len(), 4, "测试图像应识别出四条独立的文字 {lines:?}");
    for (text, x, y) in [
        ("索拉指南", 0.10, 0.05),
        ("活跃度", 0.17, 0.115),
        ("80/100", 0.23, 0.88),
        ("一键领取", 0.924, 0.88),
    ] {
        let line = lines
            .iter()
            .find(|line| compact(&line.text) == text)
            .unwrap_or_else(|| panic!("测试图像的识别结果缺少{text} {lines:?}"));
        assert!((line.x - x).abs() < 0.02, "{line:?}");
        assert!((line.y - y).abs() < 0.02, "{line:?}");
    }
}

pub(crate) fn daily_sample() -> Vec<Line> {
    // Bold strokes keep WinRT OCR from splitting the Chinese glyphs into radicals.
    let image = synthetic_image(
        1920,
        1080,
        &[
            (108, 26, -42, "索拉指南"),
            (263, 96, -42, "活跃度"),
            (371, 922, -42, "80/100"),
            (1690, 922, -42, "一键领取"),
        ],
        FW_BOLD,
    );
    let _runtime = Runtime::initialize().unwrap();
    let engine = chinese_ocr().unwrap();
    recognize(&engine, image).unwrap()
}

fn compact(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_whitespace()).collect()
}

fn synthetic_image(
    width: i32,
    height: i32,
    labels: &[(i32, i32, i32, &str)],
    weight: FONT_WEIGHT,
) -> Image {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let byte_count = (width * height * 4) as usize;
    let mut address = ptr::null_mut();
    unsafe {
        let dc = CreateCompatibleDC(None);
        assert!(!dc.is_invalid());
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut address, None, 0).unwrap();
        assert!(!address.is_null());
        let old_bitmap = SelectObject(dc, bitmap.into());
        slice::from_raw_parts_mut(address.cast::<u8>(), byte_count).fill(255);
        let make_font = |height| {
            CreateFontW(
                height,
                0,
                0,
                0,
                weight.0 as i32,
                0,
                0,
                0,
                GB2312_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                DEFAULT_PITCH.0 as u32,
                w!("Microsoft YaHei UI"),
            )
        };
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0));
        let mut drawn = true;
        for &(x, y, font_height, text) in labels {
            let font = make_font(font_height);
            assert!(!font.is_invalid());
            let old_font = SelectObject(dc, font.into());
            let label = text.encode_utf16().collect::<Vec<_>>();
            drawn &= TextOutW(dc, x, y, &label).as_bool();
            drawn &= GdiFlush().as_bool();
            SelectObject(dc, old_font);
            assert!(DeleteObject(font.into()).as_bool());
        }
        let bgra = slice::from_raw_parts(address.cast::<u8>(), byte_count).to_vec();
        SelectObject(dc, old_bitmap);
        assert!(DeleteObject(bitmap.into()).as_bool());
        assert!(DeleteDC(dc).as_bool());
        assert!(drawn);
        Image {
            width: width as usize,
            height: height as usize,
            bgra,
        }
    }
}
