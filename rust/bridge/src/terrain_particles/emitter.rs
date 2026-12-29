use super::rig::{LoomRigMatrix, LoomRigQuaternion, LoomRigVector};
use crate::{FAILED_ANSWER, LoomBridgeAnswer, bytes, find, keep};
use loom_render::scene_pictures::{Emitter, EmitterInstance, EmitterSpec, Trust};
use std::sync::Mutex;

#[repr(C)]
#[derive(Default, Copy, Clone)]
pub(crate) struct LoomEmitterState {
    count: usize,
    active: u32,
}

impl From<&Emitter> for LoomEmitterState {
    fn from(e: &Emitter) -> Self {
        Self {
            count: e.len(),
            active: e.active().into(),
        }
    }
}

#[repr(C)]
pub(crate) struct LoomEmitterInfo {
    image: LoomBridgeAnswer,
    state: LoomEmitterState,
    facing: LoomRigVector,
    fixed_facing: u32,
    additive: u32,
}

impl LoomEmitterInfo {
    pub fn failed() -> Self {
        Self {
            image: FAILED_ANSWER,
            state: LoomEmitterState::default(),
            facing: [0.; 3].into(),
            fixed_facing: 0,
            additive: 0,
        }
    }
}

pub fn trust(trust: u8) -> Trust {
    match trust {
        2 => Trust::App,
        1 => Trust::User,
        _ => Trust::Untrusted,
    }
}

pub fn budget(level: u8) -> usize {
    trust(level).particles()
}

pub fn open() -> LoomBridgeAnswer {
    keep(
        |_| 0,
        || Some(Mutex::new(Emitter::new(&EmitterSpec::default()))),
    )
}

pub fn update(id: u64, input: &[u8]) -> Option<LoomEmitterInfo> {
    let spec = loom_runtime::session::packet::value(input, EmitterSpec::from_value)?;
    let handle = find::<Mutex<Emitter>>(id)?;
    let mut emitter = handle.lock().ok()?;
    emitter.update(&spec);
    let spec = emitter.spec();
    Some(LoomEmitterInfo {
        image: bytes(|| Some(spec.image.as_bytes().to_vec())),
        state: (&*emitter).into(),
        facing: spec.facing.unwrap_or_default().into(),
        fixed_facing: spec.facing.is_some().into(),
        additive: spec.additive.into(),
    })
}

pub fn advance(
    id: u64,
    seconds: f32,
    world: LoomRigMatrix,
    budget: usize,
) -> Option<LoomEmitterState> {
    let handle = find::<Mutex<Emitter>>(id)?;
    let mut emitter = handle.lock().ok()?;
    emitter.advance(seconds, world.into(), budget);
    Some((&*emitter).into())
}

pub fn instances(id: u64, output: &mut [EmitterInstance]) -> bool {
    find::<Mutex<Emitter>>(id)
        .is_some_and(|handle| handle.lock().is_ok_and(|e| e.write_instances(output)))
}

pub fn sample(id: u64, index: usize, velocity: bool) -> Option<LoomRigQuaternion> {
    let handle = find::<Mutex<Emitter>>(id)?;
    let emitter = handle.lock().ok()?;
    if index >= emitter.len() {
        return None;
    }
    let p = emitter.particle(index);
    let ([x, y, z], w) = if velocity {
        (p.velocity, p.life)
    } else {
        (p.position, p.age)
    };
    Some([x, y, z, w].into())
}

#[test]
fn invalid_packets_stale_handles_and_wrong_lengths_are_refused() {
    let id = open().id;
    assert_ne!(id, 0);
    assert!(update(id, b"LPI1\x07\xff").is_none());
    assert!(instances(id, &mut []));
    assert!(sample(id, 0, false).is_none());
    let info = update(id, b"LPI1\x07\x00\x00\x00\x00").unwrap();
    if info.image.id != 0 {
        assert!(crate::free(info.image.id));
    }
    let wrong = EmitterInstance {
        place: [0.; 4],
        motion: [0.; 4],
        color: [0.; 4],
        extra: [0.; 4],
    };
    assert!(!instances(id, &mut [wrong]));
    assert!(crate::free(id));
    assert!(update(id, b"LPI1\x00").is_none());
    assert!(!instances(id, &mut []));
}
