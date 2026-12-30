// Character preview shader with GPU linear-blend skinning (P1-3).
//
// Weights were computed in SHA character space (right-handed, +Z up, -Y
// forward). The GLB scene is Y-up, so positions/normals are converted to
// SHA space before skinning and back afterwards; joint matrices are also
// SHA-space. At rest pose every joint matrix is identity, which reproduces
// the un-skinned render exactly.

struct CameraUniform {
    view_projection: mat4x4<f32>,
    // x = ShadingMode discriminant (0 standard, 1 material preview, 2 flat,
    // 3 solid).
    shading_mode: vec4<f32>,
    // World-to-view matrix: the studio light rig is defined relative to the
    // viewer, the way Blender's studio HDRI follows the camera.
    view: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> camera: CameraUniform;

struct JointsUniform {
    matrices: array<mat4x4<f32>, 128>,
    rotations: array<vec4<f32>, 128>,
};
@group(1) @binding(0) var<uniform> joints: JointsUniform;
// GPU vertex -> offset, then count and pairs of joint index and f32 weight bits.
@group(1) @binding(2) var<storage, read> full_skin: array<u32>;

// Base-color textures decoded from the GLB and stacked by image index.
@group(2) @binding(0) var base_color_textures: texture_2d_array<f32>;
@group(2) @binding(1) var base_color_sampler: sampler;
// Baked-light estimate per layer (local / reference). Dividing the sampled
// colour by it cancels the shadowing an exporter baked into the map.
@group(2) @binding(2) var baked_light: texture_2d_array<f32>;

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

// Loader has already converted palette slots to whole-skeleton indices.
struct WeightHeat {
    selected: u32,
    mode: u32,
    hidden: u32,
    flash: u32,
    body: array<u32>,
};
@group(3) @binding(3) var<storage, read> weight_heat: WeightHeat;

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
    @location(8) alpha_cutoff: f32,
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
    @location(7) bary: vec3<f32>,
    // XYZ are dominant joints. W is a per-primitive material key.
    @location(8) @interpolate(flat) dominant: vec4<u32>,
    // Barycentric debug mode reuses location 7 instead of exceeding downlevel limits.
    @location(9) @interpolate(flat) body: u32,
    // Pack flat scalars to stay within WebGPU's 15 inter-stage locations.
    @location(10) @interpolate(flat) stretch_cutoff: vec2<f32>,
    @location(11) region: vec2<f32>,
    @location(12) trunk: vec3<f32>,
    @location(13) arms: vec3<f32>,
    @location(14) legs: vec3<f32>,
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

struct PosedVertex {
    position: vec3<f32>,
    normal: vec3<f32>,
    lid: vec3<f32>,
};

// Point-centred DQS. See backend/volume.rs for the matching CPU calculation.
fn preserve_volume(input: VertexInput, row: u32, p: vec3<f32>, n: vec3<f32>, lid: vec3<f32>) -> PosedVertex {
    var real = vec4<f32>(0.0);
    var dual = vec4<f32>(0.0);
    var count = 4u;
    if (row != 0u) { count = full_skin[row]; }
    for (var i = 0u; i < count; i++) {
        var joint: u32;
        var w: f32;
        if (row != 0u) {
            let offset = row + 1u + 2u * i;
            joint = full_skin[offset];
            w = bitcast<f32>(full_skin[offset + 1u]);
        } else {
            joint = input.joint_indices[i];
            w = input.joint_weights[i];
        }
        if (w <= 0.0 || joint >= 128u) { continue; }
        let q = joints.rotations[joint];
        let point = (joints.matrices[joint] * vec4(p, 1.0)).xyz;
        let scale = select(w, -w, dot(real, q) < 0.0);
        real += scale * q;
        dual += scale * vec4(point * q.w + cross(point, q.xyz), -dot(point, q.xyz));
    }
    let norm2 = dot(real, real);
    if (norm2 < 1e-12) { return PosedVertex(p, n, lid); }
    let pos = (real.w * dual.xyz - dual.w * real.xyz + cross(real.xyz, dual.xyz)) / norm2;
    let normal = n + (2.0 / norm2) * cross(real.xyz, cross(real.xyz, n) + real.w * n);
    return PosedVertex(pos, normal, lid);
}

fn pose_vertex(input: VertexInput, vertex: u32) -> PosedVertex {
    // Morph targets are authored in the bind pose, so they must be applied to
    // the rest position **before** LBS. Applying them after skinning would
    // rotate each delta along with its bone, transforming it twice.
    let preview = select(0.0, -input.color.a - 2.0, input.color.a <= -2.0 && input.color.a >= -3.0);
    let delta = morph_delta(vertex, preview);
    let sha_position = scene_to_sha(input.position) + delta.position;
    let sha_normal = scene_to_sha(input.normal) + delta.normal;

    let row = full_skin[vertex];
    if (dot(joints.rotations[0], joints.rotations[0]) > 0.5) {
        return preserve_volume(input, row, sha_position, sha_normal, delta.lid);
    }
    if (row != 0u) {
        var p = vec3<f32>(0.0);
        var n = vec3<f32>(0.0);
        for (var i = 0u; i < full_skin[row]; i++) {
            let offset = row + 1u + i * 2u;
            let matrix = joints.matrices[full_skin[offset]];
            let weight = bitcast<f32>(full_skin[offset + 1u]);
            p += weight * (matrix * vec4(sha_position, 1.0)).xyz;
            n += weight * (matrix * vec4(sha_normal, 0.0)).xyz;
        }
        return PosedVertex(p, n, delta.lid);
    }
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

    return PosedVertex(skinned.xyz, skinned_normal, delta.lid);
}

fn project_vertex(input: VertexInput, posed: PosedVertex, vertex: u32) -> VertexOutput {
    let scene_position = sha_to_scene(posed.position);
    let scene_normal = sha_to_scene(normalize(posed.normal + vec3<f32>(1e-9)));

    var output: VertexOutput;
    output.clip_position = camera.view_projection * vec4<f32>(scene_position, 1.0);
    if (input.color.a == -4.0) { output.clip_position = vec4<f32>(2.0, 2.0, 2.0, 1.0); }
    // The temporary sculpt slice tags editable vertices via a negative alpha.
    output.color = vec4<f32>(input.color.rgb, select(input.color.a, 1.0, input.color.a < 0.0));
    output.normal = scene_normal;
    if (camera.shading_mode.x == 1.0) {
        output.bary = (camera.view * vec4(scene_position,1.0)).xyz;
        output.dominant.w = textureLoad(material_ids, vec2<i32>(i32(vertex % 2048u), i32(vertex / 2048u)), 0).x;
    }
    output.uv = input.uv;
    output.lid = vec4(0.0);
    if (posed.lid.x > 0.0 && input.tex_layer != NO_TEXTURE_LAYER) {
        let reference = textureSampleLevel(base_color_textures, base_color_sampler, posed.lid.yz, i32(input.tex_layer), 0.0);
        output.lid = vec4(reference.rgb * posed.lid.x, posed.lid.x);
    }
    output.tex_layer = input.tex_layer;
    output.stretch_cutoff.y = input.alpha_cutoff;
    output.part_id = input.part_id;
    let label = weight_heat.body[vertex];
    output.body = label & 1u;
    let region_bit = label >> 1u;
    // BodyRegion::ROWS: head/torso/pelvis, L/R arms, L/R legs. Interpolate
    // membership, not RGB, so triangle boundaries have no invented colors.
    let parts = vec3(region_bit);
    output.trunk = select(vec3(0.0), vec3(1.0), (parts & vec3(1u,2u,4u)) != vec3(0u));
    output.arms = select(vec3(0.0), vec3(1.0), (parts & vec3(72u,144u,288u)) != vec3(0u));
    output.legs = select(vec3(0.0), vec3(1.0), (parts & vec3(4608u,9216u,18432u)) != vec3(0u));
    output.region = select(vec2(0.0), vec2(1.0),
        (vec2(region_bit) & vec2(weight_heat.hidden, weight_heat.flash)) != vec2(0u));
    var heat = 0.0;
    if (output.body != 0u && weight_heat.mode <= 1u) {
        let w = input.joint_weights;
        let sel = weight_heat.selected;
        if (input.joint_indices.x == sel) { heat += w.x; }
        if (input.joint_indices.y == sel) { heat += w.y; }
        if (input.joint_indices.z == sel) { heat += w.z; }
        if (input.joint_indices.w == sel) { heat += w.w; }
        let row = full_skin[vertex];
        if (row != 0u) {
            heat = 0.0;
            for (var i = 0u; i < full_skin[row]; i++) {
                let offset = row + 1u + i * 2u;
                if (full_skin[offset] == sel) { heat += bitcast<f32>(full_skin[offset + 1u]); }
            }
        }
    }
    output.heat_weight = clamp(heat, 0.0, 1.0);
    return output;
}

@vertex
fn vs_main(input: VertexInput, @builtin(vertex_index) vertex: u32) -> VertexOutput {
    return project_vertex(input, pose_vertex(input, vertex), vertex);
}

// Packed loader::Vertex (92 bytes). Scalar arrays avoid vec3's 16-byte alignment.
struct PackedVertex {
    p: array<f32, 3>, n: array<f32, 3>, c: array<f32, 4>, uv: array<f32, 2>,
    layer: u32, j: array<u32, 4>, w: array<f32, 4>, part: u32, cutoff: f32,
};
@group(1) @binding(1) var<storage, read> mesh: array<PackedVertex>;

fn fetch_vertex(id: u32) -> VertexInput {
    let v = mesh[id];
    return VertexInput(vec3(v.p[0], v.p[1], v.p[2]), vec3(v.n[0], v.n[1], v.n[2]),
        vec4(v.c[0], v.c[1], v.c[2], v.c[3]), vec2(v.uv[0], v.uv[1]), v.layer,
        vec4(v.j[0], v.j[1], v.j[2], v.j[3]), vec4(v.w[0], v.w[1], v.w[2], v.w[3]), v.part, v.cutoff);
}

fn dominant_joint(v: VertexInput) -> u32 {
    var best = 0u;
    var peak = 0.0;
    for (var i = 0u; i < 4u; i++) {
        let matches = v.joint_indices == vec4(v.joint_indices[i]);
        let w = select(vec4(0.0), v.joint_weights, matches);
        let total = w.x + w.y + w.z + w.w;
        if (total > peak) { best = i; peak = total; }
    }
    return v.joint_indices[best];
}

fn edge_ratio_sq(rest: vec3<f32>, posed: vec3<f32>) -> f32 {
    return dot(posed, posed) / dot(rest, rest);
}

// One instance per visible triangle. Every corner computes the same maximum,
// independent of neighbours sharing the original vertex or the camera angle.
@vertex
fn vs_triangle(@location(0) ids: vec3<u32>, @builtin(vertex_index) corner: u32) -> VertexOutput {
    let v = fetch_vertex(ids[corner]);
    let posed = pose_vertex(v, ids[corner]);
    var out = project_vertex(v, posed, ids[corner]);
    if (out.body == 0u && weight_heat.mode != 5u) { return out; }
    let a = fetch_vertex(ids.x);
    let b = fetch_vertex(ids.y);
    let c = fetch_vertex(ids.z);
    if (weight_heat.mode == 2u) {
        out.bary = vec3(0.0);
        out.bary[corner] = 1.0;
        out.dominant = vec4(dominant_joint(a), dominant_joint(b), dominant_joint(c), out.dominant.w);
    } else {
        let ab = b.position - a.position;
        let ac = c.position - a.position;
        let area = cross(ab, ac);
        out.stretch_cutoff.x = -1.0;
        if (dot(area, area) > 0.0) {
            let x = pose_vertex(a, ids.x).position;
            let y = pose_vertex(b, ids.y).position;
            let z = pose_vertex(c, ids.z).position;
            let max_sq = max(edge_ratio_sq(ab, y-x), max(edge_ratio_sq(ac, z-x), edge_ratio_sq(c.position-b.position, z-y)));
            out.stretch_cutoff.x = max_sq;
            if (weight_heat.mode == 5u) {
                let rest = vec3(length(ab),length(ac),distance(b.position,c.position));
                let ratio = vec3(distance(x,y),distance(x,z),distance(y,z))/max(rest,vec3(1e-12));
                let surface = length(cross(y-x,z-x))/length(area);
                let stress = any(ratio >= vec3(2.0)) || any(ratio <= vec3(0.5)) || surface >= 3.0 || surface <= 1.0/3.0;
                out.stretch_cutoff.x = select(0.0,1.0,stress && all(rest > vec3(1e-6)) && length(area)>1e-10);
            }
        }
    }
    return out;
}

fn weight_ramp(t: f32) -> vec3<f32> {
    let x = clamp(t, 0.0, 1.0) * 4.0;
    return clamp(vec3(x - 2.0, 2.0 - abs(x - 2.0), 2.0 - x), vec3(0.0), vec3(1.0));
}

fn joint_color(id: u32) -> vec3<f32> {
    let hue = fract(f32(id) * 0.618034);
    let rgb = abs(fract(hue + vec3(0.0, 0.666667, 0.333333)) * 6.0 - 3.0);
    return 0.18 + 0.78 * clamp(rgb - 1.0, vec3(0.0), vec3(1.0));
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

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let v = max(c, vec3<f32>(0.0));
    let low = v / 12.92;
    let high = pow((v + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, v <= vec3<f32>(0.04045));
}

// Blender-style studio rig, defined relative to the viewer.
//
// The key, fill and rim follow the camera, so the model reads from every
// orbit angle the way it does in Blender's Material Preview (an HDRI studio
// light). The ambient term is a sky above and a darker ground below.
fn studio_light(n_view: vec3<f32>) -> f32 {
    let key = normalize(vec3<f32>(-0.45, 0.55, 0.70));
    let fill = normalize(vec3<f32>(0.60, -0.20, 0.55));
    let rim_dir = normalize(vec3<f32>(0.05, 0.30, -0.95));
    let key_l = clamp(dot(n_view, key), 0.0, 1.0);
    let fill_l = clamp(dot(n_view, fill), 0.0, 1.0);
    let rim_l = clamp(dot(n_view, rim_dir), 0.0, 1.0);
    // The silhouette gets a rim so the model separates from the background.
    let fresnel = pow(1.0 - clamp(n_view.z, 0.0, 1.0), 3.0);
    let sky = 0.5 + 0.5 * n_view.y;
    let ambient = 0.30 + 0.14 * sky;
    return ambient + 0.52 * key_l + 0.18 * fill_l + 0.30 * rim_l * fresnel;
}

// Use identical coverage in the colour, depth and integer picking passes.
@group(2) @binding(3) var material_ids: texture_2d<u32>;
@group(2) @binding(4) var surface_maps: texture_2d_array<f32>;
@group(2) @binding(5) var forest: texture_2d_array<f32>;
@group(2) @binding(6) var agx_display: texture_3d<f32>;

fn environment_uv(d: vec3<f32>) -> vec2<f32> {
    let u = atan2(d.z, d.x) * 0.15915494 + 0.5;
    let v = asin(clamp(d.y,-1.0,1.0)) * 0.31830989 + 0.5;
    return vec2(u, clamp(v,0.0078125,0.9921875));
}

// GGX split-sum IBL. Layers 0..5 are prefiltered at roughness steps of 0.2.
fn preview_color(input: VertexOutput, base: vec3<f32>, geometric: vec3<f32>) -> vec3<f32> {
    let key = input.dominant.w;
    let map = textureSampleLevel(surface_maps,base_color_sampler,input.uv,i32(key & 65535u),0.0);
    let rough = max(0.045,map.z * f32((key >> 16u) & 255u) / 255.0);
    let metal = map.w * f32(key >> 24u) / 255.0;
    var n = normalize((camera.view * vec4(geometric,0.0)).xyz);
    let p = input.bary;
    let dx = dpdx(p); let dy = dpdy(p);
    let du = dpdx(input.uv); let dv = dpdy(input.uv);
    let det = du.x * dv.y - dv.x * du.y;
    let t0 = (dx*dv.y - dy*du.y) * sign(det);
    let tangent = t0 - n * dot(t0,n);
    if (abs(det)>1e-14 && dot(tangent,tangent)>1e-24) {
        let t = normalize(tangent);
        let b = cross(n,t) * sign(dot(cross(n,t), (dy*du.x-dx*dv.x)*sign(det)));
        // glTF V points down the image. Tangent +Y follows increasing V.
        let xy = (map.xy*255.0-128.0)/127.0;
        n = normalize(t*xy.x + b*xy.y + n*sqrt(max(0.0001,1.0-dot(xy,xy))));
    }
    let view = select(normalize(-p),vec3(0.,0.,1.),camera.view_projection[3].w == 1.0 && camera.view_projection[2].w == 0.0);
    n = faceForward(n,-view,n);
    let nv = clamp(dot(n,view),0.,1.);
    let diffuse = textureSampleLevel(forest,base_color_sampler,environment_uv(n),6,0.0).rgb;
    let uv = environment_uv(reflect(-view,n));
    let lod = rough*5.0;
    let spec = mix(textureSampleLevel(forest,base_color_sampler,uv,i32(lod),0.).rgb,
                   textureSampleLevel(forest,base_color_sampler,uv,min(i32(lod)+1,5),0.).rgb,fract(lod));
    let f0 = mix(vec3(0.04),base,metal);
    // Analytic environment BRDF approximation (Karis).
    let r = rough*vec4(-1.,-0.0275,-0.572,0.022)+vec4(1.,0.0425,1.04,-0.04);
    let ab = vec2(-1.04,1.04)*(min(r.x*r.x,exp2(-9.28*nv))*r.x+r.y)+r.zw;
    let linear = diffuse*base*(1.0-metal)*(1.0-f0)+spec*max(f0*ab.x+ab.y,vec3(0.));
    let coord = clamp(log2(1.0+1024.0*linear)/16.0,vec3(0.),vec3(1.));
    return textureSampleLevel(agx_display,base_color_sampler,(coord*32.0+0.5)/33.0,0.).rgb;
}

fn material_sample(input: VertexOutput, coverage: bool) -> vec4<f32> {
    let mode = u32(camera.shading_mode.x + 0.5);
    var texel = vec4<f32>(1.0);
    if (input.tex_layer != NO_TEXTURE_LAYER && mode != 3u) {
        texel = textureSample(base_color_textures, base_color_sampler, input.uv, i32(input.tex_layer));
    }
    let cutoff = input.stretch_cutoff.y;
    if (mode != 3u && cutoff >= -1.0) {
        let alpha = texel.a * input.color.a;
        if (cutoff >= 0.0) {
            if (alpha < cutoff) { discard; }
        } else if (!coverage || mode != 1u) {
            // Screen-door transparency for overlapping, unsorted BLEND cards.
            let pixel = floor(input.clip_position.xy);
            let phase = fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715)) + input.clip_position.z * 131.0);
            if (alpha <= fract(52.9829189 * phase)) { discard; }
        }
    }
    return texel;
}

fn shade(input: VertexOutput, coverage: bool) -> vec4<f32> {
    let sampled = material_sample(input,coverage);
    // Textured parts use the decoded glTF base-color map (sRGB texture is
    // linearized automatically); untextured parts fall back to vertex color.
    let mode = u32(camera.shading_mode.x + 0.5);
    var base = input.color.rgb;
    // Solid mode drops the texture and shows the material colour only, the
    // way Blender's solid mode does.
    if (input.tex_layer != NO_TEXTURE_LAYER && mode != 3u) {
        var albedo = sampled.rgb;
        // Preserve the authored albedo. A dark iris or pigment cannot be
        // distinguished from a baked shadow using texture luminance alone.
        if (mode == 1u && camera.shading_mode.z > 0.5) {
            let light = textureSampleLevel(baked_light,base_color_sampler,input.uv,i32(input.tex_layer),0.).rgb;
            albedo = srgb_to_linear(min(vec3(1.),linear_to_srgb(albedo)/max(light,vec3(0.02))));
        }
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
    var lit: vec3<f32>;
    if (mode == 2u) {
        // Flat: material colour only, no lighting at all.
        lit = base;
    } else if (mode == 1u || mode == 3u) {
        // Material preview / solid: the studio rig, in view space so it
        // follows the camera.
        let n_view = normalize((camera.view * vec4<f32>(n, 0.0)).xyz);
        lit = base * studio_light(n_view);
    } else {
        // Standard: original hemispheric shading, byte-identical baseline.
        let light = normalize(vec3<f32>(0.35, 0.8, 0.45));
        let lambert = clamp(dot(n, light), 0.0, 1.0);
        let ambient = 0.55;
        lit = base * (ambient + (1.0 - ambient) * lambert);
    }
    var output_color = linear_to_srgb(lit);
    if (mode == 1u && weight_heat.mode != 2u) { output_color = preview_color(input,base,n); }
    // Weight heat: single-hue depth ramp (cyan -> deep blue), composited in
    // display space as a data overlay. Zero weight leaves the material intact;
    // higher weight pushes toward the saturated end of the ramp.
    if (input.body != 0u && weight_heat.mode == 1u) {
        output_color = weight_ramp(input.heat_weight);
    } else if (input.body != 0u && weight_heat.mode == 2u) {
        // Nearest corner in barycentric coordinates keeps boundaries discrete.
        let b = input.bary;
        let i = select(select(0u, 1u, b.y > b.x), 2u, b.z > max(b.x, b.y));
        output_color = joint_color(input.dominant[i]);
    } else if (weight_heat.mode == 5u && input.stretch_cutoff.x > 0.5) {
        // Diagnostic data overlay for faces exceeding validator thresholds.
        output_color = vec3(1.0, 0.04, 0.01);
    } else if (input.body != 0u && weight_heat.mode == 3u && input.stretch_cutoff.x >= 0.0) {
        let r = sqrt(input.stretch_cutoff.x);
        output_color = mix(vec3(0.10, 0.43, 0.62), vec3(1.0, 0.86, 0.12), clamp((r-1.0)*2.0, 0.0, 1.0));
        if (input.stretch_cutoff.x > 2.25) { output_color = vec3(1.0, 0.0, 0.0); }
    } else if (weight_heat.mode == 0u && input.heat_weight > 0.0) {
        let t = clamp(input.heat_weight, 0.0, 1.0);
        let heat = mix(vec3<f32>(0.35, 0.85, 1.0), vec3<f32>(0.05, 0.20, 0.90), t);
        output_color = mix(output_color, heat, 0.25 + 0.65 * t);
    }
    // Interpolate across boundary triangles. Match the separate MSAA pick pass.
    if (input.region.x >= 0.5) { discard; }
    // Temporary viewport data overlay, independent of the UI palette.
    if ((weight_heat.hidden & 0x80000000u) != 0u && input.body != 0u) {
        // Viewport data palette (sRGB), independent of material and light preset.
        let palette = array<vec3<f32>, 9>(
            vec3(1.0,0.74,0.32), vec3(0.18,0.61,0.88), vec3(0.66,0.42,0.88),
            vec3(0.94,0.38,0.36), vec3(0.16,0.78,0.65), vec3(0.99,0.55,0.16),
            vec3(0.61,0.82,0.28), vec3(0.29,0.40,0.88), vec3(0.97,0.43,0.67));
        let coverage = array<vec3<f32>, 3>(input.trunk, input.arms, input.legs);
        var best = 0.0;
        for (var i = 0u; i < 9u; i++) {
            let amount = coverage[i / 3u][i % 3u];
            if (amount > best) {
                best = amount;
                output_color = palette[i];
            }
        }
    }
    if (input.region.y >= 0.5) {
        output_color = mix(output_color, vec3(0.04, 0.74, 1.0), 0.65);
    }

    let blend = coverage && mode == 1u && input.stretch_cutoff.y == -1.0;
    return vec4<f32>(output_color,select(1.0,clamp(sampled.a*input.color.a,0.,1.),blend));
}

@fragment
fn fs_main(input: VertexOutput) -> FragmentOutput {
    var output: FragmentOutput;
    output.color = shade(input,false);
    output.part_id = input.part_id;
    return output;
}

// P3 MSAA path: colour and part-id are painted in separate passes because a
// render pass needs one sample count for all its attachments, and an integer
// R32Uint mask cannot share the 4x colour/depth resolve. Both entries reuse
// the exact same shading as the untouched headless `fs_main` path.
struct CoveredColor { @location(0) color: vec4<f32>, @builtin(sample_mask) mask: u32 };
@fragment
fn fs_msaa_color(input: VertexOutput) -> CoveredColor {
    let c = shade(input,true);
    var mask = 15u;
    if (c.a < 1.0) {
        // Decorrelate coverage across hair cards so distant layers remain visible.
        let seed = dot(floor(input.clip_position.xy),vec2(0.06711056,0.00583715)) + dot(input.uv,vec2(11.7,31.9));
        let noise = fract(52.9829189*fract(seed));
        let count = u32(4.0*c.a+noise);
        let shift = u32(4.0*fract(seed));
        let bits = (1u<<count)-1u;
        mask = ((bits<<shift)|(bits>>(4u-shift))) & 15u;
    }
    // The resolved intermediate alpha tracks opaque sample fraction. The
    // final pass restores alpha to one after filtering translucent coverage.
    return CoveredColor(vec4(c.rgb,select(0.,1.,c.a >= 1.)),mask);
}

@fragment
fn fs_msaa_part(input: VertexOutput) -> @location(0) u32 {
    if (input.region.x >= 0.5) { discard; }
    _ = material_sample(input,false);
    return input.part_id;
}
