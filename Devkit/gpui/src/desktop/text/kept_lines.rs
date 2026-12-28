use super::{Letters, Look, Part, Segment, spot};
use gpui::{App, Pixels, ShapedLine, TextAlign, Window, point, px};
use std::{cell::Cell, rc::Rc};

const NEAR: usize = 8;

#[cfg(test)]
thread_local! {
    pub(super) static PREPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) struct KeptLine {
    look: Look,
    lines: Option<Vec<ShapedLine>>,
}

#[derive(Default)]
pub struct ShownLines {
    lines: Vec<Rc<KeptLine>>,
    expected: Cell<usize>,
}

#[derive(Default)]
pub(super) struct KeptLines {
    last: Rc<ShownLines>,
    now: Vec<Rc<KeptLine>>,
}

impl ShownLines {
    pub(super) fn add(&mut self, shown: &KeptLines) {
        self.lines.extend_from_slice(&shown.now);
    }
}

impl KeptLines {
    pub(super) fn after(last: Rc<ShownLines>) -> Self {
        Self { last, now: Vec::new() }
    }

    pub(super) fn begin_frame(&mut self) {
        if !self.now.is_empty() {
            self.last = Rc::new(ShownLines { lines: std::mem::take(&mut self.now), expected: Cell::default() });
        }
    }

    pub(super) fn end_frame(&mut self) {
        self.last = Rc::default();
    }

    pub(super) fn line(&mut self, look: Look, segments: &[Segment], part: &Part, window: &Window) -> Rc<KeptLine> {
        let kept = self.find(&look).unwrap_or_else(|| Rc::new(KeptLine { lines: look.lines(segments, part, window), look }));
        self.now.push(kept.clone());
        kept
    }

    fn find(&mut self, look: &Look) -> Option<Rc<KeptLine>> {
        let ShownLines { lines, expected } = &*self.last;
        let from = expected.get();
        let at = (from..lines.len().min(from + NEAR)).chain(from.saturating_sub(NEAR)..from.min(lines.len())).find(|&at| lines[at].look == *look)?;
        expected.set(at + 1);
        Some(lines[at].clone())
    }
}

impl KeptLine {
    pub(super) fn paint(&self, baseline: f32, window: &mut Window, cx: &mut App) -> bool {
        let Some(lines) = &self.lines else { return false };
        for line in lines {
            let y = spot(point(Pixels::ZERO, px(baseline)), line.font_size, window.scale_factor()).y;
            if let Err(e) = line.paint(point(Pixels::ZERO, y), Pixels::ZERO, TextAlign::Left, None, window, cx) {
                eprintln!("Loom text: {e}");
            }
        }
        true
    }
}

impl Look {
    fn lines(&self, segments: &[Segment], part: &Part, window: &Window) -> Option<Vec<ShapedLine>> {
        #[cfg(test)]
        PREPARED.set(PREPARED.get() + 1);
        let font = &segments.iter().find_map(|s| s.styles.first())?.1.font;
        let (mut lines, mut letters, mut has_emoji) = (Vec::new(), Letters::default(), false);
        self.gather(segments, part, 0., &mut letters, |letters, emoji| {
            has_emoji |= emoji.is_some();
            lines.extend(letters.keep(font, window));
        });
        let is_level = |line: &ShapedLine| line.runs.iter().flat_map(|run| run.glyphs.iter()).all(|glyph| !glyph.is_emoji && glyph.position.y == Pixels::ZERO);
        (!has_emoji && lines.iter().all(is_level)).then_some(lines)
    }
}
