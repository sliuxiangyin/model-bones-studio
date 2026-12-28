// Translucent rounded panel behind the post-FXAA 2D text overlay.
struct PanelParams {
    // xy = top-left in pixels, zw = size in pixels.
    rect: vec4<f32>,
    // Straight-alpha RGBA (channel order adjusted by the caller for BGRA targets).
    color: vec4<f32>,
    // z = corner radius in pixels.
    metrics: vec4<f32>,
};

@group(0) @binding(0) var<uniform> panel: PanelParams;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
};

@vertex
fn vs_panel(@builtin(vertex_index) index: u32) -> VertexOut {
    let corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var out: VertexOut;
    out.position = vec4<f32>(corners[index], 0.0, 1.0);
    return out;
}

@fragment
fn fs_panel(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let half = panel.rect.zw * 0.5;
    let center = panel.rect.xy + half;
    let radius = panel.metrics.z;
    let q = abs(position.xy - center) - (half - vec2<f32>(radius));
    let distance = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
    let coverage = 1.0 - smoothstep(-0.75, 0.75, distance);
    if (coverage <= 0.0) {
        discard;
    }
    return vec4<f32>(panel.color.rgb, panel.color.a * coverage);
}
