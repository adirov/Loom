use super::field;
use gpui::KeyDownEvent;
use safer_ffi::prelude::*;
use std::cell::{Cell, RefCell};

struct Held {
    key: String,
    name: String,
}

#[derive(Default)]
pub struct Kept {
    keys: Vec<Held>,
    modifiers: u32,
}

pub fn swap(kept: &mut Kept) {
    HELD.with_borrow_mut(|held| std::mem::swap(held, &mut kept.keys));
    kept.modifiers = MODIFIERS.replace(kept.modifiers);
}

thread_local! {
    static RELEASED: Cell<Option<extern "C" fn(char_p::Raw)>> = const { Cell::new(None) };
    static HELD: RefCell<Vec<Held>> = const { RefCell::new(Vec::new()) };
    static MODIFIERS: Cell<u32> = const { Cell::new(0) };
    static LETTER_KEY: Cell<u32> = const { Cell::new(0) };
}

fn is_character(key: &str) -> bool {
    !key.is_empty() && key.chars().nth(1).is_none()
}

fn take(key: &str) -> Vec<Held> {
    HELD.with_borrow_mut(|held| {
        let is_known = held.iter().any(|h| h.key == key);
        held.extract_if(.., |h| if is_known { h.key == key } else { is_character(key) && is_character(&h.key) }).collect()
    })
}

pub fn with_letter_key(key: &str, tell: impl FnOnce()) {
    LETTER_KEY.set(key.chars().next().filter(|_| is_character(key)).map_or(0, u32::from));
    tell();
    LETTER_KEY.set(0);
}

fn report(released: Vec<Held>) -> bool {
    let Some(report) = RELEASED.get().filter(|_| !released.is_empty()) else { return false };
    for held in &released {
        if let Some(name) = field::sanitized_c_box(&held.name) {
            with_letter_key(&held.key, || report(name.as_ref().into()));
        }
    }
    true
}

pub fn press(event: &KeyDownEvent, name: &str) {
    if event.is_held || RELEASED.get().is_none() {
        return;
    }
    let key = &event.keystroke.key;
    HELD.with_borrow_mut(|held| {
        held.retain(|h| h.key != *key);
        held.push(Held { key: key.clone(), name: name.to_owned() });
    });
}

pub fn release(key: &str) -> bool {
    report(take(key))
}

pub fn release_all() -> bool {
    report(HELD.take())
}

pub fn change_modifiers(modifiers: u32) -> bool {
    MODIFIERS.replace(modifiers) != modifiers
}

pub fn forget() {
    HELD.take();
    MODIFIERS.take();
}

#[ffi_export]
pub fn loom_host_on_key_up(released: extern "C" fn(char_p::Raw)) {
    RELEASED.set(Some(released));
}

#[ffi_export]
pub fn loom_host_letter_key() -> u32 {
    LETTER_KEY.get()
}

#[cfg(all(test, feature = "capture"))]
mod tests {
    use super::*;
    use crate::desktop::{media, window};
    use gpui::{KeyUpEvent, Keystroke, Modifiers, ModifiersChangedEvent, PlatformInput, TestAppContext, VisualTestContext, px, size};

    thread_local! {
        static REPORTS: Cell<usize> = const { Cell::new(0) };
        static MASKS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }

    extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {}
    extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
    extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool) {}
    extern "C" fn key(kind: u32, _: u32, modifiers: u32) {
        if kind == 1 {
            MASKS.with_borrow_mut(|masks| masks.push(modifiers));
        }
    }
    extern "C" fn count(_: char_p::Raw) {
        REPORTS.set(REPORTS.get() + 1);
    }

    fn with_window(run: impl FnOnce(&mut VisualTestContext)) {
        let _guard = media::tests::exclusive();
        window::install_hooks(frame, mouse, scroll, key);
        loom_host_on_key_up(count);
        REPORTS.take();
        MASKS.take();
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let handle = cx.open_window(size(px(480.), px(320.)), window::screen_view);
        let mut visual = VisualTestContext::from_window(handle.into(), &cx);
        visual.update(|window, cx| {
            window.activate_window();
            window.draw(cx).clear(cx);
        });
        visual.run_until_parked();
        run(&mut visual);
        RELEASED.set(None);
    }

    fn down(visual: &mut VisualTestContext, stroke: &'static str, is_held: bool) {
        let event = KeyDownEvent { keystroke: Keystroke::parse(stroke).unwrap(), is_held, prefer_character_input: false };
        visual.update(|window, cx| window.dispatch_event(PlatformInput::KeyDown(event), cx));
    }

    fn up(visual: &mut VisualTestContext, stroke: &'static str) -> usize {
        let event = KeyUpEvent { keystroke: Keystroke::parse(stroke).unwrap() };
        visual.update(|window, cx| window.dispatch_event(PlatformInput::KeyUp(event), cx));
        REPORTS.take()
    }

    fn names() -> Vec<String> {
        HELD.with_borrow(|held| held.iter().map(|h| h.name.clone()).collect())
    }

    #[test]
    fn a_key_is_released_once_by_the_name_of_its_press() {
        with_window(|visual| {
            down(visual, "left", false);
            down(visual, "w->Ц", false);
            down(visual, "w->Ц", true);
            down(visual, "enter", false);
            assert_eq!(names(), ["left", "Ц", "enter"]);
            assert_eq!(up(visual, "right"), 0);
            assert_eq!(up(visual, "w"), 1);
            assert_eq!(names(), ["left", "enter"]);
            assert_eq!((up(visual, "w"), up(visual, "shift-left"), up(visual, "enter")), (0, 1, 1));
            assert!(names().is_empty());
        });
    }

    #[test]
    fn a_letter_is_told_with_its_key_when_it_is_typed_and_released() {
        thread_local! {
            static KEYS: RefCell<String> = const { RefCell::new(String::new()) };
        }
        fn note() {
            KEYS.with_borrow_mut(|keys| keys.extend(char::from_u32(loom_host_letter_key())));
        }
        extern "C" fn typed(_: u32, _: u32, _: u32, _: u32, _: char_p::Raw, _: u32, _: u32) {
            note();
        }
        extern "C" fn released(_: char_p::Raw) {
            note();
        }
        extern "C" fn rect(_: u32, _: u32, _: u32) -> field::LoomHostRect {
            field::LoomHostRect::default()
        }
        extern "C" fn index(_: u32, _: f32, _: f32) -> u32 {
            u32::MAX
        }
        with_window(|visual| {
            field::loom_host_text_input(typed, rect, index);
            loom_host_on_key_up(released);
            down(visual, "f->а", false);
            down(visual, "f->а", true);
            down(visual, "ö->ö", false);
            down(visual, "left", false);
            for key in ["f", "left", "ö"] {
                up(visual, key);
            }
            assert_eq!(KEYS.take(), "fföf\0ö");
            assert_eq!(loom_host_letter_key(), 0);
        });
    }

    #[test]
    fn a_character_renamed_by_shift_or_another_layout_never_sticks() {
        with_window(|visual| {
            for (pressed, released) in [("1->1", "!"), ("w->w", "z"), ("z->z", "ö")] {
                down(visual, pressed, false);
                down(visual, "left", false);
                assert_eq!(up(visual, released), 1);
                assert_eq!(names(), ["left"]);
                assert_eq!(up(visual, "left"), 1);
            }
        });
    }

    #[test]
    fn an_empty_key_release_leaves_held_characters_alone() {
        assert!(!is_character(""));
        with_window(|visual| {
            down(visual, "w->w", false);
            down(visual, "a->a", false);
            down(visual, "left", false);
            assert!(take("").is_empty());
            assert_eq!(names(), ["w", "a", "left"]);
            let renamed: Vec<_> = take("z").into_iter().map(|h| h.name).collect();
            assert_eq!(renamed, ["w", "a"]);
            assert_eq!(names(), ["left"]);
            assert_eq!(up(visual, "left"), 1);
            assert!(names().is_empty());
        });
    }

    #[test]
    fn a_letter_with_alt_types_nothing() {
        with_window(|visual| {
            down(visual, "alt-w->w", false);
            assert_eq!(names().is_empty(), cfg!(not(target_os = "macos")));
        });
    }

    #[test]
    fn a_window_that_loses_focus_lets_every_key_go() {
        with_window(|visual| {
            down(visual, "right", false);
            down(visual, "space", false);
            visual.deactivate_window();
            visual.run_until_parked();
            assert_eq!((REPORTS.take(), names().len()), (2, 0));
            down(visual, "right", true);
            assert_eq!(up(visual, "right"), 0);
        });
    }

    fn hold(visual: &mut VisualTestContext, modifiers: Modifiers) -> Vec<u32> {
        let event = ModifiersChangedEvent { modifiers, capslock: Default::default() };
        visual.update(|window, cx| window.dispatch_event(PlatformInput::ModifiersChanged(event), cx));
        MASKS.take()
    }

    #[test]
    fn a_change_of_the_modifiers_is_told_once() {
        with_window(|visual| {
            let shift = Modifiers { shift: true, ..Modifiers::default() };
            assert_eq!(hold(visual, shift), [1]);
            assert_eq!(hold(visual, shift), Vec::<u32>::new());
            assert_eq!(hold(visual, Modifiers { alt: true, ..shift }), [5]);
            down(visual, "shift-left", false);
            assert_eq!(hold(visual, Modifiers::default()), [0]);
        });
    }

    #[test]
    fn a_window_that_loses_focus_lets_the_modifiers_go() {
        with_window(|visual| {
            let control = Modifiers { control: true, ..Modifiers::default() };
            assert_eq!(hold(visual, control).len(), 1);
            visual.deactivate_window();
            visual.run_until_parked();
            assert_eq!(MASKS.take(), [0]);
            assert_eq!(hold(visual, Modifiers::default()), Vec::<u32>::new());
            visual.update(|window, _| window.activate_window());
            visual.run_until_parked();
            assert_eq!(hold(visual, control).len(), 1);
        });
    }
}
