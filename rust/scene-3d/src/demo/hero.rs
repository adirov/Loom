use super::*;
use Skin::{Band, Rigid};
use loom_terrain_particles::rig_math::axis_angle;
pub(super) fn make() -> Vec<u8> {
    let bones = [
        Bone {
            name: "root",
            parent: -1,
            bind: [0., 0., 0.],
            local: [0., 0., 0.],
        },
        Bone {
            name: "hips",
            parent: 0,
            bind: [0., 0.85, 0.],
            local: [0., 0.85, 0.],
        },
        Bone {
            name: "torso",
            parent: 1,
            bind: [0., 1.10, 0.],
            local: [0., 0.25, 0.],
        },
        Bone {
            name: "head",
            parent: 2,
            bind: [0., 1.52, 0.],
            local: [0., 0.42, 0.],
        },
        Bone {
            name: "leftArm",
            parent: 2,
            bind: [-0.28, 1.40, 0.],
            local: [-0.28, 0.30, 0.],
        },
        Bone {
            name: "leftForearm",
            parent: 4,
            bind: [-0.28, 1.12, 0.],
            local: [0., -0.28, 0.],
        },
        Bone {
            name: "rightArm",
            parent: 2,
            bind: [0.28, 1.40, 0.],
            local: [0.28, 0.30, 0.],
        },
        Bone {
            name: "rightForearm",
            parent: 6,
            bind: [0.28, 1.12, 0.],
            local: [0., -0.28, 0.],
        },
        Bone {
            name: "rightHand",
            parent: 7,
            bind: [0.28, 0.86, 0.],
            local: [0., -0.26, 0.],
        },
        Bone {
            name: "leftLeg",
            parent: 1,
            bind: [-0.12, 0.80, 0.],
            local: [-0.12, -0.05, 0.],
        },
        Bone {
            name: "leftShin",
            parent: 9,
            bind: [-0.12, 0.42, 0.],
            local: [0., -0.38, 0.],
        },
        Bone {
            name: "rightLeg",
            parent: 1,
            bind: [0.12, 0.80, 0.],
            local: [0.12, -0.05, 0.],
        },
        Bone {
            name: "rightShin",
            parent: 11,
            bind: [0.12, 0.42, 0.],
            local: [0., -0.38, 0.],
        },
    ];
    let mut shape = Geometry::default();
    let navy = [0.05, 0.05, 0.45, 0.45];
    let blue = [0.55, 0.05, 0.95, 0.45];
    let skin = [0.05, 0.55, 0.45, 0.95];
    let gold = [0.55, 0.55, 0.95, 0.95];
    shape.cuboid([0., 0.88, 0.], [0.36, 0.20, 0.22], navy, Rigid(1));
    shape.cuboid(
        [0., 1.24, 0.],
        [0.40, 0.50, 0.24],
        blue,
        Band(1, 2, 0.96, 1.20),
    );
    shape.cuboid([0., 1.50, 0.02], [0.34, 0.08, 0.26], gold, Rigid(2));
    shape.cuboid([0., 1.72, 0.], [0.34, 0.34, 0.32], skin, Rigid(3));
    shape.cuboid([0., 1.74, 0.16], [0.26, 0.09, 0.04], gold, Rigid(3));
    shape.cuboid([-0.28, 1.26, 0.], [0.13, 0.28, 0.13], blue, Rigid(4));
    shape.cuboid(
        [-0.28, 0.99, 0.],
        [0.12, 0.26, 0.12],
        gold,
        Band(5, 4, 1.00, 1.14),
    );
    shape.cuboid([0.28, 1.26, 0.], [0.13, 0.28, 0.13], blue, Rigid(6));
    shape.cuboid(
        [0.28, 0.99, 0.],
        [0.12, 0.26, 0.12],
        gold,
        Band(7, 6, 1.00, 1.14),
    );
    shape.cuboid([0.28, 0.84, 0.], [0.11, 0.11, 0.11], skin, Rigid(8));
    shape.cuboid([-0.12, 0.61, 0.], [0.15, 0.38, 0.16], navy, Rigid(9));
    shape.cuboid(
        [-0.12, 0.22, 0.02],
        [0.14, 0.42, 0.18],
        gold,
        Band(10, 9, 0.36, 0.46),
    );
    shape.cuboid([0.12, 0.61, 0.], [0.15, 0.38, 0.16], navy, Rigid(11));
    shape.cuboid(
        [0.12, 0.22, 0.02],
        [0.14, 0.42, 0.18],
        gold,
        Band(12, 11, 0.36, 0.46),
    );
    let texture: Vec<u8> = (0..4096)
        .flat_map(|i| match (i % 64 < 32, i / 64 > 32) {
            (true, true) => [46, 62, 94, 255],
            (true, false) => [245, 206, 172, 255],
            (false, true) => [54, 134, 245, 255],
            (false, false) => [248, 168, 52, 255],
        })
        .collect();
    let idle = Animation::new(&bones, "idle", 1.5, 8, &[], |u, t, q| {
        let angle = u * PI * 2.;
        let s = angle.sin();
        t[1][1] = 0.85 + 0.03 * s;
        q[2] = pitch(2.5 * s);
        q[3] = axis_angle(10. * (angle * 0.5).sin() * (PI / 180.), [0., 1., 0.]);
        q[4] = axis_angle((-6. - 3. * s) * (PI / 180.), [0., 0., 1.]);
        q[6] = axis_angle((6. + 3. * s) * (PI / 180.), [0., 0., 1.]);
    });
    let walk = stride(&bones, false);
    let run = stride(&bones, true);
    let jump = Animation::new(
        &bones,
        "jump",
        0.75,
        12,
        &[(0.125, "takeoff"), (0.625, "land")],
        |u, t, q| {
            let (k, lift, lean, arm, legs) = if u <= 1. / 6. {
                (u * 6., -0.18, 18., 35., [-40., 75., -40., 75.])
            } else if u <= 5. / 6. {
                let f = (u - 1. / 6.) / (4. / 6.);
                (4. * f * (1. - f), 0.95, -8., -130., [-48., 82., -28., 52.])
            } else {
                (
                    1. - (u - 5. / 6.) * 6.,
                    -0.14,
                    14.,
                    0.,
                    [-30., 55., -30., 55.],
                )
            };
            t[1][1] = 0.85 + lift * k;
            q[2] = pitch(lean * k);
            if arm != 0. {
                q[4] = pitch(arm * k);
                q[6] = q[4];
            }
            for (joint, angle) in q[9..13].iter_mut().zip(legs) {
                *joint = pitch(angle * k);
            }
        },
    );
    build(
        &bones,
        &[shape],
        vec![material([1.; 4], true)],
        vec![Texture {
            width: 64,
            height: 64,
            rgba: &texture,
        }],
        &[idle, walk, run, jump],
    )
}
fn pitch(degrees: f32) -> Q {
    axis_angle(degrees * (PI / 180.), [1., 0., 0.])
}

fn stride(bones: &[Bone], fast: bool) -> Animation {
    let events: &'static [(f32, &'static str)] = if fast {
        &[(0.125, "footstep_left"), (0.375, "footstep_right")]
    } else {
        &[(0.25, "footstep_left"), (0.75, "footstep_right")]
    };
    let (name, duration, height, lift, turn, lean, arm, leg, knee) = if fast {
        ("run", 0.5, 0.82, 0.11, 10., 16., 58., 62., 65.)
    } else {
        ("walk", 1., 0.85, 0.05, 6., 5., 32., 36., 28.)
    };
    Animation::new(bones, name, duration, 12, events, |u, t, q| {
        let (s, c) = (u * PI * 2.).sin_cos();
        t[1][1] = height + lift * s.abs();
        q[1] = axis_angle(turn * s * (PI / 180.), [0., 1., 0.]);
        q[2] = pitch(lean);
        if fast {
            q[3] = pitch(-10.);
        }
        for (i, sign) in [(0, 1.), (2, -1.)] {
            q[4 + i] = pitch(-arm * s * sign);
            q[5 + i] = pitch(if fast {
                -55.
            } else {
                -18. - 12. * (s * sign).max(0.)
            });
            q[9 + i] = pitch(leg * s * sign);
            q[10 + i] = pitch(knee * (-c * sign).max(0.));
        }
    })
}
