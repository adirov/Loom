use super::{Edges, Insets, Mode, Rect, Split, max, min};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub content_minimum: f64,
    pub handle_width: f64,
    pub overlay_inset: f64,
    pub parallax: f64,
    pub corner: f64,
    pub dim: f64,
    pub collapse_width: f64,
    pub slide: f64,
    pub replace: f64,
}

impl Default for Tokens {
    fn default() -> Self {
        Self {
            content_minimum: 350.,
            handle_width: 10.,
            overlay_inset: 56.,
            parallax: 0.3,
            corner: 20.,
            dim: 0.22,
            collapse_width: 100.,
            slide: 0.2,
            replace: 0.35,
        }
    }
}

impl Tokens {
    pub fn set(&mut self, name: &str, value: f64) {
        match name {
            "splitContentMinimum" => self.content_minimum = value,
            "splitHandleWidth" => self.handle_width = value,
            "splitOverlayInset" => self.overlay_inset = value,
            "splitParallax" => self.parallax = value / 100.,
            "navigationCornerRadius" => self.corner = value,
            "splitDim" => self.dim = value / 100.,
            "splitCollapseWidth" => self.collapse_width = value,
            "splitSlide" => self.slide = value / 1000.,
            "splitReplace" => self.replace = value / 1000.,
            _ => {}
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Proportion {
    pub min: f64,
    pub max: f64,
}

impl Proportion {
    pub fn is_set(&self) -> bool {
        self.min != 0. || self.max != 0.
    }

    fn fills(&self) -> bool {
        self.max == f64::MAX
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accessory {
    pub pane: u64,
    pub trails: bool,
    pub collapsed_width: f64,
}

#[derive(Debug)]
pub(super) struct Pane {
    pub id: u64,
    pub proportion: Proportion,
    pub is_fixed: bool,
    pub insets: Option<Insets>,
    pub frame: Rect,
}

#[derive(Debug, Default)]
pub(super) struct Columns {
    pub handle: Rect,
    pub edges: Edges,
    pub end: f64,
    pub available: f64,
    pub overlays: bool,
    pub content: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PanePlace {
    pub frame: Rect,
    pub leading: f64,
    pub trailing: f64,
    pub has_slot: bool,
}

impl Split {
    pub fn insert(&mut self, index: usize, proportion: Proportion, frame: Rect) -> u64 {
        let id = self.name();
        let pane = Pane { id, proportion, is_fixed: false, insets: Some(Insets::default()), frame };
        self.panes.insert(index.min(self.panes.len()), pane);
        id
    }

    pub fn remove(&mut self, pane: u64) {
        self.panes.retain(|item| item.id != pane);
        self.accessory = self.accessory.filter(|accessory| accessory.pane != pane);
    }

    pub fn lose(&mut self, pane: u64) {
        if let Some(pane) = self.pane(pane) {
            pane.insets = None;
        }
    }

    pub fn set_proportion(&mut self, pane: u64, proportion: Proportion) {
        if let Some(pane) = self.pane(pane) {
            pane.proportion = proportion;
        }
    }

    pub fn set_fixed(&mut self, pane: u64, is_fixed: bool) {
        if let Some(pane) = self.pane(pane) {
            pane.is_fixed = is_fixed;
        }
    }

    pub fn set_accessory(&mut self, accessory: Accessory, width: f64) {
        if let Some(pane) = self.pane(accessory.pane) {
            pane.is_fixed = true;
            pane.proportion = Proportion { min: width, max: width };
            self.accessory = Some(accessory);
        }
    }

    fn pane(&mut self, id: u64) -> Option<&mut Pane> {
        self.panes.iter_mut().find(|pane| pane.id == id)
    }

    fn live_accessory(&self) -> Option<(usize, Accessory)> {
        let accessory = self.accessory?;
        let index = self.panes.iter().position(|pane| pane.id == accessory.pane)?;
        self.panes[index].insets.map(|_| (index, accessory))
    }

    pub(super) fn accessory_width(&self, collapsed: bool) -> f64 {
        self.live_accessory().map_or(0., |(index, accessory)| {
            if collapsed { accessory.collapsed_width } else { self.panes[index].proportion.min }
        })
    }

    fn fixed(&self) -> impl Iterator<Item = &Pane> {
        self.panes.iter().filter(|pane| pane.is_fixed && pane.insets.is_some())
    }

    pub fn fixed_count(&self) -> usize {
        self.fixed().count()
    }

    pub(super) fn fixed_width(&self, collapsed: bool) -> f64 {
        self.fixed().fold(0., |sum, pane| {
            let accessory = self.accessory.filter(|accessory| collapsed && accessory.pane == pane.id);
            sum + accessory.map_or(pane.proportion.min, |accessory| accessory.collapsed_width)
        })
    }

    pub fn fixed_leading_width(&self) -> f64 {
        self.fixed_width(self.mode == Mode::Minimized)
    }

    pub(super) fn is_right(&self, trails: bool) -> bool {
        trails != self.host.right_to_left
    }

    pub fn list_on_right(&self) -> bool {
        self.is_right(self.host.list_trails)
    }

    pub fn arrange(&mut self, insets: &[Option<Insets>]) {
        for (pane, insets) in self.panes.iter_mut().zip(insets) {
            pane.insets = *insets;
        }
        let size = self.host.size;
        let is_collapsed = self.mode == Mode::Minimized;
        let accessory = self.live_accessory();
        let accessory_right = accessory.is_some_and(|(_, accessory)| self.is_right(accessory.trails));
        let last = self.panes.len().saturating_sub(1);
        let list = self.panes[..last]
            .iter()
            .position(|pane| pane.insets.is_some() && !pane.is_fixed)
            .filter(|_| self.mode.has_handle());
        let list_right = list.is_some() && self.list_on_right();
        let reserves_right = list_right || (list.is_none() && accessory_right);
        let reserved = min(max(0., size.width), self.accessory_width(is_collapsed));
        let (mut x, mut end) = (0., size.width - if reserves_right { reserved } else { 0. });
        let mut accessory_x = if reserves_right { end } else { 0. };
        let mut handle = None;
        let minimums: Vec<f64> =
            self.panes.iter().map(|pane| pane.insets.map_or(0., |_| pane.proportion.min)).collect();
        for (index, pane) in self.panes.iter_mut().enumerate() {
            let is_last = index == last;
            let is_list = Some(index) == list;
            let is_accessory = accessory.is_some_and(|(own, _)| own == index);
            let moves = is_list && list_right;
            let insets = pane.insets.unwrap_or_default();
            let proposed = if pane.insets.is_some() && pane.proportion.fills() && !is_last {
                end - x - minimums[index + 1..].iter().sum::<f64>()
            } else {
                minimums[index]
            };
            let space = end - if accessory.is_some() && is_list { x } else { 0. };
            let fitting = if is_collapsed { proposed } else { min(proposed, space - self.tokens.content_minimum) };
            let width = max(0., min(end - x, fitting));
            let origin = if moves { end - width } else { x };
            let mut left = origin;
            if moves && accessory.is_some() && !accessory_right {
                left += reserved;
                accessory_x = origin;
            } else if is_list && !moves && accessory.is_some() && accessory_right {
                left -= reserved;
                accessory_x = left + width;
            } else if is_accessory && !reserves_right {
                accessory_x = x;
            }
            let height = max(0., size.height - insets.top - insets.bottom);
            let frame = if is_last {
                Rect::new(0., insets.top, size.width, height)
            } else {
                let inset = if moves { insets.trailing } else { insets.leading };
                Rect::new(left + inset, insets.top, max(0., width - insets.leading - insets.trailing), height)
            };
            if pane.insets.is_some() {
                pane.frame = frame;
            }
            if is_list {
                handle = Some(match (accessory.is_some(), list_right) {
                    (true, false) => x + width,
                    (true, true) => origin,
                    (false, false) => pane.frame.origin.x + pane.frame.size.width,
                    (false, true) => pane.frame.origin.x,
                });
            }
            let advance = match (pane.insets.is_none() || is_last, is_accessory) {
                (true, _) => 0.,
                (_, true) if reserves_right => 0.,
                (_, true) => reserved,
                _ => width,
            };
            if moves { end -= advance } else { x += advance }
        }
        if let Some((index, _)) = accessory {
            let insets = self.panes[index].insets.unwrap_or_default();
            self.panes[index].frame = Rect::new(
                accessory_x + insets.leading,
                insets.top,
                max(0., reserved - insets.leading - insets.trailing),
                max(0., size.height - insets.top - insets.bottom),
            );
        }
        let width = self.tokens.handle_width;
        self.columns.handle = handle.map_or(Rect::ZERO, |edge| Rect::new(edge - width / 2., 0., width, size.height));
        self.columns.overlays = false;
        self.columns.content = (!self.panes.is_empty())
            .then_some(last)
            .filter(|&last| self.panes[last].insets.is_some() && accessory.is_none_or(|(own, _)| own != last));
        if self.has_content() {
            self.columns.edges = Edges { leading: x, trailing: max(0., size.width - end) };
            self.columns.end = end;
            self.columns.available = end - x;
        }
        self.reserve_dock();
        self.arrange_dock();
    }

    pub(super) fn shown_edges(&self) -> Edges {
        self.slide.as_ref().map_or(self.columns.edges, |slide| slide.edges(self.columns.edges))
    }

    pub(super) fn shown_end(&self) -> f64 {
        self.columns.end + self.columns.edges.trailing - self.shown_edges().trailing
    }

    pub(super) fn shown_frame(&self, pane: &Pane) -> Rect {
        self.slide.as_ref().map_or(pane.frame, |slide| slide.frame(pane.id, pane.frame))
    }

    pub fn has_content(&self) -> bool {
        self.columns.content.and_then(|index| self.panes.get(index)).is_some_and(|pane| pane.insets.is_some())
    }

    pub fn place(&self, index: usize) -> PanePlace {
        let Some(pane) = self.panes.get(index) else {
            return PanePlace::default();
        };
        let (mut leading, mut trailing) = (0., 0.);
        if self.columns.content == Some(index) {
            let edges = self.shown_edges();
            let reserved = if self.columns.overlays { 0. } else { self.dock.shown };
            let is_left = self.host.right_to_left;
            leading = edges.leading + if is_left { reserved } else { 0. };
            trailing = edges.trailing + if is_left { 0. } else { reserved };
        }
        PanePlace {
            frame: self.shown_frame(pane),
            leading,
            trailing,
            has_slot: pane.insets.is_some() && self.accessory.is_none_or(|accessory| accessory.pane != pane.id),
        }
    }
}
