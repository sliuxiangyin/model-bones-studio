// Character preview shader with GPU linear-blend skinning (P1-3).
//
// Weights were computed in SHA character space (right-handed, +Z up, -Y
// forward). The GLB scene is Y-up, so positions/normals are converted to
// SHA space before skinning and back afterwards; joint matrices are also
// SHA-space. At rest pose every joint matrix is identity, which reproduces
// the un-skinned render exactly.

struct CameraUniform {
    view_projection: mat4x4<f32>,
    // x = ShadingMode discriminant (0 standard, 1 material preview, 2 flat).
    shading_mode: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: CameraUniform;

struct JointsUniform {
    matrices: array<mat4x4<f32>, 128>,
};
@group(1) @binding(0) var<uniform> joints: JointsUniform;

// Base-color textures decoded from the GLB and stacked by image index.
@group(2) @binding(0) var base_color_textures: texture_2d_array<f32>;
@group(2) @binding(1) var base_color_sampler: sampler;

const NO_TEXTURE_LAYER: u32 = 0xffffffffu;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) uv: vec2<f32>,
    // Index into base_color_textures, or NO_TEXTURE_LAYER for untextured parts.
    @location(4) tex_layer: u32,
    // Whole-skeleton bone indices (0..25); non-skinned meshes point every
    // index at the root joint and use weight (1, 0, 0, 0).
    @location(5) joint_indices: vec4<u32>,
    @location(6) joint_weights: vec4<f32>,
    // Stable component id from the GLB node; written flat to the part-id
    // attachment so a screen click can identify the component under it.
    @location(7) part_id: u32,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) @interpolate(flat) tex_layer: u32,
    @location(4) @interpolate(flat) part_id: u32,
};

// Two render targets: visible colour and a component-id mask (R32Uint).
struct FragmentOutput {
    @location(0) color: vec4<f32>,
    @location(1) part_id: u32,
};

// GLB scene (X right, Y up, Z forward) -> SHA character (X right, Y back, Z up).
fn scene_to_sha(point: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(point.x, -point.z, point.y);
}

// SHA character -> GLB scene.
fn sha_to_scene(point: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(point.x, point.z, -point.y);
}

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    let sha_position = scene_to_sha(input.position);
    let sha_normal = scene_to_sha(input.normal);

    let j0 = joints.matrices[input.joint_indices.x];
    let j1 = joints.matrices[input.joint_indices.y];
    let j2 = joints.matrices[input.joint_indices.z];
    let j3 = joints.matrices[input.joint_indices.w];
    let w = input.joint_weights;

    let position4 = vec4<f32>(sha_position, 1.0);
    let skinned = w.x * (j0 * position4)
        + w.y * (j1 * position4)
        + w.z * (j2 * position4)
        + w.w * (j3 * position4);

    let normal4 = vec4<f32>(sha_normal, 0.0);
    let skinned_normal = w.x * (j0 * normal4).xyz
        + w.y * (j1 * normal4).xyz
        + w.z * (j2 * normal4).xyz
        + w.w * (j3 * normal4).xyz;

    let scene_position = sha_to_scene(skinned.xyz);
    let scene_normal = sha_to_scene(normalize(skinned_normal + vec3<f32>(1e-9)));

    var output: VertexOutput;
    output.clip_position = camera.view_projection * vec4<f32>(scene_position, 1.0);
    output.color = input.color;
    output.normal = scene_normal;
    output.uv = input.uv;
    output.tex_layer = input.tex_layer;
    output.part_id = input.part_id;
    return output;
}

// The base-color texture array is Rgba8UnormSrgb, so sampling already returns
// linear values; shading is done in linear space. The output target is plain
// Rgba8Unorm and the readback bytes are handed to GPUI as display (sRGB) bytes,
// so encode back to sRGB before writing or the model renders noticeably dark.
fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let v = max(c, vec3<f32>(0.0));
    let low = v * 12.92;
    let high = 1.055 * pow(v, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, v <= vec3<f32>(0.0031308));
}

@fragment
fn fs_main(input: VertexOutput) -> FragmentOutput {
    // Textured parts use the decoded glTF base-color map (sRGB texture is
    // linearized automatically); untextured parts fall back to vertex color.
    var base = input.color.rgb;
    if (input.tex_layer != NO_TEXTURE_LAYER) {
        let sampled = textureSample(base_color_textures, base_color_sampler, input.uv, i32(input.tex_layer));
        base = input.color.rgb * sampled.rgb;
    }
    let n = normalize(input.normal);
    let mode = u32(camera.shading_mode.x + 0.5);
    var lit: vec3<f32>;
    if (mode == 2u) {
        lit = base;
    } else if (mode == 1u) {
        let key = normalize(vec3<f32>(0.35, 0.8, 0.45));
        let fill = normalize(vec3<f32>(0.2, 0.35, -0.9));
        let diffuse = max(clamp(dot(n, key), 0.0, 1.0), clamp(dot(n, fill), 0.0, 1.0) * 0.85);
        let ambient = 0.82;
        lit = base * (ambient + (1.0 - ambient) * diffuse);
    } else {
        let light = normalize(vec3<f32>(0.35, 0.8, 0.45));
        let lambert = clamp(dot(n, light), 0.0, 1.0);
        let ambient = 0.55;
        lit = base * (ambient + (1.0 - ambient) * lambert);
    }
    var output: FragmentOutput;
    output.color = vec4<f32>(linear_to_srgb(lit), input.color.a);
    output.part_id = input.part_id;
    return output;
}
