use super::LoomPoseSample;
use crate::{LoomBridgeAnswer, keep};
use loom_model_poses::{Durations, Layer, Mode, Player, Sample};
use std::sync::Mutex;

const MARKERS: usize = 16;
const SAMPLES: usize = 7;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Track {
    pub clip: i32,
    pub root: i32,
    pub weight: f32,
    pub sync: u32,
    pub looped: u32,
    pub additive: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Status {
    speed: f32,
    count: u32,
    base: u32,
    layers: u32,
    hits: u32,
    playing: u32,
    looped: u32,
    active: u32,
    dirty: u32,
}

struct Controller {
    player: Player,
    clips: Durations,
    events: Vec<(f32, u32)>,
    indices: [u32; MARKERS],
    start: bool,
}

pub fn open(durations: &[f32]) -> LoomBridgeAnswer {
    keep(
        |_| 0,
        || {
            Some(Mutex::new(Controller {
                player: Player::unbound(),
                clips: Durations(durations.to_vec()),
                events: Vec::new(),
                indices: [0; MARKERS],
                start: false,
            }))
        },
    )
}

fn with<T>(id: u64, work: impl FnOnce(&mut Controller) -> T) -> Option<T> {
    crate::with::<Mutex<Controller>, _>(id, |value| {
        let mut control = value.lock().ok()?;
        Some(work(&mut control))
    })?
}

pub fn play(id: u64, clip: usize, looped: bool, blend: f32, speed: f32, start: f32) -> bool {
    with(id, |c| {
        c.player
            .play(&c.clips, clip, looped, blend, Some(speed), Some(start));
        c.start = true;
        c.player.fading_from_snapshot()
    })
    .unwrap_or(false)
}

pub fn stop(id: u64) {
    with(id, |c| c.player.stop());
}

pub fn speed(id: u64, value: f32) {
    with(id, |c| c.player.set_speed(value));
}

pub fn time(id: u64, value: f32) {
    with(id, |c| c.player.set_time(&c.clips, value));
}

pub fn walk(id: u64, index: i32, weight: f32) {
    with(id, |c| {
        c.player
            .set_locomotion(&c.clips, usize::try_from(index).ok(), weight)
    });
}

pub fn events(id: u64, times: &[f32], base: usize, extra: usize) {
    if base > times.len() || extra > times.len() - base {
        return;
    }
    with(id, |c| {
        c.events.clear();
        c.events
            .extend(times.iter().enumerate().map(|(i, &t)| (t, i as u32)));
        let (local, all) = c.events[base..].split_at_mut(extra);
        for group in [local, all] {
            group.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        }
    });
}

pub fn markers(id: u64, out: &mut [u32]) -> bool {
    out.len() <= MARKERS && with(id, |c| out.copy_from_slice(&c.indices[..out.len()])).is_some()
}

pub fn layers(id: u64, layers: &[Track]) {
    with(id, |c| {
        let layers: Vec<_> = layers
            .iter()
            .map(|l| Layer {
                clip: l.clip as usize,
                joint: match l.root {
                    -1 => None,
                    n => Some(n as usize),
                },
                weight: l.weight,
                sync: l.sync != 0,
                looped: l.looped != 0,
                additive: l.additive != 0,
            })
            .collect();
        c.player.set_layers(&c.clips, &layers)
    });
}

pub fn layer(id: u64, i: usize) -> Track {
    with(id, |c| {
        c.player.layer_specs().nth(i).map(|l| Track {
            clip: l.clip as i32,
            root: l.joint.map_or(-1, |j| j as i32),
            weight: l.weight,
            sync: l.sync as u32,
            looped: l.looped as u32,
            additive: l.additive as u32,
        })
    })
    .flatten()
    .unwrap_or_default()
}

impl From<Sample> for LoomPoseSample {
    fn from(v: Sample) -> Self {
        Self {
            clip: v.clip.map_or(-1, |i| i as i32),
            root: v.joint.map_or(-1, |j| j as i32),
            weight: v.weight,
            time: v.time,
            mode: match v.mode {
                Mode::From => 1,
                Mode::Mix => 2,
                Mode::Replace => 3,
                Mode::Add => 4,
            },
        }
    }
}

pub fn advance(id: u64, dt: f32, pending: usize, out: &mut [LoomPoseSample]) -> Option<Status> {
    if out.len() < SAMPLES {
        return None;
    }
    with(id, |c| {
        let p = &mut c.player;
        let span = p.advance(&c.clips, dt);
        let at_start = std::mem::take(&mut c.start) && p.time() == 0.;
        let mut hits = 0;
        if pending < MARKERS && (at_start || span.is_some()) {
            for &(t, index) in &c.events {
                if (at_start && t.abs() <= 1e-5)
                    || span.is_some_and(|s| s.crosses(t, c.clips.0[s.clip]))
                {
                    c.indices[hits] = index;
                    hits += 1;
                    if pending + hits == MARKERS {
                        break;
                    }
                }
            }
        }
        out[0] = LoomPoseSample {
            clip: p.clip().map_or(-1, |i| i as i32),
            root: -1,
            time: p.time(),
            weight: 1.,
            mode: 0,
        };
        let mut n = 1;
        if let Some(origin) = p.origin() {
            out[1] = origin.into();
            n += 1;
        }
        let base = n;
        for v in p
            .samples(&c.clips)
            .filter(|v| v.joint != Some((-2i32) as usize))
        {
            out[n] = v.into();
            n += 1;
        }
        let layers = p.layer_specs().len() as u32;
        Status {
            speed: p.speed(),
            count: n as u32,
            base: base as u32,
            layers,
            hits: hits as u32,
            playing: p.is_playing() as u32,
            looped: p.is_looped() as u32,
            active: p.is_active(&c.clips) as u32,
            dirty: p.take_dirty() as u32,
        }
    })
}

#[test]
fn marker_groups_keep_their_order_and_stop_at_the_pending_event_limit() {
    let id = open(&[1., 2.]).id;
    let mut output = [LoomPoseSample {
        clip: 0,
        root: 0,
        time: 0.,
        weight: 0.,
        mode: 0,
    }; SAMPLES];
    assert!(!play(id, 0, true, 0., 1., 0.));
    events(id, &[0., 0.8, 0.7, 0., 0.2, 0.4, 0.1], 2, 3);
    let mut hits = [0; 4];
    assert_eq!(advance(id, 0., 0, &mut output).unwrap().hits, 2);
    assert!(markers(id, &mut hits[..2]));
    assert_eq!(hits[..2], [0, 3]);
    assert_eq!(advance(id, 0.75, 0, &mut output).unwrap().hits, 4);
    assert!(markers(id, &mut hits));
    assert_eq!(hits, [4, 2, 6, 5]);
    assert_eq!(advance(id, 0.4, 15, &mut output).unwrap().hits, 1);
    assert!(markers(id, &mut hits[..1]));
    assert_eq!(hits[0], 0);
    assert_eq!(advance(id, 2., 16, &mut output).unwrap().hits, 0);
    speed(id, -1.);
    assert_eq!(advance(id, 0.5, 0, &mut output).unwrap().hits, 5);
    assert!(crate::free(id));
    assert!(advance(id, 0., 0, &mut output).is_none());
}

#[test]
fn interruptions_use_the_old_pose_and_stopped_base_allows_additive_motion() {
    let id = open(&[1., 2.]).id;
    let mut output = [LoomPoseSample {
        clip: 0,
        root: 0,
        time: 0.,
        weight: 0.,
        mode: 0,
    }; SAMPLES];
    assert!(!play(id, 0, true, 0., 1., 0.25));
    assert!(!play(id, 1, true, 0.5, 1., 0.));
    assert_eq!(advance(id, 0.25, 0, &mut output).unwrap().base, 2);
    assert_eq!((output[0].clip, output[0].time), (1, 0.25));
    assert_eq!(
        (output[1].clip, output[1].time, output[1].weight),
        (0, 0.5, 0.5)
    );
    assert!(play(id, 0, true, 0.5, 0., 0.));
    assert_eq!(advance(id, 0.25, 0, &mut output).unwrap().base, 2);
    assert_eq!(output[1].clip, -1);
    stop(id);
    layers(
        id,
        &[Track {
            clip: 1,
            root: 0,
            weight: 9.,
            sync: 0,
            looped: 1,
            additive: 1,
        }],
    );
    let s = advance(id, 0.5, 0, &mut output).unwrap();
    assert_eq!(
        (s.active, s.playing, s.layers, s.base, s.count),
        (1, 0, 1, 1, 2)
    );
    assert_eq!(
        (output[1].mode, output[1].time, output[1].weight),
        (4, 0.5, 1.)
    );
    assert!(crate::free(id));
}
