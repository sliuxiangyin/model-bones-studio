//! Blender `math_geom.cc` 多边形 mean-value 插值与三角形最近点（f32 逐式移植）。

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn len3(a: [f32; 3]) -> f32 {
    dot3(a, a).sqrt()
}

#[inline]
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[derive(Clone, Copy)]
struct DirLen {
    dir: [f32; 3],
    len: f32,
}

fn dir_len(v: [f32; 3], co: [f32; 3]) -> DirLen {
    let dir = sub3(v, co);
    DirLen { dir, len: len3(dir) }
}

fn mean_value_half_tan(d_curr: &DirLen, d_next: &DirLen) -> f32 {
    let area = len3(cross3(d_curr.dir, d_next.dir));
    if area != 0.0 {
        let dot = dot3(d_curr.dir, d_next.dir);
        let len = d_curr.len * d_next.len;
        let result = (len - dot) / area;
        if result.is_finite() {
            return result;
        }
    }
    0.0
}

fn line_point_factor(p: [f32; 3], l1: [f32; 3], l2: [f32; 3]) -> f32 {
    let u = sub3(l2, l1);
    let h = sub3(p, l1);
    let dot = dot3(u, h);
    let denom = dot3(u, u);
    if denom > 0.0 { dot / denom } else { 0.0 }
}

fn closest_to_line_segment(p: [f32; 3], l1: [f32; 3], l2: [f32; 3]) -> [f32; 3] {
    let u = sub3(l2, l1);
    if u == [0.0, 0.0, 0.0] {
        return l1;
    }
    let h = sub3(p, l1);
    let lambda = dot3(u, h) / dot3(u, u);
    if lambda <= 0.0 {
        return l1;
    }
    if lambda >= 1.0 {
        return l2;
    }
    [l1[0] + u[0] * lambda, l1[1] + u[1] * lambda, l1[2] + u[2] * lambda]
}

/// `interp_weights_poly_v3`（math_geom.cc 4209–4295）。
pub fn interp_weights_poly_v3(weights: &mut [f32], v: &[[f32; 3]], co: [f32; 3]) {
    let n = v.len();
    debug_assert!(weights.len() >= n && n >= 3);
    let mut max_value = 0.0f32;
    for p in v {
        for k in 0..3 {
            max_value = max_value.max((p[k] - co[k]).abs());
        }
    }
    let eps = 16.0f32 * f32::EPSILON * max_value;
    let eps_sq = eps * eps;
    let mut w = vec![0.0f32; n];
    let mut totweight = 0.0f32;
    let mut i_curr = n - 1;
    let mut i_next = 0usize;
    let mut v_curr = v[i_curr];
    let mut v_next = v[i_next];
    let mut d_curr = dir_len(v[n - 2], co);
    let mut d_next = dir_len(v[i_curr], co);
    let mut ht_prev = mean_value_half_tan(&d_curr, &d_next);
    let mut ix_flag = 0u8;
    while i_next < n {
        if d_next.len < eps {
            ix_flag = 1;
            break;
        }
        let seg = closest_to_line_segment(co, v_curr, v_next);
        let diff = sub3(seg, co);
        if dot3(diff, diff) < eps_sq {
            ix_flag = 2;
            break;
        }
        d_curr = d_next;
        d_next = dir_len(v_next, co);
        let ht = mean_value_half_tan(&d_curr, &d_next);
        w[i_curr] = (ht_prev + ht) / d_curr.len;
        totweight += w[i_curr];
        i_curr = i_next;
        i_next += 1;
        v_curr = v_next;
        if i_next < n {
            v_next = v[i_next];
        }
        ht_prev = ht;
    }
    if ix_flag != 0 {
        for x in &mut w {
            *x = 0.0;
        }
        if ix_flag == 1 {
            w[i_curr] = 1.0;
        } else {
            let mut fac = line_point_factor(co, v_curr, v_next);
            fac = fac.clamp(0.0, 1.0);
            w[i_curr] = 1.0 - fac;
            w[i_next] = fac;
        }
    } else if totweight != 0.0 {
        for x in &mut w {
            *x /= totweight;
        }
    }
    weights[..n].copy_from_slice(&w);
}

/// `closest_on_tri_to_point_v3`（math_geom.cc 1037–1131）。
pub fn closest_on_tri_to_point(p: [f32; 3], v1: [f32; 3], v2: [f32; 3], v3: [f32; 3]) -> [f32; 3] {
    let ab = sub3(v2, v1);
    let ac = sub3(v3, v1);
    let ap = sub3(p, v1);
    let d1 = dot3(ab, ap);
    let d2 = dot3(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return v1;
    }
    let bp = sub3(p, v2);
    let d3 = dot3(ab, bp);
    let d4 = dot3(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return v2;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let ab_sq = d1 - d3;
        if ab_sq == 0.0 {
            return v1;
        }
        let t = d1 / ab_sq;
        return [v1[0] + ab[0] * t, v1[1] + ab[1] * t, v1[2] + ab[2] * t];
    }
    let cp = sub3(p, v3);
    let d5 = dot3(ab, cp);
    let d6 = dot3(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return v3;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let ac_sq = d2 - d6;
        if ac_sq == 0.0 {
            return v1;
        }
        let t = d2 / ac_sq;
        return [v1[0] + ac[0] * t, v1[1] + ac[1] * t, v1[2] + ac[2] * t];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let bc_sq = (d4 - d3) + (d5 - d6);
        if bc_sq == 0.0 {
            return v2;
        }
        let t = (d4 - d3) / bc_sq;
        return [v2[0] + (v3[0] - v2[0]) * t, v2[1] + (v3[1] - v2[1]) * t, v2[2] + (v3[2] - v2[2]) * t];
    }
    let denom = 1.0f32 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let mut r = [v1[0] + ab[0] * v, v1[1] + ab[1] * v, v1[2] + ab[2] * v];
    r[0] += ac[0] * w;
    r[1] += ac[1] * w;
    r[2] += ac[2] * w;
    r
}
