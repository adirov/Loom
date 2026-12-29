#![forbid(unsafe_code)]

use loom_motion::{FrameAsk, FrameInfo, FrameStore, MediaEvent};
use std::{
    cell::{Cell, RefCell},
    sync::OnceLock,
    time::Instant,
};

pub(crate) struct Picture(u64);

impl Drop for Picture {
    fn drop(&mut self) {
        let _ = RELEASED.try_with(|released| released.borrow_mut().push(self.0));
    }
}

thread_local! {
    static RELEASED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    static STORE: RefCell<FrameStore<Picture>> = RefCell::default();
    static NEXT: Cell<u64> = const { Cell::new(1) };
}

#[repr(C)]
#[derive(Default)]
pub struct LoomReel {
    pub count: u32,
    pub passes: u32,
    pub flags: u32,
    pub total: u32,
    pub end_frame: u32,
    pub length: u32,
    pub piece: u32,
    pub number: u64,
    pub seconds: f64,
    pub elapsed: f64,
    pub step: f64,
}

#[repr(C)]
#[derive(Default)]
pub struct LoomReelAsk {
    pub kind: u32,
    pub key_length: u32,
    pub request: u64,
    pub width: u32,
    pub height: u32,
    pub first: u32,
    pub count: u32,
    pub step: u32,
}

const TINTABLE: u32 = 1;
const LOADED: u32 = 2;
const ENDED: u32 = 4;
const FAILED: u32 = 8;
const HELD_BACK: u32 = 16;

fn now() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

pub(crate) fn show(element: u64, name: &str, width: u32, height: u32, is_shown: bool, is_reduced: bool, numbers: &mut [u64]) -> LoomReel {
    show_at(now(), element, name, width, height, is_shown, is_reduced, numbers)
}

fn show_at(now: f64, element: u64, name: &str, width: u32, height: u32, is_shown: bool, is_reduced: bool, numbers: &mut [u64]) -> LoomReel {
    STORE.with_borrow_mut(|store| {
        store.clock_at(now, true, is_reduced);
        let reel = store.reel(0, element, name, width, height, is_shown, numbers.len());
        let mut answer = LoomReel { passes: reel.passes, seconds: reel.seconds, step: reel.step, elapsed: reel.elapsed, piece: reel.piece as u32, number: reel.number, length: reel.length as u32, ..Default::default() };
        if reel.tintable {
            answer.flags |= TINTABLE;
        }
        if reel.is_held_back {
            answer.flags |= HELD_BACK;
        }
        for event in reel.events {
            match event {
                MediaEvent::Loaded { frames } => {
                    answer.flags |= LOADED;
                    answer.total = u32::try_from(frames).unwrap_or(u32::MAX);
                }
                MediaEvent::Ended { frame } => {
                    answer.flags |= ENDED;
                    answer.end_frame = u32::try_from(frame).unwrap_or(u32::MAX);
                }
                MediaEvent::Failed => answer.flags |= FAILED,
                MediaEvent::Looped { .. } | MediaEvent::Reached { .. } => {}
            }
        }
        if let Some(key) = &reel.key {
            for (number, &index) in numbers.iter_mut().zip(&reel.frames) {
                *number = store.picture(key, index).map_or(0, |picture| picture.0);
                answer.count += 1;
            }
        }
        answer
    })
}

pub(crate) fn forget(element: u64) {
    STORE.with_borrow_mut(|store| store.forget_at(now(), 0, element));
}

pub(crate) fn take_ask(key: &mut [u8]) -> LoomReelAsk {
    let Some(ask) = STORE.with_borrow_mut(FrameStore::take_ask) else { return LoomReelAsk::default() };
    let (mut answer, name) = match ask {
        FrameAsk::Open { key } => (LoomReelAsk { kind: 1, ..Default::default() }, key),
        FrameAsk::Frames { request, frame, first, count, step } => {
            let answer = LoomReelAsk {
                kind: 2,
                request,
                width: frame.width,
                height: frame.height,
                first: first as u32,
                count: count as u32,
                step: step as u32,
                key_length: 0,
            };
            (answer, frame.key)
        }
        FrameAsk::Close { key } => (LoomReelAsk { kind: 3, ..Default::default() }, key),
    };
    let length = name.len().min(key.len());
    key[..length].copy_from_slice(&name.as_bytes()[..length]);
    answer.key_length = length as u32;
    answer
}

pub(crate) fn opened(key: &[u8], info: Option<FrameInfo>) {
    let Ok(key) = std::str::from_utf8(key) else { return };
    STORE.with_borrow_mut(|store| match info {
        Some(info) => store.opened(key, info),
        None => store.open_failed(key),
    });
}

pub(crate) fn delivered(request: u64, row_bytes: usize, bytes: &[u8], numbers: &mut [u64]) -> bool {
    let mut at = 0;
    STORE.with_borrow_mut(|store| {
        store.deliver_tight(request, row_bytes, bytes, |_, _| {
            let number = NEXT.replace(NEXT.get() + 1);
            *numbers.get_mut(at)? = number;
            at += 1;
            Some(Picture(number))
        })
    })
}

pub(crate) fn failed(request: u64) {
    STORE.with_borrow_mut(|store| store.frames_failed(request));
}

pub(crate) fn released(numbers: &mut [u64]) -> usize {
    RELEASED.with_borrow_mut(|released| {
        let count = released.len().min(numbers.len());
        for (to, from) in numbers.iter_mut().zip(released.drain(..count)) {
            *to = from;
        }
        count
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_reaches_the_host_as_numbers_and_leaves_as_released_ones() {
        let (mut key, mut numbers, mut reel) = ([0; 64], [0; 16], LoomReel::default());
        let mut taken = Vec::new();
        for _ in 0..8 {
            reel = show(7, "frames:a:loop", 8, 8, true, false, &mut numbers);
            let ask = take_ask(&mut key);
            match ask.kind {
                1 => opened(&key[..ask.key_length as usize], Some(FrameInfo { width: 8, height: 8, frames: 6, rate: 30, tintable: true })),
                2 => {
                    let mut made = [0; 4];
                    assert!(delivered(ask.request, 32, &vec![0; 256 * ask.count as usize], &mut made));
                    taken.extend(made.into_iter().filter(|&number| number != 0));
                }
                _ => break,
            }
        }
        assert_eq!((reel.count, reel.passes, reel.flags), (6, 0, TINTABLE | LOADED));
        assert_eq!(numbers[..6], taken[..]);
        forget(7);
        assert_eq!(released(&mut numbers), 0, "a loop stays while there is room");
    }

    fn walk(element: u64, name: &str, side: u32, frames: usize, wanted: usize) -> Vec<u64> {
        let (mut key, mut numbers) = ([0; 64], vec![0; 1024]);
        let mut made_for = std::collections::HashMap::new();
        let mut seen = Vec::new();
        let mut number = 0;
        while seen.len() < wanted {
            let now = 1. + seen.len() as f64 / 30. + if number > 0 { 1. / 60. } else { 0. };
            let reel = loop {
                let reel = show_at(now, element, name, side, side, true, false, &mut numbers);
                let mut asked = false;
                loop {
                    let ask = take_ask(&mut key);
                    match ask.kind {
                        0 => break,
                        1 => opened(&key[..ask.key_length as usize], Some(FrameInfo { width: side, height: side, frames, rate: 30, tintable: false })),
                        2 => {
                            let mut made = [0; 4];
                            let size = (side * side * 4) as usize;
                            assert!(delivered(ask.request, side as usize * 4, &vec![0; size * ask.count as usize], &mut made));
                            for (at, &picture) in made.iter().take(ask.count as usize).enumerate() {
                                made_for.insert(picture, u64::from(ask.first + at as u32 * ask.step));
                            }
                        }
                        _ => {}
                    }
                    asked = true;
                }
                if !asked {
                    break reel;
                }
            };
            assert!(reel.count > 0 && reel.seconds > 0., "{name} {side}: stands");
            let shown = numbers[..reel.count as usize].iter().map(|picture| made_for[picture]);
            if reel.piece == 0 {
                return shown.cycle().take(wanted).collect();
            }
            seen.extend(shown.take(reel.piece as usize));
            number += 1;
        }
        seen.truncate(wanted);
        seen
    }

    #[test]
    fn every_frame_of_a_long_loop_reaches_the_host_in_order() {
        assert_eq!(walk(11, "frames:long:loop", 8, 1025, 1100), (0..1100).map(|position| position % 1025).collect::<Vec<_>>());
    }

    #[test]
    fn every_frame_of_a_large_loop_reaches_the_host_in_order() {
        assert_eq!(walk(12, "frames:large:loop", 1280, 6, 14), (0..14).map(|position| position % 6).collect::<Vec<_>>());
    }
}
