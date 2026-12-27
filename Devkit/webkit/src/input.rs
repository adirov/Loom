use gdk::{Event, EventType, ModifierType, prelude::*};
use glib::translate::{IntoGlib, ToGlibPtr};
use gtk::prelude::*;
use serde_json::Value;
use webkit2gtk::{WebView, WebViewExt};

pub fn number(value: &Value, name: &str) -> f64 {
    value[name].as_f64().filter(|number| number.is_finite()).unwrap_or(0.0)
}

fn held(value: &Value) -> ModifierType {
    let bits = value["modifiers"].as_u64().unwrap_or(0);
    let mut held = ModifierType::empty();
    for (bit, kind) in [(1, ModifierType::SHIFT_MASK), (2, ModifierType::CONTROL_MASK), (4, ModifierType::MOD1_MASK), (8, ModifierType::SUPER_MASK)] {
        if bits & bit != 0 {
            held |= kind;
        }
    }
    held
}

fn now() -> u32 {
    (glib::monotonic_time() / 1000) as u32
}

fn seat(view: &WebView) -> Option<gdk::Seat> {
    WidgetExt::display(view).default_seat()
}

fn send(view: &WebView, mut event: Event, keyboard: bool) {
    let device = seat(view).and_then(|seat| if keyboard { seat.keyboard() } else { seat.pointer() });
    event.set_device(device.as_ref());
    gtk::main_do_event(&mut event);
}

pub fn pointer(view: &WebView, value: &Value) {
    let Some(window) = WidgetExt::window(view) else { return };
    let (x, y, kind) = (number(value, "x"), number(value, "y"), value["kind"].as_u64().unwrap_or(0));
    let button = value["button"].as_u64().unwrap_or(1).clamp(1, 9) as u32;
    let pressed = if button <= 3 { [ModifierType::BUTTON1_MASK, ModifierType::BUTTON2_MASK, ModifierType::BUTTON3_MASK][button as usize - 1] } else { ModifierType::empty() };
    let state = held(value) | if kind == 2 || kind == 0 && value["held"] == true { pressed } else { ModifierType::empty() };
    if kind == 0 {
        let Ok(mut event) = Event::new(EventType::MotionNotify).downcast::<gdk::EventMotion>() else { return };
        let raw = event.as_mut();
        raw.window = window.to_glib_full();
        (raw.x, raw.y, raw.x_root, raw.y_root, raw.time, raw.state) = (x, y, x, y, now(), state.into_glib());
        return send(view, (*event).clone(), false);
    }
    if kind == 3 {
        let Ok(mut event) = Event::new(EventType::LeaveNotify).downcast::<gdk::EventCrossing>() else { return };
        let raw = event.as_mut();
        raw.window = window.to_glib_full();
        (raw.x, raw.y, raw.x_root, raw.y_root, raw.time) = (-1.0, -1.0, -1.0, -1.0, now());
        return send(view, (*event).clone(), false);
    }
    let clicks = value["clicks"].as_u64().unwrap_or(1);
    let kinds: &[EventType] = match (kind, clicks) {
        (2, _) => &[EventType::ButtonRelease],
        (_, 2) => &[EventType::ButtonPress, EventType::DoubleButtonPress],
        (_, 3) => &[EventType::ButtonPress, EventType::TripleButtonPress],
        _ => &[EventType::ButtonPress],
    };
    for kind in kinds {
        let Ok(mut event) = Event::new(*kind).downcast::<gdk::EventButton>() else { return };
        let raw = event.as_mut();
        raw.window = window.to_glib_full();
        (raw.x, raw.y, raw.x_root, raw.y_root, raw.time, raw.state, raw.button) = (x, y, x, y, now(), state.into_glib(), button);
        send(view, (*event).clone(), false);
    }
}

pub fn wheel(view: &WebView, value: &Value) {
    let Some(window) = WidgetExt::window(view) else { return };
    let Ok(mut event) = Event::new(EventType::Scroll).downcast::<gdk::EventScroll>() else { return };
    let raw = event.as_mut();
    raw.window = window.to_glib_full();
    raw.direction = gdk::ScrollDirection::Smooth.into_glib();
    (raw.x, raw.y, raw.x_root, raw.y_root) = (number(value, "x"), number(value, "y"), number(value, "x"), number(value, "y"));
    (raw.delta_x, raw.delta_y, raw.time, raw.state) = (number(value, "dx"), number(value, "dy"), now(), held(value).into_glib());
    send(view, (*event).clone(), false);
}

pub fn named(name: &str) -> Option<gdk::keys::Key> {
    use gdk::keys::constants::*;
    Some(match name {
        "backspace" => BackSpace,
        "delete" => Delete,
        "down" => Down,
        "end" => End,
        "enter" => Return,
        "escape" => Escape,
        "home" => Home,
        "insert" => Insert,
        "left" => Left,
        "pagedown" => Page_Down,
        "pageup" => Page_Up,
        "right" => Right,
        "space" => space,
        "tab" => Tab,
        "up" => Up,
        _ => {
            let mut letters = name.chars();
            match (letters.next(), letters.next(), name.strip_prefix('f').and_then(|digits| digits.parse::<u32>().ok())) {
                (_, _, Some(digit @ 1..=12)) => gdk::keys::Key::from(*F1 + digit - 1),
                (Some(letter), None, _) => gdk::keys::Key::from_unicode(letter),
                _ => return None,
            }
        }
    })
}

pub fn key(view: &WebView, value: &Value) {
    let Some(window) = WidgetExt::window(view) else { return };
    let state = held(value);
    let shortcut = state.intersects(ModifierType::CONTROL_MASK | ModifierType::SUPER_MASK);
    let name = value["key"].as_str().unwrap_or("");
    let text = value["text"].as_str().filter(|text| !shortcut && !text.chars().any(char::is_control)).unwrap_or("");
    let keys: Vec<gdk::keys::Key> = if text.is_empty() { named(name).into_iter().collect() } else { text.chars().map(gdk::keys::Key::from_unicode).collect() };
    let kind = if value["down"] == true { EventType::KeyPress } else { EventType::KeyRelease };
    for pressed in keys {
        let Ok(mut event) = Event::new(kind).downcast::<gdk::EventKey>() else { return };
        let codes = gdk::Keymap::for_display(&WidgetExt::display(view)).map(|keymap| keymap.entries_for_keyval(*pressed)).unwrap_or_default();
        let raw = event.as_mut();
        raw.window = window.to_glib_full();
        (raw.keyval, raw.state, raw.time) = (*pressed, state.into_glib(), now());
        raw.hardware_keycode = codes.first().map_or(0, |code| code.keycode() as u16);
        send(view, (*event).clone(), true);
    }
}

pub fn step(event: &gdk::EventKey) -> Option<&'static str> {
    let held = event.state() & (ModifierType::SHIFT_MASK | ModifierType::CONTROL_MASK | ModifierType::MOD1_MASK | ModifierType::SUPER_MASK);
    if held - ModifierType::SHIFT_MASK != ModifierType::CONTROL_MASK {
        return None;
    }
    match (event.keyval().to_unicode()?.to_ascii_lowercase(), held.contains(ModifierType::SHIFT_MASK)) {
        ('z', false) => Some("Undo"),
        ('z', true) | ('y', false) => Some("Redo"),
        _ => None,
    }
}

pub fn commit(view: &WebView, text: &str) {
    if let Some(context) = view.input_method_context() {
        context.emit_by_name::<()>("committed", &[&text]);
    }
}

pub fn focus(view: &WebView, focused: bool) {
    let Some(window) = WidgetExt::window(view) else { return };
    let Ok(mut event) = Event::new(EventType::FocusChange).downcast::<gdk::EventFocus>() else { return };
    let raw = event.as_mut();
    raw.window = window.to_glib_full();
    raw.in_ = focused.into();
    if focused {
        view.grab_focus();
    }
    view.event(&event);
}
