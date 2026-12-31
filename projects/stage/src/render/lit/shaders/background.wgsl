// Stage P4 背景：全屏三角形画等距柱状 HDRI，深度测试在远裁剪面，不写深度。

struct Light {
    position_range: vec4<f32>,
    direction_kind: vec4<f32>,
    color_intensity: vec4<f32>,
    cone_shadow: vec4<f32>,
    shadow_matrix: mat4x4<f32>,
    shadow_params: vec4<f32>,
};

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    camera: vec4<f32>,
    env: vec4<f32>,
    env_flags: vec4<f32>,
    tone: vec4<f32>,
    counts: vec4<f32>,
    lights: array<Light, 9>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(3) @binding(3) var env_background: texture_2d<f32>;
@group(3) @binding(6) var env_sampler: sampler;

struct BackgroundOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_background(@builtin(vertex_index) index: u32) -> BackgroundOutput {
    var corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let corner = corners[index];
    var output: BackgroundOutput;
    output.clip_position = vec4<f32>(corner, 1.0, 1.0);
    output.ndc = corner;
    return output;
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
    let v = acos(clamp(direction.y, -1.0, 1.0)) / 3.14159265;
    return vec2<f32>(u, v);
}

fn rotate_y(direction: vec3<f32>, angle: f32) -> vec3<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec3<f32>(c * direction.x - s * direction.z, direction.y, s * direction.x + c * direction.z);
}

@fragment
fn fs_background(input: BackgroundOutput) -> @location(0) vec4<f32> {
    let world = frame.inv_view_proj * vec4<f32>(input.ndc, 1.0, 1.0);
    let direction = normalize(world.xyz / world.w - frame.camera.xyz);
    let lookup = rotate_y(direction, -frame.env.z);
    let color = textureSampleLevel(env_background, env_sampler, equirect_uv(lookup), 0.0).rgb * frame.env.x;
    let exposed = color * frame.camera.w;
    return vec4<f32>(linear_to_srgb(tonemap(exposed, i32(frame.tone.x + 0.5))), 1.0);
}
