use super::{LottieImage, Media, Pixmap, STORE};
use safer_ffi::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DERIVED_TICKET: AtomicU64 = AtomicU64::new(1);

fn copy_premultiplied(pixels: &Pixmap, out: &mut [u8]) -> bool {
    if out.is_empty() || out.len() != crate::budget::pixmap_bytes(pixels.width, pixels.height) {
        return false;
    }
    let bytes = pixels.bytes();
    if bytes.len() != out.len() {
        return false;
    }
    out.copy_from_slice(bytes);
    true
}

fn copy_enlarged(pixels: &Pixmap, (width, height): (u32, u32), out: &mut [u8]) -> bool {
    if out.is_empty() || out.len() != crate::budget::pixmap_bytes(width, height) {
        return false;
    }
    let small = pixels.bytes().as_chunks::<4>().0;
    let nearest = |at: usize, from: u32, to: u32| at * from as usize / to as usize;
    for (y, row) in out.as_chunks_mut::<4>().0.chunks_exact_mut(width as usize).enumerate() {
        let line = &small[nearest(y, pixels.height, height) * pixels.width as usize..];
        for (x, pixel) in row.iter_mut().enumerate() {
            *pixel = line[nearest(x, pixels.width, width)];
        }
    }
    true
}

#[ffi_export]
pub fn loom_image_read(id: u32, mut bgra: c_slice::Mut<'_, u8>) -> bool {
    STORE.with_borrow_mut(|s| {
        let index = id.wrapping_sub(1);
        let Some(media) = s.items.get_mut(index as usize) else { return false };
        media.extent.whole = true;
        if media.is_smaller() {
            media.read_larger(s.generation, index, u32::MAX);
            return media.wanted.is_none() && media.pixels.as_ref().is_some_and(|pixels| copy_enlarged(pixels, media.size, &mut bgra));
        }
        if let Some(pixels) = &media.pixels
            && !media.is_coarse()
        {
            return copy_premultiplied(pixels, &mut bgra);
        }
        media.ask(u32::MAX);
        media.expects = [f32::INFINITY; 2];
        let tick = media.tick;
        if media.handle != 0 && media.wanted.is_none() && !media.failed {
            s.ask(index, tick);
        }
        false
    })
}

pub(crate) fn image_rgba(id: u32) -> Option<(usize, usize, Vec<u8>)> {
    STORE.with_borrow(|s| {
        let media = s.items.get(id.wrapping_sub(1) as usize)?;
        let pixels = media.pixels.as_ref()?;
        let (w, h) = (pixels.width as usize, pixels.height as usize);
        let bytes = pixels.bytes();
        if w == 0 || h == 0 || bytes.len() != w.checked_mul(h)?.checked_mul(4)? {
            return None;
        }
        let mut rgba = Vec::with_capacity(bytes.len());
        for pixel in bytes.as_chunks::<4>().0 {
            rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
        Some((w, h, rgba))
    })
}

#[ffi_export]
pub fn loom_image_visible(id: u32) -> bool {
    STORE.with_borrow(|s| {
        let pixels = s.items.get(id.wrapping_sub(1) as usize).and_then(|media| media.pixels.as_ref());
        pixels.is_some_and(|pixels| pixels.bytes().as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0))
    })
}

fn image_from_bgra(bgra: &[u8], width: u32) -> Option<Media> {
    let height = super::super::image_cache::bgra_height(width, bgra, usize::MAX)?;
    let pixels = Pixmap::from_bgra(width, height, bgra.to_vec())?;
    Some(Media { size: (width, height), pixels: Some(pixels), ..Media::default() })
}

#[ffi_export]
pub fn loom_image_from(bgra: c_slice::Ref<'_, u8>, width: u32) -> u32 {
    let Some(media) = image_from_bgra(&bgra, width) else { return 0 };
    STORE.with_borrow_mut(|s| {
        s.items.push(media);
        s.items.len() as u32
    })
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DerivedImage {
    pub id: u32,
    pub ticket: u64,
}

impl DerivedImage {
    fn live_index(self, items: &[Media]) -> Option<u32> {
        let index = self.id.checked_sub(1)?;
        let media = items.get(index as usize)?;
        (self.ticket != 0 && media.derived_ticket == self.ticket).then_some(index)
    }
}

#[ffi_export]
pub fn loom_image_derive(bgra: c_slice::Ref<'_, u8>, width: u32) -> DerivedImage {
    let Some(mut media) = image_from_bgra(&bgra, width) else {
        return DerivedImage::default();
    };
    let Ok(ticket) = NEXT_DERIVED_TICKET.try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
        next.checked_add(1)
    }) else {
        return DerivedImage::default();
    };
    media.derived_ticket = ticket;
    let index = STORE.with_borrow_mut(|s| s.place(media));
    DerivedImage {
        id: index + 1,
        ticket,
    }
}

/// A copy that stays when the app gives the picture other pixels or closes it.
pub(crate) fn copied(id: u32) -> Option<DerivedImage> {
    let (width, bgra) = STORE.with_borrow(|s| {
        let pixels = s.items.get(id.wrapping_sub(1) as usize)?.pixels.as_ref()?;
        Some((pixels.width, pixels.bytes().to_vec()))
    })?;
    Some(loom_image_derive(bgra.as_slice().into(), width)).filter(|image| image.ticket != 0)
}

#[ffi_export]
pub fn loom_image_derived_exists(image: DerivedImage) -> bool {
    STORE.with_borrow(|s| image.live_index(&s.items).is_some())
}

#[ffi_export]
pub fn loom_image_close_derived(image: DerivedImage) {
    let _ = STORE.try_with(|s| {
        let mut s = s.borrow_mut();
        if let Some(index) = image.live_index(&s.items) {
            s.release(index);
        }
    });
}

#[ffi_export]
pub fn loom_image_lottie_sample(image: LottieImage, bgra: c_slice::Ref<'_, u8>, width: u32) -> u32 {
    if image.ticket == 0 { return 0; }
    STORE.with_borrow_mut(|s| {
        let index = image.id.wrapping_sub(1);
        if !s.items.get(index as usize).is_some_and(|media| media.ticket == image.ticket) { return 0; }
        let Some(mut media) = image_from_bgra(&bgra, width) else { return 0 };
        media.ticket = image.ticket;
        let sample = s.place(media);
        s.samples.entry(index).or_default().push(sample);
        sample + 1
    })
}

#[cfg(test)]
mod tests {
    use super::super::{
        count, cpu_bytes, hosted, loom_image_close_lottie, loom_image_height, loom_image_keep,
        loom_image_lottie_exists, loom_image_paint, loom_image_state, loom_image_width, open_path,
        reset,
        tests::{exclusive, wait_until},
    };
    use super::*;
    use crate::desktop::stage;

    const PIXELS: [u8; 16] = [50, 100, 200, 255, 20, 40, 80, 128, 0, 0, 0, 0, 1, 2, 3, 255];

    fn read(id: u32, len: usize) -> Option<Vec<u8>> {
        let mut out = vec![0; len];
        loom_image_read(id, out.as_mut_slice().into()).then_some(out)
    }

    #[test]
    fn a_picture_from_pixels_is_read_back_before_and_after_it_is_painted() {
        let _guard = exclusive();
        reset();
        let id = loom_image_from((&PIXELS[..]).into(), 2);
        assert_eq!((loom_image_state(id), loom_image_width(id), loom_image_height(id)), (1, 2, 2));
        assert_eq!(read(id, 16).unwrap(), PIXELS);
        assert!(loom_image_paint(id, 3., 0., 0., 2., 2., 0., 0., 2., 2., 0., 0., 0., 0., 0, 1., 1.));
        assert_eq!(read(id, 16).unwrap(), PIXELS);
        reset();
        stage::reset();
    }

    #[test]
    fn a_picture_is_visible_once_one_of_its_pixels_is_not_transparent() {
        use super::super::hosted::{loom_image_create, loom_image_push};
        let _guard = exclusive();
        reset();
        let id = loom_image_create();
        assert!(!loom_image_visible(id) && !loom_image_visible(0) && !loom_image_visible(id + 1));
        let mut rgba = [0; 64];
        assert!(loom_image_push(id, 4, 4, Some((&rgba[..]).into())));
        assert!(!loom_image_visible(id));
        rgba[43] = 1;
        assert!(loom_image_push(id, 4, 4, Some((&rgba[..]).into())));
        assert!(loom_image_visible(id));
        reset();
    }

    #[test]
    fn wrong_sizes_and_unknown_pictures_are_refused() {
        let _guard = exclusive();
        reset();
        assert_eq!([loom_image_from((&PIXELS[..]).into(), 0), loom_image_from((&PIXELS[..]).into(), 3), loom_image_from((&PIXELS[..0]).into(), 2)], [0; 3]);
        let id = loom_image_from((&PIXELS[..]).into(), 4);
        assert!(read(id, 12).is_none() && read(id, 0).is_none() && read(id + 1, 16).is_none() && read(0, 16).is_none());
        reset();
    }

    #[test]
    fn reading_a_file_decodes_it_first() {
        let _guard = exclusive();
        reset();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/fixtures/sample.png");
        let id = open_path(&path.to_string_lossy());
        assert!(read(id, 16).is_none());
        wait_until(|| loom_image_state(id) == 1);
        let len = loom_image_width(id) as usize * loom_image_height(id) as usize * 4;
        wait_until(|| read(id, len).is_some());
        reset();
    }

    #[test]
    fn closed_derived_pictures_reuse_slots_without_retaining_pixels() {
        let _guard = exclusive();
        reset();
        let invalid = loom_image_derive(PIXELS.as_slice().into(), 3);
        assert_eq!((invalid.id, invalid.ticket, count()), (0, 0, 0));
        for _ in 0..64 {
            let image = loom_image_derive(PIXELS.as_slice().into(), 2);
            assert!(loom_image_derived_exists(image));
            assert_eq!(
                read(image.id, PIXELS.len()).as_deref(),
                Some(PIXELS.as_slice())
            );
            assert_eq!((count(), cpu_bytes()), (1, PIXELS.len()));
            loom_image_close_derived(image);
            loom_image_close_derived(image);
            assert!(!loom_image_derived_exists(image));
            assert_eq!((count(), cpu_bytes()), (1, 0));
            STORE.with_borrow(|s| assert_eq!(s.vacant, [0]));
        }
        reset();
    }

    #[test]
    fn stale_derived_tickets_cannot_close_reused_ids() {
        let _guard = exclusive();
        reset();
        let before_close = loom_image_derive(PIXELS.as_slice().into(), 2);
        let stamp = loom_image_keep(before_close.id, 0);
        assert_ne!(stamp, 0);
        loom_image_close_derived(before_close);
        assert_ne!(loom_image_keep(before_close.id, 0), stamp);
        let before_reset = loom_image_derive(PIXELS.as_slice().into(), 2);
        assert_eq!(before_close.id, before_reset.id);
        assert_ne!(loom_image_keep(before_reset.id, 0), stamp);
        assert!(!loom_image_derived_exists(before_close));
        loom_image_close_derived(before_close);
        assert!(loom_image_derived_exists(before_reset));

        reset();
        let current = loom_image_derive(PIXELS.as_slice().into(), 2);
        assert_eq!(before_reset.id, current.id);
        assert!(!loom_image_derived_exists(before_reset));
        loom_image_close_derived(before_reset);
        assert!(loom_image_derived_exists(current));
        reset();
    }

    #[test]
    fn derived_tickets_cannot_close_images_of_other_owners() {
        let _guard = exclusive();
        reset();
        let closed = hosted::loom_image_create();
        hosted::loom_image_close(closed);
        let derived = loom_image_derive(PIXELS.as_slice().into(), 2);
        assert_eq!(closed, derived.id);
        hosted::loom_image_close(closed);
        assert!(loom_image_derived_exists(derived));
        super::super::symbol::loom_image_symbol_close(closed);
        assert!(loom_image_derived_exists(derived));
        let wrong_lottie = LottieImage {
            id: derived.id,
            ticket: derived.ticket,
        };
        assert!(!loom_image_lottie_exists(wrong_lottie));
        loom_image_close_lottie(wrong_lottie);
        assert!(loom_image_derived_exists(derived));

        let still = loom_image_from(PIXELS.as_slice().into(), 2);
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/fixtures/sample.png");
        let file = open_path(&path.to_string_lossy());
        let host = hosted::loom_image_create();
        let ticket = derived.ticket;
        let id = STORE.with_borrow_mut(|s| {
            s.place(Media {
                ticket,
                ..Media::default()
            }) + 1
        });
        let lottie = LottieImage { id, ticket };
        let sample = loom_image_lottie_sample(lottie, PIXELS.as_slice().into(), 2);
        for id in [still, file, host, lottie.id, sample] {
            let wrong_derived = DerivedImage { id, ticket };
            assert!(!loom_image_derived_exists(wrong_derived));
            loom_image_close_derived(wrong_derived);
        }
        assert_eq!([still, host, sample].map(|id| loom_image_state(id)), [1; 3]);
        super::super::symbol::loom_image_symbol_close(sample);
        assert_eq!(loom_image_state(sample), 1);
        assert!(loom_image_lottie_exists(lottie));
        wait_until(|| loom_image_state(file) == 1);
        reset();
    }

    #[test]
    fn closing_lottie_does_not_release_a_derived_picture_in_a_former_sample_slot() {
        let _guard = exclusive();
        reset();
        let ticket = 1;
        let id = STORE.with_borrow_mut(|s| {
            s.place(Media {
                ticket,
                ..Media::default()
            }) + 1
        });
        let lottie = LottieImage { id, ticket };
        let sample = loom_image_lottie_sample(lottie, PIXELS.as_slice().into(), 2);
        assert_ne!(sample, 0);
        loom_image_close_lottie(LottieImage { id: sample, ticket });
        let derived = loom_image_derive(PIXELS.as_slice().into(), 2);
        assert_eq!(sample, derived.id);
        loom_image_close_lottie(lottie);
        assert!(loom_image_derived_exists(derived));
        reset();
    }

    #[test]
    fn derived_tickets_do_not_cross_thread_local_stores() {
        let _guard = exclusive();
        reset();
        let original = loom_image_derive(PIXELS.as_slice().into(), 2);
        std::thread::spawn(move || {
            let other = loom_image_derive(PIXELS.as_slice().into(), 2);
            assert_eq!(original.id, other.id);
            assert!(!loom_image_derived_exists(original));
            loom_image_close_derived(original);
            assert!(loom_image_derived_exists(other));
        })
        .join()
        .unwrap();
        assert!(loom_image_derived_exists(original));
        reset();
    }
}
