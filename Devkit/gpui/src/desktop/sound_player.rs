use super::audio::{self, RATE, lock};
use loom_media::{SOUND_RATE, decode_sound};
use safer_ffi::prelude::*;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::Duration,
};

const MAX_VOICES: usize = 32;
const AGAIN: Duration = Duration::from_secs(1);
const MAX_KEPT_BYTES: usize = SOUND_RATE as usize * 10 * size_of::<[f32; 2]>();
const _: () = assert!(RATE == SOUND_RATE);

type Samples = Arc<Vec<f32>>;

struct Voice {
    id: u32,
    volume: f32,
    samples: Option<Samples>,
    at: usize,
    repeats: i32,
}

struct Mixer {
    voices: Vec<Voice>,
    playing: bool,
}

static LAST: AtomicU32 = AtomicU32::new(0);
static MIXER: Mutex<Mixer> = Mutex::new(Mixer::new());
static KEPT: Mutex<Kept> = Mutex::new(Kept(VecDeque::new()));

struct Kept(VecDeque<(Vec<u8>, Samples)>);

fn size((file, samples): &(Vec<u8>, Samples)) -> usize {
    file.len() + size_of_val(&samples[..])
}

impl Kept {
    fn find(&mut self, file: &[u8]) -> Option<Samples> {
        let place = self.0.iter().position(|(kept, _)| kept == file)?;
        self.0.make_contiguous()[place..].rotate_left(1);
        self.0.back().map(|(_, samples)| Arc::clone(samples))
    }

    fn keep(&mut self, sound: (Vec<u8>, Samples)) {
        if size(&sound) > MAX_KEPT_BYTES || self.find(&sound.0).is_some() {
            return;
        }
        self.0.push_back(sound);
        while self.0.iter().map(size).sum::<usize>() > MAX_KEPT_BYTES {
            self.0.pop_front();
        }
    }
}

fn decoded(file: Vec<u8>, kept: &Mutex<Kept>) -> Option<Samples> {
    let found = lock(kept).find(&file);
    found.or_else(|| {
        let samples = Arc::new(decode_sound(&file)?);
        lock(kept).keep((file, Arc::clone(&samples)));
        Some(samples)
    })
}

impl Mixer {
    const fn new() -> Self {
        Self { voices: Vec::new(), playing: false }
    }

    fn add(&mut self, id: u32, volume: f32) -> bool {
        let fits = self.voices.len() < MAX_VOICES;
        if fits {
            self.voices.push(Voice { id, volume: level(volume), samples: None, at: 0, repeats: 0 });
        }
        fits
    }

    fn start(&mut self, id: u32, samples: Option<Samples>, repeats: i32) -> bool {
        let Some(voice) = self.voices.iter_mut().find(|voice| voice.id == id) else { return false };
        voice.samples = samples.filter(|samples| !samples.is_empty());
        voice.at = 0;
        voice.repeats = repeats;
        if voice.samples.is_none() {
            self.stop(id);
            return false;
        }
        !std::mem::replace(&mut self.playing, true)
    }

    fn change(&mut self, id: u32, volume: f32) {
        if let Some(voice) = self.voices.iter_mut().find(|voice| voice.id == id) {
            voice.volume = level(volume);
        }
    }

    fn stop(&mut self, id: u32) {
        self.voices.retain(|voice| voice.id != id);
    }

    fn sounding(&self) -> bool {
        self.voices.iter().any(|voice| voice.samples.is_some())
    }

    fn mix(&mut self, block: &mut [f32]) -> bool {
        self.voices.retain_mut(|voice| {
            let Some(samples) = &voice.samples else { return true };
            let mut filled = 0;
            while filled < block.len() {
                if voice.at == samples.len() {
                    // a negative number of repeats goes on until the sound is stopped
                    if voice.repeats == 0 {
                        break;
                    }
                    voice.repeats = voice.repeats.saturating_sub(1).max(-1);
                    voice.at = 0;
                }
                let part = &samples[voice.at..];
                let count = part.len().min(block.len() - filled);
                for (out, sample) in block[filled..].iter_mut().zip(part) {
                    *out += sample * voice.volume;
                }
                voice.at += count;
                filled += count;
            }
            voice.at < samples.len() || voice.repeats != 0
        });
        for out in block {
            *out = out.clamp(-1., 1.);
        }
        self.sounding()
    }

    fn finish(&mut self, played: bool) -> bool {
        if !played {
            self.voices.retain(|voice| voice.samples.is_none() || voice.repeats < 0);
        }
        self.playing = self.sounding();
        !self.playing
    }
}

fn level(volume: f32) -> f32 {
    if volume.is_finite() { volume.clamp(0., 1.) } else { 0. }
}

fn run(mixer: &Mutex<Mixer>, mut play: impl FnMut(&Mutex<Mixer>) -> bool) {
    loop {
        let played = play(mixer);
        if lock(mixer).finish(played) {
            return;
        }
        if !played {
            thread::sleep(AGAIN);
            if lock(mixer).finish(true) {
                return;
            }
        }
    }
}

#[ffi_export]
pub fn loom_sound_audible() -> bool {
    audio::has_device()
}

#[ffi_export]
pub fn loom_sound_open(volume: f32) -> u32 {
    let id = LAST.fetch_add(1, Ordering::Relaxed).wrapping_add(1).max(1);
    if lock(&MIXER).add(id, volume) { id } else { 0 }
}

#[ffi_export]
pub fn loom_sound_start(id: u32, bytes: c_slice::Ref<'_, u8>, repeats: i32) {
    let bytes = bytes.to_vec();
    let started = thread::Builder::new().name("loom-sound".into()).spawn(move || {
        let samples = decoded(bytes, &KEPT);
        if lock(&MIXER).start(id, samples, repeats) {
            run(&MIXER, |mixer| audio::play_until_done(|block| lock(mixer).mix(block)));
        }
    });
    if started.is_err() {
        lock(&MIXER).stop(id);
    }
}

#[ffi_export]
pub fn loom_sound_volume(id: u32, volume: f32) {
    lock(&MIXER).change(id, volume);
}

#[ffi_export]
pub fn loom_sound_stop(id: u32) {
    lock(&MIXER).stop(id);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mixer(sounds: &[(u32, f32, &[f32])]) -> Mixer {
        let mut mixer = Mixer::new();
        for (id, volume, samples) in sounds {
            assert!(mixer.add(*id, *volume));
            mixer.start(*id, Some(samples.to_vec().into()), 0);
        }
        mixer
    }

    #[test]
    fn sounds_are_added_up_and_end_on_their_own() {
        let mut mixer = mixer(&[(1, 1., &[0.5; 6]), (2, 0.5, &[0.5; 2])]);
        let mut block = [0.; 4];
        assert!(mixer.mix(&mut block));
        assert_eq!(block, [0.75, 0.75, 0.5, 0.5]);
        block.fill(0.);
        assert!(!mixer.mix(&mut block));
        assert_eq!((block, mixer.voices.len()), ([0.5, 0.5, 0., 0.], 0));
    }

    #[test]
    fn loud_sounds_stay_in_range_and_volume_applies_at_once() {
        let mut mixer = mixer(&[(1, 9., &[1.; 8]), (2, 1., &[1.; 8])]);
        let mut block = [0.; 2];
        mixer.mix(&mut block);
        assert_eq!(block, [1.; 2]);
        mixer.stop(2);
        mixer.change(1, 0.25);
        block.fill(0.);
        mixer.mix(&mut block);
        assert_eq!(block, [0.25; 2]);
        assert_eq!([f32::NAN, -1.].map(level), [0.; 2]);
    }

    #[test]
    fn a_sound_stopped_while_it_is_decoded_never_starts() {
        let mut mixer = mixer(&[]);
        assert!(mixer.add(1, 1.) && mixer.add(2, 1.) && mixer.add(3, 1.));
        mixer.stop(1);
        assert!(!mixer.start(1, Some(vec![1.; 2].into()), 0));
        assert!(!mixer.start(2, None, 0));
        assert_eq!(mixer.voices.len(), 1);
        assert!(mixer.start(3, Some(vec![1.; 2].into()), 0));
    }

    #[test]
    fn one_player_serves_all_sounds() {
        let mut mixer = mixer(&[(1, 1., &[1.; 2])]);
        assert!(mixer.add(2, 1.) && mixer.add(3, 1.));
        assert!(!mixer.start(2, Some(vec![1.; 2].into()), 0));
        assert!(!mixer.finish(true));
        assert!(!mixer.mix(&mut [0.; 2]));
        assert!(mixer.finish(true));
        assert!(mixer.start(3, Some(vec![1.; 2].into()), 0));
        assert!(mixer.finish(false));
        assert!(mixer.voices.is_empty());
    }

    #[test]
    #[ignore = "needs an audio device"]
    fn sounds_reach_the_device_and_end() {
        assert!(loom_sound_audible());
        let files = ["tone.ogg", "tone.mp3", "tone.caf"].map(|name| std::fs::read(format!("../media/fixtures/{name}")).unwrap());
        let play = |file: &[u8]| {
            let id = loom_sound_open(0.2);
            assert_ne!(id, 0);
            loom_sound_start(id, file.into(), 0);
            id
        };
        for file in &files {
            play(file);
        }
        loom_sound_stop(play(&files[0]));
        play(b"not a sound");
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !lock(&MIXER).voices.is_empty() || lock(&MIXER).playing {
            assert!(std::time::Instant::now() < end);
            thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn a_sound_is_decoded_once_and_broken_data_is_not_kept() {
        let kept = Mutex::new(Kept(VecDeque::new()));
        let file = std::fs::read("../media/fixtures/tone.ogg").unwrap();
        let first = decoded(file.clone(), &kept).unwrap();
        assert_eq!(*first, decode_sound(&file).unwrap());
        assert!(Arc::ptr_eq(&first, &decoded(file, &kept).unwrap()));
        assert!(decoded(b"not a sound".to_vec(), &kept).is_none());
        assert_eq!(lock(&kept).0.len(), 1);
    }

    #[test]
    fn the_sound_that_rested_longest_makes_room() {
        let mut kept = Kept(VecDeque::new());
        let third = Arc::new(vec![0.; MAX_KEPT_BYTES / size_of::<f32>() / 3 - 1]);
        for file in [1, 2, 3, 1, 4] {
            kept.keep((vec![file], Arc::clone(&third)));
        }
        let files = |kept: &Kept| kept.0.iter().map(|(file, _)| file[0]).collect::<Vec<_>>();
        assert_eq!(files(&kept), [3, 1, 4]);
        assert!(kept.find(&[2]).is_none() && kept.find(&[3]).is_some());
        assert_eq!(files(&kept), [1, 4, 3]);
        kept.keep((vec![5], vec![0.; MAX_KEPT_BYTES / size_of::<f32>()].into()));
        assert_eq!(files(&kept), [1, 4, 3]);
    }

    fn heard(mixer: &mut Mixer, blocks: usize) -> Vec<f32> {
        let mut heard = Vec::new();
        for _ in 0..blocks {
            let mut block = [0.; 3];
            mixer.mix(&mut block);
            heard.extend(block);
        }
        heard
    }

    #[test]
    fn a_sound_goes_round_as_often_as_asked() {
        for (repeats, rounds) in [(0, 1), (1, 2), (4, 5)] {
            let mut mixer = mixer(&[]);
            assert!(mixer.add(1, 1.));
            assert!(mixer.start(1, Some(vec![0.5, 0.25].into()), repeats));
            let heard = heard(&mut mixer, 12);
            let expected: Vec<f32> = [0.5, 0.25].repeat(rounds).into_iter().chain([0.; 36]).take(36).collect();
            assert_eq!(heard, expected, "{repeats}");
            assert!(mixer.voices.is_empty(), "{repeats}");
        }
    }

    #[test]
    fn a_sound_with_negative_repeats_goes_on_until_it_is_stopped() {
        for repeats in [-1, i32::MIN] {
            let mut mixer = mixer(&[]);
            assert!(mixer.add(1, 1.));
            assert!(mixer.start(1, Some(vec![0.5, 0.25].into()), repeats));
            let heard = heard(&mut mixer, 2000);
            assert!(heard.iter().enumerate().all(|(at, sample)| *sample == [0.5, 0.25][at % 2]), "{repeats}");
            assert!(mixer.sounding());
            mixer.stop(1);
            assert!(!mixer.mix(&mut [0.; 3]));
        }
    }

    #[test]
    fn a_sound_that_goes_on_until_stopped_is_heard_again_after_the_output_failed() {
        let mut ringing = mixer(&[(1, 1., &[0.5; 2])]);
        assert!(ringing.add(2, 1.));
        ringing.start(2, Some(vec![0.25, 0.25].into()), -1);
        let (ringing, mut attempts, mut heard) = (Mutex::new(ringing), 0, [0.; 4]);
        run(&ringing, |mixer| {
            attempts += 1;
            if attempts < 3 {
                return false;
            }
            lock(mixer).mix(&mut heard);
            lock(mixer).stop(2);
            true
        });
        assert_eq!((attempts, heard), (3, [0.25; 4]));
        assert!(!lock(&ringing).playing);
    }

    #[test]
    fn a_sound_stopped_while_the_output_is_away_is_not_tried_again() {
        let mut ringing = mixer(&[]);
        assert!(ringing.add(1, 1.));
        ringing.start(1, Some(vec![0.5; 2].into()), -1);
        let (ringing, mut attempts) = (Mutex::new(ringing), 0);
        thread::scope(|scope| {
            run(&ringing, |_| {
                attempts += 1;
                scope.spawn(|| {
                    thread::sleep(AGAIN / 4);
                    lock(&ringing).stop(1);
                });
                false
            });
        });
        assert_eq!(attempts, 1);
    }

    #[test]
    fn a_sound_without_samples_is_not_started_however_often_it_repeats() {
        let mut mixer = mixer(&[]);
        assert!(mixer.add(1, 1.));
        assert!(!mixer.start(1, Some(Vec::new().into()), -1));
        assert!(mixer.voices.is_empty());
    }

    #[test]
    fn only_so_many_sounds_play_at_once() {
        let mut mixer = mixer(&[]);
        assert_eq!((0..40).filter(|id| mixer.add(*id, 1.)).count(), MAX_VOICES);
    }

    #[test]
    fn restarting_a_voice_with_a_shorter_sound_starts_from_the_beginning() {
        let mut mixer = mixer(&[(1, 1., &[0.25; 6])]);
        let mut block = [0.; 4];
        assert!(mixer.mix(&mut block));
        assert_eq!(block, [0.25; 4]);
        assert!(!mixer.start(1, Some(vec![0.5, 0.5].into()), 0));
        block.fill(0.);
        assert!(!mixer.mix(&mut block));
        assert_eq!(block, [0.5, 0.5, 0., 0.]);
        assert!(mixer.voices.is_empty());
    }

    #[test]
    fn restarting_a_voice_with_a_longer_sound_starts_from_the_beginning() {
        let mut mixer = mixer(&[(1, 1., &[0.25; 6])]);
        let mut block = [0.; 4];
        assert!(mixer.mix(&mut block));
        assert_eq!(block, [0.25; 4]);
        assert!(!mixer.start(1, Some(vec![0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8].into()), 0));
        block.fill(0.);
        assert!(mixer.mix(&mut block));
        assert_eq!(block, [0.1, 0.2, 0.3, 0.4]);
        block.fill(0.);
        assert!(!mixer.mix(&mut block));
        assert_eq!(block, [0.5, 0.6, 0.7, 0.8]);
        assert!(mixer.voices.is_empty());
    }
}
