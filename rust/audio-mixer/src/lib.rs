#![forbid(unsafe_code)]

mod bearing;
mod binaural;
mod block;
mod clip;
mod command;
mod control;
mod decks;
mod math;
mod placement;
mod ramp;
mod reader;
mod renderer;
pub mod resampler;
mod sound;
mod stage;
mod stream;
pub mod synth;

pub use bearing::{Bearing, Ear};
pub use clip::{BadFormat, Clip};
pub use control::{Control, Graph, Player};
pub use decks::{Deck, Decks};
pub use placement::Placement;
pub use renderer::Renderer;
pub use stream::ReadHead;

pub const SAMPLE_RATE: f64 = 48_000.0;
pub const RAMP_FRAMES: usize = 256;
pub const BLOCK_FRAMES: usize = 512;
pub const SOUND_BYTES: usize = size_of::<sound::Slot>();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Stereo,
    Spatial,
    Music,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
}

impl Default for Listener {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            forward: [0.0, 0.0, -1.0],
            up: [0.0, 1.0, 0.0],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volumes {
    pub master: f32,
    pub effects: f32,
    pub music: f32,
}
