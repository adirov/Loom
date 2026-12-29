use super::values::reason;
use crate::{Value, protocol::object, scenario::Scenario};
use loom_compiler::Document;
use loom_runtime::{
    host::{DrawsSymbol, TextQueries, TextStyles},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        flights::Moment,
        page::{ImageItem, PageLayout, TextHost, TextItem},
        tree::Kind,
    },
    model::Frame,
    session::{EvaluatedProperty, Session},
};
use std::cell::RefCell;

pub(super) fn rows(text: &str, max_width: f64) -> impl Iterator<Item = (usize, usize)> {
    let columns = (max_width / 7.).floor().max(1.) as usize;
    let mut lines = text.split('\n');
    let mut line = lines.next();
    let mut end = 0;
    std::iter::from_fn(move || {
        let left = line?;
        let (row, rest) = if left.len() <= columns {
            (left, "")
        } else {
            let cut = left.char_indices().nth(columns);
            left.split_at(cut.map_or(left.len(), |(at, _)| at))
        };
        end += row.len();
        line = Some(rest).filter(|rest| !rest.is_empty());
        if line.is_none() {
            line = lines.next();
            end += usize::from(line.is_some());
        }
        Some((end, row.chars().count()))
    })
}

fn measure(text: &str, max_width: f64) -> (f64, usize) {
    let (width, lines) = rows(text, max_width).fold((0, 0), |(width, lines), (_, count)| {
        (width.max(count), lines + 1)
    });
    (width as f64 * 7., lines)
}

#[derive(Clone, Copy)]
pub enum Fonts {
    Fixed,
    Host(fn(&Scenario) -> Box<dyn LayoutHost>),
}

#[derive(Clone, Copy)]
pub(super) struct Fallback;
impl Fallback {
    pub(super) fn size(self, text: &str, max_width: f64, line_limit: i64) -> (Size, usize) {
        let (width, mut lines) = measure(text, max_width);
        if line_limit > 0 {
            lines = lines.min(line_limit as usize)
        }
        let size = Size {
            width: width.min(max_width.max(0.)),
            height: lines as f64 * 16.,
        };
        (size, lines)
    }
}
impl TextHost for Fallback {
    fn text_lines(
        &mut self,
        item: TextItem<'_>,
        width: f64,
        _: &Session<'_>,
    ) -> Option<(f64, usize)> {
        Some(measure(item.text, width))
    }
    fn text(&mut self, item: TextItem<'_>, max_width: f64) -> TextAnswer {
        TextAnswer {
            size: self.size(item.text, max_width, item.line_limit).0,
            reusable: true,
        }
    }
    fn segment_width(&mut self, label: &str, _: f32) -> Option<f64> {
        Some(measure(label, f64::INFINITY).0)
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
    fn page_image(&mut self, item: ImageItem<'_>, _: &Session<'_>) -> Size {
        let side = 20.;
        Size {
            width: item.width.or(item.height).unwrap_or(side),
            height: item.height.or(item.width).unwrap_or(side),
        }
    }
    fn field_prompt(
        &mut self,
        item: TextItem<'_>,
        width: f64,
        _: &Session<'_>,
        _: &[EvaluatedProperty],
    ) -> Option<TextAnswer> {
        Some(self.text(item, width))
    }
}

pub trait LayoutHost {
    fn glass_label_width(&mut self, _text: &str, _size: f32) -> Option<f64> {
        None
    }
    fn text_queries(&self) -> Option<TextQueries> {
        None
    }
    fn symbols(&self) -> Option<DrawsSymbol> {
        None
    }
    fn set_text_styles(&mut self, _styles: Option<&TextStyles>) {}
    fn lines(
        &mut self,
        item: TextItem<'_>,
        width: f64,
        session: &Session<'_>,
    ) -> Option<(f64, usize)>;
    fn show(
        &mut self,
        page: &mut PageLayout,
        session: &mut Session<'_>,
        size: Size,
        moment: Moment,
    ) -> Result<(), String>;
}

impl<T: TextHost> LayoutHost for T {
    fn glass_label_width(&mut self, text: &str, size: f32) -> Option<f64> {
        self.line_size(text, size, 400., None)
            .map(|line| line.width)
            .or_else(|| self.weighted_width(text, size, "regular"))
            .or_else(|| self.segment_width(text, size))
    }
    fn text_queries(&self) -> Option<TextQueries> {
        TextHost::text_queries(self)
    }
    fn symbols(&self) -> Option<DrawsSymbol> {
        TextHost::symbols(self)
    }
    fn set_text_styles(&mut self, styles: Option<&TextStyles>) {
        TextHost::set_text_styles(self, styles)
    }
    fn lines(
        &mut self,
        item: TextItem<'_>,
        width: f64,
        session: &Session<'_>,
    ) -> Option<(f64, usize)> {
        self.text_lines(item, width, session)
    }
    fn show(
        &mut self,
        page: &mut PageLayout,
        session: &mut Session<'_>,
        size: Size,
        moment: Moment,
    ) -> Result<(), String> {
        session
            .project(|session| {
                page.show(session, self, size)?;
                page.move_scrolls(session, self, size, moment).map(|_| ())
            })
            .map_err(reason)
    }
}

pub(super) struct Viewport<'a> {
    pub page: PageLayout,
    pub size: Size,
    host: RefCell<&'a mut dyn LayoutHost>,
}

pub(super) fn record(frame: Frame) -> Value {
    object([
        ("x", Value::Double(frame.x)),
        ("y", Value::Double(frame.y)),
        ("width", Value::Double(frame.width)),
        ("height", Value::Double(frame.height)),
    ])
}

fn clip_rect(f: Frame, w: f64, h: f64) -> Option<Frame> {
    let x = f.x.max(0.);
    let y = f.y.max(0.);
    let right = (f.x + f.width).min(w);
    let bottom = (f.y + f.height).min(h);
    (right > x && bottom > y).then_some(Frame {
        x,
        y,
        width: right - x,
        height: bottom - y,
    })
}

impl<'a> Viewport<'a> {
    pub fn new(
        doc: &Document,
        scenario: &Scenario,
        host: &'a mut dyn LayoutHost,
        backing: Option<f64>,
        theme: loom_runtime::display::Theme,
    ) -> Self {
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
        page.wave_seed = Some(1);
        if let Some(backing) = backing {
            page.layout.scale = backing;
        }
        page.layout.right_to_left = scenario.direction.as_deref() == Some("rtl");
        page.theme = theme;
        Self {
            page,
            size,
            host: RefCell::new(host),
        }
    }
    pub(super) fn menu_segment(
        &self,
        choice: &loom_runtime::controls::choice::ChoiceInput,
        tree: &loom_runtime::controls::hit::HitTree<'_>,
        x: f64,
    ) -> Option<usize> {
        choice.menu_segment_on(&self.page, tree, x, |label, size| {
            self.host.borrow_mut().glass_label_width(label, size)
        })
    }
    pub fn lines(
        &self,
        session: &Session<'_>,
        index: usize,
        text: &str,
        width: f64,
    ) -> Option<(f64, usize)> {
        let item = TextItem {
            text,
            line_limit: 0,
            instance: index as u32,
        };
        self.host.borrow_mut().lines(item, width, session)
    }
    pub fn show(
        &mut self,
        session: &mut Session<'_>,
        now: f64,
        reduces_motion: bool,
    ) -> Result<(), String> {
        self.page.build_more_rows();
        self.host.get_mut().show(
            &mut self.page,
            session,
            self.size,
            Moment {
                now,
                reduces_motion,
            },
        )
    }
    pub fn scrollable(&self, i: usize) -> bool {
        self.page
            .element(i)
            .is_some_and(|e| matches!(self.page.layout.n(e).kind, Kind::Scroll | Kind::HScroll))
    }
    pub fn scroll(&mut self, i: usize, distance: f64) -> bool {
        self.page.element(i).is_some_and(|e| {
            self.page.cancel_scroll(e);
            let moved = self.page.follow_scroll(e, distance);
            if self.page.builds_rows_later {
                self.page.look_ahead(e, distance, 0.);
            }
            moved || self.page.awaits_rows()
        })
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
    pub(super) fn clipping_ancestor(&self, i: usize) -> Option<(Option<usize>, bool)> {
        let e = self.page.element(i)?;
        let tree = &self.page.layout.tree;
        let mut frame = tree.n(e).frame;
        if !(frame.width > 0. && frame.height > 0.) {
            return None;
        }
        let mut chain = Vec::new();
        let mut child = e;
        let mut ancestor = tree.n(e).parent;
        while ancestor != loom_runtime::layout::tree::NIL {
            let node = tree.n(ancestor);
            if node.kind == Kind::ForEach {
                if tree.is_lazy(ancestor)
                    && let Some((views, dy)) = self.page.pinned_views(ancestor)
                    && (views.contains(&child) || chain.iter().any(|c| views.contains(c)))
                {
                    frame.y += dy;
                }
                chain.clear();
            } else if node.kind.transparent() {
                chain.push(child);
            } else {
                chain.clear();
                let scrolls = matches!(node.kind, Kind::Scroll | Kind::HScroll);
                if scrolls {
                    let offset = tree.offset(ancestor);
                    frame.x -= offset.x;
                    frame.y -= offset.y;
                }
                if (scrolls || self.page.paint(ancestor).clips)
                    && clip_rect(frame, node.frame.width, node.frame.height).is_none()
                {
                    let instance = self.page.instance(ancestor).map(|id| id as usize);
                    return Some((instance, scrolls));
                }
                frame.x += node.frame.x;
                frame.y += node.frame.y;
            }
            child = ancestor;
            ancestor = node.parent;
        }
        None
    }
    pub fn bounds(&self, i: usize) -> (Frame, bool) {
        let Some(e) = self.page.element(i) else {
            return (Frame::default(), false);
        };
        let tree = &self.page.layout.tree;
        let clip = |shown: Option<Frame>, w: f64, h: f64| clip_rect(shown?, w, h);
        let apply_path = |f: Frame, base: Frame, shift: [f64; 2], scale: f64, mirrored: bool| {
            let ax = if mirrored { base.x + base.width } else { base.x };
            let ay = base.y;
            Frame {
                x: ax + (f.x - ax) * scale + shift[0],
                y: ay + (f.y - ay) * scale + shift[1],
                width: f.width * scale,
                height: f.height * scale,
            }
        };
        let mut frame = tree.n(e).frame;
        let mut shown = (frame.width > 0. && frame.height > 0.).then_some(frame);
        if let Some((base, shift, scale, mirrored)) = self.page.scroll_path_transform(e) {
            frame = apply_path(frame, base, shift, scale, mirrored);
            if let Some(s) = &mut shown {
                *s = apply_path(*s, base, shift, scale, mirrored);
            }
        }
        let mut chain = Vec::new();
        let mut child = e;
        let mut ancestor = tree.n(e).parent;
        while ancestor != loom_runtime::layout::tree::NIL {
            let node = tree.n(ancestor);
            if node.kind == Kind::ForEach {
                if tree.is_lazy(ancestor)
                    && let Some((views, dy)) = self.page.pinned_views(ancestor)
                    && (views.contains(&child) || chain.iter().any(|c| views.contains(c)))
                {
                    frame.y += dy;
                    if let Some(s) = &mut shown {
                        s.y += dy;
                    }
                }
                chain.clear();
            } else if node.kind.transparent() {
                chain.push(child);
            } else {
                chain.clear();
                let scrolls = matches!(node.kind, Kind::Scroll | Kind::HScroll);
                if scrolls {
                    let offset = tree.offset(ancestor);
                    frame.x -= offset.x;
                    frame.y -= offset.y;
                    if let Some(s) = &mut shown {
                        s.x -= offset.x;
                        s.y -= offset.y;
                    }
                }
                if scrolls || self.page.paint(ancestor).clips {
                    shown = clip(shown, node.frame.width, node.frame.height);
                }
                frame.x += node.frame.x;
                frame.y += node.frame.y;
                if let Some(s) = &mut shown {
                    s.x += node.frame.x;
                    s.y += node.frame.y;
                }
                if let Some((base, shift, scale, mirrored)) = self.page.scroll_path_transform(ancestor) {
                    frame = apply_path(frame, base, shift, scale, mirrored);
                    if let Some(s) = &mut shown {
                        *s = apply_path(*s, base, shift, scale, mirrored);
                    }
                }
            }
            child = ancestor;
            ancestor = node.parent;
        }
        shown = clip(shown, self.size.width, self.size.height);
        (frame, shown.is_some())
    }
}
