use super::{Affine, Batch, Canvas, Error, Painter, list, scaled, stage};
use crate::desktop::glass;
use std::ops::Range;
use loom_render::{
    Frame, Kind,
    drawing::{Command, Step},
    page_text::RTL,
    scene_lens::{tab_programs, thumb_program},
};

impl Painter<'_> {
    pub(super) fn raises_thumb(&self, range: Range<usize>) -> bool {
        if self.scene.raised_switches.iter().any(|switch| range.contains(&(switch.command as usize))) {
            return true;
        }
        self.frame.resources.raises_thumbs() && self.scene.commands[range].iter().any(|command| {
            matches!(command.step, Step::Control { kind: Kind::StepSlider, .. })
                && self.frame.resources.raised_thumb(command.instance).is_some()
        })
    }

    pub(super) fn raised_thumb(&self, batch: &mut Batch<'_>, command: Command, frame: Frame, canvas: Canvas) -> Result<(), Error> {
        let Some((lens, thumb)) = self.frame.resources.raised_thumb(command.instance) else { return Ok(()) };
        let is_mirrored = self.layout.is_some_and(|page| page.layout.tree.n(command.element).has(RTL));
        let flip = if is_mirrored {
            Affine { a: -1., tx: 2. * frame.x + frame.width, ..Affine::IDENTITY }
        } else {
            Affine::IDENTITY
        };
        let turned = Canvas { t: flip.then(canvas.t), ..canvas };
        if self.has_glass(batch) {
            list(batch, turned, thumb, canvas.alpha * lens.opacity)?;
        }
        let (upright, frame) = if canvas.t.a > 0. { (canvas, flip.bounds(lens.frame)) } else { (turned, lens.frame) };
        if self.thumb_glass(batch, upright, frame, lens.lift) {
            return Ok(());
        }
        list(batch, turned, thumb, canvas.alpha)
    }

    pub(super) fn raised_switch(&self, batch: &Batch<'_>, canvas: Canvas, at: usize) -> Option<f64> {
        let switches = &self.scene.raised_switches;
        let found = switches.binary_search_by_key(&(at as u32), |switch| switch.command).ok()?;
        let glass = switches[found].glass;
        let upright = if canvas.t.a > 0. {
            canvas
        } else {
            let flip = Affine { a: -1., tx: 2. * glass.frame.x + glass.frame.width, ..Affine::IDENTITY };
            Canvas { t: flip.then(canvas.t), ..canvas }
        };
        self.thumb_glass(batch, upright, glass.frame, glass.lift).then_some(glass.opacity)
    }

    fn thumb_glass(&self, batch: &Batch<'_>, canvas: Canvas, frame: Frame, lift: f64) -> bool {
        let Some(zoom) = self
            .lens_zoom(batch, canvas)
            .filter(|_| canvas.alpha > 0.999 && frame.width >= 2. && frame.height >= 2.)
        else {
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
        let place = if zoom == 1. { canvas.t } else { canvas.t.then(scaled(1. / zoom)) };
        let scale = stage(|s| f64::from(s.scale));
        thumb_program(place.bounds(frame), lift, viewport, scale, zoom)
            .is_some_and(|bytes| glass::loom_glass(bytes.as_slice().into()))
    }

    pub(super) fn tab_marker(&self, batch: &Batch<'_>, canvas: Canvas, at: usize) -> bool {
        let tabs = &self.scene.tabs;
        let Ok(found) = tabs.binary_search_by_key(&(at as u32), |look| look.command) else {
            return false;
        };
        let Some(zoom) = self
            .lens_zoom(batch, canvas)
            .filter(|_| canvas.alpha > 0.999)
        else {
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
        let place = if zoom == 1. {
            canvas.t
        } else {
            canvas.t.then(scaled(1. / zoom))
        };
        let scale = stage(|s| f64::from(s.scale));
        tab_programs(&tabs[found], place, viewport, scale, zoom).is_some_and(|programs| {
            programs
                .iter()
                .all(|bytes| glass::loom_glass(bytes.as_slice().into()))
        })
    }
}
