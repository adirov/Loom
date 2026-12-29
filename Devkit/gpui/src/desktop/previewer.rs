use super::{activation, bus, parent};
use safer_ffi::prelude::*;
use std::{
    collections::HashMap,
    io,
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::Duration,
};
use zbus::{
    blocking::{Connection, MessageIterator, connection::Builder, fdo::DBusProxy},
    message::{Message, Type},
    zvariant::OwnedValue,
};

const BUS: &str = "org.freedesktop.DBus";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const SERVICE: &str = "org.gnome.NautilusPreviewer";
const INTERFACE: &str = "org.gnome.NautilusPreviewer2";
const PATH: &str = "/org/gnome/NautilusPreviewer";
const INVALID: &str = "org.freedesktop.DBus.Error.InvalidArgs";
const PATIENCE: Duration = Duration::from_secs(10);

static PREVIEWER: Mutex<Option<Connection>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Connection>> {
    PREVIEWER.lock().unwrap_or_else(PoisonError::into_inner)
}

fn is_genuine(sender: &str, owner: &str) -> bool {
    !sender.is_empty() && sender == owner
}

fn visibility(message: &Message, owner: &mut String) -> Option<bool> {
    let header = message.header();
    if message.message_type() != Type::Signal {
        return None;
    }
    let sender = header.sender()?.as_str();
    match (header.interface()?.as_str(), header.member()?.as_str()) {
        (PROPERTIES, "PropertiesChanged") if header.path()?.as_str() == PATH && is_genuine(sender, owner) => {
            let (interface, changed, _): (String, HashMap<String, OwnedValue>, Vec<String>) = message.body().deserialize().ok()?;
            changed.get("Visible").filter(|_| interface == INTERFACE).and_then(|visible| visible.downcast_ref().ok())
        }
        (BUS, "NameOwnerChanged") if sender == BUS => {
            let (name, old, new): (String, String, String) = message.body().deserialize().ok()?;
            if name != SERVICE || old != *owner || old == new {
                return None;
            }
            let lost = !old.is_empty();
            *owner = new;
            lost.then_some(false)
        }
        _ => None,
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

fn connect(connection: Connection, changed: extern "C" fn(bool)) -> zbus::Result<()> {
    let messages = MessageIterator::from(&connection);
    let bus = DBusProxy::new(&connection)?;
    let rules = [
        format!("type='signal',sender='{SERVICE}',path='{PATH}',interface='{PROPERTIES}',member='PropertiesChanged',arg0='{INTERFACE}'"),
        format!("type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{SERVICE}'"),
    ];
    for rule in &rules {
        bus.add_match_rule(rule.as_str().try_into()?)?;
    }
    let mut owner = match bus.get_name_owner(SERVICE.try_into()?) {
        Ok(name) => name.to_string(),
        Err(zbus::fdo::Error::NameHasNoOwner(_)) => String::new(),
        Err(error) => return Err(error.into()),
    };
    let spawn = |task: Box<dyn FnOnce() + Send + 'static>| {
        thread::Builder::new().name("loom-previewer".into()).spawn(task).map(|_| ())
    };
    start(&PREVIEWER, connection, spawn, move || {
        for message in messages {
            let Ok(message) = message else { break };
            if let Some(visible) = visibility(&message, &mut owner) {
                changed(visible);
            }
        }
        lock().take();
        changed(false);
    })?;
    Ok(())
}

fn show(connection: &Connection, uri: &str) -> bool {
    let parent = parent::or_window("");
    let token = activation::token().unwrap_or_default();
    let recent = connection.call_method(Some(SERVICE), PATH, Some(INTERFACE), "ShowFile", &(uri, &parent, false, token));
    match recent {
        Err(zbus::Error::MethodError(name, ..)) if name.as_str() == INVALID => {
            connection.call_method(Some(SERVICE), PATH, Some(INTERFACE), "ShowFile", &(uri, &parent, false)).is_ok()
        }
        reply => reply.is_ok(),
    }
}

fn hide(connection: &Connection) -> zbus::Result<()> {
    bus::tell(connection, SERVICE, PATH, INTERFACE, "Close")
}

#[ffi_export]
pub fn loom_previewer_connect(changed: extern "C" fn(bool)) -> bool {
    lock().is_none()
        && Builder::session().and_then(|builder| builder.method_timeout(PATIENCE).build()).and_then(|connection| connect(connection, changed)).is_ok()
}

#[ffi_export]
pub fn loom_previewer_show(uri: char_p::Ref<'_>) -> bool {
    let connection = lock().clone();
    connection.is_some_and(|connection| show(&connection, uri.to_str()))
}

#[ffi_export]
pub fn loom_previewer_hide() {
    let connection = lock().clone();
    if let Some(connection) = connection {
        let _ = hide(&connection);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Value;

    fn changed(sender: Option<&'static str>, path: &'static str, signal_interface: &'static str, interface: &str, values: &[(&str, Value<'_>)]) -> Message {
        let values: HashMap<_, _> = values.iter().map(|(name, value)| (*name, value)).collect();
        let builder = Message::signal(path, signal_interface, "PropertiesChanged").unwrap();
        let builder = match sender {
            Some(sender) => builder.sender(sender).unwrap(),
            None => builder,
        };
        builder.build(&(interface, values, Vec::<&str>::new())).unwrap()
    }

    fn owner(sender: Option<&'static str>, signal_interface: &'static str, name: &str, old: &str, new: &str) -> Message {
        let builder = Message::signal("/org/freedesktop/DBus", signal_interface, "NameOwnerChanged").unwrap();
        let builder = match sender {
            Some(sender) => builder.sender(sender).unwrap(),
            None => builder,
        };
        builder.build(&(name, old, new)).unwrap()
    }

    #[test]
    fn the_window_of_the_previewer_is_followed() {
        let mut current = ":1.4".to_owned();
        for visible in [true, false] {
            assert_eq!(visibility(&changed(Some(":1.4"), PATH, PROPERTIES, INTERFACE, &[("Visible", visible.into())]), &mut current), Some(visible));
        }
        assert_eq!(visibility(&changed(Some(":1.4"), PATH, PROPERTIES, INTERFACE, &[("ParentHandle", "x11:0".into())]), &mut current), None);
        assert_eq!(visibility(&changed(Some(":1.4"), PATH, PROPERTIES, INTERFACE, &[("Visible", "yes".into())]), &mut current), None);
        assert_eq!(visibility(&changed(Some(":1.4"), PATH, PROPERTIES, "org.example.Other", &[("Visible", true.into())]), &mut current), None);
        assert_eq!(visibility(&changed(Some(":1.4"), "/org/example", PROPERTIES, INTERFACE, &[("Visible", true.into())]), &mut current), None);
        assert_eq!(visibility(&changed(Some(":1.9"), PATH, PROPERTIES, INTERFACE, &[("Visible", true.into())]), &mut current), None);
        assert_eq!(visibility(&changed(Some(BUS), PATH, PROPERTIES, INTERFACE, &[("Visible", true.into())]), &mut current), None);
        assert_eq!(visibility(&changed(None, PATH, PROPERTIES, INTERFACE, &[("Visible", true.into())]), &mut current), None);
        assert_eq!(visibility(&changed(Some(":1.4"), PATH, INTERFACE, INTERFACE, &[("Visible", true.into())]), &mut current), None);
        assert_eq!(visibility(&changed(Some(":1.4"), PATH, "org.example.Other", INTERFACE, &[("Visible", true.into())]), &mut current), None);
        let mut empty = String::new();
        assert_eq!(visibility(&changed(Some(":1.4"), PATH, PROPERTIES, INTERFACE, &[("Visible", true.into())]), &mut empty), None);
        assert_eq!(empty, "");
    }

    #[test]
    fn a_previewer_that_ends_has_no_window() {
        let mut current = ":1.4".to_owned();
        assert_eq!(visibility(&owner(Some(BUS), BUS, "org.example.Other", ":1.4", ""), &mut current), None);
        assert_eq!(visibility(&owner(Some(":1.9"), BUS, SERVICE, ":1.4", ""), &mut current), None);
        assert_eq!(visibility(&owner(None, BUS, SERVICE, ":1.4", ""), &mut current), None);
        assert_eq!(visibility(&owner(Some(BUS), PROPERTIES, SERVICE, ":1.4", ""), &mut current), None);
        assert_eq!(visibility(&owner(Some(BUS), SERVICE, SERVICE, ":1.4", ""), &mut current), None);
        assert_eq!(current, ":1.4");

        assert_eq!(visibility(&owner(Some(BUS), BUS, SERVICE, ":1.4", ""), &mut current), Some(false));
        assert_eq!(current, "");
        assert_eq!(visibility(&owner(Some(BUS), BUS, SERVICE, ":1.4", ""), &mut current), None);
        assert_eq!(current, "");
        assert_eq!(visibility(&changed(Some(":1.4"), PATH, PROPERTIES, INTERFACE, &[("Visible", true.into())]), &mut current), None);

        assert_eq!(visibility(&owner(Some(BUS), BUS, SERVICE, "", ":1.5"), &mut current), None);
        assert_eq!(current, ":1.5");
        assert_eq!(visibility(&changed(Some(":1.4"), PATH, PROPERTIES, INTERFACE, &[("Visible", true.into())]), &mut current), None);
        assert_eq!(visibility(&changed(Some(":1.5"), PATH, PROPERTIES, INTERFACE, &[("Visible", true.into())]), &mut current), Some(true));

        assert_eq!(visibility(&owner(Some(BUS), BUS, SERVICE, ":1.5", ":1.6"), &mut current), Some(false));
        assert_eq!(current, ":1.6");
        assert_eq!(visibility(&changed(Some(":1.5"), PATH, PROPERTIES, INTERFACE, &[("Visible", true.into())]), &mut current), None);
        assert_eq!(visibility(&changed(Some(":1.6"), PATH, PROPERTIES, INTERFACE, &[("Visible", true.into())]), &mut current), Some(true));

        assert_eq!(visibility(&owner(Some(BUS), BUS, SERVICE, ":1.4", ":1.6"), &mut current), None);
        assert_eq!(visibility(&owner(Some(BUS), BUS, SERVICE, ":1.4", ""), &mut current), None);
        assert_eq!(visibility(&owner(Some(BUS), BUS, SERVICE, "", ":1.5"), &mut current), None);
        assert_eq!(visibility(&owner(Some(BUS), BUS, SERVICE, ":1.4", ":1.5"), &mut current), None);
        assert_eq!(visibility(&changed(Some(":1.6"), PATH, PROPERTIES, INTERFACE, &[("Visible", true.into())]), &mut current), Some(true));
        assert_eq!(current, ":1.6");
    }

    struct Stuck(std::sync::mpsc::Sender<()>);

    #[zbus::interface(name = "org.gnome.NautilusPreviewer2")]
    impl Stuck {
        fn show_file(&self, _uri: &str, _parent: &str, _toggle: bool, _activation_token: &str) {}

        async fn close(&self) {
            self.0.send(()).unwrap();
            std::future::pending::<()>().await
        }
    }

    #[test]
    fn a_close_that_is_never_answered_holds_no_later_preview() {
        let (_daemon, address) = bus::testing::daemon();
        let (asked, question) = std::sync::mpsc::channel();
        let _service = Builder::address(address.as_str()).unwrap().name(SERVICE).unwrap()
            .serve_at(PATH, Stuck(asked)).unwrap().build().unwrap();
        let client = bus::testing::client(&address);
        let (send, answer) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let _ = hide(&client);
            send.send(show(&client, "file:///tmp/next.pdf"))
        });
        assert_eq!(answer.recv_timeout(bus::PATIENCE * 3), Ok(true));
        assert_eq!(question.recv_timeout(bus::PATIENCE), Ok(()));
    }

    struct Previewer(std::sync::Arc<Mutex<Vec<String>>>);

    #[zbus::interface(name = "org.gnome.NautilusPreviewer2")]
    impl Previewer {
        fn show_file(&self, uri: &str, _parent: &str, _toggle: bool, _activation_token: &str) {
            self.0.lock().unwrap().push(format!("show:{uri}"));
        }

        fn close(&self) {
            self.0.lock().unwrap().push("close".into());
        }
    }

    #[test]
    #[ignore = "requires dbus-run-session"]
    fn hiding_the_window_reaches_the_previewer() {
        let Some(parent_bus) = std::env::var_os("LOOM_PREVIEWER_PARENT_BUS") else {
            let (_, module) = module_path!().split_once("::").unwrap();
            let status = std::process::Command::new("dbus-run-session")
                .arg("--").arg(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact"])
                .arg(format!("{module}::hiding_the_window_reaches_the_previewer"))
                .env("LOOM_PREVIEWER_PARENT_BUS", std::env::var_os("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default())
                .env_remove("DBUS_SESSION_BUS_ADDRESS").status().unwrap();
            assert!(status.success());
            return;
        };
        let address = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").unwrap();
        assert!(!address.is_empty() && address != parent_bus);
        let calls = std::sync::Arc::new(Mutex::new(Vec::new()));
        let service = Builder::session().unwrap().name(SERVICE).unwrap()
            .serve_at(PATH, Previewer(calls.clone())).unwrap().build().unwrap();
        let connection = Builder::session().unwrap().method_timeout(PATIENCE).build().unwrap();
        let uri = "file:///tmp/report.pdf";
        assert!(show(&connection, uri));
        *lock() = Some(connection.clone());
        loom_previewer_hide();
        lock().take();
        let deadline = std::time::Instant::now() + PATIENCE;
        while calls.lock().unwrap().len() < 2 && std::time::Instant::now() < deadline {
            thread::yield_now();
        }
        assert_eq!(*calls.lock().unwrap(), [format!("show:{uri}"), "close".into()]);
        service.release_name(SERVICE).unwrap();
        assert!(hide(&connection).is_ok());
        assert_eq!(calls.lock().unwrap().len(), 2);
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
