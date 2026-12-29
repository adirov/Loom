use super::{Page, Surface};
use crate::{
    access::{self, AccessHost, key},
    controls::{
        Point,
        actions::Tap,
        batch::{CapturedInstances, Change, Input, TimedInput},
        hit::{HitWalk, stops_click},
        reorder::{self, Drag, Fate, Mode, Phase},
        text_drag::{LONGEST_SCROLL, SCROLL_INTERVAL},
    },
    display::{Affine, Ink, Shell},
    identity::InstanceId,
    layout::{
        page::{PageLayout, TextHost},
        style::flag,
        tree::{Kind, NIL, Tree, bit},
    },
    model::Frame,
    session::Event,
    values::{Error, Result},
};
use loom_motion::{Curve, slide_curve};
use std::panic::{AssertUnwindSafe, catch_unwind};

const HOLD: f64 = 0.35;

#[derive(Clone, Copy)]
struct Slide {
    from: Point,
    curve: Curve,
    start: f64,
}

impl Slide {
    fn new(from: Point, to: Point, curve: Curve, start: f64) -> Option<Self> {
        (from != to).then(|| Self { from: Point { x: from.x - to.x, y: from.y - to.y }, curve, start })
    }

    fn moves(&self, now: f64) -> bool {
        now - self.start < self.curve.duration
    }

    fn left(slide: Option<&Self>, now: f64) -> Point {
        slide.map_or(Point::default(), |slide| {
            let left = 1. - slide.curve.progress(now - slide.start);
            Point { x: slide.from.x * left, y: slide.from.y * left }
        })
    }
}

#[derive(Clone, Copy)]
struct Place {
    list: u32,
    row: u32,
    container: u32,
    slot: Frame,
}

impl Place {
    fn origin(&self) -> Point {
        Point { x: self.slot.x, y: self.slot.y }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ShownDrag {
    pub list: u32,
    pub row: u32,
    pub container: u32,
    pub slot: Frame,
    pub at: Point,
    pub gap: Point,
    pub corners: Point,
    pub has_plate: bool,
    pub moves: bool,
    now: f64,
}

#[derive(Clone, Copy)]
pub(crate) struct RowCanvas {
    pub origin: [f64; 2],
    pub ink: Ink,
    pub turn: Affine,
    pub viewport: Option<(u32, Shell, Affine)>,
    pub opacity: f64,
}

pub(crate) struct RowDrag {
    row: reorder::Row,
    mode: Mode,
    list: InstanceId,
    id: InstanceId,
    pressed: Affine,
    pointer: Option<Point>,
    origin: Point,
    due: Option<f64>,
    settling: Option<Slide>,
    gap: Option<Slide>,
    corners: Option<Slide>,
    slides: Vec<(InstanceId, Slide)>,
    shown: Option<ShownDrag>,
    pub canvas: Option<RowCanvas>,
}

impl RowDrag {
    fn is_lifted(&self) -> bool {
        self.row.drag.phase() != Phase::Waiting
    }

    fn curve(&self) -> Curve {
        if self.mode.hold { Curve::named("easeOut", 0.2, 0.) } else { Curve::named("default", 0.25, 0.) }
    }

    pub fn id(&self) -> InstanceId {
        self.id
    }

    pub fn shown(&self) -> Option<&ShownDrag> {
        self.shown.as_ref()
    }

    pub fn slide(&self, row: InstanceId, now: f64) -> Point {
        Slide::left(
            self.slides
                .binary_search_by_key(&row.0, |&(id, _)| id.0)
                .ok()
                .map(|at| &self.slides[at].1),
            now,
        )
    }

    pub fn moves(&self, now: f64) -> bool {
        let own = [&self.settling, &self.gap, &self.corners].into_iter().flatten();
        own.chain(self.slides.iter().map(|(_, slide)| slide)).any(|slide| slide.moves(now))
    }

    pub fn due(&self) -> Option<f64> {
        self.due
    }
}

impl PageLayout {
    pub fn lifted_offset(&self, e: u32) -> Option<Point> {
        let drag = self.row_drag.as_deref()?.shown()?;
        self.is_inside(e, drag.row).then(|| Point { x: drag.at.x - drag.slot.x, y: drag.at.y - drag.slot.y })
    }
}

impl ShownDrag {
    pub fn time(&self) -> f64 {
        self.now
    }
}

fn apply(map: Affine, p: Point) -> Point {
    Point { x: map.a * p.x + map.c * p.y + map.tx, y: map.b * p.x + map.d * p.y + map.ty }
}

fn joined(a: Option<Frame>, b: Frame) -> Option<Frame> {
    let Some(a) = a else { return Some(b) };
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let (right, bottom) = ((a.x + a.width).max(b.x + b.width), (a.y + a.height).max(b.y + b.height));
    Some(Frame { x, y, width: right - x, height: bottom - y })
}

fn views(tree: &Tree, row: u32, see: &mut impl FnMut(u32)) {
    for &child in tree.children(row) {
        if tree.style(child).has(flag::HIDDEN) {
            continue;
        }
        if tree.n(child).kind.transparent() { views(tree, child, see) } else { see(child) }
    }
}

fn slot(tree: &Tree, row: u32) -> Frame {
    let mut slot = None;
    let mut dividers = None;
    views(tree, row, &mut |view| {
        let node = tree.n(view);
        let rect = if node.kind == Kind::Divider { &mut dividers } else { &mut slot };
        *rect = joined(*rect, node.frame);
    });
    let slot = slot.or(dividers);
    slot.unwrap_or_default()
}

fn mirror(page: &PageLayout, row: u32, container: u32) -> Option<f64> {
    let mut first = None;
    views(&page.layout.tree, row, &mut |view| first = first.or(Some(view)));
    first.filter(|&view| page.layout.tree.n(view).has(bit::MIRRORED)).map(|_| page.layout.mirror_width(container))
}

fn slots(page: &PageLayout, list: u32, container: u32) -> Vec<Frame> {
    let tree = &page.layout.tree;
    let horizontal = reorder::horizontal(tree.n(container).kind);
    let mut end = 0.;
    let rows = tree.children(list).iter().map(|&row| {
        let mut slot = None;
        views(tree, row, &mut |view| {
            let node = tree.n(view);
            let mut frame = node.frame;
            if node.has(bit::MIRRORED) {
                frame.x = page.layout.mirror_width(container) - (frame.x + frame.width);
            }
            slot = joined(slot, frame);
        });
        let slot = slot.unwrap_or(match horizontal {
            true => Frame { x: end, ..Frame::default() },
            false => Frame { y: end, ..Frame::default() },
        });
        end = if horizontal { slot.x + slot.width } else { slot.y + slot.height };
        slot
    });
    rows.collect()
}

fn leaves_press(kind: Option<Kind>) -> bool {
    kind.is_some_and(|kind| {
        kind.is_input() || matches!(kind, Kind::Toggle | Kind::Slider | Kind::StepSlider | Kind::Segments | Kind::ColorPicker)
    })
}

fn earlier(index: usize, from: usize, to: usize) -> usize {
    if index == to {
        from
    } else if (from..to).contains(&index) {
        index + 1
    } else if to < index && index <= from {
        index - 1
    } else {
        index
    }
}

impl Page<'_> {
    pub fn row_hold(&self) -> Option<(f64, f64)> {
        let drag = self.layout.row_drag.as_deref()?;
        if drag.is_lifted() { return None; }
        Some((drag.due?, HOLD))
    }

    pub fn is_reordering(&self) -> bool {
        self.layout.row_drag.is_some()
    }

    pub fn drags_rows_of(&self, list: InstanceId) -> bool {
        self.layout.row_drag.as_ref().is_some_and(|drag| drag.list == list && drag.is_lifted())
    }

    pub fn lifted_row_hole(&self) -> Option<usize> {
        self.layout.row_drag.as_ref().filter(|drag| drag.is_lifted()).map(|drag| drag.row.drag.hole())
    }

    pub(super) fn takes_rows(&self, inputs: &[TimedInput<'_>]) -> bool {
        self.is_reordering()
            || inputs.iter().any(|input| matches!(input.event, Input::Press { .. } | Input::ClickPress { .. }))
                && self.session.properties().iter().any(|property| property.key == key::ON_MOVE)
    }

    pub(super) fn control_rows(
        &mut self,
        inputs: &[TimedInput<'_>],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        mut tap: impl FnMut(u32, Option<Point>, bool) -> Tap,
    ) -> Result<()> {
        let mut changes = Vec::new();
        for batch in inputs.split_inclusive(|input| !matches!(input.event, Input::HoldShift | Input::KeepPage | Input::RepeatsKey)) {
            let input = &batch[batch.len() - 1];
            match input.event {
                Input::Press { .. } | Input::ClickPress { .. } => self.safely(|page| page.finish_row(surface, host))?,
                Input::Hover { content_changed: false, .. } => self.safely(|page| page.cancel_row(surface, host))?,
                Input::Key("escape") if self.layout.row_drag.as_ref().is_some_and(|drag| drag.row.drag.phase() == Phase::Dragging) => {
                    self.safely(|page| page.cancel_row(surface, host))?;
                    changes.push(Change::Consumed);
                    continue;
                }
                _ => {}
            }
            self.control(batch, surface, host, &mut tap)?;
            let before = changes.len();
            changes.extend_from_slice(self.changes());
            let time = input.time;
            self.safely(|page| match input.event {
                Input::Press { point } | Input::ClickPress { point, .. } => {
                    if changes[before..].contains(&Change::Consumed) { Ok(()) } else { page.press_row(point, time) }
                }
                Input::MovePress { point, .. } => page.drag_row(point, time, surface, host, &mut changes),
                Input::Release { cancelled: false, .. } => page.drop_row(time, surface, host),
                Input::Release { .. } | Input::CancelPress => page.cancel_row(surface, host),
                _ => Ok(()),
            })?;
        }
        if let Some(state) = &mut self.interaction {
            state.controls.report(changes);
        }
        Ok(())
    }

    fn safely(&mut self, act: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        let result = catch_unwind(AssertUnwindSafe(|| act(self))).unwrap_or(Err(Error::PageFault));
        self.settle(&result);
        result
    }

    fn changes(&self) -> &[Change] {
        self.interaction.as_ref().map_or(&[], |state| state.controls.changes())
    }

    fn captured(&mut self) -> Result<CapturedInstances> {
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        Ok(state.controls.capture(&mut self.session))
    }

    fn show_rows(
        &mut self,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        captured: CapturedInstances,
    ) -> Result<()> {
        self.layout.redraw();
        self.present_with_field(surface, host, false, None, Some(captured))
    }

    fn content_map(&mut self, element: u32) -> Result<Option<Affine>> {
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        state.view.sync_drawn(&self.session, &mut self.layout, self.display.drawing())?;
        let scene = state.view.scene().ok_or(Error::PageFault)?;
        let instance = self.layout.instance_of(element);
        let offset = self.layout.layout.tree.offset(element);
        let mut walk = HitWalk::default();
        let mut at = |x, y| walk.point_inside(&scene.tree, scene.root, instance, Point { x, y });
        let (Some(o), Some(x), Some(y)) = (at(0., 0.), at(1., 0.), at(0., 1.)) else { return Ok(None) };
        let plain = |v: f64| if (v - v.round()).abs() < 1e-9 { v.round() } else { v };
        Ok(Some(Affine {
            a: plain(x.x - o.x),
            b: plain(x.y - o.y),
            c: plain(y.x - o.x),
            d: plain(y.y - o.y),
            tx: o.x + offset.x,
            ty: o.y + offset.y,
        }))
    }

    fn place(&self, drag: &RowDrag) -> Option<Place> {
        let (list, row) = (self.layout.live(drag.list)?, self.layout.live(drag.id)?);
        let tree = &self.layout.layout.tree;
        (tree.n(row).parent == list).then_some(())?;
        Some(Place { list, row, container: tree.host(row)?, slot: slot(tree, row) })
    }

    fn is_current(&self, drag: &RowDrag) -> bool {
        let row = self.layout.live(drag.id).map(|row| self.layout.instance_of(row) as usize);
        let index = row.and_then(|row| self.session.instances().get(row)?.row_index);
        self.place(drag).is_some()
            && drag.row.current(index.map(|index| index as usize), self.session.display_order(drag.list))
    }

    fn row_scroll(&self, drag: &RowDrag, container: u32) -> Option<u32> {
        let tree = &self.layout.layout.tree;
        let kind = if drag.mode.horizontal { Kind::HScroll } else { Kind::Scroll };
        let mut at = container;
        while at != NIL && tree.n(at).kind != kind {
            at = tree.n(at).parent;
        }
        (at != NIL).then_some(at)
    }

    fn press_row(&mut self, point: Point, time: f64) -> Result<()> {
        self.sync_controls()?;
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        if state.controls.holds_link() {
            return Ok(());
        }
        let scene = state.view.scene().ok_or(Error::PageFault)?;
        let mut walk = HitWalk::default();
        if scene.bar_at(&mut walk, point).is_some() {
            return Ok(());
        }
        let instances = self.session.instances();
        let kind = |at: u32| Kind::from_code(instances[at as usize].kind);
        let control = walk.first(&scene.tree, scene.root, point, |hit| {
            leaves_press(kind(hit.instance)) || scene.targets[hit.instance as usize].control.interactive()
        });
        if let Some(control) = control
            && leaves_press(kind(control.instance))
            && !access::waits(&self.session, control.instance)?
        {
            return Ok(());
        }
        let hit = walk.first(&scene.tree, scene.root, point, |hit| {
            !matches!(access::list_and_row(&self.session, hit.instance), Ok(None))
                || scene.targets[hit.instance as usize].control.interactive()
                || stops_click(&scene.tree, scene.targets, hit.instance)
        });
        let Some(hit) = hit else { return Ok(()) };
        if access::waits(&self.session, hit.instance)? {
            return Ok(());
        }
        let Some(found) = access::moving(&self.session, &self.layout, hit.instance, usize::MAX)? else { return Ok(()) };
        let (list, id) = (instances[found.list as usize].identity, instances[found.row as usize].identity);
        let (Some(row), Some(loops)) = (self.layout.element(found.row as usize), self.layout.element(found.list as usize)) else {
            return Ok(());
        };
        let tree = &self.layout.layout.tree;
        let Some(container) = tree.host(row) else { return Ok(()) };
        let mut count = 0;
        views(tree, row, &mut |_| count += 1);
        if count == 0 {
            return Ok(());
        }
        let is_grid = tree.n(container).kind == Kind::Grid;
        let lazy = tree.is_lazy(loops);
        let mode = Mode {
            horizontal: reorder::horizontal(tree.n(container).kind),
            hold: access::holds(&self.session, found.list, key::HOLD)?,
            grid: if lazy { tree.rows(loops).has_cells() } else { is_grid && count == 1 },
            lazy,
        };
        let slot = slot(tree, row);
        let Some(pressed) = self.content_map(container)? else { return Ok(()) };
        let Some(drag) = Drag::new(found.from as usize, found.range, apply(pressed, point), slot, mode) else {
            return Ok(());
        };
        self.layout.row_drag = Some(Box::new(RowDrag {
            row: reorder::Row::new(drag),
            mode,
            list,
            id,
            pressed,
            pointer: None,
            origin: Point { x: slot.x, y: slot.y },
            due: mode.hold.then_some(time + HOLD),
            settling: None,
            gap: None,
            corners: None,
            slides: Vec::new(),
            shown: None,
            canvas: None,
        }));
        Ok(())
    }

    fn lift(&mut self, drag: &mut RowDrag) -> bool {
        let Some(place) = self.place(drag) else { return false };
        let index = self.session.instances()[self.layout.instance_of(place.row) as usize].row_index;
        let slots = if drag.mode.lazy { Vec::new() } else { slots(&self.layout, place.list, place.container) };
        drag.origin = place.origin();
        let order = self.session.display_order(drag.list);
        drag.row.lift(index.map(|index| index as usize), order, drag.origin, &slots)
    }

    fn let_press_go(
        &mut self,
        time: f64,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<()> {
        let inputs = [Input::CancelPress, Input::PressHandlerEnd { point: None }].map(|event| TimedInput { time, event });
        self.control(&inputs, surface, host, |_, _, _| Tap::default())?;
        self.interaction.as_mut().ok_or(Error::PageFault)?.controls.forget_drag();
        Ok(())
    }

    fn target(&mut self, drag: &RowDrag, place: &Place) -> Result<Point> {
        let Some(pointer) = drag.pointer else { return Ok(place.origin()) };
        let Some(map) = self.content_map(place.container)? else { return Ok(place.origin()) };
        let edge = match self.row_scroll(drag, place.container) {
            Some(scroll) if scroll == place.container => Some(Point::default()),
            Some(scroll) => self.content_map(scroll)?.and_then(Affine::inverse).map(|back| apply(map, apply(back, Point::default()))),
            None => None,
        };
        let start = if drag.mode.horizontal {
            edge.map(|edge| edge.x)
        } else {
            Some(edge.unwrap_or_else(|| apply(map, Point::default())).y)
        };
        Ok(drag.row.drag.position(apply(map, pointer), drag.origin, start))
    }

    fn position(&mut self, drag: &RowDrag, place: &Place, now: f64) -> Result<Point> {
        let base = if drag.row.drag.phase() == Phase::Dragging { self.target(drag, place)? } else { place.origin() };
        let left = Slide::left(drag.settling.as_ref(), now);
        Ok(Point { x: base.x + left.x, y: base.y + left.y })
    }

    fn drag_row(
        &mut self,
        point: Point,
        time: f64,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        changes: &mut Vec<Change>,
    ) -> Result<()> {
        if self.interaction.as_ref().is_some_and(|state| state.controls.drags()) {
            return Ok(());
        }
        let Some(drag) = &mut self.layout.row_drag else { return Ok(()) };
        if !drag.is_lifted() {
            let pressed = apply(drag.pressed, point);
            if !drag.row.drag.starts_lift(pressed) || !self.raise_row(time, surface, host)? {
                return Ok(());
            }
            changes.extend_from_slice(self.changes());
        }
        self.carry_row(point, false, time, surface, host)
    }

    fn carry_row(
        &mut self,
        point: Point,
        is_resting: bool,
        time: f64,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<()> {
        let Some(mut drag) = self.layout.row_drag.take_if(|drag| drag.row.drag.phase() == Phase::Dragging) else {
            return Ok(());
        };
        let captured = self.captured()?;
        if !self.is_current(&drag) {
            self.session.release_order();
            return self.show_rows(surface, host, captured);
        }
        let scrolls = self.scroll_near_edge(&drag, point, is_resting, time)?;
        drag.due = scrolls.then_some(time + SCROLL_INTERVAL);
        if let Some(place) = self.place(&drag) {
            let start = self.position(&drag, &place, time)?;
            drag.pointer = Some(point);
            let end = self.target(&drag, &place)?;
            if start != end && drag.row.drag.springs() {
                drag.settling = Slide::new(start, end, slide_curve(0.2), time);
            }
            if let Some(index) = self.hole(&drag, &place, point)? {
                self.move_hole(&mut drag, &place, index, time, surface, host)?;
            }
        }
        self.layout.row_drag = Some(drag);
        self.show_rows(surface, host, captured)
    }

    fn raise_row(&mut self, time: f64, surface: Surface, host: &mut (impl TextHost + AccessHost)) -> Result<bool> {
        let Some(mut drag) = self.layout.row_drag.take() else { return Ok(false) };
        if !self.lift(&mut drag) {
            return Ok(false);
        }
        drag.due = None;
        self.layout.row_drag = Some(drag);
        self.let_press_go(time, surface, host)?;
        Ok(true)
    }

    fn scroll_near_edge(&mut self, drag: &RowDrag, point: Point, is_resting: bool, time: f64) -> Result<bool> {
        let container = self.place(drag).map(|place| place.container);
        let Some(scroll) = container.and_then(|container| self.row_scroll(drag, container)) else { return Ok(false) };
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        state.view.sync_drawn(&self.session, &mut self.layout, self.display.drawing())?;
        let Some(frame) = state.view.drawn_frame(self.layout.instance_of(scroll)) else { return Ok(false) };
        let past = drag.row.drag.autoscroll(point, frame);
        let past = if is_resting { past.clamp(-LONGEST_SCROLL, LONGEST_SCROLL) } else { past };
        let scrolls = past != 0. && self.layout.scroll_by(scroll, past);
        if scrolls {
            let id = self.layout.identity(scroll);
            self.layout.cancel_scroll(scroll);
            self.slides.stop(id);
            if !drag.mode.horizontal {
                state.controls.bars.scrolled = Some((id, time));
            }
        }
        Ok(scrolls)
    }

    fn hole(&mut self, drag: &RowDrag, place: &Place, point: Point) -> Result<Option<usize>> {
        let Some(map) = self.content_map(place.container)? else { return Ok(None) };
        let tree = &self.layout.layout.tree;
        let padding = tree.style(place.container).padding;
        let padding = Point { x: padding.leading, y: padding.top };
        let mirror = mirror(&self.layout, place.row, place.container);
        let hole = drag.row.drag.hole();
        let found = drag.mode.target(apply(map, point), mirror, padding, &drag.row.slots, hole, |point| {
            let rows = tree.rows(place.list);
            if drag.mode.grid {
                rows.cell_at(crate::layout::tree::Point { x: point.x, y: point.y })
            } else {
                rows.index_at(if drag.mode.horizontal { point.x } else { point.y })
            }
        });
        let Some(found) = found else { return Ok(None) };
        let mut failure = None;
        let index = drag.row.drag.destination(found as isize, |index| {
            self.is_movable_at(drag.list, index).unwrap_or_else(|error| {
                failure = Some(error);
                false
            })
        });
        match failure {
            Some(error) => Err(error),
            None => Ok((index != hole && index < self.row_count(place.list)).then_some(index)),
        }
    }

    fn is_movable_at(&mut self, list: InstanceId, index: usize) -> Result<bool> {
        self.layout.build_row_at(&mut self.session, list, index as u32)?;
        let Some(list) = self.layout.live(list) else { return Ok(false) };
        let row = self.layout.layout.tree.rows(list).elements.get(index).copied();
        row.filter(|&row| row != NIL).map_or(Ok(false), |row| access::is_movable(&self.session, &self.layout, row))
    }

    fn row_count(&self, list: u32) -> usize {
        let tree = &self.layout.layout.tree;
        if tree.is_lazy(list) { tree.rows(list).elements.len() } else { tree.children(list).len() }
    }

    fn built_rows(&self, list: u32) -> Vec<(usize, u32)> {
        let tree = &self.layout.layout.tree;
        let rows = if tree.is_lazy(list) { &tree.rows(list).elements } else { tree.children(list) };
        rows.iter().copied().enumerate().filter(|&(_, row)| row != NIL).collect()
    }

    fn shift(
        &mut self,
        drag: &mut RowDrag,
        place: &Place,
        to: usize,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<()> {
        let mut scrolls = Vec::new();
        let mut at = place.container;
        while at != NIL {
            let tree = &self.layout.layout.tree;
            if matches!(tree.n(at).kind, Kind::Scroll | Kind::HScroll) {
                scrolls.push((self.layout.identity(at), tree.offset(at), tree.sticks_to_bottom(at)));
            }
            at = tree.n(at).parent;
        }
        let instance = self.layout.instance_of(place.list);
        self.session.step(&[Event::Reorder { instance, from: drag.row.drag.hole() as u32, to: to as u32 }])?;
        self.session.show(&mut self.layout, host, surface.viewport)?;
        for (scroll, offset, sticks) in scrolls {
            if let Some(scroll) = self.layout.live(scroll) {
                let state = self.layout.layout.tree.own_scroll(scroll);
                (state.offset, state.sticks_to_bottom) = (offset, sticks);
            }
        }
        drag.row.moved_to(to, self.session.display_order(drag.list));
        if let Some(list) = self.layout.live(drag.list)
            && let Some((_, row)) = self.built_rows(list).into_iter().find(|&(index, _)| index == to)
        {
            drag.id = self.layout.identity(row);
        }
        Ok(())
    }

    fn move_hole(
        &mut self,
        drag: &mut RowDrag,
        place: &Place,
        to: usize,
        now: f64,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<()> {
        let from = drag.row.drag.hole();
        let origin = |page: &PageLayout, row| {
            let slot = slot(&page.layout.tree, row);
            Point { x: slot.x, y: slot.y }
        };
        let moved = |at: Point, by: Point| Point { x: at.x + by.x, y: at.y + by.y };
        let before: Vec<_> = self.built_rows(place.list).into_iter().filter(|&(_, row)| row != place.row).map(|(index, row)| {
            (index, moved(origin(&self.layout, row), drag.slide(self.layout.identity(row), now)))
        }).collect();
        let (gap, corners) = (Slide::left(drag.gap.as_ref(), now), Slide::left(drag.corners.as_ref(), now));
        self.shift(drag, place, to, surface, host)?;
        drag.slides.clear();
        let Some(new) = self.place(drag) else { return Ok(()) };
        let curve = drag.curve();
        for (index, row) in self.built_rows(new.list) {
            let old = earlier(index, from, to);
            if let Ok(at) = before.binary_search_by_key(&old, |&(index, _)| index)
                && let Some(slide) = Slide::new(before[at].1, origin(&self.layout, row), curve, now)
            {
                drag.slides.push((self.layout.identity(row), slide));
            }
        }
        drag.slides.sort_unstable_by_key(|&(id, _)| id.0);
        drag.gap = Slide::new(moved(place.origin(), gap), new.origin(), curve, now);
        drag.corners = Slide::new(moved(new.origin(), corners), place.origin(), Curve::named("easeOut", 0.18, 0.), now);
        Ok(())
    }

    fn drop_row(&mut self, time: f64, surface: Surface, host: &mut (impl TextHost + AccessHost)) -> Result<()> {
        let Some(mut drag) = self.layout.row_drag.take_if(|drag| drag.row.drag.phase() == Phase::Dragging) else {
            return self.cancel_row(surface, host);
        };
        let captured = self.captured()?;
        if let Some(place) = self.place(&drag) {
            let at = self.position(&drag, &place, time)?;
            drag.row.drag.land();
            let curve = drag.curve();
            drag.settling = Slide::new(at, place.origin(), curve, time);
            if drag.settling.is_some() {
                drag.due = Some(time + curve.duration);
                self.layout.row_drag = Some(drag);
                return self.show_rows(surface, host, captured);
            }
        }
        self.land_row(*drag, surface, host, captured)
    }

    fn land_row(
        &mut self,
        drag: RowDrag,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        captured: CapturedInstances,
    ) -> Result<()> {
        let (list, is_current) = (self.layout.live(drag.list), self.is_current(&drag));
        self.session.release_order();
        if let Some((from, to)) = drag.row.finish(true, is_current)
            && let Some(list) = list
        {
            let instance = self.layout.instance_of(list);
            self.session.step(&[Event::Moved { instance, from: from as u32, to: to as u32 }])?;
        }
        self.show_rows(surface, host, captured)
    }

    fn cancel_row(&mut self, surface: Surface, host: &mut (impl TextHost + AccessHost)) -> Result<()> {
        let Some(mut drag) = self.layout.row_drag.take_if(|drag| drag.row.drag.phase() != Phase::Landing) else {
            return Ok(());
        };
        if !drag.is_lifted() {
            return Ok(());
        }
        let captured = self.captured()?;
        if drag.row.drag.moved()
            && self.is_current(&drag)
            && let Some(place) = self.place(&drag)
        {
            let (from, hole) = (drag.row.drag.from(), drag.row.drag.hole());
            let identity = self.layout.identity(place.list);
            self.shift(&mut drag, &place, from, surface, host)?;
            self.cancelled_row_move = Some((identity, hole as u32, from as u32));
        }
        self.session.release_order();
        self.show_rows(surface, host, captured)
    }

    fn finish_row(&mut self, surface: Surface, host: &mut (impl TextHost + AccessHost)) -> Result<()> {
        match self.layout.row_drag.take_if(|drag| drag.row.drag.phase() == Phase::Landing) {
            None => self.cancel_row(surface, host),
            Some(drag) => {
                let captured = self.captured()?;
                self.land_row(*drag, surface, host, captured)
            }
        }
    }

    pub(super) fn time_row(&mut self, surface: Surface, host: &mut (impl TextHost + AccessHost)) -> Result<()> {
        if self.layout.row_drag.is_none() {
            return Ok(());
        }
        self.safely(|page| {
            page.follow_row(surface, host)?;
            page.check_row(surface, host)
        })
    }

    fn follow_row(&mut self, surface: Surface, host: &mut (impl TextHost + AccessHost)) -> Result<()> {
        let Some(drag) = self.layout.row_drag.as_mut() else { return Ok(()) };
        let Some(due) = drag.due.take_if(|due| surface.now >= *due) else { return Ok(()) };
        match drag.row.drag.phase() {
            Phase::Waiting => {}
            Phase::Landing => return self.finish_row(surface, host),
            Phase::Dragging => {
                let Some(point) = drag.pointer else { return Ok(()) };
                return self.carry_row(point, true, surface.now, surface, host);
            }
        }
        if !drag.row.drag.finish_hold() {
            self.layout.row_drag = None;
            return Ok(());
        }
        if self.raise_row(due, surface, host)? {
            let captured = self.captured()?;
            self.show_rows(surface, host, captured)?;
        }
        Ok(())
    }

    fn check_row(&mut self, surface: Surface, host: &mut (impl TextHost + AccessHost)) -> Result<()> {
        let Some(drag) = self.layout.row_drag.as_deref() else { return Ok(()) };
        let row = self.layout.live(drag.id).map(|row| self.layout.instance_of(row));
        let is_busy = row.map_or(Ok(false), |row| access::waits(&self.session, row))?;
        match drag.row.drag.fate(is_busy, self.is_current(drag)) {
            Fate::Continue => Ok(()),
            Fate::Revert => self.cancel_row(surface, host),
            Fate::End => {
                self.layout.row_drag = None;
                self.session.release_order();
                let captured = self.captured()?;
                self.show_rows(surface, host, captured)
            }
        }
    }

    pub(super) fn place_row(&mut self, now: f64) -> Result<()> {
        let Some(mut drag) = self.layout.row_drag.take() else { return Ok(()) };
        (drag.shown, drag.canvas) = (None, None);
        if drag.is_lifted()
            && let Some(place) = self.place(&drag)
        {
            drag.shown = Some(ShownDrag {
                list: place.list,
                row: place.row,
                container: place.container,
                slot: place.slot,
                at: self.position(&drag, &place, now)?,
                gap: Slide::left(drag.gap.as_ref(), now),
                corners: Slide::left(drag.corners.as_ref(), now),
                has_plate: !drag.mode.hold && !drag.mode.horizontal,
                moves: drag.moves(now),
                now,
            });
        }
        self.layout.row_drag = Some(drag);
        Ok(())
    }
}
