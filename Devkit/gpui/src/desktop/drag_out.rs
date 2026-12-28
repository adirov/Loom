use super::{media, panes, window};
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Corners, ExternalDragPayload, FileDragPaths, FileDropEvent, InteractiveElement,
    IntoElement, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, PlatformInput, Point, Render,
    RenderImage, StatefulInteractiveElement, Styled, TextDrag, Window, canvas, div, point, px, size,
};
use safer_ffi::prelude::*;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
};

#[cfg(target_os = "linux")]
mod x11;
#[cfg(not(target_os = "linux"))]
mod x11 {
    use super::{PathBuf, Pixels, Point, Window};

    pub fn begin(_: &Window, _: &[PathBuf]) -> bool {
        false
    }

    pub fn covered(_: &Window) -> bool {
        false
    }

    pub fn moved() {}

    pub fn released(_: &Window, _: Point<Pixels>, _: bool) {}

    pub fn cancelled() {}
}

const THRESHOLD: f64 = 4.;
const REPLAY: f32 = 8.;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Held,
    Armed,
    Gone,
    Outside,
}

#[derive(Clone, Copy)]
struct Press {
    pane: u32,
    at: Point<Pixels>,
    stage: Stage,
}

#[derive(Clone)]
enum Load {
    Files(Rc<[PathBuf]>),
    Text(Rc<str>),
}

struct Picture {
    image: Arc<RenderImage>,
    frame: Bounds<Pixels>,
}

struct Carried {
    picture: Option<Rc<Picture>>,
    offset: Point<Pixels>,
}

thread_local! {
    static PRESS: Cell<Option<Press>> = const { Cell::new(None) };
    static FILES: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    static TEXT: RefCell<Option<Rc<str>>> = const { RefCell::new(None) };
    static PICTURE: RefCell<Option<Rc<Picture>>> = const { RefCell::new(None) };
    static REPLAYING: Cell<bool> = const { Cell::new(false) };
}

impl Load {
    fn held() -> Option<Self> {
        let files = FILES.with_borrow(|files| (!files.is_empty()).then(|| Self::Files(files.as_slice().into())));
        files.or_else(|| TEXT.with_borrow(Clone::clone).map(Self::Text))
    }

    fn payload(&self) -> ExternalDragPayload {
        match self {
            Self::Files(paths) => ExternalDragPayload::Files(FileDragPaths::new(paths.iter().map(|path| (path.clone(), path.is_dir())))),
            Self::Text(text) => ExternalDragPayload::Text(TextDrag::new(&**text)),
        }
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        media::retire(Arc::clone(&self.image));
    }
}

impl Render for Carried {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let offset = self.offset;
        div().children(self.picture.clone().map(|picture| {
            let (at, frame) = (offset + picture.frame.origin, picture.frame.size);
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| media::Draw::fitted(bounds, Corners::default(), Arc::clone(&picture.image)).paint(window),
            )
            .absolute()
            .left(at.x)
            .top(at.y)
            .w(frame.width)
            .h(frame.height)
        }))
    }
}

fn forget() {
    FILES.take();
    TEXT.take();
    drop(PICTURE.take());
}

fn set_stage(stage: Stage) {
    PRESS.update(|press| press.map(|press| Press { stage, ..press }));
}

fn armed() -> bool {
    PRESS.get().is_some_and(|press| press.stage == Stage::Armed && press.pane == panes::current())
}

fn is_outside() -> bool {
    PRESS.get().is_some_and(|press| press.stage == Stage::Outside)
}

pub fn replaying() -> bool {
    REPLAYING.get()
}

fn holds_text() -> bool {
    FILES.with_borrow(Vec::is_empty) && TEXT.with_borrow(Option::is_some)
}

pub fn carries_text() -> bool {
    holds_text() && PRESS.get().is_some_and(|press| press.stage == Stage::Gone && press.pane == panes::current())
}

pub fn takes_moves() -> bool {
    replaying() || is_outside()
}

fn cancel() -> bool {
    let cancels = is_outside();
    if cancels {
        x11::cancelled();
    }
    cancels
}

pub fn ends_with(key: &str) -> bool {
    key == "escape" && cancel()
}

pub fn pressed(at: Point<Pixels>) {
    cancel();
    forget();
    PRESS.set(Some(Press { pane: panes::current(), at, stage: Stage::Held }));
}

pub fn released() {
    forget();
    PRESS.set(None);
}

pub fn lost_release(button: Option<MouseButton>) -> bool {
    let is_lost = button.is_none() && held().is_some();
    if is_lost {
        released();
    }
    is_lost
}

pub fn settle(window: &mut Window) {
    let Some((press, load)) = held().zip(Load::held()) else { return };
    let position = window.mouse_position();
    let starts = match load {
        Load::Files(_) => (position - press.at).magnitude() > THRESHOLD,
        Load::Text(_) => !is_inside(position, window),
    };
    if !starts {
        return;
    }
    set_stage(Stage::Armed);
    if !holds_text() {
        window::cancel_press();
    }
    window.refresh();
}

pub fn layer() -> Option<AnyElement> {
    let load = armed().then(Load::held)??;
    let layer = div()
        .id("drag-out")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .on_drag(load, |_, offset, _, cx| {
            let picture = PICTURE.take();
            cx.new(|_| Carried { picture, offset })
        })
        .external_drag_payload(|load: &Load, _, _| Some(load.payload()));
    Some(layer.into_any_element())
}

fn replay(window: &mut Window, cx: &mut App) {
    panes::enter(window);
    if !armed() {
        return;
    }
    let position = window.mouse_position();
    let inside = position.clamp(&Point::default(), &Bounds::new(Point::default(), window.viewport_size()).bottom_right());
    let step = if inside.x > px(REPLAY) { -REPLAY } else { REPLAY };
    let start = point(inside.x + px(step), inside.y.min(window.viewport_size().height - px(1.)));
    REPLAYING.set(true);
    let down = MouseDownEvent { button: MouseButton::Left, position: start, modifiers: Modifiers::default(), click_count: 1, first_mouse: false };
    window.dispatch_event(PlatformInput::MouseDown(down), cx);
    let step = MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() };
    window.dispatch_event(PlatformInput::MouseMove(step), cx);
    REPLAYING.set(false);
    drop(PICTURE.take());
    set_stage(Stage::Gone);
    leave(position, window, cx);
    window.refresh();
}

fn is_inside(position: Point<Pixels>, window: &Window) -> bool {
    Bounds::new(Point::default(), window.viewport_size()).contains(&position)
}

fn leave(position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let is_carried = PRESS.get().is_some_and(|press| press.stage == Stage::Gone && press.pane == panes::current()) && cx.has_active_drag();
    if is_carried && !holds_text() && (!is_inside(position, window) || x11::covered(window)) && FILES.with_borrow(|files| x11::begin(window, files)) {
        cx.stop_active_drag(window);
        set_stage(Stage::Outside);
    }
}

fn carry(event: &MouseMoveEvent, window: &mut Window, cx: &mut App) {
    match (is_outside(), event.pressed_button) {
        (true, Some(MouseButton::Left)) => x11::moved(),
        (true, _) => {
            cancel();
            released();
        }
        (false, Some(MouseButton::Left)) => {
            panes::enter(window);
            leave(event.position, window, cx);
        }
        (false, _) => {}
    }
}

pub fn listen(window: &mut Window, cx: &mut App) {
    window.on_mouse_event(|event: &MouseMoveEvent, phase, window, cx| {
        if phase.capture() && !replaying() {
            carry(event, window, cx);
        }
    });
    window.on_mouse_event(|event: &MouseUpEvent, phase, window, cx| {
        if phase.capture() && event.button == MouseButton::Left && is_outside() {
            let again = cx.stop_active_drag(window);
            x11::released(window, event.position, again);
        }
    });
    window.on_mouse_event(|event: &FileDropEvent, phase, window, cx| {
        if !phase.bubble() {
            return;
        }
        panes::enter(window);
        let carries_text = carries_text();
        match event {
            FileDropEvent::Exited if carries_text => window::drag_away(),
            FileDropEvent::Ended => {
                released();
                if carries_text {
                    window::cancel_press();
                }
            }
            _ => return,
        }
        if carries_text {
            window::settle(window, cx);
        }
    });
    if armed() {
        window.defer(cx, replay);
    }
}

fn held() -> Option<Press> {
    PRESS.get().filter(|press| press.stage == Stage::Held && press.pane == panes::current())
}

#[ffi_export]
pub fn loom_host_drag_picture(id: u32, x: f32, y: f32, w: f32, h: f32) -> bool {
    let Some(press) = held() else { return false };
    let Some(image) = media::still(id) else { return false };
    let frame = Bounds::new(point(px(x), px(y)) - press.at, size(px(w), px(h)));
    drop(PICTURE.replace(Some(Rc::new(Picture { image, frame }))));
    true
}

#[ffi_export]
pub fn loom_host_drag_file(path: char_p::Ref<'_>) -> bool {
    let held = held().is_some();
    if held {
        let path = PathBuf::from(path.to_str());
        FILES.with_borrow_mut(|files| {
            if !files.contains(&path) {
                files.push(path);
            }
        });
        window::loom_host_redraw();
        window::loom_host_signal();
    }
    held
}

#[ffi_export]
pub fn loom_host_drag_text(text: char_p::Ref<'_>) -> bool {
    let text = Some(text.to_str()).filter(|text| !text.is_empty() && held().is_some());
    let offers = text.is_some();
    if offers || held().is_some() {
        TEXT.set(text.map(Rc::from));
    }
    offers
}

#[cfg(all(test, feature = "capture"))]
mod tests {
    use super::*;
    use crate::desktop::{drops, media::tests::exclusive, window::screen_view};
    use gpui::{ExternalPaths, TestAppContext, VisualTestContext, size};

    const HELD: Option<MouseButton> = Some(MouseButton::Left);

    fn ask(path: &str) -> bool {
        loom_host_drag_file(char_p::new(path).as_ref())
    }

    fn with_window(check: impl FnOnce(&mut VisualTestContext)) {
        let _guard = exclusive();
        released();
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let handle = cx.open_window(size(px(480.), px(320.)), screen_view);
        let mut cx = VisualTestContext::from_window(handle.into(), &cx);
        cx.run_until_parked();
        check(&mut cx);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        panes::closed(0);
        released();
    }

    fn press(cx: &mut VisualTestContext) {
        cx.simulate_mouse_down(point(px(100.), px(100.)), MouseButton::Left, Modifiers::default());
    }

    fn drags(cx: &mut VisualTestContext) -> bool {
        cx.run_until_parked_with_frame();
        cx.update(|_, cx| cx.has_active_drag())
    }

    #[test]
    fn files_need_a_held_button() {
        with_window(|cx| {
            assert!(!ask("/tmp/a.png"));
            press(cx);
            assert!(ask("/tmp/a.png"));
            cx.simulate_event(MouseUpEvent { button: MouseButton::Left, position: point(px(100.), px(100.)), ..Default::default() });
            assert!(!ask("/tmp/a.png"));
            assert!(FILES.with_borrow(Vec::is_empty));
        });
    }

    #[test]
    fn a_drag_starts_after_the_pointer_moved_and_ends_with_the_button() {
        with_window(|cx| {
            press(cx);
            assert!(ask("/tmp/a.png"));
            cx.simulate_mouse_move(point(px(102.), px(100.)), HELD, Modifiers::default());
            assert!(!drags(cx));
            cx.simulate_mouse_move(point(px(130.), px(100.)), HELD, Modifiers::default());
            assert!(drags(cx));
            assert!(!ask("/tmp/a.png"));
            cx.simulate_mouse_up(point(px(130.), px(100.)), MouseButton::Left, Modifiers::default());
            assert!(!drags(cx));
            assert!(PRESS.get().is_none());
        });
    }

    #[test]
    fn a_file_that_comes_late_starts_at_the_edge() {
        with_window(|cx| {
            for (x, y) in [(0., 0.), (479., 319.), (-20., 100.), (500., 400.)] {
                press(cx);
                cx.simulate_mouse_move(point(px(x), px(y)), HELD, Modifiers::default());
                assert!(!drags(cx));
                assert!(ask("/tmp/a.png"));
                cx.update(|window, cx| window::settle(window, cx));
                assert!(drags(cx), "{x} {y}");
                cx.simulate_mouse_up(point(px(x), px(y)), MouseButton::Left, Modifiers::default());
                assert!(!drags(cx));
            }
        });
    }

    #[test]
    fn a_picture_stays_at_its_place_under_the_pointer() {
        with_window(|cx| {
            let id = media::loom_image_create();
            assert!(!loom_host_drag_picture(id, 80., 90., 60., 40.));
            press(cx);
            assert!(!loom_host_drag_picture(id, 80., 90., 60., 40.));
            assert!(media::loom_image_push(id, 1, 1, Some([255, 0, 0, 255].as_slice().into())));
            assert!(loom_host_drag_picture(id, 80., 90., 60., 40.));
            media::loom_image_close(id);
            let kept = PICTURE.with_borrow(|picture| picture.clone()).unwrap();
            assert_eq!(kept.frame, Bounds::new(point(px(-20.), px(-10.)), size(px(60.), px(40.))));
            assert!(ask("/tmp/a.png"));
            cx.simulate_mouse_move(point(px(130.), px(100.)), HELD, Modifiers::default());
            assert!(drags(cx));
            assert!(PICTURE.with_borrow(Option::is_none));
            assert!(Rc::strong_count(&kept) > 1);
            cx.simulate_mouse_up(point(px(130.), px(100.)), MouseButton::Left, Modifiers::default());
            assert!(!drags(cx));
            assert_eq!(Rc::strong_count(&kept), 1);
        });
    }

    #[test]
    fn a_picture_without_a_drag_is_forgotten() {
        with_window(|cx| {
            let id = media::loom_image_create();
            assert!(media::loom_image_push(id, 1, 1, Some([255, 0, 0, 255].as_slice().into())));
            press(cx);
            assert!(loom_host_drag_picture(id, 0., 0., 10., 10.));
            released();
            assert!(PICTURE.with_borrow(Option::is_none));
            media::loom_image_close(id);
        });
    }

    #[test]
    fn a_drag_outside_keeps_the_pointer_and_escape_until_the_button_is_up() {
        with_window(|cx| {
            press(cx);
            assert!(!ends_with("escape"));
            set_stage(Stage::Outside);
            cx.simulate_mouse_move(point(px(500.), px(100.)), HELD, Modifiers::default());
            assert!(takes_moves());
            assert!(ends_with("escape"));
            assert!(!ends_with("a"));
            cx.simulate_mouse_move(point(px(130.), px(100.)), None, Modifiers::default());
            assert!(!takes_moves());
            assert!(PRESS.get().is_none());
        });
    }

    #[test]
    fn a_press_whose_release_got_lost_ends_with_the_next_move() {
        thread_local! {
            static HEARD: RefCell<Vec<(u32, u32)>> = RefCell::default();
        }
        extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {}
        extern "C" fn mouse(kind: u32, _: f32, _: f32, button: u32, _: u32, _: u32) {
            HEARD.with_borrow_mut(|heard| heard.push((kind, button)));
        }
        extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool) {}
        extern "C" fn key(_: u32, _: u32, _: u32) {}
        with_window(|cx| {
            window::install_hooks(frame, mouse, scroll, key);
            let (held, free) = (point(px(130.), px(100.)), point(px(150.), px(100.)));
            for (is_released, end) in [(true, 2), (false, 4)] {
                press(cx);
                cx.simulate_mouse_move(held, HELD, Modifiers::default());
                if is_released {
                    cx.simulate_mouse_up(held, MouseButton::Left, Modifiers::default());
                }
                cx.simulate_mouse_move(free, None, Modifiers::default());
                cx.simulate_mouse_move(held, None, Modifiers::default());
                assert_eq!(HEARD.take(), [(1, 0), (0, 1), (end, 0), (0, 0), (0, 0)]);
                assert!(!ask("/tmp/a.png"));
            }
        });
    }

    #[test]
    fn a_release_after_a_drag_outside_leaves_the_drop_to_the_system() {
        thread_local! {
            static CHANGES: RefCell<Vec<u32>> = RefCell::default();
        }
        extern "C" fn path(_: char_p::Raw) {}
        extern "C" fn change(kind: u32, _: f32, _: f32) {
            CHANGES.with_borrow_mut(|changes| changes.push(kind));
        }
        with_window(|cx| {
            drops::loom_host_on_drop(path, change);
            press(cx);
            set_stage(Stage::Outside);
            let position = point(px(130.), px(100.));
            cx.simulate_event(FileDropEvent::Entered { position, paths: ExternalPaths(vec!["/tmp/a.png".into()].into()) });
            assert!(drags(cx));
            cx.simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
            assert!(!drags(cx));
            assert!(PRESS.get().is_none());
            assert_eq!(CHANGES.take(), [0]);
            drops::reset();
        });
    }

    #[test]
    fn text_is_handed_over_when_the_pointer_leaves_the_window() {
        with_window(|cx| {
            let offer = |text: &str| loom_host_drag_text(char_p::new(text).as_ref());
            assert!(!offer("one"));
            press(cx);
            assert!(offer("one"));
            cx.simulate_mouse_move(point(px(130.), px(100.)), HELD, Modifiers::default());
            assert!(!drags(cx));
            assert!(!carries_text());
            cx.simulate_mouse_move(point(px(500.), px(100.)), HELD, Modifiers::default());
            assert!(drags(cx));
            assert!(carries_text());
            cx.simulate_mouse_up(point(px(500.), px(100.)), MouseButton::Left, Modifiers::default());
            assert!(!drags(cx));
            assert!(TEXT.with_borrow(Option::is_none));

            press(cx);
            assert!(offer("one"));
            assert!(!offer(""));
            cx.simulate_mouse_move(point(px(500.), px(100.)), HELD, Modifiers::default());
            assert!(!drags(cx));
        });
    }

    #[test]
    fn text_that_leaves_and_comes_back_stays_with_the_screen() {
        thread_local! {
            static MOUSE: RefCell<Vec<(u32, f32, u32)>> = RefCell::default();
        }
        extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {}
        extern "C" fn mouse(kind: u32, x: f32, _: f32, button: u32, _: u32, _: u32) {
            MOUSE.with_borrow_mut(|mouse| mouse.push((kind, x, button)));
        }
        extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool) {}
        extern "C" fn key(_: u32, _: u32, _: u32) {}
        with_window(|cx| {
            window::install_hooks(frame, mouse, scroll, key);
            press(cx);
            assert!(loom_host_drag_text(char_p::new("one").as_ref()));
            cx.simulate_mouse_move(point(px(500.), px(100.)), HELD, Modifiers::default());
            assert!(drags(cx));
            MOUSE.take();
            cx.simulate_event(FileDropEvent::Exited);
            cx.simulate_mouse_move(point(px(130.), px(100.)), HELD, Modifiers::default());
            assert_eq!(MOUSE.take(), [(0, -1., 1), (0, 130., 1)]);
            cx.simulate_mouse_up(point(px(130.), px(100.)), MouseButton::Left, Modifiers::default());
            assert_eq!(MOUSE.take(), [(2, 130., 0)]);
            assert!(!drags(cx));

            press(cx);
            assert!(loom_host_drag_text(char_p::new("one").as_ref()));
            cx.simulate_mouse_move(point(px(500.), px(100.)), HELD, Modifiers::default());
            assert!(drags(cx));
            MOUSE.take();
            cx.simulate_event(FileDropEvent::Ended);
            assert_eq!(MOUSE.take(), [(4, 0., 0)]);
            assert!(!carries_text());
        });
    }

    #[test]
    fn text_goes_out_as_plain_text() {
        let ExternalDragPayload::Text(text) = Load::Text("one\ntwo".into()).payload() else { panic!() };
        assert_eq!(text, TextDrag::new("one\ntwo"));
    }

    #[test]
    fn folders_are_marked_for_the_system() {
        let folder = std::env::temp_dir();
        let file = folder.join("loom drag out.txt");
        let ExternalDragPayload::Files(paths) = Load::Files([folder.clone(), file.clone()].into()).payload() else { panic!() };
        assert_eq!(paths.entries(), [(folder, true), (file, false)]);
    }
}
