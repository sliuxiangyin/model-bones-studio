use super::*;
pub const PRESETS: [&str; 6] = [
    "default",
    "gentle",
    "rational",
    "lively",
    "assertive",
    "dominant",
];
pub const NAMES: [&str; 6] = ["默认", "温柔", "理性", "活泼", "反驳", "强势"];
pub const ROWS: [&str; 4] = ["对抗", "提问", "纠正", "其他"];
#[derive(Clone, Debug, Deserialize, serde::Serialize, Default)]
pub struct Policy {
    pub prompt: String,
    /// Each row is [interrupt while listening, refuse while speaking], in percent.
    pub matrix: [[u8; 2]; 4],
    pub cooldown: u64,
    pub review: bool,
}
impl Policy {
    pub fn load(name: &str) -> Result<Self> {
        let mut presets: std::collections::BTreeMap<String, Self> =
            serde_json::from_str(include_str!("../configs/personas.json"))?;
        let p = presets
            .remove(name)
            .ok_or_else(|| anyhow::anyhow!("unknown persona: {name}"))?;
        ensure!(
            p.matrix.iter().flatten().all(|x| *x <= 100) && p.cooldown <= 10000,
            "invalid policy"
        );
        Ok(p)
    }
    pub fn persona(&self) -> Persona {
        Persona {
            prompt: self.prompt.clone(),
            interrupt: self.matrix[0][0] > 0,
            competitive_refuse: self.matrix[0][1] as f64 / 100.,
        }
    }
    pub fn rates(&self, i: Intent) -> [u8; 2] {
        match i {
            Intent::Competitive => self.matrix[0],
            Intent::Question => self.matrix[1],
            Intent::Correction => self.matrix[2],
            Intent::Other => self.matrix[3],
            Intent::Backchannel | Intent::Stop => [0, 0],
        }
    }
}
impl Intent {
    pub fn label(self) -> &'static str {
        match self {
            Self::Competitive => ROWS[0],
            Self::Question => ROWS[1],
            Self::Correction => ROWS[2],
            Self::Other => ROWS[3],
            Self::Backchannel => "附和",
            Self::Stop => "停止",
        }
    }
}
