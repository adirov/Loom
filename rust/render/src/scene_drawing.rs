use crate::list::*;
use crate::runtime::{Display, DisplayLayer, Op, RuntimeFrame, packed};
use crate::{Frame, TableRange};
use loom_runtime::display::{Effect, GradientShape, MaskKind, Mixing, Scene, Shell, Step};
use loom_runtime::layout::tree::Kind;

#[derive(Default)]
pub struct SceneDrawing {
    pub content: Display,
    commands: Vec<Command>,
    paths: super::scene_masks::ScenePaths,
    quads: Vec<Quad>,
    layers: Vec<Layer>,
    pictures: Vec<Picture>,
    pixels: Vec<PixelPicture>,
    shadows: Vec<Shadow>,
    glass: Vec<Glass>,
    programs: Vec<u8>,
    gradients: Vec<GradientPicture>,
    stops: Vec<ColorStop>,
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

fn group(effect: Effect, start: usize, viewport: Frame) -> Result<Layer, Error> {
    Ok(match effect {
        Effect::Clip(shell) => clip(shell),
        Effect::Composite(bounds) => Layer::Composite(bounds),
        Effect::Opacity(alpha) => Layer::Opacity(alpha as f32),
        Effect::Blur(radius) => Layer::Blur(radius as f32),
        Effect::Transform(t) => Layer::Transform(crate::geometry::Affine {
            a: t.a,
            b: t.b,
            c: t.c,
            d: t.d,
            tx: t.tx,
            ty: t.ty,
        }),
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
        if scene.guarded || !scene.missing.is_empty() {
            return Err(Error::Effect);
        }
        let fields = super::scene_content::FieldLabels::read(scene, display)?;
        let mut drawing = Self::default();
        let mut following = Vec::new();
        let mut anchors = super::scene_strokes::PathAnchors::default();
        let mut glass_index = 0usize;
        let mut skip_glass_until = 0usize;
        let mut baked_rim: Option<(usize, BoxShape, f64, bool)> = None;
        for (at, item) in scene.commands.iter().enumerate() {
            let step = anchors.place(at, item, resources.layout(), display);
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
                let lens = style.lens && scene.allows_lenses();
                let baked = style.baked && scene.allows_lenses();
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
                    for command in &scene.commands[at..end] {
                        match command.step {
                            Step::Shadow { .. } => shadow = true,
                            Step::Fill { shell, color } => {
                                panel.shape = shape(shell);
                                panel.color = packed(color, 1.);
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
                    let program = if lens {
                        if drawing.programs.is_empty() {
                            drawing.programs.push(0);
                        }
                        TableRange { start: 0, count: 1 }
                    } else {
                        TableRange::default()
                    };
                    let index = drawing.glass.len() as u32;
                    drawing.glass.push(Glass {
                        shadow,
                        frost,
                        program,
                        panel,
                    });
                    drawing.commands.push(Command::Glass(index));
                    skip_glass_until = end;
                    continue;
                }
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
                Step::Group { effect, end } => {
                    let layer = group(effect, at, viewport)?;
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
                Step::Path { path, frame, fits, fill, even_odd, stroke: Some(stroke) } => {
                    let data = scene.outline(path).ok_or(Error::Index)?;
                    let (command, edge) = drawing.paths.stroked(data, frame, fits, fill, even_odd, stroke)?;
                    if let Some(edge) = edge { following.push((at, edge)); }
                    command
                }
                Step::Path { path, frame, fits, fill, even_odd, stroke: None } => {
                    match fill {
                        Some(color) => drawing.paths.path(scene.outline(path).ok_or(Error::Index)?, frame, fits, PathStyle::Fill { even_odd }, packed(color, 1.))?,
                        None => drawing.quad(Quad::default()),
                    }
                }
                Step::Control { kind: Kind::TextField | Kind::SearchField | Kind::TokenField, frame } => {
                    let label = fields.at(item.instance, frame).ok_or(Error::Resource)?;
                    drawing.content(item.instance, item.element, frame, viewport, Some(label))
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
                    drawing.content(item.instance, item.element, frame, viewport, Some(op))
                }
                Step::Control {
                    kind: Kind::Media,
                    frame,
                } => drawing.content(item.instance, item.element, frame, viewport, None),
                _ => return Err(Error::Effect),
            };
            drawing.commands.push(cmd);
        }
        if !following.is_empty() || scene.masks.iter().any(|mask| matches!(mask, loom_runtime::display::MaskOperand::Path { .. })) {
            drawing.paths.apply(scene, &mut drawing.commands, &mut drawing.layers, &following)?;
        }
        drawing
            .list()
            .validate_layers(drawing.content.layers.len())?;
        Ok(drawing)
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
        clip: Frame,
        op: Option<Op>,
    ) -> Command {
        let start = self.content.layers.len() as u32;
        self.content.layers.push(DisplayLayer {
            instance,
            element,
            frame,
            clip,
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
            layers: &self.layers,
            quads: &self.quads,
            shadows: &self.shadows,
            glass: &self.glass,
            programs: &self.programs,
            pictures: &self.pictures,
            pixels: &self.pixels,
            gradients: &self.gradients,
            stops: &self.stops,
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
