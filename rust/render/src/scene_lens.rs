use crate::Frame;
pub use loom_glass::press::PressState;
use loom_glass::{
    Number, Recipe, Rect, Scene, Size, Style,
    builder::{Builder, Frame as ProgramFrame, Glass, Press},
    plan::Plan,
};
use loom_runtime::display::{GlassStyle, Rgba};

pub fn program(
    style: GlassStyle,
    tint: Option<Rgba>,
    frame: Frame,
    radius: f64,
    viewport: Frame,
    scale: f64,
    active: bool,
    opacity: f64,
) -> Option<Vec<u8>> {
    program_with_path(
        style, tint, frame, radius, [1.; 2], viewport, scale, 1., active, opacity, None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn program_with_path(
    style: GlassStyle,
    tint: Option<Rgba>,
    frame: Frame,
    radius: f64,
    stretch: [f64; 2],
    viewport: Frame,
    scale: f64,
    zoom: f64,
    active: bool,
    opacity: f64,
    path: Option<&str>,
) -> Option<Vec<u8>> {
    pressed_program(style, tint, frame, radius, stretch, viewport, scale, zoom, active, opacity, path, None)
}

#[allow(clippy::too_many_arguments)]
pub fn pressed_program(
    style: GlassStyle,
    tint: Option<Rgba>,
    frame: Frame,
    radius: f64,
    [across, down]: [f64; 2],
    viewport: Frame,
    scale: f64,
    zoom: f64,
    active: bool,
    opacity: f64,
    path: Option<&str>,
    press: Option<PressState>,
) -> Option<Vec<u8>> {
    let canvas = Size::new(viewport.width / zoom, viewport.height / zoom);
    if !(0.0..=1.0).contains(&opacity)
        || !style.lens
        || !zoom.is_finite()
        || zoom <= 1e-3
        || frame.width < 1.
        || frame.height < 1.
        || frame.width.min(frame.height) * zoom < 1.
        || !loom_glass::sdf::usable(&[
            frame.x,
            frame.y,
            frame.x + frame.width,
            frame.y + frame.height,
        ])
        || !scale.is_finite()
        || scale <= 0.
        || !radius.is_finite()
        || ![across, down].into_iter().all(|n| n.is_finite() && n > 0.)
        || ![viewport.width, viewport.height]
            .into_iter()
            .all(|n| n.is_finite() && n >= 1. && n * scale <= 32768.)
        || ![canvas.width, canvas.height]
            .into_iter()
            .all(|n| n.is_finite() && n >= 1.)
    {
        return None;
    }
    let recipe = Recipe {
        dark: style.dark,
        style: if style.clear {
            Style::Clear
        } else {
            Style::Regular
        },
        key_window: active,
        tint: tint
            .map(|color| loom_glass::tint_rule::tint(&color, style.dark, style.clear, active)),
        elevation: style.elevation,
        ..Recipe::default()
    };
    let rect = Rect::new(frame.x, frame.y, frame.width, frame.height);
    let path = match path {
        Some(data) => Some(crate::path_lens::fit(data, rect)?),
        None => None,
    };
    let (rect, radius) = match &path {
        Some(fit) => (fit.bounds, 0.),
        None => (rect, radius.clamp(0., (frame.width / across).min(frame.height / down) / 2.)),
    };
    let mut scene = recipe.scene(
        "panel",
        canvas,
        scale,
        &[(rect, radius)],
        1.,
    );
    if path.is_none() {
        scene.elements[0].stretch = Size::new(across, down);
    }
    scene.scale *= zoom;
    scene.render_options.target_gamma = 2.2;
    shade(&mut scene, style);
    if style.clip && path.is_some() {
        for key in [Number::ShadowOpacity, Number::RingShadowOpacity] {
            if scene.inputs.numbers.get(key).is_some() {
                scene.inputs.numbers.set(key, 0.);
            }
        }
    }
    let plan = Plan::new(&scene, 8.)?;
    let mut builder = Builder::new(ProgramFrame::window(plan.root_pixels));
    let mut glass = Glass::new(plan);
    if let Some(path) = path {
        glass.shape = crate::path_lens::shape(path, &glass.plan, style.dark, scene.scale)?;
    }
    glass.opacity = (opacity < 1.).then_some(opacity);
    glass.press.extend(press.map(|state| light(state, rect, radius, style.dark)));
    if !builder.glass(&glass, None) {
        return None;
    }
    let program = builder.finish()?;
    let mut bytes = Vec::new();
    program.encode_into(&mut bytes).then_some(bytes)
}

fn shade(scene: &mut Scene, style: GlassStyle) {
    if let Some(share) = style.flatten.filter(|share| *share > 0.) {
        scene.flatten(share);
    }
    if let Some(share) = style.clarity.filter(|share| *share > 0.) {
        scene.inputs.numbers.set(Number::BackdropClarity, share);
        scene.backdrop_scale = 1.;
    }
}

fn light(state: PressState, frame: Rect, radius: f64, dark: bool) -> Press {
    Press {
        state,
        frame,
        radius,
        dark,
        highlight: None,
        origin: None,
        stretch: None,
    }
}

#[path = "group_lens.rs"]
mod group_lens;
pub use group_lens::{Panel, group_program};

#[path = "segmented_lens.rs"]
mod segmented_lens;
pub use segmented_lens::{Coverage, has_segment_size, segment_program, segment_program_with_slots};

#[path = "tab_lens.rs"]
mod tab_lens;
pub use tab_lens::{TabLayer, TabPrograms, tab_ink_program, tab_magnification, tab_programs, tab_shade, thumb_program};
