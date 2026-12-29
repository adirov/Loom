use super::rig::LoomRigVector;
use crate::{FAILED_ANSWER, LoomBridgeAnswer, keep, with};
use loom_render::scene_pictures::{Dust, GrassBlade, Meadow};
use std::sync::Mutex;

#[repr(C)]
pub struct Field {
    blades: LoomBridgeAnswer,
    lo: LoomRigVector,
    hi: LoomRigVector,
    sway: f32,
    radius: f32,
    weight: u32,
}

impl Field {
    pub fn failed() -> Self {
        Self {
            blades: FAILED_ANSWER,
            lo: [0.; 3].into(),
            hi: [0.; 3].into(),
            sway: 0.,
            radius: 0.,
            weight: 0,
        }
    }
}

pub fn field(input: &[u8], glyphs: &[u8], budget: usize) -> Option<Field> {
    let field = loom_runtime::session::packet::value(input, |values, v| {
        Meadow::read(values, v, glyphs, budget)
    })?;
    Some(Field {
        lo: field.lo.into(),
        hi: field.hi.into(),
        sway: field.sway,
        radius: field.radius,
        weight: field.weight.into(),
        blades: keep(Vec::len, || Some(field.blades)),
    })
}

pub fn blades(id: u64, out: &mut [GrassBlade]) -> bool {
    with::<Vec<GrassBlade>, _>(id, |items| {
        if items.len() != out.len() {
            return false;
        }
        out.copy_from_slice(items);
        true
    })
    .unwrap_or(false)
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DustState {
    count: usize,
    end: f64,
}

pub fn dust() -> LoomBridgeAnswer {
    keep(|_| 0, || Some(Mutex::new(Dust::default())))
}

pub fn spawn(id: u64, point: LoomRigVector, color: u32, time: f64) -> DustState {
    with::<Mutex<Dust>, _>(id, |d| {
        let (count, end) = d.lock().ok()?.spawn(point.into(), color, time);
        Some(DustState { count, end })
    })
    .flatten()
    .unwrap_or_default()
}

pub fn cards(id: u64, time: f64, out: &mut [GrassBlade]) -> usize {
    with::<Mutex<Dust>, _>(id, |d| d.lock().map_or(0, |dust| dust.cards(time, out))).unwrap_or(0)
}
