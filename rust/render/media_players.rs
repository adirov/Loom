use super::{frame_pictures, named_pictures::HostPicture, loom_image_duration, loom_image_frame_count, loom_image_frame_starts, loom_image_state};
use loom_render::motion::{MediaClock, MediaEvent, MediaSource, MediaTimeline};
use loom_render::page_images::PageImages;
use std::collections::{HashMap, HashSet, VecDeque};

struct AnimatedImage {
    slot: usize,
    handle: u32,
    stamp: u32,
}

#[derive(Default)]
struct Player {
    image: u32,
    ticket: u64,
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
    timelines: HashMap<u32, (u64, MediaTimeline)>,
    events: VecDeque<(u32, MediaEvent)>,
    turn: u64,
    now: f64,
    is_active: bool,
    moves: bool,
    generation: u64,
    owner: u64,
    pub never_key: bool,
    frames: HashMap<u64, u32>,
    shown: HashSet<u64>,
    arrived: u64,
}

impl Drop for MediaPlayers {
    fn drop(&mut self) {
        if self.owner != 0 {
            frame_pictures::close(self.owner);
        }
    }
}

impl MediaPlayers {
    pub fn prepare(&mut self, session: u64, images: &PageImages) {
        if self.session != session {
            self.players.clear();
            self.timelines.clear();
            self.events.clear();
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
            let mut changed = false;
            self.players.retain(|element, player| {
                if player.turn == turn {
                    if loom_image_state(player.image) != 1
                        || super::read(player.image, |m| (m.ticket, m.stamp)) != (player.ticket, player.stamp)
                    {
                        changed = true;
                    }
                    return true;
                }
                changed = true;
                player.clock.leave_sight(last);
                live.get_or_insert_with(|| elements.by_ref().collect::<HashSet<_>>()).contains(element)
            });
            if changed {
                self.generation = self.generation.wrapping_add(1);
            }
            let players = &self.players;
            self.timelines.retain(|image, _| players.values().any(|player| player.image == *image));
        }
        self.turn += 1;
        (self.now, self.is_active, self.moves) = (now, is_active, false);
        self.arrived = frame_pictures::arrived();
        self.shown.clear();
        if self.owner != 0 {
            frame_pictures::begin(self.owner, is_active || self.never_key);
        }
    }

    pub fn frame_picture(&mut self, element: u64, instance: u32, name: &str, [width, height]: [u32; 2], emits: bool) -> HostPicture {
        if self.owner == 0 {
            self.owner = frame_pictures::owner();
            frame_pictures::begin(self.owner, self.is_active || self.never_key);
        }
        let (image, shown) = frame_pictures::show(self.owner, element, name, width, height);
        if emits {
            self.events.extend(shown.events.into_iter().map(|event| (instance, event)));
        }
        if self.frames.insert(element, image.id) != Some(image.id) {
            self.generation = self.generation.wrapping_add(1);
        }
        self.shown.insert(element);
        self.moves |= shown.moves && (emits || !shown.identical_frames);
        image
    }

    pub fn effect_picture(&mut self, number: u64, name: &str, size: [u32; 2]) -> (HostPicture, bool, bool) {
        let before = self.events.len();
        let image = self.frame_picture(number, 0, name, size, true);
        let (mut has_ended, mut has_failed) = (false, false);
        for (_, event) in self.events.drain(before..) {
            has_ended |= matches!(event, MediaEvent::Ended { .. });
            has_failed |= matches!(event, MediaEvent::Failed);
        }
        (image, has_ended, has_failed)
    }

    pub fn finish_frames(&mut self) {
        if self.owner == 0 {
            frame_pictures::age();
            return;
        }
        let shown = &self.shown;
        self.frames.retain(|element, _| shown.contains(element));
        frame_pictures::end(self.owner);
    }

    pub fn time(&mut self, element: u64, instance: u32, name: &str, image: u32, emits: bool) -> f64 {
        let frames = loom_image_frame_count(image) as usize;
        let own = MediaSource::read(name).filter(MediaSource::controls_playback);
        let is_own = own.is_some();
        let source = own.or_else(|| MediaSource::read("media:loop").filter(|_| frames > 1));
        let Some(source) = source.filter(|_| loom_image_state(image) == 1) else { return 0. };
        let (ticket, stamp) = super::read(image, |m| (m.ticket, m.stamp));
        let duration = loom_image_duration(image);
        let (known_ticket, timeline) = self.timelines.entry(image).or_default();
        if *known_ticket != ticket || timeline.starts.len() != frames || timeline.duration != duration {
            let mut starts = vec![0.; frames];
            loom_image_frame_starts(image, starts.as_mut_slice().into());
            *known_ticket = ticket;
            *timeline = MediaTimeline { starts, duration };
        }
        let player = self.players.entry(element).or_default();
        if player.image == image && player.ticket != ticket {
            player.clock = MediaClock::default();
        }
        let shown = player.clock.show(&source, timeline, self.now, self.is_active);
        if is_own && emits {
            self.events.extend(shown.events.into_iter().map(|event| (instance, event)));
        }
        if (player.image, player.ticket, player.frame, player.stamp) != (image, ticket, shown.frame, stamp) {
            (player.image, player.ticket, player.frame, player.stamp) = (image, ticket, shown.frame, stamp);
            self.generation = self.generation.wrapping_add(1);
        }
        player.turn = self.turn;
        self.moves |= shown.moves;
        timeline.time(shown.frame)
    }

    pub fn take_event(&mut self) -> Option<(u32, MediaEvent)> {
        self.events.pop_front()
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
        !self.moves
            && (self.frames.is_empty() || self.arrived == frame_pictures::arrived() && self.is_active == is_active)
            && (self.players.is_empty() || self.is_active == is_active)
            && self.players.values().all(|p| {
                p.turn != self.turn
                    || loom_image_state(p.image) == 1
                        && super::read(p.image, |m| (m.ticket, m.stamp)) == (p.ticket, p.stamp)
            })
    }
}
