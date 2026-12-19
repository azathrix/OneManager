//! 开发者采集与调试工作台 Tauri 命令（只读窗口枚举、静默抓帧、UID 遮罩、模板/色域预览与特征导出）。

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use om_engine::{
    capture::create_capture,
    frame::ColorRange,
    geometry::NormRect,
    package::{validate_feature_name, FeatureCatalog, FeatureSpec},
    target::{ensure_dpi_aware, WindowTarget},
    vision::{
        apply_mask, color_percent, crop_frame_png, decode_png_to_frame, encode_png,
        recognize_text, CompositeOcrRecognizer, OcrOptions, PureRustTemplateMatcher, TemplateImage,
        DEFAULT_UID_MASK_RECT,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use windows::{
    core::PWSTR,
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, RECT},
        System::Threading::{
            GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetClientRect, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW,
            GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, GWL_EXSTYLE,
            WS_EX_TOOLWINDOW,
        },
    },
};

const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowSummary {
    pub hwnd: isize,
    pub title: String,
    pub process_name: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapturePreview {
    pub width: u32,
    pub height: u32,
    pub png_base64: String,
    pub elapsed_ms: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchHitDto {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub score: f32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchPreview {
    pub hits: Vec<MatchHitDto>,
    pub elapsed_ms: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrLineDto {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub score: f32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrPreview {
    pub lines: Vec<OcrLineDto>,
    pub backend: String,
    pub elapsed_ms: u64,
}

/// 颜色范围参数，同时兼容扁平字段（`rMin`/`rMax`…）与通道数组（`r: [min, max]`…）。
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum ColorRangeDto {
    Flat {
        #[serde(rename = "rMin", alias = "r_min")]
        r_min: u8,
        #[serde(rename = "rMax", alias = "r_max")]
        r_max: u8,
        #[serde(rename = "gMin", alias = "g_min")]
        g_min: u8,
        #[serde(rename = "gMax", alias = "g_max")]
        g_max: u8,
        #[serde(rename = "bMin", alias = "b_min")]
        b_min: u8,
        #[serde(rename = "bMax", alias = "b_max")]
        b_max: u8,
    },
    Channels {
        r: [u8; 2],
        g: [u8; 2],
        b: [u8; 2],
    },
}

impl ColorRangeDto {
    fn to_range(&self) -> Result<ColorRange, String> {
        let range = match *self {
            Self::Flat {
                r_min,
                r_max,
                g_min,
                g_max,
                b_min,
                b_max,
            } => [(r_min, r_max), (g_min, g_max), (b_min, b_max)],
            Self::Channels { r, g, b } => [(r[0], r[1]), (g[0], g[1]), (b[0], b[1])],
        };
        for (name, (min, max)) in [("R", range[0]), ("G", range[1]), ("B", range[2])] {
            if min > max {
                return Err(format!("颜色通道 {name} 的最小值({min})大于最大值({max})"));
            }
        }
        Ok(range)
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub features_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template_path: Option<String>,
}

/// 只读枚举当前桌面上可见且有客户区的顶层窗口（排除自身进程）。
#[tauri::command]
pub fn dev_list_windows() -> Result<Vec<WindowSummary>, String> {
    ensure_dpi_aware();
    struct EnumCtx {
        self_pid: u32,
        list: Vec<WindowSummary>,
    }

    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
        let ctx = &mut *(lparam.0 as *mut EnumCtx);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return true.into();
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return true.into();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == ctx.self_pid {
            return true.into();
        }
        let title_len = GetWindowTextLengthW(hwnd);
        if title_len <= 0 {
            return true.into();
        }
        let mut rect = RECT::default();
        if GetClientRect(hwnd, &mut rect).is_err() {
            return true.into();
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 {
            return true.into();
        }
        let mut title_buf = vec![0u16; title_len as usize + 1];
        let copied = GetWindowTextW(hwnd, &mut title_buf);
        let title = String::from_utf16_lossy(&title_buf[..copied as usize])
            .trim()
            .to_string();
        if title.is_empty() {
            return true.into();
        }
        let process_name = query_process_name(pid).unwrap_or_default();
        ctx.list.push(WindowSummary {
            hwnd: hwnd.0 as isize,
            title,
            process_name,
            width: width as u32,
            height: height as u32,
        });
        true.into()
    }

    let mut ctx = EnumCtx {
        self_pid: unsafe { GetCurrentProcessId() },
        list: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(callback), LPARAM(&mut ctx as *mut EnumCtx as isize));
    }
    ctx.list
        .sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    Ok(ctx.list)
}

fn query_process_name(pid: u32) -> Option<String> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .is_ok();
    let _ = unsafe { CloseHandle(handle) };
    if !ok || len == 0 {
        return None;
    }
    let full = String::from_utf16_lossy(&buf[..len as usize]);
    Path::new(&full)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
}

/// 静默抓取指定窗口的一帧画面（不抢焦点、不发送输入），可选遮罩 UID 区域。
#[tauri::command]
pub async fn dev_capture_window(
    hwnd: isize,
    backend: Option<String>,
    mask_uid: Option<bool>,
    mask_rect: Option<NormRect>,
) -> Result<CapturePreview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        capture_window_sync(hwnd, backend, mask_uid, mask_rect)
    })
    .await
    .map_err(|_| "静默采集窗口画面时发生异常。".to_string())?
}

fn capture_window_sync(
    hwnd: isize,
    backend: Option<String>,
    mask_uid: Option<bool>,
    mask_rect: Option<NormRect>,
) -> Result<CapturePreview, String> {
    let start = Instant::now();
    let handle = HWND(hwnd as *mut _);
    if handle.0.is_null() || !unsafe { IsWindow(Some(handle)) }.as_bool() {
        return Err("目标窗口句柄无效或已关闭".into());
    }
    let mut pid = 0u32;
    let thread_id = unsafe { GetWindowThreadProcessId(handle, Some(&mut pid)) };
    if thread_id == 0 || pid == 0 {
        return Err("无法读取目标窗口所属进程".into());
    }
    if pid == unsafe { GetCurrentProcessId() } {
        return Err("不能采集 OneManager 自身窗口".into());
    }

    let backend_id = backend
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("wgc");
    if !matches!(backend_id, "wgc" | "print_window" | "dxgi") {
        return Err(format!("不支持的窗口采集方式：{backend_id}"));
    }

    let target = WindowTarget::win32(hwnd, pid).map_err(|e| e.message)?;
    let mut cap = create_capture(backend_id).map_err(|e| e.message)?;
    let result = cap.capture(&target);
    cap.close();
    let mut frame = result.map_err(|e| e.message)?;

    if mask_uid.unwrap_or(false) {
        let rect = match mask_rect {
            Some(r) => NormRect::new(r.x, r.y, r.w, r.h).map_err(|e| e.message)?,
            None => DEFAULT_UID_MASK_RECT,
        };
        apply_mask(&mut frame, rect);
    }

    let png = encode_png(&frame).map_err(|e| e.message)?;
    Ok(CapturePreview {
        width: frame.width,
        height: frame.height,
        png_base64: BASE64.encode(&png),
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

/// 读取本地 PNG 文件并返回预览数据。
#[tauri::command]
pub fn dev_load_image(path: String) -> Result<CapturePreview, String> {
    let start = Instant::now();
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("图片路径不能为空".into());
    }
    let meta = fs::metadata(trimmed).map_err(|e| format!("无法访问图片文件：{e}"))?;
    if !meta.is_file() {
        return Err("指定路径不是文件".into());
    }
    if meta.len() > MAX_IMAGE_BYTES {
        return Err("图片文件大小超出 64 MiB 上限".into());
    }
    let bytes = fs::read(trimmed).map_err(|e| format!("读取图片文件失败：{e}"))?;
    let frame = decode_png_to_frame(&bytes).map_err(|e| e.message)?;
    Ok(CapturePreview {
        width: frame.width,
        height: frame.height,
        png_base64: BASE64.encode(&bytes),
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

/// 在工作台预览纯 Rust 模板匹配结果与耗时。
#[tauri::command]
pub fn dev_preview_match(
    image_png_base64: String,
    template_png_base64: String,
    roi: Option<NormRect>,
    threshold: Option<f32>,
    max_results: Option<usize>,
) -> Result<MatchPreview, String> {
    let start = Instant::now();
    let image_bytes = decode_base64_png(&image_png_base64)?;
    let template_bytes = decode_base64_png(&template_png_base64)?;
    let frame = decode_png_to_frame(&image_bytes).map_err(|e| e.message)?;
    // 预览匹配默认以当前画布尺寸作为参考分辨率，避免对同图裁剪出的模板产生非预期缩放。
    let template = TemplateImage::from_png_bytes_with_ref(&template_bytes, frame.width, frame.height)
        .map_err(|e| e.message)?;
    let valid_roi = match roi {
        Some(r) => Some(NormRect::new(r.x, r.y, r.w, r.h).map_err(|e| e.message)?),
        None => None,
    };
    let matcher = PureRustTemplateMatcher::new();
    let hits = matcher
        .match_image(
            &frame,
            &template,
            valid_roi,
            threshold.unwrap_or(0.8),
            max_results.unwrap_or(10),
        )
        .map_err(|e| e.message)?;
    let dto = hits
        .into_iter()
        .map(|h| MatchHitDto {
            x: h.rect.x,
            y: h.rect.y,
            w: h.rect.w,
            h: h.rect.h,
            score: h.score,
        })
        .collect();
    Ok(MatchPreview {
        hits: dto,
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

/// 在工作台预览 OCR 识别结果（优先已缓存的 PP-OCRv4 ONNX，否则自动回退 Windows OCR）。
#[tauri::command]
pub async fn dev_preview_ocr(
    image_png_base64: String,
    roi: Option<NormRect>,
    digits_only: Option<bool>,
) -> Result<OcrPreview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        preview_ocr_sync(image_png_base64, roi, digits_only)
    })
    .await
    .map_err(|_| "执行 OCR 预览时发生异常。".to_string())?
}

fn preview_ocr_sync(
    image_png_base64: String,
    roi: Option<NormRect>,
    digits_only: Option<bool>,
) -> Result<OcrPreview, String> {
    let start = Instant::now();
    let image_bytes = decode_base64_png(&image_png_base64)?;
    let frame = decode_png_to_frame(&image_bytes).map_err(|e| e.message)?;
    let valid_roi = match roi {
        Some(r) => Some(NormRect::new(r.x, r.y, r.w, r.h).map_err(|e| e.message)?),
        None => None,
    };
    let opts = OcrOptions {
        lang: None,
        digits_only: digits_only.unwrap_or(false),
        color_mask: None,
        preprocess: None,
    };
    let runtime_paths = crate::repository::data_dir()
        .map(|dir| crate::runtimes::scan_cached_runtime_paths(&dir))
        .unwrap_or_default();
    let backend = CompositeOcrRecognizer::from_runtime_paths(&runtime_paths)
        .backend_name()
        .to_string();
    let lines = recognize_text(&frame, valid_roi, &opts, &runtime_paths).map_err(|e| e.message)?;
    let dto = lines
        .into_iter()
        .map(|line| OcrLineDto {
            text: line.text,
            x: line.rect.x,
            y: line.rect.y,
            w: line.rect.w,
            h: line.rect.h,
            score: line.confidence,
        })
        .collect();
    Ok(OcrPreview {
        lines: dto,
        backend,
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

/// 在工作台预览指定归一化 ROI 内的 RGB 色域占比（0.0–1.0）。
#[tauri::command]
pub fn dev_preview_color(
    image_png_base64: String,
    roi: NormRect,
    range: ColorRangeDto,
) -> Result<f32, String> {
    let valid_roi = NormRect::new(roi.x, roi.y, roi.w, roi.h).map_err(|e| e.message)?;
    let color_range = range.to_range()?;
    let bytes = decode_base64_png(&image_png_base64)?;
    let frame = decode_png_to_frame(&bytes).map_err(|e| e.message)?;
    Ok(color_percent(&frame, valid_roi, color_range) as f32)
}

/// 导出命名区域（`kind == "box"`）或视觉特征与裁剪模板（`kind == "feature"`）到插件包 `assets/`。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn dev_export_feature(
    pack_dir: String,
    name: String,
    kind: String,
    image_png_base64: String,
    rect: NormRect,
    ref_width: Option<u32>,
    ref_height: Option<u32>,
    threshold: Option<f32>,
    description: Option<String>,
) -> Result<ExportResult, String> {
    validate_feature_name(&name).map_err(|e| e.message)?;
    let valid_rect = NormRect::new(rect.x, rect.y, rect.w, rect.h).map_err(|e| e.message)?;

    let trimmed_dir = pack_dir.trim();
    if trimmed_dir.is_empty() {
        return Err("插件包目录不能为空".into());
    }
    let root = fs::canonicalize(trimmed_dir)
        .map_err(|e| format!("无法访问插件包目录 '{trimmed_dir}'：{e}"))?;
    if !root.is_dir() {
        return Err("指定的插件包路径不是目录".into());
    }

    let assets_dir = root.join("assets");
    fs::create_dir_all(&assets_dir).map_err(|e| format!("创建 assets 目录失败：{e}"))?;
    let features_path = assets_dir.join("features.json");

    let mut catalog = if features_path.is_file() {
        FeatureCatalog::load_from_file(&features_path).map_err(|e| e.message)?
    } else {
        FeatureCatalog::default()
    };
    if let Some(rw) = ref_width {
        if rw == 0 {
            return Err("refWidth 必须大于 0".into());
        }
        catalog.reference_width = rw;
    }
    if let Some(rh) = ref_height {
        if rh == 0 {
            return Err("refHeight 必须大于 0".into());
        }
        catalog.reference_height = rh;
    }

    let template_path: Option<PathBuf> = match kind.trim() {
        "box" => {
            catalog.boxes.insert(name, valid_rect);
            None
        }
        "feature" => {
            let thr = threshold.unwrap_or(0.85);
            if !thr.is_finite() || !(0.0..=1.0).contains(&thr) {
                return Err("threshold 必须在 [0.0, 1.0] 范围内".into());
            }
            let image_bytes = decode_base64_png(&image_png_base64)?;
            let frame = decode_png_to_frame(&image_bytes).map_err(|e| e.message)?;
            let cropped = crop_frame_png(&frame, valid_rect).map_err(|e| e.message)?;

            let templates_dir = assets_dir.join("templates");
            fs::create_dir_all(&templates_dir)
                .map_err(|e| format!("创建 templates 目录失败：{e}"))?;
            let canonical_templates = fs::canonicalize(&templates_dir)
                .map_err(|e| format!("无法规范化 templates 目录：{e}"))?;
            let out_file = canonical_templates.join(format!("{name}.png"));
            if out_file.parent() != Some(canonical_templates.as_path()) {
                return Err("模板文件路径越界".into());
            }
            fs::write(&out_file, cropped).map_err(|e| format!("写入模板图片失败：{e}"))?;

            catalog.features.insert(
                name.clone(),
                FeatureSpec {
                    template: format!("templates/{name}.png"),
                    r#box: Some(valid_rect),
                    threshold: thr,
                    ref_width: None,
                    ref_height: None,
                    preprocess: None,
                    h_variance: None,
                    v_variance: None,
                    h_center: None,
                    v_center: None,
                    description: description.unwrap_or_default(),
                },
            );
            Some(out_file)
        }
        other => return Err(format!("不支持的导出类型 '{other}'（仅支持 box 或 feature）")),
    };

    catalog
        .save_to_file(&features_path)
        .map_err(|e| e.message)?;

    Ok(ExportResult {
        features_path: features_path.to_string_lossy().to_string(),
        template_path: template_path.map(|p| p.to_string_lossy().to_string()),
    })
}

fn decode_base64_png(raw: &str) -> Result<Vec<u8>, String> {
    let trimmed = raw.trim();
    let payload = trimmed
        .split_once("base64,")
        .map(|(_, rest)| rest)
        .unwrap_or(trimmed);
    if payload.is_empty() {
        return Err("PNG Base64 数据不能为空".into());
    }
    BASE64
        .decode(payload)
        .map_err(|e| format!("Base64 解码失败：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use om_engine::frame::Frame;
    use tempfile::TempDir;

    fn sample_frame_base64() -> (Frame, String) {
        let mut frame = Frame::solid(200, 100, [20, 30, 40], 1);
        for y in 20..50 {
            for x in 40..90 {
                let r = ((x - 40) * 5).min(255) as u8;
                let g = ((y - 20) * 8).min(255) as u8;
                let b = (((x + y) * 3) % 255) as u8;
                frame.set_rgb(x, y, [r, g, b]);
            }
        }
        let png = encode_png(&frame).unwrap();
        (frame, BASE64.encode(&png))
    }

    #[test]
    fn export_feature_and_box_with_path_traversal_guard() {
        let tmp = TempDir::new().unwrap();
        let (_, img_b64) = sample_frame_base64();
        let rect = NormRect::new(0.2, 0.2, 0.25, 0.3).unwrap();

        // 1. 导出 box
        let res_box = dev_export_feature(
            tmp.path().to_string_lossy().to_string(),
            "activity_area".into(),
            "box".into(),
            String::new(),
            rect,
            Some(1920),
            Some(1080),
            None,
            None,
        )
        .unwrap();
        assert!(Path::new(&res_box.features_path).is_file());
        assert!(res_box.template_path.is_none());

        // 2. 导出 feature
        let res_feat = dev_export_feature(
            tmp.path().to_string_lossy().to_string(),
            "claim_btn-1".into(),
            "feature".into(),
            img_b64.clone(),
            rect,
            Some(1920),
            Some(1080),
            Some(0.88),
            Some("领奖按钮".into()),
        )
        .unwrap();
        let tpl_path = res_feat.template_path.as_ref().unwrap();
        assert!(Path::new(tpl_path).is_file());
        let tpl_img = TemplateImage::from_file(Path::new(tpl_path)).unwrap();
        assert_eq!((tpl_img.width, tpl_img.height), (50, 30));

        let loaded = FeatureCatalog::load_from_file(Path::new(&res_feat.features_path)).unwrap();
        assert_eq!(loaded.reference_width, 1920);
        assert_eq!(loaded.reference_height, 1080);
        assert!(loaded.boxes.contains_key("activity_area"));
        let spec = loaded.features.get("claim_btn-1").unwrap();
        assert_eq!(spec.template, "templates/claim_btn-1.png");
        assert_eq!(spec.threshold, 0.88);
        assert_eq!(spec.description, "领奖按钮");

        // 3. 防路径穿越与非法名称
        for bad_name in [
            "",
            "../escape",
            "..\\escape",
            "sub/name",
            "sub\\name",
            "bad name",
            "foo.png",
        ] {
            let err = dev_export_feature(
                tmp.path().to_string_lossy().to_string(),
                bad_name.into(),
                "feature".into(),
                img_b64.clone(),
                rect,
                None,
                None,
                None,
                None,
            );
            assert!(err.is_err(), "应拒绝非法特征名: {bad_name:?}");
        }

        // 4. 非法越界矩形
        let bad_rect = NormRect {
            x: 0.9,
            y: 0.2,
            w: 0.5,
            h: 0.2,
        };
        assert!(dev_export_feature(
            tmp.path().to_string_lossy().to_string(),
            "ok_name".into(),
            "box".into(),
            String::new(),
            bad_rect,
            None,
            None,
            None,
            None,
        )
        .is_err());
    }

    #[test]
    fn preview_load_match_and_color_roundtrip() {
        let tmp = TempDir::new().unwrap();
        let (frame, img_b64) = sample_frame_base64();
        let img_path = tmp.path().join("sample.png");
        fs::write(&img_path, encode_png(&frame).unwrap()).unwrap();

        let loaded = dev_load_image(img_path.to_string_lossy().to_string()).unwrap();
        assert_eq!((loaded.width, loaded.height), (200, 100));

        let rect = NormRect::new(0.2, 0.2, 0.25, 0.3).unwrap();
        let tpl_png = crop_frame_png(&frame, rect).unwrap();
        let tpl_b64 = BASE64.encode(&tpl_png);

        let matched = dev_preview_match(
            format!("data:image/png;base64,{img_b64}"),
            tpl_b64,
            None,
            Some(0.95),
            Some(3),
        )
        .unwrap();
        assert_eq!(matched.hits.len(), 1);
        assert!(matched.hits[0].score > 0.99);
        assert!((matched.hits[0].x - 0.2).abs() < 0.01);
        assert!((matched.hits[0].y - 0.2).abs() < 0.01);

        let ratio = dev_preview_color(
            img_b64,
            NormRect::new(0.0, 0.0, 0.15, 0.15).unwrap(),
            ColorRangeDto::Flat {
                r_min: 15,
                r_max: 25,
                g_min: 25,
                g_max: 35,
                b_min: 35,
                b_max: 45,
            },
        )
        .unwrap();
        assert!(ratio > 0.99);
    }
}
