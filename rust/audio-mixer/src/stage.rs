use crate::bearing::Bearing;
use crate::block::{Block, Gains};
use crate::clip::Clip;
use crate::command::{Command, Returned};
use crate::math::{PI, cross, difference, dot, least, length, most};
use crate::ramp::Ramp;
use crate::reader::Place;
use crate::resampler::Pace;
use crate::sound::{Aim, Slot, Sound, Voices};
use crate::{Kind, Listener};
use std::sync::Arc;

#[derive(Debug)]
struct Graph {
    lists: [Option<(u32, u32)>; 2],
    master: Ramp,
    effects: Ramp,
    music: Ramp,
    maximum: f32,
    rolloff: f32,
    listener: Listener,
    turn: u64,
}

#[derive(Debug)]
struct Player {
    kind: Kind,
    next: Option<u32>,
    current: Option<u32>,
    endings: Option<(u32, u32)>,
    rest: Option<Place>,
    pace: Option<Pace>,
    is_playing: bool,
    is_binaural: bool,
    level: f32,
    pan: f32,
    position: [f32; 3],
    aim: Aim,
    turn: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Room {
    pub(crate) graphs: usize,
    pub(crate) attached: usize,
    pub(crate) players: usize,
    pub(crate) sounds: usize,
}

impl Room {
    pub(crate) fn holds(self, wanted: Self) -> bool {
        wanted.graphs <= self.graphs
            && wanted.attached <= self.attached
            && wanted.players <= self.players
            && wanted.sounds <= self.sounds
    }

    pub(crate) fn grown(self, wanted: Self) -> Self {
        let grown = |now: usize, wanted: usize| now.max(wanted.next_power_of_two());
        Self {
            graphs: grown(self.graphs, wanted.graphs),
            attached: grown(self.attached, wanted.attached),
            players: grown(self.players, wanted.players),
            sounds: grown(self.sounds, wanted.sounds),
        }
    }
}

#[derive(Debug)]
pub(crate) struct Stage {
    graphs: Vec<Graph>,
    attached: Vec<u32>,
    players: Vec<Player>,
    slots: Vec<Slot>,
    free: Option<u32>,
    returned: Vec<Returned>,
}

#[derive(Debug, Default)]
pub(crate) struct Blocks {
    mixed: Block,
    effects: Block,
    music: Block,
    voices: Voices,
}

const STEADY: Aim = Aim {
    gains: [1.0; 2],
    bearing: None,
};

impl Graph {
    fn new() -> Self {
        Self {
            lists: [None; 2],
            master: Ramp::new(1.0),
            effects: Ramp::new(1.0),
            music: Ramp::new(1.0),
            maximum: 60.0,
            rolloff: 1.0,
            listener: Listener::default(),
            turn: 1,
        }
    }

    fn falloff(&self, distance: f32) -> f32 {
        let reach = least(most(distance, 1.0), most(1.0, self.maximum));
        1.0 + self.rolloff * (reach - 1.0)
    }

    fn aim(&self, player: &Player) -> Aim {
        match player.kind {
            Kind::Music => STEADY,
            Kind::Stereo => Aim {
                gains: balance(player.pan),
                bearing: None,
            },
            Kind::Spatial => {
                let offset = difference(player.position, self.listener.position);
                if !player.is_binaural {
                    return Aim {
                        gains: self.panned(offset),
                        bearing: None,
                    };
                }
                let mut bearing = Bearing::new(offset, &self.listener);
                let gain = equal_power(0.0)[0] / self.falloff(bearing.distance);
                bearing.gain = if gain.is_finite() { gain } else { 0.0 };
                Aim {
                    gains: [0.0; 2],
                    bearing: Some(bearing),
                }
            }
        }
    }

    fn panned(&self, offset: [f32; 3]) -> [f32; 2] {
        let distance = length(offset);
        if distance.is_nan() || distance <= 1e-4 {
            return equal_power(0.0);
        }
        let right = cross(self.listener.forward, self.listener.up);
        let size = length(right);
        let side = if size > 1e-6 {
            dot(offset, right) / (distance * size)
        } else {
            0.0
        };
        let falloff = self.falloff(distance);
        equal_power(side).map(|gain| gain / falloff)
    }
}

fn balance(pan: f32) -> [f32; 2] {
    [least(1.0, 1.0 - pan), least(1.0, 1.0 + pan)]
}

fn equal_power(side: f32) -> [f32; 2] {
    let angle = (least(1.0, most(-1.0, side)) + 1.0) * PI / 4.0;
    [angle.cos(), angle.sin()]
}

fn put<T>(list: &mut Vec<T>, index: u32, value: T) {
    match list.get_mut(index as usize) {
        Some(place) => *place = value,
        None => list.push(value),
    }
}

fn link(slots: &mut [Slot], list: &mut Option<(u32, u32)>, slot: u32) {
    let first = match *list {
        Some((first, last)) => {
            slots[last as usize].next = Some(slot);
            first
        }
        None => slot,
    };
    *list = Some((first, slot));
}

impl Player {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            next: None,
            current: None,
            endings: None,
            rest: None,
            pace: None,
            is_playing: false,
            is_binaural: false,
            level: 1.0,
            pan: 0.0,
            position: [0.0; 3],
            aim: STEADY,
            turn: 0,
        }
    }
}

fn touched<T>(count: usize, value: impl FnMut() -> T) -> Vec<T> {
    let mut list = Vec::new();
    list.resize_with(count, value);
    list.clear();
    list
}

impl Stage {
    pub(crate) fn with_room(room: Room) -> Self {
        Self {
            graphs: touched(room.graphs, Graph::new),
            attached: touched(room.attached, u32::default),
            players: touched(room.players, || Player::new(Kind::Stereo)),
            slots: touched(room.sounds, Slot::default),
            free: None,
            returned: Vec::with_capacity(room.sounds),
        }
    }

    pub(crate) fn adopt(&mut self, old: &mut Self) {
        self.graphs.append(&mut old.graphs);
        self.attached.append(&mut old.attached);
        self.players.append(&mut old.players);
        self.slots.append(&mut old.slots);
        self.returned.append(&mut old.returned);
        self.free = old.free.take();
    }

    pub(crate) fn returned(&mut self) -> &mut Vec<Returned> {
        &mut self.returned
    }

    fn graph(&mut self, index: u32) -> &mut Graph {
        &mut self.graphs[index as usize]
    }

    fn player(&mut self, index: u32) -> &mut Player {
        &mut self.players[index as usize]
    }

    fn sound(&mut self, slot: u32) -> Option<&mut Sound> {
        self.slots[slot as usize].sound.as_mut()
    }

    pub(crate) fn apply(&mut self, command: Command) {
        match command {
            Command::AddGraph(graph) => put(&mut self.graphs, graph, Graph::new()),
            Command::Attach(graph) => self.attached.push(graph),
            Command::Detach(graph) => self.detach(graph),
            Command::AddPlayer {
                graph,
                player,
                kind,
            } => self.add_player(graph, player, kind),
            Command::Volumes(graph, volumes) => {
                let graph = self.graph(graph);
                graph.master.move_to(volumes.master);
                graph.effects.move_to(volumes.effects);
                graph.music.move_to(volumes.music);
            }
            Command::Distance {
                graph,
                maximum,
                rolloff,
            } => {
                let graph = self.graph(graph);
                (graph.maximum, graph.rolloff) = (maximum, rolloff);
                graph.turn += 1;
            }
            Command::Listener(graph, listener) => {
                let graph = self.graph(graph);
                graph.listener = listener;
                graph.turn += 1;
            }
            Command::Load {
                player,
                clip,
                place,
                pace,
                rises,
            } => {
                let state = self.player(player);
                (state.rest, state.pace) = (None, Some(pace));
                let mono = state.kind == Kind::Spatial;
                self.leave(player, false);
                let rises = rises && self.player(player).endings.is_some();
                self.replace(player, Some(Sound::new(clip, place, pace, mono, rises)));
            }
            Command::Play(player) => self.player(player).is_playing = true,
            Command::Resume(player, clip) => self.resume(player, clip),
            Command::Pause(player) => self.leave(player, true),
            Command::Stop(player) => {
                self.player(player).rest = None;
                self.leave(player, false);
                self.replace(player, None);
            }
            Command::Volume(player, level) => self.player(player).level = level,
            Command::Pan(player, pan) => {
                let player = self.player(player);
                (player.pan, player.turn) = (pan, 0);
            }
            Command::Position(player, position) => {
                let player = self.player(player);
                (player.position, player.turn) = (position, 0);
            }
            Command::Binaural(player, is_binaural) => {
                let player = self.player(player);
                (player.is_binaural, player.turn) = (is_binaural, 0);
            }
            Command::Rate(player, pace) => {
                let player = self.player(player);
                player.pace = Some(pace);
                if let Some(slot) = player.current
                    && let Some(sound) = self.sound(slot)
                {
                    sound.set_pace(pace);
                }
            }
            Command::Interrupt => self.interrupt(),
        }
    }

    fn add_player(&mut self, graph: u32, index: u32, kind: Kind) {
        put(&mut self.players, index, Player::new(kind));
        let bucket = usize::from(kind == Kind::Music);
        let graph = self.graph(graph);
        match graph.lists[bucket] {
            Some((first, last)) => {
                graph.lists[bucket] = Some((first, index));
                self.player(last).next = Some(index);
            }
            None => graph.lists[bucket] = Some((index, index)),
        }
    }

    fn detach(&mut self, graph: u32) {
        self.attached.retain(|attached| *attached != graph);
        let lists = std::mem::take(&mut self.graph(graph).lists);
        for list in lists {
            let mut next = list.map(|(first, _)| first);
            while let Some(index) = next {
                next = self.player(index).next.take();
                self.replace(index, None);
                self.sweep_player(index, true);
            }
        }
    }

    fn replace(&mut self, player: u32, sound: Option<Sound>) {
        let slot = sound.map(|sound| self.keep(sound));
        if let Some(old) = std::mem::replace(&mut self.player(player).current, slot) {
            self.release(player, old);
        }
    }

    fn keep(&mut self, sound: Sound) -> u32 {
        let slot = Slot {
            sound: Some(sound),
            next: None,
        };
        match self.free {
            Some(free) => {
                let place = &mut self.slots[free as usize];
                self.free = place.next.take();
                *place = slot;
                free
            }
            None => {
                self.slots.push(slot);
                self.slots.len() as u32 - 1
            }
        }
    }

    fn release(&mut self, player: u32, slot: u32) {
        let free = self.free.replace(slot);
        let place = &mut self.slots[slot as usize];
        place.next = free;
        if let Some(sound) = place.sound.take() {
            self.returned.push((player, sound.into_clip()));
        }
    }

    fn resume(&mut self, index: u32, clip: Arc<Clip>) {
        let player = self.player(index);
        player.is_playing = true;
        let mono = player.kind == Kind::Spatial;
        match player.rest.take().zip(player.pace) {
            Some((place, pace)) => {
                self.replace(index, Some(Sound::new(clip, place, pace, mono, true)));
            }
            None => self.returned.push((index, clip)),
        }
    }

    fn leave(&mut self, index: u32, pauses: bool) {
        let player = &mut self.players[index as usize];
        if std::mem::take(&mut player.is_playing)
            && let Some(slot) = player.current
            && let Some(sound) = &mut self.slots[slot as usize].sound
            && !sound.is_fresh()
        {
            if pauses {
                player.rest = Some(sound.place());
            }
            sound.end();
            player.current = None;
            link(&mut self.slots, &mut player.endings, slot);
        }
    }

    fn interrupt(&mut self) {
        for place in 0..self.attached.len() {
            let graph = self.attached[place] as usize;
            for bucket in 0..2 {
                let mut next = self.graphs[graph].lists[bucket].map(|(first, _)| first);
                while let Some(index) = next {
                    self.sweep_player(index, true);
                    let player = self.player(index);
                    next = player.next;
                    if let Some(slot) = player.current
                        && let Some(sound) = self.sound(slot)
                    {
                        sound.hush();
                    }
                }
            }
        }
    }

    pub(crate) fn sweep(&mut self, all: bool) -> bool {
        let mut has_endings = false;
        for graph in 0..self.graphs.len() {
            for bucket in 0..2 {
                let mut next = self.graphs[graph].lists[bucket].map(|(first, _)| first);
                while let Some(index) = next {
                    self.sweep_player(index, all);
                    let player = self.player(index);
                    has_endings |= player.endings.is_some();
                    next = player.next;
                }
            }
        }
        has_endings
    }

    fn sweep_player(&mut self, index: u32, all: bool) {
        let endings = self.player(index).endings.take();
        let mut kept = None;
        let mut next = endings.map(|(first, _)| first);
        while let Some(slot) = next {
            let place = &mut self.slots[slot as usize];
            next = place.next.take();
            if all || place.sound.as_ref().is_none_or(Sound::is_over) {
                self.release(index, slot);
            } else {
                link(&mut self.slots, &mut kept, slot);
            }
        }
        self.player(index).endings = kept;
    }

    pub(crate) fn mix(&mut self, blocks: &mut Blocks, output: &mut [f32]) {
        let count = output.len() / 2;
        blocks.mixed.clear(count);
        let mut is_silent = true;
        for place in 0..self.attached.len() {
            if self.mix_graph(self.attached[place] as usize, blocks, count) {
                is_silent = false;
            }
        }
        if !is_silent {
            blocks.mixed.write(output);
        }
    }

    fn mix_graph(&mut self, graph: usize, blocks: &mut Blocks, count: usize) -> bool {
        let Blocks {
            mixed,
            effects,
            music,
            voices,
        } = blocks;
        let has_effects = self.mix_players(graph, false, effects, voices, count);
        let has_music = self.mix_players(graph, true, music, voices, count);
        let graph = &mut self.graphs[graph];
        let mut gains = [&mut graph.master, &mut graph.effects, &mut graph.music];
        if !has_effects && !has_music && gains.iter().all(|gain| gain.is_finite()) {
            gains.iter_mut().for_each(|gain| gain.skip(count));
            return false;
        }
        let [master, effect, song] = gains;
        let gains = Gains {
            effects: effect,
            music: song,
            master,
        };
        mixed.blend(count, effects, music, gains);
        true
    }

    fn mix_players(
        &mut self,
        graph: usize,
        music: bool,
        block: &mut Block,
        voices: &mut Voices,
        count: usize,
    ) -> bool {
        block.clear(count);
        let mut used = false;
        let graph = &self.graphs[graph];
        let slots = &mut self.slots;
        let mut next = graph.lists[usize::from(music)].map(|(first, _)| first);
        while let Some(index) = next {
            let player = &mut self.players[index as usize];
            next = player.next;
            let mut ending = player.endings.map(|(first, _)| first);
            while let Some(slot) = ending {
                ending = slots[slot as usize].next;
                used |= voices.finish(slots, slot, count, block);
            }
            if let Some(slot) = player.current.filter(|_| player.is_playing) {
                if player.turn != graph.turn {
                    player.aim = graph.aim(player);
                    player.turn = graph.turn;
                }
                used |= voices.mix(slots, slot, count, (&player.aim, player.level), block);
            }
        }
        voices.flush(slots, block);
        used
    }
}
