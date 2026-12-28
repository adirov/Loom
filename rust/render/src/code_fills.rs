use super::{BoxShape, Command, Error, Frame, Label, Quad, Snapshot, StepFills, TextLine, packed};
use loom_motion::CodeDigitMotion;
use loom_runtime::{controls::code_entry::CodeCells, display::CodeFieldSample};

impl StepFills {
    pub fn code_field(
        sample: &CodeFieldSample,
        page: &Snapshot<'_, '_>,
        frame: Frame,
        mut line: impl FnMut(&str) -> Result<Label, Error>,
    ) -> Result<Self, Error> {
        let mut drawing = Self::default();
        let cells = CodeCells::new(frame, sample.count).frames().enumerate();
        let cells: Vec<Frame> = cells.map(|(at, cell)| Frame { x: cell.x + sample.shift(at), ..cell }).collect();
        if let Some(index) = sample.outlined
            && let Some(&cell) = cells.get(index)
        {
            let accent = packed(page.layout.theme.token("accent"), 1.);
            drawing.commands.push(Command::Quad(drawing.quads.len() as u32));
            drawing.quads.push(Quad {
                shape: BoxShape {
                    frame: cell,
                    radii: [10.; 4],
                    smooth: true,
                },
                color: packed(page.layout.theme.token("surface"), 1.),
                border: 1.,
                border_color: accent,
                gradient: None,
            });
        }
        let ink = packed(
            page.layout
                .theme
                .token(if sample.disabled { "secondary" } else { "text" }),
            1.,
        );
        let mut digit_buf = [0u8; 1];
        for item in &sample.digits {
            if item.pose.opacity <= 0.0 || item.digit > 9 {
                continue;
            }
            let Some(&cell) = cells.get(item.cell) else {
                continue;
            };
            digit_buf[0] = b'0' + item.digit;
            let text = std::str::from_utf8(&digit_buf).map_err(|_| Error::Index)?;
            let label = line(text)?;
            let [fx, fy, fw, fh] = CodeDigitMotion::frame(label.width, label.height);
            let x = cell.x + fx;
            let y = cell.y + fy;
            let pose = item.pose;
            let (mid_x, mid_y) = (x + fw / 2.0, y + fh / 2.0);
            drawing.commands.push(Command::Text(drawing.text.len() as u32));
            drawing.text.push(TextLine {
                block: label.block,
                line: 0,
                x: (x * pose.scale + (mid_x - mid_x * pose.scale)) as f32,
                baseline: ((y + label.ascent) * pose.scale + (mid_y + pose.rise - mid_y * pose.scale)) as f32,
                scale: pose.scale as f32,
                opacity: pose.opacity as f32,
                tint: Some(ink),
            });
        }
        Ok(drawing)
    }
}
