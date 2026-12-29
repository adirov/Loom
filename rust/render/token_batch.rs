use super::{Batch, Error, runtime_batch, stage};
use loom_render::{
    Frame,
    clip::RoundedRect,
    geometry::{Affine, Edges},
    list::{DisplayList, MAX_GROUP_DEPTH},
    page_images::ImageAsset,
    token_field::{Chip, Colors, Cross, Layer, View},
};
use safer_ffi::{layout::Opaque, prelude::*};

#[derive(Default)]
pub struct Hosted {
    layer: Layer,
    labels: crate::desktop::text::batch::Retained,
    clips: Vec<RoundedRect>,
    basis: Option<Affine>,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomChip {
    id: i64,
    part: u32,
    block: u32,
    x: f64,
    y: f64,
    width: f64,
    label: f64,
    baseline: f64,
    clear: f64,
    failed: bool,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomChipColors {
    accent: u32,
    selected: u32,
    red: u32,
    selected_red: u32,
    text: u32,
    clear: u32,
}

#[ffi_export]
pub fn loom_tokens_open() -> Option<repr_c::Box<Opaque<Hosted>>> {
    Some(Box::new(Hosted::default()).into())
}

#[ffi_export]
pub fn loom_tokens_basis(field: &mut Opaque<Hosted>, a: f64, b: f64, c: f64, d: f64) {
    field.basis = Some(Affine { a, b, c, d, ..Affine::IDENTITY });
}

#[ffi_export]
pub fn loom_tokens_close(_field: repr_c::Box<Opaque<Hosted>>) {}

#[ffi_export]
pub fn loom_tokens_update(
    field: &mut Opaque<Hosted>,
    chips: c_slice::Ref<'_, LoomChip>,
    width: f64,
    time: f64,
    reduced: bool,
) {
    let chips: Vec<_> = chips
        .iter()
        .map(|c| Chip {
            id: c.id,
            part: c.part,
            frame: Frame {
                x: c.x,
                y: c.y,
                width: c.width,
                height: 22.,
            },
            label: [c.label, c.baseline],
            clear: c.clear,
            block: c.block,
            failed: c.failed,
        })
        .collect();
    let field: &mut Hosted = field;
    field.layer.field.update(&chips, width, time, reduced);
    field.labels.replace(field.layer.field.blocks());
}

#[ffi_export]
pub fn loom_tokens_clip(
    field: &mut Opaque<Hosted>,
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
    tl: f64,
    tr: f64,
    br: f64,
    bl: f64,
    smooth: bool,
) {
    if field.clips.len() < MAX_GROUP_DEPTH {
        field.clips.push(RoundedRect {
            rect: Edges {
                left,
                top,
                right,
                bottom,
            },
            radii: [tl, tr, br, bl],
            smooth,
        });
    }
}

#[ffi_export]
pub fn loom_tokens_paint(
    field: &mut Opaque<Hosted>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    left: f64,
    top: f64,
    zoom: f64,
    opacity: f64,
    time: f64,
    reduced: bool,
    selected: u32,
    colors: LoomChipColors,
    icon: u32,
) -> bool {
    let field: &mut Hosted = field;
    if field.layer.field.advance(time) {
        field.labels.replace(field.layer.field.blocks());
    }
    let colors = Colors {
        accent: colors.accent,
        selected: colors.selected,
        red: colors.red,
        selected_red: colors.selected_red,
        text: colors.text,
        clear: colors.clear,
    };
    field.layer.view = View {
        origin: [left, top],
        bounds: Frame {
            width,
            height,
            ..Frame::default()
        },
        time,
        reduced,
        colors,
        selected: field.layer.field.chip(selected),
    };
    field.layer.icon = (icon != 0).then_some(ImageAsset {
        handle: icon,
        size: Default::default(),
        tint: Some(colors.clear),
        time: 0.,
        grows: 1.,
        viewport: None,
    });
    let mut batch = Batch::new(DisplayList::default(), false);
    batch.depth = field.clips.len();
    batch.clips[..batch.depth].copy_from_slice(&field.clips);
    field.clips.clear();
    let transform = Affine {
        tx: x,
        ty: y,
        ..field.basis.take().unwrap_or(Affine { a: zoom, d: zoom, ..Affine::IDENTITY })
    };
    if !transform.is_finite() {
        return false;
    }
    let drawn = batch.tokens(&field.layer, Some(transform), opacity);
    drawn.is_ok() && field.layer.field.moving()
}

impl Batch<'_> {
    pub(super) fn tokens(
        &mut self,
        layer: &Layer,
        exact: Option<Affine>,
        opacity: f64,
    ) -> Result<(), Error> {
        for chip in layer.field.visible(layer.view) {
            self.spend(2)?;
            let alpha = opacity * f64::from(chip.line.opacity);
            let quad = chip.plate();
            if let Some(t) = exact {
                self.exact_quad(quad, t, alpha)?;
            } else {
                stage(|s| self.quad(s, quad, alpha))?;
            }
            self.text_lines(&[chip.line], exact, opacity)?;
            match layer.cross(chip) {
                Cross::Picture(picture) => {
                    self.spend(1)?;
                    self.picture(exact.map_or(picture, |t| picture.transformed(t)), alpha)?;
                }
                Cross::Mark(mark) => mark.draw(exact.unwrap_or(Affine::IDENTITY), |list| {
                    runtime_batch::drawing(self, list, alpha * Cross::MARK_OPACITY, None)
                })?,
            }
        }
        Ok(())
    }
}
