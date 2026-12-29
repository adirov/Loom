use super::{super::*, *};
use crate::desktop::wayland_queue::fake::{Request, announce, emit, receive};
use std::{
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};
use wayland_client::protocol::{wl_compositor::WlCompositor, wl_display};
use wayland_protocols::wp::{pointer_constraints::zv1::client::zwp_pointer_constraints_v1, relative_pointer::zv1::client::zwp_relative_pointer_manager_v1};

const GLOBALS: [(&str, u32); 4] =
    [("wl_compositor", 6), ("wl_seat", 7), ("zwp_pointer_constraints_v1", 1), ("zwp_relative_pointer_manager_v1", 1)];
const HIDDEN: [u32; 4] = [41, 0, 0, 0];

struct Page;

delegate_noop!(Page: ignore WlRegistry);
delegate_noop!(Page: WlCompositor);
delegate_noop!(Page: ignore WlSurface);

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Locks,
    Refuses,
    IsSilent,
    HasNoProtocols,
}

struct Desktop {
    socket: UnixStream,
    requests: Receiver<Request>,
    connection: Connection,
    registry: u32,
    lock: u32,
    motion: u32,
}

fn bound_interface(arguments: &[u32]) -> Option<String> {
    let len = *arguments.get(1)? as usize;
    let words = arguments.get(2..2 + len.div_ceil(4))?;
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
    std::str::from_utf8(bytes.get(..len.checked_sub(1)?)?).ok().map(str::to_owned)
}

fn serve(mut socket: UnixStream, kind: Kind, requests: &Sender<Request>) -> Option<()> {
    let (mut registries, mut bound, mut surface) = (Vec::new(), [0; GLOBALS.len()], 0);
    loop {
        let (object, opcode, arguments) = receive(&mut socket)?;
        requests.send((object, opcode, arguments.clone())).ok()?;
        let last = arguments.last().copied().unwrap_or_default();
        match (object, opcode) {
            (1, wl_display::REQ_SYNC_OPCODE) if kind != Kind::IsSilent => emit(&socket, last, wl_callback::EVT_DONE_OPCODE, &[0]),
            (1, wl_display::REQ_GET_REGISTRY_OPCODE) => {
                registries.push(last);
                let count = if kind == Kind::HasNoProtocols { 2 } else { GLOBALS.len() };
                for (name, (interface, version)) in GLOBALS.into_iter().enumerate().take(count) {
                    announce(&socket, last, name as u32, interface, version);
                }
            }
            (registry, wl_registry::REQ_BIND_OPCODE) if registries.contains(&registry) => {
                if let Some(interface) = bound_interface(&arguments)
                    && let Some(slot) = GLOBALS.iter().position(|(name, _)| *name == interface)
                {
                    bound[slot] = last;
                    if slot == 1 {
                        emit(&socket, last, wl_seat::EVT_CAPABILITIES_OPCODE, &[1]);
                    }
                }
            }
            (object, 0) if object == bound[0] => surface = last,
            (object, wl_seat::REQ_GET_POINTER_OPCODE) if object == bound[1] => emit(&socket, last, wl_pointer::EVT_ENTER_OPCODE, &[41, surface, 0, 0]),
            (object, zwp_pointer_constraints_v1::REQ_LOCK_POINTER_OPCODE) if object == bound[2] && kind == Kind::Locks => {
                emit(&socket, arguments[0], zwp_locked_pointer_v1::EVT_LOCKED_OPCODE, &[]);
            }
            _ => {}
        }
    }
}

impl Desktop {
    fn start(kind: Kind) -> Self {
        let (client, socket) = UnixStream::pair().unwrap();
        let (ask, requests) = mpsc::channel();
        let (server, end) = (socket.try_clone().unwrap(), socket.try_clone().unwrap());
        thread::spawn(move || {
            _ = thread::spawn(move || serve(server, kind, &ask)).join();
            _ = end.shutdown(Shutdown::Both);
        });
        let connection = Connection::from_socket(client).unwrap();
        let handle = connection.new_event_queue::<Page>().handle();
        let compositor: WlCompositor = connection.display().get_registry(&handle, ()).bind(0, 6, &handle, ());
        let surface = Some(compositor.create_surface(&handle, ()));
        DESK.set(Some(Desk { connection: connection.clone(), surface, scale: 2., client: None }));
        Self { socket, requests, connection, registry: 0, lock: 0, motion: 0 }
    }

    fn take_requests(&mut self) -> Vec<Request> {
        let asked: Vec<Request> = self.requests.try_iter().collect();
        if let Some(request) = asked.iter().rfind(|request| request.0 == 1 && request.1 == wl_display::REQ_GET_REGISTRY_OPCODE) {
            self.registry = request.2[0];
        }
        asked
    }

    fn lock_requests(&mut self) -> Vec<Request> {
        assert!(loom_pointer_lock());
        let asked = self.take_requests();
        self.lock = asked.iter().rfind(|request| request.1 == zwp_pointer_constraints_v1::REQ_LOCK_POINTER_OPCODE && request.2.len() == 5).unwrap().2[0];
        self.motion = asked.iter().rfind(|request| request.1 == zwp_relative_pointer_manager_v1::REQ_GET_RELATIVE_POINTER_OPCODE && request.2.len() == 2).unwrap().2[0];
        asked
    }

    fn lock(&mut self) {
        _ = self.lock_requests();
    }

    fn answers(&self) -> bool {
        let mut queue = self.connection.new_event_queue();
        self.connection.display().sync(&queue.handle(), 1);
        wait(&mut queue, &mut State::default(), Instant::now() + PATIENCE, |state| state.answer).is_some()
    }

    fn push(&self, dx: i32, dy: i32) {
        let [dx, dy] = [dx, dy].map(|way| (way * 256) as u32);
        emit(&self.socket, self.motion, zwp_relative_pointer_v1::EVT_RELATIVE_MOTION_OPCODE, &[0, 0, dx, dy, 0, 0]);
        assert!(self.answers());
    }

    fn hides(&self) -> bool {
        conceal();
        assert!(self.answers());
        self.requests.try_iter().any(|request| request.2 == HIDDEN)
    }
}

#[test]
fn a_locked_mouse_reports_its_way_in_pixels_until_it_is_let_go() {
    let mut desktop = Desktop::start(Kind::Locks);
    desktop.lock();
    assert!(!loom_pointer_lock());
    assert!(desktop.hides());
    assert!(starts_following() && !starts_following());
    assert!(!has_news());
    desktop.push(12, -7);
    desktop.push(3, 0);
    assert!(has_news());
    assert_eq!(loom_pointer_move(), LoomPointerMove { dx: 30., dy: -14. });
    assert_eq!(loom_pointer_move(), LoomPointerMove::default());

    loom_pointer_unlock();
    assert!(!loom_pointer_locked() && !is_held());
    assert!(desktop.answers());
    let asked: Vec<Request> = desktop.requests.try_iter().collect();
    assert!([desktop.lock, desktop.motion].iter().all(|object| asked.contains(&(*object, 0, vec![]))));
    assert!(!desktop.hides());
}

#[test]
fn a_lock_that_the_desktop_ends_brings_the_last_way() {
    let mut desktop = Desktop::start(Kind::Locks);
    desktop.lock();
    desktop.push(5, 0);
    emit(&desktop.socket, desktop.lock, zwp_locked_pointer_v1::EVT_UNLOCKED_OPCODE, &[]);
    desktop.push(90, 0);
    assert!(has_news() && loom_pointer_locked());
    assert_eq!(loom_pointer_move(), LoomPointerMove { dx: 10., dy: 0. });
    assert!(!loom_pointer_locked());

    desktop.lock();
    desktop.socket.shutdown(Shutdown::Both).unwrap();
    assert!(!desktop.answers());
    assert_eq!(loom_pointer_move(), LoomPointerMove::default());
    assert!(!loom_pointer_locked());
}

#[test]
fn a_desktop_that_does_not_lock_holds_a_click_up_once_at_most() {
    for (kind, limit) in [(Kind::Refuses, PATIENCE), (Kind::HasNoProtocols, PATIENCE), (Kind::IsSilent, PATIENCE * 2)] {
        let (_desktop, start) = (Desktop::start(kind), Instant::now());
        assert!(!lock() && !is_held());
        assert!(start.elapsed() < limit);
    }
}

fn bound_id(asked: &[Request], registry: u32, name: u32) -> u32 {
    *asked
        .iter()
        .find(|(object, opcode, args)| *object == registry && *opcode == wl_registry::REQ_BIND_OPCODE && args.first() == Some(&name))
        .unwrap()
        .2
        .last()
        .unwrap()
}

fn has_lock_requests(asked: &[Request]) -> bool {
    asked.iter().any(|(_, opcode, args)| {
        (*opcode == zwp_pointer_constraints_v1::REQ_LOCK_POINTER_OPCODE && args.len() == 5)
            || (*opcode == zwp_relative_pointer_manager_v1::REQ_GET_RELATIVE_POINTER_OPCODE && args.len() == 2)
    })
}

#[test]
fn a_removed_constraint_or_relative_pointer_global_is_destroyed_and_blocks_locking() {
    for (name, destroy_opcode) in [(2, zwp_pointer_constraints_v1::REQ_DESTROY_OPCODE), (3, zwp_relative_pointer_manager_v1::REQ_DESTROY_OPCODE)] {
        let mut desktop = Desktop::start(Kind::Locks);
        let initial = desktop.lock_requests();
        let old_id = bound_id(&initial, desktop.registry, name);
        loom_pointer_unlock();
        assert!(desktop.answers());
        let _ = desktop.take_requests();

        emit(&desktop.socket, desktop.registry, wl_registry::EVT_GLOBAL_REMOVE_OPCODE, &[name]);
        assert!(!loom_pointer_lock() && !is_held());
        assert!(desktop.answers());
        let asked = desktop.take_requests();
        assert!(asked.contains(&(old_id, destroy_opcode, vec![])));
        assert!(!has_lock_requests(&asked));

        assert!(!loom_pointer_lock() && !is_held());
        assert!(desktop.answers());
        assert!(!has_lock_requests(&desktop.take_requests()));

        let (interface, version) = GLOBALS[name as usize];
        announce(&desktop.socket, desktop.registry, name + 10, interface, version);
        let rebound = desktop.lock_requests();
        assert_ne!(bound_id(&rebound, desktop.registry, name + 10), old_id);
        loom_pointer_unlock();
    }
}

#[test]
fn a_replaced_constraint_or_relative_pointer_global_destroys_the_old_one_and_uses_the_new_one() {
    for (old_name, interface, new_name, destroy_opcode, lock_opcode, lock_args_len) in [
        (2, "zwp_pointer_constraints_v1", 4, zwp_pointer_constraints_v1::REQ_DESTROY_OPCODE, zwp_pointer_constraints_v1::REQ_LOCK_POINTER_OPCODE, 5),
        (
            3,
            "zwp_relative_pointer_manager_v1",
            5,
            zwp_relative_pointer_manager_v1::REQ_DESTROY_OPCODE,
            zwp_relative_pointer_manager_v1::REQ_GET_RELATIVE_POINTER_OPCODE,
            2,
        ),
    ] {
        let mut desktop = Desktop::start(Kind::Locks);
        let initial = desktop.lock_requests();
        let old_id = bound_id(&initial, desktop.registry, old_name);
        loom_pointer_unlock();
        assert!(desktop.answers());
        let _ = desktop.take_requests();

        announce(&desktop.socket, desktop.registry, new_name, interface, 1);
        let asked = desktop.lock_requests();
        let new_id = bound_id(&asked, desktop.registry, new_name);
        assert_ne!(new_id, old_id);
        assert!(asked.contains(&(old_id, destroy_opcode, vec![])));
        assert!(asked.iter().any(|(object, opcode, args)| *object == new_id && *opcode == lock_opcode && args.len() == lock_args_len));
        assert!(!asked.iter().any(|(object, opcode, args)| *object == old_id && *opcode == lock_opcode && args.len() == lock_args_len));

        loom_pointer_unlock();
        assert!(desktop.answers());
        let _ = desktop.take_requests();

        emit(&desktop.socket, desktop.registry, wl_registry::EVT_GLOBAL_REMOVE_OPCODE, &[old_name]);
        desktop.lock();
        assert!(desktop.answers());
        assert!(!desktop.take_requests().contains(&(new_id, destroy_opcode, vec![])));
        loom_pointer_unlock();
    }
}

#[test]
fn seat_and_pointer_release_ignore_stale_and_rebind() {
    let (client, mut server) = UnixStream::pair().unwrap();
    server.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let connection = Connection::from_socket(client).unwrap();
    let queue = connection.new_event_queue();
    let handle = queue.handle();
    let registry = connection.display().get_registry(&handle, ());
    let page_queue = connection.new_event_queue::<Page>();
    let page_handle = page_queue.handle();
    let compositor: WlCompositor = connection.display().get_registry(&page_handle, ()).bind(0, 6, &page_handle, ());
    let surface_a = compositor.create_surface(&page_handle, ());
    let surface_b = compositor.create_surface(&page_handle, ());
    let mut state = State::default();
    let drain = |server: &mut UnixStream| -> Vec<Request> {
        let _ = connection.flush();
        std::iter::from_fn(|| receive(server)).collect()
    };
    let _ = drain(&mut server);
    let registry_event = |state: &mut State, event| {
        <State as Dispatch<WlRegistry, ()>>::event(state, &registry, event, &(), &connection, &handle);
    };
    let seat_event = |state: &mut State, seat: &WlSeat, capabilities| {
        <State as Dispatch<WlSeat, ()>>::event(
            state,
            seat,
            wl_seat::Event::Capabilities { capabilities: WEnum::Value(capabilities) },
            &(),
            &connection,
            &handle,
        );
    };
    let pointer_enter = |state: &mut State, pointer: &WlPointer, serial: u32, surface: &WlSurface| {
        <State as Dispatch<WlPointer, ()>>::event(
            state,
            pointer,
            wl_pointer::Event::Enter { serial, surface: surface.clone(), surface_x: 0., surface_y: 0. },
            &(),
            &connection,
            &handle,
        );
    };
    let pointer_leave = |state: &mut State, pointer: &WlPointer, serial: u32, surface: &WlSurface| {
        <State as Dispatch<WlPointer, ()>>::event(
            state,
            pointer,
            wl_pointer::Event::Leave { serial, surface: surface.clone() },
            &(),
            &connection,
            &handle,
        );
    };
    let sent_pos = |requests: &[Request], object: u32, opcode: u16| -> Option<usize> {
        requests.iter().position(|(target, op, _)| *target == object && *op == opcode)
    };
    let bound_version = |requests: &[Request], target: u32| -> Option<u32> {
        requests.iter().find_map(|(object, opcode, args)| {
            if *object != registry.id().protocol_id() || *opcode != wl_registry::REQ_BIND_OPCODE {
                return None;
            }
            let name = *args.first()?;
            let len = usize::try_from(*args.get(1)?).ok()?;
            let version = *args.get(2 + len.div_ceil(4))?;
            (name == target).then_some(version)
        })
    };

    registry_event(&mut state, wl_registry::Event::Global { name: 1, interface: "wl_seat".into(), version: 7 });
    let first_seat = state.seat.as_ref().unwrap().1.clone();
    let after_bind_v7 = drain(&mut server);
    assert_eq!(bound_version(&after_bind_v7, 1), Some(wl_seat::REQ_RELEASE_SINCE));
    assert_eq!(first_seat.version(), wl_seat::REQ_RELEASE_SINCE);

    registry_event(&mut state, wl_registry::Event::Global { name: 10, interface: "wl_seat".into(), version: 5 });
    let after_dup = drain(&mut server);
    assert_eq!(state.seat.as_ref().map(|(id, _)| *id), Some(1));
    assert_eq!(bound_version(&after_dup, 10), None);
    assert!(first_seat.is_alive());

    seat_event(&mut state, &first_seat, Capability::Pointer);
    let first_pointer = state.pointer.as_ref().unwrap().pointer.clone();
    let after_get_ptr1 = drain(&mut server);
    assert!(sent_pos(&after_get_ptr1, first_seat.id().protocol_id(), wl_seat::REQ_GET_POINTER_OPCODE).is_some());

    pointer_enter(&mut state, &first_pointer, 11, &surface_a);
    assert_eq!(state.pointer.as_ref().and_then(|p| p.entered.as_ref()), Some(&(11, surface_a.clone())));
    state.is_locked = true;

    registry_event(&mut state, wl_registry::Event::GlobalRemove { name: 99 });
    assert_eq!(state.seat.as_ref().map(|(id, _)| *id), Some(1));
    assert!(first_seat.is_alive());
    assert!(first_pointer.is_alive());
    assert!(state.is_locked);

    registry_event(&mut state, wl_registry::Event::GlobalRemove { name: 1 });
    let after_remove_v5 = drain(&mut server);
    assert!(state.seat.is_none());
    assert!(state.pointer.is_none());
    assert!(!state.is_locked);
    assert!(!first_pointer.is_alive());
    assert!(!first_seat.is_alive());
    let ptr_release_pos = sent_pos(&after_remove_v5, first_pointer.id().protocol_id(), wl_pointer::REQ_RELEASE_OPCODE).unwrap();
    let seat_release_pos = sent_pos(&after_remove_v5, first_seat.id().protocol_id(), wl_seat::REQ_RELEASE_OPCODE).unwrap();
    assert!(ptr_release_pos < seat_release_pos);

    pointer_enter(&mut state, &first_pointer, 12, &surface_b);
    assert!(state.pointer.is_none());

    registry_event(&mut state, wl_registry::Event::Global { name: 2, interface: "wl_seat".into(), version: 4 });
    let second_seat = state.seat.as_ref().unwrap().1.clone();
    let after_bind_v4 = drain(&mut server);
    assert_eq!(bound_version(&after_bind_v4, 2), Some(4));
    assert_eq!(second_seat.version(), 4);

    seat_event(&mut state, &first_seat, Capability::Pointer);
    let after_stale_cap = drain(&mut server);
    assert!(state.pointer.is_none());
    assert!(sent_pos(&after_stale_cap, first_seat.id().protocol_id(), wl_seat::REQ_GET_POINTER_OPCODE).is_none());

    seat_event(&mut state, &second_seat, Capability::Pointer);
    let second_pointer = state.pointer.as_ref().unwrap().pointer.clone();
    assert_eq!(second_pointer.version(), 4);

    seat_event(&mut state, &first_seat, Capability::empty());
    assert_eq!(state.pointer.as_ref().map(|p| &p.pointer), Some(&second_pointer));
    assert!(second_pointer.is_alive());

    pointer_enter(&mut state, &second_pointer, 21, &surface_a);
    assert_eq!(state.pointer.as_ref().and_then(|p| p.entered.as_ref()), Some(&(21, surface_a.clone())));

    pointer_leave(&mut state, &first_pointer, 22, &surface_a);
    assert_eq!(state.pointer.as_ref().and_then(|p| p.entered.as_ref()), Some(&(21, surface_a.clone())));

    pointer_enter(&mut state, &first_pointer, 23, &surface_b);
    assert_eq!(state.pointer.as_ref().and_then(|p| p.entered.as_ref()), Some(&(21, surface_a.clone())));

    pointer_leave(&mut state, &second_pointer, 24, &surface_a);
    assert_eq!(state.pointer.as_ref().and_then(|p| p.entered.as_ref()), None);

    pointer_enter(&mut state, &second_pointer, 25, &surface_b);
    assert_eq!(state.pointer.as_ref().and_then(|p| p.entered.as_ref()), Some(&(25, surface_b.clone())));

    registry_event(&mut state, wl_registry::Event::GlobalRemove { name: 1 });
    assert_eq!(state.seat.as_ref().map(|(id, _)| *id), Some(2));
    assert!(second_seat.is_alive());
    assert!(second_pointer.is_alive());

    registry_event(&mut state, wl_registry::Event::GlobalRemove { name: 2 });
    let after_remove_v4 = drain(&mut server);
    assert!(state.seat.is_none());
    assert!(state.pointer.is_none());
    assert!(!second_pointer.is_alive());
    assert!(sent_pos(&after_remove_v4, second_pointer.id().protocol_id(), wl_pointer::REQ_RELEASE_OPCODE).is_some());
    assert!(sent_pos(&after_remove_v4, second_seat.id().protocol_id(), wl_seat::REQ_RELEASE_OPCODE).is_none());

    registry_event(&mut state, wl_registry::Event::Global { name: 3, interface: "wl_seat".into(), version: 2 });
    let third_seat = state.seat.as_ref().unwrap().1.clone();
    seat_event(&mut state, &third_seat, Capability::Pointer);
    let third_pointer = state.pointer.as_ref().unwrap().pointer.clone();
    assert_eq!(third_pointer.version(), 2);

    registry_event(&mut state, wl_registry::Event::GlobalRemove { name: 3 });
    let after_remove_v2 = drain(&mut server);
    assert!(state.seat.is_none());
    assert!(state.pointer.is_none());
    assert!(sent_pos(&after_remove_v2, third_pointer.id().protocol_id(), wl_pointer::REQ_RELEASE_OPCODE).is_none());
    assert!(sent_pos(&after_remove_v2, third_seat.id().protocol_id(), wl_seat::REQ_RELEASE_OPCODE).is_none());
}
