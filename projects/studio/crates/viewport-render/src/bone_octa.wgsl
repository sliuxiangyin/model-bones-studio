// Octahedral bone overlay.
//
// One instance per bone: the static source row holds the head/tail apices and
// the four pre-baked ring corners in SHA rest space (Blender-style proportions:
// ring at 10% of the length from the head, radius 10% of the length, oriented
// by the bone's local axes). The vertex stage expands 8 triangles (24 vertices)
// per instance, transforms them through the same joint palette as the mesh and
// projects them through the shared camera uniform. Faces are flat-shaded; the
// fragment stage drops back faces and dims fragments that sit behind the mesh
// depth texture, matching the 2D overlay's occlusion treatment.

struct CameraUniform {
    view_projection: mat4x4<f32>,
    shading_mode: vec4<f32>,
    view: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> camera: CameraUniform;

struct JointsUniform {
    matrices: array<mat4x4<f32>, 128>,
};
@group(1) @binding(0) var<uniform> joints: JointsUniform;

struct BoneOverlayParams {
    selected: u32,
    hide_lo: u32,
    hide_hi: u32,
    pad: u32,
};
@group(2) @binding(0) var<uniform> overlay_params: BoneOverlayParams;

@group(3) @binding(0) var overlay_depth: texture_2d<f32>;

struct BoneOctaIn {
    @location(0) head: vec4<f32>,
    @location(1) tail: vec4<f32>,
    @location(2) ring0: vec4<f32>,
    @location(3) ring1: vec4<f32>,
    @location(4) ring2: vec4<f32>,
    @location(5) ring3: vec4<f32>,
    @location(6) color: vec4<f32>,
    @location(7) dim: vec4<f32>,
    @location(8) selected_color: vec4<f32>,
    @location(9) selected_dim: vec4<f32>,
    @location(10) joint_info: vec4<f32>, // x = joint index
};

struct BoneOctaOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) occluded_color: vec4<f32>,
    @location(2) @interpolate(linear) depth: f32,
    @location(3) @interpolate(flat) facing: f32,
    @location(4) @interpolate(flat) shade: f32,
};

// SHA character space (X right, Y back, Z up) -> GLB scene space.
fn sha_to_scene(point: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(point.x, point.z, -point.y);
}

fn clipped_out() -> BoneOctaOut {
    var out: BoneOctaOut;
    out.pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
    out.color = vec4<f32>(0.0);
    out.occluded_color = vec4<f32>(0.0);
    out.depth = 1.0;
    out.facing = 0.0;
    out.shade = 0.0;
    return out;
}

@vertex
fn vs_bone_octa(src: BoneOctaIn, @builtin(vertex_index) vertex_index: u32) -> BoneOctaOut {
    let anchor = u32(src.joint_info.x + 0.5);
    if (anchor >= 60u) {
        return clipped_out();
    }
    let word = select(overlay_params.hide_lo, overlay_params.hide_hi, anchor >= 32u);
    let bit = anchor % 32u;
    if (((word >> bit) & 1u) == 1u) {
        return clipped_out();
    }

    let joint = joints.matrices[anchor];
    var points = array<vec3<f32>, 6>(
        src.ring0.xyz,
        src.ring1.xyz,
        src.ring2.xyz,
        src.ring3.xyz,
        src.head.xyz,
        src.tail.xyz,
    );

    let face = vertex_index / 3u;
    let corner = vertex_index % 3u;
    let side = face % 4u;
    let next = (side + 1u) % 4u;
    var tri = array<u32, 3>(0u, 0u, 0u);
    if (face < 4u) {
        // Head pyramid: ring edge followed by the head apex.
        tri = array<u32, 3>(side, next, 4u);
    } else {
        // Tail pyramid: reversed ring edge followed by the tail apex.
        tri = array<u32, 3>(next, side, 5u);
    }

    let world0 = sha_to_scene((joint * vec4<f32>(points[tri[0]], 1.0)).xyz);
    let world1 = sha_to_scene((joint * vec4<f32>(points[tri[1]], 1.0)).xyz);
    let world2 = sha_to_scene((joint * vec4<f32>(points[tri[2]], 1.0)).xyz);

    var clips = array<vec4<f32>, 3>(
        camera.view_projection * vec4<f32>(world0, 1.0),
        camera.view_projection * vec4<f32>(world1, 1.0),
        camera.view_projection * vec4<f32>(world2, 1.0),
    );
    if (clips[0].w <= 1e-5 || clips[1].w <= 1e-5 || clips[2].w <= 1e-5) {
        return clipped_out();
    }

    var current_slot = tri[0];
    if (corner == 1u) {
        current_slot = tri[1];
    } else if (corner == 2u) {
        current_slot = tri[2];
    }
    let current_clip = clips[corner];
    let ndc = current_clip.xyz / current_clip.w;

    let raw_normal = cross(world1 - world0, world2 - world0);
    let raw_len = length(raw_normal);
    let normal = select(vec3<f32>(0.0, 0.0, 1.0), raw_normal / max(raw_len, 1e-12), raw_len > 1e-12);
    let normal_view = (camera.view * vec4<f32>(normal, 0.0)).xyz;
    let world_current = sha_to_scene((joint * vec4<f32>(points[current_slot], 1.0)).xyz);
    let view_pos = (camera.view * vec4<f32>(world_current, 1.0)).xyz;
    let ortho = camera.shading_mode.y > 0.05;
    let front = select(dot(normal_view, view_pos) < 0.0, normal_view.z > 0.0, ortho);

    let selected = anchor == overlay_params.selected;
    var out: BoneOctaOut;
    out.pos = vec4<f32>(ndc.xy, 0.0, 1.0);
    out.color = select(src.color, src.selected_color, selected);
    out.occluded_color = select(src.dim, src.selected_dim, selected);
    out.depth = ndc.z;
    out.facing = select(0.0, 1.0, front);
    let light_dir = normalize(vec3<f32>(-0.35, 0.55, 0.75));
    let lit = max(dot(normalize(normal_view), light_dir), 0.0);
    out.shade = 0.5 + 0.5 * lit;
    return out;
}

@fragment
fn fs_bone_octa(input: BoneOctaOut) -> @location(0) vec4<f32> {
    if (input.facing < 0.5) {
        discard;
    }
    let dims = vec2<i32>(textureDimensions(overlay_depth));
    let pixel = vec2<i32>(input.pos.xy);
    if (any(pixel < vec2<i32>(0)) || any(pixel >= dims)) {
        discard;
    }
    let scene_depth = textureLoad(overlay_depth, pixel, 0).r;
    let occluded = input.depth > scene_depth + 0.002;
    let base = select(input.color, input.occluded_color, occluded);
    return vec4<f32>(base.rgb * input.shade, base.a);
}
