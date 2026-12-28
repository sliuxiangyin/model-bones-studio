//! Geometric sentinel regions are picked without inspecting the weights under test.
use glam::Vec3;
use model_core::{loader::LoadedCharacter, skeleton::SkeletonBone};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn segment(p: Vec3, b: &SkeletonBone) -> f32 {
    let axis = b.tail - b.head;
    let t = ((p - b.head).dot(axis) / axis.length_squared().max(1e-15)).clamp(0., 1.);
    p.distance(b.head + axis * t)
}

fn chain(name: &str) -> &'static str {
    let Some((base, side)) = name.rsplit_once('_') else {
        return "other";
    };
    let left = side == "l";
    match base {
        "upper_arm" | "forearm" | "hand" => {
            if left {
                "arm_l"
            } else {
                "arm_r"
            }
        }
        "thigh" | "shin" | "foot" | "toe" => {
            if left {
                "leg_l"
            } else {
                "leg_r"
            }
        }
        _ if model_core::BoneName::parse(name).is_some_and(|b| b.is_finger()) => {
            if left {
                "arm_l"
            } else {
                "arm_r"
            }
        }
        _ => "other",
    }
}

fn zone(name: &str) -> &'static str {
    match name {
        "spine_01" | "spine_02" | "chest" => "torso",
        "head" => "head",
        _ => chain(name),
    }
}

// Exclude the transition band between anatomical regions. Do not use the
// current dominant bone for selection: that would hide cross-chain leakage.
fn region(p: Vec3, bones: &[SkeletonBone], height: f32) -> Option<&'static str> {
    let mut best = (f32::INFINITY, "other");
    let mut second = f32::INFINITY;
    for b in bones.iter().filter(|b| b.deform) {
        let d = segment(p, b);
        let z = zone(&b.name);
        if d < best.0 {
            if best.1 != z {
                second = best.0;
            }
            best = (d, z);
        } else if best.1 != z {
            second = second.min(d);
        }
    }
    (best.1 != "other" && best.0 <= height * 0.10 && second - best.0 >= height * 0.012)
        .then_some(best.1)
}

fn foreign(z: &str, name: &str) -> bool {
    let c = chain(name);
    match z {
        "head" | "torso" => c != "other",
        "arm_l" | "arm_r" | "leg_l" | "leg_r" => c != "other" && c != z,
        _ => false,
    }
}

pub(super) fn measure(m: &LoadedCharacter) -> Value {
    let weights = &m.weights;
    let mut zones: BTreeMap<&str, Vec<f32>> = BTreeMap::new();
    let mut used = vec![0usize; weights.palette.len()];
    let mut dominant = vec![0usize; used.len()];
    let mut mass = vec![0f64; used.len()];
    let mut hist = [0usize; 5];
    let (mut invalid, mut bad_sum, mut bad_index, mut max_delta) = (0usize, 0usize, 0usize, 0f32);
    for (p, row) in m.body_mesh.positions.iter().zip(&weights.per_vertex) {
        let z = region(*p, &m.skeleton.bones, m.skeleton.character_height);
        let (mut total, mut leak, mut count) = (0f32, 0f32, 0usize);
        for inf in row {
            if !inf.weight.is_finite() || inf.weight < 0. {
                invalid += 1;
                continue;
            }
            if inf.weight == 0. {
                continue;
            }
            let i = inf.bone as usize;
            let Some(name) = weights.palette.get(i) else {
                bad_index += 1;
                continue;
            };
            total += inf.weight;
            mass[i] += inf.weight as f64;
            if inf.weight > 0.0001 {
                used[i] += 1;
            }
            count += 1;
            if z.is_some_and(|zone| foreign(zone, name)) {
                leak += inf.weight;
            }
        }
        if row[0].weight > 1e-6
            && let Some(n) = dominant.get_mut(row[0].bone as usize)
        {
            *n += 1;
        }
        hist[count] += 1;
        let delta = (total - 1.).abs();
        max_delta = max_delta.max(delta);
        bad_sum += usize::from(delta > 1e-4);
        if let Some(z) = z {
            zones.entry(z).or_default().push(leak);
        }
    }
    let mut rows = Vec::new();
    for (name, mut leaks) in zones {
        leaks.sort_by(f32::total_cmp);
        let n = leaks.len();
        rows.push(json!({"zone":name,"n":n,"above_1pct":leaks.partition_point(|&x|x<=0.01).abs_diff(n),
            "mean":leaks.iter().map(|x|*x as f64).sum::<f64>()/n as f64,"p95":leaks[(95*n).div_ceil(100)-1],"max":leaks[n-1]}));
    }
    let bones: Vec<_> = weights
        .palette
        .iter()
        .enumerate()
        .map(|(i, name)| json!({"name":name,"vertices_gt_0_0001":used[i],"mass":mass[i],"dominant":dominant[i]}))
        .collect();
    json!({"influences_0_to_4":hist,"invalid_weights":invalid,"invalid_indices":bad_index,"bad_sum":bad_sum,"max_sum_error":max_delta,"bones":bones,"zones":rows})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguish_leg_hand_and_finger_leakage() {
        assert!(foreign("torso", "index_01_r"));
        assert!(foreign("arm_l", "forearm_r"));
        assert!(!foreign("leg_l", "foot_l"));
        assert!(foreign("leg_r", "hand_r"));
        assert!(!foreign("torso", "spine_02"));
    }
}
