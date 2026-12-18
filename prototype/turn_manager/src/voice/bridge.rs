//! ASR 结果 → TurnManager 输入 的桥接。
//! 关键：把「ASR 识别置信度」与「语义完整性（EOT）」分离。
//! sherpa-onnx 流式接口不提供句级置信度，本模块用终稿/中间稿状态推导
//! 一个用于话轮门控的输入置信度，并在注释中明确它不是模型分数。
use crate::{asr::AsrResult, Input};

/// 无置信度终稿映射到的话轮输入置信度。
/// 取 0.9（>= 0.85）让 manager 认定「ASR 终稿已确定」，跳过 ASR 层防抖，
/// 语义是否完整仍由 Decider（FireRedChat）独立判断，二者不混淆。
pub const CONF_FINAL_NO_MODEL: f32 = 0.9;

/// 无置信度中间稿映射到的话轮输入置信度。
/// 取 0.5（< 0.65）让 manager 保持 Hold 防抖，中间稿不提交正式历史。
pub const CONF_PARTIAL_NO_MODEL: f32 = 0.5;

/// 将识别结果转换为 TurnManager 的输入类型。
/// - 有真实 confidence 时原样透传；
/// - 无 confidence 时按 is_final 推导，保证话轮门控仍按既有阈值工作。
pub fn to_input(result: &AsrResult) -> (String, Input) {
    let conf = result.confidence.unwrap_or(if result.is_final {
        CONF_FINAL_NO_MODEL
    } else {
        CONF_PARTIAL_NO_MODEL
    });
    let input = if result.is_final {
        Input::Final(conf)
    } else {
        Input::Partial(conf)
    };
    (result.text.clone(), input)
}
