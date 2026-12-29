#![forbid(unsafe_code)]

mod blend;
mod bones;
mod bounds;
mod clip;
mod model;
mod morph;
mod player;
mod scene;

pub use blend::slerp;
pub use bones::{Bones, BoundPart, Reaches};
pub use bounds::Bounds;
pub use clip::{Clip, interval};
pub use loom_model_payload::Error;
pub use model::{Model, SkinBounds, FARTHEST_POSITION};
pub use morph::{Morph, MorphVertex, Reach, Target, Vertex};
pub use player::{ClipTimes, Durations, Layer, Mode, Player, Sample, Scratch, Span};
pub use scene::Poses;
