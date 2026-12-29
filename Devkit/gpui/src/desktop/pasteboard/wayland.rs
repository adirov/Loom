use super::{Changes, Clipboard};
use std::{
    hash::{BuildHasher, RandomState},
    sync::LazyLock,
};

static OWN: LazyLock<String> = LazyLock::new(|| format!("application/x-loom-pasteboard-{:016x}", RandomState::new().hash_one(())));

macro_rules! data_control {
    ($name:ident, $protocol:path, $manager_file:ident::$manager:ident, $device_file:ident::$device:ident, $source_file:ident::$source:ident, $offer_file:ident::$offer:ident) => {
        mod $name {
            use super::super::{Changes, Clipboard, Contents, FORMAT_LIMIT, TRANSFER_TIME, locked, receive, send};
            use super::OWN;
            use std::{
                mem,
                os::{fd::AsFd, unix::net::UnixStream},
                sync::{Arc, Mutex},
                thread,
            };
            use wayland_client::{
                Connection, Dispatch, Proxy, QueueHandle, event_created_child,
                protocol::{
                    wl_registry::{self, WlRegistry},
                    wl_seat::{self, WlSeat},
                },
            };
            use $protocol::{
                $device_file::{self, $device},
                $manager_file::{self, $manager},
                $offer_file::{self, $offer},
                $source_file::{self, $source},
            };

            type Formats = Mutex<Vec<String>>;

            #[derive(Default)]
            struct Selection {
                manager: Option<$manager>,
                device: Option<$device>,
                own: Option<$source>,
                foreign: Option<$offer>,
                lost: bool,
                cleared: bool,
                started: bool,
            }

            struct State {
                seat: Option<(u32, WlSeat)>,
                manager: Option<(u32, $manager)>,
                selection: Arc<Mutex<Selection>>,
                changes: Changes,
            }

            struct Desktop {
                connection: Connection,
                queue: QueueHandle<State>,
                selection: Arc<Mutex<Selection>>,
            }

            fn formats(offer: Option<&$offer>) -> Vec<String> {
                offer.and_then(|offer| offer.data::<Formats>()).map(|formats| locked(formats).clone()).unwrap_or_default()
            }

            impl State {
                fn drop_device(&self) {
                    let mut selection = locked(&self.selection);
                    let device = selection.device.take();
                    let foreign = selection.foreign.take();
                    let own = selection.own.take();
                    selection.lost = false;
                    selection.cleared = false;
                    let publish = selection.started && foreign.is_some();
                    drop(selection);
                    if let Some(device) = device {
                        device.destroy();
                    }
                    if let Some(foreign) = foreign {
                        foreign.destroy();
                    }
                    if let Some(own) = own {
                        own.destroy();
                    }
                    if publish {
                        self.changes.publish(&[]);
                    }
                }

                fn sync_device(&self, queue: &QueueHandle<Self>) -> bool {
                    let mut selection = locked(&self.selection);
                    if selection.device.is_some() {
                        return true;
                    }
                    let (Some((_, seat)), Some((_, manager))) = (&self.seat, &self.manager) else {
                        return false;
                    };
                    selection.device = Some(manager.get_data_device(seat, queue, ()));
                    true
                }

                fn select(&self, offer: Option<$offer>) {
                    let found = formats(offer.as_ref());
                    let mut selection = locked(&self.selection);
                    if found.iter().any(|format| *format == *OWN) {
                        selection.cleared = false;
                        return offer.iter().for_each($offer::destroy);
                    }
                    let old = mem::replace(&mut selection.foreign, offer);
                    old.iter().for_each($offer::destroy);
                    if selection.own.is_some() {
                        selection.cleared = selection.foreign.is_none();
                    } else if selection.started && (mem::take(&mut selection.lost) || old.is_some() || selection.foreign.is_some()) {
                        drop(selection);
                        self.changes.publish(&found);
                    }
                }

                fn lose(&self, source: &$source) {
                    let mut selection = locked(&self.selection);
                    source.destroy();
                    if selection.own.as_ref() != Some(source) {
                        return;
                    }
                    selection.own = None;
                    let foreign = selection.foreign.clone();
                    let cleared = mem::take(&mut selection.cleared);
                    let publish = foreign.is_some() || cleared;
                    selection.lost = !publish;
                    drop(selection);
                    if publish {
                        self.changes.publish(&formats(foreign.as_ref()));
                    }
                }
            }

            impl Dispatch<WlRegistry, ()> for State {
                fn event(state: &mut Self, registry: &WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
                    match event {
                        wl_registry::Event::Global { name, interface, version } if interface == WlSeat::interface().name && state.seat.is_none() => {
                            state.seat = Some((name, registry.bind(name, version.min(wl_seat::REQ_RELEASE_SINCE), queue, ())));
                            if locked(&state.selection).started {
                                state.sync_device(queue);
                            }
                        }
                        wl_registry::Event::Global { name, interface, .. } if interface == $manager::interface().name => {
                            let manager: $manager = registry.bind(name, 1, queue, ());
                            let old = state.manager.replace((name, manager.clone()));
                            locked(&state.selection).manager = Some(manager);
                            if let Some((_, old)) = old {
                                old.destroy();
                            }
                            if locked(&state.selection).started {
                                state.sync_device(queue);
                            }
                        }
                        wl_registry::Event::GlobalRemove { name } => {
                            if let Some((_, seat)) = state.seat.take_if(|(id, _)| *id == name) {
                                state.drop_device();
                                if seat.version() >= wl_seat::REQ_RELEASE_SINCE {
                                    seat.release();
                                }
                            } else if let Some((_, manager)) = state.manager.take_if(|(id, _)| *id == name) {
                                locked(&state.selection).manager = None;
                                manager.destroy();
                            }
                        }
                        _ => {}
                    }
                }
            }

            impl Dispatch<WlSeat, ()> for State {
                fn event(_: &mut Self, _: &WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
            }

            impl Dispatch<$manager, ()> for State {
                fn event(_: &mut Self, _: &$manager, _: $manager_file::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
            }

            impl Dispatch<$device, ()> for State {
                fn event(state: &mut Self, device: &$device, event: $device_file::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
                    if locked(&state.selection).device.as_ref() != Some(device) {
                        if let $device_file::Event::Selection { id: Some(offer) }
                        | $device_file::Event::PrimarySelection { id: Some(offer) } = event
                        {
                            offer.destroy();
                        }
                        return;
                    }
                    match event {
                        $device_file::Event::Selection { id } => state.select(id),
                        $device_file::Event::PrimarySelection { id: Some(offer) } => offer.destroy(),
                        _ => {}
                    }
                }

                event_created_child!(State, $device, [$device_file::EVT_DATA_OFFER_OPCODE => ($offer, Formats::default())]);
            }

            impl Dispatch<$offer, Formats> for State {
                fn event(_: &mut Self, _: &$offer, event: $offer_file::Event, formats: &Formats, _: &Connection, _: &QueueHandle<Self>) {
                    if let $offer_file::Event::Offer { mime_type } = event {
                        let mut formats = locked(formats);
                        if formats.len() < FORMAT_LIMIT {
                            formats.push(mime_type);
                        }
                    }
                }
            }

            impl Dispatch<$source, Contents> for State {
                fn event(state: &mut Self, source: &$source, event: $source_file::Event, contents: &Contents, _: &Connection, _: &QueueHandle<Self>) {
                    match event {
                        $source_file::Event::Send { mime_type, fd } => {
                            if let Some((_, data)) = contents.iter().find(|(format, _)| *format == mime_type) {
                                let data = Arc::clone(data);
                                let _ = thread::Builder::new().name("loom-copy".into()).spawn(move || send(fd.into(), &data));
                            }
                        }
                        $source_file::Event::Cancelled => state.lose(source),
                        _ => {}
                    }
                }
            }

            impl Clipboard for Desktop {
                fn formats(&self) -> Vec<String> {
                    formats(locked(&self.selection).foreign.as_ref())
                }

                fn read(&self, format: &str, limit: usize) -> Option<Vec<u8>> {
                    let offer = locked(&self.selection).foreign.clone().filter(|offer| formats(Some(offer)).iter().any(|offered| offered == format))?;
                    let (reader, writer) = UnixStream::pair().ok()?;
                    offer.receive(format.into(), writer.as_fd());
                    self.connection.flush().ok()?;
                    drop(writer);
                    receive(reader, limit, TRANSFER_TIME).filter(|_| offer.is_alive())
                }

                fn offer(&self, contents: Contents) -> bool {
                    let mut selection = locked(&self.selection);
                    let Some(device) = selection.device.clone() else { return false };
                    let source = if contents.is_empty() {
                        None
                    } else {
                        let Some(manager) = selection.manager.clone() else { return false };
                        let formats: Vec<_> = contents.iter().map(|(format, _)| format.clone()).collect();
                        let source = manager.create_data_source(&self.queue, contents);
                        [OWN.clone()].into_iter().chain(formats).for_each(|format| source.offer(format));
                        Some(source)
                    };
                    selection.lost = false;
                    selection.cleared = false;
                    selection.foreign.take().iter().for_each($offer::destroy);
                    selection.own = source;
                    device.set_selection(selection.own.as_ref());
                    self.connection.flush().is_ok()
                }
            }

            pub fn connect(connection: &Connection, changes: Changes) -> Option<Box<dyn Clipboard>> {
                let mut events = connection.new_event_queue();
                let queue = events.handle();
                connection.display().get_registry(&queue, ());
                let mut state = State { seat: None, manager: None, selection: Arc::default(), changes };
                events.roundtrip(&mut state).ok()?;
                if !state.sync_device(&queue) {
                    return None;
                }
                events.roundtrip(&mut state).ok()?;
                let selection = Arc::clone(&state.selection);
                locked(&selection).started = true;
                state.sync_device(&queue);
                let follow = move || while events.blocking_dispatch(&mut state).is_ok() {};
                thread::Builder::new().name("loom-pasteboard".into()).spawn(follow).ok()?;
                Some(Box::new(Desktop { connection: connection.clone(), queue, selection }))
            }
        }
    };
}

data_control!(
    ext,
    wayland_protocols::ext::data_control::v1::client,
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_device_v1::ExtDataControlDeviceV1,
    ext_data_control_source_v1::ExtDataControlSourceV1,
    ext_data_control_offer_v1::ExtDataControlOfferV1
);
data_control!(
    wlr,
    wayland_protocols_wlr::data_control::v1::client,
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_device_v1::ZwlrDataControlDeviceV1,
    zwlr_data_control_source_v1::ZwlrDataControlSourceV1,
    zwlr_data_control_offer_v1::ZwlrDataControlOfferV1
);

pub fn connect(changes: Changes) -> Option<Box<dyn Clipboard>> {
    let connection = wayland_client::Connection::connect_to_env().ok()?;
    ext::connect(&connection, changes).or_else(|| wlr::connect(&connection, changes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use safer_ffi::prelude::char_p;
    use std::{
        io::{Read, Write},
        os::unix::net::UnixStream,
        thread,
    };

    const DEVICE_OFFER: u32 = 0xff00_0000;

    fn text(text: &str) -> Vec<u8> {
        let mut bytes = (text.len() as u32 + 1).to_ne_bytes().to_vec();
        bytes.extend(text.as_bytes());
        bytes.resize(4 + (text.len() + 4) / 4 * 4, 0);
        bytes
    }

    fn event(object: u32, opcode: u32, arguments: &[u8]) -> Vec<u8> {
        [&object.to_ne_bytes()[..], &((arguments.len() as u32 + 8) << 16 | opcode).to_ne_bytes(), arguments].concat()
    }

    fn compositor(mut client: UnixStream, offered: &[&str]) {
        let (mut registry, mut binds) = (0, 0);
        let mut header = [0; 8];
        while client.read_exact(&mut header).is_ok() {
            let [object, code] = [0, 4].map(|at| u32::from_ne_bytes(header[at..at + 4].try_into().unwrap()));
            let mut body = vec![0; (code >> 16) as usize - 8];
            client.read_exact(&mut body).unwrap();
            let created = || u32::from_ne_bytes(body[..4].try_into().unwrap());
            let answer = match (object, code & 0xffff) {
                (1, 0) => event(created(), 0, &0u32.to_ne_bytes()),
                (1, 1) => {
                    registry = created();
                    let global = |name: u32, interface| event(registry, 0, &[&name.to_ne_bytes()[..], &text(interface), &1u32.to_ne_bytes()].concat());
                    [global(1, "wl_seat"), global(2, "ext_data_control_manager_v1")].concat()
                }
                (object, 0) if object == registry => {
                    binds += 1;
                    Vec::new()
                }
                (_, 1) if binds == 2 => {
                    let device = created();
                    let offer = DEVICE_OFFER.to_ne_bytes();
                    let formats = offered.iter().flat_map(|format| event(DEVICE_OFFER, 0, &text(format)));
                    [event(device, 0, &offer), formats.collect(), event(device, 1, &offer)].concat()
                }
                _ => Vec::new(),
            };
            if client.write_all(&answer).is_err() {
                return;
            }
        }
    }

    fn found<const N: usize>(offered: [&'static str; N]) -> Vec<String> {
        extern "C" fn changed(_: char_p::Raw) {}
        let (client, server) = UnixStream::pair().unwrap();
        thread::spawn(move || compositor(server, &offered));
        let connection = wayland_client::Connection::from_socket(client).unwrap();
        ext::connect(&connection, Changes(changed)).unwrap().formats()
    }

    fn read_text(bytes: &[u8]) -> String {
        let len = u32::from_ne_bytes(bytes[..4].try_into().unwrap()) as usize;
        String::from_utf8(bytes[4..4 + len - 1].to_vec()).unwrap()
    }

    fn echo_compositor(mut client: UnixStream, done: std::sync::mpsc::Sender<Vec<String>>) {
        let (mut registry, mut binds, mut manager, mut device, mut source) = (0, 0, 0, 0, 0);
        let mut offered = Vec::new();
        let mut header = [0; 8];
        while client.read_exact(&mut header).is_ok() {
            let [object, code] = [0, 4].map(|at| u32::from_ne_bytes(header[at..at + 4].try_into().unwrap()));
            let mut body = vec![0; (code >> 16) as usize - 8];
            client.read_exact(&mut body).unwrap();
            let created = || u32::from_ne_bytes(body[..4].try_into().unwrap());
            let answer = match (object, code & 0xffff) {
                (1, 0) => event(created(), 0, &0u32.to_ne_bytes()),
                (1, 1) => {
                    registry = created();
                    let global = |name: u32, interface| event(registry, 0, &[&name.to_ne_bytes()[..], &text(interface), &1u32.to_ne_bytes()].concat());
                    [global(1, "wl_seat"), global(2, "ext_data_control_manager_v1")].concat()
                }
                (object, 0) if object == registry => {
                    binds += 1;
                    Vec::new()
                }
                (object, 1) if binds == 2 && device == 0 => {
                    manager = object;
                    device = created();
                    Vec::new()
                }
                (object, 0) if object == manager && manager != 0 => {
                    source = created();
                    offered.clear();
                    Vec::new()
                }
                (object, 0) if object == source && source != 0 => {
                    offered.push(read_text(&body));
                    Vec::new()
                }
                (object, 0) if object == device && device != 0 => {
                    let offer = DEVICE_OFFER.to_ne_bytes();
                    let formats = offered.iter().flat_map(|format| event(DEVICE_OFFER, 0, &text(format)));
                    [event(device, 0, &offer), formats.collect(), event(device, 1, &offer), event(source, 1, &[])].concat()
                }
                (object, 1) if object == source && source != 0 => {
                    let _ = done.send(offered);
                    return;
                }
                _ => Vec::new(),
            };
            if client.write_all(&answer).is_err() {
                return;
            }
        }
    }

    #[test]
    fn a_copy_from_another_loom_program_is_seen() {
        assert_eq!(found(["text/plain"]), ["text/plain"]);
        assert!(found(["text/plain", OWN.as_str()]).is_empty());
        let other = ["text/plain", "application/x-loom-pasteboard"];
        assert_eq!(found(other), other);
    }

    #[test]
    fn own_marker_survives_more_than_format_limit_offers() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
            mpsc,
        };
        use std::time::Duration;
        static PUBLISHED: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn changed(_: char_p::Raw) {
            PUBLISHED.fetch_add(1, Ordering::SeqCst);
        }
        PUBLISHED.store(0, Ordering::SeqCst);
        let (client, server) = UnixStream::pair().unwrap();
        let (done_tx, done_rx) = mpsc::channel();
        thread::spawn(move || echo_compositor(server, done_tx));
        let connection = wayland_client::Connection::from_socket(client).unwrap();
        let clipboard = ext::connect(&connection, Changes(changed)).unwrap();
        let payload: Arc<[u8]> = Arc::from(&b"x"[..]);
        let contents: Vec<_> = (0..260).map(|i| (format!("application/x-loom-test-{i}"), Arc::clone(&payload))).collect();
        assert!(clipboard.offer(contents));
        let offered = done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(offered.len(), 261);
        assert!(clipboard.formats().is_empty());
        assert_eq!(PUBLISHED.load(Ordering::SeqCst), 0);
        assert_eq!(offered.first().map(String::as_str), Some(OWN.as_str()));
    }

    #[derive(Clone, Copy)]
    enum Step {
        OwnEcho,
        SelectionNone,
        SelectionOther(&'static str),
        Cancelled,
    }

    fn encode_steps(steps: &[Step], offered: &[String], source: u32, device: u32, next_offer: &mut u32) -> Vec<u8> {
        let mut out = Vec::new();
        for &step in steps {
            match step {
                Step::OwnEcho => {
                    let id = *next_offer;
                    *next_offer += 1;
                    let offer = id.to_ne_bytes();
                    out.extend(event(device, 0, &offer));
                    for format in offered {
                        out.extend(event(id, 0, &text(format)));
                    }
                    out.extend(event(device, 1, &offer));
                }
                Step::SelectionNone => {
                    out.extend(event(device, 1, &0u32.to_ne_bytes()));
                }
                Step::SelectionOther(mime) => {
                    let id = *next_offer;
                    *next_offer += 1;
                    let offer = id.to_ne_bytes();
                    out.extend(event(device, 0, &offer));
                    out.extend(event(id, 0, &text(mime)));
                    out.extend(event(device, 1, &offer));
                }
                Step::Cancelled => {
                    out.extend(event(source, 1, &[]));
                }
            }
        }
        out
    }

    fn scripted_compositor(
        mut client: UnixStream,
        before_cancel: &[Step],
        after_cancel: &[Step],
        destroyed: std::sync::mpsc::Sender<()>,
        proceed: std::sync::mpsc::Receiver<()>,
    ) {
        let (mut registry, mut binds, mut manager, mut device, mut source) = (0, 0, 0, 0, 0);
        let mut next_offer = DEVICE_OFFER;
        let mut offered = Vec::new();
        let mut header = [0; 8];
        while client.read_exact(&mut header).is_ok() {
            let [object, code] = [0, 4].map(|at| u32::from_ne_bytes(header[at..at + 4].try_into().unwrap()));
            let mut body = vec![0; (code >> 16) as usize - 8];
            client.read_exact(&mut body).unwrap();
            let created = || u32::from_ne_bytes(body[..4].try_into().unwrap());
            let answer = match (object, code & 0xffff) {
                (1, 0) => event(created(), 0, &0u32.to_ne_bytes()),
                (1, 1) => {
                    registry = created();
                    let global = |name: u32, interface| event(registry, 0, &[&name.to_ne_bytes()[..], &text(interface), &1u32.to_ne_bytes()].concat());
                    [global(1, "wl_seat"), global(2, "ext_data_control_manager_v1")].concat()
                }
                (object, 0) if object == registry => {
                    binds += 1;
                    Vec::new()
                }
                (object, 1) if binds == 2 && device == 0 => {
                    manager = object;
                    device = created();
                    Vec::new()
                }
                (object, 0) if object == manager && manager != 0 => {
                    source = created();
                    offered.clear();
                    Vec::new()
                }
                (object, 0) if object == source && source != 0 => {
                    offered.push(read_text(&body));
                    Vec::new()
                }
                (object, 0) if object == device && device != 0 => encode_steps(before_cancel, &offered, source, device, &mut next_offer),
                (object, 1) if object == source && source != 0 => {
                    let _ = destroyed.send(());
                    if after_cancel.is_empty() || proceed.recv().is_err() {
                        return;
                    }
                    encode_steps(after_cancel, &offered, source, device, &mut next_offer)
                }
                _ => Vec::new(),
            };
            if client.write_all(&answer).is_err() {
                return;
            }
        }
    }

    fn run_script(
        changed: extern "C" fn(char_p::Raw),
        before_cancel: &'static [Step],
        after_cancel: &'static [Step],
    ) -> (Box<dyn Clipboard>, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        use std::sync::{Arc, mpsc};
        let (client, server) = UnixStream::pair().unwrap();
        let (destroyed_tx, destroyed_rx) = mpsc::channel();
        let (proceed_tx, proceed_rx) = mpsc::channel();
        thread::spawn(move || scripted_compositor(server, before_cancel, after_cancel, destroyed_tx, proceed_rx));
        let connection = wayland_client::Connection::from_socket(client).unwrap();
        let clipboard = ext::connect(&connection, Changes(changed)).unwrap();
        assert!(clipboard.offer(vec![("text/plain".into(), Arc::from(&b"hello"[..]))]));
        (clipboard, destroyed_rx, proceed_tx)
    }

    fn wait_for_count(counter: &std::sync::atomic::AtomicUsize, expected: usize) {
        use std::sync::atomic::Ordering;
        use std::time::{Duration, Instant};
        let deadline = Instant::now() + Duration::from_secs(5);
        while counter.load(Ordering::SeqCst) < expected && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(counter.load(Ordering::SeqCst), expected);
    }

    #[test]
    fn selection_none_before_cancelled_publishes_clear() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;
        static PUBLISHED: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn changed(_: char_p::Raw) {
            PUBLISHED.fetch_add(1, Ordering::SeqCst);
        }
        PUBLISHED.store(0, Ordering::SeqCst);
        let (clipboard, destroyed_rx, _proceed_tx) = run_script(changed, &[Step::OwnEcho, Step::SelectionNone, Step::Cancelled], &[]);
        destroyed_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(PUBLISHED.load(Ordering::SeqCst), 1);
        assert!(clipboard.formats().is_empty());
    }

    #[test]
    fn selection_none_then_cancelled_then_selection_none_publishes_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;
        static PUBLISHED: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn changed(_: char_p::Raw) {
            PUBLISHED.fetch_add(1, Ordering::SeqCst);
        }
        PUBLISHED.store(0, Ordering::SeqCst);
        let (clipboard, destroyed_rx, proceed_tx) = run_script(
            changed,
            &[Step::OwnEcho, Step::SelectionNone, Step::Cancelled],
            &[Step::SelectionNone, Step::SelectionOther("text/plain")],
        );
        destroyed_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(PUBLISHED.load(Ordering::SeqCst), 1);
        assert!(clipboard.formats().is_empty());
        proceed_tx.send(()).unwrap();
        wait_for_count(&PUBLISHED, 2);
        assert_eq!(clipboard.formats(), ["text/plain"]);
        thread::sleep(Duration::from_millis(20));
        assert_eq!(PUBLISHED.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn selection_other_before_cancelled_publishes_other() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;
        static PUBLISHED: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn changed(_: char_p::Raw) {
            PUBLISHED.fetch_add(1, Ordering::SeqCst);
        }
        PUBLISHED.store(0, Ordering::SeqCst);
        let (clipboard, destroyed_rx, _proceed_tx) =
            run_script(changed, &[Step::OwnEcho, Step::SelectionOther("text/plain"), Step::Cancelled], &[]);
        destroyed_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(PUBLISHED.load(Ordering::SeqCst), 1);
        assert_eq!(clipboard.formats(), ["text/plain"]);
    }

    #[test]
    fn selection_none_then_other_before_cancelled_publishes_other_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;
        static PUBLISHED: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn changed(_: char_p::Raw) {
            PUBLISHED.fetch_add(1, Ordering::SeqCst);
        }
        PUBLISHED.store(0, Ordering::SeqCst);
        let (clipboard, destroyed_rx, _proceed_tx) =
            run_script(changed, &[Step::OwnEcho, Step::SelectionNone, Step::SelectionOther("text/plain"), Step::Cancelled], &[]);
        destroyed_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(PUBLISHED.load(Ordering::SeqCst), 1);
        assert_eq!(clipboard.formats(), ["text/plain"]);
    }

    #[test]
    fn cancelled_without_selection_none_waits_for_selection() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;
        static PUBLISHED: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn changed(_: char_p::Raw) {
            PUBLISHED.fetch_add(1, Ordering::SeqCst);
        }
        PUBLISHED.store(0, Ordering::SeqCst);
        let (clipboard, destroyed_rx, proceed_tx) = run_script(changed, &[Step::OwnEcho, Step::Cancelled], &[Step::SelectionNone]);
        destroyed_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(PUBLISHED.load(Ordering::SeqCst), 0);
        proceed_tx.send(()).unwrap();
        wait_for_count(&PUBLISHED, 1);
        assert!(clipboard.formats().is_empty());
    }

    #[test]
    fn stale_selection_none_before_own_echo_does_not_publish_on_cancelled() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;
        static PUBLISHED: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn changed(_: char_p::Raw) {
            PUBLISHED.fetch_add(1, Ordering::SeqCst);
        }
        PUBLISHED.store(0, Ordering::SeqCst);
        let (clipboard, destroyed_rx, proceed_tx) =
            run_script(changed, &[Step::SelectionNone, Step::OwnEcho, Step::Cancelled], &[Step::SelectionOther("text/plain")]);
        destroyed_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(PUBLISHED.load(Ordering::SeqCst), 0);
        proceed_tx.send(()).unwrap();
        wait_for_count(&PUBLISHED, 1);
        assert_eq!(clipboard.formats(), ["text/plain"]);
    }

    #[derive(Debug, PartialEq, Eq)]
    enum Observed {
        Bound { name: u32, interface: String, version: u32, id: u32 },
        CreatedSource { manager: u32, source: u32 },
        CreatedDevice { manager: u32, seat: u32, device: u32 },
        Destroyed(u32),
        ReleasedSeat(u32),
        SetSelection { device: u32, source: u32 },
    }

    enum WireCmd {
        Global { name: u32, interface: &'static str, version: u32 },
        GlobalRemove { name: u32 },
        SelectionOffer { device: u32, offer: u32, mime: &'static str },
        CancelSource { source: u32 },
    }

    fn u32_at(bytes: &[u8], offset: usize) -> u32 {
        u32::from_ne_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    fn parse_bind(body: &[u8]) -> (u32, String, u32, u32) {
        let name = u32_at(body, 0);
        let len = u32_at(body, 4) as usize;
        let interface = String::from_utf8(body[8..8 + len - 1].to_vec()).unwrap();
        let after = 8 + len.next_multiple_of(4);
        let version = u32_at(body, after);
        let id = u32_at(body, after + 4);
        (name, interface, version, id)
    }

    fn global_event(registry: u32, name: u32, interface: &str, version: u32) -> Vec<u8> {
        event(registry, 0, &[&name.to_ne_bytes()[..], &text(interface), &version.to_ne_bytes()].concat())
    }

    fn run_globals_compositor(
        mut client: UnixStream,
        manager_iface: &'static str,
        cmds: std::sync::mpsc::Receiver<WireCmd>,
        obs: std::sync::mpsc::Sender<Observed>,
        ready: std::sync::mpsc::Sender<u32>,
    ) {
        use std::collections::HashSet;
        let mut registry = 0u32;
        let mut seats = HashSet::new();
        let mut managers = HashSet::new();
        let mut devices = HashSet::new();
        let mut offers = HashSet::new();
        let mut sources = HashSet::new();
        let mut header = [0; 8];
        let mut sent_ready = false;

        client.set_read_timeout(Some(std::time::Duration::from_millis(5))).unwrap();
        loop {
            if sent_ready {
                while let Ok(cmd) = cmds.try_recv() {
                    let bytes = match cmd {
                        WireCmd::Global { name, interface, version } => global_event(registry, name, interface, version),
                        WireCmd::GlobalRemove { name } => event(registry, 1, &name.to_ne_bytes()),
                        WireCmd::SelectionOffer { device, offer, mime } => {
                            offers.insert(offer);
                            let id = offer.to_ne_bytes();
                            [event(device, 0, &id), event(offer, 0, &text(mime)), event(device, 1, &id)].concat()
                        }
                        WireCmd::CancelSource { source } => event(source, 1, &[]),
                    };
                    if client.write_all(&bytes).is_err() {
                        return;
                    }
                }
            }
            match client.read_exact(&mut header) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => continue,
                Err(_) => return,
            }
            let object = u32_at(&header, 0);
            let code = u32_at(&header, 4);
            let size = (code >> 16) as usize - 8;
            let op = (code & 0xffff) as u16;
            let mut body = vec![0; size];
            client.read_exact(&mut body).unwrap();
            let answer = match (object, op) {
                (1, 0) => {
                    let cb = u32_at(&body, 0);
                    if !sent_ready && !devices.is_empty() {
                        sent_ready = true;
                        let _ = ready.send(registry);
                    }
                    event(cb, 0, &0u32.to_ne_bytes())
                }
                (1, 1) => {
                    registry = u32_at(&body, 0);
                    [global_event(registry, 1, "wl_seat", 5), global_event(registry, 2, manager_iface, 1)].concat()
                }
                (obj, 0) if obj == registry => {
                    let (name, interface, version, id) = parse_bind(&body);
                    if interface == "wl_seat" {
                        seats.insert(id);
                    } else if interface == manager_iface {
                        managers.insert(id);
                    }
                    let _ = obs.send(Observed::Bound { name, interface, version, id });
                    Vec::new()
                }
                (obj, 0) if managers.contains(&obj) => {
                    let source = u32_at(&body, 0);
                    sources.insert(source);
                    let _ = obs.send(Observed::CreatedSource { manager: obj, source });
                    Vec::new()
                }
                (obj, 1) if managers.contains(&obj) => {
                    let device = u32_at(&body, 0);
                    let seat = u32_at(&body, 4);
                    devices.insert(device);
                    let _ = obs.send(Observed::CreatedDevice { manager: obj, seat, device });
                    let id = DEVICE_OFFER.to_ne_bytes();
                    offers.insert(DEVICE_OFFER);
                    [event(device, 0, &id), event(DEVICE_OFFER, 0, &text("text/plain")), event(device, 1, &id)].concat()
                }
                (obj, 2) if managers.contains(&obj) => {
                    managers.remove(&obj);
                    let _ = obs.send(Observed::Destroyed(obj));
                    Vec::new()
                }
                (obj, 0) if devices.contains(&obj) => {
                    let source = u32_at(&body, 0);
                    let _ = obs.send(Observed::SetSelection { device: obj, source });
                    Vec::new()
                }
                (obj, 1) if devices.contains(&obj) => {
                    devices.remove(&obj);
                    let _ = obs.send(Observed::Destroyed(obj));
                    Vec::new()
                }
                (obj, op) if seats.contains(&obj) && op == wayland_client::protocol::wl_seat::REQ_RELEASE_OPCODE => {
                    seats.remove(&obj);
                    let _ = obs.send(Observed::ReleasedSeat(obj));
                    Vec::new()
                }
                (obj, 1) if sources.contains(&obj) => {
                    sources.remove(&obj);
                    let _ = obs.send(Observed::Destroyed(obj));
                    Vec::new()
                }
                (obj, 1) if offers.remove(&obj) => {
                    let _ = obs.send(Observed::Destroyed(obj));
                    Vec::new()
                }
                _ => Vec::new(),
            };
            if client.write_all(&answer).is_err() {
                return;
            }
        }
    }

    fn verify_globals_lifecycle(
        manager_iface: &'static str,
        connect_fn: fn(&wayland_client::Connection, Changes) -> Option<Box<dyn Clipboard>>,
        published: &'static std::sync::atomic::AtomicUsize,
        changed: extern "C" fn(char_p::Raw),
    ) {
        use std::sync::{Arc, atomic::Ordering, mpsc};
        use std::time::Duration;
        let wait = Duration::from_secs(2);
        published.store(0, Ordering::SeqCst);

        let (client, server) = UnixStream::pair().unwrap();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (obs_tx, obs_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        thread::spawn(move || run_globals_compositor(server, manager_iface, cmd_rx, obs_tx, ready_tx));

        let connection = wayland_client::Connection::from_socket(client).unwrap();
        let clipboard = connect_fn(&connection, Changes(changed)).unwrap();
        ready_rx.recv_timeout(wait).unwrap();

        let (seat1, mgr1, dev1) = match (obs_rx.recv_timeout(wait).unwrap(), obs_rx.recv_timeout(wait).unwrap(), obs_rx.recv_timeout(wait).unwrap()) {
            (
                Observed::Bound { name: 1, interface: s_iface, version: 5, id: seat1 },
                Observed::Bound { name: 2, interface: m_iface, version: 1, id: mgr1 },
                Observed::CreatedDevice { manager, seat, device },
            ) => {
                assert_eq!(s_iface, "wl_seat");
                assert_eq!(m_iface, manager_iface);
                assert_eq!((manager, seat), (mgr1, seat1));
                (seat1, mgr1, device)
            }
            other => panic!("unexpected initial requests: {other:?}"),
        };
        assert_eq!(clipboard.formats(), ["text/plain"]);

        cmd_tx.send(WireCmd::GlobalRemove { name: 99 }).unwrap();
        cmd_tx.send(WireCmd::Global { name: 10, interface: "wl_seat", version: 5 }).unwrap();
        cmd_tx.send(WireCmd::Global { name: 3, interface: manager_iface, version: 1 }).unwrap();

        let mut saw_mgr1_destroy = false;
        let mut mgr2 = None;
        for _ in 0..2 {
            match obs_rx.recv_timeout(wait).unwrap() {
                Observed::Destroyed(id) if id == mgr1 => saw_mgr1_destroy = true,
                Observed::Bound { name: 3, interface, id, .. } if interface == manager_iface => mgr2 = Some(id),
                other => panic!("unexpected request on replace: {other:?}"),
            }
        }
        assert!(saw_mgr1_destroy, "old manager must be destroyed on replace");
        let mgr2 = mgr2.expect("replacement manager must be bound");

        let payload: Arc<[u8]> = Arc::from(&b"hi"[..]);
        assert!(clipboard.offer(vec![("text/plain".into(), Arc::clone(&payload))]));
        let src1 = match obs_rx.recv_timeout(wait).unwrap() {
            Observed::CreatedSource { manager, source } => {
                assert_eq!(manager, mgr2, "offer must use replacement manager");
                source
            }
            other => panic!("expected CreatedSource on mgr2, got {other:?}"),
        };
        assert_eq!(obs_rx.recv_timeout(wait).unwrap(), Observed::Destroyed(DEVICE_OFFER));
        assert_eq!(obs_rx.recv_timeout(wait).unwrap(), Observed::SetSelection { device: dev1, source: src1 });

        cmd_tx.send(WireCmd::SelectionOffer { device: dev1, offer: DEVICE_OFFER + 1, mime: "text/plain" }).unwrap();
        cmd_tx.send(WireCmd::CancelSource { source: src1 }).unwrap();
        assert_eq!(obs_rx.recv_timeout(wait).unwrap(), Observed::Destroyed(src1));
        wait_for_count(published, 1);
        assert_eq!(clipboard.formats(), ["text/plain"]);

        cmd_tx.send(WireCmd::GlobalRemove { name: 2 }).unwrap();
        cmd_tx.send(WireCmd::GlobalRemove { name: 3 }).unwrap();
        assert_eq!(obs_rx.recv_timeout(wait).unwrap(), Observed::Destroyed(mgr2));

        assert!(!clipboard.offer(vec![("text/plain".into(), Arc::clone(&payload))]));
        assert_eq!(clipboard.formats(), ["text/plain"]);
        assert!(clipboard.offer(Vec::new()));
        assert_eq!(obs_rx.recv_timeout(wait).unwrap(), Observed::Destroyed(DEVICE_OFFER + 1));
        assert_eq!(obs_rx.recv_timeout(wait).unwrap(), Observed::SetSelection { device: dev1, source: 0 });

        cmd_tx.send(WireCmd::Global { name: 4, interface: manager_iface, version: 1 }).unwrap();
        let mgr3 = match obs_rx.recv_timeout(wait).unwrap() {
            Observed::Bound { name: 4, interface, id, .. } if interface == manager_iface => id,
            other => panic!("expected rebind of manager, got {other:?}"),
        };
        assert!(clipboard.offer(vec![("text/plain".into(), Arc::clone(&payload))]));
        let src2 = match obs_rx.recv_timeout(wait).unwrap() {
            Observed::CreatedSource { manager, source } => {
                assert_eq!(manager, mgr3);
                source
            }
            other => panic!("expected CreatedSource on mgr3, got {other:?}"),
        };
        assert_eq!(obs_rx.recv_timeout(wait).unwrap(), Observed::SetSelection { device: dev1, source: src2 });

        cmd_tx.send(WireCmd::SelectionOffer { device: dev1, offer: DEVICE_OFFER + 2, mime: "text/plain" }).unwrap();
        let deadline = std::time::Instant::now() + wait;
        while clipboard.formats() != ["text/plain"] && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(clipboard.formats(), ["text/plain"]);

        cmd_tx.send(WireCmd::GlobalRemove { name: 1 }).unwrap();
        assert_eq!(obs_rx.recv_timeout(wait).unwrap(), Observed::Destroyed(dev1));
        let mut seat1_cleanup = Vec::new();
        for _ in 0..3 {
            seat1_cleanup.push(obs_rx.recv_timeout(wait).unwrap());
        }
        assert!(seat1_cleanup.contains(&Observed::Destroyed(DEVICE_OFFER + 2)));
        assert!(seat1_cleanup.contains(&Observed::Destroyed(src2)));
        assert!(seat1_cleanup.contains(&Observed::ReleasedSeat(seat1)));
        assert_eq!(published.load(Ordering::SeqCst), 2);
        assert!(clipboard.formats().is_empty());
        assert!(!clipboard.offer(Vec::new()));
        assert!(!clipboard.offer(vec![("text/plain".into(), Arc::clone(&payload))]));

        cmd_tx.send(WireCmd::SelectionOffer { device: dev1, offer: DEVICE_OFFER + 3, mime: "text/plain" }).unwrap();
        cmd_tx.send(WireCmd::Global { name: 11, interface: "wl_seat", version: 4 }).unwrap();
        let (seat2, dev2) = match (obs_rx.recv_timeout(wait).unwrap(), obs_rx.recv_timeout(wait).unwrap()) {
            (Observed::Bound { name: 11, interface, version: 4, id: seat2 }, Observed::CreatedDevice { manager, seat, device }) => {
                assert_eq!(interface, "wl_seat");
                assert_eq!((manager, seat), (mgr3, seat2));
                (seat2, device)
            }
            other => panic!("expected v4 seat rebind and device, got {other:?}"),
        };
        let deadline = std::time::Instant::now() + wait;
        while clipboard.formats() != ["text/plain"] && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(clipboard.formats(), ["text/plain"]);

        cmd_tx.send(WireCmd::GlobalRemove { name: 11 }).unwrap();
        assert_eq!(obs_rx.recv_timeout(wait).unwrap(), Observed::Destroyed(dev2));
        cmd_tx.send(WireCmd::Global { name: 12, interface: "wl_seat", version: 5 }).unwrap();
        let mut after_v4_remove = Vec::new();
        loop {
            let item = obs_rx.recv_timeout(wait).unwrap();
            assert_ne!(item, Observed::ReleasedSeat(seat2), "v4 seat must not send release");
            if matches!(item, Observed::Bound { name: 12, ref interface, version: 5, .. } if interface == "wl_seat") {
                break;
            }
            after_v4_remove.push(item);
        }
        assert!(after_v4_remove.contains(&Observed::Destroyed(DEVICE_OFFER)));
    }

    #[test]
    fn ext_globals_destroy_release_and_rebind() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static PUBLISHED: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn changed(_: char_p::Raw) {
            PUBLISHED.fetch_add(1, Ordering::SeqCst);
        }
        verify_globals_lifecycle("ext_data_control_manager_v1", ext::connect, &PUBLISHED, changed);
    }

    #[test]
    fn wlr_globals_destroy_release_and_rebind() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static PUBLISHED: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn changed(_: char_p::Raw) {
            PUBLISHED.fetch_add(1, Ordering::SeqCst);
        }
        verify_globals_lifecycle("zwlr_data_control_manager_v1", wlr::connect, &PUBLISHED, changed);
    }
}
