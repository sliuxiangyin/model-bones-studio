//! Shared screen-space hit testing for hover, press and captured drags.
use glam::Vec2;
type Endpoint = (Vec2, f32);

pub(super) fn axis_sample(mouse: Vec2, (a, wa): Endpoint, (b, wb): Endpoint) -> Option<(f32, f32)> {
    let dir = b - a;
    let len2 = dir.length_squared();
    if !(wa > 0. && wb > 0. && len2 >= 9.) {
        return None;
    }
    let t = ((mouse - a).dot(dir) / len2).clamp(0., 1.);
    let depth = (1. - t) * wb + t * wa;
    let value = t * wa / depth;
    let distance = mouse.distance_squared(a + dir * t);
    (distance.is_finite() && value.is_finite()).then_some((distance, value))
}

// Retain the perspective-correct press point even beyond the drawn handle.
pub(super) fn gaze_step(
    mouse: Vec2,
    (a, wa): Endpoint,
    (b, wb): Endpoint,
    grab: f32,
    span: f32,
    distance: f32,
) -> Option<f32> {
    let axis = b - a;
    if !(wa > 0. && wb > 0. && axis.length_squared() >= 9. && distance > 0.) {
        return None;
    }
    let t = (mouse - a).dot(axis) / axis.length_squared();
    let denom = (1. - t) * wb + t * wa;
    let step = (t * wa / denom - grab) * span / distance;
    (denom > 0. && step.is_finite()).then_some(step)
}
#[test]
fn gaze_drag_keeps_press_offset() {
    let a = (Vec2::ZERO, 1.);
    let b = (Vec2::X * 100., 2.);
    let p = Vec2::X * 75.;
    let grab = axis_sample(p, a, b).unwrap().1;
    assert_eq!(gaze_step(p, a, b, grab, 4., 20.), Some(0.));
    assert!((gaze_step(Vec2::X * 100., a, b, grab, 4., 20.).unwrap() - 0.08).abs() < 1e-5);
    assert!(gaze_step(Vec2::X * 200., a, b, grab, 4., 20.).is_none());
}

pub(super) fn nearest_axis(
    mouse: Vec2,
    axes: impl Iterator<Item = (String, Endpoint, Endpoint)>,
) -> Option<(String, f32)> {
    let mut best = None;
    let mut radius2 = 12. * 12.;
    for (name, a, b) in axes {
        if let Some((d, value)) = axis_sample(mouse, a, b)
            && d <= radius2
        {
            best = Some((name, value));
            radius2 = d;
        }
    }
    best
}

/// Once pressed, ignore the hover radius and other bones, even outside the viewport.
pub(super) fn captured_axis(
    mouse: Vec2,
    current: &str,
    opposite: Option<&str>,
    axes: impl Iterator<Item = (String, Endpoint, Endpoint)>,
) -> Option<(String, f32)> {
    let mut best = None;
    let mut min = f32::INFINITY;
    for (name, a, b) in axes {
        if name != current && Some(name.as_str()) != opposite {
            continue;
        }
        if let Some((d, t)) = axis_sample(mouse, a, b)
            && (d < min || (d == min && name == current))
        {
            min = d;
            best = Some((name, t));
        }
    }
    best
}

#[test]
fn captured_axis_crosses_neutral() {
    use model_core::face::control_rig::{ControlRig, Controls};
    let rig = ControlRig::embedded().unwrap();
    let mut c = Controls::default();
    let other = rig.opposite_axis(&c, "jawLeft");
    assert_eq!(other, Some("jawRight"));
    assert_eq!(rig.opposite_axis(&c, "jawOpen"), None);
    assert_eq!(
        rig.opposite_axis(&c, "eyeLookInLeft"),
        Some("eyeLookOutLeft")
    );
    let pick = |x| {
        captured_axis(
            Vec2::new(x, 40.),
            "jawLeft",
            other,
            [
                ("jawLeft".into(), (Vec2::ZERO, 1.), (Vec2::X * 25., 1.)),
                ("jawRight".into(), (Vec2::ZERO, 1.), (-Vec2::X * 50., 1.)),
                ("jawOpen".into(), (Vec2::ZERO, 1.), (Vec2::Y * 50., 1.)),
            ]
            .into_iter(),
        )
        .unwrap()
    };
    for (x, amount) in [(25., 1.), (0., 0.), (-25., -0.5), (-80., -1.), (25., 1.)] {
        let (name, v) = pick(x);
        rig.set_fraction(&mut c, &name, v).unwrap();
        let signed = rig.amount(&c, "jawLeft").unwrap() - rig.amount(&c, "jawRight").unwrap();
        assert!((signed - amount).abs() < 1e-5);
    }
}

#[test]
fn nearest_control_axis() {
    let axis = |name: &str, y| {
        (
            name.to_owned(),
            (Vec2::new(0., y), 1.),
            (Vec2::new(30., y), 2.),
        )
    };
    let pick = |y| {
        nearest_axis(
            Vec2::new(15., y),
            [axis("other", 0.), axis("active", 10.)].into_iter(),
        )
    };
    assert_eq!(pick(1.), Some(("other".into(), 1. / 3.)));
    assert_eq!(pick(5.).unwrap().0, "active");
    assert!(pick(23.).is_none());
    assert!(axis_sample(Vec2::ZERO, (Vec2::ZERO, -1.), (Vec2::X * 30., 1.)).is_none());
    assert!(axis_sample(Vec2::ZERO, (Vec2::ZERO, 1.), (Vec2::X, 1.)).is_none());
    assert_eq!(
        axis_sample(Vec2::X * 100., (Vec2::ZERO, 1.), (Vec2::X * 30., 2.))
            .unwrap()
            .1,
        1.
    );
}
