use super::rig::LoomRigVector;
use crate::{LoomBridgeAnswer, bytes};
use loom_render::scene_pictures::{Alphabet, ParticleSettings, particle_budget};

#[repr(C)]
pub struct GlyphList {
    codes: LoomBridgeAnswer,
    additions: LoomBridgeAnswer,
    dropped: usize,
}

impl Default for GlyphList {
    fn default() -> Self {
        Self {
            codes: crate::FAILED_ANSWER,
            additions: crate::FAILED_ANSWER,
            dropped: 0,
        }
    }
}

impl GlyphList {
    fn new(codes: Vec<u8>, alphabet: Alphabet, start: usize) -> Self {
        let additions = if alphabet.table.len() > start {
            bytes(|| {
                Some(
                    alphabet.table[start..]
                        .iter()
                        .flat_map(|&c| (c as u32).to_le_bytes())
                        .collect(),
                )
            })
        } else {
            crate::FAILED_ANSWER
        };
        Self {
            codes: bytes(|| Some(codes)),
            additions,
            dropped: alphabet.dropped,
        }
    }
}

pub fn codes(text: &[u8], assigned: &[u32], extended: bool, limit: usize) -> Option<GlyphList> {
    let mut alphabet = Alphabet::new(assigned, extended)?;
    let codes = alphabet.text(std::str::from_utf8(text).ok()?, limit);
    Some(GlyphList::new(codes, alphabet, assigned.len()))
}

#[repr(C)]
pub struct Cloud {
    glyphs: GlyphList,
    splashes: LoomBridgeAnswer,
    count: usize,
    splash_count: usize,
    at: LoomRigVector,
    area: LoomRigVector,
    velocity_low: LoomRigVector,
    velocity_high: LoomRigVector,
    gravity: LoomRigVector,
    wind: f32,
    drag: f32,
    wander: f32,
    life: [f32; 2],
    cycle: [f32; 2],
    size: [f32; 2],
    stretch: f32,
    spin: [f32; 2],
    bounce: f32,
    splash_size: f32,
    splash_life: f32,
    rings: f32,
    far_fade: f32,
    color_start: LoomRigVector,
    color_end: LoomRigVector,
    seed: u32,
    follow_camera: bool,
    collide: bool,
    lit: bool,
}

impl Cloud {
    pub fn failed() -> Self {
        Self::new(
            Default::default(),
            crate::FAILED_ANSWER,
            [0.; 3],
            Default::default(),
            0.,
        )
    }

    fn new(
        glyphs: GlyphList,
        splashes: LoomBridgeAnswer,
        at: [f32; 3],
        s: loom_terrain_particles::particles::Spec<'_>,
        rings: f32,
    ) -> Self {
        Self {
            glyphs,
            splashes,
            at: at.into(),
            rings,
            count: s.count,
            splash_count: s.splash_count,
            area: s.area.into(),
            velocity_low: s.velocity_low.into(),
            velocity_high: s.velocity_high.into(),
            gravity: s.gravity.into(),
            wind: s.wind,
            drag: s.drag,
            wander: s.wander,
            life: s.life,
            cycle: s.cycle,
            size: s.size,
            stretch: s.stretch,
            spin: s.spin,
            bounce: s.bounce,
            splash_size: s.splash_size,
            splash_life: s.splash_life,
            far_fade: s.far_fade,
            color_start: loom_terrain_particles::particles::rgb(s.color_start).into(),
            color_end: loom_terrain_particles::particles::rgb(s.color_end).into(),
            seed: s.seed,
            follow_camera: s.follow_camera,
            collide: s.collide,
            lit: s.lit,
        }
    }
}

pub fn settings(input: &[u8], assigned: &[u32], extended: bool) -> Option<Cloud> {
    let mut alphabet = Alphabet::new(assigned, extended)?;
    let c = loom_runtime::session::packet::value(input, |v, r| {
        ParticleSettings::read(v, r, &mut alphabet)
    })?;
    let glyphs = GlyphList::new(c.glyphs, alphabet, assigned.len());
    Some(Cloud::new(
        glyphs,
        bytes(|| Some(c.splashes)),
        c.at,
        c.spec,
        c.rings,
    ))
}

pub fn budget(trust: u8) -> usize {
    particle_budget(super::emitter::trust(trust))
}

#[repr(C)]
#[derive(Default)]
pub struct Packed(pub [u32; 4]);
