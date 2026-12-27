use super::{Error, Frame, Label, Snapshot, StepFills, Value, packed};
use loom_runtime::{
    controls::{
        Point,
        pickers::{TimeLayout, TimeValue},
    },
    layout::box_model::Size,
};

impl StepFills {
    pub(super) fn time(
        page: &Snapshot<'_, '_>,
        markers: Value,
        disabled: bool,
        active: Option<usize>,
        frame: Frame,
        line: &mut impl FnMut(&str, f32, f32) -> Result<Label, Error>,
    ) -> Result<Self, Error> {
        let time = TimeValue::read(page.session.values(), markers).map_err(|_| Error::Index)?;
        let mut labels = Vec::with_capacity(4);
        let size = Point { x: frame.width, y: frame.height };
        let layout = TimeLayout::measured(time, size, |text| {
            let label = line(text, TimeLayout::FONT_SIZE, TimeLayout::FONT_WEIGHT)?;
            let size = Size { width: label.width, height: label.height };
            labels.push(label);
            Ok::<_, Error>(size)
        })?;
        let colon = labels.pop().ok_or(Error::Index)?;
        let mut drawing = Self::default();
        let alpha = if disabled { 0.5 } else { 1. };
        let mut place = |label: Label, rect: Frame, token: &str| {
            let x = frame.x + rect.x + (rect.width - label.width) / 2.;
            let y = frame.y + rect.y + (rect.height - label.height) / 2.;
            if token == "accentText" {
                let field = Frame {
                    x: frame.x + rect.x,
                    y: frame.y + rect.y,
                    ..rect
                };
                drawing.rect(field, packed(page.layout.theme.token("accent"), alpha), 4.);
            }
            drawing.label(label, x, y, packed(page.layout.theme.token(token), 1.));
        };
        for (field, (label, rect)) in labels.into_iter().zip(layout.fields).enumerate() {
            place(
                label,
                rect,
                if active == Some(field) {
                    "accentText"
                } else {
                    "text"
                },
            );
        }
        place(colon, layout.separators[0], "secondary");
        if time.seconds.is_some() {
            place(line(":", TimeLayout::FONT_SIZE, TimeLayout::FONT_WEIGHT)?, layout.separators[1], "secondary");
        }
        if disabled {
            for line in &mut drawing.text {
                line.opacity = alpha as f32;
            }
        }
        Ok(drawing)
    }
}
