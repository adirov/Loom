use super::{Error, Frame, Label, MAX_COMMANDS, StepFills, packed};
use loom_runtime::display::PieLabels;

const BUBBLE_CORNER_RADIUS: f64 = 10.;
const BUBBLE_PADDING_X: f64 = 16.;
const BUBBLE_PADDING_Y: f64 = 10.;

impl StepFills {
    pub fn pie(
        pie: PieLabels<'_>,
        frame: Frame,
        mut line: impl FnMut(&str, f32, Option<f64>, bool) -> Result<Label, Error>,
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
            let label = line(&text, size as f32, None, true)?;
            let x = frame.x + x - label.width / 2.;
            let y = frame.y + y - label.height / 2.;
            result.label(label, x, y, packed(pie.tint, 1.));
        }
        if !pie.text.is_empty() {
            let limit = pie.layout.total_limit();
            for size in (1..=15).rev() {
                let mut digits: f64 = 0.;
                let mut total = pie.layout.size;
                total.width = 0.;
                for digit in '0'..='9' {
                    let label = line(&digit.to_string(), size as f32, None, true)?;
                    if digit == '0' {
                        total.height = label.height;
                    }
                    digits = digits.max(label.width.ceil());
                }
                let mut cells = Vec::new();
                let mut remaining = if size < 6 { limit - 4. } else { f64::MAX };
                let mut x = 0.;
                for c in pie.text.chars() {
                    let label = line(
                        &c.to_string(),
                        size as f32,
                        (size < 6).then_some(remaining.max(0.)),
                        true,
                    )?;
                    let width = label.width.ceil();
                    let slot = if c.is_ascii_digit() {
                        width.max(digits)
                    } else {
                        width
                    };
                    cells.push((x, label));
                    remaining -= slot.max(4.) - 2.;
                    x += if c == ' ' { 4. } else { width };
                    total.width += if c == ' ' { 4. } else { slot };
                    if total.width > limit && size > 1 {
                        break;
                    }
                }
                if total.width <= limit || size == 1 {
                    let origin = pie.layout.total_frame(total);
                    for (x, label) in cells {
                        result.label(
                            label,
                            frame.x + origin.x + x,
                            frame.y + origin.y,
                            packed(pie.foreground, 1.),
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
            let label = line(item.text, 13., None, false)?;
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
                packed(pie.foreground, 1.),
                item.opacity as f32,
            );
        }
        Ok(result)
    }
}
