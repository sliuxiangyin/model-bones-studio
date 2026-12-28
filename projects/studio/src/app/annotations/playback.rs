//! One decoded clip per playback session. The viewport clock never performs file I/O.
use super::{AnnotationOverlayState, AppMode, StudioPrototype};
use anyhow::{Context, Result, ensure};
use model_core::{
    face::{control_rig::ControlClip, morph::MorphRuntime},
    project::{self, Group},
};
use std::{
    sync::Weak,
    time::{Duration, Instant},
};

pub(crate) struct FacePlayer {
    mesh: Weak<MorphRuntime>,
    clip: ControlClip,
    start: Option<(Instant, u32)>,
    first: u32,
    last: u32,
}
fn frame_at(base: u32, elapsed: Duration, last: u32) -> u32 {
    let n = elapsed.as_nanos() * 30 / 1_000_000_000;
    (u128::from(base) + n).min(u128::from(last)) as u32
}
impl FacePlayer {
    pub(crate) fn display(&self, frame: u32) -> (bool, f32, u32, u32) {
        (
            self.start.is_some(),
            (frame.clamp(self.first, self.last) - self.first) as f32
                / (self.last - self.first).max(1) as f32,
            self.first,
            self.last,
        )
    }
    fn matches(&self, state: &AnnotationOverlayState) -> bool {
        state.visible
            && state.show_face
            && state.preview_controls.is_some()
            && state
                .preview_identity()
                .is_some_and(|m| m.ptr_eq(&self.mesh))
    }
    fn apply(&self, state: &mut AnnotationOverlayState, frame: u32) -> Result<()> {
        ensure!(self.matches(state), "预览已切换");
        let controls = self.clip.sample(frame)?;
        state.custom_slider = None;
        state.control_drag = None;
        state.control_frame = frame;
        state.preview_controls = Some(controls);
        state.touch();
        Ok(())
    }
}
impl StudioPrototype {
    pub(crate) fn toggle_face_clip(&mut self) {
        if self.annotation_busy() {
            return;
        }
        if let Some(p) = self.face_player.as_mut()
            && p.start.take().is_some()
        {
            self.annotation_note = "已暂停，拖动时间轴可定位".into();
            return;
        }
        match self.start_face_clip() {
            Ok(p) => {
                self.face_player = Some(p);
                self.annotation_note = "播放已保存关键帧 · 30 帧/秒".into();
            }
            Err(e) => {
                self.face_player = None;
                self.annotation_note = format!("播放失败 · {e:#}");
            }
        }
    }
    fn start_face_clip(&self) -> Result<FacePlayer> {
        let s = self.annotation_state();
        let model = self.current_model().context("缺少模型")?;
        ensure!(
            self.shared_rig.get().is_some_and(|r| r.model_path == model),
            "模型已切换"
        );
        let path = project::paths_for(&model)?.file(
            Group::Morphs,
            &format!("face-controls-{:?}.json", s.expression_set),
        );
        let bytes = std::fs::read(path).context("请先保存表情关键帧")?;
        let clip = ControlClip::decode(
            &bytes,
            s.expression_set,
            s.preview_names().context("缺少网格")?,
        )?;
        let (first, last) = clip.bounds()?;
        let frame = if s.control_frame >= last {
            first
        } else {
            s.control_frame.max(first)
        };
        let player = FacePlayer {
            mesh: s.preview_identity().context("缺少网格")?,
            clip,
            first,
            last,
            start: Some((Instant::now(), frame)),
        };
        let mut state = self.annotation_overlay.lock().ok().context("预览不可用")?;
        player.apply(&mut state, frame)?;
        Ok(player)
    }
    pub(crate) fn tick_face_clip(&mut self) -> bool {
        if self.face_player.is_none() {
            return false;
        }
        if self.app_mode != AppMode::Annotate || self.annotation_busy() {
            self.face_player = None;
            return true;
        }
        let Some(p) = self.face_player.as_mut() else {
            return false;
        };
        let Ok(mut state) = self.annotation_overlay.lock() else {
            return false;
        };
        if !p.matches(&state) {
            self.face_player = None;
            return true;
        }
        let Some((start, base)) = p.start else {
            return false;
        };
        let frame = frame_at(base, start.elapsed(), p.last);
        if frame == state.control_frame && frame != p.last {
            return false;
        }
        if let Err(e) = p.apply(&mut state, frame) {
            self.annotation_note = format!("播放失败 · {e:#}");
            self.face_player = None;
        } else if frame == p.last {
            p.start = None;
            self.annotation_note = "已到最后一帧".into();
        }
        true
    }
    pub(crate) fn seek_face_clip(&mut self, t: f32) {
        let Some(p) = self.face_player.as_mut() else {
            return;
        };
        p.start = None;
        let frame =
            p.first + ((p.last - p.first) as f64 * f64::from(t.clamp(0., 1.))).round() as u32;
        if let Ok(mut state) = self.annotation_overlay.lock() {
            self.annotation_note = match p.apply(&mut state, frame) {
                Ok(()) => format!("已定位第 {frame} 帧"),
                Err(e) => format!("定位失败 · {e:#}"),
            };
        }
    }
}
#[test]
fn playback_clock() {
    assert_eq!(frame_at(1, Duration::from_millis(33), 17), 1);
    assert_eq!(frame_at(1, Duration::from_millis(34), 17), 2);
    assert_eq!(frame_at(7, Duration::from_millis(300), 17), 16);
    assert_eq!(frame_at(7, Duration::from_secs(2), 17), 17);
    assert_eq!(
        frame_at(u32::MAX - 1, Duration::from_secs(2), u32::MAX),
        u32::MAX
    );
}
