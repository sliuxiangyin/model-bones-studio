use super::*;

/// Fraction of region vertices whose dominant bone must be in the expected
/// set for the region check to pass. Region checks are pipeline-correctness
/// verification (weights drive the right chains), not a deformation-quality
/// threshold.
const REGION_PASS_FRACTION: f32 = 0.9;

use crate::pose::{ProbeRegion, RegionKind, RigBind};
struct RegionSpec {
    check_label: &'static str,
    expected: Vec<&'static str>,
    kind: RegionKind,
}

/// 本侧 15 根指骨的名字（`_l` 或 `_r`）。手臂区域必须把它们算进期望集：
/// 手部选区内指骨可以主导自己的指节。
pub(super) fn finger_names(left: bool) -> Vec<&'static str> {
    let suffix = if left { "_l" } else { "_r" };
    crate::skeleton::finger_bone_segments()
        .into_iter()
        .filter(|(name, _, _)| name.ends_with(suffix))
        .map(|(name, _, _)| name)
        .collect()
}

/// Body regions with the bone chains that are allowed to dominate them.
/// Share the bind-relative region definition with the pose probes.
fn region_specs() -> Vec<RegionSpec> {
    let mut left_arm = vec![
        BoneName::UpperArmL.as_str(),
        BoneName::ForearmL.as_str(),
        BoneName::HandL.as_str(),
        BoneName::ClavicleL.as_str(),
        BoneName::Chest.as_str(),
    ];
    left_arm.extend(finger_names(true));
    let mut right_arm = vec![
        BoneName::UpperArmR.as_str(),
        BoneName::ForearmR.as_str(),
        BoneName::HandR.as_str(),
        BoneName::ClavicleR.as_str(),
        BoneName::Chest.as_str(),
    ];
    right_arm.extend(finger_names(false));
    vec![
        RegionSpec {
            check_label: "region dominance: head",
            expected: vec![
                BoneName::Head.as_str(),
                BoneName::Jaw.as_str(),
                BoneName::Neck.as_str(),
            ],
            kind: RegionKind::Head,
        },
        RegionSpec {
            check_label: "region dominance: torso",
            expected: vec![
                BoneName::Spine01.as_str(),
                BoneName::Spine02.as_str(),
                BoneName::Chest.as_str(),
                BoneName::Pelvis.as_str(),
                BoneName::Neck.as_str(),
                BoneName::ClavicleL.as_str(),
                BoneName::ClavicleR.as_str(),
                BoneName::ThighL.as_str(),
                BoneName::ThighR.as_str(),
            ],
            kind: RegionKind::Torso,
        },
        RegionSpec {
            check_label: "region dominance: left arm",
            expected: left_arm,
            kind: RegionKind::Arm { left: true },
        },
        RegionSpec {
            check_label: "region dominance: right arm",
            expected: right_arm,
            kind: RegionKind::Arm { left: false },
        },
        RegionSpec {
            check_label: "region dominance: left leg",
            expected: vec![
                BoneName::ThighL.as_str(),
                BoneName::ShinL.as_str(),
                BoneName::FootL.as_str(),
                BoneName::Pelvis.as_str(),
            ],
            kind: RegionKind::Leg { left: true },
        },
        RegionSpec {
            check_label: "region dominance: right leg",
            expected: vec![
                BoneName::ThighR.as_str(),
                BoneName::ShinR.as_str(),
                BoneName::FootR.as_str(),
                BoneName::Pelvis.as_str(),
            ],
            kind: RegionKind::Leg { left: false },
        },
    ]
}

/// Structure checks required by the P1-2 slice: valid palette, coverage,
/// normalization, influence limits, finite values, plus region dominance as
/// the "weights actually drive the mesh" pipeline check.
pub fn check_weights(
    weights: &SkinWeights,
    mesh: &BodyMesh,
    skeleton: &DraftSkeleton,
) -> StructureReport {
    let mut checks = Vec::new();

    // 1. Palette is exactly the deform bone set of the skeleton.
    let mut expected: Vec<&str> = skeleton
        .bones
        .iter()
        .filter(|bone| bone.deform)
        .map(|bone| bone.name.as_str())
        .collect();
    expected.sort_unstable();
    let mut actual: Vec<&str> = weights.palette.iter().map(String::as_str).collect();
    actual.sort_unstable();
    let control_leak = actual
        .iter()
        .any(|name| BoneName::parse(name).is_some_and(BoneName::is_control));
    checks.push(StructureCheck {
        label: "palette is the deform bone set",
        passed: expected == actual && !control_leak,
        detail: format!(
            "{} palette bones, {} deform bones in skeleton",
            actual.len(),
            expected.len()
        ),
        errors: if expected == actual && !control_leak {
            Vec::new()
        } else {
            let mut errors = vec![format!(
                "expected [{}], found [{}]",
                expected.join(","),
                actual.join(",")
            )];
            if control_leak {
                errors.push("control bones (root/eye) leaked into the weight palette".to_string());
            }
            errors
        },
    });

    // 2./3./4./5. Per-vertex validity: coverage, normalization, influence
    //    count, ordering, references, finite non-negative values.
    let mut coverage_errors = Vec::new();
    let mut normalization_errors = Vec::new();
    let mut reference_errors = Vec::new();
    let mut value_errors = Vec::new();
    let mut influence_overflow = 0_usize;
    let palette_len = weights.palette.len();
    if weights.per_vertex.len() != mesh.positions.len() {
        coverage_errors.push(format!(
            "weight rows {} != mesh vertices {}",
            weights.per_vertex.len(),
            mesh.positions.len()
        ));
    }
    for (vertex_index, influences) in weights.per_vertex.iter().enumerate() {
        let live: Vec<&Influence> = influences
            .iter()
            .filter(|influence| influence.weight > 1e-6)
            .collect();
        if live.is_empty() {
            coverage_errors.push(format!("vertex {vertex_index} has no influence"));
        }
        if live.len() > 4 {
            influence_overflow += 1;
        }
        let sum: f32 = influences.iter().map(|influence| influence.weight).sum();
        if (sum - 1.0).abs() > 1e-4 {
            normalization_errors.push(format!("vertex {vertex_index} weight sum {sum:.6}"));
        }
        for pair in influences.windows(2) {
            if pair[0].weight < pair[1].weight {
                reference_errors.push(format!(
                    "vertex {vertex_index} influences not sorted descending"
                ));
                break;
            }
        }
        let mut seen = std::collections::HashSet::new();
        for influence in &live {
            if influence.bone as usize >= palette_len {
                reference_errors.push(format!(
                    "vertex {vertex_index} references bone index {} >= palette {palette_len}",
                    influence.bone
                ));
                break;
            }
            if !seen.insert(influence.bone) {
                reference_errors.push(format!(
                    "vertex {vertex_index} has duplicate bone {}",
                    influence.bone
                ));
                break;
            }
        }
        for influence in influences {
            if !influence.weight.is_finite() || influence.weight < 0.0 {
                value_errors.push(format!(
                    "vertex {vertex_index} bone {} weight {}",
                    influence.bone, influence.weight
                ));
            }
        }
        if coverage_errors.len() > 8 || normalization_errors.len() > 8 {
            break;
        }
    }
    checks.push(StructureCheck {
        label: "every vertex weighted (no unassigned)",
        passed: coverage_errors.is_empty(),
        detail: format!("{} vertices", weights.per_vertex.len()),
        errors: coverage_errors,
    });
    checks.push(StructureCheck {
        label: "weights normalized (sum = 1)",
        passed: normalization_errors.is_empty(),
        detail: "tolerance 1e-4".to_string(),
        errors: normalization_errors,
    });
    checks.push(StructureCheck {
        label: "at most 4 influences per vertex",
        passed: influence_overflow == 0,
        detail: format!("{influence_overflow} vertices exceed 4 live influences"),
        errors: Vec::new(),
    });
    checks.push(StructureCheck {
        label: "bone references valid & sorted",
        passed: reference_errors.is_empty(),
        detail: "indices < palette length, unique, descending".to_string(),
        errors: reference_errors,
    });
    checks.push(StructureCheck {
        label: "weights finite & non-negative",
        passed: value_errors.is_empty(),
        detail: "no NaN/inf/negative values".to_string(),
        errors: value_errors,
    });

    // 6. No orphan palette bones: every palette bone must be referenced by at
    //    least one vertex, otherwise it is dead weight in the bind.
    let (_, _, weighted) = influence_statistics(weights);
    let used: std::collections::HashSet<&str> = weighted
        .keys()
        .filter_map(|index| weights.palette.get(*index).map(String::as_str))
        .collect();
    let orphans: Vec<&str> = expected
        .iter()
        .copied()
        .filter(|name| !used.contains(name))
        .collect();
    checks.push(StructureCheck {
        label: "no orphan palette bones",
        passed: orphans.is_empty(),
        detail: format!("{}/{} palette bones referenced", used.len(), expected.len()),
        errors: orphans
            .iter()
            .map(|name| format!("bone {name} influences no vertex"))
            .collect(),
    });

    if weights.per_vertex.len() != mesh.positions.len()
        || mesh
            .triangles
            .iter()
            .flatten()
            .any(|&i| i as usize >= mesh.positions.len())
    {
        checks.push(StructureCheck {
            label: "region samples",
            passed: false,
            detail: "unavailable: incompatible mesh and weight rows".into(),
            errors: vec![],
        });
        return StructureReport { checks };
    }
    // 7. Region dominance: weights drive the right chains.
    let bind = RigBind::build(skeleton);
    for region in region_specs() {
        let selection = ProbeRegion::new(region.kind, &bind);
        let expected_set: std::collections::HashSet<&str> =
            region.expected.iter().copied().collect();
        let indices: Vec<usize> = mesh
            .positions
            .iter()
            .enumerate()
            .filter(|(_, point)| selection.contains(**point))
            .map(|(index, _)| index)
            .collect();
        if indices.is_empty() {
            checks.push(StructureCheck {
                label: region.check_label,
                passed: false,
                detail: "unavailable: region matched no vertices".to_string(),
                errors: vec!["region predicate matched nothing — check region bounds".to_string()],
            });
            continue;
        }
        let mut dominant_in_set = 0_usize;
        let mut secondary_in_set = 0_usize;
        let mut leaks: HashMap<&str, usize> = HashMap::new();
        for &index in &indices {
            let row = &weights.per_vertex[index];
            let dominant = row.first().filter(|influence| influence.weight > 1e-6);
            let dominant_name = dominant
                .and_then(|influence| weights.palette.get(influence.bone as usize))
                .map(String::as_str);
            if dominant_name.is_some_and(|name| expected_set.contains(name)) {
                dominant_in_set += 1;
            } else if row.iter().any(|influence| {
                influence.weight > 1e-6
                    && weights
                        .palette
                        .get(influence.bone as usize)
                        .is_some_and(|name| expected_set.contains(name.as_str()))
            }) {
                secondary_in_set += 1;
            } else if let Some(name) = dominant_name {
                *leaks.entry(name).or_default() += 1;
            }
        }
        let fraction = dominant_in_set as f32 / indices.len() as f32;
        let mut leak_ranked: Vec<(String, usize)> = leaks
            .into_iter()
            .map(|(name, count)| (name.to_string(), count))
            .collect();
        leak_ranked.sort_by(|a, b| b.1.cmp(&a.1));
        let leak_text = if leak_ranked.is_empty() {
            "none".to_string()
        } else {
            leak_ranked
                .iter()
                .take(3)
                .map(|(name, count)| {
                    format!(
                        "{name} {:.1}%",
                        *count as f32 * 100.0 / indices.len() as f32
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        checks.push(StructureCheck {
            label: region.check_label,
            passed: fraction >= REGION_PASS_FRACTION,
            detail: format!(
                "{} verts; dominant {}/{} ({:.1}%), secondary-only {}, zero/foreign {}; leaks: {}",
                indices.len(),
                dominant_in_set,
                indices.len(),
                fraction * 100.0,
                secondary_in_set,
                indices
                    .len()
                    .saturating_sub(dominant_in_set + secondary_in_set),
                leak_text
            ),
            errors: Vec::new(),
        });
    }

    let deform: Vec<_> = skeleton.bones.iter().filter(|b| b.deform).collect();
    if let Some(bands) = LegBands::new(&deform) {
        let names: Vec<_> = weights.palette.iter().map(|n| BoneName::parse(n)).collect();
        for (side, label) in ["left leg isolation", "right leg isolation"]
            .into_iter()
            .enumerate()
        {
            let mut leak = 0.0_f32;
            let mut thigh = 1.0_f32;
            let mut follow = 1.0_f32;
            let mut samples = 0;
            for (p, row) in mesh.positions.iter().zip(&weights.per_vertex) {
                let dx = (p.x - bands.center) * if side == 0 { 1.0 } else { -1.0 };
                if dx <= 0.065 * bands.length {
                    continue;
                }
                let sum = |bones: &[BoneName]| {
                    row.iter()
                        .filter(|i| {
                            names
                                .get(i.bone as usize)
                                .is_some_and(|n| n.is_some_and(|b| bones.contains(&b)))
                        })
                        .map(|i| i.weight)
                        .sum::<f32>()
                };
                leak = leak.max(sum(&LEGS[1 - side]));
                let down = (bands.hip - p.z) / bands.length;
                if down >= 0.30 {
                    follow = follow.min(sum(&LEGS[side]));
                }
                if (0.35..=0.90).contains(&down) {
                    samples += 1;
                    thigh = thigh.min(sum(&LEGS[side][..1]));
                }
            }
            checks.push(StructureCheck {
                label,
                passed: samples > 0 && leak <= 1e-6 && thigh >= 0.90 && follow >= 0.9999,
                detail: format!("opposite max {leak:.7}, mid-thigh min {thigh:.5} ({samples} verts), chain min {follow:.5}"),
                errors: Vec::new(),
            });
        }
    }

    // 8. P2-6: skin next to each brow segment must carry that brow's weight.
    //    Otherwise brow_down moves the eyebrow strips like stickers.
    let brow_indices: std::collections::HashSet<u16> = weights
        .palette
        .iter()
        .enumerate()
        .filter(|(_, name)| matches!(name.as_str(), "brow_l" | "brow_r"))
        .map(|(index, _)| index as u16)
        .collect();
    let brow_segments: Vec<(Vec3, Vec3)> = skeleton
        .bones
        .iter()
        .filter(|bone| matches!(bone.name.as_str(), "brow_l" | "brow_r"))
        .map(|bone| (bone.head, bone.tail))
        .collect();
    let mut near_brow = 0_usize;
    let mut following = 0_usize;
    for (index, point) in mesh.positions.iter().enumerate() {
        let near = brow_segments.iter().any(|(head, tail)| {
            let axis = *tail - *head;
            let length_sq = axis.length_squared();
            if length_sq < 1e-10 {
                return false;
            }
            let t = ((*point - *head).dot(axis) / length_sq).clamp(0.0, 1.0);
            point.distance(*head + axis * t) <= 0.06 * skeleton.character_height / 7.0
        });
        if !near {
            continue;
        }
        near_brow += 1;
        if weights.per_vertex[index]
            .iter()
            .any(|influence| influence.weight > 1e-4 && brow_indices.contains(&influence.bone))
        {
            following += 1;
        }
    }
    let brow_fraction = if near_brow == 0 {
        0.0
    } else {
        following as f32 / near_brow as f32
    };
    checks.push(StructureCheck {
        label: "brow skin follows brow bones",
        passed: near_brow >= 20 && brow_fraction >= 0.6,
        detail: if brow_segments.is_empty() {
            "unavailable: no brow bones".into()
        } else if near_brow == 0 {
            "unavailable: no vertices in brow region".into()
        } else {
            format!("{following}/{near_brow} head-shell verts near brow carry a brow weight")
        },
        errors: if near_brow >= 20 && brow_fraction >= 0.6 {
            Vec::new()
        } else {
            vec!["brow weight band is missing or too narrow".to_string()]
        },
    });

    // 9. P2-7 hand weight hygiene: fingers must not smear into each other
    //    (cross-finger weight is only allowed on the narrow seam fabric between
    //    touching fingers), and the hand↔finger transition must not be a hard
    //    0/1 cut. Both limits scale with the geometry, not with this asset.
    for left in [true, false] {
        let suffix = if left { "_l" } else { "_r" };
        let hand_name = if left {
            BoneName::HandL.as_str()
        } else {
            BoneName::HandR.as_str()
        };
        let Some(hand_index) = weights.palette.iter().position(|name| name == hand_name) else {
            continue;
        };
        let mut finger_order: Vec<String> = Vec::new();
        let mut finger_segments: HashMap<String, [Option<u16>; 3]> = HashMap::new();
        for (name, _, _) in crate::skeleton::finger_bone_segments() {
            let Some(stem) = name.strip_suffix(suffix) else {
                continue;
            };
            let Some((finger, segment)) = stem.rsplit_once('_') else {
                continue;
            };
            let segment = match segment {
                "01" => 0_usize,
                "02" => 1,
                "03" => 2,
                _ => continue,
            };
            let Some(palette_index) = weights.palette.iter().position(|entry| entry == name) else {
                continue;
            };
            let entry = finger_segments
                .entry(finger.to_string())
                .or_insert_with(|| {
                    finger_order.push(finger.to_string());
                    [None; 3]
                });
            entry[segment] = Some(palette_index as u16);
        }
        let mut bone_owner: HashMap<u16, (usize, usize)> = HashMap::new();
        let mut side_bones: std::collections::HashSet<u16> = std::collections::HashSet::new();
        side_bones.insert(hand_index as u16);
        for (chain, finger) in finger_order.iter().enumerate() {
            let Some(slots) = finger_segments.get(finger) else {
                continue;
            };
            for (segment, slot) in slots.iter().enumerate() {
                if let Some(bone) = slot {
                    bone_owner.insert(*bone, (chain, segment));
                    side_bones.insert(*bone);
                }
            }
        }
        if bone_owner.is_empty() {
            continue;
        }
        let mask: Vec<bool> = weights
            .per_vertex
            .iter()
            .map(|slot| slot[0].weight > 1e-6 && side_bones.contains(&slot[0].bone))
            .collect();
        let hand_weight = |vertex: usize| -> f32 {
            weights.per_vertex[vertex]
                .iter()
                .filter(|influence| influence.weight > 0.0 && influence.bone == hand_index as u16)
                .map(|influence| influence.weight)
                .sum()
        };
        let mut finger_dominant = 0_usize;
        let mut cross_sum = 0.0_f64;
        let mut over_005 = 0_usize;
        let mut over_020 = 0_usize;
        let mut cross_max = 0.0_f32;
        let mut max_chains = 0_usize;
        for vertex in 0..weights.per_vertex.len() {
            if !mask[vertex] {
                continue;
            }
            let slot = weights.per_vertex[vertex];
            let Some(&(own_chain, _)) = bone_owner.get(&slot[0].bone) else {
                continue;
            };
            finger_dominant += 1;
            let mut cross = 0.0_f32;
            let mut chains: Vec<usize> = Vec::new();
            for influence in slot.iter() {
                if influence.weight <= 1e-6 {
                    continue;
                }
                let Some(&(chain, _)) = bone_owner.get(&influence.bone) else {
                    continue;
                };
                if !chains.contains(&chain) {
                    chains.push(chain);
                }
                if chain != own_chain {
                    cross += influence.weight;
                }
            }
            cross_sum += cross as f64;
            over_005 += usize::from(cross > 0.05);
            over_020 += usize::from(cross > 0.20);
            cross_max = cross_max.max(cross);
            max_chains = max_chains.max(chains.len());
        }
        let mean_cross = if finger_dominant > 0 {
            (cross_sum / finger_dominant as f64) as f32
        } else {
            0.0
        };
        let share_005 = if finger_dominant > 0 {
            over_005 as f32 / finger_dominant as f32
        } else {
            0.0
        };
        let share_020 = if finger_dominant > 0 {
            over_020 as f32 / finger_dominant as f32
        } else {
            0.0
        };
        let cross_ok = finger_dominant >= 20
            && mean_cross <= 0.05
            && share_005 <= 0.20
            && share_020 <= 0.12
            && max_chains <= 3;
        checks.push(StructureCheck {
            label: if left {
                "hand cross-finger weights left"
            } else {
                "hand cross-finger weights right"
            },
            passed: cross_ok,
            detail: if finger_dominant==0 {"unavailable: no dominant finger samples".into()}else{format!(
                "{finger_dominant} finger verts; mean cross {mean_cross:.4} (≤0.05), >0.05 {:.1}% (≤20%), >0.20 {:.1}% (≤12%), max {cross_max:.3}, chains/vertex {max_chains} (≤3)",
                share_005 * 100.0,
                share_020 * 100.0
            )},
            errors: Vec::new(),
        });
        let mut region_triangles = 0_usize;
        let mut seam_triangles = 0_usize;
        for triangle in &mesh.triangles {
            let vertices = [
                triangle[0] as usize,
                triangle[1] as usize,
                triangle[2] as usize,
            ];
            if !vertices.iter().all(|&vertex| mask[vertex]) {
                continue;
            }
            region_triangles += 1;
            let has_pure_hand = vertices.iter().any(|&vertex| hand_weight(vertex) >= 0.99);
            let has_half_finger = vertices.iter().any(|&vertex| {
                1.0 - hand_weight(vertex) >= 0.5
                    && bone_owner.contains_key(&weights.per_vertex[vertex][0].bone)
            });
            if has_pure_hand && has_half_finger {
                seam_triangles += 1;
            }
        }
        let seam_ok = region_triangles > 0 && seam_triangles * 200 <= region_triangles;
        checks.push(StructureCheck {
            label: if left { "hand-finger seam left" } else { "hand-finger seam right" },
            passed: seam_ok,
            detail: if region_triangles==0 {"unavailable: no hand triangles".into()}else{format!(
                "{seam_triangles}/{region_triangles} hand-region triangles jump pure hand (≥0.99) → finger (≥0.5); need ≤0.5%"
            )},
            errors: Vec::new(),
        });
    }

    // 10. P1-2 修正：下颌影响域。下颌骨段（髁突 → 下巴）穿过颅骨内部，通用
    //     求解器会把后脑勺、耳后、颈后、上胸口一起判给下颌——实测头壳 59% 的
    //     顶点被下颌主导。闸门按三条几何边界收权，这里用同一组边界复核。
    if let Some(region) = weights.jaw_region {
        if let Some(jaw_index) = weights
            .palette
            .iter()
            .position(|name| name == BoneName::Jaw.as_str())
        {
            let weight_of = |vertex: usize| -> f32 {
                weights.per_vertex[vertex]
                    .iter()
                    .filter(|influence| influence.bone as usize == jaw_index)
                    .map(|influence| influence.weight)
                    .sum()
            };
            let mut carriers = 0_usize;
            let mut behind = 0_usize;
            let mut below = 0_usize;
            let mut above = 0_usize;
            let mut dominant_above = 0_usize;
            for (vertex, point) in mesh.positions.iter().enumerate() {
                let weight = weight_of(vertex);
                if weight <= 1e-6 {
                    continue;
                }
                carriers += 1;
                // 髁突平面之后是颅骨 / 耳 / 颈后。
                if point.y > region.condyle.y + region.band {
                    behind += 1;
                }
                // 下巴骨点以下是颈 / 喉 / 胸口。
                if point.z < region.chin.z - region.band {
                    below += 1;
                }
                // 口裂缝线以上是上颌（脸颊 / 额头 / 后脑勺）。缝线只实测到嘴角，
                // 横向外推会往上飘约一个过渡带，所以上界留两个过渡带的余量。
                if let Some(mouth_line) = region.mouth_line_z {
                    if weight > 0.1 && point.z > mouth_line + 2.0 * region.band {
                        above += 1;
                    }
                    if weights.per_vertex[vertex][0].bone as usize == jaw_index
                        && point.z > mouth_line + region.band
                    {
                        dominant_above += 1;
                    }
                }
            }
            checks.push(StructureCheck {
                label: "jaw stays inside the mandible region",
                passed: carriers > 0 && behind == 0 && below == 0 && above == 0 && dominant_above == 0,
                detail: if carriers == 0 {"unavailable: no jaw carriers".into()} else {format!(
                    "{carriers} weighted verts; behind condyle {behind}, below chin {below}, above mouth line {above}, jaw-dominant above mouth line {dominant_above}"
                )},
                errors: Vec::new(),
            });

            // 下巴必须跟下颌：下巴骨点附近的皮肤要带满下颌权重，否则张嘴时下巴不动。
            let radius = region.condyle.distance(region.chin) * 0.25;
            let mut chin_verts = 0_usize;
            let mut chin_following = 0_usize;
            let mut chin_min = 1.0_f32;
            for (vertex, point) in mesh.positions.iter().enumerate() {
                if point.distance(region.chin) > radius {
                    continue;
                }
                chin_verts += 1;
                let weight = weight_of(vertex);
                chin_min = chin_min.min(weight);
                if weight >= 0.8 {
                    chin_following += 1;
                }
            }
            checks.push(StructureCheck {
                label: "chin follows the jaw",
                passed: chin_verts > 0 && chin_following * 100 >= chin_verts * 90,
                detail: if chin_verts==0 {"unavailable: no chin samples".into()}else{format!(
                    "{chin_following}/{chin_verts} verts within {radius:.3} of the chin carry jaw ≥ 0.8 (min {chin_min:.3})"
                )},
                errors: Vec::new(),
            });
        }
    }

    StructureReport { checks }
}
