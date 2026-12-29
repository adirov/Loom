use crate::{LoomBridgeAnswer, find, keep};
use loom_glass::wave::{DiscModel, WaveFields, WaveModel, WaveRandom, WaveSpec};
use std::sync::Mutex;

#[repr(C)]
#[derive(Default)]
pub struct Settings {
    rest: f64,
    maximum: f64,
    crests: f64,
    amplitude: f64,
    travel: f64,
    disc: f64,
}

impl Settings {
    pub fn normalized(self) -> Self {
        let spec = WaveSpec::new(WaveFields {
            rest: Some(self.rest),
            max: Some(self.maximum),
            crests: Some(self.crests),
            amplitude: Some(self.amplitude),
            travel: Some(self.travel),
            disc: Some(self.disc),
            ..WaveFields::default()
        });
        Self {
            rest: spec.rest,
            maximum: spec.max_level,
            crests: spec.crests as f64,
            amplitude: spec.amplitude,
            travel: spec.travel,
            disc: spec.disc.unwrap_or_default(),
        }
    }

    pub fn spec(self, flat: bool) -> WaveSpec {
        WaveSpec {
            rest: self.rest,
            max_level: self.maximum,
            crests: (self.crests as usize).min(3),
            amplitude: self.amplitude,
            travel: self.travel,
            flat,
            ..WaveSpec::default()
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct State {
    target: f64,
    level: f64,
    presence: f64,
    active: bool,
    settled: bool,
}

#[derive(Clone)]
enum Model {
    Bar(WaveModel),
    Disc(DiscModel),
}

fn store(model: Model) -> LoomBridgeAnswer {
    keep(|_| 0, || Some(Mutex::new(model)))
}

fn with_model<T>(id: u64, work: impl FnOnce(&mut Model) -> T) -> Option<T> {
    let object = find::<Mutex<Model>>(id)?;
    let mut model = object.lock().ok()?;
    Some(work(&mut model))
}

pub fn copy(id: u64) -> LoomBridgeAnswer {
    with_model(id, |model| model.clone()).map_or(crate::REFUSED_ANSWER, store)
}

#[repr(C)]
pub struct Draw {
    pub state: WaveRandom,
    pub value: f64,
}

pub fn next(mut state: WaveRandom) -> Draw {
    let value = state.next_unit();
    Draw { state, value }
}

pub fn bar(crests: usize, seed: Option<i64>) -> LoomBridgeAnswer {
    store(Model::Bar(WaveModel::new(crests, seed)))
}

pub fn disc(seed: Option<i64>) -> LoomBridgeAnswer {
    store(Model::Disc(DiscModel::new(seed)))
}

pub fn state(id: u64) -> State {
    with_model(id, |model| match model {
        Model::Bar(bar) => State {
            target: bar.target(),
            level: bar.level(),
            ..State::default()
        },
        Model::Disc(disc) => State {
            target: disc.target(),
            level: disc.level(),
            presence: disc.presence(),
            active: disc.is_active(),
            settled: disc.is_settled(),
        },
    })
    .unwrap_or_default()
}

pub fn level(id: u64, level: f64) -> bool {
    with_model(id, |model| {
        match model {
            Model::Bar(bar) => bar.set_level(level),
            Model::Disc(disc) => disc.set_level(level),
        }
        true
    })
    .unwrap_or_default()
}

pub fn active(id: u64, active: bool) -> bool {
    with_model(id, |model| {
        let Model::Disc(disc) = model else { return false };
        disc.set_active(active);
        true
    })
    .unwrap_or_default()
}

pub fn advance(id: u64, seconds: f64) -> bool {
    if seconds == f64::INFINITY {
        return false;
    }
    with_model(id, |model| {
        match model {
            Model::Bar(bar) => bar.advance(seconds),
            Model::Disc(disc) => disc.advance(seconds),
        }
        true
    })
    .unwrap_or_default()
}

pub fn parameters(id: u64, width: f64, settings: Settings, flat: bool) -> Option<Vec<f32>> {
    with_model(id, |model| match model {
        Model::Bar(bar) => bar.parameters(width, &settings.spec(flat)),
        Model::Disc(disc) => disc.parameters(width, flat),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_motion_keeps_its_seed_and_time_across_crest_changes() {
        for seed in [i64::MIN, -1, 0, i64::MAX] {
            let original = bar(2, Some(seed)).id;
            let mut reference = WaveModel::new(2, Some(seed));
            assert!(advance(original, 0.4));
            reference.advance(0.4);
            let other = copy(original).id;
            assert_ne!(other, original);
            assert!(level(other, 0.8));
            reference.set_level(0.8);
            for seconds in [-0.1, 1. / 60., 7., 600.] {
                assert!(advance(other, seconds));
                reference.advance(seconds);
                assert_eq!(state(other).level, reference.level());
                let settings = || Settings { rest: 35., amplitude: 20., travel: 16., ..Settings::default() };
                assert_eq!(
                    parameters(other, 200., settings(), false).unwrap(),
                    reference.parameters(200., &settings().spec(false))
                );
            }
            assert_eq!(state(original).target, 0.);
            assert!(!active(original, true));
            assert!(!advance(other, f64::INFINITY));
            assert!(advance(other, f64::NAN));
            assert!(state(other).level.is_nan());
            assert!(crate::free(other));
            assert!(crate::free(original));
            assert_eq!(copy(original).state, crate::REFUSED);
        }
    }
}
