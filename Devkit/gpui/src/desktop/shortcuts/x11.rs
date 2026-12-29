use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::Errno;
use std::{error::Error, os::unix::net::UnixStream, thread};
use x11rb::{
    connection::Connection as _,
    protocol::{
        self,
        xinput::{ConnectionExt as _, Device, DeviceType, EventMask, XIEventMask},
        xkb::{ConnectionExt as _, ID, NameDetail},
        xproto::{Atom, ConnectionExt as _, Window},
    },
    rust_connection::RustConnection,
};

const FIRST: u32 = 8;
const RELEASED: u32 = 0x80;
const EXTENDED: u32 = 0xE000;
const PLAIN: u32 = 0x100;
const MIDDLE: (u32, u32) = (0x207, 0x208);
const SIDE: (u32, u32) = (0x20B, 0x20C);

const MODIFIERS: [(u32, u32, u32); 9] = [
    (29, 0xA2, 0x1D),
    (42, 0xA0, 0x2A),
    (54, 0xA1, 0x36),
    (56, 0xA4, 0x38),
    (58, 0x14, 0x3A),
    (97, 0xA3, 0xE01D),
    (100, 0xA5, 0xE038),
    (125, 0x5B, 0xE05B),
    (126, 0x5C, 0xE05C),
];
const BUTTONS: [(u32, u32); 3] = [(0x04, 2), (0x05, 8), (0x06, 9)];
const PULLS: [u32; 2] = [1, 3];

#[derive(Debug, PartialEq)]
pub enum Event {
    Key { key: u32, scan_code: u32, flags: u32 },
    Button { message: u32, data: u32 },
}

fn scan(key: u32) -> Option<u32> {
    Some(match key {
        1..=68 | 70..=83 | 86..=88 => key,
        69 => 0xE045,
        89 => 0x73,
        96 => 0xE01C,
        98 => 0xE035,
        99 => 0xE037,
        102 => 0xE047,
        103 => 0xE048,
        104 => 0xE049,
        105 => 0xE04B,
        106 => 0xE04D,
        107 => 0xE04F,
        108 => 0xE050,
        109 => 0xE051,
        110 => 0xE052,
        111 => 0xE053,
        117 => 0x59,
        119 => 0x45,
        121 => 0x7E,
        124 => 0x7D,
        127 => 0xE05D,
        183..=190 => key - 183 + 0x64,
        _ => return None,
    })
}

fn key(code: u32, is_down: bool) -> Option<Event> {
    let position = code.checked_sub(FIRST)?;
    let modifier = MODIFIERS.iter().find(|(place, ..)| *place == position);
    let (key, scan_code) = match modifier {
        Some((_, key, scan_code)) => (*key, *scan_code),
        None => (PLAIN | code, scan(position)?),
    };
    let flags = u32::from(scan_code & EXTENDED == EXTENDED) | if is_down { 0 } else { RELEASED };
    Some(Event::Key { key, scan_code: scan_code & 0xFF, flags })
}

fn button(number: u32, is_down: bool) -> Option<Event> {
    let ((down, up), data) = match number {
        2 => (MIDDLE, 0),
        8 => (SIDE, 1),
        9 => (SIDE, 2),
        _ => return None,
    };
    Some(Event::Button { message: if is_down { down } else { up }, data: data << 16 })
}

fn translate(event: &protocol::Event) -> Option<Event> {
    match event {
        protocol::Event::XinputRawKeyPress(event) => key(event.detail, true),
        protocol::Event::XinputRawKeyRelease(event) => key(event.detail, false),
        protocol::Event::XinputRawButtonPress(event) => button(event.detail, true),
        protocol::Event::XinputRawButtonRelease(event) => button(event.detail, false),
        _ => None,
    }
}

fn is_evdev_keycodes<E>(keys: Option<Atom>, lookup: impl FnOnce(Atom) -> Result<Vec<u8>, E>) -> Result<bool, E> {
    let Some(keys) = keys.filter(|&atom| atom != x11rb::NONE) else {
        return Ok(false);
    };
    Ok(lookup(keys)?.starts_with(b"evdev"))
}

struct Server {
    connection: RustConnection,
    root: Window,
}

impl Server {
    fn connect() -> Option<Self> {
        let (connection, index) = RustConnection::connect(None).ok()?;
        let root = connection.setup().roots.get(index)?.root;
        let version = connection.xinput_xi_query_version(2, 2).ok()?.reply().ok()?;
        ((version.major_version, version.minor_version) >= (2, 1)).then_some(Self { connection, root })
    }

    fn numbers_keys_like_linux(&self) -> Result<bool, Box<dyn Error>> {
        self.connection.xkb_use_extension(1, 0)?.reply()?;
        let names = self.connection.xkb_get_names(ID::USE_CORE_KBD.into(), NameDetail::KEYCODES)?.reply()?.value_list;
        is_evdev_keycodes(names.keycodes_name, |keys| Ok(self.connection.get_atom_name(keys)?.reply()?.name))
    }

    fn select(&self) -> Result<(), Box<dyn Error>> {
        let keys = XIEventMask::RAW_KEY_PRESS | XIEventMask::RAW_KEY_RELEASE;
        self.select_only(keys | XIEventMask::RAW_BUTTON_PRESS | XIEventMask::RAW_BUTTON_RELEASE)
    }

    fn select_only(&self, mask: XIEventMask) -> Result<(), Box<dyn Error>> {
        let events = [EventMask { deviceid: Device::ALL_MASTER.into(), mask: vec![mask] }];
        Ok(self.connection.xinput_xi_select_events(self.root, &events)?.check()?)
    }

    fn follow(&self, stop: &UnixStream, heard: impl Fn(&protocol::Event)) -> Result<(), Box<dyn Error>> {
        loop {
            while let Some(event) = self.connection.poll_for_event()? {
                heard(&event);
            }
            let mut sources = [PollFd::new(self.connection.stream(), PollFlags::IN), PollFd::new(stop, PollFlags::IN)];
            match poll(&mut sources, None) {
                Ok(_) if !sources[1].revents().is_empty() => return Ok(()),
                Ok(_) | Err(Errno::INTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    fn holds_button(&self, number: u32) -> Result<bool, Box<dyn Error>> {
        let devices = self.connection.xinput_xi_query_device(Device::ALL_MASTER)?.reply()?.infos;
        for pointer in devices.iter().filter(|device| device.type_ == DeviceType::MASTER_POINTER) {
            let buttons = self.connection.xinput_xi_query_pointer(self.root, pointer.deviceid)?.reply()?.buttons;
            if buttons.get(number as usize / 32).is_some_and(|held| held >> (number % 32) & 1 != 0) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn pulls(&self) -> bool {
        PULLS.into_iter().any(|number| self.holds_button(number).unwrap_or(false))
    }

    fn holds_key(&self, code: u32) -> Result<bool, Box<dyn Error>> {
        let keys = self.connection.query_keymap()?.reply()?.keys;
        Ok(keys.get(code as usize / 8).is_some_and(|held| held >> (code % 8) & 1 != 0))
    }

    fn holds(&self, key: u32) -> Result<bool, Box<dyn Error>> {
        if let Some((_, number)) = BUTTONS.iter().find(|(button, _)| *button == key) {
            return self.holds_button(*number);
        }
        let modifier = MODIFIERS.iter().find(|(_, modifier, _)| *modifier == key);
        self.holds_key(modifier.map_or(key & 0xFF, |(position, ..)| position + FIRST))
    }
}

pub struct Listener {
    _stop: UnixStream,
}

impl Listener {
    pub fn listen(heard: impl Fn(Event) + Send + 'static) -> Option<Self> {
        let server = Server::connect()?;
        if !server.numbers_keys_like_linux().ok()? {
            return None;
        }
        server.select().ok()?;
        Self::follow(server, move |_, event| translate(event).into_iter().for_each(&heard))
    }

    pub fn release(heard: impl Fn() + Send + 'static) -> Option<Self> {
        let server = Server::connect()?;
        server.select_only(XIEventMask::RAW_BUTTON_RELEASE).ok()?;
        let tell = move |server: &Server| {
            if !server.pulls() {
                heard();
            }
        };
        tell(&server);
        Self::follow(server, move |server, _| tell(server))
    }

    fn follow(server: Server, heard: impl Fn(&Server, &protocol::Event) + Send + 'static) -> Option<Self> {
        let (stop, stopped) = UnixStream::pair().ok()?;
        let listen = move || _ = server.follow(&stopped, |event| heard(&server, event));
        thread::Builder::new().name("loom-raw-input".into()).spawn(listen).ok()?;
        Some(Self { _stop: stop })
    }
}

pub fn scan_code(_: u32) -> u32 {
    0
}

pub fn is_down(key: u32) -> bool {
    Server::connect().is_some_and(|server| server.holds(key).unwrap_or(false))
}

pub fn is_pulled() -> bool {
    Server::connect().is_some_and(|server| server.pulls())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::mpsc, time::Duration};
    use x11rb::protocol::{
        xproto::{BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, CreateWindowAux, GrabMode, InputFocus, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, WindowClass},
        xtest::ConnectionExt as _,
    };

    fn heard(key: u32, scan_code: u32, flags: u32) -> Event {
        Event::Key { key, scan_code, flags }
    }

    #[test]
    fn keys_and_buttons_look_like_those_of_windows() {
        assert_eq!(key(38, true), Some(heard(0x126, 0x1E, 0)));
        assert_eq!(key(38, false), Some(heard(0x126, 0x1E, 0x80)));
        assert_eq!(key(111, true), Some(heard(0x16F, 0x48, 0x01)));
        assert_eq!(key(80, true), Some(heard(0x150, 0x48, 0)));
        assert_eq!(key(77, true), Some(heard(0x14D, 0x45, 0x01)));
        assert_eq!(key(127, true), Some(heard(0x17F, 0x45, 0)));
        assert_eq!(key(196, false), Some(heard(0x1C4, 0x69, 0x80)));
        assert_eq!(key(50, true), Some(heard(0xA0, 0x2A, 0)));
        assert_eq!(key(105, false), Some(heard(0xA3, 0x1D, 0x81)));
        assert_eq!(key(108, true), Some(heard(0xA5, 0x38, 0x01)));
        for unknown in [0, 7, 8, 92, 93, 121, 122, 123, 255, 256, u32::MAX] {
            assert_eq!(key(unknown, true), None, "{unknown}");
        }
        assert_eq!(button(2, true), Some(Event::Button { message: 0x207, data: 0 }));
        assert_eq!(button(8, false), Some(Event::Button { message: 0x20C, data: 0x10000 }));
        assert_eq!(button(9, true), Some(Event::Button { message: 0x20B, data: 0x20000 }));
        for other in [0, 1, 3, 4, 5, 6, 7, 10, u32::MAX] {
            assert_eq!(button(other, true), None, "{other}");
        }
    }

    #[test]
    fn keycodes_name_ignores_missing_and_none_atoms() {
        let unreachable = |_| -> Result<Vec<u8>, &'static str> { panic!("lookup must not be called") };
        assert_eq!(is_evdev_keycodes(None, unreachable), Ok(false));
        assert_eq!(is_evdev_keycodes(Some(x11rb::NONE), unreachable), Ok(false));

        assert_eq!(is_evdev_keycodes(Some(42), |atom| {
            assert_eq!(atom, 42);
            Ok::<_, &'static str>(b"evdev+aliases(qwerty)".to_vec())
        }), Ok(true));
        assert_eq!(is_evdev_keycodes(Some(42), |atom| {
            assert_eq!(atom, 42);
            Ok::<_, &'static str>(b"xfree86".to_vec())
        }), Ok(false));
        assert_eq!(is_evdev_keycodes(Some(42), |atom| {
            assert_eq!(atom, 42);
            Err("BadAtom")
        }), Err("BadAtom"));
    }

    // Xvfb starts over when its last client leaves, and a client that arrives meanwhile cannot connect: one connection stays until the process ends
    fn keep_the_server_up() {
        static HELD: std::sync::OnceLock<Server> = std::sync::OnceLock::new();
        HELD.get_or_init(|| Server::connect().unwrap());
    }

    fn threads() -> usize {
        let names = fs::read_dir("/proc/self/task").unwrap().filter_map(|task| fs::read_to_string(task.unwrap().path().join("comm")).ok());
        names.filter(|name| name.trim() == "loom-raw-input").count()
    }

    fn wait_for_threads(count: usize) {
        for _ in 0..200 {
            if threads() == count {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("{} threads instead of {count}", threads());
    }

    #[test]
    #[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
    fn keys_are_heard_behind_another_window_until_the_listener_ends() {
        assert_eq!(std::env::var("GPUI_TEST_ISOLATED_DISPLAY").unwrap(), std::env::var("DISPLAY").unwrap());
        keep_the_server_up();
        let other = Server::connect().unwrap();
        let connection = &other.connection;
        let window = connection.generate_id().unwrap();
        let class = WindowClass::INPUT_OUTPUT;
        connection.create_window(0, window, other.root, 0, 0, 200, 200, 0, class, 0, &CreateWindowAux::new()).unwrap().check().unwrap();
        connection.map_window(window).unwrap().check().unwrap();
        connection.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap().check().unwrap();
        let fake = |kind: u8, detail: u8| connection.xtest_fake_input(kind, detail, 0, x11rb::NONE, 0, 0, 0).unwrap().check().unwrap();
        let press = || {
            fake(KEY_PRESS_EVENT, 38);
            fake(KEY_RELEASE_EVENT, 38);
        };
        let letter = || [heard(0x126, 0x1E, 0), heard(0x126, 0x1E, 0x80)];
        let listen = || {
            let (sender, receiver) = mpsc::channel();
            (Listener::listen(move |event| _ = sender.send(event)).unwrap(), receiver)
        };
        let next = |receiver: &mpsc::Receiver<Event>| receiver.recv_timeout(Duration::from_secs(5)).unwrap();

        press();
        assert_eq!(threads(), 0);
        let (listener, events) = listen();
        assert_eq!(connection.get_input_focus().unwrap().reply().unwrap().focus, window);
        press();
        assert_eq!([next(&events), next(&events)], letter());
        fake(BUTTON_PRESS_EVENT, 1);
        fake(BUTTON_RELEASE_EVENT, 1);
        fake(BUTTON_PRESS_EVENT, 8);
        assert_eq!(next(&events), Event::Button { message: 0x20B, data: 0x10000 });
        assert!(is_down(0x05) && !is_down(0x04) && !is_down(0x06));
        fake(BUTTON_RELEASE_EVENT, 8);
        assert_eq!(next(&events), Event::Button { message: 0x20C, data: 0x10000 });
        assert!(!is_down(0x05));

        let grab = connection.grab_keyboard(false, window, x11rb::CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC).unwrap().reply().unwrap();
        assert_eq!(grab.status, x11rb::protocol::xproto::GrabStatus::SUCCESS);
        press();
        assert_eq!([next(&events), next(&events)], letter());

        fake(KEY_PRESS_EVENT, 38);
        fake(KEY_PRESS_EVENT, 105);
        assert_eq!([next(&events), next(&events)], [heard(0x126, 0x1E, 0), heard(0xA3, 0x1D, 0x01)]);
        assert!(is_down(0x126) && is_down(0xA3) && !is_down(0xA2) && !is_down(0x127));
        assert_eq!(threads(), 1);
        drop(listener);
        wait_for_threads(0);
        fake(KEY_RELEASE_EVENT, 105);
        fake(KEY_RELEASE_EVENT, 38);
        assert!(!is_down(0x126) && !is_down(0xA3));
        assert!(events.recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    #[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
    fn a_release_is_heard_while_another_program_holds_the_pointer() {
        assert_eq!(std::env::var("GPUI_TEST_ISOLATED_DISPLAY").unwrap(), std::env::var("DISPLAY").unwrap());
        keep_the_server_up();
        let other = Server::connect().unwrap();
        let connection = &other.connection;
        let fake = |kind: u8, detail: u8| connection.xtest_fake_input(kind, detail, 0, x11rb::NONE, 0, 0, 0).unwrap().check().unwrap();
        let listen = || {
            let (sender, receiver) = mpsc::channel();
            (Listener::release(move || _ = sender.send(())).unwrap(), receiver)
        };
        assert!(listen().1.recv_timeout(Duration::from_secs(5)).is_ok());
        for pulled in PULLS {
            fake(BUTTON_PRESS_EVENT, pulled as u8);
            assert!(is_pulled());
            let (_listener, released) = listen();
            let events = protocol::xproto::EventMask::BUTTON_RELEASE;
            let grab = connection.grab_pointer(false, other.root, events, GrabMode::ASYNC, GrabMode::ASYNC, x11rb::NONE, x11rb::NONE, x11rb::CURRENT_TIME);
            assert_eq!(grab.unwrap().reply().unwrap().status, protocol::xproto::GrabStatus::SUCCESS);
            fake(BUTTON_PRESS_EVENT, 8);
            fake(BUTTON_RELEASE_EVENT, 8);
            assert!(released.recv_timeout(Duration::from_millis(300)).is_err());
            fake(BUTTON_RELEASE_EVENT, pulled as u8);
            assert!(released.recv_timeout(Duration::from_secs(5)).is_ok());
            assert!(!is_pulled());
            connection.ungrab_pointer(x11rb::CURRENT_TIME).unwrap().check().unwrap();
        }
    }

    #[test]
    #[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
    fn locked_modifiers_change_no_key() {
        assert_eq!(std::env::var("GPUI_TEST_ISOLATED_DISPLAY").unwrap(), std::env::var("DISPLAY").unwrap());
        keep_the_server_up();
        let other = Server::connect().unwrap();
        let connection = &other.connection;
        let fake = |kind: u8, detail: u8| connection.xtest_fake_input(kind, detail, 0, x11rb::NONE, 0, 0, 0).unwrap().check().unwrap();
        let tap = |detail: u8| {
            fake(KEY_PRESS_EVENT, detail);
            fake(KEY_RELEASE_EVENT, detail);
        };
        let lights = || connection.get_keyboard_control().unwrap().reply().unwrap().led_mask & 3;
        let (sender, receiver) = mpsc::channel();
        let _listener = Listener::listen(move |event| _ = sender.send(event)).unwrap();
        let next = || receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        let tapped = |code: u32| [key(code, true).unwrap(), key(code, false).unwrap()];
        let letters: Vec<Event> = [38, 80].into_iter().flat_map(tapped).collect();
        assert_eq!(lights(), 0);
        for lit in [3, 0] {
            for lock in [66, 77, 78] {
                tap(lock);
                assert_eq!([next(), next()], tapped(lock.into()));
            }
            assert_eq!(lights(), lit);
            tap(38);
            tap(80);
            assert_eq!((0..4).map(|_| next()).collect::<Vec<_>>(), letters);
        }
    }

    #[test]
    #[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
    fn a_lost_connection_ends_the_thread() {
        assert_eq!(std::env::var("GPUI_TEST_ISOLATED_DISPLAY").unwrap(), std::env::var("DISPLAY").unwrap());
        keep_the_server_up();
        let server = Server::connect().unwrap();
        server.select().unwrap();
        let client = server.connection.generate_id().unwrap();
        let class = WindowClass::INPUT_ONLY;
        server.connection.create_window(0, client, server.root, 0, 0, 1, 1, 0, class, 0, &CreateWindowAux::new()).unwrap().check().unwrap();
        let (_stop, stopped) = UnixStream::pair().unwrap();
        let listener = thread::spawn(move || server.follow(&stopped, |_| {}).is_err());
        Server::connect().unwrap().connection.kill_client(client).unwrap().check().unwrap();
        assert!(listener.join().unwrap());
    }
}
