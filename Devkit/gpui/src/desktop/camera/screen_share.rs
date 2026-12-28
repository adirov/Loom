use super::super::displays;
use super::{Camera, Instant, LoomCameraFrame, REMOVED, WAIT, windows::Pixels};
use loom_win32_shell::{
    Picture, nv12,
    screen_share::{Area, answers, in_physical_pixels, is_open, screen_picture, window_area, window_picture},
};
use safer_ffi::prelude::*;
use std::{thread, time::Duration};

const ANSWER: u32 = 50;
const LONGEST_EDGE: u32 = 2048;
const SHORTEST_PAUSE: Duration = Duration::from_millis(16);
const LONGEST_PAUSE: Duration = Duration::from_secs(10);

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomScreenShare {
    window: u64,
    device: u32,
    width: u32,
    height: u32,
    frames_per_second: f64,
    cursor: bool,
}

fn fitted(area: Area, limit: (u32, u32)) -> (i32, i32) {
    let (width, height) = area.size();
    let (width, height) = (f64::from(width), f64::from(height));
    let edge = |limit: u32| f64::from(limit.min(LONGEST_EDGE));
    let scale = (edge(limit.0) / width).min(edge(limit.1) / height).min(1.);
    let even = |value: f64| ((value * scale).round() as i32 & !1).max(2);
    (even(width), even(height))
}

impl LoomScreenShare {
    fn pause(&self) -> Duration {
        Duration::try_from_secs_f64(1. / self.frames_per_second.max(0.)).unwrap_or(LONGEST_PAUSE).clamp(SHORTEST_PAUSE, LONGEST_PAUSE)
    }

    fn is_closed(&self) -> bool {
        self.window != 0 && !is_open(self.window)
    }

    fn picture(&self, screen: Option<&str>) -> Option<Option<Picture>> {
        in_physical_pixels(|| {
            let limit = (self.width, self.height);
            if self.window == 0 {
                let bounds = displays::bounds(screen?)?;
                let area = Area::new(bounds.left, bounds.top, bounds.right, bounds.bottom)?;
                return Some(screen_picture(area, fitted(area, limit), self.cursor));
            }
            if self.is_closed() {
                return None;
            }
            let area = answers(self.window, ANSWER).then(|| window_area(self.window)).flatten();
            Some(area.and_then(|area| window_picture(self.window, area, fitted(area, limit), self.cursor)))
        })
    }

    fn run(&self, stream: Camera) -> u32 {
        let screen = (self.window == 0).then(|| displays::name(self.device)).flatten();
        let start = Instant::now();
        let pause = self.pause();
        while stream.active() {
            let next = Instant::now() + pause;
            let Some(picture) = self.picture(screen.as_deref()) else { return REMOVED };
            if let Some(picture) = picture {
                let time = (start.elapsed().as_nanos() / 100) as i64;
                let frame = LoomCameraFrame {
                    width: picture.width,
                    height: picture.height,
                    rotation: 0,
                    bt601: false,
                    full: false,
                    time,
                };
                stream.send(Pixels::Bytes(nv12(&picture)), frame);
            }
            while stream.active() && let Some(left) = next.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) {
                if self.is_closed() {
                    return REMOVED;
                }
                thread::sleep(left.min(WAIT));
            }
        }
        0
    }
}

#[ffi_export]
pub fn loom_screen_share_answers(window: u64, milliseconds: u32) -> bool {
    answers(window, milliseconds)
}

#[ffi_export]
pub fn loom_screen_share_start(
    id: u32,
    share: LoomScreenShare,
    active: extern "C" fn(u32) -> bool,
    frame: extern "C" fn(u32, LoomCameraFrame),
    finish: extern "C" fn(u32, u32),
) -> bool {
    let stream = Camera { id, active, frame };
    thread::Builder::new().spawn(move || finish(id, share.run(stream))).is_ok()
}

#[cfg(test)]
mod tests {
    use super::super::super::processes;
    use super::super::windows::loom_camera_read;
    use super::*;
    use std::{
        collections::BTreeMap,
        sync::{
            Mutex,
            atomic::{AtomicBool, AtomicU32, Ordering},
            mpsc,
        },
    };
    use winsafe::{
        GetSysColor, HwndPlace, POINT, SIZE, co,
        gui::{Brush, WindowMain, WindowMainOpts},
        prelude::*,
    };

    #[derive(Debug, PartialEq)]
    enum Event {
        Frame { width: u32, height: u32, time: i64, pixels: Vec<u8> },
        Finish(u32),
    }

    static EVENTS: Mutex<BTreeMap<u32, Vec<Event>>> = Mutex::new(BTreeMap::new());

    fn events<T>(id: u32, read: impl FnOnce(&mut Vec<Event>) -> T) -> T {
        read(EVENTS.lock().unwrap().entry(id).or_default())
    }

    extern "C" fn active(_: u32) -> bool {
        true
    }

    extern "C" fn receive(id: u32, frame: LoomCameraFrame) {
        let mut pixels = vec![0; (frame.width * frame.height * 3 / 2) as usize];
        assert!(loom_camera_read(pixels.as_mut_slice().into()));
        events(id, |events| events.push(Event::Frame { width: frame.width, height: frame.height, time: frame.time, pixels }));
    }

    extern "C" fn finish(id: u32, reason: u32) {
        events(id, |events| events.push(Event::Finish(reason)));
    }

    fn wait(until: impl Fn() -> bool) {
        let start = Instant::now();
        while !until() {
            assert!(start.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn open(shown: co::SW) -> (u64, thread::JoinHandle<()>) {
        let (opened, windows) = mpsc::channel();
        let owner = thread::spawn(move || {
            let window = WindowMain::new(WindowMainOpts {
                title: "Loom preview",
                class_bg_brush: Brush::Color(co::COLOR::HIGHLIGHT),
                style: co::WS::POPUP,
                ex_style: co::WS_EX::NOACTIVATE | co::WS_EX::TOOLWINDOW,
                size: (300, 200),
                ..Default::default()
            });
            let (created, disabled) = (window.clone(), window.clone());
            window.on().wm_create(move |_| {
                created.hwnd().SetWindowPos(
                    HwndPlace::None,
                    POINT::with(-4000, -4000),
                    SIZE::with(0, 0),
                    co::SWP::NOSIZE | co::SWP::NOACTIVATE,
                )?;
                opened.send(processes::handle(created.hwnd())).unwrap();
                Ok(0)
            });
            window.on().wm_enable(move |_| Ok(disabled.hwnd().DestroyWindow()?));
            window.run_main(Some(shown)).unwrap();
        });
        (windows.recv().unwrap(), owner)
    }

    fn close((window, owner): (u64, thread::JoinHandle<()>)) {
        processes::find(window).unwrap().EnableWindow(false);
        owner.join().unwrap();
        assert!(share(window).picture(None).is_none() && !loom_screen_share_answers(window, 10));
    }

    fn share(window: u64) -> LoomScreenShare {
        LoomScreenShare { window, device: u32::MAX, width: 150, height: 150, frames_per_second: 50., cursor: false }
    }

    #[test]
    fn a_picture_keeps_its_shape_and_is_never_enlarged() {
        let area = |width, height| Area::new(-5, 7, width - 5, height + 7).unwrap();
        assert_eq!(fitted(area(1920, 1080), (270, 180)), (270, 152));
        assert_eq!(fitted(area(1080, 1920), (270, 180)), (100, 180));
        assert_eq!(fitted(area(101, 51), (270, 180)), (100, 50));
        assert_eq!(fitted(area(5000, 1), (270, 180)), (270, 2));
        assert_eq!(fitted(area(8000, 4000), (9000, 9000)), (2048, 1024));
        assert_eq!(fitted(area(300, 200), (0, 0)), (2, 2));
    }

    #[test]
    fn the_pause_follows_every_frame_rate() {
        let pause = |frames_per_second| LoomScreenShare { frames_per_second, ..share(0) }.pause();
        assert_eq!(pause(4.), Duration::from_millis(250));
        assert_eq!([1000., f64::INFINITY].map(pause), [SHORTEST_PAUSE; 2]);
        assert_eq!([0.01, 0., -1., f64::NEG_INFINITY, f64::NAN].map(pause), [LONGEST_PAUSE; 5]);
    }

    #[test]
    fn colours_become_limited_range_bt709() {
        let picture = |pixels: [[u8; 4]; 4]| nv12(&Picture { width: 2, height: 2, pixels: pixels.concat() });
        assert_eq!(picture([[255; 4]; 4]), [235, 235, 235, 235, 128, 128]);
        assert_eq!(picture([[0, 0, 0, 255]; 4]), [16, 16, 16, 16, 128, 128]);
        assert_eq!(picture([[255, 0, 0, 255]; 4]), [63, 63, 63, 63, 102, 240]);
        assert_eq!(picture([[0, 255, 0, 0]; 4]), [172, 172, 172, 172, 42, 26]);
        assert_eq!(picture([[0, 0, 255, 255]; 4]), [32, 32, 32, 32, 240, 118]);
        assert_eq!(picture([[255, 255, 255, 0], [0; 4], [0; 4], [0; 4]]), [235, 16, 16, 16, 128, 128]);
        let [red, green, blue, black] = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [0, 0, 0, 255]];
        let rows = [[red, red, green, green], [red, red, green, green], [blue, blue, red, black], [blue, blue, black, green]];
        let light = [[63, 63, 172, 172], [63, 63, 172, 172], [32, 32, 63, 16], [32, 32, 16, 172]];
        let colour = [[102, 240, 42, 26], [240, 118, 100, 131]];
        let picture = Picture { width: 4, height: 4, pixels: rows.concat().concat() };
        assert_eq!(nv12(&picture), [light.concat(), colour.concat()].concat());
    }

    #[test]
    fn a_hidden_window_sends_no_picture_until_it_closes() {
        let (window, owner) = open(co::SW::HIDE);
        wait(|| loom_screen_share_answers(window, 1000));
        assert!(share(window).picture(None).unwrap().is_none());
        assert!(loom_screen_share_start(1, share(window), active, receive, finish));
        thread::sleep(Duration::from_millis(200));
        close((window, owner));
        wait(|| events(1, |events| !events.is_empty()));
        assert_eq!(events(1, std::mem::take), [Event::Finish(REMOVED)]);
    }

    #[test]
    fn a_preview_ends_long_before_its_next_picture_when_it_is_cancelled_or_its_window_closes() {
        static WANTED: AtomicBool = AtomicBool::new(true);
        static CHECKS: AtomicU32 = AtomicU32::new(0);
        extern "C" fn wanted(_: u32) -> bool {
            CHECKS.fetch_add(1, Ordering::Relaxed);
            WANTED.load(Ordering::Relaxed)
        }
        fn events_after(id: u32, window: u64, end: impl FnOnce()) -> Vec<Event> {
            WANTED.store(true, Ordering::Relaxed);
            CHECKS.store(0, Ordering::Relaxed);
            assert!(loom_screen_share_start(id, LoomScreenShare { frames_per_second: 0., ..share(window) }, wanted, receive, finish));
            wait(|| CHECKS.load(Ordering::Relaxed) > 1);
            let start = Instant::now();
            end();
            wait(|| events(id, |events| !events.is_empty()));
            assert!(start.elapsed() < LONGEST_PAUSE / 2);
            events(id, std::mem::take)
        }
        let opened = open(co::SW::HIDE);
        let window = opened.0;
        assert_eq!(events_after(3, window, || WANTED.store(false, Ordering::Relaxed)), [Event::Finish(0)]);
        assert_eq!(events_after(4, window, || close(opened)), [Event::Finish(REMOVED)]);
    }

    #[test]
    #[ignore = "needs a visible desktop"]
    fn a_visible_window_is_shown_until_it_closes() {
        let (window, owner) = open(co::SW::SHOWNOACTIVATE);
        let show = |how| processes::find(window).unwrap().ShowWindowAsync(how).unwrap();
        let colour = GetSysColor(co::COLOR::HIGHLIGHT);
        let expected = [colour.GetRValue(), colour.GetGValue(), colour.GetBValue()];
        let painted =
            || share(window).picture(None).unwrap().filter(|picture| picture.pixels.chunks_exact(4).all(|pixel| pixel[..3] == expected));
        wait(|| painted().is_some());
        let picture = painted().unwrap();
        assert_eq!((picture.width, picture.height), (150, 100));

        show(co::SW::SHOWMINNOACTIVE);
        wait(|| processes::find(window).unwrap().IsIconic());
        assert!(share(window).picture(None).unwrap().is_none());
        show(co::SW::SHOWNOACTIVATE);
        wait(|| painted().is_some());

        assert!(loom_screen_share_start(2, share(window), active, receive, finish));
        wait(|| events(2, |events| events.len() > 2));
        close((window, owner));
        wait(|| events(2, |events| events.last() == Some(&Event::Finish(REMOVED))));
        let mut frames = events(2, std::mem::take);
        frames.pop();
        let mut last = -1;
        for event in frames {
            let Event::Frame { width, height, time, pixels } = event else { panic!("{event:?}") };
            assert_eq!((width, height, &pixels), (150, 100, &nv12(&picture)));
            assert!(time > last);
            last = time;
        }
    }

    #[test]
    fn a_missing_screen_or_window_ends_the_preview() {
        assert!(share(0).picture(displays::name(u32::MAX).as_deref()).is_none());
        assert!(share(0).picture(Some("no such display")).is_none());
        assert!(share(u64::MAX).picture(None).is_none());
        assert!(share(u64::MAX).is_closed() && !share(0).is_closed());
        assert!(!loom_screen_share_answers(0xFFFF, 10) && !loom_screen_share_answers(0, 10));
        assert!(loom_screen_share_start(5, share(0), active, receive, finish));
        wait(|| events(5, |events| !events.is_empty()));
        assert_eq!(events(5, std::mem::take), [Event::Finish(REMOVED)]);
    }
}
