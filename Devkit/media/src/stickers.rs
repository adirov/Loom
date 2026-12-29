use super::{MAX_FRAMES, Size, frames::Alone};
use std::{
    cell::RefCell,
    sync::{
        Arc, Weak,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use tlottie::{CPURenderer, Composition};

const PLAYERS: usize = 8;
const MOST_KEPT: usize = 16 << 20;
pub const STICKER_REST: Duration = Duration::from_secs(1);

static ROOM: AtomicUsize = AtomicUsize::new(MOST_KEPT);

enum Shown {
    Never,
    Once,
    Again(Alone),
}

struct Round {
    size: (u32, u32),
    frames: Vec<Shown>,
    room: &'static AtomicUsize,
}

impl Round {
    fn fit(&mut self, size: Size, count: usize) {
        let size = (size.width, size.height);
        if self.size != size {
            self.clear();
            self.size = size;
            let count = if count > MAX_FRAMES { 0 } else { count };
            self.frames.resize_with(count, || Shown::Never);
        }
    }

    fn show(&self, index: usize, out: &mut [u8]) -> bool {
        let Some(Shown::Again(frame)) = self.frames.get(index) else {
            return false;
        };
        frame.render(out);
        true
    }

    fn keep(&mut self, index: usize, pixels: &[u8]) {
        let Some(shown) = self.frames.get_mut(index) else {
            return;
        };
        if matches!(shown, Shown::Never) {
            *shown = Shown::Once;
            return;
        }
        let most = Alone::most_bytes(pixels.len());
        let take = |room: usize| room.checked_sub(most);
        if self.room.fetch_update(Relaxed, Relaxed, take).is_err() {
            return;
        }
        let frame = Alone::new(pixels);
        let used = frame.as_ref().map_or(0, Alone::bytes);
        self.room.fetch_add(most - used, Relaxed);
        if let Some(frame) = frame {
            *shown = Shown::Again(frame);
        }
    }

    fn clear(&mut self) {
        let bytes = self.frames.drain(..).map(|shown| match shown {
            Shown::Again(frame) => frame.bytes(),
            Shown::Never | Shown::Once => 0,
        });
        self.room.fetch_add(bytes.sum(), Relaxed);
    }
}

impl Drop for Round {
    fn drop(&mut self) {
        self.clear();
    }
}

struct Player {
    composition: Weak<Composition>,
    used: Instant,
    drawn: Option<Instant>,
    renderer: Option<CPURenderer>,
    round: Round,
}

struct Players {
    playing: Vec<Player>,
    room: &'static AtomicUsize,
}

impl Default for Players {
    fn default() -> Self {
        Self {
            playing: Vec::new(),
            room: &ROOM,
        }
    }
}

impl Players {
    fn place(&mut self, composition: &Arc<Composition>, now: Instant) -> usize {
        let is_playing = |player: &Player| player.composition.as_ptr() == Arc::as_ptr(composition);
        self.playing.iter().position(is_playing).unwrap_or_else(|| {
            self.playing.push(Player {
                composition: Arc::downgrade(composition),
                used: now,
                drawn: None,
                renderer: None,
                round: Round {
                    size: (0, 0),
                    frames: Vec::new(),
                    room: self.room,
                },
            });
            self.playing.len() - 1
        })
    }

    fn render(
        &mut self,
        composition: &Arc<Composition>,
        index: usize,
        size: Size,
        out: &mut [u8],
        now: Instant,
    ) -> Option<()> {
        self.rest(now);
        let place = self.place(composition, now);
        let holds = |player: &&Player| player.renderer.is_some();
        let has_room = self.playing.iter().filter(holds).count() < PLAYERS;
        let player = &mut self.playing[place];
        player.used = now;
        player.round.fit(size, composition.frame_count() as usize);
        if player.round.show(index, out) {
            return Some(());
        }
        let kept = player.renderer.take();
        let keeps = kept.is_some() || has_room && player.drawn.is_some();
        player.drawn = Some(now);
        let mut renderer =
            kept.unwrap_or_else(|| CPURenderer::from_shared(Arc::clone(composition)));
        draw(&mut renderer, index, size, out)?;
        player.renderer = keeps.then_some(renderer);
        player.round.keep(index, out);
        Some(())
    }

    fn rest(&mut self, now: Instant) -> bool {
        let is_recent = |time: Instant| now.saturating_duration_since(time) < STICKER_REST;
        for player in &mut self.playing {
            if !player.drawn.is_some_and(is_recent) {
                player.renderer = None;
            }
        }
        self.playing
            .retain(|player| is_recent(player.used) && player.composition.strong_count() > 0);
        !self.playing.is_empty()
    }
}

fn draw(renderer: &mut CPURenderer, index: usize, size: Size, out: &mut [u8]) -> Option<()> {
    let mut draw = |pixels: &mut [u32]| {
        let options = Default::default();
        renderer
            .render(index as f32, pixels, size.width, size.height, options)
            .ok()
    };
    if cfg!(target_endian = "little")
        && let Ok(pixels) = bytemuck::try_cast_slice_mut(out)
    {
        return draw(pixels).map(|_| ());
    }
    let mut words = vec![0; size.bytes / 4];
    draw(&mut words)?;
    for (pixel, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *pixel = word.to_le_bytes();
    }
    Some(())
}

thread_local! {
    static THREAD: RefCell<Players> = RefCell::default();
}

pub(super) fn render(
    composition: &Arc<Composition>,
    index: usize,
    size: Size,
    out: &mut [u8],
) -> Option<()> {
    THREAD.with_borrow_mut(|players| players.render(composition, index, size, out, Instant::now()))
}

pub fn loom_media_rest() -> bool {
    THREAD.with_borrow_mut(|players| players.rest(Instant::now()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Media, Source};

    fn sticker() -> (Arc<Composition>, Size) {
        let media = Media::open(include_bytes!("../fixtures/plane.tgs")).unwrap();
        let Source::Sticker(composition) = media.source else {
            unreachable!()
        };
        (composition, media.size)
    }

    #[test]
    fn a_kept_renderer_draws_the_same_pixels_in_any_order() {
        let (composition, size) = sticker();
        let count = composition.frame_count() as usize;
        let (mut expected, mut out) = (vec![0; size.bytes], vec![255; size.bytes]);
        let (mut players, now) = (Players::default(), Instant::now());
        let mut seed = 7_usize;
        for step in 0..3 * count {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let index = if step < count {
                step
            } else {
                (seed >> 16) % count
            };
            Players::default()
                .render(&composition, index, size, &mut expected, now)
                .unwrap();
            players
                .render(&composition, index, size, &mut out, now)
                .unwrap();
            assert!(expected == out, "frame {index}");
        }
        assert!(players.playing[0].renderer.is_some());
    }

    fn small(edge: u32) -> (Arc<Composition>, Size, Vec<Vec<u8>>) {
        let (composition, size) = (sticker().0, Size::new(edge, edge).unwrap());
        let mut renderer = CPURenderer::from_shared(Arc::clone(&composition));
        let count = composition.frame_count() as usize;
        let frames = (0..count).map(|index| {
            let mut out = vec![0; size.bytes];
            draw(&mut renderer, index, size, &mut out).unwrap();
            out
        });
        let frames = frames.collect();
        drop(renderer);
        (composition, size, frames)
    }

    fn players(room: usize) -> Players {
        Players {
            playing: Vec::new(),
            room: Box::leak(Box::new(AtomicUsize::new(room))),
        }
    }

    fn kept(player: &Player) -> usize {
        let is_kept = |shown: &&Shown| matches!(shown, Shown::Again(_));
        player.round.frames.iter().filter(is_kept).count()
    }

    #[test]
    fn a_sticker_is_not_drawn_again_from_its_third_round_on() {
        let (composition, size, frames) = small(90);
        let mut players = players(MOST_KEPT);
        let start = Instant::now();
        let mut out = vec![255; size.bytes];
        for round in 0..4 {
            for (index, expected) in frames.iter().enumerate() {
                let now = start + STICKER_REST * round + STICKER_REST / 1000 * index as u32;
                players
                    .render(&composition, index, size, &mut out, now)
                    .unwrap();
                assert!(out == *expected, "frame {index} of round {round}");
            }
            let player = &players.playing[0];
            let count = if round == 0 { 0 } else { frames.len() };
            assert_eq!(kept(player), count, "round {round}");
            assert_eq!(player.renderer.is_some(), round < 2, "round {round}");
        }
        assert_eq!(Arc::strong_count(&composition), 1);
        assert!(!players.rest(start + STICKER_REST * 6));
        assert_eq!(players.room.load(Relaxed), MOST_KEPT);
    }

    #[test]
    fn kept_frames_stay_within_the_room_and_give_it_back() {
        let (composition, size, frames) = small(90);
        let room = size.bytes * 3 / 2;
        let mut players = players(room);
        let now = Instant::now();
        let mut out = vec![255; size.bytes];
        let mut play = |players: &mut Players, size: Size| {
            let out = &mut out[..size.bytes];
            for (index, expected) in frames.iter().enumerate().chain(frames.iter().enumerate()) {
                players.render(&composition, index, size, out, now).unwrap();
                assert!(out.len() < expected.len() || out == expected);
            }
        };
        play(&mut players, size);
        play(&mut players, size);
        let used: usize = players.playing[0]
            .round
            .frames
            .iter()
            .map(|shown| match shown {
                Shown::Again(frame) => frame.bytes(),
                _ => 0,
            })
            .sum();
        assert!((1..frames.len()).contains(&kept(&players.playing[0])));
        assert_eq!(players.room.load(Relaxed), room - used);
        let tiny = Size::new(9, 9).unwrap();
        play(&mut players, tiny);
        assert_eq!(kept(&players.playing[0]), frames.len());
        play(&mut players, size);
        assert!(!players.rest(now + STICKER_REST));
        assert_eq!(players.room.load(Relaxed), room);
    }

    #[test]
    fn a_long_animation_keeps_no_frames() {
        for (count, slots) in [(MAX_FRAMES, MAX_FRAMES), (MAX_FRAMES + 1, 0)] {
            let json =
                format!(r#"{{"v":"5.5","fr":60,"ip":0,"op":{count},"w":8,"h":8,"layers":[]}}"#);
            let media = Media::open(json.as_bytes()).unwrap();
            let Source::Sticker(composition) = &media.source else {
                unreachable!()
            };
            let mut players = players(MOST_KEPT);
            let mut out = vec![0; media.size.bytes];
            for _ in 0..3 {
                players
                    .render(composition, 7, media.size, &mut out, Instant::now())
                    .unwrap();
            }
            assert_eq!(players.playing[0].round.frames.len(), slots);
            assert_eq!(kept(&players.playing[0]), slots.min(1));
        }
    }

    #[test]
    fn a_kept_renderer_draws_the_same_pixels_when_the_size_changes() {
        let (composition, full) = sticker();
        let count = composition.frame_count() as usize;
        let (mut expected, mut out) = (vec![0; full.bytes], vec![255; full.bytes]);
        let (mut players, now) = (Players::default(), Instant::now());
        let mut seed = 11_usize;
        for _ in 0..200 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let (index, edge) = ((seed >> 16) % count, (seed >> 24) as u32 % full.width + 1);
            let size = Size::new(edge, edge).unwrap();
            let (expected, out) = (&mut expected[..size.bytes], &mut out[..size.bytes]);
            Players::default()
                .render(&composition, index, size, expected, now)
                .unwrap();
            players.render(&composition, index, size, out, now).unwrap();
            assert!(expected == out, "frame {index} at {edge}");
        }
    }

    #[test]
    fn a_frame_matches_at_every_byte_alignment() {
        let (composition, size) = sticker();
        let mut players = Players::default();
        let now = Instant::now();
        let mut storage = vec![0u32; size.bytes / 4 + 2];
        let bytes: &mut [u8] = bytemuck::cast_slice_mut(&mut storage);
        let mut expected = vec![0; size.bytes];
        let index = composition.frame_count() as usize / 2;
        players
            .render(&composition, index, size, &mut expected, now)
            .unwrap();
        for offset in 4..8 {
            bytes.fill(0xa5);
            let (before, frame) = bytes.split_at_mut(offset);
            let (frame, after) = frame.split_at_mut(size.bytes);
            players
                .render(&composition, index, size, frame, now)
                .unwrap();
            assert!(frame == expected, "offset {offset}");
            assert!(before.iter().chain(after.iter()).all(|&b| b == 0xa5));
        }
    }

    #[test]
    fn a_renderer_is_kept_from_the_second_picture_until_the_sticker_rests() {
        let (composition, size) = sticker();
        let mut out = vec![0; size.bytes];
        let (mut players, start) = (Players::default(), Instant::now());
        for held in [1, 2, 2] {
            players
                .render(&composition, 0, size, &mut out, start)
                .unwrap();
            assert_eq!(Arc::strong_count(&composition), held);
        }
        assert!(players.rest(start + STICKER_REST / 2));
        assert_eq!(Arc::strong_count(&composition), 2);
        assert!(!players.rest(start + STICKER_REST));
        assert_eq!(Arc::strong_count(&composition), 1);
    }

    #[test]
    fn a_crowd_of_stickers_keeps_a_bounded_number_of_renderers() {
        let crowd: Vec<_> = (0..2 * PLAYERS).map(|_| sticker()).collect();
        let (mut players, start) = (Players::default(), Instant::now());
        let mut kept = |shown: std::ops::Range<usize>, now| {
            for index in 0..3 {
                for (composition, size) in &crowd[shown.clone()] {
                    let mut out = vec![0; size.bytes];
                    players
                        .render(composition, index, *size, &mut out, now)
                        .unwrap();
                }
            }
            let held =
                |(composition, _): &(Arc<Composition>, _)| Arc::strong_count(composition) == 2;
            (0..crowd.len())
                .filter(|&at| held(&crowd[at]))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            kept(0..2 * PLAYERS, start),
            (0..PLAYERS).collect::<Vec<_>>()
        );
        let later = PLAYERS..2 * PLAYERS;
        assert_eq!(
            kept(later.clone(), start + STICKER_REST),
            later.collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_dropped_sticker_is_evicted_before_it_rests() {
        let (composition, size) = sticker();
        let mut players = players(MOST_KEPT);
        let start = Instant::now();
        let mut out = vec![0; size.bytes];
        players
            .render(&composition, 0, size, &mut out, start)
            .unwrap();
        assert_eq!(Arc::strong_count(&composition), 1);
        drop(composition);
        assert!(!players.rest(start));
        assert!(players.playing.is_empty());
    }

    #[test]
    fn a_dropped_cached_sticker_is_evicted_when_its_renderer_rests() {
        let (composition, size, frames) = small(90);
        let mut players = players(MOST_KEPT);
        let start = Instant::now();
        let mut out = vec![0; size.bytes];
        for round in 0..2 {
            for index in 0..frames.len() {
                players
                    .render(&composition, index, size, &mut out, start)
                    .unwrap();
            }
            if round == 1 {
                assert!(players.room.load(Relaxed) < MOST_KEPT);
                assert!(players.playing[0].renderer.is_some());
            }
        }
        players
            .render(&composition, 0, size, &mut out, start + STICKER_REST / 2)
            .unwrap();
        assert_eq!(Arc::strong_count(&composition), 2);
        drop(composition);
        assert!(players.rest(start + STICKER_REST / 2));
        assert!(!players.rest(start + STICKER_REST));
        assert!(players.playing.is_empty());
        assert_eq!(players.room.load(Relaxed), MOST_KEPT);
    }
}
