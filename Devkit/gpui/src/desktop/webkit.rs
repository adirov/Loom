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
        mpsc::{Receiver, Sender, channel, sync_channel},
    },
    thread,
    time::Duration,
};

const PATIENCE: Duration = Duration::from_secs(10);
const MAX_BYTES: usize = 1 << 29;
const COMMAND_LIMIT: usize = 64 << 20;
const TEXT: u8 = 1;
const PIXELS: u8 = 2;
const HEAD: usize = 28;

type Tell = extern "C" fn(u64, u32, u32, char_p::Raw);
type Type = extern "C" fn(u32, u32, char_p::Raw, char_p::Raw);
type Listener = (Tell, u64);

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

fn tell((event, generation): Listener, told: Told, page: u32, text: String) {
    if let Ok(text) = char_p::Box::try_from(text) {
        event(generation, told as u32, page, text.as_ref().into());
    }
}

fn follow(mut stream: UnixStream, mut child: Child, listener: Listener) {
    while let Ok((kind, body)) = read(&mut stream) {
        match kind {
            TEXT => {
                if let Ok(text) = String::from_utf8(body) {
                    tell(listener, Told::Text, 0, text);
                }
            }
            PIXELS => {
                if let Some(page) = draw(&body) {
                    tell(listener, Told::Drawn, page, String::new());
                }
            }
            _ => break,
        }
    }
    stop(&mut child);
    lock(&ENGINE).take();
    lock(&SHEETS).take();
    tell(listener, Told::Ended, 0, String::new());
}

type Sheets = Mutex<Option<HashMap<u32, Sheet>>>;
type Engine = Mutex<Option<Sender<String>>>;
type Task = Box<dyn FnOnce() + Send + 'static>;

fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn command_length(len: usize) -> Option<u32> {
    (len <= COMMAND_LIMIT).then_some(len).and_then(|len| u32::try_from(len).ok())
}

fn write_command<W: Write>(writer: &mut W, command: &str) -> io::Result<()> {
    let length = command_length(command.len()).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "command too large"))?;
    writer.write_all(&length.to_le_bytes()).and_then(|()| writer.write_all(command.as_bytes()))
}

fn write_commands<W: Write>(mut writer: W, commands: Receiver<String>) {
    for command in commands {
        if command_length(command.len()).is_none() {
            continue;
        }
        if write_command(&mut writer, &command).is_err() {
            break;
        }
    }
}

fn start_with<S, C>(
    slots: (&Sheets, &Engine),
    stream: S,
    mut child: C,
    clone: impl FnOnce(&S) -> io::Result<S>,
    mut spawn: impl FnMut(&'static str, Task) -> io::Result<()>,
    cleanup: impl FnOnce(&mut C),
    listen: impl FnOnce(S, C) + Send + 'static,
) -> io::Result<()>
where
    S: Write + Send + 'static,
    C: Send + 'static,
{
    let (sheets, engine) = slots;
    let writer = match clone(&stream) {
        Ok(writer) => writer,
        Err(error) => {
            cleanup(&mut child);
            return Err(error);
        }
    };
    let (send, commands) = channel::<String>();
    if let Err(error) = spawn("loom-webkit-out", Box::new(move || write_commands(writer, commands))) {
        cleanup(&mut child);
        return Err(error);
    }
    let (ready, gate) = sync_channel::<C>(1);
    if let Err(error) = spawn(
        "loom-webkit",
        Box::new(move || {
            if let Ok(child) = gate.recv() {
                listen(stream, child);
            }
        }),
    ) {
        drop(send);
        cleanup(&mut child);
        return Err(error);
    }
    *lock(sheets) = Some(HashMap::new());
    *lock(engine) = Some(send);
    if let Err(send_error) = ready.send(child) {
        lock(engine).take();
        lock(sheets).take();
        let mut child = send_error.0;
        cleanup(&mut child);
        return Err(io::Error::new(io::ErrorKind::BrokenPipe, "reader exited before start"));
    }
    Ok(())
}

fn start(path: &str, listener: Listener) -> io::Result<()> {
    let (mut stream, other) = UnixStream::pair()?;
    stream.set_read_timeout(Some(PATIENCE))?;
    let mut child = Command::new(path).stdin(Stdio::from(OwnedFd::from(other))).stdout(Stdio::null()).spawn()?;
    if let Err(error) = read(&mut stream).and_then(|_| stream.set_read_timeout(None)) {
        stop(&mut child);
        return Err(error);
    }
    start_with(
        (&SHEETS, &ENGINE),
        stream,
        child,
        UnixStream::try_clone,
        |name, task| thread::Builder::new().name(name.into()).spawn(task).map(|_| ()),
        stop,
        move |stream, child| follow(stream, child, listener),
    )
}

fn is_paste(down: bool, modifiers: Modifiers, key: &str) -> bool {
    down && modifiers.control && !modifiers.shift && !modifiers.alt && !modifiers.platform && key == "v"
}

fn stage_code(name: &str) -> u32 {
    match name {
        "started" => 0,
        "redirected" => 1,
        "committed" => 2,
        "finished" => 3,
        _ => 4,
    }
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
pub fn loom_webkit_start(path: char_p::Ref<'_>, generation: u64, event: extern "C" fn(u64, u32, u32, char_p::Raw)) -> bool {
    lock(&ENGINE).is_some() || start(path.to_str(), (event, generation)).is_ok()
}

#[ffi_export]
pub fn loom_webkit_send(command: char_p::Ref<'_>) -> bool {
    let command = command.to_str();
    command_length(command.len()).is_some() && lock(&ENGINE).as_ref().is_some_and(|engine| engine.send(command.to_owned()).is_ok())
}

#[ffi_export]
pub fn loom_webkit_stage(name: char_p::Ref<'_>) -> u32 {
    stage_code(name.to_str())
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
    fn lifecycle_stage_codes_keep_unknown_events_out() {
        assert_eq!(stage_code("started"), 0);
        assert_eq!(stage_code("redirected"), 1);
        assert_eq!(stage_code("committed"), 2);
        assert_eq!(stage_code("finished"), 3);
        assert_eq!(stage_code("progress"), 4);
        assert_eq!(stage_code(""), 4);
    }

    #[test]
    fn a_program_that_ends_at_once_does_not_start() {
        extern "C" fn told(_: u64, _: u32, _: u32, _: char_p::Raw) {}
        assert!(start("/bin/true", (told, 1)).is_err());
        assert!(start("/nowhere/loom-webkit", (told, 1)).is_err());
        assert!(lock(&ENGINE).is_none());
    }

    #[test]
    fn start_cleans_up_child_when_writer_clone_fails() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        let sheets: Sheets = Mutex::new(None);
        let engine: Engine = Mutex::new(None);
        let spawned = Arc::new(AtomicBool::new(false));
        let cleaned = Arc::new(AtomicBool::new(false));
        let spawned_in = spawned.clone();
        let cleaned_in = cleaned.clone();

        let result = start_with(
            (&sheets, &engine),
            io::sink(),
            (),
            |_| Err(io::Error::new(io::ErrorKind::WouldBlock, "clone failed")),
            |_, _| {
                spawned_in.store(true, Ordering::SeqCst);
                Ok(())
            },
            |_| {
                cleaned_in.store(true, Ordering::SeqCst);
            },
            |_, _| {},
        );

        assert!(result.is_err());
        assert!(!spawned.load(Ordering::SeqCst));
        assert!(cleaned.load(Ordering::SeqCst));
        assert!(lock(&sheets).is_none());
        assert!(lock(&engine).is_none());
    }

    #[test]
    fn start_cleans_up_child_when_writer_spawn_fails() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        let sheets: Sheets = Mutex::new(None);
        let engine: Engine = Mutex::new(None);
        let mut names = Vec::new();
        let cleaned = Arc::new(AtomicBool::new(false));
        let cleaned_in = cleaned.clone();

        let result = start_with(
            (&sheets, &engine),
            io::sink(),
            (),
            |_| Ok(io::sink()),
            |name, _| {
                names.push(name);
                Err(io::Error::new(io::ErrorKind::WouldBlock, "writer spawn failed"))
            },
            |_| {
                cleaned_in.store(true, Ordering::SeqCst);
            },
            |_, _| {},
        );

        assert!(result.is_err());
        assert_eq!(names, vec!["loom-webkit-out"]);
        assert!(cleaned.load(Ordering::SeqCst));
        assert!(lock(&sheets).is_none());
        assert!(lock(&engine).is_none());
    }

    #[test]
    fn start_rolls_back_and_closes_writer_when_reader_spawn_fails() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        let sheets: Sheets = Mutex::new(None);
        let engine: Engine = Mutex::new(None);
        let cleaned = Arc::new(AtomicBool::new(false));
        let cleaned_in = cleaned.clone();
        let (writer_started_tx, writer_started_rx) = channel();
        let (writer_done_tx, writer_done_rx) = channel();
        let mut names = Vec::new();

        let result = start_with(
            (&sheets, &engine),
            io::sink(),
            (),
            |_| Ok(io::sink()),
            |name, task| {
                names.push(name);
                if name == "loom-webkit-out" {
                    let started_tx = writer_started_tx.clone();
                    let done_tx = writer_done_tx.clone();
                    thread::spawn(move || {
                        started_tx.send(()).unwrap();
                        task();
                        done_tx.send(()).unwrap();
                    });
                    writer_started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    Ok(())
                } else {
                    assert!(writer_done_rx.try_recv().is_err());
                    drop(task);
                    Err(io::Error::new(io::ErrorKind::WouldBlock, "reader spawn failed"))
                }
            },
            |_| {
                cleaned_in.store(true, Ordering::SeqCst);
            },
            |_, _| {},
        );

        assert!(result.is_err());
        assert_eq!(names, vec!["loom-webkit-out", "loom-webkit"]);
        assert!(cleaned.load(Ordering::SeqCst));
        assert!(lock(&sheets).is_none());
        assert!(lock(&engine).is_none());
        assert_eq!(writer_done_rx.recv_timeout(Duration::from_secs(5)), Ok(()));
    }

    #[test]
    fn start_installs_both_slots_before_reader_runs() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        static TEST_SHEETS: Sheets = Mutex::new(None);
        static TEST_ENGINE: Engine = Mutex::new(None);
        *lock(&TEST_SHEETS) = None;
        *lock(&TEST_ENGINE) = None;

        let cleaned = Arc::new(AtomicBool::new(false));
        let cleaned_in = cleaned.clone();
        let (writer_done_tx, writer_done_rx) = channel();
        let (reader_started_tx, reader_started_rx) = channel();
        let (reader_done_tx, reader_done_rx) = channel();

        let result = start_with(
            (&TEST_SHEETS, &TEST_ENGINE),
            io::sink(),
            42u32,
            |_| Ok(io::sink()),
            |name, task| {
                if name == "loom-webkit-out" {
                    let done_tx = writer_done_tx.clone();
                    thread::spawn(move || {
                        task();
                        done_tx.send(()).unwrap();
                    });
                    Ok(())
                } else {
                    let started_tx = reader_started_tx.clone();
                    thread::spawn(move || {
                        started_tx.send(()).unwrap();
                        task();
                    });
                    reader_started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    thread::sleep(Duration::from_millis(20));
                    Ok(())
                }
            },
            |_| {
                cleaned_in.store(true, Ordering::SeqCst);
            },
            move |_, child| {
                let state = (lock(&TEST_SHEETS).is_some(), lock(&TEST_ENGINE).is_some(), child);
                reader_done_tx.send(state).unwrap();
            },
        );

        assert!(result.is_ok());
        assert_eq!(reader_done_rx.recv_timeout(Duration::from_secs(5)), Ok((true, true, 42)));
        assert!(!cleaned.load(Ordering::SeqCst));
        assert!(lock(&TEST_SHEETS).is_some());
        assert!(lock(&TEST_ENGINE).is_some());
        lock(&TEST_ENGINE).take();
        lock(&TEST_SHEETS).take();
        assert_eq!(writer_done_rx.recv_timeout(Duration::from_secs(5)), Ok(()));
    }

    #[derive(Default)]
    struct CaptureWriter {
        head: Vec<u8>,
        written: usize,
    }

    impl Write for CaptureWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let room = 8usize.saturating_sub(self.head.len());
            self.head.extend_from_slice(&buf[..buf.len().min(room)]);
            self.written += buf.len();
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn command_length_accepts_up_to_limit_and_rejects_overflow() {
        assert_eq!(command_length(0), Some(0));
        assert_eq!(command_length(13), Some(13));
        assert_eq!(command_length(COMMAND_LIMIT), Some(64 << 20));
        assert_eq!(command_length(COMMAND_LIMIT + 1), None);
        assert_eq!(command_length(u32::MAX as usize), None);
        if let Some(over_u32) = (u32::MAX as usize).checked_add(1) {
            assert_eq!(command_length(over_u32), None);
        }
        assert_eq!(command_length(usize::MAX), None);
    }

    #[test]
    fn write_command_encodes_normal_and_limit_commands() {
        let mut small = Vec::new();
        write_command(&mut small, "ok").unwrap();
        assert_eq!(small, [2, 0, 0, 0, b'o', b'k']);

        let at_limit = "a".repeat(COMMAND_LIMIT);
        let mut captured = CaptureWriter::default();
        write_command(&mut captured, &at_limit).unwrap();
        assert_eq!(captured.written, 4 + COMMAND_LIMIT);
        assert_eq!(&captured.head[..4], &(COMMAND_LIMIT as u32).to_le_bytes());
        assert_eq!(&captured.head[4..], b"aaaa");
    }

    #[test]
    fn write_command_rejects_oversized_without_writing_bytes() {
        let oversized = "x".repeat(COMMAND_LIMIT + 1);
        let mut captured = CaptureWriter::default();
        let error = write_command(&mut captured, &oversized).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(captured.written, 0);
        assert!(captured.head.is_empty());
    }

    #[test]
    fn write_commands_skips_oversized_and_continues() {
        let mut out = Vec::new();
        let (tx, rx) = channel();
        tx.send("x".repeat(COMMAND_LIMIT + 1)).unwrap();
        tx.send("ok".to_owned()).unwrap();
        drop(tx);
        write_commands(&mut out, rx);
        assert_eq!(out, [2, 0, 0, 0, b'o', b'k']);
    }

    #[test]
    fn write_commands_stops_on_writer_invalid_data() {
        struct FailInvalidData {
            calls: usize,
        }

        impl Write for FailInvalidData {
            fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
                self.calls += 1;
                Err(io::Error::new(io::ErrorKind::InvalidData, "sink rejected"))
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let mut writer = FailInvalidData { calls: 0 };
        let (tx, rx) = channel();
        tx.send("one".to_owned()).unwrap();
        tx.send("two".to_owned()).unwrap();
        drop(tx);
        write_commands(&mut writer, rx);
        assert_eq!(writer.calls, 1);
    }
}
