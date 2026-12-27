use crate::scroll::ControlRect;
use loom_motion::pages::{PageMetrics, StageGeometry, SwipePhase, SwipeTracker};
use loom_runtime::controls::{
    Point,
    reorder::{Drag, Mode},
};

#[repr(C)]
pub struct Stage {
    width: f64,
    exit_x: f64,
    leading: f64,
    trailing: f64,
    depth: f64,
}
impl From<Stage> for StageGeometry {
    fn from(s: Stage) -> Self {
        Self {
            width: s.width,
            exit_x: s.exit_x,
            leading: s.leading,
            trailing: s.trailing,
            depth: s.depth,
        }
    }
}
#[repr(C)]
pub struct Route {
    keep: f64,
    inset: f64,
    full: bool,
}
impl From<Route> for PageMetrics {
    fn from(r: Route) -> Self {
        Self {
            keep_left: r.keep,
            inset_left: r.inset,
            full_slide: r.full,
            ..Self::default()
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Positions {
    start: f64,
    end: f64,
    origin: f64,
    target: f64,
}

pub fn transition(
    stage: Stage,
    push: bool,
    incoming: Route,
    outgoing: Route,
    from: f64,
    interactive: f64,
    shift: f64,
) -> Positions {
    let p = StageGeometry::from(stage).transition(
        push,
        incoming.into(),
        outgoing.into(),
        from,
        optional(interactive),
        optional(shift),
    );
    Positions {
        start: p.incoming_from,
        end: p.incoming_to,
        origin: p.outgoing_from,
        target: p.outgoing_to,
    }
}

fn optional(n: f64) -> Option<f64> {
    (!n.is_nan()).then_some(n)
}
fn stage(width: f64, depth: f64) -> StageGeometry {
    StageGeometry {
        depth,
        ..StageGeometry::new(width)
    }
}
pub fn retreat(width: f64, depth: f64, full: bool, shift: f64) -> f64 {
    stage(width, depth).retreat(full, optional(shift))
}
#[repr(C)]
#[derive(Default)]
pub struct PositionsAtSwipe {
    active: f64,
    previous: f64,
    opacity: f32,
}

pub fn swipe(
    width: f64,
    depth: f64,
    delta: f64,
    active: f64,
    previous: f64,
    full: bool,
) -> PositionsAtSwipe {
    let frame = stage(width, depth).swipe(delta, active, previous, full);
    PositionsAtSwipe {
        active: frame.active_x,
        previous: frame.previous_x,
        opacity: frame.active_opacity,
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Sample {
    distance: f64,
    velocity: f64,
    time: f64,
    back: bool,
    moved: bool,
}
impl Sample {
    pub fn tracker(self) -> SwipeTracker {
        let mut tracker = SwipeTracker::new(if self.back { 1. } else { -1. }, self.time);
        if self.moved {
            tracker.phase = SwipePhase::Changed;
        }
        tracker.velocity = self.velocity;
        tracker.distance = self.distance;
        tracker
    }

    pub fn track(self, delta: f64, time: f64) -> Self {
        let mut t = self.tracker();
        t.track(delta, time);
        Self {
            distance: t.distance,
            velocity: t.velocity,
            time,
            back: self.back,
            moved: t.moved(),
        }
    }
}

pub fn center(
    viewport: f64,
    top: f64,
    bottom: f64,
    content: f64,
    scale: f64,
    row: f64,
    row_height: f64,
) -> f64 {
    let height = (viewport - bottom).max(0.);
    let document = content - top - bottom;
    if document < height {
        return f64::NAN;
    }
    let start = row - top;
    let y = if row_height > height {
        start
    } else if start + row_height > height / 2. {
        start - ((height - row_height) / 2. * scale).floor() / scale
    } else {
        0.
    };
    let y = y
        .max(-top)
        .min(document - height)
        .round()
        .min(document - viewport + bottom);
    loom_motion::clamped(y + top, (content - viewport).max(0.))
}

#[repr(C)]
pub struct DragInput {
    top: f64,
    bottom: f64,
    x: f64,
    y: f64,
    horizontal: bool,
    hold: bool,
    grid: bool,
}
impl DragInput {
    fn drag(self) -> Option<Drag> {
        let mode = Mode {
            horizontal: self.horizontal,
            hold: self.hold,
            grid: self.grid,
            lazy: false,
        };
        let size = self.bottom - self.top;
        Drag::new(
            0,
            0..=0,
            Point {
                x: self.x,
                y: self.y,
            },
            loom_runtime::model::Frame {
                x: self.top,
                y: self.top,
                width: size,
                height: size,
            },
            mode,
        )
    }
    pub fn lift(self, x: f64, y: f64) -> bool {
        self.drag()
            .is_some_and(|mut drag| drag.starts_lift(Point { x, y }))
    }
    pub fn finish(self, x: f64, y: f64) -> bool {
        self.drag().is_some_and(|mut drag| {
            drag.starts_lift(Point { x, y });
            drag.finish_hold()
        })
    }
    pub fn position(
        self,
        x: f64,
        y: f64,
        ox: f64,
        oy: f64,
        cx: f64,
        cy: f64,
        start: f64,
    ) -> ControlRect {
        let mut drag = self.drag().unwrap();
        drag.lift(Point { x: ox, y: oy });
        let p = drag.position(Point { x, y }, Point { x: cx, y: cy }, optional(start));
        ControlRect {
            x: p.x,
            y: p.y,
            ..Default::default()
        }
    }
    pub fn scroll(self, x: f64, y: f64, frame: ControlRect) -> f64 {
        self.drag()
            .map_or(0., |drag| drag.autoscroll(Point { x, y }, frame.into()))
    }
}

impl DragInput {
    pub fn springs(self, followed: bool) -> bool {
        !followed && self.drag().is_some_and(|mut d| d.springs())
    }
}

pub fn reorder_offset(index: isize, delta: isize, low: isize, high: isize) -> isize {
    let (Ok(i), Ok(lo), Ok(hi)) = (
        usize::try_from(index),
        usize::try_from(low),
        usize::try_from(high),
    ) else {
        return -1;
    };
    loom_runtime::controls::reorder::offset(i, delta, &(lo..=hi)).map_or(-1, |i| i as isize)
}
