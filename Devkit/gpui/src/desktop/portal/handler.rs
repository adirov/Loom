use super::URI_LIMIT;
use std::{
    ffi::OsStr,
    fs,
    io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
};

const PROGRAM: &str = "/usr/bin/xdg-open";
const SCHEMES: [&str; 3] = ["http:", "https:", "mailto:"];
const PROGRAMS: [&str; 14] =
    ["appimage", "bat", "cmd", "com", "desktop", "exe", "flatpakref", "jar", "jnlp", "lnk", "msi", "pif", "run", "scr"];
const ERRORS: &str = "org.freedesktop.DBus.Error.";

pub fn is_missing(error: &zbus::Error) -> bool {
    let zbus::Error::MethodError(name, ..) = error else { return false };
    name.starts_with("org.freedesktop.systemd1.") || name.as_str().strip_prefix(ERRORS).is_some_and(|name| {
        matches!(name, "ServiceUnknown" | "NameHasNoOwner" | "UnknownObject" | "UnknownInterface" | "UnknownMethod") || name.starts_with("Spawn.")
    })
}

pub fn link(uri: &str) -> Option<&OsStr> {
    let allowed = uri.len() <= URI_LIMIT
        && !uri.chars().any(char::is_control)
        && SCHEMES.iter().any(|scheme| uri.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme)));
    allowed.then(|| OsStr::new(uri))
}

fn starts_a_program(path: &Path) -> bool {
    path.extension().is_some_and(|extension| PROGRAMS.iter().any(|program| extension.eq_ignore_ascii_case(program)))
}

pub fn file(path: &Path, reveal: bool) -> Option<&OsStr> {
    if !path.is_absolute() {
        return None;
    }
    if reveal {
        return path.parent().map(Path::as_os_str);
    }
    let found = fs::metadata(path).ok()?;
    let program = found.is_file()
        && (found.permissions().mode() & 0o111 != 0
            || starts_a_program(path)
            || starts_a_program(&fs::canonicalize(path).ok()?));
    (found.is_dir() || found.is_file() && !program).then(|| path.as_os_str())
}

fn program() -> PathBuf {
    #[cfg(test)]
    if let Some(folder) = std::env::var_os("LOOM_OPEN_FOLDER") {
        return Path::new(&folder).join("bin/xdg-open");
    }
    PROGRAM.into()
}

pub fn open(target: &OsStr, token: Option<&str>) -> bool {
    let mut command = Command::new(program());
    command.arg(target).stdin(Stdio::null());
    if let Some(token) = token {
        command.env("XDG_ACTIVATION_TOKEN", token).env("DESKTOP_STARTUP_ID", token);
    }
    open_with(command, |task| thread::Builder::new().name("loom-xdg-open".into()).spawn(task).map(|_| ()))
}

pub(super) fn open_with(mut command: Command, spawn_waiter: impl FnOnce(Box<dyn FnOnce() + Send + 'static>) -> io::Result<()>) -> bool {
    let (send, recv) = mpsc::channel::<Child>();
    if spawn_waiter(Box::new(move || {
        if let Ok(mut child) = recv.recv() {
            let _ = child.wait();
        }
    }))
    .is_err()
    {
        return false;
    }
    let Ok(child) = command.spawn() else { return false };
    if let Err(err) = send.send(child) {
        let mut child = err.0;
        let _ = child.kill();
        let _ = child.wait();
        return false;
    }
    true
}
