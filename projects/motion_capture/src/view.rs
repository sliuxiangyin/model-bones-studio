//! Native Win32 GDI preview window for the live motion capture feed.
//!
//! Software-rendered into a top-down 32-bit DIB section and blitted through a
//! memory DC (no flicker, no GPU/UI framework dependency). Keys: P pose,
//! H hands, F face, M mirror, Esc quit; the window close button also exits.

use std::io::Write;
use std::ptr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{bail, Context as _, Result};
use windows_sys::Win32::Foundation as f;
use windows_sys::Win32::Graphics::Gdi as gdi;
use windows_sys::Win32::System::LibraryLoader as loader;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use crate::camera::CameraCapture;
use crate::detector::Detector;
use crate::schema::{FaceDetection, FrameResult, HandDetection, LandmarkPoint, PoseDetection};

static KEY_QUEUE: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Options for [`run`].
pub struct ViewParams {
    pub camera_index: u32,
    pub width: u32,
    pub height: u32,
    pub mirror: bool,
    pub show_pose: bool,
    pub show_hands: bool,
    pub show_faces: bool,
    pub max_frames: u64,
    pub max_seconds: f64,
    pub fps: f64,
    pub quiet: bool,
}

struct ViewState {
    show_pose: bool,
    show_hands: bool,
    show_faces: bool,
    mirror: bool,
}

// ---- skeleton topology ------------------------------------------------------

const POSE_CONNECTIONS: &[(usize, usize)] = &[
    (0, 1), (1, 2), (2, 3), (3, 7), (0, 4), (4, 5), (5, 6), (6, 8), (9, 10),
    (11, 12), (11, 13), (13, 15), (15, 17), (15, 19), (15, 21), (17, 19),
    (12, 14), (14, 16), (16, 18), (16, 20), (16, 22), (18, 20),
    (11, 23), (12, 24), (23, 24), (23, 25), (24, 26), (25, 27), (26, 28),
    (27, 29), (28, 30), (29, 31), (30, 32), (27, 31), (28, 32),
];

const HAND_CONNECTIONS: &[(usize, usize)] = &[
    (0, 1), (1, 2), (2, 3), (3, 4),
    (0, 5), (5, 6), (6, 7), (7, 8),
    (5, 9), (9, 10), (10, 11), (11, 12),
    (9, 13), (13, 14), (14, 15), (15, 16),
    (13, 17), (17, 18), (18, 19), (19, 20),
    (0, 17),
];

const FACE_OVAL: &[usize] = &[
    10, 338, 297, 332, 284, 251, 389, 356, 454, 323, 361, 288, 397, 365, 379, 378,
    400, 377, 152, 148, 176, 149, 150, 136, 172, 58, 132, 93, 234, 127, 162, 21,
    54, 103, 67, 109,
];
const LEFT_EYE: &[usize] = &[33, 7, 163, 144, 145, 153, 154, 155, 133, 173, 157, 158, 159, 160, 161, 246];
const RIGHT_EYE: &[usize] = &[263, 249, 390, 373, 374, 380, 381, 382, 362, 398, 384, 385, 386, 387, 388, 466];
const LIPS_OUTER: &[usize] = &[61, 146, 91, 181, 84, 17, 314, 405, 321, 375, 291, 409, 270, 269, 267, 0, 37, 39, 40, 185];
const LIPS_INNER: &[usize] = &[78, 95, 88, 178, 87, 14, 317, 402, 318, 324, 308, 415, 310, 311, 312, 13, 82, 81, 80, 191];
const LEFT_BROW: &[usize] = &[70, 63, 105, 66, 107, 55, 65, 52, 53, 46];
const RIGHT_BROW: &[usize] = &[300, 293, 334, 296, 336, 285, 295, 282, 283, 276];

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | ((g as u32) << 8) | ((b as u32) << 16)
}

const POSE_LINE: u32 = rgb(60, 255, 130);
const POSE_JOINT: u32 = rgb(255, 225, 60);
const HAND_LEFT: u32 = rgb(255, 150, 40);
const HAND_RIGHT: u32 = rgb(40, 220, 255);
const HAND_UNKNOWN: u32 = rgb(255, 225, 60);
const FACE_LINE: u32 = rgb(255, 110, 190);
const FACE_DOT: u32 = rgb(255, 175, 225);
const HUD_BG: u32 = rgb(18, 18, 22);
const HUD_FG: u32 = rgb(238, 242, 247);

// ---- GDI canvas -------------------------------------------------------------

struct Canvas {
    hdc: gdi::HDC,
    width: u32,
    height: u32,
}

impl Canvas {
    /// Landmark (normalized) -> pixel, honoring horizontal mirroring.
    fn point(landmark: &LandmarkPoint, width: u32, height: u32, mirror: bool) -> (i32, i32) {
        let x = if mirror { 1.0 - landmark.x } else { landmark.x };
        let px = (x * width as f32).round() as i32;
        let py = (landmark.y * height as f32).round() as i32;
        (px.clamp(-8, width as i32 + 8), py.clamp(-8, height as i32 + 8))
    }

    fn lines(&self, segments: &[((i32, i32), (i32, i32))], color: u32, thickness: i32) {
        if segments.is_empty() {
            return;
        }
        unsafe {
            let pen = gdi::CreatePen(gdi::PS_SOLID, thickness, color);
            let old = gdi::SelectObject(self.hdc, pen);
            for &(a, b) in segments {
                gdi::MoveToEx(self.hdc, a.0, a.1, ptr::null_mut());
                gdi::LineTo(self.hdc, b.0, b.1);
            }
            gdi::SelectObject(self.hdc, old);
            gdi::DeleteObject(pen);
        }
    }

    fn dots(&self, points: &[(i32, i32)], radius: i32, color: u32) {
        if points.is_empty() {
            return;
        }
        unsafe {
            let brush = gdi::CreateSolidBrush(color);
            let old = gdi::SelectObject(self.hdc, brush);
            for &(x, y) in points {
                gdi::Ellipse(self.hdc, x - radius, y - radius, x + radius + 1, y + radius + 1);
            }
            gdi::SelectObject(self.hdc, old);
            gdi::DeleteObject(brush);
        }
    }

    fn chain_segments(points: &[(i32, i32)], indices: &[usize], closed: bool) -> Vec<((i32, i32), (i32, i32))> {
        let mut segments = Vec::with_capacity(indices.len());
        for pair in indices.windows(2) {
            if let (Some(&a), Some(&b)) = (points.get(pair[0]), points.get(pair[1])) {
                segments.push((a, b));
            }
        }
        if closed {
            if let (Some(&last), Some(&first)) = (indices.last().and_then(|&i| points.get(i)), indices.first().and_then(|&i| points.get(i))) {
                segments.push((last, first));
            }
        }
        segments
    }
}

fn draw_pose(canvas: &Canvas, poses: &[PoseDetection], mirror: bool) {
    for pose in poses {
        let points: Vec<(i32, i32)> = pose
            .landmarks
            .iter()
            .map(|l| Canvas::point(l, canvas.width, canvas.height, mirror))
            .collect();
        let mut segments = Vec::with_capacity(POSE_CONNECTIONS.len());
        for &(a, b) in POSE_CONNECTIONS {
            if let (Some(&pa), Some(&pb)) = (points.get(a), points.get(b)) {
                segments.push((pa, pb));
            }
        }
        canvas.lines(&segments, POSE_LINE, 2);
        canvas.dots(&points, 4, POSE_JOINT);
    }
}

fn draw_hands(canvas: &Canvas, hands: &[HandDetection], mirror: bool) {
    for hand in hands {
        let color = match hand.handedness.as_deref() {
            Some("Left") => HAND_LEFT,
            Some("Right") => HAND_RIGHT,
            _ => HAND_UNKNOWN,
        };
        let points: Vec<(i32, i32)> = hand
            .landmarks
            .iter()
            .map(|l| Canvas::point(l, canvas.width, canvas.height, mirror))
            .collect();
        let mut segments = Vec::with_capacity(HAND_CONNECTIONS.len());
        for &(a, b) in HAND_CONNECTIONS {
            if let (Some(&pa), Some(&pb)) = (points.get(a), points.get(b)) {
                segments.push((pa, pb));
            }
        }
        canvas.lines(&segments, color, 2);
        canvas.dots(&points, 3, color);
    }
}

fn draw_face(canvas: &Canvas, faces: &[FaceDetection], mirror: bool) {
    for face in faces {
        let points: Vec<(i32, i32)> = face
            .landmarks
            .iter()
            .map(|l| Canvas::point(l, canvas.width, canvas.height, mirror))
            .collect();
        if points.len() < 468 {
            continue;
        }
        let mut segments = Vec::new();
        for chain in [FACE_OVAL, LEFT_EYE, RIGHT_EYE, LIPS_OUTER, LIPS_INNER, LEFT_BROW, RIGHT_BROW] {
            segments.extend(Canvas::chain_segments(&points, chain, true));
        }
        canvas.lines(&segments, FACE_LINE, 1);
        canvas.dots(&points, 1, FACE_DOT);
    }
}

fn draw_hud(canvas: &Canvas, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let band_height = 8 + lines.len() as i32 * 20;
    unsafe {
        let rect = f::RECT {
            left: 0,
            top: 0,
            right: canvas.width as i32,
            bottom: band_height.min(canvas.height as i32),
        };
        let brush = gdi::CreateSolidBrush(HUD_BG);
        gdi::FillRect(canvas.hdc, &rect, brush);
        gdi::DeleteObject(brush);

        let old_font = gdi::SelectObject(canvas.hdc, gdi::GetStockObject(gdi::DEFAULT_GUI_FONT));
        gdi::SetBkMode(canvas.hdc, gdi::TRANSPARENT as i32);
        gdi::SetTextColor(canvas.hdc, HUD_FG);
        for (index, line) in lines.iter().enumerate() {
            let wide: Vec<u16> = line.encode_utf16().collect();
            gdi::TextOutW(canvas.hdc, 10, 6 + index as i32 * 20, wide.as_ptr(), wide.len() as i32);
        }
        gdi::SelectObject(canvas.hdc, old_font);
    }
}

// ---- native window ----------------------------------------------------------

struct NativeWindow {
    hwnd: f::HWND,
    memdc: gdi::HDC,
    old_bitmap: gdi::HGDIOBJ,
    bitmap: gdi::HBITMAP,
    bits: *mut u32,
    width: u32,
    height: u32,
}

impl NativeWindow {
    fn create(width: u32, height: u32, title: &str) -> Result<Self> {
        unsafe {
            let hinstance = loader::GetModuleHandleW(ptr::null());
            let class_name: Vec<u16> = "MotionCaptureViewClass\0".encode_utf16().collect();
            let title_wide: Vec<u16> = format!("{title}\0").encode_utf16().collect();
            let wc = wm::WNDCLASSEXW {
                cbSize: std::mem::size_of::<wm::WNDCLASSEXW>() as u32,
                style: wm::CS_HREDRAW | wm::CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: ptr::null_mut(),
                hCursor: wm::LoadCursorW(ptr::null_mut(), wm::IDC_ARROW),
                hbrBackground: ptr::null_mut(),
                lpszMenuName: ptr::null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: ptr::null_mut(),
            };
            if wm::RegisterClassExW(&wc) == 0 {
                bail!("RegisterClassExW 失败 (GetLastError={})", f::GetLastError());
            }

            let style = wm::WS_OVERLAPPED | wm::WS_CAPTION | wm::WS_SYSMENU | wm::WS_MINIMIZEBOX | wm::WS_VISIBLE;
            let mut rect = f::RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };
            wm::AdjustWindowRectEx(&mut rect, style, 0, 0);
            let win_w = rect.right - rect.left;
            let win_h = rect.bottom - rect.top;
            let screen_w = wm::GetSystemMetrics(wm::SM_CXSCREEN);
            let screen_h = wm::GetSystemMetrics(wm::SM_CYSCREEN);
            let x = ((screen_w - win_w) / 2).max(0);
            let y = ((screen_h - win_h) / 2).max(0);
            let hwnd = wm::CreateWindowExW(
                0,
                class_name.as_ptr(),
                title_wide.as_ptr(),
                style,
                x,
                y,
                win_w,
                win_h,
                ptr::null_mut(),
                ptr::null_mut(),
                hinstance,
                ptr::null(),
            );
            if hwnd.is_null() {
                bail!("CreateWindowExW 失败 (GetLastError={})", f::GetLastError());
            }
            wm::ShowWindow(hwnd, wm::SW_SHOW);
            gdi::UpdateWindow(hwnd);
            wm::SetForegroundWindow(hwnd);

            let screen_dc = gdi::GetDC(hwnd);
            let memdc = gdi::CreateCompatibleDC(screen_dc);
            let bmi = gdi::BITMAPINFO {
                bmiHeader: gdi::BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<gdi::BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    biHeight: -(height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: gdi::BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [gdi::RGBQUAD { rgbBlue: 0, rgbGreen: 0, rgbRed: 0, rgbReserved: 0 }],
            };
            let mut bits: *mut std::ffi::c_void = ptr::null_mut();
            let bitmap = gdi::CreateDIBSection(screen_dc, &bmi, gdi::DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
            gdi::ReleaseDC(hwnd, screen_dc);
            if bitmap.is_null() || bits.is_null() || memdc.is_null() {
                bail!("创建离屏位图失败");
            }
            let old_bitmap = gdi::SelectObject(memdc, bitmap);
            Ok(Self { hwnd, memdc, old_bitmap, bitmap, bits: bits as *mut u32, width, height })
        }
    }

    /// `rgba` must be `width * height * 4` bytes. Pixels are written into the
    /// DIB directly, overlays are drawn with GDI, then the frame is blitted.
    fn present(&self, rgba: &[u8], result: &FrameResult, state: &ViewState, hud: &[String]) {
        let count = (self.width as usize) * (self.height as usize);
        if rgba.len() >= count * 4 {
            // SAFETY: the DIB section owns `count` u32 pixels for the window's lifetime.
            let dst = unsafe { std::slice::from_raw_parts_mut(self.bits, count) };
            let w = self.width as usize;
            let h = self.height as usize;
            for y in 0..h {
                let row = y * w;
                for x in 0..w {
                    let sx = if state.mirror { w - 1 - x } else { x };
                    let src = (row + sx) * 4;
                    let (r, g, b) = (rgba[src], rgba[src + 1], rgba[src + 2]);
                    // DIB 32bpp BI_RGB stores B,G,R,0 in memory = 0x00RRGGBB as u32.
                    dst[row + x] = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                }
            }
        }
        let canvas = Canvas { hdc: self.memdc, width: self.width, height: self.height };
        if state.show_pose {
            draw_pose(&canvas, &result.poses, state.mirror);
        }
        if state.show_hands {
            draw_hands(&canvas, &result.hands, state.mirror);
        }
        if state.show_faces {
            draw_face(&canvas, &result.faces, state.mirror);
        }
        draw_hud(&canvas, hud);
        unsafe {
            let dc = gdi::GetDC(self.hwnd);
            gdi::BitBlt(dc, 0, 0, self.width as i32, self.height as i32, self.memdc, 0, 0, gdi::SRCCOPY);
            gdi::ReleaseDC(self.hwnd, dc);
        }
    }
}

impl Drop for NativeWindow {
    fn drop(&mut self) {
        unsafe {
            gdi::SelectObject(self.memdc, self.old_bitmap);
            gdi::DeleteObject(self.bitmap);
            gdi::DeleteDC(self.memdc);
            wm::DestroyWindow(self.hwnd);
        }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: f::HWND, msg: u32, wparam: f::WPARAM, lparam: f::LPARAM) -> f::LRESULT {
    match msg {
        wm::WM_KEYDOWN => {
            let repeat = ((lparam as usize) >> 30) & 1 != 0;
            if !repeat {
                if let Ok(mut queue) = KEY_QUEUE.lock() {
                    queue.push(wparam as u32);
                }
            }
            0
        }
        wm::WM_CLOSE => {
            wm::DestroyWindow(hwnd);
            0
        }
        wm::WM_DESTROY => {
            wm::PostQuitMessage(0);
            0
        }
        wm::WM_ERASEBKGND => 1,
        wm::WM_PAINT => {
            let mut ps: gdi::PAINTSTRUCT = std::mem::zeroed();
            let hdc = gdi::BeginPaint(hwnd, &mut ps);
            gdi::EndPaint(hwnd, &ps);
            let _ = hdc;
            0
        }
        _ => wm::DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn pump_messages() -> bool {
    unsafe {
        let mut msg: wm::MSG = std::mem::zeroed();
        while wm::PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, wm::PM_REMOVE) != 0 {
            if msg.message == wm::WM_QUIT {
                return true;
            }
            wm::TranslateMessage(&msg);
            wm::DispatchMessageW(&msg);
        }
    }
    false
}

fn apply_keys(detector: &mut Detector, state: &mut ViewState) -> bool {
    let keys: Vec<u32> = match KEY_QUEUE.lock() {
        Ok(mut queue) => std::mem::take(&mut *queue),
        Err(_) => Vec::new(),
    };
    for key in keys {
        match key {
            0x1B => return true, // Esc
            0x50 => {
                // P
                let target = !state.show_pose;
                match detector.set_pose_enabled(target) {
                    Ok(()) => state.show_pose = target,
                    Err(err) => eprintln!("切换姿态检测失败: {err:#}"),
                }
            }
            0x48 => {
                // H
                let target = !state.show_hands;
                match detector.set_hands_enabled(target) {
                    Ok(()) => state.show_hands = target,
                    Err(err) => eprintln!("切换手部检测失败: {err:#}"),
                }
            }
            0x46 => {
                // F
                let target = !state.show_faces;
                match detector.set_faces_enabled(target) {
                    Ok(()) => state.show_faces = target,
                    Err(err) => eprintln!("切换面部检测失败: {err:#}"),
                }
            }
            0x4D => state.mirror = !state.mirror, // M
            _ => {}
        }
    }
    false
}

fn on_off(value: bool) -> &'static str {
    if value { "开" } else { "关" }
}

/// Open the preview window and run the live loop until Esc / window close /
/// frame or time limit. If `recorder` is given, every frame result is also
/// written there as one JSON line.
pub fn run(detector: &mut Detector, params: ViewParams, mut recorder: Option<&mut dyn Write>) -> Result<()> {
    let mut camera = CameraCapture::open(params.camera_index, params.width, params.height)
        .with_context(|| format!("打开摄像头 {} 失败", params.camera_index))?;
    let mut pending = Some(camera.next_frame().context("读取摄像头首帧失败")?);
    let first = pending.as_ref().expect("pending frame");
    let mut state = ViewState {
        show_pose: params.show_pose,
        show_hands: params.show_hands,
        show_faces: params.show_faces,
        mirror: params.mirror,
    };
    let window = NativeWindow::create(
        first.width,
        first.height,
        "motion_capture · 姿态预览  [P]姿态 [H]手部 [F]面部 [M]镜像 [Esc]退出",
    )?;

    let started = Instant::now();
    let mut frames: u64 = 0;
    let mut last_ts: i64 = -1;
    let mut infer_ema_ms = 0.0f64;
    let mut infer_total_ms = 0.0f64;
    let mut fps_value = 0.0f64;
    let mut fps_counter = 0u32;
    let mut fps_clock = Instant::now();

    loop {
        if pump_messages() || apply_keys(detector, &mut state) {
            break;
        }
        if params.max_frames > 0 && frames >= params.max_frames {
            break;
        }
        if params.max_seconds > 0.0 && started.elapsed().as_secs_f64() >= params.max_seconds {
            break;
        }
        let loop_start = Instant::now();
        let frame = match pending.take() {
            Some(frame) => frame,
            None => camera.next_frame().context("读取摄像头帧失败")?,
        };
        let timestamp_ms = (started.elapsed().as_millis() as i64).max(last_ts + 1);
        last_ts = timestamp_ms;
        let detect_start = Instant::now();
        let result = detector.detect(&frame.rgba, frame.width, frame.height, timestamp_ms)?;
        let infer_ms = detect_start.elapsed().as_secs_f64() * 1000.0;
        infer_total_ms += infer_ms;
        infer_ema_ms = if frames == 0 { infer_ms } else { infer_ema_ms * 0.8 + infer_ms * 0.2 };
        frames += 1;
        fps_counter += 1;
        if fps_clock.elapsed() >= Duration::from_millis(500) {
            fps_value = fps_counter as f64 / fps_clock.elapsed().as_secs_f64();
            fps_counter = 0;
            fps_clock = Instant::now();
        }
        let hud = vec![
            format!(
                "FPS {fps_value:.1} | 推理 {infer_ema_ms:.1} ms | pose {}  hand {}  face {}",
                result.poses.len(),
                result.hands.len(),
                result.faces.len()
            ),
            format!(
                "[P]姿态 {}  [H]手部 {}  [F]面部 {}  [M]镜像 {}   [Esc]退出",
                on_off(state.show_pose),
                on_off(state.show_hands),
                on_off(state.show_faces),
                on_off(state.mirror)
            ),
        ];
        window.present(&frame.rgba, &result, &state, &hud);
        if let Some(writer) = recorder.as_deref_mut() {
            serde_json::to_writer(&mut *writer, &result).context("序列化帧结果失败")?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
        if params.fps > 0.0 {
            let target = Duration::from_secs_f64(1.0 / params.fps);
            if let Some(remaining) = target.checked_sub(loop_start.elapsed()) {
                std::thread::sleep(remaining);
            }
        }
        if pump_messages() || apply_keys(detector, &mut state) {
            break;
        }
    }
    drop(window);
    if !params.quiet {
        let elapsed = started.elapsed().as_secs_f64();
        let fps = if elapsed > 0.0 { frames as f64 / elapsed } else { 0.0 };
        let avg_ms = if frames > 0 { infer_total_ms / frames as f64 } else { 0.0 };
        eprintln!("结束：{frames} 帧，平均推理 {avg_ms:.1} ms，平均 {fps:.1} fps");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_flips_landmark_x() {
        let landmark = LandmarkPoint { x: 0.25, y: 0.5, z: 0.0, visibility: None, presence: None };
        assert_eq!(Canvas::point(&landmark, 640, 480, false), (160, 240));
        assert_eq!(Canvas::point(&landmark, 640, 480, true), (480, 240));
    }

    #[test]
    fn chain_segments_close_loop() {
        let points = [(0, 0), (10, 0), (10, 10)];
        let segments = Canvas::chain_segments(&points, &[0, 1, 2], true);
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[2], ((10, 10), (0, 0)));
    }
}
