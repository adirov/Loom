use super::{Error, FirstLineIndent, LineGrid, MeasuredLine, ShapedText, TableRange, TextAnswer};
use loom_render::{
    inline::Band,
    list::{MAX_COMMANDS, TextLine},
    runtime::{Align, Size},
    text::{TextAlignment, TextFlow, place_lines},
};

pub struct Measured<'a> {
    block: &'a ShapedText,
    pub(in crate::desktop) size: Size,
    pub(in crate::desktop) reach: f64,
    flow: TextFlow<'a>,
    ascent: f64,
    descent: f64,
}

impl ShapedText {
    pub fn layout<'a>(
        &'a self,
        storage: &'a mut Vec<MeasuredLine>,
        max_width: f64,
        grid: LineGrid,
        indent: FirstLineIndent,
        indent_first: bool,
    ) -> Result<Measured<'a>, Error> {
        if max_width.is_nan()
            || max_width < 0.
            || !grid.advance().is_finite()
            || !grid.baseline(0).is_finite()
            || !indent.width().is_finite()
        {
            return Err(Error::Geometry);
        }
        let [ascent, descent] = self.measure_lines(storage)?;
        let lines: &[MeasuredLine] = storage;
        let flow = TextFlow::measure(lines, grid, max_width, indent, indent_first);
        let reach = flow
            .place(TextAlignment::Start, false)
            .zip(lines)
            .fold(0_f64, |reach, (place, line)| reach.max(place.x + line.width));
        let (width, height) = flow.size();
        if !width.is_finite() || !height.is_finite() {
            return Err(Error::Geometry);
        }
        Ok(Measured {
            block: self,
            size: Size { width, height },
            reach,
            flow,
            ascent,
            descent,
        })
    }
}

fn alignment(align: Align) -> TextAlignment {
    match align {
        Align::Start | Align::Stretch => TextAlignment::Start,
        Align::Center => TextAlignment::Centre,
        Align::End => TextAlignment::End,
    }
}

impl Measured<'_> {
    pub fn answer(&self, reusable: bool) -> TextAnswer {
        TextAnswer {
            size: self.size,
            reusable,
        }
    }
    pub fn place(
        &self,
        origin: [f64; 2],
        align: Align,
        natural: bool,
        target: &mut Vec<TextLine>,
    ) -> Result<TableRange, Error> {
        place_lines(
            target,
            self.block.handle(),
            &self.flow,
            origin,
            alignment(align),
            natural,
        )
    }
    pub fn origin(&self, request: &loom_render::page_text::TextRequest<'_>) -> [f64; 2] {
        request.block_origin(self.size)
    }
    pub fn paint(
        &self,
        request: &loom_render::page_text::TextRequest<'_>,
        metrics: impl Fn(usize) -> Option<(f64, f64)>,
        output: &mut loom_render::page_text::TextOutput<'_>,
    ) -> Result<(), Error> {
        let [x, y] = self.origin(request);
        let over = (self.reach - self.size.width).max(0.);
        let bounds = loom_render::Frame {
            x: x - over,
            y,
            width: self.size.width + over * 2.,
            height: self.size.height,
        };
        output.fit(
            bounds,
            || {
                self.flow.place(alignment(request.alignment), request.natural).map(|line| {
                    let baseline = line.baseline + y;
                    let (ascent, descent) = metrics(line.line).unwrap_or((self.ascent, self.descent));
                    (baseline - ascent, baseline + descent)
                })
            },
            request.content_transition() == "stream",
        );
        self.paint_at([x, y], request.alignment, request.natural, output)
    }

    pub fn paint_at(
        &self,
        origin: [f64; 2],
        align: Align,
        natural: bool,
        output: &mut loom_render::page_text::TextOutput<'_>,
    ) -> Result<(), Error> {
        for line in self.flow.place(alignment(align), natural) {
            output.line(TextLine::placed(self.block.handle(), line, origin)?)?;
        }
        Ok(())
    }
    pub fn bands(
        &self,
        origin: [f64; 2],
        align: Align,
        natural: bool,
        target: &mut Vec<Band>,
    ) -> Result<(), Error> {
        let positions = self.flow.place(alignment(align), natural);
        if positions.len() > MAX_COMMANDS {
            return Err(Error::Limit);
        }
        target.clear();
        target.reserve(positions.len());
        for line in positions {
            let xy = [line.x + origin[0], line.baseline + origin[1]];
            if !xy.iter().all(|v| v.is_finite()) {
                target.clear();
                return Err(Error::Geometry);
            }
            target.push(Band {
                origin: xy,
                ascent: self.ascent,
                descent: self.descent,
            });
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "capture"))]
#[test]
fn layout_and_paint_share_lines_bands_and_block_identity() {
    use super::{Face, Row, Span, text};
    text::tests::install_bundled();
    let face = Face {
        family: ".SystemUIFont",
        size: 15.,
        weight: 400.,
        flags: 0,
        color: 0xff88ffff,
    };
    let source = "אבcd test";
    let all = TableRange {
        start: 0,
        count: source.len() as u32,
    };
    let span = Span {
        bytes: all,
        face,
        gap: 0.,
        kern: 0.,
        attachment: None,
    };
    let rows = [
        Row {
            bytes: TableRange { start: 0, count: 4 },
            cut: None,
        },
        Row {
            bytes: TableRange {
                start: 4,
                count: all.count - 4,
            },
            cut: None,
        },
    ];
    let block = ShapedText::prepare(source, face, &[span], &rows).unwrap();
    let mut widths = vec![];
    let mut lines = vec![];
    let mut bands = vec![];
    let grid = LineGrid::field_line(21., 16.);
    let indent = FirstLineIndent::new(0., 100., false);
    let measured = block
        .layout(&mut widths, 100., grid, indent, false)
        .unwrap();
    let answer = measured.answer(true);
    assert!(answer.reusable);
    assert_eq!(answer.size.height, 42.);
    for (align, natural) in [
        (Align::Start, true),
        (Align::End, false),
        (Align::Center, false),
        (Align::Start, false),
    ] {
        let origin = [3.5, 7.25];
        let range = measured.place(origin, align, natural, &mut lines).unwrap();
        measured.bands(origin, align, natural, &mut bands).unwrap();
        let drawn = range.slice(&lines).unwrap();
        assert_eq!(drawn.len(), 2);
        assert_eq!(bands.len(), 2);
        for (i, (line, band)) in drawn.iter().zip(&bands).enumerate() {
            assert_eq!(line.block, block.handle());
            assert_eq!(line.line as usize, i);
            assert_eq!(line.x, band.origin[0] as f32);
            assert_eq!(line.baseline, band.origin[1] as f32);
            assert_eq!(line.baseline, 23.25 + 21. * i as f32);
        }
        if natural {
            assert!(drawn[0].x > 3.5);
            assert_eq!(drawn[1].x, 3.5);
        }
    }
    let before = lines.len();
    assert!(matches!(
        measured.place([f64::NAN, 0.], Align::Start, true, &mut lines),
        Err(Error::Geometry)
    ));
    assert_eq!(lines.len(), before);
}

#[cfg(all(test, feature = "capture"))]
#[test]
fn a_shaped_text_is_as_tall_as_its_face() {
    use super::{Face, Row, Span, text};
    text::tests::install_bundled();
    let bytes = TableRange { start: 0, count: 2 };
    for family in [".SystemUIFont", "Inter"] {
        for size in [9., 14., 15., 23.5] {
            let face = Face { family, size, weight: 400., flags: 0, color: u32::MAX };
            let span = Span { bytes, face, gap: 0., kern: 0., attachment: None };
            let block = ShapedText::prepare("Ag", face, &[span], &[Row { bytes, cut: None }]).unwrap();
            let metrics = face.metrics().unwrap();
            let height = [metrics.ascent, metrics.descent];
            let id = block.handle();
            assert_eq!([text::loom_text_ascent(id), text::loom_text_descent(id)], height, "{family} {size}");
            assert_eq!(block.measure_lines(&mut Vec::new()).unwrap(), height.map(f64::from));
        }
    }
}
