use crate::{LoomBridgeAnswer, find, keep};
use loom_glass::{
    Rect, Size,
    frame_grid::FrameGrid,
    lens::{LensState, SegmentedLens},
    segments::{SegmentSize, SegmentedLayout},
};
use std::sync::Mutex;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Pill {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    advance: f64,
    text_width: f64,
}

#[repr(C)]
pub(crate) struct Layout {
    width: f64,
    height: f64,
    selected: isize,
    size: u8,
    has_selection: bool,
}

impl Layout {
    fn model(&self, pills: &[Pill]) -> SegmentedLayout {
        SegmentedLayout {
            size: match self.size {
                0 => SegmentSize::ExtraLarge,
                1 => SegmentSize::Large,
                _ => SegmentSize::Regular,
            },
            text_widths: pills.iter().map(|p| p.text_width).collect(),
            advances: pills.iter().map(|p| p.advance).collect(),
            pill_frames: pills
                .iter()
                .map(|p| Rect::new(p.x, p.y, p.width, p.height))
                .collect(),
            control_size: Size::new(self.width, self.height),
        }
    }

    pub(crate) fn open(self, pills: &[Pill]) -> LoomBridgeAnswer {
        keep(
            |_| 0,
            || {
                Some(Mutex::new(SegmentedLens::new(
                    self.model(pills),
                    self.selected.max(0) as usize,
                )))
            },
        )
    }

    pub(crate) fn update(self, id: u64, pills: &[Pill]) {
        let selected = self.has_selection.then_some(self.selected.max(0) as usize);
        with(id, |lens| lens.set_layout(self.model(pills), selected));
    }
}

#[repr(C)]
pub(crate) struct Grid {
    origin: f64,
    period: f64,
    callback_window: f64,
    start_offset: f64,
    live: bool,
}

impl Grid {
    pub(crate) fn update(self, id: u64, known: &[f64], links: &[f64]) {
        let mut grid = FrameGrid::new(self.origin, self.period).with_samples(known, links, self.live);
        grid.callback_window = self.callback_window;
        grid.start_offset = self.start_offset;
        with(id, |lens| lens.set_frame_grid(Some(grid)));
    }
}

#[repr(C)]
pub(crate) struct Options {
    quantum: f64,
    settle: f64,
    size_settle: f64,
    lift_settle: f64,
    hover_frames: i64,
    has_size_settle: bool,
    counts_delivered: bool,
    stays_after_drop: bool,
    stretch: bool,
}

impl Options {
    pub(crate) fn update(self, id: u64) {
        with(id, |lens| {
            lens.clock_quantum = self.quantum;
            lens.settle_epsilon = self.settle;
            lens.size_settle_epsilon = self.has_size_settle.then_some(self.size_settle);
            lens.lift_settle_epsilon = self.lift_settle;
            lens.hover_frames = self.hover_frames;
            lens.counts_delivered_frames = self.counts_delivered;
            lens.pill_stays_after_flex_drop = self.stays_after_drop;
            lens.stretch_enabled = self.stretch;
        });
    }
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Status {
    selected: isize,
    released: isize,
    press_time: f64,
    pressing: bool,
}

pub(crate) fn status(id: u64) -> Status {
    with(id, |lens| Status {
        selected: lens.selected() as isize,
        released: lens.released_selection().map_or(-1, |i| i as isize),
        press_time: lens.press_transaction_time(),
        pressing: lens.pressing(),
    })
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct State {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    p: f64,
    stretch_x: f64,
    stretch_y: f64,
    scale: f64,
    glow_x: f64,
    glow_y: f64,
    glow_size: f64,
    glow_base: f64,
    glow_limit: f64,
    opacity: f64,
    big_opacity: f64,
    selected: isize,
    layers: isize,
    lifted: bool,
    animating: bool,
    grouped: bool,
    active: bool,
    white: bool,
}

impl From<LensState> for State {
    fn from(s: LensState) -> Self {
        Self {
            x: s.rect.x,
            y: s.rect.y,
            width: s.rect.width,
            height: s.rect.height,
            p: s.p,
            stretch_x: s.lens_scale.width,
            stretch_y: s.lens_scale.height,
            scale: s.platter.scale,
            glow_x: s.platter.glow_center.x,
            glow_y: s.platter.glow_center.y,
            glow_size: s.platter.glow_size,
            glow_base: s.platter.glow_base_size,
            glow_limit: s.platter.glow_limit,
            opacity: s.platter.glow_opacity,
            big_opacity: s.platter.big_glow_opacity,
            selected: s.selected as isize,
            layers: s.pill_layers as isize,
            lifted: s.lifted,
            animating: s.animating,
            grouped: s.clones_grouped,
            active: s.platter.active,
            white: s.platter.glow_is_white,
        }
    }
}

pub(crate) fn with<T: Default>(id: u64, work: impl FnOnce(&mut SegmentedLens) -> T) -> T {
    let Some(model) = find::<Mutex<SegmentedLens>>(id) else {
        return T::default();
    };
    let Ok(mut lens) = model.lock() else {
        return T::default();
    };
    let result = work(&mut lens);
    drop(lens.take_selection_changes());
    result
}

pub(crate) fn advance(id: u64, time: f64, resume: bool) -> isize {
    with(id, |lens| {
        if resume {
            lens.advance_pending(time);
        } else {
            lens.advance(time);
        }
        lens.take_selection_changes().pop()
    })
    .map_or(-1, |index| index as isize)
}
