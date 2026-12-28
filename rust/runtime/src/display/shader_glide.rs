use super::{
    FillBlur,
    motion::{Blended, Pace, Track},
    shader::{Shader, ShaderArguments, ShaderInstance, ShaderPass},
};
use std::sync::Arc;

fn mixed<const N: usize>(from: [f32; N], to: [f32; N], by: f64) -> [f32; N] {
    std::array::from_fn(|at| from[at] + (to[at] - from[at]) * by as f32)
}

impl Blended for ShaderArguments {
    fn blended(self, to: Self, by: f64) -> Self {
        std::array::from_fn(|at| mixed(self[at], to[at], by))
    }
}

impl FillBlur {
    fn is_like(&self, other: &Self) -> bool {
        self.scale == other.scale && self.flags == other.flags
    }

    fn toward(self, to: Self, by: f64) -> Self {
        Self { radius: mixed(self.radius, to.radius, by), within: mixed(self.within, to.within, by), ..to }
    }
}

impl ShaderPass {
    fn is_like(&self, other: &Self) -> bool {
        let blurs = match (&self.blur, &other.blur) {
            (Some(own), Some(other)) => own.is_like(other),
            (own, other) => own.is_none() && other.is_none(),
        };
        blurs && self.name == other.name && self.scale == other.scale
    }

    fn toward(self, to: Self, by: f64) -> Self {
        let blur = self.blur.zip(to.blur).map(|(from, to)| from.toward(to, by));
        Self { arguments: self.arguments.blended(to.arguments, by), blur, ..to }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Passes {
    steps: Vec<ShaderPass>,
    blurs: Vec<FillBlur>,
}

impl Passes {
    fn of(shader: &Shader) -> Self {
        Self { steps: shader.passes.clone(), blurs: shader.blurs.clone() }
    }

    fn are_like(&self, shader: &Shader) -> bool {
        self.steps.len() == shader.passes.len()
            && self.blurs.len() == shader.blurs.len()
            && self.steps.iter().zip(&shader.passes).all(|(own, other)| own.is_like(other))
            && self.blurs.iter().zip(&shader.blurs).all(|(own, other)| own.is_like(other))
    }
}

impl Blended for Passes {
    fn blended(self, to: Self, by: f64) -> Self {
        Self {
            steps: self.steps.into_iter().zip(to.steps).map(|(from, to)| from.toward(to, by)).collect(),
            blurs: self.blurs.into_iter().zip(to.blurs).map(|(from, to)| from.toward(to, by)).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Instances(Option<Arc<[ShaderInstance]>>);

impl Instances {
    fn aligned(&self, target: &Self) -> Self {
        let (Some(old), Some(new)) = (&self.0, &target.0) else { return target.clone() };
        if old.len() == new.len() && old.iter().zip(new.iter()).all(|(a, b)| a.key == b.key && a.cell == b.cell && a.glyph == b.glyph) {
            return self.clone();
        }
        let keys: crate::hashing::Map<_, _> = old.iter().filter_map(|item| Some((item.key.as_deref()?, item.values))).collect();
        let mut aligned = new.clone();
        for (index, item) in Arc::make_mut(&mut aligned).iter_mut().enumerate() {
            let values = match &item.key {
                Some(key) => keys.get(key.as_ref()).copied(),
                None => old.get(index).filter(|old| old.key.is_none()).map(|old| old.values),
            };
            if let Some(values) = values { item.values = values; }
        }
        Self(Some(aligned))
    }
}

impl Blended for Instances {
    fn blended(self, mut to: Self, by: f64) -> Self {
        if let (Some(old), Some(new)) = (self.0, &mut to.0) {
            for (before, after) in old.iter().zip(Arc::make_mut(new)) {
                after.values = mixed(before.values, after.values, by);
            }
        }
        to
    }
}

pub(super) struct ShaderGlide {
    name: Arc<str>,
    arguments: Track<ShaderArguments>,
    passes: Track<Passes>,
    instances: Track<Instances>,
    shown: (ShaderArguments, Passes, Instances),
    pub is_unseen: bool,
    pub is_stopped: bool,
}

impl ShaderGlide {
    pub fn new(shader: &Shader) -> Self {
        let passes = Passes::of(shader);
        Self {
            name: Arc::clone(&shader.name),
            arguments: Track::new(shader.arguments),
            passes: Track::new(passes.clone()),
            instances: Track::new(Instances(shader.instances.clone())),
            shown: (shader.arguments, passes, Instances(shader.instances.clone())),
            is_unseen: false,
            is_stopped: false,
        }
    }

    pub fn aim(&mut self, shader: &Shader, pace: Option<Pace>, stands: bool, now: f64, tail: f64) {
        if stands || self.is_unseen || self.name != shader.name {
            *self = Self::new(shader);
            return;
        }
        let turns = pace.filter(|_| self.passes.target().are_like(shader));
        let target = Instances(shader.instances.clone());
        if pace.is_some() && self.instances.target() != &target {
            self.instances = Track::new(self.instances.value(now).aligned(&target));
        }
        self.shown = (
            self.arguments.aim_after(shader.arguments, pace.filter(|_| shader.animates_arguments), false, now, tail),
            self.passes.aim_after(Passes::of(shader), turns, false, now, tail),
            self.instances.aim_after(target, pace, false, now, tail),
        );
    }

    pub fn look(&mut self, now: f64) {
        self.shown = (self.arguments.value(now), self.passes.value(now), self.instances.value(now));
    }

    pub fn runs(&self) -> bool {
        self.arguments.runs() || self.passes.runs() || self.instances.runs()
    }

    pub fn move_on(&mut self, by: f64) {
        self.arguments.move_on(by);
        self.passes.move_on(by);
        self.instances.move_on(by);
    }

    pub fn dress(&self, shader: &mut Shader) {
        let (arguments, Passes { steps, blurs }, Instances(instances)) = &self.shown;
        shader.instances.clone_from(instances);
        shader.arguments = *arguments;
        shader.passes.clone_from(steps);
        shader.blurs.clone_from(blurs);
        shader.glides = self.runs() && !self.is_stopped;
    }
}

#[test]
fn retargeted_shader_instances_follow_keys_and_keep_the_new_glyph_and_cell() {
    let item = |key: &str, position, cell| ShaderInstance {
        key: Some(Arc::from(key)), values: [position; 11], cell, glyph: Some(Arc::from(format!("glyph{cell}"))),
    };
    let first = Instances(Some(Arc::from([item("a", 0., 1), item("b", 10., 2)])));
    let next = Instances(Some(Arc::from([item("b", 20., 3), item("c", 40., 4), item("a", 30., 5)])));
    let curve = loom_motion::Curve::named("linear", 1., 0.);
    let mut track = Track::new(first.aligned(&next));
    track.aim(next, Some(Pace::new(curve, 0.)), false, 0.);
    let midpoint = track.value(0.5);
    assert_eq!(midpoint.0.as_deref().unwrap(), &[item("b", 15., 3), item("c", 40., 4), item("a", 15., 5)]);
    let last = Instances(Some(Arc::from([item("a", 5., 1)])));
    track = Track::new(midpoint.aligned(&last));
    track.aim(last.clone(), Some(Pace::new(curve, 0.5)), false, 0.5);
    assert_eq!(track.value(1.).0.as_deref().unwrap(), &[item("a", 10., 1)]);
    assert_eq!(track.value(1.5), last);
}
