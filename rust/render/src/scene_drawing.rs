use crate::list::*;
use crate::runtime::{Display, DisplayLayer, Op, PageLayout, RuntimeFrame, packed};
use crate::{Frame, TableRange, geometry::Edges, mask_strips};
use loom_runtime::display::{
    BackdropFilter, Cover, Effect, GradientShape, MaskKind, Mixing, Scene, Shell, Step,
};
use loom_runtime::layout::tree::{Kind, bit};

#[path = "scene_chart.rs"]
mod scene_chart;
#[path = "scene_controls.rs"]
mod scene_controls;

#[derive(Default)]
pub struct SceneDrawing {
    pub content: Display,
    commands: Vec<Command>,
    paths: super::scene_masks::ScenePaths,
    quads: Vec<Quad>,
    whole_quads: Vec<bool>,
    whole_layers: Vec<bool>,
    is_whole: bool,
    layers: Vec<Layer>,
    pictures: Vec<Picture>,
    shader_fills: Vec<ShaderFill>,
    text: Vec<TextLine>,
    pixels: Vec<PixelPicture>,
    shadows: Vec<Shadow>,
    glass: Vec<Glass>,
    backdrops: Vec<Backdrop>,
    programs: Vec<u8>,
    gradients: Vec<GradientPicture>,
    stops: Vec<ColorStop>,
    shaders: Vec<ShaderEffect>,
    shader_floats: Vec<f32>,
    shader_words: Vec<u32>,
}

fn shape(shell: Shell) -> BoxShape {
    BoxShape {
        frame: shell.frame,
        radii: shell.radii.map(|r| r as f32),
        smooth: shell.smooth,
    }
}

fn clip(shell: Shell) -> Layer {
    if shell.radii == [0.; 4] {
        Layer::Clip(shell.frame)
    } else {
        Layer::RoundedClip(shape(shell))
    }
}

const UNCUT: Frame = Frame { x: -1e9, y: -1e9, width: 2e9, height: 2e9 };

fn group(effect: Effect, start: usize, viewport: Frame) -> Result<Layer, Error> {
    Ok(match effect {
        Effect::Clip(shell) => clip(shell),
        Effect::Viewport(_) => Layer::Opacity(1.),
        Effect::Composite(bounds) => Layer::Composite(bounds),
        Effect::Opacity(alpha) => Layer::Opacity(alpha as f32),
        Effect::Blur(radius) => Layer::Blur(radius as f32),
        Effect::Transform(t) => {
            let t = crate::geometry::Affine { a: t.a, b: t.b, c: t.c, d: t.d, tx: t.tx, ty: t.ty };
            if crate::turns::even(t) { Layer::Place(t) } else { Layer::Transform(t) }
        }
        Effect::Shadow {
            offset,
            radius,
            color,
        } => Layer::ContentShadow {
            offset: offset.map(|v| v as f32),
            sigma: radius as f32,
            color: packed(color, 1.),
        },
        Effect::Mix(Mixing::Mode { index, linear }) => Layer::Blend {
            mode: index,
            linear,
        },
        Effect::Mix(mode) => Layer::Cut {
            bounds: viewport,
            mode: match mode {
                Mixing::SourceOut => Cutout::SourceOut,
                Mixing::DestinationOut => Cutout::DestinationOut,
                Mixing::Copy => Cutout::Copy,
                _ => return Err(Error::Effect),
            },
        },
        Effect::Mask {
            kind: MaskKind::Content,
            bounds,
            stencil,
            ..
        } => Layer::Mask {
            bounds,
            content: stencil.checked_sub(start as u32 + 1).ok_or(Error::Group)?,
        },
        Effect::Mask { kind: MaskKind::Path, bounds, .. } => Layer::Mask { bounds, content: 0 },
        Effect::Mask { kind, bounds, .. } => clip(kind.shell(bounds).ok_or(Error::Effect)?),
        _ => return Err(Error::Effect),
    })
}

fn plate(
    layout: Option<&PageLayout>,
    scene: &Scene,
    element: u32,
    shell: Shell,
    filter: &BackdropFilter,
) -> Glass {
    let tinted = layout
        .filter(|_| matches!(filter.cover, Cover::Plain(_)))
        .and_then(|page| page.tinted_blur_panel(element, shell, scene));
    let (shadow, panel, border) = match tinted {
        Some((panel, shadow, color, border)) => (shadow.is_some(), Some((panel, color)), border),
        None => (false, filter.covered(shell, false), None),
    };
    Glass {
        shadow,
        frost: None,
        program: TableRange::default(),
        panel: panel.map_or_else(Quad::default, |(shell, color)| Quad {
            shape: shape(shell),
            color: packed(color, 1.),
            border: if border.is_some() { 0.5 } else { 0. },
            border_color: border.map_or(0, |ink| packed(ink, 1.)),
            ..Default::default()
        }),
    }
}

struct GlassGroupContext<'a> {
    scene: &'a Scene,
    layout: Option<&'a PageLayout>,
    anchors: &'a super::scene_strokes::AnchoredPaths,
    viewport: Frame,
    scale: f64,
    active: bool,
}

fn is_drawn(scene: &Scene, layout: Option<&PageLayout>, (element, key): (u32, u16)) -> bool {
    const KEYFRAMES: u16 = 72;
    const MASK: u16 = 79;
    const PARTICLES: u16 = 82;
    match key {
        KEYFRAMES => layout.is_some_and(|layout| layout.only_drives_control(element)),
        MASK => scene.commands.iter().any(|item| item.element == element && matches!(
            item.step,
            Step::Group { effect: Effect::Mask { kind: MaskKind::Sweep | MaskKind::Shimmer, .. }, .. }
        )),
        PARTICLES => layout.is_some_and(|layout| layout.draws_particles(element)),
        _ => false,
    }
}

impl SceneDrawing {
    pub fn new(
        scene: &Scene,
        viewport: Frame,
        resources: &dyn crate::runtime::Bindings,
        display: &Display,
    ) -> Result<Self, Error> {
        if !scene.is_complete() || scene.commands.len() > MAX_COMMANDS {
            return Err(Error::Limit);
        }
        if scene.guarded || scene.missing.iter().any(|&lost| !is_drawn(scene, resources.layout(), lost)) {
            return Err(Error::Effect);
        }
        let fields = super::scene_content::FieldLabels::read(scene, display)?;
        let allows_lenses = scene.allows_lenses();
        let has_groups = allows_lenses && !scene.glass_groups.is_empty();
        let has_tabs = allows_lenses && !scene.tabs.is_empty();
        let (scale, active) = if has_groups || has_tabs || !scene.glass.is_empty() {
            (
                scene
                    .backing()
                    .or_else(|| display.surface().map(|(_, grid)| grid.backing))
                    .unwrap_or(1.),
                scene.window_active().unwrap_or(true),
            )
        } else {
            (1., true)
        };
        let mut drawing = Self::default();
        let mut particle_turns = crate::page_images::ParticleTurns::default();
        let mut preceding = Vec::new();
        let mut following = Vec::new();
        let mask_scale = display.surface().map_or(1., |(_, grid)| grid.backing.max(1.));
        let mut extra_stencils: Vec<(usize, Vec<Command>)> = Vec::new();
        let mut anchors = super::scene_strokes::PathAnchors::default();
        let group_anchors = has_groups.then(|| {
            super::scene_strokes::AnchoredPaths::new(scene, RuntimeFrame { display, resources })
        });
        let mut glass_index = 0usize;
        let mut group_index = 0usize;
        let mut joined = Vec::new();
        let mut skip_glass_until = 0usize;
        let mut baked_rim: Option<(usize, BoxShape, f64, bool)> = None;
        for (at, item) in scene.commands.iter().enumerate() {
            let step = anchors.place(at, item, resources.layout(), display);
            drawing.mark_whole(resources.layout().is_some_and(|layout| !layout.is_fractional(item.element)));
            if has_groups && !joined.contains(&at) {
                while scene
                    .glass_groups
                    .get(group_index)
                    .is_some_and(|(range, _)| (range.start as usize) < at)
                {
                    group_index += 1;
                }
                while scene
                    .glass_groups
                    .get(group_index)
                    .is_some_and(|(range, _)| range.start as usize == at)
                {
                    let ctx = GlassGroupContext {
                        scene,
                        layout: resources.layout(),
                        anchors: group_anchors.as_ref().unwrap(),
                        viewport,
                        scale,
                        active,
                    };
                    drawing.glass_group(&ctx, at, group_index, &mut joined, &mut preceding)?;
                    group_index += 1;
                }
            }
            if at < skip_glass_until {
                let empty = drawing.quad(Quad::default());
                drawing.commands.push(empty);
                continue;
            }
            while scene
                .glass
                .get(glass_index)
                .is_some_and(|(range, _)| (range.start as usize) < at)
            {
                glass_index += 1;
            }
            if let Some(&(range, style)) = scene
                .glass
                .get(glass_index)
                .filter(|(range, _)| range.start as usize == at && range.count > 0)
            {
                glass_index += 1;
                let end = at + range.count as usize;
                let plate = scene
                    .commands
                    .get(end)
                    .filter(|control| style.lens && control.element == item.element)
                    .and_then(|control| {
                        let Step::Control { kind: Kind::Segments, frame } = control.step else {
                            return None;
                        };
                        let page = resources.layout()?;
                        let color = page.segment_plate(control.element)?;
                        Some(if page.paint(control.element).background.shown().is_none() {
                            Quad {
                                shape: BoxShape::segment(frame),
                                color: packed(color, 1.),
                                ..Quad::default()
                            }
                        } else {
                            Quad::default()
                        })
                    });
                let lens = style.lens && scene.allows_lenses();
                let baked = style.baked && scene.allows_lenses();
                if lens && joined.binary_search(&at).is_ok() && end <= scene.commands.len() {
                    let empty = drawing.quad(Quad::default());
                    drawing.commands.push(empty);
                    skip_glass_until = end;
                    continue;
                }
                if lens
                    && end < scene.commands.len()
                    && scene.commands[end].element == item.element
                    && let Step::Control {
                        kind: Kind::Segments,
                        frame,
                    } = scene.commands[end].step
                    && let Some(page) = resources.layout()
                    && let Some((titles, _)) = page.segment_titles(item.element)
                    && crate::scene_lens::has_segment_size(titles)
                    && let Some((bytes, slots)) = crate::scene_lens::segment_program_with_slots(
                        titles,
                        frame,
                        viewport,
                        (scale, 1.),
                        style.dark,
                        active,
                        |text, font, point, light, read| {
                            resources.segment_label(text, font, scale as f32, point, light, read)
                        },
                    )
                {
                    let program = drawing.push_program(bytes)?;
                    let index = drawing.glass.len() as u32;
                    drawing.glass.push(Glass {
                        shadow: false,
                        frost: None,
                        program,
                        panel: Quad::default(),
                    });
                    drawing.commands.push(Command::Glass(index));
                    scene.show_glass_segments(page.identity(item.element), slots);
                    skip_glass_until = end + 1;
                    continue;
                }
                if baked && end <= scene.commands.len() && style.border
                    && let Some(radius) = style.radius
                {
                    let mut panel = None;
                    let mut border_at = None;
                    for (offset, command) in scene.commands[at..end].iter().enumerate() {
                        match command.step {
                            Step::Fill { shell, .. } => panel = Some(shape(shell)),
                            Step::Border { .. } => border_at = Some(at + offset),
                            _ => {}
                        }
                    }
                    if let (Some(panel), Some(border_at)) = (panel, border_at) {
                        baked_rim = Some((border_at, panel, radius, style.dark));
                    }
                } else if !baked && end <= scene.commands.len() && (lens || !matches!(step, Step::Path { .. })) {
                    let mut shadow = false;
                    let mut panel = Quad::default();
                    let mut lens_shape: Option<(Frame, f64, Option<&str>)> = None;
                    for (offset, command) in scene.commands[at..end].iter().enumerate() {
                        let current = if offset == 0 { step } else { command.step };
                        match current {
                            Step::Shadow { .. } => shadow = true,
                            Step::Fill { shell, color } => {
                                panel.shape = shape(shell);
                                panel.color = packed(color, 1.);
                                lens_shape.get_or_insert((
                                    shell.frame,
                                    style.radius.unwrap_or(shell.radii[0]),
                                    None,
                                ));
                            }
                            Step::Path { frame, path, .. } => {
                                let text = scene.paths.get(path as usize).and_then(|p| p.text()).map(|t| t.as_ref());
                                lens_shape.get_or_insert((frame, 0., text));
                            }
                            Step::Border { stroke, .. } => {
                                panel.border = stroke.width as f32;
                                panel.border_color = packed(stroke.color, 1.);
                            }
                            _ => {}
                        }
                    }
                    let opaque = style.force_blur
                        && style.custom_tint
                        && style.tint.is_some_and(|tint| tint[3] >= 1.);
                    let frost = (!lens && style.force_blur && scene.allows_lenses() && !opaque)
                        .then(|| {
                            crate::glass::Frost::from_panel(
                                true,
                                style.dark,
                                style.tint.filter(|_| style.custom_tint),
                            )
                        });
                    let mut program = TableRange::default();
                    let mut clip_frame = None;
                    if lens && let Some((bounds, radius, path)) = lens_shape {
                        let tint = if style.clear {
                            style.tint
                        } else {
                            scene.glass_tint(style)
                        };
                        if let Some(bytes) = crate::scene_lens::program_with_path(
                            style, tint, bounds, radius, [1.; 2], viewport, scale, 1., active, 1., path,
                        ) {
                            program = drawing.push_program(bytes)?;
                            if style.clip && path.is_none() {
                                clip_frame = Some(bounds);
                            }
                        }
                    }
                    let index = drawing.glass.len() as u32;
                    drawing.glass.push(Glass {
                        shadow: shadow && plate.is_none(),
                        frost,
                        program,
                        panel: plate.unwrap_or(panel),
                    });
                    if let Some(bounds) = clip_frame {
                        let clip_layer = drawing.layers.len() as u32;
                        drawing.layers.push(Layer::Clip(bounds));
                        following.push((at, Command::Glass(index)));
                        drawing.commands.push(Command::Group {
                            layer: clip_layer,
                            children: 1,
                        });
                    } else {
                        drawing.commands.push(Command::Glass(index));
                    }
                    skip_glass_until = end;
                    continue;
                }
            }
            if has_tabs
                && matches!(step, Step::Fill { .. })
                && let Ok(found) = scene.tabs.binary_search_by_key(&(at as u32), |look| look.command)
                && let Some(programs) = crate::scene_lens::tab_programs(
                    &scene.tabs[found],
                    crate::geometry::Affine::IDENTITY,
                    viewport,
                    scale,
                    1.,
                )
                && !programs.is_empty()
            {
                let mut first = None;
                for bytes in programs {
                    let program = drawing.push_program(bytes)?;
                    let index = drawing.glass.len() as u32;
                    drawing.glass.push(Glass {
                        shadow: false,
                        frost: None,
                        program,
                        panel: Quad::default(),
                    });
                    let command = Command::Glass(index);
                    if first.is_none() {
                        first = Some(command);
                    } else {
                        following.push((at, command));
                    }
                }
                drawing.commands.push(first.unwrap());
                continue;
            }
            if let Some((border_at, panel, radius, dark)) = baked_rim
                && at == border_at
            {
                baked_rim = None;
                if let Some(stops) = crate::glass::baked_rim_stops(panel, radius, dark) {
                    if drawing.stops.len() + stops.len() > 1 << 20 {
                        return Err(Error::Limit);
                    }
                    let range = TableRange {
                        start: drawing.stops.len() as u32,
                        count: stops.len() as u32,
                    };
                    drawing.stops.extend(stops.into_iter().map(|(at, color)| ColorStop {
                        at,
                        color: packed(color, 1.),
                    }));
                    let rim = drawing.paths.baked_rim(panel, range)?;
                    following.push((at, rim));
                }
            }
            let cmd = match step {
                Step::Group {
                    effect: Effect::TextReveal { frame, .. },
                    end,
                } => {
                    let layer = match resources.reveal_bands(item.instance)? {
                        None => Layer::Opacity(1.),
                        Some(bands) => {
                            let regions: Vec<Frame> = bands
                                .iter()
                                .filter(|b| b.width > 0. && b.height > 0.)
                                .map(|b| Frame {
                                    x: frame.x + b.x,
                                    y: frame.y + b.y,
                                    ..*b
                                })
                                .collect();
                            match regions.as_slice() {
                                [] => Layer::Clip(Frame::default()),
                                &[region] => Layer::Clip(region),
                                many => {
                                    let mut left = many[0].x;
                                    let mut top = many[0].y;
                                    let mut right = many[0].x + many[0].width;
                                    let mut bottom = many[0].y + many[0].height;
                                    for region in &many[1..] {
                                        left = left.min(region.x);
                                        top = top.min(region.y);
                                        right = right.max(region.x + region.width);
                                        bottom = bottom.max(region.y + region.height);
                                    }
                                    let bounds = Frame {
                                        x: left,
                                        y: top,
                                        width: right - left,
                                        height: bottom - top,
                                    };
                                    let stencil = many
                                        .iter()
                                        .map(|&region| {
                                            drawing.quad(Quad {
                                                shape: BoxShape {
                                                    frame: region,
                                                    ..Default::default()
                                                },
                                                color: u32::MAX,
                                                ..Default::default()
                                            })
                                        })
                                        .collect();
                                    extra_stencils.push((at, stencil));
                                    Layer::Mask {
                                        bounds,
                                        content: 0,
                                    }
                                }
                            }
                        }
                    };
                    let index = drawing.layers.len() as u32;
                    drawing.layers.push(layer);
                    Command::Group {
                        layer: index,
                        children: end.checked_sub(at as u32 + 1).ok_or(Error::Group)?,
                    }
                }
                Step::Group {
                    effect:
                        Effect::Mask {
                            kind: MaskKind::Image,
                            bounds,
                            operand,
                            ..
                        },
                    end,
                } => {
                    let loom_runtime::display::MaskOperand::Image {
                        slice, fallback, ..
                    } = scene.masks.get(operand as usize).ok_or(Error::Index)?
                    else {
                        return Err(Error::Effect);
                    };
                    let layer = if let Some(asset) = resources.mask_image(operand) {
                        let mode = crate::placement::Placement::parse(
                            slice.as_deref().unwrap_or("fit"),
                        )
                        .unwrap_or_default();
                        let sliced = matches!(mode, crate::placement::Placement::Slice(_))
                            && asset.size.width > 0.;
                        let mut stencil = Vec::new();
                        mode.parts(
                            asset.size,
                            bounds,
                            crate::geometry::Affine::IDENTITY,
                            1.,
                            asset.viewport,
                            |target, image| {
                                let index = drawing.pictures.len() as u32;
                                drawing.pictures.push(Picture {
                                    handle: asset.handle,
                                    time: asset.time,
                                    shape: BoxShape {
                                        frame: if sliced { target } else { bounds },
                                        ..Default::default()
                                    },
                                    image,
                                    tint: Some(u32::MAX),
                                    opacity: 1.,
                                    grows: asset.grows,
                                });
                                stencil.push(Command::Picture(index));
                            },
                        )?;
                        extra_stencils.push((at, stencil));
                        Layer::Mask { bounds, content: 0 }
                    } else if let Some(shell) = fallback.and_then(|fb| fb.shell(bounds)) {
                        clip(shell)
                    } else {
                        Layer::Opacity(1.)
                    };
                    let index = drawing.layers.len() as u32;
                    drawing.layers.push(layer);
                    Command::Group {
                        layer: index,
                        children: end.checked_sub(at as u32 + 1).ok_or(Error::Group)?,
                    }
                }
                Step::Group {
                    effect:
                        Effect::Mask {
                            kind: kind @ (MaskKind::Sweep | MaskKind::Shimmer),
                            bounds,
                            operand,
                            ..
                        },
                    end,
                } => {
                    let entry = scene.masks.get(operand as usize).ok_or(Error::Index)?;
                    let band = scene
                        .mask_bands
                        .iter()
                        .find(|(group, _)| *group as usize == at)
                        .map(|(_, band)| *band)
                        .or_else(|| entry.at(bounds.width, 0.));
                    let layer = if let Some(band) = band {
                        let mut area = Edges::frame(bounds);
                        if kind == MaskKind::Sweep {
                            area.left = area.left.min(viewport.x);
                            area.right = area.right.max(viewport.x + viewport.width);
                        }
                        let stencil: Vec<_> = mask_strips::cut(band, area, mask_scale, [1., bounds.x])
                            .into_iter()
                            .map(|(frame, alpha)| {
                                drawing.quad(Quad {
                                    shape: BoxShape { frame, ..Default::default() },
                                    color: packed([1., 1., 1., alpha.clamp(0., 1.)], 1.),
                                    ..Default::default()
                                })
                            })
                            .collect();
                        if stencil.is_empty() {
                            Layer::Opacity(0.)
                        } else {
                            extra_stencils.push((at, stencil));
                            Layer::Strips { content: 0 }
                        }
                    } else {
                        Layer::Opacity(1.)
                    };
                    let index = drawing.layers.len() as u32;
                    drawing.layers.push(layer);
                    Command::Group {
                        layer: index,
                        children: end.checked_sub(at as u32 + 1).ok_or(Error::Group)?,
                    }
                }
                Step::Group {
                    effect: Effect::AlphaFilter(filter_index),
                    end,
                } => {
                    let &filter = scene
                        .filters
                        .get(filter_index as usize)
                        .ok_or(Error::Index)?;
                    let layer = if filter.frame.width <= 0. || filter.frame.height <= 0. {
                        Layer::Opacity(1.)
                    } else {
                        let [gain, bias] = filter.threshold.unwrap_or([1., 0.]);
                        Layer::AlphaFilter {
                            bounds: filter.frame,
                            filter: crate::silhouette::Silhouette {
                                radius: filter.radius as f32,
                                blur: filter.blur as f32,
                                gain: gain as f32,
                                bias: bias as f32,
                                tint: filter.tint.map(|v| v as f32),
                                invert: filter.invert,
                            },
                        }
                    };
                    let index = drawing.layers.len() as u32;
                    drawing.layers.push(layer);
                    Command::Group {
                        layer: index,
                        children: end.checked_sub(at as u32 + 1).ok_or(Error::Group)?,
                    }
                }
                Step::Group {
                    effect: Effect::Shader { shell, shader },
                    end,
                } => {
                    let program = scene.shaders.get(shader as usize).ok_or(Error::Index)?;
                    let custom = resources.effect(&program.name);
                    let builtin = if custom.is_none() {
                        crate::shade::Builtin::from_name(&program.name)
                    } else {
                        None
                    };
                    if custom.is_none() && builtin.is_none() {
                        return Err(Error::Effect);
                    }
                    let bounds = shell.frame;
                    let layer = if bounds.width <= 0.
                        || bounds.height <= 0.
                        || matches!(builtin, Some(crate::shade::Builtin::Grayscale))
                            && program.blurs.is_empty()
                            && program.arguments[0][0] <= 0.
                        || matches!(builtin, Some(crate::shade::Builtin::Identity))
                            && program.blurs.is_empty()
                    {
                        Layer::Opacity(1.)
                    } else {
                        let (kind, reach_name) = if let Some(custom) = custom {
                            let words_start = drawing.shader_words.len() as u32;
                            drawing.shader_words.extend_from_slice(&custom.words);
                            let words = TableRange {
                                start: words_start,
                                count: custom.words.len() as u32,
                            };
                            (
                                ShaderKind::Program {
                                    id: custom.program,
                                    words,
                                },
                                if custom.reaches { "" } else { "identity" },
                            )
                        } else {
                            let kind = builtin.unwrap();
                            (ShaderKind::Builtin(kind), kind.name())
                        };
                        let reach = loom_runtime::display::effect_reach(
                            reach_name,
                            &program.arguments,
                            &program.blurs,
                            [bounds.width, bounds.height],
                        ) as f32;
                        let starts_start = drawing.shader_floats.len() as u32;
                        drawing.shader_floats.extend_from_slice(&program.starts);
                        let starts = TableRange {
                            start: starts_start,
                            count: program.starts.len() as u32,
                        };
                        let passes_start = drawing.shader_floats.len() as u32;
                        for pass in &program.blurs {
                            let [x, y, w, h] = pass.within;
                            drawing.shader_floats.extend_from_slice(&[
                                pass.radius[0],
                                pass.radius[1],
                                pass.flags as f32,
                                x,
                                y,
                                w,
                                h,
                            ]);
                        }
                        let passes = TableRange {
                            start: passes_start,
                            count: (program.blurs.len() * crate::passes::VALUES) as u32,
                        };
                        let shader_index = drawing.shaders.len() as u32;
                        drawing.shaders.push(ShaderEffect {
                            kind,
                            time: program.seconds,
                            reach,
                            arguments: program.arguments,
                            starts,
                            columns: program.columns,
                            passes,
                        });
                        Layer::Shader {
                            bounds,
                            shader: shader_index,
                        }
                    };
                    let index = drawing.layers.len() as u32;
                    drawing.layers.push(layer);
                    Command::Group {
                        layer: index,
                        children: end.checked_sub(at as u32 + 1).ok_or(Error::Group)?,
                    }
                }
                Step::Group {
                    effect: Effect::Project { matrix, anchor },
                    end,
                } => {
                    let &matrix = scene
                        .matrices
                        .get(matrix as usize)
                        .ok_or(Error::Index)?;
                    let projection = crate::turns::Projection::around(matrix.0, anchor);
                    let layer = match projection.affine() {
                        Some(flat) => Layer::Transform(flat),
                        None => Layer::Project(projection),
                    };
                    let index = drawing.layers.len() as u32;
                    drawing.layers.push(layer);
                    Command::Group {
                        layer: index,
                        children: end.checked_sub(at as u32 + 1).ok_or(Error::Group)?,
                    }
                }
                Step::Group { effect, end } => {
                    let layer = if matches!(effect, Effect::Transform(_)) && at + 2 == end as usize
                        && let Some(child) = scene.commands.get(at + 1)
                        && !particle_turns.allows(resources, child, 1., scene.backing().unwrap_or(1.))
                    {
                        Layer::Opacity(1.)
                    } else {
                        group(effect, at, viewport)?
                    };
                    let index = drawing.layers.len() as u32;
                    drawing.layers.push(layer);
                    Command::Group {
                        layer: index,
                        children: end.checked_sub(at as u32 + 1).ok_or(Error::Group)?,
                    }
                }
                Step::Shadow {
                    shell,
                    offset,
                    radius,
                    color,
                } => {
                    let index = drawing.shadows.len() as u32;
                    drawing.shadows.push(Shadow {
                        shape: shape(shell),
                        offset: offset.map(|p| p as f32),
                        blur: radius as f32,
                        spread: 0.,
                        inset: false,
                        color: packed(color, 1.),
                    });
                    Command::Shadow(index)
                }
                Step::Fill { shell, color } => drawing.quad(Quad {
                    shape: shape(shell),
                    color: packed(color, 1.),
                    ..Default::default()
                }),
                Step::Border { shell, stroke }
                    if stroke.dash.count == 0 && stroke.trim.is_none() =>
                {
                    drawing.quad(Quad {
                        shape: shape(shell),
                        border_color: packed(stroke.color, 1.),
                        border: stroke.width as f32,
                        ..Default::default()
                    })
                }
                Step::Border { shell, stroke } => {
                    match drawing.paths.border(shape(shell), stroke, &scene.dashes)? {
                        Some(Ok(command)) => command,
                        Some(Err(quad)) => drawing.quad(quad),
                        None => drawing.quad(Quad::default()),
                    }
                }
                Step::Shade { shell, gradient } => {
                    let entry = scene.gradients.get(gradient as usize).ok_or(Error::Index)?;
                    let stops = entry.stops.slice(&scene.stops).ok_or(Error::Index)?;
                    if stops.len() > 256 || drawing.stops.len() + stops.len() > 1 << 20 {
                        return Err(Error::Limit);
                    }
                    let range = TableRange {
                        start: drawing.stops.len() as u32,
                        count: stops.len() as u32,
                    };
                    drawing
                        .stops
                        .extend(stops.iter().map(|&(at, color)| ColorStop {
                            at: at as f32,
                            color: packed(color, 1.),
                        }));
                    match entry.shape {
                        GradientShape::Linear { angle } => drawing.quad(Quad {
                            shape: shape(shell),
                            gradient: Some(Gradient {
                                angle: angle as f32,
                                stops: range,
                            }),
                            ..Default::default()
                        }),
                        other => {
                            let (angle, center, radius) = match other {
                                GradientShape::Radial { center, radius } => {
                                    let size = [shell.frame.width, shell.frame.height];
                                    if size.iter().any(|&n| n <= 0.) {
                                        return Err(Error::Geometry);
                                    }
                                    let unit = |v: [f64; 2]| [v[0] / size[0], v[1] / size[1]];
                                    (0., unit(center), Some(unit(radius)))
                                }
                                GradientShape::Conic { center, angle } => (angle, center, None),
                                _ => return Err(Error::Effect),
                            };
                            let index = drawing.gradients.len() as u32;
                            drawing.gradients.push(GradientPicture {
                                shape: shape(shell),
                                gradient: Gradient {
                                    angle: angle as f32,
                                    stops: range,
                                },
                                center,
                                radius,
                            });
                            Command::GradientPicture(index)
                        }
                    }
                }
                Step::Control { kind, frame }
                    if kind != Kind::GlassWave
                        && (resources.hosted_dust(item.instance).is_some() || resources.hosted_blink(item.instance).is_some()
                            || resources.hosted_pages()
                            .binary_search_by_key(&item.instance, |h| h.instance)
                            .is_ok()
                            || resources
                                .hosted_pictures()
                                .binary_search_by_key(&item.instance, |p| p.0)
                                .is_ok()) =>
                {
                    let content = drawing.content(item.instance, item.element, frame, None);
                    if kind == Kind::Media
                        && let Some(shape) = resources.hosted_clip(drawing.content.layers.last().ok_or(Error::Index)?)?
                    {
                        let layer = drawing.layers.len() as u32;
                        drawing.layers.push(Layer::RoundedClip(shape));
                        following.push((at, content));
                        Command::Group { layer, children: 1 }
                    } else {
                        content
                    }
                }
                Step::Pixels { shell, picture, frame } => {
                    let source = scene.pixels.get(picture as usize).ok_or(Error::Index)?;
                    let pixels = Command::Pixels(drawing.pixels.len() as u32);
                    drawing.pixels.push(PixelPicture {
                        frame,
                        source: source.clone(),
                    });
                    if shell.frame == frame && shell.radii == [0.; 4] {
                        pixels
                    } else {
                        let layer = drawing.layers.len() as u32;
                        drawing.layers.push(clip(shell));
                        following.push((at, pixels));
                        Command::Group { layer, children: 1 }
                    }
                }
                Step::Control { kind: Kind::Segments, frame } => {
                    let page = resources.layout().ok_or(Error::Resource)?;
                    let (titles, _) = page.segment_titles(item.element).ok_or(Error::Resource)?;
                    if crate::scene_lens::has_segment_size(titles) {
                        return Err(Error::SegmentsGlass);
                    }
                    let list = if titles.labels.is_empty() {
                        DisplayList::default()
                    } else {
                        resources.step_fills(item.instance).ok_or(Error::Resource)?
                    };
                    if drawing.commands.len() + following.len() + list.commands.len() > MAX_COMMANDS {
                        return Err(Error::Limit);
                    }
                    let mut commands = drawing.embed(list)?.into_iter();
                    let back = page.paint(item.element).background.shown().map(|back| page.theme.rgba(back));
                    let first = if let Some(back) = titles.track(&page.theme).or(back) {
                        drawing.quad(Quad {
                            shape: BoxShape::segment(frame),
                            color: packed(back, 1.),
                            ..Quad::default()
                        })
                    } else {
                        commands.next().unwrap_or_else(|| drawing.quad(Quad::default()))
                    };
                    following.extend(commands.map(|command| (at, command)));
                    first
                }
                Step::Control {
                    kind: Kind::Scene3D,
                    frame,
                } => {
                    let index = drawing.pictures.len() as u32;
                    let handle = resources
                        .scene_picture(item.instance)
                        .ok_or(Error::Resource)?;
                    drawing.pictures.push(Picture {
                        handle,
                        time: 0.,
                        shape: resources.scene_shape(item.instance, item.element, frame)?,
                        image: frame,
                        tint: None,
                        opacity: 1.,
                        grows: 0.,
                    });
                    Command::Picture(index)
                }
                Step::Shader { shell, shader } => {
                    let program = scene.shaders.get(shader as usize).ok_or(Error::Index)?;
                    let visible_blurs: Vec<_> = program
                        .blurs
                        .iter()
                        .filter(|pass| pass.radius != [0.; 2])
                        .copied()
                        .collect();
                    let has_blurs = !visible_blurs.is_empty();
                    let inner_shell = if has_blurs {
                        Shell {
                            radii: [0.; 4],
                            ..shell
                        }
                    } else {
                        shell
                    };
                    let mut inner = Vec::new();
                    match resources.scene_picture(item.instance) {
                        Some(handle) => {
                            let index = drawing.pictures.len() as u32;
                            drawing.pictures.push(Picture {
                                handle,
                                time: 0.,
                                shape: shape(inner_shell),
                                image: inner_shell.frame,
                                tint: None,
                                opacity: 1.,
                                grows: 0.,
                            });
                            inner.push(Command::Picture(index));
                        }
                        None if program.instances.is_some() => {
                            if &*program.name == "quad"
                                && let Some(instances) = program.instances.as_deref()
                            {
                                let arg = program.arguments[0];
                                let ink = if arg[3] > 0. {
                                    arg.map(f64::from)
                                } else {
                                    [1., 1., 1., 1.]
                                };
                                let mut quads = Vec::new();
                                for instance in instances {
                                    let v = instance.values;
                                    let scale = f64::from(v[4]);
                                    let opacity = f64::from(v[6]).clamp(0., 1.);
                                    if opacity <= 0.
                                        || scale == 0.
                                        || !v[..7].iter().all(|c| c.is_finite() && f64::from(*c).abs() <= 1_000_000.)
                                    {
                                        continue;
                                    }
                                    let width = (f64::from(v[2]) * scale).abs();
                                    let height = (f64::from(v[3]) * scale).abs();
                                    if !width.is_finite()
                                        || !height.is_finite()
                                        || width <= 0.
                                        || height <= 0.
                                        || width.max(height) > 10_000_000.
                                    {
                                        continue;
                                    }
                                    let cx = inner_shell.frame.x + f64::from(v[0]);
                                    let cy = inner_shell.frame.y + f64::from(v[1]);
                                    let color = packed(ink, opacity);
                                    let angle = f64::from(v[5]);
                                    if angle == 0. {
                                        quads.push(drawing.quad(Quad {
                                            shape: BoxShape {
                                                frame: Frame {
                                                    x: cx - width / 2.,
                                                    y: cy - height / 2.,
                                                    width,
                                                    height,
                                                },
                                                radii: [0.; 4],
                                                smooth: false,
                                            },
                                            color,
                                            ..Default::default()
                                        }));
                                    } else {
                                        let (s, c) = angle.to_radians().sin_cos();
                                        let transform = crate::geometry::Affine {
                                            a: c,
                                            b: s,
                                            c: -s,
                                            d: c,
                                            tx: cx,
                                            ty: cy,
                                        };
                                        let layer = drawing.layers.len() as u32;
                                        drawing.layers.push(Layer::Transform(transform));
                                        quads.push(Command::Group { layer, children: 1 });
                                        quads.push(drawing.quad(Quad {
                                            shape: BoxShape {
                                                frame: Frame {
                                                    x: -width / 2.,
                                                    y: -height / 2.,
                                                    width,
                                                    height,
                                                },
                                                radii: [0.; 4],
                                                smooth: false,
                                            },
                                            color,
                                            ..Default::default()
                                        }));
                                    }
                                }
                                if !quads.is_empty() {
                                    let clip_layer = drawing.layers.len() as u32;
                                    drawing.layers.push(clip(inner_shell));
                                    inner.push(Command::Group {
                                        layer: clip_layer,
                                        children: quads.len() as u32,
                                    });
                                    inner.extend(quads);
                                }
                            } else if &*program.name == "atlas"
                                && let Some(lines) = resources.shader_text(item.instance)
                                && !lines.is_empty()
                            {
                                let clip_layer = drawing.layers.len() as u32;
                                drawing.layers.push(clip(inner_shell));
                                inner.push(Command::Group {
                                    layer: clip_layer,
                                    children: lines.len() as u32,
                                });
                                for &line in lines {
                                    let index = drawing.text.len() as u32;
                                    drawing.text.push(line);
                                    inner.push(Command::Text(index));
                                }
                            }
                        }
                        None => {
                            if let Some(kind) = crate::shader_fills::BuiltinFill::from_name(&program.name) {
                                let index = drawing.shader_fills.len() as u32;
                                drawing.shader_fills.push(ShaderFill {
                                    kind,
                                    shape: shape(inner_shell),
                                    time: program.seconds,
                                    arguments: program.arguments,
                                });
                                inner.push(Command::ShaderFill(index));
                            } else if &*program.name == "blob" {
                                let blob_layers = crate::shader_blob::layers(
                                    &program.arguments,
                                    program.seconds,
                                    inner_shell.frame,
                                    inner_shell.radii,
                                );
                                if !blob_layers.is_empty() {
                                    let clip_layer = drawing.layers.len() as u32;
                                    drawing.layers.push(Layer::Clip(inner_shell.frame));
                                    inner.push(Command::Group {
                                        layer: clip_layer,
                                        children: blob_layers.len() as u32,
                                    });
                                    for layer in blob_layers {
                                        inner.push(drawing.paths.push_path(
                                            &layer.verbs,
                                            &layer.coordinates,
                                            &[],
                                            crate::geometry::Affine::IDENTITY,
                                            PathStyle::Fill { even_odd: false },
                                            packed(layer.color, 1.),
                                        )?);
                                    }
                                }
                            }
                        }
                    }
                    if inner.is_empty() {
                        drawing.quad(Quad::default())
                    } else if has_blurs {
                        if drawing.commands.len() + following.len() + 1 + inner.len() > MAX_COMMANDS {
                            return Err(Error::Limit);
                        }
                        let start = drawing.shader_floats.len() as u32;
                        for pass in &visible_blurs {
                            let [x, y, w, h] = pass.within;
                            drawing.shader_floats.extend_from_slice(&[
                                pass.radius[0],
                                pass.radius[1],
                                pass.flags as f32,
                                x,
                                y,
                                w,
                                h,
                                pass.scale[0],
                                pass.scale[1],
                            ]);
                        }
                        let passes = TableRange {
                            start,
                            count: (visible_blurs.len() * (crate::passes::VALUES + 2)) as u32,
                        };
                        let blur_layer = drawing.layers.len() as u32;
                        drawing.layers.push(Layer::FillBlur {
                            shape: shape(shell),
                            passes,
                        });
                        let count = inner.len() as u32;
                        for cmd in inner {
                            following.push((at, cmd));
                        }
                        Command::Group {
                            layer: blur_layer,
                            children: count,
                        }
                    } else {
                        if drawing.commands.len() + following.len() + inner.len() > MAX_COMMANDS {
                            return Err(Error::Limit);
                        }
                        let mut commands = inner.into_iter();
                        let first = commands.next().unwrap();
                        for cmd in commands {
                            following.push((at, cmd));
                        }
                        first
                    }
                }
                Step::Path { path, frame, fits, fill, even_odd, stroke: Some(stroke) } => {
                    let data = scene.outline(path).ok_or(Error::Index)?;
                    let (command, edge) = drawing.paths.stroked(data, frame, fits, fill, even_odd, stroke, &scene.dashes)?;
                    if let Some(edge) = edge { following.push((at, edge)); }
                    command.unwrap_or_else(|| drawing.quad(Quad::default()))
                }
                Step::Path { path, frame, fits, fill, even_odd, stroke: None } => {
                    match fill {
                        Some(color) => drawing.paths.path(scene.outline(path).ok_or(Error::Index)?, frame, fits, PathStyle::Fill { even_odd }, packed(color, 1.))?,
                        None => drawing.quad(Quad::default()),
                    }
                }
                Step::Control { kind: Kind::TextField | Kind::SearchField | Kind::TokenField, frame } => {
                    match fields.at(item.instance, frame) {
                        Some(label) => drawing.content(item.instance, item.element, frame, Some(label)),
                        None => drawing.quad(Quad::default()),
                    }
                }
                Step::Content(op) => {
                    let frame = match op {
                        Op::Fill { frame, .. }
                        | Op::Stroke { frame, .. }
                        | Op::Corners { frame, .. }
                        | Op::Text { frame, .. }
                        | Op::Picture { frame, .. }
                        | Op::Vector { frame, .. } => frame,
                    };
                    drawing.content(item.instance, item.element, frame, Some(op))
                }
                Step::Backdrop { shell, filter } => {
                    let plate = plate(resources.layout(), scene, item.element, shell, &filter);
                    if filter.blurs() {
                        let edge = filter.fade().map_or(0., |fade| {
                            let edge = fade.edge.max(1.).min(shell.frame.height);
                            if fade.rises { -edge } else { edge }
                        });
                        let frost = crate::glass::Frost {
                            blur: filter.blur,
                            saturation: filter.saturation,
                            brightness: filter.brightness,
                            tone: packed(filter.tone, 1.),
                            darken: packed(filter.darken, 1.),
                            tint: packed(filter.tint, 1.),
                            edge,
                        };
                        let index = drawing.backdrops.len() as u32;
                        drawing.backdrops.push(Backdrop { shape: shape(shell), frost, plate });
                        Command::Backdrop(index)
                    } else {
                        let index = drawing.glass.len() as u32;
                        drawing.glass.push(plate);
                        Command::Glass(index)
                    }
                }
                Step::Dust {
                    specks,
                    opacity,
                    ..
                } => {
                    let specks = specks.slice(&scene.specks).ok_or(Error::Index)?;
                    if opacity <= 0. || specks.is_empty() {
                        drawing.quad(Quad::default())
                    } else {
                        if drawing.commands.len() + following.len() + specks.len() > MAX_COMMANDS {
                            return Err(Error::Limit);
                        }
                        let mut first = None;
                        for speck in specks {
                            let quad = drawing.quad(Quad {
                                shape: BoxShape {
                                    frame: Frame {
                                        x: speck.x,
                                        y: speck.y,
                                        width: speck.side,
                                        height: speck.side,
                                    },
                                    ..Default::default()
                                },
                                color: packed([1.; 4], (speck.alpha * opacity).clamp(0., 1.)),
                                ..Default::default()
                            });
                            if first.is_none() {
                                first = Some(quad);
                            } else {
                                following.push((at, quad));
                            }
                        }
                        first.unwrap_or_else(|| drawing.quad(Quad::default()))
                    }
                }
                Step::Spark {
                    art,
                    spot: [x, y],
                    scale,
                    side,
                    tint,
                    color,
                } => {
                    let centered = |width: f64, height: f64| Frame {
                        x: x - width / 2.,
                        y: y - height / 2.,
                        width,
                        height,
                    };
                    if let Some(asset) = art.and_then(|art| resources.particle_art(art)) {
                        if !(asset.size.width > 0. && asset.size.height > 0. && scale > 0.) {
                            drawing.quad(Quad::default())
                        } else {
                            let size = asset.particle_size(resources.layout(), item.element, side);
                            let frame = centered(size.width * scale, size.height * scale);
                            let index = drawing.pictures.len() as u32;
                            drawing.pictures.push(Picture {
                                handle: asset.handle,
                                time: asset.time,
                                shape: BoxShape {
                                    frame,
                                    ..Default::default()
                                },
                                image: frame,
                                tint: tint
                                    .map(|[r, g, b, _]| packed([r, g, b, 1.], 1.))
                                    .or(asset.tint),
                                opacity: color[3].clamp(0., 1.) as f32,
                                grows: asset.grows,
                            });
                            Command::Picture(index)
                        }
                    } else if side > 0. && scale > 0. {
                        let frame = centered(side * scale, side * scale);
                        drawing.quad(Quad {
                            shape: BoxShape {
                                frame,
                                radii: [(frame.width / 2.) as f32; 4],
                                ..Default::default()
                            },
                            color: packed(color, 1.),
                            ..Default::default()
                        })
                    } else {
                        drawing.quad(Quad::default())
                    }
                }
                Step::Pattern {
                    shell,
                    pattern,
                    frame,
                } => {
                    let entry = scene.patterns.get(pattern as usize).ok_or(Error::Index)?;
                    if let Some(asset) = resources.pattern_image(pattern) {
                        let tiles = entry.tiles([asset.size.width, asset.size.height], frame);
                        let opacity = if entry.blends {
                            entry.opacity.clamp(0., 1.) as f32
                        } else {
                            1.
                        };
                        if tiles.is_empty() || (entry.blends && opacity <= 0.) {
                            drawing.quad(Quad::default())
                        } else {
                            let extra = tiles.len() + usize::from(entry.blends);
                            if drawing.commands.len() + following.len() + 1 + extra > MAX_COMMANDS {
                                return Err(Error::Limit);
                            }
                            let clip_layer = drawing.layers.len() as u32;
                            drawing.layers.push(clip(shell));
                            if entry.blends {
                                let blend_layer = drawing.layers.len() as u32;
                                drawing.layers.push(Layer::Blend {
                                    mode: 8,
                                    linear: false,
                                });
                                following.push((
                                    at,
                                    Command::Group {
                                        layer: blend_layer,
                                        children: tiles.len() as u32,
                                    },
                                ));
                            }
                            for tile in tiles {
                                let index = drawing.pictures.len() as u32;
                                drawing.pictures.push(Picture {
                                    handle: asset.handle,
                                    time: asset.time,
                                    shape: BoxShape {
                                        frame: tile,
                                        ..Default::default()
                                    },
                                    image: tile,
                                    tint: asset.tint,
                                    opacity,
                                    grows: asset.grows,
                                });
                                following.push((at, Command::Picture(index)));
                            }
                            Command::Group {
                                layer: clip_layer,
                                children: extra as u32,
                            }
                        }
                    } else {
                        drawing.quad(Quad::default())
                    }
                }
                Step::RowLabel { label, frame } => {
                    let row = scene.row_labels.get(label as usize).ok_or(Error::Index)?;
                    if row.size.is_some() {
                        return Err(Error::Effect);
                    }
                    let opacity = row.opacity.clamp(0., 1.) as f32;
                    if opacity <= 0. {
                        drawing.quad(Quad::default())
                    } else if let Some(asset) = resources.row_icon(label) {
                        let mut first = None;
                        crate::placement::Placement::Fit.parts(
                            asset.size,
                            frame,
                            crate::geometry::Affine::IDENTITY,
                            1.,
                            asset.viewport,
                            |_, image| {
                                let index = drawing.pictures.len() as u32;
                                drawing.pictures.push(Picture {
                                    handle: asset.handle,
                                    time: asset.time,
                                    shape: BoxShape {
                                        frame,
                                        ..Default::default()
                                    },
                                    image,
                                    tint: asset.tint,
                                    opacity,
                                    grows: asset.grows,
                                });
                                let command = Command::Picture(index);
                                if first.is_none() {
                                    first = Some(command);
                                } else {
                                    following.push((at, command));
                                }
                            },
                        )?;
                        first.unwrap_or_else(|| drawing.quad(Quad::default()))
                    } else {
                        drawing.quad(Quad::default())
                    }
                }
                Step::Control {
                    kind: Kind::GlassWave,
                    frame,
                } => {
                    if frame.width <= 0. || frame.height <= 0. {
                        drawing.quad(Quad::default())
                    } else if let Some(wave) = scene.wave(item.instance) {
                        use loom_runtime::display::glass_wave::WavePath;
                        use loom_vectors::path::{CLOSE, CUBIC, LINE, MOVE};

                        struct WaveBuilder<'a> {
                            paths: &'a mut super::scene_masks::ScenePaths,
                            transform: crate::geometry::Affine,
                            verbs: Vec<u8>,
                            points: Vec<f32>,
                            emitted: Vec<Command>,
                            error: Option<Error>,
                        }

                        impl WavePath for WaveBuilder<'_> {
                            fn begin(&mut self, [x, y]: [f64; 2]) {
                                self.verbs.clear();
                                self.points.clear();
                                self.verbs.push(MOVE);
                                self.points.extend_from_slice(&[x as f32, y as f32]);
                            }
                            fn line(&mut self, x: f64, y: f64) {
                                self.verbs.push(LINE);
                                self.points.extend_from_slice(&[x as f32, y as f32]);
                            }
                            fn cubic(&mut self, a: [f64; 2], b: [f64; 2], end: [f64; 2]) {
                                self.verbs.push(CUBIC);
                                self.points.extend_from_slice(&[
                                    a[0] as f32,
                                    a[1] as f32,
                                    b[0] as f32,
                                    b[1] as f32,
                                    end[0] as f32,
                                    end[1] as f32,
                                ]);
                            }
                            fn shadow_fill(&mut self, alpha: f64) {
                                if self.error.is_some() {
                                    return;
                                }
                                self.verbs.push(CLOSE);
                                match self.paths.push_path(
                                    &self.verbs,
                                    &self.points,
                                    &[],
                                    self.transform,
                                    PathStyle::Fill { even_odd: false },
                                    packed([0., 0., 0., 1.], alpha),
                                ) {
                                    Ok(cmd) => self.emitted.push(cmd),
                                    Err(err) => self.error = Some(err),
                                }
                            }
                        }

                        let transform = crate::geometry::Affine {
                            tx: frame.x,
                            ty: frame.y,
                            ..crate::geometry::Affine::IDENTITY
                        };
                        let [mut first_color, mut last_color] = wave.colors;
                        first_color[3] = 1.;
                        last_color[3] = 1.;
                        let mut builder = WaveBuilder {
                            paths: &mut drawing.paths,
                            transform,
                            verbs: Vec::new(),
                            points: Vec::new(),
                            emitted: Vec::new(),
                            error: None,
                        };
                        for (i, crest) in wave.crests.iter().enumerate() {
                            if !builder.crest(wave, i, crest, frame.width, 1.) {
                                continue;
                            }
                            if let Some(err) = builder.error {
                                return Err(err);
                            }
                            builder.verbs.push(CLOSE);
                            let [from, to] = crest.range;
                            let span = (to - from).max(0.001);
                            let alpha = crest.opacity;
                            if drawing.stops.len() + 2 > 1 << 20 {
                                return Err(Error::Limit);
                            }
                            let stops = TableRange {
                                start: drawing.stops.len() as u32,
                                count: 2,
                            };
                            drawing.stops.push(ColorStop {
                                at: (-from / span) as f32,
                                color: packed(first_color, alpha),
                            });
                            drawing.stops.push(ColorStop {
                                at: ((frame.width * 2. - from) / span) as f32,
                                color: packed(last_color, alpha),
                            });
                            let cmd = builder.paths.push_path(
                                &builder.verbs,
                                &builder.points,
                                &[],
                                transform,
                                PathStyle::Fill { even_odd: false },
                                0,
                            )?;
                            if let Command::Path(path_index) = cmd {
                                builder.paths.paths[path_index as usize].gradient = Some(Gradient {
                                    angle: 90.,
                                    stops,
                                });
                            }
                            builder.emitted.push(cmd);
                        }
                        if let Some(err) = builder.error {
                            return Err(err);
                        }
                        if builder.emitted.is_empty() {
                            drawing.quad(Quad::default())
                        } else {
                            if drawing.commands.len() + following.len() + 1 + builder.emitted.len()
                                > MAX_COMMANDS
                            {
                                return Err(Error::Limit);
                            }
                            let clip_layer = drawing.layers.len() as u32;
                            drawing.layers.push(Layer::Clip(frame));
                            let children = builder.emitted.len() as u32;
                            for cmd in builder.emitted {
                                following.push((at, cmd));
                            }
                            Command::Group {
                                layer: clip_layer,
                                children,
                            }
                        }
                    } else {
                        drawing.quad(Quad::default())
                    }
                }
                Step::Control {
                    kind: kind @ (Kind::StepSlider | Kind::TimePicker | Kind::CodeField),
                    frame,
                } => {
                    let layout = resources.layout().ok_or(Error::Resource)?;
                    let list = resources.step_fills(item.instance).unwrap_or_default();
                    let mut commands = drawing.embed(list)?;
                    let node = layout.layout.tree.nodes.get(item.element as usize);
                    if kind == Kind::StepSlider && node.ok_or(Error::Index)?.has(bit::RTL) {
                        let layer = drawing.layers.len() as u32;
                        drawing.layers.push(Layer::Transform(crate::geometry::Affine {
                            a: -1.,
                            tx: 2. * frame.x + frame.width,
                            ..crate::geometry::Affine::IDENTITY
                        }));
                        let children = commands.len() as u32;
                        commands.insert(0, Command::Group { layer, children });
                    }
                    let mut commands = commands.into_iter();
                    let first = commands.next();
                    following.extend(commands.map(|command| (at, command)));
                    first.unwrap_or_else(|| drawing.quad(Quad::default()))
                }
                Step::Control {
                    kind: kind @ (Kind::PieChart | Kind::ChartLegend | Kind::ChartPreview),
                    frame,
                } => {
                    let mut commands = Vec::new();
                    if kind == Kind::PieChart
                        && let Some(layout) = resources.layout()
                        && let Some(pie) = item.pie_labels(layout, scene)
                        && !pie.particles.is_empty()
                    {
                        let origin = pie.layout.chart_frame();
                        let moved = |tx, ty| crate::geometry::Affine {
                            tx,
                            ty,
                            ..crate::geometry::Affine::IDENTITY
                        };
                        let chart = moved(frame.x + origin.x, frame.y + origin.y);
                        for particle in pie.particles {
                            let Some(asset) = resources.particle_art(particle.art) else {
                                continue;
                            };
                            for place in loom_runtime::display::pie_particle_places(
                                particle.sector,
                                [asset.size.width, asset.size.height],
                                pie.drifted,
                            ) {
                                if drawing.commands.len() + following.len() + commands.len() + 2
                                    > MAX_COMMANDS
                                {
                                    return Err(Error::Limit);
                                }
                                let rect = Frame {
                                    x: place.position[0] - place.size[0] / 2.,
                                    y: place.position[1] - place.size[1] / 2.,
                                    width: place.size[0],
                                    height: place.size[1],
                                };
                                let rotated = place.rotation != 0.;
                                let target = if rotated {
                                    rect
                                } else {
                                    Frame {
                                        x: rect.x + frame.x + origin.x,
                                        y: rect.y + frame.y + origin.y,
                                        ..rect
                                    }
                                };
                                let picture_index = drawing.pictures.len() as u32;
                                drawing.pictures.push(Picture {
                                    handle: asset.handle,
                                    time: asset.time,
                                    shape: BoxShape {
                                        frame: target,
                                        ..Default::default()
                                    },
                                    image: target,
                                    tint: asset.tint,
                                    opacity: place.alpha.clamp(0., 1.) as f32,
                                    grows: asset.grows,
                                });
                                if rotated {
                                    let (sin, cos) = place.rotation.sin_cos();
                                    let turn = crate::geometry::Affine {
                                        a: cos,
                                        b: sin,
                                        c: -sin,
                                        d: cos,
                                        tx: 0.,
                                        ty: 0.,
                                    };
                                    let t = moved(-100., -100.)
                                        .then(turn)
                                        .then(moved(100., 100.))
                                        .then(chart);
                                    let layer_index = drawing.layers.len() as u32;
                                    drawing.layers.push(Layer::Transform(t));
                                    commands.push(Command::Group {
                                        layer: layer_index,
                                        children: 1,
                                    });
                                }
                                commands.push(Command::Picture(picture_index));
                            }
                        }
                    }
                    if let Some(list) = resources.step_fills(item.instance) {
                        commands.extend(drawing.embed(list)?);
                    }
                    if drawing.commands.len() + following.len() + commands.len() > MAX_COMMANDS {
                        return Err(Error::Limit);
                    }
                    let mut commands = commands.into_iter();
                    let first = commands.next();
                    following.extend(commands.map(|command| (at, command)));
                    first.unwrap_or_else(|| drawing.quad(Quad::default()))
                }
                Step::Control { kind: Kind::Chart, .. } => {
                    if resources.previous_chart(item.instance).is_some() {
                        return Err(Error::Effect);
                    }
                    drawing.chart(
                        resources.step_fills(item.instance).ok_or(Error::Resource)?,
                        at, scene.commands.len(), &mut following,
                    )?
                }
                Step::Control { kind: Kind::Media, .. } if resources.step_fills(item.instance).is_some() => {
                    let list = resources.step_fills(item.instance).unwrap_or_default();
                    if drawing.commands.len() + following.len() + list.commands.len() > MAX_COMMANDS {
                        return Err(Error::Limit);
                    }
                    let mut commands = drawing.embed(list)?.into_iter();
                    let first = commands.next();
                    following.extend(commands.map(|command| (at, command)));
                    first.unwrap_or_else(|| drawing.quad(Quad::default()))
                }
                Step::Control {
                    kind: Kind::Media,
                    frame,
                } => drawing.content(item.instance, item.element, frame, None),
                Step::Control { kind: Kind::Particles, .. } => drawing.quad(Quad::default()),
                Step::Letters { copy, .. } => {
                    let shown = resources.letters(item.instance, copy)?;
                    if shown.lines.is_empty() {
                        drawing.quad(Quad::default())
                    } else {
                        let mut commands = Vec::with_capacity(
                            shown.lines.len() + usize::from(shown.offset != 0.),
                        );
                        if shown.offset != 0. {
                            let layer = drawing.layers.len() as u32;
                            drawing.layers.push(Layer::Transform(crate::geometry::Affine {
                                ty: shown.offset,
                                ..crate::geometry::Affine::IDENTITY
                            }));
                            commands.push(Command::Group {
                                layer,
                                children: shown.lines.len() as u32,
                            });
                        }
                        for &line in shown.lines {
                            let index = drawing.text.len() as u32;
                            drawing.text.push(if let Some(tint) = shown.tint {
                                TextLine {
                                    tint: Some(tint),
                                    ..line
                                }
                            } else {
                                line
                            });
                            commands.push(Command::Text(index));
                        }
                        if drawing.commands.len() + following.len() + commands.len() > MAX_COMMANDS {
                            return Err(Error::Limit);
                        }
                        let mut commands = commands.into_iter();
                        let first = commands.next();
                        following.extend(commands.map(|command| (at, command)));
                        first.unwrap_or_else(|| drawing.quad(Quad::default()))
                    }
                }
                _ => return Err(Error::Effect),
            };
            drawing.commands.push(cmd);
        }
        drawing.mark_whole(false);
        if !preceding.is_empty()
            || !following.is_empty()
            || !extra_stencils.is_empty()
            || scene
                .masks
                .iter()
                .any(|mask| matches!(mask, loom_runtime::display::MaskOperand::Path { .. }))
        {
            drawing.paths.apply(
                scene,
                &mut drawing.commands,
                &mut drawing.layers,
                &preceding,
                &following,
                &extra_stencils,
            )?;
        }
        drawing
            .list()
            .validate_layers(drawing.content.layers.len())?;
        if !drawing.pixels.is_empty() && !drawing.layers.is_empty() {
            drawing.place_pixels()?;
        }
        Ok(drawing)
    }

    fn place_pixels(&mut self) -> Result<(), Error> {
        use crate::geometry::Affine;

        for (at, &cmd) in self.commands.iter().enumerate().rev() {
            let Command::Group { layer, children } = cmd else {
                continue;
            };
            let (Layer::Transform(t) | Layer::Place(t)) = self.layers[layer as usize] else {
                continue;
            };
            if t == Affine::IDENTITY || !t.straight() {
                continue;
            }
            let group = &self.commands[at + 1..][..children as usize];
            if !group.iter().all(|&child| match child {
                Command::Pixels(_) => true,
                Command::Group { layer, .. } => {
                    matches!(self.layers[layer as usize], Layer::Transform(t) | Layer::Place(t) if t == Affine::IDENTITY)
                }
                _ => false,
            }) {
                continue;
            }
            for &child in group {
                if let Command::Pixels(i) = child {
                    let picture = &mut self.pixels[i as usize];
                    picture.frame = t.bounds(picture.frame);
                    if !frame_ok(picture.frame) {
                        return Err(Error::Geometry);
                    }
                }
            }
            self.layers[layer as usize] = Layer::Transform(Affine::IDENTITY);
        }
        Ok(())
    }

    fn push_program(&mut self, bytes: Vec<u8>) -> Result<TableRange, Error> {
        if self.programs.len() + bytes.len() > 64 << 20 {
            return Err(Error::Limit);
        }
        let start = self.programs.len() as u32;
        let count = bytes.len() as u32;
        self.programs.extend_from_slice(&bytes);
        Ok(TableRange { start, count })
    }

    fn glass_group(
        &mut self,
        ctx: &GlassGroupContext<'_>,
        at: usize,
        index: usize,
        joined: &mut Vec<usize>,
        preceding: &mut Vec<(usize, Command)>,
    ) -> Result<(), Error> {
        let GlassGroupContext {
            scene,
            layout,
            anchors,
            viewport,
            scale,
            active,
        } = *ctx;
        let (range, spacing) = scene.glass_groups[index];
        let Some(limit) = at
            .checked_add(range.count as usize)
            .filter(|&last| last <= scene.commands.len())
        else {
            return Ok(());
        };
        if !(spacing.is_finite() && spacing > 0.) {
            return Ok(());
        }
        let mut panels = Vec::new();
        let mut starts = Vec::new();
        let mut transforms: Vec<(usize, crate::geometry::Affine)> = Vec::new();
        let mut blocked = Vec::<u32>::new();
        let mut common = None;
        let mut nested = index + 1;
        let mut cursor = at;
        let is_blocked = |element: u32, blocked: &[u32]| {
            if blocked.is_empty() {
                return false;
            }
            if blocked.contains(&element) {
                return true;
            }
            let Some(layout) = layout else { return false };
            let nodes = &layout.layout.tree.nodes;
            let mut current = nodes.get(element as usize).map_or(u32::MAX, |n| n.parent);
            for _ in 0..nodes.len() {
                if blocked.contains(&current) {
                    return true;
                }
                let Some(node) = nodes.get(current as usize) else {
                    return false;
                };
                current = node.parent;
            }
            false
        };
        while cursor < limit {
            while transforms.last().is_some_and(|(last, _)| *last <= cursor) {
                transforms.pop();
            }
            while scene
                .glass_groups
                .get(nested)
                .is_some_and(|(r, _)| (r.start as usize) < cursor)
            {
                nested += 1;
            }
            if let Some(&(sub, _)) = scene
                .glass_groups
                .get(nested)
                .filter(|(r, _)| r.start as usize == cursor)
            {
                let Some(end) = cursor
                    .checked_add(sub.count as usize)
                    .filter(|&end| end <= limit)
                else {
                    return Ok(());
                };
                nested += 1;
                if sub.count > 0 {
                    cursor = end;
                }
                continue;
            }
            let t = transforms
                .last()
                .map_or(crate::geometry::Affine::IDENTITY, |v| v.1);
            let Some(command) = scene.commands.get(cursor) else {
                return Ok(());
            };
            if is_blocked(command.element, &blocked) {
                if let Step::Group { end, .. } = command.step {
                    if end as usize <= cursor || end as usize > limit {
                        return Ok(());
                    }
                    cursor = end as usize;
                } else {
                    cursor += 1;
                }
                continue;
            }
            if let Step::Group {
                effect: Effect::Transform(tr),
                end,
            } = command.step
            {
                if end as usize <= cursor || end as usize > limit {
                    return Ok(());
                }
                let next = crate::geometry::Affine {
                    a: tr.a,
                    b: tr.b,
                    c: tr.c,
                    d: tr.d,
                    tx: tr.tx,
                    ty: tr.ty,
                };
                transforms.push((end as usize, next.then(t)));
                cursor += 1;
                continue;
            }
            let Ok(i) = scene
                .glass
                .binary_search_by_key(&(cursor as u32), |(r, _)| r.start)
            else {
                if matches!(command.step, Step::Group { .. }) {
                    return Ok(());
                }
                if matches!(
                    command.step,
                    Step::Fill { .. }
                        | Step::Shade { .. }
                        | Step::Shadow { .. }
                        | Step::Path { fill: Some(_), .. }
                        | Step::Path {
                            stroke: Some(_),
                            ..
                        }
                ) {
                    if layout.is_none() {
                        return Ok(());
                    }
                    blocked.push(command.element);
                }
                cursor += 1;
                continue;
            };
            let (g_range, style) = scene.glass[i];
            let Some(last) = (g_range.count > 0)
                .then(|| cursor.checked_add(g_range.count as usize))
                .flatten()
                .filter(|&v| v <= limit)
            else {
                return Ok(());
            };
            let is_segment = scene.commands.get(last).is_some_and(|next| {
                next.element == command.element
                    && matches!(next.step, Step::Control { kind: Kind::Segments, .. })
            }) && layout
                .and_then(|p| p.segment_titles(command.element))
                .is_some_and(|(titles, _)| crate::scene_lens::has_segment_size(titles));
            if !style.lens
                || style.baked
                || style.clip
                || is_segment
                || !t.straight()
            {
                if let Some(layout) = layout
                    && !layout.layout.tree.children(command.element).is_empty()
                {
                    blocked.push(command.element);
                }
                cursor = last;
                continue;
            }
            if panels.len() >= 16 {
                break;
            }
            let Some(slice) = scene.commands.get(cursor..last) else {
                return Ok(());
            };
            let Some(panel) = slice.iter().enumerate().find_map(|(offset, c)| match c.step {
                Step::Fill { shell, .. } => Some(crate::scene_lens::Panel::rounded(
                    t, shell.frame, style.radius.unwrap_or(shell.radii[0]),
                )),
                Step::Path { frame, path, .. } => Some(crate::scene_lens::Panel {
                    frame: t.bounds(anchors.frame(cursor + offset, frame)),
                    radius: 0.,
                    stretch: [1.; 2],
                    path: Some(scene.paths.get(path as usize)?.text()?.as_ref()),
                }),
                _ => None,
            }) else {
                return Ok(());
            };
            panels.push(panel);
            starts.push(cursor);
            common.get_or_insert(style);
            cursor = last;
        }
        if panels.len() < 2 {
            return Ok(());
        }
        let Some(style) = common else {
            return Ok(());
        };
        let tint = if style.clear {
            style.tint
        } else {
            scene.glass_tint(style)
        };
        if let Some(bytes) = crate::scene_lens::group_program(
            style, tint, &panels, spacing, viewport, scale, 1., active, 1.,
        ) {
            let program = self.push_program(bytes)?;
            let idx = self.glass.len() as u32;
            self.glass.push(Glass {
                shadow: false,
                frost: None,
                program,
                panel: Quad::default(),
            });
            preceding.push((at, Command::Glass(idx)));
            joined.extend(starts);
            joined.sort_unstable();
        }
        Ok(())
    }

    fn mark_whole(&mut self, next: bool) {
        self.whole_quads.resize(self.quads.len(), self.is_whole);
        self.whole_layers.resize(self.layers.len(), self.is_whole);
        self.is_whole = next;
    }

    fn quad(&mut self, quad: Quad) -> Command {
        let at = self.quads.len() as u32;
        self.quads.push(quad);
        Command::Quad(at)
    }

    fn content(
        &mut self,
        instance: u32,
        element: u32,
        frame: Frame,
        op: Option<Op>,
    ) -> Command {
        let start = self.content.layers.len() as u32;
        self.content.layers.push(DisplayLayer {
            instance,
            element,
            frame,
            clip: UNCUT,
            opacity: 1.,
            ops: self.content.ops.len() as u32,
        });
        self.content.ops.extend(op);
        Command::Layers(TableRange { start, count: 1 })
    }

    pub fn list(&self) -> DisplayList<'_> {
        DisplayList {
            commands: &self.commands,
            paths: &self.paths.paths,
            verbs: &self.paths.verbs,
            coordinates: &self.paths.coordinates,
            dashes: &self.paths.dashes,
            layers: &self.layers,
            quads: &self.quads,
            whole: crate::list::Whole { quads: &self.whole_quads, layers: &self.whole_layers },
            shadows: &self.shadows,
            glass: &self.glass,
            backdrops: &self.backdrops,
            programs: &self.programs,
            pictures: &self.pictures,
            shader_fills: &self.shader_fills,
            text: &self.text,
            pixels: &self.pixels,
            gradients: &self.gradients,
            stops: &self.stops,
            shaders: &self.shaders,
            shader_floats: &self.shader_floats,
            shader_words: &self.shader_words,
            ..Default::default()
        }
    }

    pub fn frame<'a>(&'a self, frame: RuntimeFrame<'a>) -> RuntimeFrame<'a> {
        RuntimeFrame {
            display: &self.content,
            resources: frame.resources,
        }
    }
}
