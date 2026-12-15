use super::{win, Image};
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
        },
        UI::{
            HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            Input::KeyboardAndMouse::IsWindowEnabled,
            WindowsAndMessaging::{
                GetAncestor, GetClientRect, GetDesktopWindow, GetShellWindow, GetWindow,
                GetWindowDisplayAffinity, GetWindowRect, GetWindowThreadProcessId, IsIconic,
                IsWindowVisible, GA_ROOT, GW_OWNER,
            },
        },
    },
};

const CAPTURE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_FRAME_PIXELS: usize = 32 * 1024 * 1024;

// This runs on the caller-owned capture thread, with WinRT already initialized.
pub(super) fn read(hwnd: HWND) -> Result<Image, String> {
    // Match the physical pixel coordinates used by both WGC and DWM.
    if unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }
        .0
        .is_null()
    {
        return Err("无法读取目标窗口的物理像素坐标".into());
    }
    let target = Target::inspect(hwnd)?;
    if !win(
        GraphicsCaptureSession::IsSupported(),
        "无法检查 Windows 窗口采集",
    )? {
        return Err("当前 Windows 环境不支持目标窗口采集".into());
    }

    let (device, context) = create_device()?;
    // The free-threaded frame pool also uses this D3D device.
    let multithread: ID3D11Multithread = win(context.cast(), "无法配置采集设备的多线程访问")?;
    let _ = unsafe { multithread.SetMultithreadProtected(true) };
    let dxgi: IDXGIDevice = win(device.cast(), "无法获取 DXGI 设备")?;
    let inspectable = win(
        unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) },
        "无法创建 Windows 窗口采集设备",
    )?;
    let capture_device: IDirect3DDevice = win(inspectable.cast(), "无法获取窗口采集设备")?;
    let interop = win(
        factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>(),
        "无法访问 Windows 窗口采集",
    )?;
    if Target::inspect(hwnd)? != target {
        return Err("目标窗口在采集前发生变化".into());
    }
    let item: GraphicsCaptureItem = win(
        unsafe { interop.CreateForWindow(hwnd) },
        "无法为目标窗口开启采集",
    )?;
    let item_size = win(item.Size(), "无法读取目标窗口采集尺寸")?;
    target.client_crop(item_size)?;
    let capture = Capture::new(item, &capture_device, item_size)?;
    let deadline = Instant::now() + CAPTURE_TIMEOUT;
    win(capture.session.StartCapture(), "无法开始采集目标窗口")?;

    // 不能把新建采集会话返回的第一张缓存图当作游戏正在更新的证据。
    let initial = capture.wait_for_frame(deadline)?;
    let first_time = win(initial.SystemRelativeTime(), "无法读取采集时间")?.Duration;
    let initial_image = target
        .shell_hidden
        .then(|| read_frame(&initial, &device, &context, &target, deadline))
        .transpose()?;
    win(initial.Close(), "无法释放首帧")?;
    let frame = capture.wait_for_frame(deadline)?;
    let next_time = win(frame.SystemRelativeTime(), "无法读取采集时间")?.Duration;
    if next_time <= first_time {
        return Err("鸣潮后台画面没有更新。".into());
    }
    let image = read_frame(&frame, &device, &context, &target, deadline);
    let _ = frame.Close();
    let image = image?;
    if capture.closed.load(Ordering::Acquire) || Target::inspect(hwnd)? != target {
        return Err("目标窗口在采集期间关闭或发生变化".into());
    }
    if initial_image.is_some_and(|first| first.bgra == image.bgra) {
        return Err("系统隐藏的窗口未检测到画面变化，无法确认游戏仍在渲染。".into());
    }
    let required_lit_pixels = (image.width * image.height / 2_000).max(1);
    if image
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] > 8 || pixel[1] > 8 || pixel[2] > 8)
        .take(required_lit_pixels)
        .count()
        < required_lit_pixels
    {
        return Err("目标窗口返回黑屏或受保护画面".into());
    }
    Ok(image)
}

#[derive(PartialEq)]
struct Target {
    thread_id: u32,
    process_id: u32,
    shell_hidden: bool,
    window: RECT,
    frame: RECT,
    client: RECT,
}

// Windows Shell 可能暂时隐藏仍在渲染的普通顶层窗口。此时只读取持续更新的帧。
fn shell_hidden(cloak: u32) -> Result<bool, String> {
    match cloak {
        0 => Ok(false),
        DWM_CLOAKED_SHELL => Ok(true),
        _ => Err("目标窗口由应用隐藏或继承了隐藏状态，无法读取。".into()),
    }
}

pub(crate) fn check_visibility(hwnd: HWND) -> Result<bool, String> {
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
    )?;
    shell_hidden(cloaked)
}

impl Target {
    fn inspect(hwnd: HWND) -> Result<Self, String> {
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
            return Err("目标窗口已关闭、隐藏、最小化或无法采集".into());
        }
        let mut process_id = 0;
        let thread_id = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process_id)) };
        if thread_id == 0 || process_id == 0 {
            return Err("无法验证目标窗口所属进程".into());
        }
        let mut affinity = 0u32;
        if unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) }.is_ok() && affinity != 0 {
            return Err("目标窗口禁止采集".into());
        }
        let shell_hidden = check_visibility(hwnd)?;
        let mut window = RECT::default();
        let mut frame = RECT::default();
        let mut client = RECT::default();
        win(
            unsafe { GetWindowRect(hwnd, &mut window) },
            "无法读取目标窗口位置",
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
        )?;
        win(
            unsafe { GetClientRect(hwnd, &mut client) },
            "无法读取目标窗口客户区",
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
                return Err(format!("无法定位目标窗口客户区（Win32 {}）", error.0));
            }
        }
        let [top_left, bottom_right] = corners;
        Ok(Self {
            thread_id,
            process_id,
            shell_hidden,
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

    fn client_crop(&self, size: SizeInt32) -> Result<D3D11_BOX, String> {
        let max_dimension = D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION as i32;
        if !(1..=max_dimension).contains(&size.Width)
            || !(1..=max_dimension).contains(&size.Height)
            || size.Width as usize * size.Height as usize > MAX_FRAME_PIXELS
        {
            return Err("目标窗口采集尺寸无效或过大".into());
        }
        // WGC normally excludes invisible resize borders. Accept the full window
        // rectangle if it exactly matches the frame on this Windows configuration.
        let matches = |rect: RECT| {
            rect.right - rect.left == size.Width && rect.bottom - rect.top == size.Height
        };
        let bounds = if matches(self.frame) {
            self.frame
        } else if matches(self.window) {
            self.window
        } else {
            return Err("采集尺寸与目标窗口不一致".into());
        };
        if self.client.left < bounds.left
            || self.client.top < bounds.top
            || self.client.right > bounds.right
            || self.client.bottom > bounds.bottom
            || self.client.left >= self.client.right
            || self.client.top >= self.client.bottom
        {
            return Err("采集画面未完整覆盖目标窗口客户区".into());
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

impl Capture {
    fn new(
        item: GraphicsCaptureItem,
        device: &IDirect3DDevice,
        size: SizeInt32,
    ) -> Result<Self, String> {
        let pool = win(
            Direct3D11CaptureFramePool::CreateFreeThreaded(
                device,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                1,
                size,
            ),
            "无法创建目标窗口帧池",
        )?;
        let session = match win(pool.CreateCaptureSession(&item), "无法创建目标窗口采集会话")
        {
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
        // Older WGC versions lack the cursor setting. Keep the OS capture indicator enabled.
        if let Err(error) = capture.session.SetIsCursorCaptureEnabled(false) {
            if error.code() != E_NOINTERFACE {
                win::<()>(Err(error), "无法配置目标窗口采集")?;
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
        )?);
        capture.frame_event = Some(win(
            capture
                .pool
                .FrameArrived(&TypedEventHandler::new(move |_, _| {
                    let _ = ready.try_send(());
                    Ok(())
                })),
            "无法监听目标窗口画面",
        )?);
        Ok(capture)
    }

    fn wait_for_frame(&self, deadline: Instant) -> Result<Direct3D11CaptureFrame, String> {
        let expiry = deadline.saturating_duration_since(Instant::now());
        self.frame_ready
            .recv_timeout(expiry)
            .map_err(|_| "采集目标窗口画面超时".to_string())?;
        if self.closed.load(Ordering::Acquire) {
            return Err("目标窗口在采集期间关闭".into());
        }
        win(self.pool.TryGetNextFrame(), "无法读取目标窗口画面")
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

fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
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
    )?;
    device
        .zip(context)
        .ok_or_else(|| "窗口采集设备初始化不完整".into())
}

fn read_frame(
    frame: &Direct3D11CaptureFrame,
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    target: &Target,
    deadline: Instant,
) -> Result<Image, String> {
    let size = win(frame.ContentSize(), "无法读取采集画面的尺寸")?;
    let crop = target.client_crop(size)?;
    let surface = win(frame.Surface(), "无法访问目标窗口画面")?;
    let access: IDirect3DDxgiInterfaceAccess = win(surface.cast(), "无法访问目标窗口纹理")?;
    let source: ID3D11Texture2D = win(unsafe { access.GetInterface() }, "无法读取目标窗口纹理")?;
    let mut source_desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { source.GetDesc(&mut source_desc) };
    if source_desc.Width < size.Width as u32
        || source_desc.Height < size.Height as u32
        || source_desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
        || source_desc.SampleDesc.Count != 1
    {
        return Err("目标窗口画面被裁切或纹理格式不受支持".into());
    }
    let width = crop.right - crop.left;
    let height = crop.bottom - crop.top;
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
    let mut staging = None;
    win(
        unsafe { device.CreateTexture2D(&description, None, Some(&mut staging)) },
        "无法创建客户区画面缓冲区",
    )?;
    let staging = staging.ok_or_else(|| "无法获取客户区画面缓冲区".to_string())?;
    // Copy only the client rectangle back from the GPU.
    unsafe {
        context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &source, 0, Some(&crop));
        context.Flush();
    }
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    loop {
        let result = unsafe {
            context.Map(
                &staging,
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
                    return Err("读取目标窗口客户区画面超时".into());
                }
                thread::sleep(Duration::from_millis(5));
            }
            err => win(err, "无法读取目标窗口客户区画面")?,
        }
    }
    // The staging texture is mapped for exactly this width and height, until Unmap below.
    let image = unsafe { copy_client_pixels(mapped, width as usize, height as usize) };
    unsafe { context.Unmap(&staging, 0) };
    image
}

unsafe fn copy_client_pixels(
    mapped: D3D11_MAPPED_SUBRESOURCE,
    width: usize,
    height: usize,
) -> Result<Image, String> {
    let row_len = width * 4;
    let pitch = mapped.RowPitch as usize;
    if pitch < row_len || mapped.pData.is_null() {
        return Err("目标窗口画面缓冲区无效".into());
    }
    let mut bgra = Vec::with_capacity(row_len * height);
    // The GPU may insert row padding.
    for row in 0..height {
        let bytes =
            unsafe { slice::from_raw_parts(mapped.pData.cast::<u8>().add(row * pitch), row_len) };
        bgra.extend_from_slice(bytes);
    }
    Ok(Image {
        width,
        height,
        bgra,
    })
}

#[cfg(test)]
mod tests;
