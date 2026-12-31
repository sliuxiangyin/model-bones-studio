// Stage P4 阴影深度通道：只写深度，不写颜色。

struct ShadowFrame {
    view_proj: mat4x4<f32>,
};

struct DrawUniforms {
    model: mat4x4<f32>,
    normal_matrix: mat4x4<f32>,
    base_color: vec4<f32>,
    pbr: vec4<f32>,
    emissive: vec4<f32>,
    flags: vec4<f32>,
    flags2: vec4<f32>,
    extra: vec4<f32>,
};

@group(0) @binding(0) var<uniform> shadow_frame: ShadowFrame;
@group(1) @binding(0) var<uniform> draw: DrawUniforms;

@vertex
fn vs_shadow(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
    return shadow_frame.view_proj * (draw.model * vec4<f32>(position, 1.0));
}
