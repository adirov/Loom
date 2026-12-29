use super::Kept;
use crate::{FAILED_ANSWER, LoomBridgeAnswer, find, keep, with_pair};
pub use loom_runtime::display::physics_plans::Attachment;
use loom_runtime::{
    display::physics_plans::{Tie, connect},
    session::packet::value,
};
use std::sync::Mutex;

#[repr(C)]
pub struct Installed {
    handle: LoomBridgeAnswer,
    joints: usize,
    links: usize,
    origin: [f32; 2],
    base: [f32; 2],
    half: f32,
    width: f32,
    strength: f32,
    follows: bool,
    coupled: bool,
}

impl Installed {
    pub fn failed() -> Self {
        Self {
            handle: FAILED_ANSWER,
            joints: 0,
            links: 0,
            origin: [0.; 2],
            base: [0.; 2],
            half: 0.,
            width: 0.,
            strength: 0.,
            follows: false,
            coupled: false,
        }
    }
}

pub fn install(id: u64, place: Attachment, bytes: &[u8]) -> Option<Installed> {
    let kept = find::<Kept>(id)?;
    let tie = value(bytes, |v, r| {
        let mut world = kept.lock().ok()?;
        connect(&mut world, v, r, place)
    })??;
    let joints = tie.joints.len();
    let links = tie.links.len();
    Some(Installed {
        joints,
        links,
        origin: [tie.origin.x, tie.origin.y],
        base: [tie.base.x, tie.base.y],
        half: tie.half,
        width: tie.width,
        strength: tie.strength,
        follows: tie.follows,
        coupled: tie.coupled(),
        handle: keep(|_| joints + links, || Some(Mutex::new(tie))),
    })
}

pub fn ids(id: u64, output: &mut [i32]) -> Option<()> {
    let kept = find::<Mutex<Tie>>(id)?;
    let tie = kept.lock().ok()?;
    if output.len() != tie.joints.len() + tie.links.len() {
        return None;
    }
    let (joints, links) = output.split_at_mut(tie.joints.len());
    joints.copy_from_slice(&tie.joints);
    links.copy_from_slice(&tie.links);
    Some(())
}

pub fn solve(world: u64, id: u64, step: f32) -> Option<f32> {
    if !step.is_finite() || step <= 0. {
        return None;
    }
    with_pair::<Kept, Mutex<Tie>, _>(world, id, |world, tie| {
        let mut world = world.lock().ok()?;
        let mut tie = tie.lock().ok()?;
        tie.solve(&mut world, step);
        Some(tie.impulse)
    })?
}
