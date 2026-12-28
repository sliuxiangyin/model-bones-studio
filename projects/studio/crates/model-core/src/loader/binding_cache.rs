//! Cache the final body palette weights after all local rules. Per-part and
//! eyelid vertex bindings still run through the same assembly on every load.
use super::*;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::time::Instant;

mod storage;
#[cfg(test)]
mod tests;

// Bump when changing solver / local rule semantics or how their inputs are derived.
const RULES_VERSION: u32 = 7;

type Binding = (SkinWeights, (usize, usize));

pub(super) enum Strategy<'a> {
    Selected(&'a BindingMode),
    Rebuild(&'a BindingMode),
    Profile(&'a mut WeightTiming),
    Custom(&'a dyn WeightSolver),
}

pub(super) struct BindingInputs<'a> {
    pub regions: Option<&'a BodyRegionMap>,
    pub mesh: &'a BodyMesh,
    pub skeleton: &'a DraftSkeleton,
    pub geometry: &'a [PartGeometry],
    pub classes: &'a [PartClassification],
    pub ranges: &'a [(u32, usize, usize)],
    pub sheet: Option<&'a MouthSheet>,
    pub welded: Option<&'a [u32]>,
    pub facial: &'a [FacialBoneSpec],
    pub parts: &'a [MeshPart],
    pub landmarks: &'a [LandmarkCandidate],
}

fn directory() -> Option<PathBuf> {
    use std::env::var_os;
    if var_os("MODEL_BONES_DISABLE_BINDING_CACHE").is_some() {
        return None;
    }
    if let Some(dir) = var_os("MODEL_BONES_BINDING_CACHE_DIR") {
        return (!dir.is_empty()).then(|| PathBuf::from(dir));
    }
    // 缓存归入当前工程的工作目录，可随时重建；不再写用户目录。
    let project = crate::project::current().ok()?;
    Some(project.group(crate::project::Group::Cache).join("bindings"))
}

impl BindingInputs<'_> {
    pub(super) fn bind(
        &self,
        strategy: Strategy<'_>,
        file: &gltf::Gltf,
        vertices: &mut [Vertex],
        indices: &[u32],
    ) -> Result<binding::Bound> {
        let (weights, hands) = match strategy {
            Strategy::Profile(timing) => {
                self.solve(&NearestSegmentSolver::default(), Some(timing), false)?
            }
            Strategy::Custom(custom) => self.solve(custom, None, true)?,
            Strategy::Selected(mode) => return self.select(mode, file, vertices, indices, false),
            Strategy::Rebuild(mode) => return self.select(mode, file, vertices, indices, true),
        };
        Ok(binding::Bound {
            weights,
            hands,
            source_rig: None,
        })
    }

    pub(super) fn validate_external(&self, weights: &SkinWeights) -> Result<()> {
        storage::validate_weights(self, weights)
    }

    pub(super) fn adaptive(&self, vertices: &[Vertex], indices: &[u32], rebuild: bool) -> Result<Binding> {
        let solver = NearestSegmentSolver::default();
        let Some(dir) = directory() else {
            return self.solve(&solver, None, false);
        };
        let key = self.signature(&solver, vertices, indices);
        let path = dir.join(format!("{key:016x}.mbind"));
        let trace = |event: &str| {
            if std::env::var_os("MODEL_BONES_BINDING_CACHE_TRACE").is_some() {
                eprintln!("[binding-cache] {event} {}", path.display());
            }
        };
        if !rebuild {
            match storage::read(&path, key, self, solver.name()) {
                Ok(binding) => {
                    trace("hit");
                    return Ok(binding);
                }
                Err(error) => trace(&format!("miss ({error})")),
            }
        }
        let result = self.solve(&solver, None, false)?;
        match storage::publish(&path, key, self, &result) {
            Ok(()) => trace("stored"),
            Err(error) => trace(&format!("write skipped ({error})")),
        }
        Ok(result)
    }

    fn solve(
        &self,
        solver: &dyn WeightSolver,
        timing: Option<&mut WeightTiming>,
        custom: bool,
    ) -> Result<Binding> {
        let started = timing.as_ref().map(|_| Instant::now());
        let weights = solver
            .solve(self.mesh, self.skeleton)
            .map_err(anyhow::Error::msg)?;
        let solved = started.map(|_| Instant::now());
        if custom {
            storage::validate_weights(self, &weights)?;
        }
        let result = self.refine(weights);
        if let (Some(out), Some(start), Some(mid)) = (timing, started, solved) {
            out.solve = mid - start;
            out.local_rules = mid.elapsed();
        }
        Ok(result)
    }

    pub(super) fn refine(&self, mut weights: SkinWeights) -> Binding {
        // Restrict the jaw before the lip split. Brows and fingers must be
        // rebuilt after generic smoothing to avoid leaking across regions.
        let floor = head_region_floor(head_shell_part(self.parts), self.mesh, self.landmarks);
        apply_jaw_region_gate(&mut weights, self.mesh, self.skeleton, self.sheet);
        apply_face_weight_rules(
            &mut weights,
            self.mesh,
            self.geometry,
            self.classes,
            self.ranges,
            self.sheet,
            self.welded,
            floor,
        );
        apply_brow_weight_rules(&mut weights, self.mesh, self.facial, self.ranges);
        // Face rules may intentionally rebuild jaw/head influences. Reapply the
        // geometric jaw gate last so those rules cannot reintroduce skull or
        // upper-face jaw carriers.
        apply_jaw_region_gate(&mut weights, self.mesh, self.skeleton, self.sheet);
        let hands = apply_hand_weight_rules(&mut weights, self.mesh, self.skeleton);
        if let Some(map) = self.regions {
            map.constrain(&mut weights);
        }
        (weights, hands)
    }

    // Hash the actual in-memory inputs, including effective sidecar overrides.
    // Reopening source paths here would race edits made during a load.
    fn signature(
        &self,
        solver: &NearestSegmentSolver,
        vertices: &[Vertex],
        indices: &[u32],
    ) -> u64 {
        let mut h = DefaultHasher::new();
        (
            RULES_VERSION,
            solver.name(),
            solver.epsilon_frac.to_bits(),
            solver.falloff_exponent.to_bits(),
            solver.smoothing_passes,
            solver.smoothing_lambda.to_bits(),
            FRONT_FADE.to_bits(),
        )
            .hash(&mut h);
        vertices.len().hash(&mut h);
        for v in vertices {
            h.write(bytemuck::bytes_of(&v.position));
        }
        indices.hash(&mut h);
        self.regions.hash(&mut h);
        // Guidance trims a contiguous interval of deterministic mesh slices.
        self.sheet
            .map(|sheet| {
                let (a, b) = sheet.gap_ends();
                (a.x.to_bits(), b.x.to_bits())
            })
            .hash(&mut h);
        self.ranges.hash(&mut h);
        bytemuck::cast_slice::<_, u8>(&self.mesh.positions).hash(&mut h);
        bytemuck::cast_slice::<_, u8>(&self.mesh.triangles).hash(&mut h);
        self.skeleton.character_height.to_bits().hash(&mut h);
        self.skeleton.bones.len().hash(&mut h);
        for b in &self.skeleton.bones {
            (&b.name, &b.parent, b.deform).hash(&mut h);
            h.write(bytemuck::bytes_of(&[b.head, b.tail]));
            h.write(bytemuck::bytes_of(&b.axes));
        }
        self.parts.len().hash(&mut h);
        for p in self.parts {
            (
                p.source_node,
                &p.node,
                p.primitive,
                p.is_body,
                p.vertex_start,
                p.vertex_count,
                p.index_start,
                p.index_count,
            )
                .hash(&mut h);
            h.write(bytemuck::bytes_of(&[p.min, p.max]));
        }
        for c in self.classes {
            (
                &c.node,
                c.primitive,
                c.kind,
                c.confirmed,
                c.manual,
                &c.bone,
                c.confidence.to_bits(),
            )
                .hash(&mut h);
        }
        self.landmarks.len().hash(&mut h);
        for point in self.landmarks {
            point.id.hash(&mut h);
            h.write(bytemuck::bytes_of(&point.position));
        }
        self.facial.len().hash(&mut h);
        for f in self.facial {
            f.name.as_str().hash(&mut h);
            h.write(bytemuck::bytes_of(&[f.head, f.tail]));
        }
        self.welded.hash(&mut h);
        self.sheet.is_some().hash(&mut h);
        if let Some(sheet) = self.sheet {
            let (left, right) = sheet.gap_ends();
            h.write(bytemuck::bytes_of(&[left, right]));
            for &id in self.welded.unwrap_or_default() {
                h.write_u8(sheet.label(id));
            }
        }
        h.finish()
    }
}
