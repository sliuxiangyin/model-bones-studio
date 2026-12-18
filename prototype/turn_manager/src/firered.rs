//! Chinese FireRedChat Q8 EOT + deterministic speaking rules.
use super::*;
use anyhow::Context;
use ort::{session::Session, value::Tensor};
use std::path::Path;
use tokenizers::Tokenizer;
const LEN: usize = 128;
pub struct FireRed {
    session: Session,
    tok: Tokenizer,
    pad: i64,
}
impl FireRed {
    pub fn load(dir: &Path, dll: &Path) -> Result<Self> {
        let mut tok = Tokenizer::from_file(dir.join("tokenizer/tokenizer.json"))
            .map_err(|e| anyhow::anyhow!("FireRed tokenizer: {e}"))?;
        tok.with_padding(None)
            .with_truncation(None)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let pad = tok.token_to_id("[PAD]").context("missing [PAD]")? as i64;
        ort::init_from(
            dll.canonicalize()
                .context("missing ONNX Runtime DLL")?
                .to_string_lossy(),
        )
        .commit()?;
        let session = Session::builder()?
            .with_intra_threads(4)?
            .commit_from_file(dir.join("chinese_best_model_q8.onnx"))?;
        ensure!(
            session.inputs.len() == 2
                && ["input_ids", "attention_mask"]
                    .iter()
                    .all(|k| session.inputs.iter().any(|x| x.name == *k))
                && !session.outputs.is_empty(),
            "unexpected FireRed ONNX signature"
        );
        Ok(Self { session, tok, pad })
    }
    pub fn probability(&mut self, text: &str) -> Result<f32> {
        let enc = self
            .tok
            .encode(text, false)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let src = enc.get_ids();
        ensure!(!src.is_empty(), "no tokens");
        let src = &src[src.len().saturating_sub(LEN)..];
        let mut ids = vec![self.pad; LEN];
        let mut mask = vec![0i64; LEN];
        for (i, &v) in src.iter().enumerate() {
            ids[i] = v as i64;
            mask[i] = 1;
        }
        let out=self.session.run(ort::inputs!["input_ids"=>Tensor::from_array(([1,LEN],ids))?,"attention_mask"=>Tensor::from_array(([1,LEN],mask))?])?;
        let (shape, x) = out[0].try_extract_tensor::<f32>()?;
        ensure!(
            shape[..] == [1, 2] && x.iter().all(|a| a.is_finite()),
            "unexpected logits {shape:?}"
        );
        Ok(1. / (1. + (x[0] - x[1]).exp()))
    }
}
impl Decider for FireRed {
    fn predict(&mut self, speaking: bool, _: &[Exchange], user: &str) -> Result<Prediction> {
        if speaking {
            return Ok(Prediction {
                keep: keep_speaking(user),
                confidence: 1.,
            });
        }
        let p = self.probability(user)?;
        Ok(Prediction {
            keep: p <= 0.5,
            confidence: p.max(1. - p),
        })
    }
}
