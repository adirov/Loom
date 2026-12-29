use super::{panes, window::settle};
use gpui::{App, ClipboardEntry, ClipboardItem, DragMoveEvent, ExternalContent, ExternalContentKinds, ExternalPaths, FileDropEvent, InteractiveElement, MouseButton, Pixels, Point, Window};
use safer_ffi::prelude::*;
use std::{
    cell::{Cell, RefCell},
    ffi::CString,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
struct Hooks {
    path: extern "C" fn(char_p::Raw),
    change: extern "C" fn(u32, f32, f32),
}

type Carry = extern "C" fn(bool, char_p::Raw, bool, char_p::Raw, usize);

const EVERY_KIND: ExternalContentKinds = ExternalContentKinds { image: true, text: true };
const ONLY_TEXT: ExternalContentKinds = ExternalContentKinds { image: false, text: true };
const GPUI_DROP_FOLDER: &str = "gpui-drop-";
const TEXT_LIMIT: usize = 4 << 20;
const PICTURE_LIMIT: usize = ExternalContent::MAX_BYTES;

const MOVED: u32 = 0;
const DROPPED: u32 = 1;
const LEFT: u32 = 2;

thread_local! {
    static HOOKS: Cell<Option<Hooks>> = const { Cell::new(None) };
    static CARRY: Cell<Option<Carry>> = const { Cell::new(None) };
    static PICTURE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static INSIDE: Cell<bool> = const { Cell::new(false) };
    static LANDS: Cell<bool> = const { Cell::new(false) };
}

#[derive(Default)]
pub struct Kept(bool);

pub fn swap(kept: &mut Kept) {
    kept.0 = INSIDE.replace(kept.0);
}

fn enter_paths(paths: &[PathBuf], hooks: Hooks) {
    if INSIDE.replace(true) {
        return;
    }
    for path in paths.iter().filter_map(|p| p.to_str()) {
        if let Ok(path) = char_p::Box::try_from(path.to_owned()) {
            (hooks.path)(path.as_ref().into());
        }
    }
}

fn link(paths: &ExternalPaths) -> Option<(&Path, Carry)> {
    let [path, marks @ ..] = paths.paths() else { return None };
    let is_promised = path.parent()?.file_name()?.to_str()?.starts_with(GPUI_DROP_FOLDER);
    let is_shortcut = path.extension()?.eq_ignore_ascii_case("url");
    let is_alone = marks.iter().all(|mark| {
        matches!(mark.as_os_str().as_encoded_bytes().strip_prefix(path.as_os_str().as_encoded_bytes()),
            Some(b":Zone.Identifier" | b"_Zone.Identifier"))
    });
    (is_promised && is_shortcut && is_alone).then_some(path.as_path()).zip(CARRY.get())
}

fn address(shortcut: impl Read) -> Option<String> {
    let mut bytes = Vec::new();
    shortcut.take(TEXT_LIMIT as u64).read_to_end(&mut bytes).ok()?;
    String::from_utf8_lossy(&bytes).lines().find_map(|line| line.strip_prefix("URL=")).filter(|address| !address.is_empty()).map(str::to_owned)
}

fn enter(paths: &ExternalPaths, hooks: Hooks) {
    match link(paths) {
        Some((_, hook)) => enter_content(ONLY_TEXT, hook),
        None => enter_paths(paths.paths(), hooks),
    }
}

fn land(paths: &ExternalPaths, hooks: Hooks) {
    if let Some((path, hook)) = link(paths) {
        if let Some(address) = File::open(path).ok().and_then(address) {
            return carry(Some(&address), None, hook);
        }
        INSIDE.set(false);
    }
    enter_paths(paths.paths(), hooks);
}

fn carry(text: Option<&str>, picture: Option<(&str, &[u8])>, hook: Carry) {
    let string = CString::new(text.unwrap_or_default().replace('\0', "")).unwrap_or_default();
    let (kind, bytes) = picture.unwrap_or_default();
    let kind = CString::new(kind).unwrap_or_default();
    let (string, kind): (char_p::Ref<'_>, char_p::Ref<'_>) = (string.as_c_str().into(), kind.as_c_str().into());
    PICTURE.set(bytes.to_vec());
    hook(text.is_some(), string.into(), picture.is_some(), kind.into(), bytes.len());
    PICTURE.take();
}

fn enter_content(kinds: ExternalContentKinds, hook: Carry) {
    if !INSIDE.replace(true) {
        carry(kinds.text.then_some(""), kinds.image.then_some(("", &[])), hook);
    }
}

fn parts(item: &ClipboardItem) -> Option<(Option<&str>, Option<(&str, &[u8])>)> {
    let text = item.entries().iter().find_map(|entry| match entry {
        ClipboardEntry::String(text) if text.text().len() <= TEXT_LIMIT => Some(text.text().as_str()),
        _ => None,
    });
    let picture = item.entries().iter().find_map(|entry| match entry {
        ClipboardEntry::Image(image) if image.bytes().len() <= PICTURE_LIMIT => Some((image.format.mime_type(), image.bytes())),
        _ => None,
    });
    (text.is_some() || picture.is_some()).then_some((text, picture))
}

pub fn reset() {
    INSIDE.set(false);
}

pub fn lands() -> bool {
    LANDS.get()
}

fn change(kind: u32, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    if let Some(hooks) = HOOKS.get() {
        LANDS.set(kind == DROPPED);
        (hooks.change)(kind, at.x.into(), at.y.into());
        LANDS.set(false);
        settle(window, cx);
    }
}

fn leave(window: &mut Window, cx: &mut App) {
    panes::enter(window);
    if INSIDE.replace(false) {
        change(LEFT, Point::default(), window, cx);
    }
}

pub fn accept<E: InteractiveElement>(element: E) -> E {
    element
        .on_mouse_up_out(MouseButton::Left, |_, window, cx| leave(window, cx))
        .on_drag_move(|event: &DragMoveEvent<ExternalPaths>, window, cx| {
            if let Some(hooks) = HOOKS.get() {
                panes::enter(window);
                enter(event.drag(cx), hooks);
                change(MOVED, event.event.position, window, cx);
            }
        })
        .on_drop(|paths: &ExternalPaths, window, cx| {
            if let Some(hooks) = HOOKS.get() {
                panes::enter(window);
                land(paths, hooks);
                INSIDE.set(false);
                change(DROPPED, window.mouse_position(), window, cx);
            }
        })
        .on_drag_move(|event: &DragMoveEvent<ExternalContent>, window, cx| {
            if let Some(hook) = CARRY.get() {
                panes::enter(window);
                enter_content(event.drag(cx).kinds(), hook);
                change(MOVED, event.event.position, window, cx);
            }
        })
        .on_drop(|content: &ExternalContent, window, cx| {
            let Some((hook, item)) = CARRY.get().zip(content.item()) else { return };
            panes::enter(window);
            if let Some((text, picture)) = parts(item) {
                carry(text, picture, hook);
                INSIDE.set(false);
                change(DROPPED, window.mouse_position(), window, cx);
            } else {
                leave(window, cx);
            }
        })
}

pub fn listen(window: &mut Window) {
    window.accept_external_content(EVERY_KIND);
    window.on_mouse_event(|event: &FileDropEvent, phase, window, cx| {
        if phase.bubble() && matches!(event, FileDropEvent::Exited | FileDropEvent::Ended) {
            leave(window, cx);
        }
    });
}

#[ffi_export]
pub fn loom_host_on_drop(path: extern "C" fn(char_p::Raw), change: extern "C" fn(u32, f32, f32)) {
    HOOKS.set(Some(Hooks { path, change }));
}

#[ffi_export]
pub fn loom_host_on_drop_content(carry: extern "C" fn(bool, char_p::Raw, bool, char_p::Raw, usize)) {
    CARRY.set(Some(carry));
}

#[ffi_export]
pub fn loom_host_drop_picture_read(mut bytes: c_slice::Mut<'_, u8>) -> bool {
    PICTURE.with_borrow(|picture| {
        let fits = !picture.is_empty() && picture.len() == bytes.len();
        if fits {
            bytes.copy_from_slice(picture);
        }
        fits
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::surface;
    use gpui::{Image, ImageFormat};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static PATH_CALLS: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn record_path(_: char_p::Raw) {
        PATH_CALLS.fetch_add(1, Ordering::Relaxed);
    }

    extern "C" fn ignore_change(_: u32, _: f32, _: f32) {}

    #[cfg(feature = "capture")]
    #[test]
    fn a_missed_drop_does_not_keep_its_paths_for_the_next_drop() {
        use gpui::{AppContext, PlatformInput, TestAppContext, point, px, size};
        use std::cell::RefCell;

        thread_local! {
            static CHANGES: RefCell<Vec<(u32, usize)>> = RefCell::default();
        }
        extern "C" fn record_change(kind: u32, _: f32, _: f32) {
            CHANGES.with_borrow_mut(|changes| changes.push((kind, PATH_CALLS.load(Ordering::Relaxed))));
        }

        let _guard = crate::desktop::media::tests::exclusive();
        PATH_CALLS.store(0, Ordering::Relaxed);
        loom_host_on_drop(record_path, record_change);
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let handle = cx.open_window(size(px(480.), px(320.)), crate::desktop::window::screen_view);
        cx.update_window(handle.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            let inside = point(px(30.), px(40.));
            let outside = point(px(500.), px(40.));
            for (file, position) in [("/tmp/a.png", outside), ("/tmp/b.png", inside)] {
                let paths = ExternalPaths(vec![PathBuf::from(file)].into());
                window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Entered { position: inside, paths }), cx);
                window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Submit { position }), cx);
                assert!(!cx.has_active_drag());
            }
        })
        .unwrap();
        assert_eq!(CHANGES.take(), [(MOVED, 1), (LEFT, 1), (MOVED, 2), (DROPPED, 2)]);
    }

    const LARGE_PICTURE: usize = (16 << 20) + 1;

    fn picture(count: usize, format: ImageFormat) -> ClipboardEntry {
        Image::from_bytes(format, vec![7; count]).into()
    }

    fn text(count: usize) -> ClipboardEntry {
        "a".repeat(count).into()
    }

    #[test]
    fn content_over_its_limit_is_left_out() {
        let found = |entries: Vec<ClipboardEntry>| {
            let item = ClipboardItem { entries };
            parts(&item).map(|(text, picture)| (text.map(str::len), picture.map(|(kind, bytes)| (kind.to_owned(), bytes.len()))))
        };
        let png = |count| Some(("image/png".to_owned(), count));
        assert_eq!(found(vec![picture(3, ImageFormat::PNG), text(2)]), Some((Some(2), png(3))));
        assert_eq!(found(vec![picture(PICTURE_LIMIT, ImageFormat::PNG), text(TEXT_LIMIT + 1)]), Some((None, png(PICTURE_LIMIT))));
        assert_eq!(found(vec![picture(PICTURE_LIMIT + 1, ImageFormat::PNG), text(TEXT_LIMIT)]), Some((Some(TEXT_LIMIT), None)));
        for format in [ImageFormat::PNG, ImageFormat::JPEG, ImageFormat::GIF, ImageFormat::WEBP, ImageFormat::TIFF, ImageFormat::BMP] {
            let kind = format.mime_type().to_owned();
            assert_eq!(found(vec![picture(LARGE_PICTURE, format)]), Some((None, Some((kind, LARGE_PICTURE)))));
        }
        assert_eq!(found(vec![picture(PICTURE_LIMIT + 1, ImageFormat::JPEG)]), None);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn content_is_carried_by_kind_until_the_drop() {
        use gpui::{AppContext, PlatformInput, TestAppContext, point, px, size};

        thread_local! {
            static CARRIED: RefCell<Vec<(bool, bool, usize)>> = RefCell::default();
            static CHANGES: RefCell<Vec<u32>> = RefCell::default();
        }
        extern "C" fn record_carry(has_text: bool, _: char_p::Raw, has_picture: bool, _: char_p::Raw, count: usize) {
            let mut bytes = vec![0; count];
            assert_eq!(loom_host_drop_picture_read(bytes.as_mut_slice().into()), count > 0);
            assert!(bytes.iter().all(|byte| *byte == 7));
            CARRIED.with_borrow_mut(|carried| carried.push((has_text, has_picture, count)));
        }
        extern "C" fn record_change(kind: u32, _: f32, _: f32) {
            CHANGES.with_borrow_mut(|changes| changes.push(kind));
        }

        let _guard = crate::desktop::media::tests::exclusive();
        reset();
        loom_host_on_drop(record_path, record_change);
        loom_host_on_drop_content(record_carry);
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let handle = cx.open_window(size(px(480.), px(320.)), crate::desktop::window::screen_view);
        cx.update_window(handle.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            let position = point(px(30.), px(40.));
            let mut drag = |last: FileDropEvent| {
                for event in [FileDropEvent::ContentEntered { position, kinds: EVERY_KIND }, FileDropEvent::Pending { position }] {
                    window.dispatch_event(PlatformInput::FileDrop(event), cx);
                }
                assert_eq!(CARRIED.take(), [(true, true, 0)]);
                assert_eq!(CHANGES.take(), [MOVED, MOVED]);
                window.dispatch_event(PlatformInput::FileDrop(last), cx);
                assert!(!cx.has_active_drag());
                (CARRIED.take(), CHANGES.take())
            };
            let submit = |entries: Vec<ClipboardEntry>| FileDropEvent::ContentSubmit { position, item: ClipboardItem { entries } };
            assert_eq!(drag(FileDropEvent::Exited), (vec![], vec![LEFT]));
            assert_eq!(drag(submit(vec![picture(3, ImageFormat::PNG), text(2)])), (vec![(true, true, 3)], vec![DROPPED]));
            assert_eq!(drag(submit(vec![text(2)])), (vec![(true, false, 0)], vec![DROPPED]));
            assert_eq!(drag(submit(vec![picture(LARGE_PICTURE, ImageFormat::PNG)])), (vec![(false, true, LARGE_PICTURE)], vec![DROPPED]));
            assert_eq!(drag(submit(vec![text(TEXT_LIMIT + 1)])), (vec![], vec![LEFT]));
        })
        .unwrap();
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_link_from_a_browser_is_a_text_and_other_files_stay_files() {
        use gpui::{AppContext, PlatformInput, PromisedFile, PromisedFiles, TestAppContext, point, px, size};
        use std::io::Write;

        thread_local! {
            static CARRIED: RefCell<Vec<(bool, bool)>> = RefCell::default();
            static CHANGES: RefCell<Vec<u32>> = RefCell::default();
        }
        extern "C" fn record_carry(has_text: bool, _: char_p::Raw, has_picture: bool, _: char_p::Raw, _: usize) {
            CARRIED.with_borrow_mut(|carried| carried.push((has_text, has_picture)));
        }
        extern "C" fn record_change(kind: u32, _: f32, _: f32) {
            CHANGES.with_borrow_mut(|changes| changes.push(kind));
        }

        let _guard = crate::desktop::media::tests::exclusive();
        reset();
        loom_host_on_drop(record_path, record_change);
        loom_host_on_drop_content(record_carry);
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let handle = cx.open_window(size(px(480.), px(320.)), crate::desktop::window::screen_view);
        cx.update_window(handle.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            let position = point(px(30.), px(40.));
            let mut drag = |names: &[&str], written: &str| {
                PATH_CALLS.store(0, Ordering::Relaxed);
                let files = PromisedFiles::new(names.iter().map(|name| PromisedFile { name: name.to_string(), is_directory: false })).unwrap();
                let folder = files.folder().to_owned();
                window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::PromiseEntered { position, paths: files.paths() }), cx);
                let hovered = (CARRIED.take(), PATH_CALLS.load(Ordering::Relaxed));
                files.create_folder().unwrap();
                for index in 0..names.len() {
                    files.create_file(index).unwrap().unwrap().write_all(written.as_bytes()).unwrap();
                }
                for event in files.deliver(position) {
                    window.dispatch_event(PlatformInput::FileDrop(event), cx);
                }
                std::fs::remove_dir_all(folder).unwrap();
                assert_eq!(CHANGES.take(), [MOVED, DROPPED]);
                (hovered, (CARRIED.take(), PATH_CALLS.load(Ordering::Relaxed)))
            };
            let shortcut = "[InternetShortcut]\r\nURL=https://telegram.org/\r\n";
            let text = || vec![(true, false)];
            assert_eq!(drag(&["Telegram.url"], shortcut), ((text(), 0), (text(), 0)));
            assert_eq!(drag(&["Telegram.URL"], shortcut), ((text(), 0), (text(), 0)));
            assert_eq!(drag(&["Telegram.url", "Telegram.url:Zone.Identifier"], shortcut), ((text(), 0), (text(), 0)));
            assert_eq!(drag(&["Telegram.url", "Other.url:Zone.Identifier"], shortcut), ((vec![], 2), (vec![], 2)));
            assert_eq!(drag(&["Telegram.url"], "[InternetShortcut]\r\n"), ((text(), 0), (vec![], 1)));
            assert_eq!(drag(&["notes.txt"], shortcut), ((vec![], 1), (vec![], 1)));
            assert_eq!(drag(&["a.url", "b.url"], shortcut), ((vec![], 2), (vec![], 2)));
            PATH_CALLS.store(0, Ordering::Relaxed);
            let paths = ExternalPaths(vec![PathBuf::from("/tmp/Telegram.url")].into());
            window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Entered { position, paths }), cx);
            window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Submit { position }), cx);
            assert_eq!((CARRIED.take(), PATH_CALLS.load(Ordering::Relaxed)), (vec![], 1));
        })
        .unwrap();
    }

    #[test]
    fn a_shortcut_of_a_browser_has_its_address() {
        let chromium = "[InternetShortcut]\r\nURL=https://telegram.org/blog?a=URL=1#b\r\n";
        let firefox = "[InternetShortcut]\r\nURL=https://telegram.org/\r\nIDList=\r\nHotKey=0\r\nIconFile=C:\\a.ico\r\nIconIndex=0\r\n";
        assert_eq!(address(chromium.as_bytes()).as_deref(), Some("https://telegram.org/blog?a=URL=1#b"));
        assert_eq!(address(firefox.as_bytes()).as_deref(), Some("https://telegram.org/"));
        assert_eq!(address(&b"URL=https://telegram.org/\nIconFile=\xc8.ico"[..]).as_deref(), Some("https://telegram.org/"));
        assert_eq!(address(&b"[InternetShortcut]\r\nBASEURL=a"[..]), None);
        assert_eq!(address(&b"[InternetShortcut]\r\nURL=\r\n"[..]), None);
    }

    #[test]
    fn surface_recycle_clears_active_drop_state() {
        let _guard = crate::desktop::media::tests::exclusive();
        PATH_CALLS.store(0, Ordering::Relaxed);
        let hooks = Hooks { path: record_path, change: ignore_change };
        let paths = [PathBuf::from("/tmp/photo.png")];
        surface::recycle();
        enter_paths(&paths, hooks);
        assert_eq!(PATH_CALLS.load(Ordering::Relaxed), 1);
        enter_paths(&paths, hooks);
        assert_eq!(PATH_CALLS.load(Ordering::Relaxed), 1);
        surface::recycle();
        enter_paths(&paths, hooks);
        assert_eq!(PATH_CALLS.load(Ordering::Relaxed), 2);
        surface::recycle();
    }
}
