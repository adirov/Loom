use super::{
    media::{MAX_PAGE_SIDE, show_page},
    panes,
};
use gpui::{App, Keystroke, Modifiers};
use safer_ffi::prelude::*;
use std::{
    cell::Cell,
    collections::HashMap,
    io::{self, Read, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Child, Command, Stdio},
    sync::{
        Mutex, MutexGuard, PoisonError,
        mpsc::{Sender, channel},
    },
    thread,
    time::Duration,
};

const PATIENCE: Duration = Duration::from_secs(10);
const MAX_BYTES: usize = 1 << 29;
const TEXT: u8 = 1;
const PIXELS: u8 = 2;
const HEAD: usize = 28;

type Tell = extern "C" fn(u32, u32, char_p::Raw);
type Type = extern "C" fn(u32, u32, char_p::Raw, char_p::Raw);

#[derive(Clone, Copy)]
#[repr(u32)]
enum Told {
    Text,
    Drawn,
    Ended,
}

#[derive(Default)]
struct Sheet {
    size: (u32, u32),
    bgra: Vec<u8>,
}

static ENGINE: Mutex<Option<Sender<String>>> = Mutex::new(None);
static SHEETS: Mutex<Option<HashMap<u32, Sheet>>> = Mutex::new(None);

thread_local! {
    static TYPE: Cell<Option<Type>> = const { Cell::new(None) };
    static FOCUS: Cell<Option<(u32, u32)>> = const { Cell::new(None) };
    static HELD: Cell<Option<u32>> = const { Cell::new(None) };
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read(stream: &mut UnixStream) -> io::Result<(u8, Vec<u8>)> {
    let mut head = [0; 5];
    stream.read_exact(&mut head)?;
    let [a, b, c, d, kind] = head;
    let length = u32::from_le_bytes([a, b, c, d]) as usize;
    if length > MAX_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body)?;
    Ok((kind, body))
}

impl Sheet {
    fn draw(&mut self, [width, height, left, top, across, down]: [u32; 6], rows: &[u8]) -> bool {
        let sides = 1..=MAX_PAGE_SIDE;
        let fits = |from: u32, side: u32, whole: u32| side > 0 && from.checked_add(side).is_some_and(|end| end <= whole);
        if !sides.contains(&width) || !sides.contains(&height) || !fits(left, across, width) || !fits(top, down, height) || rows.len() != across as usize * down as usize * 4 {
            return false;
        }
        if self.size != (width, height) {
            self.size = (width, height);
            self.bgra = vec![0; width as usize * height as usize * 4];
        }
        let (row, from, line) = (width as usize * 4, left as usize * 4, across as usize * 4);
        for (to, source) in self.bgra.chunks_exact_mut(row).skip(top as usize).zip(rows.chunks_exact(line)) {
            to[from..from + line].copy_from_slice(source);
        }
        true
    }
}

fn draw(body: &[u8]) -> Option<u32> {
    let (head, rows) = body.split_at_checked(HEAD)?;
    let mut numbers = head.as_chunks::<4>().0.iter().map(|part| u32::from_le_bytes(*part));
    let page = numbers.next()?;
    let mut place = [0; 6];
    place.iter_mut().zip(numbers).for_each(|(to, number)| *to = number);
    let mut sheets = lock(&SHEETS);
    let sheet = sheets.as_mut()?.get_mut(&page)?;
    sheet.draw(place, rows).then_some(page)
}

fn tell(event: Tell, told: Told, page: u32, text: String) {
    if let Ok(text) = char_p::Box::try_from(text) {
        event(told as u32, page, text.as_ref().into());
    }
}

fn follow(mut stream: UnixStream, mut child: Child, event: Tell) {
    while let Ok((kind, body)) = read(&mut stream) {
        match kind {
            TEXT => {
                if let Ok(text) = String::from_utf8(body) {
                    tell(event, Told::Text, 0, text);
                }
            }
            PIXELS => {
                if let Some(page) = draw(&body) {
                    tell(event, Told::Drawn, page, String::new());
                }
            }
            _ => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    lock(&ENGINE).take();
    lock(&SHEETS).take();
    tell(event, Told::Ended, 0, String::new());
}

fn start(path: &str, event: Tell) -> io::Result<()> {
    let (mut stream, other) = UnixStream::pair()?;
    let mut child = Command::new(path).stdin(Stdio::from(OwnedFd::from(other))).stdout(Stdio::null()).spawn()?;
    stream.set_read_timeout(Some(PATIENCE))?;
    if let Err(error) = read(&mut stream) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    stream.set_read_timeout(None)?;
    let mut writer = stream.try_clone()?;
    let (send, commands) = channel::<String>();
    thread::Builder::new().name("loom-webkit-out".into()).spawn(move || {
        for command in commands {
            let length = (command.len() as u32).to_le_bytes();
            if writer.write_all(&length).and_then(|()| writer.write_all(command.as_bytes())).is_err() {
                break;
            }
        }
    })?;
    *lock(&SHEETS) = Some(HashMap::new());
    *lock(&ENGINE) = Some(send);
    thread::Builder::new().name("loom-webkit".into()).spawn(move || follow(stream, child, event))?;
    Ok(())
}

fn is_paste(down: bool, modifiers: Modifiers, key: &str) -> bool {
    down && modifiers.control && !modifiers.shift && !modifiers.alt && !modifiers.platform && key == "v"
}

pub fn takes(key: &Keystroke, down: bool, held: bool, cx: &App) -> bool {
    let Some((_, page)) = FOCUS.get().filter(|(window, _)| *window == panes::current()) else { return false };
    if HELD.get() == Some(page) {
        return false;
    }
    let Some(send) = TYPE.get() else { return false };
    let Modifiers { shift, control, alt, platform, .. } = key.modifiers;
    let flags = [shift, control, alt, platform, down, held].iter().enumerate().fold(0, |flags, (bit, on)| flags | u32::from(*on) << bit);
    let pasted = if is_paste(down, key.modifiers, &key.key) { cx.read_from_clipboard().and_then(|item| item.text()) } else { None };
    let typed = pasted.or_else(|| key.key_char.clone()).unwrap_or_default();
    if let (Ok(name), Ok(typed)) = (char_p::Box::try_from(key.key.clone()), char_p::Box::try_from(typed)) {
        send(page, flags, name.as_ref().into(), typed.as_ref().into());
    }
    true
}

#[ffi_export]
pub fn loom_webkit_start(path: char_p::Ref<'_>, event: extern "C" fn(u32, u32, char_p::Raw)) -> bool {
    lock(&ENGINE).is_some() || start(path.to_str(), event).is_ok()
}

#[ffi_export]
pub fn loom_webkit_send(command: char_p::Ref<'_>) -> bool {
    lock(&ENGINE).as_ref().is_some_and(|engine| engine.send(command.to_str().to_owned()).is_ok())
}

#[ffi_export]
pub fn loom_webkit_open(page: u32) {
    if let Some(sheets) = lock(&SHEETS).as_mut() {
        sheets.insert(page, Sheet::default());
    }
}

#[ffi_export]
pub fn loom_webkit_close(page: u32) {
    if let Some(sheets) = lock(&SHEETS).as_mut() {
        sheets.remove(&page);
    }
    if FOCUS.get().is_some_and(|(_, focused)| focused == page) {
        FOCUS.set(None);
    }
    loom_webkit_hold(page, false);
}

#[ffi_export]
pub fn loom_webkit_show(page: u32, image: u32) -> bool {
    let sheets = lock(&SHEETS);
    let Some(sheet) = sheets.as_ref().and_then(|sheets| sheets.get(&page)).filter(|sheet| !sheet.bgra.is_empty()) else { return false };
    show_page(image, sheet.size, sheet.bgra.clone())
}

#[ffi_export]
pub fn loom_webkit_hold(page: u32, held: bool) {
    if held {
        HELD.set(Some(page));
    } else if HELD.get() == Some(page) {
        HELD.set(None);
    }
}

#[ffi_export]
pub fn loom_webkit_focus(page: u32, typed: Option<extern "C" fn(u32, u32, char_p::Raw, char_p::Raw)>) {
    if typed.is_some() {
        TYPE.set(typed);
        FOCUS.set(Some((panes::current(), page)));
    } else if FOCUS.get().is_some_and(|(_, focused)| focused == page) {
        FOCUS.set(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_parts_land_in_their_place() {
        let mut sheet = Sheet::default();
        assert!(sheet.draw([3, 2, 0, 0, 3, 2], &[1; 24]));
        assert!(sheet.draw([3, 2, 1, 1, 2, 1], &[7; 8]));
        assert_eq!(sheet.bgra, [[1; 16].as_slice(), &[7; 8]].concat());
        assert!(sheet.draw([1, 1, 0, 0, 1, 1], &[5; 4]));
        assert_eq!((sheet.size, sheet.bgra.as_slice()), ((1, 1), [5; 4].as_slice()));
    }

    #[test]
    fn parts_outside_the_page_are_refused() {
        let mut sheet = Sheet::default();
        for (place, bytes) in [([0, 1, 0, 0, 1, 1], 4), ([2, 2, 1, 0, 2, 1], 8), ([2, 2, u32::MAX, 0, 2, 1], 8), ([2, 2, 0, 0, 2, 2], 8), ([MAX_PAGE_SIDE + 1, 1, 0, 0, 1, 1], 4)] {
            assert!(!sheet.draw(place, &vec![0; bytes]), "{place:?}");
        }
        assert!(sheet.bgra.is_empty());
        assert_eq!(draw(&[0; 8]), None);
    }

    #[test]
    fn paste_requires_plain_ctrl_v_down() {
        let ctrl = Modifiers::control();
        assert!(is_paste(true, ctrl, "v"));
        assert!(!is_paste(true, Modifiers { shift: true, ..ctrl }, "v"));
        assert!(!is_paste(true, Modifiers { alt: true, ..ctrl }, "v"));
        assert!(!is_paste(true, Modifiers { platform: true, ..ctrl }, "v"));
        assert!(!is_paste(true, Modifiers::alt(), "v"));
        assert!(!is_paste(false, ctrl, "v"));
        assert!(!is_paste(true, ctrl, "c"));
    }

    #[test]
    fn a_program_that_ends_at_once_does_not_start() {
        extern "C" fn told(_: u32, _: u32, _: char_p::Raw) {}
        assert!(start("/bin/true", told).is_err());
        assert!(start("/nowhere/loom-webkit", told).is_err());
        assert!(lock(&ENGINE).is_none());
    }
}
