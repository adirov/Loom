use super::linux::PATIENCE;
use std::{
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, PoisonError,
        mpsc::{Sender, channel},
    },
    thread,
    time::Instant,
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop,
    protocol::{
        wl_registry::{self, WlRegistry},
        wl_seat::{self, WlSeat},
    },
};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{self, ExtIdleNotificationV1},
    ext_idle_notifier_v1::{self, ExtIdleNotifierV1},
};

const TIMEOUT: u32 = 5000;

#[derive(Clone, Copy)]
enum Input {
    Unknown,
    Recent,
    Last(Instant),
}

struct Watcher {
    input: Arc<Mutex<Input>>,
    seat: Option<(u32, WlSeat)>,
    notifier: Option<(u32, ExtIdleNotifierV1)>,
    notification: Option<ExtIdleNotificationV1>,
}

static INPUT: LazyLock<Arc<Mutex<Input>>> = LazyLock::new(|| {
    let input = Arc::new(Mutex::new(Input::Unknown));
    let mut watcher = Watcher::new(input.clone());
    let (ready, started) = channel();
    let _ = thread::Builder::new().name("loom-idle".into()).spawn(move || {
        watcher.watch(ready);
        *lock(&watcher.input) = Input::Unknown;
    });
    let _ = started.recv_timeout(PATIENCE);
    input
});

fn lock(input: &Mutex<Input>) -> MutexGuard<'_, Input> {
    input.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Watcher {
    fn new(input: Arc<Mutex<Input>>) -> Self {
        Self { input, seat: None, notifier: None, notification: None }
    }

    fn set_input(&self, input: Input) {
        *lock(&self.input) = input;
    }

    fn drop_notification(&mut self) {
        if let Some(notification) = self.notification.take() {
            notification.destroy();
        }
        self.set_input(Input::Unknown);
    }

    fn sync_notification(&mut self, queue: &QueueHandle<Self>) {
        if self.notification.is_some() {
            return;
        }
        let (Some((_, seat)), Some((_, notifier))) = (&self.seat, &self.notifier) else {
            return;
        };
        let notification = if notifier.version() >= ext_idle_notifier_v1::REQ_GET_INPUT_IDLE_NOTIFICATION_SINCE {
            notifier.get_input_idle_notification(TIMEOUT, seat, queue, ())
        } else {
            notifier.get_idle_notification(TIMEOUT, seat, queue, ())
        };
        self.notification = Some(notification);
        self.set_input(Input::Recent);
    }

    fn watch(&mut self, ready: Sender<()>) -> Option<()> {
        let connection = Connection::connect_to_env().ok()?;
        let mut queue = connection.new_event_queue();
        connection.display().get_registry(&queue.handle(), ());
        queue.roundtrip(self).ok()?;
        let _ = ready.send(());
        while queue.blocking_dispatch(self).is_ok() {}
        None
    }
}

delegate_noop!(Watcher: ignore WlSeat);
delegate_noop!(Watcher: ExtIdleNotifierV1);

impl Dispatch<WlRegistry, ()> for Watcher {
    fn event(watcher: &mut Self, registry: &WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
        match event {
            wl_registry::Event::Global { name, interface, version } if interface == WlSeat::interface().name && watcher.seat.is_none() => {
                watcher.seat = Some((name, registry.bind(name, version.min(wl_seat::REQ_RELEASE_SINCE), queue, ())));
                watcher.sync_notification(queue);
            }
            wl_registry::Event::Global { name, interface, version } if interface == ExtIdleNotifierV1::interface().name => {
                watcher.drop_notification();
                if let Some((_, old)) = watcher.notifier.take() {
                    old.destroy();
                }
                watcher.notifier = Some((name, registry.bind(name, version.min(2), queue, ())));
                watcher.sync_notification(queue);
            }
            wl_registry::Event::GlobalRemove { name } => {
                if let Some((_, seat)) = watcher.seat.take_if(|(id, _)| *id == name) {
                    watcher.drop_notification();
                    if seat.version() >= wl_seat::REQ_RELEASE_SINCE {
                        seat.release();
                    }
                } else if let Some((_, notifier)) = watcher.notifier.take_if(|(id, _)| *id == name) {
                    watcher.drop_notification();
                    notifier.destroy();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for Watcher {
    fn event(watcher: &mut Self, notification: &ExtIdleNotificationV1, event: ext_idle_notification_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if watcher.notification.as_ref() != Some(notification) {
            return;
        }
        watcher.set_input(match event {
            ext_idle_notification_v1::Event::Idled => Input::Last(Instant::now()),
            _ => Input::Recent,
        });
    }
}

fn milliseconds(input: Input, now: Instant) -> Option<i64> {
    match input {
        Input::Unknown => None,
        Input::Recent => Some(0),
        Input::Last(idled) => (now.saturating_duration_since(idled).as_millis() + u128::from(TIMEOUT)).try_into().ok(),
    }
}

pub fn idle() -> Option<i64> {
    milliseconds(*lock(&INPUT), Instant::now())
}

#[cfg(test)]
mod tests {
    use super::{
        Connection, Dispatch, ExtIdleNotificationV1, Input, Proxy, Watcher, WlRegistry, ext_idle_notification_v1, ext_idle_notifier_v1, idle, lock,
        milliseconds, wl_registry, wl_seat,
    };
    use crate::desktop::wayland_queue::fake::{Request, receive};
    use std::{
        env,
        error::Error,
        os::unix::net::UnixStream,
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };
    use wayland_client::{
        QueueHandle, delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
    };
    use wayland_protocols_wlr::virtual_pointer::v1::client::{
        zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
        zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
    };

    struct Mouse;

    delegate_noop!(Mouse: ZwlrVirtualPointerManagerV1);
    delegate_noop!(Mouse: ZwlrVirtualPointerV1);

    impl Dispatch<WlRegistry, GlobalListContents> for Mouse {
        fn event(_: &mut Self, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
    }

    fn move_pointer() -> Result<(), Box<dyn Error>> {
        let connection = Connection::connect_to_env()?;
        let (globals, queue) = registry_queue_init::<Mouse>(&connection)?;
        let managers: ZwlrVirtualPointerManagerV1 = globals.bind(&queue.handle(), 1..=2, ())?;
        let pointer = managers.create_virtual_pointer(None, &queue.handle(), ());
        connection.roundtrip()?;
        pointer.motion_absolute(0, 10, 10, 100, 100);
        pointer.frame();
        connection.roundtrip()?;
        pointer.motion_absolute(0, 90, 90, 100, 100);
        pointer.frame();
        connection.roundtrip()?;
        Ok(())
    }

    #[test]
    fn a_pause_counts_from_the_last_input() {
        let now = Instant::now();
        assert_eq!(milliseconds(Input::Unknown, now), None);
        assert_eq!(milliseconds(Input::Recent, now), Some(0));
        assert_eq!(milliseconds(Input::Last(now), now), Some(5000));
        assert_eq!(milliseconds(Input::Last(now), now + Duration::from_millis(1234)), Some(6234));
        assert_eq!(milliseconds(Input::Last(now + Duration::from_millis(250)), now), Some(5000));
    }

    fn within(time: Duration, done: impl Fn(i64) -> bool) -> bool {
        let end = Instant::now() + time;
        while !idle().is_some_and(&done) && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
        }
        idle().is_some_and(done)
    }

    #[test]
    fn globals_destroy_release_reset_and_rebind() {
        let (client, mut server) = UnixStream::pair().unwrap();
        server.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let connection = Connection::from_socket(client).unwrap();
        let queue = connection.new_event_queue();
        let handle = queue.handle();
        let registry = connection.display().get_registry(&handle, ());
        let input = Arc::new(std::sync::Mutex::new(Input::Unknown));
        let mut watcher = Watcher::new(Arc::clone(&input));
        let drain = |server: &mut UnixStream| -> Vec<Request> {
            let _ = connection.flush();
            std::iter::from_fn(|| receive(server)).collect()
        };
        let registry_event = |watcher: &mut Watcher, event| {
            <Watcher as Dispatch<WlRegistry, ()>>::event(watcher, &registry, event, &(), &connection, &handle);
        };
        let notification_event = |watcher: &mut Watcher, notification: &ExtIdleNotificationV1, event| {
            <Watcher as Dispatch<ExtIdleNotificationV1, ()>>::event(watcher, notification, event, &(), &connection, &handle);
        };
        let sent_to = |requests: &[Request], object: u32, opcode: u16| -> bool { requests.iter().any(|(target, op, _)| *target == object && *op == opcode) };
        let current_ms = || milliseconds(*lock(&input), Instant::now());

        registry_event(&mut watcher, wl_registry::Event::Global { name: 1, interface: "wl_seat".into(), version: 5 });
        assert!(watcher.notification.is_none());
        assert_eq!(current_ms(), None);

        registry_event(&mut watcher, wl_registry::Event::Global { name: 2, interface: "ext_idle_notifier_v1".into(), version: 2 });
        let first_seat = watcher.seat.as_ref().unwrap().1.clone();
        let first_notifier = watcher.notifier.as_ref().unwrap().1.clone();
        let first_notification = watcher.notification.as_ref().unwrap().clone();
        let initial_requests = drain(&mut server);
        assert!(sent_to(&initial_requests, first_notifier.id().protocol_id(), ext_idle_notifier_v1::REQ_GET_INPUT_IDLE_NOTIFICATION_OPCODE));
        assert_eq!(current_ms(), Some(0));

        notification_event(&mut watcher, &first_notification, ext_idle_notification_v1::Event::Idled);
        assert!(current_ms().is_some_and(|ms| ms >= 5000));

        registry_event(&mut watcher, wl_registry::Event::GlobalRemove { name: 99 });
        assert!(first_seat.is_alive());
        assert!(first_notifier.is_alive());
        assert!(first_notification.is_alive());
        assert!(current_ms().is_some_and(|ms| ms >= 5000));

        registry_event(&mut watcher, wl_registry::Event::Global { name: 10, interface: "wl_seat".into(), version: 5 });
        assert_eq!(watcher.seat.as_ref().map(|(id, _)| *id), Some(1));
        assert!(first_seat.is_alive());
        assert!(current_ms().is_some_and(|ms| ms >= 5000));

        registry_event(&mut watcher, wl_registry::Event::GlobalRemove { name: 2 });
        let after_remove_notifier = drain(&mut server);
        assert!(watcher.notifier.is_none());
        assert!(watcher.notification.is_none());
        assert!(!first_notification.is_alive());
        assert!(!first_notifier.is_alive());
        assert!(sent_to(&after_remove_notifier, first_notification.id().protocol_id(), ext_idle_notification_v1::REQ_DESTROY_OPCODE));
        assert!(sent_to(&after_remove_notifier, first_notifier.id().protocol_id(), ext_idle_notifier_v1::REQ_DESTROY_OPCODE));
        assert_eq!(current_ms(), None);

        notification_event(&mut watcher, &first_notification, ext_idle_notification_v1::Event::Idled);
        assert_eq!(current_ms(), None);

        registry_event(&mut watcher, wl_registry::Event::Global { name: 3, interface: "ext_idle_notifier_v1".into(), version: 2 });
        let second_notifier = watcher.notifier.as_ref().unwrap().1.clone();
        let second_notification = watcher.notification.as_ref().unwrap().clone();
        assert_eq!(current_ms(), Some(0));
        notification_event(&mut watcher, &second_notification, ext_idle_notification_v1::Event::Idled);
        assert!(current_ms().is_some_and(|ms| ms >= 5000));

        registry_event(&mut watcher, wl_registry::Event::Global { name: 4, interface: "ext_idle_notifier_v1".into(), version: 1 });
        let third_notifier = watcher.notifier.as_ref().unwrap().1.clone();
        let third_notification = watcher.notification.as_ref().unwrap().clone();
        let after_replace_notifier = drain(&mut server);
        assert!(!second_notification.is_alive());
        assert!(!second_notifier.is_alive());
        assert!(sent_to(&after_replace_notifier, second_notification.id().protocol_id(), ext_idle_notification_v1::REQ_DESTROY_OPCODE));
        assert!(sent_to(&after_replace_notifier, second_notifier.id().protocol_id(), ext_idle_notifier_v1::REQ_DESTROY_OPCODE));
        assert!(sent_to(&after_replace_notifier, third_notifier.id().protocol_id(), ext_idle_notifier_v1::REQ_GET_IDLE_NOTIFICATION_OPCODE));
        assert_eq!(current_ms(), Some(0));

        registry_event(&mut watcher, wl_registry::Event::GlobalRemove { name: 3 });
        assert_eq!(watcher.notifier.as_ref().map(|(id, _)| *id), Some(4));
        assert!(third_notifier.is_alive());
        assert!(third_notification.is_alive());

        notification_event(&mut watcher, &second_notification, ext_idle_notification_v1::Event::Idled);
        assert_eq!(current_ms(), Some(0));

        notification_event(&mut watcher, &third_notification, ext_idle_notification_v1::Event::Idled);
        assert!(current_ms().is_some_and(|ms| ms >= 5000));

        registry_event(&mut watcher, wl_registry::Event::GlobalRemove { name: 1 });
        let after_remove_seat_v5 = drain(&mut server);
        assert!(watcher.seat.is_none());
        assert!(watcher.notification.is_none());
        assert!(!third_notification.is_alive());
        assert!(!first_seat.is_alive());
        assert!(sent_to(&after_remove_seat_v5, third_notification.id().protocol_id(), ext_idle_notification_v1::REQ_DESTROY_OPCODE));
        assert!(sent_to(&after_remove_seat_v5, first_seat.id().protocol_id(), wl_seat::REQ_RELEASE_OPCODE));
        assert_eq!(current_ms(), None);

        registry_event(&mut watcher, wl_registry::Event::Global { name: 5, interface: "wl_seat".into(), version: 4 });
        let seat_v4 = watcher.seat.as_ref().unwrap().1.clone();
        let fourth_notification = watcher.notification.as_ref().unwrap().clone();
        assert_eq!(current_ms(), Some(0));

        registry_event(&mut watcher, wl_registry::Event::GlobalRemove { name: 5 });
        let after_remove_seat_v4 = drain(&mut server);
        assert!(watcher.seat.is_none());
        assert!(watcher.notification.is_none());
        assert!(!fourth_notification.is_alive());
        assert!(sent_to(&after_remove_seat_v4, fourth_notification.id().protocol_id(), ext_idle_notification_v1::REQ_DESTROY_OPCODE));
        assert!(!sent_to(&after_remove_seat_v4, seat_v4.id().protocol_id(), wl_seat::REQ_RELEASE_OPCODE));
        assert_eq!(current_ms(), None);
    }

    #[test]
    #[ignore = "requires a private headless sway and GPUI_TEST_ISOLATED_DISPLAY=$WAYLAND_DISPLAY"]
    fn input_in_another_program_ends_a_pause() -> Result<(), Box<dyn Error>> {
        assert_eq!(env::var("GPUI_TEST_ISOLATED_DISPLAY")?, env::var("WAYLAND_DISPLAY")?);
        assert_eq!(idle(), Some(0));
        assert!(within(Duration::from_secs(10), |time| time > 5200));
        move_pointer()?;
        assert!(within(Duration::from_secs(2), |time| time == 0));
        Ok(())
    }
}
