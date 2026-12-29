use super::{Error, TableRange, desktop_field, resources};
use loom_render::{runtime::Size, text::TextPress};
use loom_render::text::line_fit::{self, Cluster as MeasuredCluster, advance, next};
use resources::{Face, Paragraphs, Row, Span};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
    rc::Rc,
};

const HARD: u8 = 1;
const WHITESPACE: u8 = 2;
const BLANK: u8 = 4;
const TAB: u8 = 8;
const ALLOWED: u8 = 16;
const ONE_UNIT: u8 = 32;

const MAX_CLUSTER_ENTRIES: usize = 512;
const MAX_CLUSTER_KEY_BYTES: usize = 16_384;
const MAX_CLUSTER_STORAGE: usize = 1 << 20;

#[derive(Default)]
struct IdentityHash(u64);

impl Hasher for IdentityHash {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        self.0 = hash_bytes(bytes);
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = value;
    }
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut state = 0xcbf2_9ce4_8422_2325_u64;
    let mut chunks = bytes.chunks_exact(8);
    for chunk in &mut chunks {
        let word = u64::from_le_bytes([
            chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
        ]);
        state = (state ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    let rem = chunks.remainder();
    if !rem.is_empty() {
        let mut word = 0u64;
        for (i, &b) in rem.iter().enumerate() {
            word |= u64::from(b) << (i * 8);
        }
        state = (state ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    state ^= state >> 33;
    state = state.wrapping_mul(0xff51_afd7_ed55_8ccd);
    state ^ (state >> 33)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Cut {
    End,
    Middle,
    Start,
    Clip,
    Balance,
}

impl Cut {
    pub(super) fn named(name: &str) -> Self {
        match name {
            "middle" => Self::Middle,
            "head" | "start" => Self::Start,
            "clip" => Self::Clip,
            "balance" => Self::Balance,
            _ => Self::End,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Flow {
    Drawn,
    Contained,
    Shaped,
    Measured,
}

#[derive(Clone, Copy)]
struct Cluster {
    advance: f64,
    end: u32,
    flags: u8,
}

impl Cluster {
    fn one_unit(self) -> bool {
        self.flags & ONE_UNIT != 0
    }
}

impl MeasuredCluster for Cluster {
    fn width(self) -> f64 { self.advance }

    #[inline(always)]
    fn hard(self) -> bool {
        self.flags & HARD != 0
    }

    #[inline(always)]
    fn whitespace(self) -> bool {
        self.flags & WHITESPACE != 0
    }

    #[inline(always)]
    fn blank(self) -> bool {
        self.flags & BLANK != 0
    }

    #[inline(always)]
    fn tab(self) -> bool {
        self.flags & TAB != 0
    }

    #[inline(always)]
    fn allowed(self) -> bool {
        self.flags & ALLOWED != 0
    }
}

struct CachedClusters {
    key_start: u32,
    key_len: u32,
    next: u32,
    clusters: Rc<[Cluster]>,
}

#[derive(Default)]
struct ClusterCache {
    generation: u64,
    heads: HashMap<u64, u32, BuildHasherDefault<IdentityHash>>,
    items: Vec<CachedClusters>,
    key_bytes: Vec<u8>,
    scratch: Vec<u8>,
}

impl ClusterCache {
    fn sync(&mut self, generation: u64) {
        if self.generation != generation {
            self.clear();
            self.generation = generation;
        }
    }

    fn clear(&mut self) {
        self.heads.clear();
        self.items.clear();
        self.key_bytes.clear();
    }

    fn encode(&mut self, text: &str, spans: &[Span<'_>]) -> Option<u64> {
        let est = 8 + text.len() + spans.len() * 32;
        if est > MAX_CLUSTER_KEY_BYTES {
            return None;
        }
        self.scratch.clear();
        self.scratch.extend_from_slice(&(text.len() as u32).to_le_bytes());
        self.scratch.extend_from_slice(text.as_bytes());
        self.scratch.extend_from_slice(&(spans.len() as u32).to_le_bytes());
        for span in spans {
            let family = span.face.family.as_bytes();
            if self.scratch.len() + 36 + family.len() > MAX_CLUSTER_KEY_BYTES {
                return None;
            }
            self.scratch.extend_from_slice(&span.bytes.start.to_le_bytes());
            self.scratch.extend_from_slice(&span.bytes.count.to_le_bytes());
            self.scratch.extend_from_slice(&(family.len() as u32).to_le_bytes());
            self.scratch.extend_from_slice(family);
            self.scratch.extend_from_slice(&span.face.size.to_bits().to_le_bytes());
            self.scratch.extend_from_slice(&span.face.weight.to_bits().to_le_bytes());
            self.scratch.extend_from_slice(&(span.face.flags & !6).to_le_bytes());
            self.scratch.extend_from_slice(&span.gap.to_bits().to_le_bytes());
            self.scratch.extend_from_slice(&span.kern.to_bits().to_le_bytes());
            let (has_att, att) = match span.attachment {
                Some(w) => (1u8, w.to_bits()),
                None => (0u8, 0u32),
            };
            self.scratch.push(has_att);
            self.scratch.extend_from_slice(&att.to_le_bytes());
        }
        Some(hash_bytes(&self.scratch))
    }

    fn lookup(&self, hash: u64) -> Option<Rc<[Cluster]>> {
        let mut index = *self.heads.get(&hash)?;
        let needle = self.scratch.as_slice();
        while index != u32::MAX {
            let item = &self.items[index as usize];
            let start = item.key_start as usize;
            let end = start + item.key_len as usize;
            if &self.key_bytes[start..end] == needle {
                return Some(item.clusters.clone());
            }
            index = item.next;
        }
        None
    }

    fn insert(&mut self, hash: u64, clusters: Rc<[Cluster]>) {
        if self.items.len() >= MAX_CLUSTER_ENTRIES
            || self.key_bytes.len() + self.scratch.len() > MAX_CLUSTER_STORAGE
        {
            self.clear();
        }
        let key_start = self.key_bytes.len() as u32;
        let key_len = self.scratch.len() as u32;
        self.key_bytes.extend_from_slice(&self.scratch);
        let index = self.items.len() as u32;
        let next = self.heads.insert(hash, index).unwrap_or(u32::MAX);
        self.items.push(CachedClusters {
            key_start,
            key_len,
            next,
            clusters,
        });
    }
}

thread_local! {
    static CLUSTERS: RefCell<ClusterCache> = RefCell::new(ClusterCache::default());
}

fn range(start: u32, end: u32) -> TableRange {
    TableRange {
        start,
        count: end - start,
    }
}

fn clusters(cache: &mut Paragraphs, text: &str, spans: &[Span<'_>]) -> Result<Rc<[Cluster]>, Error> {
    let generation = crate::desktop::text::generation();
    let cached = CLUSTERS.with_borrow_mut(|table| {
        table.sync(generation);
        let hash = table.encode(text, spans)?;
        Some((hash, table.lookup(hash)))
    });
    if let Some((_, Some(hit))) = cached {
        return Ok(hit);
    }
    let breaks = resources::line_breaks_rc(text)?;
    let mut result = Vec::new();
    let mut end_idx = 0usize;
    let mut utf16 = 0;
    let mut left = spans;
    let has_tabs = text.contains('\t');
    while let Some(first) = left.first() {
        let alike = |span: &&Span<'_>| {
            !has_tabs && span.attachment.is_none() && span.face.size == first.face.size && span.kern == first.kern
        };
        let count = left.iter().take_while(alike).count().max(1);
        let (group, rest) = left.split_at(count);
        left = rest;
        let bytes = range(first.bytes.start, group[count - 1].bytes.start + group[count - 1].bytes.count);
        let part = bytes.slice(text.as_bytes()).ok_or(Error::Index)?;
        let part = std::str::from_utf8(part).map_err(|_| Error::Index)?;
        if let Some(advance) = first.attachment {
            utf16 += part.encode_utf16().count() as u32;
            while breaks.get(end_idx).is_some_and(|&n| n < utf16) {
                end_idx += 1;
            }
            if !part.is_empty() {
                result.push(Cluster {
                    end: bytes.start + bytes.count,
                    advance: f64::from(advance) + f64::from(first.gap),
                    flags: if breaks.get(end_idx) == Some(&utf16) { ALLOWED } else { 0 },
                });
            }
            continue;
        }
        let shaped = if count == 1 {
            cache.clusters(part, first.face, first.kern, true)?
        } else {
            cache.joined(part, group)?
        };
        result.reserve(shaped.len());
        let part_bytes = part.as_bytes();
        let mut offset = 0usize;
        let mut gap_idx = 0usize;
        for c in shaped.iter() {
            let start = offset;
            let mut flags = if c.length == 1
                && let Some(&b) = part_bytes.get(offset)
                && b < 0x80
            {
                offset += 1;
                match b {
                    b' ' => WHITESPACE | BLANK,
                    b'\t' => WHITESPACE | BLANK | TAB,
                    b'\n' | b'\r' | 0x0b | 0x0c => HARD | WHITESPACE | BLANK,
                    _ => 0,
                }
            } else {
                let mut units = 0;
                while units < c.length {
                    let ch = part[offset..].chars().next().ok_or(Error::Index)?;
                    units += ch.len_utf16() as u32;
                    offset += ch.len_utf8();
                }
                if units != c.length || start == offset {
                    return Err(Error::Index);
                }
                let piece = &part[start..offset];
                let whitespace = piece.chars().all(char::is_whitespace);
                let mut f = 0u8;
                if piece.chars().any(|ch| line_fit::hard_break(ch.into())) {
                    f |= HARD;
                }
                if whitespace {
                    f |= WHITESPACE;
                    if !piece.chars().any(|ch| line_fit::kept_space(ch.into())) {
                        f |= BLANK;
                    }
                }
                if piece == "\t" {
                    f |= TAB;
                }
                f
            };
            if c.length == 1 {
                flags |= ONE_UNIT;
            }
            let end = bytes.start + offset as u32;
            utf16 += c.length;
            while breaks.get(end_idx).is_some_and(|&n| n < utf16) {
                end_idx += 1;
            }
            let mut advance = if flags & TAB != 0 { 0. } else { f64::from(c.advance) };
            while let Some(span) = group.get(gap_idx) {
                if span.bytes.start + span.bytes.count <= end {
                    advance += f64::from(span.gap);
                    gap_idx += 1;
                } else {
                    break;
                }
            }
            if breaks.get(end_idx) == Some(&utf16) {
                flags |= ALLOWED;
            }
            result.push(Cluster {
                end,
                advance,
                flags,
            });
        }
        if offset != part.len() {
            return Err(Error::Resource);
        }
    }
    let out: Rc<[Cluster]> = Rc::from(result);
    if let Some((hash, None)) = cached {
        let now = crate::desktop::text::generation();
        if now == generation {
            CLUSTERS.with_borrow_mut(|table| {
                table.sync(now);
                table.insert(hash, out.clone());
            });
        }
    }
    Ok(out)
}

fn resolved(cs: &[Cluster], start: usize) -> Cow<'_, [Cluster]> {
    if !cs[start..].iter().any(|c| c.tab()) {
        return Cow::Borrowed(cs);
    }
    let mut line = cs.to_vec();
    let mut x = 0.;
    for cluster in &mut line[start..] {
        let end = advance(x, cluster);
        *cluster = Cluster { advance: end - x, flags: cluster.flags & !TAB, ..*cluster };
        x = end;
    }
    Cow::Owned(line)
}

fn wrapped(cs: &[Cluster], start: usize, width: f64, flow: Flow) -> usize {
    let end = next(cs, start, width);
    let wide = cs.get(start).filter(|c| !c.hard() && !c.blank() && advance(0., *c) > width);
    let spaces = |kept: fn(&Cluster) -> bool| cs[start + 1..].iter().take_while(|c| kept(c)).count();
    match (wide, flow) {
        (Some(_), Flow::Contained) => {
            let end = end + spaces(|c| c.whitespace() && !c.tab() && !c.hard());
            end + usize::from(cs.get(end).is_some_and(|c| c.hard()))
        }
        (Some(c), Flow::Shaped | Flow::Measured) if c.one_unit() => end + spaces(|c| c.whitespace()),
        _ => end,
    }
}

fn fit_joined(
    text: &str,
    spans: &[Span<'_>],
    face: Face<'_>,
    cs: &[Cluster],
    start: usize,
    mut end: usize,
    width: f64,
    flow: Flow,
) -> Result<usize, Error> {
    if end <= start
        || !width.is_finite()
        || !(splits_run(cs, start, spans) || splits_run(cs, end, spans))
    {
        return Ok(end);
    }
    let byte = |index: usize| if index == 0 { 0 } else { cs[index - 1].end };
    while end > start {
        let block = resources::ShapedText::prepare(
            text,
            face,
            spans,
            &[Row { bytes: range(byte(start), byte(end)), cut: None }],
        )?;
        if block.measured_line(0, false)?.width <= width
            || end == start + 1
            || flow != Flow::Drawn && cs[start + 1..end].iter().all(|c| c.whitespace())
        {
            return Ok(end);
        }
        end = line_fit::retreat(cs, start, end);
    }
    Ok(end)
}

// Match Swift's ink correction only when a candidate boundary splits one shaped run.
fn splits_run(cs: &[Cluster], index: usize, spans: &[Span<'_>]) -> bool {
    if index == 0 || index >= cs.len() {
        return false;
    }
    let before = &cs[index - 1];
    let after = &cs[index];
    if before.allowed() || before.whitespace() || after.whitespace() {
        return false;
    }
    let boundary = before.end;
    let Some(previous) = boundary.checked_sub(1) else {
        return false;
    };
    let Some(left) = spans.iter().find(|span| {
        span.bytes.start <= previous && previous < span.bytes.start.saturating_add(span.bytes.count)
    }) else {
        return false;
    };
    let Some(right) = spans.iter().find(|span| {
        span.bytes.start <= boundary && boundary < span.bytes.start.saturating_add(span.bytes.count)
    }) else {
        return false;
    };
    left.attachment.is_none()
        && right.attachment.is_none()
        && left.kern == right.kern
        && left.face.family == right.face.family
        && left.face.size == right.face.size
        && left.face.weight == right.face.weight
        && (left.face.flags & !6) == (right.face.flags & !6)
}

fn settled(frame: loom_render::Frame, base: [f64; 2], scale: Option<f64>) -> loom_render::Frame {
    let on_pixel = |at: f64| scale.map_or(at, |scale| (at * scale).floor() / scale);
    loom_render::Frame { x: on_pixel(frame.x) + base[0], y: on_pixel(frame.y) + base[1], ..frame }
}

fn held(line: &[Cluster]) -> f64 {
    let mut x = 0.;
    let mut held = 0_f64;
    for cluster in line {
        x = advance(x, cluster);
        if !cluster.blank() {
            held = held.max(x);
        }
    }
    held
}

pub(super) enum Inset<'q, 'a> {
    First(f64),
    Quotes(super::desktop_quotes::Quotes<'q, 'a>),
}

fn balanced(cs: &[Cluster], width: f64) -> f64 {
    let lines = |w, limit| {
        let (mut start, mut count) = (0, 0usize);
        while start < cs.len() && count <= limit {
            start = next(cs, start, w);
            count += 1;
        }
        count
    };
    let target = lines(width, usize::MAX);
    if target <= 1 || !width.is_finite() {
        return width;
    }
    let (mut low, mut high) = (1., width);
    while high - low > 1. {
        let mid = ((low + high) / 2.).floor();
        if mid <= low || mid >= high {
            break;
        }
        if lines(mid, target) > target {
            low = mid;
        } else {
            high = mid;
        }
    }
    high
}

pub(super) fn rows(
    cache: &mut Paragraphs,
    text: &str,
    spans: &[Span<'_>],
    face: Face<'_>,
    width: f64,
    inset: Inset<'_, '_>,
    limit: usize,
    cut: Cut,
    flow: Flow,
) -> Result<(Vec<Row>, u32, Option<f64>, f64, u32), Error> {
    let mut cs = clusters(cache, text, spans)?;
    if flow == Flow::Measured && text.contains(['\n', '\r']) {
        let mut start = 0;
        cs = cs.iter().map(|c| {
            let part = &text[start as usize..c.end as usize];
            start = c.end;
            if !part.ends_with(['\n', '\r']) {
                return *c;
            }
            let span = spans.iter().find(|span| c.end <= span.bytes.start + span.bytes.count);
            let kern = span.map_or(0., |span| f64::from(span.kern));
            Cluster { advance: part.len() as f64 * kern.max(0.), ..*c }
        }).collect();
    }
    let cut = match cut {
        Cut::Clip | Cut::Balance if flow != Flow::Drawn => Cut::End,
        cut => cut,
    };
    let byte = |i: usize| if i == 0 { 0 } else { cs[i - 1].end };
    let width = if cut == Cut::Balance && limit == usize::MAX && matches!(inset, Inset::First(_)) {
        balanced(&cs, width)
    } else {
        width
    };
    let mut rows = Vec::new();
    let mut cut_width = None;
    let mut narrowest = 0_f64;
    let mut token_color = spans.first().map_or(face.color, |span| span.face.color);
    let mut start = 0;
    while start < cs.len() {
        let inset = match &inset {
            Inset::First(indent) if rows.is_empty() => *indent,
            Inset::First(_) => 0.,
            Inset::Quotes(quotes) => match quotes.inset(byte(start)) {
                inset if inset < width => inset,
                _ => break,
            },
        };
        let width = width - inset;
        let end = fit_joined(text, spans, face, &cs, start, wrapped(&cs, start, width, flow), width, flow)?;
        let is_last = rows.len() + 1 == limit && cut != Cut::Clip;
        let rest = if is_last { held(&resolved(&cs, start)[start..]) } else { 0. };
        let is_cut = is_last && (end < cs.len() || flow != Flow::Drawn && rest > width);
        let shows_rest = is_cut
            && match flow {
                Flow::Measured => rest <= width,
                _ => matches!(cut, Cut::Middle | Cut::Start) && rest < width,
            };
        let shown = if shows_rest { cs.len() } else { end };
        let last = loom_render::text::line_end(text, byte(start) as usize, byte(shown) as usize);
        let mut row = Row {
            bytes: range(byte(start), last as u32),
            cut: None,
        };
        if shows_rest && flow == Flow::Measured {
            cut_width = Some(rest);
        }
        if is_cut && !shows_rest {
            let kern = spans.first().map_or(0., |span| if flow == Flow::Drawn { 0. } else { span.kern });
            let token: f64 = cache
                .clusters("…", face, kern, true)?
                .iter()
                .map(|c| f64::from(c.advance))
                .sum();
            let paragraph = if flow != Flow::Measured && matches!(cut, Cut::End | Cut::Balance) {
                cs[start..]
                    .iter()
                    .position(|c| c.hard())
                    .map(|i| start + i)
                    .filter(|&i| i + 1 < cs.len())
            } else {
                None
            };
            if token <= width || paragraph.is_some() || flow != Flow::Drawn {
                let cs = resolved(&cs, start);
                let fitted = cs[line_fit::fitting(&cs, start, width) - 1].end;
                if let Some(span) = spans.iter().find(|span| {
                    span.bytes.start < fitted && fitted <= span.bytes.start + span.bytes.count
                }) {
                    token_color = span.face.color;
                }
                let stop = paragraph.unwrap_or(cs.len());
                use loom_render::text::stack;
                let side = match cut {
                    Cut::Start => stack::Cut::Start,
                    Cut::Middle => stack::Cut::Middle,
                    _ => stack::Cut::End,
                };
                let (head, tail) = stack::edges(&cs[start..stop], width - token, side);
                let (head, tail) = (start + head, start + tail);
                let shown = cs[tail..stop].iter().rposition(|c| !c.blank()).map_or(tail, |i| tail + i + 1);
                row = Row {
                    bytes: range(byte(start), byte(stop)),
                    cut: Some(range(byte(head), byte(tail))),
                };
                cut_width = Some(inset + if tail < shown {
                    resources::ShapedText::prepare(text, face, spans, &[row])?.measured_line(0, false)?.width
                } else {
                    cs[start..head].iter().fold(0., advance) + token
                });
            }
        }
        if row.cut.is_none() {
            narrowest = narrowest.max(inset + held(&cs[start..shown]).min(width));
        }
        rows.push(row);
        start = end;
        if rows.len() == limit {
            break;
        }
    }
    if rows.is_empty() {
        rows.push(Row { bytes: range(0, 0), cut: None });
    }
    Ok((rows, token_color, cut_width, narrowest, byte(start)))
}

pub(super) struct Laid<'a> {
    pub block: resources::ShapedText,
    pub rows: Vec<Row>,
    pub grid: loom_render::text::LineGrid,
    indent: loom_render::text::FirstLineIndent,
    pub font: Face<'a>,
    end: u32,
    fixed: Option<f64>,
    pub spans: Vec<Span<'a>>,
    marks: Vec<loom_render::inline::Mark>,
    emoji: Vec<(loom_render::inline::Mark, loom_render::page_paint::ImageRequest<'static>)>,
    highlights: Vec<super::desktop_highlights::Highlight>,
    spoilers: Vec<TableRange>,
    pictured: Vec<TableRange>,
    links: Vec<super::desktop_highlights::Link<'a>>,
    pub quotes: Option<super::desktop_quotes::Layout<'a>>,
    counts: bool,
    pub cut_width: Option<f64>,
    narrowest: f64,
    height: f64,
    descent: f64,
}

impl<'t> Laid<'t> {
    pub fn press_at(
        &self,
        request: &loom_render::page_text::TextRequest<'_>,
        [x, y]: [f64; 2],
    ) -> Result<Option<TextPress>, Error> {
        let link = |target: &str| Ok(Some(TextPress::Link(target.to_owned())));
        let covers = request.uncovered == 0. && !self.spoilers.is_empty();
        if self.links.is_empty() && self.quotes.is_none() && !covers {
            return Ok(None);
        }
        let mut widths = Vec::new();
        let measured = self.measured(&mut widths, request.inner.width)?;
        let bands = self.bands(measured.origin(request), request, &measured)?;
        let holds = |frame: loom_render::Frame| {
            (frame.x..frame.x + frame.width).contains(&x) && (frame.y..frame.y + frame.height).contains(&y)
        };
        let header = self.quotes.as_ref().and_then(|quotes| quotes.link_headers(request).find(|(_, frame)| holds(*frame)));
        if let Some((target, _)) = header {
            return link(target);
        }
        let metrics = self.line_metrics()?;
        let lines = self.lines(&metrics, &bands);
        if covers {
            let mut is_covered = false;
            lines.spoilers(&self.spoilers, self.fixed.unwrap_or(self.height), |frame| {
                is_covered |= holds(frame);
                Ok(())
            })?;
            if is_covered {
                return Ok(Some(TextPress::Hidden));
            }
        }
        for shown in &self.links {
            let mut is_here = false;
            lines.link(shown.bytes, |frame| is_here |= holds(frame))?;
            if is_here {
                return link(shown.target);
            }
        }
        Ok(None)
    }

    pub fn link_frames(
        &self,
        request: &loom_render::page_text::TextRequest<'_>,
        links: &[loom_render::text::TextLink],
    ) -> Result<Vec<Option<loom_render::Frame>>, Error> {
        let mut widths = Vec::new();
        let measured = self.measured(&mut widths, request.inner.width)?;
        let bands = self.bands(measured.origin(request), request, &measured)?;
        let face = self.font.metrics()?;
        let metrics = vec![(f64::from(face.ascent), f64::from(face.descent)); self.rows.len()];
        let lines = self.lines(&metrics, &bands);
        let mut offsets: Vec<u32> = Vec::new();
        for (at, c) in request.text.char_indices() {
            offsets.extend(std::iter::repeat_n(at as u32, c.len_utf16()));
        }
        offsets.push(request.text.len() as u32);
        let mut frames = Vec::with_capacity(links.len());
        let mut headers = self.quotes.iter().flat_map(|quotes| quotes.link_headers(request));
        for link in links {
            if link.range.is_empty() {
                frames.push(headers.find(|(target, _)| *target == link.target).map(|(_, frame)| frame));
                continue;
            }
            let ends = (offsets.get(link.range.start), offsets.get(link.range.end));
            let (Some(&start), Some(&end)) = ends else {
                frames.push(None);
                continue;
            };
            let mut frame = None;
            lines.text(TableRange { start, count: end - start }, |part| {
                if part.width > 0. {
                    frame = Some(joined(frame, part));
                }
            })?;
            frames.push(frame);
        }
        Ok(frames)
    }

    pub fn shown_letters(
        &self,
        request: &loom_render::page_text::TextRequest<'_>,
    ) -> Result<Vec<loom_render::text::ShownLetter>, Error> {
        let is_hidden = |span: &&Span<'_>| {
            let is_picture = || self.pictured.binary_search_by_key(&span.bytes.start, |range| range.start).is_ok();
            span.bytes.count > 0 && (span.face.color & 255 == 0 || is_picture())
        };
        let hidden: Vec<_> = self.spans.iter().filter(is_hidden).map(|span| span.bytes).collect();
        let mut widths = Vec::new();
        let measured = self.measured(&mut widths, request.inner.width)?;
        let bands = self.bands(measured.origin(request), request, &measured)?;
        let metrics = self.line_metrics()?;
        self.lines(&metrics, &bands).letters(&request.text, &hidden)
    }

    fn line_metrics(&self) -> Result<Vec<(f64, f64)>, Error> {
        (0..self.rows.len()).map(|line| self.metrics_of(line)).collect()
    }

    fn metrics_of(&self, line: usize) -> Result<(f64, f64), Error> {
        let row = self.rows.get(line).ok_or(Error::Index)?;
        let end = self.rows.get(line + 1).map_or(self.end, |next| next.bytes.start);
        super::desktop_highlights::line_metrics(&self.spans, row, end, self.font)
    }

    fn lines<'a>(
        &'a self,
        metrics: &'a [(f64, f64)],
        bands: &'a [loom_render::inline::Band],
    ) -> super::desktop_highlights::Lines<'a> {
        super::desktop_highlights::Lines { block: self.block.handle(), rows: &self.rows, metrics, bands }
    }

    fn bands(
        &self,
        origin: [f64; 2],
        request: &loom_render::page_text::TextRequest<'_>,
        measured: &resources::Measured<'_>,
    ) -> Result<Vec<loom_render::inline::Band>, Error> {
        if let Some(quotes) = &self.quotes {
            return Ok(quotes.bands(origin, request));
        }
        let mut bands = Vec::new();
        measured.bands(origin, request.alignment, request.natural, &mut bands)?;
        Ok(bands)
    }

    pub fn measured<'a>(
        &'a self,
        widths: &'a mut Vec<loom_render::text::MeasuredLine>,
        width: f64,
    ) -> Result<resources::Measured<'a>, Error> {
        let width = if self.counts { f64::INFINITY } else { width };
        let mut room = width;
        if self.quotes.is_none() && let Some(mut ink) = self.cut_width {
            for index in 0..self.rows.len().saturating_sub(1) {
                let indent = if index == 0 { self.indent.width() } else { 0. };
                ink = ink.max(indent + self.block.measured_line(index as u32, false)?.width);
            }
            room = ink.min(width).ceil();
        }
        let mut measured = self.block.layout(
            widths,
            room,
            self.grid,
            self.indent,
            true,
        )?;
        if let Some(quotes) = &self.quotes {
            measured.size = quotes.size;
        } else if self.cut_width.is_some() {
            measured.size.width = room;
        }
        if self.quotes.is_none() {
            measured.size.width = measured.size.width.max(self.narrowest.ceil().min(width));
        }
        Ok(measured)
    }
}

fn joined(frame: Option<loom_render::Frame>, part: loom_render::Frame) -> loom_render::Frame {
    let Some(frame) = frame else { return part };
    let (x, y) = (frame.x.min(part.x), frame.y.min(part.y));
    loom_render::Frame {
        x,
        y,
        width: (frame.x + frame.width).max(part.x + part.width) - x,
        height: (frame.y + frame.height).max(part.y + part.height) - y,
    }
}

pub(super) fn lay<'a>(
    cache: &mut Paragraphs,
    flow: Flow,
    request: &loom_render::page_text::TextRequest<'a>,
    theme: &mut loom_render::runtime::Theme,
    field_lines: Option<loom_render::page_text::FieldLines>,
    resolve: impl FnOnce(&mut loom_render::page_images::PageImages) -> Result<(), Error>,
    missing: impl FnMut(&str, &str) -> Result<(), Error>,
) -> Result<Laid<'a>, Error> {
    use super::{desktop_text, face};
    use loom_render::text::{FirstLineIndent, LineGrid, Value};
    let mut font = face(request)?;
    let bytes = TableRange {
        start: 0,
        count: request.text.len().try_into().map_err(|_| Error::Limit)?,
    };
    let mut inline = Vec::new();
    let mut highlights = Vec::new();
    let mut spoilers = Vec::new();
    let mut links = Vec::new();
    let mut quotes = Vec::new();
    let mut spans = desktop_text::spans(
        request,
        font,
        bytes,
        theme,
        &mut inline,
        &mut highlights,
        &mut spoilers,
        &mut links,
        &mut quotes,
        missing,
    )?;
    if highlights.iter().any(|mark| mark.shape == super::desktop_highlights::Shape::Strike) {
        font.flags &= !4;
    }
    if let Some(dots) = field_lines.and_then(|field| field.dots(font.size.into(), font.weight.into())) {
        for span in &mut spans {
            span.kern = dots.kern as f32;
        }
    }
    let pictured = inline.iter().map(|picture| spans[picture.span].bytes).collect();
    let mut marks = Vec::new();
    let mut emoji = Vec::new();
    if !inline.is_empty() {
        let mut place = |index: usize, asset: Option<&loom_render::page_images::ImageAsset>| {
            let span = &mut spans[index];
            span.attachment = Some(match asset {
                Some(asset) => asset.size.width as f32,
                None => {
                    let piece = std::str::from_utf8(
                        span.bytes
                            .slice(request.text.as_bytes())
                            .ok_or(Error::Index)?,
                    )
                    .map_err(|_| Error::Index)?;
                    cache
                        .clusters(piece, span.face, span.kern, true)?
                        .iter()
                        .map(|c| c.advance)
                        .sum()
                }
            });
            Ok::<_, Error>(loom_render::inline::Mark {
                bytes: span.bytes,
                image: asset.map(|asset| asset.handle),
                height: asset.map(|asset| asset.size.height),
                tint: asset.and_then(|asset| asset.tint),
                emoji: false,
                shown: if spoilers.contains(&span.bytes) {
                    request.uncovered
                } else {
                    1.
                },
            })
        };
        let mut indices = Vec::new();
        let mut requests = Vec::new();
        for item in inline {
            if item.emoji {
                let mark = loom_render::inline::Mark {
                    image: Some(emoji.len() as u32),
                    emoji: true,
                    ..place(item.span, None)?
                };
                emoji.push((mark, item.request));
            } else {
                indices.push(item.span);
                requests.push(item.request);
            }
        }
        if !requests.is_empty() {
            let assets = loom_render::page_images::PageImages::resolve_inline(requests, resolve)?;
            if assets.len() != indices.len() {
                return Err(Error::Index);
            }
            for (index, asset) in indices.into_iter().zip(assets) {
                let mark = place(index, asset.as_ref())?;
                if asset.is_some() {
                    marks.push(mark);
                }
            }
        }
    }
    let mut limit = 0;
    let mut indent = 0.;
    let mut cut = Cut::End;
    let fixed = request
        .font
        .line_height
        .map(|height| height.points(f64::from(font.size)));
    for p in request.properties.iter().filter(|p| p.action.is_none()) {
        let n = request
            .values
            .double(p.value)
            .filter(|x| x.is_finite() && *x > 0.);
        match p.key {
            27 => limit = n.unwrap_or(0.) as usize,
            216 => indent = n.unwrap_or(0.),
            139 => {
                if let Value::String(id) = p.value {
                    cut = Cut::named(request.values.string(id).map_err(|_| Error::Index)?);
                }
            }
            _ => {}
        }
    }
    if limit == 0 {
        limit = if flow == Flow::Drawn && matches!(cut, Cut::Middle | Cut::Start) {
            1
        } else {
            usize::MAX
        };
    }
    if let Some(field) = field_lines {
        limit = field.limit();
        cut = if field.wraps() { Cut::End } else { Cut::Clip };
    }
    let counts = field_lines.is_none() && super::desktop_counter::is_on(request)?;
    if counts {
        limit = 1;
    }
    let width = match field_lines {
        Some(lines) => lines.width(request.inner.width),
        None if counts => f64::INFINITY,
        None => request.inner.width.max(0.),
    };
    if field_lines.is_some() || !quotes.is_empty() {
        indent = 0.;
    }
    let indent = FirstLineIndent::new(indent, width, request.indents_from_right);
    let quotes = super::desktop_quotes::Quotes { ranges: &quotes, length: bytes.count };
    let (mut rows, token_color, cut_width, narrowest, mut end) = rows(
        cache,
        &request.text,
        &spans,
        font,
        width,
        if quotes.ranges.is_empty() { Inset::First(indent.width()) } else { Inset::Quotes(quotes) },
        limit,
        cut,
        flow,
    )?;
    if field_lines.is_some_and(|field| field.opens_line(&request.text)) {
        rows.push(Row { bytes: range(bytes.count, bytes.count), cut: None });
    }
    let metrics = font.metrics()?;
    let ascent = f64::from(metrics.ascent);
    let descent = f64::from(metrics.descent);
    let height = (ascent + descent).floor();
    let grid = if field_lines.is_some_and(|lines| lines.text_field()) {
        loom_render::page_text::FieldLines::grid(ascent, descent)
    } else {
        fixed.map_or_else(
            || LineGrid::new(height, (height * 0.12).floor(), 0.),
            |h| LineGrid::fixed_height(ascent, descent, h),
        )
    };
    let block = if request.text.is_empty() && field_lines.is_none() {
        super::desktop_counter::single("\u{200b}", font, desktop_text::kerning(request))?
    } else {
        resources::ShapedText::prepare(&request.text, Face { color: token_color, ..font }, &spans, &rows)?
    };
    let line_height = fixed.unwrap_or(height);
    let quotes = (!quotes.ranges.is_empty())
        .then(|| {
            let ends = rows[1..].iter().map(|row| row.bytes.start).chain([end]);
            let steps = [line_height, grid.advance() - line_height];
            let mut layout = quotes.layout(&block, font, ends, steps, limit, cut == Cut::Clip)?;
            layout.size.width = layout.size.width.max(narrowest.ceil().min(width));
            Ok::<_, Error>(layout)
        })
        .transpose()?;
    if let Some(shown) = quotes.as_ref().map(|quotes| quotes.lines()).filter(|shown| *shown < rows.len()) {
        end = rows[shown].bytes.start;
        rows.truncate(shown);
    }
    Ok(Laid {
        counts,
        cut_width,
        narrowest,
        block,
        rows,
        grid,
        indent,
        font,
        end,
        fixed,
        spans,
        marks,
        emoji,
        highlights,
        spoilers,
        pictured,
        links,
        quotes,
        height,
        descent,
    })
}

pub(super) fn plain<'a>(
    cache: &mut Paragraphs,
    text: &str,
    face: Face<'a>,
    width: f64,
    limit: usize,
) -> Result<Laid<'a>, Error> {
    let bytes = TableRange { start: 0, count: text.len().try_into().map_err(|_| Error::Limit)? };
    let spans = vec![Span { bytes, face, gap: 0., kern: 0., attachment: None }];
    faces(cache, text, spans, face, width, limit, Cut::End, Flow::Drawn)
}

pub(super) fn faces<'a>(
    cache: &mut Paragraphs,
    text: &str,
    spans: Vec<Span<'a>>,
    face: Face<'a>,
    width: f64,
    limit: usize,
    cut: Cut,
    flow: Flow,
) -> Result<Laid<'a>, Error> {
    let (rows, _, cut_width, narrowest, end) =
        rows(cache, text, &spans, face, width, Inset::First(0.), limit, cut, flow)?;
    let metrics = face.metrics()?;
    let height = (f64::from(metrics.ascent) + f64::from(metrics.descent)).floor();
    Ok(Laid {
        counts: false,
        cut_width,
        narrowest,
        block: resources::ShapedText::prepare(text, face, &spans, &rows)?,
        rows,
        grid: loom_render::text::LineGrid::new(height, (height * 0.12).floor(), 0.),
        indent: loom_render::text::FirstLineIndent::new(0., width, false),
        font: face,
        end,
        fixed: None,
        spans,
        marks: Vec::new(),
        emoji: Vec::new(),
        pictured: Vec::new(),
        highlights: Vec::new(),
        spoilers: Vec::new(),
        links: Vec::new(),
        quotes: None,
        height,
        descent: f64::from(metrics.descent),
    })
}

pub(super) fn shape<'a>(
    cache: &mut Paragraphs,
    headers: &mut Vec<resources::ShapedText>,
    request: &loom_render::page_text::TextRequest<'a>,
    output: &mut loom_render::page_text::TextOutput<'_>,
    theme: &mut loom_render::runtime::Theme,
    field_lines: Option<loom_render::page_text::FieldLines>,
    search: Option<&loom_render::search_field::SearchField>,
    scale: f64,
    mounted: &mut Vec<super::desktop_text::InlineMedia>,
    mut resolve: impl FnMut(&mut loom_render::page_images::PageImages) -> Result<(), Error>,
    missing: impl FnMut(&str, &str) -> Result<(), Error>,
) -> Result<(resources::ShapedText, Vec<Span<'a>>), Error> {
    let mut laid = lay(cache, Flow::Drawn, request, theme, field_lines, &mut resolve, missing)?;
    let emoji = std::mem::take(&mut laid.emoji);
    let mut widths = Vec::new();
    let room = if search.is_some() { f64::INFINITY } else { request.inner.width };
    let measured = laid.measured(&mut widths, room)?;
    if request.properties.iter().any(|p| p.key == 265 && p.action.is_none()) {
        let (origin, mut bands) = (measured.origin(request), Vec::new());
        measured.bands(origin, request.alignment, request.natural, &mut bands)?;
        output.place_body(loom_render::page_text::TextBody {
            top: origin[1],
            height: measured.answer(true).size.height,
            rows: bands.iter().map(|band| band.origin).collect(),
        });
    }
    let Laid {
        block,
        rows,
        font,
        fixed,
        spans,
        marks,
        highlights,
        spoilers,
        quotes,
        height,
        descent,
        ..
    } = &laid;
    let mut bands = if let Some(quotes) = quotes {
        quotes.icons(request, &mut resolve, output)?;
        quotes.place(request, block, output)?
    } else {
        Vec::new()
    };
    if !marks.is_empty() || !emoji.is_empty() || !highlights.is_empty() || !spoilers.is_empty() || request.marked.is_some() {
        if quotes.is_none() {
            bands = laid.bands(measured.origin(request), request, &measured)?;
        }
        let metrics = laid.line_metrics()?;
        if let Some(marked) = request.marked
            && marked.from < marked.to
            && marked.to as usize <= request.text.len()
        {
            let bytes = TableRange { start: marked.from, count: marked.to - marked.from };
            let mut frames = Vec::new();
            laid.lines(&metrics, &bands).marked(bytes, fixed.unwrap_or(*height), |frame| frames.push(frame))?;
            loom_render::selection_shape::corners(&frames, marked.color, |corner| output.background(corner))?;
        }
        super::desktop_highlights::paint(
            highlights,
            block.handle(),
            rows,
            &metrics,
            &bands,
            fixed.unwrap_or(*height),
            request.inner.x,
            output,
        )?;
        laid.lines(&metrics, &bands)
            .spoilers(spoilers, fixed.unwrap_or(*height), |frame| output.spoiler(frame))?;
        let mut pictures = Vec::new();
        let base = request.origin(measured.size.height);
        bands = laid.bands([request.block_shift(measured.size.width), 0.], request, &measured)?;
        for (band, (ascent, descent)) in bands.iter_mut().zip(metrics) {
            (band.ascent, band.descent) = (ascent, descent);
        }
        block.inline_pictures(marks, &bands, &mut pictures, |_, frame| {
            settled(frame, base, Some(scale.max(1.)))
        })?;
        for picture in pictures.drain(..) {
            output.attachment(picture)?;
        }
        if !emoji.is_empty() {
            let (marks, requests): (Vec<_>, Vec<_>) = emoji.into_iter().unzip();
            block.inline_frames(&marks, &bands, &mut pictures, true, |_, frame| {
                settled(frame, base, None)
            })?;
            let mut shown = pictures.iter().peekable();
            let requests = requests
                .into_iter()
                .zip(0..)
                .filter_map(|(request, index)| {
                    let shape = shown.next_if(|picture| picture.handle == index)?.shape;
                    Some(loom_render::page_paint::ImageRequest { shape, ..request })
                })
                .collect();
            let ink = loom_render::runtime::packed(request.color, 1.);
            super::desktop_text::InlineMedia::resolve(mounted, request, ink, &mut pictures, requests, &mut resolve, output)?;
        }
    }
    host_media(request, output, mounted, &mut resolve)?;
    if let Some(reveal) = request.reveal {
        let origin = if quotes.is_some() { request.block_origin(measured.size) } else { measured.origin(request) };
        let reveal_rows = if quotes.is_some() {
            bands.clone()
        } else {
            laid.bands(origin, request, &measured)?
        };
        let metrics = laid.line_metrics()?;
        let leading = (laid.grid.advance() - *height).max(0.);
        let reveal_bands = laid
            .lines(&metrics, &reveal_rows)
            .reveal_bands(&request.text, reveal, output.view(), leading)?;
        output.place_reveal_bands(reveal_bands);
    }
    if super::desktop_morph::Labels::tracked(request) {
        let origin = if quotes.is_some() { request.block_origin(measured.size) } else { measured.origin(request) };
        let mut rows = laid.bands(origin, request, &measured)?;
        for (row, (ascent, descent)) in rows.iter_mut().zip(laid.line_metrics()?) {
            (row.ascent, row.descent) = (ascent, descent);
        }
        let area = loom_render::Frame {
            x: request.inner.x,
            y: origin[1],
            width: request.inner.width.max(measured.size.width),
            height: measured.answer(true).size.height,
        };
        output.place_bands(loom_render::page_text::TextBands::new(area, &rows));
    }
    if let Some(search) = search {
        let assets = loom_render::page_images::PageImages::resolve_inline(
            search.requests(request),
            resolve,
        )?;
        let size = measured.answer(true).size;
        let mut origin = search.paint([size.width, size.height], scale, &assets, output)?;
        let area = search.query_area(output);
        let size = Size { width: measured.reach.ceil(), ..size };
        origin[0] -= desktop_field::shift(output, area, size, block.handle(), rows, &laid.grid, false)[0];
        measured.paint_at(origin, loom_render::runtime::Align::Start, false, output)?;
    } else if let Some(field) = field_lines {
        let mut origin = measured.origin(request);
        let alignment = if field.single_line() {
            if request.alignment == loom_render::runtime::Align::End {
                let end = crate::desktop::text::loom_text_x(block.handle(), 0, rows[0].bytes.count);
                let width = measured.size.width.max(f64::from(end));
                origin[0] = request.inner.x + (request.inner.width - width - 1.).max(0.);
            }
            loom_render::runtime::Align::Start
        } else {
            request.alignment
        };
        if field.text_field() {
            origin[1] = field.top(request.inner, measured.answer(true).size.height, *descent);
        }
        if field.editing() || !field.wraps() {
            let size = Size { width: measured.reach.ceil(), height: measured.size.height };
            let shift = desktop_field::shift(output, request.inner, size, block.handle(), rows, &laid.grid, request.suffix.is_some());
            origin = [origin[0] - shift[0], origin[1] - shift[1]];
        }
        if let Some(font) = spans.first().map(|span| span.face)
            && let Some(dots) = field.dots(font.size.into(), font.weight.into())
        {
            let radius = dots.diameter / 2.;
            let id = block.handle();
            for (line, row) in rows.iter().enumerate() {
                let baseline = laid.grid.baseline(line);
                output.line(loom_render::list::TextLine {
                    opacity: 0.,
                    ..loom_render::list::TextLine::placed(id, loom_render::text::PlacedLine { line, x: 0., baseline }, origin)?
                })?;
                let y = origin[1] + baseline - dots.rise - radius;
                let x = |byte| {
                    f64::from(crate::desktop::text::loom_text_x(
                        id,
                        line as u32,
                        secure_dot_byte(row.bytes.start, byte),
                    ))
                };
                for byte in (0..row.bytes.count).step_by("•".len()) {
                    let left = origin[0] + (x(byte) + x(byte + "•".len() as u32)) / 2. - radius;
                    if left >= request.inner.x + request.inner.width {
                        break;
                    }
                    output.background(loom_render::page_text::TextBackground {
                        frame: loom_render::Frame {
                            x: left, y, width: dots.diameter, height: dots.diameter,
                        },
                        radius: radius as f32,
                        color: font.color,
                        covers_text: false,
                        block: None,
                    })?;
                }
            }
        } else if field.editing() {
            let directions = loom_render::page_text::FieldLines::paragraph_directions(
                &request.text, rows.iter().map(|row| row.bytes.start),
            );
            let size = measured.answer(true).size;
            for (line, rtl) in directions.enumerate() {
                let width = block.measured_line(line as u32, rtl)?.width;
                let left = if rtl || request.alignment == loom_render::runtime::Align::End {
                    request.inner.x + (request.inner.width - width).max(0.)
                } else if request.alignment == loom_render::runtime::Align::Center {
                    origin[0] + (size.width - width).max(0.) / 2.
                } else {
                    request.inner.x
                };
                output.line(loom_render::list::TextLine::placed(
                    block.handle(),
                    loom_render::text::PlacedLine { line, x: 0., baseline: laid.grid.baseline(line) },
                    [left, origin[1]],
                )?)?;
            }
        } else {
            measured.paint_at(origin, alignment, false, output)?;
        }
    } else if laid.counts {
        measured.paint_at(measured.origin(request), request.alignment, request.natural, output)?;
    } else if quotes.is_none() {
        measured.paint(request, |line| laid.metrics_of(line).ok(), output)?;
    }
    if let Some(quotes) = quotes {
        quotes.fit(request, |line| laid.metrics_of(line).ok(), output);
    }
    if let Some(quotes) = laid.quotes {
        headers.extend(quotes.boxes.into_iter().filter_map(|part| part.title).map(|title| title.block));
    }
    Ok((laid.block, laid.spans))
}

#[cfg(all(test, feature = "capture"))]
mod tests {
    use super::*;

    #[test]
    fn a_line_as_wide_as_its_measured_width_does_not_break() {
        crate::desktop::text::tests::install_bundled();
        let mut cache = Paragraphs::default();
        for size in 9..=24 {
            for percent in 1..=100 {
                let source = format!("You will receive {percent}%.");
                let bold = 17..source.len() as u32 - 1;
                let parts = [(0..bold.start, 400.), (bold.clone(), 600.), (bold.end..bold.end + 1, 400.)];
                let face = |weight| Face { family: ".SystemUIFont", size: size as f32, weight, flags: 0, color: 255 };
                let spans = parts.map(|(bytes, weight)| Span {
                    bytes: range(bytes.start, bytes.end),
                    face: face(weight),
                    gap: 0.,
                    kern: 0.,
                    attachment: None,
                });
                let mut lines = |width| rows(&mut cache, &source, &spans, face(400.), width, Inset::First(0.), usize::MAX, Cut::End, Flow::Drawn).unwrap().0;
                let whole = lines(f64::INFINITY);
                let block = resources::ShapedText::prepare(&source, face(400.), &spans, &whole).unwrap();
                let width = block.measured_line(0, false).unwrap().width;
                assert_eq!(lines(width.ceil()).len(), 1, "{source} {size} {width:.9}");
            }
        }
    }

    #[test]
    fn joined_non_latin_text_backtracks_to_fit_ink() {
        joined_ink("شستصظطضر", 16., 6);
    }

    #[test]
    fn cyrillic_joined_text_backtracks_to_fit_ink() {
        joined_ink("ивет", 22., 3);
    }

    fn joined_ink(text: &str, size: f32, end: usize) {
        crate::desktop::text::tests::install_bundled();
        crate::desktop::text::system().unwrap().add_fonts(vec![
            include_bytes!("../../Devkit/gpui/fonts/IBMPlexSans-Regular.ttf").as_slice().into(),
        ]).unwrap();
        let mut cache = Paragraphs::default();
        for family in [".SystemUIFont", "IBM Plex Sans"] {
            for scale in 10..=20 {
                let face = Face { family, size: size * scale as f32 / 10., weight: 400., flags: 0, color: 255 };
                let spans = [Span { bytes: range(0, text.len() as u32), face, gap: 0., kern: 0., attachment: None }];
                let cs = clusters(&mut cache, text, &spans).unwrap();
                let row = Row { bytes: range(0, cs[end - 1].end), cut: None };
                let block = resources::ShapedText::prepare(text, face, &spans, &[row]).unwrap();
                let ink = block.measured_line(0, false).unwrap().width;
                let advance = cs[..end].iter().map(|cluster| cluster.advance).sum::<f64>();
                let width = (ink.max(advance) + advance) / 2.;
                let expected = if ink > advance { end - 1 } else { end };
                assert_eq!(next(&cs, 0, width), end);
                assert_eq!(fit_joined(text, &spans, face, &cs, 0, end, width, Flow::Drawn).unwrap(), expected);
                let (lines, ..) = rows(&mut cache, text, &spans, face, width, Inset::First(0.), usize::MAX, Cut::End, Flow::Drawn).unwrap();
                assert_eq!(lines[0].bytes.count, cs[expected - 1].end);
                if ink > advance {
                    return;
                }
            }
        }
        panic!("the fixture must expose ink beyond cluster advances");
    }

    #[test]
    fn a_text_without_letters_draws_one_empty_line() {
        crate::desktop::text::tests::install_bundled();
        let face = Face { family: ".SystemUIFont", size: 14., weight: 400., flags: 0, color: 255 };
        let (plan, ..) = rows(&mut Paragraphs::default(), "", &[], face, 100., Inset::First(0.), usize::MAX, Cut::End, Flow::Drawn).unwrap();
        let block = resources::ShapedText::prepare("", face, &[], &plan).unwrap();
        let grid = loom_render::text::LineGrid::new(17., 2., 0.);
        let indent = loom_render::text::FirstLineIndent::new(0., 100., false);
        let mut widths = Vec::new();
        let measured = block.layout(&mut widths, 100., grid, indent, false).unwrap();
        let mut lines = Vec::new();
        measured.place([0.; 2], loom_render::runtime::Align::Start, false, &mut lines).unwrap();
        assert_eq!((plan.len(), lines.len()), (1, 1));
        assert_eq!((measured.size.width, measured.size.height), (0., grid.advance()));
    }

    #[test]
    fn text_reveal_bands_clip_multiline_text() {
        crate::desktop::text::tests::install_bundled();
        let source = "Hello world\nSecond line";
        let face = Face { family: ".SystemUIFont", size: 14., weight: 400., flags: 0, color: 255 };
        let laid = plain(&mut Paragraphs::default(), source, face, 200., usize::MAX).unwrap();
        assert_eq!(laid.rows.len(), 2);
        let mut widths = Vec::new();
        let measured = laid.measured(&mut widths, 200.).unwrap();
        let frame = loom_render::Frame { x: 10., y: 20., width: 200., height: 48. };
        let mut bands = Vec::new();
        measured
            .bands([frame.x, frame.y], loom_render::runtime::Align::Start, false, &mut bands)
            .unwrap();
        let metrics = laid.line_metrics().unwrap();
        let leading = (laid.grid.advance() - laid.height).max(0.);
        let lines = laid.lines(&metrics, &bands);

        let none = lines
            .reveal_bands(source, loom_render::runtime::TextReveal { from: 0., to: 23., progress: 0.0 }, frame, leading)
            .unwrap();
        assert_eq!(none, Some(Vec::new()));

        let line1 = lines
            .reveal_bands(source, loom_render::runtime::TextReveal { from: 5., to: 5., progress: 1.0 }, frame, leading)
            .unwrap()
            .unwrap();
        assert_eq!(line1.len(), 1);
        assert_eq!(line1[0].x, 0.);
        assert_eq!(line1[0].y, 0.);
        assert!(line1[0].width > 0. && line1[0].width < frame.width);
        assert!(line1[0].height > 0. && line1[0].height < frame.height);

        let line2 = lines
            .reveal_bands(source, loom_render::runtime::TextReveal { from: 18., to: 18., progress: 1.0 }, frame, leading)
            .unwrap()
            .unwrap();
        assert_eq!(line2.len(), 2);
        assert_eq!(line2[0].x, 0.);
        assert_eq!(line2[0].y, 0.);
        assert_eq!(line2[0].width, frame.width);
        assert_eq!(line2[1].x, 0.);
        assert!((line2[1].y - line2[0].height).abs() < 1e-6);
        assert!(line2[1].width > 0. && line2[1].width < frame.width);
        assert!((line2[1].y + line2[1].height - frame.height).abs() < 1e-6);

        let full = lines
            .reveal_bands(source, loom_render::runtime::TextReveal { from: 0., to: 23., progress: 1.0 }, frame, leading)
            .unwrap();
        assert_eq!(full, None);
    }

    #[test]
    fn truncated_line_uses_the_ink_at_the_last_fitting_cluster() {
        crate::desktop::text::tests::install_bundled();
        let font = Face {
            family: ".SystemUIFont",
            size: 14.,
            weight: 400.,
            flags: 0,
            color: 0x000000ff,
        };
        let source = "A longer green label across the page";
        let span = Span {
            bytes: range(0, 2),
            face: font,
            gap: 0.,
            kern: 0.,
            attachment: None,
        };
        let colored = Span {
            bytes: range(2, source.len() as u32),
            face: Face {
                color: 0x11aa00ff,
                ..font
            },
            ..span
        };
        let mut cache = Paragraphs::default();
        for cut in [Cut::End, Cut::Middle, Cut::Start] {
            let (plan, ink, width) =
                rows(&mut cache, source, &[span, colored], font, 90., Inset::First(0.), 1, cut, Flow::Drawn).map(|r| (r.0, r.1, r.2)).unwrap();
            assert!(plan[0].cut.is_some());
            assert_eq!(ink, colored.face.color);
            let hidden = plan[0].cut.unwrap();
            let mark = cache
                .clusters("…", font, 0., true)
                .unwrap()
                .iter()
                .map(|cluster| f64::from(cluster.advance))
                .sum::<f64>();
            let mut from = 0;
            let mut visible = mark;
            for cluster in clusters(&mut cache, source, &[span, colored]).unwrap().iter() {
                if cluster.end <= hidden.start || from >= hidden.start + hidden.count {
                    visible += cluster.advance;
                }
                from = cluster.end;
            }
            assert_eq!(width, Some(visible));
        }
    }

    #[test]
    fn a_counter_wider_than_its_frame_keeps_its_letters_and_other_texts_are_cut() {
        use loom_render::{
            list::Trust,
            page_text::PageText,
            runtime::{Page, PageSurface, Size},
        };
        crate::desktop::text::tests::install_bundled();
        let hex = "4c4f4f4d040008001c436f756e746572207769646572207468616e20697473206672616d652bd7a2d791d7a8d799d7aa20d790d7a8d795d79bd79420d79ed794d79ed7a1d792d7a8d7aa20d7a9d79cd794024162076c656164696e670663656e74657208747261696c696e670a746f704c656164696e670000000401020101020301020201020000050300050001021b0003028300021c01030a000378000300040001021b0003021c01030a00037800100202270006030501050205032801010200011000022700060305040505050628010001020200010200050701030400000700";
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let surface = PageSurface { viewport: Size { width: 300., height: 400. }, ..PageSurface::default() };
        let mut measure = super::super::DesktopMeasurer::new(1.);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.snapshot().unwrap();
        let mut cache = Paragraphs::default();
        let mut lines = Vec::new();
        PageText::default()
            .prepare_layers(&snapshot, |_, field, request, output| {
                let mut theme = snapshot.layout.theme.clone();
                let laid = lay(&mut cache, Flow::Drawn, &request, &mut theme, field, |_| Ok(()), |_, _| Ok(()))?;
                let mut widths = Vec::new();
                let width = laid.measured(&mut widths, request.inner.width)?.answer(true).size.width;
                let cut = laid.rows.iter().any(|row| row.cut.is_some());
                shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), |_| Ok(()), |_, _| Ok(()))?;
                let [line] = output.written_lines() else { panic!("{} lines", output.written_lines().len()) };
                let clip = output.current_clip().map(|clip| clip.width);
                lines.push((request.text.clone(), cut, width, f64::from(line.x) - request.inner.x, clip));
                Ok(())
            })
            .unwrap();
        assert_eq!(lines.len(), 18);
        for pair in lines.chunks(2) {
            let [(text, false, wide, left, None), (_, cut, narrow, x, _)] = pair else { panic!("{pair:?}") };
            assert!(*narrow <= 60., "{pair:?}");
            if text == "Ab" {
                assert_eq!((*cut, narrow, x), (false, wide, left));
            } else {
                assert!(*cut && *wide > 60. && (0. ..1.).contains(left), "{pair:?}");
            }
        }
    }

    #[test]
    fn a_text_with_several_faces_breaks_the_same_at_its_own_width() {
        crate::desktop::text::tests::install_bundled();
        let face = |weight, size| Face { family: ".SystemUIFont", size, weight, flags: 0, color: 255 };
        let mut cache = Paragraphs::default();
        for size in [11., 12., 13., 14.5] {
            for (text, bold) in [
                ("You will receive 90%.", 17..20),
                ("Bob can see this link and use it to invite new members to Design Chat.", 58..69),
            ] {
                let span = |bytes: std::ops::Range<usize>, weight| Span {
                    bytes: range(bytes.start as u32, bytes.end as u32),
                    face: face(weight, size),
                    gap: 0.,
                    kern: 0.,
                    attachment: None,
                };
                let spans = [span(0..bold.start, 400.), span(bold.clone(), 600.), span(bold.end..text.len(), 400.)];
                for width in [f64::INFINITY, 286., 346.] {
                    let mut plan = |width| {
                        rows(&mut cache, text, &spans, face(400., size), width, Inset::First(0.), usize::MAX, Cut::End, Flow::Drawn).unwrap()
                    };
                    let (lines, _, _, narrowest, _) = plan(width);
                    assert!(narrowest <= width);
                    let (again, _, _, same, _) = plan(narrowest.ceil());
                    assert_eq!(again.iter().map(|r| r.bytes).collect::<Vec<_>>(), lines.iter().map(|r| r.bytes).collect::<Vec<_>>());
                    assert_eq!(same, narrowest);
                    let (closer, ..) = plan(narrowest - 0.001);
                    assert!(closer.len() > lines.len() || closer[0].bytes != lines[0].bytes || closer[1].bytes != lines[1].bytes);
                }
            }
        }
    }

    #[test]
    fn an_indent_moves_only_the_first_line_from_the_side_where_the_text_starts() {
        use loom_render::{
            list::Trust,
            page_text::PageText,
            runtime::{Page, PageSurface, Size},
        };
        crate::desktop::text::tests::install_bundled();
        let hex = "4c4f4f4d040007002c6f6e652074776f20746872656520666f757220666976652073697820736576656e206569676874206e696e65076c656164696e670663656e74657208747261696c696e67076e61747572616c036f6e65000000020102000102020005030006000005011900031a1c01001b0101d800034e0a0003b80300100202270006020300030228010101001000022700060405020503050405052801000101030004000005061900031ad80003d8040a0003780000000202000502010003000202030400000700";
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let edges = |right_to_left| {
            let surface = PageSurface { viewport: Size { width: 220., height: 400. }, right_to_left, ..PageSurface::default() };
            let mut measure = super::super::DesktopMeasurer::new(1.);
            let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
            let snapshot = page.snapshot().unwrap();
            let mut cache = Paragraphs::default();
            let mut texts = Vec::new();
            PageText::default()
                .prepare_layers(&snapshot, |_, field, request, output| {
                    let mut theme = snapshot.layout.theme.clone();
                    let (block, _) = shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), |_| Ok(()), |_, _| Ok(()))?;
                    let place = |line: &loom_render::list::TextLine| {
                        let left = f64::from(line.x) - request.inner.x;
                        Ok([left, left + block.measured_line(line.line, false)?.width])
                    };
                    let lines = output.written_lines().iter().map(place).collect::<Result<Vec<_>, Error>>()?;
                    texts.push((lines, output.current_clip().map(|clip| [clip.x - request.inner.x, clip.width])));
                    Ok(())
                })
                .unwrap();
            texts
        };
        let [left, right] = [edges(false), edges(true)];
        assert_eq!((left.len(), right.len()), (9, 9));
        let starts = |text: &(Vec<[f64; 2]>, _)| text.0.iter().map(|line| line[0]).collect::<Vec<_>>();
        for texts in [&left[..2], &left[6..8], &right[6..8]] {
            assert_eq!([starts(&texts[0]), starts(&texts[1])], [vec![39., 0.], vec![39.]]);
        }
        for (_, end) in left[4..6].iter().flat_map(|text| &text.0).map(|line| (line[0], line[1])) {
            assert!((219. ..=220.).contains(&end), "{end}");
        }
        for (a, b) in left[..6].iter().zip(&right) {
            assert_eq!(a.0.len(), b.0.len());
            for (a, b) in a.0.iter().zip(&b.0) {
                assert!((a[0] + b[1] - 220.).abs() <= 1. && (a[1] + b[0] - 220.).abs() <= 1., "{a:?} {b:?}");
            }
        }
        assert_eq!(starts(&left[8])[0], 59.);
        assert_eq!(left[8].1, Some([-2., 64.]));
    }

    #[test]
    fn an_indented_text_breaks_the_same_at_its_own_width() {
        crate::desktop::text::tests::install_bundled();
        let text = "one two three four, https://example.com/a-long-link five six seven";
        let face = Face { family: ".SystemUIFont", size: 13., weight: 400., flags: 0, color: 255 };
        let span = Span { bytes: range(0, text.len() as u32), face, gap: 0., kern: 0., attachment: None };
        let mut cache = Paragraphs::default();
        let mut plan = |width, indent| {
            let (lines, _, _, narrowest, _) = rows(&mut cache, text, &[span], face, width, Inset::First(indent), usize::MAX, Cut::End, Flow::Drawn).unwrap();
            (lines.iter().map(|row| row.bytes).collect::<Vec<_>>(), narrowest)
        };
        let mut moved = 0;
        for width in (60..=420).step_by(3).map(f64::from) {
            let (lines, narrowest) = plan(width, 39.);
            assert!(narrowest <= width);
            assert_eq!(plan(narrowest.ceil(), 39.).0, lines, "{width}");
            assert_eq!(plan(width - 39., 0.).0[0], lines[0], "{width}");
            moved += usize::from(plan(width, 0.).0 != lines);
        }
        assert!(moved > 60, "{moved}");
    }

    #[test]
    fn a_text_whose_rest_fits_its_last_line_is_not_cut() {
        crate::desktop::text::tests::install_bundled();
        let face = Face { family: ".SystemUIFont", size: 13., weight: 400., flags: 0, color: 255 };
        let mut cache = Paragraphs::default();
        let text = "one two\nthree\nfour  \n";
        let span = Span { bytes: range(0, text.len() as u32), face, gap: 0., kern: 0., attachment: None };
        let plan = |cache: &mut Paragraphs, width, limit, cut| {
            let (rows, _, ink, narrowest, end) = rows(cache, text, &[span], face, width, Inset::First(0.), limit, cut, Flow::Drawn).unwrap();
            (rows, ink, narrowest, end)
        };
        for cut in [Cut::Middle, Cut::Start] {
            let (lines, ink, narrowest, end) = plan(&mut cache, 200., 2, cut);
            assert_eq!((lines[1].bytes, lines[1].cut, ink, end), (range(8, text.len() as u32 - 1), None, None, 14));
            let (lines, ink, ..) = plan(&mut cache, narrowest, 2, cut);
            let hidden = lines[1].cut.unwrap();
            assert!(hidden.start + hidden.count < text.len() as u32 - 3 && ink.unwrap() <= narrowest);
            assert!(plan(&mut cache, narrowest + 0.01, 2, cut).0[1].cut.is_none());
        }
        let (lines, ..) = plan(&mut cache, 200., 2, Cut::End);
        assert_eq!(lines[1].cut, Some(range(13, 13)));
        for cut in [Cut::Middle, Cut::Start] {
            let (lines, ink, ..) = plan(&mut cache, 50., 1, cut);
            let hidden = lines[0].cut.unwrap();
            let kept = [&text[..hidden.start as usize], &text[(hidden.start + hidden.count) as usize..]];
            assert!(kept[1].ends_with(" \n"));
            let shown = format!("{}…{}", kept[0], kept[1].trim_end());
            let drawn: f64 = cache.clusters(&shown, face, 0., false).unwrap().iter().map(|c| f64::from(c.advance)).sum();
            assert!((ink.unwrap() - drawn).abs() < 0.01, "{shown}");
        }
    }

    #[test]
    fn a_tab_takes_only_the_room_up_to_its_stop() {
        crate::desktop::text::tests::install_bundled();
        let face = Face { family: ".SystemUIFont", size: 13., weight: 400., flags: 0, color: 255 };
        let mut cache = Paragraphs::default();
        for text in ["a\tb", "\tif a {", "func\tmain\t\tend", "one two\tthree   four\tfive"] {
            let span = Span { bytes: range(0, text.len() as u32), face, gap: 0., kern: 0., attachment: None };
            let mut plan = |width, limit, cut| rows(&mut cache, text, &[span], face, width, Inset::First(0.), limit, cut, Flow::Drawn).unwrap();
            let (whole, _, _, narrowest, _) = plan(f64::INFINITY, usize::MAX, Cut::End);
            let drawn = |lines: &[Row]| {
                let block = resources::ShapedText::prepare(text, face, &[span], lines).unwrap();
                block.measured_line(0, false).unwrap().width
            };
            assert!((drawn(&whole) - narrowest).abs() < 0.01, "{text:?}");
            assert_eq!(plan(narrowest.ceil(), usize::MAX, Cut::End).0.len(), 1, "{text:?}");
            let (cut, _, width, ..) = plan(narrowest - 8., 1, Cut::End);
            assert!(cut[0].cut.is_some() && width.is_some_and(|width| width <= narrowest - 8.), "{text:?}");
            assert!((drawn(&cut) - width.unwrap()).abs() < 0.01, "{text:?}");
        }
    }

    #[test]
    fn a_picture_in_a_text_keeps_the_fraction_of_the_text() {
        let frame = loom_render::Frame { x: 3.7, y: -8.2, width: 13., height: 13. };
        let base = [10.5, 20.25];
        let place = |scale| {
            let frame = settled(frame, base, scale);
            [frame.x, frame.y]
        };
        assert_eq!(place(Some(1.)), [13.5, 11.25]);
        assert_eq!(place(Some(2.)), [14., 11.75]);
        assert_eq!(place(None), [3.7 + 10.5, -8.2 + 20.25]);
    }

    #[test]
    fn a_picture_in_a_text_stands_by_the_height_of_its_line() {
        use loom_render::{
            list::Trust,
            page_images::{ImageAsset, PageImages},
            page_text::PageText,
            runtime::{Page, PageSurface, Size},
        };
        crate::desktop::text::tests::install_bundled();
        let hex = "4c4f4f4d0600130004746578740341622005696d6167650473746172012a032063640473697a65010a0263640a6261636b67726f756e6405626164676506616363656e74023132132061206c696e652074686174206973206375740e20686572650a616e642068657265016104636c6970076c656164696e67050101020301020701040a0b0701030307010000000000080300037d00060308000502080105040505080005061900031a0a00039003000300037d000603080005020801050405050802032c05061900031a0a00039003000300037d000604080005020801050405050802032c0508080005091900031a0a00039003000300047d0006040803050c02031a050d08040504031a05050802031a050e0802033c050f1900032c1b0003020a0003b401000300037d0006030801050405050802032c0508080005101900031a0a000328000300037d0006030801050405050802032c0508080005101900031a0a000318000300057d0006030801050405050802032c0508080005101900031a8b0005111b0003020a0003180000000201000300020005120700010203040506070000070000";
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let surface = PageSurface { viewport: Size { width: 300., height: 400. }, ..PageSurface::default() };
        let mut measure = super::super::DesktopMeasurer::new(1.);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.snapshot().unwrap();
        let star = ImageAsset { handle: 1, size: Size { width: 16., height: 16. }, tint: None, time: 0., grows: 1., viewport: None };
        let mut cache = Paragraphs::default();
        let (mut tops, mut badges) = (Vec::new(), Vec::new());
        PageText::default()
            .prepare_layers(&snapshot, |_, field, request, output| {
                let mut theme = snapshot.layout.theme.clone();
                let resolve = |batch: &mut PageImages| batch.answer_inline(|_| Ok(Some(ImageAsset { ..star }))).map(|_| ());
                shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), resolve, |_, _| Ok(()))?;
                let [picture] = output.written_pictures() else { panic!("{}", request.text) };
                tops.push(picture.image.y - f64::from(output.written_lines()[0].baseline));
                badges.extend(output.written_backgrounds().iter().map(|badge| badge.frame.height));
                Ok(())
            })
            .unwrap();
        let line = |size| {
            let metrics = Face { family: ".SystemUIFont", size, weight: 400., flags: 0, color: 255 }.metrics().unwrap();
            (f64::from(metrics.ascent), f64::from(metrics.descent))
        };
        let top = |size| {
            let (ascent, descent) = line(size);
            ((-ascent).floor() + (ascent + descent).ceil() / 2. + 1. - star.size.height / 2.).floor()
        };
        assert_eq!(tops, [top(13.), top(22.), top(22.), top(22.), top(22.), top(13.), top(13.)]);
        assert_eq!(badges, [line(22.).0 + line(22.).1 + 2.]);
    }

    extern "C" fn two_emoji(_: safer_ffi::prelude::char_p::Raw, generation: u64) {
        if generation == 3 {
            super::super::desktop_text::loom_host_page_text_emoji(
                60.,
                20.,
                0,
                safer_ffi::c!("emoji:one\nemoji:two").into(),
                [30., 0., 20., 20., 0., 5., 2., 10., 10., 1.][..].into(),
            );
        }
    }

    #[test]
    fn an_emoji_of_a_registered_text_of_the_host_is_drawn_where_the_host_laid_it() {
        use loom_render::{
            list::Trust,
            page_images::{ImageAsset, PageImages},
            page_text::PageText,
            runtime::{Page, PageSurface, Size},
        };
        crate::desktop::text::tests::install_bundled();
        let draw = |hex: &str, known: bool| {
            let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
            let surface = PageSurface { viewport: Size { width: 200., height: 100. }, ..PageSurface::default() };
            let mut measure = super::super::DesktopMeasurer::new(1.);
            let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
            let snapshot = page.snapshot().unwrap();
            super::super::desktop_text::loom_host_page_text_emoji_source(known.then_some(two_emoji));
            let (mut asked, mut drawn, mut cache) = (Vec::new(), Vec::new(), Paragraphs::default());
            PageText::default()
                .prepare_layers(&snapshot, |_, field, request, output| {
                    let mut theme = snapshot.layout.theme.clone();
                    let uncovered = request.uncovered;
                    let resolve = |batch: &mut PageImages| {
                        batch
                            .answer_inline(|request| {
                                let handle = if request.name == "emoji:one" { 1 } else { 2 };
                                asked.push((request.name.to_string(), request.inline_emoji));
                                let size = Size { width: 16., height: 16. };
                                Ok(Some(ImageAsset { handle, size, tint: None, time: 0., grows: 1., viewport: None }))
                            })
                            .map(|_| ())
                    };
                    shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), resolve, |_, _| Ok(()))?;
                    drawn.extend(output.written_pictures().iter().map(|picture| (picture.handle, picture.image, picture.opacity, uncovered)));
                    Ok(())
                })
                .unwrap();
            super::super::desktop_text::loom_host_page_text_emoji_source(None);
            (asked, drawn)
        };
        // VStack(alignment: "leading") { Text(spans: [["text": "*", "host": "label", "gen": 3]]).frame(width: 60, height: 20) }.fillWidth().fillHeight()
        let host = "4c4f4f4d060008000367656e04686f73740474657874056c6162656c012a076c656164696e6708696e66696e69747901030102030000000000020300037d00060108000306050405050a0003780b00032800000003020005060d0005070f0005070100010000070000";
        // the same text with "gen": 4
        let old = "4c4f4f4d060008000367656e04686f73740474657874056c6162656c012a076c656164696e6708696e66696e69747901030102030000000000020300037d00060108000308050405050a0003780b00032800000003020005060d0005070f0005070100010000070000";
        // the same text without "host" and "gen"
        let plain = "4c4f4f4d060005000474657874012a076c656164696e6708696e66696e6974790101010000000000020300037d000601080005020a0003780b00032800000003020005030d0005040f0005040100010000070000";
        let (asked, drawn) = draw(host, true);
        assert_eq!(asked, [("emoji:one".to_owned(), true), ("emoji:two".to_owned(), true)]);
        let [one, two] = drawn[..] else { panic!("{drawn:?}") };
        assert_eq!((one.0, one.1.x, one.1.y, one.1.width, one.1.height, one.2), (1, 30., 40., 20., 20., 1.));
        assert_eq!((two.0, two.1.x, two.1.y, two.1.width, two.1.height), (2, 5., 42., 10., 10.));
        assert_eq!(two.2, two.3 as f32, "a spoiler over the emoji decides how much of it shows");
        let (asked, drawn) = draw(old, true);
        assert!(asked.is_empty() && drawn.is_empty(), "an old generation of the text shows no emoji");
        let (asked, drawn) = draw(host, false);
        assert!(asked.is_empty() && drawn.is_empty(), "a host that is not asked shows none");
        let (asked, drawn) = draw(plain, true);
        assert!(asked.is_empty() && drawn.is_empty(), "a text of the page asks nobody");
    }

    #[test]
    fn an_emoji_in_a_text_is_asked_with_the_frame_it_is_drawn_in() {
        use loom_render::{
            list::Trust,
            page_images::{ImageAsset, PageImages},
            page_text::PageText,
            runtime::{Page, PageSurface, Size},
        };
        crate::desktop::text::tests::install_bundled();
        let hex = "4c4f4f4d0600120004746578740341622005656d6f6a6909656d6f6a693a6f6e65012a042063642005696d616765047374617204206566200473697a6509656d6f6a693a74776f022a2a142061206c696e65207468617420697320637574200a656d6f6a693a676f6e651520696e20746865206d6964646c65206f6620697420066d6964646c65076c656164696e6704010102030102070103030a010000000000030300037d0006060800050208010504050508000506080205080505080005090803050b032c050c1900031a0a00039003000300057d0006050801050405050800050d0801050e05050800050f0801050b05051900031a8b0005101b0003020a0003b401000000020100030002000511020001020000070000";
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let surface = PageSurface { viewport: Size { width: 300., height: 400. }, ..PageSurface::default() };
        let mut measure = super::super::DesktopMeasurer::new(1.);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.snapshot().unwrap();
        let names = ["star", "emoji:one", "emoji:two", "emoji:gone"];
        let (mut asked, mut drawn) = (Vec::new(), Vec::new());
        let mut cache = Paragraphs::default();
        PageText::default()
            .prepare_layers(&snapshot, |_, field, request, output| {
                let mut theme = snapshot.layout.theme.clone();
                let resolve = |batch: &mut PageImages| {
                    batch
                        .answer_inline(|request| {
                            let handle = names.iter().position(|name| *name == request.name).unwrap() as u32;
                            asked.push((handle, request.mode.to_string(), request.shape.frame));
                            let size = Size { width: 16., height: 16. };
                            Ok(Some(ImageAsset { handle, size, tint: Some(handle), time: 0., grows: 1., viewport: None }))
                        })
                        .map(|_| ())
                };
                shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), resolve, |_, _| Ok(()))?;
                drawn.extend(output.written_pictures().iter().map(|picture| (picture.handle, picture.tint, picture.image)));
                Ok(())
            })
            .unwrap();
        let emoji: Vec<_> = asked.into_iter().filter(|request| request.0 != 0).collect();
        let shown: Vec<_> = drawn
            .iter()
            .filter(|picture| picture.0 != 0)
            .map(|(handle, _, frame)| (*handle, "stretch".to_owned(), *frame))
            .collect();
        assert_eq!(emoji, shown);
        assert!(emoji[1].2.width > emoji[0].2.width);
        assert_eq!(drawn.iter().map(|picture| picture.0).collect::<Vec<_>>(), [0, 1, 2, 1, 2]);
        assert!(drawn.iter().all(|picture| picture.1 == Some(picture.0)));
    }

    #[test]
    fn a_picture_in_a_text_stands_at_whole_points_wherever_its_line_starts() {
        use loom_render::{
            list::Trust,
            page_images::{ImageAsset, PageImages},
            page_text::PageText,
            runtime::{Align, Page, PageSurface, Size},
        };
        crate::desktop::text::tests::install_bundled();
        let hex = "4c4f4f4d0600090004746578740341622005696d6167650473746172012a042063642005656d6f6a6909656d6f6a693a6f6e650301010203010207010000000000010300037d00060408000502080105040505080005060802050805051900031a0a0003900300000000070000";
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let surface = PageSurface { viewport: Size { width: 300., height: 400. }, ..PageSurface::default() };
        let mut measure = super::super::DesktopMeasurer::new(1.);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.snapshot().unwrap();
        let star = ImageAsset { handle: 1, size: Size { width: 16., height: 16. }, tint: None, time: 0., grows: 1., viewport: None };
        let mut cache = Paragraphs::default();
        let mut plain = None;
        PageText::default()
            .prepare_layers(&snapshot, |_, _, mut request, output| {
                let mut theme = snapshot.layout.theme.clone();
                request.inner.width = 201.5;
                for (alignment, smooth) in [(Align::Start, false), (Align::Center, false), (Align::Center, true), (Align::End, false)] {
                    (request.alignment, request.smooth_fonts) = (alignment, smooth);
                    for step in 0..60 {
                        [request.inner.x, request.inner.y] = [f64::from(step) / 4., f64::from(step) * 0.7];
                        let known = output.written_pictures().len();
                        let resolve = |batch: &mut PageImages| batch.answer_inline(|_| Ok(Some(ImageAsset { ..star }))).map(|_| ());
                        shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, None, None, 1., &mut Vec::new(), resolve, |_, _| Ok(()))?;
                        let lead = (f64::from(output.written_lines().last().unwrap().x) - request.inner.x).floor();
                        let places: Vec<_> = output.written_pictures()[known..]
                            .iter()
                            .map(|picture| [picture.image.x - request.inner.x - lead, picture.image.y - request.inner.y])
                            .map(|place| place.map(|at| (at * 1000.).round()))
                            .collect();
                        assert_eq!(places.len(), 2);
                        assert_eq!(&places, plain.get_or_insert_with(|| places.clone()), "{alignment:?} {smooth} {step}");
                    }
                }
                Ok(())
            })
            .unwrap();
        assert!(plain.is_some());
    }

    #[test]
    fn rtl_newlines_and_cut_positions_use_utf8_boundaries() {
        crate::desktop::text::tests::install_bundled();
        let face = Face {
            family: ".SystemUIFont",
            size: 14.,
            weight: 400.,
            flags: 0,
            color: 0xffffffff,
        };
        let text = "אב\n\nabcdef xyz";
        let spans = [Span {
            bytes: range(0, text.len() as u32),
            face,
            gap: 0.,
            kern: 0.,
            attachment: None,
        }];
        let mut cache = Paragraphs::default();
        let (plan, ..) = rows(&mut cache, text, &spans, face, 500., Inset::First(0.), 10, Cut::End, Flow::Drawn).unwrap();
        let pieces: Vec<_> = plan
            .iter()
            .map(|r| std::str::from_utf8(r.bytes.slice(text.as_bytes()).unwrap()).unwrap())
            .collect();
        assert_eq!(pieces, ["אב", "", "abcdef xyz"]);
        for cut in [Cut::End, Cut::Start, Cut::Middle, Cut::Clip] {
            let (plan, ..) = rows(&mut cache, text, &spans, face, 36., Inset::First(0.), 1, cut, Flow::Drawn).unwrap();
            assert_eq!(plan.len(), 1);
            assert_eq!(plan[0].cut.is_some(), cut != Cut::Clip);
            if let Some(hidden) = plan[0].cut {
                assert!(std::str::from_utf8(hidden.slice(text.as_bytes()).unwrap()).is_ok());
            }
        }
    }
}

fn secure_dot_byte(row_start: u32, byte: u32) -> u32 {
    row_start + byte
}

#[cfg(test)]
mod secure_dot_tests {
    use super::secure_dot_byte;

    #[test]
    fn wrapped_rows_use_absolute_text_offsets() {
        assert_eq!(secure_dot_byte(0, 0), 0);
        assert_eq!(secure_dot_byte(12, 0), 12);
        assert_eq!(secure_dot_byte(12, 3), 15);
    }
}

pub(super) fn host_media(
    request: &loom_render::page_text::TextRequest<'_>,
    output: &mut loom_render::page_text::TextOutput<'_>,
    mounted: &mut Vec<super::desktop_text::InlineMedia>,
    mut resolve: impl FnMut(&mut loom_render::page_images::PageImages) -> Result<(), Error>,
) -> Result<bool, Error> {
    if let Some((host, generation)) = super::desktop_text::host_text(request)
        && let Some(held) = super::desktop_text::host_emoji(&host, generation)
    {
        let room = (request.inner.width - held.size[0]).max(0.);
        let lead = match request.alignment {
            loom_render::runtime::Align::Center => room / 2.,
            loom_render::runtime::Align::End => room,
            _ => 0.,
        };
        let origin = [
            request.inner.x + lead.round(),
            request.inner.y + ((request.inner.height - held.size[1]) / 2.).max(0.).round(),
        ];
        let ink = held.tint.unwrap_or_else(|| loom_render::runtime::packed(request.color, 1.));
        let (mut pictures, requests): (Vec<_>, Vec<_>) = held.items.iter().map(|(name, frame, covered)| {
            let frame = loom_render::Frame { x: origin[0] + frame.x, y: origin[1] + frame.y, ..*frame };
            let picture = loom_render::list::Picture {
                handle: 0, time: 0., shape: loom_render::list::BoxShape { frame, ..Default::default() },
                image: frame, tint: None, opacity: if *covered { request.uncovered as f32 } else { 1. }, grows: 1.,
            };
            (picture, super::desktop_text::host_emoji_request(request, name, frame, ink))
        }).unzip();
        super::desktop_text::InlineMedia::resolve(mounted, request, ink, &mut pictures, requests, &mut resolve, output)?;
        return Ok(true);
    }
    Ok(false)
}
