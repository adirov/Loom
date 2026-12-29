use super::motion::FRAME;
use super::scene::{Pen, Shell, Step};
use super::theme::Ink;
use crate::controls::page::scroll_position;
use crate::controls::scroll::{Indicator, Scroller};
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
    style: Option<Indicator>,
}

#[derive(Default)]
pub(crate) struct Scrollers {
    pub(crate) style: Option<Indicator>,
    now: f64,
    shown: [Option<Shown>; 2],
}

impl Shown {
    fn timing(self) -> (f64, f64) {
        self.style.map_or((HOLD, FADE), |s| (s.hold, s.fade))
    }

    fn strength(self, now: f64) -> f64 {
        let (hold, fade) = self.timing();
        self.left.map_or(1., |left| Scroller::strength(now - left, hold, fade))
    }
}

impl Scrollers {
    pub fn shows(&self) -> bool {
        self.shown.iter().flatten().any(|bar| bar.strength(self.now) > 0.)
    }
}

impl PageLayout {
    pub(crate) fn scroller_scale(&self) -> f64 {
        if self.native_loops { self.layout.scale.max(1.) } else { 0. }
    }

    pub(crate) fn follow_scrollers(&mut self, session: &Session<'_>, bars: &mut Bars, time: f64) -> Result<()> {
        self.scrollers.now = time;
        let faded = bars.scrolled.filter(|&(id, _)| bars.shown != Some(id));
        let mut shown = [None; 2];
        if !self.native_loops {
            let asked = [bars.shown.map(|id| (id, None)), faded.map(|(id, at)| (id, Some(at)))];
            for (shown, (id, left)) in shown.iter_mut().zip(asked).filter_map(|(shown, asked)| Some((shown, asked?))) {
                let Some(element) = self.live(id).filter(|&e| matches!(self.layout.tree.n(e).kind, Kind::Scroll | Kind::TokenField)) else { continue };
                let style = self.scrollers.style.filter(|_| self.layout.tree.n(element).kind == Kind::Scroll);
                let bar = Shown { element, insets: [0.; 2], left, style };
                if bar.strength(time) <= 0. {
                    bars.scrolled = None;
                    continue;
                }
                *shown = self.scroller_insets(session, element)?.map(|insets| Shown { insets, ..bar });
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

    fn shown_scroller(&self, element: u32) -> Option<Shown> {
        self.scrollers.shown.iter().flatten().find(|s| s.element == element).copied()
    }

    pub(crate) fn indicator_strength(&self, element: u32) -> f64 {
        self.shown_scroller(element).map_or(0., |s| s.strength(self.scrollers.now))
    }

    pub(super) fn put_scroller(&self, e: u32, frame: Frame, pen: &mut Pen<'_>) {
        let Some(shown) = self.shown_scroller(e) else { return };
        let (position, _, chrome) = scroll_position(&self.layout.tree, e);
        let holds_tokens = self.layout.tree.n(e).kind == Kind::TokenField;
        let margin = if holds_tokens { Scroller::TOKENS_MARGIN } else { 0.0 };
        let insets = shown.style.map_or(shown.insets, |style| style.insets(shown.insets, chrome));
        let Some(bar) = Scroller::over(&position, insets, margin) else { return };
        let (hold, _) = shown.timing();
        let age = shown.left.map(|left| self.scrollers.now - left);
        let strength = shown.strength(self.scrollers.now);
        if strength <= 0.0 {
            return;
        }
        if let Some(age) = age {
            pen.again(if age < hold { hold - age } else { FRAME });
        }
        let expanded = age.is_none();
        let width = match (holds_tokens, expanded) {
            (false, false) => Scroller::WIDTH,
            (false, true) => Scroller::HOVER_WIDTH,
            (true, false) => Scroller::TOKENS_WIDTH,
            (true, true) => Scroller::TOKENS_HOVER_WIDTH,
        };
        let (width, inset, radius) = if let Some(style) = shown.style {
            let width = if expanded { style.expanded } else { style.width };
            (width, style.inset, Scroller::radius(width, expanded, style.radius))
        } else {
            (width, Scroller::INSET, width / 2.)
        };
        let (y, height) = bar.knob(position.value, self.scroller_scale());
        let knob = Frame {
            x: frame.x + frame.width - inset - width,
            y: frame.y + y,
            width,
            height,
        };
        let mut color = if let Some(style) = shown.style {
            style.color.unwrap_or_else(|| {
                let mut color = self.theme.color(Ink::NONE, "secondary");
                color[3] = 0.6;
                color
            })
        } else {
            let mut color = self.theme.color(Ink::NONE, "text");
            color[3] *= SHADE;
            color
        };
        color[3] *= strength;
        pen.put(Step::Fill { shell: Shell { frame: knob, radii: [radius; 4], smooth: false }, color });
    }
}
