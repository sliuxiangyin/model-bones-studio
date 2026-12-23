//! Unbound viewport. Return BGRA and surface depth in a single aligned readback.
use anyhow::Result;
use wgpu::{util::DeviceExt, *};
// Reference units for brush and ring sizes, independent of the physical render grid.
pub const SIZE: u32 = 768;
pub fn resolution(edge: f32, scale: f32, orbit: bool) -> u32 {
    let limit = if orbit { 960 } else { 2048 };
    ((edge * scale).ceil() as u32)
        .clamp(256, limit)
        .next_multiple_of(32)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn physical_grid() {
        assert_eq!(resolution(900., 1.5, false), 1376);
        assert_eq!(resolution(900., 1.5, true), 960);
        assert_eq!(resolution(2300., 2., false), 2048);
    }
    #[test]
    #[ignore = "requires WGPU"]
    fn discrete_boundary() {
        let mut gpu = pollster::block_on(Preview::new()).unwrap();
        gpu.resize(256);
        let mut image = vec![0; 256 * 256 * 4];
        let mut depth = vec![0.; 256 * 256];
        gpu.draw(
            &[
                [-1., -1., 0.5, 1., 0., 0.],
                [1., -1., 0.5, 1., 0., 0.],
                [0., 1., 0.5, 0., 0., 1.],
            ],
            &[0, 1, 2],
            &mut image,
            &mut depth,
        )
        .unwrap();
        for y in 5..251 {
            let p = &image[(y * 256 + 128) * 4..][..4];
            assert_eq!(p[3], 255);
            assert_eq!(p[0] > 0, y < 128);
            assert_eq!(p[2] > 0, y >= 128);
        }
    }
}
pub struct Preview {
    device: Device,
    queue: Queue,
    pipeline: RenderPipeline,
    pub side: u32,
    resolve: RenderPipeline,
    resolved: Texture,
    pick: Texture,
    target: Texture,
    depth: Texture,
    read: Buffer,
    geometry: Option<(Buffer, Buffer, Vec<u32>)>,
}
impl Preview {
    pub async fn new() -> Result<Self> {
        let adapter = Instance::default()
            .request_adapter(&Default::default())
            .await?;
        let (device, queue) = adapter.request_device(&Default::default()).await?;
        Self::shared(device, queue)
    }
    pub fn shared(device: Device, queue: Queue) -> Result<Self> {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: None,
            source: ShaderSource::Wgsl(
                r#"
@group(0) @binding(0) var<storage,read> data:array<f32>;
@group(0) @binding(1) var<storage,read> ids:array<u32>;
struct V { @builtin(position) p:vec4f, @location(0) weights:vec3f, @location(1) pos:vec3f,
 @location(2) @interpolate(flat) a:vec3f, @location(3) @interpolate(flat) b:vec3f, @location(4) @interpolate(flat) c:vec3f }
fn triple(i:u32)->vec3f{return vec3f(data[i],data[i+1u],data[i+2u]);}
@vertex fn vs(@builtin(vertex_index) i:u32)->V{
 let p=triple(ids[i]*6u); let j=i%3u; let start=i-j;
 let weights=select(vec3f(0.),vec3f(1.),vec3u(j)==vec3u(0,1,2));
 return V(vec4f(p,1.),weights,p,triple(ids[start]*6u+3u),triple(ids[start+1u]*6u+3u),triple(ids[start+2u]*6u+3u));
}
@fragment fn fs(v:V)->@location(0) vec2u {
 let n=normalize(cross(dpdx(v.pos),dpdy(v.pos)));
 let light=0.54+0.46*abs(dot(n,normalize(vec3f(-0.25,0.35,1.))));
 let w=v.weights;
 var rgb=v.a;
 if all(v.a==v.b) {rgb=select(v.a,v.c,w.z>0.5);}
 else if all(v.a==v.c) {rgb=select(v.a,v.b,w.y>0.5);}
 else if all(v.b==v.c) {rgb=select(v.b,v.a,w.x>=0.5);}
 else if w.y>w.x || w.z>w.x {rgb=select(v.b,v.c,w.z>w.y);}
 return vec2u(pack4x8unorm(vec4f(rgb.bgr*light,1.)),bitcast<u32>(v.p.z));
}"#
                .into(),
            ),
        });
        let format = TextureFormat::Rg32Uint;
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: Some(DepthStencilState {
                format: TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        // Integer attachments cannot be hardware-resolved. Average four premultiplied
        // color samples on the GPU, keeping uncovered pixels out of picking depth.
        let aa = device.create_shader_module(ShaderModuleDescriptor {
            label: None,
            source: ShaderSource::Wgsl(
                r#"
@group(0) @binding(0) var samples:texture_2d<u32>;
@group(0) @binding(1) var pick:texture_depth_2d;
@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
 return vec4f(select(-1.,3.,i==1u),select(-1.,3.,i==2u),0.,1.);
}
@fragment fn fs(@builtin(position) p:vec4f)->@location(0) vec2u {
 let q=vec2i(p.xy)*2;
 var color=vec4f(0.);
 for(var j=0;j<4;j++){
   color+=unpack4x8unorm(textureLoad(samples,q+vec2i(j%2,j/2),0).x);
 }
 let d=textureLoad(pick,vec2i(p.xy),0);
 let z=select(d,0.,d==1.);
 return vec2u(pack4x8unorm(color*0.25),bitcast<u32>(z));
}"#
                .into(),
            ),
        });
        let resolve = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: VertexState {
                module: &aa,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module: &aa,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let (target, depth, resolved, pick, read) = Self::targets(&device, SIZE);
        Ok(Self {
            device,
            queue,
            pipeline,
            side: SIZE,
            resolve,
            target,
            depth,
            resolved,
            pick,
            read,
            geometry: None,
        })
    }
    pub fn resize(&mut self, side: u32) {
        if self.side != side {
            (self.target, self.depth, self.resolved, self.pick, self.read) =
                Self::targets(&self.device, side);
            self.side = side;
        }
    }
    fn targets(device: &Device, side: u32) -> (Texture, Texture, Texture, Texture, Buffer) {
        let format = TextureFormat::Rg32Uint;
        let tex = |format, size, extra| {
            device.create_texture(&TextureDescriptor {
                label: None,
                size: Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                usage: TextureUsages::RENDER_ATTACHMENT | extra,
                texture_binding_view_dimension: None,
                view_formats: &[],
            })
        };
        let target = tex(format, side * 2, TextureUsages::TEXTURE_BINDING);
        let depth = tex(
            TextureFormat::Depth32Float,
            side * 2,
            TextureUsages::empty(),
        );
        let resolved = tex(format, side, TextureUsages::COPY_SRC);
        let read = device.create_buffer(&BufferDescriptor {
            label: None,
            size: (side * side * 8) as u64,
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pick = tex(
            TextureFormat::Depth32Float,
            side,
            TextureUsages::TEXTURE_BINDING,
        );
        (target, depth, resolved, pick, read)
    }
    pub fn draw(
        &mut self,
        vertices: &[[f32; 6]],
        indices: &[u32],
        pixels: &mut [u8],
        depth: &mut [f32],
    ) -> Result<()> {
        anyhow::ensure!(
            depth.len() == (self.side * self.side) as usize && pixels.len() == depth.len() * 4,
            "分区预览尺寸不一致"
        );
        let buffer = |contents, usage| {
            self.device.create_buffer_init(&util::BufferInitDescriptor {
                label: None,
                contents,
                usage,
            })
        };
        let bytes = bytemuck::cast_slice(vertices);
        let (vb, ib, previous) = self.geometry.get_or_insert_with(|| {
            (
                self.device.create_buffer(&BufferDescriptor {
                    label: None,
                    size: bytes.len() as u64,
                    usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                buffer(bytemuck::cast_slice(indices), BufferUsages::STORAGE),
                indices.to_vec(),
            )
        });
        // A Preview belongs to one immutable scene. Only visibility changes the index list.
        anyhow::ensure!(vb.size() == bytes.len() as u64, "预览网格顶点数量发生变化");
        self.queue.write_buffer(vb, 0, bytes);
        if previous.as_slice() != indices {
            *ib = buffer(bytemuck::cast_slice(indices), BufferUsages::STORAGE);
            previous.clear();
            previous.extend_from_slice(indices);
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        // Centre depth is independent of silhouette coverage and never averages two surfaces.
        for (target, depth, store) in [
            (&self.target, &self.depth, StoreOp::Discard),
            (&self.resolved, &self.pick, StoreOp::Store),
        ] {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &target.create_view(&Default::default()),
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &depth.create_view(&Default::default()),
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(1.),
                        store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            let geometry = self.device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: vb.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: ib.as_entire_binding(),
                    },
                ],
            });
            pass.set_bind_group(0, &geometry, &[]);
            pass.draw(0..indices.len() as u32, 0..1);
        }
        {
            let binding = self.device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &self.resolve.get_bind_group_layout(0),
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(
                            &self.target.create_view(&Default::default()),
                        ),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::TextureView(
                            &self.pick.create_view(&Default::default()),
                        ),
                    },
                ],
            });
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &self.resolved.create_view(&Default::default()),
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.resolve);
            pass.set_bind_group(0, &binding, &[]);
            pass.draw(0..3, 0..1);
        }
        enc.copy_texture_to_buffer(
            self.resolved.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &self.read,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.side * 8),
                    rows_per_image: None,
                },
            },
            self.resolved.size(),
        );
        self.queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        self.read.slice(..).map_async(MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(PollType::wait_indefinitely())?;
        rx.recv()??;
        {
            let mapped = self.read.slice(..).get_mapped_range()?;
            let samples: &[[u32; 2]] = bytemuck::cast_slice(&mapped);
            for ((dst, z), &[bgra, bits]) in pixels.chunks_exact_mut(4).zip(depth).zip(samples) {
                dst.copy_from_slice(&bgra.to_le_bytes());
                *z = f32::from_bits(bits);
            }
        }
        self.read.unmap();
        Ok(())
    }
}
