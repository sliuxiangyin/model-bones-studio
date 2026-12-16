//! Windows stage-C viewport host.
//!
//! A `WS_CHILD` HWND sits exactly over the viewport image rectangle. GPUI's
//! existing Windows message pump dispatches its messages to the WndProc here,
//! so no second message loop is started. The wgpu `Surface` is created and
//! configured on this (GUI) thread, while each acquired `SurfaceTexture` is
//! handed to the renderer thread for drawing and present.
//!
//! This file intentionally uses a small direct Win32 FFI surface instead of
//! pulling another wrapper crate into the binary. The window handle remains
//! owned by the GPUI thread for its whole lifetime.

use std::{
    env,
    mem,
    num::NonZeroIsize,
    ptr,
    sync::{
        Mutex, OnceLock,
        mpsc::{Receiver, SyncSender},
    },
};

use gpui_kit::*;
use raw_window_handle::{HasWindowHandle, RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};

use crate::config::WIDTH;
use crate::render::{GpuContext, SurfaceHost};

#[derive(Clone, Copy, Debug)]
pub(crate) enum NativeViewportEvent {
    MouseDown {
        x: f32,
        y: f32,
        shift: bool,
        control: bool,
        alt: bool,
    },
    MouseMove {
        x: f32,
        y: f32,
    },
    MouseUp {
        x: f32,
        y: f32,
    },
    Wheel {
        x: f32,
        y: f32,
        delta_y: f32,
    },
    KeyDown {
        key: char,
        is_held: bool,
        shift: bool,
        control: bool,
        alt: bool,
    },
}

#[derive(Clone, Copy)]
struct ViewportRect {
    /// Parent-client logical pixel position of the image rectangle.
    x: f32,
    y: f32,
    /// DPI scale used to convert child client pixels back to logical pixels.
    dpi: f32,
}

/// Owns the child HWND and the GUI-thread side of the wgpu surface.
pub(crate) struct NativeViewport {
    enabled: bool,
    hwnd: Option<isize>,
    context_rx: Receiver<GpuContext>,
    context: Option<GpuContext>,
    surface: Option<SurfaceHost>,
    texture_tx: Option<SyncSender<wgpu::SurfaceTexture>>,
    event_rx: Receiver<NativeViewportEvent>,
    rect: Option<ViewportRect>,
    /// Set while a submitted SurfaceTexture may still be alive in the
    /// renderer. `configure` must not run until it is cleared.
    texture_in_flight: bool,
    pending_size: Option<(u32, u32)>,
    failure: Option<String>,
}

impl NativeViewport {
    pub(crate) fn new(
        context_rx: Receiver<GpuContext>,
        texture_tx: SyncSender<wgpu::SurfaceTexture>,
        event_tx: std::sync::mpsc::Sender<NativeViewportEvent>,
        event_rx: Receiver<NativeViewportEvent>,
    ) -> Self {
        *event_sender().lock().expect("viewport event sender mutex poisoned") = Some(event_tx);
        let enabled = native_viewport_enabled();
        Self {
            enabled,
            hwnd: None,
            context_rx,
            context: None,
            surface: None,
            // Dropping the texture sender is the signal for the renderer to
            // resume its readback loop when native mode is disabled.
            texture_tx: enabled.then_some(texture_tx),
            event_rx,
            rect: None,
            texture_in_flight: false,
            pending_size: None,
            failure: None,
        }
    }

    /// True once the swapchain exists and the GPUI readback image should be
    /// hidden for this viewport.
    pub(crate) fn is_active(&self) -> bool {
        self.enabled && self.surface.is_some()
    }

    pub(crate) fn next_event(&mut self) -> Option<NativeViewportEvent> {
        self.event_rx.try_recv().ok()
    }

    /// Keep the child window glued to the viewport image rectangle and keep
    /// its swapchain size in sync with the device-pixel size.
    ///
    /// `image_rect` is `(x0, y0, image_pixels_per_logical_pixel)` in the same
    /// window-space coordinates used by GPUI picking.
    pub(crate) fn sync(
        &mut self,
        window: &Window,
        image_rect: Option<(f32, f32, f32)>,
    ) -> Result<(), String> {
        if !self.enabled || self.failure.is_some() {
            return Ok(());
        }
        let (x0, y0, scale) = match image_rect {
            Some(rect) => rect,
            None => return Err(self.fail("viewport has no layout rect yet".to_string())),
        };
        let dpi = window.scale_factor().max(0.01);
        let width_px = ((WIDTH as f32 * scale) * dpi).round().max(1.0) as u32;
        let height_px = width_px;
        let x = (x0 * dpi).round() as i32;
        let y = (y0 * dpi).round() as i32;

        if self.context.is_none() {
            if let Ok(context) = self.context_rx.try_recv() {
                self.context = Some(context);
            }
        }
        if self.hwnd.is_none() {
            // gpui::Window has an inherent `window_handle()` returning an
            // opaque AnyWindowHandle; call the raw-window-handle trait method
            // explicitly to get the real HWND wrapper.
            let handle = <gpui_kit::Window as HasWindowHandle>::window_handle(window).map_err(|error| {
                self.fail(format!("parent window handle unavailable: {error:?}"))
            })?;
            let RawWindowHandle::Win32(parent) = handle.as_raw() else {
                return Err(self.fail("parent GPUI window is not a Win32 window".to_string()));
            };
            let child = match create_child_window(parent.hwnd.get(), x, y, width_px, height_px) {
                Ok(child) => child,
                Err(error) => return Err(self.fail(error)),
            };
            self.hwnd = Some(child);
        }
        let hwnd = self.hwnd.expect("child window handle was just created");
        unsafe {
            if SetWindowPos(
                hwnd,
                HWND_TOP,
                x,
                y,
                width_px as i32,
                height_px as i32,
                SWP_NOACTIVATE,
            ) == 0
            {
                return Err(self.fail(format!("SetWindowPos failed: {}", last_error())));
            }
        }
        self.rect = Some(ViewportRect { x: x0, y: y0, dpi });

        if self.surface.is_some() {
            if self.texture_in_flight {
                self.pending_size = Some((width_px, height_px));
            } else if let Some(surface) = self.surface.as_mut() {
                surface.resize(width_px, height_px);
                self.pending_size = None;
            }
            return Ok(());
        }
        let Some(context) = self.context.clone() else {
            return Ok(()); // renderer has not published its WGPU handles yet
        };
        let mut raw = Win32WindowHandle::new(NonZeroIsize::new(hwnd).ok_or_else(|| "null child HWND".to_string())?);
        raw.hinstance = NonZeroIsize::new(unsafe { GetWindowLongPtrW(hwnd, GWLP_HINSTANCE) });
        match unsafe {
            SurfaceHost::new(
                &context,
                RawWindowHandle::Win32(raw),
                RawDisplayHandle::Windows(WindowsDisplayHandle::new()),
                width_px,
                height_px,
            )
        } {
            Ok(surface) => {
                self.surface = Some(surface);
                Ok(())
            }
            Err(error) => {
                self.fallback(format!("wgpu surface failed: {error:#}"));
                Err(self.failure.clone().unwrap_or_default())
            }
        }
    }

    /// Hand one GUI-acquired swapchain texture to the renderer thread.
    pub(crate) fn submit_frame(&mut self) -> Result<(), String> {
        if self.texture_in_flight {
            return Ok(()); // previous frame may still be presented
        }
        let allow_configure = !self.texture_in_flight;
        let Some(surface) = self.surface.as_mut() else { return Ok(()) };
        let texture = match surface.acquire(allow_configure) {
            Ok(Some(texture)) => texture,
            Ok(None) => return Ok(()),
            Err(error) => {
                self.fallback(format!("wgpu surface acquire failed: {error:#}"));
                return Err(self.failure.clone().unwrap_or_default());
            }
        };
        let Some(tx) = self.texture_tx.as_ref() else {
            // Legacy fallback: dropping the texture presents nothing, and the
            // renderer resumes its readback loop when the channel disconnects.
            return Ok(());
        };
        match tx.try_send(texture) {
            Ok(()) => {
                self.texture_in_flight = true;
                Ok(())
            }
            Err(std::sync::mpsc::TrySendError::Full(_)) => Ok(()),
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                self.fallback("renderer dropped the surface texture channel".to_string());
                Err(self.failure.clone().unwrap_or_default())
            }
        }
    }

    /// Called when the renderer has submitted/presented a surface frame and
    /// sent its status back. Only now is it safe to reconfigure the surface.
    pub(crate) fn note_frame_returned(&mut self) {
        self.texture_in_flight = false;
        if let Some((width, height)) = self.pending_size.take() {
            if let Some(surface) = self.surface.as_mut() {
                surface.resize(width, height);
            }
        }
    }

    /// Map a native client coordinate to the GPUI window-space coordinate
    /// expected by the existing viewport input handlers.
    pub(crate) fn window_point(&self, x: f32, y: f32) -> Option<gpui_kit::Point<Pixels>> {
        let rect = self.rect?;
        Some(Point::new(px(rect.x + x / rect.dpi), px(rect.y + y / rect.dpi)))
    }

    fn fail(&mut self, message: String) -> String {
        self.fallback(message.clone());
        message
    }

    fn fallback(&mut self, message: String) {
        self.failure = Some(message);
        self.surface = None;
        self.texture_tx = None;
        self.texture_in_flight = false;
        self.pending_size = None;
        if let Some(hwnd) = self.hwnd.take() {
            unsafe {
                DestroyWindow(hwnd);
            }
        }
    }
}

impl Drop for NativeViewport {
    fn drop(&mut self) {
        // The surface must be dropped before the HWND it references.
        self.surface = None;
        self.texture_tx = None;
        if let Some(hwnd) = self.hwnd.take() {
            unsafe {
                DestroyWindow(hwnd);
            }
        }
    }
}

fn native_viewport_enabled() -> bool {
    if !cfg!(windows) {
        return false;
    }
    fn disabled(value: Option<std::ffi::OsString>) -> bool {
        value
            .and_then(|value| value.into_string().ok())
            .is_some_and(|text| matches!(text.trim().to_ascii_lowercase().as_str(), "0" | "false" | "no"))
    }
    if disabled(env::var_os("MODEL_BONES_STUDIO_NATIVE_VIEWPORT")) {
        return false;
    }
    !env::var_os("MODEL_BONES_STUDIO_LEGACY_VIEWPORT")
        .and_then(|value| value.into_string().ok())
        .is_some_and(|text| matches!(text.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

// ---------------------------------------------------------------------------
// Win32 FFI (only the handful of calls the child viewport needs)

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

#[repr(C)]
struct Win32Point {
    x: i32,
    y: i32,
}

const CLASS_NAME: &str = "ModelBonesStudioViewport\0";
const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
const WS_CLIPCHILDREN: u32 = 0x0200_0000;
const WS_TABSTOP: u32 = 0x0001_0000;
const CS_HREDRAW: u32 = 0x0002;
const CS_VREDRAW: u32 = 0x0001;
const ERROR_CLASS_ALREADY_EXISTS: u32 = 1410;
const GWLP_HINSTANCE: i32 = -6;
const HWND_TOP: isize = 0;
const SWP_NOACTIVATE: u32 = 0x0010;
const VK_SHIFT: i32 = 0x10;
const VK_CONTROL: i32 = 0x11;
const VK_MENU: i32 = 0x12;
const MK_SHIFT: usize = 0x0008;
const MK_CONTROL: usize = 0x0010;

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
    fn SetWindowPos(hwnd: isize, insert_after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
    fn SetFocus(hwnd: isize) -> isize;
    fn SetCapture(hwnd: isize) -> isize;
    fn ReleaseCapture() -> i32;
    fn GetKeyState(key: i32) -> i16;
    fn ScreenToClient(hwnd: isize, point: *mut Win32Point) -> i32;
    fn GetModuleHandleW(name: *const u16) -> isize;
    fn GetLastError() -> u32;
}

fn last_error() -> u32 {
    unsafe { GetLastError() }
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
            return Err(format!("RegisterClassExW failed: {}", last_error()));
        }
        let _ = REGISTERED.set(());
    }
    Ok(class_name)
}

fn create_child_window(parent: isize, x: i32, y: i32, width: u32, height: u32) -> Result<isize, String> {
    let class_name = register_class()?;
    let window_name: Vec<u16> = "viewport\0".encode_utf16().collect();
    let instance = unsafe { GetModuleHandleW(ptr::null()) };
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            window_name.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN | WS_TABSTOP,
            x,
            y,
            width as i32,
            height as i32,
            parent,
            0,
            instance,
            ptr::null(),
        )
    };
    if hwnd == 0 {
        Err(format!("CreateWindowExW failed: {}", last_error()))
    } else {
        Ok(hwnd)
    }
}

static EVENT_TX: OnceLock<Mutex<Option<std::sync::mpsc::Sender<NativeViewportEvent>>>> = OnceLock::new();

fn event_sender() -> &'static Mutex<Option<std::sync::mpsc::Sender<NativeViewportEvent>>> {
    EVENT_TX.get_or_init(|| Mutex::new(None))
}

fn post_event(event: NativeViewportEvent) {
    let sender = event_sender()
        .lock()
        .ok()
        .and_then(|guard| guard.clone());
    if let Some(sender) = sender {
        let _ = sender.send(event);
    }
}

fn low_i16(value: isize) -> i16 {
    (value as u32 as u16) as i16
}

fn high_i16(value: isize) -> i16 {
    ((value as u64 >> 16) as u16) as i16
}

fn modifiers(wparam: usize) -> (bool, bool, bool) {
    let shift = wparam & MK_SHIFT != 0 || unsafe { GetKeyState(VK_SHIFT) } < 0;
    let control = wparam & MK_CONTROL != 0 || unsafe { GetKeyState(VK_CONTROL) } < 0;
    let alt = unsafe { GetKeyState(VK_MENU) } < 0;
    (shift, control, alt)
}

fn wheel_point(hwnd: isize, lparam: isize) -> (f32, f32) {
    let mut point = Win32Point { x: low_i16(lparam) as i32, y: high_i16(lparam) as i32 };
    unsafe {
        ScreenToClient(hwnd, &mut point);
    }
    (point.x as f32, point.y as f32)
}

fn key_char(vkey: usize) -> Option<char> {
    match vkey {
        0x30..=0x39 => char::from_digit((vkey - 0x30) as u32, 10),
        0x41..=0x5a => Some(char::from_u32((vkey - 0x41) as u32 + 'a' as u32)?),
        0x60..=0x69 => char::from_digit((vkey - 0x60) as u32, 10),
        _ => None,
    }
}

unsafe extern "system" fn child_wnd_proc(
    hwnd: isize,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    match msg {
        0x0201 => {
            // WM_LBUTTONDOWN
            // Take focus/capture so keyboard shortcuts and drags keep working
            // when the pointer leaves the small child window.
            unsafe {
                SetFocus(hwnd);
                SetCapture(hwnd);
            }
            let (shift, control, alt) = modifiers(wparam);
            post_event(NativeViewportEvent::MouseDown {
                x: low_i16(lparam) as f32,
                y: high_i16(lparam) as f32,
                shift,
                control,
                alt,
            });
            0
        }
        0x0200 => {
            // WM_MOUSEMOVE
            post_event(NativeViewportEvent::MouseMove {
                x: low_i16(lparam) as f32,
                y: high_i16(lparam) as f32,
            });
            0
        }
        0x0202 => {
            // WM_LBUTTONUP
            unsafe {
                ReleaseCapture();
            }
            post_event(NativeViewportEvent::MouseUp {
                x: low_i16(lparam) as f32,
                y: high_i16(lparam) as f32,
            });
            0
        }
        0x020A => {
            // WM_MOUSEWHEEL: lParam is in screen coordinates; wParam's high
            // word is the wheel delta (positive = up = zoom in).
            let (x, y) = wheel_point(hwnd, lparam);
            let delta_y = high_i16(wparam as isize) as f32;
            post_event(NativeViewportEvent::Wheel { x, y, delta_y });
            0
        }
        0x0100 | 0x0104 => {
            // WM_KEYDOWN / WM_SYSKEYDOWN
            if let Some(key) = key_char(wparam) {
                let (shift, control, alt) = modifiers(wparam);
                post_event(NativeViewportEvent::KeyDown {
                    key,
                    is_held: lparam & (1 << 30) != 0,
                    shift,
                    control,
                    alt,
                });
            }
            0
        }
        0x0002 => 0, // WM_DESTROY
        0x0014 => 1, // WM_ERASEBKGND: the swapchain owns the pixels
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
