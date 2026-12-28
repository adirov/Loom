use super::super::{
    blend::{Blend, Pattern},
    panes::Showing,
    stage::{self, corners, rect},
    turn::next_id,
};
use super::{Media, Pixmap, STORE, swap_red_blue};
use gpui::{EffectContents, EffectFormat, EffectImage, EffectTexture};
use safer_ffi::prelude::*;
use std::rc::Rc;

const MAX_SIDE: u32 = 8192;
const MAX_COLUMNS: u32 = 256;

pub(super) struct Texture {
    tick: i64,
    id: u64,
    image: Rc<EffectImage>,
    painted: Showing,
}

fn upload(pixels: &Pixmap) -> Option<Rc<EffectImage>> {
    if pixels.width.max(pixels.height) > MAX_SIDE {
        return None;
    }
    let bytes = swap_red_blue(pixels.bytes());
    let texture = EffectTexture { size: [pixels.width, pixels.height], format: EffectFormat::Rgba8Unorm, mip_levels: 1 };
    Some(Rc::new(EffectImage { texture, contents: EffectContents::Pixels(bytes) }))
}

impl Media {
    fn texture(&mut self) -> Option<Rc<EffectImage>> {
        let tick = self.tick;
        if self.texture.as_ref().is_none_or(|texture| texture.tick != tick) {
            let image = upload(self.pixels.as_ref()?)?;
            self.texture = Some(Texture { tick, id: next_id(), image, painted: Showing::default() });
        }
        let texture = self.texture.as_mut()?;
        texture.painted.show();
        Some(Rc::clone(&texture.image))
    }

    pub(super) fn retire_texture(&mut self) {
        if self.texture.as_mut().is_some_and(|texture| !texture.painted.sweep()) {
            self.texture = None;
        }
    }
}

#[cfg(test)]
pub fn texture_id(id: u32) -> Option<u64> {
    STORE.with_borrow(|s| s.items[id as usize - 1].texture.as_ref().map(|texture| texture.id))
}

#[ffi_export]
pub fn loom_pattern_paint(
    id: u32,
    mode: u32,
    linear: bool,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    tx: f32,
    ty: f32,
    tw: f32,
    th: f32,
    columns: u32,
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    opacity: f32,
) -> bool {
    let Some(blend) = Blend::new(mode, linear).filter(|_| tw > 0. && th > 0.) else { return false };
    let picture = STORE.with_borrow_mut(|s| {
        let index = id.wrapping_sub(1);
        let media = s.items.get_mut(index as usize)?;
        if media.handle == 0 && media.pixels.is_none() {
            media.expects = [f32::INFINITY; 2];
            return None;
        }
        media.extent.whole = true;
        let tick = media.tick;
        if media.needs(tick) {
            s.ask(index, tick);
        }
        let media = &mut s.items[index as usize];
        media.ask(u32::MAX);
        media.read_larger(s.generation, index, u32::MAX);
        media.painted.show();
        media.idle = 0;
        let picture = media.texture()?;
        Some((media.texture.as_ref()?.id, picture))
    });
    let Some((id, picture)) = picture else { return false };
    stage::pattern(Pattern {
        blend,
        bounds: rect(x, y, w, h),
        radii: corners(a, b, c, d),
        tile: rect(tx, ty, tw, th),
        columns: columns.clamp(1, MAX_COLUMNS),
        opacity: if opacity.is_finite() { opacity.clamp(0., 1.) } else { 0. },
        id,
        picture,
    })
}

#[cfg(test)]
mod tests {
    use super::super::{reset, still::loom_image_from, tests::exclusive};
    use super::*;

    fn bytes(image: &EffectImage) -> &[u8] {
        match &image.contents {
            EffectContents::Pixels(bytes) => bytes,
            _ => unreachable!(),
        }
    }

    #[test]
    fn a_bgra_picture_uploads_rgba_without_rounding_or_reordering_alpha() {
        let pixels = Pixmap::from_bgra(3, 1, vec![13, 30, 60, 137, 0, 0, 0, 0, 81, 72, 10, 255]).unwrap();
        assert_eq!(bytes(&upload(&pixels).unwrap()), [60, 30, 13, 137, 0, 0, 0, 0, 10, 72, 81, 255]);
    }

    #[test]
    fn a_texture_has_the_channels_of_the_decoded_pixels() {
        let _guard = exclusive();
        let source = vec![100, 50, 0, 128, 0, 0, 0, 0, 10, 20, 30, 255, 0, 0, 0, 255];
        let uploaded = upload(&Pixmap::from_rgba(2, 2, source.clone()).unwrap()).unwrap();
        assert_eq!(uploaded.texture.size, [2, 2]);
        assert_eq!(bytes(&uploaded), source);
    }

    #[test]
    fn a_texture_is_kept_while_it_is_painted_and_replaced_with_its_frame() {
        let _guard = exclusive();
        let mut media = Media { pixels: Pixmap::from_rgba(1, 1, vec![0, 0, 0, 255]), ..Media::default() };
        let first = media.texture().unwrap();
        media.retire_texture();
        assert!(Rc::ptr_eq(&first, &media.texture().unwrap()));
        media.tick = 3;
        assert!(!Rc::ptr_eq(&first, &media.texture().unwrap()));
        media.retire_texture();
        media.retire_texture();
        assert!(media.texture.is_none());
        assert!(Media::default().texture().is_none());
    }

    #[test]
    fn a_picture_made_from_pixels_is_painted_as_a_pattern() {
        let _guard = exclusive();
        reset();
        let id = loom_image_from((&[0u8, 0, 0, 255][..]).into(), 1);
        assert!(loom_pattern_paint(id, 1, false, 0., 0., 4., 4., 0., 0., 4., 4., 1, 0., 0., 0., 0., 1.));
        reset();
        stage::reset();
    }

    #[test]
    fn a_closed_picture_gives_back_its_texture_at_once() {
        let _guard = exclusive();
        let mut media = Media { pixels: Pixmap::from_rgba(1, 1, vec![0, 0, 0, 255]), ..Media::default() };
        assert!(media.texture().is_some());
        media.retire(&mut Vec::new());
        assert!(media.texture.is_none());
    }
}
