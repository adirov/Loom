#[path = "../../../platform/src/keyboard.rs"]
mod keyboard;

use keyboard::{Action, Keyboard};

#[test]
fn chat_focus_waits_but_a_request_can_open_or_reopen() {
    let mut keyboard = Keyboard::new();
    keyboard.publish(10, true, false);
    assert!(!keyboard.opens_on_touch());
    assert_eq!(keyboard.follow(true), Action::Wait);
    for is_new in [true, false] {
        keyboard.publish(10, true, true);
        keyboard.publish(10, true, false);
        assert_eq!(keyboard.follow(is_new), if is_new { Action::Sync } else { Action::Show });
        assert_eq!(keyboard.follow(false), Action::Sync);
        assert_eq!(keyboard.follow(true), Action::Wait);
    }
}

#[test]
fn requests_do_not_follow_focus_to_another_field() {
    let mut keyboard = Keyboard::new();
    keyboard.publish(1, true, true);
    keyboard.publish(2, true, false);
    assert_eq!(keyboard.follow(true), Action::Wait);
    keyboard.publish(3, false, false);
    assert!(keyboard.opens_on_touch());
    assert_eq!(keyboard.follow(true), Action::Sync);
    keyboard.publish(4, true, false);
    assert_eq!(keyboard.follow(true), Action::Wait);
}
