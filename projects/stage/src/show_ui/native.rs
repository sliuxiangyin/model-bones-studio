//! Win32 子窗口承载 wgpu Surface：直接呈现到交换链，不经过整帧 CPU 读回。
//!
//! 与 Studio 的 native_viewport 思路一致：GPUI 窗口里放一个 WS_CHILD 子窗口，
//! 由同一个消息循环分发消息；子窗口 WndProc 只把鼠标拖动、滚轮与按键转发到队列，
//! 由界面定时器取出并驱动导播/动作。SurfaceTexture 在本线程绘制并 present。

use std::{
    mem,
    num::NonZeroIsize,
    ptr,
    sync::{Mutex, OnceLock},
};

use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle,
};

use stage::render::GpuContext;

/// 子窗口转发的输入事件。
#[derive(Debug, Clone, Copy)]
pub enum ViewportEvent {
    /// 鼠标左键拖动增量（子窗口客户区像素）。
    Drag { dx: f32, dy: f32 },
    /// 滚轮格数（正为向前）。
    Wheel { delta: f32 },
    /// Win32 虚拟键码。
    Key { vk: u32 },
}

static EVENTS: OnceLock<Mutex<Vec<ViewportEvent>>> = OnceLock::new();
static LAST_MOUSE: OnceLock<Mutex<Option<(i32, i32)>>> = OnceLock::new();

fn events() -> &'static Mutex<Vec<ViewportEvent>> {
    EVENTS.get_or_init(|| Mutex::new(Vec::new()))
}

fn last_mouse() -> &'static Mutex<Option<(i32, i32)>> {
    LAST_MOUSE.get_or_init(|| Mutex::new(None))
}

fn push_event(event: ViewportEvent) {
    if let Ok(mut queue) = events().lock() {
        if queue.len() < 256 {
            queue.push(event);
        }
    }
}

/// 取出自上次调用以来累积的子窗口输入事件。
pub fn take_events() -> Vec<ViewportEvent> {
    events()
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

#[repr(C)]
struct WndClassExW {
    cb_size: u32,
    style: u32,
    lpfn_wnd_proc: Option<unsafe extern "system" fn(isize, u32, usize, isize) -> isize>,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: isize,
    h_icon: isize,
    h_cursor: isize,
    h_br_background: isize,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: isize,
}

const CLASS_NAME: &str = "StageShowViewport\0";
const WS_CHILD: u32 = 0x4000_0000;
const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
const WS_CLIPCHILDREN: u32 = 0x0200_0000;
const CS_HREDRAW: u32 = 0x0002;
const CS_VREDRAW: u32 = 0x0001;
const ERROR_CLASS_ALREADY_EXISTS: u32 = 1410;
const GWLP_HINSTANCE: i32 = -6;
const HWND_TOP: isize = 0;
const SWP_NOACTIVATE: u32 = 0x0010;
const SW_SHOWNA: i32 = 8;

unsafe extern "system" {
    fn RegisterClassExW(class: *const WndClassExW) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: isize,
        menu: isize,
        instance: isize,
        param: *const std::ffi::c_void,
    ) -> isize;
    fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn DestroyWindow(hwnd: isize) -> i32;
    fn SetWindowPos(
        hwnd: isize,
        insert_after: isize,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
    fn ShowWindow(hwnd: isize, cmd_show: i32) -> i32;
    fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
    fn SetFocus(hwnd: isize) -> isize;
    fn SetCapture(hwnd: isize) -> isize;
    fn ReleaseCapture() -> i32;
    fn GetModuleHandleW(name: *const u16) -> isize;
    fn GetLastError() -> u32;
}

fn last_error() -> u32 {
    unsafe { GetLastError() }
}

fn low_i16(value: isize) -> i16 {
    (value as u32 as u16) as i16
}

fn high_i16(value: isize) -> i16 {
    ((value as u64 >> 16) as u16) as i16
}

fn register_class() -> Result<Vec<u16>, String> {
    static REGISTERED: OnceLock<()> = OnceLock::new();
    let class_name: Vec<u16> = CLASS_NAME.encode_utf16().collect();
    if REGISTERED.get().is_none() {
        let instance = unsafe { GetModuleHandleW(ptr::null()) };
        let class = WndClassExW {
            cb_size: mem::size_of::<WndClassExW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfn_wnd_proc: Some(child_wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: instance,
            h_icon: 0,
            h_cursor: 0,
            h_br_background: 0,
            lpsz_menu_name: ptr::null(),
            lpsz_class_name: class_name.as_ptr(),
            h_icon_sm: 0,
        };
        let atom = unsafe { RegisterClassExW(&class) };
        if atom == 0 && last_error() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(format!("RegisterClassExW 失败：{}", last_error()));
        }
        let _ = REGISTERED.set(());
    }
    Ok(class_name)
}

unsafe extern "system" fn child_wnd_proc(
    hwnd: isize,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    match msg {
        0x0014 => 1, // WM_ERASEBKGND：交换链负责画面，不擦背景
        0x0201 => {
            // WM_LBUTTONDOWN：聚焦并捕获鼠标，开始拖动视角。
            unsafe {
                SetFocus(hwnd);
                SetCapture(hwnd);
            }
            let x = i32::from(low_i16(lparam));
            let y = i32::from(high_i16(lparam));
            if let Ok(mut point) = last_mouse().lock() {
                *point = Some((x, y));
            }
            0
        }
        0x0200 => {
            // WM_MOUSEMOVE：左键按下时转发拖动增量。
            if wparam & 1 != 0 {
                let x = i32::from(low_i16(lparam));
                let y = i32::from(high_i16(lparam));
                if let Ok(mut point) = last_mouse().lock() {
                    if let Some((px, py)) = *point {
                        let dx = (x - px) as f32;
                        let dy = (y - py) as f32;
                        if dx != 0.0 || dy != 0.0 {
                            push_event(ViewportEvent::Drag { dx, dy });
                        }
                    }
                    *point = Some((x, y));
                }
            }
            0
        }
        0x0202 => {
            // WM_LBUTTONUP
            if let Ok(mut point) = last_mouse().lock() {
                *point = None;
            }
            unsafe {
                ReleaseCapture();
            }
            0
        }
        0x020A => {
            // WM_MOUSEWHEEL：高字为带符号滚动量，120 为一格。
            let delta = f32::from(high_i16(wparam as isize)) / 120.0;
            push_event(ViewportEvent::Wheel { delta });
            0
        }
        0x0100 => {
            // WM_KEYDOWN：转发虚拟键码，由界面映射为快捷键。
            push_event(ViewportEvent::Key { vk: wparam as u32 });
            0
        }
        0x0204 | 0x0205 | 0x007B => 0, // 右键与上下文菜单：吞掉，避免弹出系统菜单
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// 配置好的交换链宿主。
pub struct SurfaceHost {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
}

impl SurfaceHost {
    unsafe fn new(
        instance: &wgpu::Instance,
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        raw_window_handle: RawWindowHandle,
        raw_display_handle: RawDisplayHandle,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(raw_display_handle),
            raw_window_handle,
        };
        let surface = unsafe { instance.create_surface_unsafe(target) }
            .map_err(|error| format!("创建 wgpu 交换链失败：{error}"))?;
        let caps = surface.get_capabilities(adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|format| *format == wgpu::TextureFormat::Rgba8Unorm)
            .or_else(|| {
                caps.formats
                    .iter()
                    .copied()
                    .find(|format| *format == wgpu::TextureFormat::Bgra8Unorm)
            })
            .ok_or_else(|| {
                format!(
                    "交换链不支持 Rgba8Unorm/Bgra8Unorm；可用格式：{:?}",
                    caps.formats
                )
            })?;
        let host = Self {
            surface,
            device: device.clone(),
            format,
            width: width.max(1),
            height: height.max(1),
        };
        host.configure();
        Ok(host)
    }

    fn configure(&self) {
        self.surface.configure(
            &self.device,
            &wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: self.format,
                width: self.width.max(1),
                height: self.height.max(1),
                present_mode: wgpu::PresentMode::AutoVsync,
                alpha_mode: wgpu::CompositeAlphaMode::Opaque,
                color_space: wgpu::SurfaceColorSpace::Auto,
                view_formats: vec![],
                desired_maximum_frame_latency: 2,
            },
        );
    }

    fn resize(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if width == self.width && height == self.height {
            return;
        }
        self.width = width;
        self.height = height;
        self.configure();
    }

    fn acquire(&self) -> Result<Option<wgpu::SurfaceTexture>, String> {
        match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => Ok(Some(texture)),
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.configure();
                Ok(None)
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                Ok(None)
            }
            wgpu::CurrentSurfaceTexture::Lost => Err("wgpu 交换链丢失".into()),
            wgpu::CurrentSurfaceTexture::Validation => Err("wgpu 交换链获取校验失败".into()),
        }
    }
}

/// 承载子窗口 HWND 与交换链。
pub struct ChildViewport {
    hwnd: isize,
    shown: bool,
    surface: Option<SurfaceHost>,
    width: u32,
    height: u32,
    failure: Option<String>,
}

impl ChildViewport {
    /// 在 GPUI 父窗口里创建隐藏的 WS_CHILD 子窗口。
    pub fn create(parent_hwnd: isize) -> Result<Self, String> {
        let class_name = register_class()?;
        let window_name: Vec<u16> = "stage-show-viewport\0".encode_utf16().collect();
        let instance = unsafe { GetModuleHandleW(ptr::null()) };
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                window_name.as_ptr(),
                WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                0,
                0,
                16,
                16,
                parent_hwnd,
                0,
                instance,
                ptr::null(),
            )
        };
        if hwnd == 0 {
            return Err(format!("CreateWindowExW 失败：{}", last_error()));
        }
        Ok(Self {
            hwnd,
            shown: false,
            surface: None,
            width: 0,
            height: 0,
            failure: None,
        })
    }

    /// 当前交换链格式名（尚未创建交换链时为 None）。
    pub fn format_name(&self) -> Option<String> {
        self.surface
            .as_ref()
            .map(|surface| format!("{:?}", surface.format))
    }

    /// 把子窗口贴到视口矩形，并在尺寸变化时重建/调整交换链。
    pub fn sync(
        &mut self,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        context: &GpuContext,
    ) -> Result<(), String> {
        if self.failure.is_some() {
            return Err(self.failure.clone().unwrap_or_default());
        }
        let width = width.max(1);
        let height = height.max(1);
        unsafe {
            if SetWindowPos(
                self.hwnd,
                HWND_TOP,
                x,
                y,
                width as i32,
                height as i32,
                SWP_NOACTIVATE,
            ) == 0
            {
                return Err(self.fail(format!("SetWindowPos 失败：{}", last_error())));
            }
            if !self.shown {
                ShowWindow(self.hwnd, SW_SHOWNA);
                self.shown = true;
            }
        }
        if self.surface.is_some() {
            if width != self.width || height != self.height {
                if let Some(surface) = self.surface.as_mut() {
                    surface.resize(width, height);
                }
                self.width = width;
                self.height = height;
            }
            return Ok(());
        }
        let mut raw = Win32WindowHandle::new(
            NonZeroIsize::new(self.hwnd).ok_or_else(|| "子窗口句柄为空".to_string())?,
        );
        raw.hinstance = NonZeroIsize::new(unsafe { GetWindowLongPtrW(self.hwnd, GWLP_HINSTANCE) });
        let display = RawDisplayHandle::Windows(WindowsDisplayHandle::new());
        let result = unsafe {
            SurfaceHost::new(
                &context.instance,
                &context.adapter,
                &context.device,
                RawWindowHandle::Win32(raw),
                display,
                width,
                height,
            )
        };
        match result {
            Ok(surface) => {
                self.surface = Some(surface);
                self.width = width;
                self.height = height;
                Ok(())
            }
            Err(error) => Err(self.fail(error)),
        }
    }

    /// 获取当前交换链纹理；Timeout/Occluded 时返回 None 跳过本帧。
    pub fn acquire(&mut self) -> Result<Option<wgpu::SurfaceTexture>, String> {
        if self.failure.is_some() {
            return Err(self.failure.clone().unwrap_or_default());
        }
        let Some(surface) = self.surface.as_ref() else {
            return Ok(None);
        };
        match surface.acquire() {
            Ok(texture) => Ok(texture),
            Err(error) => Err(self.fail(error)),
        }
    }

    fn fail(&mut self, message: String) -> String {
        self.failure = Some(message.clone());
        self.surface = None;
        message
    }
}

impl Drop for ChildViewport {
    fn drop(&mut self) {
        self.surface = None;
        if self.hwnd != 0 {
            unsafe {
                DestroyWindow(self.hwnd);
            }
            self.hwnd = 0;
        }
    }
}
