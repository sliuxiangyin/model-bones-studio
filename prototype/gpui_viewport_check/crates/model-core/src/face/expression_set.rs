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
        names.extend(
            self.file()?
                .timeline()
                .map(|(_, name, _)| name.to_owned()),
        );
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
