use super::{BACKDROP_COVER, Drawing, Insets, Rect, SHOWING, Size, Split, Step, TimingCurve, Tween, max, min};

const REPLACING: TimingCurve = TimingCurve::new([0.25, 0.1, 0.25, 1.]);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Request {
    pub pane: Option<u64>,
    pub width: f64,
    pub content_minimum: f64,
    pub animated: bool,
    pub floats: bool,
    pub is_pop: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Docked {
    pub is_covered: bool,
    pub has_current: bool,
    pub sees_current: bool,
    pub has_requested: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrailingHost {
    pub size: Size,
    pub top: f64,
    pub insets: Insets,
    pub is_split: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Trailing {
    pub pane: Option<u64>,
    pub reserved: Option<f64>,
    pub is_suspended: bool,
    pub overlays: bool,
}

#[derive(Debug, Default)]
pub(super) struct Dock {
    pub current: Option<u64>,
    hiding: Option<u64>,
    outgoing: Option<u64>,
    queued: Option<Request>,
    width: f64,
    content_minimum: f64,
    floats: bool,
    animates: bool,
    is_suspended: bool,
    is_pop: bool,
    target: f64,
    pub shown: f64,
    shown_width: f64,
    progress: f64,
    pub showing: Option<Tween>,
    replacing: Option<Tween>,
    slot: Option<Rect>,
    backdrop: Option<Rect>,
    backdrop_opacity: f64,
}

impl Dock {
    pub fn is_animating(&self) -> bool {
        self.showing.is_some() || self.replacing.is_some()
    }

    fn pane(&self) -> Option<u64> {
        self.current.or(self.hiding).filter(|_| !self.is_suspended)
    }
}

impl Split {
    pub fn can_show_trailing(&self, width: f64, content_minimum: f64) -> bool {
        self.columns.available - width >= content_minimum
    }

    pub fn holds(&self, pane: u64) -> bool {
        let dock = &self.dock;
        let queued = dock.queued.and_then(|request| request.pane);
        [dock.current, dock.hiding, dock.outgoing, queued].contains(&Some(pane))
    }

    pub fn current(&self) -> Option<u64> {
        self.dock.current
    }

    pub fn docked(&self) -> Option<u64> {
        self.dock.current.or(self.dock.hiding)
    }

    pub fn take_queued(&mut self) -> Option<Request> {
        self.dock.queued.take()
    }

    pub fn request(&mut self, request: Request, docked: Docked) {
        let dock = &mut self.dock;
        let closes = request.pane.is_none();
        let is_empty = dock.current.is_none() && dock.hiding.is_none() && dock.outgoing.is_none();
        if closes && is_empty && dock.target == 0. && dock.shown == 0. {
            return;
        }
        if dock.outgoing.is_some() {
            dock.queued = Some(request);
            return;
        }
        let was_suspended = dock.is_suspended;
        if let Some(current) = dock.current.filter(|_| closes && docked.is_covered && dock.slot.is_none()) {
            dock.is_suspended = true;
            dock.showing = None;
            dock.shown = 0.;
            dock.target = 0.;
            if !was_suspended {
                self.push(Step::WillDisappear(current, request.animated));
                self.push(Step::DidDisappear(current, request.animated));
            }
            self.push(Step::Layout);
            return;
        }
        let leaving = dock.current.filter(|_| dock.current != request.pane);
        let returns = !closes && dock.current != request.pane && dock.hiding == request.pane;
        dock.current = request.pane;
        dock.is_suspended = false;
        if let Some(leaving) = leaving.filter(|_| was_suspended) {
            self.push(Step::Detach(leaving));
        }
        if let Some(pane) = request.pane {
            self.push(Step::Own(pane));
        }
        if let Some(leaving) = leaving.filter(|_| !was_suspended) {
            self.leave(leaving, request, docked);
        }
        if let Some(pane) = request.pane {
            if returns {
                self.dock.hiding = None;
                self.push(Step::WillAppear(pane, true));
                self.push(Step::DidAppear(pane, true));
            } else if let Some(hiding) = self.dock.hiding {
                self.remove_docked(hiding);
            }
            if was_suspended {
                self.dock.shown = request.width;
                self.dock.target = request.width;
                if docked.has_requested {
                    self.push(Step::WillAppear(pane, false));
                    self.push(Step::DidAppear(pane, false));
                }
            }
            self.dock.width = request.width;
            self.dock.content_minimum = request.content_minimum;
            self.dock.floats = request.floats;
        }
        self.dock.animates =
            request.animated && (!was_suspended || closes) && self.host.has_window && !self.host.resizes;
        self.push(Step::Layout);
    }

    fn leave(&mut self, pane: u64, request: Request, docked: Docked) {
        let slides = request.animated && self.host.has_window && !self.host.resizes && !self.host.reduces_motion;
        if request.pane.is_none() && docked.has_current {
            if let Some(hiding) = self.dock.hiding.filter(|hiding| *hiding != pane) {
                self.remove_docked(hiding);
            }
            self.dock.hiding = Some(pane);
            self.push(Step::WillDisappear(pane, true));
        } else if request.pane.is_some() && slides && docked.has_current && docked.sees_current {
            self.dock.outgoing = Some(pane);
            self.dock.is_pop = request.is_pop;
            self.dock.progress = 0.;
            self.push(Step::WillDisappear(pane, true));
        } else {
            self.remove_docked(pane);
        }
    }

    fn remove_docked(&mut self, pane: u64) {
        let hides = self.dock.hiding.take_if(|hiding| *hiding == pane).is_some();
        let goes = self.dock.outgoing.take_if(|outgoing| *outgoing == pane).is_some();
        self.push(Step::Remove { pane, leaves: !hides && !goes, animated: hides || goes });
    }

    pub(super) fn reserve_dock(&mut self) {
        if self.columns.content.is_none() {
            return;
        }
        let dock = &mut self.dock;
        let animates = std::mem::take(&mut dock.animates) && !self.host.resizes;
        let available = self.columns.available;
        let is_active = dock.current.is_some() && !dock.is_suspended;
        let overlays = dock.floats && dock.pane().is_some() && available < dock.width + dock.content_minimum;
        dock.shown_width =
            if overlays { min(dock.width, max(0., available - self.tokens.overlay_inset)) } else { dock.width };
        self.columns.overlays = overlays;
        let has_room = dock.floats || available - dock.width >= dock.content_minimum;
        let target = if is_active && has_room { dock.shown_width } else { 0. };
        if target == dock.target {
            return;
        }
        dock.target = target;
        if animates && self.host.is_shown {
            let duration = self.tokens.slide;
            dock.showing = Some(Tween { duration, start: self.host.now, from: dock.shown, to: target, curve: SHOWING });
            self.push(Step::Run);
        } else {
            dock.showing = None;
            dock.shown = target;
        }
    }

    fn reserved(&self) -> f64 {
        self.columns.content.map_or(0., |_| self.dock.shown)
    }

    pub(super) fn arrange_dock(&mut self) {
        let (reserved, edges, end, size) = (self.reserved(), self.shown_edges(), self.shown_end(), self.host.size);
        self.dock.backdrop = (self.columns.overlays && reserved > 0.).then(|| {
            if self.host.right_to_left {
                Rect::new(edges.leading, 0., max(0., size.width - edges.leading), size.height)
            } else {
                Rect::new(0., 0., end, size.height)
            }
        });
        if self.dock.backdrop.is_some() {
            self.dock.backdrop_opacity = min(1., reserved / max(1., self.dock.shown_width));
        }
        if reserved > 0. {
            return;
        }
        if let Some(pane) = self.dock.pane() {
            self.dock.replacing = None;
            if let Some(outgoing) = self.dock.outgoing {
                self.remove_docked(outgoing);
            }
            self.remove_docked(pane);
            self.finish_replacement();
        }
    }

    pub fn trailing(&self) -> Trailing {
        let reserved = self.reserved();
        Trailing {
            pane: self.dock.pane().filter(|_| reserved > 0.),
            reserved: (reserved > 0. && !self.columns.overlays).then(|| reserved + self.shown_edges().trailing),
            is_suspended: self.dock.is_suspended,
            overlays: self.columns.overlays,
        }
    }

    pub fn dock(&mut self, host: TrailingHost) -> Rect {
        let (edges, insets, shown) = (self.shown_edges(), host.insets, self.dock.shown);
        let top = if host.is_split { insets.top } else { max(0., insets.top - host.top) };
        let x = if self.host.right_to_left {
            edges.leading + shown - self.dock.shown_width + insets.trailing
        } else {
            let end = if host.is_split { self.shown_end() } else { host.size.width - edges.trailing };
            end - shown + insets.leading
        };
        let width = max(0., self.dock.shown_width - insets.leading - insets.trailing);
        let frame = Rect::new(x, top, width, max(0., host.size.height - top - insets.bottom));
        self.dock.slot = host.is_split.then_some(frame);
        frame
    }

    pub fn undock(&mut self) -> bool {
        self.dock.slot.take().is_some()
    }

    pub fn slot(&self) -> Option<Rect> {
        self.dock.slot
    }

    pub fn backdrop(&self) -> Option<Rect> {
        self.dock.backdrop
    }

    pub fn replace(&mut self) {
        let dock = &mut self.dock;
        let Some(outgoing) = dock.outgoing.filter(|_| dock.replacing.is_none()) else {
            return;
        };
        let top = if dock.is_pop { Some(outgoing) } else { dock.current };
        self.steps.extend(top.map(Step::Raise));
        if self.host.is_shown {
            let (duration, start) = (self.tokens.replace, self.host.now);
            self.dock.replacing = Some(Tween { duration, start, from: 0., to: 1., curve: REPLACING });
            self.push(Step::Run);
        } else {
            self.finish_replacement();
        }
    }

    pub(super) fn step_replacement(&mut self, now: f64) {
        let Some((progress, ends)) = self.dock.replacing.as_ref().map(|tween| tween.value(now)) else {
            return;
        };
        self.dock.progress = progress;
        if ends {
            self.finish_replacement();
        } else {
            self.push(Step::Shift);
        }
    }

    fn finish_replacement(&mut self) {
        self.dock.replacing = None;
        if let Some(outgoing) = self.dock.outgoing {
            self.remove_docked(outgoing);
        }
        self.push(Step::Shift);
        if self.dock.queued.is_some() {
            self.push(Step::Resume);
        }
    }

    pub fn shift(&self, pane: u64, width: f64) -> f64 {
        let dock = &self.dock;
        let width = if self.host.right_to_left { -width } else { width };
        let parallax = -self.tokens.parallax;
        match dock.outgoing {
            None => 0.,
            Some(outgoing) if outgoing == pane => (if dock.is_pop { 1. } else { parallax }) * dock.progress * width,
            Some(_) => (if dock.is_pop { parallax } else { 1. }) * (1. - dock.progress) * width,
        }
    }

    pub fn draw(&mut self) -> Option<Drawing> {
        if !self.handle.is_down() {
            self.handle.drawn = self.columns.handle;
        }
        let handle = self.handle.drawn;
        let next = Drawing {
            panes: self.panes.iter().filter(|pane| pane.insets.is_some()).map(|pane| pane.id).collect(),
            handle: (self.mode.has_handle() && handle.width() > 0. && handle.height() > 0.).then_some(handle),
            backdrop: self.dock.backdrop.map(|rect| {
                let reaches_end = rect.max_x() >= self.host.size.width;
                let x = if reaches_end { rect.min_x() } else { rect.max_x() - BACKDROP_COVER };
                (x, self.tokens.dim * self.dock.backdrop_opacity)
            }),
            docks: self.dock.slot.is_some(),
        };
        if self.drawing.as_ref() == Some(&next) {
            return None;
        }
        self.drawing = Some(next.clone());
        Some(next)
    }
}
