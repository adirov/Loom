use crate::text_tools::LoomTextWindow;
use loom_motion::{
    Curve, CurveKind,
    letter_morph::{Change, Letter, Morph, Part, Pose, Shown, Track, fills},
};
use loom_render::text_slices::{Edit, Line, Place, Raster, Side};
use loom_text_tools::{Window, pairs, pairs_in};
use std::{collections::HashMap, ops::Range};

pub(crate) type LoomTextMorphLine = Line;
pub(crate) type LoomTextMorphRaster = Raster;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LoomTextMorphSize {
    old_units: usize,
    new_units: usize,
    old_lines: usize,
    new_lines: usize,
    keeps_lines: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomTextMorphEdit {
    redrawn: LoomTextWindow,
    lines: LoomTextWindow,
    is_whole: bool,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LoomTextMorphSlice {
    place: u32,
    frame: [f64; 4],
    contents: [f64; 4],
    from: [f64; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LoomTextMorphLetter {
    unit: usize,
    line: usize,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    style: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LoomTextMorphPose {
    x: f64,
    y: f64,
    scale: f64,
    opacity: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LoomTextMorphTrack {
    role: u32,
    is_kept: bool,
    index: usize,
    from: LoomTextMorphPose,
    to: LoomTextMorphPose,
    eases: bool,
    travel: f64,
    travel_delay: f64,
    fade: f64,
    fade_delay: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LoomTextMorphChange {
    old_units: usize,
    new_units: usize,
    old_letters: usize,
    new_letters: usize,
    window: LoomTextWindow,
    mode: u32,
    shift: [f64; 2],
    duration: f64,
    delay: f64,
    recolors: bool,
    is_curved: bool,
    springs: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomTextMorphTiming {
    count: usize,
    total: f64,
    fills: [f64; 3],
}

impl From<Pose> for LoomTextMorphPose {
    fn from(Pose { x, y, scale, opacity }: Pose) -> Self {
        Self { x, y, scale, opacity }
    }
}

fn split<T>(items: &[T], old: usize, new: usize) -> Option<[&[T]; 2]> {
    let (a, b) = items.split_at_checked(old)?;
    (b.len() == new).then_some([a, b])
}

fn sides<'a>(
    units: &'a [u16],
    lines: &'a [Line],
    carets: Option<&'a [f64]>,
    size: LoomTextMorphSize,
    rasters: [Raster; 2],
) -> Option<[Side<'a>; 2]> {
    let [a, b] = split(units, size.old_units, size.new_units)?;
    let [c, d] = split(lines, size.old_lines, size.new_lines)?;
    let [e, f] = match carets {
        Some(carets) => split(carets, a.len() + c.len(), b.len() + d.len())?,
        None => [&[][..]; 2],
    };
    let sides = [
        Side { units: a, lines: c, carets: e, raster: rasters[0] },
        Side { units: b, lines: d, carets: f, raster: rasters[1] },
    ];
    sides.iter().all(Side::is_valid).then_some(sides)
}

pub(crate) fn edit(units: &[u16], lines: &[Line], size: LoomTextMorphSize) -> Option<LoomTextMorphEdit> {
    let [old, new] = sides(units, lines, None, size, [Raster::default(); 2])?;
    let Edit { redrawn, lines, is_whole, .. } = Edit::new(&old, &new, size.keeps_lines);
    let pair = |[old, new]: [Range<usize>; 2]| LoomTextWindow::from(Window { old, new });
    Some(LoomTextMorphEdit { redrawn: pair(redrawn), lines: pair(lines), is_whole })
}

pub(crate) fn slices(
    units: &[u16],
    lines: &[Line],
    carets: &[f64],
    size: LoomTextMorphSize,
    rasters: [Raster; 2],
    shift: [f64; 2],
    bands: bool,
    output: &mut [LoomTextMorphSlice],
) -> Option<usize> {
    if !lines.is_empty()
        && rasters.iter().any(|raster| {
            raster.width == 0
                || raster.height == 0
                || !raster.scale.is_finite()
                || raster.scale <= 0.
        })
    {
        return None;
    }
    let [old, new] = sides(units, lines, Some(carets), size, rasters)?;
    let edit = Edit::new(&old, &new, size.keeps_lines);
    let found = if bands { edit.bands(&old, &new, shift) } else { edit.slices(&old, &new, shift)? };
    let places = output.get_mut(..found.len())?;
    for (place, slice) in places.iter_mut().zip(&found) {
        let raster = &rasters[usize::from(slice.place != Place::Old)];
        *place = LoomTextMorphSlice {
            place: slice.place as u32,
            frame: slice.frame(raster),
            contents: slice.contents(raster),
            from: slice.from,
        };
    }
    Some(found.len())
}

impl LoomTextMorphLetter {
    fn letter(&self) -> Letter {
        Letter {
            line: self.line,
            left: self.x,
            width: self.width,
            height: self.height,
            baseline: self.y,
            style: self.style as u64,
            ..Letter::default()
        }
    }
}

pub(crate) fn tracks(
    units: &[u16],
    letters: &[LoomTextMorphLetter],
    kept: &[f64],
    change: LoomTextMorphChange,
    output: &mut [LoomTextMorphTrack],
) -> Option<LoomTextMorphTiming> {
    let [old, new] = split(units, change.old_units, change.new_units)?;
    if change.mode > 2 || kept.len() % 2 != 0 {
        return None;
    }
    if change.mode == 2 {
        let bands = change.old_letters.checked_add(change.new_letters)?;
        if !letters.is_empty() || bands.checked_add(kept.len() / 2)? > output.len() {
            return None;
        }
    }
    let kind = if change.springs {
        CurveKind::Spring { mass: 1., stiffness: 1., damping: 1., spring_duration: change.duration }
    } else {
        Curve::named("linear", 0., 0.).kind
    };
    let curve = change.is_curved.then(|| Curve::new(kind, change.duration, change.delay));
    let motion = Change { shift: change.shift, curve, recolors: change.recolors };
    let (shown, kept) = if change.mode == 0 {
        if !kept.is_empty() && kept.len() != change.old_letters.checked_mul(4)? {
            return None;
        }
        (kept, &[][..])
    } else {
        (&[][..], kept)
    };
    let parts: Vec<_> = kept.chunks_exact(2).map(|from| Part { bytes: 0..0, from: [from[0], from[1]] }).collect();
    let morph = if change.mode == 2 {
        Morph::lines(change.old_letters, change.new_letters, &parts, motion)
    } else {
        let [a, b] = split(letters, change.old_letters, change.new_letters)?;
        let found = if change.mode == 0 {
            pairs(old, new)
        } else {
            let window = Window::from(change.window);
            if window.old.start > window.old.end || window.old.end > old.len() || window.new.start > window.new.end || window.new.end > new.len() {
                return None;
            }
            pairs_in(old, new, &window)
        };
        let places: HashMap<_, _> = b.iter().enumerate().rev().map(|(index, letter)| (letter.unit, index)).collect();
        let hits: Vec<_> = a.iter().map(|letter| places.get(&found.get(letter.unit)?).copied()).collect();
        let [a, b] = [a, b].map(|side| side.iter().map(LoomTextMorphLetter::letter).collect::<Vec<_>>());
        Morph::letters(&a, &b, &hits, (change.mode == 1).then_some(&parts), motion, |i| {
            if shown.is_empty() {
                return Pose::REST;
            }
            let at = 4 * i;
            Pose { x: shown[at], y: shown[at + 1], scale: shown[at + 2], opacity: shown[at + 3] }
        })?
    };
    let places = output.get_mut(..morph.tracks().len())?;
    for (at, (place, track)) in places.iter_mut().zip(morph.tracks()).enumerate() {
        let &Track { shown, from, to, travel, fade } = track;
        let (Shown::Old(index) | Shown::New(index) | Shown::Kept(index)) = shown;
        *place = LoomTextMorphTrack {
            role: morph.role(at) as u32,
            is_kept: matches!(shown, Shown::Kept(_)),
            index,
            from: from.into(),
            to: to.into(),
            eases: Some(travel) != curve,
            travel: travel.duration,
            travel_delay: travel.delay,
            fade: fade.duration,
            fade_delay: fade.delay,
        };
    }
    Some(LoomTextMorphTiming { count: morph.tracks().len(), total: morph.duration(), fills: fills(curve) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMPTY: LoomTextMorphPose = LoomTextMorphPose { x: 0., y: 0., scale: 0., opacity: 0. };
    const TRACK: LoomTextMorphTrack = LoomTextMorphTrack {
        role: 9,
        is_kept: false,
        index: 0,
        from: EMPTY,
        to: EMPTY,
        eases: false,
        travel: 0.,
        travel_delay: 0.,
        fade: 0.,
        fade_delay: 0.,
    };

    fn letters(text: &str) -> Vec<LoomTextMorphLetter> {
        let letter = |unit| LoomTextMorphLetter { unit, line: 0, x: unit as f64 * 10., y: 0., width: 8., height: 10., style: 0 };
        (0..text.len()).map(letter).collect()
    }

    fn change(mode: u32, sizes: [usize; 4]) -> LoomTextMorphChange {
        let [old_units, new_units, old_letters, new_letters] = sizes;
        LoomTextMorphChange {
            old_units,
            new_units,
            old_letters,
            new_letters,
            window: LoomTextWindow::default(),
            mode,
            shift: [0., 4.],
            duration: 0.4,
            delay: 0.,
            recolors: false,
            is_curved: true,
            springs: false,
        }
    }

    fn roles(tracks: &[LoomTextMorphTrack]) -> Vec<(u32, bool, usize, bool)> {
        tracks.iter().map(|track| (track.role, track.is_kept, track.index, track.eases)).collect()
    }

    #[test]
    fn letters_leave_move_and_enter_in_this_order() {
        let units: Vec<u16> = "abcabd".encode_utf16().collect();
        let all = [letters("abc"), letters("abd")].concat();
        let mut output = [TRACK; 9];
        let timing = tracks(&units, &all, &[], change(0, [3, 3, 3, 3]), &mut output).unwrap();
        assert_eq!(roles(&output[..timing.count]), [(0, false, 2, true), (2, false, 0, false), (2, false, 1, false), (3, false, 2, true)]);
        assert_eq!([output[1].from.y, output[1].to.y], [4., 0.]);
        assert_eq!(timing.fills, [0.4 * 0.35, 0.4 * 0.3, 0.4 * 0.55]);
        let recolored = LoomTextMorphChange { recolors: true, ..change(0, [3, 3, 3, 3]) };
        let timing = tracks(&units, &all, &[], recolored, &mut output).unwrap();
        assert_eq!(output[..timing.count].iter().filter(|track| track.role == 1).count(), 2);
    }

    #[test]
    fn bands_leave_before_the_kept_lines_and_the_entering_ones() {
        let mut output = [TRACK; 9];
        let timing = tracks(&[], &[], &[0., 0., 5., 20.], change(2, [0, 0, 1, 2]), &mut output).unwrap();
        assert_eq!(
            roles(&output[..timing.count]),
            [(0, false, 0, true), (2, true, 0, false), (2, true, 1, false), (3, false, 0, true), (3, false, 1, true)]
        );
        assert_eq!([output[2].from.x, output[2].from.y], [5., 20.]);
    }

    #[test]
    fn interrupted_letters_use_the_previous_pose() {
        let units: Vec<u16> = "aa".encode_utf16().collect();
        let all = [letters("a"), letters("a")].concat();
        let mut output = [TRACK; 3];
        let update = change(0, [1, 1, 1, 1]);
        let pose = [2., -3., 0.8, 0.4];
        assert!(tracks(&units, &all, &pose[..2], update, &mut output).is_none());
        let timing = tracks(&units, &all, &pose, update, &mut output).unwrap();
        assert_eq!(timing.count, 1);
        let from = output[0].from;
        assert_eq!([from.x, from.y, from.scale, from.opacity], [2. + update.shift[0], -3. + update.shift[1], 0.8, 0.4]);
    }

    #[test]
    fn wrong_sizes_are_refused() {
        let units: Vec<u16> = "abcabd".encode_utf16().collect();
        let all = [letters("abc"), letters("abd")].concat();
        let mut output = [TRACK; 9];
        assert!(tracks(&units, &all, &[], change(0, [7, 0, 3, 3]), &mut output).is_none());
        assert!(tracks(&units, &all, &[], change(0, [3, 3, 3, 4]), &mut output).is_none());
        assert!(tracks(&units, &all, &[], change(0, [3, 3, 3, 3]), &mut output[..3]).is_none());
        assert!(tracks(&[], &[], &[], change(2, [0, 0, usize::MAX, 1]), &mut output).is_none());
        assert!(tracks(&[], &[], &[0.], change(2, [0, 0, 0, 0]), &mut output).is_none());
        assert!(tracks(&[], &[], &[], change(2, [0, 0, 4, 6]), &mut output).is_none());
        assert!(tracks(&[], &[], &[], change(3, [0; 4]), &mut output).is_none());
        let window = LoomTextWindow::from(Window { old: 2..5, new: 0..1 });
        assert!(tracks(&units, &all, &[], LoomTextMorphChange { window, ..change(1, [3, 3, 3, 3]) }, &mut output).is_none());
        let size = LoomTextMorphSize { old_units: 3, new_units: 3, old_lines: 1, new_lines: 1, keeps_lines: true };
        let line = |end| Line { end, ..Line::default() };
        assert!(edit(&units, &[line(3), line(3)], size).is_some());
        assert!(edit(&units, &[line(3), line(4)], size).is_none());
        assert!(slices(&units, &[line(3), line(3)], &[0.; 7], size, [Raster::default(); 2], [0.; 2], false, &mut []).is_none());
        let line = Line { end: 1, ..Line::default() };
        let size = LoomTextMorphSize { old_units: 1, new_units: 1, old_lines: 1, new_lines: 1, keeps_lines: true };
        let mut output = [LoomTextMorphSlice { place: 0, frame: [0.; 4], contents: [0.; 4], from: [0.; 2] }; 2];
        assert!(slices(&[b'a' as u16, b'b' as u16], &[line, line], &[0., 1., 0., 1.], size, [Raster::default(); 2], [0.; 2], true, &mut output).is_none());
    }
}
