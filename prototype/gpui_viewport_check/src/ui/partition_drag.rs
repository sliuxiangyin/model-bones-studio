//! A drag belongs to the viewport that received the press, regardless of hover.
use super::*;

impl Workspace {
    pub(crate) fn drag_active(&self) -> bool {
        self.last.is_some()
    }
    pub(super) fn leave_hover(&mut self) {
        self.gesture.hover = false;
        if self.last.is_some() {
            self.trace_input("hover-out:keep-drag");
        }
    }

    pub(crate) fn partition_deactivated(&mut self) {
        self.gesture.transform = None;
        self.gesture.held = false;
        self.gesture.hover = false;
        if self.last.is_some() || self.controls.edit.is_some() {
            self.trace_input("end:window-deactivated");
            self.finish(true);
        }
    }

    pub(super) fn drag_at(&mut self, xy: [f32; 2], side: f32, left: bool) -> bool {
        let Some(old) = self.last else { return false };
        if !left {
            self.trace_input("end:move-without-left");
            self.finish(false);
            return true;
        }
        if self.controls.edit.is_some() {
            if self.pending_click && (xy[0] - old[0]).hypot(xy[1] - old[1]) * side < 6. {
                return true;
            }
            self.pending_click = false;
            self.last = Some(xy);
            self.controls.cursor = xy;
            self.motion.latest = Some(xy);
            self.controls.overlay_only = true;
            return true;
        }
        if self.pan_origin.is_none() && self.gesture.start.is_none() {
            return false;
        }
        self.controls.cursor = xy;
        if self.pan_origin.is_some() {
            self.pan_to(xy);
            return true;
        }
        let distance = (xy[0] - old[0]).hypot(xy[1] - old[1]) * side * 0.5;
        if self.pending_click && distance < 3. {
            return true;
        }
        if !self.gesture.held && !self.gesture.dragging {
            self.trace_input("end:s-released-before-drag");
            self.finish(true);
            return true;
        }
        self.pending_click = false;
        self.last = Some(xy);
        let started = !self.gesture.dragging;
        self.pull_ring(xy);
        self.trace_input(if started { "drag-start" } else { "move-left" });
        true
    }

    pub(super) fn release_drag(&mut self, xy: [f32; 2], side: f32, inside: bool) {
        if self.last.is_none() {
            return;
        }
        self.drag_at(xy, side, true);
        if self.last.is_none() {
            return;
        }
        if inside
            && self.controls.edit.is_none()
            && self.pending_click
            && self.gesture.start.is_none()
            && let Some(pos) = self.last
        {
            self.click_surface(pos);
        }
        self.trace_input(&format!("end:left-up inside={inside} release={xy:.4?}"));
        self.finish(false);
        self.trace_input("committed");
    }
}

#[cfg(test)]
pub(super) fn replay(w: &mut Workspace) {
    // Session 37776, gestures 4 and 6. Hover dropped before the first move and mid-drag.
    let radius = |w: &Workspace| w.ring.as_ref().unwrap().radii[0];
    let initial = radius(w);
    w.down([-0.2852, -0.2197], false, false);
    w.leave_hover();
    assert!(w.drag_at([-0.5410, -0.1497], 915., true));
    assert!(radius(w) < initial);
    w.release_drag([-0.5410, -0.1497], 915., true);
    assert!(w.last.is_none() && w.gesture.start.is_none());
    w.down([-0.3202, -0.3180], false, false);
    assert!(w.drag_at([-0.4033, -0.3137], 915., true));
    let mid = radius(w);
    w.leave_hover();
    assert!(w.drag_at([-0.5694, -0.2656], 915., true));
    assert!(radius(w) < mid);
    w.release_drag([-1.05, -0.2656], 915., false);
    assert!(w.last.is_none() && !w.gesture.dragging);
    let saved = radius(w);
    w.down([0., 0.], false, false);
    assert!(w.drag_at([0.2, 0.], 915., true));
    w.partition_deactivated();
    assert!(!w.gesture.held && w.last.is_none());
    assert_eq!(saved, radius(w));
    w.ring_key("s");
}

// Registered during paint for this frame only. Never capture a press originating in a panel.
pub(super) fn listen(owner: WeakEntity<StudioPrototype>, b: Bounds<Pixels>, window: &mut Window) {
    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
        if !phase.capture() {
            return;
        }
        let _ = owner.update(cx, |s, cx| {
            let Some(w) = s.partition.as_mut() else {
                return;
            };
            if w.drag_at(
                super::coordinates(b, ev.position),
                f32::from(b.size.width),
                ev.pressed_button == Some(MouseButton::Left),
            ) {
                cx.notify();
            }
        });
    });
}
