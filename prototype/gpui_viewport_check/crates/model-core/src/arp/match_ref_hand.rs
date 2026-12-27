//! `_match_ref` 的手掌与手指拟合段（`match_ref.rs` 的续实现，LEGACY 手指语义）。

use super::match_ref::{Fit, Result, Side};
use glam::Vec3;

impl Fit<'_> {
    pub(super) fn fit_hand(&mut self, side: Side) -> Result<()> {
        let s = side.suffix();
        let hand = self.idx(&format!("hand_ref{s}"))?;
        let forearm = self.idx(&format!("forearm_ref{s}"))?;
        let hand_head = self.rig.head(hand);
        let middle = self.middle_marker(side);
        let hand_tail = match middle {
            Some(pos) => hand_head + (self.to_arm(pos) - hand_head) * 0.6,
            None => hand_head + (self.rig.tail(forearm) - self.rig.head(forearm)) / 3.0,
        };
        self.rig.set_tail(hand, hand_tail);
        self.fit_hand_roll(side, hand)
    }

    fn middle_marker(&self, side: Side) -> Option<Vec3> {
        if self.input.fingers_to_detect == 0 {
            return None;
        }
        let auto_name = self.auto("middle_bot", side);
        let marker_name = format!("middle1_loc{}", side.marker_suffix());
        self.markers
            .get(&auto_name)
            .or_else(|| self.markers.get(&marker_name))
    }

    fn fit_hand_roll(&mut self, side: Side, hand: usize) -> Result<()> {
        let left = self.hand_roll_marker(side, "pinky_root", "pinky1_loc", true);
        let right = self.hand_roll_marker(side, "index_root", "index1_loc", false);
        if let (Some(left_pos), Some(right_pos)) = (left, right) {
            let hand_loc = self.marker(&self.auto("hand_loc", side))?;
            let mut normal = (left_pos - right_pos).cross(hand_loc - right_pos);
            if normal.length() > 0.0 {
                normal = normal.normalize();
            }
            if side.is_right() {
                normal = -normal;
            }
            // 原版把光标放在 hand_loc + hand_normal * rig.dimensions[0]；
            // hand_ref.head 恰好等于 hand_loc/scale，方向只由 hand_normal 决定。
            let cursor = self.to_arm(hand_loc) + normal;
            self.rig.calculate_roll_cursor(hand, cursor);
        } else {
            self.rig.calculate_roll_global_axis(hand, Vec3::Z);
        }
        Ok(())
    }

    fn hand_roll_marker(
        &self,
        side: Side,
        primary: &str,
        marker_base: &str,
        ring_fallback: bool,
    ) -> Option<Vec3> {
        if let Some(p) = self.markers.get(&self.auto(primary, side)) {
            return Some(p);
        }
        if ring_fallback {
            if let Some(p) = self.markers.get(&self.auto("ring_root", side)) {
                return Some(p);
            }
        }
        self.markers
            .get(&format!("{marker_base}{}", side.marker_suffix()))
    }

    pub(super) fn fit_fingers(&mut self, side: Side) -> Result<()> {
        let hand = self.idx(&format!("hand_ref{}", side.suffix()))?;
        let to_detect = self.input.fingers_to_detect as usize;
        let mut fingers: Vec<&str> = vec!["thumb", "index", "middle", "ring", "pinky"];
        if to_detect == 4 {
            fingers.retain(|f| *f != "index");
        }
        let bases = self.place_finger_bases(side, &fingers)?;
        let joints = self.place_finger_joints(side, &fingers, to_detect);
        let found = bases || joints;
        if self.input.fingers_enable {
            if to_detect == 0 || !found {
                self.translate_fingers(side, hand, to_detect)?;
            }
        } else {
            let tip_name = format!("hand_tip_loc{}", side.marker_suffix());
            if let Some(tip) = self.markers.get(&tip_name) {
                if self.input.smart_depth {
                    self.rig.set_tail(hand, self.to_arm(tip));
                }
            }
        }
        Ok(())
    }

    fn place_finger_bases(&mut self, side: Side, fingers: &[&str]) -> Result<bool> {
        let mut found = false;
        let s = side.suffix();
        let hand = self.idx(&format!("hand_ref{s}"))?;
        for finger in fingers.iter().skip(1) {
            let root_key = self.auto(&format!("{finger}_root"), side);
            if !self.markers.contains(&root_key) {
                continue;
            }
            found = true;
            let base = self.idx(&format!("{finger}1_base_ref{s}"))?;
            let head = self.marker_arm(&root_key)?;
            let tail = self.marker_arm(&self.auto(&format!("{finger}_bot"), side))?;
            self.rig.set_head(base, head);
            self.rig.set_tail(base, tail);
            let hand_z = self.rig.z_axis(hand);
            self.rig.align_bone_z_axis(base, hand_z);
        }
        Ok(found)
    }

    fn place_finger_joints(&mut self, side: Side, fingers: &[&str], to_detect: usize) -> bool {
        let mut found = false;
        for (f, finger) in fingers.iter().enumerate().take(to_detect.min(fingers.len())) {
            let bot_key = self.auto(&format!("{finger}_bot"), side);
            if !self.markers.contains(&bot_key) {
                continue;
            }
            found = true;
            let _ = self.place_finger_chain(side, finger, f == 0);
        }
        found
    }

    fn place_finger_chain(&mut self, side: Side, finger: &str, thumb: bool) -> Result<()> {
        let s = side.suffix();
        let hand = self.idx(&format!("hand_ref{s}"))?;
        let head_base = if thumb { "root" } else { "bot" };
        let phalanx1 = self.idx(&format!("{finger}1_ref{s}"))?;
        let head = self.marker_arm(&self.auto(&format!("{finger}_{head_base}"), side))?;
        let tail = self.marker_arm(&self.auto(&format!("{finger}_phal_2"), side))?;
        self.rig.set_head(phalanx1, head);
        self.rig.set_tail(phalanx1, tail);
        self.align_finger(phalanx1, hand, thumb);
        let phalanx2 = self.idx(&format!("{finger}2_ref{s}"))?;
        let tail2 = self.marker_arm(&self.auto(&format!("{finger}_phal_1"), side))?;
        self.rig.set_tail(phalanx2, tail2);
        self.align_finger(phalanx2, hand, thumb);
        let phalanx3 = self.idx(&format!("{finger}3_ref{s}"))?;
        let tail3 = self.marker_arm(&self.auto(&format!("{finger}_top"), side))?;
        self.rig.set_tail(phalanx3, tail3);
        self.align_finger(phalanx3, hand, thumb);
        Ok(())
    }

    fn align_finger(&mut self, bone: usize, hand: usize, thumb: bool) {
        if thumb {
            self.rig.calculate_roll_global_axis(bone, Vec3::NEG_Y);
        } else {
            let hand_x = self.rig.x_axis(hand);
            self.rig.align_bone_x_axis(bone, hand_x);
        }
    }

    fn translate_fingers(&mut self, side: Side, hand: usize, to_detect: usize) -> Result<()> {
        let finger_ref = match to_detect {
            4 => "middle",
            3 => "ring",
            _ => "index",
        };
        let base = self.idx(&format!("{finger_ref}1_base_ref{}", side.suffix()))?;
        let offset = self.rig.tail(hand) - self.rig.head(base);
        for bone in self.rig.descendants(hand) {
            self.rig.translate(bone, offset);
        }
        Ok(())
    }
}
