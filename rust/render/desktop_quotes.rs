use super::{
    Error, TableRange,
    resources::{Face, Row, ShapedText, Span},
};
use loom_render::{
    Frame,
    inline::Band,
    list::TextLine,
    page_text::{QuoteBox, TextOutput, TextRequest},
    runtime::{Rgba, Size, Theme, packed},
    text::{Value, Values},
};

const HEADER_BAR: f64 = 22.;

#[derive(PartialEq)]
pub(super) struct Quote<'a> {
    id: &'a str,
    color: Rgba,
    space: f64,
    code: bool,
    header: Option<&'a str>,
    link: Option<&'a str>,
}

impl<'a> Quote<'a> {
    pub(super) fn read(
        v: Values<'a>,
        value: Value,
        theme: &mut Theme,
        mut missing: impl FnMut(&str, &str) -> Result<(), Error>,
    ) -> Result<Option<Self>, Error> {
        let Value::Record(id) = value else {
            return Ok(None);
        };
        let (keys, fields) = v.record(id).map_err(|_| Error::Index)?;
        let mut quote = Self {
            id: "",
            color: {
                let ink = theme.ink("accent", false);
                theme.color(ink, "accent")
            },
            space: 4.,
            code: false,
            header: None,
            link: None,
        };
        for (&key, &value) in keys.iter().zip(fields) {
            if value == Value::Null {
                continue;
            }
            let name = v.string(key).map_err(|_| Error::Index)?;
            let string = || match value {
                Value::String(index) => v.string(index).map_err(|_| Error::Index),
                _ => Err(Error::Resource),
            };
            match name {
                "id" => quote.id = string()?,
                "color" => {
                    let ink = theme.ink(string()?, false);
                    quote.color = theme.color(ink, "accent");
                }
                "space" => {
                    if let Some(n) = v.double(value).filter(|n| n.is_finite()) {
                        quote.space = n.clamp(0., 40.);
                    }
                }
                "code" => quote.code = v.truth(value).map_err(|_| Error::Index)?,
                "header" => quote.header = Some(string()?),
                "link" => quote.link = Some(string()?).filter(|link| !link.is_empty()),
                "collapsible" => {}
                _ => missing("quote", name)?,
            }
        }
        Ok(Some(quote))
    }

    pub(super) fn inset(&self) -> f64 {
        self.space * 2. + 20.
    }

    fn title(&self, font: Face<'_>) -> Result<Option<ShapedText>, Error> {
        let Some(header) = self.header.filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let face = Face {
            weight: 500.,
            color: packed(self.color, 1.),
            flags: font.flags & !7,
            ..font
        };
        let bytes = TableRange {
            start: 0,
            count: header.len().try_into().map_err(|_| Error::Limit)?,
        };
        let span = Span {
            bytes,
            face,
            kern: 0.,
            gap: 0.,
            attachment: None,
        };
        ShapedText::prepare(header, face, &[span], &[Row { bytes, cut: None }]).map(Some)
    }

    pub(super) fn layout(
        &self,
        block: &ShapedText,
        font: Face<'_>,
        line_height: f64,
        spacing: f64,
    ) -> Result<Layout<'a>, Error> {
        let header = self.title(font)?;
        let header_height = if self.header.is_some() { 20. } else { 0. };
        let mut widths = Vec::new();
        let [ascent, descent] = block.measure_lines(&mut widths)?;
        let mut width = 0_f64;
        if let Some(title) = &header {
            width = title.measured_line(0, false)?.width.ceil();
        }
        for row in &widths {
            width = width.max(row.width.ceil());
        }
        width += self.inset();
        let mut height = self.space + spacing + header_height;
        let mut bands = Vec::with_capacity(widths.len());
        for _ in &widths {
            let mut baseline = (height + line_height - spacing * 2.).floor();
            if !bands.is_empty() {
                height += spacing;
                baseline += spacing;
            }
            bands.push(Band {
                origin: [self.space * 2., baseline],
                ascent,
                descent,
            });
            height += line_height;
        }
        height += self.space * 1.5 + spacing;
        Ok(Layout {
            size: Size {
                width: width.ceil(),
                height,
            },
            header,
            bands,
            width,
            line_height,
            header_height,
            space: self.space,
            color: self.color,
            code: self.code,
            link: self.link,
        })
    }
}

pub(super) struct Layout<'a> {
    pub size: Size,
    pub header: Option<ShapedText>,
    bands: Vec<Band>,
    width: f64,
    line_height: f64,
    header_height: f64,
    space: f64,
    color: Rgba,
    code: bool,
    pub link: Option<&'a str>,
}

impl Layout<'_> {
    pub(super) fn bands(&self, request: &TextRequest<'_>) -> Vec<Band> {
        let [x, y] = request.block_origin(self.size);
        let moved = |band: &Band| Band { origin: [band.origin[0] + x, band.origin[1] + y], ..*band };
        self.bands.iter().map(moved).collect()
    }

    fn frame(&self, x: f64, bands: &[Band]) -> Option<Frame> {
        let y = bands.first()?.origin[1] - self.line_height - self.header_height;
        let height = bands.last()?.origin[1] + self.space * 2. - y;
        Some(Frame { x, y, width: self.width, height })
    }

    pub(super) fn link_header(&self, request: &TextRequest<'_>, bands: &[Band]) -> Option<Frame> {
        self.header.as_ref().and(self.link)?;
        let frame = self.frame(request.block_origin(self.size)[0], bands)?;
        Some(Frame { height: HEADER_BAR, ..frame })
    }

    pub(super) fn place(
        &self,
        request: &TextRequest<'_>,
        block: &ShapedText,
        output: &mut TextOutput<'_>,
    ) -> Result<Vec<Band>, Error> {
        let bands = self.bands(request);
        let [x, y] = request.block_origin(self.size);
        let Some(frame) = self.frame(x, &bands) else {
            return Ok(bands);
        };
        output.quote(QuoteBox {
            frame,
            color: packed(self.color, 1.),
            fill: packed(self.color, if self.code { 0.25 } else { 0.1 }),
            header: self.header.as_ref().map(|_| packed(self.color, 0.2)),
        })?;
        if let Some(title) = &self.header {
            let mut widths = Vec::new();
            let [up, down] = title.measure_lines(&mut widths)?;
            let baseline = ((HEADER_BAR - (up + down).ceil()) / 2.).floor() - 1. + up.ceil();
            output.line(line(title.handle(), 0, [x + 8., frame.y + baseline]))?;
        }
        for (index, band) in bands.iter().enumerate() {
            output.line(line(block.handle(), index as u32, band.origin))?;
        }
        output.fit(
            Frame {
                x,
                y,
                width: self.size.width,
                height: self.size.height,
            },
            bands
                .iter()
                .map(|b| (b.origin[1] - b.ascent, b.origin[1] + b.descent)),
        );
        Ok(bands)
    }
}

fn line(block: u32, line: u32, [x, y]: [f64; 2]) -> TextLine {
    TextLine {
        block,
        line,
        x: x as f32,
        baseline: y as f32,
        scale: 1.,
        opacity: 1.,
        tint: None,
    }
}

#[cfg(all(test, feature = "capture"))]
mod tests {
    use super::*;

    #[test]
    fn quoted_paragraph_reserves_header_and_closing_space() {
        crate::desktop::text::tests::install_bundled();
        let face = Face {
            family: ".SystemUIFont",
            size: 14.,
            weight: 400.,
            flags: 0,
            color: 0xff,
        };
        let quote = Quote {
            id: "q",
            color: [0., 0., 1., 1.],
            space: 4.,
            code: true,
            header: Some("Swift"),
            link: None,
        };
        let text = Quote {
            header: Some("i"),
            ..quote
        }
        .title(face)
        .unwrap()
        .unwrap();
        let layout = quote.layout(&text, face, 16., 2.).unwrap();
        assert_eq!(layout.size.height, 50.);
        let title = layout.header.unwrap().measured_line(0, false).unwrap();
        assert_eq!(layout.size.width, title.width.ceil() + 28.);
        assert_eq!(layout.bands[0].origin, [8., 38.]);
    }
}
