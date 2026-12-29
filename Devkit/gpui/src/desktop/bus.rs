use futures::StreamExt;
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    num::NonZeroU32,
    sync::{Arc, mpsc},
    task::{Context, Poll, Wake, Waker},
    time::{Duration, Instant},
};
use zbus::{
    blocking::{Connection, connection::Builder},
    message::{Flags, Message},
    zvariant::OwnedValue,
};

pub(super) const PATIENCE: Duration = Duration::from_secs(3);
pub(super) const STARTUP: Duration = Duration::from_secs(25);
pub(super) const BUS: &str = "org.freedesktop.DBus";
const LATE_REPLIES: usize = 256;

pub(super) fn owner_rule(service: &str) -> String {
    format!("type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{service}'")
}

pub(super) fn owner_signal(message: &Message) -> Option<zbus::message::Body> {
    let header = message.header();
    if message.message_type() != zbus::message::Type::Signal
        || header.sender()?.as_str() != BUS
        || header.path()?.as_str() != "/org/freedesktop/DBus"
        || header.interface()?.as_str() != BUS
        || header.member()?.as_str() != "NameOwnerChanged"
    {
        return None;
    }
    Some(message.body())
}

pub(super) fn owner_event(message: &Message) -> Option<(String, String, String)> {
    owner_signal(message)?.deserialize().ok()
}

pub(super) fn owner_change(message: &Message, service: &str) -> Option<(String, String)> {
    let (name, old, new) = owner_event(message)?;
    (name == service).then_some((old, new))
}

pub(super) fn is_current_change(current: &str, old: &str, new: &str) -> bool {
    old == current && old != new
}

pub(super) fn apply_owner_change(current: &mut String, old: &str, new: &str) -> bool {
    if !is_current_change(current, old, new) {
        return false;
    }
    current.clear();
    current.push_str(new);
    true
}

pub(super) fn replace_owner(message: &Message, service: &str, owner: &mut String) -> Option<String> {
    let (old, new) = owner_change(message, service)?;
    if !is_current_change(owner, &old, &new) {
        return None;
    }
    Some(std::mem::replace(owner, new))
}

struct Arrival(mpsc::SyncSender<()>);

impl Wake for Arrival {
    fn wake(self: Arc<Self>) {
        let _ = self.0.try_send(());
    }
}

pub(super) enum Answer<T> {
    OnTime(T),
    Late(T),
}

pub(super) enum Next<T> {
    Wait(Duration),
    Expired(T),
}

pub(super) struct Calls<T> {
    pending: HashMap<NonZeroU32, (Instant, T)>,
    deadlines: BTreeSet<(Instant, NonZeroU32)>,
    expired: VecDeque<(NonZeroU32, T)>,
    wake: Waker,
}

pub(super) struct Messages {
    stream: zbus::MessageStream,
    wake: Waker,
    ready: mpsc::Receiver<()>,
}

pub(super) fn messages<T>(connection: &Connection) -> (Calls<T>, Messages) {
    let (send, ready) = mpsc::sync_channel(1);
    let wake = Waker::from(Arc::new(Arrival(send)));
    let calls = Calls { pending: HashMap::new(), deadlines: BTreeSet::new(), expired: VecDeque::new(), wake: wake.clone() };
    (calls, Messages { stream: connection.inner().into(), wake, ready })
}

impl<T: Clone> Calls<T> {
    pub fn send(&mut self, connection: &Connection, message: &Message, call: T, timeout: Duration) -> Result<(), T> {
        if connection.send(message).is_err() {
            return Err(call);
        }
        self.record(message.primary_header().serial_num(), call, timeout);
        Ok(())
    }

    fn record(&mut self, serial: NonZeroU32, call: T, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let key = (deadline, serial);
        if let Some((old_deadline, _)) = self.pending.insert(serial, (deadline, call)) {
            self.deadlines.remove(&(old_deadline, serial));
        }
        self.deadlines.insert(key);
        if self.deadlines.first() == Some(&key) {
            self.wake.wake_by_ref();
        }
    }

    pub fn take(&mut self, serial: NonZeroU32) -> Option<Answer<T>> {
        if let Some((deadline, call)) = self.pending.remove(&serial) {
            self.deadlines.remove(&(deadline, serial));
            return Some(Answer::OnTime(call));
        }
        let index = self.expired.iter().position(|&(id, _)| id == serial)?;
        self.expired.remove(index).map(|(_, call)| Answer::Late(call))
    }

    pub fn reset(&mut self) -> Vec<T> {
        self.deadlines.clear();
        self.expired.clear();
        self.pending.drain().map(|(_, (_, call))| call).collect()
    }

    pub fn next(&mut self) -> Next<T> {
        while let Some(&(deadline, serial)) = self.deadlines.first() {
            if self.pending.contains_key(&serial)
                && let Some(left) = deadline.checked_duration_since(Instant::now())
            {
                return Next::Wait(left);
            }
            self.deadlines.pop_first();
            if let Some((_, call)) = self.pending.remove(&serial) {
                if self.expired.len() == LATE_REPLIES {
                    self.expired.pop_front();
                }
                self.expired.push_back((serial, call.clone()));
                return Next::Expired(call);
            }
        }
        Next::Wait(Duration::MAX)
    }
}

impl Messages {
    pub fn listen<T>(mut self, next: impl Fn() -> Option<Next<T>>, receive: impl Fn(&Message), expire: impl Fn(T)) {
        let mut context = Context::from_waker(&self.wake);
        while let Some(step) = next() {
            let wait = match step {
                Next::Expired(call) => {
                    expire(call);
                    continue;
                }
                Next::Wait(left) => left,
            };
            match self.stream.poll_next_unpin(&mut context) {
                Poll::Ready(Some(Ok(message))) => receive(&message),
                Poll::Ready(_) => break,
                Poll::Pending => _ = self.ready.recv_timeout(wait),
            }
        }
    }
}

pub(super) fn session() -> zbus::Result<Connection> {
    limited(Builder::session()?)
}

pub(super) fn property(connection: &Connection, service: &str, path: &str, interface: &str, name: &str) -> zbus::Result<OwnedValue> {
    connection.call_method(Some(service), path, Some("org.freedesktop.DBus.Properties"), "Get", &(interface, name))?.body().deserialize()
}

pub(super) fn tell(connection: &Connection, service: &str, path: &str, interface: &str, member: &str) -> zbus::Result<()> {
    let message = Message::method_call(path, member)?
        .destination(service)?
        .interface(interface)?
        .with_flags(Flags::NoReplyExpected)?
        .with_flags(Flags::NoAutoStart)?
        .build(&())?;
    connection.send(&message)
}

fn limited(builder: Builder<'_>) -> zbus::Result<Connection> {
    builder.method_timeout(PATIENCE).build()
}

#[cfg(test)]
pub(super) mod testing {
    use super::*;
    use std::{
        fs,
        io::{BufRead, BufReader},
        path::PathBuf,
        process::{Child, Command, Stdio},
        thread,
    };

    pub struct Running(pub Child);

    impl Running {
        pub fn signal(&self, signal: &str) {
            assert!(Command::new("kill").args([signal, &self.0.id().to_string()]).status().unwrap().success());
            let is_running = |stat: PathBuf| fs::read_to_string(stat).is_ok_and(|stat| !stat.rsplit_once(") ").unwrap().1.starts_with('T'));
            while signal == "-STOP" && fs::read_dir(format!("/proc/{}/task", self.0.id())).unwrap().any(|thread| is_running(thread.unwrap().path().join("stat"))) {
                thread::sleep(Duration::from_millis(1));
            }
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    pub fn daemon() -> (Running, String) {
        let mut daemon = Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().unwrap();
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
        (Running(daemon), address.trim().to_owned())
    }

    pub fn client(address: &str) -> Connection {
        limited(Builder::address(address).unwrap()).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, thread};

    const PATH: &str = "/org/loom/Silent";
    const INTERFACE: &str = "org.loom.Silent";

    struct Silent;

    #[zbus::interface(name = "org.loom.Silent")]
    impl Silent {
        async fn wait(&self) {
            std::future::pending::<()>().await
        }
    }

    fn calls() -> Calls<u32> {
        Calls {
            pending: HashMap::new(),
            deadlines: BTreeSet::new(),
            expired: VecDeque::new(),
            wake: Waker::noop().clone(),
        }
    }

    #[test]
    fn take_removes_deadline_for_reused_serial() {
        let mut calls = calls();
        let serial = NonZeroU32::new(7).unwrap();
        calls.record(serial, 1, Duration::from_millis(50));
        assert!(matches!(calls.take(serial), Some(Answer::OnTime(1))));
        assert!(calls.deadlines.is_empty());

        calls.record(serial, 2, Duration::from_secs(5));
        thread::sleep(Duration::from_millis(80));
        assert!(matches!(calls.next(), Next::Wait(_)));
        assert!(calls.pending.contains_key(&serial));
    }

    #[test]
    fn duplicate_send_replaces_stale_deadline() {
        let mut calls = calls();
        let serial = NonZeroU32::new(9).unwrap();
        calls.record(serial, 1, Duration::from_millis(50));
        calls.record(serial, 2, Duration::from_secs(5));
        assert_eq!(calls.deadlines.len(), 1);

        thread::sleep(Duration::from_millis(80));
        assert!(matches!(calls.next(), Next::Wait(_)));
        assert!(matches!(calls.take(serial), Some(Answer::OnTime(2))));
    }

    #[test]
    fn take_returns_late_for_expired_call() {
        let mut calls = calls();
        let serial = NonZeroU32::new(11).unwrap();
        calls.record(serial, 3, Duration::from_millis(10));
        thread::sleep(Duration::from_millis(25));
        assert!(matches!(calls.next(), Next::Expired(3)));
        assert!(calls.deadlines.is_empty());
        assert!(matches!(calls.take(serial), Some(Answer::Late(3))));
    }

    #[test]
    fn reset_clears_pending_and_deadlines_and_returns_calls() {
        let mut calls = calls();
        calls.record(NonZeroU32::new(1).unwrap(), 10, Duration::from_secs(5));
        calls.record(NonZeroU32::new(2).unwrap(), 20, Duration::from_secs(5));
        let mut lost = calls.reset();
        lost.sort_unstable();
        assert_eq!(lost, vec![10, 20]);
        assert!(calls.pending.is_empty());
        assert!(calls.deadlines.is_empty());
        assert!(calls.expired.is_empty());
    }

    #[test]
    fn a_call_to_a_service_that_never_answers_ends() {
        let (_daemon, address) = testing::daemon();
        let service = Builder::address(address.as_str()).unwrap().serve_at(PATH, Silent).unwrap().build().unwrap();
        let client = testing::client(&address);
        let name = service.unique_name().unwrap().to_string();
        let (send, answer) = mpsc::channel();
        thread::spawn(move || send.send(client.call_method(Some(name.as_str()), PATH, Some(INTERFACE), "Wait", &()).is_err()));
        assert_eq!(answer.recv_timeout(PATIENCE * 3), Ok(true));
    }
}
