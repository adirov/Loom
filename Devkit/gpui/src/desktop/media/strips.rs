use super::{Draw, Media, Pixmap, STORE, hosted, stage};
use gpui::{Bounds, Corners, Pixels, RenderImage, point, px, size};
use std::sync::Arc;

const ROWS: usize = 64;

pub fn push(id: u32, width: u32, height: u32, rgba: &[u8]) -> bool {
    let is_hosted = |media: &&mut Media| media.handle == hosted::HANDLE;
    let index = id.wrapping_sub(1) as usize;
    let known = STORE.with_borrow_mut(|s| {
        let media = s.items.get_mut(index).filter(is_hosted).filter(|media| media.size == (width, height));
        media.map(|media| std::mem::take(&mut media.strips)).unwrap_or_default()
    });
    let is_shown = hosted::loom_image_push(id, width, height, Some(rgba.into()));
    STORE.with_borrow_mut(|s| {
        let media = s.items.get_mut(index).filter(is_hosted).filter(|_| is_shown);
        let strips = media.map(|media| {
            media.strips = media.pixels.as_ref().and_then(|pixels| cut(pixels, &known)).unwrap_or_default();
            media.strips.as_slice()
        });
        let is_dropped = |old: &Arc<RenderImage>| !strips.is_some_and(|strips| strips.iter().any(|strip| Arc::ptr_eq(strip, old)));
        s.retired.extend(known.into_iter().filter(is_dropped));
    });
    is_shown
}

fn cut(pixels: &Pixmap, known: &[Arc<RenderImage>]) -> Option<Vec<Arc<RenderImage>>> {
    let row = pixels.width as usize * 4;
    let strips = pixels.bytes().chunks(row * ROWS).enumerate().map(|(index, bytes)| {
        let same = known.get(index).filter(|old| old.as_bytes(0) == Some(bytes));
        let fresh = || Pixmap::from_bgra(pixels.width, (bytes.len() / row) as u32, bytes.to_vec()).map(|strip| strip.image);
        same.cloned().or_else(fresh)
    });
    strips.collect()
}

pub(super) fn place(id: u32, tint: u32, whole: &Draw) -> Option<Vec<Draw>> {
    let scale = stage::pixel_scale().filter(|_| tint == 0)?;
    if whole.radii != Corners::default() {
        return None;
    }
    let edge = |at: Pixels| stage::snapped(at, scale);
    let (start, end) = (whole.image.origin.map(edge), whole.image.bottom_right().map(edge));
    STORE.with_borrow(|s| {
        let media = s.items.get(id.wrapping_sub(1) as usize).filter(|media| !media.strips.is_empty())?;
        if (end.x - start.x, end.y - start.y) != (media.size.0 as f32, media.size.1 as f32) {
            return None;
        }
        let strips = media.strips.iter().enumerate().map(|(index, data)| {
            let top = start.y + (index * ROWS) as f32;
            let rows = (end.y - top).min(ROWS as f32);
            let image = Bounds::new(point(start.x, top), size(end.x - start.x, rows)).map(|side| px(side / scale));
            Draw { bounds: whole.bounds, image, radii: whole.radii, opacity: whole.opacity, data: Arc::clone(data) }
        });
        Some(strips.collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::media::{reset, tests::exclusive};

    fn strips(id: u32) -> Vec<Arc<RenderImage>> {
        STORE.with_borrow(|s| s.items[id as usize - 1].strips.clone())
    }

    #[test]
    fn a_strip_with_equal_pixels_stays_and_the_others_are_dropped() {
        let _guard = exclusive();
        reset();
        let id = hosted::loom_image_create();
        let mut rgba = vec![255; 10 * 150 * 4];
        assert!(push(id, 10, 150, &rgba));
        let first = strips(id);
        assert_eq!(first.iter().map(|strip| strip.size(0).height.0).collect::<Vec<_>>(), [64, 64, 22]);
        rgba[10 * 70 * 4] = 9;
        assert!(push(id, 10, 150, &rgba));
        let second = strips(id);
        let kept = first.iter().zip(&second).map(|(old, new)| Arc::ptr_eq(old, new));
        assert_eq!(kept.collect::<Vec<_>>(), [true, false, true]);
        STORE.with_borrow(|s| assert_eq!(s.retired.iter().filter(|old| first.iter().any(|strip| Arc::ptr_eq(strip, old))).count(), 1));
        assert!(!push(id, 10, 149, &rgba));
        assert!(push(id, 10, 100, &rgba[..10 * 100 * 4]));
        assert!(strips(id).iter().all(|strip| !second.iter().any(|old| Arc::ptr_eq(strip, old))));
        assert!(hosted::loom_image_push(id, 10, 100, Some(rgba[..10 * 100 * 4].into())));
        assert!(strips(id).is_empty());
        reset();
    }
}
