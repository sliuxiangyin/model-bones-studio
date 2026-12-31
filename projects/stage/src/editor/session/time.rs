//! 会话时间状态：宿主采样与开发固定时刻分离，均为瞬态且不写入历史或作者配置。

use anyhow::{Result, ensure};

use crate::environment::LocalTimeSample;

use super::{CommandEffect, EditorSession, Mode, UNCHANGED};

/// 当前有效环境时间的来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeSource {
    /// 编辑模式下的开发固定时刻。
    Fixed,
    /// 宿主本地时间采样（运行模式始终使用该来源）。
    Host,
    /// 尚未采样。
    Unset,
}

impl TimeSource {
    pub fn label(self) -> &'static str {
        match self {
            TimeSource::Fixed => "固定",
            TimeSource::Host => "实时",
            TimeSource::Unset => "未采样",
        }
    }
}

impl EditorSession {
    /// 最近一次宿主本地时间样本。
    pub fn host_time_sample(&self) -> Option<LocalTimeSample> {
        self.host_time
    }

    /// 当前开发固定时刻；运行模式或打开场景后为 None。
    pub fn fixed_time_sample(&self) -> Option<LocalTimeSample> {
        self.fixed_time
    }

    /// 有效时间来源：编辑模式固定时刻优先，否则使用宿主样本；运行模式永不使用固定时刻。
    pub fn effective_time_source(&self) -> TimeSource {
        if self.mode == Mode::Edit && self.fixed_time.is_some() {
            TimeSource::Fixed
        } else if self.host_time.is_some() {
            TimeSource::Host
        } else {
            TimeSource::Unset
        }
    }

    /// 当前用于环境求值的时间样本。
    pub fn effective_time_sample(&self) -> Option<LocalTimeSample> {
        match self.effective_time_source() {
            TimeSource::Fixed => self.fixed_time,
            TimeSource::Host => self.host_time,
            TimeSource::Unset => None,
        }
    }

    /// 注入宿主本地时间样本；字段非法时拒绝且不覆盖旧值。返回样本是否变化。
    pub fn set_host_time_sample(&mut self, sample: LocalTimeSample) -> Result<bool> {
        sample.validate()?;
        if self.host_time == Some(sample) {
            return Ok(false);
        }
        self.host_time = Some(sample);
        Ok(true)
    }

    /// 设置或清除开发固定时刻：仅编辑模式允许，不改历史、不触发空间版本递增。
    pub(super) fn set_fixed_time(
        &mut self,
        time: Option<LocalTimeSample>,
    ) -> Result<CommandEffect> {
        ensure!(
            self.mode == Mode::Edit,
            "运行模式不允许设置固定时刻：运行模式始终使用宿主现实时间"
        );
        if let Some(sample) = &time {
            sample.validate()?;
        }
        if self.fixed_time == time {
            return Ok(UNCHANGED);
        }
        self.fixed_time = time;
        Ok(CommandEffect {
            model_changed: true,
            history_pushed: false,
        })
    }

    /// 打开新场景或进入运行模式时清除固定时刻；宿主时间样本不属于文档，独立保留。
    pub(super) fn clear_fixed_time(&mut self) {
        self.fixed_time = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Command;

    fn sample(text: &str) -> LocalTimeSample {
        LocalTimeSample::parse(text).unwrap()
    }

    #[test]
    fn fixed_time_wins_in_edit_and_clears_on_run() {
        let mut session = EditorSession::new(Mode::Edit);
        assert_eq!(session.effective_time_source(), TimeSource::Unset);
        assert!(session.set_host_time_sample(sample("12:00")).unwrap());
        assert!(!session.set_host_time_sample(sample("12:00")).unwrap());
        assert_eq!(session.effective_time_source(), TimeSource::Host);
        assert_eq!(session.effective_time_sample(), Some(sample("12:00")));

        let effect = session
            .apply(Command::ViewSetFixedTime {
                time: Some(sample("06:30")),
            })
            .unwrap();
        assert!(effect.model_changed && !effect.history_pushed);
        assert_eq!(session.effective_time_source(), TimeSource::Fixed);
        assert_eq!(session.effective_time_sample(), Some(sample("06:30")));
        assert_eq!(session.history().undo_len(), 0);

        let unchanged = session
            .apply(Command::ViewSetFixedTime {
                time: Some(sample("06:30")),
            })
            .unwrap();
        assert!(!unchanged.model_changed && !unchanged.history_pushed);

        let cleared = session
            .apply(Command::ViewSetFixedTime { time: None })
            .unwrap();
        assert!(cleared.model_changed && !cleared.history_pushed);
        assert_eq!(session.effective_time_source(), TimeSource::Host);
        assert_eq!(session.effective_time_sample(), Some(sample("12:00")));

        session
            .apply(Command::ViewSetFixedTime {
                time: Some(sample("18:30")),
            })
            .unwrap();
        session.set_mode(Mode::Run);
        assert_eq!(session.fixed_time_sample(), None);
        assert_eq!(session.effective_time_source(), TimeSource::Host);
        assert_eq!(session.effective_time_sample(), Some(sample("12:00")));

        let error = session
            .apply(Command::ViewSetFixedTime {
                time: Some(sample("06:30")),
            })
            .unwrap_err();
        assert!(format!("{error:#}").contains("运行模式不允许设置固定时刻"));
        assert_eq!(session.history().undo_len(), 0);
    }

    #[test]
    fn invalid_host_sample_is_rejected_without_overwriting() {
        let mut session = EditorSession::new(Mode::Edit);
        session.set_host_time_sample(sample("08:00")).unwrap();
        let mut invalid = sample("08:00");
        invalid.month = 13;
        assert!(session.set_host_time_sample(invalid).is_err());
        assert_eq!(session.host_time_sample(), Some(sample("08:00")));
    }
}
