//! 宿主本地时间采样：只在 Windows 用系统 API 读取本地时间与当前时区偏移。
//!
//! 采出的 `LocalTimeSample` 交给纯逻辑环境求值；本模块与镜头过渡、帧间隔的单调时钟
//! 完全分离。非 Windows 平台回退为 UTC 样本，便于跨平台编译与单测。

use anyhow::{Result, ensure};

use super::daylight::LocalTimeSample;

/// 读取宿主本地时间与当前生效的 UTC 偏移；失败返回错误，不 panic。
#[cfg(windows)]
pub fn host_local_time() -> Result<LocalTimeSample> {
    use std::mem::MaybeUninit;

    let mut value = MaybeUninit::<SystemTime>::uninit();
    // SAFETY: GetLocalTime 只写入调用方提供的 SYSTEMTIME 指针，不保留指针。
    unsafe {
        GetLocalTime(value.as_mut_ptr());
    }
    let value = unsafe { value.assume_init() };

    let mut zone = MaybeUninit::<TimeZoneInformation>::zeroed();
    // SAFETY: GetTimeZoneInformation 只写入调用方提供的结构体指针；返回无效值时不解引用。
    let zone_id = unsafe { GetTimeZoneInformation(zone.as_mut_ptr()) };
    ensure!(
        zone_id != TIME_ZONE_ID_INVALID,
        "读取系统时区失败：GetTimeZoneInformation 返回 TIME_ZONE_ID_INVALID"
    );
    let zone = unsafe { zone.assume_init() };
    let active_bias =
        active_bias_minutes(zone_id, zone.bias, zone.standard_bias, zone.daylight_bias)?;
    let offset_minutes = -active_bias;
    ensure!(
        (-840..=840).contains(&offset_minutes),
        "系统时区偏移超出支持范围（-14:00..=+14:00）：{offset_minutes} 分钟"
    );
    LocalTimeSample::new(
        i32::from(value.year),
        value.month as u8,
        value.day as u8,
        value.hour as u8,
        value.minute as u8,
        value.second as u8,
        value.milliseconds,
        offset_minutes as i16,
    )
}

/// 非 Windows 平台回退：读取系统 Unix 时间按 UTC 零点生成样本。
#[cfg(not(windows))]
pub fn host_local_time() -> Result<LocalTimeSample> {
    use std::time::{SystemTime, UNIX_EPOCH};

    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| anyhow::anyhow!("系统时间早于 Unix 纪元：{error}"))?;
    let millis = i64::try_from(duration.as_millis())
        .map_err(|_| anyhow::anyhow!("系统时间超出可表示范围"))?;
    LocalTimeSample::from_utc_unix_millis(millis, 0)
}

/// GetTimeZoneInformation 返回的状态值。
const TIME_ZONE_ID_UNKNOWN: u32 = 0;
const TIME_ZONE_ID_STANDARD: u32 = 1;
const TIME_ZONE_ID_DAYLIGHT: u32 = 2;
#[cfg(windows)]
const TIME_ZONE_ID_INVALID: u32 = u32::MAX;

/// 按 Windows `TIME_ZONE_INFORMATION` 语义计算当前生效的西向 bias（分钟）。
///
/// 标准时使用 `Bias + StandardBias`，夏令时使用 `Bias + DaylightBias`；
/// `TIME_ZONE_ID_UNKNOWN` 没有标准/夏令过渡，只使用 `Bias`。返回值取负即本地 UTC 偏移。
fn active_bias_minutes(
    zone_id: u32,
    bias: i32,
    standard_bias: i32,
    daylight_bias: i32,
) -> Result<i64> {
    match zone_id {
        TIME_ZONE_ID_DAYLIGHT => Ok(i64::from(bias) + i64::from(daylight_bias)),
        TIME_ZONE_ID_STANDARD => Ok(i64::from(bias) + i64::from(standard_bias)),
        TIME_ZONE_ID_UNKNOWN => Ok(i64::from(bias)),
        other => anyhow::bail!("未知的时区状态返回值：{other}"),
    }
}

#[cfg(windows)]
#[repr(C)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

/// Win32 TIME_ZONE_INFORMATION 的精确内存布局。
#[cfg(windows)]
#[repr(C)]
struct TimeZoneInformation {
    bias: i32,
    standard_name: [u16; 32],
    standard_date: SystemTime,
    standard_bias: i32,
    daylight_name: [u16; 32],
    daylight_date: SystemTime,
    daylight_bias: i32,
}

#[cfg(windows)]
unsafe extern "system" {
    fn GetLocalTime(local_time: *mut SystemTime);
    fn GetTimeZoneInformation(time_zone_information: *mut TimeZoneInformation) -> u32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_zone_bias_applies_standard_and_daylight_offsets_by_windows_semantics() {
        // 非零 StandardBias：标准时需加到 Bias 上；夏令时只用 DaylightBias。
        assert_eq!(
            active_bias_minutes(TIME_ZONE_ID_STANDARD, 480, 30, -60).unwrap(),
            510,
            "标准时应使用 Bias + StandardBias"
        );
        assert_eq!(
            active_bias_minutes(TIME_ZONE_ID_DAYLIGHT, 480, 30, -60).unwrap(),
            420,
            "夏令时应使用 Bias + DaylightBias"
        );
        assert_eq!(
            active_bias_minutes(TIME_ZONE_ID_UNKNOWN, 480, 30, -60).unwrap(),
            480,
            "未知状态只使用 Bias，不叠加标准/夏令偏移"
        );
        assert_eq!(
            active_bias_minutes(TIME_ZONE_ID_STANDARD, -300, -10, -60).unwrap(),
            -310,
            "西向负 bias 同样累加 StandardBias"
        );
        assert_eq!(
            active_bias_minutes(TIME_ZONE_ID_DAYLIGHT, -300, -10, -60).unwrap(),
            -360,
            "西向负 bias 夏令时只累加 DaylightBias"
        );
        let error = active_bias_minutes(7, 0, 0, 0).unwrap_err();
        assert!(
            format!("{error}").contains("未知的时区状态返回值"),
            "未知状态码应报错：{error}"
        );
    }

    #[test]
    fn host_sample_is_valid_and_within_supported_timezone_range() {
        let sample = host_local_time().expect("宿主时钟采样应成功");
        sample.validate().expect("宿主样本必须通过校验");
        assert!(
            (1970..=9999).contains(&sample.year),
            "宿主年份不合理：{}",
            sample.year
        );
        assert!(
            (-840..=840).contains(&sample.utc_offset_minutes),
            "宿主时区偏移越界：{}",
            sample.utc_offset_minutes
        );
        assert_eq!(
            sample.timezone_label().starts_with("UTC"),
            true,
            "时区标签格式异常"
        );
    }
}
