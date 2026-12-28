use super::{Batch, Canvas, Frame, GlassStyle, Kind, Painter, Step, scaled, stage};
use crate::desktop::{glass, window};
use loom_render::scene_lens::{Coverage, has_segment_size, segment_program};

impl Painter<'_> {
    pub(super) fn is_glass_segment(&self, at: usize, element: u32, alpha: f64) -> Option<bool> {
        if alpha <= 0.999 {
            return Some(false);
        }
        let is_segments = self.scene.commands.get(at).is_some_and(|next| {
            next.element == element
                && matches!(next.step, Step::Control { kind: Kind::Segments, .. })
        });
        if !is_segments {
            return Some(false);
        }
        let layout = self.layout?;
        Some(layout.segment_titles(element).is_some_and(|(titles, _)| has_segment_size(titles)))
    }

    pub(super) fn glass_tabs(
        &self,
        batch: &Batch<'_>,
        canvas: Canvas,
        at: usize,
        style: GlassStyle,
    ) -> bool {
        let Some(command) = self.scene.commands.get(at) else {
            return false;
        };
        let Step::Control {
            kind: Kind::Segments,
            frame,
        } = command.step
        else {
            return false;
        };
        if !style.lens || canvas.alpha <= 0.999 {
            return false;
        }
        let Some(zoom) = self.lens_zoom(batch, canvas) else {
            return false;
        };
        let Some((titles, _)) = self.layout.and_then(|p| p.segment_titles(command.element)) else {
            return false;
        };
        let Some((size, _)) = self.frame.display.surface() else {
            return false;
        };
        let viewport = Frame {
            width: size.width,
            height: size.height,
            ..Default::default()
        };
        let scale = stage(|s| f64::from(s.scale));
        let unzoomed = if zoom == 1. {
            canvas.t
        } else {
            canvas.t.then(scaled(1. / zoom))
        };
        let Some(bytes) = segment_program(
            titles,
            unzoomed.bounds(frame),
            viewport,
            scale,
            zoom,
            style.dark,
            window::is_key_window(),
            |text, font, point, light, read| {
                let mask = glass::label_mask(
                    text,
                    ".SystemUIFont",
                    font,
                    400.,
                    0,
                    scale as f32,
                    point,
                    light,
                );
                let coverage = if read && mask.width > 0 && mask.height > 0 {
                    let count = (mask.width as usize).checked_mul(mask.height as usize)?;
                    let mut pixels = Vec::new();
                    pixels.try_reserve_exact(count).ok()?;
                    pixels.resize(count, 0);
                    if !glass::loom_label_mask_read(pixels.as_mut_slice().into()) {
                        return None;
                    }
                    Some(Coverage {
                        pixels,
                        bounds: [
                            mask.x,
                            mask.y,
                            mask.width.try_into().ok()?,
                            mask.height.try_into().ok()?,
                        ],
                    })
                } else {
                    None
                };
                Some((mask.advance, coverage))
            },
        ) else {
            return false;
        };
        glass::loom_glass(bytes.as_slice().into())
    }
}

#[cfg(all(test, feature = "capture"))]
mod tests {
    use super::super::{Affine, Batch, DisplayList, RuntimeFrame, desktop_lens::tests::{LayoutRef, capture_once, glass_uniforms, with_page}, host, page};
    use gpui::{EffectBinding, EffectStep};
    use std::cell::RefCell;

    const ZOOMED_SEGMENTS: &str = "4c4f4f4d09000500034f6e650354776f05546872656502786c000000000000021a0006410006030501050205031e000302050405040a0003e8020b0003582e0004000000000000f43f000200020a000380040b000380020100010000070000";

    #[test]
    fn glass_segments_draw_when_zoomed_and_use_key_label_ink_in_capture() {
        thread_local! { static CHECKED: RefCell<Vec<Option<(f32, f32)>>> = RefCell::default(); }
        extern "C" fn draw(_: f32, _: f32, _: f32, _: f64) {
            let found = with_page(ZOOMED_SEGMENTS, 256., 128., |doc| {
                let snapshot = doc.snapshot().ok()?;
                let resources = LayoutRef(snapshot.layout);
                let mut batch = Batch::new(DisplayList::default(), true);
                page(&mut batch, RuntimeFrame { display: snapshot.display, resources: &resources }, snapshot.display.drawing()?, Affine::IDENTITY, 1.).ok()?;
                super::stage(|s| {
                    let shape = &s.frame.items.last()?.shape;
                    let host::Shape::Glass(glass) = shape else { return None };
                    let scale = *glass_uniforms(shape)?.get(129)?;
                    let offset = glass.effect.steps.iter().find_map(|step| match step {
                        EffectStep::Draw { fragment: "vibrant_frag", bindings, .. } => match bindings.get(6) {
                            Some(EffectBinding::Uniform(values)) => values.get(4).copied().filter(|&v| v < -0.2),
                            _ => None,
                        },
                        _ => None,
                    })?;
                    Some((scale, offset))
                })
            });
            CHECKED.with_borrow_mut(|c| c.push(found));
        }
        capture_once("seg-key", draw);
        let seen = CHECKED.take();
        assert!(!seen.is_empty());
        assert!(
            seen.iter().all(|&entry| matches!(entry, Some((scale, offset)) if (scale - 1.25).abs() < 1e-5 && (offset + 1.).abs() < 1e-5)),
            "{seen:?}"
        );
    }
}
