use super::LIFETIME;
use crate::desktop::wayland_queue::{PATIENCE, catch_up, wait};
use raw_window_handle::{DisplayHandle, WindowHandle};
use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    time::Instant,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
    protocol::{
        wl_callback::{self, WlCallback},
        wl_keyboard::{self, KeyState, WlKeyboard},
        wl_pointer::{self, ButtonState, WlPointer},
        wl_registry::{self, WlRegistry},
        wl_seat::{self, Capability, WlSeat},
        wl_surface::WlSurface,
    },
};
use wayland_protocols::xdg::activation::v1::client::{
    xdg_activation_token_v1::{self, XdgActivationTokenV1},
    xdg_activation_v1::{self, XdgActivationV1},
};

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
}

impl Seat {
    fn drop_pointer(&mut self) {
        self.pointed = None;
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

impl State {
    fn pressed(&mut self, serial: u32, surface: impl FnOnce(&Seat) -> Option<WlSurface>) {
        self.press = self.seat.as_ref().and_then(surface).map(|surface| Press { serial, surface, received: Instant::now() });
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
            wl_registry::Event::Global { name, interface, version } if interface == WlSeat::interface().name && state.seat.is_none() => {
                let seat = registry.bind(name, version.min(7), queue, ());
                state.seat = Some(Seat { global: name, seat, pointer: None, keyboard: None, pointed: None, focused: None });
            }
            wl_registry::Event::GlobalRemove { name } => {
                if let Some(mut seat) = state.seat.take_if(|seat| seat.global == name) {
                    seat.drop_pointer();
                    seat.drop_keyboard();
                    state.press = None;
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
        } else if seat.pointer.is_none() {
            seat.pointer = Some(seat.seat.get_pointer(queue, ()));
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
    fn event(state: &mut Self, _: &WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match (event, &mut state.seat) {
            (wl_keyboard::Event::Enter { surface, .. }, Some(seat)) => seat.focused = Some(surface),
            (wl_keyboard::Event::Leave { .. }, Some(seat)) => seat.focused = None,
            (wl_keyboard::Event::Key { serial, state: WEnum::Value(KeyState::Pressed), .. }, _) => {
                state.pressed(serial, |seat| seat.focused.clone());
            }
            _ => {}
        }
    }
}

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

pub fn token() -> Option<String> {
    lock().as_mut()?.token()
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

    const DISPLAY: u32 = 1;
    const COMPOSITOR: u32 = 5;
    const SEAT: u32 = 6;
    const ACTIVATION: u32 = 7;

    struct Client;

    delegate_noop!(Client: ignore WlRegistry);
    delegate_noop!(Client: WlCompositor);
    delegate_noop!(Client: ignore WlSurface);

    struct Desktop {
        socket: UnixStream,
        requests: Receiver<Request>,
        silent: Arc<AtomicBool>,
        shell: Shell,
        surface: WlSurface,
        registry: u32,
        seat: u32,
        pointer: u32,
        keyboard: u32,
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
            Self { socket, requests, silent, shell, surface, registry: 0, seat: 0, pointer: 0, keyboard: 0 }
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
}
