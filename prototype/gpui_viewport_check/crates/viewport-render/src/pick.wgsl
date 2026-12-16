// Point pick: samples the component-id mask at a handful of framebuffer
// pixels so hover/click never need a full-mask readback.
//
// The mesh pass writes `part_texture` (R32Uint) as its second colour target.
// This compute pass reads it on the GPU and writes one id per query point into
// a 16-byte storage buffer, so the CPU only ever maps 16 bytes instead of the
// whole WIDTH*HEIGHT*4 mask (~6.5 MB at 1280x1280).

struct PickParams {
    // xy = framebuffer pixel to sample, z = 1 when the point is valid.
    points: array<vec4<u32>, 4>,
};

@group(0) @binding(0) var part_mask: texture_2d<u32>;
@group(0) @binding(1) var<uniform> pick_params: PickParams;
@group(0) @binding(2) var<storage, read_write> pick_result: array<u32, 4>;

@compute @workgroup_size(4)
fn cs_pick(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.x;
    if (index >= 4u) {
        return;
    }
    // Default to background (0): invalid and out-of-range points select
    // nothing, which matches the previous full-mask lookup semantics.
    pick_result[index] = 0u;
    let point = pick_params.points[index];
    if (point.z == 0u) {
        return;
    }
    let dims = textureDimensions(part_mask);
    let pixel = vec2<i32>(point.xy);
    if (pixel.x < 0 || pixel.y < 0 || pixel.x >= i32(dims.x) || pixel.y >= i32(dims.y)) {
        return;
    }
    pick_result[index] = textureLoad(part_mask, pixel, 0).r;
}
