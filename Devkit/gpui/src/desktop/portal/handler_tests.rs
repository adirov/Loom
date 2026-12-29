use super::{PATH, SERVICE, handler, loom_portal_connect, loom_portal_open_file, loom_portal_open_uri};
use safer_ffi::prelude::char_p;
use std::{
    env, fs,
    io::{self, BufRead, BufReader},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};
use zbus::{
    blocking::{Connection, connection::Builder},
    fdo,
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue},
};

const LINK: &str = "https://example.org/a%20b?c=$(id)&d=;e";
const SENTINEL: &str = "mailto:last@example.org";

struct OpenUri(Option<Duration>);

#[zbus::interface(name = "org.freedesktop.portal.OpenURI")]
impl OpenUri {
    #[zbus(name = "OpenURI")]
    fn open_uri(&self, _parent: &str, uri: &str, _options: std::collections::HashMap<&str, OwnedValue>) -> fdo::Result<OwnedObjectPath> {
        if uri.ends_with("refused") {
            return Err(fdo::Error::AccessDenied("refused".into()));
        }
        if let Some(delay) = self.0 {
            thread::sleep(delay);
        }
        Ok(ObjectPath::from_static_str_unchecked("/request").into())
    }
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.systemd1")]
enum Unit {
    NoSuchUnit(String),
}

struct FailedUnit;

#[zbus::interface(name = "org.freedesktop.portal.OpenURI")]
impl FailedUnit {
    #[zbus(name = "OpenURI")]
    fn open_uri(&self, _parent: &str, _uri: &str, _options: std::collections::HashMap<&str, OwnedValue>) -> Result<OwnedObjectPath, Unit> {
        Err(Unit::NoSuchUnit("no unit".into()))
    }
}

struct Screenshot;

#[zbus::interface(name = "org.freedesktop.portal.Screenshot")]
impl Screenshot {
    fn pick_color(&self) {}
}

struct Session {
    folder: PathBuf,
    opened: Receiver<String>,
}

extern "C" fn event(_: u32, _: u32, _: u32, _: char_p::Raw) {}

extern "C" fn located(_: char_p::Raw, _: super::LoomLocation) {}

fn session(test: &str, program: bool) -> Option<Session> {
    let Some(folder) = env::var_os("LOOM_OPEN_FOLDER") else {
        let folder = env::temp_dir().join(format!("loom-open-{}-{test}", std::process::id()));
        fs::create_dir_all(folder.join("bin")).unwrap();
        if program {
            let path = folder.join("bin/xdg-open");
            fs::write(&path, "#!/bin/sh\nprintf '%s %s\\n' \"$#\" \"$1\" > \"$LOOM_OPEN_FOLDER/opened\"\n").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(Command::new("/usr/bin/mkfifo").arg(folder.join("opened")).status().unwrap().success());
        let (_, module) = module_path!().split_once("::").unwrap();
        let status = Command::new("/usr/bin/dbus-run-session")
            .args(["--dbus-daemon=/usr/bin/dbus-daemon", "--"])
            .arg(env::current_exe().unwrap())
            .args(["--ignored", "--exact"])
            .arg(format!("{module}::{test}"))
            .current_dir(&folder)
            .env("PATH", folder.join("bin"))
            .env("LOOM_OPEN_FOLDER", &folder)
            .status()
            .unwrap();
        fs::remove_dir_all(&folder).unwrap();
        assert!(status.success());
        return None;
    };
    let folder = PathBuf::from(folder);
    let (tx, opened) = mpsc::channel();
    let pipe = folder.join("opened");
    thread::spawn(move || {
        loop {
            for line in BufReader::new(fs::File::open(&pipe).unwrap()).lines() {
                if tx.send(line.unwrap()).is_err() {
                    return;
                }
            }
        }
    });
    Some(Session { folder, opened })
}

impl Session {
    fn next(&self) -> String {
        self.opened.recv_timeout(Duration::from_secs(20)).expect("xdg-open was not started")
    }

    fn nothing_before_the_sentinel(&self) {
        assert!(handler::open(SENTINEL.as_ref(), None));
        assert_eq!(self.next(), format!("1 {SENTINEL}"));
    }
}

fn open_uri(uri: &str) -> bool {
    loom_portal_open_uri(char_p::new(uri).as_ref())
}

fn open_file(path: impl AsRef<Path>, reveal: bool) -> bool {
    loom_portal_open_file(char_p::new(path.as_ref().to_str().unwrap()).as_ref(), reveal)
}

fn write(path: &Path, mode: u32) {
    fs::write(path, "[Desktop Entry]\n").unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn serve(portal: OpenUri) -> Connection {
    Builder::session().unwrap().name(SERVICE).unwrap().serve_at(PATH, portal).unwrap().build().unwrap()
}

#[test]
fn only_links_and_documents_pass() {
    for link in [LINK, "HTTP://example.org", SENTINEL] {
        assert_eq!(handler::link(link), Some(link.as_ref()));
    }
    let long = format!("https://example.org/{}", "a".repeat(super::URI_LIMIT));
    for link in ["", "-", "--help", "-https://example.org", " https://example.org", "file:///etc/passwd", "javascript:alert(1)", "tel:+100", "https", "https://a\nb", &long] {
        assert_eq!(handler::link(link), None, "{link}");
    }
    let folder = env::temp_dir().join(format!("loom-open-kinds-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    for (name, passes) in [("photo.jpg", true), ("notes", true), ("Game.JAR", false), ("setup.exe", false), ("Entry.desktop", false), ("Tool.AppImage", false)] {
        let file = folder.join(name);
        write(&file, 0o644);
        assert_eq!(handler::file(&file, false).is_some(), passes, "{name}");
        assert_eq!(handler::file(&file, true), Some(folder.as_os_str()));
    }
    for path in ["-photo.jpg", "photo.jpg", "file:///etc/passwd", "/dev/null", "/nowhere/photo.jpg"] {
        assert_eq!(handler::file(Path::new(path), false), None, "{path}");
    }
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
#[ignore = "requires dbus-run-session"]
fn without_a_portal_links_and_files_go_to_xdg_open() {
    let Some(session) = session("without_a_portal_links_and_files_go_to_xdg_open", true) else { return };
    assert!(loom_portal_connect(event, located));
    for link in [LINK, "HTTP://example.org", "mailto:a@example.org"] {
        assert!(open_uri(link), "{link}");
        assert_eq!(session.next(), format!("1 {link}"));
    }
    let file = session.folder.join("a photo.jpg");
    write(&file, 0o644);
    assert!(open_file(&file, false));
    assert_eq!(session.next(), format!("1 {}", file.display()));
    assert!(open_file(&session.folder, false));
    assert_eq!(session.next(), format!("1 {}", session.folder.display()));
    assert!(open_file(&file, true));
    assert_eq!(session.next(), format!("1 {}", session.folder.display()));
}

#[test]
#[ignore = "requires dbus-run-session"]
fn other_schemes_are_not_handed_over() {
    let Some(session) = session("other_schemes_are_not_handed_over", true) else { return };
    assert!(loom_portal_connect(event, located));
    for link in ["--help", "-https://example.org", "file:///etc/passwd", "javascript:alert(1)", "smb://host/share", "https://a\nb", "example.org"] {
        assert!(!open_uri(link), "{link}");
    }
    session.nothing_before_the_sentinel();
}

#[test]
#[ignore = "requires dbus-run-session"]
fn a_path_that_begins_with_a_dash_is_not_opened() {
    let Some(session) = session("a_path_that_begins_with_a_dash_is_not_opened", true) else { return };
    assert!(loom_portal_connect(event, located));
    write(&session.folder.join("-photo.jpg"), 0o644);
    assert!(!open_file("-photo.jpg", false));
    assert!(!open_file("-photo.jpg", true));
    session.nothing_before_the_sentinel();
}

#[test]
#[ignore = "requires dbus-run-session"]
fn a_desktop_entry_is_not_opened() {
    let Some(session) = session("a_desktop_entry_is_not_opened", true) else { return };
    assert!(loom_portal_connect(event, located));
    let entry = session.folder.join("Invoice.DeskTop");
    write(&entry, 0o644);
    let link = session.folder.join("photo.jpg");
    symlink(&entry, &link).unwrap();
    assert!(!open_file(&entry, false));
    assert!(!open_file(&link, false));
    session.nothing_before_the_sentinel();
}

#[test]
#[ignore = "requires dbus-run-session"]
fn a_file_with_the_execute_bit_is_not_opened() {
    let Some(session) = session("a_file_with_the_execute_bit_is_not_opened", true) else { return };
    assert!(loom_portal_connect(event, located));
    for (name, mode) in [("owner.sh", 0o744), ("group", 0o654), ("others.txt", 0o645)] {
        let file = session.folder.join(name);
        write(&file, mode);
        assert!(!open_file(&file, false), "{name}");
    }
    session.nothing_before_the_sentinel();
}

#[test]
#[ignore = "requires dbus-run-session"]
fn without_xdg_open_the_opening_fails_as_before() {
    let Some(_session) = session("without_xdg_open_the_opening_fails_as_before", false) else { return };
    assert!(loom_portal_connect(event, located));
    assert!(!open_uri(LINK));
}

#[test]
#[ignore = "requires dbus-run-session"]
fn the_finished_program_is_collected() {
    let Some(session) = session("the_finished_program_is_collected", true) else { return };
    assert!(loom_portal_connect(event, located));
    assert!(open_uri(LINK));
    session.next();
    let children = || {
        fs::read_dir("/proc/self/task")
            .unwrap()
            .filter_map(|task| fs::read_to_string(task.ok()?.path().join("children")).ok())
            .collect::<String>()
    };
    for _ in 0..200 {
        if children().trim().is_empty() {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("a child is left: {}", children());
}

#[test]
#[ignore = "requires dbus-run-session"]
fn a_portal_without_open_uri_leaves_it_to_xdg_open() {
    let Some(session) = session("a_portal_without_open_uri_leaves_it_to_xdg_open", true) else { return };
    let _portal = Builder::session().unwrap().name(SERVICE).unwrap().serve_at(PATH, Screenshot).unwrap().build().unwrap();
    assert!(loom_portal_connect(event, located));
    assert!(open_uri(LINK));
    assert_eq!(session.next(), format!("1 {LINK}"));
}

#[test]
#[ignore = "requires dbus-run-session"]
fn a_portal_that_answers_or_refuses_keeps_the_link() {
    let Some(session) = session("a_portal_that_answers_or_refuses_keeps_the_link", true) else { return };
    let _portal = serve(OpenUri(None));
    assert!(loom_portal_connect(event, located));
    assert!(open_uri(LINK));
    assert!(!open_uri("https://example.org/refused"));
    session.nothing_before_the_sentinel();
}

#[test]
#[ignore = "requires dbus-run-session"]
fn a_late_portal_does_not_open_the_link_twice() {
    let Some(session) = session("a_late_portal_does_not_open_the_link_twice", true) else { return };
    let _portal = serve(OpenUri(Some(Duration::from_secs(5))));
    assert!(loom_portal_connect(event, located));
    assert!(!open_uri(LINK));
    session.nothing_before_the_sentinel();
}

#[test]
fn failed_waiter_spawn_does_not_leak_or_claim_success() {
    let before = thread_children();
    let mut command = Command::new("/bin/sleep");
    command.arg("5");
    let opened = handler::open_with(command, |_| Err(io::Error::other("no thread")));
    let after = thread_children();
    assert!(!opened, "expected open_with to return false; leftover children: {after:?}");
    assert_eq!(after, before);
}

#[test]
fn dropped_waiter_kills_and_reaps_child() {
    let before = thread_children();
    let mut command = Command::new("/bin/sleep");
    command.arg("5");
    let opened = handler::open_with(command, |_| Ok(()));
    let after = thread_children();
    assert!(!opened, "expected open_with to return false; leftover children: {after:?}");
    assert_eq!(after, before);
}

fn thread_children() -> Vec<String> {
    fs::read_to_string("/proc/thread-self/children")
        .unwrap()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

#[test]
#[ignore = "requires dbus-run-session"]
fn a_portal_that_systemd_cannot_start_leaves_it_to_xdg_open() {
    let Some(session) = session("a_portal_that_systemd_cannot_start_leaves_it_to_xdg_open", true) else { return };
    let _portal = Builder::session().unwrap().name(SERVICE).unwrap().serve_at(PATH, FailedUnit).unwrap().build().unwrap();
    assert!(loom_portal_connect(event, located));
    assert!(open_uri(LINK));
    assert_eq!(session.next(), format!("1 {LINK}"));
}
