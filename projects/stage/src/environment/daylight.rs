//! 自动昼夜：纯时间的本地时间样本、演示日周期曲线与色温换算。
//!
//! 本模块不读系统时钟、不访问文件系统；宿主时钟适配负责采样，
//! 场景与界面把样本传进来，因此注入跨日、时区变化、校时回拨或休眠恢复时，
//! 环境求值只依赖给定样本，镜头过渡仍只依赖单调经过时间。
//!
//! ## 首版演示预设 `demo_cycle`（非天文精度）
//!
//! 记本地当日秒数 `s`（0..86400），令 `θ = 2π·(s − 21600)/86400`、`t = sin θ`：
//!
//! - 强度 `intensity = 0.18 + (3.5 − 0.18)·smoothstep((t+1)/2)`；
//! - 色温 `kelvin = 2800 + 5200·t² − 1500·t`（约 2692K..9500K）；
//! - 方向：先取 `(-0.75·cos θ, -0.65 − 0.35·t, -0.25)` 再归一化，`y` 始终向下；
//! - 演示仰角 `elevation = 70°·t`（仅参数表展示，非天文高度角）；
//! - 颜色：按黑体色温近似换算成 sRGB，再转到线性 RGB，供渲染层直接使用。
//!
//! `t` 以 24 小时为周期连续，`smoothstep` 与三角项在午夜两侧连续，
//! 因此 23:59:59 与次日 00:00:00 之间没有跳变。该曲线只用于首版演示与回归，
//! 不承诺日出日落方位、真实照度或大气散射。

use anyhow::{Result, bail, ensure};

use crate::scene::DaylightPreset;

/// 夜间最低合成强度。
pub const NIGHT_FLOOR: f32 = 0.18;
/// 正午最高合成强度。
pub const DAY_PEAK: f32 = 3.5;
/// 演示曲线使用的最小色温值参数（t=0 时为 2800K）。
pub const KELVIN_BASE: f32 = 2800.0;
/// 色温平方项系数。
pub const KELVIN_SQUARE: f32 = 5200.0;
/// 色温线性项系数。
pub const KELVIN_LINEAR: f32 = 1500.0;
/// 演示仰角范围（度）。
pub const ELEVATION_RANGE_DEG: f32 = 70.0;

/// 本地时间样本：年月日、时分秒毫秒与 UTC 偏移。瞬态值，不写入场景文档。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTimeSample {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub millisecond: u16,
    /// 本地时间相对 UTC 的偏移，分钟；UTC+08:00 为 +480。
    pub utc_offset_minutes: i16,
}

impl LocalTimeSample {
    /// 构造并校验样本字段。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        year: i32,
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
        second: u8,
        millisecond: u16,
        utc_offset_minutes: i16,
    ) -> Result<Self> {
        let sample = Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            millisecond,
            utc_offset_minutes,
        };
        sample.validate()?;
        Ok(sample)
    }

    /// 不带日期与时区的时间规格所用的参考日期：2026-01-01 00:00:00 UTC。
    pub fn reference_clock(
        hour: u8,
        minute: u8,
        second: u8,
        millisecond: u16,
        utc_offset_minutes: i16,
    ) -> Result<Self> {
        Self::new(
            2026,
            1,
            1,
            hour,
            minute,
            second,
            millisecond,
            utc_offset_minutes,
        )
    }

    /// 校验日期（含闰年）、时间与 UTC 偏移范围。
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=9999).contains(&self.year),
            "年份必须在 1..=9999 之间，收到 {}",
            self.year
        );
        ensure!(
            (1..=12).contains(&self.month),
            "月份必须在 1..=12 之间，收到 {}",
            self.month
        );
        let max_day = days_in_month(self.year, self.month);
        ensure!(
            self.day >= 1 && self.day <= max_day,
            "{} 年 {} 月没有日期 {}（最多 {} 日）",
            self.year,
            self.month,
            self.day,
            max_day
        );
        ensure!(self.hour < 24, "小时必须在 0..=23 之间，收到 {}", self.hour);
        ensure!(
            self.minute < 60,
            "分钟必须在 0..=59 之间，收到 {}",
            self.minute
        );
        ensure!(
            self.second < 60,
            "秒必须在 0..=59 之间，收到 {}",
            self.second
        );
        ensure!(
            self.millisecond < 1000,
            "毫秒必须在 0..=999 之间，收到 {}",
            self.millisecond
        );
        ensure!(
            (-840..=840).contains(&self.utc_offset_minutes),
            "UTC 偏移必须在 -14:00..=+14:00 之间，收到 {} 分钟",
            self.utc_offset_minutes
        );
        Ok(())
    }

    /// 本地当日秒数（含毫秒小数），用于驱动纯时间曲线。
    pub fn seconds_of_day(&self) -> f64 {
        f64::from(self.hour) * 3600.0
            + f64::from(self.minute) * 60.0
            + f64::from(self.second)
            + f64::from(self.millisecond) / 1000.0
    }

    /// 保留日期与 UTC 偏移，替换时分秒毫秒。
    pub fn with_time_of_day(
        &self,
        hour: u8,
        minute: u8,
        second: u8,
        millisecond: u16,
    ) -> Result<Self> {
        Self::new(
            self.year,
            self.month,
            self.day,
            hour,
            minute,
            second,
            millisecond,
            self.utc_offset_minutes,
        )
    }

    /// ISO 风格表示：`YYYY-MM-DDTHH:MM:SS.mmmZ` 或 `...+08:00`。
    pub fn format(&self) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}{}",
            self.year,
            self.month,
            self.day,
            self.hour,
            self.minute,
            self.second,
            self.millisecond,
            if self.utc_offset_minutes == 0 {
                "Z".to_string()
            } else {
                format_offset(self.utc_offset_minutes)
            }
        )
    }

    /// 时区标签：`UTC+08:00`、`UTC-05:30`、`UTC+00:00`。
    pub fn timezone_label(&self) -> String {
        format!("UTC{}", format_offset(self.utc_offset_minutes))
    }

    /// 解析时间规格：
    ///
    /// - 完整形式：`YYYY-MM-DDTHH:MM[:SS[.mmm]][Z|±HH:MM]`，省略时区按 UTC；
    /// - 省略日期：`HH:MM[:SS[.mmm]][Z|±HH:MM]`，日期取参考日 2026-01-01；
    /// - 省略时区按 UTC 偏移 0；解析后统一校验日期与范围。
    pub fn parse(text: &str) -> Result<Self> {
        let trimmed = text.trim();
        ensure!(!trimmed.is_empty(), "时间规格不能为空");
        let (date_part, clock_zone_part) = if let Some((date, rest)) = split_date_time(trimmed) {
            (Some(date), rest)
        } else {
            (None, trimmed)
        };
        let (year, month, day) = match date_part {
            Some(date) => parse_date(date)?,
            None => (2026, 1, 1),
        };
        let (hour, minute, second, millisecond, offset) = parse_clock_zone(clock_zone_part)?;
        Self::new(year, month, day, hour, minute, second, millisecond, offset)
    }

    /// 从 UTC Unix 毫秒与 UTC 偏移换算本地时间样本；供非 Windows 宿主与测试使用。
    pub fn from_utc_unix_millis(utc_unix_millis: i64, utc_offset_minutes: i16) -> Result<Self> {
        ensure!(
            (-840..=840).contains(&utc_offset_minutes),
            "UTC 偏移必须在 -14:00..=+14:00 之间，收到 {utc_offset_minutes} 分钟"
        );
        let offset_ms = i64::from(utc_offset_minutes)
            .checked_mul(60_000)
            .ok_or_else(|| anyhow::anyhow!("UTC 偏移换算溢出"))?;
        let local_ms = utc_unix_millis
            .checked_add(offset_ms)
            .ok_or_else(|| anyhow::anyhow!("本地时间换算溢出"))?;
        let days = local_ms.div_euclid(86_400_000);
        let rem = local_ms.rem_euclid(86_400_000);
        let (year, month, day) = civil_from_days(days)?;
        let millisecond = (rem % 1000) as u16;
        let total_seconds = rem / 1000;
        let hour = (total_seconds / 3600) as u8;
        let minute = ((total_seconds % 3600) / 60) as u8;
        let second = (total_seconds % 60) as u8;
        Self::new(
            year,
            month,
            day,
            hour,
            minute,
            second,
            millisecond,
            utc_offset_minutes,
        )
    }
}

/// 一次自动昼夜求值的完整参数，供灯光合成、界面、日志与参数表复用。
#[derive(Debug, Clone, PartialEq)]
pub struct DaylightEval {
    pub preset: DaylightPreset,
    pub time: LocalTimeSample,
    pub direction: [f32; 3],
    pub intensity: f32,
    pub kelvin: f32,
    pub color: [f32; 3],
    pub elevation_deg: f32,
}

impl DaylightEval {
    /// 按给定预设与本地时间样本求值；纯函数，不读取宿主时钟。
    pub fn evaluate(preset: DaylightPreset, time: &LocalTimeSample) -> Self {
        match preset {
            DaylightPreset::DemoCycle => evaluate_demo_cycle(time),
        }
    }

    /// 一行用于界面/脚本/报告展示的参数摘要。
    pub fn summary(&self) -> String {
        format!(
            "自动=开 预设={} 时间={} 强度={:.6} 色温={:.1}K 颜色=({:.4},{:.4},{:.4}) 方向=({:.4},{:.4},{:.4}) 仰角={:+.2}°",
            self.preset.as_str(),
            self.time.format(),
            self.intensity,
            self.kelvin,
            self.color[0],
            self.color[1],
            self.color[2],
            self.direction[0],
            self.direction[1],
            self.direction[2],
            self.elevation_deg
        )
    }
}

fn evaluate_demo_cycle(time: &LocalTimeSample) -> DaylightEval {
    let seconds = time.seconds_of_day();
    let theta = std::f64::consts::TAU * (seconds - 21_600.0) / 86_400.0;
    let t = theta.sin();
    let x = (t + 1.0) / 2.0;
    let smooth = x * x * (3.0 - 2.0 * x);
    let intensity =
        f64::from(NIGHT_FLOOR) + (f64::from(DAY_PEAK) - f64::from(NIGHT_FLOOR)) * smooth;
    let kelvin =
        f64::from(KELVIN_BASE) + f64::from(KELVIN_SQUARE) * t * t - f64::from(KELVIN_LINEAR) * t;
    let c = theta.cos();
    let raw_direction = [-0.75 * c, -0.65 - 0.35 * t, -0.25];
    let length = (raw_direction[0] * raw_direction[0]
        + raw_direction[1] * raw_direction[1]
        + raw_direction[2] * raw_direction[2])
        .sqrt()
        .max(1e-9);
    let direction = [
        (raw_direction[0] / length) as f32,
        (raw_direction[1] / length) as f32,
        (raw_direction[2] / length) as f32,
    ];
    let kelvin_f32 = kelvin as f32;
    let color = kelvin_to_linear_rgb(kelvin_f32);
    let elevation_deg = (f64::from(ELEVATION_RANGE_DEG) * t) as f32;
    DaylightEval {
        preset: DaylightPreset::DemoCycle,
        time: *time,
        direction,
        intensity: intensity as f32,
        kelvin: kelvin_f32,
        color,
        elevation_deg,
    }
}

/// 黑体色温近似（Tanner Helland 拟合）转 sRGB，再转到线性 RGB；仅首版演示用途。
pub fn kelvin_to_linear_rgb(kelvin: f32) -> [f32; 3] {
    let kelvin = kelvin.clamp(1000.0, 40_000.0);
    let temp = f64::from(kelvin) / 100.0;
    let red = if temp <= 66.0 {
        255.0
    } else {
        329.698_727_446 * (temp - 60.0).powf(-0.133_204_759_2)
    };
    let green = if temp <= 66.0 {
        99.470_802_586_1 * temp.ln() - 161.119_568_166_1
    } else {
        288.122_169_528_3 * (temp - 60.0).powf(-0.075_514_849_2)
    };
    let blue = if temp >= 66.0 {
        255.0
    } else if temp <= 19.0 {
        0.0
    } else {
        138.517_731_223_1 * (temp - 10.0).ln() - 305.044_792_730_7
    };
    let srgb = [
        (red / 255.0).clamp(0.0, 1.0),
        (green / 255.0).clamp(0.0, 1.0),
        (blue / 255.0).clamp(0.0, 1.0),
    ];
    [
        srgb_to_linear(srgb[0]),
        srgb_to_linear(srgb[1]),
        srgb_to_linear(srgb[2]),
    ]
}

fn srgb_to_linear(channel: f64) -> f32 {
    let linear = if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    };
    linear as f32
}

fn split_date_time(text: &str) -> Option<(&str, &str)> {
    let position = text.find(['T', 't'])?;
    Some((&text[..position], &text[position + 1..]))
}

fn parse_date(text: &str) -> Result<(i32, u8, u8)> {
    let parts: Vec<&str> = text.split('-').collect();
    ensure!(
        parts.len() == 3,
        "日期必须是 YYYY-MM-DD 形式，收到 {text:?}"
    );
    let year = parse_digits(parts[0], 4, "年份")? as i32;
    let month = parse_digits(parts[1], 2, "月份")? as u8;
    let day = parse_digits(parts[2], 2, "日期")? as u8;
    Ok((year, month, day))
}

fn parse_clock_zone(text: &str) -> Result<(u8, u8, u8, u16, i16)> {
    let (clock, offset) = if let Some(stripped) = text.strip_suffix(['Z', 'z']) {
        (stripped, 0i16)
    } else if let Some(position) = text.find(['+', '-']) {
        ensure!(position > 0, "时间时区偏移缺少时间部分：{text:?}");
        let (clock, zone) = text.split_at(position);
        (clock, parse_offset(zone)?)
    } else {
        (text, 0i16)
    };
    let (clock, fraction) = match clock.split_once('.') {
        Some((clock, fraction)) => (clock, Some(fraction)),
        None => (clock, None),
    };
    ensure!(
        !clock.contains('.'),
        "时间最多只能有一个小数点，收到 {text:?}"
    );
    let fields: Vec<&str> = clock.split(':').collect();
    ensure!(
        fields.len() == 2 || fields.len() == 3,
        "时间必须是 HH:MM[:SS[.mmm]] 形式，收到 {text:?}"
    );
    let hour = parse_digits(fields[0], 2, "小时")? as u8;
    let minute = parse_digits(fields[1], 2, "分钟")? as u8;
    let second = if fields.len() == 3 {
        parse_digits(fields[2], 2, "秒")? as u8
    } else {
        0
    };
    let millisecond = match fraction {
        None => 0,
        Some(digits) => {
            ensure!(
                (1..=3).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit()),
                "毫秒必须是 1..=3 位数字，收到 {digits:?}"
            );
            let value: u16 = digits
                .parse()
                .map_err(|_| anyhow::anyhow!("毫秒无法解析：{digits:?}"))?;
            value * 10u16.pow(3 - digits.len() as u32)
        }
    };
    Ok((hour, minute, second, millisecond, offset))
}

fn parse_digits(text: &str, length: usize, name: &str) -> Result<u32> {
    ensure!(
        text.len() == length && text.bytes().all(|byte| byte.is_ascii_digit()),
        "{name}必须是 {length} 位数字，收到 {text:?}"
    );
    text.parse()
        .map_err(|_| anyhow::anyhow!("{name}无法解析：{text:?}"))
}

fn parse_offset(zone: &str) -> Result<i16> {
    let (sign, rest) = match zone.as_bytes().first() {
        Some(b'+') => (1i16, &zone[1..]),
        Some(b'-') => (-1i16, &zone[1..]),
        _ => bail!("时区偏移必须以 + 或 - 开头，收到 {zone:?}"),
    };
    let (hours, minutes) = rest
        .split_once(':')
        .ok_or_else(|| anyhow::anyhow!("时区偏移必须是 ±HH:MM 形式，收到 {zone:?}"))?;
    let hours = parse_digits(hours, 2, "时区小时")? as i16;
    let minutes = parse_digits(minutes, 2, "时区分钟")? as i16;
    ensure!(hours <= 14 && minutes < 60, "时区偏移超出范围：{zone:?}");
    let total = hours * 60 + minutes;
    ensure!(total <= 840, "时区偏移超出 ±14:00：{zone:?}");
    Ok(sign * total)
}

fn format_offset(offset_minutes: i16) -> String {
    let sign = if offset_minutes < 0 { '-' } else { '+' };
    let total = offset_minutes.unsigned_abs();
    format!("{sign}{:02}:{:02}", total / 60, total % 60)
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// 从 Unix 纪元起的天数还原公历年月日（Howard Hinnant civil_from_days）。
fn civil_from_days(days: i64) -> Result<(i32, u8, u8)> {
    let z = days
        .checked_add(719_468)
        .ok_or_else(|| anyhow::anyhow!("日期换算溢出"))?;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    let year = year + i64::from(month <= 2);
    ensure!((1..=9999).contains(&year), "公历年份超出 1..=9999：{year}");
    Ok((year as i32, month, day))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(text: &str) -> LocalTimeSample {
        LocalTimeSample::parse(text).unwrap()
    }

    fn eval(text: &str) -> DaylightEval {
        DaylightEval::evaluate(DaylightPreset::DemoCycle, &sample(text))
    }

    #[test]
    fn parse_accepts_full_bare_and_offset_forms() {
        let full = sample("2026-12-31T06:30:15.250Z");
        assert_eq!(full.year, 2026);
        assert_eq!(full.month, 12);
        assert_eq!(full.day, 31);
        assert_eq!(full.hour, 6);
        assert_eq!(full.minute, 30);
        assert_eq!(full.second, 15);
        assert_eq!(full.millisecond, 250);
        assert_eq!(full.utc_offset_minutes, 0);
        assert_eq!(full.format(), "2026-12-31T06:30:15.250Z");
        assert_eq!(LocalTimeSample::parse(&full.format()).unwrap(), full);

        let zoned = sample("2026-01-01T12:00+08:00");
        assert_eq!(zoned.utc_offset_minutes, 480);
        assert_eq!(zoned.format(), "2026-01-01T12:00:00.000+08:00");
        assert_eq!(zoned.timezone_label(), "UTC+08:00");
        assert_eq!(LocalTimeSample::parse(&zoned.format()).unwrap(), zoned);

        let negative = sample("2026-01-01T23:59:59.999-05:30");
        assert_eq!(negative.utc_offset_minutes, -330);
        assert_eq!(negative.millisecond, 999);
        assert_eq!(negative.format(), "2026-01-01T23:59:59.999-05:30");

        let bare = sample("06:30");
        assert_eq!(
            bare,
            LocalTimeSample::new(2026, 1, 1, 6, 30, 0, 0, 0).unwrap()
        );
        let bare_seconds = sample("18:30:45.5+00:00");
        assert_eq!(bare_seconds.second, 45);
        assert_eq!(bare_seconds.millisecond, 500);
        assert_eq!(bare_seconds.format(), "2026-01-01T18:30:45.500Z");
    }

    #[test]
    fn parse_rejects_invalid_dates_times_and_offsets() {
        let invalid = [
            "",
            "2026-02-30T12:00:00Z",
            "2026-13-01T12:00:00Z",
            "2026-01-01T24:00:00Z",
            "2026-01-01T12:60:00Z",
            "2026-01-01T12:00:60Z",
            "2026-01-01T12:00:00.1234Z",
            "2026-01-01T12:00:00+15:00",
            "2026-01-01T12:00:00+14:01",
            "12:00:00+8:00",
            "noon",
        ];
        for text in invalid {
            assert!(LocalTimeSample::parse(text).is_err(), "{text:?} 应被拒绝");
        }
        assert!(LocalTimeSample::new(2024, 2, 29, 0, 0, 0, 0, 0).is_ok());
        assert!(LocalTimeSample::new(2025, 2, 29, 0, 0, 0, 0, 0).is_err());
        assert!(LocalTimeSample::new(2026, 1, 1, 0, 0, 0, 0, 900).is_err());
    }

    #[test]
    fn four_sample_points_are_ordered_and_visually_distinct() {
        let dawn = eval("06:30");
        let noon = eval("12:00");
        let dusk = eval("18:30");
        let night = eval("23:00");
        assert!(
            noon.intensity > dawn.intensity
                && dawn.intensity > dusk.intensity
                && dusk.intensity > night.intensity
                && night.intensity >= NIGHT_FLOOR,
            "强度顺序应满足正午>清晨>黄昏>夜间：{} {} {} {}",
            noon.intensity,
            dawn.intensity,
            dusk.intensity,
            night.intensity
        );
        assert!((noon.intensity - DAY_PEAK).abs() < 1e-4);
        // 23:00 距午夜 1 小时，smoothstep 仍给出约 +0.0029 的微弱余量。
        assert!((night.intensity - NIGHT_FLOOR).abs() < 5e-3);
        assert!(dawn.kelvin < dusk.kelvin && dusk.kelvin < noon.kelvin);
        assert!(noon.kelvin < night.kelvin);
        assert!(dawn.direction[0] < -0.5 && dusk.direction[0] > 0.5);
        assert!(noon.direction[1] < -0.9);
        for point in [&dawn, &noon, &dusk, &night] {
            assert!(point.direction[1] < 0.0, "合成光方向必须始终向下");
            let length = (point.direction[0].powi(2)
                + point.direction[1].powi(2)
                + point.direction[2].powi(2))
            .sqrt();
            assert!((length - 1.0).abs() < 1e-5, "方向必须归一化：{length}");
            for channel in point.color {
                assert!(channel.is_finite() && (0.0..=1.0).contains(&channel));
            }
            assert!(point.intensity.is_finite() && point.kelvin.is_finite());
        }
        assert!(dawn.elevation_deg > 0.0 && dusk.elevation_deg < 0.0);
        assert!((noon.elevation_deg - ELEVATION_RANGE_DEG).abs() < 1e-4);
    }

    #[test]
    fn midnight_boundary_is_continuous_across_days() {
        let before = eval("2026-12-31T23:59:59.000Z");
        let late = eval("2026-12-31T23:59:59.999Z");
        let midnight = eval("2027-01-01T00:00:00.000Z");
        let after = eval("2027-01-01T00:00:00.001Z");
        let next_day = eval("2027-01-02T00:00:00.000Z");
        assert_eq!(midnight.intensity, next_day.intensity);
        assert_eq!(midnight.direction, next_day.direction);
        assert_eq!(midnight.kelvin, next_day.kelvin);
        assert_eq!(midnight.color, next_day.color);
        let intensity_steps = [
            (late.intensity - before.intensity).abs(),
            (midnight.intensity - late.intensity).abs(),
            (after.intensity - midnight.intensity).abs(),
        ];
        for step in intensity_steps {
            assert!(step < 2e-4, "午夜两侧强度跳变过大：{step}");
        }
        for (left, right) in [(&late, &midnight), (&midnight, &after)] {
            let delta = (0..3)
                .map(|index| (right.direction[index] - left.direction[index]).abs())
                .fold(0.0f32, f32::max);
            assert!(delta < 2e-4, "午夜两侧方向跳变过大：{delta}");
            let kelvin_delta = (right.kelvin - left.kelvin).abs();
            assert!(kelvin_delta < 1.0, "午夜两侧色温跳变过大：{kelvin_delta}");
        }
    }

    #[test]
    fn curve_repeats_every_24h_and_ignores_timezone_offset() {
        let utc = eval("2026-06-01T12:00:00.000Z");
        let plus8 = eval("2026-06-01T12:00:00.000+08:00");
        let other_day = eval("2026-06-02T12:00:00.000Z");
        assert!((utc.intensity - plus8.intensity).abs() < 1e-6);
        assert!((utc.kelvin - plus8.kelvin).abs() < 1e-6);
        assert_eq!(utc.direction, plus8.direction);
        assert!((utc.intensity - other_day.intensity).abs() < 1e-6);
        assert!((utc.kelvin - other_day.kelvin).abs() < 1e-6);
    }

    #[test]
    fn unix_conversion_handles_midnight_and_offsets() {
        let epoch_utc = LocalTimeSample::from_utc_unix_millis(0, 0).unwrap();
        assert_eq!(epoch_utc.format(), "1970-01-01T00:00:00.000Z");
        let epoch_plus8 = LocalTimeSample::from_utc_unix_millis(0, 480).unwrap();
        assert_eq!(epoch_plus8.format(), "1970-01-01T08:00:00.000+08:00");
        let epoch_minus5 = LocalTimeSample::from_utc_unix_millis(0, -300).unwrap();
        assert_eq!(epoch_minus5.format(), "1969-12-31T19:00:00.000-05:00");
        // 2026-12-31T15:59:59.500Z 在 UTC+08:00 下跨入次日 23:59:59.500。
        let utc_millis = 1_798_732_799_500i64;
        let plus8 = LocalTimeSample::from_utc_unix_millis(utc_millis, 480).unwrap();
        assert_eq!(plus8.format(), "2026-12-31T23:59:59.500+08:00");
        let shifted = LocalTimeSample::from_utc_unix_millis(utc_millis + 500, 480).unwrap();
        assert_eq!(shifted.format(), "2027-01-01T00:00:00.000+08:00");
    }

    #[test]
    fn summary_contains_parameters_and_preset() {
        let text = eval("12:00").summary();
        for expected in [
            "自动=开",
            "预设=demo_cycle",
            "时间=2026-01-01T12:00:00.000Z",
            "强度=",
            "色温=",
            "颜色=(",
            "方向=(",
            "仰角=",
        ] {
            assert!(text.contains(expected), "摘要缺少 {expected}：{text}");
        }
    }
}
