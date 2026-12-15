mod capture;
pub(crate) use capture::check_visibility;

use std::{sync::mpsc, thread, time::Duration};
use windows::{
    core::HSTRING,
    Foundation::Rect,
    Globalization::Language,
    Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::{
        Foundation::HWND,
        System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
    },
};
use windows_future::AsyncOperationCompletedHandler;

const OCR_TIMEOUT: Duration = Duration::from_secs(5);

/// The line center and dimensions are fractions of the window client area.
#[derive(Clone, Debug)]
pub struct Line {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// An optional OCR pass for a numeric readout in a small part of the same frame.
pub struct TextRegion {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub foreground_rgb: fn(u8, u8, u8) -> bool,
}

impl TextRegion {
    fn read(&self, engine: &OcrEngine, image: &Image) -> Result<Vec<Line>, String> {
        if ![self.left, self.right, self.top, self.bottom]
            .iter()
            .all(|v| (0.0..=1.0).contains(v))
        {
            return Err("文字区域超出窗口范围".into());
        }
        let x0 = (self.left * image.width as f32) as usize;
        let x1 = (self.right * image.width as f32) as usize;
        let y0 = (self.top * image.height as f32) as usize;
        let y1 = (self.bottom * image.height as f32) as usize;
        if x0 >= x1 || y0 >= y1 {
            return Err("文字区域为空".into());
        }
        let (width, height) = (x1 - x0, y1 - y0);
        let mut bgra = Vec::with_capacity(width * height * 4);
        for y in y0..y1 {
            let row = &image.bgra[4 * (image.width * y + x0)..4 * (image.width * y + x1)];
            for pixel in row.as_chunks::<4>().0 {
                let shade = if (self.foreground_rgb)(pixel[2], pixel[1], pixel[0]) {
                    0
                } else {
                    255
                };
                bgra.extend_from_slice(&[shade, shade, shade, 255]);
            }
        }
        clear_border_components(&mut bgra, width, height);

        let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
        for (index, pixel) in bgra.as_chunks::<4>().0.iter().enumerate() {
            if pixel[0] == 0 {
                let (x, y) = (index % width, index / width);
                left = left.min(x);
                top = top.min(y);
                right = right.max(x + 1);
                bottom = bottom.max(y + 1);
            }
        }
        if right == 0 {
            return Ok(Vec::new());
        }

        // Give small, isolated digits enough pixels and a clean margin for the OCR engine.
        let scale = 64_usize.div_ceil(bottom - top).min(4);
        let padding = 16;
        let detail_width = (right - left) * scale + 2 * padding;
        let detail_height = (bottom - top) * scale + 2 * padding;
        let mut detail = Image {
            width: detail_width,
            height: detail_height,
            bgra: vec![255; detail_width * detail_height * 4],
        };
        for y in padding..detail_height - padding {
            let source_row = (top + (y - padding) / scale) * width;
            for x in padding..detail_width - padding {
                let source = source_row + left + (x - padding) / scale;
                let destination = y * detail_width + x;
                detail.bgra[4 * destination..4 * destination + 4]
                    .copy_from_slice(&bgra[4 * source..4 * source + 4]);
            }
        }
        let mut lines = if let Some(english) = language_ocr("en-US")? {
            numeric_lines(&english, detail.clone())?
        } else {
            Vec::new()
        };
        if lines.is_empty() {
            lines = numeric_lines(engine, detail)?;
        }

        let scale = scale as f32;
        for line in &mut lines {
            let x = (line.x * detail_width as f32 - padding as f32) / scale;
            let y = (line.y * detail_height as f32 - padding as f32) / scale;
            line.x = ((x0 + left) as f32 + x) / image.width as f32;
            line.y = ((y0 + top) as f32 + y) / image.height as f32;
            line.width *= detail_width as f32 / (scale * image.width as f32);
            line.height *= detail_height as f32 / (scale * image.height as f32);
        }
        Ok(lines)
    }
}

fn numeric_lines(engine: &OcrEngine, image: Image) -> Result<Vec<Line>, String> {
    let mut lines = recognize(engine, image)?;
    lines.retain(|line| {
        let compact = line.text.split_whitespace().collect::<String>();
        let digits =
            |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
        match compact.split_once('/') {
            Some((value, total)) => digits(value) && digits(total),
            None => digits(&compact),
        }
    });
    Ok(lines)
}

// The region must have padding around the text. Discard partial glyphs and
// decorative rules that cross an edge, even when the background animates.
fn clear_border_components(bgra: &mut [u8], width: usize, height: usize) {
    let mut pending = Vec::new();
    let mut visit = |index: usize, pending: &mut Vec<usize>| {
        let pixel = &mut bgra[4 * index..4 * index + 4];
        if pixel[0] == 0 {
            pixel.fill(255);
            pending.push(index);
        }
    };
    for x in 0..width {
        visit(x, &mut pending);
        visit((height - 1) * width + x, &mut pending);
    }
    for y in 0..height {
        visit(y * width, &mut pending);
        visit((y + 1) * width - 1, &mut pending);
    }
    while let Some(index) = pending.pop() {
        let (x, y) = (index % width, index / width);
        for row in y.saturating_sub(1)..=(y + 1).min(height - 1) {
            for col in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                visit(row * width + col, &mut pending);
            }
        }
    }
}

/// Synchronous window capture and OCR. Call from a background task.
pub fn read_window(hwnd: isize, detail: Option<TextRegion>) -> Result<Vec<Line>, String> {
    read_frame(hwnd, detail, |_| ()).map(|(lines, ())| lines)
}

/// Inspect pixels from the very frame used for OCR, before any OCR downscaling.
pub(crate) fn read_frame<T: Send + 'static>(
    hwnd: isize,
    detail: impl IntoIterator<Item = TextRegion> + Send + 'static,
    inspect: fn(&Image) -> T,
) -> Result<(Vec<Line>, T), String> {
    if hwnd == 0 {
        return Err("目标窗口句柄无效".into());
    }
    // Use an MTA so the capture and OCR completions don't depend on the caller's message loop.
    thread::Builder::new()
        .name("window-ocr".into())
        .spawn(move || {
            let _runtime = Runtime::initialize()?;
            let engine = chinese_ocr()?;
            let image = capture::read(HWND(hwnd as *mut _))?;
            let evidence = inspect(&image);
            let mut regions = Vec::new();
            for region in detail {
                let digits = region.read(&engine, &image)?;
                regions.push((region, digits));
            }
            let mut lines = recognize(&engine, image)?;
            for (region, extra) in regions {
                // Keep a single source of truth for the selected region.
                lines.retain(|l| {
                    !(region.left..region.right).contains(&l.x)
                        || !(region.top..region.bottom).contains(&l.y)
                });
                lines.extend(extra);
            }
            Ok((lines, evidence))
        })
        .map_err(|error| format!("无法启动窗口识别线程（{error}）"))?
        .join()
        .map_err(|_| "窗口识别线程异常退出".to_string())?
}

struct Runtime;

impl Runtime {
    fn initialize() -> Result<Self, String> {
        win(
            unsafe { RoInitialize(RO_INIT_MULTITHREADED) },
            "无法初始化 Windows 运行时",
        )?;
        Ok(Self)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

fn win<T>(result: windows::core::Result<T>, context: &str) -> Result<T, String> {
    result.map_err(|error| format!("{context}（HRESULT 0x{:08X}）", error.code().0 as u32))
}

#[derive(Clone)]
pub(crate) struct Image {
    pub width: usize,
    pub height: usize,
    pub bgra: Vec<u8>,
}

impl Image {
    fn fit(self, limit: usize) -> Result<Self, String> {
        let width = self.width;
        let height = self.height;
        if limit == 0
            || width == 0
            || height == 0
            || width
                .checked_mul(height)
                .and_then(|count| count.checked_mul(4))
                != Some(self.bgra.len())
        {
            return Err("窗口图像尺寸无效".into());
        }
        let longest = width.max(height);
        if longest <= limit {
            return Ok(self);
        }

        // Keep pixel centers aligned when reducing the image. Normalized coordinates still
        // refer to the entire client area.
        let target_width = (width * limit / longest).max(1);
        let target_height = (height * limit / longest).max(1);
        let mut bgra = Vec::with_capacity(target_width * target_height * 4);
        for row in 0..target_height {
            let source_row = ((2 * row + 1) * height / (2 * target_height)) * width;
            for column in 0..target_width {
                let source_column = (2 * column + 1) * width / (2 * target_width);
                let offset = (source_row + source_column) * 4;
                bgra.extend_from_slice(&self.bgra[offset..offset + 4]);
            }
        }
        Ok(Self {
            width: target_width,
            height: target_height,
            bgra,
        })
    }
}

fn chinese_ocr() -> Result<OcrEngine, String> {
    language_ocr("zh-Hans-CN")?.ok_or_else(|| "Windows 未安装简体中文 OCR（zh-Hans-CN）".into())
}

fn language_ocr(tag: &str) -> Result<Option<OcrEngine>, String> {
    let language = win(
        Language::CreateLanguage(&HSTRING::from(tag)),
        &format!("无法创建 OCR 语言（{tag}）"),
    )?;
    if !win(
        OcrEngine::IsLanguageSupported(&language),
        &format!("无法检查 Windows OCR 语言（{tag}）"),
    )? {
        return Ok(None);
    }
    win(
        OcrEngine::TryCreateFromLanguage(&language),
        &format!("无法启用 Windows OCR 语言（{tag}）"),
    )
    .map(Some)
}

fn recognize(engine: &OcrEngine, image: Image) -> Result<Vec<Line>, String> {
    let limit = win(
        OcrEngine::MaxImageDimension(),
        "无法读取 Windows OCR 尺寸限制",
    )?;
    let image = image.fit(limit as usize)?;
    let writer = win(DataWriter::new(), "无法创建 OCR 图像缓冲区")?;
    win(writer.WriteBytes(&image.bgra), "无法缓冲 OCR 图像")?;
    let buffer = win(writer.DetachBuffer(), "无法获取 OCR 图像缓冲区")?;
    let bitmap = win(
        SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            image.width as i32,
            image.height as i32,
            BitmapAlphaMode::Ignore,
        ),
        "无法创建 OCR 位图",
    )?;
    let operation = win(engine.RecognizeAsync(&bitmap), "无法启动 Windows OCR")?;
    let (finished, completion) = mpsc::sync_channel(1);
    win(
        operation.SetCompleted(&AsyncOperationCompletedHandler::new(move |_, _| {
            let _ = finished.try_send(());
            Ok(())
        })),
        "无法等待 Windows OCR",
    )?;
    if completion.recv_timeout(OCR_TIMEOUT).is_err() {
        let _ = operation.Cancel();
        return Err("Windows OCR 识别超时".into());
    }
    let recognized = win(operation.GetResults(), "Windows OCR 识别失败")?;
    let lines = win(recognized.Lines(), "无法读取 OCR 行")?;
    let mut result = Vec::new();
    for index in 0..win(lines.Size(), "无法读取 OCR 行数")? {
        let line = win(lines.GetAt(index), "无法读取 OCR 行")?;
        let words = win(line.Words(), "无法读取 OCR 字词")?;
        let mut bounds: Option<Bounds> = None;
        for index in 0..win(words.Size(), "无法读取 OCR 字词数量")? {
            let word = win(words.GetAt(index), "无法读取 OCR 字词")?;
            let rect = win(word.BoundingRect(), "无法读取 OCR 字词位置")?;
            if let Some(word_bounds) =
                Bounds::from_rect(rect, image.width as f32, image.height as f32)
            {
                bounds = Some(bounds.map_or(word_bounds, |bounds| bounds.union(word_bounds)));
            }
        }
        if let Some(bounds) = bounds {
            let text = win(line.Text(), "无法读取 OCR 行文字")?.to_string();
            result.push(Line {
                text,
                x: (bounds.left + bounds.right) / 2.0,
                y: (bounds.top + bounds.bottom) / 2.0,
                width: bounds.right - bounds.left,
                height: bounds.bottom - bounds.top,
            });
        }
    }
    Ok(result)
}

#[derive(Clone, Copy)]
struct Bounds {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Bounds {
    fn from_rect(rect: Rect, width: f32, height: f32) -> Option<Self> {
        let bounds = Self {
            left: (rect.X / width).clamp(0.0, 1.0),
            top: (rect.Y / height).clamp(0.0, 1.0),
            right: ((rect.X + rect.Width) / width).clamp(0.0, 1.0),
            bottom: ((rect.Y + rect.Height) / height).clamp(0.0, 1.0),
        };
        (bounds.left < bounds.right && bounds.top < bounds.bottom).then_some(bounds)
    }

    fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

#[cfg(test)]
pub(crate) use tests::daily_sample;

#[cfg(test)]
mod tests;
