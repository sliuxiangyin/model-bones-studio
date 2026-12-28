// P2: GPU overlay projection.
//
// The CPU used to transform every bone endpoint by its joint matrix, project
// the result through the camera and upload the finished quads each frame.
// That work now lives here: the static source table (SHA-space endpoints and
// baked colours) is uploaded once, while camera/joint uniforms are already
// on the GPU for the mesh pass. One invocation produces one final overlay
// instance, including the depth used for occlusion and the colour for the
// selected bone.

struct CameraUniform {
    view_projection: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> camera: CameraUniform;

struct JointsUniform {
    matrices: array<mat4x4<f32>, 60>,
};
@group(1) @binding(0) var<uniform> joints: JointsUniform;

// Static, pre-baked source entry. All vec4 fields keep the struct 16-byte
// aligned so the WGSL storage stride matches the Rust `OverlaySource`.
struct OverlaySource {
    p0: vec4<f32>,            // xyz = SHA-space head / landmark position
    p1: vec4<f32>,            // xyz = SHA-space tail (unused for dots)
    color: vec4<f32>,         // normal colour
    dim: vec4<f32>,           // occluded colour
    selected_color: vec4<f32>,
    selected_dim: vec4<f32>,
    source_meta: vec4<f32>,   // x = joint index, y = kind (0 line / 1 dot / 2 landmark),
                              // z = radius in reference pixels, w = selectable
};

struct OverlayInstance {
    p0: vec2<f32>,
    p1: vec2<f32>,
    color: vec4<f32>,
    occluded_color: vec4<f32>,
    // x = NDC depth, y = radius in pixels, z = shape, w = unused.
    overlay_meta: vec4<f32>,
};

@group(2) @binding(0) var<storage, read> overlay_sources: array<OverlaySource>;
@group(2) @binding(1) var<storage, read_write> overlay_instances: array<OverlayInstance>;

struct ComputeParams {
    selected: u32,
    count: u32,
    // Bone visibility bitmask: pad0 covers bones 0..31, pad1 covers 32..59.
    // A set bit hides that bone's line + head dot (kind 0 / 1). Landmarks
    // (kind 2) are never hidden by it.
    hide_lo: u32,
    hide_hi: u32,
    // xy = target size, z = radius scale (width / reference width).
    viewport: vec4<f32>,
};
@group(3) @binding(0) var<uniform> compute_params: ComputeParams;

// SHA character space (X right, Y back, Z up) -> GLB scene space.
fn sha_to_scene(point: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(point.x, point.z, -point.y);
}

// Returns (ndc.x, ndc.y, ndc.z, valid). `valid` is zero for points behind
// the camera or far outside the view, matching the old CPU `project_to_ndc`
// rejection so lines with a bad endpoint collapse instead of streaking.
fn project(point: vec3<f32>) -> vec4<f32> {
    let clip = camera.view_projection * vec4<f32>(point, 1.0);
    if (clip.w <= 0.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    let ndc = clip.xyz / clip.w;
    if (abs(ndc.x) > 1.3 || abs(ndc.y) > 1.3) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    return vec4<f32>(ndc, 1.0);
}

@compute @workgroup_size(64)
fn cs_project_overlay(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.x;
    if (index >= compute_params.count) {
        return;
    }
    let source = overlay_sources[index];
    let anchor = u32(source.source_meta.x + 0.5);
    let joint = joints.matrices[anchor];
    let head_sha = (joint * vec4<f32>(source.p0.xyz, 1.0)).xyz;
    let tail_sha = (joint * vec4<f32>(source.p1.xyz, 1.0)).xyz;
    let head = project(sha_to_scene(head_sha));
    let tail = project(sha_to_scene(tail_sha));

    let selected = source.source_meta.w > 0.5 && anchor == compute_params.selected;
    var instance: OverlayInstance;
    instance.color = select(source.color, source.selected_color, selected);
    instance.occluded_color = select(source.dim, source.selected_dim, selected);
    instance.overlay_meta = vec4<f32>(head.z, source.source_meta.z * compute_params.viewport.z, source.source_meta.y, 0.0);
    if (head.w < 0.5 || tail.w < 0.5) {
        // Degenerate quad: no fragments, and the vertex shader still runs
        // with a fixed instance count so no indirect draw is required.
        instance.p0 = vec2<f32>(0.0, 0.0);
        instance.p1 = vec2<f32>(0.0, 0.0);
        instance.overlay_meta.y = 0.0;
        instance.color.a = 0.0;
        instance.occluded_color.a = 0.0;
    } else {
        instance.p0 = head.xy;
        instance.p1 = tail.xy;
    }
    // Bone visibility: hide line + head-dot instances whose joint index has
    // its bit set. Only bone sources (kind 0 / 1) participate; landmarks stay.
    let kind = source.source_meta.y;
    if (kind < 1.5 && anchor < 60u) {
        let word = select(compute_params.hide_lo, compute_params.hide_hi, anchor >= 32u);
        let bit = anchor % 32u;
        if (((word >> bit) & 1u) == 1u) {
            instance.color.a = 0.0;
            instance.occluded_color.a = 0.0;
        }
    }
    overlay_instances[index] = instance;
}
