use super::Stage;
use crate::{hashing::Map, layout::page::PageLayout};
use loom_motion::COUNTER_ROLL;

#[derive(Default)]
pub(crate) struct Counters {
    shown: Map<u32, String>,
    starts: Map<u32, Option<f64>>,
    time: Option<f64>,
}

impl Counters {
    pub(crate) fn forget(&mut self, element: u32) {
        if !self.shown.is_empty() {
            self.shown.remove(&element);
            self.starts.remove(&element);
        }
    }

    pub(crate) fn holds(&self, element: u32) -> bool {
        !self.shown.is_empty() && self.shown.contains_key(&element)
    }

    pub(crate) fn rolls(&self, element: u32) -> bool {
        !self.starts.is_empty() && self.starts.contains_key(&element)
    }

    pub(crate) fn update(&mut self, element: u32, text: &str) {
        match self.shown.get_mut(&element) {
            Some(old) if old == text => {}
            Some(old) => {
                text.clone_into(old);
                self.starts.insert(element, None);
            }
            None => {
                self.shown.insert(element, text.to_owned());
            }
        }
    }

    pub(super) fn cleanup(&self) -> Option<f64> {
        self.starts.values().flatten().map(|start| start + COUNTER_ROLL.duration).reduce(f64::min)
    }

    pub(crate) fn tick(&mut self, stage: Stage) -> bool {
        let now = Some(stage.time).filter(|time| time.is_finite() && !stage.reduces_motion && !stage.rests);
        let passed = self.time != now;
        self.time = now;
        if self.starts.is_empty() {
            return false;
        }
        let Some(now) = now else {
            self.starts.clear();
            return true;
        };
        let mut changed = passed;
        self.starts.retain(|_, start| {
            changed |= start.is_none();
            let start = *start.get_or_insert(now);
            now >= start && now < start + COUNTER_ROLL.duration
        });
        changed
    }
}

impl PageLayout {
    pub fn counter_rolling(&self, element: u32) -> bool {
        self.counters.rolls(element)
    }

    pub fn counter_time(&self) -> Option<f64> {
        self.counters.time
    }

    pub(crate) fn counters_moving(&self) -> bool {
        !self.counters.starts.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_counter_moves_from_its_change_until_the_roll_ends() {
        let mut counters = Counters::default();
        counters.update(1, "9");
        assert!(!counters.tick(Stage::at(0.)));
        counters.update(1, "9");
        assert!(!counters.tick(Stage::at(1.)));
        counters.update(1, "10");
        assert!(counters.tick(Stage::at(2.)));
        assert!(counters.holds(1) && counters.rolls(1));
        assert!(!counters.tick(Stage::at(2.)));
        assert!(counters.tick(Stage::at(2.4)));
        assert!(counters.tick(Stage::at(2.42)));
        assert!(counters.holds(1) && !counters.rolls(1));
        assert!(!counters.tick(Stage::at(3.)));
        counters.update(1, "11");
        let calm = Stage {
            reduces_motion: true,
            ..Stage::at(4.)
        };
        assert!(counters.tick(calm));
        assert_eq!(counters.time, None);
        counters.update(1, "12");
        counters.forget(1);
        assert!(!counters.tick(Stage::at(5.)));
    }
}
