use super::{panes, window, wm};
use gpui::{
    AnyWindowHandle, App, Bounds, DisplayId, Pixels, Point, Size, TitlebarOptions, Window, WindowBounds, WindowKind,
    point,
    popup::{PopupAnchor, PopupConstraintAdjustment, PopupGravity, PopupOptions},
    px, size,
};
use safer_ffi::prelude::*;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

const PATIENCE: Duration = Duration::from_secs(1);
const GRIP: f32 = 80.;
const LEAST: f32 = 100.;
const MOST: f32 = 8192.;

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomWindowPlace {
    pub state: u32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Default)]
struct Start {
    place: Option<LoomWindowPlace>,
    in_content: bool,
    buttons: Option<Point<Pixels>>,
}

#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub id: DisplayId,
    pub frame: Bounds<Pixels>,
    pub work: Bounds<Pixels>,
    pub offset: Point<Pixels>,
}

#[derive(Clone, Copy)]
struct Area {
    work: Bounds<Pixels>,
    is_lent: bool,
    scaled_minimum: Option<Size<Pixels>>,
}

#[derive(Default)]
pub struct Kept {
    display: Option<DisplayId>,
    last: Option<LoomWindowPlace>,
    corner: Option<Point<Pixels>>,
    turning: Option<(bool, Instant)>,
}

thread_local! {
    pub static SCREENS: RefCell<Vec<Screen>> = const { RefCell::new(Vec::new()) };
    static DISPLAY: Cell<Option<DisplayId>> = const { Cell::new(None) };
    static CHANGED: Cell<Option<extern "C" fn(LoomWindowPlace)>> = const { Cell::new(None) };
    static MOVED: Cell<Option<extern "C" fn(f32, f32)>> = const { Cell::new(None) };
    static WORK_AREA: Cell<Option<extern "C" fn(u32, LoomWindowPlace)>> = const { Cell::new(None) };
    static STARTS: RefCell<HashMap<u32, Start>> = RefCell::default();
    static FLOATS: RefCell<HashSet<u32>> = RefCell::default();
    #[cfg(target_os = "windows")]
    static CORNERED: RefCell<HashSet<u32>> = RefCell::default();
    static MOVES: RefCell<HashMap<u32, LoomWindowPlace>> = RefCell::default();
    static SCALES: RefCell<HashMap<u32, f32>> = RefCell::default();
    static AREAS: RefCell<HashMap<u32, Area>> = RefCell::default();
    static LAST: Cell<Option<LoomWindowPlace>> = const { Cell::new(None) };
    static CORNER: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
    static TURNING: Cell<Option<(bool, Instant)>> = const { Cell::new(None) };
}

pub fn swap(kept: &mut Kept) {
    kept.display = DISPLAY.replace(kept.display);
    kept.last = LAST.replace(kept.last);
    kept.corner = CORNER.replace(kept.corner);
    kept.turning = TURNING.replace(kept.turning);
}

impl LoomWindowPlace {
    fn of(bounds: WindowBounds) -> Self {
        let state = match bounds {
            WindowBounds::Windowed(_) => 0,
            WindowBounds::Maximized(_) => 1,
            WindowBounds::Fullscreen(_) => 2,
        };
        let Bounds { origin, size } = bounds.get_bounds();
        Self { state, x: origin.x.into(), y: origin.y.into(), width: size.width.into(), height: size.height.into() }
    }

    fn at(self, frame: Bounds<Pixels>) -> WindowBounds {
        match self.state {
            1 => WindowBounds::Maximized(frame),
            2 => WindowBounds::Fullscreen(frame),
            _ => WindowBounds::Windowed(frame),
        }
    }

    pub fn bounds(self) -> Option<Bounds<Pixels>> {
        let numbers = [self.x, self.y, self.width, self.height];
        (numbers.into_iter().all(f32::is_finite) && self.width > 0. && self.height > 0.)
            .then(|| Bounds::new(point(px(self.x), px(self.y)), size(px(self.width), px(self.height))))
    }

    fn frame(self) -> Option<Bounds<Pixels>> {
        self.bounds().map(|bounds| Bounds::new(bounds.origin, bounds.size.min(&size(px(MOST), px(MOST)))))
    }
}

pub fn extent(width: f32, height: f32) -> Size<Pixels> {
    let side = |value: f32| {
        if value.is_finite() {
            value.clamp(LEAST, MOST)
        } else {
            LEAST
        }
    };
    size(px(side(width)), px(side(height)))
}

fn reachable(frame: Bounds<Pixels>, screens: &[Bounds<Pixels>]) -> bool {
    let grip = px(GRIP);
    screens.iter().any(|screen| {
        let shared = frame.intersect(screen);
        shared.size.width >= grip && shared.size.height >= grip && frame.origin.y >= screen.origin.y
    })
}

fn covered(frame: Bounds<Pixels>, screens: &[Bounds<Pixels>]) -> bool {
    let mut xs = std::iter::once(frame.left()).chain(screens.iter().map(|screen| screen.right()));
    let ys = std::iter::once(frame.top()).chain(screens.iter().map(|screen| screen.bottom()));
    xs.all(|x| ys.clone().all(|y| {
        let corner = point(x, y);
        !frame.contains(&corner) || screens.iter().any(|screen| screen.contains(&corner))
    }))
}

fn settled(frame: Bounds<Pixels>, screens: &[Bounds<Pixels>]) -> Bounds<Pixels> {
    let Some(main) = screens.first() else { return frame };
    let screen = most(frame, screens.iter().map(|screen| (screen, *screen))).unwrap_or(main);
    let size = frame.size.min(&screen.size);
    if !reachable(frame, screens) {
        return Bounds::centered_at(screen.center(), size);
    }
    if size == frame.size || covered(frame, screens) {
        return frame;
    }
    let limit = point(screen.right() - size.width, screen.bottom() - size.height);
    Bounds::new(frame.origin.clamp(&screen.origin, &limit), size)
}

fn most<T>(frame: Bounds<Pixels>, screens: impl Iterator<Item = (T, Bounds<Pixels>)>) -> Option<T> {
    let shared = screens.map(|(id, screen)| {
        let size = frame.intersect(&screen).size;
        (id, f32::from(size.width) * f32::from(size.height))
    });
    shared.filter(|(_, area)| *area > 0.).reduce(|most, next| if next.1 > most.1 { next } else { most }).map(|(id, _)| id)
}

fn located(frame: Bounds<Pixels>, screens: &[Screen]) -> (Bounds<Pixels>, Option<DisplayId>) {
    let screen = most(frame, screens.iter().map(|screen| (screen, screen.frame)));
    let offset = screen.map(|screen| screen.offset).unwrap_or_default();
    (Bounds::new(frame.origin + offset, frame.size), screen.map(|screen| screen.id))
}

pub fn destination(frame: Bounds<Pixels>) -> (Bounds<Pixels>, Option<DisplayId>) {
    SCREENS.with_borrow(|screens| located(frame, screens))
}

fn listed(cx: &App) -> Vec<Screen> {
    let screens = SCREENS.with_borrow(Vec::clone);
    if !screens.is_empty() {
        return screens;
    }
    cx.primary_display().into_iter().chain(cx.displays())
        .map(|screen| Screen { id: screen.id(), frame: screen.bounds(), work: screen.visible_bounds(), offset: Point::default() }).collect()
}

fn work_area(id: u32) -> Option<Bounds<Pixels>> {
    AREAS.with_borrow(|areas| areas.get(&id).map(|area| area.work))
}

fn asked_scale(id: u32) -> f32 {
    SCALES.with_borrow(|scales| scales.get(&id).copied()).unwrap_or(1.)
}

fn scaled(frame: Bounds<Pixels>, scale: f32, work: Option<Bounds<Pixels>>) -> Bounds<Pixels> {
    if scale == 1. {
        return frame;
    }
    let middle = work.map(|work| work.center()).unwrap_or_default();
    Bounds::new(middle + (frame.origin - middle) * scale, frame.size.map(|side| side * scale))
}

pub fn asked_extent(id: u32, width: f32, height: f32) -> Size<Pixels> {
    extent(width, height).map(|side| side * asked_scale(id))
}

fn offset(window: &Window, cx: &App) -> Point<Pixels> {
    SCREENS.with_borrow(|screens| {
        if screens.is_empty() {
            return Point::default();
        }
        let id = DISPLAY.get().or_else(|| window.display(cx).map(|display| display.id()));
        DISPLAY.set(id);
        screens.iter().find(|screen| Some(screen.id) == id).map(|screen| screen.offset).unwrap_or_default()
    })
}

pub fn title_bar(id: u32, title: String) -> TitlebarOptions {
    let buttons = STARTS.with_borrow(|starts| starts.get(&id).and_then(|start| start.buttons));
    TitlebarOptions { title: Some(title.into()), appears_transparent: buttons.is_some(), traffic_light_position: buttons }
}

fn anchored(frame: Bounds<Pixels>, parent: AnyWindowHandle, origin: Point<Pixels>, scale: f32) -> WindowKind {
    WindowKind::AnchoredPopup(PopupOptions {
        parent,
        anchor_rect: Bounds::new((frame.origin - origin) / scale, size(px(1.), px(1.))),
        anchor: PopupAnchor::TopLeft,
        gravity: PopupGravity::BottomRight,
        constraint_adjustment: PopupConstraintAdjustment::empty(),
        offset: point(px(0.), px(0.)),
        grab: false,
    })
}

#[cfg(target_os = "linux")]
fn is_wayland(window: &Window) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    HasWindowHandle::window_handle(window).is_ok_and(|handle| matches!(handle.as_raw(), RawWindowHandle::Wayland(_)))
}

#[cfg(not(target_os = "linux"))]
fn is_wayland(_: &Window) -> bool {
    false
}

pub fn floating(id: u32, cx: &mut App) -> Option<(WindowBounds, WindowKind)> {
    let start = STARTS.with_borrow_mut(|starts| if floats(id) || wm::is_bare(id) { starts.remove(&id) } else { None })?;
    let place = start.place.unwrap_or_default();
    let frame = LoomWindowPlace { width: place.width.max(1.), height: place.height.max(1.), ..place }.frame()?;
    if wm::is_bare(id) {
        return Some((place.at(frame), WindowKind::Normal));
    }
    let work = work_area(panes::front_id());
    if let Some(work) = work {
        AREAS.with_borrow_mut(|areas| areas.insert(id, Area { work, is_lent: true, scaled_minimum: None }));
    }
    let frame = scaled(frame, asked_scale(id), work);
    let parent = panes::front(cx, |window| (window.window_handle(), corner(window), window.content_scale(), is_wayland(window)));
    let kind = match parent {
        Some((parent, origin, scale, true)) => anchored(frame, parent, origin, scale),
        _ => WindowKind::PopUp,
    };
    Some((WindowBounds::Windowed(frame), kind))
}

pub fn floats(id: u32) -> bool {
    FLOATS.with_borrow(|floats| floats.contains(&id))
}

fn minimum(id: u32) -> Option<Size<Pixels>> {
    let least = wm::least(id)?;
    Some(extent(least.width.into(), least.height.into()))
}

pub fn opening(id: u32, extent: Size<Pixels>, near: Option<DisplayId>, cx: &App) -> (WindowBounds, Option<Size<Pixels>>, Option<DisplayId>) {
    let start = STARTS.with_borrow_mut(|starts| starts.remove(&id)).unwrap_or_default();
    let minimum = minimum(id);
    let least = minimum.unwrap_or_default();
    let place = start.place.unwrap_or_default();
    let Some(mut frame) = place.frame() else {
        return (place.at(Bounds::centered(near, extent.max(&least), cx)), minimum, near);
    };
    let screens = listed(cx);
    let works: Vec<_> = screens.iter().map(|screen| screen.work).collect();
    if start.in_content {
        #[cfg(target_os = "windows")]
        CORNERED.with_borrow_mut(|cornered| cornered.insert(id));
        let work = most(frame, works.iter().map(|work| (*work, *work))).or_else(|| work_area(panes::front_id()));
        if let Some(work) = work {
            tell(id, work);
        }
        frame = scaled(frame, asked_scale(id), work);
    }
    frame.size = frame.size.max(&least).max(&size(px(LEAST), px(LEAST)));
    let mut frame = settled(frame, &works);
    frame.size = frame.size.max(&least);
    let (frame, display) = located(frame, &screens);
    let display = display.filter(|_| cfg!(target_os = "windows"));
    (place.at(frame), minimum, display)
}

fn tell(id: u32, work: Bounds<Pixels>) {
    AREAS.with_borrow_mut(|areas| {
        let scaled_minimum = areas.get(&id).map_or_else(|| minimum(id), |area| area.scaled_minimum);
        areas.insert(id, Area { work, is_lent: false, scaled_minimum });
    });
    if let Some(told) = WORK_AREA.get() {
        told(id, LoomWindowPlace::of(WindowBounds::Windowed(work)));
    }
}

pub fn tell_work_area(id: u32, window: &Window, cx: &App) {
    if AREAS.with_borrow(|areas| areas.get(&id).is_some_and(|area| area.is_lent)) {
        return;
    }
    let Some(display) = window.display(cx) else { return };
    let listed = SCREENS.with_borrow(|screens| screens.iter().find(|screen| screen.id == display.id()).map(|screen| screen.work));
    let mut work = listed.unwrap_or_else(|| display.visible_bounds());
    if is_wayland(window) {
        work.origin = corner(window);
    }
    tell(id, work);
}

pub fn scale(id: u32, window: &mut Window, cx: &mut App) {
    let scale = asked_scale(id);
    fit(id, scale, window, cx);
    window.set_content_scale(scale, cx);
}

fn fit(id: u32, scale: f32, window: &mut Window, cx: &App) {
    let Some(area) = AREAS.with_borrow(|areas| areas.get(&id).copied()) else { return };
    let least = minimum(id);
    if area.is_lent || (scale == 1. && area.scaled_minimum == least) {
        return;
    }
    if (least.is_none() && area.scaled_minimum.is_none()) || wm::settles(id) || !window.is_resizable() {
        return;
    }
    let frame = window.bounds();
    let current = content(window);
    let border = frame.size - current;
    let decorations = window.window_decorations();
    let mut available = (area.work.size - border).max(&size(px(1.), px(1.)));
    if is_wayland(window) && matches!(decorations, gpui::Decorations::Server) {
        available = available.min(&current);
    }
    let least = least.map(|size| size.map(|side| (side * scale).ceil()).min(&available));
    if area.scaled_minimum == least || window.is_fullscreen() || window.is_maximized()
        || matches!(decorations, gpui::Decorations::Client { tiling } if tiling.is_tiled())
    {
        return;
    }
    AREAS.with_borrow_mut(|areas| {
        if let Some(area) = areas.get_mut(&id) {
            area.scaled_minimum = least;
        }
    });
    window.set_min_size(least);
    let Some(least) = least else { return };
    let grown = current.max(&least);
    if grown != current && !is_wayland(window) {
        let size = grown + border;
        let origin = area.work.origin + offset(window, cx);
        let room = (area.work.size - size).max(&Size::default());
        let limit = origin + point(room.width, room.height);
        let moved = frame.origin.clamp(&origin, &limit);
        if moved != frame.origin {
            window.set_bounds(Bounds::new(moved, size), None);
        }
    }
}

pub fn closed(id: u32) {
    AREAS.with_borrow_mut(|areas| areas.remove(&id));
    SCALES.with_borrow_mut(|scales| scales.remove(&id));
    STARTS.with_borrow_mut(|starts| starts.remove(&id));
    FLOATS.with_borrow_mut(|floats| floats.remove(&id));
    #[cfg(target_os = "windows")]
    CORNERED.with_borrow_mut(|cornered| cornered.remove(&id));
}

#[cfg(target_os = "linux")]
pub fn on_screen(frame: Bounds<Pixels>, cx: &App) -> Bounds<Pixels> {
    let screens: Vec<_> = cx.primary_display().into_iter().chain(cx.displays()).map(|display| display.visible_bounds()).collect();
    settled(frame, &screens)
}

fn decoration(frame: Size<Pixels>, content: Size<Pixels>) -> Point<Pixels> {
    let side = (frame.width - content.width) / 2.;
    point(side, frame.height - content.height - side)
}

fn content(window: &Window) -> Size<Pixels> {
    window.visual_viewport_bounds().size.map(|side| side * window.content_scale())
}

fn corner(window: &Window) -> Point<Pixels> {
    let frame = window.bounds();
    frame.origin + decoration(frame.size, content(window))
}

#[cfg(target_os = "windows")]
pub fn stand(id: u32, window: &mut Window) {
    if !CORNERED.with_borrow_mut(|cornered| cornered.remove(&id)) || window.is_maximized() || window.is_fullscreen() {
        return;
    }
    let frame = window.bounds();
    let shift = decoration(frame.size, content(window));
    if shift != Point::default() {
        window.set_bounds(Bounds::new(frame.origin - shift, frame.size), None);
    }
}

pub fn move_asked(cx: &mut App) {
    let moves = MOVES.take();
    if moves.is_empty() {
        return;
    }
    panes::each_open(cx, |id, window| {
        let Some(place) = moves.get(&id) else { return };
        let Some(frame) = place.frame() else { return };
        let mut frame = scaled(frame, window.content_scale(), work_area(id));
        let (whole, content) = (window.bounds().size, content(window));
        frame.origin = frame.origin - decoration(whole, content);
        frame.size = frame.size + whole - content;
        let (frame, display) = destination(frame);
        window.set_bounds(frame, display);
    });
}

pub fn moved(window: &mut Window, cx: &App) {
    DISPLAY.set(None);
    fit(panes::current(), window.content_scale(), window, cx);
    report(window, cx);
}

pub fn report(window: &Window, cx: &App) {
    if TURNING.get().is_some_and(|(wanted, _)| wanted == window.is_fullscreen()) {
        TURNING.set(None);
    }
    if super::stay::hides_current() {
        return;
    }
    let offset = offset(window, cx);
    let corner = Bounds::new(corner(window) - offset, Size::default());
    let corner = scaled(corner, 1. / window.content_scale(), work_area(panes::current())).origin;
    if let Some(moved) = MOVED.get()
        && CORNER.replace(Some(corner)) != Some(corner)
    {
        moved(corner.x.into(), corner.y.into());
    }
    let Some(changed) = CHANGED.get() else { return };
    let mut place = LoomWindowPlace::of(window.window_bounds());
    place.x -= f32::from(offset.x);
    place.y -= f32::from(offset.y);
    if LAST.replace(Some(place)) != Some(place) {
        changed(place);
    }
}

#[cfg(all(test, feature = "capture"))]
pub fn forget() {
    SCREENS.take();
    AREAS.take();
    DISPLAY.set(None);
    CHANGED.set(None);
    LAST.set(None);
    MOVED.set(None);
    CORNER.set(None);
    WORK_AREA.set(None);
}

pub fn opened(bounds: Option<WindowBounds>) {
    if matches!(bounds, Some(WindowBounds::Fullscreen(_))) {
        TURNING.set(Some((true, Instant::now())));
    }
}

pub fn turn(window: &Window, asked: Option<bool>) {
    let coming = TURNING.get().filter(|(_, since)| since.elapsed() < PATIENCE).map(|(wanted, _)| wanted);
    let current = coming.unwrap_or(window.is_fullscreen());
    let wanted = asked.unwrap_or(!current);
    if wanted != current {
        TURNING.set(Some((wanted, Instant::now())));
        window.toggle_fullscreen();
    }
}

#[ffi_export]
pub fn loom_host_on_place(changed: extern "C" fn(LoomWindowPlace)) {
    CHANGED.set(Some(changed));
}

#[ffi_export]
pub fn loom_host_on_corner(moved: extern "C" fn(f32, f32)) {
    MOVED.set(Some(moved));
}

#[ffi_export]
pub fn loom_host_on_work_area(told: extern "C" fn(u32, LoomWindowPlace)) {
    WORK_AREA.set(Some(told));
}

#[ffi_export]
pub fn loom_host_place_window(id: u32, place: LoomWindowPlace) {
    if !panes::is_open(id) {
        STARTS.with_borrow_mut(|starts| starts.entry(id).or_default().place = Some(place));
    }
}

#[ffi_export]
pub fn loom_host_float_window(id: u32) {
    if !panes::is_open(id) {
        STARTS.with_borrow_mut(|starts| _ = starts.entry(id).or_default());
        FLOATS.with_borrow_mut(|floats| floats.insert(id));
    }
}

#[ffi_export]
pub fn loom_host_reframe_window(id: u32, place: LoomWindowPlace) {
    if panes::is_open(id) {
        MOVES.with_borrow_mut(|moves| moves.insert(id, place));
        window::loom_host_signal();
    } else {
        let state = STARTS.with_borrow(|starts| starts.get(&id)?.place).map_or(place.state, |start| start.state);
        loom_host_place_window(id, LoomWindowPlace { state, ..place });
        STARTS.with_borrow_mut(|starts| starts.entry(id).or_default().in_content = true);
    }
}

#[ffi_export]
pub fn loom_host_scale_window(id: u32, scale: f32) {
    if scale.is_finite() && scale > 0. {
        SCALES.with_borrow_mut(|scales| scales.insert(id, scale));
        window::loom_host_signal();
    }
}

#[ffi_export]
pub fn loom_host_cover_title_bar(id: u32, x: f32, y: f32) {
    if !panes::is_open(id) && x.is_finite() && y.is_finite() {
        STARTS.with_borrow_mut(|starts| starts.entry(id).or_default().buttons = Some(point(px(x), px(y))));
    }
}

#[ffi_export]
pub fn loom_host_move_window(clicks: u32) {
    window::ask_move(clicks);
}

#[ffi_export]
pub fn loom_host_drag_window() {
    window::ask_drag();
}

#[ffi_export]
pub fn loom_host_full_screen(wanted: u32) {
    window::ask_full_screen(match wanted {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::wm::{LoomHostLimits, loom_host_bare_window, loom_host_limit_window};
    use gpui::{AppContext, TestAppContext};

    fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    fn limit(id: u32, least_width: f32, least_height: f32) {
        loom_host_limit_window(id, LoomHostLimits { least_width, least_height, ..Default::default() });
    }

    fn screen(id: DisplayId, frame: Bounds<Pixels>, shift: f32) -> Screen {
        Screen { id, frame, work: frame, offset: point(px(shift), px(0.)) }
    }

    #[test]
    fn a_window_off_every_screen_comes_back() {
        let screens = [bounds(0., 0., 1000., 800.), bounds(1000., 0., 1000., 800.)];
        let kept = [bounds(1200., 100., 400., 300.), bounds(-300., 100., 400., 300.), bounds(1900., 700., 400., 300.)];
        for frame in kept {
            assert_eq!(settled(frame, &screens), frame);
        }
        for frame in [bounds(2500., 100., 400., 300.), bounds(-390., 100., 400., 300.), bounds(100., -50., 400., 300.)] {
            assert_eq!(settled(frame, &screens), bounds(300., 250., 400., 300.));
        }
        assert_eq!(settled(bounds(5000., 0., 3000., 300.), &screens), bounds(0., 250., 1000., 300.));
        assert_eq!(settled(bounds(1100., -50., 900., 900.), &screens), bounds(1050., 0., 900., 800.));
        assert_eq!(settled(bounds(5000., 0., 300., 300.), &[]), bounds(5000., 0., 300., 300.));
    }

    #[test]
    fn a_large_window_fits_the_work_area_after_undocking() {
        let laptop = bounds(0., 0., 1920., 1080.);
        assert_eq!(settled(bounds(60., 40., 2300., 1300.), &[laptop]), laptop);
        let work = bounds(48., 40., 1872., 1040.);
        assert_eq!(settled(bounds(60., 90., 2300., 600.), &[work]), bounds(48., 90., 1872., 600.));
        assert_eq!(settled(bounds(1600., 60., 500., 1300.), &[work]), bounds(1420., 40., 500., 1040.));
        for kept in [bounds(60., 700., 500., 600.), bounds(48., 40., 936., 1040.)] {
            assert_eq!(settled(kept, &[work]), kept);
        }
    }

    #[test]
    fn a_window_can_span_screens_but_not_a_gap_between_them() {
        let main = bounds(0., 0., 1000., 800.);
        let side = bounds(1000., 0., 1200., 900.);
        let frame = bounds(600., 100., 1500., 600.);
        assert_eq!(settled(frame, &[main, side]), frame);
        let gap = bounds(1100., 0., 1200., 900.);
        assert_eq!(settled(frame, &[main, main, gap]), bounds(1100., 100., 1200., 600.));
        let below = bounds(0., 800., 1000., 800.);
        let tall = bounds(100., 300., 500., 1200.);
        assert_eq!(settled(tall, &[main, below]), tall);
    }

    #[test]
    fn a_large_restore_frame_fits_in_every_window_state() {
        TestAppContext::single().update(|cx| {
            let work = cx.primary_display().unwrap().visible_bounds();
            for state in 0..=2 {
                loom_host_place_window(90, LoomWindowPlace { state, x: 60., y: 40., width: 2300., height: 1300. });
                let (window, _, _) = opening(90, extent(500., 400.), None, cx);
                assert_eq!(LoomWindowPlace::of(window).state, state);
                assert_eq!(window.get_bounds(), work);
            }
            limit(90, 2000., 500.);
            loom_host_place_window(90, LoomWindowPlace { state: 0, x: 60., y: 40., width: 2300., height: 1300. });
            let (window, least, _) = opening(90, extent(500., 400.), None, cx);
            assert_eq!(least, Some(extent(2000., 500.)));
            assert_eq!(window.get_bounds(), bounds(0., 0., 2000., 1080.));
        });
    }

    #[test]
    fn a_window_without_a_place_keeps_its_state_on_the_screen_in_front() {
        TestAppContext::single().update(|cx| {
            let near = cx.primary_display().map(|screen| screen.id());
            for state in 0..=2 {
                loom_host_place_window(90, LoomWindowPlace { state, ..Default::default() });
                let (window, _, display) = opening(90, extent(500., 400.), near, cx);
                assert_eq!((LoomWindowPlace::of(window).state, display), (state, near));
                assert_eq!(window.get_bounds(), Bounds::centered(near, extent(500., 400.), cx));
            }
        });
    }

    #[test]
    fn a_window_moved_before_it_opens_keeps_its_state() {
        TestAppContext::single().update(|cx| {
            let moved = LoomWindowPlace { state: 0, x: 60., y: 40., width: 300., height: 200. };
            for state in 0..=2 {
                loom_host_place_window(90, LoomWindowPlace { state, ..Default::default() });
                loom_host_reframe_window(90, moved);
                assert_eq!(LoomWindowPlace::of(opening(90, extent(500., 400.), None, cx).0), LoomWindowPlace { state, ..moved });
            }
        });
    }

    #[test]
    fn a_window_belongs_to_the_screen_that_holds_most_of_it() {
        let [main, side] = [DisplayId::new(1), DisplayId::new(2)];
        let screens = [screen(main, bounds(0., 0., 1920., 1080.), 0.), screen(side, bounds(-1080., -509., 1080., 1920.), 0.)];
        for (frame, id) in [
            (bounds(100., 100., 500., 400.), Some(main)),
            (bounds(-790., 227., 500., 400.), Some(side)),
            (bounds(-300., 100., 500., 400.), Some(side)),
            (bounds(-250., 100., 500., 400.), Some(main)),
            (bounds(5000., 100., 500., 400.), None),
        ] {
            assert_eq!(located(frame, &screens), (frame, id));
        }
    }

    #[test]
    fn a_window_opens_and_moves_to_the_middle_of_a_screen_of_another_scale() {
        extern "C" fn told(id: u32, area: LoomWindowPlace) {
            loom_host_scale_window(id, if area.x > 0. { 1.5 } else { 1. });
        }
        TestAppContext::single().update(|cx| {
            let [main, side] = [DisplayId::new(1), DisplayId::new(2)];
            for shift in [1920., -960.] {
                let work = bounds(1920., 0., 1920., 1040.);
                let second = Screen { work, ..screen(side, bounds(1920., 0., 1920., 1080.), shift) };
                SCREENS.set(vec![screen(main, bounds(0., 0., 1920., 1080.), 0.), second]);
                let call = LoomWindowPlace { state: 0, x: 2520., y: 290., width: 720., height: 500. };
                let there = bounds(2520. + shift, 290., 720., 500.);
                loom_host_place_window(90, call);
                let (window, _, display) = opening(90, extent(500., 400.), None, cx);
                assert_eq!((window.get_bounds(), display), (there, cfg!(target_os = "windows").then_some(side)));
                assert_eq!(destination(call.frame().unwrap()), (there, Some(side)));
                loom_host_place_window(90, LoomWindowPlace { x: 1960., y: 20., width: 2300., height: 1300., ..call });
                let (window, _, _) = opening(90, extent(500., 400.), None, cx);
                assert_eq!(window.get_bounds(), bounds(1920. + shift, 0., 1920., 1040.));
                loom_host_on_work_area(told);
                loom_host_scale_window(90, 1.1);
                loom_host_place_window(90, call);
                assert_eq!(opening(90, extent(500., 400.), None, cx).0.get_bounds(), there);
                loom_host_reframe_window(90, call);
                assert_eq!(opening(90, extent(500., 400.), None, cx).0.get_bounds(), bounds(2340. + shift, 175., 1080., 750.));
                closed(90);
            }
            SCREENS.take();
            WORK_AREA.set(None);
        });
    }

    #[test]
    fn a_place_is_told_in_the_coordinates_of_the_screens_of_the_app() {
        thread_local! { static TOLD: RefCell<Vec<[f32; 2]>> = const { RefCell::new(Vec::new()) }; }
        extern "C" fn changed(place: LoomWindowPlace) {
            TOLD.with_borrow_mut(|told| told.push([place.x, place.y]));
        }
        extern "C" fn corner(x: f32, y: f32) {
            TOLD.with_borrow_mut(|told| told.push([x, y]));
        }
        let mut cx = TestAppContext::single();
        let window = cx.add_window(|_, _| gpui::Empty);
        cx.update_window(window.into(), |_, window, cx| {
            let id = window.display(cx).unwrap().id();
            CHANGED.set(Some(changed));
            MOVED.set(Some(corner));
            window.set_bounds(bounds(1000., 20., 400., 300.), None);
            SCREENS.set(vec![screen(id, bounds(1920., 0., 1920., 1080.), -960.)]);
            moved(window, cx);
            SCREENS.take();
            moved(window, cx);
        })
        .unwrap();
        CHANGED.set(None);
        MOVED.set(None);
        assert_eq!(TOLD.take(), [[1960., 20.], [1960., 20.], [1000., 20.], [1000., 20.]]);
    }

    #[test]
    fn a_window_covers_its_title_bar_only_when_asked() {
        assert!(!title_bar(91, "Loom".into()).appears_transparent);
        loom_host_cover_title_bar(91, 19., 18.);
        loom_host_cover_title_bar(92, f32::NAN, 18.);
        let bar = title_bar(91, "Loom".into());
        assert_eq!((bar.title.as_deref(), bar.appears_transparent, bar.traffic_light_position), (Some("Loom"), true, Some(point(px(19.), px(18.)))));
        assert!(!title_bar(92, "Loom".into()).appears_transparent);
    }

    #[test]
    fn the_minimum_follows_the_interface_scale_and_fits_the_work_area() {
        let mut cx = TestAppContext::single();
        let window = cx.add_window(|_, _| gpui::Empty);
        cx.update_window(window.into(), |_, window, cx| {
            let small = bounds(900., 130., 380., 550.);
            tell(90, bounds(0., 0., 1280., 960.));
            limit(90, 380., 550.);
            window.set_bounds(small, None);
            loom_host_scale_window(90, 2.);
            scale(90, window, cx);
            assert_eq!(window.bounds(), bounds(520., 0., 760., 960.));
            loom_host_scale_window(90, 1.);
            scale(90, window, cx);
            assert_eq!(content(window), extent(760., 960.));
            window.set_bounds(small, None);
            window.zoom_window();
            loom_host_scale_window(90, 1.5);
            scale(90, window, cx);
            assert_eq!(window.bounds(), small);
            window.zoom_window();
            scale(90, window, cx);
            assert_eq!(content(window), extent(570., 825.));
            limit(90, 420., 550.);
            scale(90, window, cx);
            assert_eq!(content(window), extent(630., 825.));
            limit(90, 0., 0.);
            scale(90, window, cx);
            assert_eq!(content(window), extent(630., 825.));
            loom_host_scale_window(90, 1.);
            limit(90, 380., 550.);
            scale(90, window, cx);
            window.set_bounds(small, None);
            limit(90, 460., 550.);
            scale(90, window, cx);
            assert_eq!(content(window), extent(460., 550.));
            closed(90);
            wm::closed(90);
        })
        .unwrap();
    }

    #[test]
    fn a_start_is_used_once_and_keeps_the_minimum() {
        TestAppContext::single().update(|cx| {
            loom_host_place_window(90, LoomWindowPlace { state: 1, x: 10., y: 20., width: 300., height: 200. });
            limit(90, 320., 150.);
            let (first, least, _) = opening(90, extent(500., 400.), None, cx);
            assert_eq!(first, WindowBounds::Maximized(bounds(10., 20., 320., 200.)));
            assert_eq!(least, Some(extent(320., 150.)));
            wm::closed(90);
            let (second, least, _) = opening(90, extent(500., 400.), None, cx);
            assert_eq!((second.get_bounds().size, least), (extent(500., 400.), None));
            loom_host_place_window(90, LoomWindowPlace { state: 0, x: f32::NAN, y: 0., width: 300., height: 200. });
            assert_eq!(opening(90, extent(500., 400.), None, cx).0, second);
        });
    }

    #[test]
    fn a_floating_window_keeps_its_small_frame_and_never_takes_the_focus() {
        TestAppContext::single().update(|cx| {
            loom_host_place_window(91, LoomWindowPlace { state: 0, x: -5., y: 20., width: 60., height: 24. });
            assert!(floating(91, cx).is_none());
            loom_host_float_window(91);
            assert_eq!(floating(91, cx), Some((WindowBounds::Windowed(bounds(-5., 20., 60., 24.)), WindowKind::PopUp)));
            assert!(floating(91, cx).is_none());
        });
    }

    #[test]
    fn a_floating_window_without_a_size_still_floats() {
        TestAppContext::single().update(|cx| {
            for (id, width) in [(92, 0.), (93, f32::NAN)] {
                loom_host_place_window(id, LoomWindowPlace { state: 0, x: 30., y: 20., width, height: 0. });
                loom_host_float_window(id);
                assert_eq!(floating(id, cx), Some((WindowBounds::Windowed(bounds(30., 20., 1., 1.)), WindowKind::PopUp)));
            }
        });
    }

    #[test]
    fn a_bare_window_keeps_its_frame_and_stays_an_ordinary_window() {
        TestAppContext::single().update(|cx| {
            loom_host_place_window(94, LoomWindowPlace { state: 0, x: 40., y: 20., width: 160., height: 90. });
            loom_host_bare_window(94);
            assert_eq!(floating(94, cx), Some((WindowBounds::Windowed(bounds(40., 20., 160., 90.)), WindowKind::Normal)));
            assert!(floating(94, cx).is_none());
        });
    }

    #[test]
    fn a_bare_window_asked_to_be_full_opens_full() {
        TestAppContext::single().update(|cx| {
            let screen = LoomWindowPlace { state: 0, x: 0., y: 0., width: 1280., height: 720. };
            loom_host_bare_window(95);
            loom_host_place_window(95, LoomWindowPlace { state: 2, ..Default::default() });
            loom_host_reframe_window(95, screen);
            let (bounds, kind) = floating(95, cx).unwrap();
            let opens = window::floating_options(95, bounds, kind).window_bounds;
            assert_eq!(opens.map(LoomWindowPlace::of), Some(LoomWindowPlace { state: 2, ..screen }));
        });
    }

    #[test]
    fn a_floating_window_is_anchored_to_its_parent() {
        let mut cx = TestAppContext::single();
        let window = cx.add_window(|_, _| gpui::Empty);
        let WindowKind::AnchoredPopup(options) = anchored(bounds(145., 80., 90., 36.), window.into(), point(px(100.), px(50.)), 1.5) else { panic!("not anchored") };
        assert_eq!(options.anchor_rect.origin, point(px(30.), px(20.)));
        assert!(!options.grab);
    }

    #[test]
    fn the_content_starts_below_the_title_bar() {
        let content = extent(1047., 708.);
        for (frame, corner) in [
            (content, point(px(0.), px(0.))),
            (extent(1047., 743.), point(px(0.), px(35.))),
            (extent(1049., 744.), point(px(1.), px(35.))),
        ] {
            assert_eq!(decoration(frame, content), corner);
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn the_app_is_told_where_windows_puts_the_content() {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use winsafe::{EnumThreadWindows, GetCurrentThreadId, POINT};
        thread_local! { static SEEN: RefCell<Vec<(Point<Pixels>, Option<Point<Pixels>>)>> = const { RefCell::new(Vec::new()) }; }
        gpui_platform::application().run(|cx| {
            cx.spawn(async move |cx| {
                for titlebar in [Some(TitlebarOptions::default()), None] {
                    let options = gpui::WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds(60., 60., 500., 400.))), titlebar, show: false, focus: false, ..Default::default()
                    };
                    let Ok(window) = cx.open_window(options, |_, cx| gpui::AppContext::new(cx, |_| gpui::Empty)).await else { continue };
                    let _ = window.update(cx, |_, window, cx| {
                        let Ok(RawWindowHandle::Win32(handle)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) else { return };
                        let (mut real, scale) = (None, window.scale_factor());
                        window.set_content_scale(1.5, cx);
                        let _ = EnumThreadWindows(GetCurrentThreadId(), |found| {
                            if found.ptr() as isize == handle.hwnd.get() {
                                real = found.ClientToScreen(POINT::with(0, 0)).ok().map(|real| point(px(real.x as f32 / scale), px(real.y as f32 / scale)));
                            }
                            true
                        });
                        SEEN.with_borrow_mut(|seen| seen.push((corner(window), real)));
                    });
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        for (told, real) in SEEN.take() {
            assert!(real.is_some_and(|real| (told.x - real.x).abs() <= px(1.) && (told.y - real.y).abs() <= px(1.)), "{told:?} instead of {real:?}");
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_window_positioned_again_opens_where_its_content_was() {
        thread_local! { static SEEN: RefCell<Vec<(Point<Pixels>, Point<Pixels>)>> = const { RefCell::new(Vec::new()) }; }
        gpui_platform::application().run(|cx| {
            cx.spawn(async move |cx| {
                let mut asked = point(px(160.), px(120.));
                for id in 41..44 {
                    loom_host_reframe_window(id, LoomWindowPlace { state: 0, x: asked.x.into(), y: asked.y.into(), width: 400., height: 300. });
                    crate::desktop::panes::loom_host_open_window(id, c"Call".try_into().unwrap(), 400., 300.);
                    cx.update(|cx| crate::desktop::window::open_asked(cx));
                    cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                    cx.update(|cx| {
                        panes::each_open(cx, |open, window| {
                            if open == id {
                                SEEN.with_borrow_mut(|seen| seen.push((asked, corner(window))));
                                asked = corner(window);
                            }
                        });
                    });
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        let seen = SEEN.take();
        assert_eq!(seen.len(), 3);
        for (asked, got) in seen {
            assert!((got.x - asked.x).abs() <= px(1.) && (got.y - asked.y).abs() <= px(1.), "{got:?} instead of {asked:?}");
        }
    }

    #[test]
    fn the_corner_of_a_window_is_told_apart_from_the_place_it_returns_to() {
        thread_local! {
            static CORNERS: RefCell<Vec<(f32, f32)>> = RefCell::default();
            static PLACES: RefCell<Vec<(u32, f32, f32)>> = RefCell::default();
        }
        extern "C" fn moved(x: f32, y: f32) {
            CORNERS.with_borrow_mut(|corners| corners.push((x, y)));
        }
        extern "C" fn changed(place: LoomWindowPlace) {
            PLACES.with_borrow_mut(|places| places.push((place.state, place.x, place.y)));
        }
        LAST.set(None);
        CORNER.set(None);
        MOVED.set(Some(moved));
        let mut cx = TestAppContext::single();
        let window = cx.add_window(|_, _| gpui::Empty);
        cx.update_window(window.into(), |_, window, cx| {
            window.set_bounds(bounds(30., -400., 400., 300.), None);
            report(window, cx);
            report(window, cx);
            CHANGED.set(Some(changed));
            window.set_bounds(bounds(1920., -400., 400., 300.), None);
            window.toggle_fullscreen();
            report(window, cx);
            window.toggle_fullscreen();
            report(window, cx);
        })
        .unwrap();
        CHANGED.set(None);
        MOVED.set(None);
        LAST.set(None);
        CORNER.set(None);
        assert_eq!(CORNERS.take(), [(30., -400.), (1920., -400.)]);
        assert_eq!(PLACES.take(), [(2, 1920., -400.), (0, 1920., -400.)]);
    }

    #[test]
    fn full_screen_turns_once_for_repeated_requests() {
        thread_local! {
            static GOT: RefCell<Vec<u32>> = RefCell::default();
        }
        extern "C" fn changed(place: LoomWindowPlace) {
            GOT.with_borrow_mut(|got| got.push(place.state));
        }
        TURNING.set(None);
        LAST.set(None);
        CHANGED.set(Some(changed));
        let mut cx = TestAppContext::single();
        let window = cx.add_window(|_, _| gpui::Empty);
        cx.update_window(window.into(), |_, window, cx| {
            report(window, cx);
            turn(window, Some(false));
            assert!(!window.is_fullscreen());
            turn(window, Some(true));
            turn(window, Some(true));
            assert!(window.is_fullscreen());
            report(window, cx);
            report(window, cx);
            turn(window, None);
            assert!(!window.is_fullscreen());
            report(window, cx);
        })
        .unwrap();
        CHANGED.set(None);
        LAST.set(None);
        assert_eq!(GOT.take(), [0, 2, 0]);
    }

    #[test]
    fn non_finite_extents_fall_back_to_the_least_size() {
        for (width, height, expected) in [
            (f32::NAN, f32::NAN, (LEAST, LEAST)),
            (f32::NAN, 400., (LEAST, 400.)),
            (500., f32::NAN, (500., LEAST)),
            (f32::INFINITY, f32::NEG_INFINITY, (LEAST, LEAST)),
            (f32::NEG_INFINITY, 400., (LEAST, 400.)),
            (500., f32::INFINITY, (500., LEAST)),
            (-10., 0., (LEAST, LEAST)),
            (LEAST, MOST, (LEAST, MOST)),
            (500., 400., (500., 400.)),
            (MOST + 100., MOST + 200., (MOST, MOST)),
        ] {
            assert_eq!(extent(width, height), size(px(expected.0), px(expected.1)));
        }
        closed(96);
        assert_eq!(asked_extent(96, f32::NAN, 400.), size(px(LEAST), px(400.)));
        loom_host_scale_window(96, 1.5);
        assert_eq!(
            asked_extent(96, f32::NAN, f32::INFINITY),
            size(px(LEAST * 1.5), px(LEAST * 1.5))
        );
        assert_eq!(
            asked_extent(96, f32::NEG_INFINITY, 400.),
            size(px(LEAST * 1.5), px(600.))
        );
        closed(96);
    }

    #[test]
    fn a_window_that_opens_full_screen_is_not_turned_back() {
        let mut cx = TestAppContext::single();
        let window = cx.add_window(|_, _| gpui::Empty);
        cx.update_window(window.into(), |_, window, _| {
            let frame = bounds(0., 0., 400., 300.);
            for (opens, turns) in [(WindowBounds::Fullscreen(frame), false), (WindowBounds::Windowed(frame), true)] {
                TURNING.set(None);
                opened(Some(opens));
                turn(window, Some(true));
                assert_eq!(window.is_fullscreen(), turns);
            }
        })
        .unwrap();
        TURNING.set(None);
    }
}
