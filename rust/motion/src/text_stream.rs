use crate::{Curve, CurveKind};

pub const EDGE_WIDTH: f64 = 26.;
pub const LONGEST: f64 = WAIT + 0.5;
pub const STEPS: usize = 12;
const WAIT: f64 = 0.13;
const FADE_OUT: f64 = 0.12;
const FADE_IN: f64 = 0.06;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStreamPlan {
    pub start: f64,
    pub end: f64,
    pub wait: f64,
    pub duration: f64,
    interrupted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub left: f64,
    pub right: f64,
    pub opacity: f64,
}

impl TextStreamPlan {
    pub fn new(width: f64, outset: f64, prefix: f64, interrupted: Option<f64>) -> Self {
        let start = interrupted.map_or(prefix, |shown| shown.min(prefix));
        let end = width + outset + EDGE_WIDTH;
        Self {
            start,
            end,
            wait: if interrupted.is_some() { 0. } else { WAIT },
            duration: ((end - start) / 420.).clamp(0.22, 0.5),
            interrupted: interrupted.is_some(),
        }
    }

    pub fn lasts(&self) -> f64 {
        self.wait + self.duration
    }

    pub fn right(&self) -> f64 {
        self.end + EDGE_WIDTH
    }

    pub fn visible_prefix(&self, elapsed: f64) -> f64 {
        let curve = Curve::new(CurveKind::Bezier([0.3, 0.1, 0.4, 1.]), self.duration, self.wait);
        self.start + (self.end - self.start) * curve.progress(elapsed)
    }

    fn opacity(&self, x: f64, elapsed: f64) -> f64 {
        let passed = (x - self.visible_prefix(elapsed)) / EDGE_WIDTH;
        if passed <= 0. {
            return 1.;
        }
        let comes = if self.interrupted { 1. } else { ((elapsed - self.wait) / FADE_IN).clamp(0., 1.) };
        (1. - passed).max(0.) * comes
    }

    pub fn strips(&self, elapsed: f64) -> impl Iterator<Item = Strip> {
        let (plan, shown, width) = (*self, self.visible_prefix(elapsed), EDGE_WIDTH / STEPS as f64);
        let edge = (0..STEPS).map(move |step| {
            let left = shown + step as f64 * width;
            Strip { left, right: left + width, opacity: plan.opacity(left + width / 2., elapsed) }
        });
        [Strip { left: f64::NEG_INFINITY, right: shown, opacity: 1. }]
            .into_iter()
            .chain(edge)
            .filter(|strip| strip.opacity > 0.)
    }
}

pub fn leaving(elapsed: f64) -> f64 {
    1. - Curve::named("easeOut", FADE_OUT, 0.).progress(elapsed)
}

pub fn advance(line: f64, caret: f64, width: f64) -> f64 {
    (line + caret).max(0.).min(width)
}

pub fn shared_prefix(old: &str, new: &str) -> usize {
    let (old, new) = (old.as_bytes(), new.as_bytes());
    let same = old.iter().zip(new).take_while(|(old, new)| old == new).count();
    if same == old.len() {
        return same;
    }
    new[..same].iter().rposition(|&byte| byte == b' ').map_or(0, |space| space + 1)
}

pub fn is_numeric_update(old: &str, new: &str) -> bool {
    old != new && outline(old) == outline(new)
}

fn outline(text: &str) -> Vec<Option<char>> {
    let mut found = Vec::new();
    let (mut run, mut has_digit) = (0, false);
    for c in text.chars() {
        let is_digit = matches!(c, '0'..='9' | '\u{660}'..='\u{669}' | '\u{6f0}'..='\u{6f9}');
        if is_digit || matches!(c, '.' | ',' | ':' | '\u{66b}' | '\u{66c}') {
            found.push(Some(c));
            run += 1;
            has_digit |= is_digit;
        } else {
            close(&mut found, run, has_digit);
            (run, has_digit) = (0, false);
            found.push(Some(c));
        }
    }
    close(&mut found, run, has_digit);
    found
}

fn close(found: &mut Vec<Option<char>>, run: usize, has_digit: bool) {
    if has_digit {
        found.truncate(found.len() - run);
        found.push(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_words_end_at_a_space_unless_the_old_text_is_kept_whole() {
        assert_eq!(shared_prefix("Reading a very long file", "Reading the web"), 8);
        assert_eq!(shared_prefix("Reading the website", "Reading the web"), 12);
        assert_eq!(shared_prefix("Read", "Reading"), 4);
        assert_eq!(shared_prefix("one", "two"), 0);
        assert_eq!(shared_prefix("", "two"), 0);
        assert_eq!(shared_prefix("é è", "é ê"), 3);
    }

    #[test]
    fn only_a_change_of_numbers_is_a_numeric_update() {
        assert!(is_numeric_update("5 files", "60 files"));
        assert!(is_numeric_update("1.5 of 12:30", "2 of 9"));
        assert!(is_numeric_update("\u{661} a", "\u{6f2}\u{66c}3 a"));
        assert!(!is_numeric_update("5 files", "5 files"));
        assert!(!is_numeric_update("5 files", "5 pages"));
        assert!(!is_numeric_update("a.b", "a,b"));
        assert!(!is_numeric_update("5", ""));
    }

    #[test]
    fn the_new_words_come_after_the_old_ones_have_left() {
        let plan = TextStreamPlan::new(105., 2., 54., None);
        assert_eq!((plan.end, plan.wait, plan.duration), (133., 0.13, 0.22));
        assert_eq!(plan.visible_prefix(0.1), 54.);
        assert_eq!(plan.strips(0.1).collect::<Vec<_>>(), [Strip { left: f64::NEG_INFINITY, right: 54., opacity: 1. }]);
        let shown: Vec<_> = plan.strips(0.3).collect();
        assert!(shown.len() == STEPS + 1 && shown[0].right > 54.);
        assert!(shown.windows(2).all(|pair| pair[0].opacity > pair[1].opacity && (pair[0].right - pair[1].left).abs() < 1e-9));
        assert_eq!(plan.visible_prefix(plan.lasts()), 133.);
        assert_eq!((leaving(0.), leaving(FADE_OUT)), (1., 0.));
    }

    #[test]
    fn an_interrupted_text_goes_on_from_what_is_shown() {
        let plan = TextStreamPlan::new(300., 2., 200., Some(90.));
        assert_eq!((plan.start, plan.wait, plan.duration), (90., 0., 0.5));
        assert_eq!(plan.visible_prefix(0.), 90.);
        assert_eq!(plan.strips(0.).count(), STEPS + 1);
        assert_eq!(TextStreamPlan::new(300., 2., 40., Some(90.)).start, 40.);
    }
}
