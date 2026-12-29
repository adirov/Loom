use crate::blend;
use crate::bounds::{higher, lower};
use crate::clip::Clip;
use crate::model::Model;
use loom_terrain_particles::rig::LocalPose;
use loom_terrain_particles::rig_math::{IDENTITY_MATRIX, Mat4};

const MAX_LAYERS: usize = 4;
const LONGEST_BLEND: f32 = 10.0;
const FASTEST: f32 = 20.0;
const SHORTEST_CLIP: f32 = 1e-6;

#[derive(Clone, Copy, Debug)]
pub struct Layer {
    pub clip: usize,
    pub weight: f32,
    pub joint: Option<usize>,
    pub sync: bool,
    pub looped: bool,
    pub additive: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    From,
    Mix,
    Replace,
    Add,
}

struct Blend<'a> {
    clip: &'a Clip,
    time: f32,
    weight: f32,
    joint: Option<usize>,
    mode: Mode,
}

#[derive(Clone, Copy, Debug)]
struct ActiveLayer {
    spec: Layer,
    time: f32,
}

#[derive(Clone, Copy, Debug)]
struct Moment {
    clip: usize,
    time: f32,
    looped: bool,
}

#[derive(Debug)]
enum Origin {
    Clip(Moment),
    Snapshot(Vec<LocalPose>, Vec<f32>),
}

#[derive(Debug)]
struct Crossfade {
    origin: Origin,
    duration: f32,
    elapsed: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub clip: usize,
    pub from: f32,
    pub to: f32,
    pub looped: bool,
}

#[derive(Debug, Default)]
pub struct Scratch {
    local: Vec<LocalPose>,
    other: Vec<LocalPose>,
    offsets: Vec<LocalPose>,
    global: Vec<Mat4>,
    weights: Vec<f32>,
}

#[derive(Debug)]
pub struct Player {
    clip: Option<usize>,
    time: f32,
    looped: bool,
    speed: f32,
    playing: bool,
    crossfade: Option<Crossfade>,
    locomotion: Option<(usize, f32)>,
    layers: Vec<ActiveLayer>,
    weights: Vec<f32>,
    dirty: bool,
}

fn part(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn fit(value: f32, duration: f32, looped: bool) -> f32 {
    if duration <= SHORTEST_CLIP {
        0.0
    } else if !looped {
        higher(0.0, lower(duration, value))
    } else if (0.0..duration).contains(&value) {
        value
    } else {
        let rest = value % duration;
        if rest < 0.0 { rest + duration } else { rest }
    }
}

pub trait ClipTimes {
    fn duration(&self, clip: usize) -> Option<f32>;
    fn capture(&self, player: &mut Player) -> (Vec<LocalPose>, Vec<f32>);
}

impl ClipTimes for Model<'_> {
    fn duration(&self, clip: usize) -> Option<f32> {
        self.clips().get(clip).map(Clip::duration)
    }

    fn capture(&self, player: &mut Player) -> (Vec<LocalPose>, Vec<f32>) {
        let mut scratch = Scratch::default();
        scratch.fit(self);
        player.base_pose(self, &mut scratch);
        player.base_weights(self, &mut scratch.weights);
        (scratch.local, player.weights.clone())
    }
}

pub struct Durations(pub Vec<f32>);

impl ClipTimes for Durations {
    fn duration(&self, clip: usize) -> Option<f32> {
        self.0.get(clip).copied()
    }

    fn capture(&self, _: &mut Player) -> (Vec<LocalPose>, Vec<f32>) {
        (Vec::new(), Vec::new())
    }
}

pub struct Sample {
    pub clip: Option<usize>,
    pub time: f32,
    pub weight: f32,
    pub joint: Option<usize>,
    pub mode: Mode,
}

impl Span {
    pub fn crosses(self, time: f32, duration: f32) -> bool {
        if self.to >= self.from {
            if self.looped && self.to >= duration {
                self.to - self.from >= duration
                    || (time > self.from && time <= duration)
                    || (time >= 0. && time <= self.to % duration)
            } else {
                time > self.from && time <= self.to
            }
        } else if self.looped && self.to < 0. {
            self.from - self.to >= duration
                || (time >= 0. && time < self.from)
                || (time >= fit(self.to, duration, true) && time <= duration)
        } else {
            time >= self.to && time < self.from
        }
    }
}

impl Player {
    pub fn new(model: &Model) -> Self {
        Self::with_weights(model.layout.rest.clone())
    }

    pub fn unbound() -> Self {
        Self::with_weights(Vec::new())
    }

    fn with_weights(weights: Vec<f32>) -> Self {
        Self {
            clip: None,
            time: 0.0,
            looped: true,
            speed: 1.0,
            playing: false,
            crossfade: None,
            locomotion: None,
            layers: Vec::new(),
            weights,
            dirty: true,
        }
    }

    pub fn clip(&self) -> Option<usize> {
        self.clip
    }

    pub fn time(&self) -> f32 {
        self.time
    }

    pub fn is_looped(&self) -> bool {
        self.looped
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn is_blending(&self) -> bool {
        self.crossfade.is_some()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn is_active(&self, model: &impl ClipTimes) -> bool {
        self.playing && self.clip.is_some() && self.speed != 0.0
            || self.is_blending()
            || self.layers.iter().any(|layer| {
                let rate = self.rate(layer);
                let duration = model.duration(layer.spec.clip).unwrap_or_default();
                let moves = layer.spec.looped
                    || if rate > 0.0 {
                        layer.time < duration
                    } else {
                        layer.time > 0.0
                    };
                layer.spec.weight > 0.0
                    && !layer.spec.sync
                    && rate != 0.0
                    && duration > SHORTEST_CLIP
                    && moves
            })
    }

    fn rate(&self, layer: &ActiveLayer) -> f32 {
        if layer.spec.additive { 1.0 } else { self.speed }
    }

    pub fn play(
        &mut self,
        model: &impl ClipTimes,
        clip: usize,
        looped: bool,
        blend: f32,
        speed: Option<f32>,
        start: Option<f32>,
    ) {
        let Some(next) = model.duration(clip) else {
            return;
        };
        let blend = if blend.is_finite() {
            blend.clamp(0.0, LONGEST_BLEND)
        } else {
            0.0
        };
        self.crossfade = self.clip.filter(|_| blend > 1e-4).map(|current| Crossfade {
            origin: if self.is_blending() {
                let (local, weights) = model.capture(self);
                Origin::Snapshot(local, weights)
            } else {
                Origin::Clip(Moment {
                    clip: current,
                    time: self.time,
                    looped: self.looped,
                })
            },
            duration: blend,
            elapsed: 0.0,
        });
        if let Some(speed) = speed.filter(|speed| speed.is_finite()) {
            self.speed = speed.clamp(-FASTEST, FASTEST);
        }
        self.clip = Some(clip);
        self.looped = looped;
        self.time = start
            .filter(|start| start.is_finite())
            .map_or(0.0, |start| fit(start, next, looped));
        self.playing = true;
        self.dirty = true;
    }

    pub fn stop(&mut self) {
        self.playing = false;
        self.crossfade = None;
    }

    pub fn set_speed(&mut self, speed: f32) {
        if speed.is_finite() {
            self.speed = speed.clamp(-FASTEST, FASTEST);
        }
    }

    pub fn set_time(&mut self, model: &impl ClipTimes, time: f32) {
        if !time.is_finite() {
            return;
        }
        self.time = match self.clip {
            Some(clip) => fit(time, model.duration(clip).unwrap_or_default(), self.looped),
            None => higher(0.0, time),
        };
        self.dirty = true;
    }

    pub fn set_locomotion(&mut self, model: &impl ClipTimes, clip: Option<usize>, weight: f32) {
        let next = clip
            .filter(|&clip| model.duration(clip).is_some())
            .map(|clip| (clip, part(weight)));
        let same = match (self.locomotion, next) {
            (Some((a, x)), Some((b, y))) => a == b && (x - y).abs() <= 1e-5,
            (a, b) => a == b,
        };
        if !same {
            self.locomotion = next;
            self.dirty = true;
        }
    }

    pub fn set_layers(&mut self, model: &impl ClipTimes, layers: &[Layer]) {
        let mut next: Vec<ActiveLayer> = Vec::with_capacity(layers.len().min(MAX_LAYERS));
        for spec in layers
            .iter()
            .filter(|spec| model.duration(spec.clip).is_some())
            .take(MAX_LAYERS)
        {
            let same = self
                .layers
                .iter()
                .find(|layer| layer.spec.clip == spec.clip);
            next.push(ActiveLayer {
                spec: Layer {
                    weight: part(spec.weight),
                    ..*spec
                },
                time: same.map_or(0.0, |layer| layer.time),
            });
        }
        let key = |layer: &ActiveLayer| {
            let spec = layer.spec;
            (spec.clip, spec.joint, spec.sync, spec.looped, spec.additive)
        };
        if next.iter().map(key).eq(self.layers.iter().map(key)) {
            for (layer, next) in self.layers.iter_mut().zip(next) {
                self.dirty |= layer.spec.weight != next.spec.weight;
                layer.spec.weight = next.spec.weight;
            }
        } else {
            self.layers = next;
            self.dirty = true;
        }
    }

    pub fn advance(&mut self, model: &impl ClipTimes, dt: f32) -> Option<Span> {
        if !(dt > 0.0 && dt.is_finite()) {
            return None;
        }
        let speed = self.speed;
        let duration = |clip: usize| model.duration(clip).unwrap_or_default();
        for layer in self
            .layers
            .iter_mut()
            .filter(|layer| !layer.spec.sync && layer.spec.weight > 0.0)
        {
            let rate = if layer.spec.additive { 1.0 } else { speed };
            let next = fit(
                layer.time + dt * rate,
                duration(layer.spec.clip),
                layer.spec.looped,
            );
            self.dirty |= next != layer.time;
            layer.time = next;
        }
        if let Some(fade) = &mut self.crossfade {
            fade.elapsed += dt;
            if let Origin::Clip(from) = &mut fade.origin {
                from.time = fit(from.time + dt * speed, duration(from.clip), from.looped);
            }
            if fade.elapsed >= fade.duration {
                self.crossfade = None;
            }
            self.dirty = true;
        }
        let clip = self.clip.filter(|_| self.playing)?;
        let step = dt * speed;
        if step == 0.0 {
            return None;
        }
        self.dirty = true;
        let end = duration(clip);
        if end <= SHORTEST_CLIP {
            self.time = 0.0;
            self.playing = self.looped;
            return None;
        }
        let from = self.time;
        let mut to = from + step;
        if self.looped {
            self.time = fit(to, end, true);
        } else {
            to = if step > 0.0 {
                lower(end, to)
            } else {
                higher(0.0, to)
            };
            self.playing = if step > 0.0 { to < end } else { to > 0.0 };
            self.time = to;
        }
        Some(Span {
            clip,
            from,
            to,
            looped: self.looped,
        })
    }

    pub fn weights(&self, model: &Model, submesh: usize) -> &[f32] {
        match model.layout.starts.get(submesh..) {
            Some([start, end, ..]) => &self.weights[*start..*end],
            _ => &[],
        }
    }

    pub fn pose<'a>(&mut self, model: &Model, scratch: &'a mut Scratch) -> &'a [LocalPose] {
        scratch.fit(model);
        self.pose_weights(model, scratch);
        self.base_pose(model, scratch);
        for blend in self.blends(model) {
            blend.apply(model, scratch);
        }
        self.dirty = false;
        &scratch.local
    }

    pub fn evaluate(&mut self, model: &Model, scratch: &mut Scratch, skin: &mut [Mat4]) {
        self.pose(model, scratch);
        model.compose(&scratch.local, &mut scratch.global);
        model.skin(&scratch.global, skin);
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn layer_specs(&self) -> impl ExactSizeIterator<Item = Layer> + '_ {
        self.layers.iter().map(|layer| layer.spec)
    }

    pub fn fading_from_snapshot(&self) -> bool {
        matches!(self.fade(), Some((Origin::Snapshot(..), _)))
    }

    pub fn origin(&self) -> Option<Sample> {
        self.fade().map(|(origin, weight)| {
            let (clip, time) = match origin {
                Origin::Clip(moment) => (Some(moment.clip), moment.time),
                Origin::Snapshot(..) => (None, 0.),
            };
            Sample {
                clip,
                time,
                weight,
                joint: None,
                mode: Mode::From,
            }
        })
    }

    fn blends<'a>(&'a self, model: &'a Model) -> impl Iterator<Item = Blend<'a>> {
        self.samples(model).map(|s| Blend {
            clip: &model.clips()[s.clip.unwrap()],
            time: s.time,
            weight: s.weight,
            joint: s.joint,
            mode: s.mode,
        })
    }

    pub fn samples<'a>(
        &'a self,
        durations: &'a impl ClipTimes,
    ) -> impl Iterator<Item = Sample> + 'a {
        let phase = self.clip.and_then(|clip| {
            let duration = durations.duration(clip)?;
            (duration > SHORTEST_CLIP).then(|| higher(0.0, lower(1.0, self.time / duration)))
        });
        let walk = self
            .locomotion
            .zip(phase)
            .map(move |((clip, weight), phase)| Sample {
                clip: Some(clip),
                time: phase * durations.duration(clip).unwrap_or_default(),
                weight,
                joint: None,
                mode: Mode::Mix,
            });
        let layers = self
            .layers
            .iter()
            .map(move |ActiveLayer { spec, time }| Sample {
                clip: Some(spec.clip),
                time: phase.filter(|_| spec.sync).map_or(*time, |p| {
                    p * durations.duration(spec.clip).unwrap_or_default()
                }),
                weight: spec.weight,
                joint: spec.joint,
                mode: if spec.additive {
                    Mode::Add
                } else {
                    Mode::Replace
                },
            });
        walk.into_iter().chain(layers).filter(|s| s.weight > 0.)
    }

    fn fade(&self) -> Option<(&Origin, f32)> {
        let fade = self.crossfade.as_ref()?;
        Some((
            &fade.origin,
            higher(0.0, lower(1.0, fade.elapsed / fade.duration)),
        ))
    }

    fn base_pose(&self, model: &Model, scratch: &mut Scratch) {
        let bind = model.bind();
        scratch.sample(bind, self.clip.map(|i| &model.clips()[i]), self.time);
        let Some((origin, share)) = self.fade() else {
            return;
        };
        let from = match origin {
            Origin::Clip(moment) => {
                let clip = &model.clips()[moment.clip];
                if !clip.covers_all(bind.len()) {
                    scratch.other.copy_from_slice(bind);
                }
                clip.sample(moment.time, &mut scratch.other);
                &scratch.other
            }
            Origin::Snapshot(pose, _) => pose,
        };
        mix_from(&mut scratch.local, from, share);
    }

    fn base_weights(&mut self, model: &Model, other: &mut [f32]) {
        let layout = &model.layout;
        let mut weights = std::mem::take(&mut self.weights);
        match self.clip {
            Some(clip) => layout.pose(&model.clips()[clip].morphs, self.time, &mut weights),
            None => weights.copy_from_slice(&layout.rest),
        }
        if let Some((origin, share)) = self.fade() {
            let from = match origin {
                Origin::Clip(moment) => {
                    layout.pose(&model.clips()[moment.clip].morphs, moment.time, other);
                    &*other
                }
                Origin::Snapshot(_, weights) => weights,
            };
            for (weight, from) in weights.iter_mut().zip(from) {
                *weight = from + (*weight - from) * share;
            }
        }
        self.weights = weights;
    }

    fn pose_weights(&mut self, model: &Model, scratch: &mut Scratch) {
        if self.weights.is_empty() {
            return;
        }
        self.base_weights(model, &mut scratch.weights);
        let mut weights = std::mem::take(&mut self.weights);
        for blend in self.blends(model) {
            blend.apply_to_weights(model, &mut weights);
        }
        self.weights = weights;
    }
}

impl Blend<'_> {
    fn apply(&self, model: &Model, scratch: &mut Scratch) {
        match self.joint {
            None => scratch.mix(
                model.bind(),
                self.clip,
                self.time,
                self.weight,
                self.mode,
                |_| true,
            ),
            Some(joint) => {
                let ranks = model.subtree(joint);
                scratch.mix(
                    model.bind(),
                    self.clip,
                    self.time,
                    self.weight,
                    self.mode,
                    |joint| ranks.contains(&model.rank(joint)),
                );
            }
        }
    }

    fn apply_to_weights(&self, model: &Model, weights: &mut [f32]) {
        let w = self.weight;
        let within = |joint: Option<usize>| match self.joint {
            None => true,
            Some(root) => {
                joint.is_some_and(|joint| model.subtree(root).contains(&model.rank(joint)))
            }
        };
        let layout = &model.layout;
        for track in self
            .clip
            .morphs
            .iter()
            .filter(|track| within(layout.joint(track)))
        {
            let weights = &mut weights[layout.starts[track.submesh]..];
            for ((weight, value), first) in weights
                .iter_mut()
                .zip(track.at(self.time))
                .zip(track.key(0))
            {
                *weight = match self.mode {
                    Mode::Add => *weight + (value - first) * w,
                    _ if w >= 1.0 => value,
                    _ => *weight + (value - *weight) * w,
                };
            }
        }
    }
}

fn mix_from(local: &mut [LocalPose], from: &[LocalPose], share: f32) {
    for (local, from) in local.iter_mut().zip(from) {
        *local = blend::toward(from, local, share);
    }
}

impl Scratch {
    pub fn sample(&mut self, bind: &[LocalPose], clip: Option<&Clip>, time: f32) {
        if let Some(clip) = clip {
            if clip.covers_all(bind.len()) {
                if self.local.len() != bind.len() {
                    self.local.resize(bind.len(), LocalPose::default());
                }
                clip.sample(time, &mut self.local);
                return;
            }
        }
        self.sample_masked(bind, clip, time, |_| true);
    }

    pub fn sample_masked(
        &mut self,
        bind: &[LocalPose],
        clip: Option<&Clip>,
        time: f32,
        includes: impl Fn(usize) -> bool,
    ) {
        if self.local.len() == bind.len() {
            self.local.copy_from_slice(bind);
        } else {
            self.local.clear();
            self.local.extend_from_slice(bind);
        }
        if let Some(clip) = clip {
            clip.sample_masked(time, &mut self.local, includes);
        }
    }

    pub fn fade_clip(
        &mut self,
        bind: &[LocalPose],
        clip: &Clip,
        time: f32,
        share: f32,
        includes: impl Fn(usize) -> bool,
    ) {
        self.other.clear();
        self.other.extend_from_slice(bind);
        clip.sample_masked(time, &mut self.other, &includes);
        for (i, (local, from)) in self.local.iter_mut().zip(&self.other).enumerate() {
            if includes(i) {
                *local = blend::toward(from, local, share);
            }
        }
    }

    pub fn fade(&mut self, from: impl Iterator<Item = LocalPose>, share: f32) {
        self.other.clear();
        self.other.extend(from);
        mix_from(&mut self.local, &self.other, share);
    }

    pub fn mix(
        &mut self,
        bind: &[LocalPose],
        clip: &Clip,
        time: f32,
        weight: f32,
        mode: Mode,
        includes: impl Fn(usize) -> bool,
    ) {
        if mode == Mode::Add {
            if clip.apply_additive(time, weight, &mut self.local, &includes) {
                return;
            }
            self.prepare_additive(bind, clip, time, weight);
            self.add(clip, includes);
            return;
        }
        if mode == Mode::From {
            if self.other.len() == bind.len() {
                self.other.copy_from_slice(bind);
            } else {
                self.other.clear();
                self.other.extend_from_slice(bind);
            }
            clip.sample_masked(time, &mut self.other, &includes);
            mix_from(&mut self.local, &self.other, weight);
            return;
        }
        if clip.apply_mix(
            time,
            weight,
            mode == Mode::Replace,
            &mut self.local,
            &includes,
        ) {
            return;
        }
        if self.other.len() != bind.len() {
            self.other.resize(bind.len(), LocalPose::default());
        }
        for joint in clip.joints() {
            if includes(joint) {
                self.other[joint] = bind[joint];
            }
        }
        clip.sample_masked(time, &mut self.other, &includes);
        for joint in clip.joints().filter(|&j| includes(j)) {
            let (local, other) = (&mut self.local[joint], &self.other[joint]);
            *local = match mode {
                Mode::Replace if weight >= 1.0 => *other,
                _ => blend::toward(local, other, weight),
            };
        }
    }

    pub fn prepare_additive(&mut self, bind: &[LocalPose], clip: &Clip, time: f32, weight: f32) {
        if self.offsets.len() != bind.len() {
            self.offsets.resize(bind.len(), LocalPose::default());
        }
        if clip.prepare_additive(time, weight, &mut self.offsets) {
            return;
        }
        if self.other.len() == bind.len() {
            self.other.copy_from_slice(bind);
        } else {
            self.other.clear();
            self.other.extend_from_slice(bind);
        }
        clip.sample(time, &mut self.other);
        self.offsets.copy_from_slice(bind);
        clip.first(&mut self.offsets);
        for i in clip.joints() {
            self.offsets[i] = blend::offset(&self.other[i], &self.offsets[i], weight);
        }
    }

    pub fn add(&mut self, clip: &Clip, includes: impl Fn(usize) -> bool) {
        for j in clip.joints().filter(|&j| includes(j)) {
            self.local[j] = blend::add(&self.local[j], &self.offsets[j]);
        }
    }

    fn fit(&mut self, model: &Model) {
        let count = model.bind().len();
        if self.local.len() != count {
            self.local.resize(count, LocalPose::default());
        }
        if self.other.len() != count {
            self.other.resize(count, LocalPose::default());
        }
        if self.offsets.len() != count {
            self.offsets.resize(count, LocalPose::default());
        }
        if self.global.len() != count {
            self.global.resize(count, IDENTITY_MATRIX);
        }
        let weights = model.layout.rest.len();
        if self.weights.len() != weights {
            self.weights.resize(weights, 0.0);
        }
    }

    pub fn global(&self) -> &[Mat4] {
        &self.global
    }

    pub fn local(&self) -> &[LocalPose] {
        &self.local
    }
}
