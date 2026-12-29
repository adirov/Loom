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
                own: Option<$source>,
                foreign: Option<$offer>,
                lost: bool,
                started: bool,
            }

            struct State {
                seat: Option<WlSeat>,
                manager: Option<$manager>,
                selection: Arc<Mutex<Selection>>,
                changes: Changes,
            }

            struct Desktop {
                connection: Connection,
                queue: QueueHandle<State>,
                manager: $manager,
                device: $device,
                selection: Arc<Mutex<Selection>>,
            }

            fn formats(offer: Option<&$offer>) -> Vec<String> {
                offer.and_then(|offer| offer.data::<Formats>()).map(|formats| locked(formats).clone()).unwrap_or_default()
            }

            impl State {
                fn select(&self, offer: Option<$offer>) {
                    let found = formats(offer.as_ref());
                    let mut selection = locked(&self.selection);
                    if found.iter().any(|format| *format == *OWN) {
                        return offer.iter().for_each($offer::destroy);
                    }
                    let old = mem::replace(&mut selection.foreign, offer);
                    old.iter().for_each($offer::destroy);
                    if selection.own.is_none() && selection.started && (mem::take(&mut selection.lost) || old.is_some() || selection.foreign.is_some()) {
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
                    selection.lost = foreign.is_none();
                    drop(selection);
                    if foreign.is_some() {
                        self.changes.publish(&formats(foreign.as_ref()));
                    }
                }
            }

            impl Dispatch<WlRegistry, ()> for State {
                fn event(state: &mut Self, registry: &WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
                    let wl_registry::Event::Global { name, interface, .. } = event else { return };
                    if interface == WlSeat::interface().name && state.seat.is_none() {
                        state.seat = Some(registry.bind(name, 1, queue, ()));
                    } else if interface == $manager::interface().name {
                        state.manager = Some(registry.bind(name, 1, queue, ()));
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
                fn event(state: &mut Self, _: &$device, event: $device_file::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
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
                    selection.lost = false;
                    selection.foreign.take().iter().for_each($offer::destroy);
                    selection.own = (!contents.is_empty()).then(|| {
                        let formats: Vec<_> = contents.iter().map(|(format, _)| format.clone()).collect();
                        let source = self.manager.create_data_source(&self.queue, contents);
                        [OWN.clone()].into_iter().chain(formats).for_each(|format| source.offer(format));
                        source
                    });
                    self.device.set_selection(selection.own.as_ref());
                    self.connection.flush().is_ok()
                }
            }

            pub fn connect(connection: &Connection, changes: Changes) -> Option<Box<dyn Clipboard>> {
                let mut events = connection.new_event_queue();
                let queue = events.handle();
                connection.display().get_registry(&queue, ());
                let mut state = State { seat: None, manager: None, selection: Arc::default(), changes };
                events.roundtrip(&mut state).ok()?;
                let manager = state.manager.clone()?;
                let device = manager.get_data_device(state.seat.as_ref()?, &queue, ());
                events.roundtrip(&mut state).ok()?;
                let selection = Arc::clone(&state.selection);
                locked(&selection).started = true;
                let follow = move || while events.blocking_dispatch(&mut state).is_ok() {};
                thread::Builder::new().name("loom-pasteboard".into()).spawn(follow).ok()?;
                Some(Box::new(Desktop { connection: connection.clone(), queue, manager, device, selection }))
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
}
