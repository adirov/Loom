use super::{
    backdrop::{MAX_SIGMA, step},
    blend::{Blend, MIX},
    stage::GPUI_TOLERANCE,
};
use gpui::{
    BackdropEffect, Bounds, EffectBinding, EffectBlend, EffectContents, EffectEntryPoints, EffectFormat, EffectImage,
    EffectShader, EffectStep, EffectTarget, EffectTexture, Pixels, ScaledPixels, Window,
};
use std::{cell::RefCell, rc::Rc};

static SHADER: EffectShader = EffectShader {
    label: "group",
    source: include_str!("group.wgsl"),
    half_source: None,
};
const SOFTEN: EffectShader = EffectShader {
    label: "soften",
    source: include_str!("soften.wgsl"),
    half_source: None,
};
const SIDE_STEP: u32 = 64;
const IDLE_FRAMES: u8 = 60;
const MOST_ROOM: u64 = 2;
pub const MAX_DEPTH: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Group {
    Keep { clears: bool },
    Mask,
    Over(f32),
    Cross(f32),
    Erase,
    Outside,
    Mix(Blend, f32),
    Blur(f32),
}

impl Group {
    pub fn finish(kind: u32, opacity: f32) -> Option<Self> {
        [Self::Mask, Self::Over(opacity), Self::Erase, Self::Outside].get(kind as usize).copied()
    }

    pub fn reads(self) -> usize {
        match self {
            Self::Keep { .. } => 0,
            Self::Mask | Self::Cross(_) => 2,
            Self::Over(_) | Self::Erase | Self::Outside | Self::Mix(..) | Self::Blur(_) => 1,
        }
    }

    fn fragment(self) -> &'static str {
        match self {
            Self::Keep { .. } => "keep_frag",
            Self::Mask => "mask_frag",
            Self::Over(_) => "over_frag",
            Self::Cross(_) => "cross_frag",
            Self::Erase => "erase_frag",
            Self::Outside => "outside_frag",
            Self::Mix(..) => "mix_frag",
            Self::Blur(_) => "soften_frag",
        }
    }
}

pub fn prepare(mut prepare: impl FnMut(EffectShader, EffectEntryPoints)) {
    for fragment in ["keep_frag", "clear_frag", "mask_frag", "over_frag", "cross_frag", "erase_frag", "outside_frag"] {
        prepare(SHADER, EffectEntryPoints::Draw { vertex: "group_vert", fragment });
    }
    prepare(MIX, EffectEntryPoints::Draw { vertex: "blend_vert", fragment: "mix_frag" });
}

struct Spare {
    image: Rc<EffectImage>,
    idle: u8,
}

#[derive(Default)]
pub struct Kept {
    stack: Vec<Rc<EffectImage>>,
    drawn: Vec<Rc<EffectImage>>,
    spares: Vec<Spare>,
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::default();
}

impl Kept {
    fn take(&mut self, size: [u32; 2]) -> Rc<EffectImage> {
        let area = |[w, h]: [u32; 2]| u64::from(w) * u64::from(h);
        let room = |spare: &Spare| {
            let held = spare.image.texture.size;
            (held[0] >= size[0] && held[1] >= size[1] && area(held) <= MOST_ROOM * area(size)).then(|| area(held))
        };
        let found = self.spares.iter().enumerate().filter_map(|(at, spare)| Some((room(spare)?, at))).min();
        if let Some((_, at)) = found {
            let spare = self.spares.remove(at);
            return self.lend(spare.image);
        }
        let texture = EffectTexture { size, format: EffectFormat::Rgba8Unorm, mip_levels: 1 };
        self.lend(Rc::new(EffectImage { texture, contents: EffectContents::Kept }))
    }

    fn lend(&mut self, image: Rc<EffectImage>) -> Rc<EffectImage> {
        self.drawn.push(Rc::clone(&image));
        image
    }

    fn begin_frame(&mut self) {
        let drawn = std::mem::take(&mut self.drawn);
        self.begin_steps(drawn);
    }

    fn begin_steps(&mut self, free: Vec<Rc<EffectImage>>) {
        self.stack.clear();
        self.spares.retain_mut(|spare| {
            spare.idle = spare.idle.saturating_add(1);
            spare.idle < IDLE_FRAMES
        });
        self.free(free);
    }

    fn free(&mut self, images: Vec<Rc<EffectImage>>) {
        self.spares.splice(..0, images.into_iter().map(|image| Spare { image, idle: 1 }));
    }
}

pub fn swap(other: &mut Kept) {
    KEPT.with_borrow_mut(|kept| std::mem::swap(kept, other));
}

pub fn begin_frame() {
    KEPT.with_borrow_mut(Kept::begin_frame);
}

pub type Held = Rc<RefCell<Vec<Rc<EffectImage>>>>;

pub fn begin_steps(gone: impl Iterator<Item = Held>) {
    let free = gone.flat_map(|held| held.take()).collect();
    KEPT.with_borrow_mut(|kept| {
        let drawn = std::mem::take(&mut kept.drawn);
        kept.begin_steps(free);
        kept.free(drawn);
    });
}

pub fn hold(held: &Held, paint: impl FnOnce()) {
    let outer = KEPT.with_borrow_mut(|kept| {
        kept.free(held.take());
        std::mem::take(&mut kept.drawn)
    });
    paint();
    held.replace(KEPT.with_borrow_mut(|kept| std::mem::replace(&mut kept.drawn, outer)));
}

pub fn reset() {
    KEPT.with_borrow_mut(|kept| *kept = Kept::default());
}

fn area(bounds: Bounds<Pixels>, scale: f32) -> Option<Bounds<ScaledPixels>> {
    let near = |v: Pixels| ScaledPixels::from((f32::from(v) * scale + GPUI_TOLERANCE).floor());
    let far = |v: Pixels| ScaledPixels::from((f32::from(v) * scale - GPUI_TOLERANCE).ceil());
    let area = Bounds::from_corners(
        gpui::point(near(bounds.left()), near(bounds.top())),
        gpui::point(far(bounds.right()), far(bounds.bottom())),
    );
    (!bounds.is_empty() && !area.is_empty()).then_some(area)
}

fn draw((shader, vertex): (EffectShader, &'static str), fragment: &'static str, bindings: Vec<EffectBinding>, target: EffectTarget, area: Option<Bounds<ScaledPixels>>) -> EffectStep {
    EffectStep::Draw {
        shader,
        vertex,
        fragment,
        bindings,
        target,
        blend: EffectBlend::Replace,
        vertices: 0..3,
        area,
    }
}

fn soften(sigma: f32, area: Bounds<ScaledPixels>, kept: Rc<EffectImage>) -> (Vec<EffectTexture>, Vec<EffectStep>) {
    let sigma = sigma.clamp(0.01, MAX_SIGMA);
    let step = step(sigma);
    let [x, y, w, h] = [area.origin.x, area.origin.y, area.size.width, area.size.height].map(ScaledPixels::as_f32);
    let pass = |fragment, source, along: [f32; 2], more: Vec<EffectBinding>, index: Option<usize>| {
        let params = vec![x, y, w, h, sigma, step, along[0], along[1]];
        let bindings = [source, EffectBinding::Uniform(params.into())].into_iter().chain(more).collect();
        let target = index.map_or(EffectTarget::Frame, |index| EffectTarget::Texture { index, mip: 0 });
        draw((SOFTEN, "soften_vert"), fragment, bindings, target, index.is_none().then_some(area))
    };
    let last = vec![EffectBinding::LinearSampler, EffectBinding::Image(kept)];
    if step == 1. {
        let texture = EffectTexture { size: [w, h].map(|side| side as u32), format: EffectFormat::Rgba8Unorm, mip_levels: 1 };
        let steps = vec![
            pass("soften_across", EffectBinding::Frame, [0., 0.], Vec::new(), Some(0)),
            pass("soften_down", EffectBinding::Texture(0), [0., 0.], last, None),
        ];
        return (vec![texture], steps);
    }
    let size = [w, h].map(|side| (side / step).ceil() as u32 + 2);
    let texture = EffectTexture { size, format: EffectFormat::Rgba16Float, mip_levels: 1 };
    let steps = vec![
        pass("soften_shrink", EffectBinding::Frame, [0., 0.], vec![EffectBinding::LinearSampler], Some(0)),
        pass("soften_blur", EffectBinding::Texture(0), [1., 0.], Vec::new(), Some(1)),
        pass("soften_blur", EffectBinding::Texture(1), [0., 1.], Vec::new(), Some(0)),
        pass("soften_frag", EffectBinding::Texture(0), [0., 0.], last, None),
    ];
    (vec![texture; 2], steps)
}

impl Group {
    pub fn paint(self, bounds: Bounds<Pixels>, window: &mut Window) {
        let Some(area) = area(bounds, window.scale_factor()) else { return };
        let [x, y, w, h] = [area.origin.x, area.origin.y, area.size.width, area.size.height].map(ScaledPixels::as_f32);
        let (shader, params) = match self {
            Self::Mix(blend, opacity) => (MIX, blend.over(area.map(|v| v.as_f32()), opacity)),
            Self::Over(opacity) | Self::Cross(opacity) => (SHADER, vec![x, y, w, h, opacity, 0., 0., 0.]),
            _ => (SHADER, vec![x, y, w, h, 1., 0., 0., 0.]),
        };
        let vertex = if shader.label == MIX.label { "blend_vert" } else { "group_vert" };
        let mut bindings = vec![EffectBinding::FramePixel, EffectBinding::Uniform(params.into())];
        let steps = KEPT.with_borrow_mut(|kept| {
            if let Self::Keep { clears } = self {
                let image = kept.take([w, h].map(|side| (side as u32).max(1).next_multiple_of(SIDE_STEP)));
                kept.stack.push(Rc::clone(&image));
                let clear = clears.then(|| draw((shader, vertex), "clear_frag", bindings.clone(), EffectTarget::Frame, Some(area)));
                bindings.push(EffectBinding::Image(image));
                let keep = draw((shader, vertex), self.fragment(), bindings, EffectTarget::Kept, None);
                return Some((Vec::new(), [keep].into_iter().chain(clear).collect()));
            }
            let first = kept.stack.len().checked_sub(self.reads())?;
            let images: Vec<_> = kept.stack.drain(first..).collect();
            if let (Self::Blur(sigma), [below]) = (self, images.as_slice()) {
                return Some(soften(sigma * window.scale_factor(), area, Rc::clone(below)));
            }
            bindings.extend(images.into_iter().map(EffectBinding::Image));
            Some((Vec::new(), vec![draw((shader, vertex), self.fragment(), bindings, EffectTarget::Frame, Some(area))]))
        });
        if let Some((textures, steps)) = steps {
            window.paint_backdrop_effect(Rc::new(BackdropEffect { bounds: area, textures, steps }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    #[test]
    fn a_group_is_put_back_on_every_pixel_that_its_content_is_clipped_to() {
        let pixels = |left, right, scale| {
            let bounds = Bounds::from_corners(gpui::point(px(left), px(left)), gpui::point(px(right), px(right)));
            let area = area(bounds, scale).unwrap();
            [area.left(), area.top(), area.right(), area.bottom()].map(ScaledPixels::as_f32)
        };
        assert_eq!(pixels(371., 721., 1.25), [463., 463., 902., 902.]);
        assert_eq!(pixels(10., 20., 1.), [10., 10., 20., 20.]);
        assert_eq!(pixels(10.25, 20.75, 1.), [10., 10., 21., 21.]);
        assert_eq!(pixels(3., 7., 1.5), [4., 4., 11., 11.]);
        assert_eq!(pixels(3., 7., 1.75), [5., 5., 13., 13.]);
        assert_eq!(pixels(3.25, 7.75, 2.), [6., 6., 16., 16.]);
        assert_eq!(area(Bounds::new(gpui::point(px(3.3), px(3.3)), gpui::size(px(0.), px(5.))), 1.25), None);
        assert_eq!(area(Bounds::new(gpui::point(px(3.), px(3.)), gpui::size(px(0.002), px(5.))), 1.), None);
    }

    #[test]
    fn a_kept_picture_serves_smaller_sizes_too() {
        let mut kept = Kept::default();
        let sizes = |kept: &Kept| kept.spares.iter().map(|spare| spare.image.texture.size).collect::<Vec<_>>();
        for size in [[640, 512], [1280, 512], [704, 576]] {
            kept.take(size);
        }
        kept.begin_frame();
        assert_eq!(kept.take([640, 512]).texture.size, [640, 512]);
        assert_eq!(kept.take([640, 512]).texture.size, [704, 576]);
        assert_eq!(kept.take([256, 512]).texture.size, [256, 512]);
        assert_eq!(kept.take([1024, 512]).texture.size, [1280, 512]);
        assert!(sizes(&kept).is_empty());
    }

    #[test]
    fn a_group_that_stays_gets_the_same_picture_in_every_frame() {
        let mut kept = Kept::default();
        let mut frame = |groups: &[[u32; 2]]| {
            kept.begin_frame();
            groups.iter().map(|size| Rc::as_ptr(&kept.take(*size))).collect::<Vec<_>>()
        };
        let strips = [[640, 64], [640, 64], [64, 64], [640, 64], [64, 64], [640, 64]];
        frame(&[[640, 64]; 7]);
        let first = frame(&strips);
        for _ in 0..3 {
            assert_eq!(frame(&strips), first);
        }
    }
}
