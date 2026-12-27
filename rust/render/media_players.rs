use super::{loom_image_duration, loom_image_frame_count, loom_image_frame_starts, loom_image_state};
use loom_render::motion::{MediaClock, MediaSource, MediaTimeline};
use loom_render::page_images::PageImages;
use std::collections::{HashMap, HashSet};

struct AnimatedImage {
    slot: usize,
    handle: u32,
    stamp: u32,
}

#[derive(Default)]
struct Player {
    image: u32,
    frame: usize,
    stamp: u32,
    clock: MediaClock,
    turn: u64,
}

#[derive(Default)]
pub struct MediaPlayers {
    session: u64,
    players: HashMap<u64, Player>,
    animated: Vec<AnimatedImage>,
    timelines: HashMap<u32, MediaTimeline>,
    turn: u64,
    now: f64,
    is_active: bool,
    moves: bool,
    generation: u64,
}

impl MediaPlayers {
    pub fn prepare(&mut self, session: u64, images: &PageImages) {
        if self.session != session {
            self.players.clear();
            self.timelines.clear();
            self.session = session;
        }
        self.animated.clear();
        for (slot, pictures) in images.placed_pictures().enumerate() {
            let mut previous = 0;
            for picture in pictures {
                let handle = picture.handle;
                if handle != previous && super::read(handle, |m| m.frames > 1 && m.duration > 0.) {
                    self.animated.push(AnimatedImage { slot, handle, stamp: 0 });
                }
                previous = handle;
            }
        }
    }

    pub fn begin(&mut self, now: f64, is_active: bool, elements: impl Iterator<Item = u64>) {
        if !self.players.is_empty() {
            let mut elements = elements;
            let mut live = None;
            let (turn, last) = (self.turn, self.now);
            self.players.retain(|element, player| {
                if player.turn == turn {
                    return true;
                }
                player.clock.leave_sight(last);
                live.get_or_insert_with(|| elements.by_ref().collect::<HashSet<_>>()).contains(element)
            });
            let players = &self.players;
            self.timelines.retain(|image, _| players.values().any(|player| player.image == *image));
        }
        self.turn += 1;
        (self.now, self.is_active, self.moves) = (now, is_active, false);
    }

    pub fn time(&mut self, element: u64, name: &str, image: u32) -> f64 {
        let frames = loom_image_frame_count(image) as usize;
        let source = MediaSource::read(name).filter(MediaSource::controls_playback)
            .or_else(|| MediaSource::read("media:loop").filter(|_| frames > 1));
        let Some(source) = source.filter(|_| loom_image_state(image) == 1) else { return 0. };
        let duration = loom_image_duration(image);
        let timeline = self.timelines.entry(image).or_default();
        if timeline.starts.len() != frames || timeline.duration != duration {
            let mut starts = vec![0.; frames];
            loom_image_frame_starts(image, starts.as_mut_slice().into());
            *timeline = MediaTimeline { starts, duration };
        }
        let player = self.players.entry(element).or_default();
        let shown = player.clock.show(&source, timeline, self.now, self.is_active);
        let stamp = super::read(image, |m| m.stamp);
        if (player.image, player.frame, player.stamp) != (image, shown.frame, stamp) {
            (player.image, player.frame, player.stamp) = (image, shown.frame, stamp);
            self.generation = self.generation.wrapping_add(1);
        }
        player.turn = self.turn;
        self.moves |= shown.moves;
        timeline.time(shown.frame)
    }

    pub fn advance_images(&mut self, images: &mut PageImages) {
        for image in &mut self.animated {
            if !images.set_picture_time(image.slot, image.handle, self.now) {
                continue;
            }
            self.moves = true;
            let (stamp, needs_frame) = super::read(image.handle, |m| {
                (m.stamp, m.needs(super::playback_tick(self.now, m.duration)))
            });
            if image.stamp != stamp || needs_frame {
                image.stamp = stamp;
                self.generation = self.generation.wrapping_add(1);
            }
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn moves(&self) -> bool {
        self.moves
    }

    pub fn waits(&self, is_active: bool) -> bool {
        !self.moves && (self.players.is_empty() || self.is_active == is_active)
            && self.players.values().all(|p| p.turn != self.turn || p.stamp == super::read(p.image, |m| m.stamp))
    }
}
