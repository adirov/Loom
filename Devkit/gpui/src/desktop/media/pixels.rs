use super::super::{
    image_cache::{FrameBuckets, bgra_height, mix_word, premultiplied},
    stage::{self, corners, rect},
};
use super::{Draw, enlarged::Enlarged, unit_opacity};
use gpui::{Bounds, Pixels, RenderImage, Window};
use safer_ffi::prelude::*;
use std::{cell::RefCell, sync::Arc};

const MAX_BYTES: usize = 1 << 22;

fn hash_key(width: u32, bgra: &[u8]) -> u64 {
    let pixels = bgra.as_chunks::<4>().0;
    let mut hash = (u64::from(width) << 32) | pixels.len() as u64;
    for pixel in [pixels[0], pixels[pixels.len() / 2], pixels[pixels.len() - 1]] {
        hash = mix_word(hash, u64::from(u32::from_le_bytes(pixel)));
    }
    hash
}

struct Held {
    width: u32,
    image: Arc<RenderImage>,
}

impl Held {
    fn matches(&self, width: u32, bgra: &[u8]) -> bool {
        self.width == width && self.image.as_bytes(0) == Some(bgra)
    }
}

#[derive(Default)]
pub struct Cache {
    buckets: FrameBuckets<Held>,
    enlarged: Enlarged,
}

impl Cache {
    fn clear(&mut self) {
        *self = Self::default();
    }

    fn sweep(&mut self) -> Vec<Arc<RenderImage>> {
        let mut retired = Vec::new();
        self.buckets.sweep(|entry| retired.push(entry.image));
        self.enlarged.sweep(&mut retired);
        retired
    }

    fn get_or_insert(&mut self, width: u32, height: u32, bgra: &[u8]) -> Option<Arc<RenderImage>> {
        let hash = hash_key(width, bgra);
        if let Some((entry, painted)) = self.buckets.find_mut(hash, |entry| entry.matches(width, bgra)) {
            *painted = true;
            return Some(Arc::clone(&entry.image));
        }
        let image = premultiplied(width, height, bgra.to_vec())?;
        self.buckets.insert(hash, Held { width, image: Arc::clone(&image) });
        Some(image)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.buckets.len()
    }
}

thread_local! {
    static HELD: RefCell<Cache> = RefCell::default();
}

pub fn reset() {
    HELD.with_borrow_mut(Cache::clear);
}

pub fn swap(kept: &mut Cache) {
    HELD.with_borrow_mut(|held| std::mem::swap(held, kept));
}

pub fn sweep() -> Vec<Arc<RenderImage>> {
    HELD.with_borrow_mut(Cache::sweep)
}

pub fn enlarged(draw: &Draw, window: &Window) -> Option<(Bounds<Pixels>, Arc<RenderImage>)> {
    HELD.with_borrow_mut(|held| held.enlarged.find(&draw.data, draw.bounds, draw.image, window))
}

pub fn ask_renderer(window: &Window) {
    HELD.with_borrow_mut(|held| held.enlarged.ask(window));
}

pub fn enlarges() -> bool {
    HELD.with_borrow(|held| held.enlarged.is_wanted())
}

#[cfg(test)]
pub fn with_enlarged<T>(read: impl FnOnce(&mut Enlarged) -> T) -> T {
    HELD.with_borrow_mut(|held| read(&mut held.enlarged))
}

fn image(width: u32, bgra: &[u8]) -> Option<Arc<RenderImage>> {
    let height = bgra_height(width, bgra, MAX_BYTES)?;
    HELD.with_borrow_mut(|held| held.get_or_insert(width, height, bgra))
}

#[ffi_export]
pub fn loom_pixels_paint(
    bgra: c_slice::Ref<'_, u8>,
    width: u32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    ix: f32,
    iy: f32,
    iw: f32,
    ih: f32,
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    opacity: f32,
) -> bool {
    let Some(data) = image(width, bgra.as_slice()) else { return false };
    stage::image(Draw { bounds: rect(x, y, w, h), image: rect(ix, iy, iw, ih), radii: corners(a, b, c, d), opacity: unit_opacity(opacity), data });
    true
}

#[cfg(test)]
mod tests {
    use super::{super::tests::exclusive, *};

    #[test]
    fn equal_pixels_share_one_image_until_a_frame_without_them() {
        let _guard = exclusive();
        reset();
        let bgra = [10, 20, 30, 255, 40, 50, 60, 255];
        let first = image(2, &bgra).unwrap();
        assert!(Arc::ptr_eq(&first, &image(2, &bgra).unwrap()));
        assert_eq!(first.as_bytes(0).unwrap(), &bgra);
        assert!(sweep().is_empty());
        assert!(Arc::ptr_eq(&first, &image(2, &bgra).unwrap()));
        assert!(sweep().is_empty());
        let retired = sweep();
        assert_eq!(retired.len(), 1);
        assert!(Arc::ptr_eq(&first, &retired[0]));
        assert_eq!(HELD.with_borrow(Cache::len), 0);
    }

    #[test]
    fn colors_stay_multiplied_by_their_opacity() {
        let _guard = exclusive();
        reset();
        let half = image(1, &[0, 0, 128, 128]).unwrap();
        assert!(half.is_premultiplied(0));
        assert_eq!(half.as_bytes(0).unwrap(), &[0, 0, 128, 128]);
        reset();
    }

    #[test]
    fn changing_pixels_every_frame_keeps_two_images_at_most() {
        let _guard = exclusive();
        reset();
        for step in 0..100 {
            sweep();
            image(1, &[step, 0, 0, 255]).unwrap();
            assert!(HELD.with_borrow(Cache::len) <= 2);
        }
        reset();
    }

    #[test]
    fn entries_in_one_bucket_are_told_apart_by_their_bytes() {
        let _guard = exclusive();
        reset();
        let first_bgra = [1, 2, 3, 255];
        let second_bgra = [4, 5, 6, 255];
        let first = image(1, &first_bgra).unwrap();
        assert!(Arc::ptr_eq(&first, &image(1, &first_bgra).unwrap()));

        HELD.with_borrow_mut(|cache| {
            let hash = hash_key(1, &first_bgra);
            let other_image = premultiplied(1, 1, second_bgra.to_vec()).unwrap();
            cache.buckets.insert_unpainted(hash, Held { width: 1, image: other_image });
            assert_eq!(cache.buckets.bucket_len(hash), 2);
            let retired = cache.sweep();
            assert_eq!(retired.len(), 1);
            assert_eq!(retired[0].as_bytes(0), Some(&second_bgra[..]));
            assert_eq!(cache.buckets.bucket_len(hash), 1);
            assert!(cache.buckets.first().unwrap().matches(1, &first_bgra));
        });
        reset();
    }

    #[test]
    fn a_size_that_does_not_match_the_bytes_is_refused() {
        let _guard = exclusive();
        reset();
        assert!(image(0, &[0; 4]).is_none());
        assert!(image(1, &[]).is_none());
        assert!(image(2, &[0; 12]).is_none());
        assert!(image(128, &vec![0; MAX_BYTES + 512]).is_none());
        assert_eq!(HELD.with_borrow(Cache::len), 0);
    }

    #[test]
    fn pixels_paint_sanitizes_non_finite_and_out_of_range_opacity() {
        use super::super::{stage, tests::assert_unit_opacity_scene};

        let _guard = exclusive();
        reset();
        stage::reset();
        let bgra = [10, 20, 30, 255];
        assert_unit_opacity_scene(|opacity| {
            loom_pixels_paint(bgra.as_slice().into(), 1, 0., 0., 16., 16., 0., 0., 16., 16., 0., 0., 0., 0., opacity)
        });
        reset();
        stage::reset();
    }
}
