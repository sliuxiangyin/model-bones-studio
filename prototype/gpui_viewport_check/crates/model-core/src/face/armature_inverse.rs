//! Single-precision 2x2 block inverse for Blender's rest modifier.
//! Follow Eigen 8a1083e9 InverseSize4.h reduction order. Treat the four
//! consecutive columns as rows of the transpose, then transpose back on store.
use glam::{Mat2, Mat4, Vec2, Vec4};

fn adj(m: Mat2) -> Mat2 {
    let [a, b, c, d] = m.to_cols_array();
    Mat2::from_cols_array(&[d, -b, -c, a])
}

pub(in crate::face) fn rest_inverse(m: Mat4) -> Option<Mat4> {
    let block = |x: Vec4, y: Vec4| {
        (
            Mat2::from_cols(Vec2::new(x.x, y.x), Vec2::new(x.y, y.y)),
            Mat2::from_cols(Vec2::new(x.z, y.z), Vec2::new(x.w, y.w)),
        )
    };
    let (a, b) = block(m.x_axis, m.y_axis);
    let (c, d) = block(m.z_axis, m.w_axis);
    let ab = adj(a) * b;
    let dc = adj(d) * c;
    let [p, q, r, s] = ab.to_cols_array();
    let [x, y, z, w] = dc.to_cols_array();
    let trace = (p * x + q * z) + (r * y + s * w);
    let det = (a.determinant() * d.determinant() + b.determinant() * c.determinant()) - trace;
    if det == 0. || !det.is_finite() {
        return None;
    }
    let scaled = |v| adj(v) * det.recip();
    let aa = scaled(a * d.determinant() - b * dc);
    let bb = scaled(c * b.determinant() - d * adj(ab));
    let cc = scaled(b * c.determinant() - a * adj(dc));
    let dd = scaled(d * a.determinant() - c * ab);
    let row = |l: Mat2, r: Mat2, i| Vec4::new(l.x_axis[i], l.y_axis[i], r.x_axis[i], r.y_axis[i]);
    let result = Mat4::from_cols(
        row(aa, bb, 0),
        row(aa, bb, 1),
        row(cc, dd, 0),
        row(cc, dd, 1),
    );
    result.is_finite().then_some(result)
}

#[test]
fn block_inverse_handles_singular_and_non_affine_inputs() {
    assert!(rest_inverse(Mat4::ZERO).is_none());
    let m = Mat4::from_cols_array(&[
        2., 3., -4., 1., 1., 0., 2., 4., -3., 1., 1., 2., 7., -2., 3., 0.,
    ]);
    let inv = rest_inverse(m).unwrap();
    assert!((m * inv).abs_diff_eq(Mat4::IDENTITY, 1e-6));
}
