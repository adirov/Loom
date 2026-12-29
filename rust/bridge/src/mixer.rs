#![forbid(unsafe_code)]

use crate::{LAST, LoomBridgeAnswer, find, keep, with};
use loom_audio_mixer::{
    Clip, Control, Deck, Decks, Graph, Kind, Listener, Placement, Player, Renderer, SOUND_BYTES,
    Volumes, synth,
};
use std::{
    array,
    mem::take,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

const ATTACH: u32 = 0;
const DETACH: u32 = 1;
const REMOVE: u32 = 2;
const VOLUMES: u32 = 3;
const DISTANCE: u32 = 4;
const LISTENER: u32 = 5;
const PLAY: u32 = 6;
const PAUSE: u32 = 7;
const STOP: u32 = 8;
const VOLUME: u32 = 9;
const PAN: u32 = 10;
const RATE: u32 = 11;
const POSITION: u32 = 12;
const BINAURAL: u32 = 13;
const INTERRUPT: u32 = 14;

const KINDS: [Kind; 3] = [Kind::Stereo, Kind::Spatial, Kind::Music];

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomMusicDeck {
    began: f64,
    ends: f64,
    volume: f32,
    active: bool,
    looping: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomMusicDecks {
    first: LoomMusicDeck,
    second: LoomMusicDeck,
    fade_start: f64,
    fade_length: f64,
    offset: f64,
    from_first: f32,
    from_second: f32,
    to_first: f32,
    to_second: f32,
    current: u32,
    named: bool,
    looping: bool,
    fading: bool,
}

impl From<LoomMusicDeck> for Deck {
    fn from(deck: LoomMusicDeck) -> Self {
        Self {
            active: deck.active,
            looping: deck.looping,
            began: deck.began,
            ends: deck.ends,
            volume: deck.volume,
        }
    }
}

impl From<Deck> for LoomMusicDeck {
    fn from(deck: Deck) -> Self {
        Self {
            began: deck.began,
            ends: deck.ends,
            volume: deck.volume,
            active: deck.active,
            looping: deck.looping,
        }
    }
}

pub fn music(
    music: LoomMusicDecks,
    order: u32,
    flag: u32,
    now: f64,
    time: f64,
    duration: f64,
    volume: f32,
) -> LoomMusicDecks {
    let mut decks = Decks {
        decks: [music.first.into(), music.second.into()],
        current: music.current,
        named: music.named,
        looping: music.looping,
        fading: music.fading,
        fade_start: music.fade_start,
        fade_length: music.fade_length,
        from: [music.from_first, music.from_second],
        to: [music.to_first, music.to_second],
    };
    let mut offset = -1.0;
    match order {
        0 => decks.again(volume),
        1 => {
            decks.play(now, time, volume, flag != 0, duration);
        }
        2 => offset = decks.set_looping(flag != 0, now, duration).unwrap_or(-1.0),
        3 => decks.stop(time, now, flag != 0),
        4 => decks.step(now, flag != 0),
        5 => decks.end_finished(now, flag != 0),
        6 => decks.delay(flag as usize, time),
        7 => decks.resume(time),
        8 => decks.restart(now, duration),
        _ => {}
    }
    let [first, second] = decks.decks;
    let ([from_first, from_second], [to_first, to_second]) = (decks.from, decks.to);
    LoomMusicDecks {
        first: first.into(),
        second: second.into(),
        fade_start: decks.fade_start,
        fade_length: decks.fade_length,
        offset,
        from_first,
        from_second,
        to_first,
        to_second,
        current: decks.current,
        named: decks.named,
        looping: decks.looping,
        fading: decks.fading,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomMixerPlacement {
    pan: f32,
    attenuation: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoomMixerPoint {
    x: f32,
    y: f32,
    z: f32,
}

#[derive(Default)]
struct Place {
    is_taken: AtomicBool,
    stage: Mutex<Option<(u64, Renderer)>>,
}

#[derive(Default)]
struct Row {
    places: [Place; Row::PLACES],
    next: OnceLock<Box<Row>>,
}

struct Mixer {
    control: Mutex<Control>,
    stage: u64,
}

struct Sound {
    channels: usize,
    rate: u32,
    count: usize,
    samples: Mutex<Vec<f32>>,
    clip: OnceLock<Arc<Clip>>,
}

static ROWS: Row = Row {
    places: [const {
        Place {
            is_taken: AtomicBool::new(false),
            stage: Mutex::new(None),
        }
    }; Row::PLACES],
    next: OnceLock::new(),
};

fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Row {
    const PLACES: usize = 16;

    fn place(&self, stage: u64) -> Option<&Place> {
        let place = stage as u32 as usize;
        let mut row = self;
        for _ in 0..place / Self::PLACES {
            row = row.next.get()?;
        }
        row.places.get(place % Self::PLACES)
    }

    fn put(&self, renderer: Renderer) -> u64 {
        let (mut row, mut number) = (self, (LAST.fetch_add(1, Ordering::Relaxed) + 1) << 32);
        loop {
            for place in &row.places {
                if !place.is_taken.swap(true, Ordering::AcqRel) {
                    *open(&place.stage) = Some((number, renderer));
                    return number;
                }
                number += 1;
            }
            row = row.next.get_or_init(Box::default);
        }
    }
}

impl Drop for Mixer {
    fn drop(&mut self) {
        if let Some(place) = ROWS.place(self.stage) {
            let stage = open(&place.stage).take();
            place.is_taken.store(false, Ordering::Release);
            drop(stage);
        }
    }
}

impl Sound {
    fn new(clip: Clip) -> Self {
        Self {
            channels: clip.channels(),
            rate: clip.rate(),
            count: 0,
            samples: Mutex::default(),
            clip: Arc::new(clip).into(),
        }
    }

    fn frames(&self) -> usize {
        self.clip.get().map_or(0, |clip| clip.frames())
    }
}

pub(crate) fn new() -> LoomBridgeAnswer {
    keep(
        |_| 0,
        || {
            let (control, renderer) = Control::new();
            Some(Mixer {
                control: Mutex::new(control),
                stage: ROWS.put(renderer),
            })
        },
    )
}

pub(crate) fn stage(mixer: u64) -> Option<u64> {
    Some(find::<Mixer>(mixer)?.stage)
}

pub(crate) fn add_graph(mixer: u64) -> Option<u64> {
    Some(open(&find::<Mixer>(mixer)?.control).add_graph().into())
}

pub(crate) fn add_player(mixer: u64, graph: u64, kind: u32) -> Option<u64> {
    let (mixer, kind) = (find::<Mixer>(mixer)?, *KINDS.get(kind as usize)?);
    let player = open(&mixer.control).add_player(Graph::from(graph), kind)?;
    Some(player.into())
}

pub(crate) fn send(mixer: u64, order: u32, target: u64, values: Option<&[f32]>) -> Option<()> {
    with(mixer, |mixer: &Mixer| {
        order_control(&mut open(&mixer.control), order, target, values)
    })?
}

fn order_control(
    control: &mut Control,
    order: u32,
    target: u64,
    values: Option<&[f32]>,
) -> Option<()> {
    let (graph, player) = (Graph::from(target), Player::from(target));
    match (order, values?) {
        (ATTACH, []) => control.attach(graph),
        (DETACH, []) => control.detach(graph),
        (REMOVE, []) => control.remove_graph(graph),
        (VOLUMES, &[master, effects, music]) => {
            let volumes = Volumes {
                master,
                effects,
                music,
            };
            control.set_volumes(graph, volumes);
        }
        (DISTANCE, &[most, rolloff]) => control.set_distance(graph, most, rolloff),
        (LISTENER, values) => {
            let values: [f32; 9] = values.try_into().ok()?;
            let point = |start| array::from_fn(|axis| values[start + axis]);
            let listener = Listener {
                position: point(0),
                forward: point(3),
                up: point(6),
            };
            control.set_listener(graph, listener);
        }
        (PLAY, []) => control.play(player),
        (PAUSE, []) => control.pause(player),
        (STOP, []) => control.stop(player),
        (VOLUME, &[level]) => control.set_volume(player, level),
        (PAN, &[pan]) => control.set_pan(player, pan),
        (RATE, &[rate]) => control.set_rate(player, rate),
        (POSITION, &[x, y, z]) => control.set_position(player, [x, y, z]),
        (BINAURAL, &[is_binaural]) => control.set_binaural(player, is_binaural != 0.0),
        (INTERRUPT, []) => control.interrupt(),
        _ => return None,
    }
    Some(())
}

pub(crate) fn load(mixer: u64, player: u64, clip: u64, loops: bool, offset: f64) -> Option<()> {
    let (mixer, sound) = (find::<Mixer>(mixer)?, find::<Sound>(clip)?);
    let clip = sound.clip.get()?;
    open(&mixer.control).load(Player::from(player), clip, loops, offset);
    Some(())
}

pub(crate) fn bytes(mixer: u64, player: u64) -> Option<usize> {
    let mixer = find::<Mixer>(mixer)?;
    let sounds = open(&mixer.control).sounds(Player::from(player));
    Some(sounds * SOUND_BYTES)
}

pub(crate) fn sweep(mixer: u64, all: bool) -> Option<bool> {
    let mixer = find::<Mixer>(mixer)?;
    if all
        && let Some(place) = ROWS.place(mixer.stage)
        && let Some((_, renderer)) = &mut *open(&place.stage)
    {
        renderer.settle();
    }
    let mut control = open(&mixer.control);
    control.collect();
    Some(control.has_endings())
}

pub(crate) fn render(stage: u64, output: Option<&mut [f32]>) -> Option<()> {
    let mut held = ROWS.place(stage)?.stage.try_lock().ok()?;
    let (_, renderer) = held.as_mut().filter(|(number, _)| *number == stage)?;
    renderer.render(output?);
    Some(())
}

pub(crate) fn clip(channels: u32, rate: u32, frames: usize) -> LoomBridgeAnswer {
    keep(
        |_| frames,
        || {
            let channels = channels as usize;
            Clip::check_format(channels, rate, frames).ok()?;
            let mut samples = Vec::new();
            let count = channels.checked_mul(frames)?;
            samples.try_reserve_exact(count).ok()?;
            Some(Sound {
                channels,
                rate,
                count,
                samples: Mutex::new(samples),
                clip: OnceLock::new(),
            })
        },
    )
}

pub(crate) fn add_samples(clip: u64, part: Option<&[f32]>) -> Option<()> {
    let (sound, part) = (find::<Sound>(clip)?, part?);
    let mut samples = open(&sound.samples);
    if part.len() > sound.count.saturating_sub(samples.len()) || sound.clip.get().is_some() {
        return None;
    }
    samples.extend_from_slice(part);
    if samples.len() == sound.count {
        let clip = Clip::new(take(&mut samples), sound.channels, sound.rate).ok()?;
        sound.clip.set(Arc::new(clip)).ok()?;
    }
    Some(())
}

pub(crate) fn read(clip: u64, channel: u32, start: usize, part: Option<&mut [f32]>) -> Option<()> {
    let (sound, part) = (find::<Sound>(clip)?, part?);
    let samples = sound.clip.get()?.channel(channel as usize).get(start..)?;
    part.copy_from_slice(samples.get(..part.len())?);
    Some(())
}

pub(crate) fn synth(name: Option<&[u8]>) -> LoomBridgeAnswer {
    keep(Sound::frames, || {
        let name = str::from_utf8(name?).ok()?;
        synth::make(name).map(Sound::new)
    })
}

pub(crate) fn placement(
    pan: f32,
    offset: LoomMixerPoint,
    range: f32,
    rolloff: f32,
) -> LoomMixerPlacement {
    let Placement { pan, attenuation } = Placement::new(pan, Some(offset.into()), range, rolloff);
    LoomMixerPlacement { pan, attenuation }
}

pub(crate) fn point(
    pan: f32,
    position: LoomMixerPoint,
    forward: LoomMixerPoint,
    up: LoomMixerPoint,
) -> LoomMixerPoint {
    let placement = Placement {
        pan,
        attenuation: 1.0,
    };
    let [x, y, z] = placement.point(&Listener {
        position: position.into(),
        forward: forward.into(),
        up: up.into(),
    });
    LoomMixerPoint { x, y, z }
}

impl From<LoomMixerPoint> for [f32; 3] {
    fn from(point: LoomMixerPoint) -> Self {
        [point.x, point.y, point.z]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DONE, free};
    use std::thread;

    fn made(answer: LoomBridgeAnswer) -> u64 {
        assert_eq!(answer.state, DONE);
        answer.id
    }

    fn kept(samples: &[f32], part: usize) -> u64 {
        let id = made(clip(1, 44_100, samples.len()));
        for part in samples.chunks(part) {
            add_samples(id, Some(part)).unwrap();
        }
        id
    }

    fn wave(frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|frame| (frame as f32 * 0.05).sin())
            .collect()
    }

    fn heard(stage: u64, frames: usize) -> Vec<f32> {
        let mut output = vec![0.0; frames * 2];
        render(stage, Some(&mut output)).unwrap();
        output
    }

    fn playing(clip: u64) -> (u64, u64, u64) {
        let mixer = made(new());
        let graph = add_graph(mixer).unwrap();
        send(mixer, ATTACH, graph, Some(&[])).unwrap();
        let player = add_player(mixer, graph, 1).unwrap();
        load(mixer, player, clip, true, 0.0).unwrap();
        send(mixer, PLAY, player, Some(&[])).unwrap();
        (mixer, stage(mixer).unwrap(), player)
    }

    #[test]
    fn every_order_does_what_the_mixer_does() {
        let samples = wave(3_000);
        let sound = kept(&samples, 700);
        let (mixer, stage, player) = playing(sound);
        let (mut control, mut renderer) = Control::new();
        let own_graph = control.add_graph();
        control.attach(own_graph);
        let own = control.add_player(own_graph, Kind::Spatial).unwrap();
        control.load(
            own,
            &Arc::new(Clip::new(samples, 1, 44_100).unwrap()),
            true,
            0.0,
        );
        control.play(own);
        let graph = u64::from(own_graph);
        let orders: [(u32, u64, &[f32]); 14] = [
            (RATE, player, &[1.3]),
            (POSITION, player, &[1.0, 0.5, -2.0]),
            (DISTANCE, graph, &[30.0, 0.7]),
            (
                LISTENER,
                graph,
                &[0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            ),
            (VOLUME, player, &[0.5]),
            (VOLUMES, graph, &[0.9, 0.8, 0.7]),
            (BINAURAL, player, &[1.0]),
            (PAN, player, &[0.3]),
            (PAUSE, player, &[]),
            (PLAY, player, &[]),
            (INTERRUPT, 0, &[]),
            (STOP, player, &[]),
            (DETACH, graph, &[]),
            (REMOVE, graph, &[]),
        ];
        for (order, target, values) in orders {
            send(mixer, order, target, Some(values)).unwrap();
            match order {
                RATE => control.set_rate(own, 1.3),
                POSITION => control.set_position(own, [1.0, 0.5, -2.0]),
                DISTANCE => control.set_distance(own_graph, 30.0, 0.7),
                LISTENER => {
                    let listener = Listener {
                        position: [0.0, 0.0, 1.0],
                        forward: [1.0, 0.0, 0.0],
                        up: [0.0, 1.0, 0.0],
                    };
                    control.set_listener(own_graph, listener);
                }
                VOLUME => control.set_volume(own, 0.5),
                VOLUMES => {
                    let volumes = Volumes {
                        master: 0.9,
                        effects: 0.8,
                        music: 0.7,
                    };
                    control.set_volumes(own_graph, volumes);
                }
                BINAURAL => control.set_binaural(own, true),
                PAN => control.set_pan(own, 0.3),
                PAUSE => control.pause(own),
                PLAY => control.play(own),
                INTERRUPT => control.interrupt(),
                STOP => control.stop(own),
                DETACH => control.detach(own_graph),
                _ => control.remove_graph(own_graph),
            }
            let mut wanted = vec![0.0; 2_000];
            renderer.render(&mut wanted);
            assert_eq!(heard(stage, 1_000), wanted, "order {order}");
            assert_eq!(
                wanted.iter().any(|value| *value != 0.0),
                order != DETACH && order != REMOVE,
                "order {order}"
            );
        }
        assert!(free(mixer) && free(sound));
    }

    #[test]
    fn wrong_orders_are_refused() {
        let sound = kept(&wave(100), 100);
        let (mixer, _, player) = playing(sound);
        for (order, values) in [
            (VOLUME, &[][..]),
            (PLAY, &[1.0]),
            (LISTENER, &[0.0; 8]),
            (99, &[]),
        ] {
            assert_eq!(send(mixer, order, player, Some(values)), None, "{order}");
        }
        assert_eq!(send(mixer, PLAY, player, None), None);
        assert_eq!(send(sound, PLAY, player, Some(&[])), None);
        assert_eq!(add_player(mixer, 1, 3), None);
        assert_eq!(add_player(mixer, 77, 0), None);
        assert_eq!(load(mixer, player, mixer, true, 0.0), None);
        assert!(free(mixer) && free(sound));
        assert_eq!(send(mixer, PLAY, player, Some(&[])), None);
    }

    #[test]
    fn a_stage_ends_with_its_mixer_and_its_number_never_returns() {
        let sound = kept(&wave(100), 100);
        let mixers: Vec<_> = (0..Row::PLACES * 3).map(|_| playing(sound)).collect();
        for (mixer, stage, _) in &mixers {
            assert!(heard(*stage, 64).iter().any(|value| *value != 0.0));
            assert!(free(*mixer));
        }
        let (next, stage, _) = playing(sound);
        for (_, old, _) in &mixers {
            assert_ne!(stage, *old);
            assert_eq!(render(*old, Some(&mut [0.0; 64])), None);
        }
        assert_eq!(render(u64::MAX, Some(&mut [0.0; 64])), None);
        assert!(free(next) && free(sound));
    }

    #[test]
    fn a_clip_plays_only_when_it_is_whole() {
        let (mixer, _, player) = playing(kept(&wave(100), 100));
        let sound = made(clip(2, 48_000, 4));
        assert_eq!(add_samples(sound, Some(&[0.0; 9])), None);
        add_samples(sound, Some(&[1.0, 2.0, 3.0, 4.0, 5.0])).unwrap();
        assert_eq!(load(mixer, player, sound, false, 0.0), None);
        assert_eq!(read(sound, 0, 0, Some(&mut [0.0])), None);
        add_samples(sound, Some(&[6.0, 7.0, 8.0])).unwrap();
        assert_eq!(add_samples(sound, Some(&[9.0])), None);
        load(mixer, player, sound, false, 0.0).unwrap();
        let mut part = [0.0; 2];
        read(sound, 1, 1, Some(&mut part)).unwrap();
        assert_eq!(part, [6.0, 7.0]);
        assert_eq!(read(sound, 1, 3, Some(&mut part)), None);
        for (channels, rate, frames) in [
            (0, 48_000, 4),
            (3, 48_000, 4),
            (1, 0, 4),
            (1, 48_000, 0),
            (1, 1, 89_479),
            (1, 48_000, u32::MAX as usize),
            (2, 48_000, usize::MAX),
        ] {
            assert_ne!(
                clip(channels, rate, frames).state,
                DONE,
                "{channels} {rate} {frames}"
            );
        }
        #[cfg(target_pointer_width = "64")]
        assert_ne!(clip(1, 48_000, u32::MAX as usize + 1).state, DONE);
    }

    #[test]
    fn sounds_are_counted_until_they_come_back() {
        let sound = kept(&wave(48_000), 9_000);
        let (mixer, stage, player) = playing(sound);
        assert_eq!(bytes(mixer, player), Some(SOUND_BYTES));
        heard(stage, 480);
        assert_eq!(sweep(mixer, false), Some(false));
        send(mixer, STOP, player, Some(&[])).unwrap();
        assert_eq!(sweep(mixer, false), Some(true));
        heard(stage, 100);
        assert_eq!(sweep(mixer, false), Some(true));
        assert_eq!(bytes(mixer, player), Some(SOUND_BYTES));
        heard(stage, 480);
        assert_eq!(sweep(mixer, false), Some(false));
        assert_eq!(bytes(mixer, player), Some(0));
        load(mixer, player, sound, true, 0.0).unwrap();
        send(mixer, STOP, player, Some(&[])).unwrap();
        assert_eq!(sweep(mixer, true), Some(false));
        assert_eq!(bytes(mixer, player), Some(0));
    }

    #[test]
    fn a_mixer_may_end_while_its_sound_is_made() {
        let sound = kept(&wave(5_000), 5_000);
        for _ in 0..50 {
            let (mixer, stage, player) = playing(sound);
            let sounds = thread::spawn(move || {
                let mut output = [0.0; 960];
                while render(stage, Some(&mut output)).is_some() {}
            });
            for volume in 0..20u8 {
                let level = f32::from(volume) / 20.0;
                send(mixer, VOLUME, player, Some(&[level])).unwrap();
            }
            assert!(free(mixer));
            sounds.join().unwrap();
        }
    }
}
