use super::*;
use loom_render::motion::{ContentPose, CounterLine, CounterRoll, RollingDigit, segments};

#[derive(Default)]
pub(super) struct Frame {
    current: HashMap<u64, Track>,
    last: HashMap<u64, Track>,
    glyphs: Vec<Glyph>,
    blocks: Vec<u32>,
    time: f64,
}

#[derive(Default)]
struct Track {
    block: u32,
    line: Option<CounterLine>,
    roll: Option<CounterRoll>,
    digits: Vec<RollingDigit>,
    pieces: HashMap<String, u32>,
}

#[derive(Clone, Copy)]
struct Glyph {
    id: u32,
    x: f32,
    y: f32,
    scale: f32,
    opacity: f32,
    clip: [f32; 4],
}

fn clear(s: &mut State, tracks: &mut HashMap<u64, Track>) {
    for (_, track) in tracks.drain() {
        for id in track.pieces.into_values() {
            s.blocks.remove(&id);
        }
    }
}

#[ffi_export]
pub fn loom_text_private_forget(page: u64) {
    STATE.with_borrow_mut(|s| {
        if let Some(mut frame) = s.private.remove(&page) {
            clear(s, &mut frame.last);
            clear(s, &mut frame.current);
        }
    });
}

#[ffi_export]
pub fn loom_text_private_begin(page: u64, time: f64) {
    STATE.with_borrow_mut(|s| {
        let mut frame = s.private.remove(&page).unwrap_or_default();
        clear(s, &mut frame.last);
        std::mem::swap(&mut frame.last, &mut frame.current);
        frame.glyphs.clear();
        frame.blocks.clear();
        frame.time = time;
        s.private.insert(page, frame);
    });
}

fn shape(s: &mut State, system: &WindowTextSystem, base: &Style, text: &str) -> u32 {
    let span = Span {
        range: 0..text.len(),
        style: base.clone(),
    };
    let row = Row {
        range: span.range.clone(),
        cut: None,
    };
    let block = Shaper::new(system, text, &[span]).block(&[row], base, None);
    store(s, Rc::new(block))
}

impl Track {
    fn update(&mut self, text: &str, line: &Line, now: f64) {
        let breaks: Vec<_> = GraphemeClusterSegmenter::new().segment_str(text).collect();
        let parts = segments(text, text, &breaks);
        let mut at = 0;
        let mut edges = vec![0.];
        for part in &parts {
            at += part.text.len();
            edges.push(f64::from(line.x(at)));
        }
        let Some(next) = CounterLine::new(parts, edges, 0.) else { return };
        if self.roll.as_ref().is_some_and(|r| !r.is_running(now)) {
            self.roll = None;
        }
        if let Some(old) = self.line.replace(next.clone())
            && old != next
        {
            self.roll.get_or_insert_with(|| CounterRoll::new(old)).change(next, false, now);
        }
    }
}

#[ffi_export]
pub fn loom_text_private_bind(page: u64, node: u32, block: u32, value: char_p::Ref<'_>) {
    let text = value.to_str();
    if text.is_empty() || text.len() > 4800 {
        return;
    }
    loom_bridge::with_page_snapshot(page, |snapshot| {
        let mut matches = snapshot.session.instances().iter().enumerate().filter(|(_, i)| i.node.0 == node);
        let Some((index, item)) = matches.next() else { return };
        if matches.next().is_some() || item.kind != loom_render::Kind::Text as u8 {
            return;
        }
        let Some(props) = item.properties.slice(snapshot.session.properties()) else {
            return;
        };
        let has = |key| props.iter().any(|p| p.key == key && p.action.is_none());
        if !has(244) {
            return;
        }
        let layout = snapshot.layout;
        let Some(element) = layout.element(index) else { return };
        if !layout.layout.tree.is_live(element) || layout.is_hidden(element) {
            return;
        }
        let id = item.identity.0;
        let area = layout.text_frame_in_page(element);
        let rolling = layout.text_roll(element);
        STATE.with_borrow_mut(|s| {
            let Some(source) = s.blocks.get(&block).cloned() else { return };
            let Storage::Private(base) = &source.source else { return };
            let [line] = &source.lines[..] else { return };
            let Some(mut frame) = s.private.remove(&page) else { return };
            let mut held = frame.last.remove(&id).unwrap_or_default();
            let mut pieces = std::mem::take(&mut held.pieces);
            let time = frame.time;
            if has(131) {
                held.update(text, line, time);
            } else {
                held = Track::default();
            }
            held.block = block;
            let mut lines = Vec::new();
            let mut isolated = None;
            let mut push = |part: &str, x: f64, advance: f64, pose: ContentPose| {
                let Some(handle) = held
                    .pieces
                    .get(part)
                    .copied()
                    .or_else(|| pieces.remove(part))
                    .or_else(|| {
                        let system = s.system.as_ref()?;
                        let system = isolated.get_or_insert_with(|| private_layout(system));
                        Some(shape(s, system, base, part))
                    })
                else {
                    return;
                };
                held.pieces.insert(part.to_owned(), handle);
                if pose.opacity > 0. {
                    lines.push((handle, x + advance * (1. - pose.scale) * 0.5, pose));
                }
            };
            if let Some(roll) = &held.roll {
                for g in roll.glyphs(time) {
                    push(g.text, g.x, g.advance, g.pose);
                }
            } else if let Some(roll) = rolling
                && let Some(digits) = RollingDigit::all(text, |_| false, roll.turns)
            {
                let mut start = 0;
                for digit in &digits {
                    let left = line.x(digit.byte);
                    let end = digit.byte + 1;
                    let advance = line.x(end) - left;
                    if digit.byte > start {
                        push(&text[start..digit.byte], f64::from(line.x(start)), 0., ContentPose::REST);
                    }
                    for (value, pose) in digit.shown(roll.progress) {
                        push(&value.to_string(), f64::from(left), f64::from(advance), pose);
                    }
                    start = end;
                }
                if start < text.len() {
                    push(&text[start..], f64::from(line.x(start)), 0., ContentPose::REST);
                }
                held.digits = digits;
            } else {
                lines.push((block, 0., ContentPose::REST));
            }
            for id in pieces.into_values() {
                s.blocks.remove(&id);
            }
            let height = source.ascent + source.descent;
            let (copies, mask) = layout.text_effects(element, time);
            let strips = mask.map_or_else(
                || vec![(area, 1.)],
                |(bounds, band)| {
                    loom_render::mask_strips::cut(
                        band,
                        loom_render::geometry::Edges::frame(bounds),
                        layout.layout.scale,
                        [1., bounds.x],
                    )
                },
            );
            for copy in 0..copies.map_or(1, |r| r.count) {
                let [dx, dy] = copies.map_or([0., 0.], |r| r.offset.map(|v| v * f64::from(copy)));
                for (strip, opacity) in &strips {
                    let alpha = opacity * copies.map_or(1., |r| r.opacity(copy));
                    let left = strip.x + dx;
                    let right = left + strip.width;
                    if frame.glyphs.len() + lines.len() > 16384 {
                        break;
                    }
                    let clip = [left as f32, (area.y + dy) as f32, right as f32, (area.y + dy + area.height) as f32];
                    if held.roll.is_some() || !held.digits.is_empty() {
                        frame.blocks.push(block);
                    }
                    for &(id, x, pose) in &lines {
                        frame.blocks.push(id);
                        frame.glyphs.push(Glyph {
                            id,
                            x: (area.x + dx + x) as f32,
                            y: (area.y + dy) as f32 + source.ascent + height * pose.offset as f32,
                            scale: pose.scale as f32,
                            opacity: (alpha * pose.opacity) as f32,
                            clip,
                        });
                    }
                }
            }
            frame.current.insert(id, held);
            s.private.insert(page, frame);
        });
    });
}

#[ffi_export]
pub fn loom_text_private_end_frame(page: u64, root: bool) -> bool {
    if root {
        LIVE.set(Some(page));
    }
    STATE.with_borrow_mut(|s| {
        let Some(mut frame) = s.private.remove(&page) else { return false };
        clear(s, &mut frame.last);
        let moves = frame.current.values().any(|track| track.roll.is_some());
        s.private.insert(page, frame);
        moves
    })
}

#[ffi_export]
pub fn loom_text_private_block(page: u64, index: usize) -> u32 {
    STATE.with_borrow(|s| s.private.get(&page)?.blocks.get(index).copied()).unwrap_or(0)
}

#[ffi_export]
pub fn loom_text_private_rolling(page: u64, block: u32, time: f64) -> bool {
    STATE.with_borrow(|s| {
        s.private.get(&page).is_some_and(|frame| {
            frame
                .current
                .values()
                .any(|track| track.block == block && track.roll.as_ref().is_some_and(|roll| roll.is_running(time)))
        })
    })
}

#[ffi_export]
pub fn loom_text_private_roll_matches(page: u64, block: u32, expected: char_p::Ref<'_>) -> bool {
    if !cfg!(feature = "capture") {
        return false;
    }
    STATE
        .with_borrow(|s| {
            let held = s.private.get(&page)?.current.values().find(|track| track.block == block)?;
            Some(
                held.digits
                    .iter()
                    .map(|digit| Some(digit.steps))
                    .eq(expected.to_str().split(',').map(|step| step.parse().ok())),
            )
        })
        .unwrap_or(false)
}

thread_local! {
    pub(in crate::desktop) static LIVE: Cell<Option<u64>> = const { Cell::new(None) };
}

pub(in crate::desktop) fn paint(page: u64, window: &mut Window, cx: &mut App) {
    let draws = STATE.with_borrow(|s| {
        let frame = s.private.get(&page)?;
        frame
            .glyphs
            .iter()
            .map(|g| Some((*g, s.blocks.get(&g.id)?.clone())))
            .collect::<Option<Vec<_>>>()
    });
    let Some(draws) = draws else { return };
    for (glyph, block) in draws {
        let [x, y, r, b] = glyph.clip;
        let bounds = crate::desktop::stage::rect(x, y, r - x, b - y);
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            block.paint(0, glyph.x, glyph.y, glyph.scale, false, glyph.opacity, None, window, cx);
        });
    }
}
