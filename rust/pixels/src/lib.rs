#![forbid(unsafe_code)]

mod bilinear;
mod blocks;
mod blur;
mod box_blur;
mod canvas;
mod grid;
mod ink;
mod layers;
mod number;
mod outline;
mod picture;
mod power;
mod program;
mod ramp;
mod reduction;
mod resample;
mod round;
mod runs;
mod sampler;
mod shape;
mod strips;

pub use blur::{Blur, blur, bytes, bytes_into, convolve, extend, floats, floats_into, kernel, taps};
pub use box_blur::box_blur;
pub use canvas::{Area, Canvas};
pub use grid::Image;
pub use ink::{Ink, Outline};
pub use layers::{Gradient, Look, Spread};
pub use outline::{Cap, Element, Join, Pen, Point};
pub use picture::{Clip, Page, bounds, coverage, draw};
pub use round::{EdgeWidth, Round, round_coverage, round_coverage_below};
pub use runs::{Run, Runs, fill as polygon_coverage};
pub use shape::Place;
pub use strips::{share, workers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    BadPage,
    BadProgram,
    BadImage,
    BadMask,
}
