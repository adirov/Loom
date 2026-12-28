use super::{Command, Error, Frame, Label, MAX_COMMANDS, StepFills, TextLine, packed};
use loom_runtime::display::{BadgeSpan, PieLabels};

const BUBBLE_CORNER_RADIUS: f64 = 10.;
const BUBBLE_PADDING_X: f64 = 16.;
const BUBBLE_PADDING_Y: f64 = 10.;

pub struct PieTotal<'a> {
    pub width: f64,
    pub fitted: &'a std::sync::OnceLock<Box<loom_runtime::display::PieTextLayout>>,
    pub text: &'a str,
    pub size: f32,
    pub cells: &'a [[f64; 2]],
    pub origin: f64,
    pub x: f64,
    pub baseline: f64,
    pub tint: u32,
}

impl StepFills {
    pub fn pie(
        pie: PieLabels<'_>,
        frame: Frame,
        mut line: impl FnMut(&str, f32, Option<f64>, bool) -> Result<Label, Error>,
    ) -> Result<Self, Error> {
        let line = |text: &str, size, limit, rounded, _: &[BadgeSpan]| line(text, size, limit, rounded);
        Self::pie_lines(pie, frame, false, line, |_| Ok(None))
    }

    pub fn styled_pie(
        pie: PieLabels<'_>,
        frame: Frame,
        line: impl FnMut(&str, f32, Option<f64>, bool, &[BadgeSpan]) -> Result<Label, Error>,
    ) -> Result<Self, Error> {
        Self::rolling_pie(pie, frame, line, |_| Ok(None))
    }

    pub fn rolling_pie(
        pie: PieLabels<'_>,
        frame: Frame,
        line: impl FnMut(&str, f32, Option<f64>, bool, &[BadgeSpan]) -> Result<Label, Error>,
        roll: impl FnOnce(PieTotal<'_>) -> Result<Option<Vec<TextLine>>, Error>,
    ) -> Result<Self, Error> {
        Self::pie_lines(pie, frame, true, line, roll)
    }

    fn pie_lines(
        pie: PieLabels<'_>,
        frame: Frame,
        styled: bool,
        mut line: impl FnMut(&str, f32, Option<f64>, bool, &[BadgeSpan]) -> Result<Label, Error>,
        roll: impl FnOnce(PieTotal<'_>) -> Result<Option<Vec<TextLine>>, Error>,
    ) -> Result<Self, Error> {
        let mut result = Self::default();
        if pie
            .text
            .chars()
            .count()
            .saturating_add(pie.percentages.len())
            .saturating_add(pie.bubbles.len().saturating_mul(2))
            > MAX_COMMANDS
        {
            return Err(Error::Limit);
        }
        for (text, size, [x, y]) in pie.percentages {
            let label = line(&text, size as f32, None, true, &[])?;
            let x = frame.x + x - label.width / 2.;
            let y = frame.y + y - label.height / 2.;
            result.label(label, x, y, packed(pie.tint, 1.));
        }
        if !pie.text.is_empty() || pie.rolls {
            let limit = pie.layout.total_limit();
            for size in (1..=15).rev() {
                let mut digits: f64 = 0.;
                let mut ascent = 0.;
                let mut total = pie.layout.size;
                total.width = 0.;
                for digit in '0'..='9' {
                    let label = line(&digit.to_string(), size as f32, None, true, &[])?;
                    if digit == '0' {
                        total.height = if pie.text.is_empty() { 0. } else { label.height };
                        ascent = label.ascent;
                    }
                    digits = digits.max(label.width.ceil());
                }
                let mut cells = Vec::new();
                let mut places = Vec::new();
                let mut remaining = if size < 6 { limit - 4. } else { f64::MAX };
                let mut x = 0.;
                for c in pie.text.chars() {
                    let label = line(
                        &c.to_string(),
                        size as f32,
                        (size < 6).then_some(remaining.max(0.)),
                        true,
                        &[],
                    )?;
                    let width = label.width.ceil();
                    let slot = if c.is_ascii_digit() {
                        width.max(digits)
                    } else {
                        width
                    };
                    let advance = if c == ' ' { 4. } else { width };
                    cells.push((x, label));
                    places.push([x, advance]);
                    remaining -= slot.max(4.) - 2.;
                    x += advance;
                    total.width += if c == ' ' { 4. } else { slot };
                    if total.width > limit && size > 1 {
                        break;
                    }
                }
                if total.width <= limit || size == 1 {
                    let origin = pie.layout.total_frame(total);
                    let tint = packed(pie.foreground, 1.);
                    let rolled = roll(PieTotal {
                        width: total.width,
                        fitted: pie.fitted,
                        text: pie.text,
                        size: size as f32,
                        cells: &places,
                        origin: origin.x,
                        x: frame.x + origin.x,
                        baseline: frame.y + origin.y + ascent,
                        tint,
                    })?;
                    if let Some(lines) = rolled {
                        for line in lines {
                            result.commands.push(Command::Text(result.text.len() as u32));
                            result.text.push(line);
                        }
                        break;
                    }
                    for (x, label) in cells {
                        result.label(
                            label,
                            frame.x + origin.x + x,
                            frame.y + origin.y,
                            tint,
                        );
                    }
                    break;
                }
            }
        }
        result.chart_overlay = result.commands.len();
        for item in pie.bubbles {
            if item.opacity <= 0. || item.text.is_empty() {
                continue;
            }
            let spans = if styled { item.spans } else { &[] };
            let label = line(item.text, 13., None, false, spans)?;
            let label_width = label.width.ceil();
            let label_height = label.height;
            let width = label_width + BUBBLE_PADDING_X;
            let height = label_height + BUBBLE_PADDING_Y;
            let box_frame = Frame {
                x: frame.x + item.origin[0] - width / 2.,
                y: frame.y + item.origin[1] - height / 2.,
                width,
                height,
            };
            let radius = BUBBLE_CORNER_RADIUS.min(width / 2.).min(height / 2.) as f32;
            let text_x = box_frame.x + ((width - label_width) / 2.).round();
            let text_y = box_frame.y + ((height - label_height) / 2.).round();
            result.rect(box_frame, packed(pie.bubble_plate, item.opacity), radius);
            result.label_faded(
                label,
                text_x,
                text_y,
                spans.is_empty().then(|| packed(pie.foreground, 1.)),
                item.opacity as f32,
            );
        }
        Ok(result)
    }
}
