use crate::desktop::runtime_render::resources::{Face, Row as RenderRow, Span};

fn style(face: Face<'_>, gap: f32, kern: f32) -> super::Style {
    let family = face.family.split('\0').next().unwrap_or("");
    super::text_style(
        family,
        face.size,
        face.weight,
        face.flags,
        face.color,
        gap,
        kern,
    )
}

fn raw_text_key(source: &str, spans: &[Span<'_>], base: Face<'_>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = super::FastHash::default();
    source.hash(&mut hasher);
    for span in spans {
        let end = (span.bytes.start + span.bytes.count) as usize;
        if span.attachment.is_some() {
            let size = super::finite(span.face.size).clamp(1., 400.);
            let gpui::Hsla { h, s, l, a } = gpui::Hsla::from(gpui::rgba(0));
            (end, [size, 400., h, s, l, a].map(super::f32_key)).hash(&mut hasher);
        } else {
            let size = super::finite(span.face.size).clamp(1., 400.);
            let weight = super::finite(span.face.weight).clamp(100., 900.);
            let gpui::Hsla { h, s, l, a } = gpui::Hsla::from(gpui::rgba(span.face.color));
            (end, [size, weight, h, s, l, a].map(super::f32_key)).hash(&mut hasher);
        }
    }
    let size = super::finite(base.size).clamp(1., 400.);
    let weight = super::finite(base.weight).clamp(100., 900.);
    let gpui::Hsla { h, s, l, a } = gpui::Hsla::from(gpui::rgba(base.color));
    (source.len(), [size, weight, h, s, l, a].map(super::f32_key)).hash(&mut hasher);
    hasher.finish()
}

fn style_matches_face(style: &super::Style, face: Face<'_>, gap: f32, kern: f32) -> bool {
    let family = face.family.split('\0').next().unwrap_or("");
    let expected_kern = super::finite(kern);
    style.attachment.is_none()
        && style.raw_flags == (face.flags & 0xffff_000f)
        && style.size == super::finite(face.size).clamp(1., 400.)
        && style.color == gpui::Hsla::from(gpui::rgba(face.color))
        && style.gap == super::finite(gap).max(0.)
        && style.kern == expected_kern
        && style.underline == (face.flags & 2 != 0)
        && style.strike == (face.flags & 4 != 0)
        && style.asked.1 == super::finite(face.weight).clamp(100., 900.)
        && style.asked.0.as_ref() == family
}

fn style_matches_span(style: &super::Style, span: &Span<'_>) -> bool {
    if let Some(width) = span.attachment {
        style.attachment == Some(super::finite(width).max(0.))
            && style.size == super::finite(span.face.size).clamp(1., 400.)
            && style.gap == super::finite(span.gap).max(0.)
            && style.color == gpui::Hsla::from(gpui::rgba(0))
            && style.kern == 0.
            && !style.underline
            && !style.strike
            && style.raw_flags == 0
            && style.font.family.as_ref() == ".SystemUIFont"
    } else {
        style_matches_face(style, span.face, span.gap, span.kern)
    }
}

pub(in crate::desktop) fn prepare(
    source: &str,
    base: Face<'_>,
    spans: &[Span<'_>],
    rows: &[RenderRow],
) -> u32 {
    let _stage = crate::desktop::stages::enter(crate::desktop::stages::Stage::Shaping);
    super::STATE.with_borrow_mut(|s| {
        let Some(system) = s.system.clone() else {
            return 0;
        };
        let mut known_miss = None;
        if !source.contains('\0') {
            let key = raw_text_key(source, spans, base);
            let newest = s
                .texts
                .get(&key)
                .and_then(|id| s.blocks.get(id))
                .or_else(|| s.recent.get(&key));
            if newest.is_none() {
                known_miss = Some(key);
            }
            let matched = newest.and_then(|block| match &block.source {
                super::Storage::Saved(saved)
                    if saved.text == source
                        && saved.spans.len() == spans.len()
                        && style_matches_face(&saved.base, base, 0., 0.)
                        && saved.spans.iter().zip(spans.iter()).all(|(a, b)| {
                            a.range.start == b.bytes.start as usize
                                && a.range.end == (b.bytes.start + b.bytes.count) as usize
                                && style_matches_span(&a.style, b)
                        }) =>
                {
                    Some((block.clone(), saved.clone()))
                }
                _ => None,
            });
            if let Some((known, saved)) = matched {
                let rows_same = known.lines.len() == rows.len()
                    && known.lines.iter().zip(rows.iter()).all(|(line, row)| {
                        let start = row.bytes.start as usize;
                        let end = start + row.bytes.count as usize;
                        let cut = row
                            .cut
                            .map(|c| c.start as usize..(c.start + c.count) as usize);
                        line.row.range.start == start
                            && line.row.range.end == end
                            && line.row.cut == cut
                    });
                if rows_same {
                    return super::store(s, known);
                }
                s.rows.clear();
                s.rows.reserve(rows.len());
                for row in rows {
                    let start = row.bytes.start as usize;
                    let end = start + row.bytes.count as usize;
                    let cut = row
                        .cut
                        .map(|c| c.start as usize..(c.start + c.count) as usize);
                    s.rows.push(super::Row {
                        range: start..end,
                        cut,
                    });
                }
                let shaper = super::Shaper {
                    system: &system,
                    text: &saved.text,
                    spans: &saved.spans,
                    order: saved.order.clone(),
                    has_tabs: saved.text.contains('\t'),
                };
                let mut block = shaper.block_with_kept(&s.rows, &saved.base, Some(&known), usize::MAX);
                block.source = super::Storage::Saved(saved);
                return super::store(s, std::rc::Rc::new(block));
            }
        }
        s.text.clear();
        s.spans.clear();
        s.base = None;
        s.rows.clear();
        s.text.reserve(source.len());
        s.spans.reserve(spans.len());
        s.rows.reserve(rows.len());
        let has_nul = source.contains('\0');
        for span in spans {
            let start_in_src = span.bytes.start as usize;
            let end_in_src = start_in_src + span.bytes.count as usize;
            let piece = &source[start_in_src..end_in_src];
            let style = if let Some(width) = span.attachment {
                super::Style {
                    font: gpui::font(".SystemUIFont"),
                    size: super::finite(span.face.size).clamp(1., 400.),
                    color: gpui::rgba(0).into(),
                    gap: super::finite(span.gap).max(0.),
                    underline: false,
                    strike: false,
                    kern: 0.,
                    attachment: Some(super::finite(width).max(0.)),
                    raw_flags: 0,
                    asked: Default::default(),
                }
            } else {
                let family = span.face.family.split('\0').next().unwrap_or("");
                super::text_style_with_state(
                    s,
                    family,
                    span.face.size,
                    span.face.weight,
                    span.face.flags,
                    span.face.color,
                    span.gap,
                    span.kern,
                )
            };
            let start = s.text.len();
            if has_nul && piece.contains('\0') {
                s.text.push_str(&piece.replace('\0', " "));
            } else {
                s.text.push_str(piece);
            }
            let end = s.text.len();
            s.spans.push(super::Span {
                range: start..end,
                style,
            });
        }
        let base_family = base.family.split('\0').next().unwrap_or("");
        let base_style = super::text_style_with_state(
            s,
            base_family,
            base.size,
            base.weight,
            base.flags,
            base.color,
            0.,
            0.,
        );
        for row in rows {
            let start = row.bytes.start as usize;
            let end = start + row.bytes.count as usize;
            let cut = row
                .cut
                .map(|c| c.start as usize..(c.start + c.count) as usize);
            s.rows.push(super::Row {
                range: start..end,
                cut,
            });
        }
        super::finish_block(s, system, base_style, known_miss)
    })
}

fn hash_single_clusters(source: &str, family: &str, size: u32, weight: u32, flags: u32, kern: u32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = super::FastHash::default();
    1usize.hash(&mut hasher);
    source.hash(&mut hasher);
    family.hash(&mut hasher);
    (source.len() as u32, size, weight, flags, kern).hash(&mut hasher);
    hasher.finish()
}

fn hash_joined_clusters(source: &str, spans: &[Span<'_>]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = super::FastHash::default();
    spans.len().hash(&mut hasher);
    source.hash(&mut hasher);
    let mut start = 0usize;
    for span in spans {
        let end = (start + span.bytes.count as usize).min(source.len());
        start = end;
        let family = span.face.family.split('\0').next().unwrap_or("");
        family.hash(&mut hasher);
        (
            end as u32,
            super::f32_key(span.face.size),
            super::f32_key(span.face.weight),
            span.face.flags & !6,
            super::f32_key(span.kern),
        )
            .hash(&mut hasher);
    }
    hasher.finish()
}

pub(in crate::desktop) fn owned_clusters(
    source: &str,
    face: Face<'_>,
    kern: f32,
    private: bool,
) -> std::rc::Rc<[super::LoomTextCluster]> {
    let count = super::shape_layout(source, face.family, face.size, face.weight, face.flags, kern, private);
    super::STATE.with_borrow_mut(|state| {
        let clusters = std::rc::Rc::from(&state.clusters[..count as usize]);
        if private {
            state.clusters.clear();
        }
        clusters
    })
}

pub(in crate::desktop) fn shape(
    source: &str,
    face: Face<'_>,
    kern: f32,
) -> std::rc::Rc<[super::LoomTextCluster]> {
    let plain;
    let source = if source.contains('\0') {
        plain = source.replace('\0', " ");
        plain.as_str()
    } else {
        source
    };
    let family = face.family.split('\0').next().unwrap_or("");
    let size_k = super::f32_key(face.size);
    let weight_k = super::f32_key(face.weight);
    let flags_k = face.flags & !6;
    let kern_k = super::f32_key(kern);
    let hash = if source.len() <= super::MAX_CACHED_TEXT {
        let h = hash_single_clusters(source, family, size_k, weight_k, flags_k, kern_k);
        let hit = super::STATE.with_borrow(|s| {
            s.system.as_ref()?;
            let entry = s.cluster_cache.get(&h)?;
            if entry.text.as_ref() == source && entry.spans.len() == 1 {
                let sp = &entry.spans[0];
                if sp.family.as_ref() == family
                    && sp.end == source.len() as u32
                    && sp.size == size_k
                    && sp.weight == weight_k
                    && sp.flags == flags_k
                    && sp.kern == kern_k
                {
                    return Some(entry.clusters.clone());
                }
            }
            None
        });
        if let Some(hit) = hit {
            return hit;
        }
        Some(h)
    } else {
        None
    };
    let borrowed = super::loom_ink_begin();
    let shaped = owned_clusters(source, Face { family, ..face }, kern, false);
    super::STATE.with_borrow_mut(|s| {
        if !borrowed
            && let Some(h) = hash
            && s.system.is_some()
        {
            if !s.cluster_cache.contains_key(&h) {
                while s.cluster_order.len() >= super::RECENT_CLUSTERS {
                    if let Some(old) = s.cluster_order.pop_front() {
                        s.cluster_cache.remove(&old);
                    }
                }
                s.cluster_order.push_back(h);
            }
            s.cluster_cache.insert(
                h,
                super::CachedClusters {
                    text: source.into(),
                    spans: Box::new([super::ClusterSpanKey {
                        family: super::shared_family(family),
                        end: source.len() as u32,
                        size: size_k,
                        weight: weight_k,
                        flags: flags_k,
                        kern: kern_k,
                    }]),
                    clusters: shaped.clone(),
                },
            );
        }
    });
    if borrowed {
        super::loom_ink_end();
    }
    shaped
}

pub(in crate::desktop) fn shape_joined(source: &str, spans: &[Span<'_>]) -> std::rc::Rc<[super::LoomTextCluster]> {
    let plain;
    let source = if source.contains('\0') {
        plain = source.replace('\0', " ");
        plain.as_str()
    } else {
        source
    };
    let hash = if source.len() <= super::MAX_CACHED_TEXT {
        let h = hash_joined_clusters(source, spans);
        let hit = super::STATE.with_borrow(|s| {
            s.system.as_ref()?;
            let entry = s.cluster_cache.get(&h)?;
            if entry.text.as_ref() != source || entry.spans.len() != spans.len() {
                return None;
            }
            let mut start = 0usize;
            for (cached, span) in entry.spans.iter().zip(spans) {
                let end = (start + span.bytes.count as usize).min(source.len());
                start = end;
                let family = span.face.family.split('\0').next().unwrap_or("");
                if cached.family.as_ref() != family
                    || cached.end != end as u32
                    || cached.size != super::f32_key(span.face.size)
                    || cached.weight != super::f32_key(span.face.weight)
                    || cached.flags != (span.face.flags & !6)
                    || cached.kern != super::f32_key(span.kern)
                {
                    return None;
                }
            }
            Some(entry.clusters.clone())
        });
        if let Some(hit) = hit {
            return hit;
        }
        Some(h)
    } else {
        None
    };
    let borrowed = super::loom_ink_begin();
    let mut start = 0;
    let built: Vec<_> = spans
        .iter()
        .map(|span| {
            let end = (start + span.bytes.count as usize).min(source.len());
            let range = std::mem::replace(&mut start, end)..end;
            let mut style = style(span.face, 0., span.kern);
            super::add_fallbacks(&mut style.font, &source[range.clone()]);
            super::Span { range, style }
        })
        .collect();
    let count = super::system().filter(|_| source.len() <= super::MAX_TEXT).map_or(0, |system| super::shape_spans(&system, source, &built));
    let shaped = super::STATE.with_borrow_mut(|s| {
        let shaped: std::rc::Rc<[super::LoomTextCluster]> =
            std::rc::Rc::from(&s.clusters[..count as usize]);
        if !borrowed
            && let Some(h) = hash
            && s.system.is_some()
        {
            if !s.cluster_cache.contains_key(&h) {
                while s.cluster_order.len() >= super::RECENT_CLUSTERS {
                    if let Some(old) = s.cluster_order.pop_front() {
                        s.cluster_cache.remove(&old);
                    }
                }
                s.cluster_order.push_back(h);
            }
            let mut pos = 0usize;
            let keys: Box<[_]> = spans
                .iter()
                .map(|span| {
                    let end = (pos + span.bytes.count as usize).min(source.len());
                    pos = end;
                    let family = span.face.family.split('\0').next().unwrap_or("");
                    super::ClusterSpanKey {
                        family: super::shared_family(family),
                        end: end as u32,
                        size: super::f32_key(span.face.size),
                        weight: super::f32_key(span.face.weight),
                        flags: span.face.flags & !6,
                        kern: super::f32_key(span.kern),
                    }
                })
                .collect();
            s.cluster_cache.insert(
                h,
                super::CachedClusters {
                    text: source.into(),
                    spans: keys,
                    clusters: shaped.clone(),
                },
            );
        }
        shaped
    });
    if borrowed {
        super::loom_ink_end();
    }
    shaped
}

pub(in crate::desktop) fn plain_lines_valid(
    lines: &[loom_render::list::TextLine],
) -> Result<bool, crate::desktop::runtime_render::Error> {
    use crate::desktop::runtime_render::Error;
    super::STATE.with_borrow(|state| {
        let mut last: Option<(u32, usize)> = None;
        for line in lines {
            if let Some((id, count)) = last
                && id == line.block
            {
                if (line.line as usize) >= count {
                    return Err(Error::Resource);
                }
                continue;
            }
            let block = state.blocks.get(&line.block).ok_or(Error::Resource)?;
            if matches!(block.source, super::Storage::Piece(..)) {
                return Ok(false);
            }
            let count = block.lines.len();
            if (line.line as usize) >= count {
                return Err(Error::Resource);
            }
            last = Some((line.block, count));
        }
        Ok(true)
    })
}

pub(in crate::desktop) fn line_clip(
    handle: u32,
    line: u32,
) -> Result<Option<std::ops::Range<f32>>, crate::desktop::runtime_render::Error> {
    use crate::desktop::runtime_render::Error;
    super::STATE.with_borrow(|state| {
        let block = state.blocks.get(&handle).ok_or(Error::Resource)?;
        match &block.source {
            super::Storage::Piece(_, passes) => passes
                .get(line as usize)
                .map(|pass| pass.clip.clone())
                .ok_or(Error::Resource),
            _ if (line as usize) < block.lines.len() => Ok(None),
            _ => Err(Error::Resource),
        }
    })
}

pub(in crate::desktop) fn has_line(handle: u32, line: u32) -> bool {
    line_clip(handle, line).is_ok()
}

#[derive(Default)]
pub(super) struct Lease {
    readers: usize,
    released: bool,
}

fn remember_recent(state: &mut super::State, block: std::rc::Rc<super::Block>) {
    if block.lines.len() > 24 {
        return;
    }
    let Some(source) = block.source.as_ref() else {
        return;
    };
    if source.is_outdated.get() || source.text.len() > super::MAX_CACHED_TEXT {
        return;
    }
    let key = source.key;
    if !state.recent.contains_key(&key) {
        while state.recent_order.len() >= super::RECENT_BLOCKS {
            if let Some(old) = state.recent_order.pop_front() {
                state.recent.remove(&old);
            }
        }
        state.recent_order.push_back(key);
    }
    state.recent.insert(key, block);
}

pub(in crate::desktop) fn release(handle: u32) {
    let _ = super::STATE.try_with(|state| {
        let mut state = state.borrow_mut();
        if let Some(held) = state.retained.get_mut(&handle) {
            held.released = true;
        } else if let Some(removed) = state.blocks.remove(&handle) {
            super::remove_source(&mut state, handle, &removed);
            remember_recent(&mut state, removed);
        }
    });
}

#[derive(Default)]
pub(in crate::desktop) struct Retained(Vec<u32>);

impl Retained {
    pub(in crate::desktop) fn replace(&mut self, handles: impl Iterator<Item = u32>) {
        let _ = super::STATE.try_with(|state| {
            let mut state = state.borrow_mut();
            let old = self.0.len();
            let mut last = None;
            for handle in handles {
                if last == Some(handle) {
                    continue;
                }
                last = Some(handle);
                state.retained.entry(handle).or_default().readers += 1;
                self.0.push(handle);
            }
            for handle in self.0.drain(..old) {
                let Some(held) = state.retained.get_mut(&handle) else {
                    continue;
                };
                held.readers -= 1;
                if held.readers == 0 {
                    let released = held.released;
                    state.retained.remove(&handle);
                    if released && let Some(block) = state.blocks.remove(&handle) {
                        super::remove_source(&mut state, handle, &block);
                    }
                }
            }
        });
    }
}

impl Drop for Retained {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            self.replace(std::iter::empty());
        }
    }
}

use crate::desktop::runtime_render::{
    BoxShape, Error, Picture, TableRange,
    resources::{MeasuredLine, ShapedText},
};
use loom_render::inline::{Band, Mark, image_fragments};

impl ShapedText {
    pub fn measure_lines(&self, target: &mut Vec<MeasuredLine>) -> Result<[f64; 2], Error> {
        let block = super::block(self.handle()).ok_or(Error::Resource)?;
        target.clear();
        target.extend(block.lines.iter().map(|line| MeasuredLine {
            width: f64::from(line.width),
            right_to_left: line.segments.iter().any(|segment| segment.rtl),
        }));
        Ok(block.line_height().map(f64::from))
    }

    pub fn inline_pictures(
        &self,
        marks: &[Mark],
        bands: &[Band],
        pictures: &mut Vec<Picture>,
        settle: impl Fn(&Mark, loom_render::Frame) -> loom_render::Frame,
    ) -> Result<TableRange, Error> {
        self.inline_frames(marks, bands, pictures, false, settle)
    }

    pub(crate) fn inline_frames(
        &self,
        marks: &[Mark],
        bands: &[Band],
        pictures: &mut Vec<Picture>,
        concealed: bool,
        settle: impl Fn(&Mark, loom_render::Frame) -> loom_render::Frame,
    ) -> Result<TableRange, Error> {
        let block = super::block(self.handle()).ok_or(Error::Resource)?;
        if bands.len() > block.lines.len() {
            return Err(Error::Index);
        }
        let start = pictures.len();
        if start > loom_render::list::MAX_COMMANDS {
            return Err(Error::Limit);
        }
        let [ascent, descent] = block.line_height().map(f64::from);
        let result = image_fragments(
            marks,
            concealed,
            bands.len(),
            |line| {
                let range = &block.lines[line].row.range;
                range.start as u32..range.end as u32
            },
            |fragment, mark| {
                let line = &block.lines[fragment.line];
                let bytes = fragment.bytes.start as usize..fragment.bytes.end as usize;
                if line
                    .row
                    .cut
                    .as_ref()
                    .is_some_and(|cut| cut.start <= bytes.start && bytes.end <= cut.end)
                {
                    return Ok(());
                }
                let extent = line.extent(bytes);
                let frame = bands[fragment.line].picture(
                    mark,
                    extent.left.into(),
                    extent.right.into(),
                    ascent + descent,
                )?;
                let frame = settle(mark, frame);
                if pictures.len() >= loom_render::list::MAX_COMMANDS {
                    return Err(Error::Limit);
                }
                let picture = Picture {
                    handle: fragment.image,
                    time: 0.,
                    image: frame,
                    shape: BoxShape {
                        frame,
                        ..Default::default()
                    },
                    tint: mark.tint,
                    opacity: mark.shown as f32,
                    grows: 1.,
                };
                if !picture.valid() {
                    return Err(Error::Geometry);
                }
                pictures.push(picture);
                Ok(())
            },
        );
        if let Err(error) = result {
            pictures.truncate(start);
            return Err(error);
        }
        Ok(TableRange {
            start: start as u32,
            count: (pictures.len() - start) as u32,
        })
    }
}

fn hash_str(source: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = super::FastHash::default();
    source.hash(&mut hasher);
    hasher.finish()
}

pub(in crate::desktop) fn breaks_rc(source: &str) -> std::rc::Rc<[u32]> {
    if source.is_empty() {
        return std::rc::Rc::default();
    }
    if source.len() <= super::MAX_CACHED_TEXT {
        let hash = hash_str(source);
        let hit = super::STATE.with_borrow(|s| {
            let (text, cached) = s.break_cache.get(&hash)?;
            (text.as_ref() == source).then(|| cached.clone())
        });
        if let Some(hit) = hit {
            return hit;
        }
        let mut out = Vec::new();
        super::line_breaks(source, 0, |_, units| out.push(units));
        let cached: std::rc::Rc<[u32]> = std::rc::Rc::from(out);
        super::STATE.with_borrow_mut(|s| {
            if !s.break_cache.contains_key(&hash) {
                while s.break_order.len() >= super::RECENT_BREAKS {
                    if let Some(old) = s.break_order.pop_front() {
                        s.break_cache.remove(&old);
                    }
                }
                s.break_order.push_back(hash);
            }
            s.break_cache.insert(hash, (source.into(), cached.clone()));
        });
        return cached;
    }
    super::measure_breaks(source);
    super::STATE.with_borrow(|s| s.breaks.iter().map(|v| v.1).collect())
}

pub(in crate::desktop) fn breaks(source: &str, out: &mut Vec<u32>) {
    out.clear();
    if source.is_empty() {
        return;
    }
    let cached = breaks_rc(source);
    out.extend_from_slice(&cached);
}

pub(in crate::desktop) fn levels(source: &str, out: &mut Vec<super::LoomTextLevel>) {
    super::measure_levels(source);
    super::STATE.with_borrow(|s| out.clone_from(&s.parts));
}

pub(in crate::desktop) fn metrics(face: Face<'_>) -> super::LoomTextFace {
    let family = face.family.split('\0').next().unwrap_or("");
    let mut made = super::measure_face(family, face.size, face.weight, face.flags);
    if family == ".SystemUIFont" && let Some(line) = super::system_line(face.size) {
        [made.ascent, made.descent] = line;
    }
    made
}

pub(in crate::desktop) fn glyph_edges(row: loom_render::list::TextLine, byte: usize) -> loom_render::page_text::caret_places::GlyphEdges {
    let glyph = super::loom_text_glyph(row.block, row.line, byte as u32);
    loom_render::page_text::caret_places::GlyphEdges {
        byte: glyph.start as usize,
        left: glyph.left.into(),
        right: glyph.right.into(),
        rtl: glyph.backwards,
        count: glyph.glyphs as usize,
    }
}

pub(in crate::desktop) fn feature_set(tags: &[&str]) -> u32 {
    super::STATE.with_borrow_mut(|state| {
        for index in 0x8000..0x83ff {
            match state.features.get(&index) {
                Some(known) if known == tags => return index,
                Some(_) => continue,
                None => {
                    let features = tags.iter().map(|tag| (*tag).to_owned()).collect();
                    state.features.insert(index, features);
                    return index;
                }
            }
        }
        0
    })
}

pub(in crate::desktop) fn features(set: u16, tags: &[&str]) {
    super::STATE.with_borrow_mut(|s| {
        s.features.insert(
            u32::from(set),
            tags.iter().map(|t| (*t).to_owned()).collect(),
        );
        s.face_metrics.clear();
        s.cluster_cache.clear();
        s.cluster_order.clear();
        s.recent.clear();
        s.recent_order.clear();
    });
}
