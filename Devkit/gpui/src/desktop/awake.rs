use super::activation;
use std::sync::{Mutex, MutexGuard, PoisonError};
use x11rb::{protocol::screensaver::ConnectionExt as _, rust_connection::RustConnection};

struct Holds {
    count: u64,
    held: Vec<(String, Option<RustConnection>)>,
}

impl Holds {
    fn keep(&mut self, keeps: impl Fn(&str) -> bool) {
        self.held.retain(|(handle, _)| keeps(handle));
        activation::keep_awake(!self.held.is_empty());
    }
}

static HOLDS: Mutex<Holds> = Mutex::new(Holds { count: 0, held: Vec::new() });

fn lock() -> MutexGuard<'static, Holds> {
    HOLDS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn suspend() -> Option<RustConnection> {
    let (connection, _) = RustConnection::connect(None).ok()?;
    connection.screensaver_query_version(1, 1).ok()?.reply().ok()?;
    connection.screensaver_suspend(1).ok()?.check().ok()?;
    Some(connection)
}

pub fn hold(portal: String) -> (u32, String) {
    let mut holds = lock();
    let screen = match activation::keep_awake(true) {
        None => suspend().map(Some),
        Some(held) => held.then_some(None),
    };
    let Some(screen) = screen else { return (u32::from(!portal.is_empty()), portal) };
    holds.count += 1;
    let handle = if portal.is_empty() { format!("/loom/awake/{}", holds.count) } else { portal };
    holds.held.push((handle.clone(), screen));
    (1, handle)
}

pub fn release(handle: &str) {
    lock().keep(|held| held != handle);
}

pub fn release_all() {
    lock().keep(|_| false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, thread, time::Duration};
    use x11rb::{
        connection::Connection as _,
        protocol::{
            screensaver::State,
            xproto::{Blanking, ConnectionExt as _, Exposures, ScreenSaver},
        },
    };

    #[test]
    #[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
    fn the_screen_stays_on_until_the_last_hold_ends() {
        assert_eq!(env::var("GPUI_TEST_ISOLATED_DISPLAY").unwrap(), env::var("DISPLAY").unwrap());
        let (connection, index) = RustConnection::connect(None).unwrap();
        let root = connection.setup().roots[index].root;
        connection.set_screen_saver(1, 0, Blanking::PREFERRED, Exposures::ALLOWED).unwrap().check().unwrap();
        let is_dark = || {
            thread::sleep(Duration::from_secs(3));
            connection.screensaver_query_info(root).unwrap().reply().unwrap().state == u8::from(State::ON)
        };
        let wake = || connection.force_screen_saver(ScreenSaver::RESET).unwrap().check().unwrap();
        assert!(is_dark());
        wake();
        let request = "/org/freedesktop/portal/desktop/request/1_2/tg";
        let ((code, film), call) = (hold(String::new()), hold(request.into()));
        assert!(code == 1 && film != request && call == (1, request.into()));
        assert!(!is_dark());
        release(&film);
        assert!(!is_dark());
        release(request);
        assert!(is_dark());
        wake();
        assert_eq!(hold(String::new()).0, 1);
        assert!(!is_dark());
        release_all();
        assert!(is_dark());
    }
}
