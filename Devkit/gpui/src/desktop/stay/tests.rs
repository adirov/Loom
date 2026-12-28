use super::*;
use crate::desktop::{drops, media, panes::loom_host_open_window, place};
use gpui::{AnyWindowHandle, AppContext, ExternalPaths, FileDropEvent, PlatformInput, QuitMode, TestAppContext, TestBackgroundExecutorExt as _, VisualTestContext, WindowVisibility, point, px, size};

struct Kept;

impl Drop for Kept {
    fn drop(&mut self) {
        HIDDEN.take();
        WANTED.set(false);
        QUITS.set(false);
        HIDES.set(false);
        HELD.set(false);
        ASKED.set(false);
        WAITS.set(None);
        STARTS_HIDDEN.set(false);
        FRESH.set(false);
        ICON.store(false, Ordering::Relaxed);
    }
}

fn open(run: impl FnOnce(&mut TestAppContext, AnyWindowHandle)) {
    let _guard = media::tests::exclusive();
    let _kept = Kept;
    let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
    cx.update(|cx| cx.set_quit_mode(QuitMode::LastWindowClosed));
    let first = cx.open_window(size(px(480.), px(320.)), window::screen_view).into();
    cx.run_until_parked();
    (WANTED.set(true), ICON.store(true, Ordering::Relaxed));
    run(&mut cx, first);
}

fn closes(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    VisualTestContext::from_window(window, cx).simulate_close()
}

fn ask(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        panes::enter(window);
        window::settle(window, cx);
    })
    .unwrap();
    cx.update(settle);
    cx.run_until_parked();
}

fn begin(cx: &mut TestAppContext, main: AnyWindowHandle) {
    STARTS_HIDDEN.set(true);
    cx.update_window(main, |_, window, _| super::begin(Kind::X11, window)).unwrap();
}

const KINDS: [Kind; 4] = [Kind::X11, Kind::Wayland, Kind::Windows, Kind::Other];

#[test]
fn each_system_opens_the_window_unshown_only_where_it_can_be_brought_back() {
    for (kind, minimize, expected) in [
        (Kind::X11, false, Start::Unshown),
        (Kind::X11, true, Start::Unshown),
        (Kind::Windows, false, Start::Unshown),
        (Kind::Wayland, true, Start::Minimized),
        (Kind::Wayland, false, Start::Shown),
        (Kind::Other, false, Start::Shown),
        (Kind::Other, true, Start::Shown),
    ] {
        assert_eq!(start(kind, minimize), expected, "{kind:?} {minimize}");
    }
    let unshown: Vec<_> = KINDS.into_iter().filter(|&kind| [false, true].into_iter().any(|minimize| start(kind, minimize) == Start::Unshown)).collect();
    assert_eq!(unshown, [Kind::X11, Kind::Windows]);
    for kind in KINDS {
        assert_eq!(start(kind, true) == Start::Unshown, start(kind, false) == Start::Unshown, "{kind:?}");
    }
}

#[test]
fn a_program_that_starts_hidden_opens_its_main_window_unshown_only_on_x11_and_windows() {
    for (hidden, compositor) in [(false, "X11"), (true, "X11"), (true, "Wayland"), (true, "headless"), (true, "")] {
        STARTS_HIDDEN.set(hidden);
        assert_eq!(opens_main_unshown(compositor), hidden && (compositor == "X11" || cfg!(target_os = "windows")), "{hidden} {compositor}");
    }
}

#[test]
fn a_window_that_started_hidden_comes_by_an_activation_and_is_hidden_again_by_the_close_button() {
    open(|cx, main| {
        begin(cx, main);
        assert!(is_hidden() && !STARTS_HIDDEN.get());
        ask(cx, main);
        assert!(is_hidden());
        window::loom_host_activate_main();
        ask(cx, main);
        assert!(!is_hidden());
        assert!(cx.update_window(main, |_, window, _| window.is_window_active()).unwrap());
        assert!(!closes(cx, main));
        assert!(is_hidden());
    });
}

#[test]
fn a_window_that_started_hidden_shows_without_an_icon_but_not_before_the_icon_had_its_time() {
    for icon_comes in [false, true] {
        open(|cx, main| {
            icon_shown(false);
            begin(cx, main);
            ask(cx, main);
            if icon_comes {
                icon_shown(true);
                ask(cx, main);
            }
            cx.executor().advance_clock(PATIENCE);
            cx.run_until_parked();
            assert!(is_hidden());
            cx.executor().advance_clock(LOGIN_PATIENCE - PATIENCE);
            cx.run_until_parked();
            assert_eq!(is_hidden(), icon_comes);
        });
    }
}

#[test]
fn a_program_that_did_not_ask_keeps_its_window_shown() {
    open(|cx, main| {
        cx.update_window(main, |_, window, _| super::begin(Kind::X11, window)).unwrap();
        assert!(!is_hidden());
        ask(cx, main);
        assert!(!is_hidden());
    });
}

#[test]
fn the_main_window_hides_only_when_wanted_and_with_an_icon() {
    for (wanted, icon) in [(false, false), (true, false), (false, true), (true, true)] {
        open(|cx, main| {
            (WANTED.set(wanted), ICON.store(icon, Ordering::Relaxed));
            assert_eq!(closes(cx, main), !(wanted && icon));
            assert_eq!(is_hidden(), wanted && icon);
        });
    }
}

#[test]
fn the_program_hides_the_main_window_as_its_close_button_does() {
    for (wanted, icon) in [(false, false), (true, false), (false, true), (true, true)] {
        open(|cx, main| {
            (WANTED.set(wanted), ICON.store(icon, Ordering::Relaxed));
            assert_eq!(loom_host_hide_in_tray(), wanted && icon);
            ask(cx, main);
            assert_eq!(is_hidden(), wanted && icon);
            assert!(panes::handle(MAIN).is_some());
            assert!(!loom_host_hide_in_tray());
        });
    }
}

#[test]
fn a_hidden_window_that_is_asked_again_closes() {
    open(|cx, main| {
        assert!(!closes(cx, main));
        assert!(closes(cx, main));
    });
}

#[test]
fn another_window_closes_and_the_main_one_stays_hidden() {
    open(|cx, main| {
        loom_host_open_window(1, c"Other".into(), 200., 100.);
        cx.update(window::open_asked);
        cx.run_until_parked();
        let other = panes::handle(1).unwrap();
        assert!(!closes(cx, main));
        assert!(closes(cx, other));
        assert!(is_hidden());
    });
}

#[test]
fn without_an_icon_the_main_window_hides_while_another_window_is_open_and_the_program_ends_with_that_window() {
    for (floats, icon_comes, icon_goes) in [(true, false, false), (false, false, false), (false, true, false), (false, true, true)] {
        open(|cx, main| {
            let id = if floats { 2 } else { 1 };
            icon_shown(false);
            if floats {
                place::loom_host_float_window(id);
            }
            loom_host_open_window(id, c"Other".into(), 200., 100.);
            cx.update(window::open_asked);
            cx.run_until_parked();
            let other = panes::handle(id).unwrap();
            assert_eq!(closes(cx, main), floats);
            if floats {
                return assert!(!is_hidden());
            }
            for icon in [false, icon_comes, icon_comes && !icon_goes] {
                icon_shown(icon);
                ask(cx, other);
            }
            cx.executor().advance_clock(PATIENCE);
            cx.run_until_parked();
            assert_eq!(is_hidden(), !icon_goes);
            window::loom_host_activate_main();
            ask(cx, other);
            assert!(!is_hidden());
            assert!(!closes(cx, main));
            assert!(closes(cx, other));
            cx.update_window(other, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            cx.update(settle);
            assert_eq!((is_hidden(), QUITS.get()), (true, !icon_comes || icon_goes));
            ask(cx, main);
        });
    }
}

#[test]
fn activating_the_program_brings_the_window_back() {
    for from_other in [false, true] {
        open(|cx, main| {
            loom_host_open_window(1, c"Other".into(), 200., 100.);
            cx.update(window::open_asked);
            cx.run_until_parked();
            let asked = if from_other { panes::handle(1).unwrap() } else { main };
            assert!(!closes(cx, main));
            cx.update_window(asked, |_, window, _| panes::enter(window)).unwrap();
            window::loom_host_activate_main();
            ask(cx, asked);
            assert!(!is_hidden());
            assert!(cx.update_window(main, |_, window, _| window.is_window_active()).unwrap());
        });
    }
}

#[test]
fn activating_the_program_shows_a_minimized_main_window_unless_another_window_is_activated_after_it() {
    for (minimized, other_after, comes) in [(false, false, false), (true, false, true), (true, true, false)] {
        open(|cx, main| {
            loom_host_open_window(1, c"Other".into(), 200., 100.);
            cx.update(window::open_asked);
            cx.run_until_parked();
            let other = panes::handle(1).unwrap();
            if minimized {
                VisualTestContext::from_window(main, cx).simulate_visibility_change(WindowVisibility::Hidden);
            }
            cx.update_window(other, |_, window, _| {
                window.activate_window();
                panes::enter(window);
            })
            .unwrap();
            window::loom_host_activate_main();
            if other_after {
                window::loom_host_activate();
            }
            ask(cx, other);
            for (window, active) in [(main, comes), (other, !comes)] {
                assert_eq!(cx.update_window(window, |_, window, _| window.is_window_active()).unwrap(), active, "{minimized} {other_after}");
            }
        });
    }
}

#[test]
fn a_file_dropped_on_another_window_leaves_the_main_one_minimized() {
    extern "C" fn path(_: char_p::Raw) {}
    extern "C" fn change(kind: u32, _: f32, _: f32) {
        if kind == 1 {
            window::loom_host_activate_main();
        }
    }
    drops::loom_host_on_drop(path, change);
    open(|cx, main| {
        loom_host_open_window(1, c"Other".into(), 200., 100.);
        cx.update(window::open_asked);
        cx.run_until_parked();
        let other = panes::handle(1).unwrap();
        VisualTestContext::from_window(main, cx).simulate_visibility_change(WindowVisibility::Hidden);
        cx.update_window(other, |_, window, cx| {
            window.activate_window();
            window.draw(cx).clear(cx);
            let (position, paths) = (point(px(30.), px(40.)), ExternalPaths(vec!["/tmp/a.png".into()].into()));
            window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Entered { position, paths }), cx);
            window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Submit { position }), cx);
        })
        .unwrap();
        ask(cx, other);
        assert!(!cx.update_window(main, |_, window, _| window.is_window_active()).unwrap());
        window::loom_host_activate_main();
        ask(cx, other);
        assert!(cx.update_window(main, |_, window, _| window.is_window_active()).unwrap());
    });
}

#[test]
fn activating_a_second_window_leaves_the_main_one_in_the_tray() {
    open(|cx, main| {
        loom_host_open_window(1, c"Other".into(), 200., 100.);
        cx.update(window::open_asked);
        cx.run_until_parked();
        let other = panes::handle(1).unwrap();
        assert!(!closes(cx, main));
        cx.update_window(other, |_, window, _| panes::enter(window)).unwrap();
        window::loom_host_activate();
        ask(cx, other);
        assert!(is_hidden());
        assert!(cx.update_window(other, |_, window, _| window.is_window_active()).unwrap());
        cx.update_window(main, |_, window, _| panes::enter(window)).unwrap();
        window::loom_host_activate();
        ask(cx, main);
        assert!(!is_hidden());
    });
}

#[test]
fn the_window_comes_back_when_the_setting_goes() {
    open(|cx, main| {
        assert!(!closes(cx, main));
        ask(cx, main);
        assert!(is_hidden());
        loom_host_stay_in_tray(false);
        ask(cx, main);
        assert!(!is_hidden());
        assert!(closes(cx, main));
    });
}

#[test]
fn a_panel_may_start_again_but_without_an_icon_the_window_comes_back() {
    for returns in [true, false] {
        open(|cx, main| {
            assert!(!closes(cx, main));
            icon_shown(false);
            ask(cx, main);
            assert!(is_hidden());
            if returns {
                icon_shown(true);
                ask(cx, main);
            }
            cx.executor().advance_clock(PATIENCE);
            cx.run_until_parked();
            assert_eq!(is_hidden(), returns);
        });
    }
}

#[test]
fn an_activation_that_arrives_late_does_not_show_a_hidden_window() {
    open(|cx, main| {
        assert!(!closes(cx, main));
        cx.update_window(main, |_, window, _| {
            window.activate_window();
            seen(MAIN, window);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(is_hidden());
        window::loom_host_activate();
        ask(cx, main);
        assert!(!is_hidden());
    });
}

#[test]
fn a_program_that_quits_lets_its_window_close() {
    open(|cx, main| {
        window::loom_host_quit();
        assert!(closes(cx, main));
        assert!(!is_hidden());
    });
}

#[cfg(target_os = "linux")]
#[test]
fn a_window_whose_screen_went_comes_back_on_another() {
    open(|cx, _| {
        cx.update(|cx| {
            let screen = cx.primary_display().unwrap().visible_bounds();
            let kept = Bounds::new(screen.origin, size(px(300.), px(200.)));
            let lost = Bounds::new(gpui::point(screen.right() + px(50.), px(40.)), kept.size);
            assert_eq!(place::on_screen(kept, cx), kept);
            assert_eq!(place::on_screen(lost, cx), Bounds::centered_at(screen.center(), kept.size));
        });
    });
}

#[cfg(target_os = "windows")]
#[test]
fn a_hidden_window_whose_monitor_went_comes_back_on_another() {
    use crate::desktop::notify_icon::tests::enter_hidden_desktop;
    use std::{sync::mpsc, thread, time::Instant};
    use winsafe::{GetSystemMetrics, gui::{WindowMain, WindowMainOpts}};

    const WAIT: Duration = Duration::from_secs(20);
    let is_on_a_monitor = |window: &HWND| {
        let mut place = WINDOWPLACEMENT::default();
        window.GetWindowPlacement(&mut place).is_ok() && !is_out_of_reach(window, &place)
    };
    let run = move |state, gone| {
        let _desktop = enter_hidden_desktop();
        let (ready, wait) = mpsc::channel();
        let owner = thread::spawn(move || {
            let _desktop = enter_hidden_desktop();
            let window = WindowMain::new(WindowMainOpts { class_name: "LoomStayTest", title: "", style: co::WS::OVERLAPPEDWINDOW, size: (400, 300), ..Default::default() });
            let created = window.clone();
            window.on().wm_create(move |_| {
                let _ = ready.send(created.clone());
                Ok(0)
            });
            window.run_main(Some(co::SW::SHOWNOACTIVATE)).unwrap();
        });
        let main = wait.recv_timeout(WAIT).unwrap();
        let (hidden, placed) = mpsc::channel();
        let there = main.clone();
        main.run_ui_thread(move || {
            let window = there.hwnd();
            let away = |x| window.SetWindowPos(HwndPlace::None, POINT::with(x, 40), SIZE::default(), co::SWP::NOSIZE | co::SWP::NOZORDER | co::SWP::NOACTIVATE);
            if gone && state == co::SW::SHOWMINIMIZED {
                away(GetSystemMetrics(co::SM::XVIRTUALSCREEN) + GetSystemMetrics(co::SM::CXVIRTUALSCREEN) - 8)?;
            }
            window.ShowWindow(state);
            window.ShowWindow(co::SW::HIDE);
            if gone && state != co::SW::SHOWMINIMIZED {
                away(GetSystemMetrics(co::SM::XVIRTUALSCREEN) + GetSystemMetrics(co::SM::CXVIRTUALSCREEN) - 8)?;
            }
            let _ = hidden.send((window.GetWindowRect()?, window.IsZoomed(), is_on_a_monitor(window)));
            open(|cx, first| {
                HIDDEN.set(Some(Way::Handle(processes::handle(window))));
                window::loom_host_activate_main();
                ask(cx, first);
            });
            Ok(())
        });
        let (before, zoomed, stayed) = placed.recv_timeout(WAIT).unwrap();
        let window = main.hwnd();
        let start = Instant::now();
        while !(window.IsWindowVisible() && !window.IsIconic() && is_on_a_monitor(window)) && start.elapsed() < WAIT {
            thread::sleep(Duration::from_millis(10));
        }
        let seen = (window.IsWindowVisible(), window.IsIconic(), window.IsZoomed(), is_on_a_monitor(window));
        let after = window.GetWindowRect().unwrap();
        main.close();
        owner.join().unwrap();
        assert_eq!(stayed, !gone, "{state}");
        assert_eq!(seen, (true, false, zoomed, true), "{state} {gone}");
        if !gone && state != co::SW::SHOWMINIMIZED {
            assert!(after == before, "{state}");
        }
    };
    thread::spawn(move || {
        for state in [co::SW::SHOWNORMAL, co::SW::SHOWMAXIMIZED, co::SW::SHOWMINIMIZED] {
            for gone in [false, true] {
                run(state, gone);
            }
        }
    })
    .join()
    .unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn a_scaled_window_comes_back_at_the_same_size_on_x11() {
    for (display_scale, content_scale) in [(1., 1.5), (2., 1.5), (1., 0.8)] {
        open(|cx, main| {
            cx.platform().window(main).unwrap().simulate_scale_factor_change(display_scale);
            let (saved, back) = cx
                .update_window(main, |_, window, cx| {
                    window.set_content_scale(content_scale, cx);
                    let saved = frame(window);
                    (saved, restored(saved, window, cx))
                })
                .unwrap();
            assert_eq!(back, saved.to_device_pixels(display_scale), "display={display_scale} content={content_scale}");
        });
    }
}

#[test]
fn a_program_that_quits_does_not_show_its_window_again() {
    open(|cx, main| {
        assert!(!closes(cx, main));
        window::loom_host_quit();
        icon_shown(false);
        cx.update(settle);
        assert!(is_hidden());
        ask(cx, main);
    });
}

#[test]
fn a_hidden_window_keeps_the_place_it_had() {
    thread_local! {
        static GOT: Cell<u32> = const { Cell::new(0) };
    }
    extern "C" fn changed(_: place::LoomWindowPlace) {
        GOT.update(|got| got + 1);
    }
    open(|cx, main| {
        place::loom_host_on_place(changed);
        assert!(!closes(cx, main));
        GOT.set(0);
        for (shown, reports) in [(false, 0), (true, 1)] {
            if shown {
                HIDDEN.take();
            }
            cx.update_window(main, |_, window, cx| {
                window.toggle_fullscreen();
                place::report(window, cx);
            })
            .unwrap();
            assert_eq!(GOT.get(), reports);
        }
        place::forget();
    });
}
