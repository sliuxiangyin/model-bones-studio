// Stage P4 光照着色：金属度-粗糙度 PBR、方向光/点光/聚光与实时阴影、
// IBL 漫反射与镜面、曝光与色调映射，最后只做一次 sRGB 显示编码。
//
// 颜色空间：基础色与自发光贴图按 sRGB 字节采样后在着色器里解码成线性；
// 法线、金属粗糙度与遮蔽贴图按线性数据使用；输出先在线性空间做曝光与色调映射，
// 再编码成 sRGB 写进 Rgba8Unorm 目标。

const PI: f32 = 3.14159265;

struct Light {
    position_range: vec4<f32>,
    direction_kind: vec4<f32>,
    color_intensity: vec4<f32>,
    // x 内锥余弦, y 外锥余弦, z 阴影槽位, w 阴影模式（0 关闭, 1 线性, 2 旧 v1 NDC）
    cone_shadow: vec4<f32>,
    shadow_matrix: mat4x4<f32>,
    // x 深度偏移（线性范围比例或旧 NDC 常量，按模式）, y 法线偏移, z 阴影近裁剪面, w 阴影远裁剪面
    shadow_params: vec4<f32>,
};

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    // xyz 相机位置, w 曝光
    camera: vec4<f32>,
    // x 背景强度, y 照明强度, z 背景旋转角, w 照明旋转角
    env: vec4<f32>,
    // x 背景启用, y 照明启用, z 环境贴图存在, w 镜面最大 mip
    env_flags: vec4<f32>,
    // x 色调映射编号
    tone: vec4<f32>,
    // x 参与照明的灯数（最多 8 盏手动灯 + 1 盏合成昼夜光）
    counts: vec4<f32>,
    lights: array<Light, 9>,
};

struct DrawUniforms {
    model: mat4x4<f32>,
    normal_matrix: mat4x4<f32>,
    base_color: vec4<f32>,
    // x 金属度, y 粗糙度, z 法线强度, w 遮蔽强度
    pbr: vec4<f32>,
    // rgb 自发光因子, w alpha 阈值
    emissive: vec4<f32>,
    // x 有法线贴图, y 有金属粗糙度贴图, z 有遮蔽贴图, w 有自发光贴图
    flags: vec4<f32>,
    // x 有顶点切线, y alpha 模式（0 不透明 / 1 镂空 / 2 混合）, z 双面, w 保留
    flags2: vec4<f32>,
    // x 模型行列式符号（镜像时为 -1）
    extra: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(1) @binding(0) var<uniform> draw: DrawUniforms;
@group(2) @binding(0) var base_color_tex: texture_2d<f32>;
@group(2) @binding(1) var mr_tex: texture_2d<f32>;
@group(2) @binding(2) var normal_tex: texture_2d<f32>;
@group(2) @binding(3) var occlusion_tex: texture_2d<f32>;
@group(2) @binding(4) var emissive_tex: texture_2d<f32>;
@group(2) @binding(5) var material_sampler: sampler;
// 第 3 组是阴影与环境合并的光照资源；绑定号与 layouts.rs 的 SHADOW_BINDINGS、ENV_BINDINGS 对应。
@group(3) @binding(0) var shadow_maps: texture_depth_2d_array;
@group(3) @binding(1) var point_shadow_maps: texture_depth_2d_array;
@group(3) @binding(2) var shadow_sampler: sampler_comparison;
@group(3) @binding(3) var env_background: texture_2d<f32>;
@group(3) @binding(4) var env_irradiance: texture_2d<f32>;
@group(3) @binding(5) var env_specular: texture_2d<f32>;
@group(3) @binding(6) var env_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) world_tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    let world = draw.model * vec4<f32>(input.position, 1.0);
    output.clip_position = frame.view_proj * world;
    output.world_position = world.xyz;
    output.world_normal = (draw.normal_matrix * vec4<f32>(input.normal, 0.0)).xyz;
    output.world_tangent = vec4<f32>(
        (draw.model * vec4<f32>(input.tangent.xyz, 0.0)).xyz,
        input.tangent.w,
    );
    output.uv = input.uv;
    return output;
}

fn srgb_to_linear(color: vec3<f32>) -> vec3<f32> {
    let low = color / 12.92;
    let high = pow((color + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, color <= vec3<f32>(0.04045));
}

fn linear_to_srgb(color: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    let low = clamped * 12.92;
    let high = 1.055 * pow(clamped, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(high, low, clamped <= vec3<f32>(0.0031308));
}

fn tonemap(color: vec3<f32>, mode: i32) -> vec3<f32> {
    if (mode == 1) {
        return color / (vec3<f32>(1.0) + color);
    }
    if (mode == 2) {
        let a = 2.51;
        let b = 0.03;
        let c = 2.43;
        let d = 0.59;
        let e = 0.14;
        return clamp((color * (a * color + b)) / (color * (c * color + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn equirect_uv(direction: vec3<f32>) -> vec2<f32> {
    let u = atan2(direction.z, direction.x) / 6.2831853 + 0.5;
    let v = acos(clamp(direction.y, -1.0, 1.0)) / PI;
    return vec2<f32>(u, v);
}

fn rotate_y(direction: vec3<f32>, angle: f32) -> vec3<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec3<f32>(c * direction.x - s * direction.z, direction.y, s * direction.x + c * direction.z);
}

fn distribution_ggx(n_dot_h: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let denominator = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / (PI * denominator * denominator);
}

fn geometry_smith(n_dot_v: f32, n_dot_l: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = (r * r) / 8.0;
    let gv = n_dot_v / (n_dot_v * (1.0 - k) + k);
    let gl = n_dot_l / (n_dot_l * (1.0 - k) + k);
    return gv * gl;
}

fn fresnel_schlick(f0: vec3<f32>, v_dot_h: f32) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - v_dot_h, 5.0);
}

fn specular_brdf(
    normal: vec3<f32>,
    view: vec3<f32>,
    light: vec3<f32>,
    roughness: f32,
    f0: vec3<f32>,
) -> vec3<f32> {
    let half_vector = normalize(view + light);
    let n_dot_v = max(dot(normal, view), 1e-4);
    let n_dot_l = max(dot(normal, light), 0.0);
    let n_dot_h = max(dot(normal, half_vector), 0.0);
    let v_dot_h = max(dot(view, half_vector), 0.0);
    let alpha = roughness * roughness;
    let d = distribution_ggx(n_dot_h, alpha);
    let g = geometry_smith(n_dot_v, n_dot_l, roughness);
    let f = fresnel_schlick(f0, v_dot_h);
    return d * g * f / max(4.0 * n_dot_v * n_dot_l, 1e-4);
}

// 分割求和近似的环境 BRDF（Karis）。
fn env_brdf_approx(f0: vec3<f32>, roughness: f32, n_dot_v: f32) -> vec3<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * n_dot_v)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + vec3<f32>(ab.y);
}

const SHADOW_SLOPE_MAX: f32 = 4.0;
const SHADOW_SLOPE_TEXELS_MAP: f32 = 1.25;
const SHADOW_SLOPE_TEXELS_POINT: f32 = 1.0;

// 接收面相对光线的坡度：越接近掠射，同一阴影纹素跨越的深度差越大。
fn shadow_slope(n_dot_l: f32) -> f32 {
    let facing = clamp(n_dot_l, 0.25, 1.0);
    let slope = sqrt(max(1.0 - facing * facing, 0.0)) / facing;
    return min(slope, SHADOW_SLOPE_MAX);
}

// 透视阴影深度：forward 为光线传播方向上的线性距离，near/far 为该灯阴影投影的近远面。
fn perspective_depth(forward: f32, near: f32, far: f32) -> f32 {
    let safe_near = max(near, 1e-4);
    let span = max(far - safe_near, 1e-4);
    let distance = max(forward, safe_near);
    return far * (distance - safe_near) / (distance * span);
}

// 方向光与聚光的阴影：3×3 PCF，超出阴影贴图范围时视为受光。
// 阴影模式 2（旧 v1 显式 shadow_bias）：沿用旧 NDC 比较 `uvw.z - bias`，不叠加坡度/纹素项，
// 法线偏移仍按世界空间米。阴影模式 1（当前默认/线性标记）：shadow_bias 在光线传播方向的
// 线性深度范围（near..far 归一化到 0..1）中生效；透视投影先把偏移换算成沿光线的世界距离，
// 再转回比较采样器的 NDC 深度，避免固定 NDC 常量在聚光/点光下随 1/d² 放大成米级偏移。
// 坡度项按阴影贴图实际纹素在世界空间的横向尺寸补充深度偏移，默认小偏移下抑制自阴影噪点。
fn shadow_2d(
    light: Light,
    layer: i32,
    world: vec3<f32>,
    normal: vec3<f32>,
    n_dot_l: f32,
) -> f32 {
    let bias = light.shadow_params.x;
    let normal_bias = light.shadow_params.y;
    let near = light.shadow_params.z;
    let far = light.shadow_params.w;
    let kind = i32(light.direction_kind.w + 0.5);
    let offset_world = world + normal * normal_bias;
    let projected = light.shadow_matrix * vec4<f32>(offset_world, 1.0);
    if (projected.w <= 0.0) {
        return 1.0;
    }
    let uvw = projected.xyz / projected.w;
    if (uvw.x < 0.0 || uvw.x > 1.0 || uvw.y < 0.0 || uvw.y > 1.0 || uvw.z < 0.0 || uvw.z > 1.0) {
        return 1.0;
    }
    var reference_depth: f32;
    if (light.cone_shadow.w > 1.5) {
        reference_depth = uvw.z - bias;
    } else if (kind == 2) {
        let span = max(far - near, 1e-4);
        let slope = shadow_slope(n_dot_l);
        let map_size = f32(textureDimensions(shadow_maps).x);
        let forward = dot(offset_world - light.position_range.xyz, light.direction_kind.xyz);
        let outer = clamp(acos(clamp(light.cone_shadow.y, 0.0, 1.0)), 0.025, 1.562);
        let texel_world = 2.0 * max(forward, near) * tan(outer) / map_size;
        let world_bias = bias * span + slope * texel_world * SHADOW_SLOPE_TEXELS_MAP;
        reference_depth = perspective_depth(forward - world_bias, near, far);
    } else {
        let span = max(far - near, 1e-4);
        let slope = shadow_slope(n_dot_l);
        let map_size = f32(textureDimensions(shadow_maps).x);
        // 正交方向光的 NDC 深度本身线性：跨度 far-near = 3r，横向覆盖 2r。
        let texel_world = span * (2.0 / 3.0) / map_size;
        let world_bias = bias * span + slope * texel_world * SHADOW_SLOPE_TEXELS_MAP;
        reference_depth = uvw.z - world_bias / span;
    }
    let texel = 1.0 / vec2<f32>(textureDimensions(shadow_maps));
    var sum = 0.0;
    for (var dy: i32 = -1; dy <= 1; dy = dy + 1) {
        for (var dx: i32 = -1; dx <= 1; dx = dx + 1) {
            let uv = uvw.xy + vec2<f32>(f32(dx), f32(dy)) * texel;
            sum = sum + textureSampleCompareLevel(
                shadow_maps,
                shadow_sampler,
                uv,
                layer,
                reference_depth,
            );
        }
    }
    return sum / 9.0;
}

fn face_basis(face: i32) -> vec3<f32> {
    // 返回该面的前向向量；上方向固定为 +Y，±Y 面改用 +Z。
    switch face {
        case 0: { return vec3<f32>(1.0, 0.0, 0.0); }
        case 1: { return vec3<f32>(-1.0, 0.0, 0.0); }
        case 2: { return vec3<f32>(0.0, 1.0, 0.0); }
        case 3: { return vec3<f32>(0.0, -1.0, 0.0); }
        case 4: { return vec3<f32>(0.0, 0.0, 1.0); }
        default: { return vec3<f32>(0.0, 0.0, -1.0); }
    }
}

fn face_up(face: i32) -> vec3<f32> {
    if (face == 2 || face == 3) {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    return vec3<f32>(0.0, 1.0, 0.0);
}

// 点光阴影：按主轴选面，深度用同一套透视公式还原，单次比较采样。
// 模式 2 沿用旧 NDC 比较 `depth - bias`（无坡度项）；模式 1 共用线性深度偏移与纹素坡度项，
// 只是点光每个面 90°、单次采样。
fn point_shadow(
    light: Light,
    base_layer: i32,
    world: vec3<f32>,
    normal: vec3<f32>,
    n_dot_l: f32,
) -> f32 {
    let bias = light.shadow_params.x;
    let normal_bias = light.shadow_params.y;
    let near = light.shadow_params.z;
    let far = light.shadow_params.w;
    let d = world + normal * normal_bias - light.position_range.xyz;
    let distance = length(d);
    if (distance < near || distance > far) {
        return 1.0;
    }
    let a = abs(d);
    var face: i32 = 0;
    if (a.x >= a.y && a.x >= a.z) {
        face = select(1, 0, d.x > 0.0);
    } else if (a.y >= a.z) {
        face = select(3, 2, d.y > 0.0);
    } else {
        face = select(5, 4, d.z > 0.0);
    }
    let f = face_basis(face);
    let u = face_up(face);
    let s = normalize(cross(f, u));
    let up = cross(s, f);
    let forward = dot(d, f);
    if (forward <= 0.0) {
        return 1.0;
    }
    let ndc = vec2<f32>(dot(d, s), dot(d, up)) / forward;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
        return 1.0;
    }
    var reference_depth: f32;
    if (light.cone_shadow.w > 1.5) {
        reference_depth = perspective_depth(forward, near, far) - bias;
    } else {
        let span = max(far - near, 1e-4);
        let map_size = f32(textureDimensions(point_shadow_maps).x);
        let texel_world = 2.0 * max(forward, near) / map_size;
        let world_bias =
            bias * span + shadow_slope(n_dot_l) * texel_world * SHADOW_SLOPE_TEXELS_POINT;
        reference_depth = perspective_depth(forward - world_bias, near, far);
    }
    return textureSampleCompareLevel(
        point_shadow_maps,
        shadow_sampler,
        uv,
        base_layer + face,
        reference_depth,
    );
}

@fragment
fn fs_main(input: VertexOutput, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let base_sample = textureSampleLevel(base_color_tex, material_sampler, input.uv, 0.0);
    let base = draw.base_color * vec4<f32>(srgb_to_linear(base_sample.rgb), base_sample.a);
    // flags2.y 是 alpha 模式（0 不透明 / 1 镂空 / 2 混合），flags2.z 是双面。
    let alpha_mode = i32(draw.flags2.y + 0.5);
    var alpha = base.a;
    if (alpha_mode == 0) {
        alpha = 1.0;
    }
    if (alpha_mode == 1) {
        if (alpha < draw.emissive.w) {
            discard;
        }
        alpha = 1.0;
    }

    let mr_sample = textureSampleLevel(mr_tex, material_sampler, input.uv, 0.0);
    let metallic = clamp(draw.pbr.x * mr_sample.b, 0.0, 1.0);
    let roughness = clamp(draw.pbr.y * mr_sample.g, 0.045, 1.0);
    let occlusion = mix(
        1.0,
        textureSampleLevel(occlusion_tex, material_sampler, input.uv, 0.0).r,
        draw.pbr.w,
    );
    let emissive_sample = textureSampleLevel(emissive_tex, material_sampler, input.uv, 0.0);
    let emissive = draw.emissive.rgb * srgb_to_linear(emissive_sample.rgb);

    // 屏幕空间导数必须在统一控制流里取，提到分支之前。
    let dp1 = dpdx(input.world_position);
    let dp2 = dpdy(input.world_position);
    let duv1 = dpdx(input.uv);
    let duv2 = dpdy(input.uv);

    var geometric_normal = normalize(input.world_normal);
    if (draw.flags2.z > 0.5 && !front_facing) {
        geometric_normal = -geometric_normal;
    }
    var normal = geometric_normal;
    if (draw.flags.x > 0.5) {
        let map = textureSampleLevel(normal_tex, material_sampler, input.uv, 0.0).xyz * 2.0 - 1.0;
        var tangent: vec3<f32>;
        var bitangent: vec3<f32>;
        if (draw.flags2.x > 0.5) {
            tangent = normalize(input.world_tangent.xyz);
            bitangent = cross(geometric_normal, tangent) * input.world_tangent.w * draw.extra.x;
        } else {
            // 屏幕 y 向下：dpdy(world_position) 指向屏幕下方，cross(dp2, N) 与
            // +U 的几何方向相反。这里把 tangent 取反使其对齐 +U，与显式 TANGENT
            // 路径一致；bitangent 保持与 glTF/OpenGL 法线贴图的 +Y 向上约定一致。
            let dp2perp = cross(dp2, geometric_normal);
            let dp1perp = cross(geometric_normal, dp1);
            tangent = -(dp2perp * duv1.x + dp1perp * duv2.x);
            bitangent = dp2perp * duv1.y + dp1perp * duv2.y;
            let inv_max = inverseSqrt(max(dot(tangent, tangent), dot(bitangent, bitangent)));
            tangent = tangent * inv_max;
            bitangent = bitangent * inv_max;
        }
        let scaled = vec3<f32>(map.xy * draw.pbr.z, map.z);
        normal = normalize(tangent * scaled.x + bitangent * scaled.y + geometric_normal * scaled.z);
    }

    let view = normalize(frame.camera.xyz - input.world_position);
    let n_dot_v = max(dot(normal, view), 1e-4);
    let f0 = mix(vec3<f32>(0.04), base.rgb, metallic);
    let diffuse_color = base.rgb * (1.0 - metallic);

    var color = vec3<f32>(0.0);
    let light_count = i32(frame.counts.x + 0.5);
    for (var index: i32 = 0; index < 9; index = index + 1) {
        if (index >= light_count) {
            break;
        }
        let light = frame.lights[index];
        let kind = i32(light.direction_kind.w + 0.5);
        var direction: vec3<f32>;
        var attenuation = 1.0;
        if (kind == 0) {
            direction = -light.direction_kind.xyz;
        } else {
            let to_light = light.position_range.xyz - input.world_position;
            let distance = max(length(to_light), 1e-5);
            direction = to_light / distance;
            let ratio = distance / light.position_range.w;
            let window = clamp(1.0 - ratio * ratio * ratio * ratio, 0.0, 1.0);
            attenuation = window * window / max(distance * distance, 1e-4);
            if (kind == 2) {
                let cos_angle = dot(-direction, light.direction_kind.xyz);
                attenuation = attenuation * smoothstep(
                    light.cone_shadow.y,
                    light.cone_shadow.x,
                    cos_angle,
                );
            }
        }
        var shadow = 1.0;
        if (light.cone_shadow.w > 0.5) {
            let slot = i32(light.cone_shadow.z + 0.5);
            let n_dot_l_geom = dot(geometric_normal, direction);
            if (kind == 1) {
                shadow = point_shadow(light, slot, input.world_position, geometric_normal, n_dot_l_geom);
            } else {
                shadow = shadow_2d(light, slot, input.world_position, geometric_normal, n_dot_l_geom);
            }
        }
        let n_dot_l = max(dot(normal, direction), 0.0);
        if (n_dot_l > 0.0 && attenuation > 0.0 && shadow > 0.0) {
            let radiance = light.color_intensity.rgb * light.color_intensity.w * attenuation * shadow;
            color = color + (diffuse_color / PI + specular_brdf(normal, view, direction, roughness, f0))
                * radiance
                * n_dot_l;
        }
    }

    if (frame.env_flags.y > 0.5 && frame.env_flags.z > 0.5) {
        let rotation = frame.env.w;
        let irradiance = textureSampleLevel(
            env_irradiance,
            env_sampler,
            equirect_uv(rotate_y(normal, -rotation)),
            0.0,
        ).rgb;
        let reflection = reflect(-view, normal);
        let prefiltered = textureSampleLevel(
            env_specular,
            env_sampler,
            equirect_uv(rotate_y(reflection, -rotation)),
            roughness * frame.env_flags.w,
        ).rgb;
        let specular_ibl = prefiltered * env_brdf_approx(f0, roughness, n_dot_v);
        color = color + (diffuse_color * irradiance + specular_ibl) * frame.env.y * occlusion;
    }

    color = color + emissive;
    let exposed = color * frame.camera.w;
    return vec4<f32>(linear_to_srgb(tonemap(exposed, i32(frame.tone.x + 0.5))), alpha);
}
