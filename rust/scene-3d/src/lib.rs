#![forbid(unsafe_code)]

mod dust;
pub use dust::Dust;
pub use document::glyphs::Meadow;
pub use document::particles::{Alphabet, ParticleSettings, particle_budget};
mod demo;
pub use demo::demo_model;
mod tree;
use loom_raster_3d::math::*;
pub use loom_raster_3d::{IDENTITY, Matrix};
pub use tree::*;
pub type V = [f32; 3];
pub type V4 = [f32; 4];
pub const PI: f32 = std::f32::consts::PI.next_down();

pub fn scalar(x: f64, fallback: f32) -> f32 {
    if x.is_finite() {
        x.clamp(-1e6, 1e6) as f32
    } else {
        fallback
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: V,
    pub rotation: V,
    pub scale: V,
}
impl Default for Pose {
    fn default() -> Self {
        Self {
            position: [0.; 3],
            rotation: [0.; 3],
            scale: [1.; 3],
        }
    }
}
impl Pose {
    pub fn matrix(self) -> Matrix {
        let [x, y, z] = self.position;
        let [a, b, c] = self.scale;
        if self.rotation.iter().all(|d| d.to_bits() == 0) {
            return [
                [a, 0. * a, -0. * a, 0.],
                [0. * b, b, 0. * b, 0.],
                [0. * c, 0. * c, c, 0.],
                [x, y, z, 1.],
            ];
        }
        let [[sx, cx], [sy, cy], [sz, cz]] = self.rotation.map(|d| {
            let t = d * (PI / 180.);
            [t.sin(), t.cos()]
        });
        [
            [cy * cz * a, cy * sz * a, -sy * a, 0.],
            [
                (sx * sy * cz - cx * sz) * b,
                (sx * sy * sz + cx * cz) * b,
                sx * cy * b,
                0.,
            ],
            [
                (cx * sy * cz + sx * sz) * c,
                (cx * sy * sz - sx * cz) * c,
                cx * cy * c,
                0.,
            ],
            [x, y, z, 1.],
        ]
    }
    fn interpolate(self, to: Self, k: f32) -> Self {
        Self {
            position: mix(self.position, to.position, k),
            rotation: mix(self.rotation, to.rotation, k),
            scale: mix(self.scale, to.scale, k),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub lo: V,
    pub hi: V,
}
impl Bounds {
    fn center_extent(self) -> (V, V) {
        (
            scale(add(self.lo, self.hi), 0.5),
            scale(sub(self.hi, self.lo), 0.5),
        )
    }
    pub fn placed(self, m: Matrix) -> Self {
        let ([x, y, z], e) = self.center_extent();
        let c = xyz(transform(m, [x, y, z, 1.]));
        let d: V = std::array::from_fn(|i| {
            m[0][i].abs() * e[0] + m[1][i].abs() * e[1] + m[2][i].abs() * e[2]
        });
        Self {
            lo: sub(c, d),
            hi: add(c, d),
        }
    }
    #[inline]
    pub fn union(self, b: Self) -> Self {
        let minimum = |a: f32, b: f32| {
            if cfg!(target_vendor = "apple") {
                a.min(b)
            } else if b < a {
                b
            } else {
                a
            }
        };
        let maximum = |a: f32, b: f32| {
            if cfg!(target_vendor = "apple") {
                a.max(b)
            } else if b >= a {
                b
            } else {
                a
            }
        };
        Self {
            lo: std::array::from_fn(|i| minimum(self.lo[i], b.lo[i])),
            hi: std::array::from_fn(|i| maximum(self.hi[i], b.hi[i])),
        }
    }
    pub fn visible(self, planes: &[V4], margin: f32) -> bool {
        let (center, extent) = self.center_extent();
        planes.len() != 6
            || !planes
                .iter()
                .any(|&p| dot(xyz(p), center) + p[3] + dot(xyz(p).map(f32::abs), extent) < -margin)
    }
    pub fn ray(self, o: V, d: V) -> Option<f32> {
        let (mut near, mut far) = (0f32, f32::MAX);
        for i in 0..3 {
            let (a, b) = (self.lo[i], self.hi[i]);
            if ![a, b, o[i], d[i]].iter().all(|x| x.is_finite()) {
                return None;
            }
            if d[i].abs() < 1e-9 {
                if o[i] < a || o[i] > b {
                    return None;
                }
            } else {
                let (x, y) = ((a - o[i]) / d[i], (b - o[i]) / d[i]);
                near = near.max(x.min(y));
                far = far.min(x.max(y));
                if near > far {
                    return None;
                }
            }
        }
        Some(near)
    }
}
mod camera;
mod panel;
#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
use apple_math::{cross, multiply, transform};
pub use camera::*;
use loom_terrain_particles::rig_math::inverse;
#[cfg(not(all(target_vendor = "apple", target_arch = "aarch64")))]
use loom_terrain_particles::rig_math::multiply;
#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
mod apple_math;
pub use panel::*;

fn length(v: V) -> f32 {
    dot(v, v).sqrt()
}
fn normalized(v: V) -> V {
    #[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
    {
        scale(v, apple_math::reciprocal_root(dot(v, v)))
    }
    #[cfg(not(all(target_vendor = "apple", target_arch = "aarch64")))]
    {
        v.map(|n| n / length(v))
    }
}
fn point([x, y, z]: V) -> V4 {
    [x, y, z, 1.]
}
mod lighting;
pub use lighting::*;
mod emitter;
pub use emitter::*;
mod voxels;
pub use voxels::*;
mod assets;
pub use assets::*;
mod model;
pub use model::*;
mod terrain;
pub use terrain::*;
mod game;
pub use game::*;
mod driver;
pub use driver::*;
mod sprite;
pub use sprite::*;
mod nav_grid;
pub use nav_grid::*;
mod raster;
pub use raster::generated_mesh;
mod document;
pub use document::shaders::fills::{AtlasCell, DocumentFills, FillImage, GlyphAtlas};
pub use document::shaders::pictures::{FillPicture, FillPictures};
pub use document::{AsciiStyle, DocumentError, DocumentScene, GameAnswer};
