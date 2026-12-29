use loom_motion::Curve;
use loom_runtime::{identity::InstanceId, layout::{SEARCH_SLIDE, page::PageLayout}};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slide {
    pub target: Option<f64>,
    pub focused: bool,
    pub from: f64,
    pub start: f64,
    drawn: bool,
}

impl Slide {
    pub fn resumed(target: Option<f64>, focused: bool, from: f64, start: f64) -> Self {
        Self { target, focused, from, start, drawn: false }
    }

    pub fn offset(&mut self, x: f64, focused: bool, still: bool, time: f64) -> f64 {
        match self.target {
            Some(target) if focused != self.focused && !still => {
                self.from = target + self.remaining(time) - x;
                self.start = time;
            }
            target if target != Some(x) || still => self.from = 0.,
            _ => {}
        }
        (self.target, self.focused, self.drawn) = (Some(x), focused, true);
        self.remaining(time)
    }

    fn remaining(&self, time: f64) -> f64 {
        let elapsed = time - self.start;
        if self.from == 0. || elapsed / SEARCH_SLIDE >= 1. {
            return 0.;
        }
        self.from * (1. - Curve::named("easeOut", SEARCH_SLIDE, 0.).progress(elapsed.max(0.)))
    }
}

#[derive(Default)]
pub struct SearchSlides {
    session: u64,
    slides: HashMap<InstanceId, Slide>,
    time: Option<f64>,
}

impl SearchSlides {
    pub fn begin(&mut self, session: u64, layout: &PageLayout) {
        if self.session != session {
            self.session = session;
            self.slides.clear();
        }
        self.time = layout.field_time().filter(|_| !layout.is_still());
        self.slides.retain(|_, slide| std::mem::take(&mut slide.drawn));
    }

    pub fn offset(&mut self, id: InstanceId, x: f64, focused: bool) -> f64 {
        let slide = self.slides.entry(id).or_default();
        slide.offset(x, focused, self.time.is_none(), self.time.unwrap_or(0.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slide_starts_where_the_icon_was_and_turns_back_midway() {
        let mut slide = Slide::default();
        assert_eq!(slide.offset(60., false, false, 1.), 0.);
        assert_eq!(slide.offset(10., true, false, 2.), 50.);
        let middle = slide.offset(10., true, false, 2.1);
        assert!(middle > 0. && middle < 25., "{middle}");
        assert_eq!(slide.offset(60., false, false, 2.1), 10. + middle - 60.);
        assert_eq!(slide.offset(60., false, false, 2.3), 0.);
        assert_eq!(slide.offset(10., true, true, 3.), 0.);
        slide.offset(60., false, false, 4.);
        assert_eq!(slide.offset(70., false, false, 4.1), 0.);
    }
}
