use glam::{Mat3, Vec3};
use model_core::pose::{
    ControllerValues, PoseState, RigBind, apply_finger_controllers, compute_joint_matrices,
    controller_by_id, solve_two_bone_ik,
};

pub(super) struct Cases {
    pub list: Vec<(String, PoseState)>,
    pub missed: Vec<String>,
}
impl Cases {
    fn add(&mut self, b: &RigBind, name: String, p: PoseState) {
        let m = compute_joint_matrices(b, &p);
        if m.iter().all(|x| x.is_finite())
            && m.iter()
                .any(|x| !x.abs_diff_eq(glam::Mat4::IDENTITY, 0.0001))
        {
            self.list.push((name, p))
        } else {
            self.missed.push(name)
        }
    }
    fn limb(&mut self, b: &RigBind, id: &str, label: &str, sign: f32, arm: bool) {
        let Some(chain) = controller_by_id(id).and_then(|d| d.ik_chain) else {
            self.missed.push(label.into());
            return;
        };
        let [Some(a), Some(k), Some(c)] = chain.map(|n| b.bone_index(n).map(|i| b.bone_head(i)))
        else {
            self.missed.push(label.into());
            return;
        };
        let (l, r) = (a.distance(k), k.distance(c));
        let mut run = |name: String, offset: Vec3| {
            let mut p = PoseState::rest(b.bone_count());
            solve_two_bone_ik(
                b,
                &mut p,
                chain,
                a + offset,
                if arm { Vec3::Y } else { Vec3::NEG_Y },
            );
            self.add(b, format!("{label}{name}"), p);
        };
        for angle in [30, 60, 90, 120, 150, 173] {
            if !arm && angle > 90 {
                break;
            }
            let (s, t) = (angle as f32).to_radians().sin_cos();
            let side = if angle == 173 {
                Vec3::new(0.12 * sign, 0., 0.992)
            } else {
                Vec3::new(s * sign, 0., -t)
            };
            run(format!("侧举 {angle}°"), side * (l + r));
            run(format!("前举 {angle}°"), Vec3::new(0., -s, -t) * (l + r));
        }
        for angle in [15, 30] {
            let (s, t) = (angle as f32).to_radians().sin_cos();
            run(format!("后摆 {angle}°"), Vec3::new(0., s, -t) * (l + r));
        }
        for angle in [45, 90, 120] {
            let (s, t) = (angle as f32).to_radians().sin_cos();
            run(
                format!("屈{} {angle}°", if arm { "肘" } else { "膝" }),
                Vec3::new(
                    if arm { sign * l } else { 0. },
                    if arm { -s * r } else { s * r },
                    if arm { -t * r } else { -l - t * r },
                ),
            );
        }
    }
    fn rotate(&mut self, b: &RigBind, id: &str, label: &str) {
        let Some(i) = controller_by_id(id).and_then(|d| b.bone_index(d.bone)) else {
            self.missed.push(label.into());
            return;
        };
        for (axis, key) in ["X", "Y", "Z"].into_iter().enumerate() {
            for angle in [-30, -15, 15, 30] {
                let mut p = PoseState::rest(b.bone_count());
                p.apply_world_delta(
                    b,
                    i,
                    Mat3::from_axis_angle(
                        [Vec3::X, Vec3::Y, Vec3::Z][axis],
                        (angle as f32).to_radians(),
                    ),
                );
                self.add(b, format!("{label} {key} {angle}°"), p);
            }
        }
    }
}
pub(super) fn generate(b: &RigBind) -> Cases {
    let mut tests = Cases {
        list: vec![],
        missed: vec![],
    };
    for (side, (suffix, label, sign)) in [("l", "左", 1.), ("r", "右", -1.)].into_iter().enumerate()
    {
        for (id, part, arm, tip) in [("hand", "臂", true, "腕"), ("foot", "腿", false, "踝")] {
            let key = format!("{id}_{suffix}");
            tests.limb(b, &key, &format!("{label}{part}"), sign, arm);
            tests.rotate(b, &key, &format!("{label}{tip}"));
        }
        for (digit, name) in ["拇指", "食指", "中指", "无名指", "小指", "握拳"]
            .iter()
            .enumerate()
        {
            for percent in [50, 100] {
                let mut v = ControllerValues::default();
                let t = percent as f32 / 100.;
                if digit == 5 {
                    v.finger_curl[side] = [t; 5]
                } else {
                    v.finger_curl[side][digit] = t
                }
                let mut p = PoseState::rest(b.bone_count());
                apply_finger_controllers(b, &mut p, &v);
                tests.add(b, format!("{label}{name} {percent}%"), p);
            }
        }
    }
    for (name, x, z) in [
        ("双臂斜举 135°", 0.707, 0.707),
        ("双臂上举 173°", 0.12, 0.992),
    ] {
        let mut p = PoseState::rest(b.bone_count());
        let mut solved = 0;
        for (id, sign) in [("hand_l", 1.), ("hand_r", -1.)] {
            let Some(chain) = controller_by_id(id).and_then(|d| d.ik_chain) else {
                continue;
            };
            let [Some(a), Some(k), Some(c)] =
                chain.map(|n| b.bone_index(n).map(|i| b.bone_head(i)))
            else {
                continue;
            };
            solve_two_bone_ik(
                b,
                &mut p,
                chain,
                a + Vec3::new(sign * x, 0., z) * (a.distance(k) + k.distance(c)),
                Vec3::Y,
            );
            solved += 1;
        }
        if solved == 2 {
            tests.add(b, name.into(), p)
        } else {
            tests.missed.push(name.into());
        }
    }
    tests.rotate(b, "chest", "胸");
    tests.rotate(b, "neck", "颈");
    tests
}
