struct Params {
    yaw: f32,
    pitch: f32,
    zoom: f32,
    aspect: f32,
    width: u32,
    height: u32,
    pad0: u32,
    pad1: u32,
};

@group(0) @binding(0) var output_image: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(1) var<uniform> params: Params;

fn rotate_y(v: vec3<f32>, angle: f32) -> vec3<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec3<f32>(c * v.x + s * v.z, v.y, -s * v.x + c * v.z);
}

fn rotate_x(v: vec3<f32>, angle: f32) -> vec3<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec3<f32>(v.x, c * v.y - s * v.z, s * v.y + c * v.z);
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= params.width || id.y >= params.height) {
        return;
    }

    let uv = (vec2<f32>(id.xy) + vec2<f32>(0.5)) / vec2<f32>(f32(params.width), f32(params.height));
    let ndc = vec2<f32>((uv.x * 2.0 - 1.0) * params.aspect, 1.0 - uv.y * 2.0);
    let ray = normalize(vec3<f32>(ndc.x / params.zoom, ndc.y / params.zoom, 1.8));
    var origin = vec3<f32>(0.0, 0.0, -4.0);
    origin = rotate_x(rotate_y(origin, -params.yaw), -params.pitch);
    var direction = rotate_x(rotate_y(ray, -params.yaw), -params.pitch);

    let t0 = (-vec3<f32>(1.0) - origin) / direction;
    let t1 = (vec3<f32>(1.0) - origin) / direction;
    let t_min = min(t0, t1);
    let t_max = max(t0, t1);
    let near_t = max(t_min.x, max(t_min.y, t_min.z));
    let far_t = min(t_max.x, min(t_max.y, t_max.z));

    var color = vec3<f32>(0.075, 0.085, 0.105);
    if (far_t >= max(near_t, 0.0)) {
        let hit = origin + direction * max(near_t, 0.0);
        let abs_hit = abs(hit);
        var normal = vec3<f32>(0.0, 0.0, 0.0);
        if (abs_hit.x >= abs_hit.y && abs_hit.x >= abs_hit.z) {
            normal = vec3<f32>(sign(hit.x), 0.0, 0.0);
        } else if (abs_hit.y >= abs_hit.z) {
            normal = vec3<f32>(0.0, sign(hit.y), 0.0);
        } else {
            normal = vec3<f32>(0.0, 0.0, sign(hit.z));
        }
        let light_dir = normalize(vec3<f32>(-0.45, 0.8, -0.6));
        let light = 0.22 + max(dot(normal, light_dir), 0.0) * 0.78;
        var base = vec3<f32>(0.33, 0.62, 0.84);
        if (normal.y > 0.5) {
            base = vec3<f32>(0.86, 0.62, 0.36);
        } else if (normal.y < -0.5) {
            base = vec3<f32>(0.29, 0.48, 0.39);
        }
        color = base * light;
    }
    textureStore(output_image, vec2<i32>(id.xy), vec4<f32>(color, 1.0));
}
