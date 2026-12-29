use crate::desktop::selection::{self, Answers, Owned};
use gpui::{Pixels, Point, Window as Surface};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    collections::HashSet,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    thread,
    time::{Duration, Instant},
};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection as _,
    errors::ReplyError,
    protocol::{
        Event,
        xproto::{
            Atom, AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConnectionExt as _, EventMask, PropMode, Property, SelectionRequestEvent, Window,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

const VERSION: u32 = 5;
const OLDEST_VERSION: u32 = 3;
const DEPTH_LIMIT: usize = 64;
const PATIENCE: Duration = Duration::from_secs(5);

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        LOOM_DRAG,
        XdndActionCopy,
        XdndAware,
        XdndDrop,
        XdndEnter,
        XdndFinished,
        XdndLeave,
        XdndPosition,
        XdndProxy,
        XdndSelection,
        XdndStatus,
        URI_LIST: b"text/uri-list",
    }
}

type Spot = (i16, i16);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
    window: Window,
    receiver: Window,
    version: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Word {
    Enter,
    Position(Spot),
    Leave,
    Drop,
}

#[derive(Debug, Default)]
struct Drag {
    target: Option<Target>,
    at: Spot,
    waits: bool,
    has_moved: bool,
    accepted: bool,
    released: Option<Instant>,
    dropped: bool,
}

impl Target {
    fn is(&self, window: Window) -> bool {
        [self.window, self.receiver].contains(&window)
    }

    fn watch(
        self,
        previous: Option<Target>,
        watched: &mut HashSet<Window>,
        mut watch: impl FnMut(Window) -> bool,
    ) -> bool {
        if Some(self) == previous {
            return true;
        }
        let receiver = (self.receiver != self.window).then_some(self.receiver);
        for window in std::iter::once(self.window).chain(receiver) {
            if !watch(window) {
                return false;
            }
            watched.insert(window);
        }
        true
    }
}

impl Drag {
    fn moved(&mut self, target: Option<Target>, at: Spot) -> Vec<(Target, Word)> {
        let mut words = Vec::new();
        if self.target != target {
            words.extend(self.target.map(|old| (old, Word::Leave)));
            words.extend(target.map(|new| (new, Word::Enter)));
            *self = Self { target, ..Self::default() };
        } else if self.at == at {
            return words;
        }
        self.at = at;
        self.has_moved = true;
        words.extend(self.place());
        words
    }

    fn place(&mut self) -> Option<(Target, Word)> {
        let target = self.target.filter(|_| self.has_moved && !self.waits)?;
        (self.waits, self.has_moved) = (true, false);
        Some((target, Word::Position(self.at)))
    }

    fn answered(&mut self, window: Window, accepted: bool, now: Instant) -> Option<(Target, Word)> {
        self.target.filter(|target| target.is(window) && !self.dropped)?;
        (self.accepted, self.waits) = (accepted, false);
        self.place().or_else(|| self.end(now))
    }

    fn released(&mut self, now: Instant) -> Option<(Target, Word)> {
        self.released = Some(now);
        self.end(now)
    }

    fn end(&mut self, now: Instant) -> Option<(Target, Word)> {
        let released = self.released.filter(|_| !self.waits && !self.dropped)?;
        if self.accepted && now.saturating_duration_since(released) < PATIENCE {
            self.dropped = true;
            return Some((self.target?, Word::Drop));
        }
        self.cancelled()
    }

    fn cancelled(&mut self) -> Option<(Target, Word)> {
        let drag = std::mem::take(self);
        Some((drag.target.filter(|_| !drag.dropped)?, Word::Leave))
    }

    fn finished(&mut self, window: Window) -> bool {
        self.dropped && self.lost(window)
    }

    fn lost(&mut self, window: Window) -> bool {
        self.target.is_some_and(|target| target.is(window)) && std::mem::take(self).dropped
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Step {
    #[default]
    Idle,
    Moved,
    Released { at: Spot, again: bool },
    Cancelled,
}

#[derive(Default)]
struct Asked {
    list: Option<Arc<[u8]>>,
    window: Window,
    step: Step,
    is_new: bool,
}

struct Source {
    connection: RustConnection,
    window: Window,
    atoms: Atoms,
    asked: Mutex<Asked>,
}

static SOURCE: OnceLock<Option<Arc<Source>>> = OnceLock::new();

fn uri_list<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Vec<u8> {
    let mut list = Vec::new();
    for path in paths.into_iter().filter(|path| path.is_absolute()) {
        list.extend(b"file://");
        for byte in path.as_os_str().as_bytes() {
            if byte.is_ascii_alphanumeric() || b"/-._~".contains(byte) {
                list.push(*byte);
            } else {
                list.extend(format!("%{byte:02X}").into_bytes());
            }
        }
        list.extend(b"\r\n");
    }
    list
}

impl Source {
    fn connect() -> Option<Arc<Self>> {
        let (connection, window) = selection::connect()?;
        let atoms = Atoms::new(&connection).ok()?.reply().ok()?;
        let answers = Answers::new(&connection)?;
        let source = Arc::new(Self { connection, window, atoms, asked: Mutex::default() });
        let follower = Arc::clone(&source);
        thread::Builder::new().name("loom-drag".into()).spawn(move || follower.follow(answers)).ok()?;
        Some(source)
    }

    fn asked(&self) -> MutexGuard<'_, Asked> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self, window: Window, list: Vec<u8>) {
        *self.asked() = Asked { list: Some(list.into()), window, step: Step::Moved, is_new: true };
        self.wake();
    }

    fn step(&self, step: Step) {
        let mut asked = self.asked();
        if asked.step == Step::Moved {
            (asked.step, asked.is_new) = (step, true);
            drop(asked);
            self.wake();
        }
    }

    fn wake(&self) {
        let asked = self.connection.change_property8(PropMode::APPEND, self.window, self.atoms.LOOM_DRAG, AtomEnum::STRING, &[]);
        if asked.is_ok() {
            let _ = self.connection.flush();
        }
    }

    fn number(&self, window: Window, property: Atom) -> Result<Option<u32>, ReplyError> {
        let reply = self.connection.get_property(false, window, property, AtomEnum::ANY, 0, 1)?.reply()?;
        Ok(reply.value32().and_then(|mut values| values.next()))
    }

    fn target(&self, window: Window) -> Result<Option<Target>, ReplyError> {
        let proxy = self.number(window, self.atoms.XdndProxy)?.filter(|proxy| self.number(*proxy, self.atoms.XdndProxy).is_ok_and(|own| own == Some(*proxy)));
        let receiver = proxy.unwrap_or(window);
        let version = self.number(receiver, self.atoms.XdndAware)?.filter(|version| *version >= OLDEST_VERSION);
        Ok(version.map(|version| Target { window, receiver, version: version.min(VERSION) }))
    }

    fn below(&self, [origin, root]: [Window; 2], step: Step) -> Result<(Option<Target>, Spot), ReplyError> {
        let (mut window, spot) = if let Step::Released { at: (x, y), .. } = step {
            let found = self.connection.translate_coordinates(origin, root, x, y)?.reply()?;
            (found.child, (found.dst_x, found.dst_y))
        } else {
            let found = self.connection.query_pointer(root)?.reply()?;
            (found.child, (found.root_x, found.root_y))
        };
        if window == NONE {
            return Ok((self.target(root)?, spot));
        }
        for _ in 0..DEPTH_LIMIT {
            let target = self.target(window)?;
            if target.is_some() {
                return Ok((target, spot));
            }
            window = self.connection.translate_coordinates(root, window, spot.0, spot.1)?.reply()?.child;
            if window == NONE {
                break;
            }
        }
        Ok((None, spot))
    }

    fn root(&self, window: Window) -> Result<Window, ReplyError> {
        Ok(self.connection.get_geometry(window)?.reply()?.root)
    }

    fn covered(&self, window: Window) -> Result<bool, ReplyError> {
        let root = self.root(window)?;
        let above = self.connection.query_pointer(root)?.reply()?.child;
        let mut own = window;
        while own != above && own != root && own != NONE {
            own = self.connection.query_tree(own)?.reply()?.parent;
        }
        Ok(above != NONE && own != above)
    }

    fn watch(&self, window: Window, events: EventMask) -> bool {
        let asked = self.connection.change_window_attributes(window, &ChangeWindowAttributesAux::new().event_mask(events));
        asked.is_ok_and(|asked| asked.check().is_ok())
    }

    fn say(&self, (target, word): (Target, Word), time: u32) {
        let atoms = &self.atoms;
        let (kind, rest) = match word {
            Word::Enter => (atoms.XdndEnter, [target.version << 24, atoms.URI_LIST, NONE, NONE]),
            Word::Position((x, y)) => (atoms.XdndPosition, [0, u32::from(x as u16) << 16 | u32::from(y as u16), time, atoms.XdndActionCopy]),
            Word::Leave => (atoms.XdndLeave, [0; 4]),
            Word::Drop => (atoms.XdndDrop, [0, time, 0, 0]),
        };
        let [a, b, c, d] = rest;
        let message = ClientMessageEvent::new(32, target.window, kind, [self.window, a, b, c, d]);
        if self.connection.send_event(false, target.receiver, EventMask::NO_EVENT, message).is_ok() {
            let _ = self.connection.flush();
        }
    }

    fn own(&self, list: Arc<[u8]>, time: u32) -> Result<Option<Owned>, ReplyError> {
        self.connection.set_selection_owner(self.window, self.atoms.XdndSelection, time)?.check()?;
        let owner = self.connection.get_selection_owner(self.atoms.XdndSelection)?.reply()?.owner;
        Ok((owner == self.window).then(|| Owned { contents: vec![(self.atoms.URI_LIST, list)], time }))
    }

    fn follow(&self, mut answers: Answers) {
        let events = EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY;
        let (mut drag, mut watched) = (Drag::default(), HashSet::new());
        let (mut own, mut origin, mut time) = (None::<Owned>, [NONE; 2], CURRENT_TIME);
        while let Ok(event) = self.connection.wait_for_event() {
            match event {
                Event::PropertyNotify(e) if e.window == self.window => {
                    let (list, window, step) = {
                        let mut asked = self.asked();
                        if !std::mem::take(&mut asked.is_new) {
                            continue;
                        }
                        (asked.list.take(), asked.window, asked.step)
                    };
                    time = e.time;
                    if let Some(list) = list {
                        drag.cancelled().into_iter().for_each(|word| self.say(word, time));
                        own = self.own(list, time).ok().flatten();
                        origin = [window, self.root(window).unwrap_or(NONE)];
                        watched.insert(window);
                        self.watch(window, events);
                    }
                    if own.is_none() {
                        continue;
                    }
                    if let Step::Released { again: true, .. } = step {
                        drag.cancelled().into_iter().for_each(|word| self.say(word, time));
                    }
                    if matches!(step, Step::Moved | Step::Released { .. }) {
                        let (target, spot) = self.below(origin, step).unwrap_or_default();
                        let target = target.filter(|target| {
                            target.watch(drag.target, &mut watched, |window| {
                                self.watch(window, events)
                            })
                        });
                        drag.moved(target, spot).into_iter().for_each(|word| self.say(word, time));
                    }
                    let end = finish_step(&mut drag, &mut own, step, Instant::now());
                    end.into_iter().for_each(|word| self.say(word, time));
                }
                Event::PropertyNotify(e) if e.state == Property::DELETE => {
                    let _ = answers.proceed(&self.connection, &e);
                }
                Event::ClientMessage(e) if e.window == self.window && e.format == 32 => {
                    let [window, flags, ..] = e.data.as_data32();
                    if e.type_ == self.atoms.XdndStatus {
                        let answer = drag.answered(window, flags & 1 != 0, Instant::now());
                        answer.into_iter().for_each(|word| self.say(word, time));
                    } else if e.type_ == self.atoms.XdndFinished && drag.finished(window) {
                        own = None;
                    }
                }
                Event::SelectionRequest(e) => {
                    let offered = own.as_ref().filter(|own| self.serves(own, &e));
                    let _ = answers.answer(&self.connection, offered, &e);
                }
                Event::DestroyNotify(e) => {
                    answers.forget(e.window);
                    if drag.lost(e.window) {
                        own = None;
                    }
                    if e.window == origin[0] {
                        self.step(Step::Cancelled);
                    }
                }
                _ => {}
            }
            if drag.target.is_none() && answers.are_sent() && self.asked().step != Step::Moved {
                watched.drain().for_each(|window| _ = self.watch(window, EventMask::NO_EVENT));
            }
        }
    }

    fn serves(&self, own: &Owned, event: &SelectionRequestEvent) -> bool {
        let is_current = event.time == CURRENT_TIME || event.time.wrapping_sub(own.time) <= u32::MAX / 2;
        event.selection == self.atoms.XdndSelection && is_current
    }
}

fn handle(surface: &Surface) -> Option<Window> {
    match HasWindowHandle::window_handle(surface).ok()?.as_raw() {
        RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
        _ => None,
    }
}

fn spot(surface: &Surface, at: Point<Pixels>) -> Spot {
    let scale = surface.scale_factor();
    let place = |value: Pixels| (f32::from(value) * scale).round() as i16;
    (place(at.x), place(at.y))
}

fn finish_step(drag: &mut Drag, own: &mut Option<Owned>, step: Step, now: Instant) -> Option<(Target, Word)> {
    match step {
        Step::Released { .. } => drag.released(now),
        Step::Cancelled if drag.dropped => None,
        Step::Cancelled => {
            *own = None;
            drag.cancelled()
        }
        Step::Idle | Step::Moved => None,
    }
}

fn step(step: Step) {
    if let Some(source) = SOURCE.get().and_then(Option::as_ref) {
        source.step(step);
    }
}

pub fn begin(surface: &Surface, files: &[PathBuf]) -> bool {
    let Some(window) = handle(surface) else { return false };
    let list = uri_list(files.iter().map(PathBuf::as_path));
    let Some(source) = SOURCE.get_or_init(Source::connect).as_ref().filter(|_| !list.is_empty()) else { return false };
    source.begin(window, list);
    true
}

pub fn covered(surface: &Surface) -> bool {
    let Some(window) = handle(surface) else { return false };
    let source = SOURCE.get_or_init(Source::connect).as_ref();
    source.is_some_and(|source| source.covered(window).unwrap_or(false))
}

pub fn moved() {
    step(Step::Moved);
}

pub fn released(surface: &Surface, at: Point<Pixels>, again: bool) {
    step(Step::Released { at: spot(surface, at), again });
}

pub fn cancelled() {
    step(Step::Cancelled);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{drops, media::tests::exclusive, panes, window::x11_tests::run};
    use safer_ffi::prelude::*;
    use x11rb::protocol::{
        xproto::{BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConfigureWindowAux, CreateWindowAux, StackMode, WindowClass},
        xtest::ConnectionExt as _,
    };

    const CHAT: Target = Target { window: 7, receiver: 7, version: 5 };
    const DESKTOP: Target = Target { window: 1, receiver: 9, version: 4 };

    #[test]
    fn a_position_waits_for_the_answer_to_the_last_one() {
        let (mut drag, now) = (Drag::default(), Instant::now());
        assert_eq!(drag.moved(None, (1, 1)), []);
        assert_eq!(drag.moved(Some(CHAT), (2, 2)), [(CHAT, Word::Enter), (CHAT, Word::Position((2, 2)))]);
        assert_eq!(drag.moved(Some(CHAT), (3, 3)), []);
        assert_eq!(drag.moved(Some(CHAT), (4, 4)), []);
        assert_eq!(drag.answered(DESKTOP.window, true, now), None);
        assert_eq!(drag.answered(CHAT.window, true, now), Some((CHAT, Word::Position((4, 4)))));
        assert_eq!(drag.answered(CHAT.window, true, now), None);
        assert_eq!(drag.moved(Some(CHAT), (4, 4)), []);
        assert_eq!(
            drag.moved(Some(DESKTOP), (5, 5)),
            [(CHAT, Word::Leave), (DESKTOP, Word::Enter), (DESKTOP, Word::Position((5, 5)))]
        );
        assert_eq!(drag.moved(None, (6, 6)), [(DESKTOP, Word::Leave)]);
    }

    #[test]
    fn a_drop_needs_a_yes_to_the_last_position() {
        let now = Instant::now();
        for (accepted, later, word) in [(true, 0, Word::Drop), (false, 0, Word::Leave), (true, PATIENCE.as_secs(), Word::Leave)] {
            let mut drag = Drag::default();
            drag.moved(Some(CHAT), (2, 2));
            assert_eq!(drag.answered(CHAT.window, true, now), None);
            assert_eq!(drag.moved(Some(CHAT), (3, 3)), [(CHAT, Word::Position((3, 3)))]);
            assert_eq!(drag.released(now), None);
            assert_eq!(drag.answered(CHAT.window, accepted, now + Duration::from_secs(later)), Some((CHAT, word)));
            assert_eq!(drag.answered(CHAT.window, true, now), None);
            assert_eq!(drag.cancelled(), None);
        }
    }

    #[test]
    fn a_target_that_is_gone_hears_nothing() {
        let (mut drag, now) = (Drag::default(), Instant::now());
        drag.moved(Some(CHAT), (2, 2));
        assert!(!drag.lost(DESKTOP.window) && !drag.finished(CHAT.window));
        assert_eq!(drag.target, Some(CHAT));
        assert!(!drag.lost(CHAT.window));
        assert_eq!((drag.released(now), drag.cancelled()), (None, None));

        let mut drag = Drag::default();
        drag.moved(Some(CHAT), (2, 2));
        drag.answered(CHAT.window, true, now);
        assert_eq!(drag.released(now), Some((CHAT, Word::Drop)));
        assert!(!drag.finished(DESKTOP.window) && drag.finished(CHAT.window));
        assert_eq!(drag.target, None);
    }

    #[test]
    fn a_proxy_receiver_is_watched_for_destruction() {
        let mut watched = HashSet::new();
        let mut calls = Vec::new();
        assert!(DESKTOP.watch(None, &mut watched, |window| {
            calls.push(window);
            true
        }));
        assert_eq!(calls, [DESKTOP.window, DESKTOP.receiver]);
        assert!(watched.contains(&DESKTOP.window) && watched.contains(&DESKTOP.receiver));

        let mut drag = Drag::default();
        let now = Instant::now();
        drag.moved(Some(DESKTOP), (2, 2));
        drag.answered(DESKTOP.receiver, true, now);
        assert_eq!(drag.released(now), Some((DESKTOP, Word::Drop)));
        assert!(watched.contains(&DESKTOP.receiver) && drag.lost(DESKTOP.receiver));
        assert_eq!(drag.target, None);

        calls.clear();
        assert!(DESKTOP.watch(Some(DESKTOP), &mut watched, |window| {
            calls.push(window);
            true
        }));
        assert!(calls.is_empty());

        let moved_proxy = Target {
            receiver: 12,
            ..DESKTOP
        };
        assert!(moved_proxy.watch(Some(DESKTOP), &mut watched, |window| {
            calls.push(window);
            true
        }));
        assert_eq!(calls, [DESKTOP.window, 12]);
        assert!(watched.contains(&12));

        let mut direct_watched = HashSet::new();
        calls.clear();
        assert!(CHAT.watch(None, &mut direct_watched, |window| {
            calls.push(window);
            true
        }));
        assert_eq!(calls, [CHAT.window]);
        assert_eq!(direct_watched, HashSet::from([CHAT.window]));

        let mut partial_watched = HashSet::new();
        calls.clear();
        assert!(!DESKTOP.watch(None, &mut partial_watched, |window| {
            calls.push(window);
            window != DESKTOP.receiver
        }));
        assert_eq!(calls, [DESKTOP.window, DESKTOP.receiver]);
        assert_eq!(partial_watched, HashSet::from([DESKTOP.window]));
    }

    #[test]
    fn cancelling_clears_ownership_only_before_a_drop() {
        let now = Instant::now();
        let owned = || Some(Owned { contents: Vec::new(), time: 1 });

        let (mut drag, mut own) = (Drag::default(), owned());
        drag.moved(Some(CHAT), (2, 2));
        assert_eq!(finish_step(&mut drag, &mut own, Step::Cancelled, now), Some((CHAT, Word::Leave)));
        assert!(own.is_none());
        assert_eq!(drag.target, None);
        assert!(!drag.dropped);

        let (mut drag, mut own) = (Drag::default(), owned());
        assert_eq!(finish_step(&mut drag, &mut own, Step::Cancelled, now), None);
        assert!(own.is_none());

        let (mut drag, mut own) = (Drag::default(), owned());
        drag.moved(Some(CHAT), (2, 2));
        drag.answered(CHAT.window, true, now);
        assert_eq!(finish_step(&mut drag, &mut own, Step::Released { at: (2, 2), again: false }, now), Some((CHAT, Word::Drop)));
        assert_eq!(finish_step(&mut drag, &mut own, Step::Cancelled, now), None);
        assert!(own.is_some());
        assert!(drag.dropped);
        assert_eq!(drag.target, Some(CHAT));
        assert!(drag.finished(CHAT.window));
        assert_eq!(drag.target, None);
    }

    #[test]
    fn a_list_names_files_as_escaped_addresses() {
        let list = |paths: &[&str]| String::from_utf8(uri_list(paths.iter().map(Path::new))).unwrap();
        assert_eq!(list(&["/tmp/a.png", "/tmp/b 東%\n.txt"]), "file:///tmp/a.png\r\nfile:///tmp/b%20%E6%9D%B1%25%0A.txt\r\n");
        assert_eq!(list(&["photo.png"]), "");
    }

    struct Taker {
        connection: RustConnection,
        window: Window,
        root: Window,
        atoms: Atoms,
    }

    impl Taker {
        fn connect() -> Self {
            let (connection, window) = selection::connect().unwrap();
            let root = connection.get_geometry(window).unwrap().reply().unwrap().root;
            let atoms = Atoms::new(&connection).unwrap().reply().unwrap();
            Self { connection, window, root, atoms }
        }

        fn window(&self, parent: Window, x: i16) -> Window {
            let window = self.connection.generate_id().unwrap();
            let look = CreateWindowAux::new().override_redirect(1).event_mask(EventMask::PROPERTY_CHANGE);
            self.connection.create_window(0, window, parent, x, 0, 100, 100, 0, WindowClass::INPUT_OUTPUT, 0, &look).unwrap().check().unwrap();
            self.connection.map_window(window).unwrap().check().unwrap();
            window
        }

        fn point(&self, x: i16) {
            self.connection.warp_pointer(NONE, self.root, 0, 0, 0, 0, x, 20).unwrap().check().unwrap();
        }

        fn button(&self, kind: u8) {
            self.connection.xtest_fake_input(kind, 1, 0, self.root, 0, 0, 0).unwrap().check().unwrap();
        }

        fn is_watched(&self, window: Window) -> bool {
            self.connection.get_window_attributes(window).unwrap().reply().unwrap().all_event_masks.contains(EventMask::STRUCTURE_NOTIFY)
        }

        fn set(&self, window: Window, name: Atom, value: u32) {
            self.connection.change_property32(PropMode::REPLACE, window, name, AtomEnum::ATOM, &[value]).unwrap().check().unwrap();
        }

        fn next<T>(&self, wanted: impl Fn(&Event) -> Option<T>) -> T {
            let deadline = Instant::now() + PATIENCE;
            loop {
                if let Some(found) = self.connection.poll_for_event().unwrap().as_ref().and_then(&wanted) {
                    return found;
                }
                assert!(Instant::now() < deadline);
                thread::sleep(Duration::from_millis(1));
            }
        }

        fn hears(&self, kind: Atom, window: Window) -> [u32; 5] {
            let (heard, at, data) = self.next(|event| match event {
                Event::ClientMessage(e) => Some((e.type_, e.window, e.data.as_data32())),
                _ => None,
            });
            assert_eq!((heard, at), (kind, window));
            data
        }

        fn tell(&self, source: Window, kind: Atom, data: [u32; 5]) {
            self.connection.send_event(false, source, EventMask::NO_EVENT, ClientMessageEvent::new(32, source, kind, data)).unwrap().check().unwrap();
        }

        fn enter(&self, window: Window, at: u32) -> (Window, u32) {
            let atoms = &self.atoms;
            let [source, version, kind, ..] = self.hears(atoms.XdndEnter, window);
            assert_eq!((version, kind), (VERSION << 24, atoms.URI_LIST));
            let [from, _, spot, time, action] = self.hears(atoms.XdndPosition, window);
            assert_eq!((from, spot, action), (source, at, atoms.XdndActionCopy));
            assert_ne!(time, CURRENT_TIME);
            (source, time)
        }

        fn answer(&self, source: Window, window: Window, accepted: bool) {
            self.tell(source, self.atoms.XdndStatus, [window, accepted.into(), 0, 0, self.atoms.XdndActionCopy]);
        }

        fn read(&self, time: u32) -> Option<Vec<u8>> {
            let (connection, atoms) = (&self.connection, &self.atoms);
            let taken = |window, delete| connection.get_property(delete, window, atoms.LOOM_DRAG, AtomEnum::ANY, 0, u32::MAX / 4).unwrap().reply().unwrap();
            let window = self.window;
            connection.convert_selection(window, atoms.XdndSelection, atoms.URI_LIST, atoms.LOOM_DRAG, time).unwrap().check().unwrap();
            let property = self.next(|event| match event {
                Event::SelectionNotify(e) => Some(e.property),
                _ => None,
            });
            if property == NONE {
                return None;
            }
            let first = taken(window, true);
            if first.type_ == atoms.URI_LIST {
                return Some(first.value);
            }
            let mut whole = Vec::new();
            loop {
                self.next(|event| match event {
                    Event::PropertyNotify(e) if e.atom == atoms.LOOM_DRAG && e.state == Property::NEW_VALUE => Some(()),
                    _ => None,
                });
                match taken(window, true).value {
                    part if part.is_empty() => return Some(whole),
                    part => whole.extend(part),
                }
            }
        }
    }

    fn spot(x: u32) -> u32 {
        x << 16 | 20
    }

    #[test]
    #[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
    fn files_reach_the_window_below_the_pointer() {
        let _guard = exclusive();
        assert_eq!(std::env::var("GPUI_TEST_ISOLATED_DISPLAY").unwrap(), std::env::var("DISPLAY").unwrap());
        let taker = Taker::connect();
        let (root, atoms) = (taker.root, taker.atoms);
        let origin = taker.window(root, 0);
        let frame = taker.window(root, 200);
        let page = taker.window(frame, 10);
        let deaf = taker.window(root, 400);
        taker.set(page, atoms.XdndAware, 9);
        taker.set(deaf, atoms.XdndAware, OLDEST_VERSION - 1);
        taker.set(root, atoms.XdndProxy, taker.window);
        taker.set(taker.window, atoms.XdndProxy, taker.window);
        taker.set(taker.window, atoms.XdndAware, VERSION);
        let source = Source::connect().unwrap();
        let list = uri_list([Path::new("/tmp/a b.png")]);

        taker.point(250);
        source.begin(origin, list.clone());
        let (from, time) = taker.enter(page, spot(250));
        assert!(taker.is_watched(origin) && taker.is_watched(page));
        taker.point(260);
        source.step(Step::Moved);
        taker.answer(from, page, false);
        assert_eq!(taker.hears(atoms.XdndPosition, page)[2], spot(260));
        source.step(Step::Released { at: (260, 20), again: false });
        taker.point(0);
        source.step(Step::Moved);
        assert_eq!(taker.read(time - 1), None);
        taker.answer(from, page, true);
        let dropped = taker.hears(atoms.XdndDrop, page)[2];
        assert_eq!(taker.read(dropped), Some(list.clone()));
        taker.tell(from, atoms.XdndFinished, [page, 1, atoms.XdndActionCopy, 0, 0]);
        assert_eq!(taker.read(dropped), None);
        assert!(!taker.is_watched(origin) && !taker.is_watched(page));

        let long: Vec<u8> = (0..selection::CHUNK * 5 / 2).map(|index| index as u8).collect();
        taker.point(250);
        source.begin(origin, long.clone());
        taker.enter(page, spot(250));
        assert_eq!(taker.read(CURRENT_TIME), Some(long));
        taker.point(450);
        source.step(Step::Moved);
        taker.hears(atoms.XdndLeave, page);
        taker.point(650);
        source.step(Step::Moved);
        taker.enter(root, spot(650));
        taker.answer(from, root, true);
        source.step(Step::Released { at: (650, 20), again: true });
        taker.hears(atoms.XdndLeave, root);
        taker.enter(root, spot(650));
        taker.answer(from, root, true);
        taker.hears(atoms.XdndDrop, root);

        taker.point(250);
        source.begin(origin, list.clone());
        taker.enter(page, spot(250));
        source.step(Step::Cancelled);
        taker.hears(atoms.XdndLeave, page);

        taker.point(250);
        source.begin(origin, list.clone());
        taker.enter(page, spot(250));
        taker.connection.destroy_window(frame).unwrap().check().unwrap();
        taker.point(650);
        source.step(Step::Moved);
        taker.enter(root, spot(650));
        taker.connection.destroy_window(origin).unwrap().check().unwrap();
        taker.hears(atoms.XdndLeave, root);
        taker.connection.send_event(false, taker.window, EventMask::NO_EVENT, ClientMessageEvent::new(32, taker.window, atoms.LOOM_DRAG, [0; 5])).unwrap().check().unwrap();
        taker.hears(atoms.LOOM_DRAG, taker.window);
    }

    #[test]
    #[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
    fn files_reach_a_window_that_lies_over_this_one() {
        let _guard = exclusive();
        run("Covered", |_, window| {
            let taker = Taker::connect();
            let place = ConfigureWindowAux::new().x(0).y(0);
            taker.connection.configure_window(window, &place).unwrap().check().unwrap();
            let above = taker.window(taker.root, 10);
            taker.set(above, taker.atoms.XdndAware, VERSION);
            let source = Source::connect().unwrap();
            thread::sleep(Duration::from_millis(500));
            taker.point(200);
            assert!(!source.covered(window).unwrap());
            taker.button(BUTTON_PRESS_EVENT);
            taker.point(150);
            taker.point(50);
            let (from, _) = taker.enter(above, spot(50));
            assert!(source.covered(window).unwrap());
            taker.answer(from, above, true);
            taker.button(BUTTON_RELEASE_EVENT);
            taker.hears(taker.atoms.XdndDrop, above);
        });
    }

    #[test]
    #[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
    fn files_follow_the_pointer_over_windows_of_this_program() {
        const MOVED: u32 = 0;
        const DROPPED: u32 = 1;
        const LEFT: u32 = 2;
        static CHANGES: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
        extern "C" fn path(_: char_p::Raw) {}
        extern "C" fn change(kind: u32, _: f32, _: f32) {
            CHANGES.lock().unwrap().push((kind, panes::current()));
        }
        fn until(wanted: (u32, u32)) {
            let deadline = Instant::now() + PATIENCE;
            loop {
                let changes = std::mem::take(&mut *CHANGES.lock().unwrap());
                assert!(changes.iter().all(|change| change.0 != DROPPED || *change == wanted), "{changes:?}");
                if changes.contains(&wanted) {
                    return;
                }
                assert!(Instant::now() < deadline, "{wanted:?}");
                thread::sleep(Duration::from_millis(1));
            }
        }

        let _guard = exclusive();
        drops::loom_host_on_drop(path, change);
        panes::loom_host_open_window(1, c"Second".into(), 200., 200.);
        run("First", |desktop, first| {
            let (taker, second) = (Taker::connect(), desktop.window("Second"));
            let atoms = taker.atoms;
            let page = taker.window(taker.root, 800);
            taker.set(page, atoms.XdndAware, VERSION);
            for (window, x) in [(first, 0), (second.window, 240)] {
                let place = ConfigureWindowAux::new().x(x).y(0).stack_mode(StackMode::ABOVE);
                taker.connection.configure_window(window, &place).unwrap().check().unwrap();
            }
            for (x, pane) in [(50, 0), (300, 1)] {
                taker.point(100);
                taker.button(BUTTON_PRESS_EVENT);
                taker.point(850);
                let (from, _) = taker.enter(page, spot(850));
                taker.answer(from, page, true);
                taker.point(50);
                taker.hears(atoms.XdndLeave, page);
                until((MOVED, 0));
                taker.point(860);
                taker.enter(page, spot(860));
                taker.answer(from, page, true);
                until((LEFT, 0));
                taker.point(870);
                assert_eq!(taker.hears(atoms.XdndPosition, page)[2], spot(870));
                taker.answer(from, page, true);
                taker.point(x);
                taker.hears(atoms.XdndLeave, page);
                until((MOVED, pane));
                taker.button(BUTTON_RELEASE_EVENT);
                until((DROPPED, pane));
            }
        });
    }
}
