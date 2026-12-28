use crate::{activity, keys, signal};
use android_activity::{
    AndroidApp, InputStatus,
    input::{Axis, InputEvent, KeyAction, KeyEvent, KeyMapChar, Keycode, MotionAction, MotionEvent},
};
use gpui::{Keystroke, Modifiers, PlatformInput, ScrollDelta, ScrollEvent, ScrollSource, TouchEvent, TouchId, TouchPhase, point};

pub enum Received {
    Input(PlatformInput),
    Key { stroke: Keystroke, pressed: bool, held: bool },
    Modifiers(Modifiers),
    Back,
}

fn touches(event: &MotionEvent<'_>, received: &mut Vec<Received>) {
    let phase = match event.action() {
        MotionAction::Down | MotionAction::PointerDown => TouchPhase::Started,
        MotionAction::Move => TouchPhase::Moved,
        MotionAction::Up | MotionAction::PointerUp => TouchPhase::Ended,
        MotionAction::Cancel => TouchPhase::Cancelled,
        MotionAction::Scroll => return wheel(event, received),
        _ => return,
    };
    let is_whole = matches!(phase, TouchPhase::Moved | TouchPhase::Cancelled);
    let timestamp = signal::instant(event.event_time());
    for pointer in event.pointers().filter(|pointer| is_whole || pointer.pointer_index() == event.pointer_index()) {
        received.push(Received::Input(PlatformInput::Touch(TouchEvent {
            id: TouchId(pointer.pointer_id() as u64),
            phase,
            position: activity::in_window(pointer.x(), pointer.y()),
            predicted_position: None,
            force: None,
            timestamp,
        })));
    }
}

fn wheel(event: &MotionEvent<'_>, received: &mut Vec<Received>) {
    let Some(pointer) = event.pointers().next() else { return };
    received.push(Received::Input(PlatformInput::Scroll(ScrollEvent {
        position: activity::in_window(pointer.x(), pointer.y()),
        delta: ScrollDelta::Lines(point(pointer.axis_value(Axis::Hscroll), pointer.axis_value(Axis::Vscroll))),
        modifiers: keys::modifiers(event.meta_state()),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    })));
}

fn typed(app: &AndroidApp, event: &KeyEvent<'_>) -> Option<String> {
    let map = app.device_key_character_map(event.device_id()).ok()?;
    match map.get(event.key_code(), event.meta_state()).ok()? {
        KeyMapChar::Unicode(c) if !c.is_control() => Some(c.to_string()),
        _ => None,
    }
}

fn key(app: &AndroidApp, event: &KeyEvent<'_>, received: &mut Vec<Received>) -> InputStatus {
    let pressed = match event.action() {
        KeyAction::Down => true,
        KeyAction::Up => false,
        _ => return InputStatus::Unhandled,
    };
    let modifiers = keys::modifiers(event.meta_state());
    match event.key_code() {
        Keycode::Back => {
            if !pressed {
                received.push(Received::Back);
            }
            return InputStatus::Handled;
        }
        Keycode::ShiftLeft | Keycode::ShiftRight | Keycode::CtrlLeft | Keycode::CtrlRight | Keycode::AltLeft | Keycode::AltRight | Keycode::MetaLeft | Keycode::MetaRight => {
            received.push(Received::Modifiers(modifiers));
            return InputStatus::Handled;
        }
        _ => {}
    }
    let text = typed(app, event);
    let Some(name) = keys::name(event.key_code()).map(str::to_owned).or_else(|| text.clone()) else { return InputStatus::Unhandled };
    let stroke = Keystroke { modifiers, key: name, key_char: text };
    received.push(Received::Key { stroke, pressed, held: event.repeat_count() > 0 });
    InputStatus::Handled
}

pub fn read(app: &AndroidApp) -> Vec<Received> {
    let mut received = Vec::new();
    let Ok(mut events) = app.input_events_iter() else { return received };
    while events.next(|event| match event {
        InputEvent::MotionEvent(event) => {
            touches(event, &mut received);
            InputStatus::Handled
        }
        InputEvent::KeyEvent(event) => key(app, event, &mut received),
        _ => InputStatus::Unhandled,
    }) {}
    received
}
