use super::{
    Error, Snapshot, desktop_rows, packed,
    resources::{Face, Paragraphs, ShapedText},
};
use loom_render::{
    runtime::{Align, Point, Size},
    tooltip::{Ink, TooltipDrawing, starts_right_to_left, tooltip_frame},
};

const LINES: usize = 20;

#[derive(Clone, Copy, PartialEq)]
struct Key {
    at: Point,
    viewport: Size,
    colors: [u32; 3],
    resources: (u64, u64),
}

#[derive(Default)]
pub(super) struct Tooltip {
    shown: Option<(String, Key)>,
    block: Option<ShapedText>,
    generation: u64,
}

impl Key {
    fn of<'a>(snapshot: &Snapshot<'a, '_>) -> Option<(&'a str, Self)> {
        let tip = snapshot.tooltip?;
        let theme = &snapshot.layout.theme;
        let color = |token, other| packed(theme.color_or(Ink::NONE, token, other), 1.);
        let key = Self {
            at: tip.at,
            viewport: snapshot.viewport,
            colors: [
                color("tooltipText", "text"),
                color("tooltip", "background"),
                color("tooltipBorder", "separator"),
            ],
            resources: (snapshot.session_id, snapshot.resources),
        };
        Some((tip.text, key))
    }
}

impl Tooltip {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_current(&self, snapshot: &Snapshot<'_, '_>) -> bool {
        self.shown.as_ref().map(|(text, key)| (text.as_str(), *key)) == Key::of(snapshot)
    }

    pub fn prepare(
        &mut self,
        drawing: &mut Option<TooltipDrawing>,
        paragraphs: &mut Paragraphs,
        snapshot: &Snapshot<'_, '_>,
    ) -> Result<(), Error> {
        if self.is_current(snapshot) {
            return Ok(());
        }
        self.shown = None;
        self.block = None;
        *drawing = None;
        self.generation += 1;
        let Some((text, tip)) = Key::of(snapshot) else { return Ok(()) };
        let [color, fill, border] = tip.colors;
        let face = Face {
            family: super::family(400.),
            size: 11.,
            weight: 400.,
            flags: 0,
            color,
        };
        let width = (tip.viewport.width - 24.).clamp(40., 300.);
        let laid = desktop_rows::plain(paragraphs, text, face, width, LINES)?;
        let mut widths = Vec::new();
        let measured = laid.measured(&mut widths, width)?;
        let frame = tooltip_frame(measured.size, tip.at, tip.viewport);
        let align = if starts_right_to_left(text) { Align::End } else { Align::Start };
        let mut lines = Vec::new();
        measured.place([frame.x + 8., frame.y + 4.], align, false, &mut lines)?;
        *drawing = Some(TooltipDrawing::new(frame, fill, border, lines));
        self.block = Some(laid.block);
        self.shown = Some((text.to_owned(), tip));
        Ok(())
    }
}
