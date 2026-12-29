use super::bus::{self, BUS};
use safer_ffi::prelude::*;
use std::{
    collections::HashMap,
    io,
    num::NonZeroU32,
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
    thread,
};
use zbus::{
    blocking::{Connection, MessageIterator, fdo::DBusProxy},
    message::{Flags, Message, Type},
};

const SERVICE: &str = "org.freedesktop.thumbnails.Thumbnailer1";
const PATH: &str = "/org/freedesktop/thumbnails/Thumbnailer1";
const COUNT_LIMIT: usize = 256;

type Finished = extern "C" fn(u32);

#[derive(Default)]
struct Jobs {
    asked: HashMap<NonZeroU32, u32>,
    running: HashMap<u32, u32>,
    early: Vec<u32>,
}

#[derive(Debug, PartialEq)]
enum Event {
    Accepted(NonZeroU32, u32),
    Refused(NonZeroU32),
    Finished(u32),
    Lost,
}

struct Thumbnails {
    connection: Connection,
    jobs: Jobs,
}

static THUMBNAILS: Mutex<Option<Thumbnails>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Thumbnails>> {
    THUMBNAILS.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Jobs {
    fn receive(&mut self, event: &Event) -> Vec<u32> {
        match event {
            Event::Accepted(serial, handle) => {
                let Some(id) = self.asked.remove(serial) else { return Vec::new() };
                let early = self.early.iter().position(|entry| entry == handle).map(|index| self.early.swap_remove(index)).is_some();
                if !early {
                    self.running.insert(*handle, id);
                }
                if self.asked.is_empty() {
                    self.early.clear();
                }
                early.then_some(id).into_iter().collect()
            }
            Event::Refused(serial) => {
                let id = self.asked.remove(serial);
                if self.asked.is_empty() {
                    self.early.clear();
                }
                id.into_iter().collect()
            }
            Event::Finished(handle) => {
                let id = self.running.remove(handle);
                if id.is_none() && !self.asked.is_empty() && self.early.len() < COUNT_LIMIT {
                    self.early.push(*handle);
                }
                id.into_iter().collect()
            }
            Event::Lost => {
                self.early.clear();
                self.asked.drain().map(|(_, id)| id).chain(self.running.drain().map(|(_, id)| id)).collect()
            }
        }
    }

    fn cancel(&mut self, id: u32) -> Option<u32> {
        self.asked.retain(|_, asked| *asked != id);
        if self.asked.is_empty() {
            self.early.clear();
        }
        let handle = self.running.iter().find(|(_, running)| **running == id).map(|(handle, _)| *handle)?;
        self.running.remove(&handle);
        Some(handle)
    }
}

fn is_genuine(kind: Type, sender: &str, owner: &str) -> bool {
    !sender.is_empty() && (sender == owner || kind == Type::Error && sender == BUS)
}

fn parse(message: &Message, owner: &mut String) -> Option<Event> {
    let header = message.header();
    let sender = header.sender().map(|name| name.as_str()).unwrap_or_default();
    let kind = message.message_type();
    match kind {
        Type::MethodReturn if is_genuine(kind, sender, owner) => {
            let serial = header.reply_serial()?;
            Some(message.body().deserialize().map_or(Event::Refused(serial), |handle| Event::Accepted(serial, handle)))
        }
        Type::Error if is_genuine(kind, sender, owner) => header.reply_serial().map(Event::Refused),
        Type::Signal => match (header.interface()?.as_str(), header.member()?.as_str()) {
            (SERVICE, "Finished") if is_genuine(kind, sender, owner) => message.body().deserialize().ok().map(Event::Finished),
            (BUS, "NameOwnerChanged") => {
                let previous = bus::replace_owner(message, SERVICE, owner)?;
                (!previous.is_empty()).then_some(Event::Lost)
            }
            _ => None,
        },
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

fn connect(connection: Connection, finished: Finished) -> zbus::Result<()> {
    let messages = MessageIterator::from(&connection);
    let bus = DBusProxy::new(&connection)?;
    let rules = [
        format!("type='signal',sender='{SERVICE}',interface='{SERVICE}',member='Finished'"),
        bus::owner_rule(SERVICE),
    ];
    for rule in &rules {
        bus.add_match_rule(rule.as_str().try_into()?)?;
    }
    let mut owner = match bus.get_name_owner(SERVICE.try_into()?) {
        Ok(name) => name.to_string(),
        Err(zbus::fdo::Error::NameHasNoOwner(_)) => String::new(),
        Err(error) => return Err(error.into()),
    };
    let entry = Thumbnails { connection, jobs: Jobs::default() };
    let spawn = |task: Box<dyn FnOnce() + Send + 'static>| {
        thread::Builder::new().name("loom-thumbnails".into()).spawn(task).map(|_| ())
    };
    start(&THUMBNAILS, entry, spawn, move || {
        for message in messages {
            let Ok(message) = message else { break };
            if let Some(event) = parse(&message, &mut owner) {
                let ids = lock().as_mut().map(|thumbnails| thumbnails.jobs.receive(&event)).unwrap_or_default();
                ids.into_iter().for_each(|id| finished(id));
            }
        }
        let ids = lock().take().map(|mut thumbnails| thumbnails.jobs.receive(&Event::Lost)).unwrap_or_default();
        ids.into_iter().for_each(|id| finished(id));
    })?;
    Ok(())
}

fn send(connection: &Connection, member: &str, flags: Option<Flags>, body: &(impl serde::Serialize + zbus::zvariant::DynamicType)) -> zbus::Result<NonZeroU32> {
    let call = Message::method_call(PATH, member)?.destination(SERVICE)?.interface(SERVICE)?;
    let message = match flags {
        Some(flags) => call.with_flags(flags)?,
        None => call,
    }
    .build(body)?;
    connection.send(&message)?;
    Ok(message.primary_header().serial_num())
}

fn connect_with(open: impl FnOnce() -> zbus::Result<Connection>, finished: Finished) -> bool {
    lock().is_some() || open().and_then(|connection| connect(connection, finished)).is_ok()
}

#[ffi_export]
pub fn loom_thumbnails_connect(finished: Finished) -> bool {
    connect_with(bus::session, finished)
}

#[ffi_export]
pub fn loom_thumbnails_queue(id: u32, uri: char_p::Ref<'_>, kind: char_p::Ref<'_>, flavor: char_p::Ref<'_>) -> bool {
    lock().as_mut().is_some_and(|thumbnails| {
        let body = (vec![uri.to_str()], vec![kind.to_str()], flavor.to_str(), "foreground", 0u32);
        send(&thumbnails.connection, "Queue", None, &body).is_ok_and(|serial| {
            thumbnails.jobs.asked.insert(serial, id);
            true
        })
    })
}

#[ffi_export]
pub fn loom_thumbnails_cancel(id: u32) {
    if let Some(thumbnails) = lock().as_mut()
        && let Some(handle) = thumbnails.jobs.cancel(id)
    {
        _ = send(&thumbnails.connection, "Dequeue", Some(Flags::NoReplyExpected), &(handle,));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn serial(number: u32) -> NonZeroU32 {
        NonZeroU32::new(number).unwrap()
    }

    fn asked(jobs: &[(u32, u32)]) -> Jobs {
        Jobs { asked: jobs.iter().map(|(number, id)| (serial(*number), *id)).collect(), ..Jobs::default() }
    }

    #[test]
    fn a_job_finishes_once_with_its_own_id() {
        let mut jobs = asked(&[(5, 1), (6, 2)]);
        assert!(jobs.receive(&Event::Accepted(serial(5), 40)).is_empty());
        assert!(jobs.receive(&Event::Accepted(serial(6), 41)).is_empty());
        assert_eq!(jobs.receive(&Event::Finished(41)), [2]);
        assert!(jobs.receive(&Event::Finished(41)).is_empty());
        assert_eq!(jobs.receive(&Event::Finished(40)), [1]);
    }

    #[test]
    fn a_job_that_finishes_before_its_reply_is_not_lost() {
        let mut jobs = asked(&[(5, 1)]);
        assert!(jobs.receive(&Event::Finished(40)).is_empty());
        assert_eq!(jobs.receive(&Event::Accepted(serial(5), 40)), [1]);
        assert!(jobs.early.is_empty() && jobs.running.is_empty());
        assert!(jobs.receive(&Event::Finished(77)).is_empty());
        assert!(jobs.early.is_empty());
    }

    #[test]
    fn an_early_finish_is_consumed_once_when_accepted() {
        let mut jobs = asked(&[(5, 1), (6, 2)]);
        assert!(jobs.receive(&Event::Finished(40)).is_empty());
        assert_eq!(jobs.receive(&Event::Accepted(serial(5), 40)), [1]);
        assert!(jobs.early.is_empty() && jobs.running.is_empty());
        assert!(jobs.receive(&Event::Accepted(serial(6), 40)).is_empty());
        assert_eq!(jobs.running.get(&40), Some(&2));
        assert_eq!(jobs.cancel(2), Some(40));
        assert!(jobs.running.is_empty());
    }

    #[test]
    fn a_refusal_and_a_lost_service_finish_what_is_open() {
        let mut jobs = asked(&[(5, 1), (6, 2), (7, 3)]);
        assert_eq!(jobs.receive(&Event::Refused(serial(5))), [1]);
        jobs.receive(&Event::Accepted(serial(6), 40));
        let mut lost = jobs.receive(&Event::Lost);
        lost.sort_unstable();
        assert_eq!(lost, [2, 3]);
        assert!(jobs.receive(&Event::Lost).is_empty());
    }

    #[test]
    fn a_cancelled_job_is_taken_from_the_service_only_when_it_has_a_handle() {
        let mut jobs = asked(&[(5, 1), (6, 2)]);
        jobs.receive(&Event::Accepted(serial(5), 40));
        assert_eq!(jobs.cancel(1), Some(40));
        assert_eq!(jobs.cancel(2), None);
        assert!(jobs.receive(&Event::Accepted(serial(6), 41)).is_empty());
        assert!(jobs.running.is_empty());
    }

    #[test]
    fn a_refused_last_job_clears_early_finishes() {
        let mut jobs = asked(&[(5, 1), (6, 2)]);
        assert!(jobs.receive(&Event::Finished(40)).is_empty());
        assert_eq!(jobs.receive(&Event::Refused(serial(5))), [1]);
        assert_eq!(jobs.early, [40]);
        assert_eq!(jobs.receive(&Event::Accepted(serial(6), 40)), [2]);
        assert!(jobs.early.is_empty() && jobs.running.is_empty());
        jobs.asked.insert(serial(7), 3);
        assert!(jobs.receive(&Event::Finished(41)).is_empty());
        assert_eq!(jobs.receive(&Event::Refused(serial(7))), [3]);
        assert!(jobs.early.is_empty());
        jobs.asked.insert(serial(8), 4);
        assert!(jobs.receive(&Event::Accepted(serial(8), 41)).is_empty());
        assert_eq!(jobs.running.get(&41), Some(&4));
    }

    #[test]
    fn a_cancelled_last_job_clears_early_finishes() {
        let mut jobs = asked(&[(5, 1), (6, 2)]);
        assert!(jobs.receive(&Event::Finished(40)).is_empty());
        assert_eq!(jobs.cancel(1), None);
        assert_eq!(jobs.early, [40]);
        assert_eq!(jobs.receive(&Event::Accepted(serial(6), 40)), [2]);
        assert!(jobs.early.is_empty() && jobs.running.is_empty());
        jobs.asked.insert(serial(7), 3);
        assert!(jobs.receive(&Event::Finished(41)).is_empty());
        assert_eq!(jobs.cancel(3), None);
        assert!(jobs.early.is_empty());
        jobs.asked.insert(serial(8), 4);
        assert!(jobs.receive(&Event::Accepted(serial(8), 41)).is_empty());
        assert_eq!(jobs.running.get(&41), Some(&4));
    }

    fn signal(sender: &'static str, interface: &'static str, member: &'static str) -> zbus::message::Builder<'static> {
        let path = if member == "NameOwnerChanged" { "/org/freedesktop/DBus" } else { PATH };
        Message::signal(path, interface, member).unwrap().sender(sender).unwrap()
    }

    #[test]
    fn messages_of_the_wrong_shape_are_refused() {
        let mut owner = ":1.2".to_owned();
        assert_eq!(parse(&signal(":1.2", SERVICE, "Finished").build(&(7u32,)).unwrap(), &mut owner), Some(Event::Finished(7)));
        assert_eq!(parse(&signal(":1.2", SERVICE, "Finished").build(&("7",)).unwrap(), &mut owner), None);
        assert_eq!(parse(&signal(":1.2", SERVICE, "Ready").build(&(7u32,)).unwrap(), &mut owner), None);
        assert_eq!(parse(&signal(BUS, BUS, "NameOwnerChanged").build(&(SERVICE, ":1.2", "")).unwrap(), &mut owner), Some(Event::Lost));
        assert_eq!(owner, "");
        assert_eq!(parse(&signal(BUS, BUS, "NameOwnerChanged").build(&(SERVICE, "", ":1.2")).unwrap(), &mut owner), None);
        assert_eq!(owner, ":1.2");
        assert_eq!(parse(&signal(":1.9", BUS, "NameOwnerChanged").build(&(SERVICE, ":1.2", "")).unwrap(), &mut owner), None);
        assert_eq!(owner, ":1.2");
        let call = Message::method_call(PATH, "Queue").unwrap().build(&()).unwrap();
        let number = call.primary_header().serial_num();
        assert_eq!(
            parse(&Message::method_return(&call.header()).unwrap().sender(":1.2").unwrap().build(&(9u32,)).unwrap(), &mut owner),
            Some(Event::Accepted(number, 9))
        );
        assert_eq!(
            parse(&Message::method_return(&call.header()).unwrap().sender(":1.2").unwrap().build(&("9",)).unwrap(), &mut owner),
            Some(Event::Refused(number))
        );
    }

    #[test]
    fn only_the_service_and_bus_errors_are_accepted() {
        let call = Message::method_call(PATH, "Queue").unwrap().build(&()).unwrap();
        let serial = call.primary_header().serial_num();
        let reply = |sender: &str| Message::method_return(&call.header()).unwrap().sender(sender).unwrap().build(&(9u32,)).unwrap();
        let error = |sender: &str| {
            Message::error(&call.header(), "org.freedesktop.DBus.Error.NoReply").unwrap().sender(sender).unwrap().build(&"").unwrap()
        };
        let finished = |sender: &'static str| signal(sender, SERVICE, "Finished").build(&(9u32,)).unwrap();
        let owner_changed = |sender: &'static str, old: &str, new: &str| signal(sender, BUS, "NameOwnerChanged").build(&(SERVICE, old, new)).unwrap();

        let mut owner = ":1.2".to_owned();
        assert_eq!(parse(&reply(":1.9"), &mut owner), None);
        assert_eq!(parse(&reply(BUS), &mut owner), None);
        assert_eq!(parse(&Message::method_return(&call.header()).unwrap().build(&(9u32,)).unwrap(), &mut owner), None);
        assert_eq!(parse(&finished(":1.9"), &mut owner), None);
        assert_eq!(parse(&finished(BUS), &mut owner), None);
        assert_eq!(parse(&Message::signal(PATH, SERVICE, "Finished").unwrap().build(&(9u32,)).unwrap(), &mut owner), None);
        assert_eq!(parse(&error(":1.9"), &mut owner), None);
        assert_eq!(parse(&Message::error(&call.header(), "org.freedesktop.DBus.Error.NoReply").unwrap().build(&"").unwrap(), &mut owner), None);
        assert_eq!(parse(&signal(BUS, SERVICE, "NameOwnerChanged").build(&(SERVICE, ":1.2", "")).unwrap(), &mut owner), None);
        assert_eq!(parse(&signal(BUS, BUS, "NameOwnerChanged").build(&("org.other.Service", ":1.2", "")).unwrap(), &mut owner), None);
        assert_eq!(owner, ":1.2");

        assert_eq!(parse(&reply(":1.2"), &mut owner), Some(Event::Accepted(serial, 9)));
        assert_eq!(parse(&finished(":1.2"), &mut owner), Some(Event::Finished(9)));
        assert_eq!(parse(&error(":1.2"), &mut owner), Some(Event::Refused(serial)));
        assert_eq!(parse(&error(BUS), &mut owner), Some(Event::Refused(serial)));

        assert_eq!(parse(&owner_changed(BUS, ":1.2", ""), &mut owner), Some(Event::Lost));
        assert_eq!(owner, "");
        assert_eq!(parse(&reply(":1.2"), &mut owner), None);
        assert_eq!(parse(&finished(":1.2"), &mut owner), None);
        assert_eq!(parse(&error(":1.2"), &mut owner), None);
        assert_eq!(parse(&error(BUS), &mut owner), Some(Event::Refused(serial)));

        assert_eq!(parse(&owner_changed(BUS, "", ":1.5"), &mut owner), None);
        assert_eq!(owner, ":1.5");
        assert_eq!(parse(&reply(":1.5"), &mut owner), Some(Event::Accepted(serial, 9)));
        assert_eq!(parse(&finished(":1.5"), &mut owner), Some(Event::Finished(9)));

        assert_eq!(parse(&owner_changed(BUS, ":1.5", ":1.6"), &mut owner), Some(Event::Lost));
        assert_eq!(owner, ":1.6");
        assert_eq!(parse(&reply(":1.5"), &mut owner), None);
        assert_eq!(parse(&finished(":1.5"), &mut owner), None);
        assert_eq!(parse(&reply(":1.6"), &mut owner), Some(Event::Accepted(serial, 9)));
        assert_eq!(parse(&finished(":1.6"), &mut owner), Some(Event::Finished(9)));

        assert_eq!(parse(&owner_changed(BUS, ":1.4", ":1.6"), &mut owner), None);
        assert_eq!(owner, ":1.6");
    }

    #[test]
    fn stale_owner_changes_are_ignored() {
        let owner_changed = |old: &str, new: &str| signal(BUS, BUS, "NameOwnerChanged").build(&(SERVICE, old, new)).unwrap();

        let mut owner = ":1.2".to_owned();
        assert_eq!(parse(&owner_changed(":1.4", ""), &mut owner), None);
        assert_eq!(owner, ":1.2");
        assert_eq!(parse(&owner_changed(":1.4", ":1.5"), &mut owner), None);
        assert_eq!(owner, ":1.2");
        assert_eq!(parse(&owner_changed("", ":1.5"), &mut owner), None);
        assert_eq!(owner, ":1.2");
    }

    #[test]
    fn duplicate_owner_changes_are_ignored() {
        let owner_changed = |old: &str, new: &str| signal(BUS, BUS, "NameOwnerChanged").build(&(SERVICE, old, new)).unwrap();

        let mut owner = ":1.2".to_owned();
        assert_eq!(parse(&owner_changed(":1.2", ":1.2"), &mut owner), None);
        assert_eq!(owner, ":1.2");
        assert_eq!(parse(&owner_changed(":1.4", ":1.4"), &mut owner), None);
        assert_eq!(owner, ":1.2");

        let mut empty = String::new();
        assert_eq!(parse(&owner_changed("", ""), &mut empty), None);
        assert_eq!(empty, "");
    }

    #[test]
    fn owner_change_with_wrong_path_is_ignored() {
        let wrong_path = |path: &'static str, old: &str, new: &str| {
            Message::signal(path, BUS, "NameOwnerChanged").unwrap().sender(BUS).unwrap().build(&(SERVICE, old, new)).unwrap()
        };

        let mut owner = ":1.2".to_owned();
        assert_eq!(parse(&wrong_path(PATH, ":1.2", ""), &mut owner), None);
        assert_eq!(owner, ":1.2");
        assert_eq!(parse(&wrong_path("/other", ":1.2", ":1.3"), &mut owner), None);
        assert_eq!(owner, ":1.2");

        let mut empty = String::new();
        assert_eq!(parse(&wrong_path(PATH, "", ":1.2"), &mut empty), None);
        assert_eq!(empty, "");
    }

    #[test]
    fn genuine_owner_changes_update_owner_and_report_loss() {
        let owner_changed = |old: &str, new: &str| signal(BUS, BUS, "NameOwnerChanged").build(&(SERVICE, old, new)).unwrap();

        let mut owner = ":1.2".to_owned();
        assert_eq!(parse(&owner_changed(":1.2", ""), &mut owner), Some(Event::Lost));
        assert_eq!(owner, "");

        assert_eq!(parse(&owner_changed("", ":1.2"), &mut owner), None);
        assert_eq!(owner, ":1.2");

        assert_eq!(parse(&owner_changed(":1.2", ":1.3"), &mut owner), Some(Event::Lost));
        assert_eq!(owner, ":1.3");
    }

    #[test]
    fn connect_succeeds_while_connected_and_reconnects_after_loss() {
        use std::ffi::CString;
        use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
        use std::time::{Duration, Instant};

        static CALLBACKS: AtomicUsize = AtomicUsize::new(0);
        static LAST_ID: AtomicU32 = AtomicU32::new(0);
        extern "C" fn on_finished(id: u32) {
            LAST_ID.store(id, Ordering::SeqCst);
            CALLBACKS.fetch_add(1, Ordering::SeqCst);
        }

        fn queue(id: u32) -> bool {
            let uri = CString::new("file:///tmp/a.png").unwrap();
            let kind = CString::new("image/png").unwrap();
            let flavor = CString::new("normal").unwrap();
            loom_thumbnails_queue(
                id,
                char_p::Ref::from(uri.as_c_str()),
                char_p::Ref::from(kind.as_c_str()),
                char_p::Ref::from(flavor.as_c_str()),
            )
        }

        fn wait_disconnected() {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if lock().is_none() {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
            panic!("thumbnails connection did not clear after daemon exit");
        }

        CALLBACKS.store(0, Ordering::SeqCst);
        LAST_ID.store(0, Ordering::SeqCst);

        let (daemon1, address1) = bus::testing::daemon();
        let mut opens = 0;
        assert!(connect_with(|| { opens += 1; Ok(bus::testing::client(&address1)) }, on_finished));
        assert_eq!(opens, 1);
        daemon1.signal("-STOP");
        assert!(queue(1));
        assert!(connect_with(|| { opens += 1; Ok(bus::testing::client(&address1)) }, on_finished));
        assert_eq!(opens, 1);

        drop(daemon1);
        wait_disconnected();
        assert!(!queue(99));
        let deadline = Instant::now() + Duration::from_secs(5);
        while CALLBACKS.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(CALLBACKS.load(Ordering::SeqCst), 1);
        assert_eq!(LAST_ID.load(Ordering::SeqCst), 1);

        assert!(!connect_with(|| Err(zbus::Error::Failure("unavailable".into())), on_finished));
        assert!(lock().is_none());

        let (daemon2, address2) = bus::testing::daemon();
        assert!(connect_with(|| { opens += 1; Ok(bus::testing::client(&address2)) }, on_finished));
        assert_eq!(opens, 2);
        daemon2.signal("-STOP");
        assert!(queue(2));
        loom_thumbnails_cancel(2);
        drop(daemon2);
        wait_disconnected();
        assert_eq!(CALLBACKS.load(Ordering::SeqCst), 1);

        let (daemon3, address3) = bus::testing::daemon();
        assert!(connect_with(|| { opens += 1; Ok(bus::testing::client(&address3)) }, on_finished));
        assert_eq!(opens, 3);
        daemon3.signal("-STOP");
        assert!(queue(3));
        loom_thumbnails_cancel(3);
        drop(daemon3);
        wait_disconnected();
        assert_eq!(CALLBACKS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn start_leaves_slot_empty_and_emits_nothing_when_spawn_fails() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        let slot = Mutex::new(None);
        let mut published_during_spawn = false;
        let emitted = Arc::new(AtomicBool::new(false));
        let emitted_in = emitted.clone();
        let result = start(
            &slot,
            (),
            |_| {
                published_during_spawn = slot.lock().unwrap().is_some();
                Err(io::Error::new(io::ErrorKind::WouldBlock, "spawn failed"))
            },
            move || {
                emitted_in.store(true, Ordering::SeqCst);
            },
        );
        assert!(result.is_err());
        assert!(!published_during_spawn);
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
