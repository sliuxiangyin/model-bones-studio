// 数字人舞台渲染着色器：GPU 蒙皮、聚光灯 PCF 阴影、冷色补光、地面与背景。
//
// 颜色空间：主色贴图是 Rgba8UnormSrgb（采样自动转线性），材质因子按线性；
// 着色在线性空间完成，经 ACES 近似色调映射后编码为 sRGB 写入非 sRGB 目标，
// 因此管线的颜色目标格式固定为 Rgba8Unorm 或 Bgra8Unorm。

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    shadow_view_proj: mat4x4<f32>,
    shadow_map_matrix: mat4x4<f32>,
    camera_position: vec4<f32>,
    // xyz 聚光灯位置，w 作用距离
    key_position: vec4<f32>,
    // rgb 聚光灯颜色×强度
    key_color: vec4<f32>,
    // xyz 光轴方向（光→目标），w 内锥余弦
    key_direction_inner: vec4<f32>,
    // x 外锥余弦，y 阴影开关（0/1）
    key_outer_shadow: vec4<f32>,
    // xyz 补光位置，w 作用距离
    fill_position: vec4<f32>,
    // rgb 补光颜色×强度
    fill_color: vec4<f32>,
    // x 环境强度，y 背景亮度，z 地面亮度
    ambient: vec4<f32>,
    // xyz 角色地面根位置，w 身高
    actor: vec4<f32>,
    // x 宽，y 高，z 1/宽，w 1/高
    screen: vec4<f32>,
};

struct SkinPalette {
    matrices: array<mat4x4<f32>, 128>,
};

struct MaterialUniforms {
    base_color: vec4<f32>,
    // x 粗糙度，y 金属度
    pbr: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(0) @binding(1) var<uniform> skin: SkinPalette;
@group(0) @binding(2) var shadow_map: texture_depth_2d;
@group(0) @binding(3) var shadow_sampler: sampler_comparison;

@group(1) @binding(0) var base_color_tex: texture_2d<f32>;
@group(1) @binding(1) var base_color_sampler: sampler;
@group(1) @binding(2) var<uniform> material: MaterialUniforms;

fn joint_matrix(index: f32) -> mat4x4<f32> {
    let i = min(u32(index + 0.5), 127u);
    return skin.matrices[i];
}

fn skinned_position(position: vec3<f32>, joints: vec4<f32>, weights: vec4<f32>) -> vec3<f32> {
    let p = vec4<f32>(position, 1.0);
    var result = vec3<f32>(0.0);
    result += weights.x * (joint_matrix(joints.x) * p).xyz;
    result += weights.y * (joint_matrix(joints.y) * p).xyz;
    result += weights.z * (joint_matrix(joints.z) * p).xyz;
    result += weights.w * (joint_matrix(joints.w) * p).xyz;
    return result;
}

fn skinned_normal(normal: vec3<f32>, joints: vec4<f32>, weights: vec4<f32>) -> vec3<f32> {
    let m0 = joint_matrix(joints.x);
    let m1 = joint_matrix(joints.y);
    let m2 = joint_matrix(joints.z);
    let m3 = joint_matrix(joints.w);
    let n0 = mat3x3<f32>(m0[0].xyz, m0[1].xyz, m0[2].xyz) * normal;
    let n1 = mat3x3<f32>(m1[0].xyz, m1[1].xyz, m1[2].xyz) * normal;
    let n2 = mat3x3<f32>(m2[0].xyz, m2[1].xyz, m2[2].xyz) * normal;
    let n3 = mat3x3<f32>(m3[0].xyz, m3[1].xyz, m3[2].xyz) * normal;
    let result = n0 * weights.x + n1 * weights.y + n2 * weights.z + n3 * weights.w;
    let len = length(result);
    if (len < 1e-6) {
        return vec3<f32>(0.0, 1.0, 0.0);
    }
    return result / len;
}

@vertex
fn vs_shadow(
    @location(0) position: vec3<f32>,
    @location(3) joints: vec4<f32>,
    @location(4) weights: vec4<f32>,
) -> @builtin(position) vec4<f32> {
    let world = skinned_position(position, joints, weights);
    return frame.shadow_view_proj * vec4<f32>(world, 1.0);
}

struct CharacterOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

@vertex
fn vs_character(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) joints: vec4<f32>,
    @location(4) weights: vec4<f32>,
) -> CharacterOut {
    var out: CharacterOut;
    let world = skinned_position(position, joints, weights);
    out.clip = frame.view_proj * vec4<f32>(world, 1.0);
    out.world_pos = world;
    out.world_normal = skinned_normal(normal, joints, weights);
    out.uv = uv;
    return out;
}

fn aces(color: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((color * (a * color + b)) / (color * (c * color + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn linear_to_srgb(color: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    let low = clamped * 12.92;
    let high = 1.055 * pow(clamped, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(high, low, clamped <= vec3<f32>(0.0031308));
}

// 9 点 PCF 聚光灯阴影可见度（1 为全亮）。
fn shadow_visibility(world_pos: vec3<f32>, bias: f32) -> f32 {
    if (frame.key_outer_shadow.y < 0.5) {
        return 1.0;
    }
    let projected = frame.shadow_map_matrix * vec4<f32>(world_pos, 1.0);
    if (projected.w <= 1e-5) {
        return 1.0;
    }
    let inv_w = 1.0 / projected.w;
    let uv = projected.xy * inv_w;
    let depth = projected.z * inv_w;
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || depth <= 0.0 || depth >= 1.0) {
        return 1.0;
    }
    let texel = 1.0 / 1024.0;
    var sum = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let offset = vec2<f32>(f32(x), f32(y)) * texel;
            sum += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + offset, depth - bias);
        }
    }
    return sum / 9.0;
}

fn key_light(
    world_pos: vec3<f32>,
    normal: vec3<f32>,
    view_dir: vec3<f32>,
    albedo: vec3<f32>,
    roughness: f32,
    metallic: f32,
    bias: f32,
) -> vec3<f32> {
    let to_light = frame.key_position.xyz - world_pos;
    let distance = max(length(to_light), 1e-4);
    let l = to_light / distance;
    let axis = normalize(frame.key_direction_inner.xyz);
    let from_light = (world_pos - frame.key_position.xyz) / distance;
    let cos_angle = dot(from_light, axis);
    let cone = smoothstep(frame.key_outer_shadow.x, frame.key_direction_inner.w, cos_angle);
    if (cone <= 0.0) {
        return vec3<f32>(0.0);
    }
    let range = max(frame.key_position.w, 0.1);
    let ratio = distance / range;
    let ratio2 = ratio * ratio;
    let range_falloff = clamp(1.0 - ratio2 * ratio2, 0.0, 1.0);
    let attenuation = range_falloff * (16.0 / (distance * distance + 1.0));
    let visibility = shadow_visibility(world_pos + normal * bias, 0.0016);
    let ndl = max(dot(normal, l), 0.0);
    let half_vec = normalize(l + view_dir);
    let ndh = max(dot(normal, half_vec), 0.0);
    let roughness_clamped = clamp(roughness, 0.04, 1.0);
    let shininess = mix(140.0, 10.0, roughness_clamped);
    let spec_strength = mix(0.42, 0.05, roughness_clamped) * mix(1.0, 0.6, metallic);
    let spec = pow(ndh, shininess) * spec_strength * ndl;
    let diffuse = albedo * (1.0 - metallic * 0.55);
    return frame.key_color.rgb * (diffuse * ndl + vec3<f32>(spec)) * attenuation * cone * visibility;
}

fn fill_light(
    world_pos: vec3<f32>,
    normal: vec3<f32>,
    view_dir: vec3<f32>,
    albedo: vec3<f32>,
    roughness: f32,
    metallic: f32,
) -> vec3<f32> {
    let to_light = frame.fill_position.xyz - world_pos;
    let distance = max(length(to_light), 1e-4);
    let l = to_light / distance;
    let range = max(frame.fill_position.w, 0.1);
    let ratio = distance / range;
    let ratio2 = ratio * ratio;
    let range_falloff = clamp(1.0 - ratio2 * ratio2, 0.0, 1.0);
    let attenuation = range_falloff * (16.0 / (distance * distance + 1.0));
    let ndl = max(dot(normal, l), 0.0);
    let half_vec = normalize(l + view_dir);
    let ndh = max(dot(normal, half_vec), 0.0);
    let roughness_clamped = clamp(roughness, 0.06, 1.0);
    let spec = pow(ndh, mix(90.0, 10.0, roughness_clamped)) * 0.16 * mix(1.0, 0.5, metallic) * ndl;
    let diffuse = albedo * (1.0 - metallic * 0.55);
    return frame.fill_color.rgb * (diffuse * ndl + vec3<f32>(spec)) * attenuation;
}

@fragment
fn fs_character(input: CharacterOut) -> @location(0) vec4<f32> {
    var normal = normalize(input.world_normal);
    let view_dir = normalize(frame.camera_position.xyz - input.world_pos);
    let texel = textureSample(base_color_tex, base_color_sampler, input.uv);
    let albedo = texel.rgb * material.base_color.rgb;
    let roughness = material.pbr.x;
    let metallic = material.pbr.y;
    if (dot(normal, view_dir) < 0.0) {
        normal = -normal;
    }
    var color = albedo * frame.ambient.x * mix(0.55, 1.0, normal.y * 0.5 + 0.5) * vec3<f32>(0.92, 0.96, 1.05);
    color += key_light(input.world_pos, normal, view_dir, albedo, roughness, metallic, 0.004);
    color += fill_light(input.world_pos, normal, view_dir, albedo, roughness, metallic);
    let rim = pow(1.0 - max(dot(normal, view_dir), 0.0), 3.5) * 0.35;
    color += vec3<f32>(0.42, 0.58, 0.95) * rim * (0.35 + 0.65 * frame.ambient.y) * (albedo * 0.65 + vec3<f32>(0.03));
    let mapped = aces(color);
    return vec4<f32>(linear_to_srgb(mapped), 1.0);
}

struct GroundVertexInput {
    @location(0) position: vec3<f32>,
};

struct GroundOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
};

@vertex
fn vs_ground(input: GroundVertexInput) -> GroundOut {
    var out: GroundOut;
    out.world_pos = input.position;
    out.clip = frame.view_proj * vec4<f32>(input.position, 1.0);
    return out;
}

fn backdrop_color(uv: vec2<f32>) -> vec3<f32> {
    let v = clamp(uv.y, 0.0, 1.0);
    let top = vec3<f32>(0.006, 0.009, 0.018);
    let middle = vec3<f32>(0.016, 0.024, 0.045);
    let bottom = vec3<f32>(0.007, 0.010, 0.019);
    let t1 = smoothstep(0.0, 0.55, v);
    let t2 = smoothstep(0.5, 1.0, v);
    var color = mix(top, middle, t1);
    color = mix(color, bottom, t2);
    let band = (v - 0.56) / 0.16;
    let glow = exp(-band * band) * 0.012;
    color += vec3<f32>(0.35, 0.5, 0.85) * glow;
    let centered = uv * 2.0 - 1.0;
    let vignette = clamp(1.0 - 0.18 * dot(centered, centered), 0.45, 1.0);
    color *= vignette;
    color *= frame.ambient.y;
    return linear_to_srgb(aces(color));
}

@fragment
fn fs_ground(input: GroundOut) -> @location(0) vec4<f32> {
    let world = input.world_pos;
    let floor_intensity = frame.ambient.z;
    let ambient = frame.ambient.x * vec3<f32>(0.92, 0.96, 1.05);
    // 舞台地面基础反照率（线性的暗蓝灰）。
    let base_albedo = vec3<f32>(0.060, 0.070, 0.090) * floor_intensity;
    // 角色周围软光池（地面受光略暖）。
    let delta = world.xz - frame.actor.xz;
    let pool = exp(-dot(delta, delta) / 9.0);
    let albedo = base_albedo + vec3<f32>(0.026, 0.022, 0.015) * pool * floor_intensity;

    // 聚光灯照地：圆锥 + 距离衰减 + 阴影。
    let to_light = frame.key_position.xyz - world;
    let light_dist = max(length(to_light), 1e-4);
    let l = to_light / light_dist;
    let axis = normalize(frame.key_direction_inner.xyz);
    let cos_angle = dot((world - frame.key_position.xyz) / light_dist, axis);
    let cone = smoothstep(frame.key_outer_shadow.x, frame.key_direction_inner.w, cos_angle);
    let range = max(frame.key_position.w, 0.1);
    let ratio = light_dist / range;
    let ratio2 = ratio * ratio;
    let range_falloff = clamp(1.0 - ratio2 * ratio2, 0.0, 1.0);
    let attenuation = range_falloff * (16.0 / (light_dist * light_dist + 1.0));
    let visibility = shadow_visibility(world + vec3<f32>(0.0, 0.01, 0.0), 0.0012);
    let key = frame.key_color.rgb * max(l.y, 0.0) * attenuation * cone * visibility;

    // 补光照地。
    let fill_to = frame.fill_position.xyz - world;
    let fill_dist = max(length(fill_to), 1e-4);
    let fl = fill_to / fill_dist;
    let fill_range = max(frame.fill_position.w, 0.1);
    let fill_ratio = fill_dist / fill_range;
    let fill_ratio2 = fill_ratio * fill_ratio;
    let fill_falloff = clamp(1.0 - fill_ratio2 * fill_ratio2, 0.0, 1.0);
    let fill_atten = fill_falloff * (16.0 / (fill_dist * fill_dist + 1.0));
    let fill = frame.fill_color.rgb * max(fl.y, 0.0) * fill_atten;

    var color = albedo * (ambient + key + fill) * 1.25;

    // 网格线：1 米细线、4 米粗线，用屏幕导数抗锯齿。
    let coord = world.xz;
    let minor = abs(fract(coord - vec2<f32>(0.5)) - vec2<f32>(0.5)) / max(fwidth(coord), vec2<f32>(1e-4));
    let minor_line = 1.0 - min(min(minor.x, minor.y), 1.0);
    let cell_major = coord * 0.25;
    let major = abs(fract(cell_major - vec2<f32>(0.5)) - vec2<f32>(0.5)) / max(fwidth(cell_major), vec2<f32>(1e-4));
    let major_line = 1.0 - min(min(major.x, major.y), 1.0);
    let grid = minor_line * 0.32 + major_line * 0.68;
    let grid_color = vec3<f32>(0.35, 0.45, 0.62);
    color += grid_color * grid * (0.085 * (1.0 - pool * 0.5)) * floor_intensity * (0.55 + 0.45 * visibility);

    let camera_distance = length(world - frame.camera_position.xyz);
    let fog = smoothstep(10.0, 30.0, camera_distance);
    let encoded = linear_to_srgb(aces(color));
    let fog_target = backdrop_color(vec2<f32>(0.5, 0.62));
    let final_color = mix(encoded, fog_target, fog);
    return vec4<f32>(final_color, 1.0);
}

struct BackdropOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_background(@builtin(vertex_index) index: u32) -> BackdropOut {
    var out: BackdropOut;
    let x = f32((index << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(index & 2u) * 2.0 - 1.0;
    out.clip = vec4<f32>(x, y, 0.9999, 1.0);
    out.uv = vec2<f32>(x * 0.5 + 0.5, 1.0 - (y * 0.5 + 0.5));
    return out;
}

@fragment
fn fs_background(input: BackdropOut) -> @location(0) vec4<f32> {
    return vec4<f32>(backdrop_color(input.uv), 1.0);
}
