use safer_ffi::prelude::*;
use std::{
    collections::HashMap,
    num::NonZeroU32,
    sync::{Mutex, MutexGuard, Once, PoisonError},
    thread,
    time::{Duration, Instant},
};
use zbus::{
    blocking::{Connection, MessageIterator, connection::Builder, fdo::DBusProxy},
    fdo,
    message::{Message, Type},
    zvariant::{OwnedFd, Value},
};

const BUS: &str = "org.freedesktop.DBus";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const LOGIND: &str = "org.freedesktop.login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";
const OWN_SESSION: &str = "/org/freedesktop/login1/session/auto";
const GNOME_SAVER: &str = "org.gnome.ScreenSaver";
const COMMON_SAVER: &str = "org.freedesktop.ScreenSaver";
const MUTTER: &str = "org.gnome.Mutter.DisplayConfig";
const BODY_LIMIT: usize = 64 << 10;
const UNKNOWN: i32 = -1;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const FIRST_RETRY: Duration = Duration::from_millis(250);
const MAX_RETRY: Duration = Duration::from_secs(30);

type Event = extern "C" fn(u32, u64, i32, i32);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Service {
    Login,
    ScreenSaver,
    Display,
}

#[derive(Clone, Copy)]
enum Request {
    Read(Service),
    DelaySleep,
}

#[derive(Debug, PartialEq)]
enum Outcome {
    Running(Service, bool),
    Changed(Service),
    Sleep(bool),
    ScreenSaver(bool),
    Answered(u64, i32, i32),
}

struct Call {
    id: u64,
    request: Request,
    owner: String,
}

#[derive(Default)]
struct State {
    owners: HashMap<String, String>,
    pending: HashMap<NonZeroU32, Call>,
    sleep_delays: HashMap<u64, OwnedFd>,
}

struct Link {
    connection: Connection,
    state: State,
}

static LINKS: Mutex<[Option<Link>; 2]> = Mutex::new([None, None]);

fn lock() -> MutexGuard<'static, [Option<Link>; 2]> {
    LINKS.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Service {
    const ALL: [Self; 3] = [Self::Login, Self::ScreenSaver, Self::Display];

    fn names(self) -> &'static [&'static str] {
        match self {
            Self::Login => &[LOGIND],
            Self::ScreenSaver => &[GNOME_SAVER, COMMON_SAVER],
            Self::Display => &[MUTTER],
        }
    }

    fn signals(self, name: &str) -> Vec<String> {
        let changes = |interface| format!("interface='{PROPERTIES}',member='PropertiesChanged',arg0='{interface}'");
        match self {
            Self::Login => vec![format!("interface='{MANAGER}',member='PrepareForSleep'"), changes(SESSION)],
            Self::ScreenSaver => vec![format!("interface='{name}',member='ActiveChanged'")],
            Self::Display => vec![changes(name)],
        }
    }

    fn link(self) -> usize {
        usize::from(self != Self::Login)
    }
}

impl Request {
    fn service(self) -> Service {
        if let Self::Read(service) = self { service } else { Service::Login }
    }
}

fn flag(message: &Message) -> Option<bool> {
    message.body().deserialize().ok()
}

fn session(reply: &Message) -> Option<(i32, i32)> {
    let body = reply.body();
    let properties: HashMap<&str, Value> = body.deserialize().ok()?;
    let read = |name| match properties.get(name) {
        Some(Value::Bool(on)) => i32::from(*on),
        _ => UNKNOWN,
    };
    Some((read("Active"), read("LockedHint")))
}

fn power_save_mode(reply: &Message) -> Option<i32> {
    match reply.body().deserialize().ok()? {
        Value::I32(mode) => Some(mode),
        _ => None,
    }
}

fn changed(signal: &Message) -> Option<Service> {
    let body = signal.body();
    let (interface, changed, invalidated): (&str, HashMap<&str, Value>, Vec<&str>) = body.deserialize().ok()?;
    let (service, watched): (_, &[&str]) = match interface {
        SESSION => (Service::Login, &["Active", "LockedHint"]),
        MUTTER => (Service::Display, &["PowerSaveMode"]),
        _ => return None,
    };
    watched.iter().any(|name| changed.contains_key(name) || invalidated.contains(name)).then_some(service)
}

impl State {
    fn provider(&self, service: Service) -> Option<(&'static str, &str)> {
        let owner = |name: &str| self.owners.get(name).filter(|owner| !owner.is_empty());
        service.names().iter().find_map(|name| owner(name).map(|owner| (*name, owner.as_str())))
    }

    fn running(&self) -> impl Iterator<Item = Service> {
        Service::ALL.into_iter().filter(|service| self.provider(*service).is_some())
    }

    fn begin(&mut self, id: u64, request: Request) -> Option<Message> {
        let (name, owner) = self.provider(request.service())?;
        let owner = owner.to_owned();
        let path = format!("/{}", name.replace('.', "/"));
        let call = |path: &str, interface: &'static str, member: &'static str| {
            Message::method_call(path.to_owned(), member)?.destination(owner.clone())?.interface(interface)
        };
        let message = match request {
            Request::Read(Service::Login) => call(OWN_SESSION, PROPERTIES, "GetAll").ok()?.build(&SESSION),
            Request::Read(Service::ScreenSaver) => call(&path, name, "GetActive").ok()?.build(&()),
            Request::Read(Service::Display) => call(&path, PROPERTIES, "Get").ok()?.build(&(name, "PowerSaveMode")),
            Request::DelaySleep => call(&path, MANAGER, "Inhibit").ok()?.build(&("sleep", "Telegram", "Hide private content", "delay")),
        }
        .ok()?;
        self.pending.insert(message.primary_header().serial_num(), Call { id, request, owner });
        Some(message)
    }

    fn ask(&mut self, id: u64, request: Request, send: impl FnOnce(&Message) -> zbus::Result<()>) -> bool {
        let Some(message) = self.begin(id, request) else { return false };
        let serial = message.primary_header().serial_num();
        if send(&message).is_err() {
            self.pending.remove(&serial);
            return false;
        }
        true
    }

    fn receive(&mut self, message: &Message) -> Vec<Outcome> {
        let header = message.header();
        let Some(sender) = header.sender().map(|name| name.as_str()) else { return Vec::new() };
        let fits = message.body().data().len() <= BODY_LIMIT;
        if message.message_type() != Type::Signal {
            return header.reply_serial().and_then(|serial| self.answered(serial, sender, message, fits)).into_iter().collect();
        }
        let sent_by = |service| self.provider(service).is_some_and(|(_, owner)| owner == sender);
        let outcome = match (header.interface().map(|name| name.as_str()), header.member().map(|name| name.as_str())) {
            _ if !fits => None,
            (Some(BUS), Some("NameOwnerChanged")) if sender == BUS && header.path().is_some_and(|path| path.as_str() == "/org/freedesktop/DBus") => {
                return self.owner_changed(message);
            }
            (Some(MANAGER), Some("PrepareForSleep")) if sent_by(Service::Login) => flag(message).map(Outcome::Sleep),
            (Some(name), Some("ActiveChanged")) if self.provider(Service::ScreenSaver) == Some((name, sender)) => {
                flag(message).map(Outcome::ScreenSaver)
            }
            (Some(PROPERTIES), Some("PropertiesChanged")) => changed(message).filter(|service| sent_by(*service)).map(Outcome::Changed),
            _ => None,
        };
        outcome.into_iter().collect()
    }

    fn answered(&mut self, serial: NonZeroU32, sender: &str, reply: &Message, fits: bool) -> Option<Outcome> {
        let refused = reply.message_type() == Type::Error;
        self.pending.get(&serial).filter(|call| call.owner == sender || refused && sender == BUS)?;
        let Call { id, request, .. } = self.pending.remove(&serial)?;
        let answer = match request {
            _ if refused || !fits => None,
            Request::Read(Service::Login) => session(reply),
            Request::Read(Service::ScreenSaver) => flag(reply).map(|on| (on.into(), UNKNOWN)),
            Request::Read(Service::Display) => power_save_mode(reply).map(|mode| (mode, UNKNOWN)),
            Request::DelaySleep => reply.body().deserialize().ok().map(|delay| {
                self.sleep_delays.insert(id, delay);
                (1, UNKNOWN)
            }),
        };
        let (first, second) = answer.unwrap_or((UNKNOWN, UNKNOWN));
        Some(Outcome::Answered(id, first, second))
    }

    fn owner_changed(&mut self, signal: &Message) -> Vec<Outcome> {
        let Ok((name, old, owner)) = signal.body().deserialize::<(String, String, String)>() else { return Vec::new() };
        let Some(service) = Service::ALL.into_iter().find(|service| service.names().contains(&name.as_str())) else { return Vec::new() };
        let current = self.owners.get(&name).map_or("", String::as_str);
        if old != current || old == owner {
            return Vec::new();
        }
        let provider = |state: &Self| state.provider(service).map(|(name, owner)| (name, owner.to_owned()));
        let before = provider(self);
        self.owners.insert(name, owner);
        let after = provider(self);
        if before == after {
            return Vec::new();
        }
        let mut outcomes = Vec::new();
        if before.is_some() {
            outcomes.push(Outcome::Running(service, false));
            self.pending.retain(|_, call| {
                if call.request.service() == service {
                    outcomes.push(Outcome::Answered(call.id, UNKNOWN, UNKNOWN));
                    false
                } else {
                    true
                }
            });
        }
        if after.is_some() {
            outcomes.push(Outcome::Running(service, true));
        }
        outcomes
    }

    fn lost(self) -> Vec<Outcome> {
        let stopped = self.running().map(|service| Outcome::Running(service, false));
        stopped.chain(self.pending.values().map(|call| Outcome::Answered(call.id, UNKNOWN, UNKNOWN))).collect()
    }
}

fn deliver(event: Event, outcomes: Vec<Outcome>) {
    for outcome in outcomes {
        match outcome {
            Outcome::Running(service, on) => event(0, service as u64, on.into(), UNKNOWN),
            Outcome::Changed(service) => event(1, service as u64, UNKNOWN, UNKNOWN),
            Outcome::Sleep(on) => event(2, 0, on.into(), UNKNOWN),
            Outcome::ScreenSaver(on) => event(3, 0, on.into(), UNKNOWN),
            Outcome::Answered(id, first, second) => event(4, id, first, second),
        }
    }
}

fn connect(link: usize) -> zbus::Result<(Link, MessageIterator)> {
    let builder = if link == Service::Login.link() { Builder::system() } else { Builder::session() };
    let connection = builder?.method_timeout(CONNECT_TIMEOUT).build()?;
    let messages = MessageIterator::from(&connection);
    let bus = DBusProxy::new(&connection)?;
    let mut state = State::default();
    for service in Service::ALL.into_iter().filter(|service| service.link() == link) {
        for name in service.names() {
            let owner = format!("type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{name}'");
            bus.add_match_rule(owner.as_str().try_into()?)?;
            for signal in service.signals(name) {
                bus.add_match_rule(format!("type='signal',sender='{name}',{signal}").as_str().try_into()?)?;
            }
            match bus.get_name_owner((*name).try_into()?) {
                Ok(owner) => _ = state.owners.insert(name.to_string(), owner.to_string()),
                Err(fdo::Error::NameHasNoOwner(_)) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
    Ok((Link { connection, state }, messages))
}

fn follow(link: usize, event: Event) {
    let Ok((connected, messages)) = connect(link) else { return };
    let running = connected.state.running().map(|service| Outcome::Running(service, true)).collect();
    lock()[link] = Some(connected);
    deliver(event, running);
    for message in messages {
        let Ok(message) = message else { break };
        let outcomes = lock()[link].as_mut().map(|link| link.state.receive(&message));
        deliver(event, outcomes.unwrap_or_default());
    }
    let ended = lock()[link].take();
    deliver(event, ended.map(|link| link.state.lost()).unwrap_or_default());
}

fn ask(id: u64, request: Request) -> bool {
    let mut links = lock();
    let Some(link) = &mut links[request.service().link()] else { return false };
    link.state.ask(id, request, |message| link.connection.send(message))
}

#[ffi_export]
pub fn loom_session_observe(event: extern "C" fn(u32, u64, i32, i32)) {
    static START: Once = Once::new();
    START.call_once(|| {
        for link in [Service::Login.link(), Service::Display.link()] {
            _ = thread::Builder::new().name("loom-session".into()).spawn(move || {
                let mut delay = FIRST_RETRY;
                loop {
                    let start = Instant::now();
                    follow(link, event);
                    if start.elapsed() >= MAX_RETRY {
                        delay = FIRST_RETRY;
                    }
                    thread::sleep(delay);
                    delay = (delay * 2).min(MAX_RETRY);
                }
            });
        }
    });
}

#[ffi_export]
pub fn loom_session_read(id: u64, service: u32) -> bool {
    Service::ALL.get(service as usize).is_some_and(|service| ask(id, Request::Read(*service)))
}

#[ffi_export]
pub fn loom_session_delay_sleep(id: u64) -> bool {
    ask(id, Request::DelaySleep)
}

#[ffi_export]
pub fn loom_session_allow_sleep(id: u64) {
    if let Some(link) = &mut lock()[Service::Login.link()] {
        link.state.sleep_delays.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{PipeReader, Read, pipe};
    use zbus::zvariant::DynamicType;

    const OWNER: &str = ":1.7";
    const STRANGER: &str = ":1.8";
    const ANSWERED: (i32, i32) = (UNKNOWN, UNKNOWN);

    fn connected() -> State {
        State { owners: [LOGIND, COMMON_SAVER, MUTTER].map(|name| (name.into(), OWNER.into())).into(), ..State::default() }
    }

    fn signal<B: serde::Serialize + DynamicType>(state: &mut State, sender: &str, interface: &str, member: &str, body: &B) -> Vec<Outcome> {
        let signal = Message::signal("/any", interface, member).unwrap().sender(sender).unwrap();
        state.receive(&signal.build(body).unwrap())
    }

    fn change_owner_from(state: &mut State, sender: &str, name: &str, old: &str, owner: &str) -> Vec<Outcome> {
        let signal = Message::signal("/org/freedesktop/DBus", BUS, "NameOwnerChanged").unwrap().sender(sender).unwrap();
        state.receive(&signal.build(&(name, old, owner)).unwrap())
    }

    fn change_owner(state: &mut State, sender: &str, name: &str, owner: &str) -> Vec<Outcome> {
        let old = state.owners.get(name).cloned().unwrap_or_default();
        change_owner_from(state, sender, name, &old, owner)
    }

    fn reply<B: serde::Serialize + DynamicType>(state: &mut State, sender: &str, call: &Message, body: &B) -> Vec<Outcome> {
        let reply = Message::method_return(&call.header()).unwrap().sender(sender).unwrap();
        state.receive(&reply.build(body).unwrap())
    }

    fn refuse(state: &mut State, sender: &str, call: &Message) -> Vec<Outcome> {
        let error = Message::error(&call.header(), "org.freedesktop.DBus.Error.NoReply").unwrap().sender(sender).unwrap();
        state.receive(&error.build(&"").unwrap())
    }

    fn answer<B: serde::Serialize + DynamicType>(request: Request, body: &B) -> (i32, i32) {
        let mut state = connected();
        let call = state.begin(4, request).unwrap();
        match reply(&mut state, OWNER, &call, body)[..] {
            [Outcome::Answered(4, first, second)] => (first, second),
            ref outcomes => panic!("{outcomes:?}"),
        }
    }

    fn sleep_delay(state: &mut State, id: u64) -> PipeReader {
        let (reader, writer) = pipe().unwrap();
        let call = state.begin(id, Request::DelaySleep).unwrap();
        let delay = OwnedFd::from(std::os::fd::OwnedFd::from(writer));
        assert_eq!(reply(state, OWNER, &call, &delay), [Outcome::Answered(id, 1, UNKNOWN)]);
        reader
    }

    #[test]
    fn calls_go_to_the_running_service_and_never_start_one() {
        let shape = |request| {
            let message = connected().begin(1, request).unwrap();
            let (header, body) = (message.header(), message.body());
            let arguments = match body.signature().to_string().as_str() {
                "s" => body.deserialize::<String>().unwrap(),
                "(ss)" => format!("{:?}", body.deserialize::<(String, String)>().unwrap()),
                "(ssss)" => format!("{:?}", body.deserialize::<(String, String, String, String)>().unwrap()),
                other => other.into(),
            };
            let (path, interface, member) = (header.path().unwrap(), header.interface().unwrap(), header.member().unwrap());
            format!("{} {path} {interface} {member} {arguments}", header.destination().unwrap())
        };
        assert_eq!(
            shape(Request::Read(Service::Login)),
            ":1.7 /org/freedesktop/login1/session/auto org.freedesktop.DBus.Properties GetAll org.freedesktop.login1.Session"
        );
        assert_eq!(shape(Request::Read(Service::ScreenSaver)).trim(), ":1.7 /org/freedesktop/ScreenSaver org.freedesktop.ScreenSaver GetActive");
        assert_eq!(
            shape(Request::Read(Service::Display)),
            r#":1.7 /org/gnome/Mutter/DisplayConfig org.freedesktop.DBus.Properties Get ("org.gnome.Mutter.DisplayConfig", "PowerSaveMode")"#
        );
        assert_eq!(
            shape(Request::DelaySleep),
            r#":1.7 /org/freedesktop/login1 org.freedesktop.login1.Manager Inhibit ("sleep", "Telegram", "Hide private content", "delay")"#
        );
        for request in [Request::DelaySleep].into_iter().chain(Service::ALL.map(Request::Read)) {
            assert!(State::default().begin(1, request).is_none());
        }
    }

    #[test]
    fn signals_count_only_from_the_owner_of_the_service() {
        let mut state = connected();
        let nothing = HashMap::<&str, Value>::new();
        for (sender, expected) in [(OWNER, true), (STRANGER, false), (BUS, false)] {
            let outcomes = [
                signal(&mut state, sender, MANAGER, "PrepareForSleep", &true),
                signal(&mut state, sender, COMMON_SAVER, "ActiveChanged", &true),
                signal(&mut state, sender, PROPERTIES, "PropertiesChanged", &(SESSION, &nothing, vec!["LockedHint"])),
                signal(&mut state, sender, PROPERTIES, "PropertiesChanged", &(MUTTER, &nothing, vec!["PowerSaveMode"])),
            ];
            let all = [Outcome::Sleep(true), Outcome::ScreenSaver(true), Outcome::Changed(Service::Login), Outcome::Changed(Service::Display)];
            assert_eq!(outcomes.into_iter().flatten().collect::<Vec<_>>(), if expected { all.into() } else { vec![] }, "{sender}");
        }
        let anonymous = Message::signal("/any", MANAGER, "PrepareForSleep").unwrap().build(&true).unwrap();
        assert_eq!(state.receive(&anonymous), []);
        assert_eq!(signal(&mut State::default(), OWNER, MANAGER, "PrepareForSleep", &true), []);
        assert_eq!(change_owner(&mut state, STRANGER, LOGIND, STRANGER), []);
        assert_eq!(signal(&mut state, OWNER, MANAGER, "PrepareForSleep", &false), [Outcome::Sleep(false)]);
    }

    #[test]
    fn only_the_watched_properties_ask_for_a_read() {
        let mut state = connected();
        let mut changed = |interface: &str, name: &str, value: bool| {
            let values = HashMap::from([(name, Value::Bool(true))]);
            let body = if value { (interface, values, vec![]) } else { (interface, HashMap::new(), vec![name]) };
            signal(&mut state, OWNER, PROPERTIES, "PropertiesChanged", &body)
        };
        for value in [true, false] {
            for (interface, name) in [(SESSION, "IdleHint"), (SESSION, "PowerSaveMode"), (MUTTER, "LockedHint"), (LOGIND, "Active")] {
                assert_eq!(changed(interface, name, value), [], "{interface} {name}");
            }
            for name in ["Active", "LockedHint"] {
                assert_eq!(changed(SESSION, name, value), [Outcome::Changed(Service::Login)]);
            }
            assert_eq!(changed(MUTTER, "PowerSaveMode", value), [Outcome::Changed(Service::Display)]);
        }
    }

    #[test]
    fn broken_or_huge_signals_are_dropped() {
        let mut state = connected();
        assert_eq!(signal(&mut state, OWNER, MANAGER, "PrepareForSleep", &1u32), []);
        assert_eq!(signal(&mut state, OWNER, MANAGER, "PrepareForSleep", &()), []);
        assert_eq!(signal(&mut state, OWNER, COMMON_SAVER, "ActiveChanged", &"true"), []);
        assert_eq!(signal(&mut state, OWNER, PROPERTIES, "PropertiesChanged", &SESSION), []);
        let huge = (SESSION, HashMap::from([("LockedHint", Value::from("a".repeat(BODY_LIMIT)))]), Vec::<&str>::new());
        assert_eq!(signal(&mut state, OWNER, PROPERTIES, "PropertiesChanged", &huge), []);
    }

    #[test]
    fn answers_carry_the_state_or_nothing() {
        let session = |properties: &[(&str, Value<'_>)]| {
            let properties: HashMap<_, _> = properties.iter().map(|(name, value)| (*name, value)).collect();
            answer(Request::Read(Service::Login), &properties)
        };
        assert_eq!(session(&[("Active", true.into()), ("LockedHint", false.into()), ("Id", "2".into())]), (1, 0));
        assert_eq!(session(&[("Active", false.into())]), (0, UNKNOWN));
        assert_eq!(session(&[("Active", 1u32.into()), ("LockedHint", true.into())]), (UNKNOWN, 1));
        assert_eq!(session(&[("LockedHint", true.into()), ("Id", "a".repeat(BODY_LIMIT).into())]), ANSWERED);
        assert_eq!(answer(Request::Read(Service::ScreenSaver), &true), (1, UNKNOWN));
        assert_eq!(answer(Request::Read(Service::ScreenSaver), &1u32), ANSWERED);
        assert_eq!(answer(Request::Read(Service::Display), &Value::I32(3)), (3, UNKNOWN));
        assert_eq!(answer(Request::Read(Service::Display), &Value::from("3")), ANSWERED);
        assert_eq!(answer(Request::DelaySleep, &7u32), ANSWERED);
    }

    #[test]
    fn a_call_is_answered_once_by_the_asked_service_or_the_bus() {
        let mut state = connected();
        let first = state.begin(1, Request::Read(Service::ScreenSaver)).unwrap();
        assert_eq!(reply(&mut state, STRANGER, &first, &true), []);
        assert_eq!(reply(&mut state, BUS, &first, &true), []);
        assert_eq!(refuse(&mut state, STRANGER, &first), []);
        assert_eq!(reply(&mut state, OWNER, &first, &true), [Outcome::Answered(1, 1, UNKNOWN)]);
        assert_eq!(reply(&mut state, OWNER, &first, &true), []);
        for sender in [OWNER, BUS] {
            let next = state.begin(2, Request::Read(Service::Login)).unwrap();
            assert_eq!(refuse(&mut state, sender, &next), [Outcome::Answered(2, UNKNOWN, UNKNOWN)]);
        }
    }

    #[test]
    fn the_sleep_delay_lasts_until_it_is_given_back() {
        let mut state = connected();
        let (mut first, mut second) = (sleep_delay(&mut state, 1), sleep_delay(&mut state, 2));
        assert_eq!(state.sleep_delays.len(), 2);
        state.sleep_delays.remove(&1);
        assert_eq!(first.read(&mut [0]).unwrap(), 0);
        assert_eq!(state.sleep_delays.keys().collect::<Vec<_>>(), [&2]);
        assert_eq!(state.lost().len(), 3);
        assert_eq!(second.read(&mut [0]).unwrap(), 0);
    }

    #[test]
    fn a_service_that_restarts_is_lost_and_found() {
        let mut state = connected();
        assert_eq!(change_owner(&mut state, BUS, LOGIND, ""), [Outcome::Running(Service::Login, false)]);
        assert!(state.begin(1, Request::DelaySleep).is_none());
        assert_eq!(change_owner(&mut state, BUS, LOGIND, STRANGER), [Outcome::Running(Service::Login, true)]);
        assert_eq!(change_owner(&mut state, BUS, LOGIND, OWNER), [Outcome::Running(Service::Login, false), Outcome::Running(Service::Login, true)]);
        assert_eq!(change_owner(&mut state, BUS, "org.example", STRANGER), []);
    }

    #[test]
    fn the_screen_saver_of_gnome_comes_first() {
        let mut state = connected();
        let switched = [Outcome::Running(Service::ScreenSaver, false), Outcome::Running(Service::ScreenSaver, true)];
        assert_eq!(change_owner(&mut state, BUS, GNOME_SAVER, STRANGER), switched);
        assert_eq!(signal(&mut state, OWNER, COMMON_SAVER, "ActiveChanged", &false), []);
        assert_eq!(signal(&mut state, STRANGER, GNOME_SAVER, "ActiveChanged", &true), [Outcome::ScreenSaver(true)]);
        assert_eq!(change_owner(&mut state, BUS, COMMON_SAVER, ""), []);
        assert_eq!(change_owner(&mut state, BUS, COMMON_SAVER, OWNER), []);
        assert_eq!(change_owner(&mut state, BUS, GNOME_SAVER, ""), switched);
        assert_eq!(signal(&mut state, OWNER, COMMON_SAVER, "ActiveChanged", &true), [Outcome::ScreenSaver(true)]);
    }

    #[test]
    fn a_lost_bus_stops_the_services_and_answers_the_open_calls() {
        let mut state = connected();
        state.owners.remove(MUTTER);
        state.begin(5, Request::Read(Service::Login)).unwrap();
        assert_eq!(
            state.lost(),
            [Outcome::Running(Service::Login, false), Outcome::Running(Service::ScreenSaver, false), Outcome::Answered(5, UNKNOWN, UNKNOWN)]
        );
    }

    #[test]
    fn a_failed_send_removes_the_pending_call() {
        let mut state = connected();
        let mut kept = None;
        assert!(state.ask(1, Request::Read(Service::ScreenSaver), |message| {
            kept = Some(message.clone());
            Ok(())
        }));
        let kept = kept.unwrap();
        let mut failed = None;
        assert!(!state.ask(2, Request::Read(Service::Login), |message| {
            failed = Some(message.clone());
            Err(zbus::Error::Failure("disconnected".into()))
        }));
        let failed = failed.unwrap();
        assert_eq!(state.pending.keys().copied().collect::<Vec<_>>(), [kept.primary_header().serial_num()]);
        assert_eq!(reply(&mut state, OWNER, &failed, &HashMap::<&str, Value>::new()), []);
        assert_eq!(reply(&mut state, OWNER, &kept, &true), [Outcome::Answered(1, 1, UNKNOWN)]);
        assert!(state.pending.is_empty());

        let mut disconnected = connected();
        assert!(!disconnected.ask(3, Request::DelaySleep, |_| Err(zbus::Error::Failure("disconnected".into()))));
        assert!(disconnected.pending.is_empty());
        assert_eq!(
            disconnected.lost(),
            [Outcome::Running(Service::Login, false), Outcome::Running(Service::ScreenSaver, false), Outcome::Running(Service::Display, false)]
        );
    }

    #[test]
    fn a_missing_service_does_not_send_or_record_a_call() {
        let mut state = State::default();
        let mut sent = false;
        assert!(!state.ask(1, Request::Read(Service::Login), |_| {
            sent = true;
            Ok(())
        }));
        assert!(!sent);
        assert!(state.pending.is_empty());
    }

    #[test]
    fn a_service_change_answers_only_its_pending_calls() {
        let mut state = connected();
        let login_read = state.begin(1, Request::Read(Service::Login)).unwrap();
        let delay_sleep = state.begin(2, Request::DelaySleep).unwrap();
        let saver_read = state.begin(3, Request::Read(Service::ScreenSaver)).unwrap();
        let display_read = state.begin(4, Request::Read(Service::Display)).unwrap();

        let stopped = change_owner(&mut state, BUS, LOGIND, "");
        assert_eq!(stopped.first(), Some(&Outcome::Running(Service::Login, false)));
        let mut answered = stopped[1..]
            .iter()
            .map(|outcome| match outcome {
                Outcome::Answered(id, first, second) => (*id, *first, *second),
                other => panic!("unexpected outcome: {other:?}"),
            })
            .collect::<Vec<_>>();
        answered.sort_unstable();
        assert_eq!(answered, [(1, UNKNOWN, UNKNOWN), (2, UNKNOWN, UNKNOWN)]);
        assert_eq!(reply(&mut state, OWNER, &login_read, &HashMap::<&str, Value>::new()), []);
        assert_eq!(refuse(&mut state, BUS, &delay_sleep), []);
        assert_eq!(state.pending.len(), 2);

        let restarted = change_owner(&mut state, BUS, MUTTER, STRANGER);
        assert_eq!(
            restarted,
            [Outcome::Running(Service::Display, false), Outcome::Answered(4, UNKNOWN, UNKNOWN), Outcome::Running(Service::Display, true)]
        );
        assert_eq!(reply(&mut state, OWNER, &display_read, &Value::I32(1)), []);
        assert_eq!(state.pending.keys().copied().collect::<Vec<_>>(), [saver_read.primary_header().serial_num()]);

        let next_display = state.begin(5, Request::Read(Service::Display)).unwrap();
        assert_eq!(next_display.header().destination().unwrap().to_string(), STRANGER);
        assert_eq!(reply(&mut state, OWNER, &saver_read, &true), [Outcome::Answered(3, 1, UNKNOWN)]);
        assert_eq!(reply(&mut state, STRANGER, &next_display, &Value::I32(2)), [Outcome::Answered(5, 2, UNKNOWN)]);
        assert!(state.pending.is_empty());
    }

    #[test]
    fn a_screen_saver_switch_answers_only_its_old_owner_calls() {
        let mut state = connected();
        let common = state.begin(1, Request::Read(Service::ScreenSaver)).unwrap();
        assert_eq!(
            change_owner(&mut state, BUS, GNOME_SAVER, STRANGER),
            [
                Outcome::Running(Service::ScreenSaver, false),
                Outcome::Answered(1, UNKNOWN, UNKNOWN),
                Outcome::Running(Service::ScreenSaver, true),
            ]
        );
        assert_eq!(reply(&mut state, OWNER, &common, &true), []);
        assert!(state.pending.is_empty());

        let gnome = state.begin(2, Request::Read(Service::ScreenSaver)).unwrap();
        assert_eq!(change_owner(&mut state, BUS, COMMON_SAVER, ""), []);
        assert_eq!(state.pending.keys().copied().collect::<Vec<_>>(), [gnome.primary_header().serial_num()]);
        assert_eq!(change_owner(&mut state, BUS, COMMON_SAVER, OWNER), []);
        assert_eq!(
            change_owner(&mut state, BUS, GNOME_SAVER, ""),
            [
                Outcome::Running(Service::ScreenSaver, false),
                Outcome::Answered(2, UNKNOWN, UNKNOWN),
                Outcome::Running(Service::ScreenSaver, true),
            ]
        );
        assert_eq!(reply(&mut state, STRANGER, &gnome, &true), []);
        assert!(state.pending.is_empty());
    }

    #[test]
    fn stale_loss_owner_change_is_ignored() {
        let mut state = connected();
        let login_read = state.begin(1, Request::Read(Service::Login)).unwrap();
        let delay_sleep = state.begin(2, Request::DelaySleep).unwrap();
        let saver_read = state.begin(3, Request::Read(Service::ScreenSaver)).unwrap();

        assert_eq!(change_owner_from(&mut state, BUS, LOGIND, STRANGER, ""), []);
        assert_eq!(state.owners.get(LOGIND).map(String::as_str), Some(OWNER));
        assert_eq!(state.pending.len(), 3);
        assert_eq!(reply(&mut state, OWNER, &login_read, &HashMap::<&str, Value>::new()), [Outcome::Answered(1, UNKNOWN, UNKNOWN)]);
        assert!(state.pending.contains_key(&delay_sleep.primary_header().serial_num()));
        assert!(state.pending.contains_key(&saver_read.primary_header().serial_num()));
    }

    #[test]
    fn stale_replace_owner_change_is_ignored() {
        let mut state = connected();
        let display_read = state.begin(1, Request::Read(Service::Display)).unwrap();
        let nothing = HashMap::<&str, Value>::new();

        assert_eq!(change_owner_from(&mut state, BUS, MUTTER, STRANGER, ":1.9"), []);
        assert_eq!(change_owner_from(&mut state, BUS, MUTTER, STRANGER, OWNER), []);
        assert_eq!(state.owners.get(MUTTER).map(String::as_str), Some(OWNER));
        assert_eq!(state.pending.keys().copied().collect::<Vec<_>>(), [display_read.primary_header().serial_num()]);
        assert_eq!(
            signal(&mut state, OWNER, PROPERTIES, "PropertiesChanged", &(MUTTER, &nothing, vec!["PowerSaveMode"])),
            [Outcome::Changed(Service::Display)]
        );
        assert_eq!(reply(&mut state, OWNER, &display_read, &Value::I32(2)), [Outcome::Answered(1, 2, UNKNOWN)]);
    }

    #[test]
    fn stale_activation_owner_change_is_ignored() {
        let mut state = connected();
        let login_read = state.begin(1, Request::Read(Service::Login)).unwrap();

        assert_eq!(change_owner_from(&mut state, BUS, LOGIND, "", STRANGER), []);
        assert_eq!(change_owner_from(&mut state, BUS, LOGIND, "", OWNER), []);
        assert_eq!(state.owners.get(LOGIND).map(String::as_str), Some(OWNER));
        assert_eq!(state.pending.keys().copied().collect::<Vec<_>>(), [login_read.primary_header().serial_num()]);
        assert_eq!(reply(&mut state, OWNER, &login_read, &HashMap::<&str, Value>::new()), [Outcome::Answered(1, UNKNOWN, UNKNOWN)]);
    }

    #[test]
    fn duplicate_owner_change_is_ignored() {
        let mut state = connected();
        let login_read = state.begin(1, Request::Read(Service::Login)).unwrap();

        assert_eq!(change_owner_from(&mut state, BUS, LOGIND, OWNER, OWNER), []);
        assert_eq!(state.owners.get(LOGIND).map(String::as_str), Some(OWNER));
        assert_eq!(state.pending.keys().copied().collect::<Vec<_>>(), [login_read.primary_header().serial_num()]);

        let mut empty = State::default();
        assert_eq!(change_owner_from(&mut empty, BUS, LOGIND, "", ""), []);
        assert!(!empty.owners.contains_key(LOGIND));
        empty.owners.insert(LOGIND.into(), String::new());
        assert_eq!(change_owner_from(&mut empty, BUS, LOGIND, "", ""), []);
        assert_eq!(empty.owners.get(LOGIND).map(String::as_str), Some(""));
    }

    #[test]
    fn name_owner_changed_requires_dbus_path() {
        let mut state = connected();
        let login_read = state.begin(1, Request::Read(Service::Login)).unwrap();
        let other = Message::signal("/other", BUS, "NameOwnerChanged").unwrap().sender(BUS).unwrap();

        assert_eq!(state.receive(&other.build(&(LOGIND, OWNER, "")).unwrap()), []);
        let other = Message::signal("/other", BUS, "NameOwnerChanged").unwrap().sender(BUS).unwrap();
        assert_eq!(state.receive(&other.build(&(LOGIND, OWNER, STRANGER)).unwrap()), []);
        assert_eq!(signal(&mut state, BUS, BUS, "NameOwnerChanged", &(LOGIND, OWNER, "")), []);
        assert_eq!(state.owners.get(LOGIND).map(String::as_str), Some(OWNER));
        assert_eq!(state.pending.keys().copied().collect::<Vec<_>>(), [login_read.primary_header().serial_num()]);

        let mut empty = State::default();
        let other = Message::signal("/other", BUS, "NameOwnerChanged").unwrap().sender(BUS).unwrap();
        assert_eq!(empty.receive(&other.build(&(LOGIND, "", OWNER)).unwrap()), []);
        assert!(empty.owners.is_empty());

        assert_eq!(
            change_owner_from(&mut state, BUS, LOGIND, OWNER, ""),
            [Outcome::Running(Service::Login, false), Outcome::Answered(1, UNKNOWN, UNKNOWN)]
        );
    }

    #[test]
    fn screen_saver_tracks_stale_signals_per_name() {
        let mut state = connected();
        let common_call = state.begin(1, Request::Read(Service::ScreenSaver)).unwrap();
        let switched = [Outcome::Running(Service::ScreenSaver, false), Outcome::Running(Service::ScreenSaver, true)];

        assert_eq!(change_owner_from(&mut state, BUS, GNOME_SAVER, STRANGER, ""), []);
        assert_eq!(change_owner_from(&mut state, BUS, GNOME_SAVER, STRANGER, ":1.9"), []);
        assert_eq!(change_owner_from(&mut state, BUS, COMMON_SAVER, "", STRANGER), []);
        assert_eq!(state.owners.get(GNOME_SAVER), None);
        assert_eq!(state.owners.get(COMMON_SAVER).map(String::as_str), Some(OWNER));
        assert_eq!(state.pending.keys().copied().collect::<Vec<_>>(), [common_call.primary_header().serial_num()]);
        assert_eq!(signal(&mut state, OWNER, COMMON_SAVER, "ActiveChanged", &true), [Outcome::ScreenSaver(true)]);

        assert_eq!(
            change_owner_from(&mut state, BUS, GNOME_SAVER, "", STRANGER),
            [
                Outcome::Running(Service::ScreenSaver, false),
                Outcome::Answered(1, UNKNOWN, UNKNOWN),
                Outcome::Running(Service::ScreenSaver, true),
            ]
        );
        assert_eq!(change_owner_from(&mut state, BUS, COMMON_SAVER, ":1.9", ""), []);
        assert_eq!(change_owner_from(&mut state, BUS, COMMON_SAVER, ":1.9", ":1.10"), []);
        assert_eq!(change_owner_from(&mut state, BUS, GNOME_SAVER, "", ":1.10"), []);
        assert_eq!(state.owners.get(COMMON_SAVER).map(String::as_str), Some(OWNER));
        assert_eq!(state.owners.get(GNOME_SAVER).map(String::as_str), Some(STRANGER));

        assert_eq!(change_owner_from(&mut state, BUS, GNOME_SAVER, STRANGER, ""), switched);
        assert_eq!(signal(&mut state, OWNER, COMMON_SAVER, "ActiveChanged", &false), [Outcome::ScreenSaver(false)]);

        assert_eq!(change_owner_from(&mut state, BUS, GNOME_SAVER, "", STRANGER), switched);
        assert_eq!(change_owner_from(&mut state, BUS, COMMON_SAVER, OWNER, ""), []);
        assert_eq!(state.owners.get(COMMON_SAVER).map(String::as_str), Some(""));
        assert_eq!(change_owner_from(&mut state, BUS, GNOME_SAVER, STRANGER, ""), [Outcome::Running(Service::ScreenSaver, false)]);
    }

    #[test]
    fn genuine_owner_transitions_after_init_and_pending_isolation() {
        let mut state = State::default();
        assert_eq!(change_owner_from(&mut state, BUS, LOGIND, STRANGER, ""), []);
        assert!(!state.owners.contains_key(LOGIND));
        assert_eq!(change_owner_from(&mut state, BUS, LOGIND, "", OWNER), [Outcome::Running(Service::Login, true)]);
        assert_eq!(change_owner_from(&mut state, BUS, LOGIND, "", OWNER), []);
        assert_eq!(change_owner_from(&mut state, BUS, COMMON_SAVER, "", OWNER), [Outcome::Running(Service::ScreenSaver, true)]);
        assert_eq!(change_owner_from(&mut state, BUS, MUTTER, "", OWNER), [Outcome::Running(Service::Display, true)]);

        let login_call = state.begin(1, Request::Read(Service::Login)).unwrap();
        let saver_call = state.begin(2, Request::Read(Service::ScreenSaver)).unwrap();
        let display_call = state.begin(3, Request::Read(Service::Display)).unwrap();

        assert_eq!(
            change_owner_from(&mut state, BUS, LOGIND, OWNER, STRANGER),
            [Outcome::Running(Service::Login, false), Outcome::Answered(1, UNKNOWN, UNKNOWN), Outcome::Running(Service::Login, true)]
        );
        assert_eq!(reply(&mut state, OWNER, &login_call, &HashMap::<&str, Value>::new()), []);
        assert_eq!(
            change_owner_from(&mut state, BUS, MUTTER, OWNER, ""),
            [Outcome::Running(Service::Display, false), Outcome::Answered(3, UNKNOWN, UNKNOWN)]
        );
        assert_eq!(reply(&mut state, OWNER, &display_call, &Value::I32(1)), []);
        assert_eq!(reply(&mut state, OWNER, &saver_call, &true), [Outcome::Answered(2, 1, UNKNOWN)]);
        assert!(state.pending.is_empty());

        let mut initialized = State::default();
        initialized.owners.insert(LOGIND.into(), ":1.10".into());
        assert_eq!(change_owner_from(&mut initialized, BUS, LOGIND, "", ":1.10"), []);
        assert_eq!(change_owner_from(&mut initialized, BUS, LOGIND, "", ":1.5"), []);
        assert_eq!(change_owner_from(&mut initialized, BUS, LOGIND, ":1.5", ":1.10"), []);
        assert_eq!(
            change_owner_from(&mut initialized, BUS, LOGIND, ":1.10", ":1.11"),
            [Outcome::Running(Service::Login, false), Outcome::Running(Service::Login, true)]
        );
    }
}
