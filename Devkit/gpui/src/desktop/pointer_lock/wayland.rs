use super::LoomPointerMove;
use crate::desktop::wayland_queue::{PATIENCE, catch_up, wait};
use gpui::Window;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::{cell::RefCell, time::Instant};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    protocol::{
        wl_callback::{self, WlCallback},
        wl_pointer::{self, WlPointer},
        wl_registry::{self, WlRegistry},
        wl_seat::{self, Capability, WlSeat},
        wl_surface::WlSurface,
    },
};
use wayland_protocols::wp::{
    pointer_constraints::zv1::client::{
        zwp_locked_pointer_v1::{self, ZwpLockedPointerV1},
        zwp_pointer_constraints_v1::{Lifetime, ZwpPointerConstraintsV1},
    },
    relative_pointer::zv1::client::{
        zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1,
        zwp_relative_pointer_v1::{self, ZwpRelativePointerV1},
    },
};

thread_local! {
    static DESK: RefCell<Option<Desk>> = const { RefCell::new(None) };
}

struct Desk {
    connection: Connection,
    surface: Option<WlSurface>,
    scale: f32,
    client: Option<Client>,
}

struct Client {
    queue: EventQueue<State>,
    state: State,
    held: Option<Held>,
}

struct Held {
    lock: ZwpLockedPointerV1,
    motion: ZwpRelativePointerV1,
    is_followed: bool,
}

struct Pointer {
    pointer: WlPointer,
    entered: Option<(u32, WlSurface)>,
}

#[derive(Default)]
struct State {
    constraints: Option<(u32, ZwpPointerConstraintsV1)>,
    motions: Option<(u32, ZwpRelativePointerManagerV1)>,
    seat: Option<(u32, WlSeat)>,
    pointer: Option<Pointer>,
    question: u32,
    answer: Option<u32>,
    is_locked: bool,
    way: (f64, f64),
}

impl State {
    fn drop_pointer(&mut self) {
        self.is_locked = false;
        if let Some(Pointer { pointer, .. }) = self.pointer.take().filter(|p| p.pointer.version() >= wl_pointer::REQ_RELEASE_SINCE) {
            pointer.release();
        }
    }
}

impl Dispatch<WlRegistry, ()> for State {
    fn event(state: &mut Self, registry: &WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
        match event {
            wl_registry::Event::Global { name, interface, .. } if interface == ZwpPointerConstraintsV1::interface().name => {
                if let Some((_, old)) = state.constraints.take() {
                    old.destroy();
                }
                state.constraints = Some((name, registry.bind(name, 1, queue, ())));
            }
            wl_registry::Event::Global { name, interface, .. } if interface == ZwpRelativePointerManagerV1::interface().name => {
                if let Some((_, old)) = state.motions.take() {
                    old.destroy();
                }
                state.motions = Some((name, registry.bind(name, 1, queue, ())));
            }
            wl_registry::Event::Global { name, interface, version } if interface == WlSeat::interface().name && state.seat.is_none() => {
                state.seat = Some((name, registry.bind(name, version.min(wl_seat::REQ_RELEASE_SINCE), queue, ())));
            }
            wl_registry::Event::GlobalRemove { name } => {
                if let Some((_, old)) = state.constraints.take_if(|(id, _)| *id == name) {
                    old.destroy();
                } else if let Some((_, old)) = state.motions.take_if(|(id, _)| *id == name) {
                    old.destroy();
                } else if let Some((_, seat)) = state.seat.take_if(|(id, _)| *id == name) {
                    state.drop_pointer();
                    if seat.version() >= wl_seat::REQ_RELEASE_SINCE {
                        seat.release();
                    }
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(state: &mut Self, seat: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
        if state.seat.as_ref().map(|(_, current)| current) != Some(seat) {
            return;
        }
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(capabilities) } = event else { return };
        if !capabilities.contains(Capability::Pointer) {
            state.drop_pointer();
        } else if state.pointer.is_none() {
            state.pointer = Some(Pointer { pointer: seat.get_pointer(queue, ()), entered: None });
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(state: &mut Self, pointer: &WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(current) = state.pointer.as_mut().filter(|current| &current.pointer == pointer) else { return };
        match event {
            wl_pointer::Event::Enter { serial, surface, .. } => current.entered = Some((serial, surface)),
            wl_pointer::Event::Leave { .. } => current.entered = None,
            _ => {}
        }
    }
}

impl Dispatch<ZwpLockedPointerV1, ()> for State {
    fn event(state: &mut Self, _: &ZwpLockedPointerV1, event: zwp_locked_pointer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            zwp_locked_pointer_v1::Event::Locked => (state.is_locked, state.way) = (true, (0., 0.)),
            zwp_locked_pointer_v1::Event::Unlocked => state.is_locked = false,
            _ => {}
        }
    }
}

impl Dispatch<ZwpRelativePointerV1, ()> for State {
    fn event(state: &mut Self, _: &ZwpRelativePointerV1, event: zwp_relative_pointer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zwp_relative_pointer_v1::Event::RelativeMotion { dx, dy, .. } = event
            && state.is_locked
        {
            state.way = (state.way.0 + dx, state.way.1 + dy);
        }
    }
}

impl Dispatch<WlCallback, u32> for State {
    fn event(state: &mut Self, _: &WlCallback, _: wl_callback::Event, question: &u32, _: &Connection, _: &QueueHandle<Self>) {
        state.answer = Some(*question);
    }
}

delegate_noop!(State: ZwpPointerConstraintsV1);
delegate_noop!(State: ZwpRelativePointerManagerV1);

impl Client {
    fn new(connection: &Connection, end: Instant) -> Self {
        let queue = connection.new_event_queue();
        connection.display().get_registry(&queue.handle(), ());
        let mut client = Self { queue, state: State::default(), held: None };
        for _ in 0..2 {
            client.sync(connection, end);
        }
        client
    }

    fn sync(&mut self, connection: &Connection, end: Instant) -> Option<()> {
        self.state.question = self.state.question.wrapping_add(1);
        let question = self.state.question;
        connection.display().sync(&self.queue.handle(), question);
        wait(&mut self.queue, &mut self.state, end, |state| state.answer.take_if(|answer| *answer == question)).map(drop)
    }

    fn lock(&mut self, connection: &Connection, surface: &WlSurface, end: Instant) -> Option<()> {
        self.sync(connection, end)?;
        let State { constraints: Some((_, constraints)), motions: Some((_, motions)), pointer: Some(Pointer { pointer, entered }), .. } = &self.state
        else {
            return None;
        };
        entered.as_ref().filter(|(_, entered)| entered.id().protocol_id() == surface.id().protocol_id())?;
        let queue = self.queue.handle();
        self.held = Some(Held {
            lock: constraints.lock_pointer(surface, pointer, None, Lifetime::Oneshot, &queue, ()),
            motion: motions.get_relative_pointer(pointer, &queue, ()),
            is_followed: false,
        });
        if self.sync(connection, end).is_none() || !self.state.is_locked {
            self.unlock();
            return None;
        }
        Some(())
    }

    fn catch_up(&mut self) -> bool {
        catch_up(&mut self.queue, &mut self.state).is_some() && self.state.is_locked
    }

    fn conceal(&mut self) {
        if self.held.is_some()
            && let Some(Pointer { pointer, entered: Some((serial, _)) }) = &self.state.pointer
        {
            pointer.set_cursor(*serial, None, 0, 0);
            self.catch_up();
        }
    }

    fn unlock(&mut self) {
        if let Some(held) = self.held.take() {
            held.lock.destroy();
            held.motion.destroy();
            self.state.is_locked = false;
            self.catch_up();
        }
    }
}

fn with<T>(ask: impl FnOnce(&mut Client) -> T) -> Option<T> {
    DESK.with_borrow_mut(|desk| desk.as_mut()?.client.as_mut().map(ask))
}

pub fn pressed(window: &Window) {
    DESK.with_borrow_mut(|desk| {
        if desk.is_none() {
            let connection = window.display_handle().ok().and_then(loom_wayland_window::connection);
            *desk = connection.map(|connection| Desk { connection, surface: None, scale: 1., client: None });
        }
        if let Some(desk) = desk {
            desk.scale = window.scale_factor();
            desk.surface = HasWindowHandle::window_handle(window).ok().and_then(|window| loom_wayland_window::surface(&desk.connection, window));
        }
    });
}

pub fn lock() -> bool {
    let end = Instant::now() + PATIENCE;
    DESK.with_borrow_mut(|desk| {
        let Desk { connection, surface, client, .. } = desk.as_mut()?;
        let surface = surface.as_ref().filter(|surface| surface.is_alive())?;
        client.get_or_insert_with(|| Client::new(connection, end)).lock(connection, surface, end)
    })
    .is_some()
}

pub fn is_held() -> bool {
    with(|client| client.held.is_some()).unwrap_or_default()
}

pub fn starts_following() -> bool {
    with(|client| client.held.as_mut().is_some_and(|held| !std::mem::replace(&mut held.is_followed, true))).unwrap_or_default()
}

pub fn has_news() -> bool {
    with(|client| !client.catch_up() || client.state.way != (0., 0.)).unwrap_or_default()
}

pub fn step() -> (LoomPointerMove, bool) {
    let scale = DESK.with_borrow(|desk| desk.as_ref().map_or(1., |desk| desk.scale));
    with(|client| {
        let is_locked = client.catch_up();
        let (dx, dy) = std::mem::take(&mut client.state.way);
        (LoomPointerMove { dx: dx as f32 * scale, dy: dy as f32 * scale }, is_locked)
    })
    .unwrap_or_default()
}

pub fn conceal() {
    with(Client::conceal);
}

pub fn unlock() {
    with(Client::unlock);
}

pub fn leave() {
    DESK.take();
}

#[cfg(test)]
mod sway_tests;
#[cfg(test)]
mod tests;
