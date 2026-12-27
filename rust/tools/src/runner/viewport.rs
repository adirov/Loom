use super::values::reason;
use crate::{Value, protocol::object, scenario::Scenario};
use loom_compiler::Document;
use loom_runtime::{
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{PageLayout, TextHost, TextItem},
        tree::Kind,
    },
    model::Frame,
    session::Session,
};

pub(super) fn measure(text: &str, max_width: f64) -> (f64, usize) {
    let columns = (max_width / 7.).floor().max(1.) as usize;
    let mut width = 0;
    let mut lines = 0;
    for line in text.split('\n') {
        let count = line.chars().count();
        width = width.max(count.min(columns));
        lines += count.div_ceil(columns).max(1);
    }
    (width as f64 * 7., lines)
}

struct Fallback;
impl TextHost for Fallback {
    fn text(&mut self, item: TextItem<'_>, max_width: f64) -> TextAnswer {
        let (width, mut lines) = measure(item.text, max_width);
        if item.line_limit > 0 {
            lines = lines.min(item.line_limit as usize)
        }
        TextAnswer {
            size: Size {
                width: width.min(max_width.max(0.)),
                height: lines as f64 * 16.,
            },
            reusable: true,
        }
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

pub(super) struct Viewport {
    pub page: PageLayout,
    pub size: Size,
}

pub(super) fn record(frame: Frame) -> Value {
    object([
        ("x", Value::Double(frame.x)),
        ("y", Value::Double(frame.y)),
        ("width", Value::Double(frame.width)),
        ("height", Value::Double(frame.height)),
    ])
}

impl Viewport {
    pub fn new(doc: &Document, scenario: &Scenario) -> Self {
        let dim = |key: &str, value: Option<f64>, default: f64| {
            value
                .or_else(|| {
                    doc.meta
                        .get(key)?
                        .as_double()
                        .filter(|v| (1.0..=2048.).contains(v))
                })
                .unwrap_or(default)
        };
        let size = Size {
            width: dim("width", scenario.width, 400.),
            height: dim("height", scenario.height, 700.),
        };
        let mut page = PageLayout::default();
        page.layout.right_to_left = scenario.direction.as_deref() == Some("rtl");
        page.theme =
            loom_runtime::display::Theme::standard(scenario.theme.as_deref() == Some("dark"));
        Self { page, size }
    }
    pub fn show(
        &mut self,
        session: &mut Session<'_>,
        now: f64,
        reduces_motion: bool,
    ) -> Result<(), String> {
        self.page
            .show(session, &mut Fallback, self.size)
            .map_err(reason)?;
        self.page
            .move_scrolls(
                session,
                &mut Fallback,
                self.size,
                loom_runtime::layout::flights::Moment {
                    now,
                    reduces_motion,
                },
            )
            .map_err(reason)?;
        Ok(())
    }
    pub fn scrollable(&self, i: usize) -> bool {
        self.page
            .element(i)
            .is_some_and(|e| matches!(self.page.layout.n(e).kind, Kind::Scroll | Kind::HScroll))
    }
    pub fn scroll(&mut self, i: usize, distance: f64) -> bool {
        self.page
            .element(i)
            .is_some_and(|e| self.page.scroll_by(e, distance))
    }
    pub fn furthest(&self, i: usize) -> f64 {
        let tree = &self.page.layout.tree;
        self.page.element(i).map_or(0., |e| {
            if tree.n(e).kind == Kind::HScroll {
                (tree.content(e).width - tree.n(e).frame.width).max(0.)
            } else {
                tree.max_offset(e)
            }
        })
    }
    pub fn position(&self, i: usize) -> f64 {
        let Some(e) = self.page.element(i) else {
            return 0.;
        };
        let tree = &self.page.layout.tree;
        let offset = tree.offset(e);
        if tree.n(e).kind == Kind::HScroll {
            offset.x
        } else {
            offset.y
        }
    }
    pub(super) fn has_size(&self, i: usize) -> bool {
        self.page.element(i).is_some_and(|e| {
            let f = self.page.layout.n(e).frame;
            f.width > 0. && f.height > 0.
        })
    }
    pub(super) fn active(&self, i: usize) -> bool {
        use loom_runtime::layout::tree::NIL;
        let Some(mut element) = self.page.element(i) else {
            return false;
        };
        let tree = &self.page.layout.tree;
        while let Some(parent) = tree.host(element) {
            if tree.n(parent).kind == Kind::Fits {
                let mut chosen = tree.chosen(parent);
                while chosen != element && chosen != NIL && chosen != parent {
                    chosen = tree.n(chosen).parent;
                }
                if chosen != element {
                    return false;
                }
            }
            element = parent;
        }
        true
    }
    pub fn bounds(&self, i: usize) -> (Frame, bool) {
        let Some(e) = self.page.element(i) else {
            return (Frame::default(), false);
        };
        let tree = &self.page.layout.tree;
        let mut frame = tree.n(e).frame;
        let mut ancestor = tree.host(e);
        let intersects = |f: &Frame, w: f64, h: f64| {
            f.x < w && f.y < h && f.x + f.width > 0. && f.y + f.height > 0.
        };
        let mut visible = frame.width > 0. && frame.height > 0.;
        while let Some(a) = ancestor {
            let node = tree.n(a);
            if matches!(node.kind, Kind::Scroll | Kind::HScroll) {
                let offset = tree.offset(a);
                frame.x -= offset.x;
                frame.y -= offset.y;
                visible &= intersects(&frame, node.frame.width, node.frame.height);
            }
            frame.x += node.frame.x;
            frame.y += node.frame.y;
            ancestor = tree.host(a);
        }
        (
            frame,
            visible && intersects(&frame, self.size.width, self.size.height),
        )
    }
}
