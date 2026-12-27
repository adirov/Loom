use super::{
    Error, TableRange,
    desktop_text_cache::Environment,
    resources::{Paragraphs, ShapedText, TextPiece},
};
use crate::desktop::text;
use loom_render::{
    Frame,
    drawing::TextMorph,
    list::TextLine,
    page_text::{TextFastKey, TextOutput, TextRequest},
    text::Value,
};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Labels {
    env: Option<Environment>,
    previous: HashMap<u64, Label>,
    current: HashMap<u64, Label>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct MorphFast {
    env: Environment,
    session_revision: u64,
    instance: u32,
    kind: u8,
    alignment: u8,
    natural: bool,
    indents_from_right: bool,
    dims: [u64; 20],
}

impl MorphFast {
    fn of(env: Environment, layer_frame: Frame, key: &TextFastKey) -> Self {
        Self {
            env,
            session_revision: key.session_revision,
            instance: key.instance,
            kind: key.kind,
            alignment: key.alignment as u8,
            natural: key.natural,
            indents_from_right: key.indents_from_right,
            dims: [
                layer_frame.x.to_bits(),
                layer_frame.y.to_bits(),
                layer_frame.width.to_bits(),
                layer_frame.height.to_bits(),
                key.frame.x.to_bits(),
                key.frame.y.to_bits(),
                key.frame.width.to_bits(),
                key.frame.height.to_bits(),
                key.local.x.to_bits(),
                key.local.y.to_bits(),
                key.local.width.to_bits(),
                key.local.height.to_bits(),
                key.inner.x.to_bits(),
                key.inner.y.to_bits(),
                key.inner.width.to_bits(),
                key.inner.height.to_bits(),
                key.color[0].to_bits(),
                key.color[1].to_bits(),
                key.color[2].to_bits(),
                key.color[3].to_bits(),
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Start {
    x: f64,
    y: f64,
    scale: f64,
    opacity: f64,
}

impl Start {
    const REST: Self = Self {
        x: 0.,
        y: 0.,
        scale: 1.,
        opacity: 1.,
    };

    fn removed(self, sx: f64, sy: f64, travel: f64, fade: f64) -> Self {
        Self {
            x: sx + self.x,
            y: sy + self.y - 2. * travel,
            scale: self.scale + (0.82 - self.scale) * travel,
            opacity: self.opacity * (1. - fade),
        }
    }

    fn moved(self, dx: f64, dy: f64, t: f64, fade: f64, ghost: bool) -> Self {
        Self {
            x: (dx + self.x) * (1. - t),
            y: (dy + self.y) * (1. - t),
            scale: self.scale + (1. - self.scale) * t,
            opacity: if ghost {
                fade
            } else {
                self.opacity + (1. - self.opacity) * fade
            },
        }
    }

    fn ghost(self, sx: f64, sy: f64, dx: f64, dy: f64, t: f64, fade: f64) -> Self {
        Self {
            x: sx - dx * t + self.x * (1. - t),
            y: sy - dy * t + self.y * (1. - t),
            scale: self.scale + (1. - self.scale) * t,
            opacity: self.opacity * (1. - fade),
        }
    }
}

struct Label {
    source: Option<Run>,
    target: Run,
    starts: Vec<Start>,
    shown: Vec<Start>,
    hits: Option<Vec<Option<usize>>>,
    taken: Vec<bool>,
    fast: Option<MorphFast>,
    clip: Option<Frame>,
}

struct Run {
    value: String,
    block: ShapedText,
    lines: Vec<TextLine>,
    ranges: Vec<TableRange>,
    frame: Frame,
    local: Frame,
    color: u32,
    glyphs: Option<Vec<Glyph>>,
}

struct Glyph {
    bytes: TableRange,
    line: usize,
    x: f64,
    y: f64,
    width: f64,
    center_y: f64,
    piece: TextPiece,
}

impl Run {
    fn glyphs_cached(&mut self) -> Result<&[Glyph], Error> {
        if self.glyphs.is_none() {
            let id = self.block.handle();
            let center_y = (f64::from(text::loom_text_descent(id))
                - f64::from(text::loom_text_ascent(id)))
                * 0.5;
            let mut result = Vec::with_capacity(self.ranges.len());
            for &bytes in &self.ranges {
                let piece = self.block.piece(bytes, false)?;
                let Some(source) = piece.first_line() else {
                    continue;
                };
                let line = source as usize;
                let pass = self.lines.get(line).ok_or(Error::Index)?;
                let extent =
                    text::loom_text_extent(id, line as u32, bytes.start, bytes.start + bytes.count);
                let x = f64::from(pass.x) + f64::from(extent.left);
                let y = f64::from(pass.baseline);
                let width = f64::from(extent.right) - f64::from(extent.left);
                result.push(Glyph {
                    bytes,
                    line,
                    x,
                    y,
                    width,
                    center_y: y + center_y,
                    piece,
                });
            }
            self.glyphs = Some(result);
        }
        Ok(self.glyphs.as_deref().unwrap())
    }

    fn bytes(glyphs: &[Glyph]) -> Vec<std::ops::Range<usize>> {
        glyphs
            .iter()
            .map(|g| g.bytes.start as usize..(g.bytes.start + g.bytes.count) as usize)
            .collect()
    }
}

impl Glyph {
    fn draw(
        &self,
        lines: &[TextLine],
        output: &mut TextOutput<'_>,
        dx: f64,
        dy: f64,
        scale: f64,
        opacity: f64,
    ) -> Result<(), Error> {
        if opacity <= 0. {
            return Ok(());
        }
        let cx = self.x + self.width * 0.5;
        for pass in self.piece.lines(lines) {
            let mut line = pass?;
            line.x = (cx + dx + (f64::from(line.x) - cx) * scale) as f32;
            line.baseline =
                (self.center_y + dy + (f64::from(line.baseline) - self.center_y) * scale) as f32;
            line.scale *= scale as f32;
            line.opacity *= opacity as f32;
            output.line(line)?;
        }
        Ok(())
    }
}

impl Labels {
    pub(super) fn begin(&mut self, env: Environment) {
        self.previous.clear();
        if self.env.is_some_and(|old| old.session == env.session) {
            std::mem::swap(&mut self.current, &mut self.previous);
        }
        self.current.clear();
        self.env = Some(env);
    }

    pub(super) fn finish(&mut self) {
        self.previous.clear();
    }

    pub(super) fn tracked(request: &TextRequest<'_>) -> bool {
        let transition = request
            .properties
            .iter()
            .rev()
            .find(|p| p.key == 149 && p.action.is_none());
        request.text.len() <= 4800
            && matches!(transition.map(|p|p.value),Some(Value::String(id)) if request.values.string(id)==Ok("textMorph"))
    }

    pub(super) fn reuse_tick(
        &mut self,
        layer_frame: Frame,
        key: &TextFastKey,
        sample: Option<TextMorph>,
        output: &mut TextOutput<'_>,
    ) -> Result<bool, Error> {
        let Some(env) = self.env else {
            return Ok(false);
        };
        let expected = MorphFast::of(env, layer_frame, key);
        let id = key.identity.0;
        let Some(last) = self.previous.get(&id) else {
            return Ok(false);
        };
        if last.fast != Some(expected) {
            return Ok(false);
        }
        let mut label = self.previous.remove(&id).unwrap();
        if let Some(clip) = label.clip {
            output.set_clip(Some(clip));
        }
        if let Some(timing) = sample {
            if let Some(old) = &mut label.source
                && !old.ranges.is_empty()
                && !label.target.ranges.is_empty()
            {
                draw_cached(
                    old,
                    &mut label.target,
                    &label.starts,
                    &mut label.hits,
                    &mut label.taken,
                    &mut label.shown,
                    timing,
                    output,
                )?;
            } else {
                label.shown.clear();
                for &line in &label.target.lines {
                    output.line(line)?;
                }
            }
        } else {
            label.source = None;
            label.starts.clear();
            label.hits = None;
            label.shown.clear();
            for &line in &label.target.lines {
                output.line(line)?;
            }
        }
        self.current.insert(id, label);
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare(
        &mut self,
        cache: &mut Paragraphs,
        request: &TextRequest<'_>,
        frame: Frame,
        local: Frame,
        sample: Option<TextMorph>,
        block: ShapedText,
        fast_key: Option<&TextFastKey>,
        output: &mut TextOutput<'_>,
    ) -> Result<(), Error> {
        let face = super::face(request)?;
        let mut ranges = Vec::new();
        let mut chars = request.text.char_indices();
        let mut offset = 0;
        for cluster in cache.clusters(&request.text, face, 0., true)?.iter() {
            let start = offset;
            let mut units = 0;
            while units < cluster.length {
                let (byte, ch) = chars.next().ok_or(Error::Index)?;
                units += ch.len_utf16() as u32;
                offset = byte + ch.len_utf8();
            }
            if !request.text[start..offset].trim().is_empty() {
                ranges.push(TableRange {
                    start: start as u32,
                    count: (offset - start) as u32,
                });
            }
        }
        let key = request.identity.0;
        let can_reuse = output.written_backgrounds().is_empty()
            && output.written_spoilers().is_empty()
            && output.written_pictures().is_empty()
            && output.written_quotes().is_empty();
        let fast = can_reuse
            .then(|| self.env.zip(fast_key).map(|(env, fk)| MorphFast::of(env, frame, fk)))
            .flatten();
        let clip = output.current_clip();
        let mut target = Run {
            value: request.text.clone(),
            frame,
            local,
            lines: output.take_lines(),
            block,
            ranges,
            color: face.color,
            glyphs: None,
        };
        let (mut source, starts, mut taken) = match self.previous.remove(&key) {
            Some(last) if sample.is_some() => {
                if last.target.value != target.value {
                    (Some(last.target), last.shown, last.taken)
                } else {
                    let mut source = last.source;
                    if let Some(source) = &mut source {
                        source.local.x += target.local.x - last.target.local.x;
                        source.local.y += target.local.y - last.target.local.y;
                    }
                    (source, last.starts, last.taken)
                }
            }
            _ => (None, Vec::new(), Vec::new()),
        };
        let mut hits = None;
        let mut shown = Vec::new();
        if let (Some(old), Some(timing)) = (&mut source, sample)
            && !old.ranges.is_empty()
            && !target.ranges.is_empty()
        {
            draw_cached(
                old,
                &mut target,
                &starts,
                &mut hits,
                &mut taken,
                &mut shown,
                timing,
                output,
            )?;
        } else {
            for &line in &target.lines {
                output.line(line)?;
            }
        }
        self.current.insert(
            key,
            Label {
                source,
                target,
                starts,
                shown,
                hits,
                taken,
                fast,
                clip,
            },
        );
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_cached(
    old: &mut Run,
    new: &mut Run,
    starts: &[Start],
    hits_slot: &mut Option<Vec<Option<usize>>>,
    taken: &mut Vec<bool>,
    shown: &mut Vec<Start>,
    timing: TextMorph,
    output: &mut TextOutput<'_>,
) -> Result<(), Error> {
    let lines = old.lines.len().max(new.lines.len());
    let mut sx = new.frame.x - old.frame.x;
    let mut sy = new.frame.y - old.frame.y;
    let dx = old.local.x - new.local.x;
    let dy = old.local.y - new.local.y;
    if dx.abs() <= old.local.width.max(new.local.width)
        && dy.abs() <= old.local.height.max(new.local.height)
    {
        sx += dx;
        sy += dy;
    }
    if old.block.truncated || new.block.truncated || old.ranges.len() + new.ranges.len() > 600 {
        shown.clear();
        for (run, entering) in [(&*old, false), (&*new, true)] {
            for (index, mut line) in run.lines.iter().copied().enumerate() {
                let pose = timing.band(entering, index, lines);
                if pose.opacity <= 0. {
                    continue;
                }
                if !entering {
                    line.x += sx as f32;
                    line.baseline += sy as f32;
                }
                line.baseline += pose.y as f32;
                line.opacity *= pose.opacity as f32;
                output.line(line)?;
            }
        }
        return Ok(());
    }
    let old_color = old.color;
    let new_color = new.color;
    old.glyphs_cached()?;
    new.glyphs_cached()?;
    let a = old.glyphs.as_deref().unwrap();
    let b = new.glyphs.as_deref().unwrap();
    let old_lines = &old.lines;
    let new_lines = &new.lines;
    let starts = if starts.len() == a.len() { starts } else { &[] };
    let hits = hits_slot.get_or_insert_with(|| {
        loom_render::text_pairs::pairs(&old.value, &Run::bytes(a), &new.value, &Run::bytes(b))
    });
    taken.clear();
    taken.resize(b.len(), false);
    shown.clear();
    shown.resize(b.len(), Start::REST);
    for (i, (g, hit)) in a.iter().zip(hits.iter()).enumerate() {
        if hit.is_none() {
            let known = starts.get(i).copied().unwrap_or(Start::REST);
            let pose = timing.pose(false, g.line, lines);
            let step = known.removed(sx, sy, -pose.y / 2., 1. - pose.opacity);
            g.draw(old_lines, output, step.x, step.y, step.scale, step.opacity)?;
        }
    }
    let t = timing.movement();
    let fade = timing.crossfade();
    for (i, (g, hit)) in a.iter().zip(hits.iter()).enumerate() {
        let Some(index) = *hit else { continue };
        let h = &b[index];
        taken[index] = true;
        let known = starts.get(i).copied().unwrap_or(Start::REST);
        let dx = g.x + sx - h.x;
        let dy = g.y + sy - h.y;
        let ghost = old_color != new_color
            || (g.width - h.width).abs() > 0.01
            || ((g.center_y - g.y) - (h.center_y - h.y)).abs() > 0.01;
        if ghost {
            let old_step = known.ghost(sx, sy, dx, dy, t, fade);
            g.draw(
                old_lines,
                output,
                old_step.x,
                old_step.y,
                old_step.scale,
                old_step.opacity,
            )?;
        }
        let step = known.moved(dx, dy, t, fade, ghost);
        h.draw(new_lines, output, step.x, step.y, step.scale, step.opacity)?;
        if step.opacity > 0. {
            shown[index] = step;
        }
    }
    for (index, (g, &matched)) in b.iter().zip(taken.iter()).enumerate() {
        if !matched {
            let pose = timing.pose(true, g.line, lines);
            g.draw(new_lines, output, 0., pose.y, pose.scale, pose.opacity)?;
            if pose.opacity > 0. {
                shown[index] = Start {
                    x: 0.,
                    y: pose.y,
                    scale: pose.scale,
                    opacity: pose.opacity,
                };
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::resources::{Face, Row, Span};
    use super::{Environment, Labels, Paragraphs, ShapedText, Start, TableRange, TextMorph};
    use loom_render::{
        Frame,
        bindings::PageResources,
        list::Trust,
        runtime::{AccessHost, Page, PageSurface, Size},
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

    #[test]
    fn leaving_letters_follow_a_label_that_moves_after_its_text_changed() {
        crate::desktop::text::tests::install_bundled();
        let surface = PageSurface {
            viewport: Size {
                width: 320.,
                height: 160.,
            },
            ..Default::default()
        };
        let mut page = Page::open_bytes(
            include_bytes!("../../Tests/Fixtures/format/format.v9.loomb"),
            Trust::App,
            &[],
            &[],
            surface,
            &mut Silent,
        )
        .unwrap();
        let mut labels = Labels::default();
        let mut paragraphs = Paragraphs::default();
        let mut drawn = Vec::new();
        PageResources::default()
            .text
            .prepare(&page.snapshot().unwrap(), |mut request, output| {
                if !drawn.is_empty() {
                    return Ok(());
                }
                for (value, x, sample) in [
                    ("5.3 GB", 255., None),
                    ("1.1 GB", 255., Some(TextMorph::default())),
                    ("1.1 GB", 243., Some(TextMorph::default())),
                ] {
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
                    block
                        .layout(&mut Vec::new(), 200., grid, indent, false)?
                        .paint(&request, output)?;
                    labels.begin(Environment {
                        session: 1,
                        resources: 0,
                        scale: 0,
                        theme: 0,
                        dark: false,
                    });
                    labels.prepare(
                        &mut paragraphs,
                        &request,
                        place(x),
                        place(x - 34.),
                        sample,
                        block,
                        None,
                        output,
                    )?;
                    let lines = output.take_lines();
                    drawn.push(lines.iter().map(|line| line.x).collect::<Vec<_>>());
                }
                Ok(())
            })
            .unwrap();
        let [_, before, after] = &drawn[..] else {
            panic!("three draws, not {}", drawn.len())
        };
        assert!(!before.is_empty());
        assert_eq!(before.len(), after.len());
        for (before, after) in before.iter().zip(after) {
            assert!((after - before + 12.).abs() < 0.001, "{before} {after}");
        }
    }

    #[test]
    fn interrupted_morph_keeps_in_flight_glyph_offset_and_fade() {
        let first = Start::REST.moved(0.32, 0., 0., 0., false);
        assert!((first.x - 0.32).abs() < 1e-12);
        let interrupted = first.moved(-0.32, 0., 0., 0., false);
        assert!(interrupted.x.abs() < 1e-12);
        assert_eq!(interrupted.scale, 1.);
        assert_eq!(interrupted.opacity, 1.);

        let mid = Start {
            x: 4.,
            y: -1.,
            scale: 0.94,
            opacity: 0.5,
        };
        let leaving = mid.removed(1., 2., 0.5, 0.25);
        assert!((leaving.x - 5.).abs() < 1e-12);
        assert!((leaving.y - 0.).abs() < 1e-12);
        assert!((leaving.scale - 0.88).abs() < 1e-12);
        assert!((leaving.opacity - 0.375).abs() < 1e-12);

        let ghost = mid.ghost(1., 2., 3., -2., 0.5, 0.4);
        assert!((ghost.x - 1.5).abs() < 1e-12);
        assert!((ghost.y - 2.5).abs() < 1e-12);
        assert!((ghost.scale - 0.97).abs() < 1e-12);
        assert!((ghost.opacity - 0.3).abs() < 1e-12);
    }
}
