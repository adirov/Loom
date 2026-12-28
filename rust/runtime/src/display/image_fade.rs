use super::{Rgba, Stage};
use crate::hashing::Map;
use crate::layout::page::PageLayout;
use crate::model::Value;
use crate::values::{Result, Values};
use loom_motion::Curve;

struct Change {
    old: String,
    tint: Option<Rgba>,
    duration: f64,
    start: Option<f64>,
    progress: f32,
}

#[derive(Default)]
pub(crate) struct ImageFades {
    images: Map<u32, (String, Option<Rgba>, f64)>,
    changes: Map<u32, Change>,
}

impl ImageFades {
    pub(crate) fn forget(&mut self, element: u32) {
        self.images.remove(&element);
        self.changes.remove(&element);
    }

    pub(crate) fn update(
        &mut self,
        element: u32,
        values: Values<'_>,
        value: Option<Value>,
        name: Option<Value>,
        tint: Option<Rgba>,
    ) -> Result<()> {
        let Some(mut seconds) = value else {
            self.forget(element);
            return Ok(());
        };
        if let Value::Record(id) = seconds {
            let (keys, fields) = values.record(id)?;
            seconds = Value::Null;
            for (&key, &field) in keys.iter().zip(fields) {
                if values.string(key)? == "value" {
                    seconds = field;
                }
            }
        }
        let duration = match seconds {
            Value::Bool(false) => 0.,
            Value::Bool(true) | Value::Null => 0.2,
            _ => values.double(seconds).unwrap_or(0.2),
        };
        let name = match name {
            None | Some(Value::Null) => "",
            Some(Value::String(id)) => values.string(id)?,
            Some(other) => &values.text(other)?,
        };
        self.observe(element, name, tint, duration);
        Ok(())
    }

    fn observe(&mut self, element: u32, name: &str, tint: Option<Rgba>, duration: f64) {
        if duration <= 0. || !duration.is_finite() {
            self.forget(element);
            return;
        }
        if let Some((shown, color, seconds)) = self.images.get_mut(&element)
            && shown == name
        {
            *color = tint;
            *seconds = duration;
            return;
        }
        if let Some((previous, color, _)) = self.images.insert(element, (name.to_owned(), tint, duration)) {
            let (old, tint) = self
                .changes
                .remove(&element)
                .filter(|c| c.start.is_none())
                .map_or((previous, color), |c| (c.old, c.tint));
            if old != name {
                self.changes.insert(
                    element,
                    Change {
                        old,
                        tint,
                        duration,
                        start: None,
                        progress: 0.,
                    },
                );
            }
        }
    }

    pub(crate) fn tick(&mut self, stage: Stage) -> bool {
        let mut changed = false;
        self.changes.retain(|_, fade| {
            changed |= fade.start.is_none();
            let start = *fade.start.get_or_insert(stage.time);
            if !stage.time.is_finite() || stage.time < start || stage.time >= start + fade.duration
            {
                changed = true;
                return false;
            }
            let kind = if fade.old.is_empty() {
                "easeOut"
            } else {
                "linear"
            };
            let progress =
                Curve::named(kind, fade.duration, 0.).progress(stage.time - start) as f32;
            changed |= progress != fade.progress;
            fade.progress = progress;
            true
        });
        changed
    }
}

impl PageLayout {
    pub fn image_fade_duration(&self, element: u32) -> f64 {
        self.image_fades.images.get(&element).map_or(0., |entry| entry.2)
    }

    pub fn image_fade(&self, element: u32) -> Option<(&str, Option<Rgba>, f32)> {
        self.image_fades
            .changes
            .get(&element)
            .map(|c| (c.old.as_str(), c.tint, c.progress))
    }

    pub(super) fn content_cleanup(&self) -> Option<f64> {
        if !self.native_loops { return None; }
        self.image_fades.changes.values().filter_map(|fade| Some(fade.start? + fade.duration))
            .chain(self.counters.cleanup())
            .chain(self.text_rolls.cleanup(&self.movers.clocks, &self.layout.tree))
            .reduce(f64::min)
    }

    pub(crate) fn content_moving(&self) -> bool {
        !self.native_loops && (self.text_morphing() || self.counters_moving() || !self.image_fades.changes.is_empty())
            || self.uncovered_texts.moves() || self.text_paths.moving || self.text_rolls.moving || self.step_scales.moving || self.charts.shaking()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_only_displayed_changes_and_stops_after_the_final_frame() {
        let mut fades = ImageFades::default();
        fades.observe(1, "first", None, 0.25);
        assert!(!fades.tick(Stage::at(0.)));
        fades.observe(1, "skipped", None, 0.25);
        fades.observe(1, "next", None, 0.25);
        assert!(fades.tick(Stage::at(2.)));
        assert_eq!(fades.changes[&1].old, "first");
        assert!(!fades.tick(Stage::at(2.)));
        assert!(fades.tick(Stage::at(2.125)));
        assert_eq!(fades.changes[&1].progress, 0.5);
        assert!(fades.tick(Stage::at(2.25)));
        assert!(!fades.tick(Stage::at(2.3)));
        fades.observe(1, "", None, 0.25);
        fades.forget(1);
        assert!(!fades.tick(Stage::at(2.4)));
    }
}
