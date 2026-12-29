#![forbid(unsafe_code)]

pub mod builder;
mod color_matrix;
pub mod control_scenes;
pub mod disc_placement;
pub mod displacement;
pub mod drawing;
pub mod field_passes;
pub mod frame_grid;
pub mod glow;
pub mod group;
pub mod layout;
pub mod lens;
pub mod lens_motion;
pub mod lens_plan;
mod numbers;
pub mod outline;
mod overlays;
mod pack;
pub mod plan;
pub mod press;
pub mod program;
pub mod program_controls;
mod pyramid;
mod pyramid_passes;
mod recipe;
pub mod rect_ops;
mod scene;
pub mod sdf;
pub mod segmented;
pub mod segments;
pub mod spring;
pub mod stretch;
pub mod tab_ink;
pub mod tab_lens;
pub mod tabs;
pub mod tint_rule;
mod types;
pub mod warmup;
pub mod wave;
pub mod wave_rules;

pub use color_matrix::{ColorMatrix, Rows};
pub use numbers::{Number, Numbers};
pub use overlays::{pack_foreground_aspect, pack_foreground_content};
pub use pack::{
    Variant, blur_fill_opacities, flags, hdr_factor, hdr_scale, normalized_fill, pack, pack_at,
    pack_foreground, pack_into, pack_rim, pack_tint, sdf_args, shadow_vibrancy,
    shadow_vibrancy_contribution,
};
pub use pyramid::{Capture, PyramidPlan};
pub use recipe::{Recipe, Style};
pub use scene::{
    CaptureFormat, Colors, Element, Foreground, Inputs, Options, Rim, Scene, ShapeTransform, Snap,
    Tint,
};
pub use types::{
    HALF_NORMAL_MIN, HALF_STEP, Point, Rect, Rgba, Size, half_round, swift_max, swift_min,
};
