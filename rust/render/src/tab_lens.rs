use crate::{Frame, geometry::Affine};
use loom_glass::{
    Rect, Size,
    builder::{Builder, Frame as ProgramFrame, Parts},
    plan::Plan,
    segmented::{LensDraw, lens_plan},
    tab_ink,
    tab_lens::TabLens,
    tabs::Tabs,
};
use super::light;
use loom_runtime::display::{TabInk, TabLook, TabPress};

const GAMMA: f64 = 2.2;

fn rect(frame: Frame) -> Rect {
    Rect::new(frame.x, frame.y, frame.width, frame.height)
}

fn whole(rect: Rect, canvas: Size, scale: f64, progress: f64, dark: bool) -> LensDraw {
    LensDraw {
        rect,
        canvas,
        scale,
        progress,
        dark,
        draws_pill: true,
        follows_tabs: false,
        parts: Parts::WHOLE,
    }
}

fn encoded(pixels: [i64; 2], draw: impl FnOnce(&mut Builder) -> bool) -> Option<Vec<u8>> {
    let mut builder = Builder::new(ProgramFrame::window(pixels));
    let mut bytes = Vec::new();
    (draw(&mut builder) && builder.finish()?.encode_into(&mut bytes)).then_some(bytes)
}

pub fn thumb_program(frame: Frame, lift: f64, viewport: Frame, scale: f64, zoom: f64) -> Option<Vec<u8>> {
    let canvas = Size::new(viewport.width / zoom, viewport.height / zoom);
    let (shown, scale) = (rect(frame), scale * zoom);
    let plan = lens_plan(shown, canvas, scale)?;
    encoded(plan.root_pixels, |b| b.lens(whole(shown, canvas, scale, lift, false), &plan))
}

pub fn tab_ink_program(
    look: &TabLook,
    ink: TabInk,
    place: Affine,
    viewport: Frame,
    scale: f64,
    zoom: f64,
    press: Option<TabPress>,
) -> Option<Vec<u8>> {
    let color = [ink.color[0], ink.color[1], ink.color[2]];
    let matrix = if ink.is_selected {
        tab_ink::selected(&color, look.dark)
    } else {
        tab_ink::neutral(look.dark)
    };
    let amount = if look.on_glass { 1. } else { lens(look, look.frame).icon_opacity() };
    let matrix = tab_ink::blend(&matrix, &color, amount);
    let canvas = Size::new(viewport.width / zoom, viewport.height / zoom);
    let scale = scale * zoom;
    let pixels = [canvas.width, canvas.height].map(|side| (side * scale).round() as i64);
    let area = rect(place.bounds(look.reach()));
    let bar = place.bounds(look.bar);
    let press = press.filter(|_| look.is_raised() && !ink.is_selected).and_then(|press| {
        let radius = (press.radius * place.magnitude()).min(bar.width.min(bar.height) / 2.);
        Some(light(press.glow?, rect(bar), radius, look.dark))
    });
    encoded(pixels, |b| b.tab_ink(matrix, area, press.as_ref(), canvas, scale, GAMMA))
}

pub fn tab_magnification(look: &TabLook) -> f64 {
    lens(look, look.frame).magnification()
}

pub fn tab_shade(look: &TabLook) -> (f64, f64, f64) {
    lens(look, look.frame).inner_shadow()
}

fn lens(look: &TabLook, frame: Frame) -> TabLens {
    TabLens::new(
        rect(frame),
        Size::new(look.size[0], look.size[1]),
        look.optics,
        look.lift,
    )
}

#[derive(Clone, Copy)]
pub enum TabLayer {
    Highlight,
    Backdrop,
    Glass,
    Bend(usize),
    Edge,
    Picked,
}

pub struct TabPrograms {
    tabs: Tabs,
    plan: Plan,
    opacity: f64,
    whole: bool,
}

impl TabPrograms {
    pub fn new(
        look: &TabLook,
        place: Affine,
        viewport: Frame,
        scale: f64,
        zoom: f64,
    ) -> Option<Self> {
        let canvas = Size::new(viewport.width / zoom, viewport.height / zoom);
        let scale = scale * zoom;
        let [frame, bar] = [look.frame, look.bar].map(|frame| place.bounds(frame));
        let edges = [frame, bar].map(|f| [f.x, f.y, f.x + f.width, f.y + f.height]);
        if !(scale.is_finite() && scale > 0.)
            || frame.width.min(frame.height) * zoom < 1.
            || !loom_glass::sdf::usable(edges.as_flattened())
        {
            return None;
        }
        let tabs = Tabs {
            tabs: lens(look, frame),
            dark: look.dark,
            canvas,
            scale,
        };
        let plan = if look.whole {
            lens_plan(tabs.tabs.rect, canvas, scale)?
        } else {
            tabs.plan(rect(bar), GAMMA)?
        };
        Some(Self { tabs, plan, opacity: look.opacity, whole: look.whole })
    }

    pub fn whole(&self) -> Option<Vec<u8>> {
        let Tabs { tabs, dark, canvas, scale } = &self.tabs;
        let lens = whole(tabs.rect, *canvas, *scale, tabs.optics, *dark);
        encoded(self.plan.root_pixels, |b| self.whole && b.lens(lens, &self.plan))
    }

    pub fn layer(&self, layer: TabLayer) -> Option<Vec<u8>> {
        let (tabs, plan) = (&self.tabs, &self.plan);
        encoded(plan.root_pixels, |b| match layer {
            TabLayer::Highlight => b.tab_highlight(tabs, self.opacity, GAMMA),
            TabLayer::Backdrop => b.tab_backdrop(tabs, plan),
            TabLayer::Glass => b.tab_glass(tabs, plan),
            TabLayer::Bend(step) => b.tab_content(tabs, step, plan),
            TabLayer::Edge => b.tab_edge(tabs, plan),
            TabLayer::Picked => b.tab_glass(tabs, plan) && b.tab_edge(tabs, plan),
        })
    }
}

pub fn tab_programs(
    look: &TabLook,
    place: Affine,
    viewport: Frame,
    scale: f64,
    zoom: f64,
) -> Option<Vec<Vec<u8>>> {
    let programs = TabPrograms::new(look, place, viewport, scale, zoom)?;
    if look.whole {
        return Some(vec![programs.whole()?]);
    }
    let layers: &[TabLayer] = if look.is_raised() {
        &[TabLayer::Backdrop, TabLayer::Picked]
    } else {
        &[TabLayer::Highlight]
    };
    layers.iter().map(|&layer| programs.layer(layer)).collect()
}
