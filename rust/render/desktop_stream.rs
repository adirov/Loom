use super::{Error, Label, Run, moved, resting, text};
use loom_render::{
    Frame,
    drawing::{TextMorph, contains_right_to_left},
    geometry::Edges,
    motion::text_stream::{TextStreamPlan, advance, leaving, shared_prefix},
    page_text::{OUTSET, TextOutput, TextPart},
};

pub(super) struct Stream {
    source: Option<(Run, f64)>,
    origin: [f64; 2],
    height: f64,
    outset: f64,
    plan: TextStreamPlan,
    start: f64,
}

impl Run {
    fn edge(&self, prefix: usize) -> f64 {
        let id = self.block.handle();
        if prefix == 0 || self.lines.is_empty() || self.block.truncated || text::loom_text_right_to_left(id, 0) {
            return -OUTSET[0];
        }
        let caret = if prefix == self.row(0).end { text::loom_text_line_width(id, 0) } else { text::loom_text_x(id, 0, prefix as u32) };
        advance(self.start(0)[0], f64::from(caret), self.local.width)
    }

    fn streams(&self) -> bool {
        self.streams && self.lines.len() <= 1
    }
}

impl Stream {
    pub(super) fn next(last: Label, target: &Run, sample: TextMorph, moves: bool) -> Option<Self> {
        let Label { target: source, stream, .. } = last;
        let stream = stream.map(|stream| *stream);
        if source.value == target.value {
            let mut stream = stream.filter(|stream| stream.start == sample.start)?;
            if moves {
                stream.origin[0] += target.local.x - source.local.x;
                stream.origin[1] += target.local.y - source.local.y;
            }
            return Some(stream);
        }
        if !source.streams() || !target.streams() {
            return None;
        }
        let keeps = source.starts && target.starts && ![&source, target].iter().any(|run| contains_right_to_left(&run.value));
        let prefix = if keeps { shared_prefix(&source.value, &target.value) } else { 0 };
        let shown = stream
            .map(|stream| (stream.plan, sample.start - stream.start))
            .filter(|(plan, elapsed)| *elapsed < plan.lasts())
            .map(|(plan, elapsed)| plan.visible_prefix(elapsed));
        let [x, y] = resting(&source, target, moves);
        let leaves = source.edge(prefix);
        Some(Self {
            origin: [target.local.x + x, target.local.y + y],
            height: target.local.height,
            outset: target.outset,
            plan: TextStreamPlan::new(target.local.width, OUTSET[0], target.edge(prefix), shown),
            start: sample.start,
            source: (shown.is_none() && prefix < source.value.len()).then_some((source, leaves)),
        })
    }

    pub(super) fn lasts(&self) -> f64 {
        self.plan.lasts()
    }

    pub(super) fn draw(&self, target: &Run, elapsed: f64, output: &mut TextOutput<'_>) -> Result<(), Error> {
        output.set_clip(None);
        let gone = leaving(elapsed);
        if let Some((source, from)) = self.source.as_ref().filter(|_| gone > 0.) {
            let by = [
                target.frame.x + self.origin[0] - target.local.x - source.frame.x,
                target.frame.y + self.origin[1] - target.local.y - source.frame.y,
            ];
            let suffix = moved(area(source.frame, [*from, source.local.width + OUTSET[0]], source.local.height, source.outset), by);
            let part = source.part(by, gone);
            let clip = part.clip.map_or(suffix, |clip| Edges::frame(suffix).intersect(Edges::frame(clip)).points(1.));
            output.part(TextPart { clip: Some(clip), ..part }, |output| source.write(0..source.lines.len(), by, output))?;
        }
        let whole = target.part([0.; 2], 1.);
        output.part(TextPart { turned: Some(true), ..whole }, |output| target.write(0..target.lines.len(), [0.; 2], output))?;
        let cover = area(target.frame, [-OUTSET[0], self.plan.right()], self.height, self.outset);
        for strip in self.plan.strips(elapsed) {
            let left = (target.frame.x + strip.left).max(cover.x);
            let right = (target.frame.x + strip.right).min(cover.x + cover.width);
            if left < right {
                let band = Some(Frame { x: left, width: right - left, ..cover });
                output.same_part(TextPart { turned: Some(false), band, opacity: strip.opacity, ..whole })?;
            }
        }
        Ok(())
    }
}

fn area(text: Frame, [left, right]: [f64; 2], height: f64, outset: f64) -> Frame {
    Frame { x: text.x + left, y: text.y - outset, width: right - left, height: height + 2. * outset }
}
