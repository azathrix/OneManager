//! Windows 内置 OCR 后端（`Windows.Media.Ocr`），作为无需额外模型下载的回退识别器。

use super::{apply_preprocess_bgra, OcrLine, OcrOptions, OcrRecognizer};
use crate::{
    error::{EngineError, EngineResult, ErrorKind},
    frame::{ColorRange, Frame},
    geometry::{NormRect, PixelRect},
};
use std::{
    sync::{mpsc, OnceLock},
    thread,
    time::Duration,
};
use windows::{
    core::HSTRING,
    Foundation::Rect,
    Globalization::Language,
    Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED},
};
use windows_future::AsyncOperationCompletedHandler;

const OCR_TIMEOUT: Duration = Duration::from_secs(5);
const DEFAULT_OCR_LANG: &str = "zh-Hans";

/// Windows.Media.Ocr 识别后端。
#[derive(Clone, Debug)]
pub struct WindowsOcrRecognizer {
    default_lang: String,
}

impl Default for WindowsOcrRecognizer {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsOcrRecognizer {
    pub fn new() -> Self {
        Self {
            default_lang: DEFAULT_OCR_LANG.to_string(),
        }
    }

    pub fn with_lang(lang: impl Into<String>) -> Self {
        let lang = lang.into();
        let default_lang = if lang.trim().is_empty() {
            DEFAULT_OCR_LANG.to_string()
        } else {
            lang
        };
        Self { default_lang }
    }
}

impl OcrRecognizer for WindowsOcrRecognizer {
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
        let (roi_px, mut bgra) = crop_frame_bgra(frame, region);
        if let Some(mask) = opts.color_mask {
            bgra = apply_color_mask_bgra(&bgra, roi_px.w, roi_px.h, mask);
        }
        if let Some(ref pre) = opts.preprocess {
            pre.validate()?;
            bgra = apply_preprocess_bgra(&bgra, roi_px.w, roi_px.h, pre);
        }

        let preferred_lang = opts
            .lang
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.default_lang)
            .to_string();
        let digits_only = opts.digits_only;
        let frame_w = frame.width as f32;
        let frame_h = frame.height as f32;

        // 在独立 MTA 线程中执行 WinRT OCR，避免受调用线程 STA/消息循环影响。
        let raw_lines = run_in_mta("om-win-ocr", move || {
            let engine = create_ocr_engine(&preferred_lang)?;
            recognize_bgra(&engine, roi_px.w, roi_px.h, bgra)
        })?;

        let mut lines = Vec::with_capacity(raw_lines.len());
        for raw in raw_lines {
            let text = if digits_only {
                filter_digits_only(&raw.text)
            } else {
                raw.text.trim().to_string()
            };
            if text.is_empty() {
                continue;
            }
            let x = ((roi_px.x as f32 + raw.left * roi_px.w as f32) / frame_w).clamp(0.0, 1.0);
            let y = ((roi_px.y as f32 + raw.top * roi_px.h as f32) / frame_h).clamp(0.0, 1.0);
            let right =
                ((roi_px.x as f32 + raw.right * roi_px.w as f32) / frame_w).clamp(0.0, 1.0);
            let bottom =
                ((roi_px.y as f32 + raw.bottom * roi_px.h as f32) / frame_h).clamp(0.0, 1.0);
            let w = (right - x).max(1e-5).min(1.0 - x);
            let h = (bottom - y).max(1e-5).min(1.0 - y);
            if let Ok(rect) = NormRect::new(x, y, w, h) {
                lines.push(OcrLine {
                    text,
                    rect,
                    confidence: 1.0,
                });
            }
        }
        Ok(lines)
    }
}

/// 检查本机 Windows OCR 是否支持指定语言（如 `"zh-Hans"` / `"en-US"`）。
pub fn windows_ocr_available(lang: &str) -> bool {
    let tag = lang.trim();
    let tag = if tag.is_empty() {
        DEFAULT_OCR_LANG.to_string()
    } else {
        tag.to_string()
    };
    run_in_mta("om-win-ocr-probe", move || {
        for candidate in language_candidates(&tag) {
            if matches!(try_language_ocr(candidate), Ok(Some(_))) {
                return Ok(true);
            }
        }
        Ok(false)
    })
    .unwrap_or(false)
}

/// 裁剪帧的指定归一化区域为连续 BGRA8 缓冲。
pub(crate) fn crop_frame_bgra(frame: &Frame, region: Option<NormRect>) -> (PixelRect, Vec<u8>) {
    let rect = match region {
        Some(r) => r.to_pixel(frame.width, frame.height),
        None => PixelRect {
            x: 0,
            y: 0,
            w: frame.width,
            h: frame.height,
        },
    };
    if rect.x == 0 && rect.y == 0 && rect.w == frame.width && rect.h == frame.height {
        return (rect, frame.bgra.clone());
    }
    let mut out = Vec::with_capacity(rect.w as usize * rect.h as usize * 4);
    let stride = frame.width as usize * 4;
    let row_bytes = rect.w as usize * 4;
    let x_off = rect.x as usize * 4;
    for y in rect.y..(rect.y + rect.h) {
        let start = y as usize * stride + x_off;
        out.extend_from_slice(&frame.bgra[start..start + row_bytes]);
    }
    (rect, out)
}

/// 颜色掩码预处理：仅保留落在 RGB 闭区间内的前景像素，其余背景像素涂黑 `[0, 0, 0, 255]`。
pub fn apply_color_mask_bgra(bgra: &[u8], width: u32, height: u32, range: ColorRange) -> Vec<u8> {
    let expected = width as usize * height as usize * 4;
    let mut out = Vec::with_capacity(expected.min(bgra.len()));
    for px in bgra.as_chunks::<4>().0.iter().take(width as usize * height as usize) {
        let b = px[0];
        let g = px[1];
        let r = px[2];
        let keep = r >= range[0].0
            && r <= range[0].1
            && g >= range[1].0
            && g <= range[1].1
            && b >= range[2].0
            && b <= range[2].1;
        if keep {
            out.extend_from_slice(&[b, g, r, 255]);
        } else {
            out.extend_from_slice(&[0, 0, 0, 255]);
        }
    }
    out
}

/// 数字过滤：仅保留 ASCII 数字与小数点/斜杠/冒号（`0-9 . / :`）。
pub fn filter_digits_only(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | '/' | ':'))
        .collect()
}

type MtaJob = Box<dyn FnOnce() + Send + 'static>;

/// 常驻 WinRT MTA 工作线程：只初始化一次 `RO_INIT_MULTITHREADED`，
/// 避免短线程反复 `RoUninitialize` 提前销毁进程级 MTA 引发 `Windows.Media.Ocr` 后台回调访问冲突。
fn mta_sender() -> EngineResult<&'static mpsc::Sender<MtaJob>> {
    static SENDER: OnceLock<Result<mpsc::Sender<MtaJob>, String>> = OnceLock::new();
    let res = SENDER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<MtaJob>();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        thread::Builder::new()
            .name("om-win-ocr-mta".to_string())
            .spawn(move || {
                let init = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
                    .map_err(|e| format!("无法初始化 Windows 运行时（{e}）"));
                let ok = init.is_ok();
                let _ = ready_tx.send(init);
                if !ok {
                    return;
                }
                while let Ok(job) = rx.recv() {
                    job();
                }
            })
            .map_err(|e| format!("启动 Windows OCR 线程失败：{e}"))?;
        ready_rx
            .recv()
            .map_err(|_| "Windows OCR 线程初始化异常退出".to_string())??;
        Ok(tx)
    });
    res.as_ref().map_err(|e| EngineError::failed(e.clone()))
}

fn run_in_mta<T, F>(_name: &str, f: F) -> EngineResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> EngineResult<T> + Send + 'static,
{
    let tx = mta_sender()?;
    let (res_tx, res_rx) = mpsc::sync_channel(1);
    tx.send(Box::new(move || {
        let _ = res_tx.send(f());
    }))
    .map_err(|_| EngineError::failed("Windows OCR 工作线程不可用"))?;
    res_rx
        .recv_timeout(OCR_TIMEOUT + Duration::from_secs(2))
        .map_err(|err| match err {
            mpsc::RecvTimeoutError::Timeout => {
                EngineError::new(ErrorKind::Timeout, "Windows OCR 工作线程响应超时")
            }
            mpsc::RecvTimeoutError::Disconnected => {
                EngineError::failed("Windows OCR 工作线程异常退出")
            }
        })?
}

fn language_candidates(tag: &str) -> Vec<&str> {
    let mut list = vec![tag];
    if tag.eq_ignore_ascii_case("zh-Hans") {
        list.push("zh-Hans-CN");
    } else if tag.eq_ignore_ascii_case("zh-CN") {
        list.push("zh-Hans-CN");
        list.push("zh-Hans");
    }
    list
}

fn try_language_ocr(tag: &str) -> EngineResult<Option<OcrEngine>> {
    let language = Language::CreateLanguage(&HSTRING::from(tag))
        .map_err(|e| EngineError::validation(format!("无效的 OCR 语言标识 '{tag}'：{e}")))?;
    let supported = OcrEngine::IsLanguageSupported(&language)
        .map_err(|e| EngineError::failed(format!("检查 Windows OCR 语言支持失败：{e}")))?;
    if !supported {
        return Ok(None);
    }
    let engine = OcrEngine::TryCreateFromLanguage(&language)
        .map_err(|e| EngineError::failed(format!("创建 Windows OCR 引擎失败：{e}")))?;
    Ok(Some(engine))
}

fn create_ocr_engine(preferred_lang: &str) -> EngineResult<OcrEngine> {
    for candidate in language_candidates(preferred_lang) {
        if let Ok(Some(engine)) = try_language_ocr(candidate) {
            return Ok(engine);
        }
    }
    if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
        return Ok(engine);
    }
    if let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() {
        let count = langs.Size().unwrap_or(0);
        for i in 0..count {
            if let Ok(lang) = langs.GetAt(i) {
                if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                    return Ok(engine);
                }
            }
        }
    }
    Err(EngineError::dependency_missing(format!(
        "Windows 未安装可用的 OCR 语言包（请求语言：{preferred_lang}）"
    )))
}

struct RawOcrLine {
    text: String,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

fn fit_bgra_to_limit(width: u32, height: u32, bgra: Vec<u8>, limit: u32) -> (u32, u32, Vec<u8>) {
    let longest = width.max(height);
    if limit == 0 || longest <= limit {
        return (width, height, bgra);
    }
    let tw = ((width as u64 * limit as u64) / longest as u64).max(1) as u32;
    let th = ((height as u64 * limit as u64) / longest as u64).max(1) as u32;
    let mut out = Vec::with_capacity(tw as usize * th as usize * 4);
    for row in 0..th {
        let sy = (((2 * row as u64 + 1) * height as u64) / (2 * th as u64))
            .min(height as u64 - 1) as usize;
        for col in 0..tw {
            let sx = (((2 * col as u64 + 1) * width as u64) / (2 * tw as u64))
                .min(width as u64 - 1) as usize;
            let off = (sy * width as usize + sx) * 4;
            out.extend_from_slice(&bgra[off..off + 4]);
        }
    }
    (tw, th, out)
}

fn recognize_bgra(
    engine: &OcrEngine,
    width: u32,
    height: u32,
    bgra: Vec<u8>,
) -> EngineResult<Vec<RawOcrLine>> {
    let limit = OcrEngine::MaxImageDimension()
        .map_err(|e| EngineError::failed(format!("读取 Windows OCR 尺寸限制失败：{e}")))?;
    let (w, h, bgra) = fit_bgra_to_limit(width, height, bgra, limit);

    let writer = DataWriter::new()
        .map_err(|e| EngineError::failed(format!("创建 OCR 图像缓冲区失败：{e}")))?;
    writer
        .WriteBytes(&bgra)
        .map_err(|e| EngineError::failed(format!("写入 OCR 图像缓冲区失败：{e}")))?;
    let buffer = writer
        .DetachBuffer()
        .map_err(|e| EngineError::failed(format!("获取 OCR 图像缓冲区失败：{e}")))?;
    let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        w as i32,
        h as i32,
        BitmapAlphaMode::Ignore,
    )
    .map_err(|e| EngineError::failed(format!("创建 OCR 位图失败：{e}")))?;

    let op = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| EngineError::failed(format!("启动 Windows OCR 识别失败：{e}")))?;
    let (tx, rx) = mpsc::sync_channel(1);
    op.SetCompleted(&AsyncOperationCompletedHandler::new(move |_, _| {
        let _ = tx.try_send(());
        Ok(())
    }))
    .map_err(|e| EngineError::failed(format!("等待 Windows OCR 完成失败：{e}")))?;

    if rx.recv_timeout(OCR_TIMEOUT).is_err() {
        let _ = op.Cancel();
        return Err(EngineError::new(ErrorKind::Timeout, "Windows OCR 识别超时"));
    }

    let result = op
        .GetResults()
        .map_err(|e| EngineError::failed(format!("获取 Windows OCR 结果失败：{e}")))?;
    let lines = result
        .Lines()
        .map_err(|e| EngineError::failed(format!("读取 OCR 行列表失败：{e}")))?;
    let line_count = lines
        .Size()
        .map_err(|e| EngineError::failed(format!("读取 OCR 行数失败：{e}")))?;

    let wf = w as f32;
    let hf = h as f32;
    let mut out = Vec::with_capacity(line_count as usize);
    for i in 0..line_count {
        let line = lines
            .GetAt(i)
            .map_err(|e| EngineError::failed(format!("读取 OCR 行失败：{e}")))?;
        let words = line
            .Words()
            .map_err(|e| EngineError::failed(format!("读取 OCR 字词失败：{e}")))?;
        let word_count = words
            .Size()
            .map_err(|e| EngineError::failed(format!("读取 OCR 字词数失败：{e}")))?;
        let mut bounds: Option<(f32, f32, f32, f32)> = None;
        for j in 0..word_count {
            let word = words
                .GetAt(j)
                .map_err(|e| EngineError::failed(format!("读取 OCR 字词失败：{e}")))?;
            let rect: Rect = word
                .BoundingRect()
                .map_err(|e| EngineError::failed(format!("读取 OCR 字词外接框失败：{e}")))?;
            let l = (rect.X / wf).clamp(0.0, 1.0);
            let t = (rect.Y / hf).clamp(0.0, 1.0);
            let r = ((rect.X + rect.Width) / wf).clamp(0.0, 1.0);
            let b = ((rect.Y + rect.Height) / hf).clamp(0.0, 1.0);
            if l < r && t < b {
                bounds = Some(match bounds {
                    Some((bl, bt, br, bb)) => (bl.min(l), bt.min(t), br.max(r), bb.max(b)),
                    None => (l, t, r, b),
                });
            }
        }
        if let Some((left, top, right, bottom)) = bounds {
            let text = line
                .Text()
                .map_err(|e| EngineError::failed(format!("读取 OCR 文本失败：{e}")))?
                .to_string();
            out.push(RawOcrLine {
                text,
                left,
                top,
                right,
                bottom,
            });
        }
    }
    Ok(out)
}
