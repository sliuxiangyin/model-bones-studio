//! Test-only readback of the production vertex deformation path before projection.
use super::JointsUniform;
use glam::Vec3;
use wgpu::{BufferUsages as U, util::DeviceExt};

const PROBE: &str = r#"
@group(0) @binding(1) var<storage, read_write> positions: array<vec4<f32>>;
@compute @workgroup_size(64)
fn read_pose(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= arrayLength(&positions)) { return; }
    positions[i] = vec4(pose_vertex(fetch_vertex(i), i).position, 1.0);
}
"#;

pub(in crate::backend) fn probe(
    samples: &[(Vec3, Vec<(usize, f32)>)],
) -> anyhow::Result<impl Fn(&JointsUniform) -> anyhow::Result<Vec<Vec3>>> {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    let info = adapter.get_info();
    eprintln!(
        "DQ adapter {} {:?} {:?}",
        info.name, info.backend, info.device_type
    );
    anyhow::ensure!(
        info.device_type != wgpu::DeviceType::Cpu,
        "hardware adapter required"
    );
    let (d, q) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("character DQ readback"),
        source: wgpu::ShaderSource::Wgsl(
            format!("{}\n{}", include_str!("../character.wgsl"), PROBE).into(),
        ),
    });
    let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("read_pose"),
        compilation_options: Default::default(),
        cache: None,
    });
    let count = samples.len();
    let mut vertices = vec![[0u32; 23]; count];
    let mut words = vec![0u32; count];
    for (i, (p, row)) in samples.iter().enumerate() {
        // PackedVertex uses GLB scene axes, whereas Blender samples are in SHA.
        let v = &mut vertices[i];
        v[..3].copy_from_slice(&[p.x, p.z, -p.y].map(f32::to_bits));
        v[4] = 1f32.to_bits();
        if row.len() > 4 {
            words[i] = words.len() as u32;
            words.push(row.len() as u32);
            for &(j, w) in row {
                words.extend([j as u32, w.to_bits()]);
            }
        } else {
            for (slot, &(j, w)) in row.iter().enumerate() {
                v[13 + slot] = j as u32;
                v[17 + slot] = w.to_bits();
            }
        }
    }
    let init = |usage, contents: &[u8]| {
        d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    let mesh = init(U::STORAGE, bytemuck::cast_slice(&vertices));
    let full = init(U::STORAGE, bytemuck::cast_slice(&words));
    let offsets = init(U::STORAGE, &vec![0; 4 * (count + 1)]);
    let entries = init(U::STORAGE, &[0; 16]);
    let morph = init(U::UNIFORM, &[0; 256]);
    let buffer = |usage, size| {
        d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let size = count as u64 * 16;
    let uniform = buffer(U::UNIFORM | U::COPY_DST, size_of::<JointsUniform>() as u64);
    let result = buffer(U::STORAGE | U::COPY_SRC, size);
    let staging = buffer(U::COPY_DST | U::MAP_READ, size);
    let group = |index, buffers: &[(u32, &wgpu::Buffer)]| {
        d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(index),
            entries: &buffers
                .iter()
                .map(|&(binding, b)| wgpu::BindGroupEntry {
                    binding,
                    resource: b.as_entire_binding(),
                })
                .collect::<Vec<_>>(),
        })
    };
    let output = group(0, &[(1, &result)]);
    let skin = group(1, &[(0, &uniform), (1, &mesh), (2, &full)]);
    let shapes = group(3, &[(0, &offsets), (1, &entries), (2, &morph)]);
    Ok(move |joints: &JointsUniform| {
        q.write_buffer(&uniform, 0, bytemuck::bytes_of(joints));
        let mut encoder = d.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &output, &[]);
            pass.set_bind_group(1, &skin, &[]);
            pass.set_bind_group(3, &shapes, &[]);
            pass.dispatch_workgroups((count as u32).div_ceil(64), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&result, 0, &staging, 0, size);
        q.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        d.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let view = staging.slice(..).get_mapped_range()?;
        let out = bytemuck::cast_slice::<u8, [f32; 4]>(&view)
            .iter()
            .map(|v| {
                assert_eq!(v[3], 1.0);
                Vec3::new(v[0], v[1], v[2])
            })
            .collect();
        drop(view);
        staging.unmap();
        Ok(out)
    })
}
