use super::super::{
    Command, TextLine,
    resources::{Face, LineGrid, Row, ShapedText, Span},
};
use super::{
    Batch, BoxShape, Canvas, DisplayList, Error, Frame, Painter, TableRange, fill, list, packed,
    stage,
};
use loom_render::runtime::Size;

pub(super) struct Label {
    pub block: ShapedText,
    pub size: Size,
    pub width: f64,
    baseline: f64,
}

impl Label {
    pub fn new(text: &str, size: f32) -> Result<Self, Error> {
        let text = if text.is_empty() { "\u{200b}" } else { text };
        let face = Face {
            family: super::super::desktop_page::family(500.),
            size,
            weight: 500.,
            flags: 0,
            color: 255,
        };
        let bytes = TableRange {
            start: 0,
            count: u32::try_from(text.len()).map_err(|_| Error::Limit)?,
        };
        let span = Span {
            bytes,
            face,
            gap: 0.,
            kern: 0.,
            attachment: None,
        };
        let block = ShapedText::prepare(text, face, &[span], &[Row { bytes, cut: None }])?;
        let width = block.measured_line(0, false)?.width;
        let m = face.metrics()?;
        let height = (f64::from(m.ascent) + f64::from(m.descent)).floor();
        let grid = LineGrid::new(height, (height * 0.12).floor(), 0.);
        Ok(Self {
            block,
            width,
            size: Size {
                width: width.ceil(),
                height: grid.advance(),
            },
            baseline: grid.baseline(0),
        })
    }

    pub fn draw(
        &self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        frame: Frame,
        ink: u32,
    ) -> Result<(), Error> {
        let line = TextLine {
            block: self.block.handle(),
            line: 0,
            x: frame.x as f32,
            baseline: (frame.y + self.baseline) as f32,
            scale: 1.,
            opacity: canvas.alpha as f32,
            tint: Some(ink),
        };
        list(
            batch,
            canvas,
            DisplayList {
                commands: &[Command::Text(0)],
                text: &[line],
                ..Default::default()
            },
            1.,
        )
    }
}

impl Painter<'_> {
    pub(super) fn titles(
        &self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        element: u32,
        frame: Frame,
    ) -> Result<(), Error> {
        let page = self.layout.ok_or(Error::Resource)?;
        let (titles, rtl) = page.segment_titles(element).ok_or(Error::Resource)?;
        let shape = BoxShape {
            frame,
            radii: [(frame.height / 2.) as f32; 4],
            smooth: false,
        };
        if let Some(back) = page.paint(element).background.shown() {
            fill(batch, canvas, shape, page.theme.rgba(back))?;
        }
        if titles.labels.is_empty() {
            return Ok(());
        }
        batch.spend(titles.labels.len())?;
        let labels = titles
            .labels
            .iter()
            .map(|title| Label::new(title, titles.font_size()))
            .collect::<Result<Vec<_>, _>>()?;
        let widths = labels
            .iter()
            .enumerate()
            .map(|(i, l)| titles.item(i, l.size).width)
            .collect::<Vec<_>>();
        let layout = titles.layout(frame, rtl, &widths);
        let place = |f: Frame| Frame {
            x: frame.x + f.x,
            y: frame.y + f.y,
            ..f
        };
        let ink = page
            .theme
            .token(if titles.white { "white" } else { "text" });
        let offset = self.scene.segment_offset(page, element);
        let icons = self.scene.segment_icons(page, element);
        let draw = |batch: &mut Batch<'_>| {
            if let Some(pill) = self.scene.selection_pill(page, element, &layout) {
                let mut wash = ink;
                wash[3] = titles.pill_alpha(page.theme.dark);
                fill(
                    batch,
                    canvas,
                    BoxShape {
                        frame: place(pill),
                        radii: [(pill.height / 2.) as f32; 4],
                        smooth: false,
                    },
                    wash,
                )?;
            }
            let scale = stage(|s| f64::from(s.scale));
            let mut drawing = loom_render::placement::ImageDrawing::default();
            for (tab, (label, slot)) in labels.into_iter().zip(layout.slots(offset)).enumerate() {
                let placed = titles.label(&layout, titles.item(tab, label.size), slot, scale);
                let frame =
                    |icon| place(titles.contents(&layout, tab, label.size, placed, scale, icon));
                label.draw(batch, canvas, frame(None), packed(ink, 1.))?;
                for (index, icon) in icons.iter().enumerate() {
                    if icon.tab != tab || icon.opacity <= 0. {
                        continue;
                    }
                    batch.spend(1)?;
                    let Some(asset) = self.frame.resources.segment_icon(element, index) else {
                        continue;
                    };
                    let image = frame(Some(icon));
                    drawing.prepare(
                        super::Picture {
                            handle: asset.handle,
                            time: asset.time,
                            shape: BoxShape {
                                frame: image,
                                ..Default::default()
                            },
                            image,
                            tint: asset.tint,
                            opacity: (canvas.alpha * icon.opacity) as f32,
                            grows: asset.grows,
                        },
                        loom_render::placement::Placement::Fit,
                        asset.size,
                        loom_render::geometry::Affine::IDENTITY,
                        scale,
                        asset.viewport,
                    )?;
                    list(batch, canvas, drawing.list(), 1.)?;
                }
                batch.labels.push(label.block);
            }
            Ok(())
        };
        if layout.maximum > 0. {
            super::clipped(
                batch,
                canvas,
                shape,
                draw,
            )
        } else {
            draw(batch)
        }
    }
}
