use super::{activation, awake, bus, parent};
use location::LoomLocation;
use safer_ffi::prelude::*;
use settings::LoomPortalAppearance;
use shortcuts::{Shortcut, Signal};
use std::{
    collections::HashMap,
    ffi::OsStr,
    io,
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
    thread,
};
use zbus::{
    blocking::{Connection, fdo::DBusProxy},
    message::{Message, Type},
    zvariant::{DynamicType, Fd, ObjectPath, OwnedObjectPath, OwnedValue, Value},
};

mod handler;
#[cfg(test)]
mod handler_tests;
mod location;
mod network;
mod proxy;
mod screencast;
mod settings;
mod shortcuts;

const BUS: &str = "org.freedesktop.DBus";
const NO_REPLY: &str = "org.freedesktop.DBus.Error.NoReply";
const SERVICE: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const OPEN: &str = "org.freedesktop.portal.OpenURI";
const INHIBIT: &str = "org.freedesktop.portal.Inhibit";
const CAMERA: &str = "org.freedesktop.portal.Camera";
const MEMORY: &str = "org.freedesktop.portal.MemoryMonitor";
const IDLE: u32 = 8;
const MANAGER: &str = "org.freedesktop.FileManager1";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";
const BODY_LIMIT: usize = 4 << 20;
const HANDLE_LIMIT: usize = 4 << 10;
const URI_LIMIT: usize = 32 << 10;
const COUNT_LIMIT: usize = 4096;

type Event = extern "C" fn(u32, u32, u32, char_p::Raw);
type Located = extern "C" fn(char_p::Raw, LoomLocation);
type Appeared = extern "C" fn(u32, bool, LoomPortalAppearance);
type Filter = (String, Vec<(u32, String)>);

#[derive(Clone)]
enum Reply {
    Handle(u32, &'static str, String),
    Awake(u32, String),
    Appearance(u32, Appeared),
}

impl Reply {
    fn request(&self) -> Option<(&'static str, &str)> {
        match self {
            Self::Handle(_, interface, token) => Some((*interface, token)),
            Self::Awake(_, token) => Some((REQUEST, token)),
            Self::Appearance(..) => None,
        }
    }

    fn timeout(self, event: Event) {
        if let Some((interface, token)) = self.request()
            && !token.is_empty()
            && let Some(sender) = portal(|p| p.connection.unique_name().cloned()).flatten()
        {
            let sender = sender.as_str().trim_start_matches(':').replace('.', "_");
            let folder = if interface == SESSION { "session" } else { "request" };
            close(&format!("{PATH}/{folder}/{sender}/{token}"), interface);
        }
        self.fail(event);
    }

    fn fail(self, event: Event) {
        match self {
            Self::Handle(id, ..) => emit(event, 1, id, 2, ""),
            Self::Awake(..) | Self::Appearance(..) => self.finish(event, None),
        }
    }

    fn finish(self, event: Event, message: Option<&Message>) {
        match self {
            Self::Handle(id, ..) => {
                let (code, handle) = handle(message);
                emit(event, 1, id, code, &handle);
            }
            Self::Awake(id, _) => {
                let (code, handle) = match handle(message) {
                    (0 | 1, handle) => awake::hold(handle),
                    refused => refused,
                };
                emit(event, 1, id, code, &handle);
            }
            Self::Appearance(id, appeared) => {
                let reply = message.filter(|message| message.message_type() == Type::MethodReturn);
                if let Some(reply) = reply {
                    super::window::follow_primary_paste(settings::primary_paste(reply));
                }
                let appearance = reply.and_then(settings::read);
                appeared(id, appearance.is_some(), appearance.unwrap_or_default());
            }
        }
    }
}

fn handle(message: Option<&Message>) -> (u32, String) {
    let Some(message) = message else { return (0, String::new()) };
    if message.message_type() == Type::Error {
        let header = message.header();
        let name = header.error_name().map(|name| name.as_str()).unwrap_or_default();
        let absent = header.sender().is_some_and(|sender| sender.as_str() == BUS) && name != NO_REPLY;
        return (if absent || proxy::MISSING.contains(&name) { 0 } else { 2 }, String::new());
    }
    let body = message.body();
    let path = (body.data().len() <= HANDLE_LIMIT).then(|| body.deserialize::<OwnedObjectPath>().ok()).flatten();
    path.map_or((2, String::new()), |path| (1, path.to_string()))
}

struct Portal {
    connection: Connection,
    event: Event,
    owner: String,
    owner_generation: u64,
    network_signals: bool,
    network_changed: Option<extern "C" fn()>,
    pending: bus::Calls<Reply>,
    options: HashMap<String, Value<'static>>,
    filters: Vec<Filter>,
}

static PORTAL: Mutex<Option<Portal>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Portal>> {
    PORTAL.lock().unwrap_or_else(PoisonError::into_inner)
}

fn portal<T>(f: impl FnOnce(&mut Portal) -> T) -> Option<T> {
    lock().as_mut().map(f)
}

fn emit(event: Event, kind: u32, id: u32, code: u32, text: &str) {
    if let Ok(text) = char_p::Box::try_from(text.to_owned()) {
        event(kind, id, code, text.as_ref().into());
    }
}

fn accepts(uri: &str) -> bool {
    uri.len() <= URI_LIMIT
        && uri.get(..7).is_some_and(|scheme| scheme.eq_ignore_ascii_case("file://"))
        && !uri.chars().any(char::is_control)
}

fn outcome(code: u32, mut results: HashMap<String, OwnedValue>) -> (u32, Vec<String>) {
    if code != 0 {
        return (code, Vec::new());
    }
    results
        .remove("uris")
        .and_then(|value| Vec::<String>::try_from(value).ok())
        .filter(|uris| !uris.is_empty() && uris.len() <= COUNT_LIMIT && uris.iter().all(|uri| accepts(uri)))
        .map_or((u32::MAX, Vec::new()), |uris| (0, uris))
}

fn is_genuine(kind: Type, sender: &str, owner: &str) -> bool {
    !sender.is_empty() && (sender == owner || kind == Type::Error && sender == BUS)
}

fn owner_changed(owner: &mut String, owner_generation: &mut u64, old: &str, new: &str) -> Option<bool> {
    if old != owner.as_str() || old == new {
        return None;
    }
    let lost = !old.is_empty();
    owner.clear();
    owner.push_str(new);
    if lost {
        *owner_generation = owner_generation.wrapping_add(1);
    }
    Some(lost)
}

fn list(event: Event, shortcuts: &[Shortcut]) {
    for shortcut in shortcuts {
        emit(event, 8, 0, 0, &shortcut.id);
        if let Some(trigger) = &shortcut.trigger {
            emit(event, 9, 0, 0, trigger);
        }
    }
}

fn network_changed() {
    if let Some(changed) = portal(|p| p.network_changed).flatten() {
        changed();
    }
}

fn receive(event: Event, located: Located, message: &Message) {
    let header = message.header();
    let sender = header.sender().map(|name| name.as_str()).unwrap_or_default();
    let path = header.path().map(|path| path.as_str()).filter(|path| path.len() <= HANDLE_LIMIT).unwrap_or_default();
    let genuine = portal(|p| is_genuine(message.message_type(), sender, &p.owner)) == Some(true);
    match message.message_type() {
        Type::MethodReturn | Type::Error if genuine => {
            match header.reply_serial().and_then(|serial| portal(|p| p.pending.take(serial)).flatten()) {
                Some(bus::Answer::OnTime(reply)) => reply.finish(event, Some(message)),
                Some(bus::Answer::Late(reply)) if message.message_type() == Type::MethodReturn => {
                    let (code, handle) = handle(Some(message));
                    if code == 1
                        && let Some((interface, _)) = reply.request()
                    {
                        close(&handle, interface);
                    }
                }
                _ => {}
            }
        }
        Type::Signal => match (header.interface().map(|name| name.as_str()), header.member().map(|name| name.as_str())) {
            (Some(REQUEST), Some("Response")) if genuine => {
                let body = message.body();
                let parsed = (body.data().len() <= BODY_LIMIT)
                    .then(|| body.deserialize::<(u32, HashMap<String, OwnedValue>)>().ok())
                    .flatten();
                if let Some((0, results)) = &parsed
                    && let Some(answer) = shortcuts::answer(results)
                {
                    list(event, answer.shortcuts.as_deref().unwrap_or_default());
                    emit(event, 10, 0, answer.shortcuts.is_some() as u32, answer.session.as_deref().unwrap_or_default());
                }
                emit(event, 5, 0, parsed.as_ref().map_or(u32::MAX, |(code, _)| *code), path);
                let (code, uris) = parsed.map_or((u32::MAX, Vec::new()), |(code, results)| outcome(code, results));
                for uri in &uris {
                    emit(event, 2, 0, 0, uri);
                }
                emit(event, 3, 0, code, path);
            }
            (Some(SESSION), Some("Closed")) if genuine => emit(event, 6, 0, 0, path),
            (Some(location::INTERFACE), Some("LocationUpdated")) if genuine && path == PATH => {
                if let Some((session, place)) = location::update(message)
                    && let Ok(session) = char_p::Box::try_from(session)
                {
                    located(session.as_ref().into(), place);
                }
            }
            (Some(shortcuts::INTERFACE), Some(member)) if genuine && path == PATH => match shortcuts::signal(member, message) {
                Some(Signal::Activated(session, id, token)) => {
                    if let Some(token) = token {
                        activation::clicked(&token);
                    }
                    emit(event, 8, 0, 0, &id);
                    emit(event, 11, 0, 1, &session);
                }
                Some(Signal::Deactivated(session, id)) => {
                    emit(event, 8, 0, 0, &id);
                    emit(event, 11, 0, 0, &session);
                }
                Some(Signal::Changed(session, shortcuts)) => {
                    list(event, &shortcuts);
                    emit(event, 12, 0, 0, &session);
                }
                None => {}
            },
            (Some(settings::INTERFACE), Some("SettingChanged")) if genuine && path == PATH => {
                if settings::changed(message) {
                    emit(event, 7, 0, 0, "");
                }
            }
            (Some(MEMORY), Some("LowMemoryWarning")) if genuine && path == PATH => {
                if let Ok(level) = message.body().deserialize::<u8>() {
                    emit(event, 13, 0, level.into(), "");
                }
            }
            (Some(network::INTERFACE), Some("changed")) if genuine && path == PATH && message.body().is_empty() => {
                network_changed();
            }
            (Some(BUS), Some("NameOwnerChanged")) if sender == BUS => {
                let Ok((name, old, new)) = message.body().deserialize::<(String, String, String)>() else {
                    return;
                };
                if name == SERVICE {
                    let Some((lost, replies)) = portal(|p| {
                        let lost = owner_changed(&mut p.owner, &mut p.owner_generation, &old, &new)?;
                        Some((lost, if lost { p.pending.reset() } else { Vec::new() }))
                    }).flatten() else {
                        return;
                    };
                    if lost {
                        awake::release_all();
                        emit(event, 4, 0, 0, "");
                        for reply in replies {
                            reply.fail(event);
                        }
                    }
                    if !new.is_empty() {
                        emit(event, 7, 0, 0, "");
                    }
                    network_changed();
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
    event: Event,
    name: &str,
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
    emit(event, 0, 0, 0, name);
    let _ = ready.send(());
    Ok(())
}

fn connect(connection: Connection, event: Event, located: Located) -> zbus::Result<()> {
    let (pending, messages) = bus::messages(&connection);
    let bus = DBusProxy::new(&connection)?;
    let rules = [
        format!("type='signal',sender='{SERVICE}',interface='{REQUEST}',member='Response'"),
        format!("type='signal',sender='{SERVICE}',interface='{SESSION}',member='Closed'"),
        format!("type='signal',sender='{SERVICE}',path='{PATH}',interface='{}',member='LocationUpdated'", location::INTERFACE),
        format!(
            "type='signal',sender='{SERVICE}',path='{PATH}',interface='{}',member='SettingChanged',arg0='{}'",
            settings::INTERFACE,
            settings::NAMESPACE
        ),
        format!(
            "type='signal',sender='{SERVICE}',path='{PATH}',interface='{}',member='SettingChanged',arg0='{}'",
            settings::INTERFACE,
            settings::GNOME
        ),
        format!("type='signal',sender='{SERVICE}',path='{PATH}',interface='{}'", shortcuts::INTERFACE),
        format!("type='signal',sender='{SERVICE}',path='{PATH}',interface='{MEMORY}',member='LowMemoryWarning'"),
        format!("type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{SERVICE}'"),
    ];
    for rule in &rules {
        bus.add_match_rule(rule.as_str().try_into()?)?;
    }
    let rule = format!("type='signal',sender='{SERVICE}',path='{PATH}',interface='{}',member='changed'", network::INTERFACE);
    let network_signals = rule.as_str().try_into().is_ok_and(|rule| bus.add_match_rule(rule).is_ok());
    let owner = bus.get_name_owner(SERVICE.try_into()?).map(|name| name.to_string()).unwrap_or_default();
    let name = connection.unique_name().map(|name| name.to_string()).unwrap_or_default();
    let entry = Portal {
        connection, event, owner, owner_generation: 0, network_signals, network_changed: None,
        pending, options: HashMap::new(), filters: Vec::new(),
    };
    let spawn = |task: Box<dyn FnOnce() + Send + 'static>| {
        thread::Builder::new().name("loom-portal".into()).spawn(task).map(|_| ())
    };
    start(&PORTAL, entry, event, &name, spawn, move || {
        messages.listen(
            || portal(|p| p.pending.next()),
            |message| receive(event, located, message),
            |reply| reply.timeout(event),
        );
        let changed = lock().take().and_then(|p| p.network_changed);
        if let Some(changed) = changed {
            changed();
        }
        awake::release_all();
        emit(event, 4, 1, 0, "");
    })?;
    Ok(())
}

#[ffi_export]
pub fn loom_portal_connect(event: extern "C" fn(u32, u32, u32, char_p::Raw), located: extern "C" fn(char_p::Raw, LoomLocation)) -> bool {
    lock().is_none() && bus::session().and_then(|connection| connect(connection, event, located)).is_ok()
}

fn open(member: &str, target: impl serde::Serialize + zbus::zvariant::Type, direct: Option<&OsStr>) -> bool {
    let token = activation::token();
    let fallback = || direct.is_some_and(|direct| handler::open(direct, token.as_deref()));
    let Some(connection) = portal(|p| p.connection.clone()) else { return fallback() };
    let options: HashMap<&str, Value> = token.iter().map(|token| ("activation_token", Value::from(token.as_str()))).collect();
    match connection.call_method(Some(SERVICE), PATH, Some(OPEN), member, &(parent::or_window(""), target, options)) {
        Ok(reply) => reply.body().deserialize::<OwnedObjectPath>().is_ok(),
        Err(error) => handler::is_missing(&error) && fallback(),
    }
}

#[ffi_export]
pub fn loom_portal_open_uri(uri: char_p::Ref<'_>) -> bool {
    open("OpenURI", uri.to_str(), handler::link(uri.to_str()))
}

#[ffi_export]
pub fn loom_portal_open_file(path: char_p::Ref<'_>, reveal: bool) -> bool {
    let Ok(file) = std::fs::File::open(path.to_str()) else { return false };
    open(if reveal { "OpenDirectory" } else { "OpenFile" }, Fd::from(&file), handler::file(Path::new(path.to_str()), reveal))
}

#[ffi_export]
pub fn loom_portal_show_items(uris: char_p::Ref<'_>) -> bool {
    let Some(connection) = portal(|p| p.connection.clone()) else { return false };
    let items: Vec<_> = uris.to_str().lines().collect();
    let token = activation::token().unwrap_or_default();
    connection
        .call_method(Some(MANAGER), "/org/freedesktop/FileManager1", Some(MANAGER), "ShowItems", &(items, token))
        .is_ok()
}

#[ffi_export]
pub fn loom_portal_text(name: char_p::Ref<'_>, text: char_p::Ref<'_>) {
    portal(|p| p.options.insert(name.to_string(), Value::from(text.to_string())));
}

#[ffi_export]
pub fn loom_portal_flag(name: char_p::Ref<'_>, on: bool) {
    portal(|p| p.options.insert(name.to_string(), Value::from(on)));
}

#[ffi_export]
pub fn loom_portal_path(name: char_p::Ref<'_>, path: char_p::Ref<'_>) {
    portal(|p| p.options.insert(name.to_string(), Value::from(path.to_bytes_with_null().to_vec())));
}

#[ffi_export]
pub fn loom_portal_filter(name: char_p::Ref<'_>) {
    portal(|p| p.filters.push((name.to_string(), Vec::new())));
}

#[ffi_export]
pub fn loom_portal_rule(kind: u32, pattern: char_p::Ref<'_>) {
    portal(|p| {
        if let Some((_, rules)) = p.filters.last_mut() {
            rules.push((kind, pattern.to_string()));
        }
    });
}

fn call(id: u32, interface: &str, member: &str, token: &str, body: &(impl serde::Serialize + DynamicType)) {
    let kind = if interface == location::INTERFACE && member == "CreateSession" { SESSION } else { REQUEST };
    request(Reply::Handle(id, kind, token.to_owned()), interface, member, body);
}

fn request(reply: Reply, interface: &str, member: &str, body: &(impl serde::Serialize + DynamicType)) {
    let failed = portal(|p| {
        let message = Message::method_call(PATH, member)
            .and_then(|call| call.destination(SERVICE))
            .and_then(|call| call.interface(interface))
            .and_then(|call| call.build(body));
        let Ok(message) = message else { return Some((p.event, reply)) };
        let timeout = if p.owner.is_empty() { bus::STARTUP } else { bus::PATIENCE };
        p.pending.send(&p.connection, &message, reply, timeout).err().map(|reply| (p.event, reply))
    });
    if let Some(Some((event, reply))) = failed {
        reply.finish(event, None);
    }
}

#[ffi_export]
pub fn loom_portal_network(id: u32, callback: extern "C" fn(u32, bool, bool, bool, u32)) {
    let Some((connection, generation)) = portal(|p| (p.connection.inner().clone(), p.owner_generation)) else {
        return callback(id, false, false, false, 0);
    };
    let executor = connection.executor().clone();
    executor.spawn(async move {
        let status = network::status(&connection, generation).await;
        let (available, metered, connectivity) = status.unwrap_or_default();
        callback(id, status.is_some(), available, metered, connectivity);
    }, "loom network status").detach();
}

#[ffi_export]
pub fn loom_portal_screencast(id: u32, callback: extern "C" fn(u32, bool, u32)) {
    let Some((connection, generation)) = portal(|p| (p.connection.inner().clone(), p.owner_generation)) else {
        return callback(id, false, 0);
    };
    let executor = connection.executor().clone();
    executor.spawn(async move {
        let types = screencast::source_types(&connection, generation).await;
        callback(id, types.is_some(), types.unwrap_or_default());
    }, "loom screencast source types").detach();
}

#[ffi_export]
pub fn loom_portal_network_observe(changed: extern "C" fn()) -> bool {
    portal(|p| {
        if p.network_signals {
            p.network_changed = Some(changed);
        }
        p.network_signals
    }).unwrap_or(false)
}

#[ffi_export]
pub fn loom_portal_proxies(id: u32, uri: char_p::Ref<'_>) {
    let Some((connection, generation, event)) = portal(|p| (p.connection.inner().clone(), p.owner_generation, p.event)) else {
        return;
    };
    let uri = uri.to_str().to_owned();
    let executor = connection.executor().clone();
    executor.spawn(async move {
        let reply = connection.call_method(Some(SERVICE), PATH, Some(proxy::INTERFACE), "Lookup", &(uri,)).await;
        let message = match reply {
            Ok(message) | Err(zbus::Error::MethodError(_, _, message)) => Some(message),
            Err(_) => None,
        };
        proxy::finish(event, id, message.as_ref().filter(|m| current(&connection, generation, m)));
    }, "loom proxy lookup").detach();
}

fn current(connection: &zbus::Connection, generation: u64, message: &Message) -> bool {
    let header = message.header();
    let sender = header.sender().map(|name| name.as_str()).unwrap_or_default();
    portal(|p| {
        p.owner_generation == generation
            && is_genuine(message.message_type(), sender, &p.owner)
            && p.connection.unique_name() == connection.unique_name()
    }) == Some(true)
}

#[ffi_export]
pub fn loom_portal_appearance(id: u32, appeared: extern "C" fn(u32, bool, LoomPortalAppearance)) {
    request(Reply::Appearance(id, appeared), settings::INTERFACE, "ReadAll", &([settings::NAMESPACE, settings::GNOME].as_slice(),));
}

#[ffi_export]
pub fn loom_portal_send(id: u32, member: char_p::Ref<'_>, parent: char_p::Ref<'_>, title: char_p::Ref<'_>) {
    let Some((mut options, filters)) = portal(|p| (std::mem::take(&mut p.options), std::mem::take(&mut p.filters))) else { return };
    if !filters.is_empty() {
        options.insert("filters".into(), Value::from(filters));
    }
    let token = options.get("handle_token").and_then(|v| v.downcast_ref::<&str>().ok()).unwrap_or_default();
    call(id, CHOOSER, member.to_str(), token, &(parent::or_window(parent.to_str()), title.to_str(), &options));
}

#[ffi_export]
pub fn loom_portal_create_session(id: u32, token: char_p::Ref<'_>, accuracy: u32) {
    let options = HashMap::from([("session_handle_token", Value::from(token.to_str())), ("accuracy", Value::from(accuracy))]);
    call(id, location::INTERFACE, "CreateSession", token.to_str(), &(options,));
}

#[ffi_export]
pub fn loom_portal_start_session(id: u32, session: char_p::Ref<'_>, token: char_p::Ref<'_>) {
    let session = ObjectPath::try_from(session.to_str()).unwrap_or_default();
    let options = HashMap::from([("handle_token", Value::from(token.to_str()))]);
    call(id, location::INTERFACE, "Start", token.to_str(), &(session, parent::or_window(""), options));
}

#[ffi_export]
pub fn loom_portal_inhibit(id: u32, token: char_p::Ref<'_>, reason: char_p::Ref<'_>) {
    let options = HashMap::from([("handle_token", Value::from(token.to_str())), ("reason", Value::from(reason.to_str()))]);
    request(Reply::Awake(id, token.to_str().to_owned()), INHIBIT, "Inhibit", &(parent::or_window(""), IDLE, options));
}

#[cfg(feature = "pipewire-camera")]
pub(super) fn camera_remote() -> Option<std::os::fd::OwnedFd> {
    let (connection, owner) = portal(|p| (p.connection.clone(), p.owner.clone()))?;
    if owner.is_empty() { return None; }
    let options = HashMap::<&str, Value<'_>>::new();
    let reply = connection.call_method(Some(owner.as_str()), PATH, Some(CAMERA), "OpenPipeWireRemote", &(options,)).ok()?;
    reply.body().deserialize::<zbus::zvariant::OwnedFd>().ok().map(Into::into)
}

#[ffi_export]
pub fn loom_portal_access_camera(id: u32, token: char_p::Ref<'_>) {
    let options = HashMap::from([("handle_token", Value::from(token.to_str()))]);
    call(id, CAMERA, "AccessCamera", token.to_str(), &(options,));
}

#[ffi_export]
pub fn loom_portal_create_shortcuts(id: u32, token: char_p::Ref<'_>, session: char_p::Ref<'_>) {
    let options = HashMap::from([("handle_token", Value::from(token.to_str())), ("session_handle_token", Value::from(session.to_str()))]);
    call(id, shortcuts::INTERFACE, "CreateSession", token.to_str(), &(options,));
}

#[ffi_export]
pub fn loom_portal_bind_shortcut(
    id: u32,
    session: char_p::Ref<'_>,
    shortcut: char_p::Ref<'_>,
    description: char_p::Ref<'_>,
    trigger: char_p::Ref<'_>,
    parent: char_p::Ref<'_>,
    token: char_p::Ref<'_>,
) {
    let session = ObjectPath::try_from(session.to_str()).unwrap_or_default();
    let mut details = HashMap::from([("description", Value::from(description.to_str()))]);
    if !trigger.to_str().is_empty() {
        details.insert("preferred_trigger", Value::from(trigger.to_str()));
    }
    let options = HashMap::from([("handle_token", Value::from(token.to_str()))]);
    call(id, shortcuts::INTERFACE, "BindShortcuts", token.to_str(), &(session, [(shortcut.to_str(), details)].as_slice(), parent::or_window(parent.to_str()), options));
}

fn close(handle: &str, interface: &str) {
    portal(|p| bus::tell(&p.connection, SERVICE, handle, interface, "Close"));
}

#[ffi_export]
pub fn loom_portal_close(handle: char_p::Ref<'_>) {
    awake::release(handle.to_str());
    close(handle.to_str(), REQUEST);
}

#[ffi_export]
pub fn loom_portal_close_session(session: char_p::Ref<'_>) {
    close(session.to_str(), SESSION);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn results(uris: &[&str]) -> HashMap<String, OwnedValue> {
        let uris: Vec<String> = uris.iter().map(|uri| uri.to_string()).collect();
        HashMap::from([("uris".into(), OwnedValue::try_from(Value::from(uris)).unwrap())])
    }

    #[test]
    fn chosen_files_keep_their_order() {
        assert_eq!(outcome(0, results(&["file:///b", "FILE:///a%20b"])), (0, vec!["file:///b".into(), "FILE:///a%20b".into()]));
    }

    #[test]
    fn dismissal_ignores_the_results() {
        assert_eq!(outcome(1, results(&["file:///a"])), (1, Vec::new()));
        assert_eq!(outcome(2, HashMap::new()), (2, Vec::new()));
    }

    #[test]
    fn invalid_results_fail() {
        let rejected = (u32::MAX, Vec::new());
        assert_eq!(outcome(0, HashMap::new()), rejected);
        assert_eq!(outcome(0, results(&[])), rejected);
        assert_eq!(outcome(0, results(&["file:///a", "https://example.com"])), rejected);
        assert_eq!(outcome(0, results(&["file:///a\n"])), rejected);
        assert_eq!(outcome(0, results(&["é"])), rejected);
        assert_eq!(outcome(0, results(&[&format!("file:///{}", "a".repeat(URI_LIMIT))])), rejected);
        assert_eq!(outcome(0, results(&vec!["file:///a"; COUNT_LIMIT + 1])), rejected);
        let text = HashMap::from([("uris".into(), OwnedValue::try_from(Value::from("file:///a")).unwrap())]);
        assert_eq!(outcome(0, text), rejected);
    }

    #[test]
    fn only_the_service_and_bus_errors_are_genuine() {
        for kind in [Type::MethodReturn, Type::Error, Type::Signal] {
            assert!(is_genuine(kind, ":1.7", ":1.7"));
            assert!(!is_genuine(kind, ":1.8", ":1.7"));
            assert!(!is_genuine(kind, "", ""));
            assert_eq!(is_genuine(kind, BUS, ":1.7"), kind == Type::Error);
        }
    }

    #[test]
    fn a_silent_portal_fails_only_the_unanswered_request() {
        use std::sync::{OnceLock, mpsc};

        static REPLIES: OnceLock<mpsc::Sender<(u32, u32)>> = OnceLock::new();
        extern "C" fn answered(kind: u32, id: u32, code: u32, _: char_p::Raw) {
            if kind == 1 {
                let _ = REPLIES.get().unwrap().send((id, code));
            }
        }
        extern "C" fn located(_: char_p::Raw, _: LoomLocation) {}

        let (_daemon, address) = bus::testing::daemon();
        let service = bus::testing::client(&address);
        service.request_name(SERVICE).unwrap();
        let messages = zbus::blocking::MessageIterator::from(&service);
        let (incoming, calls) = mpsc::channel();
        thread::spawn(move || {
            for message in messages.map_while(Result::ok) {
                if message.message_type() == Type::MethodCall && incoming.send(message).is_err() {
                    break;
                }
            }
        });
        let (send, replies) = mpsc::channel();
        REPLIES.set(send).unwrap();
        connect(bus::testing::client(&address), answered, located).unwrap();
        let next = || replies.recv_timeout(bus::PATIENCE * 2);
        let request = || calls.recv_timeout(bus::PATIENCE).unwrap();
        let accept = |message: &Message, path: &str| service.reply(&message.header(), &ObjectPath::try_from(path).unwrap()).unwrap();

        loom_portal_text(char_p::new("handle_token").as_ref(), char_p::new("file").as_ref());
        loom_portal_send(1, char_p::new("OpenFile").as_ref(), char_p::new("").as_ref(), char_p::new("Attach").as_ref());
        let file = request();
        loom_portal_access_camera(2, char_p::new("camera").as_ref());
        accept(&request(), "/camera");
        assert_eq!(next(), Ok((2, 1)));
        assert_eq!(next(), Ok((1, 2)));
        let close = request();
        assert_eq!(close.header().member().unwrap().as_str(), "Close");
        assert!(close.header().path().unwrap().as_str().ends_with("/file"));
        accept(&file, "/request");
        let late = request();
        assert_eq!(late.header().member().unwrap().as_str(), "Close");
        assert_eq!(late.header().path().unwrap().as_str(), "/request");
        loom_portal_access_camera(3, char_p::new("again").as_ref());
        accept(&request(), "/again");
        assert_eq!(next(), Ok((3, 1)));
    }

    #[test]
    fn a_refusal_differs_from_a_missing_service() {
        let call = Message::method_call(PATH, "OpenFile").unwrap().build(&()).unwrap();
        let error = |sender: &str, name: &str| {
            let error = Message::error(&call.header(), name).unwrap().sender(sender).unwrap().build(&("no",)).unwrap();
            handle(Some(&error)).0
        };
        for name in ["ServiceUnknown", "Spawn.ChildExited", "TimedOut", "AccessDenied"] {
            assert_eq!(error(BUS, &format!("org.freedesktop.DBus.Error.{name}")), 0, "{name}");
        }
        for name in ["UnknownObject", "UnknownInterface", "UnknownMethod"] {
            assert_eq!(error(":1.7", &format!("org.freedesktop.DBus.Error.{name}")), 0, "{name}");
        }
        assert_eq!(error(BUS, NO_REPLY), 2);
        for name in ["org.freedesktop.portal.Error.NotAllowed", "org.freedesktop.portal.Error.InvalidArgument", "org.freedesktop.DBus.Error.AccessDenied"] {
            assert_eq!(error(":1.7", name), 2, "{name}");
        }
        assert_eq!(handle(None).0, 0);
        let answer = || Message::method_return(&call.header()).unwrap();
        let path = ObjectPath::try_from("/request/1").unwrap();
        assert_eq!(handle(Some(&answer().build(&(path,)).unwrap())), (1, "/request/1".into()));
        assert_eq!(handle(Some(&answer().build(&(7u32,)).unwrap())).0, 2);
    }

    static EVENTS: Mutex<Vec<(u32, u32, u32)>> = Mutex::new(Vec::new());

    extern "C" fn event(kind: u32, id: u32, code: u32, _: char_p::Raw) {
        EVENTS.lock().unwrap().push((kind, id, code));
    }

    #[test]
    fn proxy_events_end_once_even_for_an_error_with_a_list() {
        let call = Message::method_call(PATH, "Lookup").unwrap().build(&()).unwrap();
        let answer = || Message::method_return(&call.header()).unwrap();
        let error = || Message::error(&call.header(), "org.freedesktop.DBus.Error.UnknownMethod").unwrap();
        let proxies = (["socks5://10.0.0.1:1080", "direct://"].as_slice(),);
        let events = |message: Option<&Message>| {
            proxy::finish(event, 8, message);
            std::mem::take(&mut *EVENTS.lock().unwrap())
        };
        assert_eq!(events(Some(&answer().build(&proxies).unwrap())), [(14, 8, 0), (14, 8, 0), (15, 8, 0)]);
        assert_eq!(events(Some(&error().build(&proxies).unwrap())), [(15, 8, 1)]);
        assert_eq!(events(None), [(15, 8, u32::MAX)]);
    }

    #[test]
    fn filters_have_the_portal_signature() {
        let filters: Vec<Filter> = vec![("*.txt".into(), vec![(0, "*.txt".into())])];
        assert_eq!(Value::from(filters).value_signature().to_string(), "a(sa(us))");
    }

    #[test]
    fn start_leaves_slot_empty_and_emits_nothing_when_spawn_fails() {
        static FAILED_EVENTS: Mutex<Vec<(u32, u32, u32)>> = Mutex::new(Vec::new());
        extern "C" fn record(kind: u32, id: u32, code: u32, _: char_p::Raw) {
            FAILED_EVENTS.lock().unwrap().push((kind, id, code));
        }

        let slot = Mutex::new(None);
        let result = start(
            &slot,
            (),
            record,
            ":1.42",
            |_| Err(io::Error::new(io::ErrorKind::WouldBlock, "spawn failed")),
            || record(4, 1, 0, char_p::new("").as_ref().into()),
        );
        assert!(result.is_err());
        assert!(slot.lock().unwrap().is_none());
        assert!(FAILED_EVENTS.lock().unwrap().is_empty());
    }

    #[test]
    fn start_emits_connected_before_reader_emits_any_event() {
        use std::{sync::mpsc, time::Duration};

        static ORDER_EVENTS: Mutex<Vec<(u32, u32, u32)>> = Mutex::new(Vec::new());
        extern "C" fn record(kind: u32, id: u32, code: u32, _: char_p::Raw) {
            if kind == 0 {
                thread::sleep(Duration::from_millis(20));
            }
            ORDER_EVENTS.lock().unwrap().push((kind, id, code));
        }

        let slot = Mutex::new(None);
        let (done_tx, done_rx) = mpsc::channel();
        let result = start(
            &slot,
            (),
            record,
            ":1.42",
            |task| {
                thread::spawn(task);
                Ok(())
            },
            move || {
                emit(record, 4, 1, 0, "");
                done_tx.send(()).unwrap();
            },
        );
        assert!(result.is_ok());
        assert!(slot.lock().unwrap().is_some());
        done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(*ORDER_EVENTS.lock().unwrap(), vec![(0, 0, 0), (4, 1, 0)]);
    }

    #[test]
    fn stale_loss_owner_change_is_ignored() {
        let mut owner = ":1.9".to_owned();
        let mut generation = 3;
        assert_eq!(owner_changed(&mut owner, &mut generation, ":1.5", ""), None);
        assert_eq!((owner.as_str(), generation), (":1.9", 3));
    }

    #[test]
    fn stale_replace_owner_change_is_ignored() {
        let mut owner = ":1.9".to_owned();
        let mut generation = 3;
        assert_eq!(owner_changed(&mut owner, &mut generation, ":1.5", ":1.7"), None);
        assert_eq!((owner.as_str(), generation), (":1.9", 3));
        assert_eq!(owner_changed(&mut owner, &mut generation, ":1.5", ":1.9"), None);
        assert_eq!((owner.as_str(), generation), (":1.9", 3));
    }

    #[test]
    fn stale_activation_owner_change_is_ignored() {
        let mut owner = ":1.9".to_owned();
        let mut generation = 3;
        assert_eq!(owner_changed(&mut owner, &mut generation, "", ":1.5"), None);
        assert_eq!((owner.as_str(), generation), (":1.9", 3));
        assert_eq!(owner_changed(&mut owner, &mut generation, "", ":1.9"), None);
        assert_eq!((owner.as_str(), generation), (":1.9", 3));
    }

    #[test]
    fn duplicate_owner_change_is_ignored() {
        let mut owner = ":1.9".to_owned();
        let mut generation = 3;
        assert_eq!(owner_changed(&mut owner, &mut generation, ":1.9", ":1.9"), None);
        assert_eq!((owner.as_str(), generation), (":1.9", 3));
        let mut empty = String::new();
        let mut empty_generation = 0;
        assert_eq!(owner_changed(&mut empty, &mut empty_generation, "", ""), None);
        assert_eq!((empty.as_str(), empty_generation), ("", 0));
    }

    #[test]
    fn genuine_activation_updates_owner_without_loss() {
        let mut owner = String::new();
        let mut generation = 3;
        assert_eq!(owner_changed(&mut owner, &mut generation, "", ":1.9"), Some(false));
        assert_eq!((owner.as_str(), generation), (":1.9", 3));
    }

    #[test]
    fn genuine_replace_updates_owner_and_bumps_generation() {
        let mut owner = ":1.9".to_owned();
        let mut generation = 3;
        assert_eq!(owner_changed(&mut owner, &mut generation, ":1.9", ":1.12"), Some(true));
        assert_eq!((owner.as_str(), generation), (":1.12", 4));
    }

    #[test]
    fn genuine_loss_clears_owner_and_bumps_generation() {
        let mut owner = ":1.9".to_owned();
        let mut generation = 3;
        assert_eq!(owner_changed(&mut owner, &mut generation, ":1.9", ""), Some(true));
        assert_eq!((owner.as_str(), generation), ("", 4));
    }
}
