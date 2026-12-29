use super::{Affine, BLACK, Batch, BoxShape, Canvas, Edges, Error, Painter, clipped, fill, grouped, host, list, moved, packed, scaled, shape, stage, unclipped};
use crate::desktop::glass;
use loom_render::{
    Frame, Kind,
    drawing::{Command, Effect, Shell, Step, TabInk, TabLook},
    list::Shadow,
    page_text::RTL,
    runtime::PageLayout,
    scene_lens::{TabLayer, TabPrograms, tab_ink_program, tab_magnification, tab_shade, thumb_program},
};
use std::ops::Range;

#[derive(Clone, Copy)]
pub(super) struct Pass {
    icons: Icons,
    growth: f64,
}

#[derive(Clone, Copy, PartialEq)]
enum Icons {
    Shown,
    Skipped,
    Alone,
}

struct Surface {
    viewport: Frame,
    place: Affine,
    scale: f64,
    zoom: f64,
}

fn is_inside(layout: &PageLayout, element: u32, holder: u32) -> bool {
    element == holder || (element as usize) < layout.layout.tree.nodes.len() && layout.is_inside(element, holder)
}

fn shown(bytes: Option<Vec<u8>>) -> bool {
    bytes.is_some_and(|bytes| glass::loom_glass(bytes.as_slice().into()))
}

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

    pub(super) fn holds_bar(&self, batch: &Batch<'_>, own: u32, range: &Range<usize>, t: Affine) -> bool {
        let marker = &self.scene.exits.marker;
        let is_marker = marker.start <= range.start && range.end <= marker.end;
        self.scene.tab_parts.press.is_some_and(|press| is_marker || press.element == own) && t.straight() && self.has_glass(batch)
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

    fn tab_surface(&self, batch: &Batch<'_>, canvas: Canvas) -> Option<Surface> {
        let stretched = || {
            let is_open = self.scene.allows_lenses() && canvas.t.straight() && !canvas.flat;
            (is_open && self.has_glass(batch)).then(|| canvas.t.magnitude())
        };
        let zoom = self.lens_zoom(batch, canvas).or_else(stretched)?;
        let (size, _) = self.frame.display.surface()?;
        Some(Surface {
            viewport: Frame {
                width: size.width,
                height: size.height,
                ..Default::default()
            },
            place: if zoom == 1. { canvas.t } else { canvas.t.then(scaled(1. / zoom)) },
            scale: stage(|s| f64::from(s.scale)),
            zoom,
        })
    }

    fn next_command(&self, at: usize) -> usize {
        match self.scene.commands[at].step {
            Step::Group { end, .. } if end as usize > at => end as usize,
            _ => at + 1,
        }
    }

    fn end_inside(&self, range: Range<usize>, holder: u32) -> usize {
        let Some(layout) = self.layout else { return range.start };
        let mut at = range.start;
        while at < range.end && is_inside(layout, self.scene.commands[at].element, holder) {
            at = self.next_command(at);
        }
        at.min(range.end)
    }

    fn tab_items(&self, range: Range<usize>, marker: usize) -> Range<usize> {
        let start = range.start;
        let next = self.scene.tabs.get(marker + 1).map_or(range.end, |look| look.command as usize);
        let end = range.end.min(next).max(start);
        let holder = self.scene.commands[self.scene.tabs[marker].command as usize].element;
        let last = self.end_inside(start..end, holder);
        let is_own = |at: &usize| !self.scene.tabs[marker].picked && self.scene.commands[*at].element == holder;
        start..(start..last).find(is_own).unwrap_or(last)
    }

    pub(super) fn tab_scene(
        &mut self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        range: Range<usize>,
    ) -> Result<Option<usize>, Error> {
        let at = range.start;
        let Ok(marker) = self.scene.tabs.binary_search_by_key(&(at as u32), |look| look.command) else { return Ok(None) };
        let look = self.scene.tabs[marker];
        let surface = self.tab_surface(batch, canvas);
        let programs = surface.as_ref().filter(|_| canvas.alpha > 0.999).and_then(|surface| {
            TabPrograms::new(&look, surface.place, surface.viewport, surface.scale, surface.zoom)
        });
        let glass = |layer| shown(programs.as_ref().and_then(|programs| programs.layer(layer)));
        if look.whole {
            return Ok(shown(programs.as_ref().and_then(TabPrograms::whole)).then_some(at + 1));
        }
        if !self.has_glass(batch) {
            return Ok(None);
        }
        let pill = self.scene.commands[at].step;
        let limit = batch.scope.as_ref().map_or(range.end, |scope| scope.end.max(range.end));
        let items = self.tab_items(at + 1..limit, marker);
        if look.picked {
            let bends = glass(TabLayer::Backdrop);
            if bends {
                self.tab_shade(batch, canvas, &look);
            } else {
                self.step(batch, at, pill, canvas)?;
            }
            self.tab_row(batch, items.clone(), canvas, Pass { icons: Icons::Shown, growth: 1. })?;
            if bends {
                glass(TabLayer::Picked);
            }
            return Ok(Some(items.end));
        }
        let inks = self.scene.tab_parts.inks.map(|colors| {
            let reach = Edges::frame(look.reach());
            let bounds = if !look.is_raised() && self.scene.commands[items.clone()].iter().all(|c| {
                matches!(c.step, Step::Fill { .. } | Step::Shade { .. } | Step::Pixels { .. } | Step::Pattern { .. })
            }) {
                reach.intersect(Edges::frame(self.bounds(items.clone())))
            } else {
                reach
            };
            [false, true].map(|is_selected| {
                let area = if is_selected { bounds.intersect(Edges::frame(look.frame)) } else { bounds };
                (TabInk { color: colors[usize::from(is_selected)], is_selected }, area)
            })
        });
        let plain = Pass {
            icons: if inks.is_some() { Icons::Skipped } else { Icons::Shown },
            growth: 1.,
        };
        if !look.is_raised() {
            if !(look.on_glass && glass(TabLayer::Highlight)) {
                self.step(batch, at, pill, canvas)?;
            }
            if items.is_empty() {
                return Ok(Some(items.end));
            }
            let Some([neutral, selected]) = inks else { return Ok(Some(at + 1)) };
            self.ink(batch, canvas, &look, neutral, surface.as_ref(), |own, batch| own.icons_around(batch, items.clone(), canvas, &look))?;
            self.ink(batch, canvas, &look, selected, surface.as_ref(), |own, batch| {
                own.tab_inside(batch, items.clone(), canvas, &look, Pass { icons: Icons::Alone, growth: 1. }).map(|()| true)
            })?;
            self.tab_row(batch, items.clone(), canvas, plain)?;
            return Ok(Some(items.end));
        }
        let bends = glass(TabLayer::Backdrop);
        if let Some([neutral, _]) = inks {
            self.ink(batch, canvas, &look, neutral, surface.as_ref(), |own, batch| own.icons_around(batch, items.clone(), canvas, &look))?;
        }
        if grouped(batch, canvas.t.bounds(look.reach()), false).is_some() {
            self.tab_row(batch, items.clone(), canvas, plain)?;
            host::loom_group_next();
            self.around(batch, canvas, &look, |_, batch| fill(batch, Canvas { alpha: 1., ..canvas }, shape(square(look.reach())), BLACK))?;
            host::loom_group_end(0, 1.);
        } else {
            self.tab_row(batch, items.clone(), canvas, plain)?;
        }
        let alone = Pass { icons: Icons::Alone, ..plain };
        if !(bends && glass(TabLayer::Glass)) {
            self.step(batch, at, pill, canvas)?;
            if let Some([_, selected]) = inks {
                self.ink(batch, canvas, &look, selected, surface.as_ref(), |own, batch| {
                    own.tab_inside(batch, items.clone(), canvas, &look, alone).map(|()| true)
                })?;
            }
            self.tab_inside(batch, items.clone(), canvas, &look, plain)?;
            return Ok(Some(items.end));
        }
        let growth = tab_magnification(&look);
        let (plain, alone) = (Pass { growth, ..plain }, Pass { growth, ..alone });
        if let Some([_, selected]) = inks {
            self.ink(batch, canvas, &look, selected, surface.as_ref(), |own, batch| {
                own.tab_inside(batch, items.clone(), canvas, &look, alone)?;
                Ok(glass(TabLayer::Bend(0)) && glass(TabLayer::Bend(1)))
            })?;
        }
        if grouped(batch, canvas.t.bounds(look.frame), true).is_some() {
            self.tab_inside(batch, items.clone(), canvas, &look, plain)?;
            let is_bent = glass(TabLayer::Bend(0));
            self.tab_shade(batch, canvas, &look);
            if is_bent {
                glass(TabLayer::Bend(1));
            }
            host::loom_group_end(1, 1.);
        } else {
            self.tab_inside(batch, items.clone(), canvas, &look, plain)?;
        }
        glass(TabLayer::Edge);
        Ok(Some(items.end))
    }

    fn ink(
        &mut self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        look: &TabLook,
        (ink, bounds): (TabInk, Edges),
        surface: Option<&Surface>,
        body: impl FnOnce(&mut Self, &mut Batch<'_>) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        let area = look.reach();
        if !bounds.positive() || grouped(batch, canvas.t.bounds(bounds.points(1.)), false).is_none() {
            return Ok(());
        }
        let press = self.scene.tab_parts.press;
        let is_mixed = surface.is_some_and(|at| shown(tab_ink_program(look, ink, at.place, at.viewport, at.scale, at.zoom, press)));
        if !is_mixed {
            unclipped(batch, |batch| fill(batch, Canvas { alpha: 1., ..canvas }, shape(square(area)), ink.color))?;
        }
        host::loom_group_next();
        let drawn = body(self, batch)?;
        host::loom_group_end(0, if drawn { 1. } else { 0. });
        Ok(())
    }

    fn around(
        &mut self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        look: &TabLook,
        body: impl FnOnce(&mut Self, &mut Batch<'_>) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        body(self, batch)?;
        host::loom_group_next();
        unclipped(batch, |batch| fill(batch, Canvas { alpha: 1., ..canvas }, lens_shape(look.frame), BLACK))?;
        Ok(host::loom_group_end(2, 1.))
    }

    fn icons_around(&mut self, batch: &mut Batch<'_>, items: Range<usize>, canvas: Canvas, look: &TabLook) -> Result<bool, Error> {
        self.around(batch, canvas, look, |own, batch| own.tab_pass(batch, items, canvas, Pass { icons: Icons::Alone, growth: 1. }))
    }

    fn tab_inside(&mut self, batch: &mut Batch<'_>, items: Range<usize>, canvas: Canvas, look: &TabLook, pass: Pass) -> Result<(), Error> {
        let mixing = Canvas { mixing: true, ..canvas };
        clipped(batch, mixing, lens_shape(look.frame), |batch| self.tab_row(batch, items, canvas, pass))
    }

    fn tab_row(&mut self, batch: &mut Batch<'_>, items: Range<usize>, canvas: Canvas, pass: Pass) -> Result<(), Error> {
        let (scene, scope) = (self.scene, batch.scope.as_ref().map(|scope| scope.start));
        let mut start = items.start;
        if pass.icons != Icons::Alone && scope.is_some() && let Some(ghosts) = batch.previous {
            let samples = scene.exits.samples.iter().filter(|sample| sample.scope == scope);
            let mut cuts: Vec<_> = samples.filter_map(|sample| sample.before).filter(|at| items.contains(at)).collect();
            cuts.sort_unstable();
            cuts.dedup();
            for cut in cuts {
                self.tab_pass(batch, start..cut, canvas, pass)?;
                ghosts.draw(scene, batch, Some(cut), Some(canvas.alpha), |sample| sample.scope == scope)?;
                start = cut;
            }
        }
        self.tab_pass(batch, start..items.end, canvas, pass)
    }

    fn tab_pass(&mut self, batch: &mut Batch<'_>, items: Range<usize>, canvas: Canvas, pass: Pass) -> Result<(), Error> {
        let outer = self.tab_pass.replace(pass);
        let (joined, swap) = (self.joined.clone(), self.swap);
        let result = self.walk(batch, items, canvas);
        (self.joined, self.swap) = (joined, swap);
        self.tab_pass = outer;
        result
    }

    pub(super) fn tab_part(&mut self, batch: &mut Batch<'_>, range: Range<usize>, canvas: Canvas) -> Result<Option<usize>, Error> {
        let whole = (self.scene.tab_parts.whole && !super::even(canvas.t)).then_some(Pass { icons: Icons::Shown, growth: 1. });
        let (Some(pass), Some(layout)) = (self.tab_pass.or(whole), self.layout) else { return Ok(None) };
        let (scene, at) = (self.scene, range.start);
        let element = scene.commands[at].element;
        let stretched = !super::even(canvas.t) && pass.icons != Icons::Alone;
        if (pass.growth != 1. || stretched)
            && let Some(&(item, frame)) = scene.tab_parts.items.iter().find(|(item, _)| is_inside(layout, element, *item))
        {
            let end = self.end_inside(range.clone(), item);
            if pass.growth != 1. {
                let [x, y] = [frame.x + frame.width / 2., frame.y + frame.height / 2.];
                let growth = moved(-x, -y).then(scaled(pass.growth)).then(moved(x, y));
                let canvas = self.placed(item, layout.element_origin(item), canvas, growth);
                self.tab_pass(batch, at..end, canvas, Pass { growth: 1., ..pass })?;
                return Ok(Some(end));
            }
            let mut draw = |batch: &mut Batch<'_>, inner: Canvas| self.tab_pass(batch, at..end, inner, pass);
            if super::turned([frame.x, frame.y], None, batch, canvas, &mut draw)? {
                return Ok(Some(end));
            }
        }
        if pass.icons == Icons::Shown {
            return Ok(None);
        }
        let icon = scene.tab_parts.icons.iter().find(|&&icon| is_inside(layout, element, icon));
        let end = self.next_command(at);
        match (pass.icons, icon) {
            (Icons::Skipped, None) => return Ok(None),
            (Icons::Skipped, Some(_)) => {}
            (_, Some(&icon)) => {
                let end = self.end_inside(range, icon);
                self.tab_pass = None;
                let result = self.walk(batch, at..end, canvas);
                self.tab_pass = Some(pass);
                return result.map(|()| Some(end));
            }
            (_, None) => {
                if let Step::Group { effect, .. } = scene.commands[at].step {
                    let canvas = match effect {
                        Effect::Transform(t) => self.placed(element, scene.turn_origin(at), canvas, super::placed(t)),
                        _ => canvas,
                    };
                    self.walk(batch, at + 1..end, canvas)?;
                }
            }
        }
        Ok(Some(end))
    }

    fn tab_shade(&self, batch: &Batch<'_>, canvas: Canvas, look: &TabLook) {
        let frame = canvas.t.bounds(look.frame);
        let (drop, blur, opacity) = tab_shade(look);
        let magnitude = canvas.t.magnitude();
        batch.shadow(
            Shadow {
                shape: BoxShape {
                    frame,
                    radii: [frame.width.min(frame.height) as f32 / 2.; 4],
                    smooth: false,
                },
                offset: [0., (drop * magnitude) as f32],
                blur: (blur * magnitude) as f32,
                spread: 0.,
                inset: true,
                color: packed([0., 0., 0., opacity], canvas.alpha),
            },
            1.,
        );
    }
}

fn square(frame: Frame) -> Shell {
    Shell { frame, radii: [0.; 4], smooth: false }
}

fn lens_shape(frame: Frame) -> BoxShape {
    BoxShape {
        frame,
        radii: [frame.width.min(frame.height) as f32 / 2.; 4],
        smooth: true,
    }
}
