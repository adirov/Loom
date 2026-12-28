use super::{carry, panes, window, wm};
use gpui::{
    App, BorderStyle, Bounds, CursorStyle, Decorations, Hsla, MouseButton, PathBuilder, Pixels, Point, ResizeEdge, Rgba, SharedString,
    TextAlign, TextRun, Tiling, TruncateFrom, Window, WindowAppearance, WindowButton, WindowButtonLayout, fill, font, outline, point, px, rgba, size,
};
use safer_ffi::prelude::*;
use std::cell::{Cell, RefCell};

const BAR: f32 = 36.;
const GRIP: f32 = 5.;
const CORNER: f32 = 14.;
const BUTTON: f32 = 24.;
const STEP: f32 = 36.;
const MARGIN: f32 = 6.;
const DRAG: f32 = 4.;
const TITLE: f32 = 14.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    tiling: Tiling,
    maximized: bool,
    bare: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Edge(ResizeEdge),
    Button(WindowButton),
    Bar,
}

#[derive(Default)]
pub struct Kept {
    shape: Option<Shape>,
    asked: bool,
    title: SharedString,
    color: u32,
    caption: Option<(u32, WindowAppearance)>,
    hover: Option<Part>,
    held: Option<(Part, Point<Pixels>)>,
}

thread_local! {
    static SHAPE: Cell<Option<Shape>> = const { Cell::new(None) };
    static ASKED: Cell<bool> = const { Cell::new(false) };
    static TITLE_TEXT: RefCell<SharedString> = RefCell::default();
    static COLOR: Cell<u32> = const { Cell::new(0) };
    static CAPTION: Cell<Option<(u32, WindowAppearance)>> = const { Cell::new(None) };
    static HOVER: Cell<Option<Part>> = const { Cell::new(None) };
    static HELD: Cell<Option<(Part, Point<Pixels>)>> = const { Cell::new(None) };
    static CONTENT_BOTTOM: Cell<f32> = const { Cell::new(0.) };
    #[cfg(test)]
    static TEST_LAYOUT: Cell<Option<WindowButtonLayout>> = const { Cell::new(None) };
}

pub fn set_content_inset_bottom(bottom: f32) {
    CONTENT_BOTTOM.set(bottom);
}

#[ffi_export]
pub fn loom_host_content_inset_bottom() -> f32 {
    CONTENT_BOTTOM.get()
}

pub fn swap(kept: &mut Kept) {
    kept.shape = SHAPE.replace(kept.shape);
    kept.asked = ASKED.replace(kept.asked);
    TITLE_TEXT.with_borrow_mut(|title| std::mem::swap(title, &mut kept.title));
    kept.color = COLOR.replace(kept.color);
    kept.caption = CAPTION.replace(kept.caption);
    kept.hover = HOVER.replace(kept.hover);
    kept.held = HELD.replace(kept.held);
}

fn shape(decorations: Decorations, maximized: bool, fullscreen: bool, bare: bool) -> Option<Shape> {
    match decorations {
        _ if fullscreen => None,
        Decorations::Client { tiling } => Some(Shape { tiling, maximized, bare }),
        Decorations::Server => bare.then_some(Shape { tiling: Tiling::default(), maximized, bare }),
    }
}

pub fn begin(window: &Window) {
    let bare = cfg!(any(test, not(target_os = "macos"))) && wm::is_bare(panes::current());
    SHAPE.set(shape(window.window_decorations(), window.is_maximized(), window.is_fullscreen(), bare));
    ASKED.set(false);
}

#[ffi_export]
pub fn loom_host_frame_inset(title: char_p::Ref<'_>, color: u32) -> f32 {
    ASKED.set(true);
    TITLE_TEXT.with_borrow_mut(|shown| {
        if shown.as_ref() != title.to_str() {
            *shown = title.to_str().to_owned().into();
        }
    });
    COLOR.set(color);
    SHAPE.get().filter(|shape| !shape.bare).map_or(0., |_| BAR)
}

fn shown() -> Option<Shape> {
    SHAPE.get().filter(|shape| shape.bare || ASKED.get())
}

fn edge(position: Point<Pixels>, extent: gpui::Size<Pixels>, shape: Shape) -> Option<ResizeEdge> {
    if shape.maximized {
        return None;
    }
    let (x, y, width, height) = (f32::from(position.x), f32::from(position.y), f32::from(extent.width), f32::from(extent.height));
    let free = shape.tiling;
    let reach = |first: bool, second: bool| if first || second { CORNER } else { GRIP };
    let (at_left, at_right, at_top, at_bottom) = (x < GRIP, x >= width - GRIP, y < GRIP, y >= height - GRIP);
    let left = !free.left && x < reach(at_top, at_bottom);
    let right = !free.right && x >= width - reach(at_top, at_bottom);
    let top = !free.top && y < reach(at_left, at_right);
    let bottom = !free.bottom && y >= height - reach(at_left, at_right);
    match (left, right, top, bottom) {
        (true, _, true, _) => Some(ResizeEdge::TopLeft),
        (_, true, true, _) => Some(ResizeEdge::TopRight),
        (true, _, _, true) => Some(ResizeEdge::BottomLeft),
        (_, true, _, true) => Some(ResizeEdge::BottomRight),
        (true, ..) => Some(ResizeEdge::Left),
        (_, true, ..) => Some(ResizeEdge::Right),
        (_, _, true, _) => Some(ResizeEdge::Top),
        (.., true) => Some(ResizeEdge::Bottom),
        _ => None,
    }
}

fn buttons(width: Pixels, layout: WindowButtonLayout) -> impl Iterator<Item = (WindowButton, Bounds<Pixels>)> {
    let place = move |button, x: f32| (button, Bounds::new(point(px(x), px((BAR - BUTTON) / 2.)), size(px(BUTTON), px(BUTTON))));
    let right: Vec<_> = layout.right.into_iter().flatten().collect();
    let start = f32::from(width) - MARGIN - BUTTON - STEP * right.len().saturating_sub(1) as f32;
    let left = layout.left.into_iter().flatten().enumerate().map(move |(i, button)| place(button, MARGIN + STEP * i as f32));
    left.chain(right.into_iter().enumerate().map(move |(i, button)| place(button, start + STEP * i as f32)))
}

fn part(position: Point<Pixels>, extent: gpui::Size<Pixels>, shape: Shape, layout: WindowButtonLayout) -> Option<Part> {
    if shape.bare {
        return edge(position, extent, shape).map(Part::Edge);
    }
    if let Some((button, _)) = (position.y < px(BAR)).then(|| buttons(extent.width, layout).find(|(_, bounds)| bounds.contains(&position))).flatten() {
        return Some(Part::Button(button));
    }
    if let Some(edge) = edge(position, extent, shape) {
        return Some(Part::Edge(edge));
    }
    (position.y < px(BAR)).then_some(Part::Bar)
}

fn layout(cx: &App) -> WindowButtonLayout {
    #[cfg(test)]
    if let Some(layout) = TEST_LAYOUT.get() {
        return layout;
    }
    cx.button_layout().unwrap_or(WindowButtonLayout { left: [None; 3], right: [Some(WindowButton::Close), None, None] })
}

fn found(position: Point<Pixels>, window: &Window, cx: &App) -> Option<Part> {
    part(position, window.viewport_size(), shown()?, layout(cx))
}

pub fn press(position: Point<Pixels>, button: MouseButton, clicks: usize, window: &mut Window, cx: &mut App) -> bool {
    let Some(part) = found(position, window, cx) else { return false };
    match (part, button) {
        (Part::Edge(edge), MouseButton::Left) => carry::resize(edge, window, cx),
        (Part::Bar, MouseButton::Left) if clicks == 2 => window.zoom_window(),
        (Part::Bar, MouseButton::Right) => window.show_window_menu(position),
        (Part::Bar | Part::Button(_), MouseButton::Left) => HELD.set(Some((part, position))),
        _ => {}
    }
    true
}

pub fn covers(position: Point<Pixels>, window: &Window, cx: &App) -> bool {
    found(position, window, cx).is_some()
}

pub fn moved(position: Point<Pixels>, held: bool, window: &mut Window, cx: &mut App) -> bool {
    if let Some((part, from)) = HELD.get() {
        if !held {
            HELD.set(None);
        } else if part == Part::Bar && (f32::from(position.x - from.x).abs() > DRAG || f32::from(position.y - from.y).abs() > DRAG) {
            HELD.set(None);
            window.start_window_move();
        }
    }
    let part = (!held || HELD.get().is_some()).then(|| found(position, window, cx)).flatten();
    hover(part, window, cx);
    part.is_some() || HELD.get().is_some()
}

fn hover(part: Option<Part>, window: &mut Window, cx: &mut App) {
    let previous = HOVER.replace(part);
    if previous == part {
        return;
    }
    window::refresh_cursor(window, cx);
    if part.is_some() {
        window::left(window, cx);
    }
}

pub fn release(position: Point<Pixels>, window: &mut Window, cx: &mut App) -> bool {
    let Some((part, _)) = HELD.take() else { return false };
    if let Part::Button(button) = part
        && found(position, window, cx) == Some(part)
    {
        match button {
            WindowButton::Close => window::close(window, cx),
            WindowButton::Minimize => window.minimize_window(),
            WindowButton::Maximize => window.zoom_window(),
        }
    }
    true
}

pub fn exited(window: &mut Window, cx: &mut App) {
    hover(None, window, cx);
}

fn cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

fn ink(color: u32) -> (Hsla, Hsla) {
    let background = if color & 0xff == 0 { rgba(0xffffffff) } else { rgba(color | 0xff) };
    let Rgba { r, g, b, .. } = background;
    let text = if 0.299 * r + 0.587 * g + 0.114 * b > 0.5 { rgba(0x000000ff) } else { rgba(0xffffffff) };
    (background.into(), text.into())
}

pub fn fill_below(content: Bounds<Pixels>, window: &mut Window) {
    let below = Bounds::from_corners(content.bottom_left(), window.viewport_size().into());
    if !below.is_empty() {
        window.paint_quad(fill(below, ink(COLOR.get()).0));
    }
}

pub fn show_cursor(window: &mut Window) {
    if shown().is_some() && let Some(part) = HOVER.get() {
        window.set_window_cursor_style(if let Part::Edge(edge) = part { cursor(edge) } else { CursorStyle::Arrow });
    }
}

#[cfg(any(test, target_os = "windows"))]
fn new_caption(appearance: WindowAppearance) -> Option<([u8; 3], bool)> {
    let (color, caption) = (COLOR.get(), Some((COLOR.get(), appearance)));
    let [red, green, blue, _] = color.to_be_bytes();
    (ASKED.get() && color & 0xff != 0 && CAPTION.replace(caption) != caption).then_some(([red, green, blue], ink(color).1.l > 0.5))
}

#[cfg(target_os = "windows")]
fn paint_caption(window: &Window) {
    let Some((color, is_dark)) = new_caption(window.appearance()) else { return };
    let _ = loom_win32_shell::caption::paint(super::window_handle::loom_window_handle(panes::current()), color, is_dark);
}

pub fn paint(window: &mut Window, cx: &mut App) {
    #[cfg(target_os = "windows")]
    paint_caption(window);
    let Some(shape) = shown() else { return };
    if shape.bare {
        return;
    }
    let extent = window.viewport_size();
    let (background, text) = ink(COLOR.get());
    let faint = text.opacity(0.14);
    window.paint_quad(fill(Bounds::new(point(px(0.), px(0.)), size(extent.width, px(BAR))), background));
    window.paint_quad(fill(Bounds::new(point(px(0.), px(BAR - 1.)), size(extent.width, px(1.))), faint));
    if !shape.maximized {
        window.paint_quad(outline(Bounds::new(point(px(0.), px(0.)), extent), faint, BorderStyle::Solid));
    }
    let ink = if window.is_window_active() { text } else { text.opacity(0.5) };
    let layout = layout(cx);
    let reserved = |side: [Option<WindowButton>; 3]| MARGIN + STEP * side.iter().flatten().count() as f32;
    let side = reserved(layout.left).max(reserved(layout.right));
    let title = TITLE_TEXT.with_borrow(Clone::clone);
    let room = px(f32::from(extent.width) - 2. * side);
    if !title.is_empty() && room >= px(2. * TITLE) {
        let mut face = font(".SystemUIFont");
        face.weight = gpui::FontWeight::BOLD;
        let run = TextRun { len: title.len(), font: face.clone(), color: ink, background_color: None, underline: None, strikethrough: None };
        let mut wrapper = window.text_system().line_wrapper(face, px(TITLE));
        let (title, runs) = wrapper.truncate_line(title, room, "\u{2026}", std::slice::from_ref(&run), TruncateFrom::End);
        let line = window.text_system().shape_line(title, px(TITLE), &runs, None);
        let origin = point((extent.width - line.width) / 2., px((BAR - 20.) / 2.));
        line.paint(origin, px(20.), TextAlign::Left, None, window, cx).ok();
    }
    let hover = HOVER.get();
    for (button, bounds) in buttons(extent.width, layout) {
        let strength = if hover == Some(Part::Button(button)) { 0.2 } else { 0.08 };
        window.paint_quad(fill(bounds, text.opacity(strength)).corner_radii(px(BUTTON / 2.)));
        let center = bounds.center();
        let at = |x: f32, y: f32| point(center.x + px(x), center.y + px(y));
        let mut path = PathBuilder::stroke(px(1.5));
        match button {
            WindowButton::Close => {
                path.move_to(at(-4., -4.));
                path.line_to(at(4., 4.));
                path.move_to(at(4., -4.));
                path.line_to(at(-4., 4.));
            }
            WindowButton::Minimize => {
                path.move_to(at(-4., 4.));
                path.line_to(at(4., 4.));
            }
            WindowButton::Maximize => {
                let half = if shape.maximized { 3. } else { 4. };
                path.move_to(at(-half, -half));
                path.line_to(at(half, -half));
                path.line_to(at(half, half));
                path.line_to(at(-half, half));
                path.line_to(at(-half, -half));
            }
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, ink);
        }
    }
}

#[cfg(all(test, feature = "capture"))]
mod button_tests;

#[cfg(test)]
mod tests {
    use super::*;

    const EXTENT: gpui::Size<Pixels> = gpui::Size { width: px(900.), height: px(640.) };

    const EDGES: [(f32, f32, ResizeEdge); 8] = [
        (2., 300., ResizeEdge::Left),
        (897., 300., ResizeEdge::Right),
        (450., 2., ResizeEdge::Top),
        (450., 637., ResizeEdge::Bottom),
        (2., 2., ResizeEdge::TopLeft),
        (897., 8., ResizeEdge::TopRight),
        (8., 637., ResizeEdge::BottomLeft),
        (888., 637., ResizeEdge::BottomRight),
    ];

    fn free() -> Shape {
        Shape { tiling: Tiling::default(), maximized: false, bare: false }
    }

    fn close_only() -> WindowButtonLayout {
        WindowButtonLayout { left: [None; 3], right: [Some(WindowButton::Close), None, None] }
    }

    fn at(x: f32, y: f32, shape: Shape) -> Option<Part> {
        part(point(px(x), px(y)), EXTENT, shape, close_only())
    }

    #[test]
    fn only_a_window_that_draws_its_own_frame_has_a_bar_outside_full_screen() {
        let client = Decorations::Client { tiling: Tiling::default() };
        assert_eq!(shape(client, false, false, false), Some(free()));
        assert_eq!(shape(client, true, false, false), Some(Shape { maximized: true, ..free() }));
        assert_eq!(shape(client, false, true, false), None);
        assert_eq!(shape(Decorations::Server, false, false, false), None);
    }

    #[test]
    fn a_window_without_a_border_has_edges_and_no_bar_with_any_window_manager() {
        let bare = Shape { bare: true, ..free() };
        for decorations in [Decorations::Client { tiling: Tiling::default() }, Decorations::Server] {
            assert_eq!(shape(decorations, false, false, true), Some(bare));
            assert_eq!(shape(decorations, false, true, true), None);
        }
        for (x, y, edge) in EDGES {
            assert_eq!(at(x, y, bare), Some(Part::Edge(edge)), "{x} {y}");
        }
        for (x, y) in [(450., 20.), (882., 18.), (450., 300.)] {
            assert_eq!(at(x, y, bare), None, "{x} {y}");
        }
        SHAPE.set(Some(bare));
        assert_eq!(loom_host_frame_inset(char_p::new("Film").as_ref(), 0), 0.);
        SHAPE.set(None);
    }

    #[test]
    fn the_system_is_told_the_colour_of_the_page_once_and_again_after_a_change() {
        use WindowAppearance::{Dark, Light};
        let pages = [(0, Light), (0xffffffff, Light), (0xffffffff, Light), (0x1c1c1dff, Light), (0x1c1c1dff, Dark), (0, Dark)];
        let told = pages.map(|(color, appearance)| {
            loom_host_frame_inset(char_p::new("Film").as_ref(), color);
            new_caption(appearance)
        });
        let (light, dark) = (Some(([0xff; 3], false)), Some(([0x1c, 0x1c, 0x1d], true)));
        assert_eq!(told, [None, light, None, dark, dark, None]);
        ASKED.set(false);
        COLOR.set(0xffffffff);
        assert_eq!(new_caption(Light), None);
    }

    #[cfg(all(feature = "capture", target_os = "windows"))]
    #[test]
    fn a_window_opens_without_an_icon_and_a_name_in_its_title_bar() {
        use super::super::window_handle::loom_window_handle;
        use gpui::{TitlebarOptions, WindowBounds, WindowOptions};
        use loom_win32_shell::screen_share::{in_physical_pixels, window_area, window_picture};
        use std::{collections::BTreeSet, time::Duration};
        thread_local! {
            static SHADES: RefCell<BTreeSet<[u8; 3]>> = RefCell::default();
        }
        extern "C" fn page(_: f32, _: f32, _: f32, _: f64) {
            loom_host_frame_inset(char_p::new("Film").as_ref(), 0x17212bff);
        }
        extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
        extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool) {}
        extern "C" fn key(_: u32, _: u32, _: u32) {}
        fn left_of_the_bar() -> BTreeSet<[u8; 3]> {
            let window = loom_window_handle(panes::current());
            let picture = in_physical_pixels(|| window_area(window).and_then(|area| window_picture(window, area, area.size(), false))).unwrap_or_default();
            let places = (16..24).flat_map(|y| (24..200).map(move |x| (y, x))).map(|(y, x)| (y * picture.width + x) as usize * 4);
            places.filter_map(|at| picture.pixels.get(at..at + 3)?.try_into().ok()).collect()
        }
        window::install_hooks(page, mouse, scroll, key);
        gpui_platform::application().run(|cx| {
            let bounds = Bounds::new(point(px(40.), px(40.)), size(px(640.), px(200.)));
            let titlebar = Some(TitlebarOptions { title: Some("Film".into()), ..Default::default() });
            let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), titlebar, focus: false, ..Default::default() };
            let window = cx.open_window(options, window::screen);
            cx.spawn(async move |cx| {
                if window.await.is_ok() {
                    for _ in 0..40 {
                        cx.background_executor().timer(Duration::from_millis(50)).await;
                        SHADES.set(left_of_the_bar());
                        if SHADES.with_borrow(|shades| shades.len() == 1 && !shades.contains(&[0; 3])) {
                            break;
                        }
                    }
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        let shades = SHADES.take();
        assert!(shades.len() < 2, "{shades:x?}");
    }

    #[test]
    fn edges_and_corners_resize_and_the_rest_of_the_bar_moves() {
        for (x, y, edge) in EDGES {
            assert_eq!(at(x, y, free()), Some(Part::Edge(edge)), "{x} {y}");
        }
        assert_eq!(at(450., 20., free()), Some(Part::Bar));
        assert_eq!(at(450., 36., free()), None);
        assert_eq!(at(894., 300., free()), None);
    }

    #[test]
    fn a_maximized_window_keeps_its_bar_and_button_and_resizes_nowhere() {
        let shape = Shape { maximized: true, ..free() };
        assert_eq!(at(2., 2., shape), Some(Part::Bar));
        assert_eq!(at(2., 300., shape), None);
        assert_eq!(at(882., 18., shape), Some(Part::Button(WindowButton::Close)));
    }

    #[test]
    fn a_tiled_window_resizes_only_at_its_free_edges() {
        let shape = Shape { tiling: Tiling { top: true, left: true, bottom: true, right: false }, ..free() };
        assert_eq!(at(897., 300., shape), Some(Part::Edge(ResizeEdge::Right)));
        assert_eq!(at(897., 2., shape), Some(Part::Edge(ResizeEdge::Right)));
        assert_eq!(at(2., 300., shape), None);
        assert_eq!(at(450., 2., shape), Some(Part::Bar));
    }

    #[test]
    fn buttons_stand_on_the_sides_the_settings_name() {
        let layout = WindowButtonLayout {
            left: [Some(WindowButton::Close), None, None],
            right: [Some(WindowButton::Minimize), Some(WindowButton::Maximize), None],
        };
        let places: Vec<_> = buttons(px(900.), layout).map(|(button, bounds)| (button, f32::from(bounds.origin.x))).collect();
        assert_eq!(places, [(WindowButton::Close, 6.), (WindowButton::Minimize, 834.), (WindowButton::Maximize, 870.)]);
        let narrow: Vec<_> = buttons(px(100.), layout).map(|(_, bounds)| f32::from(bounds.right())).collect();
        assert_eq!(narrow, [30., 58., 94.]);
    }

    #[cfg(feature = "capture")]
    extern "C" fn page(_: f32, _: f32, _: f32, _: f64) {
        crate::desktop::stage::loom_cursor(1);
    }

    #[cfg(feature = "capture")]
    extern "C" fn page_under_the_bar(width: f32, height: f32, scale: f32, time: f64) {
        SHAPE.set(Some(free()));
        loom_host_frame_inset(char_p::new("Film").as_ref(), 0);
        page(width, height, scale, time);
    }

    #[cfg(feature = "capture")]
    fn window_with_its_frame(page: extern "C" fn(f32, f32, f32, f64), bounds: gpui::WindowBounds, body: impl FnOnce(&mut gpui::VisualTestContext, &dyn Fn(Option<Point<Pixels>>, &mut gpui::VisualTestContext) -> String)) {
        use crate::desktop::media;
        use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowOptions};
        extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
        extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool) {}
        extern "C" fn key(_: u32, _: u32, _: u32) {}
        let _guard = media::tests::exclusive();
        window::install_hooks(page, mouse, scroll, key);
        wm::loom_host_bare_window(0);
        let cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let opening = cx.update(|cx| cx.open_window(WindowOptions { window_bounds: Some(bounds), ..Default::default() }, window::screen));
        cx.run_until_parked();
        let handle = cx.foreground_executor().block_on(opening).unwrap();
        let mut cx = VisualTestContext::from_window(handle.into(), &cx);
        body(&mut cx, &|position, cx| {
            if let Some(position) = position {
                cx.simulate_mouse_move(position, None, Modifiers::default());
            }
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.cx.update(|cx| cx.debug_state()["windows"][0]["cursor_style"].as_str().unwrap_or_default().to_owned())
        });
        panes::closed(0);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        SHAPE.set(None);
        ASKED.set(false);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn the_bar_and_its_buttons_show_an_ordinary_arrow_and_the_edge_above_them_its_own() {
        window_with_its_frame(page_under_the_bar, gpui::WindowBounds::Windowed(Bounds::new(Point::default(), EXTENT)), |cx, cursor_at| {
            let mut places: Vec<_> = cx.update(|_, cx| buttons(EXTENT.width, layout(cx)).map(|(_, bounds)| bounds.center()).collect());
            assert!(!places.is_empty());
            places.push(point(px(450.), px(20.)));
            for place in places {
                assert_eq!(cursor_at(Some(place), cx), "Arrow", "{place:?}");
                assert_eq!(cursor_at(Some(point(place.x, px(2.))), cx), "ResizeUpDown", "{place:?}");
                assert_eq!(cursor_at(Some(EXTENT.center()), cx), "PointingHand", "{place:?}");
            }
        });
    }

    #[cfg(feature = "capture")]
    #[test]
    fn an_edge_that_resizes_shows_its_arrows_over_the_cursor_of_the_page() {
        window_with_its_frame(page, gpui::WindowBounds::Windowed(Bounds::new(Point::default(), EXTENT)), |cx, cursor_at| {
            for (x, y, edge) in EDGES {
                assert_eq!(cursor_at(Some(point(px(x), px(y))), cx), format!("{:?}", cursor(edge)), "{edge:?}");
                assert_eq!(cursor_at(Some(EXTENT.center()), cx), "PointingHand", "{edge:?}");
            }
        });
    }

    #[cfg(feature = "capture")]
    #[test]
    fn nothing_repaints_the_page_as_the_pointer_crosses_the_frame() {
        use crate::desktop::stage;
        use gpui::{Modifiers, MouseExitEvent, RequestFrameOptions};
        extern "C" fn still(w: f32, h: f32, scale: f32, time: f64) {
            page_under_the_bar(w, h, scale, time);
            stage::loom_quad(25., 55., 65., 78., 3., 3., 3., 3., 0x3390ecff, 0., 0);
        }

        window_with_its_frame(still, gpui::WindowBounds::Windowed(Bounds::new(Point::default(), EXTENT)), |cx, cursor_at| {
            let close = cx.update(|_, cx| buttons(EXTENT.width, layout(cx))
                .find(|(button, _)| *button == WindowButton::Close).unwrap().1.center());
            let at = |x, y| Some(point(px(x), px(y)));
            assert_eq!(cursor_at(Some(EXTENT.center()), cx), "PointingHand");
            let quads = |cx: &mut gpui::VisualTestContext| cx.update(|window, _|
                window.painted_quads().into_iter().map(|q| (q.bounds, q.background)).collect::<Vec<_>>());
            let plain = quads(cx);
            for (position, cursor, hot) in [
                (at(450., 20.), "Arrow", false),
                (at(450., 2.), "ResizeUpDown", false),
                (at(2., 2.), "ResizeUpLeftDownRight", false),
                (at(2., 300.), "ResizeLeftRight", false),
                (Some(EXTENT.center()), "PointingHand", false),
                (at(2., 300.), "ResizeLeftRight", false),
                (None, "PointingHand", false),
                (Some(close), "Arrow", true),
                (at(450., 20.), "Arrow", false),
                (Some(close), "Arrow", true),
                (None, "PointingHand", false),
            ] {
                let painted = stage::painted_items();
                if let Some(point) = position {
                    cx.simulate_mouse_move(point, None, Modifiers::default());
                } else {
                    cx.simulate_event(MouseExitEvent { position: point(px(-1.), px(-1.)), ..Default::default() });
                }
                if position == at(450., 2.) {
                    let mut other = Kept::default();
                    swap(&mut other);
                    cx.update(|window, _| begin(window));
                    SHAPE.set(Some(free()));
                    assert!(shown().is_none());
                    swap(&mut other);
                }
                cx.platform_window().simulate_frame_request(RequestFrameOptions { bypass_inactive_throttling: true, ..Default::default() });
                cx.cx.run_until_parked();
                assert_eq!(cx.cx.update(|cx| cx.debug_state()["windows"][0]["cursor_style"].clone()), cursor, "{position:?}");
                assert_eq!(quads(cx) != plain, hot, "{position:?}");
                assert_eq!(stage::painted_items(), painted, "{position:?}");
            }
        });
    }

    #[cfg(feature = "capture")]
    #[test]
    fn the_close_button_asks_first_and_leaves_a_window_that_refuses() {
        thread_local! {
            static ASKS: RefCell<Vec<u32>> = RefCell::default();
        }
        extern "C" fn refuses(id: u32) -> bool {
            ASKS.with_borrow_mut(|asks| asks.push(id));
            false
        }
        extern "C" fn agrees(_: u32) -> bool {
            true
        }
        panes::loom_host_on_close(refuses);
        window_with_its_frame(page_under_the_bar, gpui::WindowBounds::Windowed(Bounds::new(Point::default(), EXTENT)), |cx, cursor_at| {
            let close = cx.update(|_, cx| buttons(EXTENT.width, layout(cx)).find(|(button, _)| *button == WindowButton::Close).map(|(_, bounds)| bounds.center()));
            let close = close.unwrap();
            cursor_at(Some(close), cx);
            cx.simulate_click(close, gpui::Modifiers::default());
            assert_eq!(ASKS.take(), [0]);
            assert_eq!(cx.cx.update(|cx| cx.windows().len()), 1);
        });
        panes::loom_host_on_close(agrees);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_window_that_opens_full_screen_shows_arrows_only_after_it_leaves() {
        window_with_its_frame(page, gpui::WindowBounds::Fullscreen(Bounds::new(Point::default(), EXTENT)), |cx, cursor_at| {
            let extent = cx.update(|window, _| window.viewport_size());
            for (x, y, edge) in EDGES {
                let place = point(extent.width * (x / 900.), extent.height * (y / 640.));
                assert_eq!(cursor_at(Some(place), cx), "PointingHand", "{edge:?}");
            }
            for expected in ["ResizeUpLeftDownRight", "PointingHand"] {
                cx.update(|window, _| window.toggle_fullscreen());
                cx.run_until_parked();
                assert_eq!(cursor_at(None, cx), "PointingHand");
                assert_eq!(cursor_at(Some(point(px(2.), px(2.))), cx), expected);
            }
        });
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_finger_on_the_frame_is_not_offered_to_the_screen() {
        use crate::desktop::{media, touch::loom_host_on_finger, window::screen_view};
        use gpui::{AppContext, PlatformInput, TestAppContext, TouchEvent, TouchPhase};
        thread_local! {
            static OFFERED: RefCell<Vec<f32>> = RefCell::default();
        }
        extern "C" fn offered(_: u32, _: f32, y: f32) -> bool {
            OFFERED.with_borrow_mut(|offered| offered.push(y));
            true
        }
        extern "C" fn nothing(_: u32, _: f32, _: f32) -> bool {
            false
        }
        let _guard = media::tests::exclusive();
        loom_host_on_finger(offered);
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let handle = cx.open_window(size(px(480.), px(320.)), screen_view);
        cx.update_window(handle.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            SHAPE.set(Some(free()));
            ASKED.set(true);
            for (y, phase) in [(20., TouchPhase::Started), (20., TouchPhase::Ended), (100., TouchPhase::Started)] {
                let event = TouchEvent { phase, position: point(px(240.), px(y)), ..Default::default() };
                window.dispatch_event(PlatformInput::Touch(event), cx);
            }
        })
        .unwrap();
        loom_host_on_finger(nothing);
        SHAPE.set(None);
        ASKED.set(false);
        assert_eq!(OFFERED.take(), [100.]);
    }
}
