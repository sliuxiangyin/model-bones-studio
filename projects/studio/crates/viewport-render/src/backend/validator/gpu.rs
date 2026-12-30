use super::*;
use wgpu::{BufferUsages as U, util::DeviceExt};
fn pipeline(d: &wgpu::Device, module: &wgpu::ShaderModule, name: &str) -> wgpu::ComputePipeline {
    d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(name),
        layout: None,
        module,
        entry_point: Some(name),
        compilation_options: Default::default(),
        cache: None,
    })
}
fn group(
    d: &wgpu::Device,
    p: &wgpu::ComputePipeline,
    entries: &[(u32, &wgpu::Buffer)],
) -> wgpu::BindGroup {
    let entries: Vec<_> = entries
        .iter()
        .map(|&(binding, b)| wgpu::BindGroupEntry {
            binding,
            resource: b.as_entire_binding(),
        })
        .collect();
    d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("skin validator"),
        layout: &p.get_bind_group_layout(0),
        entries: &entries,
    })
}
pub(super) fn run(
    d: &wgpu::Device,
    q: &wgpu::Queue,
    m: &Mesh,
    palettes: &[JointsUniform],
) -> Result<Vec<Peak>> {
    let lim = d.limits();
    let nv = m.v.len() - 1;
    let nt = m.tri.len();
    let size = nt * size_of::<Peak>();
    ensure!(
        lim.max_storage_buffers_per_shader_stage >= 5
            && lim.max_compute_workgroup_size_x >= 128
            && lim.max_compute_invocations_per_workgroup >= 128
            && nv.max(nt).div_ceil(128) <= lim.max_compute_workgroups_per_dimension as usize,
        "设备不支持本次计算"
    );
    let joint_size = size_of::<JointsUniform>() + 16;
    ensure!(
        [m.v.len() * 16, m.w.len() * 8, size, joint_size]
            .into_iter()
            .all(|s| s <= lim.max_storage_buffer_binding_size as usize
                && s as u64 <= lim.max_buffer_size),
        "超出设备限制"
    );
    let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("skin validator"),
        source: wgpu::ShaderSource::Wgsl(
            include_str!("scan.wgsl")
                .replace("CAP", &RUNTIME_JOINT_CAPACITY.to_string())
                .into(),
        ),
    });
    let deform = pipeline(d, &module, "deform");
    let assess = pipeline(d, &module, "assess");
    let upload = |contents: &[u8]| {
        d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage: U::STORAGE,
        })
    };
    let allocate = |bytes: usize, usage| {
        d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: bytes as u64,
            usage,
            mapped_at_creation: false,
        })
    };
    let points = upload(bytemuck::cast_slice(&m.v));
    let weights = upload(bytemuck::cast_slice(&m.w));
    let faces = upload(bytemuck::cast_slice(&m.tri));
    let moved = allocate(nv * 16, U::STORAGE);
    let peaks = allocate(size, U::STORAGE | U::COPY_SRC);
    let read = allocate(size, U::MAP_READ | U::COPY_DST);
    let joints = allocate(joint_size, U::STORAGE | U::COPY_DST);
    let skin = group(
        d,
        &deform,
        &[(0, &points), (1, &weights), (3, &joints), (4, &moved)],
    );
    let scan = group(
        d,
        &assess,
        &[
            (0, &points),
            (2, &faces),
            (3, &joints),
            (4, &moved),
            (5, &peaks),
        ],
    );
    if let Some(e) = pollster::block_on(scope.pop()) {
        anyhow::bail!("{e}");
    }
    let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
    for (i, pal) in palettes.iter().enumerate() {
        q.write_buffer(&joints, 0, bytemuck::bytes_of(pal));
        q.write_buffer(
            &joints,
            size_of::<JointsUniform>() as u64,
            &(i as u32).to_le_bytes(),
        );
        let mut enc = d.create_command_encoder(&Default::default());
        for (pipeline, bindings, n) in [(&deform, &skin, nv), (&assess, &scan, nt)] {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bindings, &[]);
            pass.dispatch_workgroups(n.div_ceil(128) as u32, 1, 1);
        }
        if i + 1 == palettes.len() {
            enc.copy_buffer_to_buffer(&peaks, 0, &read, 0, size as u64);
        }
        let index = q.submit([enc.finish()]);
        if i % 8 == 7 {
            d.poll(wgpu::PollType::Wait {
                submission_index: index,
                timeout: Some(std::time::Duration::from_secs(15)),
            })?;
        }
    }
    if let Some(e) = pollster::block_on(scope.pop()) {
        anyhow::bail!("{e}");
    }
    let (tx, rx) = std::sync::mpsc::channel();
    read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    d.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(std::time::Duration::from_secs(15)),
    })?;
    rx.recv_timeout(std::time::Duration::from_secs(1))??;
    let view = read.slice(..).get_mapped_range()?;
    let result = bytemuck::cast_slice::<_, Peak>(&view).to_vec();
    drop(view);
    read.unmap();
    ensure!(
        result.iter().all(|x| x.value.iter().all(|v| v.is_finite())
            && x.value[1] > 0.
            && x.pose.iter().all(|&i| (i as usize) < palettes.len())),
        "GPU 结果无效"
    );
    // Subtracting nearby world-space positions loses precision on narrow faces.
    // Re-evaluate those and threshold ties across all poses, including the argmax.
    let mut result = result;
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(8);
    parallel(&mut result, workers, |i, peak| {
        let ids = m.tri[i].map(|x| x as usize);
        let rest = ids.map(|v| m.v[v].p);
        let [a, b, c, area] = measures(rest);
        let sensitive = area < a.max(b).max(c) * 0.00008
            || peak.value[3] > 8.
            || peak
                .value
                .iter()
                .zip(LIMIT)
                .any(|(v, t)| (v - t).abs() < 0.02 * t);
        if !sensitive {
            return;
        }
        *peak = Peak::default();
        for (n, p) in palettes.iter().enumerate() {
            let posed = ids.map(|v| p.position(m.v[v].p, m.row(v)));
            for (k, v) in scores(rest, posed).into_iter().enumerate() {
                if v > peak.value[k] {
                    peak.value[k] = v;
                    peak.pose[k] = n as u32;
                }
            }
        }
    });
    Ok(result)
}
