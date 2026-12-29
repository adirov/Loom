#![forbid(unsafe_code)]

use super::stage::runtime_render::{plan_atlas, resources::Face};
use loom_render::scene_pictures::GlyphAtlas;
use safer_ffi::{layout::Opaque, prelude::*};
use std::sync::Arc;

#[derive(Clone, Copy)]
struct Entry {
    turn: i64,
    pixels: usize,
    ready: bool,
}

impl Entry {
    fn resting(self, turn: i64) -> bool {
        self.turn.saturating_add(1) < turn
    }
}

pub struct Atlases {
    slots: [Option<Entry>; u64::BITS as usize],
    limit: usize,
    used: usize,
    made: usize,
    pending: Option<(GlyphAtlas, Vec<usize>)>,
}

impl Atlases {
    fn new(limit: usize) -> Self {
        Self {
            slots: [None; u64::BITS as usize],
            limit,
            used: 0,
            made: 0,
            pending: None,
        }
    }

    fn room(&self, pixels: usize, turn: i64) -> Option<u64> {
        if pixels > self.limit {
            return None;
        }
        let mut used = self.used;
        if used <= self.limit - pixels {
            return Some(0);
        }
        let mut resting: Vec<_> = self.slots.iter().enumerate().filter_map(|(i, entry)| {
            let item = entry.as_ref()?;
            (item.ready && item.resting(turn)).then_some((item.turn, i, item.pixels))
        }).collect();
        resting.sort_unstable();
        let mut evict = 0;
        for (_, index, released) in resting {
            evict |= 1_u64 << index;
            used -= released;
            if used <= self.limit - pixels {
                return Some(evict);
            }
        }
        None
    }

    fn request(&mut self, slot: u64, turn: i64) -> bool {
        self.pending = None;
        if slot == 0 {
            return self.slots.iter().any(|entry| entry.is_none_or(|item| item.resting(turn)));
        }
        if !slot.is_power_of_two() {
            return false;
        }
        let Some(Some(item)) = self.slots.get_mut(slot.trailing_zeros() as usize) else {
            return false;
        };
        item.turn = turn;
        let pixels = item.pixels;
        !item.ready && pixels > 0 && self.room(pixels, turn).is_some()
    }

    fn admit(&mut self, slot: u64, turn: i64, pixels: usize) -> Option<(u64, u64, bool)> {
        let index = if slot == 0 {
            self.slots.iter().position(Option::is_none).or_else(|| {
                self.slots.iter().enumerate()
                    .filter_map(|(i, item)| item.filter(|e| e.resting(turn)).map(|e| (e.turn, i)))
                    .min().map(|(_, i)| i)
            })?
        } else {
            let i = slot.trailing_zeros() as usize;
            if !slot.is_power_of_two() || self.slots.get(i)?.is_none_or(|e| e.ready || e.turn != turn) {
                return None;
            }
            i
        };
        let mut evict = 0;
        if let Some(old) = self.slots[index].take() {
            if old.ready {
                self.used -= old.pixels;
            }
            evict = 1_u64 << index;
        }
        let room = self.room(pixels, turn);
        let ready = pixels != 0 && room.is_some();
        if let Some(mut victims) = room {
            evict |= victims;
            while victims != 0 {
                let i = victims.trailing_zeros() as usize;
                victims &= victims - 1;
                if let Some(old) = self.slots[i].take() {
                    self.used -= old.pixels;
                }
            }
        }
        if ready {
            self.used += pixels;
            self.made += 1;
        }
        self.slots[index] = Some(Entry { turn, pixels, ready });
        Some((1_u64 << index, evict, ready))
    }
}

#[derive_ReprC]
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct LoomGlyphImage {
    slot: u64,
    evicted: u64,
    width: usize,
    height: usize,
    count: usize,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomHostGlyphCell {
    index: usize,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    width: f32,
    height: f32,
    dx: f32,
    dy: f32,
}

#[ffi_export]
pub fn loom_atlases_open(limit: usize) -> repr_c::Box<Opaque<Atlases>> {
    Box::new(Atlases::new(limit)).into()
}

#[ffi_export]
pub fn loom_atlases_close(_cache: repr_c::Box<Opaque<Atlases>>) {}

#[ffi_export]
pub fn loom_atlases_made(cache: &Opaque<Atlases>) -> usize {
    cache.made
}

#[ffi_export]
pub fn loom_atlases_pixels(cache: &Opaque<Atlases>) -> usize {
    cache.used
}

#[ffi_export]
pub fn loom_atlases_request(cache: &mut Opaque<Atlases>, slot: u64, turn: i64) -> bool {
    cache.request(slot, turn)
}

fn glyphs(mut text: &str, lengths: &[u32]) -> Option<Vec<Arc<str>>> {
    if text.len() > 4096 || lengths.len() > 256 {
        return None;
    }
    let mut glyphs = Vec::with_capacity(lengths.len());
    for &length in lengths {
        let (glyph, rest) = text.split_at_checked(length as usize)?;
        if glyph.is_empty() {
            return None;
        }
        glyphs.push(Arc::from(glyph));
        text = rest;
    }
    text.is_empty().then_some(glyphs)
}

#[ffi_export]
pub fn loom_atlases_render(
    cache: &mut Opaque<Atlases>, slot: u64, turn: i64,
    text: char_p::Ref<'_>, lengths: c_slice::Ref<'_, u32>,
    family: char_p::Ref<'_>, size: f32, weight: f32, flags: u32,
    ascent: f64, descent: f64, scale: f64, outline: bool,
) -> LoomGlyphImage {
    cache.pending = None;
    let face = Face { family: family.to_str(), size, weight, flags, color: u32::MAX };
    let plan = glyphs(text.to_str(), &lengths)
        .and_then(|glyphs| plan_atlas(&glyphs, outline, scale, face, ascent, descent));
    let pixels = plan.as_ref().map_or(0, |p| p.pixels());
    let Some((slot, evicted, ready)) = cache.admit(slot, turn, pixels) else {
        return LoomGlyphImage::default();
    };
    let mut image = LoomGlyphImage { slot, evicted, ..Default::default() };
    if let Some(plan) = plan.filter(|_| ready) {
        let indices = plan.indices().collect();
        let atlas = plan.render();
        image.width = atlas.width;
        image.height = atlas.height;
        image.count = atlas.ordered.len();
        cache.pending = Some((atlas, indices));
    }
    image
}

#[ffi_export]
pub fn loom_atlases_read(
    cache: &mut Opaque<Atlases>, mut cells: c_slice::Mut<'_, LoomHostGlyphCell>, mut bgra: c_slice::Mut<'_, u8>,
) -> bool {
    let Some((atlas, indices)) = cache.pending.take() else { return false };
    if atlas.ordered.len() != cells.len() || indices.len() != cells.len() || atlas.alpha.len() * 4 != bgra.len() {
        return false;
    }
    for ((out, cell), index) in cells.iter_mut().zip(atlas.ordered).zip(indices) {
        let [x, y, w, h] = cell.uv;
        let [width, height] = cell.size;
        let [dx, dy] = cell.offset;
        *out = LoomHostGlyphCell { index, x, y, w, h, width, height, dx, dy };
    }
    for (pixel, &alpha) in bgra.chunks_exact_mut(4).zip(atlas.alpha.iter()) {
        pixel.fill(alpha);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_and_previous_turns_keep_their_textures_until_a_retry_can_fit() {
        let mut cache = Atlases::new(12);
        let (first, _, _) = cache.admit(0, 1, 5).unwrap();
        let (second, _, _) = cache.admit(0, 1, 7).unwrap();
        assert!(!cache.request(second, 2));
        let (waiting, evicted, ready) = cache.admit(0, 3, 10).unwrap();
        assert_eq!((evicted, ready, cache.used, cache.made), (0, false, 12, 2));
        assert!(!cache.request(waiting, 3));
        assert!(cache.request(waiting, 4));
        assert_eq!(cache.admit(waiting, 4, 10), Some((waiting, waiting | first | second, true)));
        assert_eq!((cache.used, cache.made), (10, 3));
    }

    #[test]
    fn a_full_table_reuses_only_an_old_slot_including_failed_plans() {
        let mut cache = Atlases::new(63);
        let (missing, _, _) = cache.admit(0, 1, 0).unwrap();
        for _ in 1..64 {
            assert!(cache.admit(0, 2, 1).unwrap().2);
        }
        assert!(!cache.request(0, 2));
        assert!(cache.request(0, 3));
        assert_eq!(cache.admit(0, 3, 64), Some((missing, missing, false)));
        assert_eq!((cache.used, cache.made), (63, 63));
        assert!(!cache.request(missing, 4));
        assert!(!cache.request(1 << 63, 4));
        let (_, evicted, ready) = cache.admit(0, 4, 1).unwrap();
        assert!(ready);
        assert_eq!(evicted, 2);
    }

    #[test]
    fn stale_slots_leave_the_live_texture_alone() {
        let mut cache = Atlases::new(8);
        let (live, _, _) = cache.admit(0, 3, 5).unwrap();
        for bad in [live, 2, 3, 1 << 63, u64::MAX] {
            assert!(!cache.request(bad, 4));
            assert_eq!(cache.admit(bad, 4, 8), None);
        }
        assert_eq!((cache.used, cache.made), (5, 1));
    }

    #[test]
    fn glyph_boundaries_follow_swift_even_when_adjacent_clusters_could_join() {
        let parts = glyphs("🇫🇷e\u{301} ", &[4, 4, 3, 1]).unwrap();
        assert_eq!(parts.iter().map(AsRef::as_ref).collect::<Vec<&str>>(), ["🇫", "🇷", "e\u{301}", " "]);
        assert!(glyphs("🇫", &[1, 3]).is_none());
        assert!(glyphs("ab", &[1]).is_none());
        assert!(glyphs("a", &[0, 1]).is_none());
    }
}
