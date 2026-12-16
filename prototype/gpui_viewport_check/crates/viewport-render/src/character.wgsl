// Character preview shader with GPU linear-blend skinning (P1-3).
//
// Weights were computed in SHA character space (right-handed, +Z up, -Y
// forward). The GLB scene is Y-up, so positions/normals are converted to
// SHA space before skinning and back afterwards; joint matrices are also
// SHA-space. At rest pose every joint matrix is identity, which reproduces
// the un-skinned render exactly.

struct CameraUniform {
    view_projection: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> camera: CameraUniform;

struct JointsUniform {
    matrices: array<mat4x4<f32>, 60>,
};
@group(1) @binding(0) var<uniform> joints: JointsUniform;

// Base-color textures decoded from the GLB and stacked by image index.
@group(2) @binding(0) var base_color_textures: texture_2d_array<f32>;
@group(2) @binding(1) var base_color_sampler: sampler;

// P2-5 S5: ARKit BlendShape deltas as a CSR table over the whole vertex
// buffer. `offsets[i]..offsets[i+1]` is vertex i's slice of `entries`;
// vertices outside the head shell get an empty slice, so the loop below runs
// zero times and adds nothing -- no "is this a shell vertex" branch needed.
@group(3) @binding(0) var<storage, read> morph_offsets: array<u32>;
@group(3) @binding(1) var<storage, read> morph_entries: array<vec4<f32>>;

struct MorphWeights {
    // One weight per shape, indexed by the `w` component of an entry.
    weights: array<vec4<f32>, 16>,
};
@group(3) @binding(2) var<uniform> morph: MorphWeights;

// Sum of this vertex's active shape deltas. `weight` reads `morph.weights`
// as a flat 64-slot array (16 x vec4), matching MORPH_WEIGHT_SLOTS.
fn morph_weight(shape: f32) -> f32 {
    let slot = u32(shape);
    return morph.weights[slot / 4u][slot % 4u];
}

fn morph_delta(vertex: u32) -> vec3<f32> {
    let begin = morph_offsets[vertex];
    let end = morph_offsets[vertex + 1u];
    var delta = vec3<f32>(0.0);
    for (var i = begin; i < end; i = i + 1u) {
        let entry = morph_entries[i];
        delta += entry.xyz * morph_weight(entry.w);
    }
    return delta;
}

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
fn vs_main(input: VertexInput, @builtin(vertex_index) vertex: u32) -> VertexOutput {
    // Morph targets are authored in the bind pose, so they must be applied to
    // the rest position **before** LBS. Applying them after skinning would
    // rotate each delta along with its bone, transforming it twice.
    let sha_position = scene_to_sha(input.position) + morph_delta(vertex);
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

fn shade(input: VertexOutput) -> vec4<f32> {
    // Textured parts use the decoded glTF base-color map (sRGB texture is
    // linearized automatically); untextured parts fall back to vertex color.
    var base = input.color.rgb;
    if (input.tex_layer != NO_TEXTURE_LAYER) {
        let sampled = textureSample(base_color_textures, base_color_sampler, input.uv, i32(input.tex_layer));
        base = input.color.rgb * sampled.rgb;
    }
    // Simple hemispheric shading keeps the preview readable.
    let light = normalize(vec3<f32>(0.35, 0.8, 0.45));
    let lambert = clamp(dot(normalize(input.normal), light), 0.0, 1.0);
    let ambient = 0.55;
    let shade = ambient + (1.0 - ambient) * lambert;
    return vec4<f32>(linear_to_srgb(base * shade), input.color.a);
}

@fragment
fn fs_main(input: VertexOutput) -> FragmentOutput {
    var output: FragmentOutput;
    output.color = shade(input);
    output.part_id = input.part_id;
    return output;
}

// P3 MSAA path: colour and part-id are painted in separate passes because a
// render pass needs one sample count for all its attachments, and an integer
// R32Uint mask cannot share the 4x colour/depth resolve. Both entries reuse
// the exact same shading as the untouched headless `fs_main` path.
@fragment
fn fs_msaa_color(input: VertexOutput) -> @location(0) vec4<f32> {
    return shade(input);
}

@fragment
fn fs_msaa_part(input: VertexOutput) -> @location(0) u32 {
    return input.part_id;
}
