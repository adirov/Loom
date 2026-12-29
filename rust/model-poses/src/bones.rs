use crate::bounds::{Bounds, Ext, high, low};
use crate::clip::Clip;
use loom_terrain_particles::rig::LocalPose;
use loom_terrain_particles::rig_math::{
    IDENTITY_MATRIX, Mat4, Vec3, length, multiply, point, transform, translation,
};
use loom_terrain_particles::skeleton::Skeleton;

const BOUND_SAMPLES: usize = 8;

#[derive(Clone, Copy)]
enum Place {
    Still(Bounds),
    Moved {
        joint: usize,
        center: Vec3,
        extent: Vec3,
    },
}

#[derive(Clone, Copy)]
pub struct BoundPart {
    submesh: usize,
    place: Place,
}

impl BoundPart {
    pub fn new(submesh: usize, joint: Option<usize>, bounds: Bounds) -> Self {
        let Bounds { lo, hi } = bounds;
        let place = match joint {
            None => Place::Still(bounds),
            Some(joint) => Place::Moved {
                joint,
                center: std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5),
                extent: std::array::from_fn(|i| (hi[i] - lo[i]) * 0.5),
            },
        };
        Self { submesh, place }
    }
}

#[derive(Clone, Copy)]
pub struct Reaches<'a> {
    pub joints: &'a [f32],
    pub card: f32,
    pub least_weight: f32,
    pub most_weight: f32,
}

pub struct Bones {
    bind: Vec<LocalPose>,
    inverse_bind: Vec<Mat4>,
    parts: Vec<BoundPart>,
}

impl Bones {
    pub fn new(
        bind: Vec<LocalPose>,
        inverse_bind: Vec<Mat4>,
        parts: Vec<BoundPart>,
    ) -> Option<Self> {
        let fits = |part: &BoundPart| match part.place {
            Place::Still(_) => true,
            Place::Moved { joint, .. } => joint < bind.len(),
        };
        (inverse_bind.len() == bind.len() && parts.iter().all(fits)).then_some(Self {
            bind,
            inverse_bind,
            parts,
        })
    }

    pub fn bind(&self) -> &[LocalPose] {
        &self.bind
    }

    pub fn skin(&self, global: &[Mat4], skin: &mut [Mat4]) {
        for ((skin, global), inverse) in skin.iter_mut().zip(global).zip(&self.inverse_bind) {
            *skin = multiply(*global, *inverse);
        }
    }

    pub fn posed_bounds(&self, skin: &[Mat4], hidden: impl Fn(usize) -> bool) -> Option<Bounds> {
        if skin.len() != self.bind.len() {
            return None;
        }
        let Bounds { mut lo, mut hi } = Bounds::EMPTY;
        for part in self.parts.iter().filter(|part| !hidden(part.submesh)) {
            let bounds = match part.place {
                Place::Still(bounds) => bounds,
                Place::Moved {
                    joint,
                    center: [x, y, z],
                    extent: [ex, ey, ez],
                } => {
                    let m = skin[joint];
                    let [cx, cy, cz, _] = transform(m, [x, y, z, 1.0]);
                    let dx = m[0][0].abs() * ex + m[1][0].abs() * ey + m[2][0].abs() * ez;
                    let dy = m[0][1].abs() * ex + m[1][1].abs() * ey + m[2][1].abs() * ez;
                    let dz = m[0][2].abs() * ex + m[1][2].abs() * ey + m[2][2].abs() * ez;
                    Bounds {
                        lo: [cx - dx, cy - dy, cz - dz],
                        hi: [cx + dx, cy + dy, cz + dz],
                    }
                }
            };
            lo = low(lo, bounds.lo);
            hi = high(hi, bounds.hi);
        }
        (lo[0] <= hi[0]).then_some(Bounds { lo, hi })
    }

    pub fn animated_bounds<'a>(
        &self,
        skeleton: &Skeleton,
        clips: impl IntoIterator<Item = (&'a Clip, f32)>,
        start: Bounds,
        reaches: Reaches,
    ) -> Bounds {
        let Reaches {
            joints: radii,
            card,
            least_weight: least,
            most_weight: most,
        } = reaches;
        let count = self.bind.len();
        let mut global = vec![IDENTITY_MATRIX; count];
        skeleton.compose(0..count, &self.bind, &mut global);
        let places: Vec<Vec3> = global.iter().map(|m| translation(*m)).collect();
        let (mut bounds, mut cards) = (start, start);
        let mut local = self.bind.clone();
        for (clip, duration) in clips {
            for step in 0..=BOUND_SAMPLES {
                local.copy_from_slice(&self.bind);
                let time = if duration > 0.0 {
                    duration * step as f32 / BOUND_SAMPLES as f32
                } else {
                    0.0
                };
                clip.sample(time, &mut local);
                skeleton.compose(0..count, &local, &mut global);
                for &joint in skeleton.order() {
                    let m = global[joint];
                    let radius = radii[joint];
                    if card > 0.0 {
                        let [x, y, z] = [m[0], m[1], m[2]].map(|[x, y, z, _]| length([x, y, z]));
                        cards.add(Bounds::around(
                            translation(m),
                            [x.max(y).max(z) * radius.max(0.0); 3],
                        ));
                    }
                    if radius >= 0.0 {
                        let skin = multiply(m, self.inverse_bind[joint]);
                        let reach = std::array::from_fn(|i| {
                            length([skin[0][i], skin[1][i], skin[2][i]]) * radius
                        });
                        bounds.add(Bounds::around(point(skin, places[joint]), reach));
                    }
                }
            }
        }
        if least != 1.0 || most != 1.0 {
            let by = |v: Vec3, k: f32| v.map(|v| v * k);
            bounds = Bounds {
                lo: low(by(bounds.lo, least), by(bounds.lo, most)),
                hi: high(by(bounds.hi, least), by(bounds.hi, most)),
            };
        }
        if card > 0.0 {
            let mut wider = cards;
            wider.add(bounds.wider(card));
            bounds = wider;
        }
        bounds
    }
}
