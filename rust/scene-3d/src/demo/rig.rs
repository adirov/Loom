use super::*;
use loom_terrain_particles::rig_math::{
    axis_angle, from_to, inverse_quat, length, mul_quat, unit_quat,
};
const JOINTS: [(&str, i32, V); 26] = [
    ("root", -1, [0., 0., 0.]),
    ("hips", 0, [0., 0.95, 0.]),
    ("spine_1", 1, [0., 1.08, 0.]),
    ("spine_2", 2, [0., 1.22, 0.]),
    ("spine_3", 3, [0., 1.36, 0.]),
    ("neck", 4, [0., 1.5, 0.]),
    ("head", 5, [0., 1.6, 0.]),
    ("upperarm_L", 4, [0.2, 1.45, 0.]),
    ("forearm_L", 7, [0.22, 1.17, 0.]),
    ("hand_L", 8, [0.23, 0.92, 0.]),
    ("upperarm_R", 4, [-0.2, 1.45, 0.]),
    ("forearm_R", 10, [-0.22, 1.17, 0.]),
    ("hand_R", 11, [-0.23, 0.92, 0.]),
    ("thigh_L", 1, [0.1, 0.92, 0.]),
    ("shin_L", 13, [0.1, 0.5, 0.01]),
    ("foot_L", 14, [0.1, 0.08, 0.]),
    ("toe_L", 15, [0.1, 0.02, 0.13]),
    ("thigh_R", 1, [-0.1, 0.92, 0.]),
    ("shin_R", 17, [-0.1, 0.5, 0.01]),
    ("foot_R", 18, [-0.1, 0.08, 0.]),
    ("toe_R", 19, [-0.1, 0.02, 0.13]),
    ("scarf_1", 5, [0., 1.46, -0.1]),
    ("scarf_2", 21, [0., 1.34, -0.13]),
    ("scarf_3", 22, [0., 1.22, -0.15]),
    ("scarf_4", 23, [0., 1.1, -0.16]),
    ("scarf_5", 24, [0., 0.98, -0.17]),
];
pub(super) fn make() -> Vec<u8> {
    let bones = JOINTS.map(|(name, parent, bind)| Bone {
        name,
        parent,
        bind,
        local: if parent < 0 {
            bind
        } else {
            sub(bind, JOINTS[parent as usize].2)
        },
    });
    let mut shape: [Geometry; 4] = std::array::from_fn(|_| Geometry::default());
    shape[1].cuboid([0., 0.92, 0.], [0.3, 0.16, 0.2], [0.; 4], Skin::Rigid(1));
    shape[0].cuboid([0., 1.15, 0.], [0.32, 0.16, 0.2], [0.; 4], Skin::Rigid(2));
    shape[0].cuboid([0., 1.29, 0.], [0.34, 0.16, 0.21], [0.; 4], Skin::Rigid(3));
    shape[0].cuboid([0., 1.42, 0.], [0.36, 0.14, 0.21], [0.; 4], Skin::Rigid(4));
    shape[2].cuboid([0., 1.54, 0.], [0.1, 0.08, 0.1], [0.; 4], Skin::Rigid(5));
    shape[2].cuboid(
        [0., 1.72, 0.01],
        [0.26, 0.26, 0.26],
        [0.; 4],
        Skin::Rigid(6),
    );
    shape[0].cuboid(
        [0.21, 1.31, 0.],
        [0.09, 0.28, 0.09],
        [0.; 4],
        Skin::Rigid(7),
    );
    shape[2].cuboid(
        [0.225, 1.05, 0.],
        [0.08, 0.25, 0.08],
        [0.; 4],
        Skin::Rigid(8),
    );
    shape[0].cuboid(
        [-0.21, 1.31, 0.],
        [0.09, 0.28, 0.09],
        [0.; 4],
        Skin::Rigid(10),
    );
    shape[2].cuboid(
        [-0.225, 1.05, 0.],
        [0.08, 0.25, 0.08],
        [0.; 4],
        Skin::Rigid(11),
    );
    shape[1].cuboid(
        [0.1, 0.71, 0.],
        [0.13, 0.42, 0.14],
        [0.; 4],
        Skin::Rigid(13),
    );
    shape[1].cuboid(
        [0.1, 0.29, 0.],
        [0.11, 0.42, 0.12],
        [0.; 4],
        Skin::Rigid(14),
    );
    shape[3].cuboid(
        [0.1, 0.04, 0.05],
        [0.11, 0.08, 0.22],
        [0.; 4],
        Skin::Rigid(15),
    );
    shape[1].cuboid(
        [-0.1, 0.71, 0.],
        [0.13, 0.42, 0.14],
        [0.; 4],
        Skin::Rigid(17),
    );
    shape[1].cuboid(
        [-0.1, 0.29, 0.],
        [0.11, 0.42, 0.12],
        [0.; 4],
        Skin::Rigid(18),
    );
    shape[3].cuboid(
        [-0.1, 0.04, 0.05],
        [0.11, 0.08, 0.22],
        [0.; 4],
        Skin::Rigid(19),
    );
    shape[3].cuboid(
        [0., 1.4, -0.115],
        [0.14, 0.12, 0.03],
        [0.; 4],
        Skin::Rigid(21),
    );
    shape[3].cuboid(
        [0., 1.28, -0.14],
        [0.13, 0.12, 0.03],
        [0.; 4],
        Skin::Rigid(22),
    );
    shape[3].cuboid(
        [0., 1.16, -0.155],
        [0.12, 0.12, 0.03],
        [0.; 4],
        Skin::Rigid(23),
    );
    shape[3].cuboid(
        [0., 1.04, -0.165],
        [0.11, 0.12, 0.03],
        [0.; 4],
        Skin::Rigid(24),
    );
    let colors = [
        [0.78, 0.68, 0.52, 1.],
        [0.26, 0.32, 0.44, 1.],
        [0.93, 0.77, 0.62, 1.],
        [0.86, 0.22, 0.2, 1.],
    ];
    let materials = colors.map(|color| material(color, false)).into();
    let walk = gait(&bones, "walk", 0.9, 1.2, 0.6, 0.09, 0.11, 22.);
    let jog = gait(&bones, "jog", 0.6, 2.8, 0.4, 0.11, 0.16, 38.);
    let idle = Animation::new(&bones, "idle", 2.5, 20, &[], |u, t, q| {
        let s = (2. * PI * (u % 1.)).sin();
        t[1][1] -= 0.03 + 0.005 * s;
        leg(q, 13, t[1], [0.1, 0.08, 0.]);
        leg(q, 17, t[1], [-0.1, 0.08, 0.]);
        q[3] = pitch(1.5 * s);
        q[7] = axis_angle(0.06, [0., 0., 1.]);
        q[10] = axis_angle(-0.06, [0., 0., 1.]);
    });
    let breathe = Animation::new(&bones, "breathe", 3., 12, &[], |u, _, q| {
        let s = (PI * (u % 1.)).sin();
        q[4] = pitch(-4. * s * s);
        q[6] = pitch(3. * s * s);
    });
    build(
        &bones,
        &shape,
        materials,
        Vec::new(),
        &[walk, jog, idle, breathe],
    )
}

fn pitch(degrees: f32) -> Q {
    axis_angle(degrees * PI / 180., [1., 0., 0.])
}

fn leg(pose: &mut [Q], i: usize, hips: V, ankle: V) {
    let hip = add(hips, sub(JOINTS[i].2, JOINTS[1].2));
    let upper = sub(JOINTS[i + 1].2, JOINTS[i].2);
    let lower = sub(JOINTS[i + 2].2, JOINTS[i + 1].2);
    let (a, b) = (length(upper), length(lower));
    let target = sub(ankle, hip);
    let d = length(target).clamp(0.05, a + b - 0.002);
    let phi = target[2].atan2(-target[1]);
    let alpha = ((a * a + d * d - b * b) / (2. * a * d))
        .clamp(-1., 1.)
        .acos();
    let thigh = [0., -(phi + alpha).cos(), (phi + alpha).sin()];
    let knee = add(hip, scale(thigh, a));
    let unit = crate::normalized;
    let shin = unit(sub(add(hip, scale(unit(target), d)), knee));
    let thigh_rotation = from_to(unit(upper), thigh);
    let shin_rotation = from_to(unit(lower), shin);
    pose[i] = thigh_rotation;
    pose[i + 1] = unit_quat(mul_quat(inverse_quat(thigh_rotation), shin_rotation));
    pose[i + 2] = unit_quat(inverse_quat(shin_rotation));
}

fn gait(
    bones: &[Bone],
    name: &'static str,
    duration: f32,
    speed: f32,
    stance: f32,
    drop: f32,
    lift: f32,
    arms: f32,
) -> Animation {
    let stride = speed * duration * stance;
    Animation::new(bones, name, duration, 36, &[], |u, t, q| {
        let u = u % 1.;
        t[1][1] -= drop;
        for (leg_index, arm_index, x, offset) in [(13, 10, 0.1, 0.), (17, 7, -0.1, 0.5)] {
            let f = (u + offset) % 1.;
            let (y, z) = if f < stance {
                (0.08, stride / 2. - stride * (f / stance))
            } else {
                let s = (f - stance) / (1. - stance);
                let eased = s * s * (3. - 2. * s);
                (0.08 + lift * (PI * s).sin(), -stride / 2. + stride * eased)
            };
            leg(q, leg_index, t[1], [x, y, z]);
            q[arm_index] = pitch(-(2. * PI * f).cos() * arms);
        }
        q[2] = pitch(3. + 2. * (4. * PI * u).sin());
    })
}
