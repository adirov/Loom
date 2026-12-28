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
        let mut extra_stencils: Vec<(usize, Vec<Command>)> = Vec::new();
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
                Step::Backdrop { shell, filter } => {
                    let panel = filter.covered(shell, false).map_or(
                        Quad {
                            shape: shape(shell),
                            ..Default::default()
                        },
                        |(cover, color)| Quad {
                            shape: shape(cover),
                            color: packed(color, 1.),
                            ..Default::default()
                        },
                    );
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
                        let index = drawing.glass.len() as u32;
                        drawing.glass.push(Glass {
                            shadow: false,
                            frost: Some(frost),
                            program: TableRange::default(),
                            panel,
                        });
                        Command::Glass(index)
                    } else if panel.color & 255 != 0 {
                        drawing.quad(panel)
                    } else {
                        drawing.quad(Quad::default())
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
                    if let Some(art) = art {
                        let asset = resources.particle_art(art).ok_or(Error::Resource)?;
                        if !(asset.size.width > 0. && asset.size.height > 0. && scale > 0.) {
                            drawing.quad(Quad::default())
                        } else {
                            let frame = centered(asset.size.width * scale, asset.size.height * scale);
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
                Step::Control {
                    kind: Kind::Media,
                    frame,
                } => drawing.content(item.instance, item.element, frame, viewport, None),
                _ => return Err(Error::Effect),
            };
            drawing.commands.push(cmd);
        }
        if !following.is_empty()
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
                &following,
                &extra_stencils,
            )?;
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
            dashes: &self.paths.dashes,
            layers: &self.layers,
            quads: &self.quads,
            shadows: &self.shadows,
            glass: &self.glass,
            programs: &self.programs,
            pictures: &self.pictures,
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
