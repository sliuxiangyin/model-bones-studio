//! Optional evaluated FaceIt poses. Replace three existing slots on range changes.
use super::{AtomicUsize, Candidate, Deserialize, Ordering, Path, Pivot, fs};
use std::sync::atomic::AtomicBool;

pub const LEVELS: [usize; 4] = [100, 120, 140, 160];

#[derive(Deserialize)]
struct Pack {
    signature: String,
    choice: usize,
    levels: [usize; 3],
    samples: [[Candidate; 3]; 3],
    /// 每个幅度档三个姿态对应的颌骨混合因子（与 `samples` 同序）。
    /// 旧八点包没有牙舌因子。延后解析，口腔数据错误不能阻止皮肤切档。
    #[serde(default)]
    factors: serde_json::Value,
}

pub(super) struct Ranges {
    samples: [[Candidate; 3]; 3],
    factors: Option<[[f32; 3]; 3]>,
    level: AtomicUsize,
    dirty: AtomicBool,
}

#[cfg(test)]
#[test]
fn jaw_preview_accepts_legacy_skin_ranges_without_oral_factors() {
    let row = vec![serde_json::json!({"delta": [[0.0, 0.0, 1.0]]}); 3];
    let mut data = serde_json::json!({
        "signature": "test", "choice": 9, "levels": [120, 140, 160],
        "samples": [row, row, row]
    });
    let legacy: Pack = serde_json::from_value(data.clone()).unwrap();
    assert!(legacy.factors.is_null());
    data["factors"] = serde_json::json!(["invalid"]);
    let malformed: Pack = serde_json::from_value(data).unwrap();
    assert_eq!(malformed.samples[1][2].delta, legacy.samples[1][2].delta);
}

impl Ranges {
    pub(super) fn load(
        file: &Path,
        signature: &str,
        choice: usize,
        count: usize,
        saved: usize,
    ) -> Option<Self> {
        let path = file.with_extension(format!("{signature}.ranges.json"));
        let pack: Pack = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        if pack.signature != signature || pack.choice != choice || pack.levels != LEVELS[1..] {
            return None;
        }
        for pose in pack.samples.iter().flatten() {
            if pose.delta.len() != count
                || pose.delta.iter().flatten().any(|v| !v.is_finite())
                || !pose.delta.iter().flatten().any(|v| *v != 0.)
            {
                return None;
            }
        }
        let factors = serde_json::from_value::<[[f32; 3]; 3]>(pack.factors)
            .ok()
            .filter(|rows| rows.iter().flatten().all(|f| f.is_finite() && *f > 0.));
        Some(Self {
            samples: pack.samples,
            factors,
            level: AtomicUsize::new(if LEVELS.contains(&saved) { saved } else { 100 }),
            dirty: AtomicBool::new(false),
        })
    }
}

impl Pivot {
    pub fn range(&self) -> Option<usize> {
        self.ranges
            .as_ref()
            .map(|r| r.level.load(Ordering::Acquire))
    }

    pub fn set_range(&self, level: usize) -> bool {
        let Some(r) = &self.ranges else { return false };
        if !LEVELS.contains(&level) || self.automatic != Some(self.selected()) {
            return false;
        }
        if r.level.swap(level, Ordering::AcqRel) != level {
            r.dirty.store(true, Ordering::Release);
        }
        true
    }

    pub fn take_range_change(&self) -> bool {
        self.ranges
            .as_ref()
            .is_some_and(|r| r.dirty.swap(false, Ordering::AcqRel))
    }

    /// 当前幅度档下三个姿态的颌骨混合因子。
    pub(super) fn range_factors(&self) -> Option<&[f32; 3]> {
        let level = self.range()?;
        let i = LEVELS[1..].iter().position(|&v| v == level)?;
        Some(&self.ranges.as_ref()?.factors.as_ref()?[i])
    }

    pub(super) fn replacements(&self) -> Option<(usize, &[Candidate; 3])> {
        let level = self.range()?;
        let i = LEVELS[1..].iter().position(|&v| v == level)?;
        Some((
            self.automatic?.checked_sub(1)?,
            &self.ranges.as_ref()?.samples[i],
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    #[ignore = "requires both deployed range packs"]
    fn jaw_preview_range_reload() {
        let root =
            std::path::PathBuf::from(std::env::var_os("MODEL_BONES_STUDIO_WORKDIR").unwrap());
        let tmp = std::env::temp_dir().join(format!(
            "jaw-range-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&tmp).unwrap();
        let dir = tmp.join("tests/jaw-preview");
        fs::create_dir_all(&dir).unwrap();
        for (key, level) in [("role-1_export", 120), ("nren-12_preview", 140)] {
            let model = tmp.join("models").join(key);
            for f in [
                "annotations/faceit-landmarks.json",
                "annotations/body-landmarks.json",
                "rig/faceit-rig.json",
            ] {
                fs::create_dir_all(model.join(f).parent().unwrap()).unwrap();
                fs::copy(root.join("models").join(key).join(f), model.join(f)).unwrap();
            }
            let file = root.join("tests/jaw-preview").join(format!("{key}.json"));
            let bytes = fs::read(&file).unwrap();
            let sig = Sha256::digest(&bytes)[..8]
                .iter()
                .map(|v| format!("{v:02x}"))
                .collect::<String>();
            for ext in [
                "json".into(),
                "ear.png".into(),
                format!("{sig}.amplitude.json"),
                format!("{sig}.ranges.json"),
            ] {
                fs::copy(file.with_extension(&ext), dir.join(format!("{key}.{ext}"))).unwrap();
            }
            let sample: Sample = serde_json::from_slice(&bytes).unwrap();
            let rest: Vec<_> = sample.rest.iter().copied().map(Vec3::from).collect();
            let load = || {
                Preview::load(
                    &model.join("morphs/faceit-morphs.json"),
                    &rest,
                    &sample.mapping,
                    &[],
                )
                .unwrap()
            };
            let preview = load();
            let p = preview.2.as_ref().unwrap();
            assert_eq!(p.range(), Some(100));
            assert!(!p.set_range(110));
            p.choose(8);
            assert!(!p.set_range(120));
            p.choose(9);
            for t in [120, 140, 160, 100, level] {
                assert!(p.set_range(t));
                assert!(p.take_range_change());
                assert!(!p.take_range_change());
                assert_eq!(p.replacements().is_some(), t != 100);
            }
            p.save().unwrap();
            assert_eq!(load().2.unwrap().range(), Some(level));
            p.set_range(100);
            p.save().unwrap();
            assert_eq!(fs::read_to_string(&p.preference).unwrap(), "9");
            assert_eq!(load().2.unwrap().range(), Some(100));
            fs::write(dir.join(format!("{key}.{sig}.ranges.json")), b"{}").unwrap();
            let fallback = load().2.unwrap();
            assert_eq!(fallback.range(), None);
            assert_eq!(fallback.automatic, Some(9));
        }
        fs::remove_dir_all(tmp).unwrap();
    }
}
