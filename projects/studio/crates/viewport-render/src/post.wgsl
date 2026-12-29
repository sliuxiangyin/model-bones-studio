// Post-processing shaders for the interactive viewport: FXAA, part outline,
// GPU-drawn skeleton/landmark overlay, and mipmap generation.

struct FullscreenOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) vertex: u32) -> FullscreenOut {
    let points = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = points[vertex];
    var out: FullscreenOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

// --- FXAA -------------------------------------------------------------------
// A compact luma-aware blur. It is cheaper than full FXAA but removes the
// stair-stepping left by the single-sample render target after upscaling.

struct FxaaParams {
    data: vec4<f32>, // xy = 1 / target size
};

@group(0) @binding(0) var fxaa_scene: texture_2d<f32>;
@group(0) @binding(1) var fxaa_sampler: sampler;
@group(0) @binding(2) var<uniform> fxaa_params: FxaaParams;

struct PreviewCamera { vp: mat4x4<f32>, shading: vec4<f32>, view: mat4x4<f32> };
@group(0) @binding(3) var scene_depth: texture_depth_2d;
@group(0) @binding(4) var<uniform> preview_camera: PreviewCamera;

// Paired depth samples cancel a planar slope. Reject distant silhouettes.
fn contact_visibility(pixel: vec2<i32>, translucent: bool) -> f32 {
    if (any(pixel < vec2(0)) || any(pixel >= vec2<i32>(textureDimensions(scene_depth)))) { return 1.; }
    let z = textureLoad(scene_depth,pixel,0);
    if (z >= 1.0 || preview_camera.shading.x != 1.0) { return 1.; }
    let ortho = preview_camera.shading.y;
    let scale = select(1.0/(0.8284271*max(0.001,1.001001-z)),ortho,ortho>0.) / fxaa_params.data.y;
    let extent = vec2<i32>(textureDimensions(scene_depth))-1;
    let dirs = array(vec2(1.,0.),vec2(0.,1.),vec2(0.707,0.707),vec2(0.707,-0.707));
    var sum = 0.;
    for (var i=0; i<select(8,12,translucent); i++) {
        let radius = array<f32,3>(0.005,0.017,0.042)[i/4] / fxaa_params.data.y;
        let offset = vec2<i32>(round(dirs[i%4]*max(1.,radius)));
        let a = textureLoad(scene_depth,clamp(pixel+offset,vec2(0),extent),0);
        let b = textureLoad(scene_depth,clamp(pixel-offset,vec2(0),extent),0);
        let delta = (vec2(z)-vec2(a,b))*scale/max(radius,1.);
        let h = delta * inverseSqrt(1.+delta*delta);
        if (!translucent) {
            let pair = 1.-smoothstep(2.,5.,max(abs(delta.x),abs(delta.y)));
            // Fade shallow changes in slope so individual triangle edges do not cast seams.
            let bend = h.x + h.y;
            sum += pair * smoothstep(0.42, 0.70, bend) * clamp(bend-0.06,0.,1.);
            continue;
        }
        // Fade each horizon independently so a far background on one side
        // cannot erase nearby occluders on the other side.
        let fade = 1.-smoothstep(vec2(2.),vec2(5.),abs(delta));
        let horizon = h * fade;
        sum += array<f32,3>(0.027,0.043,0.055)[i/4] * clamp(horizon.x+horizon.y-0.06,0.,1.);
    }
    return 1.0-select(0.06,1.0,translucent)*sum;
}

fn luma(color: vec3<f32>) -> f32 {
    return dot(color, vec3<f32>(0.299, 0.587, 0.114));
}

fn fxaa_color(input: FullscreenOut) -> vec3<f32> {
    let texel = fxaa_params.data.xy;
    let sample_center = textureSample(fxaa_scene, fxaa_sampler, input.uv);
    let center = sample_center.rgb;
    let north = textureSample(fxaa_scene, fxaa_sampler, input.uv + vec2<f32>(0.0, -texel.y)).rgb;
    let south = textureSample(fxaa_scene, fxaa_sampler, input.uv + vec2<f32>(0.0, texel.y)).rgb;
    let east = textureSample(fxaa_scene, fxaa_sampler, input.uv + vec2<f32>(texel.x, 0.0)).rgb;
    let west = textureSample(fxaa_scene, fxaa_sampler, input.uv + vec2<f32>(-texel.x, 0.0)).rgb;

    let lc = luma(center);
    let mn = min(min(lc, luma(north)), min(luma(south), min(luma(east), luma(west))));
    let mx = max(max(lc, luma(north)), max(luma(south), max(luma(east), luma(west))));
    let blend = smoothstep(0.02, 0.18, mx - mn) * 0.55;
    let soft = (north + south + east + west) * 0.25;
    // Resolve stochastic transparency only where the neighbourhood oscillates.
    var result = mix(center, soft, blend);
    if (preview_camera.shading.x == 1.0) {
        let variation = abs(lc-luma(soft));
        let edge = abs(luma(north)-luma(south))+abs(luma(east)-luma(west));
        let noise = smoothstep(0.012,0.09,variation-0.25*edge);
        result = mix(result, mix(center,soft,0.72),noise);
    }
    // The swapchain can differ in size from the offscreen color and depth textures.
    let pixel = vec2<i32>(input.uv * vec2<f32>(textureDimensions(scene_depth)));
    let translucent = preview_camera.shading.x == 1.0 && sample_center.a < 0.99;
    var visibility = contact_visibility(pixel,translucent);
    if (translucent) {
        // Four bilinear taps approximate a Gaussian only on translucent samples.
        let d = texel * 0.75;
        let e = vec2(d.x,-d.y);
        let smooth_color = 0.25 * (textureSampleLevel(fxaa_scene,fxaa_sampler,input.uv+d,0.).rgb
            + textureSampleLevel(fxaa_scene,fxaa_sampler,input.uv-d,0.).rgb
            + textureSampleLevel(fxaa_scene,fxaa_sampler,input.uv+e,0.).rgb
            + textureSampleLevel(fxaa_scene,fxaa_sampler,input.uv-e,0.).rgb);
        result = mix(result,smooth_color,0.82);
        visibility = 0.2 * (visibility + contact_visibility(pixel+vec2(1,0),true)
            + contact_visibility(pixel-vec2(1,0),true) + contact_visibility(pixel+vec2(0,1),true)
            + contact_visibility(pixel-vec2(0,1),true));
    }
    return result * visibility;
}

@fragment
fn fs_fxaa(input: FullscreenOut) -> @location(0) vec4<f32> {
    // Swizzle to BGRA at the end of the chain: the readback bytes go straight
    // to GPUI's RenderImage, which expects BGRA, so the CPU does no R/B pass.
    return vec4<f32>(fxaa_color(input).bgr, 1.0);
}

@fragment
fn fs_fxaa_surface(input: FullscreenOut) -> @location(0) vec4<f32> {
    // Swapchain pixels are addressed by the compositor, not read back as
    // bytes, so write ordinary RGB; the pipeline targets the surface format.
    return vec4<f32>(fxaa_color(input), 1.0);
}

// --- Component outline -------------------------------------------------------
// Reads the R32Uint component mask from the mesh pass. Selection highlight is
// a viewport data overlay, so these literal colours are intentional.

struct OutlineParams {
    data: vec4<f32>, // x = selected id, y/z = 1/width, 1/height
};

@group(1) @binding(0) var part_mask: texture_2d<u32>;
@group(1) @binding(1) var<uniform> outline_params: OutlineParams;

fn part_id_at(pixel: vec2<i32>) -> u32 {
    return textureLoad(part_mask, pixel, 0).r;
}

@fragment
fn fs_outline(input: FullscreenOut) -> @location(0) vec4<f32> {
    let selected = u32(outline_params.data.x + 0.5);
    if selected == 0u {
        discard;
    }
    let pixel = vec2<i32>(input.pos.xy);
    let center = part_id_at(pixel);
    let offsets = array<vec2<i32>, 8>(
        vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1),
        vec2<i32>(1, 1), vec2<i32>(-1, 1), vec2<i32>(1, -1), vec2<i32>(-1, -1),
    );
    var touches_other = false;
    var touches_selected = false;
    for (var index = 0u; index < 8u; index = index + 1u) {
        let neighbor = part_id_at(pixel + offsets[index]);
        if center == selected && neighbor != selected {
            touches_other = true;
        }
        if center != selected && neighbor == selected {
            touches_selected = true;
        }
    }
    if center == selected && touches_other {
        return vec4<f32>(0.4706, 0.8941, 1.0, 1.0);
    }
    if center != selected && touches_selected {
        return vec4<f32>(0.0627, 0.0784, 0.1098, 1.0);
    }
    discard;
}

// --- Skeleton and landmark overlay ------------------------------------------
// Instanced quads: bones are segments, landmarks are dots. Depth occlusion is
// sampled from the mesh pass depth texture, so no CPU depth readback is needed.

struct OverlayParams {
    // xy = framebuffer size, z = display aspect (panel width / height). The
    // square framebuffer is stretched to the panel, so x radii must shrink by
    // that aspect to keep bone dots/lines round on screen.
    viewport: vec4<f32>,
};

struct OverlayInstance {
    @location(0) p0: vec2<f32>,
    @location(1) p1: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) occluded_color: vec4<f32>,
    @location(4) overlay_meta: vec4<f32>, // x = ndc z, y = radius px, z = shape (0 line / 1 dot)
};

struct OverlayOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) occluded_color: vec4<f32>,
    @location(3) @interpolate(flat) depth: f32,
    @location(4) @interpolate(flat) shape: f32,
    // Ring only (shape 2): inner edge as a fraction of the radius.
    @location(5) @interpolate(flat) inner: f32,
};

@group(2) @binding(0) var<uniform> overlay_params: OverlayParams;
@group(3) @binding(0) var overlay_depth: texture_2d<f32>;

@vertex
fn vs_overlay(instance: OverlayInstance, @builtin(vertex_index) vertex: u32) -> OverlayOut {
    let line_corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, -1.0), vec2<f32>(0.0, 1.0), vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, -1.0), vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 1.0),
    );
    let dot_corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
    );
    let radius_ndc = vec2<f32>(
        instance.overlay_meta.y * 2.0 / (overlay_params.viewport.x * overlay_params.viewport.z),
        instance.overlay_meta.y * 2.0 / overlay_params.viewport.y,
    );
    var ndc: vec2<f32>;
    var local: vec2<f32>;
    if instance.overlay_meta.z < 0.5 {
        let corner = line_corners[vertex];
        let direction = instance.p1 - instance.p0;
        let length = max(length(direction), 1e-6);
        let perpendicular = vec2<f32>(-direction.y, direction.x) / length;
        ndc = mix(instance.p0, instance.p1, vec2<f32>(corner.x)) + perpendicular * corner.y * radius_ndc;
        local = corner;
    } else {
        let corner = dot_corners[vertex];
        ndc = instance.p0 + corner * radius_ndc;
        local = corner;
    }
    var out: OverlayOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.local = local;
    out.color = instance.color;
    out.occluded_color = instance.occluded_color;
    out.depth = instance.overlay_meta.x;
    out.shape = instance.overlay_meta.z;
    out.inner = instance.overlay_meta.w;
    return out;
}

@fragment
fn fs_overlay(input: OverlayOut) -> @location(0) vec4<f32> {
    // local is the unit quad: for dots it is the disc coordinate, for lines
    // local.y spans the ribbon width. A one-pixel smoothstep ramp (instead of
    // a hard discard) removes the stair-stepping on round markers and edges.
    let edge = select(abs(input.local.y), length(input.local), input.shape > 0.5);
    let aa = max(fwidth(edge), 1e-4);
    var alpha = 1.0 - smoothstep(1.0 - aa, 1.0, edge);
    if (input.shape > 1.5) {
        // Hollow ring: keep only the band outside the inner edge.
        alpha = alpha * smoothstep(input.inner - aa, input.inner, edge);
    }
    if alpha <= 0.0 {
        discard;
    }
    let pixel = vec2<i32>(input.pos.xy);
    let scene_depth = textureLoad(overlay_depth, pixel, 0).r;
    let occluded = input.depth > scene_depth + 0.002;
    let color = select(input.color, input.occluded_color, occluded);
    return vec4<f32>(color.rgb, color.a * alpha);
}
