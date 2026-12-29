use super::{stay, taskbar, window_icon::square};
use gpui::App;
use image::{Rgba, Rgba32FImage, RgbaImage, buffer::ConvertBuffer};
use safer_ffi::prelude::*;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    io::Cursor,
    path::{Component, Path, PathBuf},
    sync::{
        Mutex, MutexGuard, PoisonError,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use winsafe::{
    AnyResult, AtomStr, BmpPtrStr, CoInitializeEx, GetSystemMetricsForDpi, HBITMAP, HIMAGELIST, HINSTANCE, HMENU, HPROCESS, HWND, IdIdiStr, IdMenu, NOTIFYICONDATA, POINT,
    RegisterWindowMessage, SIZE, Shell_NotifyIcon, SysResult, co,
    guard::DestroyIconGuard,
    gui::{WindowMain, WindowMainOpts},
    prelude::*,
};

type Event = extern "C" fn(u32, u32, u32);
type Work = Box<dyn FnOnce(&HWND) + Send>;

const ACTIVATED: u32 = 1;
const SECONDARY: u32 = 2;
const COMMAND: u32 = 3;
const TASKBAR: u32 = 4;
const LOST: u32 = 5;

const CHECKED: u32 = 1;
const DISABLED: u32 = 2;
const SEPARATOR: u32 = 4;

const CLASS: &str = "LoomTrayHost";
const SHELL: &str = "Shell_TrayWnd";
const CALLBACK: co::WM = co::WM::APP;
const VERSION: u32 = 4;
const SELECT: u32 = 0x400;
const KEY_SELECT: u32 = 0x401;
const RETRY: usize = 1;
const RETRY_INTERVAL: u32 = 1000;
const REPEAT: Duration = Duration::from_millis(100);
const WAIT: Duration = Duration::from_secs(5);
const TOOLTIP_UNITS: usize = 127;
const ENTRY_LIMIT: usize = 512;
const DEPTH_LIMIT: u32 = 8;
const FILE_LIMIT: u64 = 4 << 20;
const SIDE_LIMIT: u32 = 1024;
const BASE_ICON: u32 = 16;
const BASE_DPI: u32 = 96;

static HOST: Mutex<Option<Sender<Work>>> = Mutex::new(None);
static EVENT: Mutex<Option<Event>> = Mutex::new(None);
static STAGED: Mutex<Staged> = Mutex::new(Staged::new());

thread_local! {
    static TRAY: RefCell<Tray> = RefCell::new(Tray::default());
}

fn lock<T>(mutex: &'static Mutex<T>) -> MutexGuard<'static, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn emit(kind: u32, id: u32, code: u32) {
    let event = *lock(&EVENT);
    if let Some(event) = event {
        event(kind, id, code);
    }
}

fn tooltip(text: &str) -> String {
    let mut units = 0;
    text.chars()
        .filter(|character| *character != '\0')
        .take_while(|character| {
            units += character.len_utf16();
            units <= TOOLTIP_UNITS
        })
        .collect()
}

fn label(text: &str) -> String {
    let mut label = String::new();
    for character in text.chars().filter(|character| *character != '\0') {
        match character {
            '&' => label.push_str("&&"),
            '\t' | '\n' | '\r' => label.push(' '),
            other => label.push(other),
        }
    }
    label
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    depth: u32,
    command: u32,
    flags: u32,
    title: String,
}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Separator,
    Leaf { local: u16, title: String, checked: bool, enabled: bool },
    Branch { title: String, checked: bool, enabled: bool, children: Vec<Node> },
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Layout {
    nodes: Vec<Node>,
    commands: Vec<u32>,
}

impl Layout {
    fn new(entries: &[Entry]) -> Layout {
        let entries = &entries[..entries.len().min(ENTRY_LIMIT)];
        let mut layout = Layout::default();
        let mut at = 0;
        layout.nodes = layout.level(entries, &mut at, 0);
        layout
    }

    fn level(&mut self, entries: &[Entry], at: &mut usize, depth: u32) -> Vec<Node> {
        let mut nodes = Vec::new();
        while let Some(entry) = entries.get(*at) {
            if entry.depth < depth {
                break;
            }
            *at += 1;
            if entry.flags & SEPARATOR != 0 {
                nodes.push(Node::Separator);
                continue;
            }
            let (title, checked, enabled) = (label(&entry.title), entry.flags & CHECKED != 0, entry.flags & DISABLED == 0);
            let has_children = entries.get(*at).is_some_and(|next| next.depth > entry.depth);
            if has_children && depth < DEPTH_LIMIT {
                let children = self.level(entries, at, entry.depth.max(depth) + 1);
                nodes.push(Node::Branch { title, checked, enabled, children });
            } else {
                while entries.get(*at).is_some_and(|next| next.depth > entry.depth) {
                    *at += 1;
                }
                let local = if enabled && entry.command != 0 {
                    self.commands.push(entry.command);
                    self.commands.len() as u16
                } else {
                    0
                };
                nodes.push(Node::Leaf { local, title, checked, enabled: enabled && local != 0 });
            }
        }
        nodes
    }

    fn command(&self, local: i32) -> Option<u32> {
        usize::try_from(local).ok().and_then(|local| local.checked_sub(1)).and_then(|index| self.commands.get(index).copied())
    }
}

fn build(nodes: &[Node]) -> SysResult<HMENU> {
    let mut menu = HMENU::CreatePopupMenu()?;
    let filled = fill(&menu, nodes);
    match filled {
        Ok(()) => Ok(menu),
        Err(error) => {
            let _ = menu.DestroyMenu();
            Err(error)
        }
    }
}

fn state(checked: bool, enabled: bool) -> co::MF {
    let mut flags = co::MF::ENABLED;
    if checked {
        flags |= co::MF::CHECKED;
    }
    if !enabled {
        flags |= co::MF::GRAYED;
    }
    flags
}

fn fill(menu: &HMENU, nodes: &[Node]) -> SysResult<()> {
    for node in nodes {
        match node {
            Node::Separator => menu.AppendMenu(co::MF::SEPARATOR, IdMenu::None, BmpPtrStr::None)?,
            Node::Leaf { local, title, checked, enabled } => {
                menu.AppendMenu(co::MF::STRING | state(*checked, *enabled), IdMenu::Id(*local), BmpPtrStr::from_str(title))?
            }
            Node::Branch { title, checked, enabled, children } => {
                let mut child = build(children)?;
                let added = menu.AppendMenu(co::MF::POPUP | state(*checked, *enabled), IdMenu::Menu(&child), BmpPtrStr::from_str(title));
                if added.is_err() {
                    let _ = child.DestroyMenu();
                }
                added?;
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Signal {
    Activate,
    Secondary,
    Menu(i32, i32),
}

fn decode(wparam: usize, lparam: isize) -> Option<(u32, Signal)> {
    let bits = lparam as usize;
    let (message, id) = ((bits & 0xFFFF) as u32, ((bits >> 16) & 0xFFFF) as u32);
    let signal = match message {
        SELECT | KEY_SELECT => Signal::Activate,
        message if message == co::WM::MBUTTONUP.raw() => Signal::Secondary,
        message if message == co::WM::CONTEXTMENU.raw() => Signal::Menu((wparam & 0xFFFF) as u16 as i16 as i32, ((wparam >> 16) & 0xFFFF) as u16 as i16 as i32),
        _ => return None,
    };
    Some((id, signal))
}

#[derive(Default)]
struct Debounce {
    last: HashMap<u32, Instant>,
}

impl Debounce {
    fn accepts(&mut self, id: u32, now: Instant) -> bool {
        let fresh = self.last.get(&id).is_none_or(|last| now.saturating_duration_since(*last) > REPEAT);
        if fresh {
            self.last.insert(id, now);
        }
        fresh
    }
}

fn side(metric: co::SM, base: u32, dpi: u32) -> u32 {
    let dpi = dpi.max(BASE_DPI);
    let from_system = GetSystemMetricsForDpi(metric, dpi).ok().and_then(|side| u32::try_from(side).ok()).filter(|side| *side > 0);
    from_system.unwrap_or((base * dpi).div_ceil(BASE_DPI))
}

pub(super) fn icon_side(dpi: u32) -> u32 {
    side(co::SM::CXSMICON, BASE_ICON, dpi)
}

pub(super) fn large_icon_side(dpi: u32) -> u32 {
    side(co::SM::CXICON, 2 * BASE_ICON, dpi)
}

fn resolve(name: &str, base: Option<&Path>) -> Option<PathBuf> {
    let path = Path::new(name);
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(extension.as_str(), "png" | "ico") || path.components().any(|part| part == Component::ParentDir) {
        return None;
    }
    if path.is_absolute() { Some(path.to_path_buf()) } else { base.map(|base| base.join(path)) }
}

fn decode_image(bytes: &[u8]) -> Option<RgbaImage> {
    let reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let format = reader.format()?;
    let (width, height) = reader.into_dimensions().ok()?;
    if width == 0 || height == 0 || width > SIDE_LIMIT || height > SIDE_LIMIT {
        return None;
    }
    let mut decoder = image::ImageReader::new(Cursor::new(bytes));
    decoder.set_format(format);
    Some(decoder.decode().ok()?.into_rgba8())
}

fn load(path: &Path) -> Option<RgbaImage> {
    if std::fs::metadata(path).ok()?.len() > FILE_LIMIT {
        return None;
    }
    decode_image(&std::fs::read(path).ok()?)
}

pub(super) fn pixels(image: &RgbaImage, side: u32) -> Option<Vec<u8>> {
    let mut image: Rgba32FImage = image.convert();
    for Rgba([colors @ .., alpha]) in image.pixels_mut() {
        *alpha /= 2.;
        colors.iter_mut().for_each(|color| *color *= *alpha);
    }
    let pixels = square(&image, side, |[red, green, blue, alpha]| {
        let [red, green, blue] = [red, green, blue].map(|color| color / alpha.max(f32::MIN_POSITIVE));
        u32::from_be_bytes([2. * alpha, red, green, blue].map(|value| (value * 255.).round() as u8))
    })?;
    Some(pixels.into_iter().flat_map(u32::to_le_bytes).collect())
}

pub(super) fn icon_from(mut bytes: Vec<u8>, side: u32) -> Option<DestroyIconGuard> {
    if bytes.len() != side as usize * side as usize * 4 {
        return None;
    }
    let extent = SIZE::with(side as i32, side as i32);
    let bitmap = HBITMAP::CreateBitmap(extent, 1, 32, bytes.as_mut_ptr()).ok()?;
    let list = HIMAGELIST::Create(extent, co::ILC::COLOR32, 1, 1).ok()?;
    list.Add(&bitmap, None).ok()?;
    list.GetIcon(0, co::ILD::NORMAL).ok()
}

fn stock() -> Option<DestroyIconGuard> {
    HINSTANCE::NULL.LoadIcon(IdIdiStr::Idi(co::IDI::APPLICATION)).ok()
}

fn icon(name: Option<&str>, dpi: u32) -> Option<DestroyIconGuard> {
    let side = icon_side(dpi);
    let base = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    name.and_then(|name| resolve(name, base.as_deref()))
        .and_then(|path| load(&path))
        .and_then(|image| pixels(&image, side))
        .and_then(|bytes| icon_from(bytes, side))
        .or_else(stock)
}

struct Staged {
    icon: Option<String>,
    tooltip: String,
    entries: Vec<Entry>,
}

impl Staged {
    const fn new() -> Self {
        Staged { icon: None, tooltip: String::new(), entries: Vec::new() }
    }
}

struct Registered {
    name: Option<String>,
    tip: String,
    layout: Layout,
    icon: DestroyIconGuard,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Shell {
    window: (usize, u32),
    dpi: u32,
}

#[derive(Default)]
struct Tray {
    items: HashMap<u32, Registered>,
    lost: HashSet<u32>,
    shell: Option<Shell>,
    watched: Option<u32>,
    poll_for_shell: bool,
    broadcast_pending: bool,
    retrying: bool,
    #[cfg(test)]
    ticks: usize,
    size: (u32, u32),
    debounce: Debounce,
}

fn notify(message: co::NIM, owner: &HWND, id: u32, tip: Option<&str>, icon: Option<&mut DestroyIconGuard>) -> bool {
    let Some(window) = owner.GetAncestor(co::GA::ROOT) else { return false };
    let mut data = NOTIFYICONDATA::default();
    data.hWnd = window;
    data.uID = id;
    data.uVersion = VERSION;
    if message == co::NIM::ADD || message == co::NIM::MODIFY {
        data.uFlags = co::NIF::MESSAGE | co::NIF::TIP | co::NIF::SHOWTIP;
        data.uCallbackMessage = CALLBACK;
        data.set_szTip(&tooltip(tip.unwrap_or_default()));
    }
    let mut icon = icon;
    if let Some(icon) = icon.as_deref_mut() {
        data.uFlags |= co::NIF::ICON;
        std::mem::swap(&mut data.hIcon, &mut **icon);
    }
    let done = Shell_NotifyIcon(message, &data).is_ok();
    if let Some(icon) = icon {
        std::mem::swap(&mut data.hIcon, &mut **icon);
    }
    done
}

fn dpi_of(owner: &HWND) -> u32 {
    owner.GetDpiForWindow().max(BASE_DPI)
}

fn taken(id: u32) -> Option<Registered> {
    TRAY.with_borrow_mut(|tray| tray.items.remove(&id))
}

fn put(id: u32, registered: Registered) {
    TRAY.with_borrow_mut(|tray| tray.items.insert(id, registered));
}

fn report(owner: &HWND) {
    TRAY.with_borrow_mut(|tray| {
        let retry = if tray.shell.is_some() { !tray.lost.is_empty() } else { tray.poll_for_shell };
        if retry && !tray.retrying {
            tray.retrying = owner.SetTimer(RETRY, RETRY_INTERVAL, None).is_ok();
        } else if !retry && tray.retrying {
            let _ = owner.KillTimer(RETRY);
            tray.retrying = false;
        }
        let shown = tray.items.len() > tray.lost.len();
        if (shown || tray.poll_for_shell) && tray.watched.is_none() {
            tray.watched = tray.shell.and_then(|shell| watch_process(shell.window.1));
        }
        stay::icon_shown(shown && tray.watched.is_some());
    });
}

fn show(owner: &HWND, id: u32, mut item: Registered, message: co::NIM) {
    if message == co::NIM::MODIFY && TRAY.with_borrow(|tray| tray.lost.contains(&id)) {
        return put(id, item);
    }
    let present = TRAY.with_borrow(|tray| tray.shell.is_some());
    let shown = present && notify(message, owner, id, Some(&item.tip), Some(&mut item.icon)) && (message == co::NIM::MODIFY || notify(co::NIM::SETVERSION, owner, id, None, None));
    if present && !shown {
        notify(co::NIM::DELETE, owner, id, None, None);
    }
    put(id, item);
    TRAY.with_borrow_mut(|tray| if shown { tray.lost.remove(&id) } else { tray.lost.insert(id) });
    report(owner);
}

fn show_lost(owner: &HWND) {
    let ids: Vec<u32> = TRAY.with_borrow(|tray| tray.lost.iter().copied().collect());
    for id in ids {
        if let Some(item) = taken(id) {
            show(owner, id, item, co::NIM::ADD);
        }
    }
}

fn add(owner: &HWND, id: u32, staged: Staged) {
    remove(owner, id);
    if TRAY.with_borrow(|tray| tray.items.is_empty()) {
        shell_changed(owner);
    } else {
        refresh(owner);
    }
    let dpi = dpi_of(owner);
    let Some(icon) = icon(staged.icon.as_deref(), dpi) else { return };
    let item = Registered { name: staged.icon, tip: tooltip(&staged.tooltip), layout: Layout::new(&staged.entries), icon };
    show(owner, id, item, co::NIM::ADD);
}

fn modify(owner: &HWND, id: u32, staged: Staged) {
    let Some(mut item) = taken(id) else { return };
    let dpi = dpi_of(owner);
    if staged.icon != item.name {
        if let Some(icon) = icon(staged.icon.as_deref(), dpi) {
            item.icon = icon;
            item.name = staged.icon;
        }
    }
    item.tip = tooltip(&staged.tooltip);
    item.layout = Layout::new(&staged.entries);
    show(owner, id, item, co::NIM::MODIFY);
}

fn remove(owner: &HWND, id: u32) {
    if taken(id).is_some() {
        if !TRAY.with_borrow_mut(|tray| tray.lost.remove(&id)) {
            notify(co::NIM::DELETE, owner, id, None, None);
        }
        report(owner);
    }
}

fn clear(owner: &HWND) {
    let ids: Vec<u32> = TRAY.with_borrow(|tray| tray.items.keys().copied().collect());
    for id in ids {
        remove(owner, id);
    }
}

fn show_menu(owner: &HWND, id: u32, at: (i32, i32)) {
    let Some(layout) = TRAY.with_borrow(|tray| tray.items.get(&id).map(|item| item.layout.clone())) else { return };
    if layout.nodes.is_empty() {
        return;
    }
    let Ok(mut menu) = build(&layout.nodes) else { return };
    loom_win32_shell::menus::refresh();
    owner.SetForegroundWindow();
    let chosen = menu.TrackPopupMenu(co::TPM::RIGHTBUTTON | co::TPM::RETURNCMD | co::TPM::BOTTOMALIGN, POINT::with(at.0, at.1), owner);
    let _ = menu.DestroyMenu();
    if let Some(command) = chosen.ok().flatten().and_then(|local| layout.command(local)) {
        emit(COMMAND, id, command);
    }
}

fn receive(owner: &HWND, wparam: usize, lparam: isize) {
    let Some((id, signal)) = decode(wparam, lparam) else { return };
    if !TRAY.with_borrow(|tray| tray.items.contains_key(&id)) {
        return;
    }
    match signal {
        Signal::Activate => {
            if TRAY.with_borrow_mut(|tray| tray.debounce.accepts(id, Instant::now())) {
                emit(ACTIVATED, id, 0);
            }
        }
        Signal::Secondary => emit(SECONDARY, id, 0),
        Signal::Menu(x, y) => show_menu(owner, id, (x, y)),
    }
}

pub(super) fn shell_window() -> Option<HWND> {
    HWND::FindWindow(Some(AtomStr::from_str(SHELL)), None).ok().flatten()
}

fn watch_process(pid: u32) -> Option<u32> {
    if pid == std::process::id() {
        return Some(pid);
    }
    let process = HPROCESS::OpenProcess(co::PROCESS::SYNCHRONIZE, false, pid).ok()?;
    thread::Builder::new()
        .name("loom-taskbar".into())
        .spawn(move || {
            if process.WaitForSingleObject(None) == Ok(co::WAIT::OBJECT_0) {
                on_tray(move |owner| {
                    if TRAY.with_borrow(|tray| tray.watched == Some(pid)) {
                        shell_changed(owner);
                    }
                });
            }
        })
        .ok()?;
    Some(pid)
}

fn refresh(owner: &HWND) {
    let dpi = dpi_of(owner);
    let size = (dpi, icon_side(dpi));
    if TRAY.with_borrow_mut(|tray| std::mem::replace(&mut tray.size, size)) == size {
        return;
    }
    let ids: Vec<u32> = TRAY.with_borrow(|tray| tray.items.keys().copied().collect());
    for id in ids {
        if let Some(mut item) = taken(id) {
            if let Some(icon) = icon(item.name.as_deref(), dpi) {
                item.icon = icon;
                show(owner, id, item, co::NIM::MODIFY);
            } else {
                put(id, item);
            }
        }
    }
}

fn current_shell() -> Option<Shell> {
    let window = shell_window()?;
    let pid = window.GetWindowThreadProcessId().1;
    (pid != 0).then(|| Shell { window: (window.ptr() as usize, pid), dpi: window.GetDpiForWindow() })
}

fn shell_changed(owner: &HWND) {
    follow(owner, current_shell());
}

fn follow(owner: &HWND, now: Option<Shell>) {
    let before = TRAY.with_borrow_mut(|tray| std::mem::replace(&mut tray.shell, now));
    if before.map(|shell| shell.window) != now.map(|shell| shell.window) {
        TRAY.with_borrow_mut(|tray| {
            tray.lost = tray.items.keys().copied().collect();
            if tray.watched != now.map(|shell| shell.window.1) {
                tray.watched = None;
            }
        });
        report(owner);
        if TRAY.with_borrow(|tray| !tray.items.is_empty()) {
            if before.is_some() {
                emit(LOST, 0, 0);
            }
            if now.is_some() {
                emit(TASKBAR, 0, 0);
            }
        }
    }
    refresh(owner);
    if now.is_some() && now != before {
        taskbar::changed(true);
    }
}

fn taskbar_created() {
    let now = current_shell();
    if TRAY.with_borrow(|tray| tray.broadcast_pending || tray.shell == now) {
        return;
    }
    let pending = on_tray(|owner| {
        shell_changed(owner);
        TRAY.with_borrow_mut(|tray| tray.broadcast_pending = false);
    });
    TRAY.with_borrow_mut(|tray| tray.broadcast_pending = pending);
}

fn run(ready: Sender<WindowMain>) -> AnyResult<()> {
    let _apartment = CoInitializeEx(co::COINIT::APARTMENTTHREADED | co::COINIT::DISABLE_OLE1DDE);
    let window = WindowMain::new(WindowMainOpts {
        class_name: CLASS,
        title: "Loom",
        style: co::WS::POPUP,
        ex_style: co::WS_EX::TOOLWINDOW | co::WS_EX::NOACTIVATE,
        size: (0, 0),
        ..Default::default()
    });
    let broadcast = loom_win32_shell::session::on_broadcast(RegisterWindowMessage("TaskbarCreated")?, taskbar_created)?;
    TRAY.with_borrow_mut(|tray| tray.poll_for_shell = !broadcast);
    let (created, called) = (window.clone(), window.clone());
    window.on().wm_create(move |_| {
        shell_changed(created.hwnd());
        report(created.hwnd());
        let _ = ready.send(created.clone());
        Ok(0)
    });
    window.on().wm(CALLBACK, move |message| {
        receive(called.hwnd(), message.wparam, message.lparam);
        Ok(0)
    });
    for message in [co::WM::DPICHANGED, co::WM::DISPLAYCHANGE, co::WM::WININICHANGE] {
        window.on().wm(message, |_| {
            on_tray(refresh);
            Ok(0)
        });
    }
    window.on().wm_timer(RETRY, || {
        #[cfg(test)]
        TRAY.with_borrow_mut(|tray| tray.ticks += 1);
        on_tray(|owner| {
            shell_changed(owner);
            if TRAY.with_borrow(|tray| tray.shell.is_some()) {
                show_lost(owner);
            }
        });
        Ok(())
    });
    let result = window.run_main(Some(co::SW::HIDE)).map(|_| ());
    lock(&HOST).take();
    result
}

fn serve(window: WindowMain, queue: Receiver<Work>) {
    for work in queue {
        let owner = window.clone();
        window.run_ui_thread(move || {
            work(owner.hwnd());
            Ok(())
        });
    }
}

pub(super) fn ensure_host() -> bool {
    let mut host = lock(&HOST);
    if host.is_some() {
        return true;
    }
    let (ready, wait) = mpsc::channel();
    if thread::Builder::new().name("loom-tray".into()).spawn(move || run(ready)).is_err() {
        return false;
    }
    let Ok(window) = wait.recv_timeout(WAIT) else { return false };
    let (work, queue) = mpsc::channel();
    let serves = thread::Builder::new().name("loom-tray-work".into()).spawn(move || serve(window, queue)).is_ok();
    *host = serves.then_some(work);
    serves
}

pub(super) fn on_tray(work: impl FnOnce(&HWND) + Send + 'static) -> bool {
    lock(&HOST).as_ref().is_some_and(|host| host.send(Box::new(work)).is_ok())
}

fn staged() -> Staged {
    std::mem::replace(&mut *lock(&STAGED), Staged::new())
}

pub fn watch(cx: &mut App) {
    cx.on_app_quit(|_| async { shutdown() }).detach();
}

fn shutdown() {
    let (done, wait) = mpsc::channel();
    let asked = on_tray(move |owner| {
        clear(owner);
        let _ = owner.DestroyWindow();
        let _ = done.send(());
    });
    lock(&HOST).take();
    if asked {
        let _ = wait.recv_timeout(WAIT);
    }
}

#[ffi_export]
pub fn loom_notify_icon_connect(event: extern "C" fn(u32, u32, u32)) -> bool {
    *lock(&EVENT) = Some(event);
    ensure_host()
}

#[ffi_export]
pub fn loom_notify_icon_icon(name: char_p::Ref<'_>) {
    lock(&STAGED).icon = Some(name.to_str().to_owned()).filter(|name| !name.is_empty());
}

#[ffi_export]
pub fn loom_notify_icon_tooltip(text: char_p::Ref<'_>) {
    lock(&STAGED).tooltip = text.to_str().to_owned();
}

#[ffi_export]
pub fn loom_notify_icon_item(depth: u32, command: u32, flags: u32, title: char_p::Ref<'_>) {
    lock(&STAGED).entries.push(Entry { depth, command, flags, title: title.to_str().to_owned() });
}

#[ffi_export]
pub fn loom_notify_icon_add(id: u32) -> bool {
    let staged = staged();
    id <= 0xFFFF && on_tray(move |owner| add(owner, id, staged))
}

#[ffi_export]
pub fn loom_notify_icon_modify(id: u32) -> bool {
    let staged = staged();
    on_tray(move |owner| modify(owner, id, staged))
}

#[ffi_export]
pub fn loom_notify_icon_remove(id: u32) {
    on_tray(move |owner| remove(owner, id));
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use loom_win32_shell::screen_share::{window_area, window_picture};
    use winsafe::{EndMenu, EnumThreadWindows, GetCurrentThreadId, HDESK, guard::CloseDesktopGuard};

    fn entry(depth: u32, command: u32, flags: u32, title: &str) -> Entry {
        Entry { depth, command, flags, title: title.into() }
    }

    fn leaf(local: u16, title: &str, checked: bool, enabled: bool) -> Node {
        Node::Leaf { local, title: title.into(), checked, enabled }
    }

    #[test]
    fn tooltip_stops_at_the_shell_limit_without_splitting_characters() {
        assert_eq!(tooltip("Telegram"), "Telegram");
        assert_eq!(tooltip("a\0b"), "ab");
        assert_eq!(tooltip(&"a".repeat(200)).len(), 127);
        let emoji = "😀".repeat(100);
        let cut = tooltip(&emoji);
        assert_eq!(cut.encode_utf16().count(), 126);
        assert_eq!(cut.chars().count(), 63);
        assert_eq!(tooltip(&format!("{}😀", "a".repeat(126))), "a".repeat(126));
        assert_eq!(tooltip(&format!("{}😀", "a".repeat(125))).encode_utf16().count(), 127);
    }

    #[test]
    fn labels_show_ampersands_literally() {
        assert_eq!(label("Saved & Archived"), "Saved && Archived");
        assert_eq!(label("a\tb\nc"), "a b c");
        assert_eq!(label("x\0y"), "xy");
    }

    #[test]
    fn menu_ids_map_back_to_the_commands_of_enabled_items() {
        let layout = Layout::new(&[
            entry(0, 40, 0, "Open"),
            entry(0, 0, SEPARATOR, ""),
            entry(0, 41, CHECKED, "Mute"),
            entry(1, 42, 0, "1 hour"),
            entry(1, 0, DISABLED, "Forever"),
            entry(0, 0, DISABLED, "Quit"),
        ]);
        assert_eq!(
            layout.nodes,
            vec![
                leaf(1, "Open", false, true),
                Node::Separator,
                Node::Branch { title: "Mute".into(), checked: true, enabled: true, children: vec![leaf(2, "1 hour", false, true), leaf(0, "Forever", false, false)] },
                leaf(0, "Quit", false, false),
            ]
        );
        assert_eq!(layout.command(1), Some(40));
        assert_eq!(layout.command(2), Some(42));
        assert_eq!(layout.command(0), None);
        assert_eq!(layout.command(3), None);
        assert_eq!(layout.command(-1), None);
    }

    #[test]
    fn an_enabled_item_without_a_command_stays_disabled() {
        let layout = Layout::new(&[entry(0, 0, 0, "Orphan")]);
        assert_eq!(layout.nodes, vec![leaf(0, "Orphan", false, false)]);
        assert!(layout.commands.is_empty());
    }

    #[test]
    fn nesting_is_bounded_and_malformed_depths_are_repaired() {
        let layout = Layout::new(&[entry(0, 1, 0, "a"), entry(5, 2, 0, "b"), entry(0, 3, 0, "c")]);
        assert_eq!(layout.nodes.len(), 2);
        assert!(matches!(&layout.nodes[0], Node::Branch { children, .. } if children == &vec![leaf(1, "b", false, true)]));
        let deep: Vec<Entry> = (0..40).map(|depth| entry(depth, depth + 1, 0, "x")).collect();
        let layout = Layout::new(&deep);
        let mut depth = 0;
        let mut nodes = &layout.nodes;
        while let Some(Node::Branch { children, .. }) = nodes.first() {
            depth += 1;
            nodes = children;
        }
        assert!(depth <= DEPTH_LIMIT as usize + 1);
        let many: Vec<Entry> = (0..2000).map(|index| entry(0, index + 1, 0, "x")).collect();
        let layout = Layout::new(&many);
        assert_eq!(layout.nodes.len(), ENTRY_LIMIT);
        assert_eq!(layout.commands.len(), ENTRY_LIMIT);
    }

    #[test]
    fn notification_messages_decode_for_version_four() {
        let id = 7isize << 16;
        assert_eq!(decode(0, id | SELECT as isize), Some((7, Signal::Activate)));
        assert_eq!(decode(0, id | KEY_SELECT as isize), Some((7, Signal::Activate)));
        assert_eq!(decode(0, id | co::WM::MBUTTONUP.raw() as isize), Some((7, Signal::Secondary)));
        let anchor = (0xFFF6usize << 16) | 120;
        assert_eq!(decode(anchor, id | co::WM::CONTEXTMENU.raw() as isize), Some((7, Signal::Menu(120, -10))));
        assert_eq!(decode(0, id | co::WM::LBUTTONUP.raw() as isize), None);
        assert_eq!(decode(0, id | co::WM::MOUSEMOVE.raw() as isize), None);
    }

    #[test]
    fn a_keyboard_activation_that_repeats_the_selection_is_reported_once() {
        let mut debounce = Debounce::default();
        let start = Instant::now();
        assert!(debounce.accepts(1, start));
        assert!(!debounce.accepts(1, start + Duration::from_millis(20)));
        assert!(debounce.accepts(2, start + Duration::from_millis(20)));
        assert!(debounce.accepts(1, start + Duration::from_millis(500)));
    }

    #[test]
    fn icons_scale_with_the_monitor() {
        assert!(icon_side(96) >= 16);
        assert!(icon_side(192) >= 32);
        assert!(icon_side(144) > icon_side(96));
        assert!(large_icon_side(96) > icon_side(96));
    }

    #[test]
    fn pixels_are_blue_green_red_alpha_on_a_square_canvas() {
        let image = RgbaImage::from_pixel(2, 1, image::Rgba([10, 20, 30, 40]));
        let bytes = pixels(&image, 4).unwrap();
        assert_eq!(bytes.len(), 64);
        let at = |x: usize, y: usize| &bytes[(y * 4 + x) * 4..(y * 4 + x) * 4 + 4];
        assert_eq!(at(0, 0), [0, 0, 0, 0]);
        assert_eq!(at(0, 1), [30, 20, 10, 40]);
        assert_eq!(at(3, 2), [30, 20, 10, 40]);
        assert_eq!(at(0, 3), [0, 0, 0, 0]);
    }

    #[test]
    fn the_edge_of_a_scaled_picture_keeps_its_color() {
        let image = RgbaImage::from_fn(8, 8, |x, _| Rgba(if x < 4 { [250, 120, 10, 255] } else { [0; 4] }));
        for side in [3, 5, 8, 11] {
            let bytes = pixels(&image, side).unwrap();
            let shown: Vec<_> = bytes.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] > 0).collect();
            assert!(shown.iter().all(|pixel| pixel[..3] == [10, 120, 250]), "{side}: {shown:?}");
        }
    }

    #[test]
    fn icon_names_resolve_only_to_pictures_below_the_program_folder() {
        let base = Path::new("C:/Program Files/Loom");
        assert_eq!(resolve("tray.png", Some(base)), Some(base.join("tray.png")));
        assert_eq!(resolve("art/Tray.ICO", Some(base)), Some(base.join("art/Tray.ICO")));
        assert_eq!(resolve("C:/icons/a.png", None), Some(PathBuf::from("C:/icons/a.png")));
        assert_eq!(resolve("../a.png", Some(base)), None);
        assert_eq!(resolve("tray.exe", Some(base)), None);
        assert_eq!(resolve("tray", Some(base)), None);
        assert_eq!(resolve("tray.png", None), None);
    }

    #[test]
    fn pictures_that_are_not_images_or_are_too_large_are_refused() {
        assert!(decode_image(b"not an image").is_none());
        let mut bytes = Vec::new();
        RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 4])).write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        assert_eq!(decode_image(&bytes).map(|image| image.dimensions()), Some((2, 2)));
        let mut wide = Vec::new();
        RgbaImage::new(SIDE_LIMIT + 1, 1).write_to(&mut Cursor::new(&mut wide), image::ImageFormat::Png).unwrap();
        assert!(decode_image(&wide).is_none());
    }

    #[test]
    fn a_native_icon_is_a_color_bitmap_with_an_alpha_channel_of_the_requested_size() {
        let side = 24;
        let image = RgbaImage::from_pixel(side, side, image::Rgba([255, 0, 0, 128]));
        let icon = icon_from(pixels(&image, side).unwrap(), side).expect("icon");
        let mut info = icon.GetIconInfo().unwrap();
        let mut color = HBITMAP::CreateBitmap(SIZE::with(1, 1), 1, 1, std::ptr::null_mut()).unwrap();
        let mut mask = HBITMAP::CreateBitmap(SIZE::with(1, 1), 1, 1, std::ptr::null_mut()).unwrap();
        std::mem::swap(&mut *color, &mut info.hbmColor);
        std::mem::swap(&mut *mask, &mut info.hbmMask);
        let bitmap = color.GetObject().unwrap();
        assert_eq!((bitmap.bmWidth, bitmap.bmHeight, bitmap.bmBitsPixel), (side as i32, side as i32, 32));
    }

    #[test]
    fn exact_size_icon_decodes_and_converts_without_resizing() {
        let side = 32;
        let mut source = RgbaImage::from_pixel(side, side, image::Rgba([10, 20, 30, 255]));
        source.put_pixel(0, 0, image::Rgba([255, 0, 128, 200]));
        let mut bytes = Vec::new();
        source
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        let decoded = decode_image(&bytes).unwrap();
        assert_eq!(decoded.dimensions(), (side, side));
        let bgra = pixels(&decoded, side).unwrap();
        assert_eq!(bgra.len(), side as usize * side as usize * 4);
        assert_eq!(&bgra[0..4], &[128, 0, 255, 200]);
        assert_eq!(&bgra[bgra.len() - 4..], &[30, 20, 10, 255]);
    }

    static TURN: Mutex<()> = Mutex::new(());
    static ANSWER: Mutex<(isize, Duration)> = Mutex::new((1, Duration::ZERO));

    pub fn enter_hidden_desktop() -> CloseDesktopGuard {
        let rights = co::DESKTOP_RIGHTS::READOBJECTS | co::DESKTOP_RIGHTS::WRITEOBJECTS | co::DESKTOP_RIGHTS::CREATEWINDOW | co::DESKTOP_RIGHTS::CREATEMENU | co::DESKTOP_RIGHTS::ENUMERATE;
        let desktop = HDESK::CreateDesktop("LoomTrayTests", None, rights, None).unwrap();
        desktop.SetThreadDesktop().unwrap();
        desktop
    }

    fn taskbar(ready: Sender<WindowMain>, asked: Sender<isize>) {
        let window = WindowMain::new(WindowMainOpts { class_name: SHELL, title: "", style: co::WS::POPUP, size: (0, 0), ..Default::default() });
        let created = window.clone();
        window.on().wm_create(move |_| {
            let _ = ready.send(created.clone());
            Ok(0)
        });
        window.on().wm(co::WM::COPYDATA, move |_| {
            let (answer, busy) = *lock(&ANSWER);
            let _ = asked.send(answer);
            thread::sleep(busy);
            Ok(answer)
        });
        window.run_main(Some(co::SW::HIDE)).unwrap();
    }

    pub fn with_taskbar(answer: isize, busy: Duration, test: impl FnOnce(&Receiver<isize>)) {
        let _turn = lock(&TURN);
        let _guard = super::super::media::tests::exclusive();
        let _desktop = enter_hidden_desktop();
        *lock(&ANSWER) = (answer, busy);
        let ((ready, wait), (asked, asks)) = (mpsc::channel(), mpsc::channel());
        let shell = ready.clone();
        let bar = thread::spawn(move || {
            let _desktop = enter_hidden_desktop();
            taskbar(shell, asked);
        });
        let bar_window = wait.recv_timeout(WAIT).unwrap();
        let host = thread::spawn(move || {
            let _desktop = enter_hidden_desktop();
            run(ready).unwrap();
        });
        let window = wait.recv_timeout(WAIT).unwrap();
        let (work, queue) = mpsc::channel();
        thread::spawn(move || {
            let _desktop = enter_hidden_desktop();
            serve(window, queue);
        });
        *lock(&HOST) = Some(work);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| test(&asks)));
        *lock(&ANSWER) = (1, Duration::ZERO);
        shutdown();
        host.join().unwrap();
        lock(&EVENT).take();
        bar_window.close();
        bar.join().unwrap();
        if let Err(error) = result {
            std::panic::resume_unwind(error);
        }
    }

    pub fn is_shown(id: u32) -> bool {
        let (done, wait) = mpsc::channel();
        assert!(on_tray(move |_| done.send(TRAY.with_borrow(|tray| tray.items.contains_key(&id) && !tray.lost.contains(&id))).unwrap()));
        wait.recv_timeout(WAIT).unwrap()
    }

    fn tray_state() -> (usize, usize) {
        let (done, wait) = mpsc::channel();
        assert!(on_tray(move |_| {
            done.send(TRAY.with_borrow(|tray| (tray.ticks, tray.lost.len()))).unwrap();
        }));
        wait.recv_timeout(WAIT).unwrap()
    }

    fn assert_quiet() {
        let before = tray_state();
        thread::sleep(Duration::from_millis(1300));
        assert_eq!(tray_state(), before);
        assert_eq!(before.1, 0);
    }

    static LOOKS: Mutex<Vec<Option<usize>>> = Mutex::new(Vec::new());

    extern "system" fn look_at_the_menu(_: HWND, _: co::WM, _: usize, _: u32) {
        let mut menu = None;
        let _ = EnumThreadWindows(GetCurrentThreadId(), |window| {
            if window.IsWindowVisible() && window.GetClassName().is_ok_and(|class| class == "#32768") {
                menu = Some(window.ptr() as u64);
            }
            true
        });
        let picture = menu.and_then(|menu| window_area(menu).and_then(|area| window_picture(menu, area, area.size(), false)));
        let mut looks = lock(&LOOKS);
        looks.push(picture.map(|picture| picture.pixels.chunks_exact(4).map(|pixel| usize::from(pixel[1])).sum::<usize>() * 4 / picture.pixels.len()));
        if looks.len() > 99 || looks.iter().flatten().count() > 4 {
            let _ = EndMenu();
        }
    }

    #[test]
    fn the_menu_is_light_or_dark_like_the_app() {
        with_taskbar(1, Duration::ZERO, |_| {
            loom_notify_icon_item(0, 1, 0, c"Quit".into());
            assert!(loom_notify_icon_add(1));
            for is_dark in [true, false, true] {
                loom_win32_shell::menus::dress(is_dark);
                let (done, wait) = mpsc::channel();
                assert!(on_tray(move |owner| {
                    let looking = owner.SetTimer(9, 50, Some(look_at_the_menu)).unwrap();
                    receive(owner, 0, 1 << 16 | co::WM::CONTEXTMENU.raw() as isize);
                    owner.KillTimer(looking).unwrap();
                    done.send(std::mem::take(&mut *lock(&LOOKS))).unwrap();
                }));
                let looks = wait.recv_timeout(WAIT * 4).unwrap();
                assert_eq!(looks.last().copied().flatten().map(|seen| seen < 128), Some(is_dark), "{looks:?}");
            }
        });
    }

    #[test]
    fn losing_the_shell_then_getting_it_back_restores_both_icons() {
        static EVENTS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        extern "C" fn event(kind: u32, _: u32, _: u32) {
            lock(&EVENTS).push(kind);
        }
        with_taskbar(1, Duration::ZERO, |_| {
            *lock(&EVENT) = Some(event);
            assert!(loom_notify_icon_add(1));
            assert!(is_shown(1));
            assert!(on_tray(|owner| follow(owner, None)));
            assert!(!is_shown(1));
            assert!(loom_notify_icon_add(2));
            assert!(!is_shown(2));
            assert_eq!(tray_state(), (0, 2));
            thread::sleep(Duration::from_millis(1300));
            assert_eq!(tray_state(), (0, 2));
            assert!(on_tray(|_| taskbar_created()));
            wait_for_icon(1);
            assert!(is_shown(2));
            assert_eq!(*lock(&EVENTS), [LOST, TASKBAR]);
            let (done, wait) = mpsc::channel();
            assert!(on_tray(move |_| {
                let quiet = (0..100).all(|_| {
                    taskbar_created();
                    !TRAY.with_borrow(|tray| tray.broadcast_pending)
                });
                let _ = done.send(quiet);
            }));
            assert!(wait.recv_timeout(WAIT).unwrap());
            assert_quiet();

            let (done, wait) = mpsc::channel();
            assert!(on_tray(move |owner| {
                TRAY.with_borrow_mut(|tray| tray.poll_for_shell = true);
                follow(owner, None);
                let _ = done.send(TRAY.with_borrow(|tray| tray.shell.is_none() && tray.retrying));
            }));
            assert!(wait.recv_timeout(WAIT).unwrap());
            wait_for_icon(1);
            assert!(is_shown(2));
            assert_eq!(*lock(&EVENTS), [LOST, TASKBAR, LOST, TASKBAR]);
            assert!(tray_state().0 > 0);
            assert_quiet();
        });
    }

    #[test]
    fn a_refused_update_recovers_and_stops_retrying() {
        with_taskbar(1, Duration::ZERO, |_| {
            assert!(loom_notify_icon_add(1));
            assert!(is_shown(1));
            *lock(&ANSWER) = (0, Duration::ZERO);
            assert!(loom_notify_icon_modify(1));
            assert!(!is_shown(1));
            *lock(&ANSWER) = (1, Duration::ZERO);
            wait_for_icon(1);
            assert_quiet();
        });
    }

    fn wait_for_icon(id: u32) {
        let start = Instant::now();
        while !is_shown(id) && start.elapsed() < WAIT {
            thread::sleep(REPEAT);
        }
        assert!(is_shown(id));
    }

    #[test]
    fn a_shown_icon_and_an_empty_tray_have_no_timer() {
        with_taskbar(1, Duration::ZERO, |_| {
            assert!(loom_notify_icon_add(1));
            assert!(is_shown(1));
            assert_quiet();
            loom_notify_icon_remove(1);
            assert!(!is_shown(1));
            assert_quiet();
        });
    }

    #[test]
    fn removing_the_last_refused_icon_stops_retries_and_allows_reuse() {
        with_taskbar(0, Duration::ZERO, |_| {
            assert!(loom_notify_icon_add(1));
            assert!(loom_notify_icon_add(2));
            assert_eq!(tray_state().1, 2);
            loom_notify_icon_remove(1);
            assert_eq!(tray_state().1, 1);
            loom_notify_icon_remove(2);
            assert_quiet();
            *lock(&ANSWER) = (1, Duration::ZERO);
            assert!(loom_notify_icon_add(1));
            assert!(is_shown(1));
        });
    }

    #[test]
    fn an_icon_that_the_taskbar_refuses_is_added_when_it_is_ready() {
        with_taskbar(0, Duration::ZERO, |asks| {
            assert!(loom_notify_icon_add(1));
            assert_eq!(asks.recv_timeout(WAIT), Ok(0));
            assert!(!is_shown(1));
            *lock(&ANSWER) = (1, Duration::ZERO);
            wait_for_icon(1);
            assert_quiet();
        });
    }

    #[test]
    fn a_busy_taskbar_does_not_hold_the_caller() {
        with_taskbar(1, Duration::from_millis(700), |asks| {
            let start = Instant::now();
            assert!(loom_notify_icon_add(1));
            assert!(loom_notify_icon_modify(1));
            assert!(start.elapsed() < Duration::from_millis(500));
            assert_eq!(asks.recv_timeout(WAIT), Ok(1));
            assert!(is_shown(1));
        });
    }
}
