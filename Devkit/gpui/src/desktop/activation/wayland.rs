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
    activation: Option<XdgActivationV1>,
    seat: Option<Seat>,
    press: Option<Press>,
    question: u32,
    answer: Option<String>,
    gestures: Option<ZwpPointerGesturesV1>,
    idle: Option<ZwpIdleInhibitManagerV1>,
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
        let inhibitor = self.idle.as_ref().zip(surface).map(|(idle, surface)| idle.create_inhibitor(surface, queue, ()));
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
                state.activation = Some(registry.bind(name, 1, queue, ()));
            }
            wl_registry::Event::Global { name, interface, .. } if interface == ZwpIdleInhibitManagerV1::interface().name => {
                state.idle = Some(registry.bind(name, 1, queue, ()));
            }
            wl_registry::Event::Global { name, interface, version } if interface == ZwpPointerGesturesV1::interface().name => {
                state.gestures = Some(registry.bind(name, version.min(3), queue, ()));
            }
            wl_registry::Event::Global { name, interface, version } if interface == WlSeat::interface().name && state.seat.is_none() => {
                let seat = registry.bind(name, version.min(7), queue, ());
                state.seat = Some(Seat { global: name, seat, pointer: None, keyboard: None, pinch: None, pointed: None, focused: None });
            }
            wl_registry::Event::GlobalRemove { name } => {
                if let Some(mut seat) = state.seat.take_if(|seat| seat.global == name) {
                    seat.drop_pointer();
                    seat.drop_keyboard();
                    state.press = None;
                    state.turns = Turns::default();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(state: &mut Self, _: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
        let (wl_seat::Event::Capabilities { capabilities: WEnum::Value(capabilities) }, Some(seat)) = (event, &mut state.seat) else { return };
        if !capabilities.contains(Capability::Pointer) {
            seat.drop_pointer();
            state.turns = Turns::default();
        } else if seat.pointer.is_none() {
            let pointer = seat.seat.get_pointer(queue, ());
            seat.pinch = state.gestures.as_ref().map(|gestures| gestures.get_pinch_gesture(&pointer, queue, ()));
            seat.pointer = Some(pointer);
        }
        if !capabilities.contains(Capability::Keyboard) {
            seat.drop_keyboard();
        } else if seat.keyboard.is_none() {
            seat.keyboard = Some(seat.seat.get_keyboard(queue, ()));
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(state: &mut Self, _: &WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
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
    fn event(state: &mut Self, _: &WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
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
    fn event(state: &mut Self, _: &ZwpPointerGesturePinchV1, event: zwp_pointer_gesture_pinch_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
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
        let (activation, seat) = (self.state.activation.clone()?, self.state.seat.as_ref()?.seat.clone());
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
            && let Some(activation) = &self.state.activation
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
}
