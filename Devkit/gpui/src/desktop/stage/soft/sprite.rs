use super::{Group, Part, boundless, channels, emoji, overlay};
use crate::desktop::{
    stage::Stage,
    turn::{self, Placement},
};
use gpui::{EffectContents, EffectFormat, EffectImage, EffectTexture, RenderGlyphParams, px};
use std::{collections::HashMap, rc::Rc};
use tiny_skia::Pixmap;

const SIZES_PER_DOUBLING: f32 = 8.;
const MAX_FONT_SIDE: f32 = 160.;
const MAX_BYTES: usize = 4 << 20;
const IDLE_FRAMES: u32 = 30;

struct Sprite {
    id: u64,
    picture: Rc<EffectImage>,
    origin: [i32; 2],
    idle: u32,
}

#[derive(Default)]
pub(super) struct Sprites {
    kept: HashMap<RenderGlyphParams, Sprite>,
}

pub(super) struct Placed {
    pub id: u64,
    pub picture: Rc<EffectImage>,
    pub place: Placement,
    pub alpha: f32,
}

impl Sprites {
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.kept.len()
    }

    pub(super) fn sweep(&mut self) {
        self.kept.retain(|_, sprite| {
            sprite.idle += 1;
            sprite.idle <= IDLE_FRAMES
        });
    }

    fn bytes(&self) -> usize {
        self.kept.values().map(|sprite| sprite.picture.texture.size.iter().product::<u32>() as usize * 4).sum()
    }

    fn keep(&mut self, params: &RenderGlyphParams) -> Option<&Sprite> {
        if !self.kept.contains_key(params) {
            let (place, pixels) = emoji(params)?;
            let [width, height] = [place.size.width.0, place.size.height.0];
            if width <= 0 || height <= 0 {
                return None;
            }
            let mut map = Pixmap::new(width as u32 + 2, height as u32 + 2)?;
            overlay(&mut map, [1, 1], width, &pixels, 1., None, None);
            if self.bytes() + map.data().len() > MAX_BYTES {
                self.kept.retain(|_, sprite| sprite.idle == 0);
                if self.bytes() + map.data().len() > MAX_BYTES {
                    return None;
                }
            }
            let texture = EffectTexture { size: [map.width(), map.height()], format: EffectFormat::Rgba8Unorm, mip_levels: 1 };
            let picture = Rc::new(EffectImage { texture, contents: EffectContents::Pixels(map.take()) });
            self.kept.insert(params.clone(), Sprite { id: turn::next_id(), picture, origin: [place.origin.x.0, place.origin.y.0], idle: 0 });
        }
        let sprite = self.kept.get_mut(params)?;
        sprite.idle = 0;
        Some(sprite)
    }
}

pub(super) fn zooming_emoji(s: &mut Stage, group: &Group, turn: Placement) -> Option<Placed> {
    let [(clip, Part::Glyph { origin, params, color, zooms })] = &group.parts[..] else { return None };
    let device = s.scale;
    let side = f32::from(params.font_size) * device;
    if !params.is_emoji || !zooms || *clip != boundless() || !(side > 0. && side <= MAX_FONT_SIDE) {
        return None;
    }
    let step = ((side.log2() * SIZES_PER_DOUBLING).round() / SIZES_PER_DOUBLING).exp2();
    let drawn = RenderGlyphParams { font_size: px(step / device), scale_factor: device, ..params.clone() };
    let sprite = s.layers.sprites.keep(&drawn)?;
    let ratio = side / step;
    let [x, y] = [0, 1].map(|axis| origin[axis] + (sprite.origin[axis] - 1) as f32 * ratio / device);
    let place = turn.on_grid(x, y, device / ratio);
    Some(Placed { id: sprite.id, picture: Rc::clone(&sprite.picture), place, alpha: channels(*color)[3] })
}

#[cfg(all(test, feature = "capture"))]
mod tests {
    use super::super::super::{STAGE, Shape, begin, expect_single_frame, loom_quad, loom_text_paint, rect, reset};
    use super::super::{loom_turn_begin, loom_turn_depth, loom_turn_end};
    use super::*;
    use crate::desktop::{glass::set_window_effects, media::tests::exclusive, text, turn::Turned, window::load_fonts};
    use gpui::TestAppContext;
    use std::collections::BTreeSet;

    fn emoji_line() -> u32 {
        let platform = gpui_platform::current_text_system();
        text::install_platform(platform.clone());
        let mut cx = TestAppContext::builder().with_text_system(platform).build();
        cx.update(load_fonts);
        text::install(cx.add_empty_window().update(|window, _| window.text_system().clone()));
        text::loom_text_begin();
        text::loom_text_span(c"\u{1f525}".into(), c".SystemUIFont".into(), 14., 400., 0, 0x000000ff, 0., 0.);
        text::loom_text_line(0, u32::MAX, false, 0, 0);
        text::loom_text_end()
    }

    fn frame(id: u32, size: f32, degrees: f32) {
        frame_on(true, id, size, degrees);
    }

    fn frame_on(effects: bool, id: u32, size: f32, degrees: f32) {
        begin(rect(0., 0., 400., 400.), 1.);
        set_window_effects(effects);
        assert!(loom_turn_begin());
        loom_text_paint(id, 0, 100. * size, 100. * size, size, 1., false, 0);
        let (sin, cos) = degrees.to_radians().sin_cos();
        let [x, y] = [100. - (cos - sin) * 100. * size, 100. - (sin + cos) * 100. * size];
        assert!(loom_turn_end(cos, sin, -sin, cos, x, y, 1.));
    }

    fn turned() -> Vec<Rc<Turned>> {
        STAGE.with_borrow(|s| s.frame.items.iter().filter_map(|item| if let Shape::Turned(turned) = &item.shape { Some(Rc::clone(turned)) } else { None }).collect())
    }

    fn shown(id: u32, size: f32, degrees: f32) -> Rc<Turned> {
        frame(id, size, degrees);
        STAGE.with_borrow_mut(|s| s.layers.sweep(drop));
        turned().pop().unwrap()
    }

    fn kept() -> (usize, usize) {
        STAGE.with_borrow(|s| (s.layers.sprites.kept.len(), s.layers.sprites.bytes()))
    }

    fn wiggle() -> Vec<(f32, f32)> {
        let keys = [(1., 0.), (1.5, -14.), (0.9, 10.), (1., 0.)];
        (0..27).map(|step| {
            let at = (step as f32 + 0.5) / 9.;
            let (part, within) = (at as usize, at.fract());
            let mix = |from: f32, to: f32| from + (to - from) * within;
            (mix(keys[part].0, keys[part + 1].0), mix(keys[part].1, keys[part + 1].1))
        }).collect()
    }

    fn start() -> u32 {
        reset();
        text::reset();
        emoji_line()
    }

    fn finish() {
        reset();
        text::reset();
    }

    #[test]
    fn a_wiggle_rasterises_the_emoji_once_for_each_size_step() {
        let _guard = exclusive();
        let id = start();
        let play = || wiggle().into_iter().map(|(size, degrees)| shown(id, size, degrees).id).collect::<BTreeSet<_>>();
        let first = play();
        assert!((3..=8).contains(&first.len()), "{}", first.len());
        assert_eq!(play(), first);
        assert_eq!(kept().0, first.len());
        finish();
    }

    #[test]
    fn depth_places_the_kept_emoji_too_and_without_effects_it_is_drawn_whole() {
        let _guard = exclusive();
        let id = start();
        let draw = |effects: bool| {
            begin(rect(0., 0., 400., 400.), 1.);
            set_window_effects(effects);
            assert!(loom_turn_begin());
            loom_turn_depth(0.001, 0.002, 1.);
            loom_text_paint(id, 0, 120., 120., 1.2, 1., false, 0);
            assert!(loom_turn_end(0.98, 0.2, -0.2, 0.98, 0., 0., 1.));
        };
        shown(id, 1.2, 3.);
        reset();
        shown(id, 1.21, 3.);
        draw(true);
        assert_eq!(kept().0, 1);
        assert!(turned()[0].place.depth != [0., 0., 1.]);
        reset();
        draw(false);
        assert_eq!((kept().0, turned().len()), (0, 0));
        set_window_effects(true);
        finish();
    }

    #[test]
    fn a_new_angle_and_a_size_within_the_step_do_not_draw_again() {
        let _guard = exclusive();
        let id = start();
        let first = shown(id, 1.2, 3.);
        for step in 1..8 {
            let next = shown(id, 1.2 + step as f32 * 0.001, 3. + step as f32 * 4.);
            assert_eq!(next.id, first.id);
            assert!(Rc::ptr_eq(&next.picture, &first.picture));
            assert!(next.place != first.place);
        }
        finish();
    }

    #[test]
    fn a_still_emoji_is_drawn_as_before_at_its_exact_size() {
        let _guard = exclusive();
        let id = start();
        shown(id, 1.25, 8.);
        let still = shown(id, 1.25, 8.);
        let single = {
            reset();
            expect_single_frame();
            shown(id, 1.25, 8.)
        };
        assert_eq!(still.picture.texture.size, single.picture.texture.size);
        let (EffectContents::Pixels(one), EffectContents::Pixels(other)) = (&still.picture.contents, &single.picture.contents) else { panic!() };
        assert!(still.place == single.place);
        assert_eq!((one, kept().0), (other, 0));
        finish();
    }

    #[test]
    fn at_a_size_on_a_step_the_emoji_is_the_same_and_moves_by_half_a_pixel_at_most() {
        let _guard = exclusive();
        let id = start();
        let size = 16. / 14.;
        let moving = shown(id, size, 0.3);
        reset();
        expect_single_frame();
        let whole = shown(id, size, 0.3);
        let texels = |turned: &Turned| {
            let EffectContents::Pixels(pixels) = &turned.picture.contents else { panic!() };
            let [width, _] = turned.picture.texture.size;
            pixels.as_chunks::<4>().0.iter().enumerate().filter(|(_, pixel)| pixel[3] != 0).map(|(at, pixel)| {
                let (x, y) = (at as u32 % width, at as u32 / width);
                (turned.place.apply([x as f32 + 0.5, y as f32 + 0.5]).unwrap().map(|v| (v * 16.).round() as i32), *pixel)
            }).collect::<Vec<_>>()
        };
        let (new, old) = (texels(&moving), texels(&whole));
        assert!(new.len() > 100, "{}", new.len());
        assert_eq!(new.len(), old.len());
        for ((at, pixel), (before, was)) in new.iter().zip(&old) {
            assert!(at[0].abs_diff(before[0]) <= 8 && at[1].abs_diff(before[1]) <= 8, "{at:?} {before:?}");
            assert_eq!(pixel, was);
        }
        finish();
    }

    #[test]
    fn what_is_drawn_over_and_under_the_emoji_keeps_its_order() {
        let _guard = exclusive();
        let id = start();
        begin(rect(0., 0., 400., 400.), 1.);
        set_window_effects(true);
        loom_quad(90., 90., 20., 20., 0., 0., 0., 0., 0xff0000ff, 0., 0);
        assert!(loom_turn_begin());
        loom_text_paint(id, 0, 120., 120., 1.2, 1., false, 0);
        assert!(loom_turn_end(0.98, 0.2, -0.2, 0.98, 0., 0., 1.));
        loom_quad(100., 100., 20., 20., 0., 0., 0., 0., 0x00ff00ff, 0., 0);
        STAGE.with_borrow(|s| {
            assert!(matches!(&s.frame.items[..], [under, emoji, over] if matches!(under.shape, Shape::Quad(..)) && matches!(emoji.shape, Shape::Turned(_)) && matches!(over.shape, Shape::Quad(..))));
        });
        assert_eq!(kept().0, 1);
        finish();
    }

    #[test]
    fn kept_emoji_are_dropped_after_they_leave_and_stay_under_the_limit() {
        let _guard = exclusive();
        let id = start();
        shown(id, 1.2, 3.);
        assert_eq!(kept().0, 1);
        for _ in 1..IDLE_FRAMES {
            STAGE.with_borrow_mut(|s| s.layers.sweep(drop));
        }
        assert_eq!(kept().0, 1);
        STAGE.with_borrow_mut(|s| s.layers.sweep(drop));
        assert_eq!(kept(), (0, 0));
        shown(id, 1.3, 3.);
        STAGE.with_borrow_mut(|s| {
            let sprites = &mut s.layers.sprites;
            let known = sprites.kept.keys().next().unwrap().clone();
            let large = |step: u32| RenderGlyphParams { font_size: px(100. + step as f32 * 0.25), ..known.clone() };
            let made = (0..200).filter(|step| sprites.keep(&large(*step)).is_some()).count();
            assert!(made < 200 && sprites.bytes() <= MAX_BYTES, "{made} {}", sprites.bytes());
            sprites.sweep();
            assert!(sprites.keep(&large(199)).is_some());
            assert!(sprites.bytes() <= MAX_BYTES);
        });
        finish();
    }

    #[test]
    fn a_window_without_effects_draws_the_kept_emoji_into_its_picture() {
        let _guard = exclusive();
        let id = start();
        let pictured = |size: f32, degrees: f32| {
            frame_on(false, id, size, degrees);
            STAGE.with_borrow_mut(|s| s.layers.sweep(drop));
            STAGE.with_borrow(|s| match &s.frame.items[..] {
                [item] => match &item.shape {
                    Shape::Image(draw) => draw.data().as_bytes(0).unwrap().to_vec(),
                    _ => panic!(),
                },
                items => panic!("{}", items.len()),
            })
        };
        let first = pictured(1.2, 3.);
        let kept_after_first = STAGE.with_borrow(|s| s.layers.sprites.kept.values().map(|sprite| sprite.id).collect::<Vec<_>>());
        assert_ne!(pictured(1.201, 40.), first);
        assert_eq!(STAGE.with_borrow(|s| s.layers.sprites.kept.values().map(|sprite| sprite.id).collect::<Vec<_>>()), kept_after_first);
        assert_eq!(kept_after_first.len(), 1);
        reset();
        expect_single_frame();
        pictured(1.2, 3.);
        assert_eq!(kept().0, 0);
        set_window_effects(true);
        finish();
    }
}
