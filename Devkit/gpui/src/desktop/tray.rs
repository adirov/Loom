use super::{activation, bus, stay};
use safer_ffi::prelude::*;
use std::{
    collections::HashMap,
    io,
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
    thread,
};
use zbus::{
    blocking::{Connection, MessageIterator, Proxy, fdo::DBusProxy},
    fdo, interface,
    message::{Message, Type},
    zvariant::{ObjectPath, OwnedValue, StructureBuilder, Value},
};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";
const MENU_PATH: &str = "/StatusNotifierItem/Menu";
const COUNT_LIMIT: usize = 256;

const APPEARED: u32 = 0;
const LOST: u32 = 1;
const ACTIVATED: u32 = 2;
const SECONDARY: u32 = 3;
const PICKED: u32 = 4;
const CLOSED: u32 = 5;
const LEFT: u32 = 6;

type Event = extern "C" fn(u32, i32);
type Pixmap = (i32, i32, Vec<u8>);
type Properties = HashMap<String, OwnedValue>;

#[derive(Clone, Debug, PartialEq)]
struct Row {
    id: i32,
    parent: i32,
    label: Option<String>,
    checked: bool,
    enabled: bool,
}

impl Row {
    fn number(&self) -> i32 {
        self.id << 1 | i32::from(self.checked)
    }
}

fn published_id(number: i32) -> i32 {
    number >> 1
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Content {
    id: String,
    title: String,
    icon: String,
    tooltip: String,
    rows: Vec<Row>,
}

struct Tray {
    connection: Connection,
    event: Event,
    name: Option<String>,
    place: Place,
    names: u32,
    revision: u32,
    staged: Vec<Row>,
    shown: Content,
}

static TRAY: Mutex<Option<Tray>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Tray>> {
    TRAY.lock().unwrap_or_else(PoisonError::into_inner)
}

fn tray<T>(f: impl FnOnce(&mut Tray) -> T) -> Option<T> {
    lock().as_mut().map(f)
}

fn send(kind: u32, id: i32) {
    if let Some(event) = tray(|t| t.event) {
        event(kind, id);
    }
}

fn owned(value: impl Into<Value<'static>>) -> Option<OwnedValue> {
    value.into().try_into().ok()
}

fn replace_str(dst: &mut String, src: &str) -> bool {
    if dst == src {
        return false;
    }
    dst.clear();
    dst.push_str(src);
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    Item(i32),
    Ignored,
    Missing,
}

impl Content {
    fn pick(&self, id: i32) -> Pick {
        if id == 0 {
            return Pick::Ignored;
        }
        let Some(row) = self.rows.iter().find(|row| row.number() == id) else {
            return Pick::Missing;
        };
        if row.label.is_some() && row.enabled { Pick::Item(published_id(id)) } else { Pick::Ignored }
    }

    fn children(&self, parent: i32) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(move |row| row.parent == published_id(parent))
    }

    fn properties(&self, id: i32) -> Option<Properties> {
        let mut properties = Properties::with_capacity(6);
        let mut insert = |name: &str, value: Option<OwnedValue>| {
            if let Some(value) = value {
                properties.insert(name.to_owned(), value);
            }
        };
        if id != 0 {
            let row = self.rows.iter().find(|row| row.number() == id)?;
            match &row.label {
                None => insert("type", owned("separator")),
                Some(label) => {
                    insert("label", owned(label.clone()));
                    insert("enabled", owned(row.enabled));
                }
            }
            if row.checked {
                insert("toggle-type", owned("checkmark"));
                insert("toggle-state", owned(1i32));
            }
        }
        if id == 0 || self.children(id).next().is_some() {
            insert("children-display", owned("submenu"));
        }
        Some(properties)
    }

    fn layout(&self, parent: i32, depth: i32) -> Option<(i32, Properties, Vec<OwnedValue>)> {
        self.layout_visited(parent, depth, &mut Vec::new())
    }

    fn layout_visited(&self, parent: i32, depth: i32, visited: &mut Vec<i32>) -> Option<(i32, Properties, Vec<OwnedValue>)> {
        let own = self.properties(parent)?;
        if depth == 0 {
            return Some((parent, own, Vec::new()));
        }
        visited.push(published_id(parent));
        let children: Vec<OwnedValue> = self
            .children(parent)
            .filter_map(|row| {
                if visited.contains(&published_id(row.number())) {
                    return None;
                }
                let (id, properties, children) = self.layout_visited(row.number(), depth.saturating_sub(1).max(-1), visited)?;
                let children: Vec<Value<'_>> = children.into_iter().map(Value::from).collect();
                Value::from(StructureBuilder::new().add_field(id).add_field(properties).add_field(children).build().ok()?).try_into().ok()
            })
            .collect();
        visited.pop();
        Some((parent, own, children))
    }
}

fn shown<T>(f: impl FnOnce(&Content) -> T) -> Option<T> {
    tray(|t| f(&t.shown))
}

fn missing(id: i32) -> fdo::Error {
    fdo::Error::InvalidArgs(format!("no menu item {id}"))
}

struct Item;

#[interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "Communications"
    }

    #[zbus(property)]
    fn id(&self) -> String {
        shown(|c| c.id.clone()).unwrap_or_default()
    }

    #[zbus(property)]
    fn title(&self) -> String {
        shown(|c| c.title.clone()).unwrap_or_default()
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> String {
        shown(|c| c.icon.clone()).unwrap_or_default()
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
        let (title, text) = shown(|c| (c.title.clone(), c.tooltip.clone())).unwrap_or_default();
        (String::new(), Vec::new(), title, text)
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'static> {
        ObjectPath::from_static_str_unchecked(MENU_PATH)
    }

    fn activate(&self, _x: i32, _y: i32) {
        send(ACTIVATED, 0);
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {
        send(SECONDARY, 0);
    }

    fn provide_xdg_activation_token(&self, token: &str) {
        activation::clicked(token);
    }

    fn context_menu(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: &str) {}
}

struct Menu;

#[interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(out_args("revision", "layout"))]
    fn get_layout(&self, parent_id: i32, recursion_depth: i32, _property_names: Vec<String>) -> fdo::Result<(u32, (i32, Properties, Vec<OwnedValue>))> {
        tray(|t| Some((t.revision, t.shown.layout(parent_id, recursion_depth)?))).flatten().ok_or_else(|| missing(parent_id))
    }

    fn get_group_properties(&self, ids: Vec<i32>, _property_names: Vec<String>) -> Vec<(i32, Properties)> {
        shown(|c| {
            let ids = if ids.is_empty() { std::iter::once(0).chain(c.rows.iter().map(Row::number)).collect() } else { ids };
            ids.into_iter().take(COUNT_LIMIT + 1).filter_map(|id| Some((id, c.properties(id)?))).collect()
        })
        .unwrap_or_default()
    }

    fn get_property(&self, id: i32, name: &str) -> fdo::Result<OwnedValue> {
        shown(|c| c.properties(id)?.remove(name)).flatten().ok_or_else(|| missing(id))
    }

    fn event(&self, id: i32, event_id: &str, _data: Value<'_>, _timestamp: u32) {
        if event_id == "clicked"
            && let Some((event, Pick::Item(picked))) = tray(|t| (t.event, t.shown.pick(id)))
        {
            event(PICKED, picked);
        }
    }

    #[zbus(out_args("id_errors"))]
    fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
        let Some((event, picked, errors)) = tray(|t| {
            let mut picked = Vec::new();
            let mut errors = Vec::new();
            for (id, name, _, _) in events.into_iter().take(COUNT_LIMIT) {
                if name == "clicked" {
                    match t.shown.pick(id) {
                        Pick::Item(item) => picked.push(item),
                        Pick::Ignored => {}
                        Pick::Missing => errors.push(id),
                    }
                }
            }
            (t.event, picked, errors)
        }) else {
            return Vec::new();
        };
        for id in picked {
            event(PICKED, id);
        }
        errors
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    #[zbus(out_args("updates_needed", "id_errors"))]
    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        Default::default()
    }
}

fn has_tray(connection: &Connection) -> bool {
    let registered = bus::property(connection, WATCHER, WATCHER_PATH, WATCHER, "IsStatusNotifierHostRegistered");
    registered.ok().and_then(|value| bool::try_from(value).ok()).unwrap_or(false)
}

fn changes(message: &Message, watcher_owner: &mut String) -> &'static [u32] {
    let header = message.header();
    if message.message_type() != Type::Signal {
        return &[];
    }
    let sender = header.sender().map(|name| name.as_str());
    let path = header.path().map(|p| p.as_str());
    match (header.interface().map(|name| name.as_str()), header.member().map(|name| name.as_str())) {
        (Some(WATCHER), Some("StatusNotifierHostRegistered"))
            if !watcher_owner.is_empty() && sender == Some(watcher_owner.as_str()) && path == Some(WATCHER_PATH) =>
        {
            &[APPEARED]
        }
        (Some(WATCHER), Some("StatusNotifierHostUnregistered"))
            if !watcher_owner.is_empty() && sender == Some(watcher_owner.as_str()) && path == Some(WATCHER_PATH) =>
        {
            &[LEFT]
        }
        (Some(bus::BUS), Some("NameOwnerChanged")) if bus::replace_owner(message, WATCHER, watcher_owner).is_some() => {
            if watcher_owner.is_empty() { &[LOST] } else { &[LOST, APPEARED] }
        }
        _ => &[],
    }
}

#[derive(Default)]
struct Place {
    registered: bool,
    panel: bool,
    turn: u64,
}

impl Place {
    fn shown(&self) -> bool {
        self.registered && self.panel
    }

    fn hears(&mut self, change: u32, has_tray: bool) -> bool {
        self.panel = has_tray;
        self.registered &= change != LOST;
        self.turn += u64::from(!has_tray);
        change == LOST || change == APPEARED && has_tray
    }

    fn registers(&mut self, turn: u64) {
        if self.turn == turn {
            (self.registered, self.panel) = (true, true);
        }
    }

    fn leaves(&mut self) {
        self.registered = false;
        self.turn += 1;
    }
}

fn change_place<T>(change: impl FnOnce(&mut Place) -> T) -> Option<T> {
    tray(|t| {
        let changed = change(&mut t.place);
        stay::icon_shown(t.place.shown());
        changed
    })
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
    let messages = MessageIterator::from(&connection);
    let bus = DBusProxy::new(&connection)?;
    let rules = [
        format!("type='signal',sender='{WATCHER}',path='{WATCHER_PATH}',interface='{WATCHER}',member='StatusNotifierHostRegistered'"),
        format!("type='signal',sender='{WATCHER}',path='{WATCHER_PATH}',interface='{WATCHER}',member='StatusNotifierHostUnregistered'"),
        bus::owner_rule(WATCHER),
    ];
    for rule in &rules {
        bus.add_match_rule(rule.as_str().try_into()?)?;
    }
    let mut watcher_owner = bus.get_name_owner(WATCHER.try_into()?).map(|name| name.to_string()).unwrap_or_default();
    let entry = Tray { connection: connection.clone(), event, name: None, place: Place::default(), names: 0, revision: 0, staged: Vec::new(), shown: Content::default() };
    let spawn = |task: Box<dyn FnOnce() + Send + 'static>| {
        thread::Builder::new().name("loom-tray".into()).spawn(task).map(|_| ())
    };
    start(&TRAY, entry, spawn, move || {
        for message in messages {
            let Ok(message) = message else { break };
            for change in changes(&message, &mut watcher_owner) {
                let has_tray = *change != LOST && has_tray(&connection);
                if change_place(|place| place.hears(*change, has_tray)) == Some(true) {
                    event(*change, 0);
                }
            }
        }
        let mut tray = lock();
        tray.take();
        stay::icon_shown(false);
        drop(tray);
        event(CLOSED, 0);
    })?;
    Ok(())
}

fn export(connection: &Connection, name: &str) -> zbus::Result<()> {
    connection.object_server().at(ITEM_PATH, Item)?;
    connection.object_server().at(MENU_PATH, Menu)?;
    connection.request_name(name)
}

#[ffi_export]
pub fn loom_tray_connect(event: extern "C" fn(u32, i32)) -> bool {
    lock().is_none() && bus::session().and_then(|connection| connect(connection, event)).is_ok()
}

#[ffi_export]
pub fn loom_tray_separator(id: i32, parent: i32) {
    tray(|t| t.staged.push(Row { id, parent, label: None, checked: false, enabled: true }));
}

#[ffi_export]
pub fn loom_tray_command(id: i32, parent: i32, label: char_p::Ref<'_>, checked: bool, enabled: bool) {
    tray(|t| t.staged.push(Row { id, parent, label: Some(label.to_string()), checked, enabled }));
}

#[ffi_export]
pub fn loom_tray_publish(id: char_p::Ref<'_>, title: char_p::Ref<'_>, icon: char_p::Ref<'_>, tooltip: char_p::Ref<'_>) {
    let Some((connection, icon_changed, tooltip_changed, rows_changed, revision)) = tray(|t| {
        let rows = std::mem::take(&mut t.staged);
        replace_str(&mut t.shown.id, id.to_str());
        replace_str(&mut t.shown.title, title.to_str());
        let icon_changed = replace_str(&mut t.shown.icon, icon.to_str());
        let tooltip_changed = replace_str(&mut t.shown.tooltip, tooltip.to_str());
        let rows_changed = t.shown.rows != rows;
        t.shown.rows = rows;
        t.revision = t.revision.wrapping_add(1);
        t.name.is_some().then(|| (t.connection.clone(), icon_changed, tooltip_changed, rows_changed, t.revision))
    })
    .flatten() else {
        return;
    };
    let changed = [("NewIcon", icon_changed), ("NewToolTip", tooltip_changed)];
    let sent = changed
        .into_iter()
        .filter(|(_, changed)| *changed)
        .try_for_each(|(signal, _)| connection.emit_signal(None::<&str>, ITEM_PATH, ITEM, signal, &()))
        .and_then(|()| if !rows_changed { Ok(()) } else { connection.emit_signal(None::<&str>, MENU_PATH, MENU, "LayoutUpdated", &(revision, 0i32)) });
    if let Err(e) = sent {
        eprintln!("Loom tray: {e}");
    }
}

fn register() -> zbus::Result<bool> {
    let Some((connection, name, fresh, turn)) = tray(|t| {
        let fresh = t.name.is_none();
        if fresh {
            t.names += 1;
        }
        let name = t.name.get_or_insert_with(|| format!("{ITEM}-{}-{}", std::process::id(), t.names)).clone();
        (t.connection.clone(), name, fresh, t.place.turn)
    }) else {
        return Ok(false);
    };
    if fresh && let Err(error) = export(&connection, &name) {
        let clear = tray(|t| {
            if t.name.as_deref() == Some(name.as_str()) {
                t.name = None;
            }
            t.name.is_none()
        })
        .unwrap_or(false);
        if clear {
            let server = connection.object_server();
            let _ = server.remove::<Menu, _>(MENU_PATH);
            let _ = server.remove::<Item, _>(ITEM_PATH);
        }
        return Err(error);
    }
    if !has_tray(&connection) {
        return Ok(false);
    }
    Proxy::new(&connection, WATCHER, WATCHER_PATH, WATCHER)?.call_method("RegisterStatusNotifierItem", &(name,))?;
    change_place(|place| place.registers(turn));
    Ok(true)
}

#[ffi_export]
pub fn loom_tray_register() -> bool {
    register().unwrap_or_else(|e| {
        eprintln!("Loom tray: {e}");
        false
    })
}

#[ffi_export]
pub fn loom_tray_withdraw() {
    let Some((connection, name)) = tray(|t| {
        t.shown = Content::default();
        t.name.take().map(|name| (t.connection.clone(), name))
    })
    .flatten() else {
        return;
    };
    change_place(Place::leaves);
    let server = connection.object_server();
    let removed = connection.release_name(name).and(server.remove::<Menu, _>(MENU_PATH)).and(server.remove::<Item, _>(ITEM_PATH));
    if let Err(e) = removed {
        eprintln!("Loom tray: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bus::testing::{self, Running};
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::{Duration, Instant},
    };
    use zbus::blocking::connection::Builder;

    const WATCHER_BUS: &str = "LOOM_TEST_WATCHER_BUS";
    const NO_CHANGES: &[u32] = &[];
    static ONE_TRAY: Mutex<()> = Mutex::new(());

    struct Watcher(Arc<AtomicBool>);

    #[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
    impl Watcher {
        fn register_status_notifier_item(&self, _name: String) {}

        #[zbus(property)]
        async fn is_status_notifier_host_registered(&self) -> bool {
            if !self.0.load(Ordering::SeqCst) {
                std::future::pending::<()>().await
            }
            true
        }
    }

    fn watcher(address: &str, answers: Arc<AtomicBool>) -> Connection {
        Builder::address(address).unwrap().serve_at(WATCHER_PATH, Watcher(answers)).unwrap().name(WATCHER).unwrap().build().unwrap()
    }

    struct Connected<'a> {
        daemon: Option<Running>,
        _one: MutexGuard<'a, ()>,
    }

    impl Drop for Connected<'_> {
        fn drop(&mut self) {
            self.daemon.take();
            let end = Instant::now() + bus::PATIENCE;
            while lock().is_some() && Instant::now() < end {
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    extern "C" fn ignored(_: u32, _: i32) {}

    fn connected(daemon: Running, address: &str) -> Connected<'static> {
        let one = ONE_TRAY.lock().unwrap_or_else(PoisonError::into_inner);
        connect(testing::client(address), ignored).unwrap();
        Connected { daemon: Some(daemon), _one: one }
    }

    fn registers() -> bool {
        let (send, answer) = mpsc::channel();
        thread::spawn(move || send.send(loom_tray_register()));
        answer.recv_timeout(bus::PATIENCE * 2).expect("the tray still waits for the watcher")
    }

    #[test]
    #[ignore = "the watcher process of a_frozen_watcher_does_not_hold_the_tray"]
    fn serve_a_watcher() {
        let Ok(address) = std::env::var(WATCHER_BUS) else { return };
        let _watcher = watcher(&address, Arc::new(AtomicBool::new(true)));
        println!("watching");
        thread::sleep(bus::PATIENCE * 10);
    }

    #[test]
    fn a_frozen_watcher_does_not_hold_the_tray() {
        let (daemon, address) = testing::daemon();
        let serve = format!("{}::serve_a_watcher", module_path!().split_once("::").unwrap().1);
        let mut process = Command::new(std::env::current_exe().unwrap());
        process.args([serve.as_str(), "--exact", "--ignored", "--nocapture"]).env(WATCHER_BUS, &address).stdout(Stdio::piped());
        let mut process = Running(process.spawn().unwrap());
        let mut lines = BufReader::new(process.0.stdout.take().unwrap()).lines();
        assert!(lines.any(|line| line.unwrap().ends_with("watching")));
        let _tray = connected(daemon, &address);
        process.signal("-STOP");
        assert!(!registers());
        process.signal("-CONT");
        assert!(registers());
    }

    #[test]
    fn a_property_that_never_answers_does_not_hold_the_tray() {
        let (daemon, address) = testing::daemon();
        let answers = Arc::new(AtomicBool::new(false));
        let _watcher = watcher(&address, answers.clone());
        let _tray = connected(daemon, &address);
        assert!(!registers());
        answers.store(true, Ordering::SeqCst);
        assert!(registers());
    }

    fn row(id: i32, parent: i32, label: Option<&str>, checked: bool) -> Row {
        Row { id, parent, label: label.map(str::to_owned), checked, enabled: true }
    }

    fn content() -> Content {
        let rows = vec![row(7, 0, Some("Mute"), true), row(8, 0, None, false), row(9, 0, Some("Accounts"), false), row(12, 9, Some("First"), false)];
        Content { rows, ..Content::default() }
    }

    fn names(id: i32) -> Option<Vec<String>> {
        let mut names: Vec<_> = content().properties(id)?.into_keys().collect();
        names.sort();
        Some(names)
    }

    #[test]
    fn rows_are_found_by_their_numbers() {
        assert_eq!(names(0).unwrap(), ["children-display"]);
        assert_eq!(names(15).unwrap(), ["enabled", "label", "toggle-state", "toggle-type"]);
        assert_eq!(names(16).unwrap(), ["type"]);
        assert_eq!(names(18).unwrap(), ["children-display", "enabled", "label"]);
        assert_eq!(names(24).unwrap(), ["enabled", "label"]);
        for id in [1, 7, 14, -1, i32::MIN, i32::MAX] {
            assert_eq!(names(id), None);
        }
    }

    #[test]
    fn a_row_gets_a_new_number_when_its_check_mark_changes() {
        let numbers = |checked: bool| {
            let content = Content { rows: vec![row(7, 0, Some("Mute"), checked), row(8, 7, Some("1 hour"), false), row(9, 0, Some("Quit"), false)], ..Content::default() };
            let (_, _, children) = content.layout(0, -1).unwrap();
            children.into_iter().map(|child| <(i32, Properties, Vec<OwnedValue>)>::try_from(child).unwrap()).map(|(id, _, children)| (id, children.len())).collect::<Vec<_>>()
        };
        let (off, on) = (numbers(false), numbers(true));
        assert_ne!(off[0].0, on[0].0);
        assert_eq!((off[0].1, on[0].1, off[1]), (1, 1, on[1]));
        assert_eq!([off[0].0, on[0].0, off[1].0].map(published_id), [7, 7, 9]);
    }

    #[test]
    fn the_layout_stops_at_the_requested_depth() {
        fn nested(parent: i32, depth: i32) -> Option<Vec<usize>> {
            let (_, _, children) = content().layout(parent, depth)?;
            let count = |child: OwnedValue| Some(<(i32, Properties, Vec<OwnedValue>)>::try_from(child).ok()?.2.len());
            Some(children.into_iter().filter_map(count).collect())
        }
        assert_eq!(nested(0, -1).unwrap(), [0, 0, 1]);
        assert_eq!(nested(0, 2).unwrap(), [0, 0, 1]);
        assert_eq!(nested(0, 1).unwrap(), [0, 0, 0]);
        assert!(nested(0, 0).unwrap().is_empty());
        assert_eq!(nested(18, -1).unwrap(), [0]);
        assert_eq!(nested(1, -1), None);
    }

    #[derive(Debug, PartialEq)]
    struct Node(i32, Vec<Node>);

    fn tree(value: OwnedValue) -> Node {
        let (id, _, children) = <(i32, Properties, Vec<OwnedValue>)>::try_from(value).unwrap();
        Node(id, children.into_iter().map(tree).collect())
    }

    fn layout_tree(content: &Content, parent: i32, depth: i32) -> Option<Node> {
        let (id, _, children) = content.layout(parent, depth)?;
        Some(Node(id, children.into_iter().map(tree).collect()))
    }

    #[test]
    fn the_layout_terminates_on_a_self_loop() {
        let content = Content { rows: vec![row(1, 0, Some("Self"), false), row(1, 1, Some("Self"), false)], ..Content::default() };
        assert_eq!(layout_tree(&content, 0, -1), Some(Node(0, vec![Node(2, vec![])])));
        let toggled = Content { rows: vec![row(1, 0, Some("Self"), false), row(1, 1, Some("Self"), true)], ..Content::default() };
        assert_eq!(layout_tree(&toggled, 0, -1), Some(Node(0, vec![Node(2, vec![])])));
    }

    #[test]
    fn the_layout_terminates_on_a_two_node_cycle() {
        let content = Content {
            rows: vec![row(1, 0, Some("One"), false), row(2, 1, Some("Two"), false), row(1, 2, Some("One"), false)],
            ..Content::default()
        };
        assert_eq!(layout_tree(&content, 0, -1), Some(Node(0, vec![Node(2, vec![Node(4, vec![])])])));
    }

    #[test]
    fn the_layout_terminates_on_a_cycle_back_to_root() {
        let content = Content { rows: vec![row(0, 0, Some("Root"), false)], ..Content::default() };
        assert_eq!(layout_tree(&content, 0, -1), Some(Node(0, vec![])));
    }

    #[test]
    fn the_layout_keeps_siblings_with_the_same_published_id() {
        let content = Content { rows: vec![row(1, 0, Some("Off"), false), row(1, 0, Some("On"), true)], ..Content::default() };
        assert_eq!(layout_tree(&content, 0, -1), Some(Node(0, vec![Node(2, vec![]), Node(3, vec![])])));
    }

    #[test]
    fn an_icon_counts_while_it_is_registered_and_a_panel_shows_it() {
        let mut place = Place::default();
        place.registers(0);
        for (change, has_tray, shown, tells) in [
            (LEFT, true, true, false),
            (LEFT, false, false, false),
            (APPEARED, true, true, true),
            (APPEARED, false, false, false),
            (LOST, false, false, true),
            (APPEARED, true, false, true),
        ] {
            assert_eq!((place.hears(change, has_tray), place.shown()), (tells, shown), "{change} {has_tray}");
        }
    }

    #[test]
    fn an_answer_from_before_the_panel_left_does_not_count() {
        for leave in [|place: &mut Place| _ = place.hears(LOST, false), |place: &mut Place| _ = place.hears(LEFT, false), Place::leaves] {
            let mut place = Place::default();
            let turn = place.turn;
            leave(&mut place);
            place.registers(turn);
            assert!(!place.shown());
            place.registers(place.turn);
            assert!(place.shown());
        }
    }

    #[test]
    fn replace_str_reuses_buffer_and_reports_changes() {
        let mut value = String::with_capacity(32);
        value.push_str("alpha");
        let ptr = value.as_ptr();
        assert!(!replace_str(&mut value, "alpha"));
        assert_eq!(value.as_ptr(), ptr);
        assert!(replace_str(&mut value, "beta"));
        assert_eq!(value, "beta");
        assert_eq!(value.as_ptr(), ptr);
    }

    #[test]
    fn start_leaves_slot_empty_and_emits_nothing_when_spawn_fails() {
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
                done_tx.send((installed, CLOSED, 0)).unwrap();
            },
        );
        assert!(result.is_ok());
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(5)), Ok((true, CLOSED, 0)));
        assert!(SLOT.lock().unwrap().is_some());
    }

    fn host_signal(member: &str, path: &str, sender: Option<&str>) -> Message {
        let builder = Message::signal(path, WATCHER, member).unwrap();
        let builder = match sender {
            Some(sender) => builder.sender(sender).unwrap(),
            None => builder,
        };
        builder.build(&()).unwrap()
    }

    fn owner_changed(path: &str, sender: Option<&str>, name: &str, old: &str, new: &str) -> Message {
        let builder = Message::signal(path, "org.freedesktop.DBus", "NameOwnerChanged").unwrap();
        let builder = match sender {
            Some(sender) => builder.sender(sender).unwrap(),
            None => builder,
        };
        builder.build(&(name, old, new)).unwrap()
    }

    #[test]
    fn host_signals_require_matching_watcher_owner_and_path() {
        for (member, expected) in [("StatusNotifierHostRegistered", &[APPEARED][..]), ("StatusNotifierHostUnregistered", &[LEFT][..])] {
            let mut empty = String::new();
            assert_eq!(changes(&host_signal(member, WATCHER_PATH, Some(":1.5")), &mut empty), NO_CHANGES);
            assert_eq!(empty, "");

            let mut owner = ":1.5".to_owned();
            assert_eq!(changes(&host_signal(member, WATCHER_PATH, Some(":1.9")), &mut owner), NO_CHANGES);
            assert_eq!(changes(&host_signal(member, WATCHER_PATH, None), &mut owner), NO_CHANGES);
            assert_eq!(changes(&host_signal(member, "/other", Some(":1.5")), &mut owner), NO_CHANGES);
            assert_eq!(changes(&host_signal(member, WATCHER_PATH, Some(":1.5")), &mut owner), expected);
            assert_eq!(owner, ":1.5");
        }
    }

    #[test]
    fn spoofed_and_wrong_service_owner_changes_are_ignored() {
        let mut owner = ":1.5".to_owned();
        assert_eq!(changes(&owner_changed("/other", Some("org.freedesktop.DBus"), WATCHER, ":1.5", ""), &mut owner), NO_CHANGES);
        assert_eq!(changes(&owner_changed("/org/freedesktop/DBus", Some(":1.9"), WATCHER, ":1.5", ""), &mut owner), NO_CHANGES);
        assert_eq!(changes(&owner_changed("/org/freedesktop/DBus", None, WATCHER, ":1.5", ""), &mut owner), NO_CHANGES);
        assert_eq!(changes(&owner_changed("/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "org.other.Watcher", ":1.5", ""), &mut owner), NO_CHANGES);
        assert_eq!(owner, ":1.5");
    }

    #[test]
    fn stale_and_duplicate_owner_changes_are_ignored() {
        let mut owner = ":1.5".to_owned();
        assert_eq!(changes(&owner_changed("/org/freedesktop/DBus", Some("org.freedesktop.DBus"), WATCHER, ":1.4", ""), &mut owner), NO_CHANGES);
        assert_eq!(changes(&owner_changed("/org/freedesktop/DBus", Some("org.freedesktop.DBus"), WATCHER, ":1.4", ":1.6"), &mut owner), NO_CHANGES);
        assert_eq!(changes(&owner_changed("/org/freedesktop/DBus", Some("org.freedesktop.DBus"), WATCHER, ":1.4", ":1.5"), &mut owner), NO_CHANGES);
        assert_eq!(changes(&owner_changed("/org/freedesktop/DBus", Some("org.freedesktop.DBus"), WATCHER, "", ":1.6"), &mut owner), NO_CHANGES);
        assert_eq!(changes(&owner_changed("/org/freedesktop/DBus", Some("org.freedesktop.DBus"), WATCHER, ":1.5", ":1.5"), &mut owner), NO_CHANGES);
        assert_eq!(owner, ":1.5");

        let mut empty = String::new();
        assert_eq!(changes(&owner_changed("/org/freedesktop/DBus", Some("org.freedesktop.DBus"), WATCHER, "", ""), &mut empty), NO_CHANGES);
        assert_eq!(empty, "");
    }

    #[test]
    fn genuine_owner_changes_update_watcher_owner() {
        let mut owner = String::new();
        assert_eq!(changes(&owner_changed("/org/freedesktop/DBus", Some("org.freedesktop.DBus"), WATCHER, "", ":1.5"), &mut owner), &[LOST, APPEARED]);
        assert_eq!(owner, ":1.5");
        assert_eq!(changes(&host_signal("StatusNotifierHostRegistered", WATCHER_PATH, Some(":1.5")), &mut owner), &[APPEARED]);

        assert_eq!(changes(&owner_changed("/org/freedesktop/DBus", Some("org.freedesktop.DBus"), WATCHER, ":1.5", ":1.6"), &mut owner), &[LOST, APPEARED]);
        assert_eq!(owner, ":1.6");
        assert_eq!(changes(&host_signal("StatusNotifierHostRegistered", WATCHER_PATH, Some(":1.5")), &mut owner), NO_CHANGES);
        assert_eq!(changes(&host_signal("StatusNotifierHostUnregistered", WATCHER_PATH, Some(":1.6")), &mut owner), &[LEFT]);

        assert_eq!(changes(&owner_changed("/org/freedesktop/DBus", Some("org.freedesktop.DBus"), WATCHER, ":1.6", ""), &mut owner), &[LOST]);
        assert_eq!(owner, "");
        assert_eq!(changes(&host_signal("StatusNotifierHostRegistered", WATCHER_PATH, Some(":1.6")), &mut owner), NO_CHANGES);
    }

    static PICKED_EVENTS: Mutex<Vec<(u32, i32)>> = Mutex::new(Vec::new());

    extern "C" fn record_event(kind: u32, id: i32) {
        PICKED_EVENTS.lock().unwrap_or_else(PoisonError::into_inner).push((kind, id));
    }

    fn connected_with_events(daemon: Running, address: &str) -> Connected<'static> {
        let one = ONE_TRAY.lock().unwrap_or_else(PoisonError::into_inner);
        PICKED_EVENTS.lock().unwrap_or_else(PoisonError::into_inner).clear();
        connect(testing::client(address), record_event).unwrap();
        Connected { daemon: Some(daemon), _one: one }
    }

    fn take_events() -> Vec<(u32, i32)> {
        std::mem::take(&mut *PICKED_EVENTS.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn event_rows() -> Content {
        Content {
            rows: vec![
                Row { id: 7, parent: 0, label: Some("Disabled".to_owned()), checked: false, enabled: false },
                Row { id: 8, parent: 0, label: None, checked: false, enabled: true },
                Row { id: 9, parent: 0, label: Some("Mute".to_owned()), checked: true, enabled: true },
                Row { id: 10, parent: 0, label: Some("Off".to_owned()), checked: false, enabled: false },
                Row { id: 10, parent: 0, label: Some("On".to_owned()), checked: true, enabled: true },
            ],
            ..Content::default()
        }
    }

    #[test]
    fn menu_events_only_pick_enabled_command_rows() {
        let (daemon, address) = testing::daemon();
        let _tray = connected_with_events(daemon, &address);
        tray(|t| t.shown = event_rows());
        let menu = Menu;
        for id in [14, 16, 0, 18, 99, 9, 20] {
            menu.event(id, "clicked", Value::U32(0), 0);
        }
        menu.event(19, "hovered", Value::U32(0), 0);
        assert_eq!(take_events(), Vec::<(u32, i32)>::new());

        menu.event(19, "clicked", Value::U32(0), 0);
        menu.event(21, "clicked", Value::U32(0), 0);
        assert_eq!(take_events(), vec![(PICKED, 9), (PICKED, 10)]);

        let group = vec![
            (14, "clicked".to_owned(), owned(0u32).unwrap(), 0),
            (16, "clicked".to_owned(), owned(0u32).unwrap(), 0),
            (0, "clicked".to_owned(), owned(0u32).unwrap(), 0),
            (18, "clicked".to_owned(), owned(0u32).unwrap(), 0),
            (99, "clicked".to_owned(), owned(0u32).unwrap(), 0),
            (20, "clicked".to_owned(), owned(0u32).unwrap(), 0),
            (19, "hovered".to_owned(), owned(0u32).unwrap(), 0),
            (19, "clicked".to_owned(), owned(0u32).unwrap(), 0),
            (21, "clicked".to_owned(), owned(0u32).unwrap(), 0),
        ];
        let errors = menu.event_group(group);
        assert_eq!(take_events(), vec![(PICKED, 9), (PICKED, 10)]);
        assert_eq!(errors, vec![18, 99]);
    }
}
