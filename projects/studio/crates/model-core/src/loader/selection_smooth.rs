//! FaceIt BONE_SELECT. With expand clamped to one, only equal or higher neighbors contribute.
use super::{Neighbors, Weights};
use glam::Vec3;

pub(super) fn expand_selection(
    weights: &Weights,
    adj: &[Neighbors],
    segments: &[(&str, Vec3, Vec3)],
) -> Weights {
    expand_groups(weights, adj, segments.iter().map(|s| s.0))
}

pub(super) fn expand_groups<'a, N>(
    weights: &Weights,
    adj: &[N],
    groups: impl Iterator<Item = &'a str>,
) -> Weights
where
    for<'b> &'b N: IntoIterator<Item = &'b usize>,
{
    let mut result = vec![Vec::new(); weights.len()];
    for name in groups {
        let mut values: Vec<_> = weights
            .iter()
            .map(|row| {
                row.iter()
                    .find(|(k, _)| k == name)
                    .map_or(0., |x| x.1 as f32)
            })
            .collect();
        for _ in 0..2 {
            values = adj
                .iter()
                .enumerate()
                .map(|(i, neighbors)| {
                    let (sum, n) = neighbors
                        .into_iter()
                        .map(|&j| values[j])
                        .filter(|&x| x >= values[i])
                        .fold((0., 0usize), |(sum, n), x| (sum + x, n + 1));
                    if n == 0 {
                        values[i]
                    } else {
                        (0.5 * (values[i] + sum / n as f32)).min(1.)
                    }
                })
                .collect();
        }
        for (row, w) in result.iter_mut().zip(values) {
            if w > 0. {
                row.push((name.to_owned(), f64::from(w)));
            }
        }
    }
    result
}

#[test]
fn two_synchronous_steps_keep_maxima_and_isolated_points() {
    let weights = vec![
        vec![("a".into(), 1.)],
        vec![],
        vec![],
        vec![("a".into(), 0.2)],
    ];
    let adj = [
        Neighbors::from([1]),
        Neighbors::from([0, 2]),
        Neighbors::from([1]),
        Neighbors::new(),
    ];
    let result = expand_selection(&weights, &adj, &[("a", Vec3::ZERO, Vec3::X)]);
    assert_eq!(
        result.iter().map(|r| r[0].1).collect::<Vec<_>>(),
        [1., 0.625, 0.125, f64::from(0.2_f32)]
    );
}
