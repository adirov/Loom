use super::{Error, Face, Span, text, valid_face};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::rc::Rc;
pub use text::LoomTextCluster as Cluster;

const CAPACITY: usize = 1024;
const BYTE_LIMIT: usize = 4 << 20;
const SWIFT_CLUSTER_STRIDE: usize = 32;
const MAX_FAMILY_KEY: usize = 8192;

#[derive(Default)]
struct FastHash(u64);

impl FastHash {
    #[inline]
    fn mix(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for FastHash {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        while bytes.len() >= 8 {
            let (head, tail) = bytes.split_at(8);
            self.mix(u64::from_le_bytes(head.try_into().unwrap()));
            bytes = tail;
        }
        if bytes.len() >= 4 {
            let (head, tail) = bytes.split_at(4);
            self.mix(u64::from(u32::from_le_bytes(head.try_into().unwrap())));
            bytes = tail;
        }
        for &b in bytes {
            self.mix(u64::from(b));
        }
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.mix(u64::from(i));
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.mix(i);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.mix(i as u64);
    }
}

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
struct Style {
    size: u32,
    weight: u32,
    flags: u32,
    kern: u32,
}

impl Style {
    fn new(face: Face<'_>, kern: f32) -> Self {
        Self {
            size: face.size.to_bits(),
            weight: face.weight.to_bits(),
            flags: face.flags,
            kern: kern.to_bits(),
        }
    }
}

struct Entry {
    family: Rc<[u8]>,
    style: Style,
    source: Rc<str>,
    clusters: Rc<[Cluster]>,
}

impl Entry {
    #[inline]
    fn matches(&self, family: &[u8], style: Style, source: &str) -> bool {
        self.style == style && self.source.as_ref() == source && self.family.as_ref() == family
    }
}

enum Bucket {
    One(Entry),
    Many(Vec<Entry>),
}

fn entry_hash(family: &[u8], style: Style, source: &str) -> u64 {
    let mut hasher = FastHash::default();
    style.hash(&mut hasher);
    family.len().hash(&mut hasher);
    hasher.write(family);
    source.len().hash(&mut hasher);
    hasher.write(source.as_bytes());
    hasher.finish()
}

#[derive(Default)]
struct Generation {
    entries: HashMap<u64, Bucket, BuildHasherDefault<FastHash>>,
    bytes: usize,
    count: usize,
}

impl Generation {
    fn get_bytes(
        &self,
        hash: u64,
        family: &[u8],
        style: Style,
        source: &str,
    ) -> Option<(&Rc<[u8]>, &Rc<str>, &Rc<[Cluster]>)> {
        match self.entries.get(&hash)? {
            Bucket::One(entry) => entry
                .matches(family, style, source)
                .then_some((&entry.family, &entry.source, &entry.clusters)),
            Bucket::Many(list) => list
                .iter()
                .find(|entry| entry.matches(family, style, source))
                .map(|entry| (&entry.family, &entry.source, &entry.clusters)),
        }
    }

    #[cfg(test)]
    fn get(&self, family: &str, style: Style, source: &str) -> Option<(&Rc<str>, &Rc<[Cluster]>)> {
        let family = family.as_bytes();
        let hash = entry_hash(family, style, source);
        let (_, source, clusters) = self.get_bytes(hash, family, style, source)?;
        Some((source, clusters))
    }

    fn insert(
        &mut self,
        hash: u64,
        family: Rc<[u8]>,
        style: Style,
        source: Rc<str>,
        clusters: Rc<[Cluster]>,
        cost: usize,
    ) {
        let next = Entry {
            family,
            style,
            source,
            clusters,
        };
        match self.entries.entry(hash) {
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(Bucket::One(next));
                self.count += 1;
                self.bytes += cost;
            }
            std::collections::hash_map::Entry::Occupied(mut slot) => match slot.get_mut() {
                Bucket::One(existing) => {
                    if existing.matches(&next.family, next.style, &next.source) {
                        *existing = next;
                    } else {
                        let prev = std::mem::replace(existing, next);
                        let cur = std::mem::replace(slot.get_mut(), Bucket::Many(Vec::new()));
                        if let (Bucket::One(cur), Bucket::Many(list)) = (cur, slot.get_mut()) {
                            list.push(prev);
                            list.push(cur);
                        }
                        self.count += 1;
                        self.bytes += cost;
                    }
                }
                Bucket::Many(list) => {
                    if let Some(existing) = list
                        .iter_mut()
                        .find(|entry| entry.matches(&next.family, next.style, &next.source))
                    {
                        *existing = next;
                    } else {
                        list.push(next);
                        self.count += 1;
                        self.bytes += cost;
                    }
                }
            },
        }
    }
}

pub struct Paragraphs {
    known: Generation,
    kept: Generation,
    limit: usize,
    scratch: Vec<u8>,
}

impl Default for Paragraphs {
    fn default() -> Self {
        Self {
            known: Generation::default(),
            kept: Generation::default(),
            limit: BYTE_LIMIT,
            scratch: Vec::new(),
        }
    }
}

impl Paragraphs {
    fn lookup_bytes(
        &mut self,
        source: &str,
        family: &[u8],
        style: Style,
        remember: bool,
        make: impl FnOnce() -> Rc<[Cluster]>,
    ) -> Rc<[Cluster]> {
        let hash = entry_hash(family, style, source);
        if let Some((_, _, hit)) = self.known.get_bytes(hash, family, style, source) {
            return hit.clone();
        }
        let kept = self.kept.get_bytes(hash, family, style, source);
        let made = kept.map_or_else(make, |(_, _, hit)| hit.clone());
        let cost = source.len() + made.len() * SWIFT_CLUSTER_STRIDE;
        if !remember || cost > self.limit || family.len() > MAX_FAMILY_KEY {
            return made;
        }
        let (fam_key, src_key) = kept.map_or_else(
            || (Rc::from(family), Rc::from(source)),
            |(f, s, _)| (f.clone(), s.clone()),
        );
        if self.known.count >= CAPACITY || self.known.bytes > self.limit - cost {
            self.kept = std::mem::take(&mut self.known);
        }
        self.known
            .insert(hash, fam_key, style, src_key, made.clone(), cost);
        made
    }

    fn lookup(
        &mut self,
        source: &str,
        face: Face<'_>,
        kern: f32,
        remember: bool,
        make: impl FnOnce() -> Rc<[Cluster]>,
    ) -> Rc<[Cluster]> {
        self.lookup_bytes(source, face.family.as_bytes(), Style::new(face, kern), remember, make)
    }

    pub fn joined(&mut self, source: &str, spans: &[Span<'_>]) -> Result<Rc<[Cluster]>, Error> {
        let first = spans.first().ok_or(Error::Index)?;
        if spans.iter().any(|s| !valid_face(s.face) || !s.kern.is_finite()) {
            return Err(Error::Geometry);
        }
        if source.len() > 1 << 20 {
            return Err(Error::Limit);
        }
        let mut family = std::mem::take(&mut self.scratch);
        family.clear();
        for span in spans {
            let (face, end) = (span.face, span.bytes.start + span.bytes.count - first.bytes.start);
            family.extend_from_slice(face.family.as_bytes());
            family.push(0);
            family.extend_from_slice(&end.to_le_bytes());
            family.extend_from_slice(&face.weight.to_bits().to_le_bytes());
            family.extend_from_slice(&face.flags.to_le_bytes());
        }
        let style = Style::new(first.face, first.kern);
        let result = self.lookup_bytes(source, &family, style, true, || {
            text::batch::shape_joined(source, spans)
        });
        self.scratch = family;
        Ok(result)
    }

    pub fn clusters(
        &mut self,
        source: &str,
        face: Face<'_>,
        kern: f32,
        remember: bool,
    ) -> Result<Rc<[Cluster]>, Error> {
        if !valid_face(face) || !kern.is_finite() {
            return Err(Error::Geometry);
        }
        if source.len() > 1 << 20 {
            return Err(Error::Limit);
        }
        Ok(Self::split(source, |line| {
            self.lookup(line, face, kern, remember, || text::batch::shape(line, face, kern))
        }))
    }

    fn split(source: &str, mut paragraph: impl FnMut(&str) -> Rc<[Cluster]>) -> Rc<[Cluster]> {
        if source.is_empty() {
            return Rc::default();
        }
        let mut start = 0;
        let mut location = 0;
        let mut result = Vec::new();
        for (newline, _) in source.match_indices('\n') {
            if newline > start && source.as_bytes()[newline - 1] == b'\r' {
                continue;
            }
            let line = &source[start..newline];
            if !line.is_empty() {
                let clusters = paragraph(line);
                append(&mut result, &clusters, location);
                location += line.encode_utf16().count() as u32;
            }
            let space = paragraph(" ");
            result.push(Cluster {
                start: location,
                length: 1,
                advance: space.first().map_or(0., |c| c.advance),
                color: false,
            });
            location += 1;
            start = newline + 1;
        }
        if start == 0 {
            return paragraph(source);
        }
        if start < source.len() {
            let last = paragraph(&source[start..]);
            append(&mut result, &last, location);
        }
        result.into()
    }
}

fn append(result: &mut Vec<Cluster>, line: &[Cluster], offset: u32) {
    result.extend(line.iter().map(|c| Cluster {
        start: c.start + offset,
        ..*c
    }));
}

use safer_ffi::{layout::Opaque, prelude::*};

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoomParagraphLine {
    start: usize,
    end: usize,
    cut_start: usize,
    cut_end: usize,
    has_cut: bool,
}

#[ffi_export]
pub fn loom_paragraphs_project(source: char_p::Ref<'_>, mut lines: c_slice::Mut<'_, LoomParagraphLine>) {
    let source = source.to_str();
    let mut cursor = loom_render::text::Utf16Cursor::new(source);
    for line in lines.iter_mut() {
        line.start = cursor.byte(line.start);
        if line.has_cut {
            line.cut_start = cursor.byte(line.cut_start);
            line.cut_end = cursor.byte(line.cut_end).max(line.cut_start);
        }
        let end = cursor.byte(line.end).max(line.start);
        line.end = loom_render::text::line_end(source, line.start, end);
    }
}

#[derive(Default)]
pub struct HostParagraphs {
    paragraphs: Paragraphs,
    pending: Option<(Rc<[Cluster]>, bool)>,
    last: Option<std::rc::Weak<[Cluster]>>,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Default)]
pub struct LoomParagraphResult {
    pub count: usize,
    pub reused: bool,
    pub retained: bool,
}

#[ffi_export]
pub fn loom_paragraphs_open() -> repr_c::Box<Opaque<HostParagraphs>> {
    Box::new(HostParagraphs::default()).into()
}

#[ffi_export]
pub fn loom_paragraphs_close(_cache: repr_c::Box<Opaque<HostParagraphs>>) {}

#[ffi_export]
pub fn loom_paragraphs_shape(
    cache: &mut Opaque<HostParagraphs>,
    source: char_p::Ref<'_>,
    family: char_p::Ref<'_>,
    size: f32,
    weight: f32,
    flags: u32,
    kern: f32,
    tags: char_p::Ref<'_>,
    remember: bool,
) -> LoomParagraphResult {
    cache.pending = None;
    let previous = cache.last.take();
    let source = source.to_str();
    if source.len() > u32::MAX as usize {
        return LoomParagraphResult::default();
    }
    let face = Face {
        family: family.to_str(),
        size,
        weight,
        flags,
        color: 0,
    };
    let mut borrowed = None;
    let clusters = Paragraphs::split(source, |line| {
        let mut shape = || {
            borrowed.get_or_insert_with(|| {
                let started = text::loom_ink_begin();
                if !tags.to_str().is_empty() {
                    text::loom_text_features(flags >> 16, tags);
                }
                started
            });
            text::batch::owned_clusters(line, face, kern, !remember)
        };
        if remember {
            cache.paragraphs.lookup(line, face, kern, true, shape)
        } else {
            shape()
        }
    });
    if borrowed == Some(true) {
        text::loom_ink_end();
    }
    let count = clusters.len();
    let retained = remember && Rc::strong_count(&clusters) > 1;
    let reused = retained && previous.as_ref().and_then(std::rc::Weak::upgrade)
        .is_some_and(|last| Rc::ptr_eq(&last, &clusters));
    if reused {
        cache.last = previous;
    } else if count > 0 {
        cache.pending = Some((clusters, retained));
    }
    LoomParagraphResult { count, reused, retained }
}

#[ffi_export]
pub fn loom_paragraphs_read(
    cache: &mut Opaque<HostParagraphs>,
    mut output: c_slice::Mut<'_, Cluster>,
) -> bool {
    let Some((clusters, retained)) = cache.pending.take() else { return false };
    if clusters.len() != output.len() {
        return false;
    }
    output.copy_from_slice(&clusters);
    cache.last = retained.then(|| Rc::downgrade(&clusters));
    true
}

#[cfg(feature = "capture")]
#[ffi_export]
pub fn loom_paragraphs_contains(cache: &Opaque<HostParagraphs>, source: char_p::Ref<'_>, previous: bool) -> bool {
    let generation = if previous { &cache.paragraphs.kept } else { &cache.paragraphs.known };
    let matches = |entry: &Entry| entry.source.as_ref() == source.to_str();
    generation.entries.values().any(|bucket| match bucket {
        Bucket::One(entry) => matches(entry),
        Bucket::Many(entries) => entries.iter().any(matches),
    })
}

#[cfg(feature = "capture")]
#[ffi_export]
pub fn loom_paragraphs_capacity() -> usize {
    CAPACITY
}

#[cfg(feature = "capture")]
#[ffi_export]
pub fn loom_paragraphs_count(cache: &Opaque<HostParagraphs>) -> usize {
    cache.paragraphs.known.count
}

#[cfg(all(test, feature = "capture"))]
#[path = "paragraph_tests.rs"]
mod tests;
