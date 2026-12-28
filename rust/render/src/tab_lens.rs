use crate::{Frame, geometry::Affine};
use loom_glass::{
    Rect, Size,
    builder::{Builder, Frame as ProgramFrame, Parts},
    segmented::{LensDraw, lens_plan},
    tab_lens::TabLens,
    tabs::Tabs,
};
use loom_runtime::display::TabLook;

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

pub fn thumb_program(frame: Frame, lift: f64, viewport: Frame, scale: f64, zoom: f64) -> Option<Vec<u8>> {
    let canvas = Size::new(viewport.width / zoom, viewport.height / zoom);
    let (shown, scale) = (rect(frame), scale * zoom);
    let plan = lens_plan(shown, canvas, scale)?;
    let mut builder = Builder::new(ProgramFrame::window(plan.root_pixels));
    let mut bytes = Vec::new();
    let is_drawn = builder.lens(whole(shown, canvas, scale, lift, false), &plan);
    (is_drawn && builder.finish()?.encode_into(&mut bytes)).then_some(bytes)
}

pub fn tab_programs(
    look: &TabLook,
    place: Affine,
    viewport: Frame,
    scale: f64,
    zoom: f64,
) -> Option<Vec<Vec<u8>>> {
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
    let shown = TabLens::new(
        rect(frame),
        Size::new(look.size[0], look.size[1]),
        look.optics,
        look.lift,
    );
    let tabs = Tabs {
        tabs: shown,
        dark: look.dark,
        canvas,
        scale,
    };
    let plan = if look.whole {
        lens_plan(shown.rect, canvas, scale)?
    } else {
        tabs.plan(rect(bar), GAMMA)?
    };
    let program = |draw: &dyn Fn(&mut Builder) -> bool| {
        let mut builder = Builder::new(ProgramFrame::window(plan.root_pixels));
        let mut bytes = Vec::new();
        (draw(&mut builder) && builder.finish()?.encode_into(&mut bytes)).then_some(bytes)
    };
    if look.whole {
        let lens = whole(shown.rect, canvas, scale, shown.optics, look.dark);
        return Some(vec![program(&|b| b.lens(lens, &plan))?]);
    }
    if !look.is_raised() {
        return Some(vec![program(&|b| {
            b.tab_highlight(&tabs, look.opacity, GAMMA)
        })?]);
    }
    Some(vec![
        program(&|b| b.tab_backdrop(&tabs, &plan))?,
        program(&|b| b.tab_glass(&tabs, &plan) && b.tab_edge(&tabs, &plan))?,
    ])
}
