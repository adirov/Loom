use super::{Outline, Rect, Step, Words};
use loom_glass::outline;

fn input(words: &[u64]) -> Words<'_> {
    Words { words, pixels: &[] }
}

pub(super) fn path(reader: &mut Words<'_>) -> Option<Vec<Step>> {
    reader.list(2_000_000, Words::step)
}

fn box_values(rect: Rect) -> [f64; 4] {
    [rect.x, rect.y, rect.width, rect.height]
}

fn write_steps(steps: &[Step], output: &mut [f64]) -> Option<()> {
    let mut dst = output.iter_mut();
    let mut write = |tag, points: &[loom_glass::Point]| {
        *dst.next()? = tag;
        for point in points {
            *dst.next()? = point.x;
            *dst.next()? = point.y;
        }
        Some(())
    };
    for step in steps {
        match *step {
            Step::Move(a) => write(0., &[a]),
            Step::Line(a) => write(1., &[a]),
            Step::Quad(a, b) => write(2., &[a, b]),
            Step::Cubic(a, b, c) => write(3., &[a, b, c]),
            Step::Close => write(4., &[]),
        }?;
    }
    dst.next().is_none().then_some(())
}

pub(crate) fn bounds(words: &[u64], output: &mut [f64]) -> bool {
    let mut reader = input(words);
    let Some(steps) = path(&mut reader) else { return false };
    if !reader.words.is_empty() || output.len() != 4 {
        return false;
    }
    let Some(rect) = outline::bounds(&steps) else { return false };
    output.copy_from_slice(&box_values(rect));
    true
}

pub(crate) fn fit(words: &[u64], output: &mut [f64]) -> Option<()> {
    let mut reader = input(words);
    let rect = reader.rect()?;
    let source = path(&mut reader)?;
    let frame = reader.optional(path)?;
    if !reader.words.is_empty() {
        return None;
    }
    let (bounds, steps) = output.split_at_mut_checked(4)?;
    let fit = outline::fit(&source, rect, frame.as_deref())?;
    bounds.copy_from_slice(&box_values(fit.bounds));
    write_steps(&fit.steps, steps)
}

pub(crate) fn make(words: &[u64], output: &mut [f64]) -> Option<Outline> {
    let mut reader = input(words);
    let bounds = reader.rect()?;
    let rect = reader.rect()?;
    let origin = reader.point()?;
    let scale = reader.number()?;
    let steps = path(&mut reader)?;
    if !reader.words.is_empty() {
        return None;
    }
    let (boxes, moved) = output.split_at_mut_checked(8)?;
    let mut shape = outline::outline(&steps, bounds, rect, origin, scale);
    boxes[..4].copy_from_slice(&shape.box_rect);
    boxes[4..].copy_from_slice(&shape.rect);
    write_steps(&shape.steps, moved)?;
    shape.steps = Vec::new();
    Some(shape)
}

pub(crate) fn rings(words: &[u64], width: usize, height: usize) -> Option<Vec<u8>> {
    let mut reader = input(words);
    let rect = reader.rect()?;
    let scale = reader.number()?;
    let mut rings = Vec::new();
    while !reader.words.is_empty() {
        rings.push(reader.list(usize::MAX, Words::point)?);
    }
    outline::coverage(&rings, rect, scale, width, height)
}
