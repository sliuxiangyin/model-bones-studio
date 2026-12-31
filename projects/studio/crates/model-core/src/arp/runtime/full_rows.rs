//! Validate the variable-length preview rows independently of the four editable slots.
use crate::loader::LoadedCharacter;
use anyhow::{Result, ensure};

#[derive(Default)]
pub(super) struct Stats {
    pub body: usize,
    pub attachments: usize,
    pub ordered: usize,
    pub max_count: usize,
    pub max_delta: f32,
}

fn validate(key: usize, row: &[(usize, f32)], bones: usize) -> Result<f32> {
    ensure!(
        row.len() >= 3 && row.len() <= bones,
        "第 {key} 行影响数无效"
    );
    let mut sum = 0.0;
    for (i, &(joint, weight)) in row.iter().enumerate() {
        ensure!(joint < bones, "第 {key} 行关节 {joint} 越界");
        ensure!(weight.is_finite() && weight > 0.0, "第 {key} 行权重无效");
        ensure!(
            !row[..i].iter().any(|v| v.0 == joint),
            "第 {key} 行重复关节 {joint}"
        );
        sum += weight;
    }
    let delta = (sum - 1.0).abs();
    ensure!(delta < 1e-4, "第 {key} 行权重和为 {sum}");
    Ok(delta)
}

pub(super) fn check(loaded: &LoadedCharacter, bones: usize) -> Result<Stats> {
    let mut stats = Stats::default();
    let base = loaded.body_mesh.positions.len();
    for (&key, row) in &loaded.full_skin {
        if key < base {
            stats.body += usize::from(row.len() > 4);
        } else {
            // Attachment keys are offset by the body count, then use absolute GPU indices.
            let vertex = key - base;
            ensure!(
                vertex < loaded.vertices.len()
                    && loaded.parts.iter().any(|p| {
                        !p.is_body
                            && vertex >= p.vertex_start
                            && vertex - p.vertex_start < p.vertex_count
                    }),
                "第 {key} 行挂件顶点无效"
            );
            stats.attachments += usize::from(row.len() > 4);
        }
        stats.ordered += usize::from(row.len() <= 4);
        stats.max_count = stats.max_count.max(row.len());
        stats.max_delta = stats.max_delta.max(validate(key, row, bones)?);
    }
    Ok(stats)
}

#[test]
fn extended_weights_reject_invalid_tail() {
    let mut row = [(0, 0.2), (1, 0.2), (2, 0.2), (3, 0.2), (4, 0.2)];
    assert_eq!(validate(7, &row, 5).unwrap(), 0.0);
    assert!(validate(7, &row[..4], 5).is_err());
    for tail in [
        (4, f32::NAN),
        (4, -0.2),
        (4, 0.0),
        (4, 0.25),
        (5, 0.2),
        (0, 0.2),
    ] {
        row[4] = tail;
        assert!(validate(7, &row, 5).is_err(), "{tail:?}");
    }
}
