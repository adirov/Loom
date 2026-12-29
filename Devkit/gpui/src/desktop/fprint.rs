use safer_ffi::prelude::*;
use std::{
    collections::HashMap,
    iter,
    num::NonZeroU32,
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};
use zbus::{
    blocking::{Connection, MessageIterator, connection::Builder, fdo::DBusProxy},
    message::{Message, Type},
    zvariant::OwnedObjectPath,
};

const BUS: &str = "org.freedesktop.DBus";
const SERVICE: &str = "net.reactivated.Fprint";
const MANAGER: &str = "net.reactivated.Fprint.Manager";
const MANAGER_PATH: &str = "/net/reactivated/Fprint/Manager";
const DEVICE: &str = "net.reactivated.Fprint.Device";
const BODY_LIMIT: usize = 64 << 10;
const TEXT_LIMIT: usize = 1 << 10;
const COUNT_LIMIT: usize = 64;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const CALL_TIMEOUT: Duration = Duration::from_secs(10);

type Event = extern "C" fn(u32, u32, u32, char_p::Raw);

struct Call {
    id: u32,
    member: String,
    device: String,
}

#[derive(Clone, Copy)]
struct Step {
    id: u32,
    checking: bool,
}

#[derive(Default)]
struct State {
    owner: Option<String>,
    pending: HashMap<NonZeroU32, Call>,
    expired_claims: HashMap<NonZeroU32, String>,
    last_steps: HashMap<String, Step>,
}

#[derive(Debug, PartialEq)]
enum Outcome {
    Text(u32, String),
    Answered(u32, bool),
    Status(u32, bool, String),
    Lost,
    Abandoned(String),
}

struct Fprint {
    connection: Connection,
    state: State,
    deadlines: mpsc::Sender<(Instant, NonZeroU32)>,
}

static FPRINT: Mutex<Option<Fprint>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Fprint>> {
    FPRINT.lock().unwrap_or_else(PoisonError::into_inner)
}

fn fprint<T>(f: impl FnOnce(&mut Fprint) -> T) -> Option<T> {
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

fn request(member: &str, device: &str, owner: Option<&str>) -> Option<Message> {
    let (destination, path, interface) = match member {
        "GetDefaultDevice" => (SERVICE, MANAGER_PATH, MANAGER),
        _ => (owner?, device, DEVICE),
    };
    let call = Message::method_call(path, member).ok()?.destination(destination).ok()?.interface(interface).ok()?;
    match member {
        "GetDefaultDevice" | "VerifyStop" | "Release" => call.build(&()).ok(),
        "ListEnrolledFingers" | "Claim" => call.build(&"").ok(),
        "VerifyStart" => call.build(&"any").ok(),
        _ => None,
    }
}

fn texts(member: &str, reply: &Message) -> Option<Vec<String>> {
    let body = reply.body();
    let texts: Vec<String> = match member {
        "GetDefaultDevice" | "ListEnrolledFingers" if body.data().len() > BODY_LIMIT => return None,
        "GetDefaultDevice" => vec![body.deserialize::<OwnedObjectPath>().ok()?.to_string()],
        "ListEnrolledFingers" => body.deserialize().ok()?,
        _ => Vec::new(),
    };
    (texts.len() <= COUNT_LIMIT && texts.iter().all(|text| accepts(text))).then_some(texts)
}

fn status(signal: &Message) -> Option<(String, bool)> {
    let body = signal.body();
    if body.data().len() > BODY_LIMIT {
        return None;
    }
    body.deserialize().ok().filter(|(result, _): &(String, bool)| accepts(result))
}

impl State {
    fn begin(&mut self, id: u32, member: &str, device: &str) -> Option<Message> {
        let message = request(member, device, self.owner.as_deref())?;
        if member != "ListEnrolledFingers" {
            self.last_steps.insert(device.into(), Step { id, checking: false });
        }
        self.pending.insert(message.primary_header().serial_num(), Call { id, member: member.into(), device: device.into() });
        Some(message)
    }

    fn rollback(&mut self, serial: NonZeroU32, previous: Option<Step>) {
        let Some(call) = self.pending.remove(&serial) else { return };
        if call.member != "ListEnrolledFingers"
            && self.last_steps.get(&call.device).is_some_and(|step| step.id == call.id)
        {
            match previous {
                Some(step) => {
                    self.last_steps.insert(call.device, step);
                }
                None => {
                    self.last_steps.remove(&call.device);
                }
            }
        }
    }

    fn receive(&mut self, message: &Message) -> Vec<Outcome> {
        let header = message.header();
        let sender = header.sender().map(|name| name.as_str());
        let from_bus = sender == Some(BUS);
        let from_owner = sender.is_some() && sender == self.owner.as_deref();
        match message.message_type() {
            Type::MethodReturn if from_owner => header.reply_serial().map(|serial| self.accepted(serial, message)).unwrap_or_default(),
            Type::Error if from_owner || from_bus => header.reply_serial().map(|serial| self.refused(serial)).unwrap_or_default(),
            Type::Signal => match (header.interface().map(|name| name.as_str()), header.member().map(|name| name.as_str())) {
                (Some(DEVICE), Some("VerifyStatus")) if from_owner => {
                    header.path().and_then(|path| self.checked(path.as_str(), message)).unwrap_or_default()
                }
                (Some(BUS), Some("NameOwnerChanged")) if from_bus => self.owner_changed(message),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    fn accepted(&mut self, serial: NonZeroU32, reply: &Message) -> Vec<Outcome> {
        let Some(call) = self.pending.remove(&serial) else {
            return self.expired_claims.remove(&serial).map(Outcome::Abandoned).into_iter().collect();
        };
        let texts = texts(&call.member, reply);
        if call.member == "VerifyStart"
            && let Some(step) = self.last_steps.get_mut(&call.device)
        {
            step.checking = step.id == call.id;
        }
        let answered = Outcome::Answered(call.id, texts.is_some());
        texts.into_iter().flatten().map(|text| Outcome::Text(call.id, text)).chain([answered]).collect()
    }

    fn refused(&mut self, serial: NonZeroU32) -> Vec<Outcome> {
        self.expired_claims.remove(&serial);
        self.pending.remove(&serial).map(|call| Outcome::Answered(call.id, false)).into_iter().collect()
    }

    fn expired(&mut self, serial: NonZeroU32) -> Vec<Outcome> {
        let Some(call) = self.pending.remove(&serial) else { return Vec::new() };
        if call.member == "Claim" {
            self.expired_claims.insert(serial, call.device);
        }
        vec![Outcome::Answered(call.id, false)]
    }

    fn checked(&mut self, device: &str, signal: &Message) -> Option<Vec<Outcome>> {
        let step = self.last_steps.get_mut(device).filter(|step| step.checking)?;
        let (result, done) = status(signal)?;
        let disconnected = result == "verify-disconnected";
        step.checking = !done && !disconnected;
        let abandoned = disconnected.then(|| Outcome::Abandoned(device.into()));
        Some(abandoned.into_iter().chain([Outcome::Status(step.id, done, result)]).collect())
    }

    fn owner_changed(&mut self, signal: &Message) -> Vec<Outcome> {
        match signal.body().deserialize::<(String, String, String)>() {
            Ok((name, old, new)) if name == SERVICE => {
                self.owner = Some(new).filter(|owner| !owner.is_empty());
                if old.is_empty() { Vec::new() } else { self.lost() }
            }
            _ => Vec::new(),
        }
    }

    fn lost(&mut self) -> Vec<Outcome> {
        self.last_steps.clear();
        self.expired_claims.clear();
        iter::once(Outcome::Lost).chain(self.pending.drain().map(|(_, call)| Outcome::Answered(call.id, false))).collect()
    }
}

fn deliver(event: Event, outcomes: Vec<Outcome>) {
    for outcome in outcomes {
        match outcome {
            Outcome::Text(id, text) => emit(event, 1, id, 0, &text),
            Outcome::Answered(id, accepted) => emit(event, 2, id, accepted as u32, ""),
            Outcome::Status(id, done, result) => emit(event, 3, id, done as u32, &result),
            Outcome::Lost => emit(event, 4, 0, 0, ""),
            Outcome::Abandoned(device) => {
                fprint(|f| request("Release", &device, f.state.owner.as_deref()).map(|message| f.connection.send(&message)));
            }
        }
    }
}

fn connect(connection: Connection, event: Event) -> zbus::Result<()> {
    let messages = MessageIterator::from(&connection);
    let bus = DBusProxy::new(&connection)?;
    let rules = [
        format!("type='signal',sender='{SERVICE}',interface='{DEVICE}',member='VerifyStatus'"),
        format!("type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{SERVICE}'"),
    ];
    for rule in &rules {
        bus.add_match_rule(rule.as_str().try_into()?)?;
    }
    let owner = bus.get_name_owner(SERVICE.try_into()?).ok().map(|name| name.to_string());
    let (deadlines, calls) = mpsc::channel::<(Instant, NonZeroU32)>();
    *lock() = Some(Fprint { connection, state: State { owner, ..State::default() }, deadlines });
    thread::Builder::new().name("loom-fprint-timeouts".into()).spawn(move || {
        for (deadline, serial) in calls {
            thread::sleep(deadline.saturating_duration_since(Instant::now()));
            let outcomes = fprint(|f| f.state.expired(serial)).unwrap_or_default();
            deliver(event, outcomes);
        }
    })?;
    thread::Builder::new().name("loom-fprint".into()).spawn(move || {
        for message in messages {
            let Ok(message) = message else { break };
            let outcomes = fprint(|f| f.state.receive(&message)).unwrap_or_default();
            deliver(event, outcomes);
        }
        let ended = lock().take();
        deliver(event, ended.map(|mut f| f.state.lost()).unwrap_or_default());
    })?;
    Ok(())
}

#[ffi_export]
pub fn loom_fprint_connect(event: extern "C" fn(u32, u32, u32, char_p::Raw)) -> bool {
    lock().is_none()
        && Builder::system()
            .and_then(|builder| builder.method_timeout(CONNECT_TIMEOUT).build())
            .and_then(|connection| connect(connection, event))
            .is_ok()
}

#[ffi_export]
pub fn loom_fprint_call(id: u32, member: char_p::Ref<'_>, device: char_p::Ref<'_>) -> bool {
    fprint(|f| {
        let (member, device) = (member.to_str(), device.to_str());
        let previous = f.state.last_steps.get(device).copied();
        let Some(message) = f.state.begin(id, member, device) else { return false };
        let serial = message.primary_header().serial_num();
        if f.connection.send(&message).is_err() {
            f.state.rollback(serial, previous);
            return false;
        }
        f.deadlines.send((Instant::now() + CALL_TIMEOUT, serial)).is_ok()
    }) == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::DynamicType;

    const OWNER: &str = ":1.7";
    const STRANGER: &str = ":1.8";
    const READER: &str = "/net/reactivated/Fprint/Device/0";

    fn connected() -> State {
        State { owner: Some(OWNER.into()), ..State::default() }
    }

    fn reply<B: serde::Serialize + DynamicType>(state: &mut State, sender: &str, call: &Message, body: &B) -> Vec<Outcome> {
        let reply = Message::method_return(&call.header()).unwrap().sender(sender).unwrap();
        state.receive(&reply.build(body).unwrap())
    }

    fn refuse(state: &mut State, sender: &str, call: &Message) -> Vec<Outcome> {
        let error = Message::error(&call.header(), "net.reactivated.Fprint.Error.Internal").unwrap().sender(sender).unwrap();
        state.receive(&error.build(&"").unwrap())
    }

    fn signal<B: serde::Serialize + DynamicType>(state: &mut State, sender: &str, path: &str, member: &str, body: &B) -> Vec<Outcome> {
        let interface = if member == "NameOwnerChanged" { BUS } else { DEVICE };
        let signal = Message::signal(path, interface, member).unwrap().sender(sender).unwrap();
        state.receive(&signal.build(body).unwrap())
    }

    fn matched(state: &mut State) -> Vec<Outcome> {
        signal(state, OWNER, READER, "VerifyStatus", &("verify-match", true))
    }

    fn change_owner(state: &mut State, sender: &str, name: &str, old: &str, new: &str) -> Vec<Outcome> {
        signal(state, sender, "/org/freedesktop/DBus", "NameOwnerChanged", &(name, old, new))
    }

    fn start_check(state: &mut State, id: u32) {
        let start = state.begin(id, "VerifyStart", READER).unwrap();
        assert_eq!(reply(state, OWNER, &start, &()), [Outcome::Answered(id, true)]);
    }

    fn status_of(id: u32, done: bool, result: &str) -> Vec<Outcome> {
        vec![Outcome::Status(id, done, result.into())]
    }

    #[test]
    fn calls_have_the_documented_shape() {
        let shape = |member, device| {
            let message = connected().begin(1, member, device).unwrap();
            let (header, body) = (message.header(), message.body());
            let destination = header.destination().unwrap().to_string();
            let argument = body.deserialize::<String>().ok();
            [destination, header.path().unwrap().to_string(), header.interface().unwrap().to_string(), header.member().unwrap().to_string()]
                .join(" ")
                + &argument.map_or(String::new(), |text| format!(" '{text}'"))
        };
        assert_eq!(
            shape("GetDefaultDevice", ""),
            "net.reactivated.Fprint /net/reactivated/Fprint/Manager net.reactivated.Fprint.Manager GetDefaultDevice"
        );
        for (member, argument) in
            [("ListEnrolledFingers", " ''"), ("Claim", " ''"), ("VerifyStart", " 'any'"), ("VerifyStop", ""), ("Release", "")]
        {
            assert_eq!(shape(member, READER), format!("{OWNER} {READER} net.reactivated.Fprint.Device {member}{argument}"));
        }
    }

    #[test]
    fn calls_that_cannot_be_sent_are_refused() {
        assert!(connected().begin(1, "DeleteEnrolledFingers", READER).is_none());
        assert!(connected().begin(1, "Claim", "reader").is_none());
        let mut absent = State::default();
        let find = absent.begin(1, "GetDefaultDevice", "").unwrap();
        assert!(absent.begin(2, "Claim", READER).is_none());
        assert_eq!(refuse(&mut absent, BUS, &find), [Outcome::Answered(1, false)]);
        assert!(absent.pending.is_empty());
    }

    #[test]
    fn a_result_counts_from_the_accepted_start_until_the_check_is_done() {
        let mut state = connected();
        assert_eq!(matched(&mut state), []);
        let start = state.begin(5, "VerifyStart", READER).unwrap();
        assert_eq!(matched(&mut state), []);
        assert_eq!(signal(&mut state, OWNER, READER, "VerifyFingerSelected", &"right-thumb"), []);
        assert_eq!(matched(&mut state), []);
        assert_eq!(reply(&mut state, OWNER, &start, &()), [Outcome::Answered(5, true)]);
        assert_eq!(signal(&mut state, OWNER, READER, "VerifyFingerSelected", &"right-thumb"), []);
        assert_eq!(
            signal(&mut state, OWNER, READER, "VerifyStatus", &("verify-retry-scan", false)),
            status_of(5, false, "verify-retry-scan")
        );
        assert_eq!(matched(&mut state), status_of(5, true, "verify-match"));
        assert_eq!(matched(&mut state), []);
    }

    #[test]
    fn a_disconnected_reader_is_released() {
        for done in [true, false] {
            let mut state = connected();
            start_check(&mut state, 1);
            let outcomes = signal(&mut state, OWNER, READER, "VerifyStatus", &("verify-disconnected", done));
            assert_eq!(outcomes, [Outcome::Abandoned(READER.into()), Outcome::Status(1, done, "verify-disconnected".into())]);
            assert_eq!(matched(&mut state), []);
        }
    }

    #[test]
    fn a_late_match_never_reaches_the_next_check() {
        for step in ["VerifyStop", "Release", "Claim", "VerifyStart"] {
            let mut state = connected();
            start_check(&mut state, 1);
            let next = state.begin(2, step, READER).unwrap();
            assert_eq!(matched(&mut state), [], "after calling {step}");
            assert!(!state.expired(next.primary_header().serial_num()).is_empty());
            let start = state.begin(3, "VerifyStart", READER).unwrap();
            assert_eq!(matched(&mut state), [], "before the start after {step}");
            reply(&mut state, OWNER, &next, &());
            assert_eq!(matched(&mut state), [], "after a late answer to {step}");
            reply(&mut state, OWNER, &start, &());
            assert_eq!(matched(&mut state), status_of(3, true, "verify-match"));
        }
    }

    #[test]
    fn a_start_that_was_already_given_up_is_no_check() {
        let mut state = connected();
        let start = state.begin(1, "VerifyStart", READER).unwrap();
        state.begin(2, "VerifyStop", READER).unwrap();
        assert_eq!(reply(&mut state, OWNER, &start, &()), [Outcome::Answered(1, true)]);
        assert_eq!(matched(&mut state), []);
        let start = state.begin(3, "VerifyStart", READER).unwrap();
        assert_eq!(refuse(&mut state, OWNER, &start), [Outcome::Answered(3, false)]);
        assert_eq!(matched(&mut state), []);
    }

    #[test]
    fn reading_the_fingers_does_not_end_a_check() {
        let mut state = connected();
        start_check(&mut state, 1);
        state.begin(2, "GetDefaultDevice", "").unwrap();
        state.begin(3, "ListEnrolledFingers", READER).unwrap();
        assert_eq!(matched(&mut state), status_of(1, true, "verify-match"));
    }

    #[test]
    fn only_the_owner_of_the_name_and_the_checked_device_count() {
        let mut state = connected();
        let start = state.begin(1, "VerifyStart", READER).unwrap();
        assert_eq!(reply(&mut state, STRANGER, &start, &()), []);
        assert_eq!(refuse(&mut state, STRANGER, &start), []);
        assert_eq!(reply(&mut state, BUS, &start, &()), []);
        assert_eq!(reply(&mut state, OWNER, &start, &()), [Outcome::Answered(1, true)]);
        for (sender, path) in [(STRANGER, READER), (BUS, READER), (OWNER, "/net/reactivated/Fprint/Device/1")] {
            assert_eq!(signal(&mut state, sender, path, "VerifyStatus", &("verify-match", true)), [], "{sender} {path}");
        }
        let anonymous = Message::signal(READER, DEVICE, "VerifyStatus").unwrap().build(&("verify-match", true)).unwrap();
        assert_eq!(state.receive(&anonymous), []);
        assert_eq!(change_owner(&mut state, STRANGER, SERVICE, OWNER, STRANGER), []);
        assert_eq!(change_owner(&mut state, BUS, "org.example.Fprint", OWNER, STRANGER), []);
        state.owner = None;
        assert_eq!(state.receive(&anonymous), []);
        state.owner = Some(OWNER.into());
        assert_eq!(matched(&mut state), status_of(1, true, "verify-match"));
    }

    #[test]
    fn malformed_results_are_dropped_and_do_not_end_the_check() {
        let mut state = connected();
        start_check(&mut state, 1);
        let results = signal(&mut state, OWNER, READER, "VerifyStatus", &"verify-match")
            .into_iter()
            .chain(signal(&mut state, OWNER, READER, "VerifyStatus", &(true, "verify-match")))
            .chain(signal(&mut state, OWNER, READER, "VerifyStatus", &("a".repeat(TEXT_LIMIT + 1), true)))
            .chain(signal(&mut state, OWNER, READER, "VerifyStatus", &("a".repeat(BODY_LIMIT), true)));
        assert_eq!(results.collect::<Vec<_>>(), []);
        assert_eq!(matched(&mut state), status_of(1, true, "verify-match"));
    }

    #[test]
    fn answers_carry_the_device_and_the_fingers() {
        fn answer<B: serde::Serialize + DynamicType>(member: &str, body: &B) -> Vec<Outcome> {
            let mut state = connected();
            let call = state.begin(1, member, READER).unwrap();
            reply(&mut state, OWNER, &call, body)
        }
        let text = |text: &str| Outcome::Text(1, text.into());
        let device = OwnedObjectPath::try_from(READER).unwrap();
        assert_eq!(answer("GetDefaultDevice", &device), [text(READER), Outcome::Answered(1, true)]);
        assert_eq!(answer("GetDefaultDevice", &READER), [Outcome::Answered(1, false)]);
        assert_eq!(
            answer("ListEnrolledFingers", &vec!["left-thumb", "right-thumb"]),
            [text("left-thumb"), text("right-thumb"), Outcome::Answered(1, true)]
        );
        assert_eq!(answer("ListEnrolledFingers", &Vec::<String>::new()), [Outcome::Answered(1, true)]);
        assert_eq!(answer("ListEnrolledFingers", &7u32), [Outcome::Answered(1, false)]);
        assert_eq!(answer("ListEnrolledFingers", &vec!["left-thumb"; COUNT_LIMIT + 1]), [Outcome::Answered(1, false)]);
        assert_eq!(answer("ListEnrolledFingers", &vec!["a".repeat(TEXT_LIMIT + 1)]), [Outcome::Answered(1, false)]);
        for member in ["Claim", "VerifyStart", "VerifyStop", "Release"] {
            assert_eq!(answer(member, &"a".repeat(BODY_LIMIT)), [Outcome::Answered(1, true)]);
        }
    }

    #[test]
    fn a_lost_service_answers_every_call_once() {
        let mut state = connected();
        let late = state.begin(4, "Claim", READER).unwrap();
        state.expired(late.primary_header().serial_num());
        start_check(&mut state, 1);
        let (stop, claim) = (state.begin(2, "VerifyStop", READER).unwrap(), state.begin(3, "Claim", READER).unwrap());
        let mut outcomes = change_owner(&mut state, BUS, SERVICE, OWNER, "");
        outcomes[1..].sort_by_key(|outcome| matches!(outcome, Outcome::Answered(3, _)));
        assert_eq!(outcomes, [Outcome::Lost, Outcome::Answered(2, false), Outcome::Answered(3, false)]);
        assert_eq!(refuse(&mut state, BUS, &stop), []);
        assert_eq!(reply(&mut state, OWNER, &claim, &()), []);
        assert_eq!(state.expired(claim.primary_header().serial_num()), []);
        assert!(state.expired_claims.is_empty());
        assert_eq!(matched(&mut state), []);
    }

    #[test]
    fn a_started_service_is_no_loss_and_a_replaced_one_is() {
        let mut state = State::default();
        let find = state.begin(1, "GetDefaultDevice", "").unwrap();
        assert_eq!(change_owner(&mut state, BUS, SERVICE, "", OWNER), []);
        assert_eq!(reply(&mut state, OWNER, &find, &OwnedObjectPath::try_from(READER).unwrap()).len(), 2);
        start_check(&mut state, 2);
        assert_eq!(change_owner(&mut state, BUS, SERVICE, OWNER, STRANGER), [Outcome::Lost]);
        assert_eq!(matched(&mut state), []);
        assert_eq!(signal(&mut state, STRANGER, READER, "VerifyStatus", &("verify-match", true)), []);
    }

    #[test]
    fn a_call_without_a_reply_is_answered_once() {
        let mut state = connected();
        let claim = state.begin(1, "Claim", READER).unwrap();
        let serial = claim.primary_header().serial_num();
        assert_eq!(state.expired(serial), [Outcome::Answered(1, false)]);
        assert_eq!(state.expired(serial), []);
        assert_eq!(reply(&mut state, STRANGER, &claim, &()), []);
        assert_eq!(reply(&mut state, OWNER, &claim, &()), [Outcome::Abandoned(READER.into())]);
        assert_eq!(reply(&mut state, OWNER, &claim, &()), []);
        let refused = state.begin(2, "Claim", READER).unwrap();
        state.expired(refused.primary_header().serial_num());
        assert_eq!(refuse(&mut state, OWNER, &refused), []);
        assert_eq!(reply(&mut state, OWNER, &refused, &()), []);
        let start = state.begin(3, "VerifyStart", READER).unwrap();
        state.expired(start.primary_header().serial_num());
        assert_eq!(reply(&mut state, OWNER, &start, &()), []);
        assert_eq!(matched(&mut state), []);
    }

    #[test]
    fn a_failed_begin_preserves_an_active_check() {
        let mut state = connected();
        start_check(&mut state, 1);
        assert!(state.begin(2, "DeleteEnrolledFingers", READER).is_none());
        assert!(state.pending.is_empty());
        assert_eq!(matched(&mut state), status_of(1, true, "verify-match"));

        start_check(&mut state, 3);
        assert!(state.begin(4, "Claim", "reader").is_none());
        assert!(state.pending.is_empty());
        assert_eq!(matched(&mut state), status_of(3, true, "verify-match"));

        start_check(&mut state, 5);
        state.owner = None;
        assert!(state.begin(6, "VerifyStop", READER).is_none());
        assert!(state.pending.is_empty());
        state.owner = Some(OWNER.into());
        assert_eq!(matched(&mut state), status_of(5, true, "verify-match"));
    }

    #[test]
    fn rolling_back_a_failed_send_restores_the_previous_step() {
        let mut state = connected();
        start_check(&mut state, 1);
        let previous = state.last_steps.get(READER).copied();
        let stop = state.begin(2, "VerifyStop", READER).unwrap();
        assert_eq!(matched(&mut state), []);
        state.rollback(stop.primary_header().serial_num(), previous);
        assert!(state.pending.is_empty());
        assert_eq!(matched(&mut state), status_of(1, true, "verify-match"));

        let mut fresh = connected();
        let start = fresh.begin(1, "VerifyStart", READER).unwrap();
        fresh.rollback(start.primary_header().serial_num(), None);
        assert!(fresh.pending.is_empty());
        assert!(!fresh.last_steps.contains_key(READER));

        start_check(&mut state, 10);
        let previous = state.last_steps.get(READER).copied();
        let stale_stop = state.begin(11, "VerifyStop", READER).unwrap();
        start_check(&mut state, 12);
        state.rollback(stale_stop.primary_header().serial_num(), previous);
        assert_eq!(matched(&mut state), status_of(12, true, "verify-match"));

        start_check(&mut state, 20);
        let list = state.begin(20, "ListEnrolledFingers", READER).unwrap();
        state.rollback(list.primary_header().serial_num(), None);
        assert_eq!(matched(&mut state), status_of(20, true, "verify-match"));
    }
}
