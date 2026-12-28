use super::window::mask;
use gpui::Modifiers;
use loom_win32_shell::web::{Area, Client, Event, Navigation, Options, Page, Reply, Response, available};
use safer_ffi::prelude::*;
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::Duration,
};
use winsafe::{GetKeyState, co};

const COMMITTED: u32 = 0;
const COMPLETED: u32 = 1;
const DOWNLOAD: u32 = 2;
const ADDRESS: u32 = 3;
const TITLE: u32 = 4;
const HISTORY: u32 = 5;
const MESSAGE: u32 = 6;
const WINDOW: u32 = 7;
const DIALOG: u32 = 8;
const PERMISSION: u32 = 9;
const RESOURCE: u32 = 10;
const ANSWER: u32 = 11;
const CLOSED: u32 = 12;
const CRASHED: u32 = 13;
const FOCUSED: u32 = 14;
const LEFT: u32 = 15;
const PRESSED: u32 = 16;
const USER: u32 = 1;
const REDIRECT: u32 = 2;
const BODY: u32 = 4;
const FRAME: u32 = 8;
const PATIENCE: Duration = Duration::from_secs(5);

type Allows = extern "C" fn(u32, u64, i32, u32, char_p::Raw) -> bool;
type Takes = extern "C" fn(u32, u32, u32) -> bool;
type Receive = extern "C" fn(u32, u32, u64, i32, char_p::Raw, char_p::Raw);

enum Waiting {
    Dialog(Reply<bool>),
    Permission(Reply<Option<bool>>),
    Resource(Reply<Option<Response>>),
}

thread_local! {
    static HOOKS: Cell<Option<(Allows, Takes, Receive)>> = const { Cell::new(None) };
    static PAGES: RefCell<HashMap<u32, Rc<Page>>> = RefCell::default();
    static SPARE: RefCell<Option<(Owner, Rc<Page>)>> = RefCell::default();
    static WAITING: RefCell<HashMap<(u32, u64), Waiting>> = RefCell::default();
    static TICKET: Cell<u64> = const { Cell::new(0) };
}

fn text(value: String) -> char_p::Box {
    char_p::Box::try_from(value).unwrap_or_else(|error| {
        let value: String = error.0.into();
        char_p::Box::try_from(value.replace('\0', "")).unwrap_or_else(|_| c!("").to_owned())
    })
}

fn send(id: u32, kind: u32, number: u64, value: i32, first: String, second: String) {
    if let Some((_, _, receive)) = HOOKS.get() {
        let (first, second) = (text(first), text(second));
        receive(id, kind, number, value, first.as_ref().into(), second.as_ref().into());
    }
}

struct Bridge(u32);

impl Bridge {
    fn ask(&self, kind: u32, value: i32, text: String, reply: Waiting) {
        let ticket = TICKET.get() + 1;
        TICKET.set(ticket);
        WAITING.with_borrow_mut(|waiting| waiting.insert((self.0, ticket), reply));
        send(self.0, kind, ticket, value, text, String::new());
    }
}

impl Client for Bridge {
    fn allows(&self, navigation: Navigation) -> bool {
        let Some((allows, _, _)) = HOOKS.get() else { return false };
        let flags = [(navigation.user, USER), (navigation.redirect, REDIRECT), (navigation.body, BODY), (navigation.frame, FRAME)];
        let flags = flags.iter().filter(|(set, _)| *set).map(|(_, flag)| flag).sum();
        let url = text(navigation.url);
        allows(self.0, navigation.id, navigation.kind, flags, url.as_ref().into())
    }

    fn takes(&self, key: u32, repeats: bool) -> bool {
        let Some((_, takes, _)) = HOOKS.get() else { return false };
        let [control, alt, shift] = [co::VK::CONTROL, co::VK::MENU, co::VK::SHIFT].map(|key| GetKeyState(key).0);
        takes(self.0, key, mask(Modifiers { control, alt, shift, ..Default::default() }) | u32::from(repeats) << 5)
    }

    fn receive(&self, event: Event) {
        let none = String::new();
        match event {
            Event::Committed(navigation) => send(self.0, COMMITTED, navigation, 0, none.clone(), none),
            Event::Completed(navigation, status) => send(self.0, COMPLETED, navigation, status.unwrap_or(-1), none.clone(), none),
            Event::Download => send(self.0, DOWNLOAD, 0, 0, none.clone(), none),
            Event::Address(url) => send(self.0, ADDRESS, 0, 0, url, none),
            Event::Title(title) => send(self.0, TITLE, 0, 0, title, none),
            Event::History(back) => send(self.0, HISTORY, 0, back.into(), none.clone(), none),
            Event::Message { text, source, main } => send(self.0, MESSAGE, 0, main.into(), text, source),
            Event::Window { url, user } => send(self.0, WINDOW, 0, user.into(), url, none),
            Event::Dialog { kind, text, reply } => self.ask(DIALOG, kind, text, Waiting::Dialog(reply)),
            Event::Permission { kind, reply } => self.ask(PERMISSION, kind, none, Waiting::Permission(reply)),
            Event::Resource { url, reply } => self.ask(RESOURCE, 0, url, Waiting::Resource(reply)),
            Event::Closed => send(self.0, CLOSED, 0, 0, none.clone(), none),
            Event::Crashed { ended } => send(self.0, CRASHED, 0, ended.into(), none.clone(), none),
            Event::Focused(focused) => send(self.0, FOCUSED, 0, focused.into(), none.clone(), none),
            Event::Left { back } => send(self.0, LEFT, 0, back.into(), none.clone(), none),
            Event::Pressed { button, x, y } => {
                let place = u64::from(x as u32) << 32 | u64::from(y as u32);
                send(self.0, PRESSED, place, button, none.clone(), none);
            }
        }
    }
}

#[derive(Clone, Default)]
struct Owner(Rc<OnceCell<Bridge>>);

impl Client for Owner {
    fn allows(&self, navigation: Navigation) -> bool {
        self.0.get().is_some_and(|bridge| bridge.allows(navigation))
    }

    fn takes(&self, key: u32, repeats: bool) -> bool {
        self.0.get().is_some_and(|bridge| bridge.takes(key, repeats))
    }

    fn receive(&self, event: Event) {
        if let Some(bridge) = self.0.get() {
            bridge.receive(event);
        }
    }
}

fn open(options: Options) -> Option<(Owner, Rc<Page>)> {
    let spare = SPARE.with_borrow_mut(|spare| spare.take_if(|(_, page)| page.take(&options)));
    spare.or_else(|| {
        let owner = Owner::default();
        let page = Page::open(options, Box::new(owner.clone())).ok()?;
        Some((owner, page))
    })
}

fn page(id: u32) -> Option<Rc<Page>> {
    PAGES.with_borrow(|pages| pages.get(&id).cloned())
}

fn pages() -> Vec<Rc<Page>> {
    PAGES.with_borrow(|pages| pages.values().cloned().collect())
}

pub fn moved() {
    pages().iter().for_each(|page| page.moved());
}

pub fn seen(window: u64, seen: bool) {
    pages().iter().for_each(|page| page.seen(window, seen));
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WebArea {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl From<WebArea> for Area {
    fn from(area: WebArea) -> Self {
        Self { x: area.x, y: area.y, width: area.width, height: area.height }
    }
}

#[ffi_export]
pub fn loom_web_available() -> bool {
    available()
}

#[ffi_export]
pub fn loom_web_observe(
    allows: extern "C" fn(u32, u64, i32, u32, char_p::Raw) -> bool,
    takes: extern "C" fn(u32, u32, u32) -> bool,
    receive: extern "C" fn(u32, u32, u64, i32, char_p::Raw, char_p::Raw),
) {
    HOOKS.set(Some((allows, takes, receive)));
}

#[ffi_export]
pub fn loom_web_open(
    id: u32,
    folder: char_p::Ref<'_>,
    profile: char_p::Ref<'_>,
    schemes: char_p::Ref<'_>,
    private: bool,
    inspectable: bool,
    transparent: bool,
) -> bool {
    let options = Options {
        folder: folder.to_string(),
        profile: profile.to_string(),
        private,
        inspectable,
        transparent,
        schemes: schemes.to_str().split_whitespace().map(str::to_owned).collect(),
    };
    let Some((owner, page)) = open(options) else { return false };
    PAGES.with_borrow_mut(|pages| pages.insert(id, page));
    owner.0.set(Bridge(id)).is_ok()
}

#[ffi_export]
pub fn loom_web_add_script(id: u32, source: char_p::Ref<'_>) {
    if let Some(page) = page(id) {
        page.add_script(source.to_str());
    }
}

#[ffi_export]
pub fn loom_web_navigate(id: u32, url: char_p::Ref<'_>) {
    if let Some(page) = page(id) {
        page.navigate(url.to_str());
    }
}

#[ffi_export]
pub fn loom_web_reload(id: u32) {
    if let Some(page) = page(id) {
        page.reload();
    }
}

#[ffi_export]
pub fn loom_web_stop(id: u32) {
    if let Some(page) = page(id) {
        page.stop();
    }
}

#[ffi_export]
pub fn loom_web_call(id: u32, ticket: u64, method: char_p::Ref<'_>, parameters: char_p::Ref<'_>) {
    if let Some(page) = page(id) {
        page.call(method.to_str(), parameters.to_str(), move |answer| {
            let known = answer.is_some();
            send(id, ANSWER, ticket, known.into(), answer.unwrap_or_default(), String::new());
        });
    }
}

#[ffi_export]
pub fn loom_web_set_background(id: u32, red: u8, green: u8, blue: u8) {
    if let Some(page) = page(id) {
        page.set_background(red, green, blue);
    }
}

#[ffi_export]
pub fn loom_web_place(id: u32, window: u64, area: WebArea, clip: WebArea, scale: f64, covers: c_slice::Ref<'_, WebArea>, reachable: bool, is_dark: bool) {
    if let Some(page) = page(id) {
        let covers: Vec<Area> = covers.iter().map(|&cover| cover.into()).collect();
        page.dress(is_dark);
        page.place(window, area.into(), clip.into(), scale, &covers, reachable);
    }
}

#[ffi_export]
pub fn loom_web_focus(id: u32, step: i32) {
    if let Some(page) = page(id) {
        page.focus(step);
    }
}

#[ffi_export]
pub fn loom_web_unfocus(id: u32) {
    if let Some(page) = page(id) {
        page.unfocus();
    }
}

#[ffi_export]
pub fn loom_web_hide(id: u32) {
    if let Some(page) = page(id) {
        page.hide();
    }
}

#[ffi_export]
pub fn loom_web_answer(id: u32, ticket: u64, answer: i32) {
    match WAITING.with_borrow_mut(|waiting| waiting.remove(&(id, ticket))) {
        Some(Waiting::Dialog(reply)) => reply(answer > 0),
        Some(Waiting::Permission(reply)) => reply((answer >= 0).then_some(answer > 0)),
        Some(Waiting::Resource(reply)) => reply(None),
        None => {}
    }
}

#[ffi_export]
pub fn loom_web_respond(id: u32, ticket: u64, status: i32, headers: char_p::Ref<'_>, body: c_slice::Ref<'_, u8>) {
    if let Some(Waiting::Resource(reply)) = WAITING.with_borrow_mut(|waiting| waiting.remove(&(id, ticket))) {
        let headers = headers.to_str().lines().filter_map(|line| line.split_once(':'));
        let headers = headers.map(|(name, value)| (name.to_owned(), value.trim().to_owned())).collect();
        reply(Some(Response { status, headers, body: body.to_vec() }));
    }
}

#[ffi_export]
pub fn loom_web_close(id: u32) {
    let page = PAGES.with_borrow_mut(|pages| pages.remove(&id));
    if let Some(page) = page {
        page.close();
    }
    let waiting: Vec<Waiting> = WAITING.with_borrow_mut(|waiting| waiting.extract_if(|(page, _), _| *page == id).map(|(_, reply)| reply).collect());
    drop(waiting);
}

#[ffi_export]
pub fn loom_web_clear_cache(folder: char_p::Ref<'_>) {
    let spare = open(Options { folder: folder.to_string(), transparent: true, ..Default::default() });
    if let Some((_, page)) = &spare {
        page.clear_cache();
        page.keep_for(PATIENCE);
    }
    drop(SPARE.replace(spare));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{panes, processes, window::screen, window_handle::loom_window_handle};
    use futures::channel::oneshot;
    use gpui::{AsyncApp, Bounds, WindowBounds, WindowOptions, point, px, size};
    use std::{fs, thread, time::Duration};
    use winsafe::{HWND, HwndPlace, POINT, SIZE, co};

    const PAGE: u32 = 900;
    const INSET: i32 = 10;

    fn place(window: &HWND, is_dark: bool) {
        let area = WebArea { x: INSET, y: INSET, width: 300, height: 200 };
        loom_web_place(PAGE, window.ptr() as u64, area, area, f64::from(window.GetDpiForWindow()) / 96., [area; 0][..].into(), true, is_dark);
    }

    async fn knows_its_place(window: &HWND, cx: &mut AsyncApp) -> bool {
        let Ok(corner) = window.ClientToScreen(POINT::with(INSET, INSET)) else { return false };
        finds(&format!("Math.hypot(screenX*devicePixelRatio-{},screenY*devicePixelRatio-{})<3", corner.x, corner.y), cx).await
    }

    async fn finds(truth: &str, cx: &mut AsyncApp) -> bool {
        for _ in 0..50 {
            let (send, receive) = oneshot::channel();
            let Some(page) = page(PAGE) else { return false };
            page.call("Runtime.evaluate", &format!("{{\"expression\":\"{truth}\"}}"), move |answer| {
                let _ = send.send(answer);
            });
            if receive.await.ok().flatten().is_some_and(|answer| answer.contains("true")) {
                return true;
            }
            cx.background_executor().timer(Duration::from_millis(100)).await;
        }
        false
    }

    fn in_a_window<T: 'static>(name: &str, follows: bool, check: impl AsyncFnOnce(HWND, &mut AsyncApp) -> T + 'static) -> Option<T> {
        let folder = std::env::temp_dir().join(format!("loom_web_{name}_{}", std::process::id()));
        let name = char_p::Box::try_from(folder.to_string_lossy().into_owned()).unwrap();
        let known = Rc::new(Cell::new(None));
        let found = known.clone();
        gpui_platform::application().run(move |cx| {
            let bounds = Bounds::new(point(px(100.), px(100.)), size(px(600.), px(400.)));
            let options = WindowOptions { show: false, focus: false, window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
            let opened = cx.open_window(options, screen);
            cx.spawn(async move |cx| {
                let opened = opened.await.is_ok();
                let handle = loom_window_handle(panes::current());
                if let Some(window) = processes::find(handle).filter(|_| opened) {
                    if follows {
                        loom_web_clear_cache(name.as_ref());
                    }
                    let spare = SPARE.with_borrow(|spare| spare.as_ref().map(|(_, page)| Rc::as_ptr(page)));
                    loom_web_open(PAGE, name.as_ref(), c"".into(), c"".into(), !follows, false, follows);
                    let is_taken = spare.is_some() && spare == page(PAGE).map(|page| Rc::as_ptr(&page));
                    place(&window, false);
                    found.set(Some(check(window, cx).await).filter(|_| is_taken == follows));
                    loom_web_close(PAGE);
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        for _ in 0..50 {
            if fs::remove_dir_all(&folder).is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        known.take()
    }

    #[test]
    fn a_page_opens_in_the_one_that_cleared_the_cache() {
        thread_local!(static TITLES: RefCell<Vec<u32>> = RefCell::default());
        extern "C" fn allows(_: u32, _: u64, _: i32, _: u32, _: char_p::Raw) -> bool {
            true
        }
        extern "C" fn takes(_: u32, _: u32, _: u32) -> bool {
            false
        }
        extern "C" fn receive(id: u32, kind: u32, _: u64, _: i32, _: char_p::Raw, _: char_p::Raw) {
            if kind == TITLE {
                TITLES.with_borrow_mut(|titles| titles.push(id));
            }
        }
        if available() {
            let known = in_a_window("follows", true, async |window, cx| {
                loom_web_observe(allows, takes, receive);
                loom_web_navigate(PAGE, c"data:text/html,<title>new</title>".into());
                let is_shown = finds("document.title=='new'", cx).await && knows_its_place(&window, cx).await;
                (is_shown, TITLES.take().contains(&PAGE))
            });
            assert_eq!(known, Some((true, true)));
        }
    }

    #[test]
    fn a_page_learns_that_its_window_moved() {
        if available() {
            let known = in_a_window("moved", false, async |window, cx| {
                let before = knows_its_place(&window, cx).await;
                let flags = co::SWP::NOSIZE | co::SWP::NOACTIVATE | co::SWP::NOZORDER;
                let moved = window.SetWindowPos(HwndPlace::None, POINT::with(400, 250), SIZE::default(), flags).is_ok();
                (before, moved && knows_its_place(&window, cx).await)
            });
            assert_eq!(known, Some((true, true)));
        }
    }

    #[test]
    fn a_page_is_dark_when_the_app_is_dark() {
        let looks = [true, false, true];
        for (name, is_shared) in [("private", false), ("shared", true)].into_iter().filter(|_| available()) {
            let known = in_a_window(name, is_shared, async move |window, cx| {
                let mut known = Vec::new();
                for is_dark in looks {
                    place(&window, is_dark);
                    known.push(finds(&format!("matchMedia('(prefers-color-scheme:dark)').matches=={is_dark}"), cx).await);
                }
                known
            });
            assert_eq!(known, Some(vec![true; looks.len()]), "{name}");
        }
    }

    #[test]
    fn a_page_rests_while_its_window_cannot_be_seen() {
        if available() {
            let states = [(co::SW::SHOWNOACTIVATE, false), (co::SW::SHOWMINNOACTIVE, true), (co::SW::SHOWNOACTIVATE, false), (co::SW::HIDE, true), (co::SW::SHOWNA, false)];
            let known = in_a_window("rests", false, async move |window, cx| {
                let mut known = Vec::new();
                for (state, rests) in states {
                    window.ShowWindow(state);
                    known.push(finds(&format!("document.hidden=={rests}"), cx).await);
                }
                known
            });
            assert_eq!(known, Some(vec![true; states.len()]));
        }
    }
}
