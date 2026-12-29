use std::{
    collections::HashMap,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use zbus::{
    MatchRule,
    blocking::{Connection, MessageIterator, connection::Builder, fdo::DBusProxy},
    message::{Message, Type},
    names::BusName,
    zvariant::{DynamicType, ObjectPath, OwnedObjectPath, OwnedValue, Value},
};

const BUS: &str = "org.freedesktop.DBus";
const SERVICE: &str = "org.freedesktop.secrets";
const ROOT: &str = "/org/freedesktop/secrets";
const MANAGER: &str = "org.freedesktop.Secret.Service";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const ITEM: &str = "org.freedesktop.Secret.Item";
const PROMPT: &str = "org.freedesktop.Secret.Prompt";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const BODY_LIMIT: usize = 4 << 20;
const TIMEOUT: Duration = Duration::from_secs(25);
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

type Values = Vec<Vec<u8>>;
type Secret<'a> = (ObjectPath<'a>, Vec<u8>, Vec<u8>, String);

static CONNECTION: Mutex<Option<Connection>> = Mutex::new(None);
static SILENT: AtomicBool = AtomicBool::new(false);

fn connection() -> zbus::Result<Connection> {
    let mut connection = CONNECTION.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(connection) = connection.as_ref() {
        return Ok(connection.clone());
    }
    let opened = Builder::session()?.method_timeout(TIMEOUT).build()?;
    *connection = Some(opened.clone());
    Ok(opened)
}

fn is_lost(error: &zbus::Error) -> bool {
    matches!(error, zbus::Error::InputOutput(_))
}

fn timed_out<T>(result: &zbus::Result<T>) -> bool {
    matches!(result, Err(zbus::Error::InputOutput(error)) if error.kind() == std::io::ErrorKind::TimedOut)
}

fn is_still_silent() -> bool {
    let probe = Builder::session().and_then(|bus| bus.method_timeout(PROBE_TIMEOUT).build());
    timed_out(&probe.and_then(|connection| send(&connection, ROOT, MANAGER, "ReadAlias", &"default")))
}

fn forget_connection() {
    CONNECTION.lock().unwrap_or_else(PoisonError::into_inner).take();
}

fn send<B: serde::Serialize + DynamicType>(connection: &Connection, path: &str, interface: &str, member: &str, body: &B) -> zbus::Result<Message> {
    let reply = connection.call_method(Some(SERVICE), path, Some(interface), member, body)?;
    if reply.body().data().len() > BODY_LIMIT { Err(zbus::Error::ExcessData) } else { Ok(reply) }
}

fn property(connection: &Connection, path: &str, interface: &str, name: &str) -> zbus::Result<OwnedValue> {
    Ok(send(connection, path, PROPERTIES, "Get", &(interface, name))?.body().deserialize()?)
}

fn text(bytes: Vec<u8>) -> zbus::Result<String> {
    String::from_utf8(bytes).map_err(|error| zbus::Error::Failure(error.to_string()))
}

fn texts(values: impl IntoIterator<Item = Vec<u8>>) -> zbus::Result<Vec<String>> {
    values.into_iter().map(text).collect()
}

fn pairs(texts: &[String]) -> HashMap<&str, &str> {
    texts.chunks_exact(2).map(|pair| (pair[0].as_str(), pair[1].as_str())).collect()
}

fn flag(on: bool) -> Vec<u8> {
    vec![on.into()]
}

fn path(value: &str) -> zbus::Result<ObjectPath<'_>> {
    Ok(ObjectPath::try_from(value)?)
}

fn step(done: &str, prompt: &OwnedObjectPath) -> Values {
    let waits = prompt.as_str() != "/";
    vec![flag(waits), if waits { prompt.as_str() } else { done }.into()]
}

fn is_available(connection: &Connection) -> zbus::Result<bool> {
    let bus = DBusProxy::new(connection)?;
    Ok(bus.name_has_owner(BusName::try_from(SERVICE)?)? || bus.list_activatable_names()?.iter().any(|name| name.as_str() == SERVICE))
}

fn completion(message: &Message, prompt: &str, owner: &str) -> Option<Option<bool>> {
    if message.message_type() != Type::Signal {
        return None;
    }
    let header = message.header();
    let sender = header.sender().map(|name| name.as_str());
    let interface = header.interface().map(|name| name.as_str());
    let path = header.path().map(|p| p.as_str());
    match header.member().map(|name| name.as_str()) {
        Some("Completed") if interface == Some(PROMPT) && sender == Some(owner) && path == Some(prompt) => {
            Some(message.body().deserialize::<(bool, Value)>().ok().map(|(dismissed, _)| !dismissed))
        }
        Some("NameOwnerChanged") if interface == Some(BUS) && sender == Some(BUS) && path == Some("/org/freedesktop/DBus") => {
            message.body().deserialize::<(String, String, String)>().ok().filter(|(name, old, _)| name == SERVICE && old == owner).map(|_| None)
        }
        _ => None,
    }
}

fn with_match_rules<R, T, E>(
    rules: &[R],
    mut add: impl FnMut(&R) -> Result<(), E>,
    mut remove: impl FnMut(&R) -> Result<(), E>,
    action: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    let mut added = 0;
    let mut result = Ok(());
    for rule in rules {
        if let Err(error) = add(rule) {
            result = Err(error);
            break;
        }
        added += 1;
    }
    let answer = result.and_then(|()| action());
    for rule in &rules[..added] {
        let _ = remove(rule);
    }
    answer
}

fn complete(connection: &Connection, prompt: &str) -> zbus::Result<bool> {
    let messages = MessageIterator::from(connection);
    let bus = DBusProxy::new(connection)?;
    let service = BusName::try_from(SERVICE)?;
    let rule_texts = [
        format!("type='signal',sender='{SERVICE}',path='{}',interface='{PROMPT}',member='Completed'", path(prompt)?),
        format!("type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{SERVICE}'"),
    ];
    let rules = [MatchRule::try_from(rule_texts[0].as_str())?, MatchRule::try_from(rule_texts[1].as_str())?];
    with_match_rules(
        &rules,
        |rule| bus.add_match_rule(rule.clone()).map_err(zbus::Error::from),
        |rule| bus.remove_match_rule(rule.clone()).map_err(zbus::Error::from),
        || {
            let owner = bus.get_name_owner(service)?;
            send(connection, prompt, PROMPT, "Prompt", &"")?;
            for message in messages {
                if let Some(answer) = completion(&message?, prompt, owner.as_str()) {
                    return answer.ok_or_else(|| zbus::Error::Failure("The prompt has no answer".into()));
                }
            }
            Err(zbus::Error::Failure("The bus is gone".into()))
        },
    )
}

fn perform(connection: &Connection, operation: u32, mut arguments: Values) -> zbus::Result<Values> {
    let secret = if matches!(operation, 7 | 8) && !arguments.is_empty() { arguments.remove(0) } else { Vec::new() };
    let texts = texts(arguments)?;
    let words: Vec<&str> = texts.iter().map(String::as_str).collect();
    match (operation, words.as_slice()) {
        (0, []) => if is_available(connection)? { Ok(Vec::new()) } else { Err(zbus::Error::Unsupported) },
        (1, []) => {
            let reply = send(connection, ROOT, MANAGER, "OpenSession", &("plain", Value::from("")))?;
            let (_, session): (OwnedValue, OwnedObjectPath) = reply.body().deserialize()?;
            Ok(vec![session.as_str().into()])
        }
        (2, []) => {
            let collection: OwnedObjectPath = send(connection, ROOT, MANAGER, "ReadAlias", &"default")?.body().deserialize()?;
            Ok(if collection.as_str() == "/" { Vec::new() } else { vec![collection.as_str().into()] })
        }
        (3, [collection]) => Ok(vec![flag(property(connection, collection, COLLECTION, "Locked")?.try_into()?)]),
        (4, _) => {
            let (open, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = send(connection, ROOT, MANAGER, "SearchItems", &pairs(&texts))?.body().deserialize()?;
            let found = open.iter().map(|item| (false, item)).chain(locked.iter().map(|item| (true, item)));
            Ok(found.flat_map(|(is_locked, item)| [flag(is_locked), item.as_str().into()]).collect())
        }
        (5, [item]) => {
            let attributes: HashMap<String, String> = property(connection, item, ITEM, "Attributes")?.try_into()?;
            Ok(attributes.into_iter().flat_map(|(name, value)| [name.into_bytes(), value.into_bytes()]).collect())
        }
        (6, [item, session]) => {
            let reply = send(connection, item, ITEM, "GetSecret", &path(session)?)?;
            let body = reply.body();
            let ((_, _, value, _),): (Secret,) = body.deserialize()?;
            Ok(vec![value])
        }
        (7, [item, session]) => {
            let secret: Secret = (path(session)?, Vec::new(), secret, "application/octet-stream".into());
            send(connection, item, ITEM, "SetSecret", &(secret,))?;
            Ok(Vec::new())
        }
        (8, [collection, session, label, ..]) => {
            let properties = HashMap::from([
                ("org.freedesktop.Secret.Item.Label", Value::from(*label)),
                ("org.freedesktop.Secret.Item.Attributes", Value::from(pairs(&texts[3..]))),
            ]);
            let secret: Secret = (path(session)?, Vec::new(), secret, "application/octet-stream".into());
            let (item, prompt): (OwnedObjectPath, OwnedObjectPath) = send(connection, collection, COLLECTION, "CreateItem", &(properties, secret, false))?.body().deserialize()?;
            Ok(step(item.as_str(), &prompt))
        }
        (9, objects) => {
            let objects = objects.iter().map(|object| path(object)).collect::<zbus::Result<Vec<_>>>()?;
            let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = send(connection, ROOT, MANAGER, "Unlock", &objects)?.body().deserialize()?;
            Ok(step("/", &prompt))
        }
        (10, [item]) => Ok(step("/", &send(connection, item, ITEM, "Delete", &())?.body().deserialize()?)),
        (11, [prompt]) => Ok(vec![flag(complete(connection, prompt)?)]),
        _ => Err(zbus::Error::Unsupported),
    }
}

pub fn call(operation: u32, arguments: Values) -> Option<Values> {
    let asks_service = operation != 0;
    if asks_service && SILENT.load(Ordering::Relaxed) && is_still_silent() {
        return None;
    }
    let result = connection().and_then(|connection| perform(&connection, operation, arguments));
    if asks_service {
        SILENT.store(timed_out(&result), Ordering::Relaxed);
    }
    if result.as_ref().err().is_some_and(is_lost) {
        forget_connection();
    }
    result.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signal(path: &str, member: &str, sender: &str, dismissed: bool) -> Message {
        Message::signal(path, PROMPT, member).unwrap().sender(sender).unwrap().build(&(dismissed, Value::from(""))).unwrap()
    }

    fn completed_signal(path: &str, interface: &str, sender: &str, dismissed: bool) -> Message {
        Message::signal(path, interface, "Completed").unwrap().sender(sender).unwrap().build(&(dismissed, Value::from(""))).unwrap()
    }

    fn owner_changed_signal(path: &str, interface: &str, sender: &str, name: &str) -> Message {
        Message::signal(path, interface, "NameOwnerChanged").unwrap().sender(sender).unwrap().build(&(name, ":1.5", "")).unwrap()
    }

    fn push_aligned(out: &mut Vec<u8>, align: usize) {
        let rem = out.len() % align;
        if rem != 0 {
            out.resize(out.len() + (align - rem), 0);
        }
    }

    fn push_header_field(fields: &mut Vec<u8>, code: u8, sig: u8, value: &str) {
        push_aligned(fields, 8);
        fields.push(code);
        fields.push(1);
        fields.push(sig);
        fields.push(0);
        if sig == b'g' {
            fields.push(u8::try_from(value.len()).unwrap());
        } else {
            fields.extend_from_slice(&u32::try_from(value.len()).unwrap().to_le_bytes());
        }
        fields.extend_from_slice(value.as_bytes());
        fields.push(0);
    }

    fn raw_signal_bytes(path: Option<&str>, interface: Option<&str>, member: &str, sender: &str, body_sig: &str, body: &[u8]) -> Vec<u8> {
        let mut fields = Vec::new();
        if let Some(path) = path {
            push_header_field(&mut fields, 1, b'o', path);
        }
        if let Some(interface) = interface {
            push_header_field(&mut fields, 2, b's', interface);
        }
        push_header_field(&mut fields, 3, b's', member);
        push_header_field(&mut fields, 7, b's', sender);
        if !body_sig.is_empty() {
            push_header_field(&mut fields, 8, b'g', body_sig);
        }
        let mut message = Vec::with_capacity(16 + fields.len() + 8 + body.len());
        message.extend_from_slice(&[b'l', 4, 0, 1]);
        message.extend_from_slice(&u32::try_from(body.len()).unwrap().to_le_bytes());
        message.extend_from_slice(&1u32.to_le_bytes());
        message.extend_from_slice(&u32::try_from(fields.len()).unwrap().to_le_bytes());
        message.extend_from_slice(&fields);
        push_aligned(&mut message, 8);
        message.extend_from_slice(body);
        message
    }

    fn raw_hello_reply(reply_serial: u32, unique_name: &str) -> Vec<u8> {
        let mut fields = Vec::new();
        fields.extend_from_slice(&[5, 1, b'u', 0]);
        fields.extend_from_slice(&reply_serial.to_le_bytes());
        push_header_field(&mut fields, 8, b'g', "s");
        let mut body = Vec::new();
        body.extend_from_slice(&u32::try_from(unique_name.len()).unwrap().to_le_bytes());
        body.extend_from_slice(unique_name.as_bytes());
        body.push(0);
        let mut message = Vec::with_capacity(16 + fields.len() + 8 + body.len());
        message.extend_from_slice(&[b'l', 2, 0, 1]);
        message.extend_from_slice(&u32::try_from(body.len()).unwrap().to_le_bytes());
        message.extend_from_slice(&1u32.to_le_bytes());
        message.extend_from_slice(&u32::try_from(fields.len()).unwrap().to_le_bytes());
        message.extend_from_slice(&fields);
        push_aligned(&mut message, 8);
        message.extend_from_slice(&body);
        message
    }

    fn parse_raw_signals(messages: Vec<Vec<u8>>) -> Vec<Message> {
        use std::io::{BufRead, BufReader, Read, Write};
        let (client, server) = std::os::unix::net::UnixStream::pair().unwrap();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let count = messages.len();
        let writer = std::thread::spawn(move || {
            let mut reader = BufReader::new(server.try_clone().unwrap());
            let mut writer = server;
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 {
                    return;
                }
                let command = line.trim_start_matches('\0');
                if command.starts_with("AUTH") {
                    writer.write_all(b"OK 00000000000000000000000000000001\r\n").unwrap();
                } else if command.starts_with("NEGOTIATE_UNIX_FD") {
                    writer.write_all(b"ERROR\r\n").unwrap();
                } else if command.starts_with("BEGIN") {
                    break;
                }
            }
            let mut prefix = [0u8; 16];
            reader.read_exact(&mut prefix).unwrap();
            let body_len = u32::from_le_bytes(prefix[4..8].try_into().unwrap()) as usize;
            let serial = u32::from_le_bytes(prefix[8..12].try_into().unwrap());
            let fields_len = u32::from_le_bytes(prefix[12..16].try_into().unwrap()) as usize;
            let pad = (8 - ((16 + fields_len) % 8)) % 8;
            let mut rest = vec![0u8; fields_len + pad + body_len];
            reader.read_exact(&mut rest).unwrap();
            writer.write_all(&raw_hello_reply(serial, ":1.42")).unwrap();
            writer.flush().unwrap();
            ready_rx.recv().unwrap();
            for message in messages {
                writer.write_all(&message).unwrap();
            }
            writer.flush().unwrap();
        });
        let connection = Builder::async_io_unix_stream(client).build().unwrap();
        let iterator = MessageIterator::from(&connection);
        ready_tx.send(()).unwrap();
        let parsed: Vec<Message> = iterator.take(count).map(Result::unwrap).collect();
        writer.join().unwrap();
        parsed
    }

    #[test]
    fn only_the_answer_to_our_prompt_from_the_service_counts() {
        assert_eq!(completion(&signal("/prompt/1", "Completed", ":1.5", false), "/prompt/1", ":1.5"), Some(Some(true)));
        assert_eq!(completion(&signal("/prompt/1", "Completed", ":1.5", true), "/prompt/1", ":1.5"), Some(Some(false)));
        assert_eq!(completion(&signal("/prompt/2", "Completed", ":1.5", false), "/prompt/1", ":1.5"), None);
        assert_eq!(completion(&signal("/prompt/1", "Completed", ":1.6", false), "/prompt/1", ":1.5"), None);
        assert_eq!(completion(&completed_signal("/prompt/1", "org.example.Prompt", ":1.5", false), "/prompt/1", ":1.5"), None);
    }

    #[test]
    fn a_service_that_leaves_ends_the_wait() {
        assert_eq!(completion(&owner_changed_signal("/org/freedesktop/DBus", BUS, BUS, SERVICE), "/prompt/1", ":1.5"), Some(None));
        assert_eq!(completion(&owner_changed_signal("/org/freedesktop/DBus", BUS, BUS, "org.example"), "/prompt/1", ":1.5"), None);
        assert_eq!(completion(&owner_changed_signal("/org/freedesktop/DBus", BUS, ":1.9", SERVICE), "/prompt/1", ":1.5"), None);
        assert_eq!(completion(&owner_changed_signal("/org/freedesktop/DBus", "org.example.Bus", BUS, SERVICE), "/prompt/1", ":1.5"), None);
        assert_eq!(completion(&owner_changed_signal("/org/example/DBus", BUS, BUS, SERVICE), "/prompt/1", ":1.5"), None);
    }

    #[test]
    fn signals_with_missing_interface_or_path_are_ignored() {
        let completed_template = completed_signal("/prompt/1", PROMPT, ":1.5", false);
        let owner_template = owner_changed_signal("/org/freedesktop/DBus", BUS, BUS, SERVICE);
        let completed_body = completed_template.body();
        let owner_body = owner_template.body();
        let messages = parse_raw_signals(vec![
            raw_signal_bytes(Some("/prompt/1"), Some(PROMPT), "Completed", ":1.5", "bv", completed_body.data()),
            raw_signal_bytes(Some("/prompt/1"), None, "Completed", ":1.5", "bv", completed_body.data()),
            raw_signal_bytes(Some("/org/freedesktop/DBus"), Some(BUS), "NameOwnerChanged", BUS, "sss", owner_body.data()),
            raw_signal_bytes(Some("/org/freedesktop/DBus"), None, "NameOwnerChanged", BUS, "sss", owner_body.data()),
            raw_signal_bytes(None, Some(BUS), "NameOwnerChanged", BUS, "sss", owner_body.data()),
        ]);
        assert_eq!(messages[1].header().interface(), None);
        assert_eq!(messages[3].header().interface(), None);
        assert_eq!(messages[4].header().path(), None);

        assert_eq!(completion(&messages[0], "/prompt/1", ":1.5"), Some(Some(true)));
        assert_eq!(completion(&messages[1], "/prompt/1", ":1.5"), None);
        assert_eq!(completion(&messages[2], "/prompt/1", ":1.5"), Some(None));
        assert_eq!(completion(&messages[3], "/prompt/1", ":1.5"), None);
        assert_eq!(completion(&messages[4], "/prompt/1", ":1.5"), None);
    }

    #[test]
    fn only_a_call_without_an_answer_counts_as_silence() {
        let failed = |kind: std::io::ErrorKind| Err::<(), _>(zbus::Error::from(std::io::Error::from(kind)));
        assert!(timed_out(&failed(std::io::ErrorKind::TimedOut)));
        assert!(!timed_out(&failed(std::io::ErrorKind::BrokenPipe)));
        assert!(!timed_out(&Err::<(), _>(zbus::Error::Unsupported)));
        assert!(!timed_out(&Ok(())));
    }

    #[test]
    fn a_step_waits_only_for_a_real_prompt() {
        let prompt = |path: &str| OwnedObjectPath::try_from(path).unwrap();
        assert_eq!(step("/item", &prompt("/")), [vec![0], b"/item".to_vec()]);
        assert_eq!(step("/item", &prompt("/prompt/1")), [vec![1], b"/prompt/1".to_vec()]);
    }

    #[test]
    fn match_rules_remove_added_rule_when_second_add_fails() {
        let rules = ["completed", "owner"];
        let log = std::cell::RefCell::new(Vec::new());
        let result: Result<(), &str> = with_match_rules(
            &rules,
            |rule| {
                log.borrow_mut().push(format!("add:{rule}"));
                if *rule == "owner" { Err("add failed") } else { Ok(()) }
            },
            |rule| {
                log.borrow_mut().push(format!("remove:{rule}"));
                Ok(())
            },
            || {
                log.borrow_mut().push("action".to_string());
                Ok(())
            },
        );
        assert_eq!(result, Err("add failed"));
        assert_eq!(log.into_inner(), vec!["add:completed", "add:owner", "remove:completed"]);
    }

    #[test]
    fn match_rules_remove_all_added_rules_when_action_fails() {
        let rules = ["completed", "owner"];
        let log = std::cell::RefCell::new(Vec::new());
        let result: Result<(), &str> = with_match_rules(
            &rules,
            |rule| {
                log.borrow_mut().push(format!("add:{rule}"));
                Ok(())
            },
            |rule| {
                log.borrow_mut().push(format!("remove:{rule}"));
                Ok(())
            },
            || {
                log.borrow_mut().push("get_name_owner".to_string());
                Err("owner failed")
            },
        );
        assert_eq!(result, Err("owner failed"));
        assert_eq!(
            log.into_inner(),
            vec!["add:completed", "add:owner", "get_name_owner", "remove:completed", "remove:owner"]
        );
    }

    #[test]
    fn match_rules_keep_removing_after_a_removal_error() {
        let rules = ["completed", "owner"];
        let log = std::cell::RefCell::new(Vec::new());
        let result = with_match_rules(
            &rules,
            |rule| {
                log.borrow_mut().push(format!("add:{rule}"));
                Ok(())
            },
            |rule| {
                log.borrow_mut().push(format!("remove:{rule}"));
                if *rule == "completed" { Err("remove failed") } else { Ok(()) }
            },
            || {
                log.borrow_mut().push("action".to_string());
                Ok(true)
            },
        );
        assert_eq!(result, Ok(true));
        assert_eq!(log.into_inner(), vec!["add:completed", "add:owner", "action", "remove:completed", "remove:owner"]);
    }

    #[test]
    fn parsed_match_rules_are_registered_before_action_and_removed_after() {
        let texts = [
            format!("type='signal',sender='{SERVICE}',path='/prompt/1',interface='{PROMPT}',member='Completed'"),
            format!("type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{SERVICE}'"),
        ];
        let rules = [MatchRule::try_from(texts[0].as_str()).unwrap(), MatchRule::try_from(texts[1].as_str()).unwrap()];
        let log = std::cell::RefCell::new(Vec::new());
        let result: zbus::Result<bool> = with_match_rules(
            &rules,
            |rule| {
                log.borrow_mut().push(format!("add:{}", rule.member().unwrap()));
                Ok(())
            },
            |rule| {
                log.borrow_mut().push(format!("remove:{}", rule.member().unwrap()));
                Ok(())
            },
            || {
                log.borrow_mut().push("get_name_owner".to_string());
                Ok(true)
            },
        );
        assert!(result.unwrap());
        assert_eq!(
            log.into_inner(),
            vec!["add:Completed", "add:NameOwnerChanged", "get_name_owner", "remove:Completed", "remove:NameOwnerChanged"]
        );
    }
}
