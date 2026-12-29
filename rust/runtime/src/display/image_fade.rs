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

struct Image {
    name: String,
    tint: Option<Rgba>,
    duration: f64,
    hosted: bool,
    since: u64,
}

#[derive(Default)]
pub(crate) struct ImageFades {
    images: Map<u32, Image>,
    changes: Map<u32, Change>,
    frame: u64,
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
        let mut hosted = false;
        if let Value::Record(id) = seconds {
            let (keys, fields) = values.record(id)?;
            seconds = Value::Null;
            for (&key, &field) in keys.iter().zip(fields) {
                match values.string(key)? {
                    "value" => seconds = field,
                    "hosted" => hosted = values.truth(field)?,
                    _ => {}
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
        self.observe(element, name, tint, duration, hosted);
        Ok(())
    }

    fn observe(&mut self, element: u32, name: &str, tint: Option<Rgba>, duration: f64, hosted: bool) {
        if duration <= 0. || !duration.is_finite() {
            self.forget(element);
            return;
        }
        if let Some(shown) = self.images.get_mut(&element)
            && shown.name == name
            && (shown.tint == tint || name.is_empty())
        {
            (shown.tint, shown.duration, shown.hosted) = (tint, duration, hosted);
            return;
        }
        let image = Image { name: name.to_owned(), tint, duration, hosted, since: self.frame };
        if let Some(previous) = self.images.insert(element, image) {
            let waiting = self.changes.remove(&element).filter(|c| c.start.is_none());
            let was_drawn = waiting.is_some() || previous.since < self.frame;
            let (old, old_tint) = waiting.map_or((previous.name, previous.tint), |c| (c.old, c.tint));
            if old != name || was_drawn && old_tint != tint && !name.is_empty() {
                self.changes.insert(
                    element,
                    Change {
                        old,
                        tint: old_tint,
                        duration,
                        start: None,
                        progress: 0.,
                    },
                );
            }
        }
    }

    pub(crate) fn tick(&mut self, stage: Stage) -> bool {
        self.frame += 1;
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
        self.image_fades.images.get(&element).map_or(0., |entry| entry.duration)
    }

    pub fn fades_hosted_image(&self, element: u32) -> bool {
        self.image_fades.images.get(&element).is_some_and(|entry| entry.hosted)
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
    fn changing_the_host_policy_alone_never_restarts_a_fade() {
        let mut fades = ImageFades::default();
        fades.observe(1, "old", None, 0.3, false);
        fades.observe(1, "old", None, 0.2, true);
        assert!(fades.images[&1].hosted && fades.changes.is_empty());
        fades.observe(1, "new", None, 0.2, true);
        fades.observe(1, "new", None, 0.3, false);
        assert!(!fades.images[&1].hosted);
        assert_eq!(fades.changes[&1].old, "old");
        assert_eq!(fades.changes[&1].duration, 0.2);
    }

    #[test]
    fn samples_only_displayed_changes_and_stops_after_the_final_frame() {
        let mut fades = ImageFades::default();
        fades.observe(1, "first", None, 0.25, false);
        assert!(!fades.tick(Stage::at(0.)));
        fades.observe(1, "skipped", None, 0.25, false);
        fades.observe(1, "next", None, 0.25, false);
        assert!(fades.tick(Stage::at(2.)));
        assert_eq!(fades.changes[&1].old, "first");
        assert!(!fades.tick(Stage::at(2.)));
        assert!(fades.tick(Stage::at(2.125)));
        assert_eq!(fades.changes[&1].progress, 0.5);
        assert!(fades.tick(Stage::at(2.25)));
        assert!(!fades.tick(Stage::at(2.3)));
        fades.observe(1, "", None, 0.25, false);
        fades.forget(1);
        assert!(!fades.tick(Stage::at(2.4)));
    }

    #[test]
    fn a_new_tint_fades_from_the_last_drawn_one() {
        let [red, blue, green] = [[1., 0., 0., 1.], [0., 0., 1., 1.], [0., 1., 0., 1.]].map(Some);
        let mut fades = ImageFades::default();
        fades.observe(1, "icon", red, 0.2, false);
        fades.observe(1, "icon", blue, 0.2, false);
        assert!(!fades.tick(Stage::at(0.)));
        fades.observe(1, "icon", green, 0.2, false);
        fades.observe(1, "icon", red, 0.2, false);
        assert_eq!((fades.changes[&1].old.as_str(), fades.changes[&1].tint), ("icon", blue));
        fades.observe(1, "icon", blue, 0.2, false);
        assert!(!fades.tick(Stage::at(1.)));
        fades.observe(1, "icon", red, 0.2, false);
        assert!(fades.tick(Stage::at(2.)));
        fades.observe(1, "icon", blue, 0.2, false);
        assert!(fades.tick(Stage::at(2.125)));
        assert_eq!((fades.changes[&1].tint, fades.changes[&1].start), (red, Some(2.125)));
        assert!(fades.tick(Stage::at(2.375)));
        assert!(!fades.tick(Stage::at(2.5)));
        fades.observe(1, "", blue, 0.2, false);
        assert!(fades.tick(Stage::at(3.)));
        assert!(fades.tick(Stage::at(3.2)));
        fades.observe(1, "", red, 0.2, false);
        assert!(!fades.tick(Stage::at(4.)));
    }
}
