use super::{loom_image_duration, loom_image_frame_count, loom_image_frame_starts, loom_image_state};
use loom_render::motion::{MediaClock, MediaSource, MediaTimeline};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct Player {
    image: u32,
    clock: MediaClock,
    turn: u64,
}

#[derive(Default)]
pub struct MediaPlayers {
    players: HashMap<u64, Player>,
    timelines: HashMap<u32, MediaTimeline>,
    turn: u64,
    now: f64,
    is_active: bool,
    moves: bool,
}

impl MediaPlayers {
    pub fn begin(&mut self, now: f64, is_active: bool, elements: impl Iterator<Item = u64>) {
        if !self.players.is_empty() {
            let elements: HashSet<_> = elements.collect();
            let (turn, last) = (self.turn, self.now);
            self.players.retain(|element, player| {
                if player.turn != turn {
                    player.clock.leave_sight(last);
                }
                player.turn == turn || elements.contains(element)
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
        (player.image, player.turn) = (image, self.turn);
        let shown = player.clock.show(&source, timeline, self.now, self.is_active);
        self.moves |= shown.moves;
        timeline.time(shown.frame)
    }

    pub fn moves(&self) -> bool {
        self.moves
    }

    pub fn waits(&self, is_active: bool) -> bool {
        !self.moves && (self.players.is_empty() || self.is_active == is_active)
    }
}
