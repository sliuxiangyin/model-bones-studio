use super::expression_file::ExpressionFile;
use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExpressionSet {
    #[default]
    Arkit,
    Audio2Face,
    Phoneme,
    Tongue,
}
impl ExpressionSet {
    pub const ALL: [Self; 4] = [Self::Arkit, Self::Audio2Face, Self::Phoneme, Self::Tongue];
    /// Filter before APPEND so omitted pages never reserve duplicate names.
    pub fn available(sets: &[Self], has_tongue: bool) -> Vec<Self> {
        sets.iter()
            .copied()
            .filter(|s| has_tongue || *s != Self::Tongue)
            .collect()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Arkit => "ARKit",
            Self::Audio2Face => "Audio2Face",
            Self::Phoneme => "音素",
            Self::Tongue => "舌部",
        }
    }
    /// Preview channel order: neutral first, then the embedded timeline names.
    pub fn channel_names(self) -> Result<Vec<String>> {
        let mut names = vec!["neutral".to_owned()];
        names.extend(self.file()?.timeline().map(|(_, name, _)| name.to_owned()));
        Ok(names)
    }
    pub fn file(self) -> Result<ExpressionFile> {
        let bytes: &[u8] = match self {
            Self::Arkit => include_bytes!("../../../../../../assets/faceit/arkit_expressions.face"),
            Self::Audio2Face => {
                include_bytes!("../../../../../../assets/faceit/a2f_46_expressions.face")
            }
            Self::Phoneme => {
                include_bytes!("../../../../../../assets/faceit/phoneme_expressions.face")
            }
            Self::Tongue => {
                include_bytes!("../../../../../../assets/faceit/tongue_expressions.face")
            }
        };
        ExpressionFile::parse(bytes)
    }
}
#[test]
fn optional_tongue_preserves_selected_order() -> Result<()> {
    use ExpressionSet::*;
    let requested = [Tongue, Phoneme, Arkit, Audio2Face];
    assert_eq!(ExpressionSet::available(&requested, true), requested);
    assert!(ExpressionSet::available(&[Tongue], false).is_empty());
    let selected = ExpressionSet::available(&requested, false);
    assert_eq!(selected, [Phoneme, Arkit, Audio2Face]);
    let keys: Vec<_> = ExpressionBatch::plan(&selected)?
        .into_iter()
        .flat_map(|b| b.names)
        .collect();
    assert_eq!(keys.len(), 119);
    assert!(keys.iter().any(|s| s == "tongueOut"));
    assert!(!keys.iter().any(|s| s == "tongueOut.001"));
    Ok(())
}

/// Ordered FaceIt APPEND plan. The local neutral slot is not an expression.
#[derive(Debug, PartialEq, Eq)]
pub struct ExpressionBatch {
    pub set: ExpressionSet,
    pub names: Vec<String>,
}

impl ExpressionBatch {
    pub fn plan(sets: &[ExpressionSet]) -> Result<Vec<Self>> {
        anyhow::ensure!(!sets.is_empty(), "请至少选择一套表情");
        let mut used = Vec::new();
        let mut batches = Vec::new();
        for (i, &set) in sets.iter().enumerate() {
            anyhow::ensure!(!sets[..i].contains(&set), "重复选择 {}", set.label());
            let mut names = Vec::new();
            for (_, raw, _) in set.file()?.timeline() {
                let name = appended_name(raw, &used);
                used.push(name.clone());
                names.push(name);
            }
            batches.push(Self { set, names });
        }
        Ok(batches)
    }
}

// FaceIt 2.3.62 core/detection_manager.py: get_expression_name_double_entries.
// Only the expression list participates, not existing GLB shape keys.
fn appended_name(raw: &str, used: &[String]) -> String {
    if !used.iter().any(|name| name == raw) {
        return raw.to_owned();
    }
    let max = used
        .iter()
        .filter_map(|name| {
            let suffix = name.strip_prefix(raw)?;
            let digits = suffix.get(suffix.chars().next()?.len_utf8()..)?;
            if digits.len() != 3 || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            digits.parse::<u32>().ok()
        })
        .max()
        .unwrap_or(0);
    format!("{raw}.{:03}", max + 1)
}

#[test]
fn append_all_preset_combinations() -> Result<()> {
    use ExpressionSet::*;
    assert!(ExpressionBatch::plan(&[]).is_err());
    assert!(ExpressionBatch::plan(&[Arkit, Arkit]).is_err());
    for mask in 1..16 {
        let selected: Vec<_> = [Arkit, Audio2Face, Tongue, Phoneme]
            .into_iter()
            .enumerate()
            .filter_map(|(i, s)| (mask & (1 << i) != 0).then_some(s))
            .collect();
        let batches = ExpressionBatch::plan(&selected)?;
        assert!(batches.iter().map(|b| b.set).eq(selected.iter().copied()));
        let mut seen = std::collections::HashSet::new();
        for batch in batches {
            let mut expected = batch.set.channel_names()?;
            expected.remove(0);
            if batch.set == Tongue && selected.contains(&Arkit) {
                *expected.iter_mut().find(|s| *s == "tongueOut").unwrap() = "tongueOut.001".into();
            }
            assert_eq!(batch.names, expected);
            assert!(batch.names.into_iter().all(|s| seen.insert(s)));
        }
        if mask == 15 {
            assert_eq!(seen.len(), 130);
        }
    }
    let reversed = ExpressionBatch::plan(&[Tongue, Arkit])?;
    assert!(reversed[1].names.iter().any(|n| n == "tongueOut.001"));
    assert_eq!(appended_name("x", &["x".into(), "x.003".into()]), "x.004");
    Ok(())
}

#[test]
fn classic_presets() -> Result<()> {
    for (set, n) in ExpressionSet::ALL.into_iter().zip([52, 46, 21, 11]) {
        let f = set.file()?;
        assert_eq!(f.timeline().len(), n);
        assert_eq!(
            f.timeline()
                .map(|(_, s, _)| s)
                .collect::<std::collections::HashSet<_>>()
                .len(),
            n
        );
    }
    Ok(())
}
#[test]
fn channel_names_put_neutral_first() -> Result<()> {
    for (set, n) in ExpressionSet::ALL.into_iter().zip([52, 46, 21, 11]) {
        let names = set.channel_names()?;
        assert_eq!(names.len(), n + 1);
        assert_eq!(names[0], "neutral");
        assert!(names[1..].iter().all(|name| name != "neutral"));
    }
    Ok(())
}
