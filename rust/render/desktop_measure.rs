use super::{desktop_rows, face, resources};
use loom_render::{
    Frame,
    page_font::PageFont,
    page_text::{FieldLines, TextPlace, TextRequest, requested, requested_with_font},
    runtime::{Align, Size, Theme},
    text::{
        AccessHost, DrawsSymbol, EvaluatedProperty, ImageItem, InstanceId, Session, ShownText, TextAnswer, TextHost,
        TextItem, TextLink, TextPress, TextQueries, TextSpot, TextStyles, Value, Values,
    },
};
use std::collections::HashMap;

const KEPT: usize = 1 << 16;
const PLAIN: f64 = 13.;

#[derive(Clone, Copy)]
struct Shape {
    broke: Option<bool>,
    baseline: f64,
}

pub struct DesktopMeasurer {
    paragraphs: resources::Paragraphs,
    pictures: resources::NamedPictures,
    theme: Theme,
    scale: f64,
    shapes: HashMap<InstanceId, Shape>,
}

impl AccessHost for DesktopMeasurer {}

impl DesktopMeasurer {
    pub fn new(scale: f64) -> Self {
        Self {
            paragraphs: Default::default(),
            pictures: Default::default(),
            theme: Theme::standard(false),
            scale,
            shapes: HashMap::new(),
        }
    }

    pub fn proof_image_size(name: &str, dark: bool) -> Option<Size> {
        let mut pictures = resources::NamedPictures::default();
        pictures.proof_appearance = Some(dark);
        pictures.natural(name, None)
    }

    pub fn proof_draws_symbol(name: &str, dark: bool) -> bool {
        let mut pictures = resources::NamedPictures::default();
        pictures.proof_appearance = Some(dark);
        resources::NamedPictures::is_symbol(name) && pictures.natural(name, Some((16., 400.))).is_some()
    }

    pub fn proof(&mut self, dark: bool) {
        self.pictures.proof_appearance = Some(dark);
    }

    fn laid<'a>(
        &mut self,
        request: &TextRequest<'a>,
        field: Option<FieldLines>,
    ) -> Option<desktop_rows::Laid<'a>> {
        let Self {
            paragraphs,
            pictures,
            theme,
            scale,
            ..
        } = self;
        desktop_rows::lay(
            paragraphs,
            desktop_rows::Flow::Drawn,
            request,
            theme,
            field,
            |rows| pictures.answer_inline(rows, *scale),
            |_, _| Ok(()),
        )
        .ok()
    }

    fn lay(
        &mut self,
        request: &TextRequest<'_>,
        width: f64,
        field: Option<FieldLines>,
    ) -> Option<(Size, Shape)> {
        let laid = self.laid(request, field)?;
        if field.is_some() {
            let height = laid.rows.len().max(1) as f64 * laid.grid.advance();
            return Some((Size { width, height }, Shape {
                broke: Some(laid.rows.len() > 1),
                baseline: laid.grid.baseline(0),
            }));
        }
        let mut widths = Vec::new();
        let size = laid.measured(&mut widths, width).ok()?.answer(true).size;
        let cut = laid.rows.last().is_some_and(|row| {
            let end = (row.bytes.start + row.bytes.count) as usize;
            row.cut.is_some()
                || request
                    .text
                    .get(end..)
                    .is_some_and(|rest| !rest.is_empty() && rest != "\n")
        });
        let shape = Shape {
            broke: (!request.text.is_empty()).then_some(cut || laid.rows.len() > 1),
            baseline: laid.grid.baseline(0),
        };
        Some((size, shape))
    }

    fn face<T>(
        &self,
        session: &Session<'_>,
        instance: u32,
        visit: impl FnOnce(resources::Face<'_>) -> Option<T>,
    ) -> Option<T> {
        let item = session.instances().get(instance as usize)?;
        let props = item.properties.slice(session.properties())?;
        requested(
            session,
            instance,
            props,
            String::new(),
            Value::Null,
            place(0.),
            |request| visit(face(&request).ok()?),
        )
        .ok()?
    }
}

pub(super) fn place(width: f64) -> TextPlace {
    TextPlace {
        inner: Frame {
            width,
            ..Default::default()
        },
        color: [0., 0., 0., 1.],
        suffix: None,
        alignment: Align::Start,
        natural: false,
        indents_from_right: false,
        uncovered: 0.,
        marked: None,
        reveal: None,
    }
}

fn symbol(values: Values<'_>, props: &[EvaluatedProperty]) -> Option<(f64, Option<f32>)> {
    let value = props
        .iter()
        .rev()
        .find(|p| p.key == 270 && p.action.is_none())?
        .value;
    loom_render::page_font::symbol(values, value)
}

impl DesktopMeasurer {
    fn label_width(&mut self, label: &str, size: f32, weight: f32) -> Option<f64> {
        let face = resources::Face { family: ".SystemUIFont", size, weight, flags: 0, color: 255 };
        let clusters = self.paragraphs.clusters(label, face, 0., true).ok()?;
        Some(clusters.iter().map(|c| f64::from(c.advance)).sum::<f64>().ceil())
    }

    fn at_spot<T>(
        &mut self,
        spot: TextSpot,
        session: &Session<'_>,
        read: impl FnOnce(&desktop_rows::Laid<'_>, &TextRequest<'_>) -> Result<T, super::Error>,
    ) -> Option<T> {
        let item = session.instances().get(spot.instance as usize)?;
        let place = TextPlace {
            inner: spot.inner,
            color: spot.color,
            suffix: None,
            alignment: spot.align,
            natural: spot.natural,
            indents_from_right: spot.indents_from_right,
            uncovered: spot.uncovered,
            marked: None,
            reveal: None,
        };
        let props = item.properties.slice(session.properties())?;
        requested(session, spot.instance, props, spot.text, spot.spans, place, |request| {
            let laid = self.laid(&request, None)?;
            read(&laid, &request).ok()
        })
        .ok()?
    }

    fn linked<T>(
        &mut self,
        spot: TextSpot,
        session: &Session<'_>,
        read: impl FnOnce(&desktop_rows::Laid<'_>, &TextRequest<'_>) -> Result<T, super::Error>,
    ) -> Option<T> {
        let read = |laid: &desktop_rows::Laid<'_>, request: &TextRequest<'_>| {
            (request.spans != Value::Null).then(|| read(laid, request)).transpose()
        };
        self.at_spot(spot, session, read)?
    }
}

impl TextHost for DesktopMeasurer {
    fn text_queries(&self) -> Option<TextQueries> {
        Some(super::desktop_queries::answer)
    }

    fn symbols(&self) -> Option<DrawsSymbol> {
        Some(Self::proof_draws_symbol)
    }

    fn set_text_styles(&mut self, styles: Option<&TextStyles>) {
        super::desktop_text::set_styles(styles);
    }

    fn marker_width(&mut self, size: f32) -> Option<f64> {
        self.label_width("A", size, 400.)
    }

    fn segment_width(&mut self, label: &str, size: f32) -> Option<f64> {
        self.label_width(label, size, 500.)
    }

    fn line_size(&mut self, text: &str, size: f32, weight: f32, room: Option<f64>) -> Option<Size> {
        let label = super::desktop_steps::lines(&mut Vec::new(), &mut self.paragraphs)(text, size, weight, room).ok()?;
        Some(Size { width: label.width, height: label.height })
    }

    fn weighted_width(&mut self, label: &str, size: f32, weight: &str) -> Option<f64> {
        self.label_width(label, size, if weight == "semibold" { 600. } else { 400. })
    }

    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        let face = resources::Face {
            family: ".SystemUIFont",
            size: PLAIN as f32,
            weight: 400.,
            flags: 0,
            color: 255,
        };
        let width = self
            .paragraphs
            .clusters(item.text, face, 0., true)
            .map_or(0., |clusters| {
                clusters.iter().map(|c| f64::from(c.advance)).sum::<f64>()
            });
        let height = face
            .metrics()
            .map_or(0., |m| (f64::from(m.ascent) + f64::from(m.descent)).floor());
        TextAnswer {
            size: Size {
                width: width.ceil(),
                height,
            },
            reusable: true,
        }
    }

    fn text_lines(&mut self, item: TextItem<'_>, width: f64, session: &Session<'_>) -> Option<(f64, usize)> {
        let props = session.instances().get(item.instance as usize)?.properties.slice(session.properties())?;
        let own = PageFont::local(props, session.values()).ok()?;
        requested_with_font(session, item.instance, &[], own, item.text.to_owned(), Value::Null, place(width), |request| {
            let laid = self.laid(&request, None)?;
            let size = laid.measured(&mut Vec::new(), width).ok()?.answer(true).size;
            Some((size.width, laid.rows.len()))
        })
        .ok()?
    }

    fn icon_size(&mut self, name: &str) -> Option<Size> {
        self.pictures.natural(name, None).filter(|s| s.width > 0. && s.height > 0.)
    }

    fn image(&mut self, name: &str) -> Size {
        self.pictures.natural(name, None).unwrap_or(Size {
            width: PLAIN + 4.,
            height: PLAIN + 4.,
        })
    }

    fn field_prompt(
        &mut self,
        item: TextItem<'_>,
        width: f64,
        session: &Session<'_>,
        props: &[EvaluatedProperty],
    ) -> Option<TextAnswer> {
        if session.instances().get(item.instance as usize)?.kind == loom_render::Kind::TokenField as u8 {
            let face = resources::Face { family: ".SystemUIFont", size: 14., weight: 400., flags: 0, color: 255 };
            let clusters = self.paragraphs.clusters(item.text, face, 0., true).ok()?;
            let width = clusters.iter().map(|c| f64::from(c.advance)).sum::<f64>().ceil();
            return Some(TextAnswer { size: Size { width, height: 22. }, reusable: false });
        }
        Some(self.page_text(item, width, session, props, Value::Null, None))
    }

    fn page_text(
        &mut self,
        item: TextItem<'_>,
        width: f64,
        session: &Session<'_>,
        props: &[EvaluatedProperty],
        spans: Value,
        _: Option<bool>,
    ) -> TextAnswer {
        let answer = requested(
            session,
            item.instance,
            props,
            item.text.to_owned(),
            spans,
            place(width.max(0.)),
            |request| {
                let kind = session.instances().get(item.instance as usize)?.kind;
                let field = FieldLines::measured_placeholder(kind, item.line_limit);
                let (size, shape) = self.lay(&request, width.max(0.), field)?;
                if field.is_some() {
                    return Some(size);
                }
                if self.shapes.len() >= KEPT {
                    self.shapes.clear();
                }
                self.shapes.insert(request.identity, shape);
                Some(size)
            },
        );
        match answer {
            Ok(Some(size)) => TextAnswer {
                size,
                reusable: true,
            },
            _ => self.text(item, width),
        }
    }

    fn page_image(&mut self, item: ImageItem<'_>, session: &Session<'_>) -> Size {
        let ImageItem {
            name,
            width,
            height,
            instance,
        } = item;
        if width.is_none() && height.is_none() && !name.is_empty() {
            let props = session
                .instances()
                .get(instance as usize)
                .and_then(|i| i.properties.slice(session.properties()))
                .unwrap_or_default();
            let look = symbol(session.values(), props).map(|(size, weight)| {
                let weight = weight
                    .or_else(|| self.face(session, instance, |face| Some(face.weight)))
                    .unwrap_or(400.);
                (size, weight)
            });
            if let Some(size) = self.pictures.natural(name, look) {
                let mark = loom_render::page_paint::checkmark_name(session.values(), props)
                    .and_then(|name| self.pictures.natural(name, None));
                return loom_render::placement::checkbox_size(size, mark);
            }
        }
        let side = || {
            self.face(session, instance, |face| Some(f64::from(face.size)))
                .unwrap_or(PLAIN)
                + 4.
        };
        Size {
            width: width.or(height).unwrap_or_else(side),
            height: height.or(width).unwrap_or_else(side),
        }
    }

    fn text_press(&mut self, spot: TextSpot, session: &Session<'_>) -> Option<TextPress> {
        let at = [spot.point.x, spot.point.y];
        self.linked(spot, session, |laid, request| laid.press_at(request, at))?
    }

    fn link_frames(&mut self, spot: TextSpot, links: &[TextLink], session: &Session<'_>) -> Vec<Option<Frame>> {
        self.linked(spot, session, |laid, request| laid.link_frames(request, links))
            .unwrap_or_else(|| vec![None; links.len()])
    }

    fn shown_text(&mut self, spot: TextSpot, session: &Session<'_>) -> Option<ShownText> {
        self.at_spot(spot, session, |laid, request| {
            Ok(ShownText { letters: laid.shown_letters(request)?, text: request.text.to_string() })
        })
    }

    fn text_broke(&mut self, element: InstanceId) -> Option<bool> {
        self.shapes.get(&element)?.broke
    }

    fn first_baseline(&mut self, element: InstanceId) -> Option<f64> {
        self.shapes.get(&element).map(|shape| shape.baseline)
    }

    fn field_baseline(&mut self, session: &Session<'_>, instance: u32, height: f64) -> Option<f64> {
        self.face(session, instance, |face| {
            let metrics = face.metrics().ok()?;
            let baseline = f64::from(metrics.ascent).round();
            let line = (baseline + f64::from(metrics.descent)).ceil();
            Some((height - line) / 2. + baseline)
        })
    }
}
