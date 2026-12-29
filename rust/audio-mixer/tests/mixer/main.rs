#![forbid(unsafe_code)]

mod decks;
mod fades;
mod heads;
mod mixing;
mod plan;
mod resampling;
mod room;

use loom_audio_mixer::{Clip, Control, Graph, Kind, Player, RAMP_FRAMES, Renderer};
use std::f64::consts::PI;
use std::sync::Arc;

const EIGHTH: f32 = f32::from_bits(0x3f49_0fda);

struct Scene {
    control: Control,
    renderer: Renderer,
    graph: Graph,
}

impl Scene {
    fn new() -> Self {
        let (mut control, renderer) = Control::new();
        let graph = control.add_graph();
        control.attach(graph);
        Self {
            control,
            renderer,
            graph,
        }
    }

    fn player(&mut self, kind: Kind) -> Player {
        self.control.add_player(self.graph, kind).unwrap()
    }

    fn start(&mut self, player: Player, clip: &Arc<Clip>, loops: bool) {
        self.control.load(player, clip, loops, 0.0);
        self.control.play(player);
    }

    fn playing(&mut self, kind: Kind, clip: &Arc<Clip>, loops: bool) -> Player {
        let player = self.player(kind);
        self.start(player, clip, loops);
        player
    }

    fn render(&mut self, frames: usize) -> Vec<[f32; 2]> {
        let mut output = vec![f32::NAN; frames * 2];
        self.renderer.render(&mut output);
        output.as_chunks().0.to_vec()
    }

    fn render_in(&mut self, frames: usize, size: usize) -> Vec<[f32; 2]> {
        let mut heard = Vec::new();
        while heard.len() < frames {
            heard.extend(self.render(size.min(frames - heard.len())));
        }
        heard
    }
}

#[derive(Clone, Copy)]
struct Ramp {
    now: f32,
    step: f32,
    goal: f32,
    left: usize,
}

impl Ramp {
    fn new(now: f32) -> Self {
        Self {
            now,
            step: 0.0,
            goal: now,
            left: 0,
        }
    }

    fn aim(&mut self, goal: f32) {
        if goal != self.goal {
            let step = (goal - self.now) / RAMP_FRAMES as f32;
            (self.goal, self.step, self.left) = (goal, step, RAMP_FRAMES);
        }
    }

    fn next(&mut self) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            self.now = if self.left == 0 {
                self.goal
            } else {
                self.now + self.step
            };
        }
        self.now
    }
}

struct Noise(u64);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 40) as f32 / (1u64 << 23) as f32 - 1.0) * 0.4
    }

    fn pick(&mut self, count: usize) -> usize {
        ((self.next() / 0.8 + 0.5) * count as f32) as usize % count
    }

    fn clip(seed: u64, frames: usize, channels: usize, rate: u32) -> Arc<Clip> {
        let mut noise = Self(seed);
        let samples = (0..frames * channels).map(|_| noise.next()).collect();
        Arc::new(Clip::new(samples, channels, rate).unwrap())
    }
}

fn tone(hertz: f64, rate: u32, frames: usize) -> Arc<Clip> {
    let turn = 2.0 * PI * hertz / f64::from(rate);
    let samples = (0..frames).map(|index| (0.5 * (turn * index as f64).sin()) as f32);
    Arc::new(Clip::new(samples.collect(), 1, rate).unwrap())
}

fn level(value: f32, frames: usize) -> Arc<Clip> {
    Arc::new(Clip::new(vec![value; frames], 1, 48_000).unwrap())
}

fn side(heard: &[[f32; 2]], side: usize) -> Vec<f32> {
    heard.iter().map(|frame| frame[side]).collect()
}

fn peak(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |peak, value| peak.max(value.abs()))
}

fn loudest(heard: &[[f32; 2]]) -> f32 {
    peak(heard.as_flattened())
}

fn power(sound: &[f32]) -> f32 {
    let sum: f32 = sound.iter().map(|value| value * value).sum();
    (sum / sound.len() as f32).sqrt()
}

fn steepest(sound: &[f32]) -> f32 {
    let steps = sound.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    steps.fold(0.0, f32::max)
}

fn assert_close(heard: &[[f32; 2]], wanted: &[[f32; 2]], accuracy: f32) {
    assert_eq!(heard.len(), wanted.len());
    let pairs = heard.as_flattened().iter().zip(wanted.as_flattened());
    for (index, (heard, wanted)) in pairs.enumerate() {
        let gap = (heard - wanted).abs();
        assert!(gap <= accuracy, "{heard} is not {wanted} at {index}");
    }
}
