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
    env, mem,
    num::NonZeroIsize,
    ptr,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, SyncSender},
    },
};

use gpui_kit::*;
use raw_window_handle::{
    HasWindowHandle, RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle,
};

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
    /// WM_RBUTTONDOWN: cancel an active pose modal / clear the controller
    /// selection (Blender's right-click).
    RightMouseDown {
        x: f32,
        y: f32,
    },
    BrushModifier(bool),
    BrushInterrupted,
    MouseMove {
        ready: bool,
        left: bool,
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
        shift: bool,
    },
    KeyUp(char),
    CaptureLost,
    KeyDown {
        key: char,
        is_held: bool,
        shift: bool,
        control: bool,
        alt: bool,
    },
}

/// How far the column resize handles reach into the viewport panel, in
/// logical pixels. The child HWND is clipped by this much on both vertical
/// edges so the GPUI handles above the boundary remain interactive.
const HANDLE_GUTTER_PX: f32 = 5.0;

/// One logical-pixel rectangle, relative to the viewport panel's top-left,
/// released by the child HWND so GPUI can paint above the wgpu surface. Used
/// for the topbar mode/light menus and the editor drawers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OverlayCutout {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy)]
struct ViewportRect {
    /// Parent-client logical pixel position of the viewport panel.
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
    /// Latest child-window pixel size, used to rebuild the clip region.
    size_px: (u32, u32),
    /// Logical-pixel holes cut out of the child window so GPUI overlays
    /// (topbar dropdowns, editor drawers) show through above the native
    /// child surface.
    overlay_cutouts: Vec<OverlayCutout>,
}

impl NativeViewport {
    pub(crate) fn new(
        context_rx: Receiver<GpuContext>,
        texture_tx: SyncSender<wgpu::SurfaceTexture>,
        event_tx: std::sync::mpsc::Sender<NativeViewportEvent>,
        event_rx: Receiver<NativeViewportEvent>,
    ) -> Self {
        *event_sender()
            .lock()
            .expect("viewport event sender mutex poisoned") = Some(event_tx);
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
            size_px: (0, 0),
            overlay_cutouts: Vec::new(),
        }
    }

    /// True once the swapchain exists and the GPUI readback image should be
    /// hidden for this viewport.
    pub(crate) fn is_active(&self) -> bool {
        self.enabled && self.surface.is_some()
    }

    /// Wake layout once when the render device arrives, even if the mouse never moves.
    pub(crate) fn poll_context(&mut self) -> bool {
        if !self.enabled || self.failure.is_some() || self.context.is_some() {
            return false;
        }
        let Ok(context) = self.context_rx.try_recv() else {
            return false;
        };
        self.context = Some(context);
        true
    }

    pub(crate) fn next_event(&mut self) -> Option<NativeViewportEvent> {
        self.event_rx.try_recv().ok()
    }

    /// Replace the set of logical-pixel holes cut out of the child window.
    ///
    /// The child HWND otherwise paints above every GPUI element; clipping
    /// these rectangles keeps the live viewport intact outside them while
    /// letting GPUI overlays (mode menu, drawers) paint in the holes and
    /// receive pointer input there.
    pub(crate) fn set_overlay_cutouts(&mut self, cutouts: Vec<OverlayCutout>) {
        if self.overlay_cutouts == cutouts {
            return;
        }
        self.overlay_cutouts = cutouts;
        self.apply_clip_region();
    }

    fn apply_clip_region(&mut self) {
        let Some(hwnd) = self.hwnd else { return };
        let (width_px, height_px) = self.size_px;
        if width_px == 0 || height_px == 0 {
            return;
        }
        let dpi = self.rect.map(|rect| rect.dpi).unwrap_or(1.0);
        // The column resize handles straddle the viewport's left / right
        // boundary (the band reaches 5px into the viewport). Clip that much
        // off both vertical edges of the child window so GPUI's handle stays
        // visible, hoverable and draggable on the viewport side too; the
        // clipped strip shows the GPUI viewport background behind it.
        let max_gutter = width_px as i32 / 3;
        let gutter = ((HANDLE_GUTTER_PX * dpi).round() as i32).clamp(0, max_gutter);
        unsafe {
            if self.overlay_cutouts.is_empty() && gutter <= 0 {
                SetWindowRgn(hwnd, 0, 1);
                return;
            }
            let full = CreateRectRgn(0, 0, width_px as i32, height_px as i32);
            for cutout in &self.overlay_cutouts {
                let left = ((cutout.x * dpi).round() as i32).clamp(0, width_px as i32);
                let top = ((cutout.y * dpi).round() as i32).clamp(0, height_px as i32);
                let right =
                    (((cutout.x + cutout.width) * dpi).round() as i32).clamp(0, width_px as i32);
                let bottom =
                    (((cutout.y + cutout.height) * dpi).round() as i32).clamp(0, height_px as i32);
                if right <= left || bottom <= top {
                    continue;
                }
                let hole = CreateRectRgn(left, top, right, bottom);
                CombineRgn(full, full, hole, RGN_DIFF);
                DeleteObject(hole);
            }
            if gutter > 0 {
                let left = CreateRectRgn(0, 0, gutter, height_px as i32);
                CombineRgn(full, full, left, RGN_DIFF);
                DeleteObject(left);
                let right = CreateRectRgn(
                    width_px as i32 - gutter,
                    0,
                    width_px as i32,
                    height_px as i32,
                );
                CombineRgn(full, full, right, RGN_DIFF);
                DeleteObject(right);
            }
            if SetWindowRgn(hwnd, full, 1) == 0 {
                DeleteObject(full);
            }
        }
    }

    /// Keep the child HWND glued to the whole viewport panel and keep its
    /// swapchain size in sync with the device-pixel size.
    ///
    /// `panel_rect` is `(x0, y0, width, height)` in window logical pixels. The
    /// child window now covers the full panel (not a centred square), matching
    /// the GPUI path where the square framebuffer is stretched to fill it.
    pub(crate) fn sync(
        &mut self,
        window: &Window,
        panel_rect: Option<(f32, f32, f32, f32)>,
    ) -> Result<(), String> {
        if !self.enabled || self.failure.is_some() {
            return Ok(());
        }
        let (x0, y0, panel_w, panel_h) = match panel_rect {
            Some(rect) => rect,
            None => return Err(self.fail("viewport has no layout rect yet".to_string())),
        };
        let dpi = window.scale_factor().max(0.01);
        let width_px = (panel_w * dpi).round().max(1.0) as u32;
        let height_px = (panel_h * dpi).round().max(1.0) as u32;
        let x = (x0 * dpi).round() as i32;
        let y = (y0 * dpi).round() as i32;

        self.poll_context();
        if self.hwnd.is_none() {
            // gpui::Window has an inherent `window_handle()` returning an
            // opaque AnyWindowHandle; call the raw-window-handle trait method
            // explicitly to get the real HWND wrapper.
            let handle =
                <gpui_kit::Window as HasWindowHandle>::window_handle(window).map_err(|error| {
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
        self.size_px = (width_px, height_px);
        self.apply_clip_region();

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
        let mut raw = Win32WindowHandle::new(
            NonZeroIsize::new(hwnd).ok_or_else(|| "null child HWND".to_string())?,
        );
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
        let Some(surface) = self.surface.as_mut() else {
            return Ok(());
        };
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
        Some(Point::new(
            px(rect.x + x / rect.dpi),
            px(rect.y + y / rect.dpi),
        ))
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
            .is_some_and(|text| {
                matches!(
                    text.trim().to_ascii_lowercase().as_str(),
                    "0" | "false" | "no"
                )
            })
    }
    if disabled(env::var_os("MODEL_BONES_STUDIO_NATIVE_VIEWPORT")) {
        return false;
    }
    !env::var_os("MODEL_BONES_STUDIO_LEGACY_VIEWPORT")
        .and_then(|value| value.into_string().ok())
        .is_some_and(|text| {
            matches!(
                text.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            )
        })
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
const RGN_DIFF: i32 = 4;
const VK_SHIFT: i32 = 0x10;
const VK_CONTROL: i32 = 0x11;
const VK_MENU: i32 = 0x12;
// Win32 鼠标消息低位标志。0x0010 是中键，不能用作 Ctrl。
const MK_SHIFT: usize = 0x0004;
const MK_CONTROL: usize = 0x0008;
const HTCLIENT: isize = 1;
const IDC_ARROW: usize = 32512;
const IDC_HAND: usize = 32649;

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
    fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
    fn SetFocus(hwnd: isize) -> isize;
    fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> isize;
    fn CombineRgn(dest: isize, src1: isize, src2: isize, mode: i32) -> i32;
    fn SetWindowRgn(hwnd: isize, region: isize, redraw: i32) -> i32;
    fn DeleteObject(object: isize) -> i32;
    fn SetCapture(hwnd: isize) -> isize;
    fn ReleaseCapture() -> i32;
    fn GetKeyState(key: i32) -> i16;
    fn ScreenToClient(hwnd: isize, point: *mut Win32Point) -> i32;
    fn GetModuleHandleW(name: *const u16) -> isize;
    fn GetLastError() -> u32;
    fn LoadCursorW(instance: isize, cursor_name: *const u16) -> isize;
    fn SetCursor(cursor: isize) -> isize;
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

fn create_child_window(
    parent: isize,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) -> Result<isize, String> {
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

static EVENT_TX: OnceLock<Mutex<Option<std::sync::mpsc::Sender<NativeViewportEvent>>>> =
    OnceLock::new();
static GIZMO_CURSOR_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Toggle the hand cursor used while the pointer is over a gizmo axis in the
/// native child viewport. Must run on the thread that owns the HWND.
pub(crate) fn set_gizmo_cursor(active: bool) {
    if GIZMO_CURSOR_ACTIVE.swap(active, Ordering::Relaxed) != active {
        let id = if active { IDC_HAND } else { IDC_ARROW };
        unsafe {
            SetCursor(LoadCursorW(0, id as *const u16));
        }
    }
}

fn event_sender() -> &'static Mutex<Option<std::sync::mpsc::Sender<NativeViewportEvent>>> {
    EVENT_TX.get_or_init(|| Mutex::new(None))
}

fn post_event(event: NativeViewportEvent) {
    let sender = event_sender().lock().ok().and_then(|guard| guard.clone());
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

#[cfg(test)]
mod mouse_tests {
    use super::{MK_CONTROL, MK_SHIFT};

    #[test]
    fn weight_brush_win32_mouse_flags_do_not_overlap() {
        assert_eq!(0x0009 & (MK_CONTROL | MK_SHIFT), MK_CONTROL);
        assert_eq!(0x0005 & (MK_CONTROL | MK_SHIFT), MK_SHIFT);
        assert_eq!(0x0011 & (MK_CONTROL | MK_SHIFT), 0);
    }
}

fn modifiers(wparam: usize) -> (bool, bool, bool) {
    let shift = wparam & MK_SHIFT != 0 || unsafe { GetKeyState(VK_SHIFT) } < 0;
    let control = wparam & MK_CONTROL != 0 || unsafe { GetKeyState(VK_CONTROL) } < 0;
    let alt = unsafe { GetKeyState(VK_MENU) } < 0;
    (shift, control, alt)
}

fn wheel_point(hwnd: isize, lparam: isize) -> (f32, f32) {
    let mut point = Win32Point {
        x: low_i16(lparam) as i32,
        y: high_i16(lparam) as i32,
    };
    unsafe {
        ScreenToClient(hwnd, &mut point);
    }
    (point.x as f32, point.y as f32)
}

fn key_char(vkey: usize) -> Option<char> {
    match vkey {
        0x09 => Some('\t'), // VK_TAB
        0x1b => Some('\u{1b}'),
        0x0d => Some('\n'),    // VK_RETURN: confirm modal
        0x08 => Some('\u{8}'), // VK_BACK: numeric input backspace
        0x30..=0x39 => char::from_digit((vkey - 0x30) as u32, 10),
        0x41..=0x5a => Some(char::from_u32((vkey - 0x41) as u32 + 'a' as u32)?),
        0x60..=0x69 => char::from_digit((vkey - 0x60) as u32, 10),
        0x6e => Some('.'), // VK_DECIMAL (numpad .)
        0xbe => Some('.'), // VK_OEM_PERIOD
        0xbd => Some('-'), // VK_OEM_MINUS
        _ => None,
    }
}

unsafe extern "system" fn child_wnd_proc(
    hwnd: isize,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    // 失焦、取消模式、丢失鼠标捕获。保留默认窗口处理。
    if msg==0x0215 {post_event(NativeViewportEvent::CaptureLost);}
    if matches!(msg, 0x0008 | 0x001f) {
        post_event(NativeViewportEvent::BrushInterrupted);
    }
    if matches!(msg, 0x0100 | 0x0101 | 0x0104 | 0x0105) && matches!(wparam, 0x10..=0x12) {
        let (shift, control, alt) = modifiers(0);
        post_event(NativeViewportEvent::BrushModifier(
            control && !shift && !alt,
        ));
    }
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
            let (shift, control, alt) = modifiers(wparam);
            post_event(NativeViewportEvent::MouseMove {
                ready: control && !shift && !alt,
                left: wparam & 1 != 0,
                x: low_i16(lparam) as f32,
                y: high_i16(lparam) as f32,
            });
            0
        }
        0x0202 => {
            // ReleaseCapture synchronously emits WM_CAPTURECHANGED. Commit first.
            post_event(NativeViewportEvent::MouseUp {
                x: low_i16(lparam) as f32,
                y: high_i16(lparam) as f32,
            });
            unsafe {ReleaseCapture();}
            0
        }
        0x0204 => {
            // WM_RBUTTONDOWN: right-click cancel / deselect in pose mode.
            post_event(NativeViewportEvent::RightMouseDown {
                x: low_i16(lparam) as f32,
                y: high_i16(lparam) as f32,
            });
            0
        }
        0x0205 | 0x007b => {
            // WM_RBUTTONUP / WM_CONTEXTMENU: swallow so no native context menu
            // pops over the viewport while right-dragging cancels a modal.
            0
        }
        0x020A => {
            // WM_MOUSEWHEEL: lParam is in screen coordinates; wParam's high
            // word is the wheel delta (positive = up = zoom in).
            let (x, y) = wheel_point(hwnd, lparam);
            let delta_y = high_i16(wparam as isize) as f32;
            post_event(NativeViewportEvent::Wheel {
                x,
                y,
                delta_y,
                shift: modifiers(wparam).0,
            });
            0
        }
        0x0101 | 0x0105 => {
            if let Some(key)=key_char(wparam){post_event(NativeViewportEvent::KeyUp(key));}
            0
        }
        0x0100 | 0x0104 => {
            // WM_KEYDOWN / WM_SYSKEYDOWN
            if let Some(key) = key_char(wparam) {
                let (shift, control, alt) = modifiers(0);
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
        0x0020 => {
            // WM_SETCURSOR: hand while a gizmo axis is hovered, arrow otherwise.
            if (lparam & 0xffff) == HTCLIENT {
                let id = if GIZMO_CURSOR_ACTIVE.load(Ordering::Relaxed) {
                    IDC_HAND
                } else {
                    IDC_ARROW
                };
                unsafe {
                    SetCursor(LoadCursorW(0, id as *const u16));
                }
                1
            } else {
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        0x0002 => 0, // WM_DESTROY
        0x0014 => 1, // WM_ERASEBKGND: the swapchain owns the pixels
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
