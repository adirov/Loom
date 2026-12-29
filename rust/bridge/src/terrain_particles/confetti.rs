use super::rig::LoomRigQuaternion;
use crate::{LoomBridgeAnswer, find, keep};
use loom_runtime::display::confetti::{self, Particle, Particles, Sample, Trust};
use std::sync::Mutex;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Batch {
    count: usize,
    capacity: usize,
    seed: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Emission {
    pub x: f32,
    pub y: f32,
    pub power: f32,
    pub burst: u32,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Seed {
    p: [f32; 4],
    draws: [f32; 8],
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Instance {
    p: [f32; 2],
    axes: [f32; 4],
    color: u32,
    shape: u32,
}

const _: () = assert!(size_of::<Instance>() == 32 && size_of::<Seed>() == 48);

pub fn limit(trust: u8) -> usize {
    confetti::particle_limit(
        match trust {
            2 => Trust::App,
            1 => Trust::User,
            _ => Trust::Untrusted,
        },
        None,
    )
}

pub fn open() -> LoomBridgeAnswer {
    keep(|_| 0, || Some(Mutex::new(Particles::default())))
}

impl Emission {
    fn start(self, draw: &mut impl FnMut() -> f32) -> [f32; 4] {
        if self.burst == 0 {
            confetti::confetti(self.x, draw)
        } else {
            confetti::burst(self.x, self.y, self.power, draw)
        }
    }

    pub fn point(self, values: LoomRigQuaternion) -> LoomRigQuaternion {
        let draws: [f32; 4] = values.into();
        let mut r = draws.into_iter();
        self.start(&mut || r.next().unwrap_or_default()).into()
    }
}

fn change(id: u64, work: impl FnOnce(&mut Particles) -> u64) -> Option<Batch> {
    let handle = find::<Mutex<Particles>>(id)?;
    let mut particles = handle.lock().ok()?;
    let seed = work(&mut particles);
    Some(Batch {
        count: particles.items().len(),
        capacity: particles.capacity(),
        seed,
    })
}

pub fn emit(
    id: u64,
    count: usize,
    limit: usize,
    colors: &[u32],
    emission: Emission,
    mut seed: u64,
) -> Option<Batch> {
    change(id, |p| {
        p.spawn(
            count,
            limit,
            colors,
            &mut || confetti::particle_random(&mut seed),
            |_, draw| emission.start(draw),
        );
        seed
    })
}

pub fn spawn(id: u64, limit: usize, colors: &[u32], seeds: &[Seed]) -> Option<Batch> {
    change(id, |p| {
        let mut r = seeds.iter().flat_map(|s| s.draws);
        p.spawn(
            seeds.len(),
            limit,
            colors,
            &mut || r.next().unwrap_or_default(),
            |i, _| seeds[i].p,
        );
        0
    })
}

pub fn step(id: u64, dt: f32, x: f32, y: f32, floor: f32) -> Option<Batch> {
    change(id, |p| {
        p.step(dt, [x, y], floor.is_finite().then_some(floor));
        0
    })
}

pub fn clear(id: u64) -> Option<Batch> {
    change(id, |p| {
        p.clear();
        0
    })
}

pub fn particle(id: u64, index: usize) -> Option<Particle> {
    let handle = find::<Mutex<Particles>>(id)?;
    handle.lock().ok()?.items().get(index).copied()
}

pub fn instances(id: u64, out: &mut [Instance]) -> Option<()> {
    let handle = find::<Mutex<Particles>>(id)?;
    let items = handle.lock().ok()?;
    let selected = items.items().get(..out.len())?;
    for (out, p) in out.iter_mut().zip(selected) {
        let sample = p.sample();
        *out = Instance {
            p: sample.p,
            axes: sample.axes,
            color: sample.color(),
            shape: sample.shape,
        };
    }
    Some(())
}

pub fn samples(id: u64, out: &mut [Sample]) -> Option<()> {
    let handle = find::<Mutex<Particles>>(id)?;
    let items = handle.lock().ok()?;
    let selected = items.items().get(..out.len())?;
    for (out, p) in out.iter_mut().zip(selected) {
        *out = p.sample();
    }
    Some(())
}

#[test]
fn seeded_emissions_share_the_simulation_and_the_next_random_draw() {
    let mut rng = 1;
    let mut seeded = rng;
    let id = open().id;
    let other = open().id;
    let palette = [0x00ff12, 0xff3400, 0x770055];
    let mut n = 0;
    for burst in [0, 1] {
        let emission = Emission {
            x: 375.,
            y: 120.,
            power: 900.,
            burst,
        };
        let mut draw = || confetti::particle_random(&mut rng);
        let seeds: Vec<_> = (0..37)
            .map(|_| Seed {
                p: emission.start(&mut draw),
                draws: std::array::from_fn(|_| draw()),
            })
            .collect();
        let written = emit(id, 37, 300, &palette, emission, seeded).unwrap();
        seeded = written.seed;
        assert_eq!(seeded, rng);
        n += 37;
        assert_eq!(written.count, n);
        assert_eq!(spawn(other, 300, &palette, &seeds).unwrap().count, n);
    }
    let mut output = vec![Sample::default(); n + 1];
    assert!(samples(id, &mut output).is_none());
    output.pop();
    let mut instances_out = vec![
        Instance {
            p: [0.; 2],
            axes: [0.; 4],
            color: 0,
            shape: 0
        };
        n
    ];
    for _ in 0..144 {
        for handle in [id, other] {
            assert_eq!(step(handle, 1. / 60., 2., 980., 250.).unwrap().count, n);
        }
        samples(id, &mut output).unwrap();
        instances(id, &mut instances_out).unwrap();
        for (i, (sample, image)) in output.iter().zip(&instances_out).enumerate() {
            let expected = particle(other, i).unwrap();
            assert_eq!(*sample, expected.sample());
            assert_eq!(image.p, sample.p);
            assert_eq!(image.axes, sample.axes);
            assert_eq!(image.color, expected.color());
            assert_eq!(image.shape, sample.shape);
        }
    }
    assert_eq!(clear(id).unwrap().count, 0);
    assert!(particle(id, 0).is_none());
    assert!(crate::free(id));
    assert!(crate::free(other));
}
