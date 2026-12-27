//! Blender EIG_invert_m4_m4 with the same zero determinant threshold.
use glam::Mat4;

pub(in crate::face) fn rest_inverse(m: Mat4) -> Option<Mat4> {
    unsafe extern "C" {
        fn face_inverse_m4(src: *const f32, dst: *mut f32) -> i32;
    }
    let mut result = [0.; 16];
    // SAFETY: two disjoint column-major arrays live through the synchronous call.
    let ok = unsafe { face_inverse_m4(m.to_cols_array().as_ptr(), result.as_mut_ptr()) };
    let inverse = Mat4::from_cols_array(&result);
    (ok != 0 && inverse.is_finite()).then_some(inverse)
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
