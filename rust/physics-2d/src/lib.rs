#![forbid(unsafe_code)]

pub mod admission;
pub mod blocks;
pub mod body_islands;
pub mod box_cast;
pub mod box_tree;
mod boxes;
pub mod collision;
pub mod contact_coloring;
pub mod contact_softness;
mod contacting;
mod contacts;
mod continuous;
mod crew;
pub mod distance;
#[cfg(target_arch = "x86_64")]
mod fused;
pub mod geometry;
mod inspection;
mod joint_plan;
mod joint_rows;
mod joint_solver;
pub mod joints;
pub mod lanes;
pub mod math;
mod memory;
pub mod pair_map;
pub mod physics_buffer;
pub mod physics_world;
mod polygons;
mod quad_tree;
mod queries;
mod shape_bounds;
pub mod shape_cast;
mod shared_state;
mod solver;
mod solving;
mod step;
mod support;
pub mod touches;
pub mod types;
mod wide_vector;
pub mod world;

pub use contacts::SolverStats;
pub use solver::Kernels;
pub use step::Profile;
