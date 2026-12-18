//! Windows Graphics Capture 有状态会话。由管理器原有的单次采集实现改写：
//! 会话在 `open` 时建立并持续运行，`capture` 取最新帧并裁出客户区。

use super::{mostly_black, CaptureBackend};
use crate::{
    error::{win, EngineError, EngineResult, ErrorKind},
    frame::Frame,
    target::{ensure_dpi_aware, WindowTarget},
};
use std::{
    mem::size_of,
    slice,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{factory, Interface},
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{
            Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
            GraphicsCaptureSession,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{GetLastError, SetLastError, ERROR_SUCCESS, E_NOINTERFACE, HWND, POINT, RECT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::{
                D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
                ID3D11Texture2D, D3D11_BOX, D3D11_CPU_ACCESS_READ,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
                D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ, D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION,
                D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
            },
            Dwm::{
                DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
                DWM_CLOAKED_SHELL,
            },
            Dxgi::{
                Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
                IDXGIAdapter, IDXGIDevice, DXGI_ERROR_WAS_STILL_DRAWING,
            },
            Gdi::MapWindowPoints,
        },
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
            RoInitialize, RO_INIT_MULTITHREADED,
        },
        UI::{
            Input::KeyboardAndMouse::IsWindowEnabled,
            WindowsAndMessaging::{
                GetAncestor, GetClientRect, GetDesktopWindow, GetShellWindow, GetWindow,
                GetWindowDisplayAffinity, GetWindowRect, IsIconic, IsWindowVisible, GA_ROOT,
                GW_OWNER,
            },
        },
    },
};

/// 首帧等待上限；会话已有画面后，只额外等待很短时间以拿到更新的一帧。
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(2);
const FRESH_FRAME_WAIT: Duration = Duration::from_millis(120);
const MAX_FRAME_PIXELS: usize = 32 * 1024 * 1024;

const FAIL: ErrorKind = ErrorKind::Failed;
const LOST: ErrorKind = ErrorKind::WindowLost;

#[derive(Default)]
pub struct WgcCapture {
    session: Option<Session>,
    next_id: u64,
}

impl WgcCapture {
    pub fn new() -> Self {
        Self {
            session: None,
            next_id: 1,
        }
    }
}

impl Drop for WgcCapture {
    fn drop(&mut self) {
        self.close();
    }
}

struct StagingBuffer {
    width: u32,
    height: u32,
    texture: ID3D11Texture2D,
}

struct Session {
    hwnd: isize,
    geometry: Geometry,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    capture_device: IDirect3DDevice,
    capture: Capture,
    staging: Option<StagingBuffer>,
    last: Option<Frame>,
}

impl CaptureBackend for WgcCapture {
    fn id(&self) -> &'static str {
        "wgc"
    }

    fn open(&mut self, target: &WindowTarget) -> EngineResult<()> {
        let hwnd = target
            .hwnd()
            .ok_or_else(|| EngineError::validation("WGC 采集需要真实窗口"))?;
        target.check()?;
        if let Some(session) = &self.session {
            if session.hwnd == hwnd.0 as isize && !session.capture.closed.load(Ordering::Acquire) {
                return Ok(());
            }
        }
        self.session = None;
        self.session = Some(Session::start(hwnd)?);
        Ok(())
    }

    fn capture(&mut self, target: &WindowTarget) -> EngineResult<Frame> {
        self.open(target)?;
        let hwnd = target.hwnd().expect("open 已校验句柄");
        let geometry = Geometry::inspect(hwnd)?;
        if let Some(session) = self.session.as_mut() {
            if !session.geometry.same_dimensions(&geometry) {
                // 仅客户区或窗口尺寸变化时重建帧池，复用已有 D3D11 设备。
                if session.recreate_pool(hwnd, geometry).is_err() {
                    self.session = None;
                    self.open(target)?;
                }
            } else {
                // 窗口仅平移、尺寸未变：保留帧池与 Staging Texture，只更新裁剪偏移。
                session.geometry = geometry;
            }
        }
        let session = self.session.as_mut().expect("会话已建立");
        let mut frame = session.next_frame()?;
        frame.frame_id = self.next_id;
        self.next_id += 1;
        target.check()?;
        Ok(frame)
    }

    fn diagnose(&mut self, target: &WindowTarget) -> EngineResult<String> {
        let frame = self.capture(target)?;
        if mostly_black(&frame) {
            return Err(EngineError::failed("目标窗口返回黑屏或受保护画面"));
        }
        Ok(format!("WGC 采集可用，画面 {}×{}", frame.width, frame.height))
    }

    fn close(&mut self) {
        self.session = None;
    }
}

impl Session {
    fn start(hwnd: HWND) -> EngineResult<Self> {
        ensure_dpi_aware();
        // WinRT 需在调用线程初始化；已初始化（含不同模式）时忽略返回值。
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        let geometry = Geometry::inspect(hwnd)?;
        if !win(GraphicsCaptureSession::IsSupported(), "无法检查 Windows 窗口采集", FAIL)? {
            return Err(EngineError::failed("当前 Windows 环境不支持目标窗口采集"));
        }
        let (device, context) = create_device()?;
        // 自由线程帧池与本设备共享，需开启多线程保护。
        let multithread: ID3D11Multithread =
            win(context.cast(), "无法配置采集设备的多线程访问", FAIL)?;
        let _ = unsafe { multithread.SetMultithreadProtected(true) };
        let dxgi: IDXGIDevice = win(device.cast(), "无法获取 DXGI 设备", FAIL)?;
        let inspectable = win(
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) },
            "无法创建 Windows 窗口采集设备",
            FAIL,
        )?;
        let capture_device: IDirect3DDevice =
            win(inspectable.cast(), "无法获取窗口采集设备", FAIL)?;
        let interop = win(
            factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>(),
            "无法访问 Windows 窗口采集",
            FAIL,
        )?;
        let item: GraphicsCaptureItem = win(
            unsafe { interop.CreateForWindow(hwnd) },
            "无法为目标窗口开启采集",
            FAIL,
        )?;
        let size = win(item.Size(), "无法读取目标窗口采集尺寸", FAIL)?;
        geometry.client_crop(size)?;
        let capture = Capture::new(item, &capture_device, size)?;
        win(capture.session.StartCapture(), "无法开始采集目标窗口", FAIL)?;
        Ok(Self {
            hwnd: hwnd.0 as isize,
            geometry,
            device,
            context,
            capture_device,
            capture,
            staging: None,
            last: None,
        })
    }

    /// 客户区或窗口尺寸变化时，复用已有 D3D11 设备重建 WGC 帧池与会话，并清空旧的 Staging Texture。
    fn recreate_pool(&mut self, hwnd: HWND, geometry: Geometry) -> EngineResult<()> {
        let interop = win(
            factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>(),
            "无法访问 Windows 窗口采集",
            FAIL,
        )?;
        let item: GraphicsCaptureItem = win(
            unsafe { interop.CreateForWindow(hwnd) },
            "无法为目标窗口重建采集",
            FAIL,
        )?;
        let size = win(item.Size(), "无法读取目标窗口采集尺寸", FAIL)?;
        geometry.client_crop(size)?;
        let capture = Capture::new(item, &self.capture_device, size)?;
        win(capture.session.StartCapture(), "无法重新开始采集目标窗口", FAIL)?;
        self.capture = capture;
        self.geometry = geometry;
        self.staging = None;
        self.last = None;
        Ok(())
    }

    /// 取尽量新的一帧：先拿帧池中已有的帧，再短暂等待更新的帧。
    /// 静止画面不会产生新帧，此时沿用上一帧（内容即当前画面）。
    fn next_frame(&mut self) -> EngineResult<Frame> {
        let mut newest = self.capture.try_frame()?;
        let wait = if newest.is_some() || self.last.is_some() {
            FRESH_FRAME_WAIT
        } else {
            FIRST_FRAME_TIMEOUT
        };
        if let Some(fresh) = self.capture.wait_frame(Instant::now() + wait)? {
            if let Some(old) = newest.replace(fresh) {
                let _ = old.Close();
            }
        }
        match newest {
            Some(frame) => {
                let image = read_frame(
                    &frame,
                    &self.device,
                    &self.context,
                    &self.geometry,
                    &mut self.staging,
                    Instant::now() + FIRST_FRAME_TIMEOUT,
                );
                let _ = frame.Close();
                let image = image?;
                self.last = Some(image.clone());
                Ok(image)
            }
            None => self
                .last
                .clone()
                .ok_or_else(|| EngineError::timeout("采集目标窗口画面超时")),
        }
    }
}

/// 窗口几何与身份快照，用于计算客户区裁剪并检测窗口变化。
#[derive(Clone, Copy, PartialEq)]
struct Geometry {
    window: RECT,
    frame: RECT,
    client: RECT,
}

impl Geometry {
    /// 判断窗口总尺寸与客户区尺寸是否未发生变化（忽略纯平移位置变化）。
    fn same_dimensions(&self, other: &Self) -> bool {
        let dims = |r: RECT| (r.right - r.left, r.bottom - r.top);
        dims(self.client) == dims(other.client)
            && dims(self.frame) == dims(other.frame)
            && dims(self.window) == dims(other.window)
    }
}

/// Shell 可能临时隐藏仍在渲染的顶层窗口，此时仍可读取；应用主动隐藏则拒绝。
fn check_cloak(hwnd: HWND) -> EngineResult<()> {
    let mut cloaked = 0u32;
    win(
        unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast(),
                size_of::<u32>() as u32,
            )
        },
        "无法检查目标窗口的可见状态",
        LOST,
    )?;
    match cloaked {
        0 | DWM_CLOAKED_SHELL => Ok(()),
        _ => Err(EngineError::window_lost(
            "目标窗口由应用隐藏或继承了隐藏状态，无法读取",
        )),
    }
}

impl Geometry {
    fn inspect(hwnd: HWND) -> EngineResult<Self> {
        if hwnd.is_invalid()
            || unsafe {
                hwnd == GetDesktopWindow()
                    || hwnd == GetShellWindow()
                    || hwnd != GetAncestor(hwnd, GA_ROOT)
                    || GetWindow(hwnd, GW_OWNER).is_ok()
                    || !IsWindowVisible(hwnd).as_bool()
                    || !IsWindowEnabled(hwnd).as_bool()
                    || IsIconic(hwnd).as_bool()
            }
        {
            return Err(EngineError::window_lost(
                "目标窗口已关闭、隐藏、最小化或无法采集",
            ));
        }
        let mut affinity = 0u32;
        if unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) }.is_ok() && affinity != 0 {
            return Err(EngineError::failed("目标窗口禁止采集"));
        }
        check_cloak(hwnd)?;
        let mut window = RECT::default();
        let mut frame = RECT::default();
        let mut client = RECT::default();
        win(
            unsafe { GetWindowRect(hwnd, &mut window) },
            "无法读取目标窗口位置",
            LOST,
        )?;
        win(
            unsafe {
                DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    (&mut frame as *mut RECT).cast(),
                    size_of::<RECT>() as u32,
                )
            },
            "无法读取目标窗口的可见边框",
            LOST,
        )?;
        win(
            unsafe { GetClientRect(hwnd, &mut client) },
            "无法读取目标窗口客户区",
            LOST,
        )?;
        let mut corners = [
            POINT {
                x: client.left,
                y: client.top,
            },
            POINT {
                x: client.right,
                y: client.bottom,
            },
        ];
        unsafe { SetLastError(ERROR_SUCCESS) };
        if unsafe { MapWindowPoints(Some(hwnd), None, &mut corners) } == 0 {
            let error = unsafe { GetLastError() };
            if error != ERROR_SUCCESS {
                return Err(EngineError::window_lost(format!(
                    "无法定位目标窗口客户区（Win32 {}）",
                    error.0
                )));
            }
        }
        let [top_left, bottom_right] = corners;
        Ok(Self {
            window,
            frame,
            client: RECT {
                left: top_left.x,
                top: top_left.y,
                right: bottom_right.x,
                bottom: bottom_right.y,
            },
        })
    }

    fn client_crop(&self, size: SizeInt32) -> EngineResult<D3D11_BOX> {
        let max_dimension = D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION as i32;
        if !(1..=max_dimension).contains(&size.Width)
            || !(1..=max_dimension).contains(&size.Height)
            || size.Width as usize * size.Height as usize > MAX_FRAME_PIXELS
        {
            return Err(EngineError::failed("目标窗口采集尺寸无效或过大"));
        }
        // WGC 通常不含不可见的缩放边框；若整窗矩形恰好匹配也接受。
        let matches =
            |rect: RECT| rect.right - rect.left == size.Width && rect.bottom - rect.top == size.Height;
        let bounds = if matches(self.frame) {
            self.frame
        } else if matches(self.window) {
            self.window
        } else {
            return Err(EngineError::failed("采集尺寸与目标窗口不一致"));
        };
        if self.client.left < bounds.left
            || self.client.top < bounds.top
            || self.client.right > bounds.right
            || self.client.bottom > bounds.bottom
            || self.client.left >= self.client.right
            || self.client.top >= self.client.bottom
        {
            return Err(EngineError::failed("采集画面未完整覆盖目标窗口客户区"));
        }
        Ok(D3D11_BOX {
            left: (self.client.left - bounds.left) as u32,
            top: (self.client.top - bounds.top) as u32,
            right: (self.client.right - bounds.left) as u32,
            bottom: (self.client.bottom - bounds.top) as u32,
            front: 0,
            back: 1,
        })
    }
}

struct Capture {
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    frame_event: Option<i64>,
    closed_event: Option<i64>,
    frame_ready: mpsc::Receiver<()>,
    closed: Arc<AtomicBool>,
}

// WinRT 对象均为敏捷（agile）对象，帧池为自由线程模式，可跨线程移动。
unsafe impl Send for Capture {}
unsafe impl Send for Session {}

impl Capture {
    fn new(
        item: GraphicsCaptureItem,
        device: &IDirect3DDevice,
        size: SizeInt32,
    ) -> EngineResult<Self> {
        let pool = win(
            Direct3D11CaptureFramePool::CreateFreeThreaded(
                device,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                1,
                size,
            ),
            "无法创建目标窗口帧池",
            FAIL,
        )?;
        let session = match win(
            pool.CreateCaptureSession(&item),
            "无法创建目标窗口采集会话",
            FAIL,
        ) {
            Ok(session) => session,
            Err(error) => {
                let _ = pool.Close();
                return Err(error);
            }
        };
        let (ready, frame_ready) = mpsc::sync_channel(1);
        let closed = Arc::new(AtomicBool::new(false));
        let mut capture = Self {
            item,
            pool,
            session,
            frame_event: None,
            closed_event: None,
            frame_ready,
            closed,
        };
        // 旧版 WGC 不支持关闭光标采集，忽略该能力缺失。
        if let Err(error) = capture.session.SetIsCursorCaptureEnabled(false) {
            if error.code() != E_NOINTERFACE {
                win::<()>(Err(error), "无法配置目标窗口采集", FAIL)?;
            }
        }
        let end_capture = Arc::clone(&capture.closed);
        let wake = ready.clone();
        capture.closed_event = Some(win(
            capture.item.Closed(&TypedEventHandler::new(move |_, _| {
                end_capture.store(true, Ordering::Release);
                let _ = wake.try_send(());
                Ok(())
            })),
            "无法监听目标窗口关闭",
            FAIL,
        )?);
        capture.frame_event = Some(win(
            capture
                .pool
                .FrameArrived(&TypedEventHandler::new(move |_, _| {
                    let _ = ready.try_send(());
                    Ok(())
                })),
            "无法监听目标窗口画面",
            FAIL,
        )?);
        Ok(capture)
    }

    fn check_open(&self) -> EngineResult<()> {
        if self.closed.load(Ordering::Acquire) {
            return Err(EngineError::window_lost("目标窗口在采集期间关闭"));
        }
        Ok(())
    }

    /// 非阻塞读取帧池中已有的帧。
    fn try_frame(&self) -> EngineResult<Option<Direct3D11CaptureFrame>> {
        if self.frame_ready.try_recv().is_err() {
            return Ok(None);
        }
        self.check_open()?;
        Ok(self.pool.TryGetNextFrame().ok())
    }

    fn wait_frame(&self, deadline: Instant) -> EngineResult<Option<Direct3D11CaptureFrame>> {
        let expiry = deadline.saturating_duration_since(Instant::now());
        if self.frame_ready.recv_timeout(expiry).is_err() {
            return Ok(None);
        }
        self.check_open()?;
        Ok(self.pool.TryGetNextFrame().ok())
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        if let Some(token) = self.frame_event {
            let _ = self.pool.RemoveFrameArrived(token);
        }
        if let Some(token) = self.closed_event {
            let _ = self.item.RemoveClosed(token);
        }
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

fn create_device() -> EngineResult<(ID3D11Device, ID3D11DeviceContext)> {
    let mut device = None;
    let mut context = None;
    win(
        unsafe {
            D3D11CreateDevice(
                None::<&IDXGIAdapter>,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        },
        "无法创建设备采集目标窗口",
        FAIL,
    )?;
    device
        .zip(context)
        .ok_or_else(|| EngineError::failed("窗口采集设备初始化不完整"))
}

fn read_frame(
    frame: &Direct3D11CaptureFrame,
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    geometry: &Geometry,
    staging_cache: &mut Option<StagingBuffer>,
    deadline: Instant,
) -> EngineResult<Frame> {
    let size = win(frame.ContentSize(), "无法读取采集画面的尺寸", FAIL)?;
    let crop = geometry.client_crop(size)?;
    let surface = win(frame.Surface(), "无法访问目标窗口画面", FAIL)?;
    let access: IDirect3DDxgiInterfaceAccess =
        win(surface.cast(), "无法访问目标窗口纹理", FAIL)?;
    let source: ID3D11Texture2D =
        win(unsafe { access.GetInterface() }, "无法读取目标窗口纹理", FAIL)?;
    let mut source_desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { source.GetDesc(&mut source_desc) };
    if source_desc.Width < size.Width as u32
        || source_desc.Height < size.Height as u32
        || source_desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
        || source_desc.SampleDesc.Count != 1
    {
        return Err(EngineError::failed("目标窗口画面被裁切或纹理格式不受支持"));
    }
    let width = crop.right - crop.left;
    let height = crop.bottom - crop.top;
    // 复用相同客户区尺寸的 Staging Texture，避免每帧重复分配显存/系统内存缓冲区。
    let needs_new = staging_cache
        .as_ref()
        .is_none_or(|buf| buf.width != width || buf.height != height);
    if needs_new {
        let description = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: source_desc.Format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut texture = None;
        win(
            unsafe { device.CreateTexture2D(&description, None, Some(&mut texture)) },
            "无法创建客户区画面缓冲区",
            FAIL,
        )?;
        let texture = texture.ok_or_else(|| EngineError::failed("无法获取客户区画面缓冲区"))?;
        *staging_cache = Some(StagingBuffer {
            width,
            height,
            texture,
        });
    }
    let staging = &staging_cache.as_ref().expect("staging 已初始化").texture;
    // 只把客户区从显存拷回。
    unsafe {
        context.CopySubresourceRegion(staging, 0, 0, 0, 0, &source, 0, Some(&crop));
        context.Flush();
    }
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    loop {
        let result = unsafe {
            context.Map(
                staging,
                0,
                D3D11_MAP_READ,
                D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                Some(&mut mapped),
            )
        };
        match result {
            Ok(()) => break,
            Err(error) if error.code() == DXGI_ERROR_WAS_STILL_DRAWING => {
                if Instant::now() >= deadline {
                    return Err(EngineError::timeout("读取目标窗口客户区画面超时"));
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => {
                return Err(EngineError::failed(format!(
                    "无法读取目标窗口客户区画面：{error}"
                )))
            }
        }
    }
    // 暂存纹理按本宽高映射，直到下方 Unmap 前都有效。
    let image = unsafe { copy_client_pixels(mapped, width as usize, height as usize) };
    unsafe { context.Unmap(staging, 0) };
    let bgra = image?;
    Frame::new(width, height, bgra, 0)
}

unsafe fn copy_client_pixels(
    mapped: D3D11_MAPPED_SUBRESOURCE,
    width: usize,
    height: usize,
) -> EngineResult<Vec<u8>> {
    let row_len = width * 4;
    let pitch = mapped.RowPitch as usize;
    if pitch < row_len || mapped.pData.is_null() {
        return Err(EngineError::failed("目标窗口画面缓冲区无效"));
    }
    let mut bgra = Vec::with_capacity(row_len * height);
    // GPU 可能在行尾插入填充字节。
    for row in 0..height {
        let bytes =
            unsafe { slice::from_raw_parts(mapped.pData.cast::<u8>().add(row * pitch), row_len) };
        bgra.extend_from_slice(bytes);
    }
    Ok(bgra)
}
