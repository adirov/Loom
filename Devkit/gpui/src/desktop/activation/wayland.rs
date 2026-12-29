use super::LIFETIME;
use crate::desktop::wayland_queue::{PATIENCE, catch_up, wait};
use gpui::TouchPhase;
use raw_window_handle::{DisplayHandle, WindowHandle};
use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Instant,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    protocol::{
        wl_callback::{self, WlCallback},
        wl_keyboard::{self, KeyState, WlKeyboard},
        wl_pointer::{self, ButtonState, WlPointer},
        wl_registry::{self, WlRegistry},
        wl_seat::{self, Capability, WlSeat},
        wl_surface::WlSurface,
    },
};
use wayland_protocols::wp::idle_inhibit::zv1::client::{
    zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1, zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::{
    zwp_pointer_gesture_pinch_v1::{self, ZwpPointerGesturePinchV1},
    zwp_pointer_gestures_v1::{self, ZwpPointerGesturesV1},
};
use wayland_protocols::xdg::activation::v1::client::{
    xdg_activation_token_v1::{self, XdgActivationTokenV1},
    xdg_activation_v1::{self, XdgActivationV1},
};

const TURN_LIMIT: usize = 8;

static SHELL: Mutex<Option<Shell>> = Mutex::new(None);

struct Shell {
    connection: Connection,
    queue: EventQueue<State>,
    state: State,
}

struct Press {
    serial: u32,
    surface: WlSurface,
    received: Instant,
}

struct Seat {
    global: u32,
    seat: WlSeat,
    pointer: Option<WlPointer>,
    keyboard: Option<WlKeyboard>,
    pinch: Option<ZwpPointerGesturePinchV1>,
    pointed: Option<WlSurface>,
    focused: Option<WlSurface>,
}

#[derive(Default)]
struct State {
    activation: Option<(u32, XdgActivationV1)>,
    seat: Option<Seat>,
    press: Option<Press>,
    question: u32,
    answer: Option<String>,
    gestures: Option<(u32, ZwpPointerGesturesV1)>,
    idle: Option<(u32, ZwpIdleInhibitManagerV1)>,
    awake: bool,
    inhibitor: Option<ZwpIdleInhibitorV1>,
    turns: Turns,
}

#[derive(Default)]
struct Turns {
    gestures: VecDeque<f32>,
    claimed: bool,
    begun: bool,
}

impl Seat {
    fn drop_pointer(&mut self) {
        self.pointed = None;
        if let Some(pinch) = self.pinch.take() {
            pinch.destroy();
        }
        if let Some(pointer) = self.pointer.take().filter(|pointer| pointer.version() >= wl_pointer::REQ_RELEASE_SINCE) {
            pointer.release();
        }
    }

    fn drop_keyboard(&mut self) {
        self.focused = None;
        if let Some(keyboard) = self.keyboard.take().filter(|keyboard| keyboard.version() >= wl_keyboard::REQ_RELEASE_SINCE) {
            keyboard.release();
        }
    }
}

impl Turns {
    fn begin(&mut self) {
        if self.gestures.len() == TURN_LIMIT {
            self.gestures.remove(usize::from(self.claimed));
        }
        self.gestures.push_back(0.);
    }

    fn add(&mut self, degrees: f32) {
        if let Some(turn) = self.gestures.back_mut() {
            *turn += degrees;
        }
    }

    fn take(&mut self, phase: TouchPhase) -> Option<(TouchPhase, f32)> {
        match phase {
            TouchPhase::Started => {
                if self.claimed {
                    self.gestures.pop_front();
                }
                self.claimed = !self.gestures.is_empty();
                self.begun = false;
                None
            }
            TouchPhase::Moved => {
                let degrees = std::mem::take(self.gestures.front_mut()?);
                if self.begun {
                    return Some((phase, degrees));
                }
                self.begun = degrees != 0.;
                self.begun.then_some((TouchPhase::Started, degrees))
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.claimed = false;
                let left = self.gestures.pop_front()?;
                std::mem::take(&mut self.begun).then_some((phase, if phase == TouchPhase::Cancelled { 0. } else { left }))
            }
        }
    }
}

impl State {
    fn pressed(&mut self, serial: u32, surface: impl FnOnce(&Seat) -> Option<WlSurface>) {
        self.press = self.seat.as_ref().and_then(surface).map(|surface| Press { serial, surface, received: Instant::now() });
    }

    fn hold_screen(&mut self, queue: &QueueHandle<Self>) {
        let focused = self.seat.as_ref().and_then(|seat| seat.focused.as_ref());
        let pressed = self.press.as_ref().map(|press| &press.surface);
        let surface = focused.into_iter().chain(pressed).find(|surface| self.awake && surface.is_alive());
        let inhibitor = self.idle.as_ref().zip(surface).map(|((_, idle), surface)| idle.create_inhibitor(surface, queue, ()));
        if let Some(old) = std::mem::replace(&mut self.inhibitor, inhibitor) {
            old.destroy();
        }
    }

    fn ask(&mut self) -> u32 {
        self.answer = None;
        self.question = self.question.wrapping_add(1);
        self.question
    }

    fn answered(&mut self, question: u32, answer: String) {
        if question == self.question {
            self.answer = Some(answer);
        }
    }
}

impl Dispatch<WlRegistry, ()> for State {
    fn event(state: &mut Self, registry: &WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
        match event {
            wl_registry::Event::Global { name, interface, .. } if interface == XdgActivationV1::interface().name => {
                if let Some((_, old)) = state.activation.take() {
                    old.destroy();
                }
                state.activation = Some((name, registry.bind(name, 1, queue, ())));
            }
            wl_registry::Event::Global { name, interface, .. } if interface == ZwpIdleInhibitManagerV1::interface().name => {
                if let Some((_, old)) = state.idle.take() {
                    old.destroy();
                }
                state.idle = Some((name, registry.bind(name, 1, queue, ())));
            }
            wl_registry::Event::Global { name, interface, version } if interface == ZwpPointerGesturesV1::interface().name => {
                if let Some((_, old)) = state.gestures.take()
                    && old.version() >= zwp_pointer_gestures_v1::REQ_RELEASE_SINCE
                {
                    old.release();
                }
                state.gestures = Some((name, registry.bind(name, version.min(3), queue, ())));
            }
            wl_registry::Event::Global { name, interface, version } if interface == WlSeat::interface().name && state.seat.is_none() => {
                let seat = registry.bind(name, version.min(7), queue, ());
                state.seat = Some(Seat { global: name, seat, pointer: None, keyboard: None, pinch: None, pointed: None, focused: None });
            }
            wl_registry::Event::GlobalRemove { name } => {
                if let Some((_, activation)) = state.activation.take_if(|(id, _)| *id == name) {
                    activation.destroy();
                    return;
                }
                if let Some((_, idle)) = state.idle.take_if(|(id, _)| *id == name) {
                    idle.destroy();
                    return;
                }
                if let Some((_, gestures)) = state.gestures.take_if(|(id, _)| *id == name) {
                    if gestures.version() >= zwp_pointer_gestures_v1::REQ_RELEASE_SINCE {
                        gestures.release();
                    }
                    return;
                }
                if let Some(mut seat) = state.seat.take_if(|seat| seat.global == name) {
                    seat.drop_pointer();
                    seat.drop_keyboard();
                    if seat.seat.version() >= wl_seat::REQ_RELEASE_SINCE {
                        seat.seat.release();
                    }
                    state.press = None;
                    state.turns = Turns::default();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(state: &mut Self, seat: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
        if state.seat.as_ref().map(|current| &current.seat) != Some(seat) {
            return;
        }
        let (wl_seat::Event::Capabilities { capabilities: WEnum::Value(capabilities) }, Some(seat)) = (event, &mut state.seat) else { return };
        if !capabilities.contains(Capability::Pointer) {
            if seat.pointer.is_some() {
                state.press = None;
            }
            seat.drop_pointer();
            state.turns = Turns::default();
        } else if seat.pointer.is_none() {
            let pointer = seat.seat.get_pointer(queue, ());
            seat.pinch = state.gestures.as_ref().map(|(_, gestures)| gestures.get_pinch_gesture(&pointer, queue, ()));
            seat.pointer = Some(pointer);
        }
        if !capabilities.contains(Capability::Keyboard) {
            if seat.keyboard.is_some() {
                state.press = None;
            }
            seat.drop_keyboard();
        } else if seat.keyboard.is_none() {
            seat.keyboard = Some(seat.seat.get_keyboard(queue, ()));
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(state: &mut Self, pointer: &WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if state.seat.as_ref().and_then(|seat| seat.pointer.as_ref()) != Some(pointer) {
            return;
        }
        match (event, &mut state.seat) {
            (wl_pointer::Event::Enter { surface, .. }, Some(seat)) => seat.pointed = Some(surface),
            (wl_pointer::Event::Leave { .. }, Some(seat)) => seat.pointed = None,
            (wl_pointer::Event::Button { serial, state: WEnum::Value(ButtonState::Pressed), .. }, _) => {
                state.pressed(serial, |seat| seat.pointed.clone());
            }
            _ => {}
        }
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn event(state: &mut Self, keyboard: &WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
        if state.seat.as_ref().and_then(|seat| seat.keyboard.as_ref()) != Some(keyboard) {
            return;
        }
        match (event, &mut state.seat) {
            (wl_keyboard::Event::Enter { surface, .. }, Some(seat)) => {
                seat.focused = Some(surface);
                if state.awake {
                    state.hold_screen(queue);
                }
            }
            (wl_keyboard::Event::Leave { .. }, Some(seat)) => seat.focused = None,
            (wl_keyboard::Event::Key { serial, state: WEnum::Value(KeyState::Pressed), .. }, _) => {
                state.pressed(serial, |seat| seat.focused.clone());
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpPointerGesturesV1, ()> for State {
    fn event(_: &mut Self, _: &ZwpPointerGesturesV1, _: zwp_pointer_gestures_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZwpPointerGesturePinchV1, ()> for State {
    fn event(
        state: &mut Self,
        pinch: &ZwpPointerGesturePinchV1,
        event: zwp_pointer_gesture_pinch_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.seat.as_ref().and_then(|seat| seat.pinch.as_ref()) != Some(pinch) {
            return;
        }
        match event {
            zwp_pointer_gesture_pinch_v1::Event::Begin { .. } => state.turns.begin(),
            zwp_pointer_gesture_pinch_v1::Event::Update { rotation, .. } => state.turns.add(-rotation as f32),
            _ => {}
        }
    }
}

delegate_noop!(State: ZwpIdleInhibitManagerV1);
delegate_noop!(State: ZwpIdleInhibitorV1);

impl Dispatch<XdgActivationV1, ()> for State {
    fn event(_: &mut Self, _: &XdgActivationV1, _: xdg_activation_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<XdgActivationTokenV1, u32> for State {
    fn event(state: &mut Self, object: &XdgActivationTokenV1, event: xdg_activation_token_v1::Event, question: &u32, _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            state.answered(*question, token);
            object.destroy();
        }
    }
}

impl Dispatch<WlCallback, u32> for State {
    fn event(state: &mut Self, _: &WlCallback, _: wl_callback::Event, question: &u32, _: &Connection, _: &QueueHandle<Self>) {
        state.answered(*question, String::new());
    }
}

impl Shell {
    fn new(connection: Connection) -> Option<Self> {
        let queue = connection.new_event_queue();
        connection.display().get_registry(&queue.handle(), ());
        let mut shell = Self { connection, queue, state: State::default() };
        for _ in 0..2 {
            let question = shell.state.ask();
            shell.connection.display().sync(&shell.queue.handle(), question);
            shell.wait();
        }
        shell.catch_up()?;
        Some(shell)
    }

    fn catch_up(&mut self) -> Option<()> {
        catch_up(&mut self.queue, &mut self.state)
    }

    fn wait(&mut self) -> Option<String> {
        wait(&mut self.queue, &mut self.state, Instant::now() + PATIENCE, |state| state.answer.take())
    }

    fn token(&mut self) -> Option<String> {
        self.catch_up()?;
        let press = self.state.press.as_ref().filter(|press| press.received.elapsed() < LIFETIME && press.surface.is_alive())?;
        let (serial, surface) = (press.serial, press.surface.clone());
        let (activation, seat) = (self.state.activation.as_ref()?.1.clone(), self.state.seat.as_ref()?.seat.clone());
        let request = activation.get_activation_token(&self.queue.handle(), self.state.ask());
        request.set_serial(serial, &seat);
        request.set_surface(&surface);
        request.commit();
        self.wait().filter(|token| !token.is_empty())
    }

    fn keep_awake(&mut self, awake: bool) -> bool {
        if self.catch_up().is_some() && std::mem::replace(&mut self.state.awake, awake) != awake {
            self.state.hold_screen(&self.queue.handle());
            _ = self.connection.flush();
        }
        self.state.idle.is_some()
    }

    fn activate(&mut self, surface: &WlSurface, token: &str) {
        if self.catch_up().is_some()
            && let Some((_, activation)) = &self.state.activation
        {
            activation.activate(token.into(), surface);
            _ = self.connection.flush();
        }
    }
}

fn lock() -> MutexGuard<'static, Option<Shell>> {
    SHELL.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn follow(display: DisplayHandle<'_>) {
    *lock() = loom_wayland_window::connection(display).and_then(Shell::new);
}

pub fn leave() {
    lock().take();
}

pub fn heard() {
    if let Ok(mut shell) = SHELL.try_lock() {
        shell.take_if(|shell| shell.catch_up().is_none());
    }
}

pub fn turned(phase: TouchPhase) -> Option<(TouchPhase, f32)> {
    let mut shell = SHELL.try_lock().ok()?;
    let shell = shell.as_mut()?;
    shell.catch_up()?;
    shell.state.turns.take(phase)
}

pub fn token() -> Option<String> {
    lock().as_mut()?.token()
}

pub fn keep_awake(awake: bool) -> Option<bool> {
    Some(lock().as_mut()?.keep_awake(awake))
}

pub fn activate(window: WindowHandle<'_>, token: &str) {
    if let Some(shell) = lock().as_mut()
        && let Some(surface) = loom_wayland_window::surface(&shell.connection, window)
    {
        shell.activate(&surface, token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::wayland_queue::fake::{Request, announce, emit, receive, text};
    use std::{
        os::unix::net::UnixStream,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc::{self, Receiver, Sender},
        },
        thread,
        time::Duration,
    };
    use wayland_client::{
        delegate_noop,
        protocol::{wl_compositor::WlCompositor, wl_display},
    };
    use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibit_manager_v1;

    const DISPLAY: u32 = 1;
    const COMPOSITOR: u32 = 5;
    const SEAT: u32 = 6;
    const ACTIVATION: u32 = 7;
    const GESTURES: u32 = 8;
    const IDLE: u32 = 9;

    struct Client;

    delegate_noop!(Client: ignore WlRegistry);
    delegate_noop!(Client: WlCompositor);
    delegate_noop!(Client: ignore WlSurface);

    struct Desktop {
        socket: UnixStream,
        requests: Receiver<Request>,
        silent: Arc<AtomicBool>,
        shell: Shell,
        windows: EventQueue<Client>,
        compositor: WlCompositor,
        surface: WlSurface,
        registry: u32,
        seat: u32,
        pointer: u32,
        keyboard: u32,
        pinch: u32,
    }

    fn serve(mut socket: UnixStream, requests: &Sender<Request>, silent: &AtomicBool) -> Option<()> {
        let (mut registries, mut activation, mut tokens) = (Vec::new(), 0, Vec::new());
        loop {
            let (object, opcode, arguments) = receive(&mut socket)?;
            let last = arguments.last().copied().unwrap_or_default();
            requests.send((object, opcode, arguments.clone())).ok()?;
            match (object, opcode) {
                (DISPLAY, wl_display::REQ_SYNC_OPCODE) => emit(&socket, last, wl_callback::EVT_DONE_OPCODE, &[0]),
                (DISPLAY, wl_display::REQ_GET_REGISTRY_OPCODE) => {
                    registries.push(last);
                    announce(&socket, last, COMPOSITOR, "wl_compositor", 6);
                    announce(&socket, last, SEAT, "wl_seat", 7);
                    announce(&socket, last, ACTIVATION, "xdg_activation_v1", 1);
                    announce(&socket, last, GESTURES, "zwp_pointer_gestures_v1", 3);
                    announce(&socket, last, IDLE, "zwp_idle_inhibit_manager_v1", 1);
                }
                (registry, wl_registry::REQ_BIND_OPCODE) if registries.contains(&registry) => match arguments[1..].starts_with(&text("wl_seat")) {
                    true => emit(&socket, last, wl_seat::EVT_CAPABILITIES_OPCODE, &[3]),
                    false if arguments[0] == ACTIVATION => activation = last,
                    false => {}
                },
                (object, xdg_activation_v1::REQ_GET_ACTIVATION_TOKEN_OPCODE) if object == activation => tokens.push(last),
                (token, xdg_activation_token_v1::REQ_COMMIT_OPCODE) if tokens.contains(&token) && !silent.load(Ordering::SeqCst) => {
                    emit(&socket, token, xdg_activation_token_v1::EVT_DONE_OPCODE, &text(&format!("token-{}", tokens.len())));
                }
                _ => {}
            }
        }
    }

    impl Desktop {
        fn start() -> Self {
            let mut desktop = Self::start_after(Duration::ZERO);
            desktop.find_devices();
            desktop
        }

        fn start_after(delay: Duration) -> Self {
            let (client, socket) = UnixStream::pair().unwrap();
            let ((send, requests), silent) = (mpsc::channel(), Arc::new(AtomicBool::new(false)));
            let (server, quiet) = (socket.try_clone().unwrap(), Arc::clone(&silent));
            thread::spawn(move || {
                thread::sleep(delay);
                serve(server, &send, &quiet)
            });
            let connection = Connection::from_socket(client).unwrap();
            let shell = Shell::new(connection.clone()).unwrap();
            let queue = connection.new_event_queue::<Client>();
            let globals = connection.display().get_registry(&queue.handle(), ());
            let compositor: WlCompositor = globals.bind(COMPOSITOR, 6, &queue.handle(), ());
            let surface = compositor.create_surface(&queue.handle(), ());
            Self { socket, requests, silent, shell, windows: queue, compositor, surface, registry: 0, seat: 0, pointer: 0, keyboard: 0, pinch: 0 }
        }

        fn sync(&mut self) {
            self.shell.queue.roundtrip(&mut self.shell.state).unwrap();
        }

        fn find_devices(&mut self) {
            (0..3).for_each(|_| self.sync());
            let seen: Vec<Request> = self.requests.try_iter().collect();
            let (registry, _, bound) = seen.iter().rfind(|(_, _, a)| a.len() > 3 && a[1..].starts_with(&text("wl_seat"))).unwrap();
            (self.registry, self.seat) = (*registry, *bound.last().unwrap());
            let device = |opcode| seen.iter().find(|request| (request.0, request.1) == (self.seat, opcode)).unwrap().2[0];
            (self.pointer, self.keyboard) = (device(wl_seat::REQ_GET_POINTER_OPCODE), device(wl_seat::REQ_GET_KEYBOARD_OPCODE));
            let pointer = self.pointer;
            let gesture = seen.iter().find(|(_, opcode, a)| *opcode == zwp_pointer_gestures_v1::REQ_GET_PINCH_GESTURE_OPCODE && a.len() == 2 && a[1] == pointer);
            self.pinch = gesture.unwrap().2[0];
        }

        fn window(&self) -> u32 {
            self.surface.id().protocol_id()
        }

        fn emit(&mut self, object: u32, opcode: u16, arguments: &[u32]) {
            self.sync();
            emit(&self.socket, object, opcode, arguments);
            self.sync();
        }

        fn enter(&mut self) {
            let window = self.window();
            self.emit(self.pointer, wl_pointer::EVT_ENTER_OPCODE, &[1, window, 0, 0]);
            self.emit(self.keyboard, wl_keyboard::EVT_ENTER_OPCODE, &[2, window, 0]);
        }

        fn click(&mut self, serial: u32, state: ButtonState) {
            self.emit(self.pointer, wl_pointer::EVT_BUTTON_OPCODE, &[serial, 0, 0x110, state.into()]);
        }

        fn key(&mut self, serial: u32, state: KeyState) {
            self.emit(self.keyboard, wl_keyboard::EVT_KEY_OPCODE, &[serial, 0, 28, state.into()]);
        }

        fn raised(&mut self, token: &str) -> bool {
            self.sync();
            let arguments = [text(token), vec![self.window()]].concat();
            self.requests.try_iter().any(|request| request.1 == xdg_activation_v1::REQ_ACTIVATE_OPCODE && request.2 == arguments)
        }

        fn inhibitor(&self) -> u32 {
            self.shell.state.inhibitor.as_ref().unwrap().id().protocol_id()
        }

        fn sent(&mut self, opcode: u16, arguments: &[u32]) -> bool {
            self.sync();
            self.requests.try_iter().any(|request| request.1 == opcode && request.2 == arguments)
        }

        fn asked(&mut self) -> Vec<Vec<u32>> {
            self.sync();
            let (seat, window) = (self.seat, self.window());
            let asked = self.requests.try_iter().filter(|(_, opcode, arguments)| match *opcode {
                xdg_activation_token_v1::REQ_SET_SERIAL_OPCODE => arguments.get(1) == Some(&seat),
                xdg_activation_token_v1::REQ_SET_SURFACE_OPCODE => *arguments == [window],
                _ => false,
            });
            asked.map(|(_, _, arguments)| arguments).collect()
        }
    }

    #[test]
    fn a_token_names_the_last_press_and_its_window() {
        let mut desktop = Desktop::start();
        let (seat, window) = (desktop.seat, desktop.window());
        assert_eq!(desktop.shell.token(), None);
        desktop.click(40, ButtonState::Pressed);
        assert_eq!(desktop.shell.token(), None);
        assert!(desktop.asked().is_empty());

        desktop.enter();
        desktop.click(41, ButtonState::Pressed);
        desktop.click(42, ButtonState::Released);
        assert_eq!(desktop.shell.token().as_deref(), Some("token-1"));
        assert_eq!(desktop.asked(), [vec![41, seat], vec![window]]);
        desktop.key(43, KeyState::Pressed);
        desktop.key(44, KeyState::Released);
        assert_eq!(desktop.shell.token().as_deref(), Some("token-2"));
        assert_eq!(desktop.asked(), [vec![43, seat], vec![window]]);
    }

    #[test]
    fn an_old_press_and_a_closed_window_give_no_token() {
        let mut desktop = Desktop::start();
        desktop.enter();
        desktop.click(41, ButtonState::Pressed);
        let press = desktop.shell.state.press.as_mut().unwrap();
        press.received = press.received.checked_sub(LIFETIME).unwrap();
        assert_eq!(desktop.shell.token(), None);
        desktop.click(42, ButtonState::Pressed);
        desktop.surface.destroy();
        assert_eq!(desktop.shell.token(), None);
    }

    #[test]
    fn a_late_answer_does_not_count_for_the_next_link() {
        let mut desktop = Desktop::start();
        desktop.enter();
        desktop.click(41, ButtonState::Pressed);
        desktop.silent.store(true, Ordering::SeqCst);
        let start = Instant::now();
        assert_eq!(desktop.shell.token(), None);
        assert!((PATIENCE..PATIENCE * 4).contains(&start.elapsed()));
        let request = desktop.requests.try_iter().find(|request| request.1 == xdg_activation_token_v1::REQ_SET_SERIAL_OPCODE && request.2[0] == 41);
        desktop.silent.store(false, Ordering::SeqCst);
        emit(&desktop.socket, request.unwrap().0, xdg_activation_token_v1::EVT_DONE_OPCODE, &text("late"));
        assert_eq!(desktop.shell.token().as_deref(), Some("token-2"));
    }

    #[test]
    fn a_seat_that_comes_back_works_again() {
        let mut desktop = Desktop::start();
        desktop.enter();
        desktop.click(41, ButtonState::Pressed);
        desktop.emit(desktop.registry, wl_registry::EVT_GLOBAL_REMOVE_OPCODE, &[SEAT]);
        assert_eq!(desktop.shell.token(), None);
        announce(&desktop.socket, desktop.registry, SEAT + 9, "wl_seat", 7);
        desktop.find_devices();
        assert_eq!(desktop.shell.token(), None);
        desktop.enter();
        desktop.click(51, ButtonState::Pressed);
        assert_eq!(desktop.shell.token().as_deref(), Some("token-1"));
        assert_eq!(desktop.asked()[0][0], 51);
    }

    #[test]
    fn a_seat_losing_input_capabilities_discards_the_last_press() {
        for capabilities in [1, 2] {
            let mut desktop = Desktop::start();
            desktop.enter();
            if capabilities == 1 {
                desktop.click(41, ButtonState::Pressed);
            } else {
                desktop.key(43, KeyState::Pressed);
            }
            desktop.emit(desktop.seat, wl_seat::EVT_CAPABILITIES_OPCODE, &[capabilities]);
            assert_eq!(desktop.shell.token(), None);
        }
    }

    #[test]
    fn keeping_the_same_input_capabilities_preserves_a_new_press() {
        for capabilities in [1, 2] {
            let mut desktop = Desktop::start();
            desktop.enter();
            desktop.emit(desktop.seat, wl_seat::EVT_CAPABILITIES_OPCODE, &[capabilities]);
            if capabilities == 1 {
                desktop.click(41, ButtonState::Pressed);
            } else {
                desktop.key(43, KeyState::Pressed);
            }
            desktop.emit(desktop.seat, wl_seat::EVT_CAPABILITIES_OPCODE, &[capabilities | 4]);
            assert_eq!(desktop.shell.token().as_deref(), Some("token-1"));
        }
    }

    #[test]
    fn a_token_of_another_program_brings_the_window_to_the_front() {
        let mut desktop = Desktop::start();
        desktop.shell.activate(&desktop.surface, "kwin-7");
        assert!(desktop.raised("kwin-7"));
    }

    #[test]
    fn the_window_in_use_keeps_the_screen_on() {
        let mut desktop = Desktop::start();
        assert!(desktop.shell.keep_awake(true));
        assert!(desktop.shell.state.inhibitor.is_none());
        desktop.enter();
        let (main, first) = (desktop.window(), desktop.inhibitor());
        assert!(desktop.sent(zwp_idle_inhibit_manager_v1::REQ_CREATE_INHIBITOR_OPCODE, &[first, main]));
        let film = desktop.compositor.create_surface(&desktop.windows.handle(), ());
        desktop.emit(desktop.keyboard, wl_keyboard::EVT_LEAVE_OPCODE, &[3, main]);
        assert_eq!(desktop.inhibitor(), first);
        desktop.emit(desktop.keyboard, wl_keyboard::EVT_ENTER_OPCODE, &[4, film.id().protocol_id(), 0]);
        let second = desktop.inhibitor();
        assert!(desktop.sent(zwp_idle_inhibit_manager_v1::REQ_CREATE_INHIBITOR_OPCODE, &[second, film.id().protocol_id()]));
        assert!(desktop.shell.keep_awake(true));
        assert_eq!(desktop.inhibitor(), second);
        assert!(desktop.shell.keep_awake(false));
        assert!(desktop.shell.state.inhibitor.is_none());
    }

    #[test]
    fn a_compositor_that_is_slow_at_the_start_works_later() {
        let mut desktop = Desktop::start_after(PATIENCE * 3);
        desktop.shell.connection.roundtrip().unwrap();
        desktop.shell.activate(&desktop.surface, "kwin-7");
        assert!(desktop.raised("kwin-7"));
        desktop.sync();
        assert!(desktop.shell.state.seat.unwrap().pointer.is_some());
    }

    #[test]
    fn a_compositor_that_ends_is_noticed() {
        let mut desktop = Desktop::start();
        desktop.enter();
        desktop.click(41, ButtonState::Pressed);
        desktop.socket.shutdown(std::net::Shutdown::Both).unwrap();
        assert_eq!(desktop.shell.token(), None);
        assert_eq!(desktop.shell.catch_up(), None);

        let (client, _) = UnixStream::pair().unwrap();
        assert!(Shell::new(Connection::from_socket(client).unwrap()).is_none());
    }

    impl Desktop {
        fn put(&self, opcode: u16, arguments: &[u32]) {
            emit(&self.socket, self.pinch, opcode, arguments);
        }

        fn begin(&self) {
            self.put(zwp_pointer_gesture_pinch_v1::EVT_BEGIN_OPCODE, &[1, 0, self.window(), 2]);
        }

        fn turn(&self, clockwise: i32) {
            self.put(zwp_pointer_gesture_pinch_v1::EVT_UPDATE_OPCODE, &[0, 0, 0, 256, (clockwise * 256) as u32]);
        }

        fn end(&self, cancelled: u32) {
            self.put(zwp_pointer_gesture_pinch_v1::EVT_END_OPCODE, &[2, 0, cancelled]);
        }

        fn read(&self) {
            let connection = self.shell.connection.clone();
            connection.new_event_queue::<Client>().roundtrip(&mut Client).unwrap();
        }

        fn takes(&mut self, phase: TouchPhase) -> Option<(TouchPhase, f32)> {
            self.shell.catch_up().unwrap();
            self.shell.state.turns.take(phase)
        }
    }

    #[test]
    fn a_turn_without_a_change_of_scale_is_heard_counterclockwise() {
        let mut desktop = Desktop::start();
        assert_eq!(desktop.takes(TouchPhase::Started), None);
        desktop.begin();
        desktop.sync();
        assert_eq!(desktop.takes(TouchPhase::Started), None);
        for (clockwise, heard) in [(5, (TouchPhase::Started, -5.)), (-3, (TouchPhase::Moved, 3.))] {
            desktop.turn(clockwise);
            desktop.sync();
            assert_eq!(desktop.takes(TouchPhase::Moved), Some(heard));
        }
        desktop.end(0);
        desktop.sync();
        assert_eq!(desktop.takes(TouchPhase::Ended), Some((TouchPhase::Ended, 0.)));
        assert_eq!(desktop.takes(TouchPhase::Moved), None);
    }

    #[test]
    fn a_zoom_without_a_turn_is_no_turn() {
        for (cancelled, last) in [(0, TouchPhase::Ended), (1, TouchPhase::Cancelled)] {
            let mut desktop = Desktop::start();
            desktop.begin();
            for scale in [384, 512] {
                desktop.put(zwp_pointer_gesture_pinch_v1::EVT_UPDATE_OPCODE, &[0, 0, 0, scale, 0]);
            }
            desktop.end(cancelled);
            desktop.sync();
            let heard = [TouchPhase::Started, TouchPhase::Moved, TouchPhase::Moved, last].map(|phase| desktop.takes(phase));
            assert_eq!(heard, [None; 4]);
            assert!(desktop.shell.state.turns.gestures.is_empty());
        }
    }

    #[test]
    fn angles_read_ahead_of_the_window_are_counted_once() {
        let mut desktop = Desktop::start();
        desktop.begin();
        desktop.turn(5);
        desktop.turn(2);
        desktop.end(0);
        desktop.begin();
        desktop.turn(11);
        desktop.read();
        let heard = [TouchPhase::Started, TouchPhase::Moved, TouchPhase::Moved, TouchPhase::Ended, TouchPhase::Started, TouchPhase::Moved];
        let expected = [
            None,
            Some((TouchPhase::Started, -7.)),
            Some((TouchPhase::Moved, 0.)),
            Some((TouchPhase::Ended, 0.)),
            None,
            Some((TouchPhase::Started, -11.)),
        ];
        assert_eq!(heard.map(|phase| desktop.takes(phase)), expected);
    }

    #[test]
    fn the_end_brings_what_is_left_and_a_cancel_drops_it() {
        for (cancelled, phase, left) in [(0, TouchPhase::Ended, -4.), (1, TouchPhase::Cancelled, 0.)] {
            let mut desktop = Desktop::start();
            desktop.begin();
            desktop.turn(9);
            desktop.sync();
            assert_eq!(desktop.takes(TouchPhase::Started), None);
            assert_eq!(desktop.takes(TouchPhase::Moved), Some((TouchPhase::Started, -9.)));
            desktop.turn(4);
            desktop.end(cancelled);
            desktop.read();
            assert_eq!(desktop.takes(phase), Some((phase, left)));
            assert!(desktop.shell.state.turns.gestures.is_empty());
        }
    }

    #[test]
    fn a_gesture_the_window_never_ended_is_forgotten() {
        let mut desktop = Desktop::start();
        desktop.begin();
        desktop.turn(40);
        desktop.sync();
        assert_eq!(desktop.takes(TouchPhase::Started), None);
        desktop.end(0);
        desktop.begin();
        desktop.turn(1);
        desktop.sync();
        assert_eq!(desktop.takes(TouchPhase::Started), None);
        assert_eq!(desktop.takes(TouchPhase::Moved), Some((TouchPhase::Started, -1.)));
    }

    #[test]
    fn an_overflow_keeps_the_claimed_gesture_and_drops_the_oldest_waiting_one() {
        let mut desktop = Desktop::start();
        desktop.begin();
        desktop.turn(10);
        desktop.sync();
        assert_eq!(desktop.takes(TouchPhase::Started), None);
        assert_eq!(desktop.takes(TouchPhase::Moved), Some((TouchPhase::Started, -10.)));
        desktop.turn(4);
        for clockwise in 2..=TURN_LIMIT + 1 {
            desktop.end(0);
            desktop.begin();
            desktop.turn(clockwise as i32 * 10);
        }
        desktop.read();
        desktop.shell.catch_up().unwrap();
        assert_eq!(desktop.shell.state.turns.gestures.len(), TURN_LIMIT);
        assert_eq!(desktop.takes(TouchPhase::Moved), Some((TouchPhase::Moved, -4.)));
        assert_eq!(desktop.takes(TouchPhase::Ended), Some((TouchPhase::Ended, 0.)));
        for clockwise in 3..=TURN_LIMIT + 1 {
            assert_eq!(desktop.takes(TouchPhase::Started), None);
            assert_eq!(desktop.takes(TouchPhase::Moved), Some((TouchPhase::Started, -(clockwise as f32 * 10.))));
            assert_eq!(desktop.takes(TouchPhase::Ended), Some((TouchPhase::Ended, 0.)));
        }
        assert!(desktop.shell.state.turns.gestures.is_empty());
    }

    #[test]
    fn an_overflow_keeps_an_unstarted_claimed_gesture_and_drops_old_unclaimed_ones() {
        let mut desktop = Desktop::start();
        desktop.begin();
        desktop.turn(10);
        desktop.sync();
        assert_eq!(desktop.takes(TouchPhase::Started), None);
        for clockwise in 2..=TURN_LIMIT + 1 {
            desktop.end(0);
            desktop.begin();
            desktop.turn(clockwise as i32 * 10);
        }
        desktop.read();
        assert_eq!(desktop.takes(TouchPhase::Moved), Some((TouchPhase::Started, -10.)));
        assert_eq!(desktop.takes(TouchPhase::Ended), Some((TouchPhase::Ended, 0.)));
        assert_eq!(desktop.takes(TouchPhase::Started), None);
        assert_eq!(desktop.takes(TouchPhase::Moved), Some((TouchPhase::Started, -30.)));
        assert_eq!(desktop.takes(TouchPhase::Ended), Some((TouchPhase::Ended, 0.)));

        let mut unclaimed = Desktop::start();
        for clockwise in 1..=TURN_LIMIT + 1 {
            unclaimed.begin();
            unclaimed.turn(clockwise as i32 * 10);
            unclaimed.end(0);
        }
        unclaimed.read();
        unclaimed.shell.catch_up().unwrap();
        assert_eq!(unclaimed.shell.state.turns.gestures.len(), TURN_LIMIT);
        for clockwise in 2..=TURN_LIMIT + 1 {
            assert_eq!(unclaimed.takes(TouchPhase::Started), None);
            assert_eq!(unclaimed.takes(TouchPhase::Moved), Some((TouchPhase::Started, -(clockwise as f32 * 10.))));
            assert_eq!(unclaimed.takes(TouchPhase::Ended), Some((TouchPhase::Ended, 0.)));
        }
        assert!(unclaimed.shell.state.turns.gestures.is_empty());
    }

    #[test]
    fn removed_or_replaced_globals_are_destroyed_and_released() {
        let mut desktop = Desktop::start_after(Duration::ZERO);
        let seen = |desktop: &mut Desktop| -> Vec<Request> {
            desktop.sync();
            desktop.sync();
            desktop.requests.try_iter().collect()
        };
        let bound_id = |requests: &[Request], registry: u32, global: u32| -> u32 {
            requests
                .iter()
                .rfind(|(target, opcode, args)| *target == registry && *opcode == wl_registry::REQ_BIND_OPCODE && args.first() == Some(&global))
                .unwrap()
                .2
                .last()
                .copied()
                .unwrap()
        };
        let sent_to = |requests: &[Request], object: u32, opcode: u16| -> bool {
            requests.iter().any(|(target, op, _)| *target == object && *op == opcode)
        };

        desktop.sync();
        desktop.sync();
        let initial: Vec<Request> = desktop.requests.try_iter().collect();
        let (registry, _, bound) = initial.iter().rfind(|(_, _, a)| a.len() > 3 && a[1..].starts_with(&text("wl_seat"))).unwrap();
        (desktop.registry, desktop.seat) = (*registry, *bound.last().unwrap());
        let first_activation = bound_id(&initial, desktop.registry, ACTIVATION);
        let first_idle = bound_id(&initial, desktop.registry, IDLE);
        let first_gestures = bound_id(&initial, desktop.registry, GESTURES);
        let first_seat = desktop.seat;

        announce(&desktop.socket, desktop.registry, ACTIVATION + 10, "xdg_activation_v1", 1);
        let replaced = seen(&mut desktop);
        let second_activation = bound_id(&replaced, desktop.registry, ACTIVATION + 10);
        assert!(sent_to(&replaced, first_activation, xdg_activation_v1::REQ_DESTROY_OPCODE));
        desktop.emit(desktop.registry, wl_registry::EVT_GLOBAL_REMOVE_OPCODE, &[ACTIVATION]);
        assert!(desktop.shell.state.activation.is_some());
        desktop.emit(desktop.registry, wl_registry::EVT_GLOBAL_REMOVE_OPCODE, &[ACTIVATION + 10]);
        let removed_activation = seen(&mut desktop);
        assert!(desktop.shell.state.activation.is_none());
        assert!(sent_to(&removed_activation, second_activation, xdg_activation_v1::REQ_DESTROY_OPCODE));

        announce(&desktop.socket, desktop.registry, IDLE + 10, "zwp_idle_inhibit_manager_v1", 1);
        let replaced = seen(&mut desktop);
        let second_idle = bound_id(&replaced, desktop.registry, IDLE + 10);
        assert!(sent_to(&replaced, first_idle, zwp_idle_inhibit_manager_v1::REQ_DESTROY_OPCODE));
        desktop.emit(desktop.registry, wl_registry::EVT_GLOBAL_REMOVE_OPCODE, &[IDLE]);
        assert!(desktop.shell.state.idle.is_some());
        desktop.emit(desktop.registry, wl_registry::EVT_GLOBAL_REMOVE_OPCODE, &[IDLE + 10]);
        let removed_idle = seen(&mut desktop);
        assert!(desktop.shell.state.idle.is_none());
        assert!(sent_to(&removed_idle, second_idle, zwp_idle_inhibit_manager_v1::REQ_DESTROY_OPCODE));
        assert!(!desktop.shell.keep_awake(true));

        announce(&desktop.socket, desktop.registry, GESTURES + 10, "zwp_pointer_gestures_v1", 3);
        let replaced = seen(&mut desktop);
        let second_gestures = bound_id(&replaced, desktop.registry, GESTURES + 10);
        assert!(sent_to(&replaced, first_gestures, zwp_pointer_gestures_v1::REQ_RELEASE_OPCODE));
        desktop.emit(desktop.registry, wl_registry::EVT_GLOBAL_REMOVE_OPCODE, &[GESTURES]);
        assert!(desktop.shell.state.gestures.is_some());
        desktop.emit(desktop.registry, wl_registry::EVT_GLOBAL_REMOVE_OPCODE, &[GESTURES + 10]);
        let removed_gestures = seen(&mut desktop);
        assert!(desktop.shell.state.gestures.is_none());
        assert!(sent_to(&removed_gestures, second_gestures, zwp_pointer_gestures_v1::REQ_RELEASE_OPCODE));

        announce(&desktop.socket, desktop.registry, SEAT + 10, "wl_seat", 7);
        let extra_seat = seen(&mut desktop);
        assert!(!sent_to(&extra_seat, first_seat, wl_seat::REQ_RELEASE_OPCODE));
        assert_eq!(desktop.shell.state.seat.as_ref().map(|seat| seat.global), Some(SEAT));
        desktop.emit(desktop.registry, wl_registry::EVT_GLOBAL_REMOVE_OPCODE, &[SEAT + 10]);
        assert_eq!(desktop.shell.state.seat.as_ref().map(|seat| seat.global), Some(SEAT));
        desktop.emit(desktop.registry, wl_registry::EVT_GLOBAL_REMOVE_OPCODE, &[SEAT]);
        let removed_seat = seen(&mut desktop);
        assert!(desktop.shell.state.seat.is_none());
        assert!(sent_to(&removed_seat, first_seat, wl_seat::REQ_RELEASE_OPCODE));
    }

    #[test]
    fn old_gestures_and_seat_versions_skip_release() {
        let (client, mut server) = UnixStream::pair().unwrap();
        server.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let connection = Connection::from_socket(client).unwrap();
        let queue = connection.new_event_queue();
        let handle = queue.handle();
        let registry = connection.display().get_registry(&handle, ());
        let mut state = State::default();
        let drain = |server: &mut UnixStream| -> Vec<Request> {
            connection.flush().unwrap();
            std::iter::from_fn(|| receive(server)).collect()
        };
        let dispatch = |state: &mut State, event| {
            <State as Dispatch<WlRegistry, ()>>::event(state, &registry, event, &(), &connection, &handle);
        };
        let registry_id = registry.id().protocol_id();
        let bound_id = |requests: &[Request], global: u32| -> u32 {
            requests
                .iter()
                .rfind(|(target, opcode, args)| *target == registry_id && *opcode == wl_registry::REQ_BIND_OPCODE && args.first() == Some(&global))
                .unwrap()
                .2
                .last()
                .copied()
                .unwrap()
        };
        let sent_to = |requests: &[Request], object: u32, opcode: u16| -> bool {
            requests.iter().any(|(target, op, _)| *target == object && *op == opcode)
        };

        dispatch(&mut state, wl_registry::Event::Global { name: 1, interface: "zwp_pointer_gestures_v1".into(), version: 1 });
        let gestures_v1 = bound_id(&drain(&mut server), 1);
        dispatch(&mut state, wl_registry::Event::Global { name: 2, interface: "zwp_pointer_gestures_v1".into(), version: 2 });
        let after_replace = drain(&mut server);
        let gestures_v2 = bound_id(&after_replace, 2);
        assert!(!sent_to(&after_replace, gestures_v1, zwp_pointer_gestures_v1::REQ_RELEASE_OPCODE));
        let (_, gestures_v2_proxy) = state.gestures.as_ref().cloned().unwrap();
        dispatch(&mut state, wl_registry::Event::GlobalRemove { name: 2 });
        let after_remove_v2 = drain(&mut server);
        assert!(state.gestures.is_none());
        assert!(!gestures_v2_proxy.is_alive());
        assert!(sent_to(&after_remove_v2, gestures_v2, zwp_pointer_gestures_v1::REQ_RELEASE_OPCODE));

        dispatch(&mut state, wl_registry::Event::Global { name: 3, interface: "zwp_pointer_gestures_v1".into(), version: 1 });
        let gestures_v1_again = bound_id(&drain(&mut server), 3);
        dispatch(&mut state, wl_registry::Event::GlobalRemove { name: 3 });
        let after_remove_v1 = drain(&mut server);
        assert!(state.gestures.is_none());
        assert!(!sent_to(&after_remove_v1, gestures_v1_again, zwp_pointer_gestures_v1::REQ_RELEASE_OPCODE));

        dispatch(&mut state, wl_registry::Event::Global { name: 4, interface: "wl_seat".into(), version: 4 });
        let seat_v4 = bound_id(&drain(&mut server), 4);
        dispatch(&mut state, wl_registry::Event::GlobalRemove { name: 4 });
        let after_remove_seat_v4 = drain(&mut server);
        assert!(state.seat.is_none());
        assert!(!sent_to(&after_remove_seat_v4, seat_v4, wl_seat::REQ_RELEASE_OPCODE));

        dispatch(&mut state, wl_registry::Event::Global { name: 5, interface: "wl_seat".into(), version: 5 });
        let seat_v5 = bound_id(&drain(&mut server), 5);
        let seat_v5_proxy = state.seat.as_ref().unwrap().seat.clone();
        dispatch(&mut state, wl_registry::Event::GlobalRemove { name: 5 });
        let after_remove_seat_v5 = drain(&mut server);
        assert!(state.seat.is_none());
        assert!(!seat_v5_proxy.is_alive());
        assert!(sent_to(&after_remove_seat_v5, seat_v5, wl_seat::REQ_RELEASE_OPCODE));
    }

    #[test]
    fn stale_seat_pointer_keyboard_and_pinch_events_are_ignored_after_rebind() {
        let mut desktop = Desktop::start();
        assert!(desktop.shell.keep_awake(true));
        desktop.emit(desktop.registry, wl_registry::EVT_GLOBAL_REMOVE_OPCODE, &[SEAT]);
        announce(&desktop.socket, desktop.registry, SEAT + 20, "wl_seat", 2);
        desktop.find_devices();
        let (stale_seat, stale_pointer, stale_keyboard) = (desktop.seat, desktop.pointer, desktop.keyboard);

        desktop.emit(desktop.registry, wl_registry::EVT_GLOBAL_REMOVE_OPCODE, &[SEAT + 20]);
        announce(&desktop.socket, desktop.registry, SEAT + 21, "wl_seat", 7);
        desktop.find_devices();
        let active_pointer = desktop.pointer;
        let active_keyboard = desktop.keyboard;
        let active_pinch = desktop.pinch;
        let window = desktop.window();
        let other = desktop.compositor.create_surface(&desktop.windows.handle(), ());
        desktop.enter();
        let active_inhibitor = desktop.inhibitor();
        desktop.click(51, ButtonState::Pressed);
        desktop.begin();
        desktop.turn(5);
        desktop.sync();

        desktop.emit(stale_pointer, wl_pointer::EVT_LEAVE_OPCODE, &[10, window]);
        assert_eq!(desktop.shell.state.seat.as_ref().and_then(|seat| seat.pointed.as_ref()), Some(&desktop.surface));
        desktop.emit(stale_pointer, wl_pointer::EVT_ENTER_OPCODE, &[11, other.id().protocol_id(), 0, 0]);
        assert_eq!(desktop.shell.state.seat.as_ref().and_then(|seat| seat.pointed.as_ref()), Some(&desktop.surface));
        desktop.emit(stale_pointer, wl_pointer::EVT_BUTTON_OPCODE, &[91, 0, 0x110, ButtonState::Pressed.into()]);
        assert_eq!(desktop.shell.state.press.as_ref().map(|press| press.serial), Some(51));

        desktop.emit(stale_keyboard, wl_keyboard::EVT_LEAVE_OPCODE, &[12, window]);
        assert_eq!(desktop.shell.state.seat.as_ref().and_then(|seat| seat.focused.as_ref()), Some(&desktop.surface));
        desktop.emit(stale_keyboard, wl_keyboard::EVT_ENTER_OPCODE, &[13, other.id().protocol_id(), 0]);
        assert_eq!(desktop.shell.state.seat.as_ref().and_then(|seat| seat.focused.as_ref()), Some(&desktop.surface));
        assert_eq!(desktop.inhibitor(), active_inhibitor);
        desktop.emit(stale_keyboard, wl_keyboard::EVT_KEY_OPCODE, &[92, 0, 28, KeyState::Pressed.into()]);
        assert_eq!(desktop.shell.state.press.as_ref().map(|press| press.serial), Some(51));

        desktop.emit(stale_seat, wl_seat::EVT_CAPABILITIES_OPCODE, &[0]);
        let seat = desktop.shell.state.seat.as_ref().unwrap();
        assert_eq!(seat.pointer.as_ref().map(|pointer| pointer.id().protocol_id()), Some(active_pointer));
        assert_eq!(seat.keyboard.as_ref().map(|keyboard| keyboard.id().protocol_id()), Some(active_keyboard));
        assert_eq!(seat.pinch.as_ref().map(|pinch| pinch.id().protocol_id()), Some(active_pinch));
        assert_eq!(desktop.shell.token().as_deref(), Some("token-1"));
        assert_eq!(desktop.asked()[0][0], 51);
        assert_eq!(desktop.takes(TouchPhase::Started), None);
        assert_eq!(desktop.takes(TouchPhase::Moved), Some((TouchPhase::Started, -5.)));

        let mut batched = Desktop::start();
        assert!(batched.shell.keep_awake(true));
        let (old_seat, old_pointer, old_keyboard, old_pinch) = (batched.seat, batched.pointer, batched.keyboard, batched.pinch);
        let window = batched.window();
        emit(&batched.socket, batched.registry, wl_registry::EVT_GLOBAL_REMOVE_OPCODE, &[SEAT]);
        announce(&batched.socket, batched.registry, SEAT + 9, "wl_seat", 7);
        emit(&batched.socket, old_seat, wl_seat::EVT_CAPABILITIES_OPCODE, &[3]);
        emit(&batched.socket, old_pointer, wl_pointer::EVT_ENTER_OPCODE, &[20, window, 0, 0]);
        emit(&batched.socket, old_pointer, wl_pointer::EVT_BUTTON_OPCODE, &[21, 0, 0x110, ButtonState::Pressed.into()]);
        emit(&batched.socket, old_keyboard, wl_keyboard::EVT_ENTER_OPCODE, &[22, window, 0]);
        emit(&batched.socket, old_keyboard, wl_keyboard::EVT_KEY_OPCODE, &[23, 0, 28, KeyState::Pressed.into()]);
        emit(&batched.socket, old_pinch, zwp_pointer_gesture_pinch_v1::EVT_BEGIN_OPCODE, &[24, 0, window, 2]);
        emit(&batched.socket, old_pinch, zwp_pointer_gesture_pinch_v1::EVT_UPDATE_OPCODE, &[0, 0, 0, 256, (15 * 256) as u32]);
        batched.read();
        batched.shell.catch_up().unwrap();

        let seat = batched.shell.state.seat.as_ref().unwrap();
        assert_eq!(seat.global, SEAT + 9);
        assert!(seat.pointer.is_none());
        assert!(seat.keyboard.is_none());
        assert!(seat.pinch.is_none());
        assert!(seat.pointed.is_none());
        assert!(seat.focused.is_none());
        assert!(batched.shell.state.press.is_none());
        assert!(batched.shell.state.inhibitor.is_none());
        assert!(batched.shell.state.turns.gestures.is_empty());

        batched.find_devices();
        batched.enter();
        batched.click(61, ButtonState::Pressed);
        assert_eq!(batched.shell.token().as_deref(), Some("token-1"));
        assert_eq!(batched.asked()[0][0], 61);
        batched.begin();
        batched.turn(7);
        batched.sync();
        assert_eq!(batched.takes(TouchPhase::Started), None);
        assert_eq!(batched.takes(TouchPhase::Moved), Some((TouchPhase::Started, -7.)));
    }

    #[test]
    fn stale_device_and_pinch_events_are_ignored_after_capability_drop_and_readd() {
        let mut desktop = Desktop::start();
        assert!(desktop.shell.keep_awake(true));
        let (old_pointer, old_keyboard, old_pinch) = (desktop.pointer, desktop.keyboard, desktop.pinch);
        let window = desktop.window();

        emit(&desktop.socket, desktop.seat, wl_seat::EVT_CAPABILITIES_OPCODE, &[0]);
        emit(&desktop.socket, desktop.seat, wl_seat::EVT_CAPABILITIES_OPCODE, &[3]);
        emit(&desktop.socket, old_pointer, wl_pointer::EVT_ENTER_OPCODE, &[30, window, 0, 0]);
        emit(&desktop.socket, old_pointer, wl_pointer::EVT_BUTTON_OPCODE, &[31, 0, 0x110, ButtonState::Pressed.into()]);
        emit(&desktop.socket, old_keyboard, wl_keyboard::EVT_ENTER_OPCODE, &[32, window, 0]);
        emit(&desktop.socket, old_keyboard, wl_keyboard::EVT_KEY_OPCODE, &[33, 0, 28, KeyState::Pressed.into()]);
        emit(&desktop.socket, old_pinch, zwp_pointer_gesture_pinch_v1::EVT_BEGIN_OPCODE, &[34, 0, window, 2]);
        emit(&desktop.socket, old_pinch, zwp_pointer_gesture_pinch_v1::EVT_UPDATE_OPCODE, &[0, 0, 0, 256, (12 * 256) as u32]);
        desktop.read();
        desktop.shell.catch_up().unwrap();

        let seat = desktop.shell.state.seat.as_ref().unwrap();
        let new_pointer = seat.pointer.as_ref().unwrap().id().protocol_id();
        let new_keyboard = seat.keyboard.as_ref().unwrap().id().protocol_id();
        let new_pinch = seat.pinch.as_ref().unwrap().id().protocol_id();
        assert_ne!(new_pointer, old_pointer);
        assert_ne!(new_keyboard, old_keyboard);
        assert_ne!(new_pinch, old_pinch);
        assert!(seat.pointed.is_none());
        assert!(seat.focused.is_none());
        assert!(desktop.shell.state.press.is_none());
        assert!(desktop.shell.state.inhibitor.is_none());
        assert!(desktop.shell.state.turns.gestures.is_empty());

        (desktop.pointer, desktop.keyboard, desktop.pinch) = (new_pointer, new_keyboard, new_pinch);
        desktop.enter();
        desktop.click(71, ButtonState::Pressed);
        assert_eq!(desktop.shell.token().as_deref(), Some("token-1"));
        assert_eq!(desktop.asked()[0][0], 71);
        desktop.begin();
        desktop.turn(8);
        desktop.sync();
        assert_eq!(desktop.takes(TouchPhase::Started), None);
        assert_eq!(desktop.takes(TouchPhase::Moved), Some((TouchPhase::Started, -8.)));
    }
}
