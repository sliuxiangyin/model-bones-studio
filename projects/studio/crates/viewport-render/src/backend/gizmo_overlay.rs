//! Post-FXAA 2D view gizmo (top-right orientation axes).
//!
//! Owns the GPU pipeline, instance buffer and wgpu_text brushes. The dark
//! backing disc, round-capped axis strokes, end dots with a hover halo and
//! label layout are built by `gizmo_overlay_shapes`. Drawn after FXAA with
//! alpha blending and no cleared background, so the scene remains visible
//! around the disc.

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use bytemuck::{Pod, Zeroable};
use wgpu_text::glyph_brush::{
    Section, Text,
    ab_glyph::{Font, FontArc},
};
use wgpu_text::{BrushBuilder, TextBrush};

use super::gizmo_overlay_shapes::{GizmoInstance, MAX_INSTANCES, PendingLabel, build_geometry};
use crate::gizmo::ViewGizmoState;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GizmoGlobals {
    view: [f32; 4],
}

pub(super) struct GizmoOverlayLayer {
    format: wgpu::TextureFormat,
    view_width: f32,
    view_height: f32,
    pipeline: wgpu::RenderPipeline,
    globals_buffer: wgpu::Buffer,
    globals_group: wgpu::BindGroup,
    instance_buffer: wgpu::Buffer,
    instance_count: u32,
    medium: TextBrush<FontArc>,
    bold: TextBrush<FontArc>,
}

impl GizmoOverlayLayer {
    pub(super) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_width: f32,
        view_height: f32,
    ) -> Result<Self> {
        let (medium_font, bold_font) = load_label_fonts()?;
        let cache = (1024, 1024);
        let medium = BrushBuilder::using_font(medium_font)
            .initial_cache_size(cache)
            .build(
                device,
                build_dim(view_width),
                build_dim(view_height),
                format,
            );
        let bold = BrushBuilder::using_font(bold_font)
            .initial_cache_size(cache)
            .build(
                device,
                build_dim(view_width),
                build_dim(view_height),
                format,
            );

        let shader = device.create_shader_module(wgpu::include_wgsl!("../gizmo_overlay.wgsl"));
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewport-gizmo-globals-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let globals_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport-gizmo-globals"),
            size: std::mem::size_of::<GizmoGlobals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewport-gizmo-globals-group"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals_buffer.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewport-gizmo-pipeline-layout"),
            bind_group_layouts: &[Some(&globals_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewport-gizmo-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GizmoInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x4,
                        1 => Float32x4,
                        2 => Float32x4,
                        3 => Float32x4
                    ],
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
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
        let instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport-gizmo-instances"),
            size: (MAX_INSTANCES * std::mem::size_of::<GizmoInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(Self {
            format,
            view_width,
            view_height,
            pipeline,
            globals_buffer,
            globals_group,
            instance_buffer,
            instance_count: 0,
            medium,
            bold,
        })
    }

    pub(super) fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Rebuild the per-frame instances and queue the axis labels.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn queue(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        yaw: f32,
        pitch: f32,
        state: ViewGizmoState,
        view_width: f32,
        view_height: f32,
        swizzle_rb: bool,
    ) -> Result<()> {
        if (view_width - self.view_width).abs() > 0.01
            || (view_height - self.view_height).abs() > 0.01
        {
            self.medium.resize_view(view_width, view_height, queue);
            self.bold.resize_view(view_width, view_height, queue);
            self.view_width = view_width;
            self.view_height = view_height;
        }
        let globals = GizmoGlobals {
            view: [view_width.max(1.0), view_height.max(1.0), 0.0, 0.0],
        };
        queue.write_buffer(&self.globals_buffer, 0, bytemuck::bytes_of(&globals));
        let (instances, labels) =
            build_geometry(yaw, pitch, state, view_width, view_height, swizzle_rb);
        let count = instances.len().min(MAX_INSTANCES);
        if count > 0 {
            queue.write_buffer(
                &self.instance_buffer,
                0,
                bytemuck::cast_slice(&instances[..count]),
            );
        }
        self.instance_count = count as u32;
        queue_labels(&mut self.medium, &mut self.bold, device, queue, &labels)
    }

    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.instance_count > 0 {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.globals_group, &[]);
            pass.set_vertex_buffer(0, self.instance_buffer.slice(..));
            pass.draw(0..6, 0..self.instance_count);
        }
        self.medium.draw(pass);
        self.bold.draw(pass);
    }
}

fn queue_labels(
    medium: &mut TextBrush<FontArc>,
    bold: &mut TextBrush<FontArc>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    labels: &[PendingLabel],
) -> Result<()> {
    let mut medium_sections: Vec<Section<'static>> = Vec::new();
    let mut bold_sections: Vec<Section<'static>> = Vec::new();
    for label in labels {
        let provisional = Section::default()
            .with_screen_position((0.0, 0.0))
            .add_text(
                Text::new(label.text)
                    .with_color(label.color)
                    .with_scale(label.font_px),
            );
        let brush = if label.bold { &mut *bold } else { &mut *medium };
        let bounds_center = brush
            .glyph_bounds(&provisional)
            .map(|bounds| {
                (
                    (bounds.min.x + bounds.max.x) * 0.5,
                    (bounds.min.y + bounds.max.y) * 0.5,
                )
            })
            .unwrap_or((label.font_px * 0.5, label.font_px * 0.7));
        let section = Section::default()
            .with_screen_position((
                label.center[0] - bounds_center.0,
                label.center[1] - bounds_center.1,
            ))
            .add_text(
                Text::new(label.text)
                    .with_color(label.color)
                    .with_scale(label.font_px),
            );
        if label.bold {
            bold_sections.push(section);
        } else {
            medium_sections.push(section);
        }
    }
    if !medium_sections.is_empty() {
        medium
            .queue(device, queue, medium_sections.iter())
            .map_err(|error| anyhow!("排队坐标轴标签失败: {error}"))?;
    }
    if !bold_sections.is_empty() {
        bold.queue(device, queue, bold_sections.iter())
            .map_err(|error| anyhow!("排队坐标轴标签失败: {error}"))?;
    }
    Ok(())
}

fn build_dim(value: f32) -> u32 {
    value.max(1.0).ceil() as u32
}

fn load_label_fonts() -> Result<(FontArc, FontArc)> {
    let windows_fonts = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts");
    let medium = load_first_font(
        &windows_fonts,
        &["segoeui.ttf", "arial.ttf", "simhei.ttf", "Deng.ttf"],
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ],
    )?;
    let bold = load_first_font(
        &windows_fonts,
        &["segoeuib.ttf", "arialbd.ttf", "segoeui.ttf", "simhei.ttf"],
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        ],
    )
    .unwrap_or_else(|_| medium.clone());
    Ok((medium, bold))
}

fn load_first_font(windows_fonts: &Path, names: &[&str], absolute: &[&str]) -> Result<FontArc> {
    let paths = names
        .iter()
        .map(|name| windows_fonts.join(name))
        .chain(absolute.iter().map(PathBuf::from));
    for path in paths {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if let Ok(font) = FontArc::try_from_vec(bytes)
            && has_label_glyphs(&font)
        {
            return Ok(font);
        }
    }
    Err(anyhow!("找不到可渲染 X/Y/Z/− 坐标轴标签的字体"))
}

fn has_label_glyphs(font: &FontArc) -> bool {
    ['X', 'Y', 'Z', '\u{2212}']
        .into_iter()
        .all(|ch| font.glyph_id(ch).0 != 0)
}
