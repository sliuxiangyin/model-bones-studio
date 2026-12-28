// Post-FXAA 2D view gizmo: SDF disc, round-capped axis strokes, dots and
// the backing ring. Has no full-screen background, so the scene stays visible
// through the transparent corner around the drawn elements.

struct Globals {
    // xy = virtual target size in pixels, y down.
    view: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;

struct VertexIn {
    // top-left xy, size zw in virtual pixels.
    @location(0) rect: vec4<f32>,
    // straight RGBA (R/B swapped for the offscreen BGRA readback path).
    @location(1) color: vec4<f32>,
    // kind 0 segment/circle: p0.xy, p1.xy; kind 1 ring: center.xy, radius, half_thickness.
    @location(2) geom: vec4<f32>,
    // x = kind, y = half stroke width for segments.
    @location(3) params: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) pixel: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) geom: vec4<f32>,
    @location(3) params: vec4<f32>,
};

@vertex
fn vs_main(in: VertexIn, @builtin(vertex_index) index: u32) -> VertexOut {
    // Two triangles: (0,0) (1,0) (0,1) and (1,0) (1,1) (0,1).
    let x = select(0.0, 1.0, index == 1u || index == 3u || index == 4u);
    let y = select(0.0, 1.0, index == 2u || index == 4u || index == 5u);
    let corner = vec2<f32>(x, y);
    let p = in.rect.xy + corner * in.rect.zw;
    var out: VertexOut;
    out.clip = vec4<f32>(
        p.x / globals.view.x * 2.0 - 1.0,
        1.0 - p.y / globals.view.y * 2.0,
        0.0,
        1.0,
    );
    out.pixel = p;
    out.color = in.color;
    out.geom = in.geom;
    out.params = in.params;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    var distance: f32;
    if (in.params.x < 0.5) {
        let pa = in.pixel - in.geom.xy;
        let ba = in.geom.zw - in.geom.xy;
        let t = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
        distance = length(pa - ba * t) - in.params.y;
    } else {
        distance = abs(length(in.pixel - in.geom.xy) - in.geom.z) - in.geom.w;
    }
    let coverage = clamp(0.5 - distance, 0.0, 1.0);
    return vec4<f32>(in.color.rgb, in.color.a * coverage);
}
