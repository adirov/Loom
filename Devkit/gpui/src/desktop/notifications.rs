use super::{activation::{self, Alerts}, bus::{self, BUS}};
use safer_ffi::prelude::*;
use std::{
    collections::HashMap,
    io,
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
    thread,
};
use zbus::{
    blocking::{Connection, fdo::DBusProxy},
    message::{Flags, Message, Type},
    zvariant::Value,
};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const BODY_LIMIT: usize = 1 << 20;
const TEXT_LIMIT: usize = 64 << 10;
const COUNT_LIMIT: usize = 256;

type Event = extern "C" fn(u32, u32, u32, char_p::Raw);

#[derive(Clone, Copy)]
enum Call {
    Capabilities(u32),
    Inhibited(u32),
    Notify(u32),
}

enum Capabilities {
    Asked(u32),
    Recovered(Vec<String>),
}

struct Notifications {
    connection: Connection,
    event: Event,
    owner: String,
    alerts: Alerts,
    pending: bus::Calls<Call>,
    capabilities: Option<Capabilities>,
    actions: Vec<String>,
    hints: HashMap<String, Value<'static>>,
}

#[derive(Debug, PartialEq)]
enum Signal {
    Closed(u32),
    Token(u32, String),
    Invoked(u32, String),
    Replied(u32, String),
}

static NOTIFICATIONS: Mutex<Option<Notifications>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Notifications>> {
    NOTIFICATIONS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn notifications<T>(f: impl FnOnce(&mut Notifications) -> T) -> Option<T> {
    lock().as_mut().map(f)
}

fn emit(event: Event, kind: u32, id: u32, code: u32, text: &str) {
    if let Ok(text) = char_p::Box::try_from(text.to_owned()) {
        event(kind, id, code, text.as_ref().into());
    }
}

fn accepts(text: &str) -> bool {
    text.len() <= TEXT_LIMIT && !text.contains('\0')
}

fn capabilities(message: &Message) -> Option<Vec<String>> {
    let body = message.body();
    if body.data().len() > BODY_LIMIT {
        return None;
    }
    let names: Vec<String> = body.deserialize().ok()?;
    (names.len() <= COUNT_LIMIT && names.iter().all(|name| accepts(name))).then_some(names)
}

fn inhibited(message: &Message) -> Option<bool> {
    bool::try_from(message.body().deserialize::<Value<'_>>().ok()?).ok()
}

fn signal(member: &str, message: &Message) -> Option<Signal> {
    let body = message.body();
    if body.data().len() > BODY_LIMIT {
        return None;
    }
    let text = || body.deserialize::<(u32, String)>().ok().filter(|(_, text)| accepts(text));
    match member {
        "NotificationClosed" => body.deserialize::<(u32, u32)>().ok().map(|(id, _)| Signal::Closed(id)),
        "ActivationToken" => text().map(|(id, token)| Signal::Token(id, token)),
        "ActionInvoked" => text().map(|(id, action)| Signal::Invoked(id, action)),
        "NotificationReplied" => text().map(|(id, reply)| Signal::Replied(id, reply)),
        _ => None,
    }
}

fn report(event: Event, id: u32, names: Option<Vec<String>>) {
    for name in names.iter().flatten() {
        emit(event, 1, id, 0, name);
    }
    emit(event, 2, id, names.is_some() as u32, "");
}

impl Call {
    fn finish(self, event: Event, reply: Option<&Message>) {
        match self {
            Self::Capabilities(id) => report(event, id, reply.and_then(capabilities)),
            Self::Inhibited(id) => {
                let inhibited = reply.and_then(inhibited);
                emit(event, 9, id, inhibited.map_or(0, |on| 1 + on as u32), "");
            }
            Self::Notify(id) => {
                let shown = reply.and_then(|m| m.body().deserialize::<u32>().ok()).unwrap_or(0);
                if shown != 0 {
                    notifications(|n| n.alerts.show(shown));
                }
                emit(event, 3, id, shown, "");
            }
        }
    }
}

fn is_genuine(kind: Type, sender: &str, owner: &str) -> bool {
    !sender.is_empty() && (sender == owner || kind == Type::Error && sender == BUS)
}

fn owner_changed(owner: &mut String, alerts: &mut Alerts, capabilities: &mut Option<Capabilities>, old: &str, new: &str) -> Option<bool> {
    if !bus::apply_owner_change(owner, old, new) {
        return None;
    }
    let lost = !old.is_empty();
    *alerts = Alerts::default();
    if lost {
        *capabilities = None;
    }
    Some(lost)
}

fn receive(event: Event, message: &Message) {
    let header = message.header();
    let sender = header.sender().map(|name| name.as_str()).unwrap_or_default();
    let kind = message.message_type();
    match kind {
        Type::MethodReturn | Type::Error => {
            let reply = (kind == Type::MethodReturn).then_some(message);
            let answer = header.reply_serial().and_then(|serial| {
                notifications(|n| is_genuine(kind, sender, &n.owner).then(|| n.pending.take(serial)).flatten()).flatten()
            });
            match answer {
                Some(bus::Answer::OnTime(call)) => call.finish(event, reply),
                Some(bus::Answer::Late(Call::Capabilities(id))) => {
                    let Some(names) = reply.and_then(capabilities) else { return };
                    let recovered = notifications(|n| {
                        if n.owner != sender || !matches!(n.capabilities, Some(Capabilities::Asked(last)) if last == id) {
                            return false;
                        }
                        n.capabilities = Some(Capabilities::Recovered(names));
                        true
                    });
                    if recovered == Some(true) {
                        emit(event, 7, 0, 0, "");
                    }
                }
                _ => {}
            }
        }
        Type::Signal => match (header.interface().map(|name| name.as_str()), header.member().map(|name| name.as_str())) {
            (Some(SERVICE), Some(member)) if notifications(|n| is_genuine(kind, sender, &n.owner)) == Some(true) => match signal(member, message) {
                Some(Signal::Closed(id)) => {
                    notifications(|n| n.alerts.close(id));
                    emit(event, 4, id, 0, "");
                }
                Some(Signal::Token(id, token)) => {
                    notifications(|n| n.alerts.offer(id, token));
                }
                Some(Signal::Invoked(id, action)) => {
                    if let Some(token) = notifications(|n| n.alerts.invoke(id)).flatten() {
                        activation::clicked(&token);
                    }
                    emit(event, 5, id, 0, &action);
                }
                Some(Signal::Replied(id, reply)) => emit(event, 6, id, 0, &reply),
                None => {}
            },
            (Some(BUS), Some("NameOwnerChanged")) => {
                if let Some((old, new)) = bus::owner_change(message, SERVICE)
                    && let Some(lost) = notifications(|n| {
                        let lost = owner_changed(&mut n.owner, &mut n.alerts, &mut n.capabilities, &old, &new)?;
                        Some(if lost { n.pending.reset() } else { Vec::new() })
                    })
                    .flatten()
                {
                    emit(event, 7, 0, 0, "");
                    for call in lost {
                        call.finish(event, None);
                    }
                }
            }
            _ => {}
        },
        _ => {}
    }
}

fn start<T>(
    slot: &Mutex<Option<T>>,
    entry: T,
    spawn: impl FnOnce(Box<dyn FnOnce() + Send + 'static>) -> io::Result<()>,
    listen: impl FnOnce() + Send + 'static,
) -> io::Result<()> {
    let (ready, gate) = mpsc::sync_channel(1);
    spawn(Box::new(move || {
        if gate.recv().is_ok() {
            listen();
        }
    }))?;
    *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(entry);
    let _ = ready.send(());
    Ok(())
}

fn connect(connection: Connection, event: Event) -> zbus::Result<()> {
    let (pending, messages) = bus::messages(&connection);
    let bus = DBusProxy::new(&connection)?;
    let rules = [
        format!("type='signal',sender='{SERVICE}',path='{PATH}',interface='{SERVICE}'"),
        bus::owner_rule(SERVICE),
    ];
    for rule in &rules {
        bus.add_match_rule(rule.as_str().try_into()?)?;
    }
    let owner = bus.get_name_owner(SERVICE.try_into()?).map(|name| name.to_string()).unwrap_or_default();
    let entry = Notifications { connection, event, owner, alerts: Alerts::default(), pending, capabilities: None, actions: Vec::new(), hints: HashMap::new() };
    let spawn = |task: Box<dyn FnOnce() + Send + 'static>| {
        thread::Builder::new().name("loom-notifications".into()).spawn(task).map(|_| ())
    };
    start(&NOTIFICATIONS, entry, spawn, move || {
        messages.listen(
            || notifications(|n| n.pending.next()),
            |message| receive(event, message),
            |call| call.finish(event, None),
        );
        lock().take();
        emit(event, 8, 0, 0, "");
    })?;
    Ok(())
}

fn call<B: serde::Serialize + zbus::zvariant::DynamicType>(n: &mut Notifications, interface: &str, member: &str, reply: Option<Call>, body: &B) -> bool {
    let message = Message::method_call(PATH, member)
        .and_then(|call| call.destination(SERVICE))
        .and_then(|call| call.interface(interface))
        .and_then(|call| if reply.is_some() { Ok(call) } else { call.with_flags(Flags::NoReplyExpected) })
        .and_then(|call| call.build(body));
    let Ok(message) = message else { return false };
    match reply {
        Some(call) => n.pending.send(&n.connection, &message, call, bus::STARTUP).is_ok(),
        None => n.connection.send(&message).is_ok(),
    }
}

#[ffi_export]
pub fn loom_notifications_connect(event: extern "C" fn(u32, u32, u32, char_p::Raw)) -> bool {
    lock().is_none() && bus::session().and_then(|connection| connect(connection, event)).is_ok()
}

#[ffi_export]
pub fn loom_notifications_capabilities(id: u32) -> bool {
    let mut state = lock();
    let Some(n) = state.as_mut() else { return false };
    if let Some(Capabilities::Recovered(names)) = n.capabilities.take() {
        let event = n.event;
        drop(state);
        report(event, id, Some(names));
        return true;
    }
    n.capabilities = Some(Capabilities::Asked(id));
    call(n, SERVICE, "GetCapabilities", Some(Call::Capabilities(id)), &())
}

#[ffi_export]
pub fn loom_notifications_inhibited(id: u32) -> bool {
    let arguments = (SERVICE, "Inhibited");
    notifications(|n| call(n, "org.freedesktop.DBus.Properties", "Get", Some(Call::Inhibited(id)), &arguments)) == Some(true)
}

#[ffi_export]
pub fn loom_notifications_action(name: char_p::Ref<'_>, title: char_p::Ref<'_>) {
    notifications(|n| n.actions.extend([name.to_string(), title.to_string()]));
}

#[ffi_export]
pub fn loom_notifications_text(name: char_p::Ref<'_>, text: char_p::Ref<'_>) {
    notifications(|n| n.hints.insert(name.to_string(), Value::from(text.to_string())));
}

#[ffi_export]
pub fn loom_notifications_flag(name: char_p::Ref<'_>, on: bool) {
    notifications(|n| n.hints.insert(name.to_string(), Value::from(on)));
}

#[ffi_export]
pub fn loom_notifications_send(id: u32, replaces: u32, summary: char_p::Ref<'_>, body: char_p::Ref<'_>) -> bool {
    notifications(|n| {
        let (actions, hints) = (std::mem::take(&mut n.actions), std::mem::take(&mut n.hints));
        let arguments = ("Telegram", replaces, "telegram", summary.to_str(), body.to_str(), actions, hints, -1i32);
        call(n, SERVICE, "Notify", Some(Call::Notify(id)), &arguments)
    }) == Some(true)
}

#[ffi_export]
pub fn loom_notifications_close(id: u32) {
    notifications(|n| call(n, SERVICE, "CloseNotification", None, &(id,)));
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn ignored(_: u32, _: u32, _: u32, _: char_p::Raw) {}

    #[test]
    fn a_frozen_bus_does_not_hold_the_notifications() {
        let (daemon, address) = bus::testing::daemon();
        let client = bus::testing::client(&address);
        daemon.signal("-STOP");
        let (send, answer) = std::sync::mpsc::channel();
        let asking = client.clone();
        thread::spawn(move || send.send(connect(asking, ignored).is_err()));
        assert_eq!(answer.recv_timeout(bus::PATIENCE * 2), Ok(true));
        daemon.signal("-CONT");
        connect(client, ignored).unwrap();
    }

    fn message<B: serde::Serialize + zbus::zvariant::DynamicType>(member: &str, body: &B) -> Message {
        Message::signal(PATH, SERVICE, member).unwrap().build(body).unwrap()
    }

    fn parsed<B: serde::Serialize + zbus::zvariant::DynamicType>(member: &str, body: &B) -> Option<Signal> {
        signal(member, &message(member, body))
    }

    #[test]
    fn signals_carry_the_server_id() {
        assert_eq!(parsed("NotificationClosed", &(7u32, 2u32)), Some(Signal::Closed(7)));
        assert_eq!(parsed("ActivationToken", &(7u32, "host_TIME5")), Some(Signal::Token(7, "host_TIME5".into())));
        assert_eq!(parsed("ActionInvoked", &(7u32, "default")), Some(Signal::Invoked(7, "default".into())));
        assert_eq!(parsed("NotificationReplied", &(7u32, "да")), Some(Signal::Replied(7, "да".into())));
    }

    #[test]
    fn malformed_signals_are_dropped() {
        assert_eq!(parsed("ActionInvoked", &("7", "default")), None);
        assert_eq!(parsed("NotificationClosed", &(7u32,)), None);
        assert_eq!(parsed("Unknown", &(7u32, 2u32)), None);
        assert_eq!(parsed("NotificationReplied", &(7u32, "a".repeat(TEXT_LIMIT + 1))), None);
    }

    #[test]
    fn inhibited_is_a_flag_or_unknown() {
        for (value, expected) in [(Value::from(true), Some(true)), (Value::from(false), Some(false)), (Value::from("true"), None)] {
            assert_eq!(inhibited(&message("A", &value)), expected);
        }
        assert_eq!(inhibited(&message("A", &true)), None);
    }

    #[test]
    fn capabilities_are_bounded() {
        assert_eq!(capabilities(&message("A", &vec!["body", "actions"])), Some(vec!["body".into(), "actions".into()]));
        assert_eq!(capabilities(&message("A", &vec!["body"; COUNT_LIMIT + 1])), None);
        assert_eq!(capabilities(&message("A", &7u32)), None);
    }

    #[test]
    fn only_the_service_and_bus_errors_are_genuine() {
        for kind in [Type::MethodReturn, Type::Error, Type::Signal] {
            assert!(is_genuine(kind, ":1.7", ":1.7"));
            assert!(!is_genuine(kind, ":1.99", ":1.7"));
            assert!(!is_genuine(kind, "", ""));
            assert_eq!(is_genuine(kind, BUS, ":1.7"), kind == Type::Error);
            assert_eq!(is_genuine(kind, BUS, ""), kind == Type::Error);
        }
    }

    fn owner_message(sender: &str, path: &str, interface: &str, member: &str, name: &str, old: &str, new: &str) -> Message {
        Message::signal(path, interface, member).unwrap().sender(sender).unwrap().build(&(name, old, new)).unwrap()
    }

    fn active_alerts() -> Alerts {
        let mut alerts = Alerts::default();
        alerts.show(7);
        alerts.offer(7, "tok".into());
        alerts
    }

    #[test]
    fn owner_change_requires_bus_sender_and_path() {
        let valid = owner_message(BUS, "/org/freedesktop/DBus", BUS, "NameOwnerChanged", SERVICE, ":1.5", ":1.6");
        assert_eq!(bus::owner_change(&valid, SERVICE), Some((":1.5".into(), ":1.6".into())));
        let wrong_path = owner_message(BUS, PATH, BUS, "NameOwnerChanged", SERVICE, ":1.5", ":1.6");
        assert_eq!(bus::owner_change(&wrong_path, SERVICE), None);
        let wrong_sender = owner_message(":1.5", "/org/freedesktop/DBus", BUS, "NameOwnerChanged", SERVICE, ":1.5", ":1.6");
        assert_eq!(bus::owner_change(&wrong_sender, SERVICE), None);
        let wrong_interface = owner_message(BUS, "/org/freedesktop/DBus", SERVICE, "NameOwnerChanged", SERVICE, ":1.5", ":1.6");
        assert_eq!(bus::owner_change(&wrong_interface, SERVICE), None);
        let wrong_member = owner_message(BUS, "/org/freedesktop/DBus", BUS, "Other", SERVICE, ":1.5", ":1.6");
        assert_eq!(bus::owner_change(&wrong_member, SERVICE), None);
        let wrong_service = owner_message(BUS, "/org/freedesktop/DBus", BUS, "NameOwnerChanged", "org.example.Other", ":1.5", ":1.6");
        assert_eq!(bus::owner_change(&wrong_service, SERVICE), None);
    }

    #[test]
    fn stale_owner_changes_are_ignored() {
        for (old, new) in [(":1.4", ""), (":1.4", ":1.6"), (":1.4", ":1.5"), ("", ":1.4"), ("", ":1.5")] {
            let mut owner = ":1.5".to_owned();
            let mut alerts = active_alerts();
            let mut capabilities = Some(Capabilities::Asked(42));
            assert_eq!(owner_changed(&mut owner, &mut alerts, &mut capabilities, old, new), None);
            assert_eq!(owner, ":1.5");
            assert!(matches!(capabilities, Some(Capabilities::Asked(42))));
            assert_eq!(alerts.invoke(7).as_deref(), Some("tok"));
            alerts.offer(7, "tok2".into());
            assert_eq!(alerts.invoke(7).as_deref(), Some("tok2"));
        }
    }

    #[test]
    fn duplicate_owner_changes_are_ignored() {
        let mut owner = ":1.5".to_owned();
        let mut alerts = active_alerts();
        let mut capabilities = Some(Capabilities::Asked(42));
        assert_eq!(owner_changed(&mut owner, &mut alerts, &mut capabilities, ":1.5", ":1.5"), None);
        assert_eq!(owner, ":1.5");
        assert!(matches!(capabilities, Some(Capabilities::Asked(42))));
        assert_eq!(alerts.invoke(7).as_deref(), Some("tok"));

        let mut empty = String::new();
        let mut empty_alerts = active_alerts();
        let mut empty_capabilities = Some(Capabilities::Asked(7));
        assert_eq!(owner_changed(&mut empty, &mut empty_alerts, &mut empty_capabilities, "", ""), None);
        assert_eq!(empty, "");
        assert!(matches!(empty_capabilities, Some(Capabilities::Asked(7))));
        assert_eq!(empty_alerts.invoke(7).as_deref(), Some("tok"));
    }

    #[test]
    fn genuine_acquire_updates_owner_and_preserves_capabilities() {
        let mut owner = String::new();
        let mut alerts = active_alerts();
        let mut capabilities = Some(Capabilities::Asked(42));
        assert_eq!(owner_changed(&mut owner, &mut alerts, &mut capabilities, "", ":1.5"), Some(false));
        assert_eq!(owner, ":1.5");
        assert!(matches!(capabilities, Some(Capabilities::Asked(42))));
        assert_eq!(alerts.invoke(7), None);
        alerts.offer(7, "late".into());
        assert_eq!(alerts.invoke(7), None);
    }

    #[test]
    fn genuine_loss_clears_owner_alerts_and_capabilities() {
        let mut owner = ":1.5".to_owned();
        let mut alerts = active_alerts();
        let mut capabilities = Some(Capabilities::Asked(42));
        assert_eq!(owner_changed(&mut owner, &mut alerts, &mut capabilities, ":1.5", ""), Some(true));
        assert_eq!(owner, "");
        assert!(capabilities.is_none());
        assert_eq!(alerts.invoke(7), None);
        alerts.offer(7, "late".into());
        assert_eq!(alerts.invoke(7), None);
    }

    #[test]
    fn genuine_replacement_updates_owner_and_resets_alerts_and_capabilities() {
        let mut owner = ":1.5".to_owned();
        let mut alerts = active_alerts();
        let mut capabilities = Some(Capabilities::Asked(42));
        assert_eq!(owner_changed(&mut owner, &mut alerts, &mut capabilities, ":1.5", ":1.6"), Some(true));
        assert_eq!(owner, ":1.6");
        assert!(capabilities.is_none());
        assert_eq!(alerts.invoke(7), None);
        alerts.offer(7, "late".into());
        assert_eq!(alerts.invoke(7), None);
    }

    #[test]
    fn start_leaves_slot_empty_and_emits_nothing_when_spawn_fails() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        let slot = Mutex::new(None);
        let emitted = Arc::new(AtomicBool::new(false));
        let emitted_in = emitted.clone();
        let result = start(
            &slot,
            (),
            |_| Err(io::Error::new(io::ErrorKind::WouldBlock, "spawn failed")),
            move || {
                emitted_in.store(true, Ordering::SeqCst);
            },
        );
        assert!(result.is_err());
        assert!(slot.lock().unwrap().is_none());
        assert!(!emitted.load(Ordering::SeqCst));
    }

    #[test]
    fn start_installs_slot_before_listener_runs_and_clears_on_exit() {
        use std::time::Duration;

        static SLOT: Mutex<Option<()>> = Mutex::new(None);
        *SLOT.lock().unwrap() = None;
        let (started_tx, started_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let result = start(
            &SLOT,
            (),
            |task| {
                thread::spawn(move || {
                    started_tx.send(()).unwrap();
                    task();
                });
                started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                thread::sleep(Duration::from_millis(20));
                Ok(())
            },
            move || {
                let installed = SLOT.lock().unwrap().is_some();
                SLOT.lock().unwrap().take();
                done_tx.send(installed).unwrap();
            },
        );
        assert!(result.is_ok());
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(5)), Ok(true));
        assert!(SLOT.lock().unwrap().is_none());
    }
}
