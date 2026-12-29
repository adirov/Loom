use super::{
    Error, TableRange,
    resources::{Face, Row, ShapedText, Span},
};
use loom_render::{
    Frame,
    inline::Band,
    list::{BoxShape, Picture, TextLine},
    page_images::{ImageAsset, PageImages},
    page_paint::ImageRequest,
    page_text::{QuoteBox, TextOutput, TextRequest},
    quote_bar::QuoteBar,
    runtime::{Align, Rgba, Size, Theme, packed},
    search_field::SearchField,
    text::{MeasuredLine, Value, Values},
};

const GAP: f64 = 20.;
const HEADER_BAR: f64 = 22.;
const HEADER_SPACE: f64 = 20.;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Quote<'a> {
    id: &'a str,
    color: Rgba,
    space: f64,
    code: bool,
    collapsible: bool,
    secondary: Option<Rgba>,
    tertiary: Option<Rgba>,
    icon: Option<&'a str>,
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
            collapsible: false,
            secondary: None,
            tertiary: None,
            icon: None,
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
            let mut color = || {
                let ink = theme.ink(string()?, false);
                Ok::<_, Error>(theme.color(ink, "accent"))
            };
            match name {
                "id" => quote.id = string()?,
                "color" => quote.color = color()?,
                "secondary" => quote.secondary = Some(color()?),
                "tertiary" => quote.tertiary = Some(color()?),
                "icon" => quote.icon = Some(string()?).filter(|icon| !icon.is_empty()),
                "space" => {
                    if let Some(n) = v.double(value).filter(|n| n.is_finite()) {
                        quote.space = n.clamp(0., 40.);
                    }
                }
                "code" => quote.code = v.truth(value).map_err(|_| Error::Index)?,
                "header" => quote.header = Some(string()?),
                "link" => quote.link = Some(string()?).filter(|link| !link.is_empty()),
                "collapsible" => quote.collapsible = v.truth(value).map_err(|_| Error::Index)?,
                _ => missing("quote", name)?,
            }
        }
        Ok(Some(quote))
    }

    fn header_space(&self) -> f64 {
        if self.header.is_some() { HEADER_SPACE } else { 0. }
    }

    fn title(&self, font: Face<'_>) -> Result<Option<Title>, Error> {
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
        let block = ShapedText::prepare(header, face, &[span], &[Row { bytes, cut: None }])?;
        let metrics = face.metrics()?;
        let [ascent, descent] = [metrics.ascent, metrics.descent].map(f64::from);
        let baseline = ((HEADER_BAR - (ascent + descent).ceil()) / 2.).floor() - 1. + ascent.ceil();
        Ok(Some(Title { block, baseline }))
    }
}

pub(super) struct Title {
    pub block: ShapedText,
    baseline: f64,
}

pub(super) struct Quoted<'a> {
    pub bytes: TableRange,
    pub quote: Quote<'a>,
}

impl<'a> Quoted<'a> {
    pub(super) fn add(quotes: &mut Vec<Self>, bytes: TableRange, quote: Quote<'a>) {
        match quotes.last_mut() {
            Some(last) if last.quote == quote && last.end() == bytes.start => last.bytes.count += bytes.count,
            _ => quotes.push(Self { bytes, quote }),
        }
    }

    fn end(&self) -> u32 {
        self.bytes.start + self.bytes.count
    }
}

#[derive(Clone, Copy)]
pub(super) struct Quotes<'q, 'a> {
    pub ranges: &'q [Quoted<'a>],
    pub length: u32,
}

impl<'a> Quotes<'_, 'a> {
    fn at(&self, byte: u32) -> Option<usize> {
        let byte = byte.min(self.length.checked_sub(1)?);
        let index = self.ranges.partition_point(|part| part.end() <= byte);
        self.ranges.get(index).filter(|part| part.bytes.start <= byte).map(|_| index)
    }

    fn last_in(&self, start: u32, end: u32) -> Option<usize> {
        let index = self.ranges.partition_point(|part| part.bytes.start < end).checked_sub(1)?;
        (self.ranges[index].end() > start).then_some(index)
    }

    pub(super) fn inset(&self, byte: u32) -> f64 {
        self.at(byte).map_or(0., |index| self.ranges[index].quote.space * 2. + GAP)
    }

    pub(super) fn layout(
        &self,
        block: &ShapedText,
        font: Face<'_>,
        ends: impl Iterator<Item = u32>,
        [line_height, spacing]: [f64; 2],
        limit: usize,
        clips: bool,
    ) -> Result<Layout<'a>, Error> {
        let mut titles = Vec::with_capacity(self.ranges.len());
        for part in self.ranges {
            let title = part.quote.title(font)?;
            let width = title.as_ref().map(|title| title.block.measured_line(0, false)).transpose()?;
            let room = part.quote.header.map_or(0., |_| part.quote.space * 2. + GAP);
            titles.push((title, width.map_or(0., |line| line.width.ceil()) + room));
        }
        let mut widths = Vec::new();
        let [ascent, descent] = block.measure_lines(&mut widths)?;
        let mut bands = Vec::with_capacity(widths.len());
        let (mut width, mut height, mut start) = (0_f64, 0., 0);
        let mut boxed: Vec<(usize, Frame)> = Vec::new();
        let mut previous = None;
        let mut goes_on = true;
        for (index, (line, end)) in widths.iter().zip(ends).enumerate() {
            if end == start {
                break;
            }
            let current = self.at(start);
            let opens = current != previous;
            let is_last = index + 1 == limit;
            let space = current.map(|index| self.ranges[index].quote.space);
            let inset = space.map_or(0., |space| space * 2. + GAP);
            if let Some(space) = space.filter(|_| opens) {
                height += space + spacing + self.opening(current, is_last && !clips);
            }
            previous = current;
            let mut baseline = (height + line_height - spacing * 2.).floor();
            if index > 0 {
                height += spacing;
                baseline += spacing;
            }
            height += line_height;
            let ink = line.width.ceil();
            width = width.max(ink + inset);
            bands.push(Band { origin: [space.unwrap_or(0.) * 2., baseline], ascent, descent });
            if is_last && !clips {
                height += spacing;
                goes_on = false;
                break;
            }
            if let Some(part) = self.last_in(start, end) {
                let quote = &self.ranges[part].quote;
                let top = if opens { quote.header_space() } else { 0. };
                let frame = Frame {
                    x: 0.,
                    y: baseline - line_height - top,
                    width: (ink + (quote.space * 2. + GAP).max(inset)).max(titles[part].1),
                    height: line_height + quote.space * 2. + top,
                };
                width = width.max(frame.width);
                match boxed.last_mut() {
                    Some((last, whole)) if *last == part => {
                        whole.width = whole.width.max(frame.width);
                        whole.height = whole.height.max(frame.y + frame.height - whole.y);
                    }
                    _ => boxed.push((part, frame)),
                }
            }
            start = end;
            if let Some(space) = space.filter(|_| start >= self.length || self.at(start) != current) {
                height += space * 1.5;
            }
            goes_on = !is_last;
        }
        if start == 0 && goes_on {
            let size = Size { width: 0., height: line_height + spacing };
            return Ok(Layout { size, boxes: Vec::new(), bands: Vec::new(), widths: Vec::new() });
        }
        if goes_on {
            let current = self.at(start);
            if let Some(index) = current.filter(|_| current != previous) {
                height += self.ranges[index].quote.space + spacing + self.opening(current, widths.len() + 1 == limit && !clips);
            }
            height += spacing;
        }
        let widest = boxed.iter().fold(0_f64, |widest, (_, frame)| widest.max(frame.width));
        let boxes = boxed
            .into_iter()
            .map(|(part, frame)| QuoteFrame {
                frame: Frame { width: widest, ..frame },
                quote: self.ranges[part].quote,
                title: titles[part].0.take(),
            })
            .collect();
        Ok(Layout { size: Size { width: width.ceil(), height }, boxes, bands, widths })
    }

    fn opening(&self, quote: Option<usize>, is_cut: bool) -> f64 {
        quote.filter(|_| !is_cut).map_or(0., |index| self.ranges[index].quote.header_space())
    }
}

pub(super) struct QuoteFrame<'a> {
    frame: Frame,
    quote: Quote<'a>,
    pub title: Option<Title>,
}

pub(super) struct Layout<'a> {
    pub size: Size,
    pub boxes: Vec<QuoteFrame<'a>>,
    bands: Vec<Band>,
    widths: Vec<MeasuredLine>,
}

impl<'a> Layout<'a> {
    pub(super) fn lines(&self) -> usize {
        self.bands.len()
    }

    pub(super) fn bands(&self, [x, y]: [f64; 2], request: &TextRequest<'_>) -> Vec<Band> {
        let shift = |line: &MeasuredLine, left: f64| {
            let free = self.size.width - line.width - left;
            match request.alignment {
                _ if !self.boxes.is_empty() || request.natural && !line.right_to_left => 0.,
                Align::Center => free / 2.,
                Align::End => free,
                _ if request.natural => free,
                _ => 0.,
            }
        };
        let place = |(band, line): (&Band, &MeasuredLine)| {
            let [left, baseline] = band.origin;
            Band { origin: [left + x + shift(line, left), baseline + y], ..*band }
        };
        self.bands.iter().zip(&self.widths).map(place).collect()
    }

    pub(super) fn link_headers(&self, request: &TextRequest<'_>) -> impl Iterator<Item = (&'a str, Frame)> {
        let [x, y] = request.block_origin(self.size);
        self.boxes.iter().filter(|part| part.title.is_some()).filter_map(move |part| {
            let frame = Frame { x: part.frame.x + x, y: part.frame.y + y, height: HEADER_BAR, ..part.frame };
            Some((part.quote.link?, frame))
        })
    }

    pub(super) fn place(
        &self,
        request: &TextRequest<'_>,
        block: &ShapedText,
        output: &mut TextOutput<'_>,
    ) -> Result<Vec<Band>, Error> {
        let [x, y] = request.block_origin(self.size);
        let bands = self.bands([x, y], request);
        for part in &self.boxes {
            let quote = &part.quote;
            let frame = Frame { x: part.frame.x + x, y: part.frame.y + y, ..part.frame };
            let faded = |[red, green, blue, alpha]: Rgba, opacity| [red, green, blue, alpha * opacity];
            output.quote(QuoteBox {
                frame,
                bar: QuoteBar::new(quote.color, quote.secondary, quote.tertiary),
                fill: if quote.code {
                    faded(quote.tertiary.unwrap_or(quote.color), 0.25)
                } else {
                    faded(quote.color, 0.1)
                },
                header: part.title.as_ref().map(|_| faded(quote.color, 0.2)),
            })?;
            if let Some(title) = &part.title {
                output.line(line(title.block.handle(), 0, [frame.x + 8., frame.y + title.baseline]))?;
            }
        }
        for (index, band) in bands.iter().enumerate() {
            output.line(line(block.handle(), index as u32, band.origin))?;
        }
        Ok(bands)
    }

    pub(super) fn fit(
        &self,
        request: &TextRequest<'_>,
        metrics: impl Fn(usize) -> Option<(f64, f64)>,
        output: &mut TextOutput<'_>,
    ) {
        let [x, y] = request.block_origin(self.size);
        let Size { width, height } = self.size;
        let lines = || self.bands.iter().enumerate().map(|(index, band)| {
            let baseline = band.origin[1] + y;
            let (ascent, descent) = metrics(index).unwrap_or((band.ascent, band.descent));
            (baseline - ascent, baseline + descent)
        });
        output.fit(Frame { x, y, width, height }, lines, false);
    }

    pub(super) fn icons(
        &self,
        request: &TextRequest<'_>,
        mut resolve: impl FnMut(&mut PageImages) -> Result<(), Error>,
        output: &mut TextOutput<'_>,
    ) -> Result<(), Error> {
        let ask = |part: &QuoteFrame<'_>, name: &str| {
            let color = packed(part.quote.color, 1.);
            ImageRequest { optional: false, ..SearchField::icon(request, name.to_owned(), HEADER_BAR, Some(color), color) }
        };
        let (marked, asked): (Vec<_>, Vec<_>) =
            self.boxes.iter().filter_map(|part| Some(((part, part.quote.icon?), ask(part, part.quote.icon?)))).unzip();
        if asked.is_empty() {
            return Ok(());
        }
        let found = PageImages::resolve_inline(asked, &mut resolve)?;
        let [x, y] = request.block_origin(self.size);
        let (shapes, asked): (Vec<_>, Vec<_>) = marked
            .into_iter()
            .zip(found)
            .filter_map(|((part, name), found)| {
                let Size { width, height } = found?.size;
                let (inset, down) = match part.title {
                    Some(_) => (3., (HEADER_BAR - height) / 2.),
                    None => (4., 4.),
                };
                let frame = Frame {
                    x: x + part.frame.x + part.frame.width - inset - width,
                    y: y + part.frame.y + down,
                    width,
                    height,
                };
                let shape = BoxShape { frame, ..Default::default() };
                Some((shape, ImageRequest { shape, ..ask(part, name) }))
            })
            .unzip();
        for (shape, icon) in shapes.into_iter().zip(PageImages::resolve_inline(asked, resolve)?) {
            if let Some(ImageAsset { handle, time, tint, grows, .. }) = icon {
                output.attachment(Picture { handle, time, shape, image: shape.frame, tint, opacity: 1., grows })?;
            }
        }
        Ok(())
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
    use super::{super::desktop_rows, *};

    const FACE: Face<'static> = Face { family: ".SystemUIFont", size: 14., weight: 400., flags: 0, color: 0xff };
    const QUOTE: Quote<'static> =
        Quote {
            id: "",
            color: [0., 0., 1., 1.],
            space: 4.,
            code: false,
            collapsible: false,
            secondary: None,
            tertiary: None,
            icon: None,
            header: None,
            link: None,
        };

    fn laid(parts: &[(&str, Option<Quote<'static>>)], limit: usize, cut: desktop_rows::Cut) -> Layout<'static> {
        laid_in(200., parts, limit, cut)
    }

    fn laid_in(
        width: f64,
        parts: &[(&str, Option<Quote<'static>>)],
        limit: usize,
        cut: desktop_rows::Cut,
    ) -> Layout<'static> {
        crate::desktop::text::tests::install_bundled();
        let mut text = String::new();
        let mut ranges = Vec::new();
        for (part, quote) in parts {
            let bytes = TableRange { start: text.len() as u32, count: part.len() as u32 };
            text.push_str(part);
            if let Some(quote) = quote {
                Quoted::add(&mut ranges, bytes, *quote);
            }
        }
        let whole = TableRange { start: 0, count: text.len() as u32 };
        let quotes = Quotes { ranges: &ranges, length: whole.count };
        let spans = [Span { bytes: whole, face: FACE, kern: 0., gap: 0., attachment: None }];
        let mut cache = super::super::resources::Paragraphs::default();
        let inset = desktop_rows::Inset::Quotes(quotes);
        let clips = cut == desktop_rows::Cut::Clip;
        let (rows, _, _, _, end) =
            desktop_rows::rows(&mut cache, &text, &spans, FACE, width, inset, limit, cut, desktop_rows::Flow::Drawn).unwrap();
        let block = ShapedText::prepare(&text, FACE, &spans, &rows).unwrap();
        let ends = rows[1..].iter().map(|row| row.bytes.start).chain([end]);
        quotes.layout(&block, FACE, ends, [16., 2.], limit, clips).unwrap()
    }

    fn lefts(layout: &Layout<'_>) -> Vec<f64> {
        layout.bands.iter().map(|band| band.origin[0]).collect()
    }

    #[test]
    fn quoted_paragraph_reserves_header_and_closing_space() {
        let quote = Quote { code: true, header: Some("Swift"), ..QUOTE };
        let layout = laid(&[("i", Some(quote))], usize::MAX, desktop_rows::Cut::End);
        assert_eq!(layout.size.height, 50.);
        let title = layout.boxes[0].title.as_ref().unwrap().block.measured_line(0, false).unwrap();
        assert_eq!(layout.size.width, title.width.ceil() + 28.);
        assert_eq!(layout.bands[0].origin, [8., 38.]);
    }

    #[test]
    fn every_quote_keeps_its_own_box_of_the_same_width() {
        let [a, b, c] = ["a", "b", "c"].map(|id| Some(Quote { id, ..QUOTE }));
        let parts = [("one", a), ("\n", None), ("a longer line", b), ("\n\nplain\n", None), ("three\n\n", c)];
        let layout = laid(&parts, usize::MAX, desktop_rows::Cut::End);
        assert_eq!(lefts(&layout), [8., 8., 0., 0., 8., 8.]);
        let frames: Vec<_> = layout.boxes.iter().map(|part| part.frame).collect();
        assert_eq!(frames.iter().map(|frame| [frame.y, frame.height]).collect::<Vec<_>>(), [[2., 24.], [32., 24.], [98., 42.]]);
        assert!(frames.iter().all(|frame| frame.x == 0. && frame.width == layout.size.width));
        assert_eq!(layout.size.height, 144.);
    }

    #[test]
    fn a_quote_that_goes_on_in_the_next_span_stays_one_box() {
        let [a, b] = ["a", "b"].map(|id| Some(Quote { id, header: Some("Go"), ..QUOTE }));
        let count = |second| laid(&[("one ", a), ("two\n", a), ("three", second)], usize::MAX, desktop_rows::Cut::End).boxes.len();
        assert_eq!([count(a), count(b), count(None)], [1, 2, 1]);
    }

    #[test]
    fn the_last_allowed_line_has_no_box() {
        let quote = Some(Quote { header: Some("Go"), ..QUOTE });
        let parts = [("before\n", None), ("one\ntwo\nthree", quote), ("\nafter", None)];
        let shape = |limit, cut| {
            let layout = laid(&parts, limit, cut);
            [layout.bands.len(), layout.boxes.len()]
        };
        use desktop_rows::Cut::{Clip, End, Middle};
        assert_eq!([1, 2, 3, 4, 5, 6].map(|limit| shape(limit, End)), [[1, 0], [2, 0], [3, 1], [4, 1], [5, 1], [5, 1]]);
        assert_eq!([1, 2, 3].map(|limit| shape(limit, Middle)), [[1, 0], [2, 0], [3, 1]]);
        assert_eq!([1, 2, 3].map(|limit| shape(limit, Clip)), [[1, 0], [2, 1], [3, 1]]);
        assert_eq!(lefts(&laid(&parts, 2, End)), [0., 8.]);
    }

    #[test]
    fn a_quote_without_room_for_its_space_has_no_lines() {
        for limit in [1, 2, usize::MAX] {
            let layout = laid_in(28., &[("one", Some(QUOTE))], limit, desktop_rows::Cut::End);
            assert_eq!((layout.size.width, layout.size.height), (0., 18.));
            assert!(layout.bands.is_empty() && layout.boxes.is_empty());
        }
        let layout = laid_in(28., &[("a\n", None), ("one", Some(QUOTE))], usize::MAX, desktop_rows::Cut::End);
        assert_eq!((layout.size.height, lefts(&layout)), (24., vec![0.]));
    }

    #[test]
    fn an_icon_sits_in_the_corner_of_a_quote_or_in_its_header() {
        use loom_render::{
            list::Trust,
            page_text::PageText,
            runtime::{Page, PageSurface},
        };
        crate::desktop::text::tests::install_bundled();
        let hex = "4c4f4f4d06000e000571756f746504746578740469636f6e02696405676c7970680171047369746504636f6465066865616465720741207469746c6506616273656e74040a656e64076c656164696e6704020102020304040809030401020000000000040300027d000601080008010505050605071900031a000300027d0006010800080202050a0505050605071900031a000300027d00060208000801050b050605070803050c1900031a000000020200050d0100030003000102030000070000";
        let bytes: Vec<u8> =
            (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect();
        let surface = PageSurface { viewport: Size { width: 200., height: 200. }, ..PageSurface::default() };
        let mut measure = super::super::DesktopMeasurer::new(1.);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.snapshot().unwrap();
        let mut cache = super::super::resources::Paragraphs::default();
        let mut places = Vec::new();
        PageText::default()
            .prepare_layers(&snapshot, |_, field, request, output| {
                let mut asked = Vec::new();
                let resolve = |batch: &mut PageImages| {
                    batch
                        .answer_inline(|request| {
                            asked.push((request.shape.frame.width, request.shape.frame.height));
                            let size = Size { width: 10., height: 6. };
                            let icon = ImageAsset { handle: 7, size, tint: request.tint_rgba, time: 0., grows: 1., viewport: None };
                            Ok((request.name == "glyph").then_some(icon))
                        })
                        .map(|_| ())
                };
                let mut theme = snapshot.layout.theme.clone();
                desktop_rows::shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), resolve, |_, _| Ok(()))?;
                let [quote] = output.written_quotes() else { panic!("{}", request.text) };
                let place = |icon: &Picture| {
                    assert_eq!(icon.tint, Some(packed(quote.bar.color, 1.)));
                    [quote.frame.x + quote.frame.width - icon.image.x - 10., icon.image.y - quote.frame.y]
                };
                places.push((asked, output.written_pictures().iter().map(place).collect::<Vec<_>>()));
                Ok(())
            })
            .unwrap();
        let (icon, sized) = ((22., 22.), (10., 6.));
        assert_eq!(places, [(vec![icon, sized], vec![[4., 4.]]), (vec![icon, sized], vec![[3., 8.]]), (vec![icon], vec![])]);
    }
}
