use super::bus;
use safer_ffi::prelude::*;
use std::{
    collections::HashMap,
    io,
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
    thread,
};
use zbus::{
    blocking::{Connection, MessageIterator, fdo::DBusProxy},
    message::{Message, Type},
    zvariant::Value,
};

const BUS: &str = "org.freedesktop.DBus";
const LAUNCHER: &str = "com.canonical.Unity";
const INTERFACE: &str = "com.canonical.Unity.LauncherEntry";
const PATH: &str = "/com/canonical/unity/launcherentry/telegram";

static LAUNCHERS: Mutex<Option<Connection>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Connection>> {
    LAUNCHERS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn started(message: &Message) -> bool {
    let header = message.header();
    message.message_type() == Type::Signal
        && header.sender().is_some_and(|name| name.as_str() == BUS)
        && header.member().is_some_and(|name| name.as_str() == "NameOwnerChanged")
        && message.body().deserialize::<(String, String, String)>().is_ok_and(|(name, _, new)| name == LAUNCHER && !new.is_empty())
}

fn properties(count: i64) -> HashMap<&'static str, Value<'static>> {
    HashMap::from([("count", Value::from(count)), ("count-visible", Value::from(count > 0))])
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

fn connect(connection: Connection, restarted: extern "C" fn()) -> zbus::Result<()> {
    let messages = MessageIterator::from(&connection);
    let rule = format!("type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{LAUNCHER}'");
    DBusProxy::new(&connection)?.add_match_rule(rule.as_str().try_into()?)?;
    let spawn = |task: Box<dyn FnOnce() + Send + 'static>| {
        thread::Builder::new().name("loom-launcher".into()).spawn(task).map(|_| ())
    };
    start(&LAUNCHERS, connection, spawn, move || {
        for message in messages {
            let Ok(message) = message else { break };
            if started(&message) {
                restarted();
            }
        }
        lock().take();
    })?;
    Ok(())
}

#[ffi_export]
pub fn loom_launcher_connect(restarted: extern "C" fn()) -> bool {
    lock().is_none() && bus::session().and_then(|connection| connect(connection, restarted)).is_ok()
}

#[ffi_export]
pub fn loom_launcher_update(uri: char_p::Ref<'_>, count: i64) -> bool {
    let connection = lock().clone();
    connection.is_some_and(|connection| connection.emit_signal(None::<&str>, PATH, INTERFACE, "Update", &(uri.to_str(), properties(count))).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner_changed(name: &str, new: &str) -> Message {
        Message::signal("/org/freedesktop/DBus", BUS, "NameOwnerChanged").unwrap().sender(BUS).unwrap().build(&(name, "", new)).unwrap()
    }

    #[test]
    fn only_a_launcher_that_appears_counts_as_a_start() {
        assert!(started(&owner_changed(LAUNCHER, ":1.7")));
        assert!(!started(&owner_changed(LAUNCHER, "")));
        assert!(!started(&owner_changed("org.example.Other", ":1.7")));
    }

    #[test]
    fn the_count_is_hidden_at_zero() {
        assert_eq!(properties(0)["count-visible"], Value::from(false));
        assert_eq!(properties(12)["count-visible"], Value::from(true));
        assert_eq!(properties(12)["count"], Value::from(12i64));
    }

    #[test]
    fn the_update_has_the_signature_launchers_read() {
        let message = Message::signal(PATH, INTERFACE, "Update").unwrap().build(&("application://telegram.desktop", properties(3))).unwrap();
        assert_eq!(message.header().signature().to_string_no_parens(), "sa{sv}");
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
    fn start_installs_slot_before_reader_emits_any_event() {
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
                done_tx.send((installed, true)).unwrap();
            },
        );
        assert!(result.is_ok());
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(5)), Ok((true, true)));
        assert!(SLOT.lock().unwrap().is_some());
    }
}
