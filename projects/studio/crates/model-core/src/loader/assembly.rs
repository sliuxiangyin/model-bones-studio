use super::*;

pub(super) fn read_with_partition(
    path: &Path,
    strategy: Strategy<'_>,
    manual: Option<partition::Record>,
) -> Result<(LoadedCharacter, gltf::Gltf)> {
    let scene = read_scene(path, manual.is_none())?;
    let initial_signature = manual.is_none().then(|| partition::signature(&scene));
    if let Some(record) = &manual {
        record.validate(&scene, true).context(partition::NeedsPartition)?;
    }
    let SceneInput {
        gltf,
        mut vertices,
        indices,
        mut parts,
        components,
        mut body_points,
        mut body_triangles,
        mut body_ranges,
    } = scene;
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for vertex in &vertices {
        let p = Vec3::from_array(vertex.position);
        min = min.min(p);
        max = max.max(p);
    }
    let center = (min + max) * 0.5;
    let radius = (max - min).length() * 0.5;
    // P2-0/P2-1: 部件分类要在解权重之前完成——面部权重规则要用牙齿几何来
    // 划分上下唇，绑定表也要用同一份分类结果。
    let part_geometry: Vec<PartGeometry> = parts
        .iter()
        .map(|part| {
            PartGeometry::from_scene_bounds(
                part.node.clone(),
                part.primitive,
                part.index_count / 3,
                part.min,
                part.max,
            )
        })
        .collect();
    let body_part = parts
        .iter()
        .enumerate()
        .find(|(i, part)| manual.as_ref().map_or(part.is_body, |m| m.body[*i]))
        .context("主体缺少三角面").context(partition::NeedsPartition)?
        .1;
    let part_signature = part_classification_signature(&part_geometry);
    let mut classifications = crate::face::parts::classify_body(&part_geometry, &body_part.node);
    restore_part_classifications(path, &part_signature, &mut classifications);
    if let Some(record) = &manual {
        for (c, &selected) in classifications.iter_mut().zip(&record.body) {
            if selected {
                c.kind = PartKind::Body;
                c.confirmed = true;
                c.note = "人工确认主体".into();
            } else if c.kind == PartKind::Body {
                c.confirmed = false;
            }
        }
    }
    crate::face::parts::apply_body_selection(
        &mut parts,
        &classifications,
        &vertices,
        &indices,
        &mut body_points,
        &mut body_triangles,
        &mut body_ranges,
    ).context(partition::NeedsPartition)?;
    // Body height in the SHA Z-up frame, computed exactly like the landmark
    // generator so draft bones and candidates share one scale reference.
    let mut body_min = Vec3::splat(f32::INFINITY);
    let mut body_max = Vec3::splat(f32::NEG_INFINITY);
    for point in &body_points {
        body_min = body_min.min(*point);
        body_max = body_max.max(*point);
    }
    let height = (body_max.z - body_min.z).max(1e-5);
    if !height.is_finite() || height <= 1e-5 || body_triangles.is_empty() {
        return Err(anyhow!("主体高度无效或缺少三角面")).context(partition::NeedsPartition);
    }
    let body_mesh = Arc::new(BodyMesh {
        positions: body_points,
        triangles: body_triangles,
    });
    let body_points = &body_mesh.positions;
    let signature = crate::hand_bones::vertex_signature(body_points);
    let propose = |hints: &CoarseRegions| {
        let mut landmarks = propose_t_pose_landmarks(body_points);
        for point in &mut landmarks {
            if let Some(p) = hints.recover_anchor(point.id, point.position) {
                point.position = p;
                point.auto_position = p;
            }
        }
        landmarks
    };
    // P2-7：手部 21 点来自 GLB 旁的 sidecar（`--bake-hands` 烘焙）。缺失/过期
    // 就不加指骨——宁可少 30 根骨，也不拿估算坐标冒充实测关节。
    let (mut hands, hand_note) = crate::hand_bones::load_sidecar(path, signature);
    if let Some(set) = &mut hands {
        for hand in [&mut set.left, &mut set.right].into_iter().flatten() {
            hand_fit::center_joints(hand, body_points, &body_mesh.triangles);
        }
    }
    // Bootstrap only. Both initial and subsequent loads build the final rig from the same labels.
    let labels = if let Some(record) = &manual {
        record.selected_labels(&parts)
    } else {
        crate::arp::binding_store::report(path, "正在识别身体分区");
        let hints = CoarseRegions::prepare(path, &body_mesh, signature);
        let mut seed = propose(&hints);
        let mut seed_hands = hands.clone();
        hand_markers::restore(path, signature, &mut seed, &mut seed_hands)?;
        let rig = generate_draft_skeleton(&seed, height, seed_hands.as_ref())
            .map_err(anyhow::Error::msg)?;
        BodyRegionMap::detect(&hints, &body_mesh, &rig).labels
    };
    let coarse_regions = Arc::new(CoarseRegions::from_labels(&body_mesh, &labels));
    let mut landmarks = propose(&coarse_regions);
    hand_markers::restore(path, signature, &mut landmarks, &mut hands)?;
    let skeleton = Arc::new(
        generate_draft_skeleton(&landmarks, height, hands.as_ref()).map_err(anyhow::Error::msg)?,
    );
    // P1-2: simplified auto weights for the body mesh only. The solver is
    // behind `WeightSolver` so a diffusion solver can replace it later
    // without touching this call site.
    crate::face::parts::refine_bindings(&part_geometry, &mut classifications, &landmarks);
    // 头壳（焊接后）：面部骨与口裂曲线都在它上面推导，只算一次。
    let shell = head_shell(&parts, &vertices, &indices);
    // P2-1: 口裂分区靠实测的两条唇缘曲线；拿不到就退回下牙顶面的高度阈值。
    let mouth_sheet = lower_teeth_geometry(&part_geometry, &classifications).and_then(|lower| {
        let shell = shell.as_ref()?;
        let window = LipWindow::from_lower_teeth(lower.min, lower.max);
        // 下牙包围盒中心 = 下颌侧参考点：唇缘定向靠它保证负侧恒为下颌侧。
        let jaw_reference = (lower.min + lower.max) * 0.5;
        let front_limit = face_front_limit(lower.min.y, lower.max.y);
        let points = crate::face::faceit::load(path).unwrap_or_else(|error| {
            eprintln!("FaceIt lip constraints unavailable: {error}");
            None
        });
        MouthSheet::build_guided(
            &shell.mesh,
            &window,
            lower.min.x,
            lower.max.x,
            jaw_reference,
            front_limit,
            points.as_deref(),
        )
    });
    // P2-6: 眉骨要进权重调色板，所以面部骨必须在通用求解器之前补进骨架；
    // 否则 `brow_l/r` 不在 palette 里，眉周权重带无从写起。
    let mut skeleton = skeleton.as_ref().clone();
    let brow_meshes = brow_meshes(&parts, &vertices, &classifications);
    let (facial_specs, mut lid_bands) = derive_face_bones(
        shell.as_ref().map(|shell| &shell.mesh),
        &part_geometry,
        &classifications,
        &brow_meshes,
    );
    // Boundary loops can be traversed either way. Fix the projection order so
    // reversing a segment cannot change the last bits of eyelid weights.
    for band in &mut lid_bands {
        if let (Some(a), Some(b)) = (band.arc.first(), band.arc.last()) {
            if a.to_array().map(f32::to_bits) > b.to_array().map(f32::to_bits) {
                band.arc.reverse();
            }
        }
    }
    let facial_bones = facial_specs.clone();
    crate::skeleton::append_facial_bones(&mut skeleton, &facial_specs);
    // C3: 眼球骨原先落在 landmark 估的点（`center_x ± width*0.036`），绕它转
    // 等于让眼珠在眼窝里打滑。这里把它挪到眼球部件包围盒中心——和上睑骨用的
    // 是同一个球心，眨眼与转眼才绕同一根轴。
    let eye_pivots =
        relocate_eye_pivots(&mut skeleton, &part_geometry, &classifications, &landmarks);
    let regions = BodyRegionMap::from_labels(labels, &body_mesh, &skeleton)?;
    if let Some(key) = initial_signature {
        partition::initialize(path, key, &parts, vertices.len(), &regions.labels)?;
    }
    let binding::Bound {
        weights: solved_weights,
        hands: hand_rebuilt,
        source_rig,
    } = BindingInputs {
        regions: Some(&regions),
        mesh: &body_mesh,
        skeleton: &skeleton,
        geometry: &part_geometry,
        classes: &classifications,
        ranges: &body_ranges,
        sheet: mouth_sheet.as_ref(),
        welded: shell.as_ref().map(|shell| shell.raw_to_welded.as_slice()),
        facial: &facial_specs,
        parts: &parts,
        landmarks: &landmarks,
    }
    .bind(strategy, &gltf, &mut vertices, &indices)?;
    let original = source_rig.is_some();
    let skeleton = Arc::new(source_rig.unwrap_or(skeleton));
    let mut weights = Arc::new(solved_weights);
    // P1-3: backfill skin attributes on the body vertices. Non-body meshes
    // keep their root binding so un-bound parts stay at their bind pose.
    anyhow::ensure!(
        skeleton
            .bones
            .first()
            .is_some_and(|bone| bone.name == BoneName::Root.as_str()),
        "skeleton does not start with the root bone"
    );
    let rig_bind = RigBind::build(&skeleton);
    let palette_to_bone = crate::pose::palette_to_bone_indices(&rig_bind, &weights);
    // P2-0: classify the non-body parts and bind the confirmed ones rigidly.
    // A part whose classification is not confirmed keeps the previous root
    // binding: the baseline requires the user to confirm a category whose
    // confidence is insufficient, so guessing here would be wrong.
    // P2-2: derive the four SHA 1.1 face bones from the mesh itself, then
    // append them to the draft rig so the brow / lash parts can be bound to
    // them. The derivation runs before bone assignment because it needs the
    // part geometry, and bone assignment needs the finished skeleton.
    let mut classifications = classifications;
    crate::face::assign_bones(&mut classifications, &part_geometry, &skeleton);
    if !original {
        crate::face::parts::bind_shared_eyes(
            &parts,
            &mut classifications,
            &mut vertices,
            &skeleton,
        );
    }
    let bone_index_by_name: HashMap<&str, usize> = skeleton
        .bones
        .iter()
        .enumerate()
        .map(|(index, bone)| (bone.name.as_str(), index))
        .collect();
    // 睫毛不能整块挂一根骨：同一片睫毛网格里既有上睫也有下睫，上睫要跟
    // 上睑骨走、下睫要留在头上。所以睫毛按**顶点**分配：高于睑缘的顶点
    // 归睑骨，其余归 head。
    let mut lash_splits: Vec<(String, usize, f32, f32)> = Vec::new();
    for (index, entry) in classifications.iter().enumerate() {
        if original || !entry.confirmed {
            continue;
        }
        let Some(bone_name) = entry.bone.as_deref() else {
            continue;
        };
        let Some(&bone_index) = bone_index_by_name.get(bone_name) else {
            continue;
        };
        let Some(part) = parts
            .iter()
            .find(|part| part.node == entry.node && part.primitive == entry.primitive)
        else {
            continue;
        };
        if entry.kind == PartKind::Lash {
            // 睑缘高度取**孔环自身 z 的中位数**：上睑弧与下睑弧的分界。
            // 不能用上睑骨的高度——铰链轴过眼球球心，比孔缘中心高。
            let lid_name = if part_geometry[index].center().x > 0.0 {
                BoneName::LidUpperL.as_str()
            } else {
                BoneName::LidUpperR.as_str()
            };
            let lid_z = lid_bands
                .iter()
                .find(|band| band.bone.as_str() == lid_name)
                .map(|band| band.median_z)
                .or_else(|| skeleton.bone(lid_name).map(|bone| bone.head.z));
            let Some(lid_z) = lid_z else { continue };
            lash_splits.push((
                entry.node.clone(),
                part.primitive,
                lid_z,
                part_geometry[index].center().x,
            ));
            continue;
        }
        if entry.kind == PartKind::Tongue {
            // A3：舌头软权重带。舌根 100% 随 jaw，向舌尖衰减到 60% jaw + 40%
            // head，让舌头在张嘴时根部跟随下颌、尖部略滞后，而不是整块刚性翻转。
            if let Some(&head_index) = bone_index_by_name.get(BoneName::Head.as_str()) {
                let span_z = (part.max.z - part.min.z).max(1e-6);
                for offset in 0..part.vertex_count {
                    let vertex = &mut vertices[part.vertex_start + offset];
                    // GLB 是 Y-up：+Z 朝前。舌根在口腔后方（z 小），舌尖朝前（z 大）。
                    let t = ((vertex.position[2] - part.min.z) / span_z).clamp(0.0, 1.0);
                    let jaw_w = 1.0 - 0.4 * t;
                    vertex.joints = [bone_index as u32, head_index as u32, 0, 0];
                    vertex.weights = [jaw_w, 1.0 - jaw_w, 0.0, 0.0];
                }
            }
            continue;
        }
        for offset in 0..part.vertex_count {
            let vertex = &mut vertices[part.vertex_start + offset];
            vertex.joints = [bone_index as u32; 4];
            vertex.weights = [1.0, 0.0, 0.0, 0.0];
        }
    }
    // 睫毛逐顶点绑定：上睫跟睑骨，下睫跟头。
    for (node, primitive, lid_z, center_x) in &lash_splits {
        let Some(part) = parts
            .iter()
            .find(|part| &part.node == node && part.primitive == *primitive)
        else {
            continue;
        };
        let lid_name = if *center_x > 0.0 {
            BoneName::LidUpperL.as_str()
        } else {
            BoneName::LidUpperR.as_str()
        };
        let Some(&lid_index) = bone_index_by_name.get(lid_name) else {
            continue;
        };
        let Some(&head_index) = bone_index_by_name.get(BoneName::Head.as_str()) else {
            continue;
        };
        for offset in 0..part.vertex_count {
            let vertex = &mut vertices[part.vertex_start + offset];
            let sha = glb_point_to_sha(Vec3::from_array(vertex.position));
            // B3：睑缘附近做 lid↔head 渐变，不再按 median_z 一刀切。
            let lid_w = smoothstep(*lid_z - LASH_BLEND, *lid_z + LASH_BLEND, sha.z);
            if lid_w <= 1e-4 {
                vertex.joints = [head_index as u32; 4];
                vertex.weights = [1.0, 0.0, 0.0, 0.0];
            } else if lid_w >= 1.0 - 1e-4 {
                vertex.joints = [lid_index as u32; 4];
                vertex.weights = [1.0, 0.0, 0.0, 0.0];
            } else {
                vertex.joints = [lid_index as u32, head_index as u32, 0, 0];
                vertex.weights = [lid_w, 1.0 - lid_w, 0.0, 0.0];
            }
        }
    }
    for (base, count, body_base) in &body_ranges {
        for offset in 0..*count {
            let influences = &weights.per_vertex[body_base + offset];
            let vertex = &mut vertices[*base as usize + offset];
            for (slot, influence) in influences.iter().enumerate() {
                vertex.joints[slot] = palette_to_bone[influence.bone as usize] as u32;
                vertex.weights[slot] = influence.weight;
            }
        }
    }
    // P2-2 修正：上睑权重带。睑皮不是独立网格，它就在头壳里——眨眼靠的是
    // 头壳顶点的权重带上睑骨，而不是靠刚性挂接的睫毛。
    if let Some((base, count, body_base)) = body_ranges.first().copied().filter(|_| !original) {
        for band in &lid_bands {
            let Some(&lid_index) = bone_index_by_name.get(band.bone.as_str()) else {
                continue;
            };
            for offset in 0..count {
                let Some(point) = body_mesh.positions.get(body_base + offset).copied() else {
                    break;
                };
                let weight = band.weight(point);
                if weight <= 1e-4 {
                    continue;
                }
                let vertex = &mut vertices[base as usize + offset];
                let mut merged: Vec<(u32, f32)> = Vec::with_capacity(5);
                for slot in 0..4 {
                    if vertex.weights[slot] > 0.0 {
                        merged.push((vertex.joints[slot], vertex.weights[slot] * (1.0 - weight)));
                    }
                }
                merged.push((lid_index as u32, weight));
                merged.sort_by(|a, b| b.1.total_cmp(&a.1));
                merged.truncate(4);
                let sum: f32 = merged.iter().map(|entry| entry.1).sum();
                if sum <= 0.0 {
                    continue;
                }
                for slot in 0..4 {
                    match merged.get(slot) {
                        Some((bone, value)) => {
                            vertex.joints[slot] = *bone;
                            vertex.weights[slot] = *value / sum;
                        }
                        None => {
                            vertex.joints[slot] = 0;
                            vertex.weights[slot] = 0.0;
                        }
                    }
                }
            }
        }
    }
    // B2：下睑带。下睑皮肤给上睑骨（铰链骨）**正**权重——眼睑开合绕同一根
    // 过眼球球心的横轴，下睑在轴下方，跟着铰链骨转就自然上抬（反向运动是
    // 旋转自带的，不是负权重给的）。峰值在下睑缘，向下衰减，内外眦 taper 到 0。
    if let Some((base, count, body_base)) = body_ranges.first().copied().filter(|_| !original) {
        for band in &lid_bands {
            let Some(&lid_index) = bone_index_by_name.get(band.bone.as_str()) else {
                continue;
            };
            for offset in 0..count {
                let Some(point) = body_mesh.positions.get(body_base + offset).copied() else {
                    break;
                };
                let weight = band.lower_weight(point);
                if weight <= 1e-4 {
                    continue;
                }
                let vertex = &mut vertices[base as usize + offset];
                let mut merged: Vec<(u32, f32)> = Vec::with_capacity(5);
                for slot in 0..4 {
                    if vertex.weights[slot] > 0.0 {
                        merged.push((vertex.joints[slot], vertex.weights[slot] * (1.0 - weight)));
                    }
                }
                merged.push((lid_index as u32, weight));
                merged.sort_by(|a, b| b.1.total_cmp(&a.1));
                merged.truncate(4);
                let sum: f32 = merged.iter().map(|entry| entry.1).sum();
                if sum <= 0.0 {
                    continue;
                }
                for slot in 0..4 {
                    match merged.get(slot) {
                        Some((bone, value)) => {
                            vertex.joints[slot] = *bone;
                            vertex.weights[slot] = *value / sum;
                        }
                        None => {
                            vertex.joints[slot] = 0;
                            vertex.weights[slot] = 0.0;
                        }
                    }
                }
            }
        }
    }
    // 手绘层最后应用，自动绑定缓存始终只含求解结果。
    painted::apply(
        path,
        &body_mesh,
        &skeleton,
        &body_ranges,
        &mut vertices,
        &mut weights,
        None,
    )?;
    let head_shell = body_ranges
        .first()
        .copied()
        .map(|(gpu_base, count, body_base)| ShellRange {
            gpu_base: gpu_base as usize,
            count,
            body_base,
        });
    let display_regions = Arc::new(regions);
    let face_options = dental::resolve(
        face_options(path, &part_signature),
        &gltf.document,
        &parts,
        &classifications,
        &vertices,
        &indices,
    );
    if !original {
        dental::bind_combined(&face_options, &parts, &classifications, &skeleton, &mut vertices)?;
    }
    Ok((
        LoadedCharacter {
            full_skin: Default::default(),
            face_options,
            regions: (!original).then(|| display_regions.clone()),
            display_regions,
            coarse_regions,
            vertices,
            indices,
            components,
            landmarks,
            skeleton,
            body_mesh,
            weights,
            center,
            radius: radius.max(0.01),
            parts,
            classifications,
            part_signature,
            facial_bones,
            eye_pivots,
            lid_bands,
            head_shell,
            mouth_sheet,
            hands,
            hand_note,
            hand_rebuilt,
        },
        gltf,
    ))
}
