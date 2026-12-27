use super::{
    Error, Snapshot, TableRange, desktop_rows,
    resources::{Face, Paragraphs, Row, ShapedText, Span},
};
use loom_render::step_fills::{Label, StepFills};

pub(super) fn lines<'a>(
    blocks: &'a mut Vec<ShapedText>,
    paragraphs: &'a mut Paragraphs,
) -> impl FnMut(&str, f32, f32, Option<f64>) -> Result<Label, Error> + 'a {
    let mut line = styled_lines(blocks, paragraphs);
    move |text, size, weight, width| line(text, size, weight, width, false)
}

fn styled_lines<'a>(
    blocks: &'a mut Vec<ShapedText>,
    paragraphs: &'a mut Paragraphs,
) -> impl FnMut(&str, f32, f32, Option<f64>, bool) -> Result<Label, Error> + 'a {
    move |text: &str, size, weight, width: Option<f64>, rounded: bool| -> Result<Label, Error> {
        let face = Face {
            family: if rounded && cfg!(target_os = "macos") {
                ".AppleSystemUIFontRounded"
            } else {
                ".SystemUIFont"
            },
            size,
            weight,
            flags: 0,
            color: 255,
        };
        let metrics = face.metrics()?;
        let row = Row {
            bytes: TableRange {
                start: 0,
                count: u32::try_from(text.len()).map_err(|_| Error::Limit)?,
            },
            cut: None,
        };
        let span = Span {
            bytes: row.bytes,
            face,
            gap: 0.,
            kern: 0.,
            attachment: None,
        };
        let row = if let Some(width) = width.filter(|w| w.is_finite()) {
            let (rows, ..) = desktop_rows::rows(
                paragraphs,
                text,
                &[span],
                face,
                width,
                desktop_rows::Inset::First(0.),
                1,
                desktop_rows::Cut::End,
            )?;
            rows.into_iter().next().ok_or(Error::Index)?
        } else {
            row
        };
        let block = ShapedText::prepare(text, face, &[span], &[row])?;
        let line = block.measured_line(0, false)?;
        let height = (f64::from(metrics.ascent) + f64::from(metrics.descent)).floor();
        let grid = loom_render::text::LineGrid::new(height, (height * 0.12).floor(), 0.);
        let label = Label {
            block: block.handle(),
            width: width.map_or(
                if rounded {
                    line.width.ceil()
                } else {
                    line.width
                },
                |limit| line.width.min(limit).ceil(),
            ),
            height: if rounded || width.is_none() {
                grid.advance()
            } else {
                height
            },
            ascent: grid.baseline(0),
        };
        blocks.push(block);
        Ok(label)
    }
}

pub(super) fn prepare(
    steps: &mut Vec<(u32, StepFills)>,
    blocks: &mut Vec<ShapedText>,
    paragraphs: &mut Paragraphs,
    snapshot: &Snapshot<'_, '_>,
) -> Result<(), Error> {
    let mut line = styled_lines(blocks, paragraphs);
    StepFills::prepare(steps, snapshot, |text, size, weight| {
        line(text, size, weight, None, false)
    })?;
    let Some(scene) = snapshot.display.drawing() else {
        return Ok(());
    };
    let secondary = super::packed(snapshot.layout.theme.token("secondary"), 1.);
    for command in &scene.commands {
        if let loom_render::drawing::Step::Control { frame, .. } = command.step
            && let Some(pie) = command.pie_labels(snapshot.layout, scene)
        {
            let drawing = StepFills::pie(pie, frame, |text, size, limit| {
                line(text, size, 700., limit, true)
            })?;
            steps.push((command.instance, drawing));
            continue;
        }
        let loom_render::drawing::Step::Control {
            kind:
                kind @ (loom_render::Kind::Chart
                | loom_render::Kind::ChartPreview
                | loom_render::Kind::ChartLegend),
            frame,
        } = command.step
        else {
            continue;
        };
        if frame.width <= 1. || frame.height <= 1. {
            continue;
        }
        let Some(source) = command
            .chart(snapshot.session, snapshot.layout)
            .map_err(|_| Error::Index)?
        else {
            continue;
        };
        if kind == loom_render::Kind::ChartLegend {
            if let Some(legend) = StepFills::chart_legend(
                &source,
                snapshot,
                frame,
                |text| {
                    let source = if text.is_empty() { "\u{200b}" } else { text };
                    let face = Face {
                        family: ".SystemUIFont",
                        size: 14.,
                        weight: 500.,
                        flags: 0,
                        color: 255,
                    };
                    let bytes = TableRange {
                        start: 0,
                        count: u32::try_from(source.len()).map_err(|_| Error::Limit)?,
                    };
                    let row = Row { bytes, cut: None };
                    let span = Span {
                        bytes,
                        face,
                        gap: 0.,
                        kern: 0.,
                        attachment: None,
                    };
                    let block = ShapedText::prepare(source, face, &[span], &[row])?;
                    Ok(block.measured_line(0, false)?.width.ceil())
                },
                |text, size, weight| line(text, size, weight, Some(f64::INFINITY), false),
            )? {
                steps.push((command.instance, legend));
            }
            continue;
        }
        if kind == loom_render::Kind::ChartPreview {
            if let Some(preview) = StepFills::step_preview(&source, snapshot, frame)? {
                steps.push((command.instance, preview));
            }
            continue;
        }
        if let Some(message) = source.error_message().map_err(|_| Error::Index)? {
            let label = line(message, 13., 400., Some((frame.width - 34.).max(1.)), false)?;
            steps.push((
                command.instance,
                StepFills::chart_error(frame, label, secondary),
            ));
        } else if let Some(chart) = StepFills::step_chart(&source, snapshot, frame, |text, size, weight| {
            line(text, size, weight, Some(frame.width), false)
        })? {
            steps.push((command.instance, chart));
        }
    }
    Ok(())
}
