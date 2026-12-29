#[path = "chart_steps.rs"]
mod chart_steps;
#[path = "code_fills.rs"]
mod code_fills;
#[path = "host_layers.rs"]
mod host_layers;
#[path = "pie_labels.rs"]
mod pie_labels;
pub use pie_labels::PieTotal;
#[path = "segment_fills.rs"]
mod segment_fills;
#[path = "time_fills.rs"]
mod time_fills;
use loom_runtime::{
    controls::step_slider::{self, Geometry, StepSlider},
    layout::{box_model::Size, style::flag, tree::bit},
};

use crate::{
    Frame, Kind,
    list::{BoxShape, Command, DisplayList, Error, MAX_COMMANDS, Quad, TextLine},
    page_images::PageImages,
    runtime::{Snapshot, packed},
};
use loom_runtime::{display::{Step, ThumbGlass, ThumbLook}, model::Value};

#[derive(Default)]
pub struct StepFills {
    pub(crate) previous: Option<(Box<StepFills>, f64)>,
    chart_overlay: usize,
    commands: Vec<Command>,
    quads: Vec<Quad>,
    text: Vec<TextLine>,
    layers: Vec<crate::list::Layer>,
    paths: Vec<crate::list::Path>,
    shadows: Vec<crate::list::Shadow>,
    stops: Vec<crate::list::ColorStop>,
    verbs: Vec<u8>,
    coordinates: Vec<f32>,
    pictures: Vec<crate::list::Picture>,
    pub glass: Option<ThumbGlass>,
}

pub struct Label {
    pub block: u32,
    pub width: f64,
    pub height: f64,
    pub ascent: f64,
}

impl StepFills {
    pub fn raised_thumb(&self) -> Option<(ThumbGlass, DisplayList<'_>)> {
        let commands = self.commands.last_chunk::<1>()?;
        Some((self.glass?, DisplayList { commands, ..self.list() }))
    }

    pub fn list(&self) -> DisplayList<'_> {
        let below = self.commands.len() - usize::from(self.glass.is_some() && !self.commands.is_empty());
        DisplayList {
            commands: &self.commands[..below],
            quads: &self.quads,
            text: &self.text,
            layers: &self.layers,
            paths: &self.paths,
            shadows: &self.shadows,
            stops: &self.stops,
            verbs: &self.verbs,
            coordinates: &self.coordinates,
            pictures: &self.pictures,
            ..Default::default()
        }
    }

    fn pill(&mut self, frame: Frame, color: u32) {
        self.rect(frame, color, (frame.height / 2.) as f32);
    }

    fn rect(&mut self, frame: Frame, color: u32, radius: f32) {
        self.commands.push(Command::Quad(self.quads.len() as u32));
        self.quads.push(Quad {
            shape: BoxShape {
                frame,
                radii: [radius; 4],
                smooth: false,
            },
            color,
            ..Default::default()
        });
    }

    fn label(&mut self, label: Label, x: f64, y: f64, tint: u32) {
        self.label_faded(label, x, y, Some(tint), 1.);
    }

    fn label_faded(&mut self, label: Label, x: f64, y: f64, tint: Option<u32>, opacity: f32) {
        self.commands.push(Command::Text(self.text.len() as u32));
        self.text.push(TextLine {
            block: label.block,
            line: 0,
            x: x as f32,
            baseline: (y + label.ascent) as f32,
            scale: 1.,
            opacity,
            tint,
        });
    }
    pub fn chart_error(frame: Frame, label: Label, tint: u32) -> Self {
        let mut drawing = Self::default();
        let width = (label.width + 2.).ceil().min(frame.width - 32.);
        let height = (label.height + 2.).ceil();
        let x = frame.x + ((frame.width - width) / 2.).floor() + 0.5;
        let y = frame.y + ((frame.height - height) / 2.).floor() + 0.5;
        drawing.label(label, x, y, tint);
        drawing
    }

    pub fn prepare(
        items: &mut Vec<(u32, Self)>,
        page: &Snapshot<'_, '_>,
        mut line: impl FnMut(&str, f32, f32) -> Result<Label, Error>,
    ) -> Result<(), Error> {
        Self::prepare_pictured(items, page, &PageImages::default(), |_, text, size, weight| line(text, size, weight))
    }

    pub(crate) fn pictures(
        page: &Snapshot<'_, '_>,
        instance: u32,
    ) -> Result<Vec<(usize, String)>, Error> {
        let item = page.session.instances().get(instance as usize).ok_or(Error::Index)?;
        let props = item.properties.slice(page.session.properties()).ok_or(Error::Index)?;
        let choices = props.iter().rev().find(|p| p.key == 65 && p.action.is_none());
        let values = page.session.values();
        let options = step_slider::options(values, choices.map_or(Value::Null, |p| p.value));
        let mut names = Vec::new();
        for (index, option) in options.map_err(|_| Error::Index)?.enumerate() {
            let image = option.map_err(|_| Error::Index)?.image;
            if image != Value::Null {
                let name = values.text(image).map_err(|_| Error::Index)?;
                if !name.is_empty() {
                    names.push((index, name.to_string()));
                }
            }
        }
        Ok(names)
    }

    pub fn prepare_pictured(
        items: &mut Vec<(u32, Self)>,
        page: &Snapshot<'_, '_>,
        images: &PageImages,
        mut line: impl FnMut(Kind, &str, f32, f32) -> Result<Label, Error>,
    ) -> Result<(), Error> {
        items.clear();
        let Some(scene) = page.display.drawing() else {
            return Ok(());
        };
        let mut budget = MAX_COMMANDS;
        let values = page.session.values();
        for cmd in &scene.commands {
            let Step::Control {
                kind: kind @ (Kind::StepSlider | Kind::TimePicker),
                frame,
            } = cmd.step
            else {
                continue;
            };
            let mut line = |text: &str, size: f32, weight: f32| line(kind, text, size, weight);
            page.layout
                .layout
                .tree
                .nodes
                .get(cmd.element as usize)
                .ok_or(Error::Index)?;
            let item = page
                .session
                .instances()
                .get(cmd.instance as usize)
                .ok_or(Error::Index)?;
            let props = item
                .properties
                .slice(page.session.properties())
                .ok_or(Error::Index)?;
            let prop = |key| {
                props
                    .iter()
                    .rev()
                    .find(|p| p.key == key && p.action.is_none())
                    .map_or(Value::Null, |p| p.value)
            };
            if kind == Kind::TimePicker {
                let disabled = values.truth(prop(58)).map_err(|_| Error::Index)?;
                let clock = Self::time(page, prop(66), disabled, page.layout.time_field(cmd.instance), frame, &mut line)?;
                budget = budget.checked_sub(clock.commands.len()).ok_or(Error::Limit)?;
                items.push((cmd.instance, clock));
                continue;
            }
            let Value::List(range) = prop(65) else {
                continue;
            };
            let titles = values.list(range).map_err(|_| Error::Index)?;
            budget = budget.checked_sub(titles.len() + 2).ok_or(Error::Limit)?;
            let value = props
                .iter()
                .rev()
                .find(|p| matches!(p.key, 30 | 37) && p.action.is_none())
                .and_then(|p| values.double(p.value))
                .unwrap_or(0.);

            budget = budget
                .checked_sub(titles.len().saturating_mul(3) + 3)
                .ok_or(Error::Limit)?;
            items.push((
                cmd.instance,
                Self::steps(
                    page,
                    cmd.element,
                    frame,
                    prop(65),
                    prop(66),
                    prop(154),
                    value,
                    page.display.thumb(item.identity),
                    images,
                    &mut line,
                )?,
            ));
        }
        Ok(())
    }
}
impl StepFills {
    pub fn steps(
        page: &Snapshot<'_, '_>,
        element: u32,
        frame: Frame,
        choices: Value,
        markers: Value,
        off_tint: Value,
        value: f64,
        thumb: Option<ThumbLook>,
        images: &PageImages,
        line: &mut impl FnMut(&str, f32, f32) -> Result<Label, Error>,
    ) -> Result<Self, Error> {
        let mut drawing = Self::default();
        let values = page.session.values();
        let options = step_slider::options(values, choices).map_err(|_| Error::Index)?;
        let count = options.len();
        if count == 0 {
            return Ok(drawing);
        }
        let theme = &page.layout.theme;
        let paint = page.layout.paint(element);
        let accent = packed(theme.color(paint.tint, "accent"), 1.);
        let off = match off_tint {
            Value::String(id) => values
                .string(id)
                .ok()
                .and_then(|name| theme.resolve_color(name)),
            _ => None,
        };
        let gray = packed(off.unwrap_or_else(|| theme.token("secondary")), 1.);
        let text_ink = packed(theme.token("text"), 1.);
        let secondary = packed(theme.token("secondary"), 1.);
        let card = packed(theme.token("card"), 1.);
        let border = packed(theme.token("separator"), 1.);
        let layout = &page.layout.layout;
        let style = layout.tree.style(element);
        let titled = style.has(flag::TITLED);
        let mut marker_labels = Vec::new();
        let mut marker_widths = Vec::new();
        if let Some(sizes) = step_slider::markers(values, markers).map_err(|_| Error::Index)? {
            for size in sizes {
                let label = line("A", size as f32, 400.)?;
                marker_widths.push(label.width.ceil());
                marker_labels.push(label);
            }
        }
        let track = Geometry::new(
            Size {
                width: frame.width,
                height: frame.height,
            },
            count,
            style.padding,
            titled,
            &marker_widths,
            layout.scale,
        );
        let rtl = layout.tree.n(element).has(bit::RTL);
        let place = |r: Frame| Frame {
            x: frame.x
                + if rtl {
                    frame.width - r.x - r.width
                } else {
                    r.x
                },
            y: frame.y + r.y,
            ..r
        };
        let position = thumb.map_or_else(|| StepSlider::index(value, count) as f64, |thumb| thumb.position);
        drawing.glass = thumb.and_then(|thumb| thumb.glass).map(|glass| ThumbGlass { frame: place(glass.frame), ..glass });
        let knob = track.thumb(position);
        let bar = track.line();
        let split = knob.x + knob.width * 0.5;
        drawing.rect(
            place(Frame {
                width: split - bar.x,
                ..bar
            }),
            accent,
            0.,
        );
        drawing.rect(
            place(Frame {
                x: split,
                width: bar.x + bar.width - split,
                ..bar
            }),
            gray,
            0.,
        );
        for i in track.marks() {
            drawing.rect(place(track.square(i)), card, 0.);
        }
        for i in track.marks() {
            drawing.pill(
                place(track.dot(i)),
                if Geometry::passed(i, position) {
                    accent
                } else {
                    gray
                },
            );
        }
        for (index, label) in marker_labels.into_iter().enumerate() {
            let size = Size {
                width: label.width.ceil(),
                height: label.height,
            };
            let target = place(track.marker(index, size));
            drawing.label(label, target.x, target.y, text_ink);
        }
        if titled && track.per > 0. {
            let mut next = 0;
            let mut previous = None;
            let last = step_slider::options(values, choices).map_err(|_| Error::Index)?.last();
            let last = last.transpose().map_err(|_| Error::Index)?;
            let read = |value| match value {
                Value::Null => Ok(Default::default()),
                value => values.text(value).map_err(|_| Error::Index),
            };
            let icon = |i, image: &str| {
                let size = || images.segment_icons.get(&(element, i)).map_or(Size::default(), |a| a.size);
                (!image.is_empty()).then(size)
            };
            for (i, option) in options.enumerate() {
                if i < next && i + 1 != count {
                    continue;
                }
                let option = option.map_err(|_| Error::Index)?;
                let (text, image) = (read(option.title)?, read(option.image)?);
                if text.is_empty() && image.is_empty() {
                    continue;
                }
                next = i.saturating_add(track.stride());
                let label = line(if text.is_empty() { "\u{200b}" } else { &text }, 12., 400.)?;
                let size = Size {
                    width: label.width.ceil(),
                    height: label.height,
                };
                let asset = images.segment_icons.get(&(element, i));
                let (title, image) = if count == 1 {
                    (track.caption(size), None)
                } else {
                    let mut room = None;
                    if i + 2 == count
                        && let Some((before, last)) = previous.zip(last)
                    {
                        let (text, image) = (read(last.title)?, read(last.image)?);
                        if !text.is_empty() || !image.is_empty() {
                            let label = line(if text.is_empty() { "\u{200b}" } else { &text }, 12., 400.)?;
                            let size = Size { width: label.width.ceil(), height: label.height };
                            let end = track.title(i + 1, size, icon(i + 1, &image), None);
                            room = Some(Geometry::title_room(before, end));
                        }
                    }
                    track.title(i, size, icon(i, &image), room)
                };
                previous = Some(title);
                if title.width <= 0. && image.is_none_or(|image| image.width <= 0.) {
                    continue;
                }
                if let Some((asset, image)) = asset.zip(image.map(place))
                    && image.width > 0.
                    && image.height > 0.
                {
                    let mut placed = crate::placement::ImageDrawing::default();
                    placed.prepare(
                        crate::list::Picture {
                            handle: asset.handle,
                            time: asset.time,
                            shape: BoxShape {
                                frame: image,
                                ..Default::default()
                            },
                            image,
                            tint: asset.tint,
                            opacity: 1.,
                            grows: asset.grows,
                        },
                        crate::placement::Placement::Fit,
                        asset.size,
                        crate::geometry::Affine::IDENTITY,
                        layout.scale,
                        asset.viewport,
                    )?;
                    for &picture in placed.list().pictures {
                        drawing.commands.push(Command::Picture(drawing.pictures.len() as u32));
                        drawing.pictures.push(picture);
                    }
                }
                let target = place(title);
                drawing.label(label, target.x, target.y, secondary);
            }
        }
        drawing.pill(place(knob), 0xffffffff);
        if let Some(q) = drawing.quads.last_mut() {
            q.border = 0.5;
            q.border_color = border
        }
        Ok(drawing)
    }
}

#[test]
fn chart_error_centers_the_padded_line_on_half_points() {
    let frame = Frame { x: 34., y: 406., width: 412., height: 338. };
    let label = Label { block: 1, width: 245.25, height: 16., ascent: 12. };
    let drawn = StepFills::chart_error(frame, label, 0x8e8e93ff);
    assert_eq!(drawn.text.len(), 1);
    assert_eq!((drawn.text[0].x, drawn.text[0].baseline), (116.5, 578.5));
    assert_eq!(drawn.text[0].tint, Some(0x8e8e93ff));
}
