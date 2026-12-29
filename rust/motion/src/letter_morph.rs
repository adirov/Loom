use crate::{Curve, CurveKind};
use std::ops::Range;

pub const MAX_LETTERS: usize = 600;
const MAX_BANDS: usize = 160;
const SAME: f64 = 0.01;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Letter {
    pub bytes: Range<usize>,
    pub line: usize,
    pub left: f64,
    pub width: f64,
    pub center: f64,
    pub height: f64,
    pub baseline: f64,
    pub style: u64,
}

impl Letter {
    pub fn middle(&self) -> f64 {
        self.left + self.width / 2.
    }

    fn looks_like(&self, other: &Self) -> bool {
        self.style == other.style
            && (self.width - other.width).abs() < SAME
            && (self.height - other.height).abs() < SAME
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub bytes: Range<usize>,
    pub from: [f64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub opacity: f64,
}

impl Pose {
    pub const REST: Self = Self { x: 0., y: 0., scale: 1., opacity: 1. };

    fn mixed(self, to: Self, travel: f64, fade: f64) -> Self {
        Self {
            x: self.x + (to.x - self.x) * travel,
            y: self.y + (to.y - self.y) * travel,
            scale: self.scale + (to.scale - self.scale) * travel,
            opacity: self.opacity + (to.opacity - self.opacity) * fade,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shown {
    Old(usize),
    New(usize),
    Kept(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub shown: Shown,
    pub pose: Pose,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Change {
    pub shift: [f64; 2],
    pub curve: Option<Curve>,
    pub recolors: bool,
}

pub struct Track {
    pub shown: Shown,
    pub from: Pose,
    pub to: Pose,
    pub travel: Curve,
    pub fade: Curve,
}

pub struct Morph {
    tracks: Vec<Track>,
    starts: [usize; 3],
    duration: f64,
}

#[derive(Clone, Copy)]
struct Timing {
    duration: f64,
    settle: f64,
    fades: f64,
}

impl Timing {
    fn new(curve: Option<Curve>) -> Self {
        let duration = curve.map_or(0.32, |c| c.duration).max(0.15).min(0.6);
        let settle = match curve {
            None => duration,
            Some(Curve { kind: CurveKind::Spring { .. }, duration: spring, .. }) => duration.max(spring),
            Some(c) => c.duration + c.delay,
        };
        Self { duration, settle, fades: duration.max(0.32) }
    }

    fn fade_out(self) -> f64 {
        self.fades * 0.35
    }

    fn fade_in(self) -> f64 {
        self.fades * 0.55
    }

    fn lead(self) -> f64 {
        self.fades * 0.3
    }

    fn step(self, lines: usize) -> f64 {
        if lines > 1 { (self.fades * 0.4 / (lines - 1) as f64).min(0.025) } else { 0. }
    }
}

fn band_step(bands: usize) -> f64 {
    if bands > 1 { (0.3 / (bands - 1) as f64).min(0.03) } else { 0. }
}

fn bands_end(bands: usize) -> f64 {
    if bands > 0 { 0.1 + (bands - 1) as f64 * band_step(bands) + 0.22 } else { 0. }
}

fn ease(duration: f64, delay: f64) -> Curve {
    Curve::new(CurveKind::Bezier([0.22, 1., 0.36, 1.]), duration, delay)
}

fn fade(duration: f64, delay: f64) -> Curve {
    Curve::named("easeOut", duration, delay)
}

pub fn fills(curve: Option<Curve>) -> [f64; 3] {
    let timing = Timing::new(curve);
    [timing.fade_out(), timing.lead(), timing.fade_in()]
}

pub fn one_line(curve: Option<Curve>) -> f64 {
    let timing = Timing::new(curve);
    timing.settle.max(timing.lead() + timing.fade_in())
}

impl Morph {
    pub fn letters(
        old: &[Letter],
        new: &[Letter],
        hits: &[Option<usize>],
        kept: Option<&[Part]>,
        change: Change,
        shown: impl Fn(usize) -> Pose,
    ) -> Option<Self> {
        if kept.is_none() && (old.is_empty() || new.is_empty()) || old.len() + new.len() > MAX_LETTERS {
            return None;
        }
        let (first, lines) = if kept.is_some() {
            let all = || old.iter().chain(new).map(|letter| letter.line);
            all().min().zip(all().max()).map_or((0, 1), |(first, last)| (first, last - first + 1))
        } else {
            let count = |letters: &[Letter]| letters.last().map_or(1, |letter| letter.line + 1);
            (0, count(old).max(count(new)))
        };
        let timing = Timing::new(change.curve);
        let step = timing.step(lines);
        let late = |letter: &Letter| letter.line.saturating_sub(first) as f64 * step;
        let travel = change.curve.unwrap_or_else(|| ease(timing.duration, 0.));
        let crossfade = fade(timing.duration, 0.);
        let mut moved = keep(kept.unwrap_or_default(), travel);
        let (mut leaving, mut ghosts, mut entering) = (Vec::new(), Vec::new(), Vec::new());
        let mut taken = vec![false; new.len()];
        let mut duration = timing.settle;
        let [sx, sy] = change.shift;
        for (i, letter) in old.iter().enumerate() {
            let known = shown(i);
            let Some(j) = hits.get(i).copied().flatten().filter(|&j| !taken[j]) else {
                let from = Pose { x: known.x + sx, y: known.y + sy, ..known };
                let (length, delay) = (timing.fade_out(), late(letter));
                leaving.push(Track {
                    shown: Shown::Old(i),
                    from,
                    to: Pose { x: from.x, y: from.y - 2., scale: 0.82, opacity: 0. },
                    travel: ease(length, delay),
                    fade: fade(length, delay),
                });
                duration = duration.max(length + lines.saturating_sub(1) as f64 * step);
                continue;
            };
            taken[j] = true;
            let target = &new[j];
            let [dx, dy] = [target.left - letter.left, target.baseline - letter.baseline];
            let ghost = change.recolors || !letter.looks_like(target);
            moved.push(Track {
                shown: Shown::New(j),
                from: Pose { x: sx - dx + known.x, y: sy - dy + known.y, scale: known.scale, opacity: if ghost { 0. } else { known.opacity } },
                to: Pose::REST,
                travel,
                fade: crossfade,
            });
            if ghost {
                ghosts.push(Track {
                    shown: Shown::Old(i),
                    from: Pose { x: sx + known.x, y: sy + known.y, ..known },
                    to: Pose { x: dx, y: dy, scale: 1., opacity: 0. },
                    travel,
                    fade: crossfade,
                });
            }
        }
        for (j, letter) in new.iter().enumerate().filter(|&(j, _)| !taken[j]) {
            let (length, delay) = (timing.fade_in(), timing.lead() + late(letter));
            entering.push(Track {
                shown: Shown::New(j),
                from: Pose { x: 0., y: 3., scale: 0.88, opacity: 0. },
                to: Pose::REST,
                travel: ease(length, delay),
                fade: fade(length, delay),
            });
            duration = duration.max(delay + length);
        }
        let mut starts = [leaving.len(); 3];
        for (start, tracks) in starts.iter_mut().zip([&mut ghosts, &mut moved, &mut entering]) {
            *start = leaving.len();
            leaving.append(tracks);
        }
        Some(Self { tracks: leaving, starts, duration })
    }

    pub fn lines(old: usize, new: usize, kept: &[Part], change: Change) -> Self {
        let bands = old.max(new);
        let step = band_step(bands);
        let timing = Timing::new(change.curve);
        let [x, y] = change.shift;
        let mut tracks: Vec<_> = (0..old)
            .map(|band| Track {
                shown: Shown::Old(band),
                from: Pose { x, y, ..Pose::REST },
                to: Pose { x, y: y - 3., scale: 1., opacity: 0. },
                travel: ease(0.14, band as f64 * step),
                fade: fade(0.14, band as f64 * step),
            })
            .collect();
        tracks.extend(keep(kept, change.curve.unwrap_or_else(|| ease(timing.duration, 0.))));
        tracks.extend((0..new).map(|band| {
            let delay = 0.1 + band as f64 * step;
            Track {
                shown: Shown::New(band),
                from: Pose { x: 0., y: 3., scale: 1., opacity: 0. },
                to: Pose::REST,
                travel: ease(0.22, delay),
                fade: fade(0.22, delay),
            }
        }));
        let end = bands_end(bands);
        Self { tracks, starts: [old, old, old + kept.len()], duration: if kept.is_empty() { end } else { timing.settle.max(end) } }
    }

    pub fn crossfade() -> Self {
        let (duration, from) = (0.22, Pose { opacity: 0., ..Pose::REST });
        let fade = fade(duration, 0.);
        Self { tracks: vec![Track { shown: Shown::New(0), from, to: Pose::REST, travel: fade, fade }], starts: [0; 3], duration }
    }

    pub fn duration(&self) -> f64 {
        self.duration
    }

    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    pub fn role(&self, track: usize) -> usize {
        self.starts.partition_point(|&start| start <= track)
    }

    pub fn steps(&self, elapsed: f64) -> impl Iterator<Item = Step> + '_ {
        let mut last = None;
        self.tracks.iter().filter_map(move |track| {
            let (travel, fade) = match last {
                Some((travel, fade, at)) if travel == track.travel && fade == track.fade => at,
                _ => (track.travel.progress(elapsed), track.fade.progress(elapsed)),
            };
            last = Some((track.travel, track.fade, (travel, fade)));
            let pose = track.from.mixed(track.to, travel, fade);
            (pose.opacity > 0.).then_some(Step { shown: track.shown, pose })
        })
    }
}

fn keep(parts: &[Part], travel: Curve) -> Vec<Track> {
    parts
        .iter()
        .enumerate()
        .map(|(index, part)| Track {
            shown: Shown::Kept(index),
            from: Pose { x: part.from[0], y: part.from[1], ..Pose::REST },
            to: Pose::REST,
            travel,
            fade: travel,
        })
        .collect()
}

pub fn band_groups(lines: Range<usize>) -> impl Iterator<Item = Range<usize>> {
    let group = lines.len().div_ceil(MAX_BANDS).max(1);
    lines.clone().step_by(group).map(move |first| first..lines.end.min(first + group))
}

pub fn is_same_offset(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < SAME && (a[1] - b[1]).abs() < SAME
}

pub fn changed_lines(
    old: &[Range<usize>],
    new: &[Range<usize>],
    window: [&Range<usize>; 2],
) -> [Range<usize>; 2] {
    let head = old
        .iter()
        .zip(new)
        .take_while(|(a, b)| a == b && a.end <= window[0].start)
        .count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| {
            a.start >= window[0].end
                && b.start + window[0].end == a.start + window[1].end
                && b.end + window[0].end == a.end + window[1].end
        })
        .count();
    [head..old.len() - tail, head..new.len() - tail]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(shown: &str, x: f64, style: u64) -> Vec<Letter> {
        let letter = |(at, letter): (usize, char)| Letter {
            bytes: at..at + letter.len_utf8(),
            left: x + at as f64 * 10.,
            width: 10.,
            center: 10.,
            height: 20.,
            baseline: 15.,
            style,
            ..Letter::default()
        };
        shown.char_indices().filter(|(_, letter)| *letter != ' ').map(letter).collect()
    }

    fn first(count: usize, of: usize) -> Vec<Option<usize>> {
        (0..of).map(|index| (index < count).then_some(index)).collect()
    }

    fn morph(old: &[Letter], new: &[Letter], hits: &[Option<usize>], change: Change) -> Morph {
        Morph::letters(old, new, hits, None, change, |_| Pose::REST).unwrap()
    }

    fn at(morph: &Morph, elapsed: f64) -> Vec<Step> {
        morph.steps(elapsed).collect()
    }

    fn moved(x: f64, y: f64) -> Pose {
        Pose { x, y, ..Pose::REST }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn timing_follows_the_curve_within_its_limits() {
        let plain = Timing::new(None);
        assert_eq!([plain.duration, plain.settle], [0.32; 2]);
        assert!(close(plain.lead(), 0.096));
        let short = Timing::new(Some(Curve::named("linear", 0.05, 0.2)));
        assert_eq!(short.duration, 0.15);
        assert!(close(short.settle, 0.25));
        assert_eq!(short.fade_out(), plain.fade_out());
        assert_eq!(Timing::new(Some(Curve::named("linear", 3., 0.))).duration, 0.6);
        assert_eq!([plain.step(1), plain.step(2)], [0., 0.025]);
        assert!(close(plain.step(129), 0.001));
    }

    #[test]
    fn bands_start_one_after_another_and_end_together_with_the_last_one() {
        assert_eq!(bands_end(0), 0.);
        assert!(close(bands_end(1), 0.32));
        assert_eq!(band_step(2), 0.03);
        assert!(close(bands_end(101), 0.62));
    }

    #[test]
    fn a_kept_letter_moves_and_the_rest_fade() {
        let letter = |left, line, width, style| Letter {
            left,
            line,
            width,
            height: 10.,
            baseline: line as f64 * 20.,
            style,
            ..Letter::default()
        };
        let old = [letter(0., 0, 8., 0), letter(10., 0, 8., 0), letter(0., 1, 8., 0)];
        let new = [letter(30., 0, 8., 0), letter(40., 1, 8., 0)];
        let change = Change { shift: [1., 2.], ..Change::default() };
        let plan = morph(&old, &new, &[Some(0), Some(0), None], change);
        let tracks = |shown: Shown| plan.tracks.iter().filter(move |track| track.shown == shown).collect::<Vec<_>>();
        assert_eq!(plan.tracks.len(), 4);
        assert_eq!(tracks(Shown::New(0))[0].from, moved(-29., 2.));
        assert_eq!(tracks(Shown::Old(1))[0].fade.delay, 0.);
        assert_eq!(tracks(Shown::Old(2))[0].fade.delay, 0.025);
        assert!(close(tracks(Shown::New(1))[0].fade.delay, 0.096 + 0.025));
        assert!(close(plan.duration(), 0.32));
        for (width, style, is_ghost) in [(8., 0, false), (8., 1, true), (9., 0, true)] {
            let steps = morph(&old[..1], &[letter(20., 0, width, style)], &[Some(0)], Change::default()).tracks.len();
            assert_eq!(steps, if is_ghost { 2 } else { 1 });
        }
        let shift = Change { shift: [0., 3.], ..Change::default() };
        let ghost = &morph(&old[..1], &[letter(20., 0, 9., 0)], &[Some(0)], shift).tracks[0];
        assert_eq!(ghost.shown, Shown::Old(0));
        assert_eq!([4. + ghost.from.x, 5. + ghost.from.y], [4., 8.]);
        assert_eq!([4. + ghost.to.x, 5. + ghost.to.y], [24., 5.]);
        let recolored = Change { recolors: true, ..Change::default() };
        assert_eq!(morph(&old[..1], &old[..1], &[Some(0)], recolored).tracks.len(), 2);
    }

    #[test]
    fn delays_count_from_the_first_edited_line() {
        let on = |line| [Letter { line, width: 10., ..Letter::default() }];
        let plan = Morph::letters(&on(7), &on(8), &[None], Some(&[]), Change::default(), |_| Pose::REST).unwrap();
        assert_eq!(plan.tracks[0].fade.delay, 0.);
        assert!(close(plan.tracks[1].fade.delay, 0.121));
    }

    #[test]
    fn kept_letters_stay_visible_while_only_the_new_ones_fade_in() {
        let [old, new] = ["Follow", "Following"].map(|shown| text(shown, 0., 0));
        let plan = morph(&old, &new, &first(6, 6), Change { shift: [12., 0.], ..Change::default() });
        let start = at(&plan, 0.);
        assert_eq!(start.len(), 6);
        assert!(start.iter().enumerate().all(|(i, step)| step.shown == Shown::New(i) && step.pose == moved(12., 0.)));
        let middle = at(&plan, 0.15);
        assert_eq!(middle.len(), 9);
        assert!(middle[..6].iter().all(|step| step.pose.opacity == 1. && step.pose.x > 0. && step.pose.x < 12.));
        assert!(middle[6..].iter().all(|step| {
            let Pose { y, scale, opacity, .. } = step.pose;
            opacity > 0. && opacity < 1. && y > 0. && scale < 1.
        }));
        assert!((0.31..0.33).contains(&plan.duration()));
        assert!(at(&plan, 0.33).iter().all(|step| step.pose == Pose::REST));
    }

    #[test]
    fn removed_letters_leave_from_their_old_place() {
        let [old, new] = ["Following", "Follow"].map(|shown| text(shown, 0., 0));
        let plan = morph(&old, &new, &first(6, 9), Change { shift: [-6., 4.], ..Change::default() });
        let leaving = |elapsed| {
            let mut steps = at(&plan, elapsed);
            steps.retain(|step| matches!(step.shown, Shown::Old(_)));
            steps
        };
        assert_eq!(leaving(0.).iter().map(|step| step.shown).collect::<Vec<_>>(), [6, 7, 8].map(Shown::Old));
        assert!(leaving(0.).iter().all(|step| step.pose == moved(-6., 4.)));
        assert!(leaving(0.06).iter().all(|step| step.pose.y < 4. && step.pose.scale < 1. && step.pose.opacity < 1.));
        assert!(leaving(0.12).is_empty());
    }

    #[test]
    fn a_replaced_letter_is_gone_before_the_new_one_is_there() {
        let plan = morph(&text("1", 0., 0), &text("2", 0., 0), &[None], Change::default());
        let opacity = |shown, elapsed| at(&plan, elapsed).iter().find(|step| step.shown == shown).map_or(0., |step| step.pose.opacity);
        assert_eq!(opacity(Shown::Old(0), 0.), 1.);
        assert_eq!(opacity(Shown::New(0), 0.08), 0.);
        assert!((0.0..1.).contains(&opacity(Shown::Old(0), 0.08)));
        assert_eq!(opacity(Shown::Old(0), 0.18), 0.);
        assert!(opacity(Shown::New(0), 0.18) > 0.);
    }

    #[test]
    fn a_letter_of_another_style_crossfades_on_its_way() {
        let steps = at(&morph(&text("a", 0., 0), &text("a", 20., 1), &[Some(0)], Change::default()), 0.05);
        assert_eq!([steps[0].shown, steps[1].shown], [Shown::Old(0), Shown::New(0)]);
        assert!(close(steps[0].pose.opacity + steps[1].pose.opacity, 1.));
        assert!(close(steps[0].pose.x - 20., steps[1].pose.x));
    }

    #[test]
    fn delayed_lines_and_restyled_letters_keep_their_own_timing_and_order() {
        let lines = |style| -> Vec<_> {
            (0..6)
                .map(|index| Letter {
                    line: index / 2,
                    left: (index % 2 * 10) as f64,
                    width: 10.,
                    height: 20.,
                    baseline: (index / 2 * 20 + 15) as f64,
                    style,
                    ..Letter::default()
                })
                .collect()
        };
        let change = Change { curve: Some(ease(0.32 * 0.35, 0.05)), ..Change::default() };
        let hits = [None, None, Some(2), Some(3), None, None];
        let plan = morph(&lines(0), &lines(1), &hits, change);
        let restyled = morph(&text("cd", 0., 0), &text("cd", 0., 1), &first(2, 2), change);
        let steps = at(&plan, 0.125);
        let shown: Vec<_> = steps.iter().map(|step| step.shown).collect();
        assert_eq!(shown[..4], [4, 5, 2, 3].map(Shown::Old));
        assert_eq!(shown[4..], [2, 3, 0, 1].map(Shown::New));
        let poses = |steps: &[Step]| steps.iter().map(|step| step.pose).collect::<Vec<_>>();
        assert_eq!(poses(&steps[2..6]), poses(&at(&restyled, 0.125)));
        let later: Vec<_> = at(&plan, 0.18).iter().map(|step| step.shown).collect();
        assert_eq!(later, [2, 3, 0, 1, 4, 5].map(Shown::New));
    }

    #[test]
    fn an_interrupted_morph_goes_on_from_the_shown_letters() {
        let [follow, following, follows] = ["Follow", "Following", "Follows"].map(|shown| text(shown, 0., 0));
        let running = morph(&follow, &following, &first(6, 6), Change { shift: [12., 0.], ..Change::default() });
        let shown = at(&running, 0.12);
        let pose = |index: usize| shown[index].pose;
        let next = Morph::letters(&following, &follows, &first(6, 9), None, Change::default(), pose).unwrap();
        for step in at(&next, 0.) {
            let (Shown::Old(index) | Shown::New(index) | Shown::Kept(index)) = step.shown;
            assert_eq!(step.pose, shown[index].pose);
        }
        assert_eq!(at(&next, 0.).len(), 9);
    }

    #[test]
    fn interrupted_morph_keeps_in_flight_glyph_offset_and_fade() {
        let one = |left, baseline, style| [Letter { left, baseline, width: 8., height: 10., style, ..Letter::default() }];
        let plan = |new: &[Letter], hits: &[Option<usize>], shift, known| {
            let change = Change { shift, ..Change::default() };
            Morph::letters(&one(0., 0., 0), new, hits, None, change, |_| known).unwrap().tracks
        };
        let returned = &plan(&one(0., 0., 0), &[Some(0)], [-0.32, 0.], moved(0.32, 0.))[0];
        assert_eq!(returned.from, Pose::REST);

        let mid = Pose { x: 4., y: -1., scale: 0.94, opacity: 0.5 };
        let near = |track: &Track, travel, fade, [x, y, scale, opacity]: [f64; 4]| {
            let pose = track.from.mixed(track.to, travel, fade);
            assert!([pose.x - x, pose.y - y, pose.scale - scale, pose.opacity - opacity].iter().all(|gap| gap.abs() < 1e-12));
        };
        near(&plan(&one(0., 0., 0), &[None], [1., 2.], mid)[0], 0.5, 0.25, [5., 0., 0.88, 0.375]);
        near(&plan(&one(-2., 4., 1), &[Some(0)], [1., 2.], mid)[0], 0.5, 0.4, [1.5, 2.5, 0.97, 0.3]);
    }

    #[test]
    fn the_animation_of_the_view_moves_the_letters() {
        let change = Change { shift: [10., 0.], curve: Some(Curve::named("linear", 0.4, 0.1)), ..Change::default() };
        let plan = morph(&text("ab", 0., 0), &text("ab c", 0., 0), &first(2, 2), change);
        assert_eq!(at(&plan, 0.1)[0].pose.x, 10.);
        assert!(close(at(&plan, 0.3)[0].pose.x, 5.));
        assert!((0.49..0.51).contains(&plan.duration()));
    }

    #[test]
    fn empty_and_very_long_texts_do_not_morph() {
        let starts = |old: usize, new: usize| {
            let [a, b] = [old, new].map(|count| text(&"a".repeat(count), 0., 0));
            Morph::letters(&a, &b, &first(0, old), None, Change::default(), |_| Pose::REST).is_some()
        };
        assert!(!starts(0, 1) && !starts(1, 0) && !starts(300, 301));
        assert!(starts(300, 300));
    }

    #[test]
    fn only_the_window_of_a_long_text_changes() {
        let letters = |bytes: Range<usize>| -> Vec<_> {
            bytes.map(|at| Letter { bytes: at..at + 1, line: 3, left: at as f64 * 10., width: 10., height: 20., baseline: 75., ..Letter::default() }).collect()
        };
        let kept = [Part { bytes: 0..700, from: [0., 4.] }, Part { bytes: 707..1407, from: [-20., 4.] }];
        let change = Change { shift: [0., 4.], ..Change::default() };
        let plan = Morph::letters(&letters(701..704), &letters(701..706), &[None; 3], Some(&kept), change, |_| Pose::REST).unwrap();
        let start = at(&plan, 0.);
        assert_eq!(start[..3].iter().map(|step| step.shown).collect::<Vec<_>>(), [0, 1, 2].map(Shown::Old));
        assert_eq!(start[3..], [
            Step { shown: Shown::Kept(0), pose: moved(0., 4.) },
            Step { shown: Shown::Kept(1), pose: moved(-20., 4.) },
        ]);
        for elapsed in [0., 0.1, 1.] {
            let steps = at(&plan, elapsed);
            let kept = steps.iter().filter(|step| matches!(step.shown, Shown::Kept(_)));
            assert_eq!(kept.filter(|step| step.pose.opacity == 1.).count(), 2);
        }
        assert_eq!(at(&plan, 1.).len(), 7);
        assert!(at(&plan, 1.).iter().all(|step| step.pose == Pose::REST) && plan.duration() < 1.);
    }

    #[test]
    fn lines_leave_and_enter_from_the_top() {
        let plan = Morph::lines(3, 5, &[], Change { shift: [6., 0.], ..Change::default() });
        let start = at(&plan, 0.);
        assert_eq!(start.iter().map(|step| step.pose).collect::<Vec<_>>(), [moved(6., 0.); 3]);
        let steps = at(&plan, 0.16);
        let shown: Vec<_> = steps.iter().map(|step| step.shown).collect();
        assert_eq!(shown, [Shown::Old(1), Shown::Old(2), Shown::New(0), Shown::New(1)]);
        assert!(steps[2].pose.opacity > steps[3].pose.opacity && steps[2].pose.y < steps[3].pose.y);
        assert!((0.43..0.45).contains(&plan.duration()));
        assert!(at(&plan, 0.45).iter().all(|step| step.pose == Pose::REST));
    }

    #[test]
    fn text_morph_bands_keep_their_scale_and_stagger() {
        let steps = at(&Morph::lines(2, 2, &[], Change::default()), 0.12);
        let find = |shown| steps.iter().find(|step| step.shown == shown).map(|step| step.pose);
        assert_eq!(find(Shown::Old(0)).unwrap().scale, 1.);
        assert!(find(Shown::Old(0)).unwrap().opacity > 0.);
        assert!(find(Shown::New(0)).unwrap().opacity > 0.);
        assert_eq!(find(Shown::New(1)), None);
    }

    #[test]
    fn only_the_edited_lines_and_bounded_groups_are_replaced() {
        let changed = changed_lines(&[0..4, 4..8, 8..12], &[0..4, 4..10, 10..14], [&(5..7), &(5..9)]);
        assert_eq!(changed, [1..2, 1..2]);
        assert_eq!(band_groups(0..320).count(), MAX_BANDS);
        assert_eq!(band_groups(0..320).last(), Some(318..320));
        assert_eq!(band_groups(2..2).count(), 0);
        assert!(is_same_offset([1., 2.], [1.005, 2.]) && !is_same_offset([1., 2.], [1., 2.02]));
    }
}
