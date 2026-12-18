//! VoxNexus INT8 导出将最终 logits 的偏置保存在 FP32 initializer 中。
//! 在创建识别器前调整副本，流式和离线 beam search 共用同一约束。
use crate::voice::config::AsrLanguageMode;
use anyhow::{ensure, Context, Result};
use onnx_protobuf::ModelProto;
use protobuf::Message;
use std::{fs, path::Path};
use tempfile::TempPath;

fn latin_token(token: &str) -> bool {
    if token.starts_with('<') && token.ends_with('>') {
        // 保留特殊符号和中文 UTF-8 字节，避免通过字节回退拼出 ASCII 英文。
        return token
            .strip_prefix("<0x")
            .and_then(|v| v.strip_suffix('>'))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            .is_some_and(|b| b.is_ascii_alphabetic());
    }
    token
        .chars()
        .any(|c| c.is_ascii_alphabetic() || matches!(c, 'Ａ'..='Ｚ' | 'ａ'..='ｚ'))
}

fn adjust(raw: &mut [u8], vocab: &str, mode: AsrLanguageMode) -> Result<()> {
    let mut seen = vec![false; raw.len() / 4];
    let mut has_han = false;
    for line in vocab.lines() {
        let (token, id) = line
            .trim_end()
            .rsplit_once(char::is_whitespace)
            .context("词表行缺少 ID")?;
        let id: usize = id.parse()?;
        // 官方发布包常在输出层之外附加 sos/eos 等词表行（如 2002 行 / 2000 维），
        // 这些行不参与 logit 偏置；只校验并调整实际输出维度内的 ID。
        if id >= seen.len() {
            continue;
        }
        ensure!(!seen[id], "词表 ID 重复: {id}");
        seen[id] = true;
        has_han |= token.chars().any(|c| matches!(c, '一'..='鿿'));
        if latin_token(token) {
            let slot = &mut raw[4 * id..4 * id + 4];
            let old = f32::from_le_bytes(slot[..].try_into()?);
            let new = match mode {
                AsrLanguageMode::Auto => old,
                // 每个英文词元扣 0.6 个自然对数单位，保留强声学证据。
                AsrLanguageMode::ChineseFirst => old - 0.6,
                AsrLanguageMode::ChineseOnly => -1e9,
            };
            slot.copy_from_slice(&new.to_le_bytes());
        }
    }
    ensure!(has_han && seen.into_iter().all(|v| v), "需要完整的中文词表");
    Ok(())
}

pub(super) fn prepare(
    joiner: &Path,
    tokens: &Path,
    mode: AsrLanguageMode,
) -> Result<Option<TempPath>> {
    if mode == AsrLanguageMode::Auto {
        return Ok(None);
    }
    let mut model = ModelProto::parse_from_bytes(&fs::read(joiner)?)?;
    let graph = model.graph.as_mut().context("缺少 ONNX graph")?;
    let name = "output_linear.bias";
    ensure!(
        graph.output.len() == 1
            && graph.node.iter().any(|n| n.op_type == "Add"
                && n.input.iter().any(|i| i == name)
                && n.output.first() == Some(&graph.output[0].name)),
        "不支持此 joiner 输出结构，请使用 auto"
    );
    let bias = graph
        .initializer
        .iter_mut()
        .find(|t| t.name == name)
        .context("缺少输出偏置")?;
    ensure!(
        bias.data_type == 1
            && bias.dims == [i64::try_from(bias.raw_data.len() / 4)?]
            && bias.raw_data.len() % 4 == 0,
        "需要一维 FP32 输出偏置，请使用 auto"
    );
    adjust(&mut bias.raw_data, &fs::read_to_string(tokens)?, mode)?;
    let mut file = tempfile::Builder::new().suffix(".onnx").tempfile()?;
    model.write_to_writer(file.as_file_mut())?;
    // Windows 上需先关闭写句柄，ONNX Runtime 才能重新只读打开。
    Ok(Some(file.into_temp_path()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn follows_ids_and_preserves_blank_and_chinese_bytes() {
        let vocab = "<blk> 0\n▁the 2\n好 1\n<0x41> 3\n<0xE4> 4\n<unk> 5\n";
        for (mode, expected) in [
            (AsrLanguageMode::Auto, 0.),
            (AsrLanguageMode::ChineseFirst, -0.6),
            (AsrLanguageMode::ChineseOnly, -1e9),
        ] {
            let mut raw = [0; 24];
            adjust(&mut raw, vocab, mode).unwrap();
            let scores: Vec<_> = raw
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect();
            assert_eq!(scores, [0., 0., expected, expected, 0., 0.]);
        }
    }
    #[test]
    fn rejects_mismatched_vocab() {
        for vocab in ["好 0", "好 0\na 0", "好 0\na 2", "a 0\nb 1"] {
            assert!(adjust(&mut [0; 8], vocab, AsrLanguageMode::ChineseOnly).is_err());
        }
    }
}
