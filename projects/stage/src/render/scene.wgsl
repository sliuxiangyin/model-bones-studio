// Stage P1 场景着色：无光照，基础色因子乘基础色贴图。
// 颜色空间处理留到材质灯光阶段：贴图与输出目标都是 Rgba8Unorm，不做 sRGB 转换。

struct FrameUniforms {
    view_proj: mat4x4<f32>,
};

struct DrawUniforms {
    model: mat4x4<f32>,
    base_color: vec4<f32>,
    // flags.x 为 1 表示使用基础色贴图，0 表示只用因子。
    flags: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(1) @binding(0) var<uniform> draw: DrawUniforms;
@group(2) @binding(0) var base_color_texture: texture_2d<f32>;
@group(2) @binding(1) var base_color_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    output.clip_position = frame.view_proj * draw.model * vec4<f32>(input.position, 1.0);
    output.uv = input.uv;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let sampled = textureSample(base_color_texture, base_color_sampler, input.uv);
    let tinted = draw.base_color * mix(vec4<f32>(1.0, 1.0, 1.0, 1.0), sampled, draw.flags.x);
    return vec4<f32>(tinted.rgb, 1.0);
}
