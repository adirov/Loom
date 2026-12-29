#[path = "desktop_stream.rs"]
mod desktop_stream;

use super::{
    Error, TableRange,
    desktop_counter::{is_on, property},
    desktop_text_cache::{Environment, FastSignature, IdHash},
    resources::{Face, ShapedText, Span, TextPiece},
};
use crate::desktop::text;
use loom_render::{
    Frame,
    drawing::TextMorph,
    list::TextLine,
    motion::letter_morph::{
        Change, Letter, MAX_LETTERS, Morph, Part, Pose, Shown, band_groups, changed_lines, is_same_offset,
    },
    page_text::{Decorations, KeptText, TextBands, TextFastKey, TextOutput, TextPart, TextRequest},
    runtime::{Align, Rgba, packed},
    text::Value,
    text_pairs::{Edit, letters, pairs, trimmed},
};
use desktop_stream::Stream;
use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{BuildHasherDefault, Hash, Hasher},
    ops::Range,
};

#[derive(Default)]
pub(super) struct Labels {
    env: Option<Environment>,
    entries: HashMap<u64, Label, BuildHasherDefault<IdHash>>,
    turn: u64,
}

struct Kept {
    env: Environment,
    command: u32,
    fast: FastSignature,
    key: Box<[u8]>,
}

struct Label {
    turn: u64,
    target: Run,
    by: [f64; 2],
    moving: Option<Box<Moving>>,
    stream: Option<Box<Stream>>,
    kept: Option<Kept>,
}

#[derive(Clone, Copy, PartialEq)]
struct Look {
    end: usize,
    font: u64,
    color: u32,
}

struct Run {
    value: String,
    block: ShapedText,
    _titles: Vec<ShapedText>,
    headers: Vec<TextLine>,
    lines: Vec<TextLine>,
    bands: TextBands,
    decorations: Decorations,
    uncovered: f64,
    looks: Vec<Look>,
    face: u64,
    tint: Option<u32>,
    frame: Frame,
    local: Frame,
    splits: bool,
    streams: bool,
    starts: bool,
    has_marks: bool,
    outset: f64,
    clip: Option<Frame>,
    host: Option<Host>,
}

pub(super) struct Host {
    pub view: Frame,
    pub lines: Vec<usize>,
    pub starts: Vec<usize>,
}

#[derive(Default)]
struct Side {
    letters: Vec<Letter>,
    pieces: Vec<TextPiece>,
}

enum Drawn {
    Whole,
    Letters { old: Side, new: Side, kept: Side, is_whole: bool },
    Lines { old: Vec<Range<usize>>, new: Vec<Range<usize>>, kept: Vec<Range<usize>> },
}

struct Moving {
    source: Run,
    morph: Morph,
    drawn: Drawn,
    start: f64,
}

pub(super) fn font(face: Face<'_>, gap: f32, kern: f32) -> u64 {
    let mut hasher = DefaultHasher::new();
    let numbers = [face.size, face.weight, gap, kern].map(f32::to_bits);
    (face.family, face.flags, numbers).hash(&mut hasher);
    hasher.finish()
}

impl Run {
    fn blank(face: Face<'_>, next: &Self, color: Option<Rgba>) -> Result<Self, Error> {
        let face = Face {
            color: color.map_or(face.color, |color| packed(color, 1.)),
            ..face
        };
        Ok(Self {
            value: String::new(),
            block: ShapedText::prepare("", face, &[], &[])?,
            _titles: Vec::new(),
            headers: Vec::new(),
            lines: Vec::new(),
            bands: TextBands::default(),
            decorations: Decorations::default(),
            uncovered: 0.,
            looks: Vec::new(),
            face: next.face,
            tint: Some(face.color),
            frame: next.frame,
            local: next.local,
            splits: true,
            streams: next.streams,
            starts: next.starts,
            has_marks: false,
            outset: next.outset,
            clip: Some(Frame::default()),
            host: None,
        })
    }

    fn shift(&mut self, by @ [x, y]: [f64; 2]) {
        if by == [0.; 2] {
            return;
        }
        for line in self.headers.iter_mut().chain(&mut self.lines) {
            line.x = (f64::from(line.x) + x) as f32;
            line.baseline = (f64::from(line.baseline) + y) as f32;
        }
        self.bands.shift(by);
        self.decorations.shift(by);
        self.frame = moved(self.frame, by);
        self.clip = self.clip.map(|clip| moved(clip, by));
    }

    fn draws_letters(&self) -> bool {
        self.splits && !self.block.truncated
    }

    fn write(&self, lines: Range<usize>, by @ [x, y]: [f64; 2], output: &mut TextOutput<'_>) -> Result<(), Error> {
        output.decorate(&self.decorations, by)?;
        self.headers.iter().chain(self.lines.get(lines).ok_or(Error::Index)?).try_for_each(|&line| {
            output.line(TextLine {
                x: (f64::from(line.x) + x) as f32,
                baseline: (f64::from(line.baseline) + y) as f32,
                ..line
            })
        })
    }

    fn part(&self, by: [f64; 2], opacity: f64) -> TextPart {
        TextPart { clip: self.clip.map(|clip| moved(clip, by)), opacity, uncovered: self.uncovered, ..TextPart::default() }
    }

    fn write_all(&self, by: [f64; 2], output: &mut TextOutput<'_>) -> Result<(), Error> {
        output.part(self.part(by, 1.), |output| self.write(0..self.lines.len(), by, output))
    }

    fn write_band(&self, lines: &Range<usize>, by: [f64; 2], opacity: f64, output: &mut TextOutput<'_>) -> Result<(), Error> {
        if self.draws_letters() {
            let part = TextPart { opacity, ..TextPart::default() };
            return output.part(part, |output| self.write(lines.clone(), by, output));
        }
        let band = self.bands.frame(lines).ok_or(Error::Index)?;
        let around = lines.start.saturating_sub(1)..(lines.end + 1).min(self.lines.len());
        let part = TextPart { band: Some(moved(band, by)), ..self.part(by, opacity) };
        output.part(part, |output| self.write(around, by, output))
    }

    fn row(&self, line: usize) -> Range<usize> {
        let bytes = text::line_bytes(self.block.handle(), line as u32);
        self.host.as_ref().map_or(bytes.clone(), |host| host.starts[line]..host.starts[line] + bytes.len())
    }

    fn shaped(&self, bytes: &Range<usize>) -> TableRange {
        let place = |byte: usize| {
            self.host.as_ref().map_or(byte, |host| {
                let row = host.starts.partition_point(|&start| start <= byte) - 1;
                byte - host.starts[row] + text::line_bytes(self.block.handle(), row as u32).start
            })
        };
        let start = place(bytes.start);
        TableRange { start: start as u32, count: (place(bytes.end - 1) + 1 - start) as u32 }
    }

    fn rows(&self) -> Vec<Range<usize>> {
        (0..self.lines.len()).map(|line| self.row(line)).collect()
    }

    fn visual(&self, row: usize) -> usize {
        self.host.as_ref().map_or(row, |host| host.lines[row])
    }

    fn bands(&self, rows: Range<usize>) -> Vec<Range<usize>> {
        let rows: Vec<_> = rows.collect();
        let lines: Vec<_> = rows.chunk_by(|&a, &b| self.visual(a) == self.visual(b)).collect();
        band_groups(0..lines.len()).map(|band| lines[band.start][0]..lines[band.end - 1][0] + lines[band.end - 1].len()).collect()
    }

    fn line_of(&self, byte: usize) -> usize {
        (1..self.lines.len()).take_while(|&line| self.row(line).start <= byte).count()
    }

    fn start(&self, line: usize) -> [f64; 2] {
        let line = &self.lines[line];
        [f64::from(line.x) - self.frame.x, f64::from(line.baseline) - self.frame.y]
    }

    fn start_of(&self, bytes: &Range<usize>, line: usize) -> Option<([f64; 2], f64)> {
        let (id, row) = (self.block.handle(), line as u32);
        let TableRange { start: from, count } = self.shaped(bytes);
        let to = from + count;
        let [x, y] = self.start(line);
        if !text::loom_text_right_to_left(id, row) {
            return Some(([x + f64::from(text::loom_text_x(id, row, from)), y], 0.));
        }
        if text::loom_text_extents(id, row, from, to) != 1 {
            return None;
        }
        let edge = |end| f64::from(text::loom_text_extent_edge(id, row, from, to, 0, end));
        Some(([x + edge(false), y], edge(true) - edge(false)))
    }

    fn side(&self, letters: Vec<Range<usize>>) -> Result<Side, Error> {
        let id = self.block.handle();
        let ascent = f64::from(text::loom_text_ascent(id));
        let descent = f64::from(text::loom_text_descent(id));
        let mut side = Side::default();
        let Some(last) = self.lines.len().checked_sub(1) else {
            return Ok(side);
        };
        let (mut line, mut look) = (0, 0);
        let mut next = if last > 0 { self.row(1).start } else { usize::MAX };
        for bytes in letters {
            while line < last && next <= bytes.start {
                line += 1;
                next = if line < last { self.row(line + 1).start } else { usize::MAX };
            }
            while look + 1 < self.looks.len() && self.looks[look].end <= bytes.start {
                look += 1;
            }
            let shaped = self.shaped(&bytes);
            let piece = self.block.piece(shaped, false)?;
            if bytes.end > self.row(line).end || piece.first_line().is_none() {
                continue;
            }
            let extent = text::loom_text_extent(id, line as u32, shaped.start, shaped.start + shaped.count);
            let [x, baseline] = self.start(line);
            side.letters.push(Letter {
                bytes,
                line: self.visual(line),
                left: x + f64::from(extent.left),
                width: f64::from(extent.right) - f64::from(extent.left),
                center: baseline + (descent - ascent) / 2.,
                height: ascent + descent,
                baseline,
                style: self.looks.get(look).map_or(0, |look| look.font ^ u64::from(look.color)),
            });
            side.pieces.push(piece);
        }
        Ok(side)
    }

    fn pieces(&self, letters: &[Letter]) -> Result<Vec<TextPiece>, Error> {
        letters.iter().map(|letter| self.block.piece(self.shaped(&letter.bytes), false)).collect()
    }

    fn is_laid_like(&self, other: &Self) -> bool {
        let fonts = |run: &Self| run.looks.iter().map(|look| (look.end, look.font)).collect::<Vec<_>>();
        self.value == other.value
            && self.block.truncated == other.block.truncated
            && self.local.width == other.local.width
            && self.lines.len() == other.lines.len()
            && fonts(self) == fonts(other)
            && self.rows() == other.rows()
    }
}

fn moved(frame: Frame, [x, y]: [f64; 2]) -> Frame {
    Frame { x: frame.x + x, y: frame.y + y, ..frame }
}

impl Side {
    fn bytes(&self) -> Vec<Range<usize>> {
        self.letters.iter().map(|letter| letter.bytes.clone()).collect()
    }

    fn draw(&self, index: usize, run: &Run, [x, y]: [f64; 2], pose: Pose, output: &mut TextOutput<'_>) -> Result<(), Error> {
        let letter = &self.letters[index];
        let [cx, cy] = [run.frame.x + letter.left + letter.width / 2., run.frame.y + letter.center];
        for line in self.pieces[index].lines(&run.lines) {
            let mut line = line?;
            line.x = (cx + x + pose.x + (f64::from(line.x) - cx) * pose.scale) as f32;
            line.baseline = (cy + y + pose.y + (f64::from(line.baseline) - cy) * pose.scale) as f32;
            line.scale *= pose.scale as f32;
            line.opacity *= pose.opacity as f32;
            output.line(line)?;
        }
        Ok(())
    }
}

fn kept_parts(old: &Run, new: &Run, edit: &Edit<'_>, shift: [f64; 2]) -> Option<Vec<Part>> {
    let mut parts: Vec<Part> = Vec::new();
    let sides = [(0..edit.new.start, [0, 0]), (edit.new.end..new.value.len(), [edit.old.end, edit.new.end])];
    for (range, [was, is]) in sides {
        let before = |byte: usize| byte - is + was;
        let mut at = range.start;
        let (mut line, mut from) = (new.line_of(at), old.line_of(before(at)));
        while at < range.end {
            while line + 1 < new.lines.len() && new.row(line + 1).start <= at {
                line += 1;
            }
            while from + 1 < old.lines.len() && old.row(from + 1).start <= before(at) {
                from += 1;
            }
            let mut next = range.end;
            if line + 1 < new.lines.len() {
                next = next.min(new.row(line + 1).start);
            }
            if from + 1 < old.lines.len() {
                next = next.min(old.row(from + 1).start - was + is);
            }
            let shown = trimmed(&new.value, at..next);
            at = next;
            if shown.is_empty() {
                continue;
            }
            let (to, width) = new.start_of(&shown, line)?;
            let (place, known) = old.start_of(&(before(shown.start)..before(shown.end)), from)?;
            if (known - width).abs() >= 0.5 {
                return None;
            }
            let offset = [place[0] + shift[0] - to[0], place[1] + shift[1] - to[1]];
            let is_full = parts.len() >= MAX_LETTERS;
            match parts.last_mut() {
                Some(last) if is_same_offset(last.from, offset) => last.bytes.end = shown.end,
                _ if is_full => return None,
                _ => parts.push(Part { bytes: shown, from: offset }),
            }
        }
    }
    Some(parts)
}

fn kept_lines(old: &Run, new: &Run, changed: &[Range<usize>; 2], shift: [f64; 2]) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let sides = [(0..changed[1].start, [0, 0]), (changed[1].end..new.lines.len(), [changed[0].end, changed[1].end])];
    for (range, [was, is]) in sides {
        let first = parts.len();
        for line in range {
            let (from, to) = (old.start(line - is + was), new.start(line));
            let offset = [from[0] + shift[0] - to[0], from[1] + shift[1] - to[1]];
            match parts[first..].last_mut() {
                Some(last) if is_same_offset(last.from, offset) => last.bytes.end = line + 1,
                _ => parts.push(Part { bytes: line..line + 1, from: offset }),
            }
        }
    }
    parts
}

fn resting(source: &Run, target: &Run, moves: bool) -> [f64; 2] {
    let shift = [source.local.x - target.local.x, source.local.y - target.local.y];
    let is_near = shift[0].abs() <= source.local.width.max(target.local.width)
        && shift[1].abs() <= source.local.height.max(target.local.height);
    if is_near && !moves { shift } else { [0.; 2] }
}

impl Moving {
    fn begin(last: Label, target: &Run, sample: TextMorph, moves: bool) -> Result<Self, Error> {
        let Label { target: source, moving, .. } = last;
        let change = Change {
            shift: resting(&source, target, moves),
            curve: sample.curve,
            recolors: source.tint != target.tint,
        };
        let done = |source, morph, drawn| Ok(Self { source, morph, drawn, start: sample.start });
        let splits = !sample.only_fades && source.draws_letters() && target.draws_letters();
        if splits && let Some((a, b)) = letters(&source.value).zip(letters(&target.value)) {
            let (old, new) = (source.side(a)?, target.side(b)?);
            let mut poses = Vec::new();
            if let Some(Moving { morph, drawn: Drawn::Letters { new: known, is_whole: true, .. }, start, .. }) = moving.as_deref()
                && sample.start - start < morph.duration()
                && known.bytes() == old.bytes()
            {
                poses.resize(old.letters.len(), Pose::REST);
                for step in morph.steps(sample.start - start) {
                    if let Shown::New(index) = step.shown {
                        poses[index] = step.pose;
                    }
                }
            }
            let hits = pairs(&source.value, &old.bytes(), &target.value, &new.bytes());
            let shown = |index: usize| poses.get(index).copied().unwrap_or(Pose::REST);
            if let Some(morph) = Morph::letters(&old.letters, &new.letters, &hits, None, change, shown) {
                return done(source, morph, Drawn::Letters { old, new, kept: Side::default(), is_whole: true });
            }
        }
        let edit = Edit::new(&source.value, &target.value);
        let keeps = !change.recolors && source.face == target.face && !source.block.truncated && !target.block.truncated;
        if keeps && splits
            && let Some(parts) = kept_parts(&source, target, &edit, change.shift)
            && let Some([a, b]) = edit.letters()
        {
            let (old, new) = (source.side(a)?, target.side(b)?);
            let hits = edit.pairs(&old.bytes(), &new.bytes());
            if let Some(morph) = Morph::letters(&old.letters, &new.letters, &hits, Some(&parts), change, |_| Pose::REST) {
                let letters: Vec<_> = parts.into_iter().map(|part| Letter { bytes: part.bytes, ..Letter::default() }).collect();
                let kept = Side { pieces: target.pieces(&letters)?, letters };
                return done(source, morph, Drawn::Letters { old, new, kept, is_whole: false });
            }
        }
        let all = [0..source.lines.len(), 0..target.lines.len()];
        if sample.only_fades || [&source, target].iter().any(|run| run.has_marks || run.value.is_empty()) {
            return done(source, Morph::crossfade(), Drawn::Whole);
        }
        let changed = if keeps { changed_lines(&source.rows(), &target.rows(), [&edit.old, &edit.new]) } else { all };
        let parts = kept_lines(&source, target, &changed, change.shift);
        let [a, b] = changed;
        let (old, new) = (source.bands(a), target.bands(b));
        let morph = Morph::lines(old.len(), new.len(), &parts, change);
        let kept = parts.into_iter().map(|part| part.bytes).collect();
        done(source, morph, Drawn::Lines { old, new, kept })
    }

    fn lasts_through(&self, last: &Run, target: &Run) -> bool {
        matches!(self.drawn, Drawn::Whole) || last.is_laid_like(target)
    }

    fn has_parts(&self, target: &Run) -> bool {
        match self.drawn {
            Drawn::Whole => true,
            Drawn::Letters { .. } => false,
            Drawn::Lines { .. } => !self.source.draws_letters() || !target.draws_letters(),
        }
    }

    fn clip(&self, target: &Run) -> Option<Frame> {
        let Drawn::Lines { .. } = self.drawn else { return None };
        if self.has_parts(target) {
            return None;
        }
        let old = self.source.clip.map(|clip| moved(clip, self.moved(target)));
        let (old, new) = old.zip(target.clip)?;
        let is_empty = |clip: Frame| clip.width <= 0. || clip.height <= 0.;
        Some(match (is_empty(old), is_empty(new)) {
            (true, _) => new,
            (_, true) => old,
            _ => {
                let [x, y] = [old.x.min(new.x), old.y.min(new.y)];
                let right = (old.x + old.width).max(new.x + new.width);
                let bottom = (old.y + old.height).max(new.y + new.height);
                Frame { x, y, width: right - x, height: bottom - y }
            }
        })
    }

    fn moved(&self, target: &Run) -> [f64; 2] {
        [target.frame.x - self.source.frame.x, target.frame.y - self.source.frame.y]
    }

    fn follow(&mut self, target: &Run) -> Result<(), Error> {
        if let Drawn::Letters { new, kept, .. } = &mut self.drawn {
            new.pieces = target.pieces(&new.letters)?;
            kept.pieces = target.pieces(&kept.letters)?;
        }
        Ok(())
    }

    fn draw(&self, target: &Run, elapsed: f64, output: &mut TextOutput<'_>) -> Result<(), Error> {
        let source = &self.source;
        let moved = self.moved(target);
        if let Drawn::Whole = self.drawn {
            output.dissolve(self.morph.steps(elapsed).next().map_or(0., |step| step.pose.opacity) as f32);
            source.write_all(moved, output)?;
            return target.write_all([0.; 2], output);
        }
        let has_parts = self.has_parts(target);
        for step in self.morph.steps(elapsed) {
            let pose = step.pose;
            let mut lines = |run: &Run, [x, y]: [f64; 2], lines: &Range<usize>| {
                if has_parts {
                    return run.write_band(lines, [x + pose.x, y + pose.y], pose.opacity, output);
                }
                for &line in run.lines.get(lines.clone()).ok_or(Error::Index)? {
                    let mut line = line;
                    line.x = (f64::from(line.x) + x + pose.x) as f32;
                    line.baseline = (f64::from(line.baseline) + y + pose.y) as f32;
                    line.opacity *= pose.opacity as f32;
                    output.line(line)?;
                }
                Ok::<_, Error>(())
            };
            match (&self.drawn, step.shown) {
                (Drawn::Lines { old, .. }, Shown::Old(index)) => lines(source, moved, &old[index])?,
                (Drawn::Lines { new, .. }, Shown::New(index)) => lines(target, [0.; 2], &new[index])?,
                (Drawn::Lines { kept, .. }, Shown::Kept(index)) => lines(target, [0.; 2], &kept[index])?,
                (Drawn::Letters { old, .. }, Shown::Old(index)) => old.draw(index, source, moved, pose, output)?,
                (Drawn::Letters { new, .. }, Shown::New(index)) => new.draw(index, target, [0.; 2], pose, output)?,
                (Drawn::Letters { kept, .. }, Shown::Kept(index)) => kept.draw(index, target, [0.; 2], pose, output)?,
                (Drawn::Whole, _) => return Err(Error::Index),
            }
        }
        Ok(())
    }
}

impl Label {
    fn settled(mut self) -> Self {
        self.target.shift(std::mem::take(&mut self.by));
        self
    }

    fn show(&mut self, frame: Frame, local: Frame, sample: Option<TextMorph>, output: &mut TextOutput<'_>) -> Result<bool, Error> {
        let by = [frame.x - self.target.frame.x, frame.y - self.target.frame.y];
        if by != self.by || local != self.target.local {
            if self.moving.is_some() || self.stream.is_some() || sample.is_some() {
                return Ok(false);
            }
            (self.by, self.target.local) = (by, local);
        }
        self.draw(sample, output)?;
        Ok(true)
    }

    fn draw(&mut self, sample: Option<TextMorph>, output: &mut TextOutput<'_>) -> Result<(), Error> {
        self.moving = self.moving.take().filter(|moving| sample.is_some_and(|sample| sample.elapsed < moving.morph.duration()));
        if let Some((moving, sample)) = self.moving.as_ref().zip(sample) {
            output.set_clip(self.target.host.as_ref().map(|host| host.view).or_else(|| moving.clip(&self.target)));
            return moving.draw(&self.target, sample.elapsed, output);
        }
        self.stream = self.stream.take().filter(|stream| sample.is_some_and(|sample| sample.elapsed < stream.lasts()));
        if let Some((stream, sample)) = self.stream.as_ref().zip(sample) {
            return stream.draw(&self.target, sample.elapsed, output);
        }
        output.set_clip(self.target.clip.map(|clip| moved(clip, self.by)));
        self.target.write(0..self.target.lines.len(), self.by, output)
    }
}

impl Labels {
    pub(super) fn begin(&mut self, env: Environment) {
        if self.env.is_some_and(|old| old.session != env.session) {
            self.entries.clear();
        }
        self.env = Some(env);
        self.turn += 1;
    }

    pub(super) fn finish(&mut self) {
        let turn = self.turn;
        self.entries.retain(|_, label| label.turn == turn);
    }

    pub(super) fn tracked(request: &TextRequest<'_>) -> bool {
        request.changes_content() && matches!(is_on(request), Ok(false))
    }

    fn reuse(
        &mut self,
        id: u64,
        [frame, local]: [Frame; 2],
        sample: Option<TextMorph>,
        output: &mut TextOutput<'_>,
        keep: impl FnOnce(&mut Kept) -> bool,
    ) -> Result<bool, Error> {
        let Some(label) = self.entries.get_mut(&id).filter(|label| label.turn + 1 == self.turn) else { return Ok(false) };
        if !label.kept.as_mut().is_some_and(|kept| Some(kept.env) == self.env && keep(kept)) || !label.show(frame, local, sample, output)? {
            return Ok(false);
        }
        label.turn = self.turn;
        Ok(true)
    }

    pub(super) fn reuse_kept(&mut self, text: KeptText, places: [Frame; 2], sample: Option<TextMorph>, output: &mut TextOutput<'_>) -> Result<bool, Error> {
        self.reuse(text.identity.0, places, sample, output, |kept| {
            let is_same = kept.command == text.before;
            kept.command = text.command;
            is_same
        })
    }

    pub(super) fn reuse_fast(&mut self, key: &TextFastKey, sample: Option<TextMorph>, output: &mut TextOutput<'_>) -> Result<bool, Error> {
        let next = FastSignature::of(key);
        self.reuse(key.identity.0, [key.frame, key.local], sample, output, |kept| {
            let is_same = kept.fast.matches(&next, key.reused_row);
            (kept.fast, kept.command) = (next, key.command);
            is_same
        })
    }

    pub(super) fn reuse_laid(&mut self, key: &TextFastKey, laid: Option<&[u8]>, sample: Option<TextMorph>, output: &mut TextOutput<'_>) -> Result<bool, Error> {
        let Some(laid) = laid.filter(|_| sample.is_none()) else { return Ok(false) };
        self.reuse(key.identity.0, [key.frame, key.local], sample, output, |kept| {
            (kept.fast, kept.command) = (FastSignature::of(key), key.command);
            *kept.key == *laid
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare(
        &mut self,
        request: &TextRequest<'_>,
        frame: Frame,
        local: Frame,
        sample: Option<TextMorph>,
        moves: bool,
        (block, titles): (ShapedText, Vec<ShapedText>),
        spans: &[Span<'_>],
        laid: Option<(&TextFastKey, &[u8])>,
        host: Option<Host>,
        output: &mut TextOutput<'_>,
    ) -> Result<Option<f64>, Error> {
        let key = request.identity.0;
        let has_marks = !output.written_spoilers().is_empty() || !output.written_pictures().is_empty();
        let is_plain = !has_marks && output.written_backgrounds().is_empty() && output.written_quotes().is_empty();
        let laid = laid.filter(|_| output.written_pictures().is_empty() && output.current_reveal_bands().is_none());
        let kept = self.env.zip(laid).map(|(env, (fast, key))| Kept {
            env,
            command: fast.command,
            fast: FastSignature::of(fast),
            key: key.into(),
        });
        let look = |span: &Span<'_>| Look {
            end: (span.bytes.start + span.bytes.count) as usize,
            font: font(span.face, span.gap, span.kern),
            color: span.face.color,
        };
        let face = super::face(request)?;
        let (lines, headers) = output.take_lines().into_iter().partition(|line| line.block == block.handle());
        let streams = sample.map_or_else(|| request.content_transition() == "stream", |sample| sample.streams);
        let only_letters = spans.iter().all(|span| span.attachment.is_none());
        let is_streamed = only_letters && !has_marks && output.written_quotes().is_empty() && property(request, 79) == Value::Null;
        let target = Run {
            value: request.text.clone(),
            _titles: titles,
            headers,
            lines,
            bands: output.take_bands(),
            decorations: output.take_decorations(),
            uncovered: request.uncovered,
            looks: spans.iter().map(look).collect(),
            face: font(face, 0., 0.),
            tint: request.span_values.is_plain(request.spans).map_err(|_| Error::Resource)?.then_some(face.color),
            host,
            splits: is_plain && only_letters,
            streams: is_streamed,
            starts: matches!(request.alignment, Align::Start | Align::Stretch),
            block,
            frame,
            local,
            has_marks,
            outset: output.outset(),
            clip: output.current_clip(),
        };
        let turn = self.turn;
        let mut last = self.entries.remove(&key).filter(|label| label.turn + 1 == turn).map(Label::settled);
        if let Some(sample) = sample.filter(|sample| last.is_none() && target.host.is_none() && sample.was_blank && sample.elapsed == 0.) {
            let target = Run::blank(face, &target, sample.blank_color)?;
            last = Some(Label { turn, target, by: [0.; 2], moving: None, stream: None, kept: None });
        }
        if streams {
            let stream = last.zip(sample).and_then(|(last, sample)| Stream::next(last, &target, sample, moves)).map(Box::new);
            let lasts = stream.as_ref().map_or(0., |stream| stream.lasts());
            let mut label = Label { turn, target, by: [0.; 2], moving: None, stream, kept };
            label.draw(sample, output)?;
            self.entries.insert(key, label);
            return Ok(Some(lasts));
        }
        let moving = match (last, sample) {
            (Some(last), _) if last.target.host.is_some() != target.host.is_some() => None,
            (_, Some(sample)) if sample.only_fades && target.host.is_some() => None,
            (Some(last), Some(sample)) if last.target.value != target.value => {
                Some(Box::new(Moving::begin(last, &target, sample, moves)?))
            }
            (Some(mut last), Some(_)) if last.moving.as_ref().is_some_and(|moving| moving.lasts_through(&last.target, &target)) => {
                if let Some(moving) = &mut last.moving {
                    moving.follow(&target)?;
                }
                last.moving
            }
            _ => None,
        };
        let lasts = moving.as_ref().map(|moving| moving.morph.duration());
        let mut label = Label { turn, target, by: [0.; 2], moving, stream: None, kept };
        label.draw(sample, output)?;
        self.entries.insert(key, label);
        Ok(lasts)
    }
}

#[cfg(test)]
mod tests {
    use super::super::resources::{Face, Row, Span};
    use super::{
        Decorations, Environment, Labels, Run, ShapedText, TableRange, TextBands, TextMorph,
        TextOutput, TextPart, TextRequest, font,
    };
    use loom_render::{
        Frame,
        bindings::PageResources,
        inline::Band,
        list::{Error, TextLine, Trust},
        page_text::{QuoteBox, TextBackground},
        quote_bar::QuoteBar,
        runtime::{AccessHost, Page, PageSurface, Size, packed},
        text::{FirstLineIndent, LineGrid, TextAnswer, TextHost, TextItem},
    };

    struct Silent;

    impl TextHost for Silent {
        fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
            TextAnswer {
                size: Size {
                    width: 60.,
                    height: 20.,
                },
                reusable: true,
            }
        }
        fn image(&mut self, _: &str) -> Size {
            Size::default()
        }
    }

    impl AccessHost for Silent {}

    fn shaped(text: &str) -> ShapedText {
        let face = Face {
            family: ".SystemUIFont",
            size: 15.,
            weight: 400.,
            flags: 0,
            color: 0xffffffff,
        };
        if text.is_empty() {
            return ShapedText::prepare(text, face, &[], &[]).unwrap();
        }
        let bytes = TableRange {
            start: 0,
            count: text.len() as u32,
        };
        let span = Span {
            bytes,
            face,
            gap: 0.,
            kern: 0.,
            attachment: None,
        };
        ShapedText::prepare(text, face, &[span], &[Row { bytes, cut: None }]).unwrap()
    }

    fn run(text: &str, color: u32) -> Run {
        crate::desktop::text::tests::install_bundled();
        let face = Face {
            family: ".SystemUIFont",
            size: 15.,
            weight: 400.,
            flags: 0,
            color,
        };
        Run {
            value: text.into(),
            block: shaped(text),
            _titles: Vec::new(),
            headers: Vec::new(),
            lines: Vec::new(),
            bands: TextBands::default(),
            decorations: Decorations::default(),
            uncovered: 0.,
            looks: Vec::new(),
            face: font(face, 0., 0.),
            tint: Some(color),
            splits: true,
            streams: false,
            starts: true,
            has_marks: false,
            frame: Frame::default(),
            local: Frame::default(),
            outset: 0.,
            clip: Some(Frame::default()),
            host: None,
        }
    }

    struct Shown {
        lines: Vec<TextLine>,
        quotes: Vec<Frame>,
        backgrounds: Vec<Frame>,
        spoilers: Vec<Frame>,
        clip: Option<Frame>,
        parts: Vec<TextPart>,
        dissolved: Option<f32>,
    }

    fn draws(steps: &[(&str, f64, Option<TextMorph>)]) -> Vec<Shown> {
        draws_decorated(steps, |_, _| Ok(()))
    }

    fn draws_decorated(
        steps: &[(&str, f64, Option<TextMorph>)],
        decorate: impl Fn(&mut TextRequest<'_>, &mut TextOutput<'_>) -> Result<(), Error>,
    ) -> Vec<Shown> {
        crate::desktop::text::tests::install_bundled();
        let surface = PageSurface {
            viewport: Size {
                width: 320.,
                height: 160.,
            },
            ..Default::default()
        };
        let page = Page::open_bytes(
            include_bytes!("../../Tests/Fixtures/format/format.v9.loomb"),
            Trust::App,
            &[],
            &[],
            surface,
            &mut Silent,
        )
        .unwrap();
        let mut labels = Labels::default();
        let mut drawn = Vec::new();
        PageResources::default()
            .text
            .prepare(&page.snapshot().unwrap(), |mut request, output| {
                if !drawn.is_empty() {
                    return Ok(());
                }
                for &(value, x, sample) in steps {
                    let place = |x| Frame {
                        x,
                        y: 10.,
                        width: 60.,
                        height: 20.,
                    };
                    request.text = value.into();
                    request.inner = place(x);
                    let grid = LineGrid::field_line(20., 15.);
                    let indent = FirstLineIndent::new(0., 200., false);
                    let block = shaped(value);
                    if value.is_empty() {
                        output.set_clip(Some(Frame::default()));
                    } else {
                        block
                            .layout(&mut Vec::new(), 200., grid, indent, false)?
                            .paint(&request, |_| None, output)?;
                    }
                    let row = Band { origin: [x, 25.], ascent: 14., descent: 4. };
                    output.place_bands(TextBands::new(place(x), &[row]));
                    decorate(&mut request, output)?;
                    labels.begin(Environment {
                        session: 1,
                        resources: 0,
                        scale: 0,
                        theme: 0,
                        dark: false,
                    });
                    labels.prepare(
                        &request,
                        place(x),
                        place(x - 34.),
                        sample,
                        false,
                        (block, Vec::new()),
                        &[],
                        None,
                        None,
                        output,
                    )?;
                    let (parts, dissolved) = output.take_parts();
                    drawn.push(Shown {
                        quotes: output.written_quotes().iter().map(|quote| quote.frame).collect(),
                        backgrounds: output.written_backgrounds().iter().map(|background| background.frame).collect(),
                        spoilers: output.written_spoilers().to_vec(),
                        lines: output.take_lines(),
                        clip: output.current_clip(),
                        parts,
                        dissolved,
                    });
                    output.take_decorations();
                }
                Ok(())
            })
            .unwrap();
        drawn
    }

    #[test]
    fn leaving_letters_follow_a_label_that_moves_after_its_text_changed() {
        let drawn = draws(&[
            ("5.3 GB", 255., None),
            ("1.1 GB", 255., Some(TextMorph::default())),
            ("1.1 GB", 243., Some(TextMorph::default())),
        ]);
        let [_, before, after] = &drawn[..] else {
            panic!("three draws, not {}", drawn.len())
        };
        assert!(!before.lines.is_empty());
        assert_eq!(before.lines.len(), after.lines.len());
        for (before, after) in before.lines.iter().zip(&after.lines) {
            assert!((after.x - before.x + 12.).abs() < 0.001, "{} {}", before.x, after.x);
        }
    }

    #[test]
    fn letters_leave_a_text_that_becomes_empty_and_enter_one_that_was() {
        let at = |elapsed, was_blank| Some(TextMorph { elapsed, was_blank, ..Default::default() });
        let drawn = draws(&[
            ("5.3 GB", 255., None),
            ("", 255., at(0., false)),
            ("", 255., at(0.05, false)),
            ("", 255., None),
        ]);
        let shown: Vec<_> = drawn.iter().map(|shown| (shown.lines.len(), shown.clip)).collect();
        assert_eq!(shown[1..], [(5, None), (5, None), (0, Some(Frame::default()))]);
        assert!(drawn[1].lines.iter().all(|line| line.opacity == 1.));
        assert!(drawn[2].lines.iter().all(|line| line.opacity > 0. && line.opacity < 1.));

        let [entering, later] = &draws(&[("5.3 GB", 255., at(0., true)), ("5.3 GB", 255., at(0.2, false))])[..] else {
            panic!("two draws")
        };
        assert!(entering.lines.is_empty());
        assert_eq!(later.lines.len(), 5);
        assert!(later.lines.iter().all(|line| line.opacity > 0. && line.opacity < 1.));
    }

    #[test]
    fn a_long_text_that_becomes_empty_fades_as_a_whole() {
        let long = "word ".repeat(200);
        let at = |elapsed| Some(TextMorph { elapsed, ..Default::default() });
        let drawn = draws(&[(&long, 255., None), ("", 255., at(0.)), ("", 255., at(0.02))]);
        let [before, first, after] = &drawn[..] else { panic!("three draws") };
        assert_eq!(before.lines.len(), 1);
        assert_eq!((before.dissolved, before.parts.len()), (None, 0));
        assert_eq!(first.dissolved, Some(0.));
        for shown in [first, after] {
            assert!(shown.lines.iter().zip(&before.lines).all(|(now, was)| (now.x, now.baseline, now.opacity) == (was.x, was.baseline, 1.)));
        }
        assert!(after.dissolved.is_some_and(|progress| progress > 0. && progress < 1.));
        let [old, new] = after.parts[..] else { panic!("two sides") };
        assert_eq!((old.lines.count, new.lines.count), (1, 0));
        assert_eq!([old.clip, new.clip], [before.clip, Some(Frame::default())]);
    }

    #[test]
    fn an_empty_source_keeps_its_original_color() {
        let old = packed([0.1, 0.2, 0.3, 1.], 1.);
        let new = packed([0.8, 0.7, 0.6, 1.], 1.);
        let target = run("shown", new);
        let face = Face {
            family: ".SystemUIFont",
            size: 15.,
            weight: 400.,
            flags: 0,
            color: new,
        };
        let source = Run::blank(face, &target, Some([0.1, 0.2, 0.3, 1.])).unwrap();
        assert_eq!(source.tint, Some(old));
    }

    #[test]
    fn a_text_only_fades_with_reduced_motion() {
        let calm = |elapsed| Some(TextMorph { elapsed, only_fades: true, ..Default::default() });
        let drawn = draws(&[("5.3 GB", 255., None), ("1.1 GB", 255., calm(0.)), ("1.1 GB", 255., calm(0.11))]);
        let [old, _, both] = &drawn[..] else { panic!("three draws") };
        let [leaving, entering] = &both.lines[..] else { panic!("the old text and the new one, not {}", both.lines.len()) };
        assert_eq!((leaving.x, leaving.baseline), (old.lines[0].x, old.lines[0].baseline));
        assert_eq!([leaving.opacity, entering.opacity], [1., 1.]);
        let [old, new] = both.parts[..] else { panic!("two sides") };
        assert_eq!([old, new].map(|part| (part.lines.start, part.lines.count)), [(0, 1), (1, 1)]);
        assert!(both.dissolved.is_some_and(|progress| progress > 0.5 && progress < 1.));
    }

    #[test]
    fn dust_leaves_with_the_text_that_it_hid() {
        let at = |elapsed| Some(TextMorph { elapsed, ..Default::default() });
        let steps = [("5.3 GB", 255., None), ("1.1 GB", 255., at(0.)), ("1.1 GB", 243., at(0.11)), ("1.1 GB", 243., None)];
        let drawn = draws_decorated(&steps, |request, output| {
            request.uncovered = if request.text == "5.3 GB" { 0.4 } else { 0. };
            output.spoiler(request.inner)
        });
        let [rest, first, both, last] = &drawn[..] else { panic!("four draws") };
        let places = |shown: &Shown| shown.spoilers.iter().map(|spoiler| spoiler.x).collect::<Vec<_>>();
        assert_eq!([rest, first, both, last].map(places), [vec![255.], vec![255., 255.], vec![243., 243.], vec![243.]]);
        assert_eq!((rest.parts.len(), last.parts.len()), (0, 0));
        for (shown, begun) in [(first, false), (both, true)] {
            let [old, new] = shown.parts[..] else { panic!("two sides") };
            assert_eq!([old, new].map(|part| (part.lines.start, part.lines.count)), [(0, 1), (1, 1)]);
            assert_eq!([old, new].map(|part| (part.spoilers.start, part.spoilers.count)), [(0, 1), (1, 1)]);
            assert_eq!([old.uncovered, new.uncovered], [0.4, 0.]);
            assert_eq!(shown.dissolved.unwrap() > 0., begun);
        }
    }

    fn tint(frame: Frame) -> TextBackground {
        TextBackground { frame, radius: 2., color: 255, covers_text: false, block: None }
    }

    #[test]
    fn a_tinted_word_leaves_and_enters_with_its_line() {
        let at = |elapsed| Some(TextMorph { elapsed, ..Default::default() });
        let steps = [("5.3 GB", 255., None), ("1.1 GB", 255., at(0.)), ("1.1 GB", 243., at(0.12)), ("1.1 GB", 243., None)];
        let drawn = draws_decorated(&steps, |request, output| output.background(tint(request.inner)));
        let [rest, first, both, last] = &drawn[..] else { panic!("four draws") };
        assert_eq!((rest.parts.len(), last.parts.len()), (0, 0));
        assert_eq!((rest.backgrounds[0].x, last.backgrounds[0].x), (255., 243.));
        let [leaving] = first.parts[..] else { panic!("only the old text") };
        assert_eq!((leaving.opacity, first.backgrounds[0].x, first.backgrounds[0].y), (1., 255., 10.));
        let [leaving, entering] = both.parts[..] else { panic!("the old text and the new one") };
        for (index, part) in [leaving, entering].into_iter().enumerate() {
            let counts = [part.lines, part.backgrounds].map(|range| (range.start as usize, range.count));
            assert_eq!(counts, [(index, 1); 2]);
            assert!(part.opacity > 0. && part.opacity < 1.);
            let band = part.band.unwrap();
            assert_eq!((band.x, band.width, band.height), (243. - 64., 188., 148.));
            assert!((band.y + 64. - both.backgrounds[index].y).abs() < 1e-9);
        }
        assert!(both.backgrounds[0].y < 10. && both.backgrounds[1].y > 10.);
        assert_eq!(both.backgrounds.iter().map(|background| background.x).collect::<Vec<_>>(), [243., 243.]);
    }

    #[test]
    fn a_tinted_word_becomes_a_plain_one_and_back() {
        let at = |elapsed| Some(TextMorph { elapsed, ..Default::default() });
        for tinted in ["5.3 GB", "1.1 GB"] {
            let drawn = draws_decorated(&[("5.3 GB", 255., None), ("1.1 GB", 255., at(0.12))], |request, output| {
                if request.text == tinted { output.background(tint(request.inner)) } else { Ok(()) }
            });
            let [old, new] = drawn[1].parts[..] else { panic!("two sides") };
            let is_old = tinted.starts_with('5');
            assert_eq!([old.backgrounds.count, new.backgrounds.count], [u32::from(is_old), u32::from(!is_old)]);
            assert_eq!([old.band.is_some(), new.band.is_some()], [is_old, !is_old]);
        }
    }

    #[test]
    fn a_quote_leaves_and_enters_with_its_box_and_its_tinted_word() {
        let at = |elapsed| Some(TextMorph { elapsed, ..Default::default() });
        let drawn = draws_decorated(&[("5.3 GB", 255., None), ("1.1 GB", 255., at(0.12)), ("1.1 GB", 255., None)], |request, output| {
            output.quote(QuoteBox { frame: request.inner, fill: [0.; 4], bar: QuoteBar::new([0.; 4], None, None), header: None })?;
            output.background(tint(request.inner))
        });
        let [rest, both, last] = &drawn[..] else { panic!("three draws") };
        for shown in [rest, last] {
            assert_eq!((shown.parts.len(), shown.quotes.len(), shown.quotes[0].y), (0, 1, 10.));
        }
        let [old, new] = both.parts[..] else { panic!("two sides") };
        for (index, part) in [old, new].into_iter().enumerate() {
            let counts = [part.lines, part.quotes, part.backgrounds].map(|range| (range.start as usize, range.count));
            assert_eq!(counts, [(index, 1); 3]);
            assert_eq!(both.quotes[index], both.backgrounds[index]);
        }
        assert!(both.quotes[0].y < 10. && both.quotes[1].y > 10.);
    }
}
