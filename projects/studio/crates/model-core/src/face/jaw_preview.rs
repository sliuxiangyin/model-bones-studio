//! Skin-only jaw preview generated from the FaceIt jawOpen pose.
use super::{MORPH_WEIGHT_SLOTS, MorphRuntime};
use crate::loader::{MouthKind, MouthPart};
use glam::{Mat4, Vec3};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

pub const SLOT: &str = "__studio_faceit_jaw_v3";

/// 支点变换表长度：9 个网格支点 + 1 个标定支点。
const MOUTH_PIVOTS: usize = 10;

#[derive(Deserialize)]
struct Sample {
    version: u32,
    rest: Vec<[f32; 3]>,
    mapping: Vec<u32>,
    marks: String,
    body: Option<String>,
    // New packages record only the body input actually used by the pivot solver.
    head_depth: Option<f64>,
    lip_sides: Option<String>,
    #[serde(default)]
    grid: Vec<Candidate>,
    rig: String,
    shape: super::super::morph_bake::MorphDelta,
}

/// 口腔部件的刚体跟随数据（侧车 `mouth` 段）。
///
/// 牙齿与舌头是**独立图元**，不在头壳里，所以头壳的形态键 delta 覆盖不到它们；
/// 而 `jaw_preview::route` 又把颌骨旋转清零，改由形态键驱动嘴形——两者相加，
/// 牙齿和舌头就此静止。FaceIt 的语义是「下牙随下颌刚性走、上牙永远不动、
/// 舌头随颌走并能被舌表情单独驱动」，这里复刻前两条。
///
/// 做法：存颌骨「静止 → 摆好」的刚体变换（按支点编号），运行时按幅度因子线性
/// 插值——颌骨的世界矩阵在混合因子 f 处是 (1−f)·M₀ + f·M₁，所以变换也是
/// (1−f)·I + f·R，牙舌的位移就等于 R·p − p。
#[derive(Deserialize)]
struct MouthSection {
    /// 与侧车同一份地标 / 骨网签名，防止拿错模型的口腔数据。
    marks: String,
    rig: String,
    /// 支点表：0..8 = 9 个网格支点，第 9 项 = 标定支点。
    pivots: Vec<PivotEntry>,
    /// 参与联动的口腔部件。上牙不进这张表：FaceIt 里它永远不动。
    parts: Vec<MouthEntry>,
}

/// 一个支点的颌骨运动。
///
/// 存的是**全开口径**的刚体变换与该支点的定标因子：定标后的姿态是二者的
/// 线性组合 (1 − f)·I + f·R。参考文件里记的是定标后的矩阵，拆成这两项才能
/// 复用同一支点下的中间姿态（幅度 1/3、2/3 档）。
#[derive(Deserialize)]
struct PivotEntry {
    /// 4×4 行主序的「静止 → 全开」仿射变换。
    matrix: [f32; 16],
    /// 该支点的定标因子。
    influence: f32,
}

#[derive(Deserialize)]
struct MouthEntry {
    kind: String,
    count: usize,
}

/// 行主序 4×4 → glam 矩阵。
fn row_major(m: &[f32; 16]) -> Mat4 {
    Mat4::from_cols_array_2d(&[
        [m[0], m[4], m[8], m[12]],
        [m[1], m[5], m[9], m[13]],
        [m[2], m[6], m[10], m[14]],
        [m[3], m[7], m[11], m[15]],
    ])
}

/// (1 − f)·I + f·R：颌骨变换在幅度因子 f 处的插值。
///
/// 颌骨的世界矩阵在混合因子 f 处是 (1 − f)·M₀ + f·M₁，所以「静止 → 摆好」的
/// 变换也是 (1 − f)·I + f·R。仿射映射可以相加，线性部分与平移列分开算。
fn blend(factor: f32, base: &Mat4) -> Mat4 {
    let b = base.to_cols_array_2d();
    let mut out = [[0f32; 4]; 4];
    for col in 0..3 {
        for row in 0..3 {
            out[col][row] = factor * b[col][row];
        }
        out[col][col] += 1.0 - factor;
    }
    for row in 0..3 {
        out[3][row] = factor * b[3][row];
    }
    out[3][3] = 1.0;
    Mat4::from_cols_array_2d(&out)
}

/// 校验过的口腔刚体数据。
struct Mouth {
    pivots: Vec<(Mat4, f32)>,
    kinds: Vec<MouthKind>,
    /// 两段中间姿态的颌骨混合因子（幅度文件给出）。
    factors: Vec<f32>,
    /// 自动选中的支点（1 起；0 表示没有自动支点）。
    choice: usize,
}

impl Mouth {
    /// 侧车数据必须与模型当前的口腔部件对得上，否则整份预览作废——
    /// 宁可没有嘴部预览，也不能让牙舌按别的模型的位移乱动。
    fn check(section: &MouthSection, model: &[MouthPart], sample: &Sample) -> Option<Self> {
        if section.marks != sample.marks || section.rig != sample.rig {
            return None;
        }
        if section.pivots.len() != MOUTH_PIVOTS {
            return None;
        }
        let pivots: Vec<(Mat4, f32)> = section
            .pivots
            .iter()
            .map(|entry| (row_major(&entry.matrix), entry.influence))
            .collect();
        if pivots
            .iter()
            .any(|(m, f)| !m.is_finite() || !f.is_finite() || *f <= 0.)
        {
            return None;
        }
        let mut kinds = Vec::new();
        for entry in &section.parts {
            let kind = MouthKind::from_label(&entry.kind)?;
            let part = model.iter().find(|part| part.kind == kind)?;
            if part.vertex_count != entry.count {
                return None;
            }
            kinds.push(kind);
        }
        Some(Self {
            pivots,
            kinds,
            factors: Vec::new(),
            choice: 0,
        })
    }

    /// 槽位的刚体变换。幅度因子对仿射变换做线性插值。
    fn transform(&self, slot: usize, slots: &[(usize, f32)]) -> Mat4 {
        let Some((pivot, factor)) = slots.get(slot).copied() else {
            return Mat4::IDENTITY;
        };
        let Some((base, _)) = self.pivots.get(pivot) else {
            return Mat4::IDENTITY;
        };
        blend(factor, base)
    }
}

#[derive(Deserialize)]
struct Candidate {
    delta: Vec<[f32; 3]>,
}

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
const GRID: [&str; 9] = [
    "__pivot1", "__pivot2", "__pivot3", "__pivot4", "__pivot5", "__pivot6", "__pivot7", "__pivot8",
    "__pivot9",
];

const STEPS: [&str; 2] = ["__jaw_third", "__jaw_two_thirds"];
#[derive(Deserialize)]
struct Amplitude {
    choice: usize,
    poses: Vec<Vec<[f32; 3]>>,
    /// 三个姿态对应的颌骨混合因子：两段中间姿态 + 终点。
    #[serde(default)]
    factors: Vec<f32>,
}
impl Amplitude {
    fn load(file: &Path, grid: &[Candidate]) -> Option<Self> {
        let mut data: Self = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
        let end = &grid.get(data.choice.checked_sub(1)?)?.delta;
        if data.poses.len() != 3
            || data
                .poses
                .iter()
                .any(|p| p.len() != end.len() || p.iter().flatten().any(|v| !v.is_finite()))
        {
            return None;
        }
        let size = end
            .iter()
            .map(|&p| Vec3::from(p).length())
            .fold(0f32, f32::max);
        if size <= 0.
            || data
                .poses
                .pop()?
                .iter()
                .zip(end)
                .any(|(&x, &y)| Vec3::from(x).distance(y.into()) > size * 0.001)
        {
            return None;
        }
        data.factors.pop();
        Some(data)
    }
}

#[path = "jaw_range.rs"]
mod jaw_range;
pub use jaw_range::{LEVELS, decode_native};

pub struct Pivot {
    ranges: Option<jaw_range::Ranges>,
    pub image: std::path::PathBuf,
    pub automatic: Option<usize>,
    pub eight_anchor: bool,
    selected: Arc<AtomicUsize>,
    preference: std::path::PathBuf,
}
impl Pivot {
    pub fn selected(&self) -> usize {
        self.selected.load(Ordering::Relaxed)
    }
    pub fn choose(&self, index: usize) {
        if index <= GRID.len() {
            if Some(index) != self.automatic && self.native_active() { self.set_native(false); }
            self.selected.store(index, Ordering::Relaxed);
        }
    }
    pub fn save(&self) -> std::io::Result<()> {
        let temporary = self.preference.with_extension("choice.tmp");
        let mut value = self.selected().to_string();
        if let Some(level) = self.range().filter(|v| *v != 100) {
            value.push_str(&format!(":{level}"));
        }
        fs::write(&temporary, value)?;
        fs::rename(temporary, &self.preference)
    }
}

pub fn visible(names: &[String]) -> usize {
    if names.last().map(String::as_str) != Some(SLOT) {
        return names.len();
    }
    let mut n = names.len() - 1;
    if n >= 11 && names[n - 2..n].iter().map(String::as_str).eq(STEPS) {
        n -= 2;
    }
    if n >= GRID.len() && names[n - GRID.len()..n].iter().map(String::as_str).eq(GRID) {
        n - GRID.len()
    } else {
        n
    }
}

pub fn select(names: &[String], weights: &mut [f32], index: usize) {
    if (1..=9).contains(&index)
        && weights.len() == names.len()
        && matches!(names.len() - visible(names), 10 | 12)
    {
        weights.swap(names.len() - 1, visible(names) + index - 1);
    }
}

/// Blend absolute FaceIt poses piecewise. The full-open endpoint is shared with the grid.
pub fn pose_weights(amount: f32) -> [f32; 3] {
    let x = amount.clamp(0., 1.) * 3.;
    [1., 2., 3.].map(|k| (1. - (x - k).abs()).max(0.))
}
impl Pivot {
    pub fn apply(&self, names: &[String], weights: &mut [f32]) {
        let index = self.selected();
        select(names, weights, index);
        let base = visible(names);
        if self.automatic == Some(index) && base + 12 == names.len() && weights.len() == names.len()
        {
            let end = base + index - 1;
            let [a, b, c] = pose_weights(weights[end]);
            weights[base + 9] = a;
            weights[base + 10] = b;
            weights[end] = c;
        }
    }
}

pub struct Preview(
    Vec<[f32; 3]>,
    Vec<Candidate>,
    pub Option<Arc<Pivot>>,
    Option<Mouth>,
);

impl Preview {
    pub fn load(
        sidecar: &Path,
        positions: &[Vec3],
        map: &[u32],
        parts: &[MouthPart],
    ) -> Option<Self> {
        let model = sidecar.parent()?.parent()?;
        let independent = model.join("morphs/jaw-native.json");
        if independent.is_file() {
            match jaw_range::independent(model, positions, map) {
                Ok(preview) => return Some(preview),
                Err(error) => eprintln!("独立张嘴包无效 {} {error:#}", independent.display()),
            }
        }
        let key = model.file_name()?.to_str()?;
        let file = model
            .parent()?
            .parent()?
            .join("tests/jaw-preview")
            .join(format!("{key}.json"));
        let bytes = fs::read(&file).ok()?;
        let sample: Sample = serde_json::from_slice(&bytes).ok()?;
        let hash = |path: &str| {
            fs::read(model.join(path)).ok().map(|bytes| {
                Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            })
        };
        // A calibrated pivot also depends on the head landmark from the body project.
        match (sample.version, &sample.body) {
            (3, None) => {}
            (4, Some(_)) if sample.head_depth.is_some() => {
                let bytes = fs::read(model.join("annotations/body-landmarks.json")).ok()?;
                let doc: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
                let depth = doc["points"]
                    .as_array()?
                    .iter()
                    .find(|p| p["id"] == "head")?["sha_position"][1]
                    .as_f64();
                if depth != sample.head_depth {
                    eprintln!("{key} 张嘴预览失效，头部支点深度变化，请重新生成");
                    return None;
                }
            }
            (4, Some(body)) if hash("annotations/body-landmarks.json")? == *body => {}
            _ => {
                eprintln!("{key} 张嘴预览版本或身体标注不匹配，请重新生成");
                return None;
            }
        }
        for (path, expected) in [
            ("annotations/faceit-landmarks.json", Some(&sample.marks)),
            ("rig/faceit-rig.json", Some(&sample.rig)),
            ("annotations/lip-sides.json", sample.lip_sides.as_ref()),
        ] {
            if expected.is_some() && hash(path).as_ref() != expected {
                eprintln!("{key} 张嘴预览失效，{path} 已变化或缺失，请重新生成");
                return None;
            }
        }
        if sample.mapping != map
            || sample.rest.len() != positions.len()
            || sample.shape.name != SLOT
            || sample.shape.deltas.is_empty()
            || sample
                .rest
                .iter()
                .zip(positions)
                .any(|(p, q)| !q.is_finite() || Vec3::from(*p).distance(*q) > 1e-5)
        {
            return None;
        }
        // 口腔数据放在独立文件里：侧车字节一动，幅度包与档位包的文件名签名就失效，
        // 而那两个包是按侧车签名命名的。加口腔数据不能碰侧车本身。
        let mut mouth = match fs::read(file.with_extension("mouth.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<MouthSection>(&bytes).ok())
        {
            Some(section) => Mouth::check(&section, parts, &sample).or_else(|| {
                eprintln!("{key} 牙舌数据不匹配，仅禁用牙舌联动，保留外部嘴型");
                None
            }),
            None => None,
        };
        let mut delta = vec![[0.; 3]; positions.len()];
        for entry in sample.shape.deltas {
            if !Vec3::from(entry.delta).is_finite() {
                return None;
            }
            *delta.get_mut(entry.vertex as usize)? = entry.delta;
        }
        let image = file.with_extension("ear.png");
        let grid = sample.grid;
        if sample.version != 4
            || !image.is_file()
            || grid.len() != 9
            || grid.iter().any(|c| {
                c.delta.len() != positions.len() || c.delta.iter().flatten().any(|v| !v.is_finite())
            })
        {
            return Some(Self(delta, vec![], None, None));
        }
        let signature = Sha256::digest(&bytes)[..8]
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect::<String>();
        let preference = file.with_extension(format!("{signature}.choice"));
        let mut grid = grid;
        let (automatic, factors) = match Amplitude::load(
            &file.with_extension(format!("{signature}.amplitude.json")),
            &grid,
        ) {
            Some(data) => {
                let choice = data.choice;
                let factors = data.factors;
                grid.extend(data.poses.into_iter().map(|delta| Candidate { delta }));
                (Some(choice), factors)
            }
            None => (None, Vec::new()),
        };
        if let Some(mouth) = mouth.as_mut() {
            mouth.factors = factors;
            mouth.choice = automatic.unwrap_or(0);
        }
        let saved = fs::read_to_string(&preference).unwrap_or_default();
        let (site, level) = saved
            .trim()
            .split_once(':')
            .unwrap_or((saved.trim(), "100"));
        let site = site.parse().ok().filter(|&i| i <= 9);
        let selected = site.or(automatic).unwrap_or(0);
        let level = site.and_then(|_| level.parse().ok()).unwrap_or(100);
        let ranges = automatic.and_then(|index| {
            let mut ranges = jaw_range::Ranges::load(&file, &signature, index, positions.len(), level)?;
            if sample.lip_sides.is_some() {
                let candidate = model.join("morphs").join(format!("jaw-native-{signature}.json"));
                ranges.attach(&candidate, index, positions, map);
            }
            Some(ranges)
        });
        Some(Self(
            delta,
            grid,
            Some(Arc::new(Pivot {
                eight_anchor: sample.lip_sides.is_some() && ranges.is_some(),
                ranges,
                automatic,
                image,
                selected: Arc::new(AtomicUsize::new(selected)),
                preference,
            })),
            mouth,
        ))
    }

    /// Publish only controls backed by the slots actually allocated in this runtime.
    pub fn pivot_for(&self, names: &[String]) -> Option<Arc<Pivot>> {
        let pivot = self.2.as_ref()?;
        match names.len() - visible(names) {
            10 if pivot.automatic.is_some() => Some(Arc::new(Pivot {
                eight_anchor: false, ranges: None,
                automatic: None,
                image: pivot.image.clone(),
                selected: pivot.selected.clone(),
                preference: pivot.preference.clone(),
            })),
            10 | 12 => Some(pivot.clone()),
            _ => None,
        }
    }

    pub fn append(&self, rt: &mut MorphRuntime, base: usize, map: &[u32], parts: &[MouthPart]) {
        if rt.names.len() >= MORPH_WEIGHT_SLOTS || rt.index_of(SLOT).is_some() {
            return;
        }
        let grid = if rt.names.len() + 10 <= MORPH_WEIGHT_SLOTS
            && GRID.iter().all(|s| rt.index_of(s).is_none())
        {
            if rt.names.len() + 12 <= MORPH_WEIGHT_SLOTS
                && STEPS.iter().all(|s| rt.index_of(s).is_none())
            {
                self.1.as_slice()
            } else {
                &self.1[..self.1.len().min(9)]
            }
        } else {
            &[]
        };
        let mut grid: Vec<_> = grid.iter().collect();
        if grid.len() == GRID.len() + STEPS.len()
            && let Some((end, poses)) = self.2.as_ref().and_then(|p| p.replacements())
        {
            grid[end] = &poses[2];
            grid[9] = &poses[0];
            grid[10] = &poses[1];
        }
        // 口腔部件（下牙 / 舌头）与头壳共用同一批形态键槽：同一张嘴，同一个开合量。
        let rigid = self.rigid(grid.len() + 1);
        let slot = rt.names.len();
        let old = std::mem::take(&mut rt.entries);
        rt.entries.reserve(old.len() + map.len());
        let mut previous = 0;
        for (i, end) in rt.offsets.iter_mut().skip(1).enumerate() {
            let next = *end as usize;
            let start = rt.entries.len();
            rt.entries.extend_from_slice(&old[previous..next]);
            if let Some(&id) = i.checked_sub(base).and_then(|index| map.get(index)) {
                let index = id as usize;
                let changes = grid
                    .iter()
                    .map(|c| c.delta[index])
                    .chain(std::iter::once(self.0[index]));
                for (offset, [x, y, z]) in changes.enumerate() {
                    if [x, y, z] != [0.; 3] {
                        rt.entries.push([x, y, z, (slot + offset) as f32]);
                    }
                }
                if previous == next && rt.entries.len() > start {
                    rt.touched_vertices += 1;
                }
            } else if let Some(rigid) = rigid.as_ref()
                && let Some((part, local)) = self.mouth_part(i, parts)
            {
                let point = part.positions[local];
                for (offset, transform) in rigid.iter().enumerate() {
                    let delta = transform.transform_point3(point) - point;
                    if delta != Vec3::ZERO {
                        rt.entries
                            .push([delta.x, delta.y, delta.z, (slot + offset) as f32]);
                    }
                }
                if previous == next && rt.entries.len() > start {
                    rt.touched_vertices += 1;
                }
            }
            rt.max_entries_per_vertex = rt
                .max_entries_per_vertex
                .max((rt.entries.len() - start) as u32);
            *end = rt.entries.len() as u32;
            previous = next;
        }
        rt.names.extend(
            GRID.iter()
                .chain(STEPS.iter())
                .take(grid.len())
                .map(|s| s.to_string()),
        );
        rt.names.push(SLOT.to_string());
    }

    /// 每个形态键槽的颌骨刚体变换。槽数与头壳条目数不一致时不跟随。
    fn rigid(&self, count: usize) -> Option<Vec<Mat4>> {
        let section = self.3.as_ref()?;
        // 槽的排布与头壳条目一一对应：9 个支点槽（+ 两段中间槽）+ 末端槽。
        let mut slots: Vec<(usize, f32)> =
            (0..GRID.len()).map(|k| (k, section.pivots[k].1)).collect();
        if section.factors.len() >= 2 {
            let pivot = section.choice.saturating_sub(1);
            slots.push((pivot, section.factors[0]));
            slots.push((pivot, section.factors[1]));
        }
        slots.push((MOUTH_PIVOTS - 1, section.pivots[MOUTH_PIVOTS - 1].1));
        // 幅度档（120/140/160%）换掉选支点与两段中间姿态，牙舌跟着换。
        if let Some(pivot) = self.2.as_ref()
            && let Some((end, _)) = pivot.replacements()
            && slots.len() == GRID.len() + STEPS.len() + 1
        {
            let factors = pivot.range_factors()?;
            slots[end] = (end, factors[2]);
            slots[GRID.len()] = (end, factors[0]);
            slots[GRID.len() + 1] = (end, factors[1]);
        }
        if slots.len() != count {
            eprintln!(
                "jaw preview: 口腔槽位数 {} 与形态键槽数 {} 不一致，牙舌不跟随",
                slots.len(),
                count
            );
            return None;
        }
        Some((0..count).map(|k| section.transform(k, &slots)).collect())
    }

    /// 该 GPU 顶点是否属于参与联动的口腔部件。
    fn mouth_part<'a>(
        &self,
        vertex: usize,
        parts: &'a [MouthPart],
    ) -> Option<(&'a MouthPart, usize)> {
        let section = self.3.as_ref()?;
        for part in parts {
            if !section.kinds.contains(&part.kind) {
                continue;
            }
            if (part.gpu_base..part.end()).contains(&vertex) {
                return Some((part, vertex - part.gpu_base));
            }
        }
        None
    }
}

pub fn route(
    angles: &mut [f32; 3],
    translation: &mut Vec3,
    names: &[String],
    weights: &mut Vec<f32>,
) -> bool {
    if names.last().map(String::as_str) != Some(SLOT)
        || !translation.is_finite()
        || angles[1] != 0.
        || angles[2] != 0.
        || !(-20.0..=0.0).contains(&angles[0])
    {
        return false;
    }
    let slider = names.iter().position(|name| name == "jawOpen");
    // Preserve the controller's existing priority. Never sum two jaw inputs.
    let amount = if angles[0] == 0. {
        let Some(value) = slider.and_then(|i| weights.get(i)).copied() else {
            return false;
        };
        if *translation != Vec3::ZERO || !(value > 0. && value <= 1.) {
            return false;
        }
        value
    } else {
        let amount = -angles[0] / 20.;
        if *translation != Vec3::ZERO
            && translation.distance(Vec3::new(0., -0.05, -0.01) * amount) > 1e-6
        {
            return false;
        }
        amount
    };
    weights.resize(names.len(), 0.);
    weights[visible(names)..].fill(0.);
    if let Some(index) = slider {
        weights[index] = 0.;
    }
    weights[names.len() - 1] = amount;
    *angles = [0.; 3];
    *translation = Vec3::ZERO;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_jaw_preserves_other_shapes_and_endpoints() {
        let mut names = vec!["smile".to_owned(); 52];
        names.extend(
            GRID.into_iter()
                .chain(STEPS)
                .chain([SLOT])
                .map(str::to_owned),
        );
        assert_eq!(visible(&names), 52);
        let p = Pivot {
            image: Default::default(),
            preference: Default::default(),
            eight_anchor: false, ranges: None,
            automatic: Some(7),
            selected: Arc::new(AtomicUsize::new(7)),
        };
        for i in 0..=300 {
            let t = i as f32 / 300.;
            let mut w = vec![0.; 64];
            w[0] = 0.7;
            w[63] = t;
            p.apply(&names, &mut w);
            assert_eq!(w[0], 0.7);
            assert_eq!(w[63], 0.);
            assert!((w[61] / 3. + w[62] * 2. / 3. + w[58] - t).abs() < 1e-6);
            assert!(w[52..].iter().sum::<f32>() <= 1.000001);
        }
        p.choose(2);
        let mut w = vec![0.; 64];
        w[63] = 0.5;
        p.apply(&names, &mut w);
        assert_eq!(w[53], 0.5);
        assert_eq!(w[61..], [0.; 3]);
    }

    #[test]
    fn jaw_preview_route() {
        let names = ["jawOpen".into(), "smile".into(), SLOT.into()];
        for t in [0.25, 0.5, 0.75, 1.] {
            let mut angles = [-20. * t, 0., 0.];
            let mut translation = Vec3::new(0., -0.05, -0.01) * t;
            let mut weights = vec![0.7, 0.3];
            assert!(route(&mut angles, &mut translation, &names, &mut weights));
            assert_eq!(
                (angles, translation, weights),
                ([0.; 3], Vec3::ZERO, vec![0., 0.3, t])
            );
        }
    }

    #[test]
    fn jaw_preview_slider() {
        let names = ["smile".into(), "jawOpen".into(), SLOT.into()];
        for value in [0.25, 0.5, 0.75, 1.] {
            let mut w = vec![0.4, value];
            assert!(route(&mut [0.; 3], &mut Vec3::default(), &names, &mut w));
            assert_eq!(w, [0.4, 0., value]);
        }
        for value in [0., -1., 1.1, f32::NAN, f32::INFINITY] {
            let mut w = vec![0.4, value];
            assert!(!route(&mut [0.; 3], &mut Vec3::default(), &names, &mut w));
            assert_eq!(w.len(), 2);
            assert_eq!(w[1].to_bits(), value.to_bits());
        }
    }

    #[test]
    fn jaw_preview_fallback() {
        let names = ["jawOpen".into(), SLOT.into()];
        for (mut a, mut p, n) in [
            ([-10., 0., 0.], Vec3::ZERO, 1),
            ([-10., 1., 0.], Vec3::ZERO, 2),
            ([-21., 0., 0.], Vec3::ZERO, 2),
            ([f32::NAN, 0., 0.], Vec3::ZERO, 2),
            ([-10., 0., 0.], Vec3::NAN, 2),
            ([-10., 0., 0.], Vec3::X, 2),
        ] {
            let mut w = vec![0.4];
            assert!(!route(&mut a, &mut p, &names[..n], &mut w));
            assert_eq!(w, [0.4]);
        }
    }

    fn reference_dir(root: &Path, key: &str) -> std::path::PathBuf {
        let fixtures = root.join("tests/jaw-ui");
        let refreshed = fixtures.join("refresh").join(key);
        if refreshed.is_dir() {
            refreshed
        } else if fixtures.is_dir() {
            fixtures
        } else {
            root.to_owned()
        }
        .join("tests/mouth5-guide")
    }

    #[test]
    #[ignore = "requires deployed previews and original FaceIt samples"]
    fn jaw_preview_deployed_amplitude() {
        let root =
            std::path::PathBuf::from(std::env::var_os("MODEL_BONES_STUDIO_WORKDIR").unwrap());
        for key in ["role-1_export", "nren-12_preview"] {
            let dir = reference_dir(&root, key);
            let read = |suffix: &str| fs::read(dir.join(format!("{key}.{suffix}.json"))).unwrap();
            let amp: Amplitude = serde_json::from_slice(&read("amplitude")).unwrap();
            let data: serde_json::Value =
                serde_json::from_slice(&read(&format!("grid{}.ref", amp.choice))).unwrap();
            let array = |k: &str| serde_json::from_value::<Vec<[f32; 3]>>(data[k].clone()).unwrap();
            let rest: Vec<_> = array("rest").into_iter().map(Vec3::from).collect();
            let end = array("delta");
            let map: Vec<u32> = serde_json::from_slice(&read("glb.map")).unwrap();
            let path = root
                .join("models")
                .join(key)
                .join("morphs/faceit-morphs.json");
            let preview = Preview::load(&path, &rest, &map, &[]).unwrap();
            if let Some(p) = &preview.2
                && let Some(i) = p.automatic
            {
                p.choose(i);
                p.set_range(100);
            }
            for (count, extra) in [(52, 12), (53, 10), (54, 10), (55, 1), (63, 1), (64, 0)] {
                let mut rt = MorphRuntime {
                    names: (0..count).map(|i| format!("shape{i}")).collect(),
                    offsets: vec![0; map.len() + 1],
                    entries: vec![],
                    max_entries_per_vertex: 0,
                    touched_vertices: 0,
                };
                preview.append(&mut rt, 0, &map, &[]);
                assert_eq!(visible(&rt.names), count);
                assert_eq!(rt.names.len(), count + extra);
                let pivot = preview.pivot_for(&rt.names);
                assert_eq!(pivot.is_some(), extra >= 10);
                assert_eq!(
                    pivot.as_ref().and_then(|p| p.automatic),
                    (extra == 12).then_some(amp.choice)
                );
                if extra == 12 {
                    let pivot = pivot.unwrap();
                    pivot.choose(amp.choice);
                    check_amplitude(&rt, &pivot, &map, &amp, &end);
                }
            }
            println!("{key}: {} vertices, 7 amounts, 6 capacities", map.len());
        }
    }

    fn check_amplitude(
        rt: &MorphRuntime,
        pivot: &Pivot,
        map: &[u32],
        amp: &Amplitude,
        end: &[[f32; 3]],
    ) {
        for t in [0., 0.25, 1. / 3., 0.5, 2. / 3., 0.75, 1.] {
            let mut w = vec![0.; rt.names.len()];
            assert_eq!(
                route(
                    &mut [-20. * t, 0., 0.],
                    &mut Vec3::default(),
                    &rt.names,
                    &mut w
                ),
                t > 0.
            );
            pivot.apply(&rt.names, &mut w);
            let segment = ((3. * t) as usize).min(2);
            for (i, &id) in map.iter().enumerate() {
                let id = id as usize;
                let poses = [
                    Vec3::ZERO,
                    amp.poses[0][id].into(),
                    amp.poses[1][id].into(),
                    end[id].into(),
                ];
                let expected = poses[segment].lerp(poses[segment + 1], 3. * t - segment as f32);
                let actual: Vec3 = rt.entries[rt.offsets[i] as usize..rt.offsets[i + 1] as usize]
                    .iter()
                    .map(|e| Vec3::new(e[0], e[1], e[2]) * w[e[3] as usize])
                    .sum();
                assert!(actual.distance(expected) < 1e-6, "vertex {i} at {t}");
            }
        }
    }

    #[test]
    #[ignore = "requires evaluated FaceIt jaw fixtures"]
    fn jaw_preview_reference_csr() {
        let root =
            std::path::PathBuf::from(std::env::var_os("MODEL_BONES_STUDIO_WORKDIR").unwrap());
        for key in ["role-1_export", "nren-12_preview"] {
            let read = |file: &str| {
                fs::read(reference_dir(&root, key).join(format!("{key}.{file}.json"))).unwrap()
            };
            let map: Vec<u32> = serde_json::from_slice(&read("glb.map")).unwrap();
            let sample = root.join("tests/jaw-preview").join(format!("{key}.json"));
            let sample: Sample = serde_json::from_slice(&fs::read(sample).unwrap()).unwrap();
            let reference = if sample.version == 4 {
                "calibrated.ref"
            } else {
                "ref"
            };
            let data: serde_json::Value = serde_json::from_slice(&read(reference)).unwrap();
            let array = |k: &str| serde_json::from_value::<Vec<[f32; 3]>>(data[k].clone()).unwrap();
            let rest: Vec<_> = array("rest").into_iter().map(Vec3::from).collect();
            let delta = array("delta");
            let path = root
                .join("models")
                .join(key)
                .join("morphs/faceit-morphs.json");
            let preview = Preview::load(&path, &rest, &map, &[]).unwrap();
            if let Some(p) = &preview.2
                && let Some(i) = p.automatic
            {
                p.choose(i);
                p.set_range(100);
            }
            let mut rt = MorphRuntime {
                names: vec!["jawOpen".into()],
                offsets: vec![0; map.len() + 1],
                entries: vec![],
                max_entries_per_vertex: 0,
                touched_vertices: 0,
            };
            preview.append(&mut rt, 0, &map, &[]);
            assert_eq!(visible(&rt.names), 1);
            for j in 1..=sample.grid.len() {
                let data: serde_json::Value =
                    serde_json::from_slice(&read(&format!("grid{j}.ref"))).unwrap();
                let expected: Vec<[f32; 3]> =
                    serde_json::from_value(data["delta"].clone()).unwrap();
                let mut weights = vec![0.];
                assert!(route(
                    &mut [-20., 0., 0.],
                    &mut Vec3::default(),
                    &rt.names,
                    &mut weights
                ));
                select(&rt.names, &mut weights, j);
                assert_eq!(weights[j], 1.);
                assert_eq!(weights.iter().sum::<f32>(), 1.);
                for (i, &id) in map.iter().enumerate() {
                    let entries = &rt.entries[rt.offsets[i] as usize..rt.offsets[i + 1] as usize];
                    let d = entries
                        .iter()
                        .find(|e| e[3] as usize == j)
                        .map_or([0.; 3], |e| [e[0], e[1], e[2]]);
                    assert_eq!(d, expected[id as usize]);
                }
            }
            let mut max = 0f32;
            for t in [0., 0.25, 0.5, 0.75, 1.] {
                let mut w = vec![0.; rt.names.len()];
                let mut a = [-20. * t, 0., 0.];
                assert_eq!(
                    route(&mut a, &mut Vec3::default(), &rt.names, &mut w),
                    t > 0.
                );
                for (i, &id) in map.iter().enumerate() {
                    let p = rest[id as usize];
                    let d: Vec3 = rt.entries[rt.offsets[i] as usize..rt.offsets[i + 1] as usize]
                        .iter()
                        .map(|e| Vec3::new(e[0], e[1], e[2]) * w[e[3] as usize])
                        .sum();
                    let [x, y, z] = delta[id as usize];
                    let scene = Vec3::new(p.x, p.z, -p.y);
                    let q = Vec3::new(scene.x, -scene.z, scene.y) + d;
                    let error = Vec3::new(q.x, q.z, -q.y).distance(scene + Vec3::new(x, z, -y) * t);
                    assert!(error < 1e-6);
                    max = max.max(error);
                }
            }
            println!("{key} {} vertices max scene error {max}", map.len());
        }
    }

    #[test]
    fn jaw_preview_welded_seam() {
        let mut runtime = MorphRuntime {
            names: vec!["other".into()],
            offsets: vec![0, 0, 1, 1, 1],
            entries: vec![[2., 0., 0., 0.]],
            max_entries_per_vertex: 1,
            touched_vertices: 1,
        };
        Preview(vec![[1., 0., 0.]], vec![], None, None).append(&mut runtime, 1, &[0, 0], &[]);
        assert_eq!(runtime.offsets, [0, 0, 2, 3, 3]);
        assert_eq!(runtime.entries[1], runtime.entries[2]);
        assert_eq!(runtime.touched_vertices, 2);
    }
}
