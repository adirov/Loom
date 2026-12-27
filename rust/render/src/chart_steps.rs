use super::{Error, Frame, Label, MAX_COMMANDS, Snapshot, StepFills, packed};
use crate::{
    TableRange,
    geometry::Affine,
    list::{ColorStop, Command, Gradient, Layer, Path, PathStyle},
};
use loom_runtime::display::ChartSource;

impl StepFills {
    fn chart_colors(snapshot: &Snapshot<'_, '_>, colors: &[String]) -> Vec<u32> {
        let theme = &snapshot.layout.theme;
        let fallback = [
            0x3497edff, 0xf34c44ff, 0x4bd964ff, 0xfac737ff, 0xaf52deff, 0xff9500ff, 0x30b0c7ff,
            0xff2d55ff,
        ];
        colors
            .iter()
            .enumerate()
            .map(|(i, s)| {
                theme
                    .resolve_color(s)
                    .map_or(fallback[i % 8], |color| packed(color, 1.))
            })
            .collect()
    }

    pub fn step_preview(
        source: &ChartSource<'_>,
        snapshot: &Snapshot<'_, '_>,
        frame: Frame,
    ) -> Result<Option<Self>, Error> {
        use crate::list::{BoxShape, Shadow};
        let area = Frame {
            x: frame.x + 16.,
            y: frame.y + 1.,
            width: frame.width - 32.,
            height: frame.height - 2.,
        };
        let theme = &snapshot.layout.theme;
        let dark = theme.dark;
        let Some(preview) = source
            .stroke_preview(area, snapshot.layout.layout.scale.max(1.), dark)
            .map_err(|_| Error::Index)?
        else {
            return Ok(None);
        };
        let mut drawing = Self::default();
        let colors = Self::chart_colors(snapshot, &preview.colors);
        for (index, points) in preview.strokes {
            if let Some(&color) = colors.get(index) {
                drawing.chart_line(
                    area,
                    points.iter().map(|p| (p.x, p.y)),
                    color,
                    source.mitered_stroke(),
                    true,
                )?;
            }
        }
        let glass = preview.glass;
        let radius: f32 = if glass { 9. } else { 6. };
        let fitted = |width: f64| radius.min((width.min(area.height).max(0.) * 0.5) as f32);
        let lo = area.width * preview.lower;
        let hi = area.width * preview.upper;
        let mut tint = theme.token("track");
        tint[3] = if glass { 0.64 } else { 0.4 };
        let tint = packed(tint, 1.);
        drawing.rect(
            Frame {
                width: lo + 10.,
                ..area
            },
            tint,
            fitted(lo + 10.),
        );
        drawing.rect(
            Frame {
                x: area.x + hi - 10.,
                width: area.width - hi + 10.,
                ..area
            },
            tint,
            fitted(area.width - hi + 10.),
        );
        drawing.chart_clip(Layer::RoundedClip(BoxShape {
            frame: area,
            radii: [radius; 4],
            smooth: false,
        }));
        let selection = Frame {
            x: area.x + lo,
            width: (hi - lo).max(0.),
            ..area
        };
        drawing.rect(selection, 0, fitted(selection.width));
        if let Some(border) = drawing.quads.last_mut() {
            border.border = 1.5;
            border.border_color = if dark { 0x354659ff } else { 0xcad4deff };
        }
        let (width, height, round) = if glass {
            (8., (area.height - 8.).max(0.), 4.)
        } else {
            (2., 16., 1.)
        };
        let y = area.y + ((area.height - height) * 0.5).floor();
        for x in [selection.x + 4., selection.x + selection.width - 4. - width] {
            let handle = Frame {
                x,
                y,
                width,
                height,
            };
            if glass {
                drawing
                    .commands
                    .push(Command::Shadow(drawing.shadows.len() as u32));
                drawing.shadows.push(Shadow {
                    shape: BoxShape {
                        frame: handle,
                        radii: [round; 4],
                        smooth: false,
                    },
                    offset: [0., 0.5],
                    blur: 1.5,
                    spread: 0.,
                    inset: false,
                    color: packed([0., 0., 0., if dark { 0.35 } else { 0.18 }], 1.),
                });
            }
            let color = if !glass {
                0xffffffff
            } else if dark {
                0x00000057
            } else {
                0xfffffff0
            };
            drawing.rect(handle, color, round);
            if glass && let Some(rim) = drawing.quads.last_mut() {
                rim.border = 0.5;
                rim.border_color = if dark { 0xffffff33 } else { 0x0000001a };
            }
        }
        Ok(Some(drawing))
    }

    fn chart_line(
        &mut self,
        area: Frame,
        points: impl ExactSizeIterator<Item = (f64, f64)>,
        color: u32,
        mitered: bool,
        preview: bool,
    ) -> Result<(), Error> {
        self.chart_path(
            area,
            points,
            color,
            PathStyle::Stroke {
                width: if preview && !mitered { 1. } else { 2. },
                miter: 10.,
                cap: u32::from(!mitered),
                join: u32::from(!mitered),
                dash: TableRange::default(),
            },
            None,
        )
    }

    fn chart_path(
        &mut self,
        area: Frame,
        points: impl ExactSizeIterator<Item = (f64, f64)>,
        color: u32,
        style: PathStyle,
        gradient: Option<Gradient>,
    ) -> Result<(), Error> {
        let closed = matches!(style, PathStyle::Fill { .. });
        if points.len() < 2 {
            return Ok(());
        }
        if points.len().saturating_add(usize::from(closed))
            > MAX_COMMANDS.saturating_sub(self.verbs.len())
        {
            return Err(Error::Limit);
        }
        let count = points.len() as u32;
        self.commands.push(Command::Path(self.paths.len() as u32));
        self.paths.push(Path {
            verbs: TableRange {
                start: self.verbs.len() as u32,
                count: count + u32::from(closed),
            },
            coordinates: TableRange {
                start: self.coordinates.len() as u32,
                count: count * 2,
            },
            transform: Affine::IDENTITY,
            color,
            gradient,
            style,
        });
        for (index, (x, y)) in points.enumerate() {
            self.verbs.push(u8::from(index != 0));
            self.coordinates
                .extend([(area.x + x) as f32, (area.y + y) as f32]);
        }
        if closed {
            self.verbs.push(4);
        }
        Ok(())
    }

    fn chart_clip(&mut self, clip: Layer) {
        if !self.commands.is_empty() {
            self.commands.insert(
                0,
                Command::Group {
                    layer: self.layers.len() as u32,
                    children: self.commands.len() as u32,
                },
            );
            self.layers.push(clip);
        }
    }

    pub fn step_chart(
        source: &ChartSource<'_>,
        snapshot: &Snapshot<'_, '_>,
        frame: Frame,
        mut line: impl FnMut(&str, f32, f32) -> Result<Label, Error>,
    ) -> Result<Option<Self>, Error> {
        let theme = &snapshot.layout.theme;
        let scale = snapshot.layout.layout.scale.max(1.);
        let Some(chart) = source
            .stroke_chart(frame, scale, theme.dark)
            .map_err(|_| Error::Index)?
        else {
            return Ok(None);
        };
        let mut drawing = Self::default();
        let area = chart.plot;
        let secondary = packed(theme.token("secondary"), 1.);
        let colors = Self::chart_colors(snapshot, &chart.colors);
        let fill_alpha = source.area_fill_alpha();
        let paths = chart.strokes.len() * if fill_alpha.is_some() { 2 } else { 1 };
        if paths + chart.vertical.len() * 2 + chart.horizontal.len() + 5 > MAX_COMMANDS {
            return Err(Error::Limit);
        }
        if let Some(alpha) = fill_alpha {
            for (index, points) in chart.strokes.iter().rev() {
                let (Some(&color), [first, .., last]) = (colors.get(*index), points.as_slice())
                else {
                    continue;
                };
                let top = points.iter().map(|p| p.y).fold(area.height, f64::min);
                if top >= area.height {
                    continue;
                }
                let opacity = alpha * (1. - top.max(0.) / area.height);
                let rgb = color & 0xffffff00;
                let gradient = Gradient {
                    angle: 180.,
                    stops: TableRange {
                        start: drawing.stops.len() as u32,
                        count: 2,
                    },
                };
                drawing.stops.extend([
                    ColorStop {
                        at: 0.,
                        color: rgb | (f64::from(color & 255) * opacity).round() as u32,
                    },
                    ColorStop { at: 1., color: rgb },
                ]);
                let floor = [(last.x, area.height), (first.x, area.height)];
                let outline = (0..points.len() + 2).map(|i| {
                    if i < points.len() {
                        (points[i].x, points[i].y)
                    } else {
                        floor[i - points.len()]
                    }
                });
                drawing.chart_path(
                    area,
                    outline,
                    color,
                    PathStyle::Fill { even_odd: false },
                    Some(gradient),
                )?;
            }
        }
        for (index, points) in chart.strokes {
            if let Some(&color) = colors.get(index) {
                drawing.chart_line(
                    area,
                    points.iter().map(|p| (p.x, p.y)),
                    color,
                    source.mitered_stroke(),
                    false,
                )?;
            }
        }
        drawing.chart_clip(Layer::Clip(Frame {
            x: area.x - 16.,
            y: area.y - 1.,
            width: area.width + 32.,
            height: area.height + 2.,
        }));
        let (grid, baseline) = if source.mitered_stroke() && !chart.dual_axis {
            let bar = if theme.dark { 0xbacce173 } else { 0x25252933 };
            (bar, bar)
        } else if theme.dark {
            (0x8596ab33, 0xbacce173)
        } else {
            (0x182d3b1a, 0x182d3b59)
        };
        let pixel = 1. / scale;
        let end = area.y + area.height;
        let strip = |y| Frame {
            x: area.x,
            y: y - pixel / 2.,
            width: area.width,
            height: pixel,
        };
        for &(y, _, right, _) in &chart.vertical {
            let y = (y * scale).ceil() / scale;
            if !right && y < end - 2. && y >= area.y - pixel {
                drawing.rect(strip(y), grid, 0.);
            }
        }
        drawing.rect(strip(end), baseline, 0.);
        for (y, value, right, series) in &chart.vertical {
            if *y < area.y || *y > end {
                continue;
            }
            let label = line(value, 11., 400.)?;
            let tint = series
                .and_then(|i| colors.get(i).copied())
                .unwrap_or(secondary);
            let x = area.x
                + if *right {
                    area.width - (label.width + 2.).ceil()
                } else {
                    0.
                };
            drawing.label(label, x + 0.5, y - 18.5, tint);
        }
        for (x, value) in &chart.horizontal {
            let label = line(value, 11., 400.)?;
            let x = x - (label.width + 2.).ceil() + 1.5;
            drawing.label(label, x, end + 6.5, secondary);
        }
        if !chart.title.is_empty() {
            let label = line(&chart.title, 14., 700.)?;
            let x = frame.x + ((frame.width - (label.width + 2.).ceil()) * 0.5).floor() + 0.5;
            let y = frame.y
                + ((40. - (label.height + (label.height * 0.12).floor() + 2.).ceil()) * 0.5)
                    .floor()
                - 0.5;
            drawing.label(label, x, y, packed(theme.token("text"), 1.));
        }
        if let Some((value, glass)) = chart.zoom {
            let label = line(&value, 12., 600.)?;
            let button = Frame {
                x: frame.x + 12.,
                y: frame.y + 7.,
                width: (label.width + 2.).ceil() + 20.,
                height: 26.,
            };
            if glass {
                let (fill, rim) = if theme.dark {
                    (0xffffff1f, 0xffffff29)
                } else {
                    (0x0000000f, 0x00000014)
                };
                drawing.rect(button, fill, 13.);
                if let Some(quad) = drawing.quads.last_mut() {
                    quad.border = 1.;
                    quad.border_color = rim;
                }
            }
            let tint = packed(theme.token(if glass { "text" } else { "accent" }), 1.);
            let height = (label.height + (label.height * 0.12).floor() + 2.).ceil();
            let y = button.y + ((button.height - height) * 0.5).floor() + 0.5;
            drawing.label(label, button.x + 10.5, y, tint);
        }
        Ok(Some(drawing))
    }

    pub fn chart_legend(
        source: &ChartSource<'_>,
        snapshot: &Snapshot<'_, '_>,
        frame: Frame,
        mut measure: impl FnMut(&str) -> Result<f64, Error>,
        mut line: impl FnMut(&str, f32, f32) -> Result<Label, Error>,
    ) -> Result<Option<Self>, Error> {
        use crate::list::{ColorStop, Gradient};
        use loom_runtime::layout::legend::{self, Shown};
        if frame.width <= 1. {
            return Ok(None);
        }
        let theme = &snapshot.layout.theme;
        let dark = theme.dark;
        let Some(legend) = source.chart_legend(dark).map_err(|_| Error::Index)? else {
            return Ok(None);
        };
        let mut names: Vec<String> = Vec::with_capacity(legend.chips.len());
        let mut raw_colors: Vec<String> = Vec::with_capacity(legend.chips.len());
        let mut active = Vec::with_capacity(legend.chips.len());
        let mut counts = Vec::with_capacity(legend.chips.len());
        for chip in legend.chips {
            counts.push(chip.title.chars().count() as u32);
            names.push(chip.title);
            raw_colors.push(chip.color);
            active.push(chip.active);
        }
        let colors = Self::chart_colors(snapshot, &raw_colors);
        let fitted_text = |name: &str, shown: Shown| -> String {
            match shown {
                Shown::Whole => name.to_owned(),
                Shown::Prefix(n) => {
                    let mut text: String = name.chars().take(n as usize).collect();
                    text.push('…');
                    text
                }
                Shown::Nothing => String::new(),
            }
        };
        let mut failed = None;
        let (placed, _) = legend::chips(&counts, frame.width, |index, shown| {
            if failed.is_some() {
                return 0.;
            }
            let text = fitted_text(&names[index], shown);
            match measure(&text) {
                Ok(width) => width,
                Err(error) => {
                    failed = Some(error);
                    0.
                }
            }
        });
        if let Some(error) = failed {
            return Err(error);
        }
        let mut drawing = Self::default();
        let glass = legend.glass;
        let opaque = |color: u32, alpha: f64| {
            (color & 0xffffff00) | (alpha.clamp(0., 1.) * 255.).round() as u32
        };
        for ((chip, name), (&color, &is_on)) in placed
            .into_iter()
            .zip(&names)
            .zip(colors.iter().zip(&active))
        {
            let rect = Frame {
                x: frame.x + chip.frame.x,
                y: frame.y + chip.frame.y,
                width: chip.frame.width,
                height: chip.frame.height,
            };
            let radius = if glass {
                (rect.height * 0.5) as f32
            } else {
                6.
            }
            .min((rect.width.min(rect.height).max(0.) * 0.5) as f32);
            let border = if glass || !is_on { 1. } else { 0. };
            let border_color = if glass {
                if is_on {
                    packed([1., 1., 1., if dark { 0.22 } else { 0.38 }], 1.)
                } else {
                    opaque(color, 0.55)
                }
            } else {
                color
            };
            drawing.rect(rect, if is_on { color } else { 0 }, radius);
            if let Some(quad) = drawing.quads.last_mut() {
                quad.border = border;
                quad.border_color = border_color;
            }
            if glass && is_on {
                let sheen = Frame {
                    x: rect.x + 1.,
                    y: rect.y + 1.,
                    width: (rect.width - 2.).max(0.),
                    height: (rect.height - 2.).max(0.),
                };
                let sheen_radius = (((rect.height - 2.) * 0.5) as f32)
                    .min((sheen.width.min(sheen.height).max(0.) * 0.5) as f32);
                let start = drawing.stops.len() as u32;
                drawing.stops.extend([
                    ColorStop {
                        at: 0.,
                        color: packed([1., 1., 1., 0.24], 1.),
                    },
                    ColorStop {
                        at: 0.6,
                        color: 0xffffff00,
                    },
                    ColorStop {
                        at: 1.,
                        color: 0xffffff00,
                    },
                ]);
                drawing.rect(sheen, 0, sheen_radius);
                if let Some(quad) = drawing.quads.last_mut() {
                    quad.gradient = Some(Gradient {
                        angle: 180.,
                        stops: TableRange { start, count: 3 },
                    });
                }
            }
            let shown = fitted_text(name, chip.shown);
            let title = if is_on {
                format!("✓ {shown}")
            } else {
                shown
            };
            if !title.is_empty() {
                let label = line(&title, 14., 500.)?;
                let width = (label.width + 2.).ceil();
                let height = (label.height + (label.height * 0.12).floor() + 2.).ceil();
                let x = rect.x + ((rect.width - width) * 0.5).floor() + 0.5;
                let y = rect.y + ((rect.height - height) * 0.5).floor() + 0.5;
                drawing.label(label, x, y, if is_on { 0xffffffff } else { color });
            }
        }
        Ok(Some(drawing))
    }
}
