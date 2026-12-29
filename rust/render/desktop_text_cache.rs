use super::{Error, resources::ShapedText};
use loom_render::{
    Frame,
    list::TextLine,
    page_font::LineHeight,
    page_text::{KeptText, MarkedText, QuoteBox, TextBackground, TextFastKey, TextLayerKey, TextOutput},
    text::{Value, Values},
};
use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
};

#[derive(Default)]
pub(super) struct IdHash(u64);

impl Hasher for IdHash {
    fn finish(&self) -> u64 {
        let mut h = self.0;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^ (h >> 33)
    }

    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &b in bytes {
            h = (h ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        self.0 = h;
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0 ^ value).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

const MAX_KEY_BYTES: usize = 65_536;
const MAX_VALUE_DEPTH: usize = 16;
const MAX_CACHED_ENTRIES: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Environment {
    pub session: u64,
    pub resources: u64,
    pub scale: u64,
    pub theme: u64,
    pub dark: bool,
}

enum CachedLines {
    Empty,
    One(TextLine),
    Many(Box<[TextLine]>),
}

impl CachedLines {
    fn from_slice(lines: &[TextLine]) -> Self {
        match lines {
            [] => Self::Empty,
            [one] => Self::One(*one),
            many => Self::Many(many.into()),
        }
    }

    fn as_slice(&self) -> &[TextLine] {
        match self {
            Self::Empty => &[],
            Self::One(one) => std::slice::from_ref(one),
            Self::Many(many) => many,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FastSignature {
    session_revision: u64,
    instance: u32,
    kind: u8,
    alignment: u8,
    natural: bool,
    indents_from_right: bool,
    dims: [u64; 11],
    marked: Option<MarkedText>,
    reveal: Option<[u64; 3]>,
}

impl FastSignature {
    pub(super) fn of(key: &TextFastKey) -> Self {
        Self {
            session_revision: key.session_revision,
            instance: key.instance,
            kind: key.kind,
            alignment: key.alignment as u8,
            natural: key.natural,
            indents_from_right: key.indents_from_right,
            dims: [
                key.frame.width.to_bits(),
                key.frame.height.to_bits(),
                (key.inner.x - key.frame.x).to_bits(),
                (key.inner.y - key.frame.y).to_bits(),
                key.inner.width.to_bits(),
                key.inner.height.to_bits(),
                key.color[0].to_bits(),
                key.color[1].to_bits(),
                key.color[2].to_bits(),
                key.color[3].to_bits(),
                key.uncovered.to_bits(),
            ],
            marked: key.marked,
            reveal: key.reveal.map(|r| [r.from.to_bits(), r.to.to_bits(), r.progress.to_bits()]),
        }
    }

    pub(super) fn matches(&self, next: &Self, reused_row: bool) -> bool {
        if *self == *next {
            return true;
        }
        reused_row
            && self.session_revision.wrapping_add(1) == next.session_revision
            && self.kind == next.kind
            && self.alignment == next.alignment
            && self.natural == next.natural
            && self.indents_from_right == next.indents_from_right
            && self.dims == next.dims
            && self.marked == next.marked
            && self.reveal == next.reveal
    }
}

struct CachedEntry {
    stamp: u64,
    command: u32,
    fast: FastSignature,
    key: Box<[u8]>,
    origin: [f64; 2],
    _block: ShapedText,
    _headers: Vec<ShapedText>,
    lines: CachedLines,
    backgrounds: Box<[TextBackground]>,
    spoilers: Box<[Frame]>,
    quotes: Box<[QuoteBox]>,
    clip: Option<Frame>,
    reveal_bands: Option<Box<[Frame]>>,
}

impl CachedEntry {
    fn emit(&self, frame: Frame, output: &mut TextOutput<'_>) -> Result<(), Error> {
        if let Some(bands) = &self.reveal_bands {
            output.place_reveal_bands(Some(bands.to_vec()));
        }
        let dx = frame.x - self.origin[0];
        let dy = frame.y - self.origin[1];
        if dx == 0. && dy == 0. {
            for &line in self.lines.as_slice() {
                output.line(line)?;
            }
            for &background in self.backgrounds.iter() {
                output.background(background)?;
            }
            for &spoiler in self.spoilers.iter() {
                output.spoiler(spoiler)?;
            }
            for &quote in self.quotes.iter() {
                output.quote(quote)?;
            }
            if let Some(clip) = self.clip {
                output.set_clip(Some(clip));
            }
            return Ok(());
        }
        for &line in self.lines.as_slice() {
            let mut moved = line;
            moved.x = (f64::from(line.x) + dx) as f32;
            moved.baseline = (f64::from(line.baseline) + dy) as f32;
            output.line(moved)?;
        }
        for &background in self.backgrounds.iter() {
            let mut moved = background;
            moved.frame.x += dx;
            moved.frame.y += dy;
            output.background(moved)?;
        }
        for &spoiler in self.spoilers.iter() {
            output.spoiler(Frame {
                x: spoiler.x + dx,
                y: spoiler.y + dy,
                ..spoiler
            })?;
        }
        for &quote in self.quotes.iter() {
            let mut moved = quote;
            moved.frame.x += dx;
            moved.frame.y += dy;
            output.quote(moved)?;
        }
        if let Some(mut clip) = self.clip {
            clip.x += dx;
            clip.y += dy;
            output.set_clip(Some(clip));
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct PreparedTextCache {
    environment: Option<Environment>,
    entries: HashMap<u64, CachedEntry, BuildHasherDefault<IdHash>>,
    frame: u64,
    scratch: Vec<u8>,
    scratch_valid: bool,
    scratch_id: u64,
}

impl PreparedTextCache {
    pub(super) fn begin(&mut self, env: Environment) {
        if self.environment != Some(env) {
            self.entries.clear();
            self.environment = Some(env);
        }
        self.frame = self.frame.wrapping_add(1);
        if self.frame == 0 {
            self.entries.clear();
            self.frame = 1;
        }
        self.scratch_valid = false;
    }

    pub(super) fn finish(&mut self) {
        let frame = self.frame;
        self.entries.retain(|_, entry| entry.stamp == frame);
        self.scratch_valid = false;
    }

    pub(super) fn reuse_kept(&mut self, text: KeptText, frame: Frame, output: &mut TextOutput<'_>) -> Result<bool, Error> {
        let Some(entry) = self.entries.get_mut(&text.identity.0) else {
            return Ok(false);
        };
        if entry.stamp == self.frame || entry.command != text.before {
            return Ok(false);
        }
        entry.stamp = self.frame;
        entry.command = text.command;
        entry.emit(frame, output)?;
        Ok(true)
    }

    pub(super) fn reuse_fast(
        &mut self,
        key: &TextFastKey,
        output: &mut TextOutput<'_>,
    ) -> Result<bool, Error> {
        let Some(entry) = self.entries.get_mut(&key.identity.0) else {
            return Ok(false);
        };
        let next = FastSignature::of(key);
        if entry.stamp == self.frame || !entry.fast.matches(&next, key.reused_row) {
            return Ok(false);
        }
        entry.stamp = self.frame;
        entry.fast = next;
        entry.command = key.command;
        entry.emit(key.frame, output)?;
        Ok(true)
    }

    pub(super) fn reuse(
        &mut self,
        key: &TextLayerKey<'_>,
        output: &mut TextOutput<'_>,
    ) -> Result<bool, Error> {
        let id = key.fast.identity.0;
        self.scratch_id = id;
        self.scratch_valid = encode_key(&mut self.scratch, key);
        if !self.scratch_valid {
            return Ok(false);
        }
        let Some(entry) = self.entries.get_mut(&id) else {
            return Ok(false);
        };
        if entry.stamp == self.frame || entry.key.as_ref() != self.scratch.as_slice() {
            return Ok(false);
        }
        entry.stamp = self.frame;
        entry.fast = FastSignature::of(&key.fast);
        entry.command = key.fast.command;
        entry.emit(key.fast.frame, output)?;
        Ok(true)
    }

    pub(super) fn laid(&self, id: u64) -> Option<&[u8]> {
        (self.scratch_valid && self.scratch_id == id).then_some(self.scratch.as_slice())
    }

    pub(super) fn store(
        &mut self,
        key: &TextLayerKey<'_>,
        output: &TextOutput<'_>,
        block: ShapedText,
        headers: Vec<ShapedText>,
    ) -> Option<(ShapedText, Vec<ShapedText>)> {
        let id = key.fast.identity.0;
        if !self.scratch_valid || self.scratch_id != id {
            return Some((block, headers));
        }
        if let Some(existing) = self.entries.get(&id)
            && existing.stamp == self.frame
        {
            return Some((block, headers));
        }
        if self.entries.len() >= MAX_CACHED_ENTRIES && !self.entries.contains_key(&id) {
            return Some((block, headers));
        }
        self.entries.insert(
            id,
            CachedEntry {
                stamp: self.frame,
                command: key.fast.command,
                fast: FastSignature::of(&key.fast),
                key: self.scratch.as_slice().into(),
                origin: [key.fast.frame.x, key.fast.frame.y],
                _block: block,
                _headers: headers,
                lines: CachedLines::from_slice(output.written_lines()),
                backgrounds: output.written_backgrounds().into(),
                spoilers: output.written_spoilers().into(),
                quotes: output.written_quotes().into(),
                clip: output.current_clip(),
                reveal_bands: output.current_reveal_bands().map(Into::into),
            },
        );
        None
    }
}

fn push(buf: &mut Vec<u8>, bytes: &[u8]) -> Option<()> {
    if bytes.len() > MAX_KEY_BYTES.saturating_sub(buf.len()) {
        return None;
    }
    buf.extend_from_slice(bytes);
    Some(())
}

fn push_str(buf: &mut Vec<u8>, text: &str) -> Option<()> {
    push(buf, &(text.len() as u32).to_le_bytes())?;
    push(buf, text.as_bytes())
}

fn push_opt_str(buf: &mut Vec<u8>, text: Option<&str>) -> Option<()> {
    match text {
        None => push(buf, &[0]),
        Some(text) => {
            push(buf, &[1])?;
            push_str(buf, text)
        }
    }
}

fn push_value(buf: &mut Vec<u8>, values: Values<'_>, value: Value, depth: usize) -> Option<()> {
    if depth == 0 {
        return None;
    }
    match value {
        Value::Null => push(buf, &[0]),
        Value::Bool(b) => push(buf, &[1, u8::from(b)]),
        Value::Int(n) => {
            push(buf, &[2])?;
            push(buf, &n.to_le_bytes())
        }
        Value::Double(n) => {
            push(buf, &[3])?;
            push(buf, &n.to_bits().to_le_bytes())
        }
        Value::String(id) => {
            push(buf, &[4])?;
            push_str(buf, values.string(id).ok()?)
        }
        Value::List(range) => {
            let items = values.list(range).ok()?;
            push(buf, &[5])?;
            push(buf, &(items.len() as u32).to_le_bytes())?;
            for &item in items {
                push_value(buf, values, item, depth - 1)?;
            }
            Some(())
        }
        Value::Record(id) => {
            let (keys, fields) = values.record(id).ok()?;
            push(buf, &[6])?;
            push(buf, &(keys.len() as u32).to_le_bytes())?;
            for (&k, &v) in keys.iter().zip(fields) {
                push_str(buf, values.string(k).ok()?)?;
                push_value(buf, values, v, depth - 1)?;
            }
            Some(())
        }
        Value::Spans(id) => {
            let spans = values.spans(id).ok()?;
            push(buf, &[7, u8::from(spans.plain)])?;
            push_str(buf, values.string(spans.text).ok()?)?;
            push(buf, &(spans.runs.len() as u32).to_le_bytes())?;
            for run in spans.runs {
                push(buf, &run.location.to_le_bytes())?;
                push(buf, &run.length.to_le_bytes())?;
                push_value(buf, values, run.attributes, depth - 1)?;
            }
            Some(())
        }
    }
}

fn affects_text(key: u16) -> bool {
    matches!(key, 0 | 27 | 37 | 54 | 55 | 67 | 125 | 131 | 132 | 134 | 139 | 145 | 149 | 215 | 271 | 272)
}

fn encode_key(buf: &mut Vec<u8>, key: &TextLayerKey<'_>) -> bool {
    buf.clear();
    let values = key.values;
    for prop in key.properties.iter().filter(|p| p.action.is_none()) {
        if prop.key == 131 {
            let is_counter = match prop.value {
                Value::String(id) => values.string(id).is_ok_and(|s| !s.is_empty()),
                other => values.truth(other).unwrap_or(true),
            };
            if is_counter {
                return false;
            }
        }
    }
    let mut encode = || -> Option<()> {
        let fast = &key.fast;
        push(buf, &[fast.kind, fast.alignment as u8, u8::from(fast.natural), u8::from(fast.indents_from_right)])?;
        let dims = [
            fast.frame.width,
            fast.frame.height,
            fast.inner.x - fast.frame.x,
            fast.inner.y - fast.frame.y,
            fast.inner.width,
            fast.inner.height,
            fast.color[0],
            fast.color[1],
            fast.color[2],
            fast.color[3],
            fast.uncovered,
        ];
        for value in dims {
            push(buf, &value.to_bits().to_le_bytes())?;
        }
        match fast.marked {
            None => push(buf, &[0])?,
            Some(marked) => {
                push(buf, &[1])?;
                for value in [marked.from, marked.to, marked.color, marked.stamp] {
                    push(buf, &value.to_le_bytes())?;
                }
            }
        }
        match fast.reveal {
            None => push(buf, &[0])?,
            Some(r) => {
                push(buf, &[1])?;
                for value in [r.from, r.to, r.progress] {
                    push(buf, &value.to_bits().to_le_bytes())?;
                }
            }
        }
        let font = key.font;
        push_opt_str(buf, font.style)?;
        match font.size {
            None => push(buf, &[0])?,
            Some(size) => {
                push(buf, &[1])?;
                push(buf, &size.to_bits().to_le_bytes())?;
            }
        }
        push_opt_str(buf, font.weight)?;
        push(
            buf,
            &[
                match font.monospaced {
                    None => 0,
                    Some(false) => 1,
                    Some(true) => 2,
                },
                u8::from(font.digits),
            ],
        )?;
        push_opt_str(buf, font.design)?;
        match font.line_height {
            None => push(buf, &[0])?,
            Some(LineHeight::Multiple(v)) => {
                push(buf, &[1])?;
                push(buf, &v.to_bits().to_le_bytes())?;
            }
            Some(LineHeight::Points(v)) => {
                push(buf, &[2])?;
                push(buf, &v.to_bits().to_le_bytes())?;
            }
        }
        match font.features {
            None => push(buf, &[0])?,
            Some(features) => {
                push(buf, &[1])?;
                push_value(buf, values, features, MAX_VALUE_DEPTH)?;
            }
        }
        for prop in key.properties.iter().filter(|p| p.action.is_none() && affects_text(p.key)) {
            push(buf, &prop.key.to_le_bytes())?;
            push_value(buf, values, prop.value, MAX_VALUE_DEPTH)?;
        }
        Some(())
    };
    encode().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_render::{Kind, runtime::{Align, TextReveal}};

    fn key(session_revision: u64, instance: u32) -> TextFastKey {
        let frame = Frame { x: 0., y: 0., width: 100., height: 20. };
        TextFastKey {
            command: 0,
            identity: Default::default(),
            element: 0,
            instance,
            kind: Kind::Text as u8,
            session_revision,
            reused_row: false,
            frame,
            local: frame,
            inner: frame,
            color: [0., 0., 0., 1.],
            alignment: Align::Start,
            natural: false,
            indents_from_right: false,
            uncovered: 0.,
            marked: None,
            reveal: None,
        }
    }

    #[test]
    fn fast_signature_matches_reused_row_only_on_single_step_rearrangement() {
        let original = key(10, 42);
        let shifted = key(11, 35);
        let skipped = key(12, 35);
        let mut resized = shifted;
        resized.frame.width = 120.;
        let mut revealed = shifted;
        revealed.reveal = Some(TextReveal { from: 0., to: 10., progress: 0.5 });

        let prev = FastSignature::of(&original);
        assert!(prev.matches(&FastSignature::of(&original), false));
        assert!(prev.matches(&FastSignature::of(&shifted), true));
        assert!(!prev.matches(&FastSignature::of(&shifted), false));
        assert!(!prev.matches(&FastSignature::of(&skipped), true));
        assert!(!prev.matches(&FastSignature::of(&resized), true));
        assert!(!prev.matches(&FastSignature::of(&revealed), true));
    }

    #[test]
    fn fast_signature_reuses_only_equal_marked_text() {
        let current = key(10, 42);
        let reused = TextFastKey { reused_row: true, ..key(11, 35) };
        let mark = MarkedText { from: 2, to: 5, color: 0x2848_68ff, stamp: 0 };
        let cases = [
            (None, None),
            (None, Some(mark)),
            (Some(mark), Some(mark)),
            (Some(mark), None),
            (Some(mark), Some(MarkedText { from: 3, ..mark })),
            (Some(mark), Some(MarkedText { to: 6, ..mark })),
            (Some(mark), Some(MarkedText { color: 0x4868_88ff, ..mark })),
            (Some(mark), Some(MarkedText { stamp: 1, ..mark })),
        ];
        for (before, marked) in cases {
            let previous = FastSignature::of(&TextFastKey { marked: before, ..current });
            for base in [current, reused] {
                let next = FastSignature::of(&TextFastKey { marked, ..base });
                assert_eq!(
                    previous.matches(&next, base.reused_row),
                    before == marked,
                    "marked text {before:?} -> {marked:?}, reused row: {}",
                    base.reused_row,
                );
            }
        }
    }
}
