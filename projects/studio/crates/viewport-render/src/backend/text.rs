//! Post-FXAA 2D overlay: one line of text on a translucent rounded panel.
//!
//! Drawn after FXAA into the final target so glyph edges stay crisp. Glyphs
//! come from wgpu_text (glyph-brush + ab_glyph) with a system CJK font loaded
//! once; the panel is a small alpha-blended quad proving the transparent
//! layer path.

use std::path::PathBuf;

use anyhow::{Context as _, Result, anyhow};
use bytemuck::{Pod, Zeroable};
use wgpu_text::glyph_brush::{
    Section, Text,
    ab_glyph::FontArc,
};
use wgpu_text::{BrushBuilder, TextBrush};

/// Fallback demo line when MODEL_BONES_VIEWPORT_TEXT is set to "1"/"true".
pub(super) const DEFAULT_TEXT: &str = "中文渲染验证 · wgpu_text";

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PanelParams {
    /// xy = top-left in pixels, zw = size in pixels.
    rect: [f32; 4],
    /// Straight-alpha RGBA (R/B swapped when the target stores BGRA bytes).
    color: [f32; 4],
    /// z = corner radius in pixels.
    metrics: [f32; 4],
}

/// The overlay line configured by the environment, if any.
pub(super) fn env_overlay_text() -> Option<String> {
    let raw = std::env::var("MODEL_BONES_VIEWPORT_TEXT").ok()?;
    let value = raw.trim();
    if value.is_empty() {
        return None;
    }
    if value == "1" || value.eq_ignore_ascii_case("true") {
        Some(DEFAULT_TEXT.to_string())
    } else {
        Some(value.to_string())
    }
}

pub(super) struct OverlayTextLayer {
    brush: TextBrush<FontArc>,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    panel_pipeline: wgpu::RenderPipeline,
    panel_group: wgpu::BindGroup,
    panel_buffer: wgpu::Buffer,
}

impl OverlayTextLayer {
    pub(super) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Result<Self> {
        let (font_path, font) = load_cjk_font()?;
        println!("viewport: 2D overlay font {}", font_path.display());
        let brush = BrushBuilder::using_font(font)
            .initial_cache_size((1024, 1024))
            .build(device, width, height, format);

        let shader = device.create_shader_module(wgpu::include_wgsl!("../text_panel.wgsl"));
        let panel_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewport-text-panel-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let panel_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport-text-panel-params"),
            size: std::mem::size_of::<PanelParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let panel_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewport-text-panel-group"),
            layout: &panel_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: panel_buffer.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewport-text-panel-pipeline-layout"),
            bind_group_layouts: &[Some(&panel_layout)],
            immediate_size: 0,
        });
        let panel_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewport-text-panel-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_panel"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_panel"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Ok(Self {
            brush,
            format,
            width,
            height,
            panel_pipeline,
            panel_group,
            panel_buffer,
        })
    }

    pub(super) fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Queue the text line and its panel for the upcoming render pass.
    pub(super) fn queue(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        text: &str,
        swizzle_rb: bool,
        width: u32,
        height: u32,
    ) -> Result<()> {
        if (width, height) != (self.width, self.height) {
            self.brush.resize_view(width as f32, height as f32, queue);
            self.width = width;
            self.height = height;
        }
        let scale = (height as f32 / 768.0).clamp(1.0, 2.5);
        let font_px = 26.0 * scale;
        let pad_x = 14.0 * scale;
        let pad_y = 10.0 * scale;
        let margin = 22.0 * scale;
        let text_pos = (margin + pad_x, margin + pad_y);
        let text_color = swapped([0.96, 0.98, 1.0, 1.0], swizzle_rb);
        let panel_color = swapped([0.055, 0.075, 0.11, 0.72], swizzle_rb);

        let section = Section::default()
            .with_screen_position(text_pos)
            .add_text(Text::new(text).with_color(text_color).with_scale(font_px));
        let (text_w, text_h) = self
            .brush
            .glyph_bounds(&section)
            .map(|bounds| (bounds.max.x - bounds.min.x, bounds.max.y - bounds.min.y))
            .filter(|(w, h)| *w > 0.0 && *h > 0.0)
            .unwrap_or_else(|| {
                (
                    text.chars().count() as f32 * font_px * 0.95,
                    font_px * 1.2,
                )
            });
        let params = PanelParams {
            rect: [
                text_pos.0 - pad_x,
                text_pos.1 - pad_y,
                text_w + pad_x * 2.0,
                text_h + pad_y * 2.0,
            ],
            color: panel_color,
            metrics: [width as f32, height as f32, 10.0 * scale, 0.0],
        };
        queue.write_buffer(&self.panel_buffer, 0, bytemuck::bytes_of(&params));
        self.brush
            .queue(device, queue, [&section])
            .map_err(|error| anyhow!("排队文字浮层失败: {error}"))
            .context("wgpu_text queue")?;
        Ok(())
    }

    /// Draw the translucent panel first, then the text over it.
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.panel_pipeline);
        pass.set_bind_group(0, &self.panel_group, &[]);
        pass.draw(0..3, 0..1);
        self.brush.draw(pass);
    }
}

fn swapped(color: [f32; 4], swizzle_rb: bool) -> [f32; 4] {
    if swizzle_rb {
        [color[2], color[1], color[0], color[3]]
    } else {
        color
    }
}

/// Load a CJK-capable .ttf/.otf font. MODEL_BONES_CJK_FONT overrides the
/// search; otherwise common Windows CJK fonts are tried in a stable order.
fn load_cjk_font() -> Result<(PathBuf, FontArc)> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("MODEL_BONES_CJK_FONT") {
        candidates.push(PathBuf::from(path));
    }
    let windows_fonts = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts");
    // Static TrueType only: NotoSansSC-VF.ttf parses but its variable
    // outlines rasterize without visible coverage through this glyph path.
    for name in ["simhei.ttf", "Deng.ttf", "NotoSansSC-Regular.ttf"] {
        candidates.push(windows_fonts.join(name));
    }
    for path in [
        "/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf",
        "/usr/share/fonts/truetype/noto/NotoSansSC-Regular.ttf",
    ] {
        candidates.push(PathBuf::from(path));
    }

    let mut tried = Vec::new();
    for path in candidates {
        let Ok(bytes) = std::fs::read(&path) else {
            tried.push(format!("{}（不存在）", path.display()));
            continue;
        };
        match FontArc::try_from_vec(bytes) {
            Ok(font) if font_has_demo_glyphs(&font) => return Ok((path, font)),
            Ok(_) => tried.push(format!("{}（缺少中文字形）", path.display())),
            Err(error) => tried.push(format!("{}（解析失败: {error}）", path.display())),
        }
    }
    Err(anyhow!(
        "找不到可用中文字体；请用 MODEL_BONES_CJK_FONT 指定 .ttf/.otf。已尝试: {}",
        tried.join(", ")
    ))
}

/// True when the candidate font contains at least the demo Chinese glyphs.
fn font_has_demo_glyphs(font: &FontArc) -> bool {
    use wgpu_text::glyph_brush::ab_glyph::Font;
    font.glyph_id('中').0 != 0 && font.glyph_id('文').0 != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_red_and_blue_only() {
        assert_eq!(swapped([0.1, 0.2, 0.3, 0.4], false), [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(swapped([0.1, 0.2, 0.3, 0.4], true), [0.3, 0.2, 0.1, 0.4]);
    }

    #[test]
    fn loads_a_cjk_font_with_demo_glyphs() {
        let (path, font) = load_cjk_font().expect("CJK font should be available");
        assert!(path.is_file());
        assert!(font_has_demo_glyphs(&font));
    }
}
