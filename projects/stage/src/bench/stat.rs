//! 帧耗时与间隔统计：均值、中位数、P95/P99（nearest-rank）及极值。

use serde_json::{Value, json};

/// 统计口径说明，报告与文档共用。
pub fn definition_json() -> Value {
    json!({
        "median": "升序排列后取中位；偶数个数取中间两数平均",
        "p95_p99": "nearest-rank：升序第 ceil(p/100*n) 个值（1 起始）",
        "mean": "算术平均",
        "min_max": "样本极值",
        "units": "毫秒（ms）"
    })
}

/// 对一组毫秒样本求统计；空样本时各字段为 null。
pub fn stats_json(values: &[f64]) -> Value {
    if values.is_empty() {
        return json!({
            "count": 0,
            "min": null,
            "max": null,
            "mean": null,
            "median": null,
            "p95": null,
            "p99": null,
        });
    }
    let mut sorted: Vec<f64> = values.iter().copied().filter(|value| value.is_finite()).collect();
    if sorted.is_empty() {
        return json!({
            "count": 0,
            "min": null,
            "max": null,
            "mean": null,
            "median": null,
            "p95": null,
            "p99": null,
        });
    }
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let count = sorted.len();
    let sum: f64 = sorted.iter().sum();
    let mean = sum / count as f64;
    let median = if count % 2 == 0 {
        (sorted[count / 2 - 1] + sorted[count / 2]) / 2.0
    } else {
        sorted[count / 2]
    };
    let percentile = |percent: f64| -> f64 {
        let rank = ((percent / 100.0) * count as f64).ceil() as usize;
        let index = rank.saturating_sub(1).min(count - 1);
        sorted[index]
    };
    json!({
        "count": count,
        "min": sorted[0],
        "max": sorted[count - 1],
        "mean": mean,
        "median": median,
        "p95": percentile(95.0),
        "p99": percentile(99.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_and_even_medians() {
        let odd = stats_json(&[3.0, 1.0, 2.0]);
        assert_eq!(odd["median"], json!(2.0));
        let even = stats_json(&[4.0, 1.0, 3.0, 2.0]);
        assert_eq!(even["median"], json!(2.5));
        assert_eq!(even["min"], json!(1.0));
        assert_eq!(even["max"], json!(4.0));
        assert_eq!(even["mean"], json!(2.5));
    }

    #[test]
    fn percentiles_use_nearest_rank() {
        let values: Vec<f64> = (1..=100).map(|value| value as f64).collect();
        let stats = stats_json(&values);
        assert_eq!(stats["p95"], json!(95.0));
        assert_eq!(stats["p99"], json!(99.0));
        let small = stats_json(&[10.0, 20.0, 30.0, 40.0, 50.0]);
        assert_eq!(small["p95"], json!(50.0));
        assert_eq!(small["p99"], json!(50.0));
    }

    #[test]
    fn empty_values_return_nulls() {
        let stats = stats_json(&[]);
        assert_eq!(stats["count"], json!(0));
        assert!(stats["median"].is_null());
        assert!(stats["p95"].is_null());
    }
}
