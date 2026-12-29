use std::collections::VecDeque;
use crate::{
    Curve, CurveKind,
    counter_text::{CounterMatch, CounterSegment, is_nondecreasing},
};

pub const COUNTER_ROLL: Curve = Curve {
    kind: CurveKind::Bezier([0.3, 0., 0.2, 1.]),
    duration: 0.42,
    delay: 0.,
};
pub(crate) const RISE: f64 = 0.6;
pub(crate) const LEAST_SCALE: f64 = 0.3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContentPose {
    pub offset: f64,
    pub scale: f64,
    pub opacity: f64,
}

impl ContentPose {
    pub const REST: Self = Self {
        offset: 0.,
        scale: 1.,
        opacity: 1.,
    };

    pub fn away(distance: f64) -> Self {
        Self {
            offset: distance * RISE,
            scale: LEAST_SCALE,
            opacity: 0.,
        }
    }

    fn mixed(self, other: Self, progress: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * progress;
        Self {
            offset: mix(self.offset, other.offset),
            scale: mix(self.scale, other.scale),
            opacity: mix(self.opacity, other.opacity),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CounterLine {
    segments: Vec<CounterSegment>,
    edges: Vec<f64>,
    width: f64,
    origin: f64,
}

impl CounterLine {
    pub fn new(segments: Vec<CounterSegment>, edges: Vec<f64>, origin: f64) -> Option<Self> {
        let width = *edges.last()?;
        Self::with_width(segments, edges, width, origin)
    }

    pub fn with_width(segments: Vec<CounterSegment>, edges: Vec<f64>, width: f64, origin: f64) -> Option<Self> {
        (edges.len() == segments.len() + 1).then_some(Self {
            segments,
            edges,
            width,
            origin,
        })
    }

    pub fn moved(self, by: f64) -> Self {
        Self { origin: self.origin + by, ..self }
    }

    fn pieces(self) -> Vec<Piece> {
        self.segments
            .into_iter()
            .zip(self.edges.windows(2))
            .map(|(segment, edges)| Piece {
                segment,
                x: edges[0],
                advance: edges[1] - edges[0],
                slides: Vec::new(),
                from: ContentPose::REST,
                to: ContentPose::REST,
                start: f64::NEG_INFINITY,
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CounterGlyph<'a> {
    pub text: &'a str,
    pub x: f64,
    pub advance: f64,
    pub pose: ContentPose,
}

#[derive(Clone, Copy)]
struct Slide {
    distance: f64,
    start: f64,
}

fn runs(start: f64, time: f64) -> bool {
    time < start + COUNTER_ROLL.duration
}

fn shift(slides: &[Slide], progress: &mut impl FnMut(f64) -> f64) -> f64 {
    slides
        .iter()
        .map(|s| s.distance * (1. - progress(s.start)))
        .sum()
}

#[derive(Clone)]
struct Piece {
    segment: CounterSegment,
    x: f64,
    advance: f64,
    slides: Vec<Slide>,
    from: ContentPose,
    to: ContentPose,
    start: f64,
}

impl Piece {
    fn middle(&self) -> f64 {
        self.x + self.advance / 2.
    }

    fn moves(&self, time: f64) -> bool {
        runs(self.start, time)
    }

    fn pose(&self, progress: impl FnOnce(f64) -> f64) -> ContentPose {
        if self.start == f64::NEG_INFINITY {
            return self.to;
        }
        self.from
            .mixed(self.to, progress(self.start))
    }

    fn moved(self, next: &Piece, time: f64, keeps_text: bool) -> Piece {
        let middle = self.middle();
        let mut piece = self;
        if !keeps_text {
            piece.segment.clone_from(&next.segment);
            piece.advance = next.advance;
        }
        piece.x = next.x + (next.advance - piece.advance) / 2.;
        piece.slides.retain(|s| runs(s.start, time));
        let distance = middle - piece.middle();
        if distance != 0. {
            piece.slides.reserve_exact(1);
            piece.slides.push(Slide {
                distance,
                start: time,
            });
        }
        piece
    }

    fn animated(mut self, to: ContentPose, time: f64) -> Piece {
        self.from = self.pose(|start| COUNTER_ROLL.progress(time - start));
        self.to = to;
        self.start = time;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Planned<S = CounterSegment> {
    pub segment: S,
    pub x: f64,
    pub y: f64,
    pub animates: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Keep(usize),
    Revive(usize, Option<usize>),
    Enter(Option<usize>),
}

pub struct Plan {
    pub direction: f64,
    pub removed: Vec<usize>,
    pub steps: Vec<Step>,
}

impl Plan {
    pub fn new(old: &[Planned], leaving: &[Planned], next: &[Planned], animated: bool, reversed: bool) -> Self {
        Self::build(old, leaving, next, animated, reversed, |p| Planned {
            segment: &p.segment,
            x: p.x,
            y: p.y,
            animates: p.animates,
        })
    }

    fn build<'a, T: 'a>(
        old: &'a [T],
        leaving: impl IntoIterator<Item = &'a T>,
        next: &'a [T],
        animated: bool,
        reversed: bool,
        view: impl Fn(&'a T) -> Planned<&'a CounterSegment>,
    ) -> Self {
        let texts = |items: &'a [T]| items.iter().map(|g| view(g).segment.text.as_str()).collect::<Vec<_>>();
        let segments = |items: &'a [T]| items.iter().map(|g| view(g).segment.clone()).collect::<Vec<_>>();
        let found = CounterMatch::new(&texts(old), &texts(next));
        let direction = if is_nondecreasing(&segments(old), &segments(next)) != reversed {
            1.
        } else {
            -1.
        };
        let mut leaving: VecDeque<_> = leaving.into_iter().map(&view).collect();
        let left = |i: usize, at: Planned<&CounterSegment>| Planned {
            segment: view(&old[i]).segment,
            x: at.x,
            y: at.y,
            animates: true,
        };
        if animated {
            leaving.extend(found.removed.iter().map(|&i| left(i, view(&old[i]))));
        }
        let steps = next
            .iter()
            .enumerate()
            .map(|(j, glyph)| {
                if let Some(i) = found.kept(j) {
                    return Step::Keep(i);
                }
                let replaced = found.replaced(j);
                if !animated {
                    return Step::Enter(replaced);
                }
                let glyph = view(glyph);
                let revived = leaving.iter().position(|g| {
                    g.animates && (g.x - glyph.x).abs() < 0.01 && (g.y - glyph.y).abs() < 0.01 && g.segment == glyph.segment
                });
                if let Some(i) = replaced {
                    if revived.is_none() && view(&old[i]).animates {
                        return Step::Keep(i);
                    }
                    leaving.push_back(left(i, glyph));
                }
                let Some(revived) = revived else {
                    return Step::Enter(replaced);
                };
                leaving.remove(revived);
                Step::Revive(revived, replaced)
            })
            .collect();
        Self {
            direction,
            removed: found.removed,
            steps,
        }
    }
}

pub fn slide(old: f64, new: f64, widest: f64) -> Option<f64> {
    let distance = old - new;
    (distance != 0. && distance.abs() <= widest).then_some(distance)
}

#[derive(Clone)]
pub struct CounterRoll {
    width: f64,
    origin: f64,
    current: Vec<Piece>,
    outgoing: VecDeque<Piece>,
    slides: Vec<Slide>,
    end: f64,
}

impl CounterRoll {
    pub fn new(line: CounterLine) -> Self {
        Self {
            width: line.width,
            origin: line.origin,
            current: line.pieces(),
            outgoing: VecDeque::new(),
            slides: Vec::new(),
            end: f64::NEG_INFINITY,
        }
    }

    pub fn end(&self) -> f64 {
        self.end
    }

    pub fn glyph_capacity(&self) -> (usize, usize) {
        let bytes = self.outgoing.iter().chain(&self.current).map(|p| p.segment.text.len()).sum();
        (self.outgoing.len() + self.current.len(), bytes)
    }

    pub fn is_running(&self, time: f64) -> bool {
        time < self.end
    }

    pub fn glyphs(&self, time: f64) -> impl Iterator<Item = CounterGlyph<'_>> {
        let mut last = (f64::NEG_INFINITY, 1.);
        let mut progress = move |start: f64| {
            if last.0 != start {
                last = (start, COUNTER_ROLL.progress(time - start));
            }
            last.1
        };
        let whole = shift(&self.slides, &mut progress);
        self.outgoing
            .iter()
            .filter(move |piece| piece.moves(time))
            .chain(&self.current)
            .map(move |piece| CounterGlyph {
                text: &piece.segment.text,
                x: piece.x + shift(&piece.slides, &mut progress) + whole,
                advance: piece.advance,
                pose: piece.pose(&mut progress),
            })
    }

    pub fn change(&mut self, next: CounterLine, reversed: bool, time: f64) {
        let distance = slide(self.origin, next.origin, self.width.max(next.width));
        self.width = next.width;
        self.origin = next.origin;
        if self.current.is_empty() {
            self.current = next.pieces();
            return;
        }
        self.outgoing.retain(|piece| piece.moves(time));
        self.slides.retain(|s| runs(s.start, time));
        if let Some(distance) = distance {
            self.slides.push(Slide {
                distance,
                start: time,
            });
        }
        let mut old = std::mem::take(&mut self.current);
        let mut pieces = next.pieces();
        let plan = Plan::build(&old, &self.outgoing, &pieces, true, reversed, |piece| Planned {
            segment: &piece.segment,
            x: piece.middle(),
            y: 0.,
            animates: piece.moves(time),
        });
        let gone = ContentPose::away(-plan.direction);
        let mut take = |i: usize| {
            let piece = &mut old[i];
            Piece {
                segment: std::mem::take(&mut piece.segment),
                slides: std::mem::take(&mut piece.slides),
                ..*piece
            }
        };
        for i in plan.removed {
            self.outgoing.push_back(take(i).animated(gone, time));
        }
        for (step, piece) in plan.steps.into_iter().zip(&mut pieces) {
            let (revived, replaced) = match step {
                Step::Keep(i) => {
                    *piece = take(i).moved(piece, time, false);
                    continue;
                }
                Step::Revive(i, replaced) => (self.outgoing.remove(i), replaced),
                Step::Enter(replaced) => (None, replaced),
            };
            if let Some(i) = replaced {
                self.outgoing.push_back(take(i).moved(piece, time, true).animated(gone, time));
            }
            if let Some(back) = revived {
                *piece = back.animated(ContentPose::REST, time);
            } else {
                piece.from = ContentPose::away(plan.direction);
                piece.start = time;
            }
        }
        self.current = pieces;
        self.end = time + COUNTER_ROLL.duration;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::counter_text::tests::split;

    const MIDDLE: f64 = 0.2;
    const FINISH: f64 = 0.42;

    fn line(text: &str, count: &str, origin: f64) -> CounterLine {
        let segments = split(text, count);
        let mut edges = vec![0.];
        for segment in &segments {
            edges.push(edges[edges.len() - 1] + 10. * segment.text.chars().count() as f64);
        }
        CounterLine::new(segments, edges, origin).unwrap()
    }

    fn whole(text: &str) -> CounterLine {
        line(text, text, 0.)
    }

    fn roll(from: &str, to: &str, reversed: bool) -> CounterRoll {
        let mut roll = CounterRoll::new(whole(from));
        roll.change(whole(to), reversed, 0.);
        roll
    }

    fn moving(roll: &CounterRoll, time: f64) -> Vec<(String, ContentPose)> {
        roll.glyphs(time)
            .filter(|g| g.pose != ContentPose::REST)
            .map(|g| (g.text.to_owned(), g.pose))
            .collect()
    }

    fn text(roll: &CounterRoll, time: f64) -> String {
        roll.glyphs(time).map(|g| g.text).collect()
    }

    fn last(text: &str) -> String {
        text.chars().last().unwrap().to_string()
    }

    #[test]
    fn only_different_digits_move_in_the_direction_of_the_change() {
        for (from, to, reversed, direction) in [
            ("1,234", "1,235", false, 1.),
            ("1,235", "1,234", false, -1.),
            ("0:09", "0:08", true, 1.),
            ("-5", "-4", false, 1.),
        ] {
            let roll = roll(from, to, reversed);
            let start = moving(&roll, 0.);
            assert_eq!(start.len(), 1, "{to}");
            assert_eq!(start[0].0, last(to));
            assert_eq!(start[0].1, ContentPose { offset: 0.6 * direction, scale: 0.3, opacity: 0. });
            let half = moving(&roll, MIDDLE);
            assert_eq!([&half[0].0, &half[1].0], [&last(from), &last(to)]);
            assert!(half[0].1.offset * direction < 0.);
            assert!(half[1].1.offset * direction > 0.);
            assert!((half[0].1.opacity + half[1].1.opacity - 1.).abs() < 1e-9);
            assert!(roll.is_running(MIDDLE));
            assert!(!roll.is_running(FINISH));
            assert_eq!(text(&roll, FINISH), to);
            assert!(moving(&roll, FINISH).is_empty());
        }
    }

    #[test]
    fn a_fraction_without_an_integer_digit_rolls_in_numeric_order() {
        for (low, high) in [
            (".9", "1"),
            (",9", "1"),
            (".9K", "1K"),
            ("−1", "−.9"),
            ("-1", "-,9"),
            (".125", ".6"),
            ("-.9", "-.125"),
            (",125", ",6"),
            ("-,9", "-,125"),
        ] {
            for (from, to, sign) in [(low, high, 1.), (high, low, -1.)] {
                let mut label = CounterRoll::new(line(&format!("Total: {from}%"), from, 0.));
                label.change(line(&format!("Total: {to}%"), to, 0.), false, 0.);
                assert!(moving(&label, 0.).last().unwrap().1.offset * sign > 0., "{from} {to}");
                assert_eq!(text(&label, FINISH), format!("Total: {to}%"));
            }
        }
        for mark in [".", ","] {
            let mut label = CounterRoll::new(line(&format!("{mark}9"), "9", 0.));
            label.change(whole("1"), false, 0.);
            assert!(moving(&label, 0.).last().unwrap().1.offset < 0.);
            let version = roll(&format!("v{mark}9"), "v1", false);
            assert!(moving(&version, 0.).last().unwrap().1.offset < 0.);
        }
    }

    #[test]
    fn a_localized_decimal_separator_keeps_the_direction() {
        for (low, high) in [
            ("١٫٩٪\u{61C}", "٢٪\u{61C}"),
            ("۱٫۹", "۲"),
            ("٩٩٩٫٩", "١٬٠٠٠"),
            ("−٢", "−١٫٩"),
            ("١٫١١", "١٫٢"),
            ("٫٩", "١"),
            ("−١", "−٫٩"),
            ("−٫٩", "−٫١"),
        ] {
            for (from, to, sign) in [(low, high, 1.), (high, low, -1.)] {
                let mut label = CounterRoll::new(line(&format!("= {from}!"), from, 0.));
                label.change(line(&format!("= {to}!"), to, 0.), false, 0.);
                assert!(moving(&label, 0.).last().unwrap().1.offset * sign > 0., "{from} {to}");
                let reversed = roll(from, to, true);
                assert!(moving(&reversed, 0.).last().unwrap().1.offset * sign < 0.);
                assert_eq!(text(&reversed, FINISH), to);
            }
        }
        for prefix in ["٫", "A −٫"] {
            let mut count = CounterRoll::new(line(&format!("{prefix}٩"), "٩", 0.));
            count.change(line(&format!("{prefix}١٠"), "١٠", 0.), false, 0.);
            assert!(moving(&count, 0.).last().unwrap().1.offset > 0.);
        }
    }

    #[test]
    fn kept_characters_glide_to_their_new_places() {
        let mut roll = CounterRoll::new(line("9 new", "9", 45.));
        roll.change(line("10 new", "10", 40.), false, 0.);
        let place = |time| roll.glyphs(time).find(|g| g.text == " new").unwrap().x;
        assert!((place(0.) + 40. - 55.).abs() < 1e-9);
        assert!((15.0..20.).contains(&place(0.15)));
        assert!((place(FINISH) - 20.).abs() < 1e-9);
    }

    #[test]
    fn a_change_during_a_roll_continues_from_the_shown_pose() {
        let sorted = |mut found: Vec<(String, ContentPose)>| {
            found.sort_by(|a, b| a.0.cmp(&b.0));
            found
        };
        let mut back = roll("18", "19", false);
        let before = sorted(moving(&back, MIDDLE));
        back.change(whole("18"), false, MIDDLE);
        assert_eq!(before, sorted(moving(&back, MIDDLE)));
        assert_eq!(text(&back, MIDDLE + FINISH), "18");

        let mut quick = roll("18", "19", false);
        let arriving = moving(&quick, MIDDLE).pop().unwrap();
        quick.change(whole("20"), false, MIDDLE);
        let replaced = moving(&quick, MIDDLE).pop().unwrap();
        assert_eq!(replaced.0, "0");
        assert_eq!(replaced.1, arriving.1);
        assert_eq!(text(&quick, MIDDLE + FINISH), "20");
    }

    #[test]
    fn an_empty_counter_does_not_roll_in() {
        let mut roll = CounterRoll::new(whole(""));
        roll.change(whole("5"), false, 0.);
        assert!(!roll.is_running(0.));
        assert_eq!(roll.glyphs(0.).map(|g| g.pose).collect::<Vec<_>>(), [ContentPose::REST]);
        roll.change(whole(""), false, 1.);
        assert_eq!(text(&roll, 1.), "5");
        assert!(roll.glyphs(2.).next().is_none());
    }

    #[test]
    fn slide_uses_the_measured_width_even_when_the_last_edge_is_shorter() {
        let line = CounterLine::with_width(split("8", "8"), vec![0., 8.], 12., 12.).unwrap();
        let mut roll = CounterRoll::new(line);
        roll.change(CounterLine::new(split("8", "8"), vec![0., 8.], 0.).unwrap(), false, 0.);
        assert_eq!(roll.glyphs(0.).next().unwrap().x, 12.);
        assert_eq!(slide(12., 0., 12.), Some(12.));
        assert_eq!(slide(13., 0., 12.), None);
        assert_eq!(slide(0., 0., 12.), None);
    }

    #[test]
    fn a_changed_copy_leaves_the_original_roll_running() {
        let original = roll("8", "9", false);
        let mut copy = original.clone();
        copy.change(whole("7"), false, 0.1);
        assert_eq!(text(&original, 1.), "9");
        assert_eq!(text(&copy, 1.), "7");
        assert!(!original.is_running(0.45));
        assert!(copy.is_running(0.45));
    }

    #[test]
    fn a_leading_point_can_be_a_literal_or_a_fraction() {
        let mut old = glyphs(".9", false);
        let next = glyphs("1", false);
        assert_eq!(Plan::new(&old, &[], &next, true, false).direction, 1.);
        old[0].segment.separator = false;
        assert_eq!(Plan::new(&old, &[], &next, true, false).direction, -1.);
    }

    #[test]
    fn revival_needs_the_same_height_and_an_animated_change() {
        let old = glyphs("9", true);
        let next = glyphs("8", false);
        let mut leaving = glyphs("8", true);
        assert_eq!(Plan::new(&old, &leaving, &next, false, false).steps, [Step::Enter(Some(0))]);
        leaving[0].y = 0.5;
        assert_eq!(Plan::new(&old, &leaving, &next, true, false).steps, [Step::Keep(0)]);
    }

    fn glyphs(text: &str, animates: bool) -> Vec<Planned> {
        split(text, text)
            .into_iter()
            .enumerate()
            .map(|(i, segment)| Planned {
                segment,
                x: i as f64 * 8.,
                y: 0.,
                animates,
            })
            .collect()
    }

    fn plan(old: &[Planned], next: &str, leaving: Vec<Planned>, reversed: bool) -> Plan {
        Plan::new(old, &leaving, &glyphs(next, false), true, reversed)
    }

    #[test]
    fn only_the_changed_digit_rolls() {
        let up = plan(&glyphs("18", false), "19", vec![], false);
        assert_eq!(up.steps, [Step::Keep(0), Step::Enter(Some(1))]);
        assert_eq!(up.direction, 1.);
        assert_eq!(plan(&glyphs("19", false), "18", vec![], false).direction, -1.);
        assert_eq!(plan(&glyphs("19", false), "18", vec![], true).direction, 1.);
        let shorter = plan(&glyphs("100", false), "99", vec![], false);
        assert_eq!(shorter.removed, [0]);
        assert_eq!(shorter.steps, [Step::Enter(Some(1)), Step::Enter(Some(2))]);
        let longer = plan(&glyphs("99", false), "100", vec![], false);
        assert_eq!(longer.steps, [Step::Enter(None), Step::Enter(Some(0)), Step::Enter(Some(1))]);
    }

    #[test]
    fn a_rolling_digit_takes_the_next_text_in_place() {
        assert_eq!(plan(&glyphs("18", true), "19", vec![], false).steps, [Step::Keep(0), Step::Keep(1)]);
    }

    #[test]
    fn a_digit_that_still_leaves_comes_back_at_its_place() {
        let old = glyphs("19", true);
        let eight = glyphs("18", true).pop().unwrap();
        let seven = glyphs("7", true).pop().unwrap();
        let steps = |leaving| plan(&old, "18", leaving, false).steps;
        assert_eq!(steps(vec![seven, eight.clone()]), [Step::Keep(0), Step::Revive(1, Some(1))]);
        let gone = Planned { animates: false, ..eight.clone() };
        assert_eq!(steps(vec![gone]), [Step::Keep(0), Step::Keep(1)]);
        let near = Planned { x: eight.x + 0.005, ..eight.clone() };
        assert_eq!(steps(vec![near]), [Step::Keep(0), Step::Revive(0, Some(1))]);
        let far = Planned { x: eight.x + 1.005, ..eight };
        assert_eq!(steps(vec![far]), [Step::Keep(0), Step::Keep(1)]);
    }
}
