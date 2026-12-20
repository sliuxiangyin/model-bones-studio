//! Design tokens from `prototype/ui-design/Topbar-模式切换-设计稿.html`.
//!
//! One place for the exact dark-workspace colors, so the topbar, panels and
//! inspector stay 1:1 with the mockup instead of scattering magic numbers.

use gpui_kit::*;

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

/// Page / viewport background (#17191e).
pub(crate) fn bg() -> Hsla { hex(0x17191e) }
/// WGPU viewport clear colour (#13161b, from the renderer's 0.075/0.085/0.105
/// clear). GPUI holes cut out of the native child window fill this exact
/// colour so the view gizmo blends into the 3D scene background.
pub(crate) fn viewport_clear() -> Hsla { hex(0x13161b) }
/// Left / right panel surface (#252830).
pub(crate) fn panel() -> Hsla { hex(0x252830) }
/// Card surface inside the inspector (#2a2d35).
pub(crate) fn card() -> Hsla { hex(0x2a2d35) }
/// Unified topbar background (#22252c).
pub(crate) fn topbar() -> Hsla { hex(0x22252c) }
/// Menu bar / status bar background (#292c34).
pub(crate) fn menubar() -> Hsla { hex(0x292c34) }
/// Input / select background (#1e2127).
pub(crate) fn input() -> Hsla { hex(0x1e2127) }
/// Borders and dividers (#3a3e48).
pub(crate) fn border() -> Hsla { hex(0x3a3e48) }
/// Primary text (#e6e8ec).
pub(crate) fn fg() -> Hsla { hex(0xe6e8ec) }
/// Muted text (#9aa1ad).
pub(crate) fn muted() -> Hsla { hex(0x9aa1ad) }
/// Accent blue (#4f8ff7).
pub(crate) fn accent() -> Hsla { hex(0x4f8ff7) }
pub(crate) fn accent_fg() -> Hsla { hex(0xffffff) }
pub(crate) fn warning() -> Hsla { hex(0xe0a640) }
pub(crate) fn correction_suggestion() -> Hsla { hex(0xff9848) }
pub(crate) fn correction_review() -> Hsla { hex(0xe8d265) }
pub(crate) fn success() -> Hsla { hex(0x4fb67a) }
pub(crate) fn danger() -> Hsla { hex(0xe06a6a) }
/// Neutral control fill: probe buttons, axis buttons, toggle off (#383c46).
pub(crate) fn control() -> Hsla { hex(0x383c46) }
/// Face-pose button / reset background (#51392e).
pub(crate) fn face() -> Hsla { hex(0x51392e) }
/// Active fixed-view toggle background / border (#315b4b / #3f7a64).
pub(crate) fn toggle_on() -> Hsla { hex(0x315b4b) }
pub(crate) fn toggle_on_border() -> Hsla { hex(0x3f7a64) }
/// Row / control hover wash (rgba(255,255,255,.05)).
pub(crate) fn hover() -> Hsla { hsla(0.0, 0.0, 1.0, 0.05) }
/// Popup shadow color (rgba(0,0,0,.45)).
pub(crate) fn shadow() -> Hsla { hsla(0.0, 0.0, 0.0, 0.45) }

/// Inspector and annotation panel type scale, in logical pixels (UI spec 1.1).
pub(crate) mod text {
    pub const TITLE: f32 = 13.;
    pub const ROW: f32 = 12.;
    pub const DETAIL: f32 = 11.;
    pub const COUNT: f32 = 10.;
}
