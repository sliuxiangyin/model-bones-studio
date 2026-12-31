//! Stage-C surface bridge (GPU side).
//!
//! Owns the wgpu `Surface` for the standalone viewport child window. The
//! platform-specific part (creating the HWND and deriving raw handles) stays
//! in the GUI host; this module takes raw-window-handle values and does all
//! wgpu work: choosing a supported RGBA8/BGRA8 format, configuring the
//! swapchain, and handing `SurfaceTexture`s to the renderer
//! thread so it can render straight into the swapchain and present them.
//!
//! The `Surface` itself stays on the GUI thread that owns the HWND.
//! `SurfaceTexture` is `Send`, so the renderer thread can acquire a frame from
//! a bounded channel, draw it, and call `Queue::present` there.

use super::*;

use raw_window_handle::{RawDisplayHandle, RawWindowHandle};

/// The subset of the renderer's WGPU handles needed to create a surface.
///
/// All three are cheap clones of the same underlying objects used by
/// `GpuRenderer`; cloning them here lets the GUI thread own/configure the
/// surface while the renderer thread keeps rendering with its own handles.
#[derive(Clone)]
pub struct GpuContext {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
}

/// A configured wgpu surface for the viewport child window.
pub struct SurfaceHost {
    context: GpuContext,
    surface: wgpu::Surface<'static>,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
}

impl SurfaceHost {
    /// Create a surface from raw window/display handles and configure it at
    /// `width × height`.
    ///
    /// # Safety
    /// `raw_window_handle` / `raw_display_handle` must be valid for the entire
    /// lifetime of the returned `SurfaceHost` — i.e. the child HWND must not be
    /// destroyed before this value is dropped. Call this on the thread that
    /// owns the window handle.
    pub unsafe fn new(
        context: &GpuContext,
        raw_window_handle: RawWindowHandle,
        raw_display_handle: RawDisplayHandle,
        width: u32,
        height: u32,
    ) -> Result<Self> {
        anyhow::ensure!(width > 0 && height > 0, "surface size must be positive");
        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(raw_display_handle),
            raw_window_handle,
        };
        let surface = unsafe { context.instance.create_surface_unsafe(target) }
            .map_err(|error| anyhow::anyhow!("failed to create wgpu surface: {error}"))?;
        let caps = surface.get_capabilities(&context.adapter);
        // The renderer has non-swizzled FXAA pipelines for RGBA/BGRA
        // swapchains. Prefer RGBA, then BGRA; sRGB formats would need another
        // pipeline target and are deliberately refused for now.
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
                anyhow::anyhow!(
                    "surface offers no supported RGBA8/BGRA8 format; available: {:?}",
                    caps.formats
                )
            })?;
        let mut host = SurfaceHost {
            context: context.clone(),
            surface,
            format,
            width,
            height,
        };
        host.configure();
        Ok(host)
    }

    /// (Re)configure the swapchain. Call after a resize / DPI change, and only
    /// while no `SurfaceTexture` from this surface is alive.
    pub fn configure(&mut self) {
        self.surface.configure(
            &self.context.device,
            &wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: self.format,
                width: self.width,
                height: self.height,
                present_mode: wgpu::PresentMode::AutoVsync,
                alpha_mode: wgpu::CompositeAlphaMode::Opaque,
                color_space: wgpu::SurfaceColorSpace::Auto,
                view_formats: vec![],
                desired_maximum_frame_latency: 2,
            },
        );
    }

    /// Update the swapchain size. No-op when unchanged; reconfigures otherwise.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 || (width == self.width && height == self.height) {
            return;
        }
        self.width = width;
        self.height = height;
        self.configure();
    }

    /// Acquire the current frame's swapchain texture.
    ///
    /// `allow_configure` must be false while a previously returned texture is
    /// still alive; an `Outdated` surface is then simply skipped this frame.
    ///
    /// `Ok(None)` means the frame should be skipped (timeout/occluded/outdated).
    /// The caller owns the
    /// returned texture and must pass it to
    /// [`GpuRenderer::present_surface`](super::GpuRenderer::present_surface)
    /// after the render thread submits its command buffer.
    pub fn acquire(&mut self, allow_configure: bool) -> Result<Option<wgpu::SurfaceTexture>> {
        match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture) => Ok(Some(texture)),
            wgpu::CurrentSurfaceTexture::Suboptimal(texture) => Ok(Some(texture)),
            wgpu::CurrentSurfaceTexture::Outdated => {
                // `configure` panics while any SurfaceTexture is alive. The
                // caller knows whether the renderer still owns one.
                if allow_configure {
                    self.configure();
                }
                Ok(None)
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                Ok(None)
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                anyhow::bail!("wgpu viewport surface was lost")
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                anyhow::bail!("wgpu viewport surface acquisition failed validation")
            }
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}
