use crate::{LoomBridgeAnswer, REFUSED_ANSWER, keep, with};
use loom_motion::{
    CounterLine, CounterRoll, CounterSegment,
    counter_roll::{Plan, Planned, Step},
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Part {
    end: usize,
    x: f64,
    y: f64,
    numeric: u8,
    separator: u8,
    animates: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Line {
    width: f64,
    origin: f64,
    last: f64,
}

#[repr(C)]
pub struct State {
    state: LoomBridgeAnswer,
    bytes: usize,
    end: f64,
}

impl State {
    pub const EMPTY: Self = Self {
        state: REFUSED_ANSWER,
        bytes: 0,
        end: f64::NEG_INFINITY,
    };
}

struct Text<'a> {
    bytes: &'a [u8],
    start: usize,
}

impl Text<'_> {
    fn segment(&mut self, part: &Part) -> Option<CounterSegment> {
        let text = std::str::from_utf8(self.bytes.get(self.start..part.end)?).ok()?;
        self.start = part.end;
        Some(CounterSegment {
            text: text.to_owned(),
            numeric: part.numeric != 0,
            separator: part.separator != 0,
        })
    }

    fn line(&mut self, parts: &[Part], line: Line) -> Option<CounterLine> {
        let segments = parts
            .iter()
            .map(|p| self.segment(p))
            .collect::<Option<_>>()?;
        let edges = parts.iter().map(|p| p.x).chain([line.last]).collect();
        CounterLine::with_width(segments, edges, line.width, line.origin)
    }
}

pub fn change(
    id: u64,
    parts: &[Part],
    bytes: &[u8],
    split: usize,
    old: Line,
    next: Line,
    reversed: bool,
    time: f64,
) -> Option<State> {
    let (first, rest) = parts.split_at_checked(split)?;
    let mut text = Text { bytes, start: 0 };
    let mut roll = if id == 0 {
        CounterRoll::new(text.line(first, old)?)
    } else {
        with::<CounterRoll, _>(id, Clone::clone)?
    };
    roll.change(text.line(rest, next)?, reversed, time);
    let (count, bytes) = roll.glyph_capacity();
    let end = roll.end();
    Some(State {
        state: keep(|_| count, || Some(roll)),
        bytes,
        end,
    })
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Glyph {
    end: usize,
    x: f64,
    advance: f64,
    offset: f64,
    scale: f64,
    opacity: f64,
}

pub fn glyphs(id: u64, time: f64, output: &mut [Glyph], bytes: &mut [u8]) -> usize {
    with::<CounterRoll, _>(id, |roll| {
        let mut start = 0;
        let mut count = 0;
        for g in roll.glyphs(time) {
            let end = start + g.text.len();
            if end > bytes.len() || count == output.len() {
                return 0;
            }
            bytes[start..end].copy_from_slice(g.text.as_bytes());
            output[count] = Glyph {
                end,
                x: g.x,
                advance: g.advance,
                offset: g.pose.offset,
                scale: g.pose.scale,
                opacity: g.pose.opacity,
            };
            start = end;
            count += 1;
        }
        count
    })
    .unwrap_or_default()
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Action {
    index: usize,
    replaced: usize,
    kind: u8,
}

#[repr(C)]
#[derive(Default)]
pub struct Summary {
    removed: usize,
    direction: f64,
}

pub fn plan(
    parts: &[Part],
    bytes: &[u8],
    old: usize,
    leaving: usize,
    animated: bool,
    reversed: bool,
    output: &mut [Action],
) -> Option<Summary> {
    let mut text = Text { bytes, start: 0 };
    let mut read = |parts: &[Part]| {
        parts
            .iter()
            .map(|p| {
                Some(Planned {
                    segment: text.segment(p)?,
                    x: p.x,
                    y: p.y,
                    animates: p.animates != 0,
                })
            })
            .collect::<Option<Vec<_>>>()
    };
    let (old, rest) = parts.split_at_checked(old)?;
    let (leaving, next) = rest.split_at_checked(leaving)?;
    let plan = Plan::new(
        &read(old)?,
        &read(leaving)?,
        &read(next)?,
        animated,
        reversed,
    );
    let (steps, removed) = output.split_at_mut_checked(next.len())?;
    for (out, step) in steps.iter_mut().zip(plan.steps) {
        let (kind, index, replaced) = match step {
            Step::Keep(i) => (0, i, None),
            Step::Revive(i, r) => (1, i, r),
            Step::Enter(r) => (2, 0, r),
        };
        *out = Action {
            kind,
            index,
            replaced: replaced.unwrap_or(usize::MAX),
        };
    }
    for (out, &index) in removed
        .get_mut(..plan.removed.len())?
        .iter_mut()
        .zip(&plan.removed)
    {
        out.index = index;
    }
    Some(Summary {
        removed: plan.removed.len(),
        direction: plan.direction,
    })
}
