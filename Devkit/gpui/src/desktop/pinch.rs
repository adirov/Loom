use super::{panes, window::settle};
use gpui::{PinchEvent, Radians, TouchPhase, Window};
use safer_ffi::prelude::*;
use std::cell::Cell;

type Hook = extern "C" fn(u32, f32, f32, f32);

const BEGAN: u32 = 0;
const CHANGED: u32 = 1;
const ENDED: u32 = 2;
const CANCELLED: u32 = 3;

thread_local! {
    static HOOK: Cell<Option<Hook>> = const { Cell::new(None) };
    static TURN: Cell<Option<Hook>> = const { Cell::new(None) };
    static TURNING: Cell<bool> = const { Cell::new(false) };
}

fn code(phase: TouchPhase) -> u32 {
    match phase {
        TouchPhase::Started => BEGAN,
        TouchPhase::Moved => CHANGED,
        TouchPhase::Ended => ENDED,
        TouchPhase::Cancelled => CANCELLED,
    }
}

fn magnification(delta: f32) -> f32 {
    if delta.is_finite() && delta > -1. { delta } else { 0. }
}

fn turn(phase: TouchPhase, rotation: Radians) -> Option<(TouchPhase, f32)> {
    let counterclockwise = 0. - rotation.0.to_degrees();
    let degrees = if counterclockwise.is_finite() { counterclockwise } else { 0. };
    if phase == TouchPhase::Started {
        TURNING.set(false);
    }
    match phase {
        TouchPhase::Started | TouchPhase::Moved if !TURNING.get() => {
            TURNING.set(degrees != 0.);
            TURNING.get().then_some((TouchPhase::Started, degrees))
        }
        TouchPhase::Started | TouchPhase::Moved => Some((phase, degrees)),
        TouchPhase::Ended | TouchPhase::Cancelled => TURNING.take().then_some((phase, degrees)),
    }
}

pub fn listen(window: &mut Window) {
    window.on_mouse_event(|e: &PinchEvent, phase, window, cx| {
        let Some(hook) = HOOK.get().filter(|_| phase.bubble()) else { return };
        let turn = TURN.get().zip(turn(e.phase, e.rotation));
        panes::enter(window);
        hook(code(e.phase), e.position.x.into(), e.position.y.into(), magnification(e.delta));
        if let Some((hook, (phase, degrees))) = turn {
            hook(code(phase), e.position.x.into(), e.position.y.into(), degrees);
        }
        settle(window, cx);
    });
}

#[ffi_export]
pub fn loom_host_on_pinch(change: extern "C" fn(u32, f32, f32, f32)) {
    HOOK.set(Some(change));
}

#[ffi_export]
pub fn loom_host_on_turn(change: extern "C" fn(u32, f32, f32, f32)) {
    TURN.set(Some(change));
}

#[cfg(all(test, feature = "capture"))]
mod tests {
    use super::*;
    use crate::desktop::{media, window::screen_view};
    use gpui::{AppContext, PlatformInput, TestAppContext, degrees, point, px, size};
    use std::cell::RefCell;

    type Steps = Vec<(u32, f32)>;

    thread_local! {
        static ZOOMS: RefCell<Steps> = RefCell::default();
        static TWISTS: RefCell<Steps> = RefCell::default();
    }

    extern "C" fn zoomed(kind: u32, _: f32, _: f32, magnification: f32) {
        ZOOMS.with_borrow_mut(|steps| steps.push((kind, magnification)));
    }

    extern "C" fn twisted(kind: u32, _: f32, _: f32, degrees: f32) {
        TWISTS.with_borrow_mut(|steps| steps.push((kind, degrees.round())));
    }

    fn gesture(moves: &[(f32, f32)], last: TouchPhase) -> (Steps, Steps) {
        let _guard = media::tests::exclusive();
        loom_host_on_pinch(zoomed);
        loom_host_on_turn(twisted);
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let handle = cx.open_window(size(px(480.), px(320.)), screen_view);
        cx.update_window(handle.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            let moves = moves.iter().map(|(delta, clockwise)| (TouchPhase::Moved, *delta, *clockwise));
            for (phase, delta, clockwise) in [(TouchPhase::Started, 0., 0.)].into_iter().chain(moves).chain([(last, 0., 0.)]) {
                let event = PinchEvent { position: point(px(30.), px(40.)), delta, rotation: degrees(clockwise), phase, ..Default::default() };
                window.dispatch_event(PlatformInput::Pinch(event), cx);
            }
        })
        .unwrap();
        HOOK.set(None);
        TURN.set(None);
        (ZOOMS.take(), TWISTS.take())
    }

    fn pinch(deltas: &[f32], last: TouchPhase) -> Steps {
        let (zooms, turns) = gesture(&deltas.iter().map(|delta| (*delta, 0.)).collect::<Vec<_>>(), last);
        assert_eq!(turns, []);
        zooms
    }

    #[test]
    fn a_turn_begins_with_its_first_angle_and_ends_once() {
        for (last, code) in [(TouchPhase::Ended, ENDED), (TouchPhase::Cancelled, CANCELLED)] {
            let (zooms, turns) = gesture(&[(0., 0.), (0., 5.), (0.5, -3.), (0.5, 0.), (0., f32::NAN)], last);
            assert_eq!(zooms, [(BEGAN, 0.), (CHANGED, 0.), (CHANGED, 0.), (CHANGED, 0.5), (CHANGED, 0.5), (CHANGED, 0.), (code, 0.)]);
            assert_eq!(turns, [(BEGAN, -5.), (CHANGED, 3.), (CHANGED, 0.), (CHANGED, 0.), (code, 0.)]);
        }
    }

    #[test]
    fn a_turn_that_never_ended_does_not_go_on_in_the_next_pinch() {
        let (began, went_on) = (Some((TouchPhase::Started, -9.)), Some((TouchPhase::Moved, 0.)));
        let rounded = |step: Option<(TouchPhase, f32)>| step.map(|(phase, degrees)| (phase, degrees.round()));
        assert_eq!(rounded(turn(TouchPhase::Moved, degrees(9.))), began);
        assert_eq!(turn(TouchPhase::Moved, degrees(0.)), went_on);
        assert_eq!(turn(TouchPhase::Started, degrees(0.)), None);
        assert_eq!(turn(TouchPhase::Ended, degrees(0.)), None);
        assert_eq!(rounded(turn(TouchPhase::Started, degrees(9.))), began);
    }

    #[test]
    fn every_step_is_the_change_since_the_last_event() {
        for scales in [[1., 4., 5., 2.5], [1., 0.5, 0.25, 0.125]] {
            let deltas: Vec<f32> = scales.windows(2).map(|scale| scale[1] / scale[0] - 1.).collect();
            let steps = pinch(&deltas, TouchPhase::Ended);
            assert_eq!(steps, [(BEGAN, 0.), (CHANGED, deltas[0]), (CHANGED, deltas[1]), (CHANGED, deltas[2]), (ENDED, 0.)]);
        }
    }

    #[test]
    fn a_step_to_nothing_or_without_a_number_changes_nothing() {
        let steps = pinch(&[-1., f32::NAN, f32::INFINITY, 0.5], TouchPhase::Cancelled);
        assert_eq!(steps, [(BEGAN, 0.), (CHANGED, 0.), (CHANGED, 0.), (CHANGED, 0.), (CHANGED, 0.5), (CANCELLED, 0.)]);
    }
}
