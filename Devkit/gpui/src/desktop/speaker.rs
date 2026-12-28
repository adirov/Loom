use super::{audio::{device, lock, moved}, sound_rate::Filter};
use cpal::{
    Stream,
    traits::{DeviceTrait, StreamTrait},
};
use std::{
    sync::{Arc, Condvar, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

const MAX_VOICES: usize = 32;
const MAX_FILTERS: usize = 4;
const MAX_FRAMES: usize = 12_000_000;
const TAIL: Duration = Duration::from_secs(1);
const FOLLOW: Duration = Duration::from_millis(500);
const STALLED: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_millis(250);
const RETRIES: u32 = 8;
const AGAIN: Duration = Duration::from_secs(1);
const ENDLESS: usize = usize::MAX;

pub(super) type Frames = Vec<[f32; 2]>;

struct Sound {
    frames: Frames,
    count: usize,
    rate: u32,
    place: f64,
    filter: Option<Arc<Filter>>,
}

struct Voice {
    id: u32,
    volume: f32,
    sound: Option<Sound>,
}

struct Mixer {
    voices: Vec<Voice>,
    ended: Vec<Voice>,
    filters: Vec<Arc<Filter>>,
    rate: u32,
    playing: bool,
    closing: bool,
    failed: bool,
    asked: Instant,
    heard: Instant,
}

pub(super) struct Speaker {
    mixer: Mutex<Mixer>,
    changed: Condvar,
}

fn level(volume: f32) -> f32 {
    if volume.is_finite() { volume.clamp(0., 1.) } else { 0. }
}

impl Sound {
    fn tuned(&self, rate: u32) -> bool {
        self.rate == rate || self.filter.as_ref().is_some_and(|filter| filter.converts(self.rate, rate))
    }

    fn add(&mut self, output: &mut [f32], channels: usize, step: f64, volume: f32, read: impl Fn(&[[f32; 2]], usize, f64) -> [f32; 2]) -> bool {
        for frame in output.chunks_exact_mut(channels) {
            if self.place >= self.count as f64 {
                return false;
            }
            let sides = read(&self.frames, self.count, self.place);
            self.place += step;
            if let [left, right, ..] = frame {
                *left += sides[0] * volume;
                *right += sides[1] * volume;
            } else {
                frame[0] += (sides[0] + sides[1]) * 0.5 * volume;
            }
        }
        self.place < self.count as f64
    }
}

impl Mixer {
    fn sounding(&self) -> bool {
        self.voices.iter().any(|voice| voice.sound.is_some())
    }

    fn fill(&mut self, output: &mut [f32], channels: usize, rate: u32) {
        output.fill(0.);
        self.asked = Instant::now();
        if self.closing {
            return;
        }
        if self.sounding() {
            self.heard = self.asked;
        }
        self.ended.extend(self.voices.extract_if(.., |voice| {
            let Some(sound) = voice.sound.as_mut().filter(|sound| sound.tuned(rate)) else { return false };
            if sound.rate == rate {
                return !sound.add(output, channels, 1., voice.volume, |frames, _, place| frames[place as usize % frames.len()]);
            }
            let Some(filter) = sound.filter.clone() else { return false };
            let step = f64::from(sound.rate) / f64::from(rate);
            !sound.add(output, channels, step, voice.volume, |frames, count, place| filter.read(frames, count, place))
        }));
        for sample in output {
            *sample = sample.clamp(-1., 1.);
        }
    }
}

impl Speaker {
    pub(super) fn new() -> Arc<Self> {
        let now = Instant::now();
        let mixer = Mixer {
            voices: Vec::new(),
            ended: Vec::with_capacity(MAX_VOICES),
            filters: Vec::new(),
            rate: 0,
            playing: false,
            closing: false,
            failed: false,
            asked: now,
            heard: now,
        };
        Arc::new(Self { mixer: Mutex::new(mixer), changed: Condvar::new() })
    }

    fn sweep(&self) {
        let mut ended = Vec::with_capacity(MAX_VOICES);
        std::mem::swap(&mut lock(&self.mixer).ended, &mut ended);
    }

    pub(super) fn holds(&self, id: u32) -> bool {
        lock(&self.mixer).voices.iter().any(|voice| voice.id == id)
    }

    pub(super) fn reserve(&self, id: u32, volume: f32) -> bool {
        self.sweep();
        let mut mixer = lock(&self.mixer);
        let fits = mixer.voices.len() < MAX_VOICES;
        if fits {
            mixer.voices.push(Voice { id, volume: level(volume), sound: None });
        }
        fits
    }

    pub(super) fn hand_over(&self, id: u32, take: impl FnOnce(f32)) {
        let mut mixer = lock(&self.mixer);
        if let Some(at) = mixer.voices.iter().position(|voice| voice.id == id) {
            take(mixer.voices.swap_remove(at).volume);
        }
    }

    pub(super) fn change(&self, id: u32, volume: f32) -> bool {
        let mut mixer = lock(&self.mixer);
        let voice = mixer.voices.iter_mut().find(|voice| voice.id == id);
        voice.map(|voice| voice.volume = level(volume)).is_some()
    }

    pub(super) fn stop(&self, id: u32) -> bool {
        let mut mixer = lock(&self.mixer);
        let at = mixer.voices.iter().position(|voice| voice.id == id);
        let stopped = at.map(|at| mixer.voices.swap_remove(at));
        drop(mixer);
        stopped.is_some()
    }

    fn put(&self, id: u32, frames: Frames, rate: u32, repeats: i32) -> bool {
        let mut mixer = lock(&self.mixer);
        let held: usize = mixer.voices.iter().filter_map(|voice| voice.sound.as_ref()).map(|sound| sound.frames.len()).sum();
        let Some(at) = mixer.voices.iter().position(|voice| voice.id == id) else { return false };
        if held + frames.len() > MAX_FRAMES {
            mixer.voices.swap_remove(at);
            return false;
        }
        let count = u32::try_from(repeats).map_or(ENDLESS, |repeats| frames.len().saturating_mul(repeats as usize + 1));
        mixer.voices[at].sound = Some(Sound { frames, count, rate, place: 0., filter: None });
        mixer.heard = Instant::now();
        self.changed.notify_all();
        !std::mem::replace(&mut mixer.playing, true)
    }

    fn tune(&self) {
        loop {
            let (from, to) = {
                let mut mixer = lock(&self.mixer);
                let Mixer { voices, filters, rate, .. } = &mut *mixer;
                let mut missing = None;
                for sound in voices.iter_mut().filter_map(|voice| voice.sound.as_mut()).filter(|sound| !sound.tuned(*rate)) {
                    match filters.iter().find(|filter| filter.converts(sound.rate, *rate)) {
                        Some(filter) => sound.filter = Some(filter.clone()),
                        None => missing = Some(sound.rate),
                    }
                }
                match missing {
                    Some(from) if *rate > 0 => (from, *rate),
                    _ => return,
                }
            };
            let filter = Arc::new(Filter::new(from, to));
            let mut mixer = lock(&self.mixer);
            if mixer.filters.len() >= MAX_FILTERS {
                mixer.filters.retain(|filter| Arc::strong_count(filter) > 1);
            }
            mixer.filters.push(filter);
        }
    }

    fn give_up(&self, all: bool) -> bool {
        let mut mixer = lock(&self.mixer);
        let dropped: Vec<_> = mixer.voices.extract_if(.., |voice| voice.sound.as_ref().is_some_and(|sound| all || sound.count < ENDLESS)).collect();
        mixer.playing = mixer.sounding();
        let is_over = !mixer.playing;
        drop(mixer);
        drop(dropped);
        is_over
    }

    fn rest(&self) -> bool {
        let mut mixer = lock(&self.mixer);
        mixer.playing = mixer.sounding();
        !mixer.playing
    }

    fn attend(&self, moved: impl Fn() -> bool) -> bool {
        let mut mixer = lock(&self.mixer);
        loop {
            let waited = self.changed.wait_timeout_while(mixer, FOLLOW, |mixer| !mixer.failed);
            mixer = waited.unwrap_or_else(PoisonError::into_inner).0;
            let rested = !mixer.sounding() && mixer.heard.elapsed() >= TAIL;
            if rested || mixer.failed || mixer.asked.elapsed() >= STALLED {
                mixer.closing = true;
                return rested;
            }
            drop(mixer);
            self.sweep();
            let gone = moved();
            mixer = lock(&self.mixer);
            if gone {
                mixer.closing = true;
                return false;
            }
        }
    }

    fn run<S, M: Fn() -> bool>(&self, mut open: impl FnMut() -> Option<(S, M)>) {
        let mut retries = 0;
        loop {
            {
                let mut mixer = lock(&self.mixer);
                mixer.failed = false;
                mixer.closing = false;
                mixer.asked = Instant::now();
            }
            if let Some((stream, moved)) = open() {
                let opened = Instant::now();
                let rested = self.attend(moved);
                drop(stream);
                self.sweep();
                if rested {
                    if self.rest() {
                        return;
                    }
                    continue;
                }
                if lock(&self.mixer).asked > opened {
                    retries = RETRIES;
                }
            }
            if retries > 0 {
                retries -= 1;
                thread::sleep(RETRY);
                continue;
            }
            if self.give_up(false) {
                return;
            }
            drop(self.changed.wait_timeout(lock(&self.mixer), AGAIN));
            if self.rest() {
                return;
            }
        }
    }

    pub(super) fn start(self: &Arc<Self>, id: u32, frames: Frames, rate: u32, repeats: i32) {
        let first = self.put(id, frames, rate, repeats);
        self.tune();
        if !first {
            return;
        }
        let speaker = self.clone();
        let started = thread::Builder::new().name("loom-speaker".into()).spawn(move || speaker.run(|| open(&speaker)));
        if started.is_err() {
            self.give_up(true);
        }
    }
}

fn open(speaker: &Arc<Speaker>) -> Option<(Stream, impl Fn() -> bool + use<>)> {
    let (device, supported) = device()?;
    let config = supported.config();
    let (channels, rate) = (usize::from(config.channels), config.sample_rate.0);
    lock(&speaker.mixer).rate = rate;
    speaker.tune();
    let (player, failed) = (speaker.clone(), speaker.clone());
    let fill = move |output: &mut [f32], _: &cpal::OutputCallbackInfo| lock(&player.mixer).fill(output, channels, rate);
    let fail = move |_| {
        lock(&failed.mixer).failed = true;
        failed.changed.notify_all();
    };
    let stream = device.build_output_stream(&config, fill, fail, None).ok()?;
    stream.play().ok()?;
    Some((stream, move || moved(&device)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    };

    const RATE: u32 = 48_000;

    fn speaker(sounds: &[(u32, f32, u32, &[[f32; 2]])]) -> Arc<Speaker> {
        let speaker = Speaker::new();
        for (id, volume, rate, frames) in sounds {
            assert!(speaker.reserve(*id, *volume));
            speaker.put(*id, frames.to_vec(), *rate, 0);
        }
        speaker
    }

    fn fill<const N: usize>(speaker: &Speaker, channels: usize, rate: u32) -> [f32; N] {
        let mut output = [9.; N];
        tune(speaker, rate);
        lock(&speaker.mixer).fill(&mut output, channels, rate);
        output
    }

    fn tune(speaker: &Speaker, rate: u32) {
        lock(&speaker.mixer).rate = rate;
        speaker.tune();
    }

    fn voices(speaker: &Speaker) -> usize {
        lock(&speaker.mixer).voices.len()
    }

    struct Device(Arc<AtomicBool>);

    impl Device {
        fn new(speaker: &Arc<Speaker>, blocks: usize, heard: mpsc::Sender<f32>) -> Self {
            let (speaker, on) = (speaker.clone(), Arc::new(AtomicBool::new(true)));
            let runs = on.clone();
            thread::spawn(move || {
                for _ in 0..blocks {
                    if !runs.load(Ordering::Relaxed) {
                        return;
                    }
                    let _ = heard.send(fill::<2>(&speaker, 2, RATE)[0]);
                    thread::sleep(Duration::from_millis(5));
                }
                lock(&speaker.mixer).failed = true;
                speaker.changed.notify_all();
            });
            Self(on)
        }
    }

    impl Drop for Device {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Relaxed);
        }
    }

    #[test]
    fn sounds_are_added_up_and_end_on_their_own() {
        let speaker = speaker(&[(1, 1., RATE, &[[0.5, 0.25]; 3]), (2, 0.5, RATE, &[[0.5; 2]])]);
        assert_eq!(fill(&speaker, 2, RATE), [0.75, 0.5, 0.5, 0.25]);
        assert_eq!(voices(&speaker), 1);
        assert_eq!(fill(&speaker, 2, RATE), [0.5, 0.25, 0., 0.]);
        assert_eq!((voices(&speaker), fill(&speaker, 2, RATE)), (0, [0.; 4]));
    }

    #[test]
    fn every_number_of_channels_gets_both_sides() {
        let frames = [[0.5, 0.25]; 8];
        let speaker = speaker(&[(1, 1., RATE, &frames)]);
        assert_eq!(fill(&speaker, 1, RATE), [0.375; 2]);
        assert_eq!(fill(&speaker, 6, RATE), [0.5, 0.25, 0., 0., 0., 0.]);
    }

    #[test]
    fn loud_sounds_stay_in_range_and_volume_applies_at_once() {
        let speaker = speaker(&[(1, 9., RATE, &[[1.; 2]; 8]), (2, 1., RATE, &[[1.; 2]; 8])]);
        assert_eq!(fill(&speaker, 2, RATE), [1.; 2]);
        assert!(speaker.stop(2) && !speaker.stop(2));
        assert!(speaker.change(1, 0.25) && !speaker.change(2, 0.25));
        assert_eq!(fill(&speaker, 2, RATE), [0.25; 2]);
        assert_eq!([f32::NAN, -1., 9.].map(level), [0., 0., 1.]);
        assert!(speaker.reserve(3, 1.));
        speaker.put(3, vec![[-1.; 2]; 2], RATE, 0);
        speaker.change(1, 0.);
        assert!(speaker.reserve(4, 1.));
        speaker.put(4, vec![[-1.; 2]; 2], RATE, 0);
        assert_eq!(fill(&speaker, 2, RATE), [-1.; 2]);
    }

    #[test]
    fn a_sound_keeps_its_length_when_the_rate_of_the_device_changes() {
        let speaker = speaker(&[(1, 1., 44_100, &[[0.5; 2]; 4_410])]);
        let mut output = vec![0.; 4_800];
        tune(&speaker, RATE);
        lock(&speaker.mixer).fill(&mut output, 2, RATE);
        assert!((output[2_400] - 0.5).abs() < 1e-5);
        let mut output = vec![0.; 8_820];
        lock(&speaker.mixer).fill(&mut output, 2, 44_100);
        let heard = output.chunks_exact(2).filter(|frame| frame[0] != 0.).count();
        assert!((2_205..=2_206).contains(&heard), "{heard}");
        assert_eq!(voices(&speaker), 0);
    }

    #[test]
    fn a_sound_repeats_as_often_as_asked_or_until_it_is_stopped() {
        let speaker = speaker(&[]);
        for (id, repeats) in [(1, 2), (2, -1)] {
            assert!(speaker.reserve(id, 1.));
            speaker.put(id, vec![[0.1; 2], [0.2; 2]], RATE, repeats);
            if repeats > 0 {
                assert_eq!(fill(&speaker, 1, RATE), [0.1, 0.2, 0.1, 0.2, 0.1, 0.2, 0., 0.]);
                assert_eq!(voices(&speaker), 0);
            }
        }
        for _ in 0..1_000 {
            assert_eq!(fill(&speaker, 1, RATE), [0.1, 0.2, 0.1, 0.2]);
        }
        assert!(speaker.stop(2));
        assert_eq!(fill(&speaker, 1, RATE), [0.; 4]);
    }

    #[test]
    fn a_sound_stopped_while_it_is_decoded_never_starts() {
        let speaker = speaker(&[]);
        assert!(speaker.reserve(1, 1.) && speaker.reserve(2, 0.5));
        assert!(speaker.stop(1));
        assert!(!speaker.put(1, vec![[1.; 2]], RATE, 0));
        let mut taken = None;
        speaker.hand_over(1, |volume| taken = Some(volume));
        assert_eq!(taken, None);
        speaker.hand_over(2, |volume| taken = Some(volume));
        assert_eq!((taken, voices(&speaker)), (Some(0.5), 0));
    }

    #[test]
    fn only_so_many_sounds_play_at_once() {
        let speaker = speaker(&[]);
        assert_eq!((0..40).filter(|id| speaker.reserve(*id, 1.)).count(), MAX_VOICES);
    }

    #[test]
    fn sounds_together_stay_below_a_limit_of_memory() {
        let speaker = speaker(&[]);
        for id in 0..3 {
            assert!(speaker.reserve(id, 1.));
            speaker.put(id, vec![[0.; 2]; MAX_FRAMES / 2], RATE, 0);
            assert_eq!(speaker.holds(id), id < 2);
        }
    }

    #[test]
    fn sounds_of_many_rates_play_together_and_are_let_go_outside_the_callback() {
        let speaker = speaker(&[]);
        for id in 0..6 {
            assert!(speaker.reserve(id, 0.1));
            speaker.put(id, vec![[1.; 2]; 100], 40_000 + id, 0);
        }
        lock(&speaker.mixer).fill(&mut [0.; 2], 2, RATE);
        assert_eq!((voices(&speaker), lock(&speaker.mixer).filters.len()), (6, 0));
        let output: [f32; 100] = fill(&speaker, 2, RATE);
        assert!((output[60] - 0.6).abs() < 1e-3, "{}", output[60]);
        assert_eq!(lock(&speaker.mixer).filters.len(), 6);
        fill::<400>(&speaker, 2, RATE);
        assert_eq!((voices(&speaker), lock(&speaker.mixer).ended.len()), (0, 6));
        speaker.reserve(9, 1.);
        assert_eq!(lock(&speaker.mixer).ended.len(), 0);
        speaker.put(9, vec![[1.; 2]; 100], 44_100, 0);
        fill::<2>(&speaker, 2, RATE);
        assert_eq!(lock(&speaker.mixer).filters.len(), 1);
    }

    #[test]
    fn a_sound_that_starts_while_the_device_closes_waits_for_the_next_one() {
        let speaker = speaker(&[(1, 1., RATE, &[[0.5; 2]])]);
        let (heard, blocks) = mpsc::channel();
        let mut turn = 0;
        speaker.run(|| {
            turn += 1;
            Some((Closing(turn == 1, Device::new(&speaker, 10_000, heard.clone()), speaker.clone()), || false))
        });
        let heard: Vec<_> = blocks.try_iter().filter(|level| *level > 0.).collect();
        assert_eq!((turn, heard), (2, vec![0.5, 0.25, 0.75]));
    }

    struct Closing(bool, #[expect(dead_code)] Device, Arc<Speaker>);

    impl Drop for Closing {
        fn drop(&mut self) {
            if self.0 {
                assert!(self.2.reserve(2, 1.));
                assert!(!self.2.put(2, vec![[0.25; 2], [0.75; 2]], RATE, 0));
                thread::sleep(Duration::from_millis(50));
            }
        }
    }

    #[test]
    fn a_sound_goes_on_where_it_was_on_another_device() {
        let ramp: Frames = (1..=40).map(|at| [at as f32 / 100.; 2]).collect();
        let speaker = speaker(&[(1, 1., RATE, &ramp)]);
        let (heard, blocks) = mpsc::channel();
        let mut turn = 0;
        speaker.run(|| {
            turn += 1;
            let moves = turn == 1;
            (turn != 2).then(|| (Device::new(&speaker, if turn == 3 { 10 } else { 1_000 }, heard.clone()), move || moves))
        });
        let heard: Vec<_> = blocks.try_iter().filter(|level| *level > 0.).collect();
        assert_eq!(turn, 4);
        assert_eq!(heard, ramp.iter().map(|frame| frame[0]).collect::<Vec<_>>());
        assert!(!lock(&speaker.mixer).playing);
    }

    #[test]
    fn a_device_is_let_go_after_the_last_sound() {
        let speaker = speaker(&[(1, 1., RATE, &[[0.5; 2]])]);
        let (heard, blocks) = mpsc::channel();
        let started = Instant::now();
        speaker.run(|| Some((Device::new(&speaker, 10_000, heard.clone()), || false)));
        assert!((TAIL..TAIL + 3 * FOLLOW).contains(&started.elapsed()), "{:?}", started.elapsed());
        thread::sleep(Duration::from_millis(50));
        let count = blocks.try_iter().count();
        thread::sleep(Duration::from_millis(50));
        assert_eq!((count > 0, blocks.try_iter().count()), (true, 0));
        speaker.reserve(2, 1.);
        assert!(speaker.put(2, vec![[0.5; 2]], RATE, 0));
    }

    #[test]
    fn without_a_device_a_sound_is_dropped_and_a_later_one_tries_again() {
        let speaker = speaker(&[(1, 1., RATE, &[[0.5; 2]])]);
        speaker.reserve(2, 1.);
        let opened = AtomicU32::new(0);
        speaker.run(|| {
            opened.fetch_add(1, Ordering::Relaxed);
            None::<((), fn() -> bool)>
        });
        assert_eq!((opened.into_inner(), voices(&speaker)), (1, 1));
        assert!(speaker.put(2, vec![[0.5; 2]], RATE, 0));
    }

    #[test]
    fn a_sound_that_goes_on_until_stopped_waits_for_a_device() {
        let speaker = speaker(&[(1, 1., RATE, &[[0.5; 2]])]);
        speaker.reserve(2, 1.);
        speaker.put(2, vec![[0.25; 2]], RATE, -1);
        let (heard, blocks) = mpsc::channel();
        let (speaker, mut turn) = (&speaker, 0);
        speaker.run(|| {
            turn += 1;
            let stopped = move || {
                lock(&speaker.mixer).voices.retain(|voice| voice.sound.as_ref().is_some_and(|sound| sound.place == 0.));
                false
            };
            (turn > 2).then(|| (Device::new(speaker, 10_000, heard.clone()), stopped))
        });
        let mut heard: Vec<_> = blocks.try_iter().filter(|level| *level > 0.).collect();
        heard.dedup();
        assert_eq!((turn > 2, heard, lock(&speaker.mixer).playing), (true, vec![0.25], false));
    }

    #[test]
    fn a_sound_stopped_while_there_is_no_device_is_not_tried_again() {
        let speaker = speaker(&[(1, 1., RATE, &[[0.5; 2]])]);
        speaker.reserve(2, 1.);
        speaker.put(2, vec![[0.25; 2]], RATE, -1);
        let mut opened = 0;
        thread::scope(|scope| {
            scope.spawn(|| {
                while speaker.holds(1) {
                    thread::sleep(Duration::from_millis(1));
                }
                speaker.stop(2);
            });
            speaker.run(|| {
                opened += u32::from(!speaker.holds(2));
                None::<((), fn() -> bool)>
            });
        });
        assert_eq!((opened, voices(&speaker), lock(&speaker.mixer).playing), (0, 0, false));
    }

    #[test]
    fn a_device_that_never_asks_is_given_up() {
        let speaker = speaker(&[(1, 1., RATE, &[[0.5; 2]])]);
        speaker.run(|| Some(((), || false)));
        assert_eq!((voices(&speaker), lock(&speaker.mixer).playing), (0, false));
    }

    #[test]
    #[ignore = "needs an audio device"]
    fn sounds_reach_the_default_device_and_end() {
        let speaker = speaker(&[]);
        for id in 0..3 {
            assert!(speaker.reserve(id, 0.));
            speaker.start(id, vec![[0.5; 2]; 4_410], 44_100, 1);
        }
        let end = Instant::now() + Duration::from_secs(5);
        while voices(&speaker) > 0 || lock(&speaker.mixer).playing {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(5));
        }
        let mixer = lock(&speaker.mixer);
        assert!(mixer.asked > mixer.heard);
    }
}
