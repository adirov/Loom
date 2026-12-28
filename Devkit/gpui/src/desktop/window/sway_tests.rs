use super::{super::{activation, awake, notifications, portal, tray}, *};
use std::{
    collections::HashMap,
    env,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Sender, channel},
    },
    thread,
    time::Instant,
};
use wayland_client::{
    Connection, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_pointer::ButtonState, wl_registry::WlRegistry, wl_seat::WlSeat},
};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{self, ExtIdleNotificationV1},
    ext_idle_notifier_v1::ExtIdleNotifierV1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};
use zbus::{blocking::connection::Builder, interface, zvariant::{OwnedFd, OwnedObjectPath, Value}};

const PATIENCE: Duration = Duration::from_secs(20);
const MOMENT: Duration = Duration::from_millis(400);
const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const FILES: &str = "org.freedesktop.FileManager1";

static OPEN: AtomicBool = AtomicBool::new(false);
static RAISE: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);
static SHOWN: AtomicBool = AtomicBool::new(false);

struct Mouse;

delegate_noop!(Mouse: ZwlrVirtualPointerManagerV1);
delegate_noop!(Mouse: ZwlrVirtualPointerV1);

impl wayland_client::Dispatch<WlRegistry, GlobalListContents> for Mouse {
    fn event(_: &mut Self, _: &WlRegistry, _: wayland_client::protocol::wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &wayland_client::QueueHandle<Self>) {}
}

struct Screen {
    is_dark: bool,
}

delegate_noop!(Screen: ignore WlSeat);
delegate_noop!(Screen: ExtIdleNotifierV1);

impl wayland_client::Dispatch<WlRegistry, GlobalListContents> for Screen {
    fn event(_: &mut Self, _: &WlRegistry, _: wayland_client::protocol::wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &wayland_client::QueueHandle<Self>) {}
}

impl wayland_client::Dispatch<ExtIdleNotificationV1, ()> for Screen {
    fn event(screen: &mut Self, _: &ExtIdleNotificationV1, event: ext_idle_notification_v1::Event, _: &(), _: &Connection, _: &wayland_client::QueueHandle<Self>) {
        screen.is_dark = matches!(event, ext_idle_notification_v1::Event::Idled);
    }
}

struct Server;

#[interface(name = "org.freedesktop.Notifications")]
impl Server {
    #[allow(clippy::too_many_arguments)]
    fn notify(&self, _app: &str, _old: u32, _icon: &str, _title: &str, _text: &str, _actions: Vec<String>, _hints: HashMap<String, Value<'_>>, _time: i32) -> u32 {
        7
    }
}

struct Files(Sender<String>);

#[interface(name = "org.freedesktop.FileManager1")]
impl Files {
    fn show_items(&self, _uris: Vec<String>, startup: String) {
        self.0.send(startup).unwrap();
    }
}

struct Opener(Sender<String>);

impl Opener {
    fn open(&self, options: &HashMap<String, Value<'_>>) -> OwnedObjectPath {
        let token = options.get("activation_token").and_then(|token| token.downcast_ref::<String>().ok());
        self.0.send(token.unwrap_or_default()).unwrap();
        OwnedObjectPath::try_from("/request").unwrap()
    }
}

#[interface(name = "org.freedesktop.portal.OpenURI")]
impl Opener {
    #[zbus(name = "OpenURI")]
    fn open_uri(&self, _parent: &str, _uri: &str, options: HashMap<String, Value<'_>>) -> OwnedObjectPath {
        self.open(&options)
    }

    fn open_file(&self, _parent: &str, _file: OwnedFd, options: HashMap<String, Value<'_>>) -> OwnedObjectPath {
        self.open(&options)
    }

    fn open_directory(&self, _parent: &str, _file: OwnedFd, options: HashMap<String, Value<'_>>) -> OwnedObjectPath {
        self.open(&options)
    }
}

extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {}
extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool) {}
extern "C" fn key(_: u32, _: u32, _: u32) {}
extern "C" fn located<T>(_: char_p::Raw, _: T) {}
extern "C" fn answered(_: u32, _: u32, _: u32, _: char_p::Raw) {}

extern "C" fn attend() {
    if OPEN.swap(false, Ordering::SeqCst) {
        assert!(portal::loom_portal_open_uri(c"https://example.org".into()));
    }
    if RAISE.swap(false, Ordering::SeqCst) {
        loom_host_activate();
    }
    if QUIT.swap(false, Ordering::SeqCst) {
        loom_host_quit();
    }
}

extern "C" fn notified(kind: u32, _: u32, _: u32, _: char_p::Raw) {
    match kind {
        3 => SHOWN.store(true, Ordering::SeqCst),
        5 => tell(&RAISE),
        _ => {}
    }
}

extern "C" fn picked(kind: u32, _: i32) {
    if kind == 2 {
        tell(&RAISE);
    }
}

fn tell(wish: &AtomicBool) {
    wish.store(true, Ordering::SeqCst);
    loom_host_signal();
}

fn within(time: Duration, done: impl Fn() -> bool) -> bool {
    let end = Instant::now() + time;
    while !done() && Instant::now() < end {
        thread::sleep(Duration::from_millis(10));
    }
    done()
}

fn is_raised(time: Duration) -> bool {
    within(time, || {
        let workspaces = Command::new("swaymsg").args(["-p", "-t", "get_workspaces"]).output().unwrap();
        String::from_utf8(workspaces.stdout).unwrap().contains("Workspace 1 (focused)")
    })
}

fn sway(command: &str) {
    assert!(Command::new("swaymsg").args(["-q", command]).status().unwrap().success());
}

fn leave() {
    sway("workspace 2");
    assert!(!is_raised(Duration::ZERO));
}

fn click(connection: &Connection) {
    let (globals, queue) = registry_queue_init::<Mouse>(connection).unwrap();
    let mice: ZwlrVirtualPointerManagerV1 = globals.bind(&queue.handle(), 1..=2, ()).unwrap();
    let mouse = mice.create_virtual_pointer(None, &queue.handle(), ());
    connection.roundtrip().unwrap();
    thread::sleep(MOMENT);
    for (step, state) in [None, None, Some(ButtonState::Pressed), Some(ButtonState::Released)].into_iter().enumerate() {
        match state {
            Some(state) => mouse.button(0, 0x110, state),
            None => mouse.motion_absolute(0, 50 + step as u32, 50, 100, 100),
        }
        mouse.frame();
        connection.roundtrip().unwrap();
    }
    thread::sleep(MOMENT);
}

fn check() {
    let session = |name: &str| Builder::session().unwrap().name(name.to_owned()).unwrap();
    let (send, tokens) = channel();
    let server = session(NOTIFICATIONS).serve_at("/org/freedesktop/Notifications", Server).unwrap().build().unwrap();
    let _portal = session("org.freedesktop.portal.Desktop").serve_at("/org/freedesktop/portal/desktop", Opener(send.clone())).unwrap().build().unwrap();
    let _files = session(FILES).serve_at("/org/freedesktop/FileManager1", Files(send)).unwrap().build().unwrap();
    assert!(notifications::loom_notifications_connect(notified));
    assert!(portal::loom_portal_connect(answered, located));
    assert!(tray::loom_tray_connect(picked));
    tray::loom_tray_register();
    assert!(notifications::loom_notifications_send(1, 0, c"Title".into(), c"Text".into()));
    assert!(within(PATIENCE, || SHOWN.load(Ordering::SeqCst)) && is_raised(PATIENCE));

    let open = || {
        tell(&OPEN);
        tokens.recv_timeout(PATIENCE).unwrap()
    };
    assert_eq!(open(), "");
    click(&Connection::connect_to_env().unwrap());
    let link = open();
    assert!(portal::loom_portal_open_file(c"/dev/null".into(), false));
    let file = tokens.recv_timeout(PATIENCE).unwrap();
    assert!(portal::loom_portal_show_items(c"file:///dev/null".into()));
    let folder = tokens.recv_timeout(PATIENCE).unwrap();
    assert!(!link.is_empty() && link != file && file != folder && folder != link);

    leave();
    tell(&RAISE);
    assert!(!is_raised(MOMENT));

    let alert = |member: &str, id: u32, text: &str| server.emit_signal(None::<&str>, "/org/freedesktop/Notifications", NOTIFICATIONS, member, &(id, text)).unwrap();
    alert("ActivationToken", 8, &link);
    alert("ActionInvoked", 7, "default");
    assert!(!is_raised(MOMENT));
    alert("ActivationToken", 7, &link);
    alert("ActionInvoked", 7, "default");
    assert!(is_raised(PATIENCE));

    leave();
    let item = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    let icon = zbus::blocking::Proxy::new(&server, item, "/StatusNotifierItem", "org.kde.StatusNotifierItem").unwrap();
    icon.call::<_, _, ()>("Activate", &(0, 0)).unwrap();
    assert!(!is_raised(MOMENT));
    icon.call::<_, _, ()>("ProvideXdgActivationToken", &(folder.as_str(),)).unwrap();
    icon.call::<_, _, ()>("Activate", &(0, 0)).unwrap();
    assert!(is_raised(PATIENCE));

    leave();
    activation::clicked("not a token of this compositor");
    tell(&RAISE);
    assert!(!is_raised(MOMENT));
    activation::clicked(&file);
    tell(&RAISE);
    assert!(is_raised(PATIENCE));
}

#[test]
#[ignore = "requires a session bus and a private headless sway with focus_on_window_activation focus, and GPUI_TEST_ISOLATED_DISPLAY=$WAYLAND_DISPLAY"]
fn tokens_raise_this_window_and_go_along_with_links() {
    assert_eq!(env::var("GPUI_TEST_ISOLATED_DISPLAY").unwrap(), env::var("WAYLAND_DISPLAY").unwrap());
    let _guard = media::tests::exclusive();
    run(check);
}

fn run(check: fn()) {
    sway("workspace 1");
    loom_host_attend(attend);
    thread::scope(|scope| {
        let checked = scope.spawn(|| {
            let result = std::panic::catch_unwind(check);
            tell(&QUIT);
            result
        });
        assert!(loom_host_run(c"Activation".into(), 480., 320., frame, mouse, scroll, key));
        checked.join().unwrap().unwrap();
    });
}

fn is_dark() -> bool {
    thread::sleep(MOMENT);
    let connection = Connection::connect_to_env().unwrap();
    let (globals, mut queue) = registry_queue_init::<Screen>(&connection).unwrap();
    let seat: WlSeat = globals.bind(&queue.handle(), 1..=1, ()).unwrap();
    let notifier: ExtIdleNotifierV1 = globals.bind(&queue.handle(), 1..=1, ()).unwrap();
    notifier.get_idle_notification(500, &seat, &queue.handle(), ());
    let mut screen = Screen { is_dark: false };
    queue.roundtrip(&mut screen).unwrap();
    thread::sleep(Duration::from_secs(2));
    queue.roundtrip(&mut screen).unwrap();
    screen.is_dark
}

fn check_screen() {
    let is_open = || Command::new("swaymsg").args(["-q", "[title=^Film$] focus"]).status().unwrap().success();
    assert!(within(PATIENCE, is_open));
    sway("[title=^Activation$] focus");
    assert!(is_dark());
    let (code, call) = awake::hold(String::new());
    assert!(code == 1 && !is_dark());
    sway("[title=^Film$] focus, fullscreen enable");
    assert!(!is_dark());
    awake::release(&call);
    assert!(is_dark());
}

#[test]
#[ignore = "requires wtype and a private headless sway, and GPUI_TEST_ISOLATED_DISPLAY=$WAYLAND_DISPLAY"]
fn a_film_in_its_own_window_keeps_the_screen_on() {
    assert_eq!(env::var("GPUI_TEST_ISOLATED_DISPLAY").unwrap(), env::var("WAYLAND_DISPLAY").unwrap());
    let _guard = media::tests::exclusive();
    let mut keyboard = Command::new("wtype").args(["-s", "120000"]).spawn().unwrap();
    panes::loom_host_open_window(1, c"Film".into(), 200., 200.);
    run(check_screen);
    keyboard.kill().unwrap();
    keyboard.wait().unwrap();
}
