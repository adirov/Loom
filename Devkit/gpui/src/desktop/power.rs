use futures::{
    StreamExt,
    future::{AbortHandle, Abortable},
};
use safer_ffi::prelude::*;
use std::{
    collections::HashMap,
    num::NonZeroU32,
    sync::{Mutex, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};
use zbus::{Connection, Message, MessageStream, connection::Builder, fdo::DBusProxy, message::Type, zvariant::Value};

const BUS: &str = "org.freedesktop.DBus";
const SERVICE: &str = "org.freedesktop.UPower";
const PATH: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const DEVICE: &str = "org.freedesktop.UPower.Device";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const BODY_LIMIT: usize = 64 << 10;

type Changed = extern "C" fn(u64, bool, bool, f64);

const FIRST_RETRY: Duration = Duration::from_millis(250);
const MAX_RETRY: Duration = Duration::from_secs(30);

static WATCH: Mutex<Option<(AbortHandle, mpsc::Sender<()>)>> = Mutex::new(None);

fn reading(message: &Message) -> Option<(bool, f64)> {
    let body = message.body();
    if body.data().len() > BODY_LIMIT {
        return None;
    }
    let properties: HashMap<&str, Value> = body.deserialize().ok()?;
    match (properties.get("IsPresent"), properties.get("Percentage")) {
        (Some(Value::Bool(false)), _) => Some((false, 0.)),
        (Some(Value::Bool(true)), Some(Value::F64(level))) if level.is_finite() => Some((true, *level)),
        _ => None,
    }
}

fn device_changed(message: &Message) -> bool {
    let header = message.header();
    let body = message.body();
    header.path().is_some_and(|path| path.as_str() == PATH)
        && header.interface().is_some_and(|name| name.as_str() == PROPERTIES)
        && header.member().is_some_and(|name| name.as_str() == "PropertiesChanged")
        && body.data().len() <= BODY_LIMIT
        && body.deserialize::<(&str, HashMap<&str, Value>, Vec<&str>)>().is_ok_and(|(interface, changed, invalidated)| {
            interface == DEVICE && ["IsPresent", "Percentage"].iter().any(|key| changed.contains_key(key) || invalidated.contains(key))
        })
}

fn new_owner(message: &Message) -> Option<String> {
    let header = message.header();
    let body = message.body();
    if header.sender()?.as_str() != BUS
        || header.path()?.as_str() != "/org/freedesktop/DBus"
        || header.interface()?.as_str() != BUS
        || header.member()?.as_str() != "NameOwnerChanged"
        || body.data().len() > BODY_LIMIT
    {
        return None;
    }
    let (name, _, owner): (&str, &str, &str) = body.deserialize().ok()?;
    (name == SERVICE).then(|| owner.to_owned())
}

async fn request(connection: &Connection) -> zbus::Result<NonZeroU32> {
    let call = Message::method_call(PATH, "GetAll")?.destination(SERVICE)?.interface(PROPERTIES)?.build(&DEVICE)?;
    connection.send(&call).await?;
    Ok(call.primary_header().serial_num())
}

async fn observe(id: u64, changed: Changed) -> zbus::Result<()> {
    let connection = Builder::system()?.method_timeout(Duration::from_secs(3)).build().await?;
    let bus = DBusProxy::new(&connection).await?;
    let mut messages = MessageStream::from(&connection);
    let rule = format!("type='signal',sender='{SERVICE}',path='{PATH}',interface='{PROPERTIES}',member='PropertiesChanged',arg0='{DEVICE}'");
    bus.add_match_rule(rule.as_str().try_into()?).await?;
    let rule = format!("type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{SERVICE}'");
    bus.add_match_rule(rule.as_str().try_into()?).await?;
    let mut owner = match bus.get_name_owner(SERVICE.try_into()?).await {
        Ok(name) => name.to_string(),
        Err(zbus::fdo::Error::NameHasNoOwner(_)) => String::new(),
        Err(error) => return Err(error.into()),
    };
    let mut pending = if owner.is_empty() { None } else { Some(request(&connection).await?) };
    while let Some(message) = messages.next().await {
        let message = message?;
        let header = message.header();
        if message.message_type() == Type::Signal
            && let Some(name) = new_owner(&message)
        {
            changed(id, false, false, 0.);
            owner = name;
            pending = if owner.is_empty() { None } else { Some(request(&connection).await?) };
            continue;
        }
        if owner.is_empty() || !header.sender().is_some_and(|name| name.as_str() == owner) {
            continue;
        }
        match message.message_type() {
            Type::Signal if device_changed(&message) => {
                changed(id, false, false, 0.);
                pending = Some(request(&connection).await?);
            }
            Type::MethodReturn if pending.is_some() && pending == header.reply_serial() => {
                pending = None;
                if let Some((present, level)) = reading(&message) {
                    changed(id, true, present, level);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

#[ffi_export]
pub fn loom_power_observe(id: u64, changed: extern "C" fn(u64, bool, bool, f64)) {
    let (handle, registration) = AbortHandle::new_pair();
    let (stop, stopped) = mpsc::channel();
    if let Some((previous, _)) = WATCH.lock().unwrap_or_else(PoisonError::into_inner).replace((handle, stop)) {
        previous.abort();
    }
    _ = thread::Builder::new().name("loom-power".into()).spawn(move || {
        let attempts = futures::stream::repeat(()).then(|()| observe(id, changed));
        let mut attempts = std::pin::pin!(Abortable::new(attempts, registration));
        let mut delay = FIRST_RETRY;
        loop {
            let start = Instant::now();
            if zbus::block_on(attempts.next()).is_none() {
                break;
            }
            changed(id, false, false, 0.);
            if start.elapsed() >= MAX_RETRY {
                delay = FIRST_RETRY;
            }
            if stopped.recv_timeout(delay) != Err(mpsc::RecvTimeoutError::Timeout) {
                break;
            }
            delay = (delay * 2).min(MAX_RETRY);
        }
    });
}

#[ffi_export]
pub fn loom_power_stop() {
    if let Some((handle, _)) = WATCH.lock().unwrap_or_else(PoisonError::into_inner).take() {
        handle.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display<const N: usize>(properties: [(&str, Value<'_>); N]) -> Option<(bool, f64)> {
        let call = Message::method_call(PATH, "GetAll").unwrap().build(&DEVICE).unwrap();
        let reply = Message::method_return(&call.header()).unwrap().build(&HashMap::from(properties)).unwrap();
        reading(&reply)
    }

    #[test]
    fn a_missing_battery_differs_from_a_bad_reading() {
        let level = |value| display([("IsPresent", Value::Bool(true)), ("Percentage", value)]);
        assert_eq!(level(Value::F64(41.25)), Some((true, 41.25)));
        assert_eq!(display([("IsPresent", Value::Bool(false))]), Some((false, 0.)));
        assert_eq!(display([("Percentage", Value::F64(33.))]), None);
        assert_eq!(display([("IsPresent", Value::Bool(true))]), None);
        assert_eq!(level(Value::from("14")), None);
        assert_eq!(level(Value::F64(f64::NAN)), None);
        assert_eq!(level(Value::F64(f64::INFINITY)), None);
        assert_eq!(display([("IsPresent", Value::Bool(false)), ("other", Value::from("a".repeat(BODY_LIMIT)))]), None);
    }

    #[test]
    fn only_changes_to_the_display_battery_trigger_a_read() {
        let changed = |path: &str, interface: &str, key: &str| {
            let signal = Message::signal(path, PROPERTIES, "PropertiesChanged").unwrap();
            let body = (interface, HashMap::<&str, Value>::new(), vec![key]);
            device_changed(&signal.build(&body).unwrap())
        };
        assert!(changed(PATH, DEVICE, "Percentage"));
        assert!(changed(PATH, DEVICE, "IsPresent"));
        assert!(!changed(PATH, DEVICE, "UpdateTime"));
        assert!(!changed(PATH, SERVICE, "Percentage"));
        assert!(!changed("/other", DEVICE, "Percentage"));
    }

    #[test]
    fn only_the_bus_can_announce_a_new_owner() {
        let owner = |sender: &str, name: &str| {
            let signal = Message::signal("/org/freedesktop/DBus", BUS, "NameOwnerChanged").unwrap().sender(sender).unwrap();
            new_owner(&signal.build(&(name, ":1.1", ":1.2")).unwrap())
        };
        assert_eq!(owner(BUS, SERVICE).as_deref(), Some(":1.2"));
        assert_eq!(owner(":1.3", SERVICE), None);
        assert_eq!(owner(BUS, "other.service"), None);
    }
}
