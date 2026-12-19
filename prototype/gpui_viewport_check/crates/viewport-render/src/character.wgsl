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
    // One weight per shape, indexed by the low six bits of the entry id.
    weights: array<vec4<f32>, 16>,
};
@group(3) @binding(2) var<uniform> morph: MorphWeights;

// Weight-heat overlay: when `enabled` is 1 the fragment shader tints each
// vertex by its skin weight for `selected` (whole-skeleton joint index).
// `selected` equals u32::MAX while the mode is off. The weight is read from
// the vertex's own four influences -- no extra buffer, no re-upload on a
// selection change beyond this 8-byte uniform.
struct WeightHeat {
    selected: u32,
    enabled: u32,
};
@group(3) @binding(3) var<uniform> weight_heat: WeightHeat;

// Sum of this vertex's active shape deltas. `weight` reads `morph.weights`
// as a flat 64-slot array (16 x vec4), matching MORPH_WEIGHT_SLOTS.
fn morph_weight(shape: u32) -> f32 {
    let slot = shape % 64u;
    let stage = shape / 64u;
    let w = morph.weights[slot / 4u][slot % 4u];
    if (stage == 0u) { return w; }
    return max(0.0, 1.0 - abs(w * 4.0 - f32(stage)));
}

struct MorphDelta {
    position: vec3<f32>,
    normal: vec3<f32>,
    lid: vec3<f32>,
};

// Keep in sync with MORPH_NORMAL_OFFSET. Both channels share the same stages.
const NORMAL_OFFSET: u32 = 256u;
fn morph_delta(vertex: u32, preview: f32) -> MorphDelta {
    let begin = morph_offsets[vertex];
    let end = morph_offsets[vertex + 1u];
    var delta: MorphDelta;
    for (var i = begin; i < end; i = i + 1u) {
        let entry = morph_entries[i];
        let id = u32(entry.w);
        let change = entry.xyz * morph_weight(id % NORMAL_OFFSET);
        if (id >= 2u * NORMAL_OFFSET) {
            let strength = max(change.x, entry.x * preview);
            if (strength > delta.lid.x) { delta.lid = vec3(strength, entry.yz); }
        } else if (id >= NORMAL_OFFSET) {
            delta.normal += change;
        } else {
            delta.position += change;
        }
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
    // Per-vertex skin weight for the selected bone, smoothed across the
    // triangle so the heat tint reads as a gradient. Zero for unweighted or
    // control-bone vertices (control bones are never in the influence list).
    @location(5) heat_weight: f32,
    @location(6) lid: vec4<f32>,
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
    let preview = select(0.0, -input.color.a - 2.0, input.color.a <= -2.0 && input.color.a >= -3.0);
    let delta = morph_delta(vertex, preview);
    let sha_position = scene_to_sha(input.position) + delta.position;
    let sha_normal = scene_to_sha(input.normal) + delta.normal;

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
    if (input.color.a == -4.0) { output.clip_position = vec4<f32>(2.0, 2.0, 2.0, 1.0); }
    // The temporary sculpt slice tags editable vertices via a negative alpha.
    output.color = vec4<f32>(input.color.rgb, select(input.color.a, 1.0, input.color.a < 0.0));
    output.normal = scene_normal;
    output.uv = input.uv;
    output.lid = vec4(0.0);
    if (delta.lid.x > 0.0 && input.tex_layer != NO_TEXTURE_LAYER) {
        let reference = textureSampleLevel(base_color_textures, base_color_sampler, delta.lid.yz, i32(input.tex_layer), 0.0);
        output.lid = vec4(reference.rgb * delta.lid.x, delta.lid.x);
    }
    output.tex_layer = input.tex_layer;
    output.part_id = input.part_id;
    // Look up this vertex's influence for the selected bone. Non-skinned
    // meshes point every index at root; root is a control bone and is never
    // selected for heat (the UI guards it), so they stay untinted.
    var heat = 0.0;
    if (weight_heat.enabled == 1u) {
        let sel = weight_heat.selected;
        if (input.joint_indices.x == sel) { heat += w.x; }
        if (input.joint_indices.y == sel) { heat += w.y; }
        if (input.joint_indices.z == sel) { heat += w.z; }
        if (input.joint_indices.w == sel) { heat += w.w; }
    }
    output.heat_weight = clamp(heat, 0.0, 1.0);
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
        var albedo = sampled.rgb;
        // Compare against the nearby skin in the same material. Sampling an
        // interior UV per vertex avoids filtering across unrelated atlas islands.
        if (input.lid.w > 0.01) {
            let skin = input.lid.rgb / input.lid.w;
            let luma = vec3(0.2126, 0.7152, 0.0722);
            let contrast = dot(skin-albedo, luma) / max(0.001, dot(skin,luma));
            let seam = smoothstep(0.008,0.08,contrast);
            albedo = mix(albedo, skin, seam * smoothstep(0.03,0.86,input.lid.w));
        }
        base = input.color.rgb * albedo;
    }
    let n = normalize(input.normal);
    let mode = u32(camera.shading_mode.x + 0.5);
    var lit: vec3<f32>;
    if (mode == 2u) {
        // Flat: material colour only, no lighting at all.
        lit = base;
    } else if (mode == 1u) {
        // Material preview: bright ambient floor + a soft key and a front
        // fill. The character faces -Z, so the fill points there to keep the
        // front readable; the two lobes still leave a gentle gradient for
        // depth. No hard shadows, no dead-black faces.
        let key = normalize(vec3<f32>(0.35, 0.8, 0.45));
        let fill = normalize(vec3<f32>(0.2, 0.35, -0.9));
        let key_l = clamp(dot(n, key), 0.0, 1.0);
        let fill_l = clamp(dot(n, fill), 0.0, 1.0);
        let diffuse = max(key_l, fill_l * 0.85);
        let ambient = 0.82;
        lit = base * (ambient + (1.0 - ambient) * diffuse);
    } else {
        // Standard: original hemispheric shading, byte-identical baseline.
        let light = normalize(vec3<f32>(0.35, 0.8, 0.45));
        let lambert = clamp(dot(n, light), 0.0, 1.0);
        let ambient = 0.55;
        lit = base * (ambient + (1.0 - ambient) * lambert);
    }
    var output_color = linear_to_srgb(lit);
    // Weight heat: single-hue depth ramp (cyan -> deep blue), composited in
    // display space as a data overlay. Zero weight leaves the material intact;
    // higher weight pushes toward the saturated end of the ramp.
    if (weight_heat.enabled == 1u && input.heat_weight > 0.0) {
        let t = clamp(input.heat_weight, 0.0, 1.0);
        let heat = mix(vec3<f32>(0.35, 0.85, 1.0), vec3<f32>(0.05, 0.20, 0.90), t);
        output_color = mix(output_color, heat, 0.25 + 0.65 * t);
    }
    // Editable surface overlay in display space.

    return vec4<f32>(output_color, input.color.a);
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
