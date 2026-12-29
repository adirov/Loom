use super::{Changes, Clipboard, Contents, FORMAT_LIMIT, PATIENCE, TRANSFER_TIME, locked};
use crate::desktop::selection::{self, Answers, Owned};
use std::{
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection as _,
    errors::ReplyError,
    protocol::{
        Event,
        xfixes::{ConnectionExt as _, SelectionEventMask},
        xproto::{Atom, AtomEnum, ConnectionExt as _, PropMode, Property, Window},
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        CLIPBOARD_MANAGER,
        INCR,
        LOOM_PASTEBOARD,
        SAVE_TARGETS,
        TARGETS,
    }
}

#[derive(Default)]
struct Selection {
    own: Option<Owned>,
    foreign: Vec<String>,
}

struct Peer {
    connection: RustConnection,
    window: Window,
    atoms: Atoms,
}

fn read_within(bytes_after: u32, limit: usize, incr: Atom, take: impl FnOnce() -> Option<(Atom, Vec<u8>)>) -> Option<Vec<u8>> {
    if bytes_after as usize > limit {
        return None;
    }
    let (kind, value) = take()?;
    (kind != incr && value.len() <= limit).then_some(value)
}

fn take_property(bytes: u32, request: impl FnOnce(u32) -> Option<(Atom, Vec<u8>, u32)>) -> Option<(Atom, Vec<u8>)> {
    let (kind, value, after) = request(bytes.div_ceil(4))?;
    (after == 0).then_some((kind, value))
}

fn read_incr_chunk(
    received_len: usize,
    limit: usize,
    incr: Atom,
    probe: impl FnOnce() -> Option<u32>,
    take: impl FnOnce(u32) -> Option<(Atom, Vec<u8>)>,
) -> Option<Vec<u8>> {
    let remaining = limit.checked_sub(received_len)?;
    let bytes = probe()?;
    read_within(bytes, remaining, incr, || take(bytes))
}

struct Desktop {
    peer: Peer,
    selection: Mutex<Selection>,
}

impl Peer {
    fn connect() -> Option<Self> {
        let (connection, window) = selection::connect()?;
        let atoms = Atoms::new(&connection).ok()?.reply().ok()?;
        Some(Self { connection, window, atoms })
    }

    fn watch(&self) -> Option<()> {
        let events = SelectionEventMask::SET_SELECTION_OWNER | SelectionEventMask::SELECTION_WINDOW_DESTROY | SelectionEventMask::SELECTION_CLIENT_CLOSE;
        self.connection.xfixes_query_version(5, 0).ok()?.reply().ok()?;
        self.connection.xfixes_select_selection_input(self.window, self.atoms.CLIPBOARD, events).ok()?.check().ok()
    }

    fn wait<T>(&self, end: Instant, wanted: impl Fn(Event) -> Option<T>) -> Option<T> {
        let deadline = end.min(Instant::now() + PATIENCE);
        while Instant::now() < deadline {
            match self.connection.poll_for_event().ok()? {
                Some(event) => {
                    if let Some(found) = wanted(event) {
                        return Some(found);
                    }
                }
                None => thread::sleep(Duration::from_millis(1)),
            }
        }
        None
    }

    fn ask(&self, target: Atom) -> Option<()> {
        self.connection.convert_selection(self.window, self.atoms.CLIPBOARD, target, self.atoms.LOOM_PASTEBOARD, CURRENT_TIME).ok()?.check().ok()
    }

    fn fetch(&self, target: Atom, limit: usize, time: Duration) -> Option<Vec<u8>> {
        let end = Instant::now() + time;
        self.ask(target)?;
        let answered = self.wait(end, |event| match event {
            Event::SelectionNotify(e) if e.target == target => Some(e.property),
            _ => None,
        })?;
        self.receive(answered, limit, end)
    }

    fn receive(&self, answered: Atom, limit: usize, end: Instant) -> Option<Vec<u8>> {
        let (connection, property) = (&self.connection, self.atoms.LOOM_PASTEBOARD);
        if answered == NONE {
            return None;
        }
        let probe = || connection.get_property(false, self.window, property, AtomEnum::ANY, 0, 0).ok()?.reply().ok();
        let take = |bytes| {
            take_property(bytes, |words| {
                let reply = connection.get_property(true, self.window, property, AtomEnum::ANY, 0, words).ok()?.reply().ok()?;
                Some((reply.type_, reply.value, reply.bytes_after))
            })
        };
        let found = probe()?;
        if found.type_ != self.atoms.INCR {
            return read_within(found.bytes_after, limit, self.atoms.INCR, || take(found.bytes_after));
        }
        if take(4)?.0 != self.atoms.INCR {
            return None;
        }
        let mut received = Vec::new();
        loop {
            self.wait(end, |event| match event {
                Event::PropertyNotify(e) if e.atom == property && e.state == Property::NEW_VALUE => Some(()),
                _ => None,
            })?;
            let chunk = read_incr_chunk(received.len(), limit, self.atoms.INCR, || probe().map(|reply| reply.bytes_after), take)?;
            if Instant::now() >= end {
                return None;
            }
            if chunk.is_empty() {
                return Some(received);
            }
            received.extend(chunk);
        }
    }

    fn formats(&self, silent: impl FnOnce() -> bool) -> Option<Vec<String>> {
        let targets = self.atoms.TARGETS;
        let answer = |event| match event {
            Event::SelectionNotify(e) if e.target == targets => Some(Some(e.property)),
            Event::XfixesSelectionNotify(_) => Some(None),
            _ => None,
        };
        self.watch()?;
        self.ask(targets)?;
        let mut answered = self.wait(Instant::now() + PATIENCE, answer);
        if answered.is_none() {
            silent().then_some(())?;
        }
        while answered.is_none() {
            answered = answer(self.connection.wait_for_event().ok()?);
        }
        let targets = self.receive(answered??, FORMAT_LIMIT * 4, Instant::now() + TRANSFER_TIME).unwrap_or_default();
        let atoms = targets.as_chunks::<4>().0.iter().map(|bytes| u32::from_ne_bytes(*bytes));
        let names: Vec<_> = atoms.map(|atom| self.connection.get_atom_name(atom)).collect::<Result<_, _>>().ok()?;
        Some(names.into_iter().filter_map(|name| String::from_utf8(name.reply().ok()?.name).ok()).collect())
    }
}

impl Desktop {
    fn owner(&self) -> Result<Window, ReplyError> {
        Ok(self.peer.connection.get_selection_owner(self.peer.atoms.CLIPBOARD)?.reply()?.owner)
    }

    fn changed(&self, changes: Changes) -> Result<(), ReplyError> {
        let owner = self.owner()?;
        if owner == self.peer.window {
            return Ok(());
        }
        let silent = || self.found(owner, Vec::new(), changes).unwrap_or(false);
        let peer = if owner == NONE { None } else { Peer::connect() };
        let Some(formats) = peer.map_or(Some(Vec::new()), |peer| peer.formats(silent)) else { return Ok(()) };
        self.found(owner, formats, changes).map(drop)
    }

    fn found(&self, owner: Window, formats: Vec<String>, changes: Changes) -> Result<bool, ReplyError> {
        let mut selection = locked(&self.selection);
        if self.owner()? != owner {
            return Ok(false);
        }
        let lost = selection.own.take().is_some();
        let had = !std::mem::replace(&mut selection.foreign, formats.clone()).is_empty();
        drop(selection);
        if lost || had || owner != NONE {
            changes.publish(&formats);
        }
        Ok(true)
    }

    fn follow(&self, mut answers: Answers, refresh: mpsc::SyncSender<()>) {
        let connection = &self.peer.connection;
        while let Ok(event) = connection.wait_for_event() {
            let _ = match event {
                Event::XfixesSelectionNotify(e) => {
                    if e.owner == self.peer.window {
                        if let Some(own) = locked(&self.selection).own.as_mut() {
                            own.time = e.selection_timestamp;
                        }
                    } else {
                        let _ = refresh.try_send(());
                    }
                    Ok(())
                }
                Event::SelectionRequest(e) => {
                    let selection = locked(&self.selection);
                    answers.answer(connection, selection.own.as_ref().filter(|_| e.selection == self.peer.atoms.CLIPBOARD), &e)
                }
                Event::PropertyNotify(e) if e.state == Property::DELETE => answers.proceed(connection, &e),
                Event::DestroyNotify(e) => {
                    answers.forget(e.window);
                    Ok(())
                }
                _ => Ok(()),
            };
        }
    }

    fn take(&self, contents: Contents) -> Result<bool, ReplyError> {
        let (connection, window) = (&self.peer.connection, self.peer.window);
        let names: Vec<_> = contents.iter().map(|(name, _)| connection.intern_atom(false, name.as_bytes())).collect::<Result<_, _>>()?;
        let targets: Vec<Atom> = names.into_iter().map(|name| name.reply().map(|reply| reply.atom)).collect::<Result<_, _>>()?;
        let contents: Vec<_> = targets.into_iter().zip(contents).map(|(target, (_, data))| (target, data)).collect();
        let mut selection = locked(&self.selection);
        let owner = if contents.is_empty() { NONE } else { window };
        connection.set_selection_owner(owner, self.peer.atoms.CLIPBOARD, CURRENT_TIME)?.check()?;
        let accepted = self.owner()? == owner;
        if accepted {
            *selection = Selection { own: (owner == window).then_some(Owned { contents, time: CURRENT_TIME }), foreign: Vec::new() };
        }
        Ok(accepted)
    }

    fn hand_over(&self) -> Option<()> {
        let targets: Vec<Atom> = locked(&self.selection).own.as_ref()?.contents.iter().map(|(target, _)| *target).collect();
        let peer = Peer::connect()?;
        let (connection, window, atoms) = (&peer.connection, peer.window, &peer.atoms);
        if connection.get_selection_owner(atoms.CLIPBOARD_MANAGER).ok()?.reply().ok()?.owner == NONE {
            return None;
        }
        connection.change_property32(PropMode::REPLACE, window, atoms.LOOM_PASTEBOARD, AtomEnum::ATOM, &targets).ok()?.check().ok()?;
        connection.convert_selection(window, atoms.CLIPBOARD_MANAGER, atoms.SAVE_TARGETS, atoms.LOOM_PASTEBOARD, CURRENT_TIME).ok()?.check().ok()?;
        peer.wait(Instant::now() + PATIENCE, |event| matches!(event, Event::SelectionNotify(e) if e.selection == atoms.CLIPBOARD_MANAGER).then_some(()))
    }
}

struct Shared(Arc<Desktop>);

impl Clipboard for Shared {
    fn formats(&self) -> Vec<String> {
        locked(&self.0.selection).foreign.clone()
    }

    fn read(&self, format: &str, limit: usize) -> Option<Vec<u8>> {
        let peer = Peer::connect()?;
        let target = peer.connection.intern_atom(true, format.as_bytes()).ok()?.reply().ok()?.atom;
        if target == NONE { None } else { peer.fetch(target, limit, TRANSFER_TIME) }
    }

    fn offer(&self, contents: Contents) -> bool {
        self.0.take(contents).unwrap_or(false)
    }

    fn keep(&self) {
        self.0.hand_over();
    }
}

pub fn connect(changes: Changes) -> Option<Box<dyn Clipboard>> {
    let peer = Peer::connect()?;
    peer.watch()?;
    let answers = Answers::new(&peer.connection)?;
    let desktop = Arc::new(Desktop { peer, selection: Mutex::default() });
    let (refresh, requests) = mpsc::sync_channel(1);
    refresh.try_send(()).ok()?;
    let observer = Arc::clone(&desktop);
    thread::Builder::new().name("loom-pasteboard-formats".into()).spawn(move || {
        while requests.recv().is_ok() {
            let _ = observer.changed(changes);
        }
    }).ok()?;
    let follower = Arc::clone(&desktop);
    thread::Builder::new().name("loom-pasteboard".into()).spawn(move || follower.follow(answers, refresh)).ok()?;
    Some(Box::new(Shared(desktop)))
}

#[cfg(test)]
mod tests {
    use super::{Changes, PATIENCE, Peer, connect, read_incr_chunk, read_within, take_property};
    use safer_ffi::prelude::char_p;
    use std::{
        env, fs,
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };
    use x11rb::{
        CURRENT_TIME,
        connection::Connection as _,
        protocol::{
            Event,
            xproto::{
                Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, PropMode, Property, SELECTION_NOTIFY_EVENT,
                SelectionNotifyEvent, SelectionRequestEvent,
            },
        },
        rust_connection::RustConnection,
        wrapper::ConnectionExt as _,
    };

    fn notify(connection: &RustConnection, asked: SelectionRequestEvent) {
        let answer = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: asked.time,
            requestor: asked.requestor,
            selection: asked.selection,
            target: asked.target,
            property: asked.property,
        };
        connection.send_event(false, asked.requestor, EventMask::NO_EVENT, answer).unwrap();
    }

    fn copy(format: &str) -> mpsc::Sender<()> {
        let owner = Peer::connect().unwrap();
        let format = owner.connection.intern_atom(false, format.as_bytes()).unwrap().reply().unwrap().atom;
        owner.connection.set_selection_owner(owner.window, owner.atoms.CLIPBOARD, CURRENT_TIME).unwrap().check().unwrap();
        let (busy, turns) = mpsc::channel();
        thread::spawn(move || {
            while let Ok(event) = owner.connection.wait_for_event() {
                let Event::SelectionRequest(asked) = event else { continue };
                let _ = turns.recv();
                owner.connection.change_property32(PropMode::REPLACE, asked.requestor, asked.property, AtomEnum::ATOM, &[format]).unwrap();
                notify(&owner.connection, asked);
                owner.connection.flush().unwrap();
            }
        });
        busy
    }

    fn own(chunks: usize) -> Atom {
        let owner = Peer::connect().unwrap();
        let text = owner.connection.intern_atom(false, b"UTF8_STRING").unwrap().reply().unwrap().atom;
        owner.connection.set_selection_owner(owner.window, owner.atoms.CLIPBOARD, CURRENT_TIME).unwrap().check().unwrap();
        thread::spawn(move || {
            let connection = &owner.connection;
            let mut sent = 0;
            while let Ok(event) = connection.wait_for_event() {
                match event {
                    Event::SelectionRequest(asked) => {
                        let events = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
                        connection.change_window_attributes(asked.requestor, &events).unwrap();
                        connection.change_property32(PropMode::REPLACE, asked.requestor, asked.property, owner.atoms.INCR, &[4]).unwrap();
                        notify(connection, asked);
                    }
                    Event::PropertyNotify(event) if event.state == Property::DELETE => {
                        thread::sleep(Duration::from_millis(10));
                        let piece: &[u8] = if sent < chunks { b"text" } else { b"" };
                        sent += 1;
                        let kind = u32::from(AtomEnum::STRING);
                        if connection.change_property8(PropMode::REPLACE, event.window, event.atom, kind, piece).unwrap().check().is_err() {
                            return;
                        }
                    }
                    Event::SelectionClear(_) => return,
                    _ => continue,
                }
                connection.flush().unwrap();
            }
        });
        text
    }

    #[test]
    fn non_incr_read_rejects_post_probe_growth() {
        let (incr, string) = (10, 31);
        assert_eq!(read_within(4, 8, incr, || Some((string, vec![1; 8]))), Some(vec![1; 8]));
        assert_eq!(read_within(4, 8, incr, || Some((string, vec![1; 9]))), None);
        assert_eq!(read_within(9, 8, incr, || panic!("probe already exceeded limit")), None);
        assert_eq!(read_within(4, 8, incr, || None), None);
        assert_eq!(read_within(0, 0, incr, || Some((string, Vec::new()))), Some(Vec::new()));
        assert_eq!(read_within(0, 0, incr, || Some((string, vec![1]))), None);
    }

    #[test]
    fn non_incr_read_rejects_incr_race() {
        let (incr, string) = (10, 31);
        assert_eq!(read_within(4, 8, incr, || Some((incr, vec![4, 0, 0, 0]))), None);
        assert_eq!(read_within(4, 8, incr, || Some((string, vec![4, 0, 0, 0]))), Some(vec![4, 0, 0, 0]));
    }

    #[test]
    fn property_reads_round_up_and_reject_partial_replies() {
        for (bytes, words) in [(0, 0), (1, 1), (4, 1), (5, 2), (u32::MAX, 1 << 30)] {
            let result = take_property(bytes, |length| {
                assert_eq!(length, words);
                Some((31, Vec::new(), 0))
            });
            assert_eq!(result, Some((31, Vec::new())));
        }
        assert_eq!(take_property(4, |_| Some((31, vec![1; 4], 1))), None);
        assert_eq!(take_property(0, |_| Some((31, Vec::new(), 1))), None);
        assert_eq!(read_incr_chunk(3, 8, 10, || Some(5), |bytes| Some((31, vec![1; bytes as usize]))), Some(vec![1; 5]));
    }

    #[test]
    fn incr_chunk_enforces_remaining_limit_and_rejects_incr_type() {
        let (incr, string) = (10, 31);
        assert_eq!(read_incr_chunk(4, 8, incr, || Some(5), |_| panic!("probe already exceeded remaining limit")), None);
        assert_eq!(read_incr_chunk(9, 8, incr, || panic!("received already exceeded limit"), |_| panic!("must not take")), None);
        assert_eq!(read_incr_chunk(4, 8, incr, || None, |_| panic!("probe failed")), None);
        assert_eq!(read_incr_chunk(4, 8, incr, || Some(4), |_| None), None);
        assert_eq!(read_incr_chunk(4, 8, incr, || Some(4), |_| Some((string, vec![1; 5]))), None);
        assert_eq!(read_incr_chunk(4, 8, incr, || Some(4), |_| Some((incr, vec![4, 0, 0, 0]))), None);
        assert_eq!(read_incr_chunk(8, 8, incr, || Some(0), |_| Some((incr, Vec::new()))), None);
        assert_eq!(read_incr_chunk(8, 8, incr, || Some(0), |_| Some((string, Vec::new()))), Some(Vec::new()));
        assert_eq!(read_incr_chunk(4, 8, incr, || Some(4), |_| Some((string, vec![7; 4]))), Some(vec![7; 4]));
    }

    #[test]
    #[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
    fn a_slow_transfer_arrives_and_an_endless_one_is_given_up() {
        assert_eq!(env::var("GPUI_TEST_ISOLATED_DISPLAY").unwrap(), env::var("DISPLAY").unwrap());
        let text = own(3);
        let taken = Peer::connect().unwrap().fetch(text, 64, Duration::from_secs(20));
        assert_eq!(taken.as_deref(), Some(&b"texttexttext"[..]));
        let text = own(500);
        assert_eq!(Peer::connect().unwrap().fetch(text, 1 << 20, Duration::from_millis(200)), None);
    }

    #[test]
    #[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
    fn formats_of_a_busy_program_arrive_until_somebody_else_copies() {
        extern "C" fn changed(_: char_p::Raw) {}
        assert_eq!(env::var("GPUI_TEST_ISOLATED_DISPLAY").unwrap(), env::var("DISPLAY").unwrap());
        let (busy, start, moment) = (copy("busy"), Instant::now(), Duration::from_millis(500));
        let clipboard = connect(Changes(changed)).unwrap();
        assert!(start.elapsed() < PATIENCE);
        let becomes = |formats: &[&str], time: Duration| {
            let end = Instant::now() + time;
            while clipboard.formats() != formats && Instant::now() < end {
                thread::sleep(Duration::from_millis(5));
            }
            clipboard.formats() == formats
        };
        thread::sleep(PATIENCE + moment);
        assert!(clipboard.formats().is_empty());
        drop(busy);
        assert!(becomes(&["busy"], PATIENCE));

        let late = copy("late");
        thread::sleep(moment);
        let next = copy("next");
        drop(late);
        assert!(!becomes(&["late"], moment));
        drop(next);
        assert!(becomes(&["next"], PATIENCE / 2));

        let threads = || {
            let names = fs::read_dir("/proc/self/task").unwrap().map(|task| fs::read_to_string(task.unwrap().path().join("comm")));
            names.flatten().filter(|name| name.starts_with("loom-pasteboard")).count()
        };
        let before = threads();
        let silent = [(); 3].map(|()| {
            let silent = copy("silent");
            assert!(becomes(&[], PATIENCE + moment));
            silent
        });
        assert_eq!(threads(), before);
        drop(copy("last"));
        assert!(becomes(&["last"], PATIENCE / 2));
        drop(silent);
        assert!(!becomes(&["silent"], moment));
    }
}
