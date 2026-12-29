use std::{
    cell::RefCell,
    rc::Rc,
    sync::{OnceLock, mpsc},
    thread::{self, JoinHandle},
};
use windows::{
    Win32::{
        Foundation::{
            ERROR_CLASS_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WAIT_FAILED,
            WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
        },
        System::{
            Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET,
                REG_NOTIFY_CHANGE_NAME, RegNotifyChangeKeyValue, RegOpenKeyExW,
            },
            Threading::{
                CreateEventW, GetCurrentProcessId, INFINITE, OpenMutexW, ResetEvent,
                SYNCHRONIZATION_SYNCHRONIZE,
            },
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
            GetWindowThreadProcessId, IsWindow, MSG, MWMO_INPUTAVAILABLE,
            MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostMessageW,
            PostQuitMessage, QS_ALLINPUT, RegisterClassW, SPI_GETSCREENREADER,
            SPI_SETSCREENREADER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
            WINDOW_STYLE, WM_CLOSE, WM_DESTROY, WM_QUIT, WM_SETTINGCHANGE, WNDCLASSW,
            WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        },
    },
    core::{BOOL, HSTRING, Owned, PCWSTR, Result, w},
};

const WATCH_CLASS: PCWSTR = w!("LoomAssistiveWatch");
const NARRATOR_MUTEX: PCWSTR = w!("NarratorRunning");
const NARRATOR_SETTINGS: &str = r"Software\Microsoft\Narrator";
const SECOND_LOOK_MS: u32 = 500;

static CLASS_REGISTERED: OnceLock<bool> = OnceLock::new();

thread_local! {
    static ON_CHANGE: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

struct ClearHandler;

impl Drop for ClearHandler {
    fn drop(&mut self) {
        ON_CHANGE.with(|slot| *slot.borrow_mut() = None);
    }
}

pub fn screen_reader_is_running() -> bool {
    screen_reader_flag() || mutex_exists(NARRATOR_MUTEX)
}

fn mutex_exists(name: PCWSTR) -> bool {
    let mutex = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, name) };
    mutex.map(|mutex| unsafe { Owned::new(mutex) }).is_ok()
}

fn screen_reader_flag() -> bool {
    let mut running = BOOL(0);
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETSCREENREADER,
            0,
            Some((&mut running as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_ok() && running.as_bool()
}

pub fn is_setting_change(wparam: usize) -> bool {
    wparam == SPI_SETSCREENREADER.0 as usize || wparam == 0
}

fn window_pid(window: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

pub fn owned_window(requested: u64) -> Option<HWND> {
    let current = unsafe { GetCurrentProcessId() };
    let candidate = if requested != 0 {
        HWND(requested as _)
    } else {
        unsafe { GetForegroundWindow() }
    };
    if candidate.0.is_null() {
        return None;
    }
    if !unsafe { IsWindow(Some(candidate)) }.as_bool() || window_pid(candidate) != current {
        return None;
    }
    Some(candidate)
}

struct SettingsWatch {
    places: [(HSTRING, bool); 2],
    keys: Vec<Owned<HKEY>>,
    changed: Owned<HANDLE>,
}

impl SettingsWatch {
    fn new(path: &str) -> Result<Self> {
        let parent = path.rsplit_once('\\').map_or("", |(parent, _)| parent);
        let changed = unsafe { Owned::new(CreateEventW(None, true, false, None)?) };
        let mut watch = Self {
            places: [(parent.into(), false), (path.into(), true)],
            keys: Vec::new(),
            changed,
        };
        watch.arm();
        Ok(watch)
    }

    fn arm(&mut self) {
        self.keys.clear();
        let _ = unsafe { ResetEvent(*self.changed) };
        let filter = REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET;
        for (path, subtree) in &self.places {
            let mut key = HKEY::default();
            unsafe {
                if RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_NOTIFY, &mut key).is_ok() {
                    let _ =
                        RegNotifyChangeKeyValue(key, *subtree, filter, Some(*self.changed), true);
                    self.keys.push(Owned::new(key));
                }
            }
        }
    }
}

fn notify() {
    let handler = ON_CHANGE.with(|slot| slot.borrow().clone());
    if let Some(handler) = handler {
        handler();
    }
}

fn follow(mut settings: SettingsWatch) {
    let mut message = MSG::default();
    let mut wait = INFINITE;
    loop {
        let events = [*settings.changed];
        match unsafe {
            MsgWaitForMultipleObjectsEx(Some(&events), wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        } {
            WAIT_OBJECT_0 => {
                settings.arm();
                notify();
                wait = SECOND_LOOK_MS;
            }
            WAIT_TIMEOUT => {
                wait = INFINITE;
                notify();
            }
            WAIT_FAILED => return,
            _ => {}
        }
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            if message.message == WM_QUIT {
                return;
            }
            unsafe { DispatchMessageW(&message) };
        }
    }
}

fn ensure_watch_class() -> bool {
    *CLASS_REGISTERED.get_or_init(|| {
        let class = WNDCLASSW {
            lpfnWndProc: Some(watch_wndproc),
            lpszClassName: WATCH_CLASS,
            ..Default::default()
        };
        let atom = unsafe { RegisterClassW(&class) };
        atom != 0 || unsafe { GetLastError() } == ERROR_CLASS_ALREADY_EXISTS
    })
}

unsafe extern "system" fn watch_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_SETTINGCHANGE if is_setting_change(wparam.0) => {
            notify();
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub struct AssistiveWatch {
    hwnd: usize,
    thread: Option<JoinHandle<()>>,
}

impl AssistiveWatch {
    pub fn start(on_change: impl Fn() + Send + 'static) -> Option<Self> {
        Self::observe(NARRATOR_SETTINGS.into(), on_change)
    }

    fn observe(settings: String, on_change: impl Fn() + Send + 'static) -> Option<Self> {
        if !ensure_watch_class() {
            return None;
        }
        let (ready, started) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("loom-assistive".into())
            .spawn(move || {
                let Ok(settings) = SettingsWatch::new(&settings) else {
                    let _ = ready.send(0);
                    return;
                };
                let Ok(hwnd) = (unsafe {
                    CreateWindowExW(
                        WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                        WATCH_CLASS,
                        PCWSTR::null(),
                        WINDOW_STYLE::default(),
                        0,
                        0,
                        0,
                        0,
                        None,
                        None,
                        None,
                        None,
                    )
                }) else {
                    let _ = ready.send(0);
                    return;
                };
                ON_CHANGE.with(|slot| *slot.borrow_mut() = Some(Rc::new(on_change)));
                let _clear = ClearHandler;
                if ready.send(hwnd.0 as usize).is_err() {
                    let _ = unsafe { DestroyWindow(hwnd) };
                    return;
                }
                follow(settings);
                if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
                    let _ = unsafe { DestroyWindow(hwnd) };
                }
            })
            .ok()?;
        match started.recv().ok() {
            Some(hwnd) if hwnd != 0 => Some(Self {
                hwnd,
                thread: Some(thread),
            }),
            _ => {
                let _ = thread.join();
                None
            }
        }
    }

    #[cfg(test)]
    pub fn hwnd(&self) -> HWND {
        HWND(self.hwnd as _)
    }
}

impl Drop for AssistiveWatch {
    fn drop(&mut self) {
        let hwnd = HWND(self.hwnd as _);
        let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take()
            && thread.thread().id() != thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::Duration,
    };
    use windows::Win32::{
        System::{
            Registry::{REG_DWORD, RegDeleteTreeW, RegSetKeyValueW},
            Threading::CreateMutexW,
        },
        UI::WindowsAndMessaging::{GetDesktopWindow, SPI_SETDESKWALLPAPER, SendMessageW},
    };

    struct TestSettings(String);

    impl TestSettings {
        fn new() -> Self {
            let settings = Self(format!(r"Software\LoomAssistiveTest{}", std::process::id()));
            settings.write("", 0);
            settings
        }

        fn write(&self, path: &str, running: u32) {
            let path = HSTRING::from(format!("{}{path}", self.0));
            let data = (&raw const running).cast();
            let written = unsafe {
                RegSetKeyValueW(HKEY_CURRENT_USER, &path, w!("RunningState"), REG_DWORD.0, Some(data), 4)
            };
            written.ok().expect("write test settings");
        }

        fn remove(&self, path: &str) {
            let path = HSTRING::from(format!("{}{path}", self.0));
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &path) };
        }
    }

    impl Drop for TestSettings {
        fn drop(&mut self) {
            self.remove("");
        }
    }

    struct TestWindow(HWND);

    impl TestWindow {
        fn new() -> Self {
            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    w!("Loom assistive test"),
                    WINDOW_STYLE::default(),
                    0,
                    0,
                    64,
                    64,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .expect("create test window");
            Self(hwnd)
        }

        fn raw(&self) -> u64 {
            self.0.0 as u64
        }
    }

    impl Drop for TestWindow {
        fn drop(&mut self) {
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    #[test]
    fn setting_change_filter_accepts_screen_reader_and_generic_broadcasts() {
        assert!(is_setting_change(SPI_SETSCREENREADER.0 as usize));
        assert!(is_setting_change(0));
        assert!(!is_setting_change(SPI_SETDESKWALLPAPER.0 as usize));
    }

    #[test]
    fn a_program_is_found_only_while_its_mutex_exists() {
        let name = HSTRING::from(format!("LoomAssistiveTest{}", std::process::id()));
        let exists = || mutex_exists(PCWSTR(name.as_ptr()));
        assert!(!exists());
        let mutex = unsafe { Owned::new(CreateMutexW(None, false, &name).expect("create mutex")) };
        assert!(exists());
        assert!(exists());
        drop(mutex);
        assert!(!exists());
    }

    #[test]
    fn watch_follows_settings_that_appear_change_and_go_away() {
        const NARRATOR: &str = r"\Narrator";
        const STATE: &str = r"\Narrator\NoRoam";
        let settings = TestSettings::new();
        let (tx, rx) = mpsc::channel();
        let watch = AssistiveWatch::observe(settings.0.clone() + NARRATOR, move || {
            let _ = tx.send(());
        })
        .expect("start assistive watch");
        let settle = || {
            let quiet = Duration::from_millis(u64::from(SECOND_LOOK_MS) + 200);
            let changes = (0..20).take_while(|_| rx.recv_timeout(quiet).is_ok());
            assert!(changes.count() < 20);
        };
        let expect_change = |what: &str| {
            assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(()), "{what}");
            settle();
        };
        settle();
        for running in [1, 0, 1] {
            settings.write(STATE, running);
            expect_change("a new state");
        }
        settings.remove(NARRATOR);
        expect_change("removed settings");
        settings.write(STATE, 1);
        expect_change("new settings");
        drop(watch);
        settings.write(STATE, 0);
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    fn owned_window_accepts_self_and_refuses_foreign_windows() {
        let own = TestWindow::new();
        assert_eq!(owned_window(own.raw()), Some(own.0));
        let desktop = unsafe { GetDesktopWindow() }.0 as u64;
        assert_eq!(owned_window(desktop), None);
        assert_eq!(owned_window(0xDEAD_BEEF), None);
    }

    #[test]
    fn watch_receives_screen_reader_setting_changes_and_stops_cleanly() {
        let (tx, rx) = mpsc::channel();
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        let watch = AssistiveWatch::start(move || {
            let next = seen.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = tx.send(next);
        })
        .expect("start assistive watch");
        let hwnd = watch.hwnd();
        unsafe {
            SendMessageW(
                hwnd,
                WM_SETTINGCHANGE,
                Some(WPARAM(SPI_SETDESKWALLPAPER.0 as usize)),
                Some(LPARAM(0)),
            );
        }
        assert_eq!(count.load(Ordering::SeqCst), 0);
        unsafe {
            SendMessageW(
                hwnd,
                WM_SETTINGCHANGE,
                Some(WPARAM(SPI_SETSCREENREADER.0 as usize)),
                Some(LPARAM(0)),
            );
        }
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(1));
        unsafe {
            SendMessageW(hwnd, WM_SETTINGCHANGE, Some(WPARAM(0)), Some(LPARAM(0)));
        }
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(2));
        drop(watch);
        assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
    }

    #[test]
    fn watch_handles_repeated_start_and_stop_cycles() {
        for _ in 0..10 {
            let watch = AssistiveWatch::start(|| {}).expect("start assistive watch");
            let hwnd = watch.hwnd();
            assert!(unsafe { IsWindow(Some(hwnd)) }.as_bool());
            drop(watch);
            assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
        }
    }
}
