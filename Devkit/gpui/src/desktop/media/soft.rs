use super::super::{
    blur::{self, blur},
    image_cache::sweep_vec,
    panes::Showing,
    stage::{self, corners, rect},
};
use super::{Decoded, Draw, Job, Media, Pixmap, STORE, frame, playback_tick, prepare, submit, unit_opacity};
use gpui::RenderImage;
use safer_ffi::prelude::*;
use std::sync::Arc;

pub(super) struct Soft {
    shape: blur::Shape,
    tick: i64,
    pixels: Pixmap,
    images: Vec<SoftImage>,
}

struct SoftImage {
    tint: u32,
    image: Arc<RenderImage>,
    used: Showing,
}

impl Soft {
    pub(super) fn into_images(self) -> impl Iterator<Item = Arc<RenderImage>> {
        self.images.into_iter().map(|known| known.image)
    }

    #[cfg(test)]
    pub(super) fn ids(&self) -> impl Iterator<Item = gpui::ImageId> {
        self.images.iter().map(|known| known.image.id)
    }
}

impl Media {
    fn awaits_reduced(&mut self, generation: u64, id: u32) -> bool {
        let Some(pixels) = self.pixels.as_ref().filter(|p| self.reduced.is_none() && p.width.max(p.height) > blur::SOURCE_SIDE) else { return false };
        if !self.reducing {
            self.reducing = true;
            submit(Job::reduce(
                self.request(generation, id),
                &pixels.image,
                (pixels.width, pixels.height),
            ));
        }
        true
    }

    fn soften(&mut self, shape: blur::Shape, tint: u32) -> Option<Arc<RenderImage>> {
        let index = match self.soft.iter().position(|soft| soft.shape == shape && soft.tick == self.tick) {
            Some(index) => index,
            None => {
                let pixels = self.reduced.as_ref().or(self.pixels.as_ref())?;
                let made = blur(pixels.bytes().as_chunks::<4>().0, (pixels.width, pixels.height), true, shape)?;
                let pixels = Pixmap::from_bgra(made.width, made.height, made.pixels)?;
                self.soft.push(Soft { shape, tick: self.tick, pixels, images: Vec::new() });
                self.soft.len() - 1
            }
        };
        let soft = &mut self.soft[index];
        if let Some(known) = soft.images.iter_mut().find(|known| known.tint == tint) {
            known.used.show();
            return Some(known.image.clone());
        }
        let image = prepare(&soft.pixels, tint)?;
        let mut used = Showing::default();
        used.show();
        soft.images.push(SoftImage { tint, image: image.clone(), used });
        Some(image)
    }

    pub(super) fn retire_soft(&mut self, retired: &mut Vec<Arc<RenderImage>>) {
        self.soft.retain_mut(|soft| {
            sweep_vec(&mut soft.images, |known| known.used.sweep(), |known| retired.push(known.image));
            !soft.images.is_empty()
        });
    }
}

pub(super) fn decoded(media: u64, seconds: f64, edge: u32, softens: bool) -> Option<Decoded> {
    let pixels = frame(media, seconds, edge)?;
    let size = (pixels.width, pixels.height);
    let reduced = if softens && size.0.max(size.1) > blur::SOURCE_SIDE { reduced(&pixels.image, size) } else { None };
    Some(Decoded { pixels, reduced })
}

pub(super) fn reduced(image: &RenderImage, size: (u32, u32)) -> Option<Pixmap> {
    let (width, height, small) = blur::reduce(image.as_bytes(0)?.as_chunks::<4>().0, size, true);
    Pixmap::from_bgra(width, height, small)
}

#[ffi_export]
pub fn loom_image_blur(
    id: u32,
    time: f64,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    ix: f32,
    iy: f32,
    iw: f32,
    ih: f32,
    vx: f32,
    vy: f32,
    vw: f32,
    vh: f32,
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    sigma: f32,
    tint: u32,
    opacity: f32,
) -> bool {
    let Some(shape) = blur::Shape::new([w, h], [ix - x, iy - y, iw, ih], sigma) else { return false };
    let tint = if tint & 0xff == 0 { 0 } else { tint };
    let soft = STORE.with_borrow_mut(|s| {
        let index = id.wrapping_sub(1);
        let media = s.items.get_mut(index as usize)?;
        if media.handle == 0 && media.pixels.is_none() {
            media.expects = [f32::INFINITY; 2];
            return None;
        }
        media.softens = true;
        let tick = playback_tick(time, media.duration);
        if media.needs(tick) {
            s.ask(index, tick);
        }
        let media = &mut s.items[index as usize];
        media.ask(u32::MAX);
        if media.pixels.as_ref().is_some_and(|pixels| pixels.width.max(pixels.height) < blur::SOURCE_SIDE) {
            media.read_larger(s.generation, index, u32::MAX);
        }
        if media.awaits_reduced(s.generation, index) { None } else { media.soften(shape, tint) }
    });
    let Some(data) = soft else { return false };
    let reach = blur::REACH * sigma;
    let image = rect(x - reach, y - reach, w + 2. * reach, h + 2. * reach);
    stage::image(Draw { bounds: rect(vx, vy, vw, vh), image, radii: corners(a, b, c, d), opacity: unit_opacity(opacity), data });
    true
}

#[cfg(test)]
mod tests {
    use super::super::{loom_image_paint, open_path, reset, tests::{exclusive, wait_until}};
    use super::*;
    use loom_media::{loom_media_close, loom_media_open_path};

    fn soften_one(pixels: Vec<u8>) -> Vec<u8> {
        let mut media = Media { pixels: Pixmap::from_rgba(1, 1, pixels), ..Media::default() };
        let shape = blur::Shape::new([100., 100.], [0., 0., 100., 100.], 10.).unwrap();
        let image = media.soften(shape, 0).unwrap();
        let middle = image.as_bytes(0).unwrap().len() / 8 + image.size(0).width.0 as usize / 2;
        image.as_bytes(0).unwrap().as_chunks::<4>().0[middle].to_vec()
    }

    #[test]
    fn blurring_bgra_before_paint_matches_rgba() {
        let softened = |pixels| {
            let mut media = Media { pixels, ..Media::default() };
            let shape = blur::Shape::new([64., 32.], [0., 0., 64., 32.], 5.).unwrap();
            media.soften(shape, 0).unwrap()
        };
        let actual = softened(Pixmap::from_bgra(2, 1, vec![11, 42, 77, 123, 4, 5, 6, 255]));
        let expected = softened(Pixmap::from_rgba(2, 1, vec![77, 42, 11, 123, 6, 5, 4, 255]));
        assert_eq!(actual.as_bytes(0), expected.as_bytes(0));
    }

    #[test]
    fn a_blur_keeps_channels_and_alpha() {
        assert_eq!(soften_one(vec![200, 100, 50, 255]), [50, 100, 200, 255]);
        let faded = soften_one(vec![100, 50, 25, 128]);
        for (found, expected) in faded.iter().zip([25_u8, 50, 100, 128]) {
            assert!(found.abs_diff(expected) <= 2, "{faded:?}");
        }
    }

    #[test]
    fn blurred_copies_are_reused_and_dropped_when_unused() {
        let mut media = Media { pixels: Pixmap::from_rgba(1, 1, vec![200, 100, 50, 255]), ..Media::default() };
        let shape = |sigma| blur::Shape::new([100., 100.], [0., 0., 100., 100.], sigma).unwrap();
        let mut retired = Vec::new();
        let (large, small) = (media.soften(shape(10.), 0).unwrap(), media.soften(shape(5.), 0).unwrap());
        media.retire_soft(&mut retired);
        assert!(retired.is_empty());
        assert!(Arc::ptr_eq(&large, &media.soften(shape(10.), 0).unwrap()));
        assert!(Arc::ptr_eq(&small, &media.soften(shape(5.), 0).unwrap()));
        let tinted = media.soften(shape(5.), 0x3390ecff).unwrap();
        assert!(!Arc::ptr_eq(&small, &tinted));
        assert_eq!(media.soft.len(), 2);
        media.retire_soft(&mut retired);
        assert!(Arc::ptr_eq(&tinted, &media.soften(shape(5.), 0x3390ecff).unwrap()));
        media.retire_soft(&mut retired);
        assert_eq!((media.soft.len(), retired.len()), (1, 2));
        media.tick = 1;
        assert!(!Arc::ptr_eq(&tinted, &media.soften(shape(5.), 0x3390ecff).unwrap()));
        media.retire_soft(&mut retired);
        media.retire_soft(&mut retired);
        assert!(media.soft.is_empty() && retired.len() == 4);
    }

    #[test]
    #[cfg(feature = "capture")]
    fn a_large_picture_is_blurred_from_a_copy_the_worker_reduces() {
        let _guard = exclusive();
        reset();
        let bytes: Vec<u8> = (0..700 * 40).flat_map(|i| if i % 700 < 350 { [200, 100, 50, 255] } else { [0, 0, 80, 255] }).collect();
        let path = std::env::temp_dir().join(format!("loom-blur-{}.png", std::process::id()));
        image::save_buffer(&path, &bytes, 700, 40, image::ColorType::Rgba8).unwrap();
        let handle = loom_media_open_path(path.to_string_lossy().as_bytes().into());
        let small = decoded(handle, 0., u32::MAX, true).unwrap().reduced.unwrap();
        loom_media_close(handle);
        assert_eq!((small.width, small.height), (512, 29));
        let pixels = small.bytes();
        assert_eq!((&pixels[..4], &pixels[511 * 4..512 * 4]), (&[50, 100, 200, 255][..], &[80, 0, 0, 255][..]));

        let id = open_path(&path.to_string_lossy());
        let sharp = || loom_image_paint(id, 0., 0., 0., 70., 4., 0., 0., 70., 4., 0., 0., 0., 0., 0, 1., 1.);
        let soft = || loom_image_blur(id, 0., 0., 0., 70., 4., 0., 0., 70., 4., 0., 0., 70., 4., 0., 0., 0., 0., 4., 0, 1.);
        wait_until(sharp);
        let tick = STORE.with_borrow(|s| s.items[0].tick);
        assert!(!soft() && sharp());
        STORE.with_borrow(|s| assert!(s.items[0].reducing && s.items[0].wanted.is_none() && s.items[0].soft.is_empty()));
        wait_until(soft);
        STORE.with_borrow(|s| {
            let media = &s.items[0];
            assert_eq!((media.soft.len(), media.tick, media.reducing), (1, tick, false));
            assert_eq!(media.reduced.as_ref().unwrap().bytes(), pixels);
        });
        reset();
        stage::reset();
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn retire_soft_preserves_order_and_capacity_without_reallocating() {
        let mut media = Media { pixels: Pixmap::from_rgba(1, 1, vec![200, 100, 50, 255]), ..Media::default() };
        let shape = blur::Shape::new([100., 100.], [0., 0., 100., 100.], 10.).unwrap();
        let mut retired = Vec::new();
        let a = media.soften(shape, 0x3390ecff).unwrap();
        let b = media.soften(shape, 0xff0000ff).unwrap();
        let c = media.soften(shape, 0x00ff00ff).unwrap();
        let d = media.soften(shape, 0).unwrap();
        let (ptr, cap) = (media.soft[0].images.as_ptr(), media.soft[0].images.capacity());
        media.soft[0].images[1].used = Showing::default();
        media.retire_soft(&mut retired);
        assert_eq!(media.soft[0].images.as_ptr(), ptr);
        assert_eq!(media.soft[0].images.capacity(), cap);
        assert_eq!(retired.len(), 1);
        assert!(Arc::ptr_eq(&retired[0], &b));
        let kept: Vec<_> = media.soft[0].images.iter().map(|known| known.image.clone()).collect();
        assert_eq!(kept.len(), 3);
        assert!(Arc::ptr_eq(&kept[0], &a));
        assert!(Arc::ptr_eq(&kept[1], &c));
        assert!(Arc::ptr_eq(&kept[2], &d));
        for _ in 0..8 {
            for known in &mut media.soft[0].images {
                known.used.show();
            }
            media.retire_soft(&mut retired);
            assert_eq!(media.soft[0].images.as_ptr(), ptr);
            assert_eq!(media.soft[0].images.capacity(), cap);
            assert_eq!(retired.len(), 1);
        }
    }

    #[test]
    fn closing_a_derived_picture_retires_its_used_blur() {
        use super::super::still::{loom_image_close_derived, loom_image_derive};

        let _guard = exclusive();
        reset();
        let pixels = [50, 100, 200, 255];
        let image = loom_image_derive(pixels.as_slice().into(), 1);
        assert!(loom_image_blur(
            image.id, 0., 0., 0., 64., 32., 0., 0., 64., 32., 0., 0., 64., 32., 0., 0., 0., 0., 5.,
            0, 1.,
        ));
        let blurred = STORE.with_borrow(|s| {
            let cached = &s.items[(image.id - 1) as usize].soft[0].images[0];
            assert!(cached.used.is_here());
            Arc::clone(&cached.image)
        });
        loom_image_close_derived(image);
        STORE.with_borrow(|s| {
            assert_eq!(s.retired.len(), 1);
            assert!(Arc::ptr_eq(&s.retired[0], &blurred));
        });
        reset();
        stage::reset();
    }

    #[test]
    fn image_blur_sanitizes_non_finite_and_out_of_range_opacity() {
        use super::super::{still::{loom_image_close_derived, loom_image_derive}, tests::assert_unit_opacity_scene};

        let _guard = exclusive();
        reset();
        stage::reset();
        let pixels = [50, 100, 200, 255];
        let image = loom_image_derive(pixels.as_slice().into(), 1);
        assert_unit_opacity_scene(|opacity| {
            loom_image_blur(image.id, 0., 0., 0., 64., 32., 0., 0., 64., 32., 0., 0., 64., 32., 0., 0., 0., 0., 5., 0, opacity)
        });
        loom_image_close_derived(image);
        reset();
        stage::reset();
    }
}
