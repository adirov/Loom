use super::{BONES, PI, V3, Y, sub};
use crate::math::{cross, dot};
use crate::testing::Writer;

#[derive(Default)]
struct Part {
    positions: Vec<f32>,
    normals: Vec<f32>,
    uv: Vec<f32>,
    joints: Vec<u16>,
    weights: Vec<f32>,
    indices: Vec<u32>,
}

fn tip(bone: usize) -> V3 {
    if let Some(child) = BONES[..18].iter().find(|b| b.1 == bone) {
        return child.2;
    }
    let [x, y, z] = BONES[bone].2;
    match bone {
        5 => [0., 1.95, 0.],
        8 | 11 => [x, y - 0.1, z],
        14 | 17 => [x, y - 0.04, z + 0.12],
        _ => [x, y + 0.1, z],
    }
}

fn advance(a: V3, d: V3, t: f32) -> V3 {
    std::array::from_fn(|i| a[i] + d[i] * t)
}

fn length(v: V3) -> f32 {
    dot(v, v).sqrt()
}

impl Part {
    fn skin(&mut self, p: V3, bones: &[usize]) {
        let mut weights = [(0u16, 0f32); 4];
        for (&bone, weight) in bones.iter().zip(&mut weights) {
            let a = BONES[bone].2;
            let d = sub(tip(bone), a);
            let t = (dot(sub(p, a), d) / dot(d, d).max(1e-6)).clamp(0., 1.);
            let distance = length(sub(p, advance(a, d, t)));
            *weight = (
                (bone - 1) as u16,
                1. / (distance * distance + 0.001).powi(2),
            );
        }
        weights.sort_by(|a, b| b.1.total_cmp(&a.1));
        let sum: f32 = weights.iter().map(|&(_, w)| w).sum();
        for (index, weight) in weights {
            self.joints.push(index);
            self.weights.push(weight / sum);
        }
    }

    fn capsule(&mut self, a: V3, b: V3, radius: f32, [sides, caps]: [u32; 2], bones: &[usize]) {
        let axis = sub(b, a);
        let distance = length(axis);
        let d = if distance > 1e-6 {
            axis.map(|n| n / distance)
        } else {
            Y
        };
        let face = bones == [5];
        let u = if face {
            [0., 0., -1.]
        } else {
            let right = cross(if d[1].abs() < 0.9 { Y } else { [0., 0., 1.] }, d);
            right.map(|n| n / length(right))
        };
        let v = cross(d, u);
        let mut rings = Vec::new();
        for k in 0..=caps {
            rings.push((a, -PI / 2. + PI / 2. * k as f32 / caps as f32));
        }
        for k in u32::from(distance <= 1e-6)..=caps {
            rings.push((b, PI / 2. * k as f32 / caps as f32));
        }
        let base = (self.positions.len() / 3) as u32;
        let row = sides + 1;
        let last = (rings.len() - 1) as u32;
        for (ring, &(center, theta)) in rings.iter().enumerate() {
            let t = if face {
                0.5 + theta / PI
            } else {
                ring as f32 / last as f32
            };
            for side in 0..=sides {
                let s = side as f32 / sides as f32;
                let phi = s * 2. * PI;
                let radial = advance(u.map(|n| n * phi.cos()), v, phi.sin());
                let normal = advance(d.map(|n| n * theta.sin()), radial, theta.cos());
                let p = advance(center, normal, radius);
                self.positions.extend(p);
                self.normals.extend(normal);
                self.uv.extend([s, 1. - t]);
                if !bones.is_empty() {
                    self.skin(p, bones);
                }
                if side < sides && (ring as u32) < last {
                    let i = base + ring as u32 * row + side;
                    self.indices
                        .extend([i, i + 1, i + row + 1, i, i + row + 1, i + row]);
                }
            }
        }
    }

    fn primitive(&self, w: &mut Writer, material: usize, morph: Option<&[f32]>) -> String {
        let pos = w.bounded(&self.positions, "VEC3");
        let normal = w.floats(&self.normals, "VEC3");
        let mut attributes = format!(r#""POSITION":{pos},"NORMAL":{normal}"#);
        let index = if self.joints.is_empty() {
            let bytes: Vec<_> = self.indices.iter().flat_map(|n| n.to_le_bytes()).collect();
            w.accessor(&bytes, 5125, self.indices.len(), "SCALAR")
        } else {
            let uv = w.floats(&self.uv, "VEC2");
            let bytes: Vec<_> = self.joints.iter().flat_map(|n| n.to_le_bytes()).collect();
            let mut joints = w.accessor(&bytes, 5123, self.joints.len(), "VEC4");
            let weights = w.floats(&self.weights, "VEC4");
            if material == 1 {
                let bytes: Vec<_> = self.joints.iter().map(|&n| n as u8).collect();
                joints = w.accessor(&bytes, 5121, bytes.len(), "VEC4");
            }
            attributes +=
                &format!(r#","TEXCOORD_0":{uv},"JOINTS_0":{joints},"WEIGHTS_0":{weights}"#);
            w.shorts(&self.indices.iter().map(|&n| n as u16).collect::<Vec<_>>())
        };
        w.targets.insert(w.views.len() - 1, 34963);
        let mode = if self.joints.is_empty() {
            r#","mode":4"#
        } else {
            ""
        };
        let target = morph.map_or_else(String::new, |m| {
            format!(r#","targets":[{{"POSITION":{}}}]"#, w.bounded(m, "VEC3"))
        });
        format!(
            r#"{{"attributes":{{{attributes}}},"indices":{index},"material":{material}{mode}{target}}}"#
        )
    }
}

pub(super) fn meshes(w: &mut Writer) {
    let mut body = Part::default();
    let mut accent = Part::default();
    let mut face = Part::default();
    let limb = [16, 5];
    let sphere = [12, 4];
    body.capsule([0., 1.02, 0.], [0., 1.40, 0.], 0.19, limb, &[1, 2, 3]);
    accent.capsule([-0.09, 0.93, 0.], [0.09, 0.93, 0.], 0.12, limb, &[1]);
    body.capsule([0., 1.50, 0.], [0., 1.64, 0.], 0.06, [12, 3], &[3, 4, 5]);
    for (side, arm, leg) in [(1., 6, 12), (-1., 9, 15)] {
        let x = 0.25 * side;
        let shoulder = [x, 1.50, 0.];
        accent.capsule(shoulder, shoulder, 0.085, [14, 5], &[3, arm]);
        body.capsule(
            [x, 1.47, 0.],
            [x, 1.24, 0.],
            0.065,
            limb,
            &[3, arm, arm + 1],
        );
        body.capsule(
            [x, 1.17, 0.],
            [x, 0.99, 0.],
            0.056,
            limb,
            &[arm, arm + 1, arm + 2],
        );
        let hand = [x, 0.88, 0.];
        accent.capsule(hand, hand, 0.07, sphere, &[arm + 2]);
        let x = 0.12 * side;
        body.capsule(
            [x, 0.85, 0.],
            [x, 0.55, 0.],
            0.088,
            limb,
            &[1, leg, leg + 1],
        );
        let knee = [x, 0.50, 0.];
        accent.capsule(knee, knee, 0.075, sphere, &[leg, leg + 1]);
        body.capsule(
            [x, 0.46, 0.],
            [x, 0.16, 0.],
            0.075,
            limb,
            &[leg, leg + 1, leg + 2],
        );
        accent.capsule([x, 0.06, -0.04], [x, 0.06, 0.12], 0.06, [12, 3], &[leg + 2]);
    }
    let center = [0., 1.80, 0.];
    face.capsule(center, center, 0.17, [28, 9], &[5]);
    let squash: Vec<_> = face
        .positions
        .chunks_exact(3)
        .flat_map(|p| [p[0] * 0.18, -(p[1] - center[1]) * 0.22, p[2] * 0.12])
        .collect();
    let parts = [
        body.primitive(w, 0, None),
        accent.primitive(w, 1, None),
        face.primitive(w, 2, Some(&squash)),
    ]
    .join(",");
    w.meshes.push(format!(
        r#"{{"name":"robotBody","primitives":[{parts}],"weights":[0.35]}}"#
    ));
    let mut stalk = Part::default();
    let mut ball = Part::default();
    stalk.capsule([0., -0.03, 0.], [0., 0.12, 0.], 0.014, [8, 2], &[]);
    ball.capsule([0., 0.16, 0.], [0., 0.16, 0.], 0.04, sphere, &[]);
    stalk.capsule([-0.05, 0.05, 0.], [0.05, 0.05, 0.], 0.012, [8, 2], &[]);
    let parts = [stalk.primitive(w, 1, None), ball.primitive(w, 3, None)].join(",");
    w.meshes
        .push(format!(r#"{{"name":"antenna","primitives":[{parts}]}}"#));
}
