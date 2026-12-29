use super::{PI, Y, local};
use crate::math::{V3, V4};
use crate::testing::Writer;

const X: V3 = [1., 0., 0.];
const Z: V3 = [0., 0., 1.];
const TAU: f32 = 2. * PI;

fn quat(axis: V3, degrees: f32) -> V4 {
    let a = degrees * PI / 180. * 0.5;
    let [x, y, z] = axis.map(|n| n * a.sin());
    [x, y, z, a.cos()]
}

fn mul([x, y, z, w]: V4, [i, j, k, r]: V4) -> V4 {
    [
        w * i + x * r + y * k - z * j,
        w * j + y * r + z * i - x * k,
        w * k + z * r + x * j - y * i,
        w * r - x * i - y * j - z * k,
    ]
}

fn crouch(t: f32) -> f32 {
    fn smooth(x: f32) -> f32 {
        let c = x.clamp(0., 1.);
        c * c * (3. - 2. * c)
    }
    if t < 0.2 {
        smooth(t / 0.2)
    } else if t < 0.35 {
        1. - smooth((t - 0.2) / 0.15)
    } else if t < 0.62 {
        0.
    } else if t < 0.72 {
        smooth((t - 0.62) / 0.1)
    } else {
        1. - smooth((t - 0.72) / 0.18)
    }
}

fn air(t: f32) -> f32 {
    if t > 0.25 && t < 0.68 {
        ((t - 0.25) / 0.43 * PI).sin()
    } else {
        0.
    }
}

struct Clip {
    name: &'static str,
    duration: f32,
    keys: u32,
    interpolation: &'static str,
    rotations: &'static [(usize, fn(f32) -> V4)],
    translation: Option<(usize, fn(f32) -> V3)>,
}

fn dance(t: f32, first: f32, second: f32) -> f32 {
    if (t * 4.) as u32 % 2 == 0 {
        first
    } else {
        second
    }
}

fn clips() -> [Clip; 6] {
    [
        Clip {
            name: "idle",
            duration: 2.4,
            keys: 24,
            interpolation: "LINEAR",
            rotations: &[
                (3, |t| quat(X, 3. * (TAU * t / 2.4).sin())),
                (5, |t| quat(Y, 14. * (TAU * t / 2.4).sin())),
                (6, |t| quat(Z, 7. + 2. * (TAU * t / 2.4).sin())),
                (9, |t| quat(Z, -7. - 2. * (TAU * t / 2.4).sin())),
                (18, |t| quat(Y, t / 2.4 * 360.)),
            ],
            translation: Some((18, |t| {
                [0., local(18)[1] + 0.02 * (2. * TAU * t / 2.4).sin(), 0.]
            })),
        },
        Clip {
            name: "walk",
            duration: 1.,
            keys: 16,
            interpolation: "LINEAR",
            rotations: &[
                (3, |t| quat(Y, 6. * (TAU * t).sin())),
                (6, |t| mul(quat(Z, 6.), quat(X, -22. * (TAU * t).sin()))),
                (7, |_| quat(X, -16.)),
                (9, |t| mul(quat(Z, -6.), quat(X, 22. * (TAU * t).sin()))),
                (10, |_| quat(X, -16.)),
                (12, |t| quat(X, 28. * (TAU * t).sin())),
                (13, |t| quat(X, 8. + 34. * (TAU * t + 1.2).sin().max(0.))),
                (15, |t| quat(X, -28. * (TAU * t).sin())),
                (16, |t| {
                    quat(X, 8. + 34. * (TAU * t + 1.2 + PI).sin().max(0.))
                }),
                (18, |t| quat(Y, t * 360.)),
            ],
            translation: Some((1, |t| [0., local(1)[1] + 0.025 * (2. * TAU * t).cos(), 0.])),
        },
        Clip {
            name: "run",
            duration: 0.64,
            keys: 16,
            interpolation: "LINEAR",
            rotations: &[
                (2, |_| quat(X, 12.)),
                (3, |t| {
                    mul(quat(X, 4.), quat(Y, 10. * (TAU * t / 0.64).sin()))
                }),
                (6, |t| {
                    mul(quat(Z, 8.), quat(X, -42. * (TAU * t / 0.64).sin()))
                }),
                (7, |_| quat(X, -70.)),
                (9, |t| {
                    mul(quat(Z, -8.), quat(X, 42. * (TAU * t / 0.64).sin()))
                }),
                (10, |_| quat(X, -70.)),
                (12, |t| quat(X, 46. * (TAU * t / 0.64).sin())),
                (13, |t| {
                    quat(X, 12. + 70. * (TAU * t / 0.64 + 1.3).sin().max(0.))
                }),
                (15, |t| quat(X, -46. * (TAU * t / 0.64).sin())),
                (16, |t| {
                    quat(X, 12. + 70. * (TAU * t / 0.64 + 1.3 + PI).sin().max(0.))
                }),
                (18, |t| quat(Y, 2. * t / 0.64 * 360.)),
            ],
            translation: Some((1, |t| {
                [
                    0.,
                    local(1)[1] - 0.03 + 0.05 * (TAU * t / 0.64).cos().abs(),
                    0.,
                ]
            })),
        },
        Clip {
            name: "wave",
            duration: 1.6,
            keys: 4,
            interpolation: "CUBICSPLINE",
            rotations: &[
                (5, |_| quat(Z, -8.)),
                (6, |t| quat(Z, 145. + 8. * (TAU * t / 0.8).cos())),
                (7, |t| quat(Z, 28. * (TAU * t / 0.8).cos())),
                (8, |t| quat(Z, 12. * (TAU * t / 0.8).cos())),
            ],
            translation: None,
        },
        Clip {
            name: "dance",
            duration: 2.,
            keys: 8,
            interpolation: "STEP",
            rotations: &[
                (1, |t| quat(Y, dance(t, 22., -22.))),
                (5, |t| quat(Z, dance(t, 10., -10.))),
                (6, |t| quat(Z, dance(t, 150., 40.))),
                (9, |t| quat(Z, dance(t, -40., -150.))),
            ],
            translation: Some((1, |t| [0., local(1)[1] - dance(t, 0., 0.06), 0.])),
        },
        Clip {
            name: "jump",
            duration: 0.9,
            keys: 18,
            interpolation: "LINEAR",
            rotations: &[
                (6, |t| quat(Z, 8. + air(t) * 140.)),
                (9, |t| quat(Z, -8. - air(t) * 140.)),
                (12, |t| quat(X, -(42. * crouch(t) + 12. * air(t)))),
                (13, |t| quat(X, 74. * crouch(t) + 22. * air(t))),
                (15, |t| quat(X, -(42. * crouch(t) + 12. * air(t)))),
                (16, |t| quat(X, 74. * crouch(t) + 22. * air(t))),
            ],
            translation: Some((1, |t| {
                [0., local(1)[1] - 0.16 * crouch(t) + 0.4 * air(t), 0.]
            })),
        },
    ]
}

pub(super) fn add(w: &mut Writer) {
    for clip in clips() {
        let Clip {
            name,
            duration,
            keys,
            interpolation,
            ..
        } = clip;
        let mut samplers = Vec::new();
        let mut channels = Vec::new();
        let mut times: Vec<_> = (0..=keys)
            .map(|k| k as f32 * duration / keys as f32)
            .collect();
        let input = w.bounded(&times, "SCALAR");
        if interpolation == "STEP" {
            times[keys as usize] = 0.;
        }
        let mut channel = |node: usize, path: &str, kind: &'static str, values: &[f32]| {
            let output = w.floats(values, kind);
            let index = samplers.len();
            samplers.push(format!(
                r#"{{"input":{input},"output":{output},"interpolation":"{interpolation}"}}"#
            ));
            channels.push(format!(
                r#"{{"sampler":{index},"target":{{"node":{node},"path":"{path}"}}}}"#
            ));
        };
        for &(node, sample) in clip.rotations {
            let mut values = Vec::new();
            let mut prev = [0., 0., 0., 1.];
            for &time in &times {
                let mut q = sample(time);
                if q.iter().zip(prev).map(|(x, y)| x * y).sum::<f32>() < 0. {
                    q = q.map(|v| -v);
                }
                prev = q;
                if interpolation == "CUBICSPLINE" {
                    values.extend([0.; 4]);
                }
                values.extend(q);
                if interpolation == "CUBICSPLINE" {
                    values.extend([0.; 4]);
                }
            }
            channel(node, "rotation", "VEC4", &values);
        }
        if let Some((node, sample)) = clip.translation {
            let values: Vec<f32> = times.into_iter().flat_map(sample).collect();
            channel(node, "translation", "VEC3", &values);
        }
        w.animations.push(format!(
            r#"{{"name":"{name}","samplers":[{}],"channels":[{}]}}"#,
            samplers.join(","),
            channels.join(",")
        ));
    }
}
