use super::*;
use loom_glass::{
    Element, Point,
    builder::{Member, Shape},
    layout::MAX_ELEMENTS,
    outline,
    plan::GroupLayout,
    swift_max,
};

pub struct Panel<'a> {
    pub frame: Frame,
    pub radius: f64,
    pub stretch: [f64; 2],
    pub path: Option<&'a str>,
}

impl Panel<'_> {
    pub fn rounded(t: crate::geometry::Affine, frame: Frame, radius: f64) -> Self {
        let (radius, stretch) = if (t.a - t.d).abs() < 1e-6 {
            (radius * t.magnitude(), [1.; 2])
        } else {
            (radius, [t.a, t.d])
        };
        Self { frame: t.bounds(frame), radius, stretch, path: None }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn group_program(
    style: GlassStyle,
    tint: Option<Rgba>,
    panels: &[Panel<'_>],
    spacing: f64,
    viewport: Frame,
    scale: f64,
    zoom: f64,
    active: bool,
    opacity: f64,
) -> Option<Vec<u8>> {
    let canvas = Size::new(viewport.width / zoom, viewport.height / zoom);
    if !(2..=MAX_ELEMENTS).contains(&panels.len())
        || !style.lens
        || !(0.0..=1.).contains(&opacity)
        || !spacing.is_finite()
        || spacing < 0.
        || (spacing == 0. && style.outline_blur.is_none())
        || !scale.is_finite()
        || scale <= 0.
        || !zoom.is_finite()
        || zoom <= 1e-3
        || ![viewport.width, viewport.height]
            .into_iter()
            .all(|v| v.is_finite() && v >= 1. && v * scale <= 32768.)
        || ![canvas.width, canvas.height]
            .into_iter()
            .all(|v| v.is_finite() && v >= 1.)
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
        smoothness: spacing,
        elevation: style.elevation,
        ..Recipe::default()
    };
    let mut frames = Vec::with_capacity(panels.len());
    let mut paths = Vec::with_capacity(panels.len());
    for panel in panels {
        let Frame {
            x,
            y,
            width,
            height,
        } = panel.frame;
        if width < 1.
            || height < 1.
            || width.min(height) * zoom < 1.
            || !panel.radius.is_finite()
            || !panel.stretch.into_iter().all(|n| n.is_finite() && n > 0.)
            || !loom_glass::sdf::usable(&[x, y, x + width, y + height])
        {
            return None;
        }
        let rect = Rect::new(x, y, width, height);
        if let Some(data) = panel.path {
            let fit = crate::path_lens::fit(data, rect)?;
            frames.push((fit.bounds, 0.));
            paths.push(Some(fit));
        } else {
            let [across, down] = panel.stretch;
            let limit = (width / across).min(height / down) / 2.;
            frames.push((rect, panel.radius.clamp(0., limit)));
            paths.push(None);
        }
    }
    let merged = style.outline_blur.is_some() || paths.iter().any(Option::is_some);
    let mut scene = if merged {
        let bounds = frames.iter().map(|p| p.0).reduce(|a, b| a.union(&b))?;
        recipe.scene("group", canvas, scale, &[(bounds, 0.)], 1.)
    } else {
        recipe.scene("group", canvas, scale, &frames, 1.)
    };
    if !merged {
        for (element, panel) in scene.elements.iter_mut().zip(panels) {
            element.stretch = Size::new(panel.stretch[0], panel.stretch[1]);
        }
    }
    scene.scale *= zoom;
    scene.render_options.target_gamma = 2.2;
    shade(&mut scene, style);
    if merged && style.outline_blur.is_none() {
        let minimum = frames
            .iter()
            .map(|(r, _)| r.width.min(r.height))
            .reduce(f64::min)?;
        scene.tune_group(minimum);
    }
    let plan = Plan::new(&scene, 8.)?;
    let mut builder = Builder::new(ProgramFrame::window(plan.root_pixels));
    let mut glass = Glass::new(plan);
    if merged {
        let boxes = frames.iter().map(|p| p.0).collect::<Vec<_>>();
        let reach = swift_max(spacing, 3. * style.outline_blur.unwrap_or(0.));
        let cast = style
            .elevation
            .map_or(0., |_| glass.plan.root.shadow_reach());
        let layout = GroupLayout::new(&boxes, swift_max(reach, cast), style.dark);
        if layout.rect.width * scene.scale > 4096. || layout.rect.height * scene.scale > 4096. {
            return None;
        }
        let origin = Point::new(glass.plan.canvas[0], glass.plan.canvas[1]);
        let local = |rect: Rect| {
            [
                rect.x - origin.x,
                rect.y - origin.y,
                rect.width,
                rect.height,
            ]
        };
        let mut members = Vec::with_capacity(panels.len());
        for (index, ((rect, radius), path)) in frames.into_iter().zip(paths).enumerate() {
            let image = layout.rects[index];
            if let Some(path) = path {
                members.push(Member::Path(outline::outline(
                    &path.steps,
                    path.bounds,
                    image,
                    origin,
                    scene.scale,
                )));
            } else {
                let mut element = Element::new(rect.offset(-origin.x, -origin.y), radius);
                let [across, down] = panels[index].stretch;
                element.stretch = Size::new(across, down);
                element.gradient_ovalization =
                    glass.plan.root.elements.first()?.gradient_ovalization;
                members.push(Member::Rounded(element, local(image)));
            }
        }
        glass.shape = Shape::Group {
            members,
            rect: local(layout.rect),
            smoothness: spacing,
            clamp: layout.clamp,
        };
    }
    glass.outline_blur = style.outline_blur.unwrap_or(0.);
    glass.opacity = (opacity < 1.).then_some(opacity);
    if !builder.glass(&glass, None) {
        return None;
    }
    let program = builder.finish()?;
    let mut bytes = Vec::new();
    program.encode_into(&mut bytes).then_some(bytes)
}

#[test]
fn analytic_and_mixed_groups_keep_the_spacing_and_canvas_limits() {
    let style = GlassStyle {
        lens: true,
        baked: false,
        dark: false,
        follows_system: true,
        radius: None,
        tint: None,
        strength: 0.3,
        border: true,
        shadow: true,
        force_blur: false,
        custom_tint: false,
        clip: false,
        clear: false,
        outline_blur: None,
        lens_depth: None,
        elevation: None,
        flatten: None,
        clarity: None,
    };
    let panel = |x, path| Panel {
        frame: Frame {
            x,
            y: 24.,
            width: 74.,
            height: 74.,
        },
        radius: 37.,
        stretch: [1.; 2],
        path,
    };
    let run = |panels: &[Panel<'_>], spacing, zoom| {
        group_program(
            style,
            None,
            panels,
            spacing,
            Frame {
                x: 0.,
                y: 0.,
                width: 400.,
                height: 700.,
            },
            2.,
            zoom,
            true,
            1.,
        )
    };
    let mut items = [panel(24., None), panel(102., None)];
    let round = run(&items, 24., 1.).unwrap();
    items[0].stretch = [1.2, 0.96];
    assert_ne!(round, run(&items, 24., 1.).unwrap());
    assert!(run(&items, f64::NAN, 1.).is_none());
    assert!(run(&items[..1], 24., 1.).is_none());
    assert!(run(&items, 24., 0.).is_none());
    items[1].path = Some("M0 0L10 10L0 10Z");
    let narrow = run(&items, 8., 1.).unwrap();
    assert_ne!(narrow, run(&items, 24., 1.).unwrap());
    items[0].stretch = [1.; 2];
    assert_ne!(narrow, run(&items, 8., 1.).unwrap());
    items[0].stretch = [0., 1.];
    assert!(run(&items, 8., 1.).is_none());
    items[0].stretch = [1.; 2];
    items[1].frame.x = 5000.;
    assert!(run(&items, 24., 1.).is_none());
}
