use super::StudioPrototype;
use crate::render::RenderCommand;

#[derive(Default)]
pub(crate) struct RegionView {
    pub hidden: u32,
    pub collapsed: bool,
    pub colored: bool,
    solo: Option<(u32, u32)>,
}

impl RegionView {
    fn toggle(&mut self, all: u32, bit: u32, solo: bool) {
        if bit == 0 {
            self.hidden = if self.hidden & all == all { 0 } else { all };
            self.solo = None;
        } else if solo {
            let (current, original) = self.solo.unwrap_or((0, self.hidden));
            if current == bit {
                self.hidden = original & all;
                self.solo = None;
            } else {
                self.solo = Some((bit, original));
                self.hidden = all & !bit;
            }
        } else {
            self.solo = None;
            self.hidden ^= bit;
        }
    }
}

impl StudioPrototype {
    pub(crate) fn available_regions(&self) -> u32 {
        self.shared_rig.get().map_or(0, |rig| rig.available_regions)
    }

    pub(crate) fn toggle_region_colors(&mut self) {
        if self.model_open_rx.is_some() || self.available_regions() == 0 {
            self.status = "当前模型暂无可显示的身体分区".into();
            return;
        }
        self.regions.colored = !self.regions.colored;
        self.flash_region(0);
    }

    pub(crate) fn region_eye(&mut self, bit: u32, solo: bool) {
        if self.model_open_rx.is_some() {
            return;
        }
        self.regions.toggle(self.available_regions(), bit, solo);
        self.flash_region(0);
    }

    pub(crate) fn flash_region(&mut self, bit: u32) {
        if self.model_open_rx.is_some() {
            return;
        }
        let hidden = self.regions.hidden;
        if self
            .render_command_tx
            .send(RenderCommand::Regions {
                hidden,
                flash: bit & !hidden,
                colored: self.regions.colored,
            })
            .is_err()
        {
            self.status = "渲染线程已退出，无法更新区域".into();
        }
    }
}

#[test]
fn region_solo_preserves_original_across_switches() {
    let mut view = RegionView::default();
    view.toggle(7, 1, false);
    view.toggle(7, 1, true);
    assert_eq!(view.hidden, 6);
    view.toggle(7, 2, true);
    assert_eq!(view.hidden, 5);
    view.toggle(7, 2, true);
    assert_eq!(view.hidden, 1);
    view.toggle(7, 0, false);
    assert_eq!(view.hidden, 7);
    view.toggle(7, 0, false);
    assert_eq!(view.hidden, 0);
}
