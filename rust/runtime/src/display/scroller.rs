use super::motion::FRAME;
use super::scene::{Pen, Shell, Step};
use super::theme::Ink;
use crate::controls::page::scroll_position;
use crate::controls::scroll::Scroller;
use crate::controls::scroll_bar::Bars;
use crate::layout::page::{PageLayout, insets};
use crate::layout::tree::Kind;
use crate::model::{Frame, Value};
use crate::session::Session;
use crate::values::Result;

const HOLD: f64 = 1.0;
const FADE: f64 = 0.3;
const SHADE: f64 = 0.35;

mod key {
    pub const INDICATORS: u16 = 236;
    pub const INSETS: u16 = 246;
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    element: u32,
    insets: [f64; 2],
    left: Option<f64>,
}

#[derive(Default)]
pub(crate) struct Scrollers {
    now: f64,
    shown: [Option<Shown>; 2],
}

impl Scrollers {
    pub fn shows(&self) -> bool {
        self.shown.iter().flatten().any(|bar| bar.left.is_none_or(|left| self.now - left < HOLD + FADE))
    }
}

impl PageLayout {
    pub(crate) fn scroller_scale(&self) -> f64 {
        if self.native_loops { self.layout.scale.max(1.) } else { 0. }
    }

    pub(crate) fn follow_scrollers(&mut self, session: &Session<'_>, bars: Bars, time: f64) -> Result<()> {
        self.scrollers.now = time;
        let faded = bars.scrolled.filter(|&(id, at)| bars.shown != Some(id) && time - at < HOLD + FADE);
        let mut shown = [None; 2];
        if !self.native_loops {
            let asked = [bars.shown.map(|id| (id, None)), faded.map(|(id, at)| (id, Some(at)))];
            for (shown, (id, left)) in shown.iter_mut().zip(asked).filter_map(|(shown, asked)| Some((shown, asked?))) {
                let Some(element) = self.live(id).filter(|&e| matches!(self.layout.tree.n(e).kind, Kind::Scroll | Kind::TokenField)) else { continue };
                *shown = self.scroller_insets(session, element)?.map(|insets| Shown { element, insets, left });
            }
        }
        self.passes += u64::from(shown != self.scrollers.shown);
        self.scrollers.shown = shown;
        Ok(())
    }

    fn scroller_insets(&self, session: &Session<'_>, e: u32) -> Result<Option<[f64; 2]>> {
        let item = session.instances().get(self.instance_of(e) as usize);
        let props = item.and_then(|item| item.properties.slice(session.properties())).unwrap_or_default();
        let mut found = [0.0; 2];
        for prop in props {
            match prop.key {
                key::INDICATORS if prop.value != Value::Null && !session.values().truth(prop.value)? => return Ok(None),
                key::INSETS => found = insets(session.values(), prop.value)?,
                _ => {}
            }
        }
        Ok(Some(found))
    }

    pub(super) fn put_scroller(&self, e: u32, frame: Frame, pen: &mut Pen<'_>) {
        let Some(shown) = self.scrollers.shown.iter().flatten().find(|shown| shown.element == e) else { return };
        let position = scroll_position(&self.layout.tree, e).0;
        let holds_tokens = self.layout.tree.n(e).kind == Kind::TokenField;
        let margin = if holds_tokens { Scroller::TOKENS_MARGIN } else { 0.0 };
        let Some(bar) = Scroller::over(&position, shown.insets, margin) else { return };
        let age = shown.left.map(|left| self.scrollers.now - left);
        let strength = age.map_or(1.0, |age| Scroller::strength(age, HOLD, FADE));
        if strength <= 0.0 {
            return;
        }
        if let Some(age) = age {
            pen.again(if age < HOLD { HOLD - age } else { FRAME });
        }
        let width = match (holds_tokens, age.is_none()) {
            (false, false) => Scroller::WIDTH,
            (false, true) => Scroller::HOVER_WIDTH,
            (true, false) => Scroller::TOKENS_WIDTH,
            (true, true) => Scroller::TOKENS_HOVER_WIDTH,
        };
        let (y, height) = bar.knob(position.value, self.scroller_scale());
        let knob = Frame {
            x: frame.x + frame.width - Scroller::INSET - width,
            y: frame.y + y,
            width,
            height,
        };
        let mut color = self.theme.color(Ink::NONE, "text");
        color[3] *= SHADE * strength;
        pen.put(Step::Fill { shell: Shell { frame: knob, radii: [width / 2.0; 4], smooth: false }, color });
    }
}
