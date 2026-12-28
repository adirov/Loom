use std::{
    cell::RefCell,
    collections::VecDeque,
    fs::File,
    io::Read,
    mem,
    rc::Rc,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, E_POINTER, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM,
            LRESULT, POINT, RECT, RPC_E_CHANGED_MODE, S_FALSE, WPARAM,
        },
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
            MonitorFromPoint, MonitorFromWindow,
        },
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_DEVICE,
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_GENERIC_READ, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            FILE_TYPE_DISK, GetFileAttributesW, GetFileInformationByHandle, GetFileType,
            GetFinalPathNameByHandleW, INVALID_FILE_ATTRIBUTES, OPEN_EXISTING, VOLUME_NAME_DOS,
        },
        System::Com::{
            CLSCTX_LOCAL_SERVER, CLSIDFromString, COINIT, COINIT_APARTMENTTHREADED,
            COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, STGM_READ,
            STGM_SHARE_DENY_NONE,
        },
        System::Ole::IObjectWithSite,
        UI::{
            Input::KeyboardAndMouse::VK_ESCAPE,
            Shell::{
                ASSOCF_NONE, ASSOCSTR_SHELLEXTENSION, AssocQueryStringW, IInitializeWithItem,
                IPreviewHandler, IPreviewHandlerFrame, IPreviewHandlerFrame_Impl, IShellItem,
                PREVIEWHANDLERFRAMEINFO,
                PropertiesSystem::{IInitializeWithFile, IInitializeWithStream},
                SHCreateItemFromParsingName, SHCreateStreamOnFileEx,
            },
            WindowsAndMessaging::{
                ACCEL, CreateAcceleratorTableW, CreateWindowExW, DefWindowProcW, DestroyWindow,
                DispatchMessageW, FVIRTKEY, GetClientRect, GetMessageW, HWND_TOP, IsWindow, MSG,
                PM_NOREMOVE, PM_QS_SENDMESSAGE, PeekMessageW, PostMessageW, PostQuitMessage,
                RegisterClassW, SW_HIDE, SW_RESTORE, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOZORDER,
                SetForegroundWindow, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage,
                WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_DESTROY, WM_KEYDOWN, WM_SETFOCUS, WM_SIZE,
                WNDCLASSW, WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW,
            },
        },
    },
    core::{AgileReference, GUID, HSTRING, Interface, PCWSTR, PWSTR, Result, implement, w},
};

const PREVIEW_HANDLER_IID: PCWSTR = w!("{8895b1c6-b41f-4c1c-a562-0d564250836f}");
const PREVIEW_CLASS: PCWSTR = w!("LoomFilePreviewHost");
const WM_PREVIEW_COMMAND: u32 = WM_APP + 1;
const BASE_DPI: i32 = 96;
const DEFAULT_WIDTH: i32 = 840;
const DEFAULT_HEIGHT: i32 = 640;
const MIN_WIDTH: i32 = 320;
const MIN_HEIGHT: i32 = 240;
const WORK_MARGIN: i32 = 80;
const MAX_TITLE_UTF16: usize = 256;
const MAX_EXTENSION_BYTES: usize = 32;
const MAX_MARK_BYTES: u64 = 4096;
const START_PATIENCE: Duration = Duration::from_secs(10);
const START_STEP: Duration = Duration::from_millis(50);
const DISALLOWED_ATTRIBUTES: u32 =
    FILE_ATTRIBUTE_DIRECTORY.0 | FILE_ATTRIBUTE_REPARSE_POINT.0 | FILE_ATTRIBUTE_DEVICE.0;

static CLASS_REGISTERED: OnceLock<bool> = OnceLock::new();

struct SafeHandle(HANDLE);

impl Drop for SafeHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct ComApartment(bool);

impl ComApartment {
    fn enter(kind: COINIT) -> Option<Self> {
        let hr = unsafe { CoInitializeEx(None, kind) };
        if hr.is_ok() {
            Some(Self(true))
        } else if hr == RPC_E_CHANGED_MODE {
            Some(Self(false))
        } else {
            None
        }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

enum Command {
    Show {
        path: String,
        title: String,
        owner: u64,
        dpi: u32,
        reply: Box<dyn FnOnce(bool) + Send>,
    },
    Hide,
    Shutdown,
}

struct HostState {
    queue: Arc<Mutex<VecDeque<Command>>>,
    on_visibility: Rc<dyn Fn(bool)>,
    handler: Option<IPreviewHandler>,
    late: Vec<(GUID, JoinHandle<()>)>,
    visible: bool,
}

thread_local! {
    static HOST_STATE: RefCell<Option<HostState>> = const { RefCell::new(None) };
}

struct ClearHostState;

impl Drop for ClearHostState {
    fn drop(&mut self) {
        let taken = HOST_STATE.with(|slot| slot.borrow_mut().take());
        if let Some(state) = taken
            && let Some(handler) = state.handler
        {
            let _ = unsafe { handler.Unload() };
        }
    }
}

fn lock_queue(queue: &Mutex<VecDeque<Command>>) -> MutexGuard<'_, VecDeque<Command>> {
    queue.lock().unwrap_or_else(PoisonError::into_inner)
}

fn take_handler() -> Option<IPreviewHandler> {
    HOST_STATE.with(|slot| slot.borrow_mut().as_mut().and_then(|s| s.handler.take()))
}

fn clone_handler() -> Option<IPreviewHandler> {
    HOST_STATE.with(|slot| slot.borrow().as_ref().and_then(|s| s.handler.clone()))
}

fn unload_handler(handler: Option<IPreviewHandler>) {
    if let Some(handler) = handler {
        let _ = unsafe { handler.Unload() };
    }
}

fn hide_host_window(hwnd: HWND) {
    let taken = HOST_STATE.with(|slot| {
        slot.borrow_mut().as_mut().map(|state| {
            let prev = state.handler.take();
            let was_visible = mem::replace(&mut state.visible, false);
            let on_visibility = state.on_visibility.clone();
            (prev, was_visible, on_visibility)
        })
    });
    if let Some((prev, was_visible, on_visibility)) = taken {
        unload_handler(prev);
        if was_visible {
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
            on_visibility(false);
        }
    }
}

pub fn validate_path(path: &str) -> Option<String> {
    if path.len() <= 3 || path.chars().any(|ch| ch.is_control()) {
        return None;
    }
    let bytes = path.as_bytes();
    if !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return None;
    }
    let rest = &path[3..];
    if rest.contains(':') || rest.contains('/') {
        return None;
    }
    let mut last_segment = "";
    for segment in rest.split('\\') {
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || segment.ends_with(['.', ' '])
        {
            return None;
        }
        last_segment = segment;
    }
    let dot = last_segment.rfind('.')?;
    if dot == 0 {
        return None;
    }
    let extension = &last_segment[dot..];
    if extension.len() < 2
        || extension.len() > MAX_EXTENSION_BYTES
        || extension.chars().any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return None;
    }
    Some(extension.to_owned())
}

fn names_internet_zone(mark: &[u8]) -> bool {
    let mark = String::from_utf8_lossy(mark);
    let mut entries = mark.lines().filter_map(|line| line.split_once('='));
    let zone = entries.find(|(name, _)| name.trim().eq_ignore_ascii_case("ZoneId"));
    !zone.is_some_and(|(_, zone)| matches!(zone.trim(), "0" | "1" | "2"))
}

fn is_from_internet(path: &str) -> bool {
    let Ok(stream) = File::open(format!("{path}:Zone.Identifier")) else {
        return false;
    };
    let mut mark = Vec::new();
    stream.take(MAX_MARK_BYTES).read_to_end(&mut mark).is_err() || names_internet_zone(&mark)
}

pub fn is_safe_regular_file(path: &str) -> bool {
    if validate_path(path).is_none() || is_from_internet(path) {
        return false;
    }
    let wide = super::wide(path);
    let attrs = unsafe { GetFileAttributesW(PCWSTR(wide.as_ptr())) };
    if attrs == INVALID_FILE_ATTRIBUTES || (attrs & DISALLOWED_ATTRIBUTES) != 0 {
        return false;
    }
    let Ok(handle) = (unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    }) else {
        return false;
    };
    let handle = SafeHandle(handle);
    if unsafe { GetFileType(handle.0) } != FILE_TYPE_DISK {
        return false;
    }
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(handle.0, &mut info) }.is_err() {
        return false;
    }
    if (info.dwFileAttributes & DISALLOWED_ATTRIBUTES) != 0 {
        return false;
    }
    let mut final_buf = [0u16; 1024];
    let len = unsafe { GetFinalPathNameByHandleW(handle.0, &mut final_buf, VOLUME_NAME_DOS) } as usize;
    if len < 7 || len >= final_buf.len() {
        return false;
    }
    let prefix: [u16; 4] = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
    final_buf[..4] == prefix
        && (final_buf[4] <= 0x7f && (final_buf[4] as u8).is_ascii_alphabetic())
        && final_buf[5] == b':' as u16
        && final_buf[6] == b'\\' as u16
}

pub fn sanitize_title(title: &str, path: &str) -> String {
    let cleaned: String = title.chars().filter(|ch| !ch.is_control()).collect();
    let trimmed = cleaned.trim();
    let base = if !trimmed.is_empty() {
        trimmed
    } else {
        path.rsplit('\\').next().filter(|name| !name.is_empty()).unwrap_or("Preview")
    };
    let mut out = String::new();
    let mut units = 0usize;
    for ch in base.chars() {
        let len = ch.len_utf16();
        if units + len > MAX_TITLE_UTF16 {
            break;
        }
        out.push(ch);
        units += len;
    }
    if out.is_empty() {
        "Preview".to_owned()
    } else {
        out
    }
}

pub fn preview_handler_clsid(extension: &str) -> Option<GUID> {
    if !extension.starts_with('.')
        || extension.len() < 2
        || extension.len() > MAX_EXTENSION_BYTES
        || extension.chars().any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return None;
    }
    let mut buffer = [0u16; 64];
    let mut length = buffer.len() as u32;
    let hr = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_SHELLEXTENSION,
            &HSTRING::from(extension),
            PREVIEW_HANDLER_IID,
            Some(PWSTR(buffer.as_mut_ptr())),
            &mut length,
        )
    };
    if hr.is_err() || length <= 1 {
        return None;
    }
    let clsid = unsafe { CLSIDFromString(PCWSTR(buffer.as_ptr())) }.ok()?;
    (clsid != GUID::zeroed()).then_some(clsid)
}

fn initialize_handler(handler: &IPreviewHandler, path: &str) -> bool {
    let wide_path = HSTRING::from(path);
    if let Ok(with_stream) = handler.cast::<IInitializeWithStream>()
        && let Ok(stream) = unsafe {
            SHCreateStreamOnFileEx(
                &wide_path,
                (STGM_READ | STGM_SHARE_DENY_NONE).0,
                0,
                false,
                None,
            )
        }
        && unsafe { with_stream.Initialize(&stream, STGM_READ.0) }.is_ok()
    {
        return true;
    }
    if let Ok(with_item) = handler.cast::<IInitializeWithItem>()
        && let Ok(item) = unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&wide_path, None) }
        && unsafe { with_item.Initialize(&item, STGM_READ.0) }.is_ok()
    {
        return true;
    }
    if let Ok(with_file) = handler.cast::<IInitializeWithFile>()
        && unsafe { with_file.Initialize(&wide_path, STGM_READ.0) }.is_ok()
    {
        return true;
    }
    false
}

#[implement(IPreviewHandlerFrame)]
struct PreviewFrame(HWND);

impl IPreviewHandlerFrame_Impl for PreviewFrame_Impl {
    fn GetWindowContext(&self) -> Result<PREVIEWHANDLERFRAMEINFO> {
        let keys = [ACCEL { fVirt: FVIRTKEY, key: VK_ESCAPE.0, cmd: 0 }];
        let haccel = unsafe { CreateAcceleratorTableW(&keys) }?;
        Ok(PREVIEWHANDLERFRAMEINFO { haccel, cAccelEntries: keys.len() as u32 })
    }

    fn TranslateAccelerator(&self, message: *const MSG) -> Result<()> {
        let message = unsafe { message.as_ref() }.ok_or(E_POINTER)?;
        if message.message != WM_KEYDOWN || message.wParam.0 != VK_ESCAPE.0 as usize {
            return Err(S_FALSE.into());
        }
        unsafe { PostMessageW(Some(self.0), WM_CLOSE, WPARAM(0), LPARAM(0)) }
    }
}

fn is_late(class: &GUID) -> bool {
    HOST_STATE.with(|slot| {
        slot.borrow_mut().as_mut().is_some_and(|state| {
            state.late.retain(|(_, starter)| !starter.is_finished());
            state.late.iter().any(|(late, _)| late == class)
        })
    })
}

fn is_closing() -> bool {
    HOST_STATE.with(|slot| {
        slot.borrow().as_ref().is_none_or(|state| {
            lock_queue(&state.queue).iter().any(|command| matches!(command, Command::Shutdown))
        })
    })
}

fn start_previewer(class: GUID, patience: Duration) -> Option<IPreviewHandler> {
    if is_late(&class) {
        return None;
    }
    let (started, previewer) = mpsc::channel::<AgileReference<IPreviewHandler>>();
    let (_wanted, unwanted) = mpsc::channel::<()>();
    let starter = thread::Builder::new()
        .name("loom-preview-start".into())
        .spawn(move || {
            let Some(_apartment) = ComApartment::enter(COINIT_MULTITHREADED) else {
                return;
            };
            if let Ok(handler) = unsafe { CoCreateInstance(&class, None, CLSCTX_LOCAL_SERVER) }
                && let Ok(shared) = AgileReference::new(&handler)
                && started.send(shared).is_ok()
            {
                let _ = unwanted.recv();
            }
        })
        .ok()?;
    let deadline = Instant::now() + patience;
    loop {
        match previewer.recv_timeout(START_STEP) {
            Ok(shared) => return shared.resolve().ok(),
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if is_closing() {
            return None;
        }
        if Instant::now() >= deadline {
            HOST_STATE.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.late.push((class, starter));
                }
            });
            return None;
        }
        let _ = unsafe {
            PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE)
        };
    }
}

fn create_and_preview(path: &str, hwnd: HWND, rect: &RECT) -> Option<IPreviewHandler> {
    let extension = validate_path(path)?;
    if !is_safe_regular_file(path) {
        return None;
    }
    let handler = start_previewer(preview_handler_clsid(&extension)?, START_PATIENCE)?;
    if let Ok(site) = handler.cast::<IObjectWithSite>() {
        let frame: IPreviewHandlerFrame = PreviewFrame(hwnd).into();
        let _ = unsafe { site.SetSite(&frame) };
    }
    if !initialize_handler(&handler, path) {
        return None;
    }
    if unsafe { handler.SetWindow(hwnd, rect) }.is_err() {
        return None;
    }
    if unsafe { handler.DoPreview() }.is_err() {
        let _ = unsafe { handler.Unload() };
        return None;
    }
    Some(handler)
}

fn centered_frame(work: RECT, dpi: u32) -> RECT {
    let scaled = |length: i32| length * dpi as i32 / BASE_DPI;
    let side = |preferred: i32, least: i32, room: i32| {
        scaled(preferred).min((room - scaled(WORK_MARGIN)).max(scaled(least)))
    };
    let work_w = (work.right - work.left).max(scaled(MIN_WIDTH));
    let work_h = (work.bottom - work.top).max(scaled(MIN_HEIGHT));
    let width = side(DEFAULT_WIDTH, MIN_WIDTH, work_w);
    let height = side(DEFAULT_HEIGHT, MIN_HEIGHT, work_h);
    let left = work.left + (work_w - width) / 2;
    let top = work.top + (work_h - height) / 2;
    RECT { left, top, right: left + width, bottom: top + height }
}

fn position_window(hwnd: HWND, owner: u64, dpi: u32) {
    let monitor = match super::assistive::owned_window(owner) {
        Some(owner_hwnd) => unsafe { MonitorFromWindow(owner_hwnd, MONITOR_DEFAULTTONEAREST) },
        None => unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) },
    };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return;
    }
    let frame = centered_frame(info.rcWork, dpi);
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOP),
            frame.left,
            frame.top,
            frame.right - frame.left,
            frame.bottom - frame.top,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
    };
}

fn process_commands(hwnd: HWND) {
    let Some(queue) = HOST_STATE.with(|slot| slot.borrow().as_ref().map(|s| s.queue.clone()))
    else {
        return;
    };
    let mut pending = VecDeque::new();
    {
        let mut locked = lock_queue(&queue);
        pending.append(&mut *locked);
    }
    for command in pending {
        match command {
            Command::Show {
                path,
                title,
                owner,
                dpi,
                reply,
            } => {
                let prepared = HOST_STATE.with(|slot| {
                    slot.borrow_mut().as_mut().map(|state| {
                        let prev = state.handler.take();
                        let was_visible = state.visible;
                        let on_visibility = state.on_visibility.clone();
                        (prev, was_visible, on_visibility)
                    })
                });
                let Some((prev, was_visible, on_visibility)) = prepared else {
                    reply(false);
                    continue;
                };
                unload_handler(prev);
                if !was_visible {
                    position_window(hwnd, owner, dpi);
                }
                let mut rect = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rect) };
                let was_minimized = was_visible && rect == RECT::default();
                if let Some(handler) = create_and_preview(&path, hwnd, &rect) {
                    let caption = sanitize_title(&title, &path);
                    let _ = unsafe { SetWindowTextW(hwnd, &HSTRING::from(caption)) };
                    let stored = HOST_STATE.with(|slot| {
                        if let Some(state) = slot.borrow_mut().as_mut() {
                            state.handler = Some(handler.clone());
                            state.visible = true;
                            true
                        } else {
                            false
                        }
                    });
                    if !stored {
                        unload_handler(Some(handler));
                        reply(false);
                        continue;
                    }
                    if !was_visible || was_minimized {
                        let shown = if was_minimized { SW_RESTORE } else { SW_SHOWNORMAL };
                        let _ = unsafe { ShowWindow(hwnd, shown) };
                        let _ = unsafe { SetForegroundWindow(hwnd) };
                    }
                    let mut live_rect = RECT::default();
                    if unsafe { GetClientRect(hwnd, &mut live_rect) }.is_ok() {
                        let _ = unsafe { handler.SetRect(&live_rect) };
                    }
                    let _ = unsafe { handler.SetFocus() };
                    reply(true);
                    if !was_visible {
                        on_visibility(true);
                    }
                } else {
                    if was_visible {
                        HOST_STATE.with(|slot| {
                            if let Some(state) = slot.borrow_mut().as_mut() {
                                state.visible = false;
                            }
                        });
                        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                    }
                    reply(false);
                    if was_visible {
                        on_visibility(false);
                    }
                }
            }
            Command::Hide => {
                hide_host_window(hwnd);
            }
            Command::Shutdown => {
                let prev = HOST_STATE.with(|slot| {
                    slot.borrow_mut().as_mut().and_then(|state| {
                        state.visible = false;
                        state.handler.take()
                    })
                });
                unload_handler(prev);
                let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                let _ = unsafe { DestroyWindow(hwnd) };
                break;
            }
        }
    }
}

fn ensure_preview_class() -> bool {
    *CLASS_REGISTERED.get_or_init(|| {
        let class = WNDCLASSW {
            lpfnWndProc: Some(preview_wndproc),
            lpszClassName: PREVIEW_CLASS,
            ..Default::default()
        };
        let atom = unsafe { RegisterClassW(&class) };
        atom != 0 || unsafe { GetLastError() } == ERROR_CLASS_ALREADY_EXISTS
    })
}

unsafe extern "system" fn preview_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PREVIEW_COMMAND => {
            process_commands(hwnd);
            LRESULT(0)
        }
        WM_SIZE => {
            if let Some(handler) = clone_handler() {
                let mut rect = RECT::default();
                if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
                    let _ = unsafe { handler.SetRect(&rect) };
                }
            }
            LRESULT(0)
        }
        WM_SETFOCUS => {
            if let Some(handler) = clone_handler() {
                let _ = unsafe { handler.SetFocus() };
            }
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => {
            hide_host_window(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            hide_host_window(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let prev = take_handler();
            HOST_STATE.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.visible = false;
                }
            });
            unload_handler(prev);
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub struct PreviewHost {
    hwnd: usize,
    queue: Arc<Mutex<VecDeque<Command>>>,
    thread: Option<JoinHandle<()>>,
}

impl PreviewHost {
    pub fn start(on_visibility: impl Fn(bool) + Send + 'static) -> Option<Self> {
        if !ensure_preview_class() {
            return None;
        }
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let thread_queue = queue.clone();
        let (ready, started) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("loom-previewer".into())
            .spawn(move || {
                let Some(_apartment) = ComApartment::enter(COINIT_APARTMENTTHREADED) else {
                    let _ = ready.send(0);
                    return;
                };
                let Ok(hwnd) = (unsafe {
                    CreateWindowExW(
                        WINDOW_EX_STYLE::default(),
                        PREVIEW_CLASS,
                        w!("Preview"),
                        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                        0,
                        0,
                        DEFAULT_WIDTH,
                        DEFAULT_HEIGHT,
                        None,
                        None,
                        None,
                        None,
                    )
                }) else {
                    let _ = ready.send(0);
                    return;
                };
                HOST_STATE.with(|slot| {
                    *slot.borrow_mut() = Some(HostState {
                        queue: thread_queue,
                        on_visibility: Rc::new(on_visibility),
                        handler: None,
                        late: Vec::new(),
                        visible: false,
                    });
                });
                let _clear = ClearHostState;
                if ready.send(hwnd.0 as usize).is_err() {
                    let _ = unsafe { DestroyWindow(hwnd) };
                    return;
                }
                let mut message = MSG::default();
                while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
                    let _ = unsafe { TranslateMessage(&message) };
                    unsafe { DispatchMessageW(&message) };
                }
                if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
                    let _ = unsafe { DestroyWindow(hwnd) };
                }
            })
            .ok()?;
        match started.recv().ok() {
            Some(hwnd) if hwnd != 0 => Some(Self {
                hwnd,
                queue,
                thread: Some(thread),
            }),
            _ => {
                let _ = thread.join();
                None
            }
        }
    }

    pub fn show(
        &self,
        path: String,
        title: String,
        owner: u64,
        dpi: u32,
        reply: impl FnOnce(bool) + Send + 'static,
    ) -> bool {
        let mut superseded = Vec::new();
        {
            let mut queue = lock_queue(&self.queue);
            let mut kept = VecDeque::with_capacity(queue.len() + 1);
            while let Some(item) = queue.pop_front() {
                match item {
                    Command::Show { reply, .. } => superseded.push(reply),
                    other => kept.push_back(other),
                }
            }
            kept.push_back(Command::Show {
                path,
                title,
                owner,
                dpi,
                reply: Box::new(reply),
            });
            *queue = kept;
        }
        for stale in superseded {
            stale(false);
        }
        unsafe {
            PostMessageW(
                Some(HWND(self.hwnd as _)),
                WM_PREVIEW_COMMAND,
                WPARAM(0),
                LPARAM(0),
            )
        }
        .is_ok()
    }

    pub fn hide(&self) {
        let mut superseded = Vec::new();
        {
            let mut queue = lock_queue(&self.queue);
            let mut kept = VecDeque::with_capacity(queue.len() + 1);
            while let Some(item) = queue.pop_front() {
                match item {
                    Command::Show { reply, .. } => superseded.push(reply),
                    other => kept.push_back(other),
                }
            }
            kept.push_back(Command::Hide);
            *queue = kept;
        }
        for stale in superseded {
            stale(false);
        }
        let _ = unsafe {
            PostMessageW(
                Some(HWND(self.hwnd as _)),
                WM_PREVIEW_COMMAND,
                WPARAM(0),
                LPARAM(0),
            )
        };
    }

    #[cfg(test)]
    pub fn hwnd(&self) -> HWND {
        HWND(self.hwnd as _)
    }
}

impl Drop for PreviewHost {
    fn drop(&mut self) {
        let mut superseded = Vec::new();
        {
            let mut queue = lock_queue(&self.queue);
            while let Some(item) = queue.pop_front() {
                if let Command::Show { reply, .. } = item {
                    superseded.push(reply);
                }
            }
            queue.push_back(Command::Shutdown);
        }
        for stale in superseded {
            stale(false);
        }
        let _ = unsafe {
            PostMessageW(
                Some(HWND(self.hwnd as _)),
                WM_PREVIEW_COMMAND,
                WPARAM(0),
                LPARAM(0),
            )
        };
        if let Some(thread) = self.thread.take()
            && thread.thread().id() != thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };
    use windows::{
        Win32::{
            Foundation::E_NOTIMPL,
            System::{
                Com::{
                    CoRegisterClassObject, CoRevokeClassObject, IClassFactory, IClassFactory_Impl,
                    REGCLS_MULTIPLEUSE,
                },
                Ole::IsAccelerator,
            },
            UI::{
                Controls::EM_GETFIRSTVISIBLELINE,
                Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_NEXT},
                Shell::IPreviewHandler_Impl,
                WindowsAndMessaging::{
                    DestroyAcceleratorTable, GUITHREADINFO, GW_CHILD, GetGUIThreadInfo, GetWindow,
                    GetWindowThreadProcessId, IsWindowVisible, SendMessageW, WM_LBUTTONDOWN,
                    WM_LBUTTONUP,
                },
            },
        },
        core::{BOOL, IUnknown, Ref},
    };

    fn temp_path(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("loom_preview_{}_{}", stamp, name))
    }

    const TEXT_PREVIEWER: GUID = GUID::from_u128(0x1531d583_8375_4d3f_b5fb_d23bbd169f22);
    const PATIENCE: Duration = Duration::from_secs(30);

    fn exclusive() -> MutexGuard<'static, ()> {
        static FOCUS: Mutex<()> = Mutex::new(());
        FOCUS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn preview_text(name: &str) -> Option<(PreviewHost, mpsc::Receiver<bool>, PathBuf)> {
        if preview_handler_clsid(".txt") != Some(TEXT_PREVIEWER) {
            return None;
        }
        let sample = temp_path(name);
        fs::write(&sample, "line\r\n".repeat(400)).unwrap();
        let (vis_tx, vis_rx) = mpsc::channel();
        let host = PreviewHost::start(move |visible| {
            let _ = vis_tx.send(visible);
        })
        .expect("start preview host");
        assert!(host.show(sample.to_string_lossy().into_owned(), "Text".to_owned(), 0, 96, |_| {}));
        assert_eq!(vis_rx.recv_timeout(PATIENCE), Ok(true));
        Some((host, vis_rx, sample))
    }

    fn focused(hwnd: HWND) -> HWND {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let thread = unsafe { GetWindowThreadProcessId(hwnd, None) };
        unsafe { GetGUIThreadInfo(thread, &mut info) }.unwrap();
        info.hwndFocus
    }

    fn post(hwnd: HWND, message: u32, wparam: usize, lparam: isize) {
        unsafe { PostMessageW(Some(hwnd), message, WPARAM(wparam), LPARAM(lparam)) }.unwrap();
    }

    #[implement(IPreviewHandler)]
    struct TestPreviewer(mpsc::Sender<()>);

    impl Drop for TestPreviewer {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }

    impl IPreviewHandler_Impl for TestPreviewer_Impl {
        fn SetWindow(&self, _: HWND, _: *const RECT) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn SetRect(&self, _: *const RECT) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn DoPreview(&self) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn Unload(&self) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn SetFocus(&self) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn QueryFocus(&self) -> Result<HWND> {
            Err(E_NOTIMPL.into())
        }
        fn TranslateAccelerator(&self, _: *const MSG) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
    }

    #[implement(IClassFactory)]
    struct SlowProgram {
        asked: mpsc::Sender<()>,
        starts: Mutex<mpsc::Receiver<()>>,
        released: mpsc::Sender<()>,
    }

    impl IClassFactory_Impl for SlowProgram_Impl {
        fn CreateInstance(&self, _: Ref<IUnknown>, iid: *const GUID, made: *mut *mut std::ffi::c_void) -> Result<()> {
            let _ = self.asked.send(());
            let _ = self.starts.lock().unwrap().recv_timeout(PATIENCE);
            let previewer: IPreviewHandler = TestPreviewer(self.released.clone()).into();
            unsafe { previewer.query(iid, made) }.ok()
        }
        fn LockServer(&self, _: BOOL) -> Result<()> {
            Ok(())
        }
    }

    struct Slow {
        class: GUID,
        registration: u32,
        asked: mpsc::Receiver<()>,
        start: mpsc::Sender<()>,
        released: mpsc::Receiver<()>,
        queue: Arc<Mutex<VecDeque<Command>>>,
        _state: ClearHostState,
        _apartment: ComApartment,
    }

    impl Slow {
        fn register() -> Self {
            let apartment = ComApartment::enter(COINIT_MULTITHREADED).unwrap();
            let (asked_tx, asked) = mpsc::channel();
            let (start, starts) = mpsc::channel();
            let (released_tx, released) = mpsc::channel();
            let program: IClassFactory = SlowProgram { asked: asked_tx, starts: Mutex::new(starts), released: released_tx }.into();
            let class = GUID::new().unwrap();
            let registration = unsafe { CoRegisterClassObject(&class, &program, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE) }.unwrap();
            let queue = Arc::new(Mutex::new(VecDeque::new()));
            HOST_STATE.with(|slot| {
                *slot.borrow_mut() = Some(HostState {
                    queue: queue.clone(),
                    on_visibility: Rc::new(|_| {}),
                    handler: None,
                    late: Vec::new(),
                    visible: false,
                });
            });
            Self { class, registration, asked, start, released, queue, _state: ClearHostState, _apartment: apartment }
        }
    }

    impl Drop for Slow {
        fn drop(&mut self) {
            let _ = unsafe { CoRevokeClassObject(self.registration) };
        }
    }

    #[test]
    fn a_previewer_that_does_not_start_is_given_up_and_let_go_when_it_comes_late() {
        let slow = Slow::register();
        assert!(start_previewer(slow.class, Duration::from_millis(200)).is_none());
        assert_eq!(slow.asked.recv_timeout(PATIENCE), Ok(()));

        assert!(start_previewer(slow.class, PATIENCE).is_none());
        assert!(slow.asked.try_recv().is_err());

        slow.start.send(()).unwrap();
        assert_eq!(slow.released.recv_timeout(PATIENCE), Ok(()));
        let start = Instant::now();
        while is_late(&slow.class) && start.elapsed() < PATIENCE {
            thread::sleep(Duration::from_millis(10));
        }

        slow.start.send(()).unwrap();
        let previewer = start_previewer(slow.class, PATIENCE);
        assert!(previewer.is_some());
        assert!(slow.released.try_recv().is_err());
        drop(previewer);
        assert_eq!(slow.released.recv_timeout(PATIENCE), Ok(()));
    }

    #[test]
    fn closing_does_not_wait_for_a_previewer_that_does_not_start() {
        let slow = Slow::register();
        lock_queue(&slow.queue).push_back(Command::Shutdown);
        let start = Instant::now();
        assert!(start_previewer(slow.class, PATIENCE * 2).is_none());
        assert!(start.elapsed() < PATIENCE);
    }

    #[test]
    fn validate_path_accepts_local_files_and_rejects_unsafe_paths() {
        assert_eq!(
            validate_path(r"C:\Users\Alice\report.pdf"),
            Some(".pdf".to_owned())
        );
        assert_eq!(
            validate_path(r"D:\folder\note.rtf"),
            Some(".rtf".to_owned())
        );
        assert_eq!(validate_path(""), None);
        assert_eq!(validate_path(r"C:\"), None);
        assert_eq!(validate_path(r"\\server\share\report.pdf"), None);
        assert_eq!(validate_path(r"\\?\C:\report.pdf"), None);
        assert_eq!(validate_path(r"relative\report.pdf"), None);
        assert_eq!(validate_path(r"C:\folder\..\report.pdf"), None);
        assert_eq!(validate_path(r"C:\folder\.\report.pdf"), None);
        assert_eq!(validate_path(r"C:\folder\report.pdf "), None);
        assert_eq!(validate_path(r"C:\folder\report.pdf."), None);
        assert_eq!(validate_path(r"C:\folder\report.pdf:stream"), None);
        assert_eq!(validate_path("C:\\folder\\bad\0.pdf"), None);
        assert_eq!(validate_path(r"C:\folder\noext"), None);
        assert_eq!(validate_path(r"C:\folder\.hidden"), None);
        assert_eq!(validate_path(r"C:/folder/report.pdf"), None);
    }

    #[test]
    fn sanitize_title_strips_control_chars_falls_back_to_filename_and_bounds_length() {
        assert_eq!(
            sanitize_title("  Quarter\r\nReport\0  ", r"C:\docs\q1.pdf"),
            "QuarterReport"
        );
        assert_eq!(sanitize_title("   \t\n ", r"C:\docs\q1.pdf"), "q1.pdf");
        let long = "a".repeat(MAX_TITLE_UTF16 + 40);
        assert_eq!(sanitize_title(&long, r"C:\docs\q1.pdf").len(), MAX_TITLE_UTF16);
    }

    #[test]
    fn regular_file_check_rejects_missing_and_directories() {
        let dir = temp_path("dir");
        fs::create_dir(&dir).unwrap();
        let file = dir.join("sample.txt");
        fs::write(&file, b"hello").unwrap();

        assert!(is_safe_regular_file(file.to_str().unwrap()));
        assert!(!is_safe_regular_file(dir.to_str().unwrap()));
        let missing = dir.join("missing.txt");
        assert!(!is_safe_regular_file(missing.to_str().unwrap()));

        let _ = fs::remove_file(&file);
        let _ = fs::remove_dir(&dir);
    }

    #[test]
    fn files_marked_as_from_the_internet_are_rejected() {
        for mark in ["[ZoneTransfer]\r\nZoneId=3\r\n", "[ZoneTransfer]\nzoneid = 4", "ZoneId=03", "ZoneId=", ""] {
            assert!(names_internet_zone(mark.as_bytes()), "{mark}");
        }
        for mark in ["[ZoneTransfer]\r\nZoneId=0\r\n", "[ZoneTransfer]\r\nZoneId=1\r\nHostUrl=http://a/?ZoneId=3", "ZoneId=2"] {
            assert!(!names_internet_zone(mark.as_bytes()), "{mark}");
        }
        let file = temp_path("marked.rtf");
        let path = file.to_str().unwrap();
        fs::write(&file, b"test").unwrap();
        fs::write(format!("{path}:Zone.Identifier"), b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        assert!(!is_safe_regular_file(path));
        fs::write(format!("{path}:Zone.Identifier"), b"[ZoneTransfer]\r\nZoneId=1\r\n").unwrap();
        assert!(is_safe_regular_file(path));
        let _ = fs::remove_file(&file);
    }

    #[test]
    fn clsid_lookup_rejects_unknown_extensions_and_finds_registered_handlers() {
        assert_eq!(preview_handler_clsid(".loom_nonexistent_ext_999"), None);
        assert_eq!(preview_handler_clsid("txt"), None);
        assert_eq!(preview_handler_clsid("."), None);
        let known = [".rtf", ".txt", ".html", ".pdf"]
            .into_iter()
            .filter_map(preview_handler_clsid)
            .count();
        assert!(known > 0, "expected at least one built-in Windows preview handler");
    }

    #[test]
    fn the_window_grows_with_the_scale_and_fits_the_screen() {
        let frame = |left, top, right, bottom| RECT { left, top, right, bottom };
        let wide = frame(0, 0, 2560, 1400);
        assert_eq!(centered_frame(wide, 96), frame(860, 380, 1700, 1020));
        assert_eq!(centered_frame(wide, 120), frame(755, 300, 1805, 1100));
        assert_eq!(centered_frame(wide, 144), frame(650, 220, 1910, 1180));
        assert_eq!(centered_frame(frame(-1366, 0, 0, 728), 144), frame(-1306, 60, -60, 668));
    }

    #[test]
    fn host_starts_rejects_unhandled_files_and_stops_cleanly() {
        let (vis_tx, vis_rx) = mpsc::channel();
        let host = PreviewHost::start(move |visible| {
            let _ = vis_tx.send(visible);
        })
        .expect("start preview host");
        let hwnd = host.hwnd();
        assert!(unsafe { IsWindow(Some(hwnd)) }.as_bool());
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());

        let unhandled = temp_path("sample.loom_nonexistent_ext_999");
        fs::write(&unhandled, b"data").unwrap();
        let (tx, rx) = mpsc::channel();
        assert!(host.show(
            unhandled.to_string_lossy().into_owned(),
            "Unhandled".to_owned(),
            0,
            96,
            move |shown| {
                let _ = tx.send(shown);
            },
        ));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(false));
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());
        assert!(vis_rx.try_recv().is_err());

        let _ = fs::remove_file(&unhandled);
        drop(host);
        assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
    }

    #[test]
    fn host_previews_real_rtf_file_out_of_process_and_hides_on_close() {
        let _guard = exclusive();
        if preview_handler_clsid(".rtf").is_none() {
            return;
        }
        let sample = temp_path("sample.rtf");
        fs::write(
            &sample,
            br"{\rtf1\ansi{\fonttbl\f0\fswiss Helvetica;}\f0\pard Hello Loom preview.\par}",
        )
        .unwrap();

        let (vis_tx, vis_rx) = mpsc::channel();
        let host = PreviewHost::start(move |visible| {
            let _ = vis_tx.send(visible);
        })
        .expect("start preview host");
        let hwnd = host.hwnd();

        let (show_tx, show_rx) = mpsc::channel();
        assert!(host.show(
            sample.to_string_lossy().into_owned(),
            "Sample RTF".to_owned(),
            0,
            96,
            move |shown| {
                let _ = show_tx.send(shown);
            },
        ));
        let shown = show_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(shown, "expected Windows RTF preview handler to run via prevhost.exe");
        assert_eq!(vis_rx.recv_timeout(Duration::from_secs(5)), Ok(true));
        assert!(unsafe { IsWindowVisible(hwnd) }.as_bool());

        let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        assert_eq!(vis_rx.recv_timeout(Duration::from_secs(5)), Ok(false));
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());
        assert!(unsafe { IsWindow(Some(hwnd)) }.as_bool());

        let _ = fs::remove_file(&sample);
        drop(host);
        assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
    }

    #[test]
    fn a_previewer_can_ask_which_keys_the_host_wants() {
        let frame: IPreviewHandlerFrame = PreviewFrame(HWND::default()).into();
        let wanted = unsafe { frame.GetWindowContext() }.unwrap();
        let is_wanted = |key: VIRTUAL_KEY| {
            let message = MSG { message: WM_KEYDOWN, wParam: WPARAM(key.0.into()), ..Default::default() };
            let count = wanted.cAccelEntries as i32;
            unsafe { IsAccelerator(wanted.haccel, count, &message, &mut 0) }.as_bool()
        };
        assert_eq!([VK_ESCAPE, VK_NEXT].map(is_wanted), [true, false]);
        unsafe { DestroyAcceleratorTable(wanted.haccel) }.unwrap();
    }

    #[test]
    fn the_keys_scroll_a_text_as_soon_as_its_preview_is_open() {
        let _guard = exclusive();
        let Some((host, _visibility, sample)) = preview_text("keys.txt") else {
            return;
        };
        let hwnd = host.hwnd();
        let text = unsafe { GetWindow(hwnd, GW_CHILD) }.unwrap();
        let first_line = || unsafe { SendMessageW(text, EM_GETFIRSTVISIBLELINE, None, None) }.0;
        assert_eq!(first_line(), 0);
        post(focused(hwnd), WM_KEYDOWN, VK_NEXT.0 as usize, 1);
        let start = Instant::now();
        while first_line() == 0 && start.elapsed() < PATIENCE {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(first_line() > 0);
        drop(host);
        let _ = fs::remove_file(&sample);
    }

    #[test]
    fn escape_closes_a_preview_after_a_click_in_its_text() {
        let _guard = exclusive();
        let Some((host, visibility, sample)) = preview_text("escape.txt") else {
            return;
        };
        let hwnd = host.hwnd();
        let text = unsafe { GetWindow(hwnd, GW_CHILD) }.unwrap();
        post(text, WM_LBUTTONDOWN, 1, 0x0014_0014);
        post(text, WM_LBUTTONUP, 0, 0x0014_0014);
        let start = Instant::now();
        while focused(hwnd) != text && start.elapsed() < PATIENCE {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(focused(hwnd), text);
        post(text, WM_KEYDOWN, VK_ESCAPE.0 as usize, 1);
        assert_eq!(visibility.recv_timeout(PATIENCE), Ok(false));
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());
        drop(host);
        let _ = fs::remove_file(&sample);
    }

    #[test]
    fn host_replaces_preview_without_spurious_hide_orders_failed_replace_and_handles_escape() {
        let _guard = exclusive();
        if preview_handler_clsid(".rtf").is_none() {
            return;
        }
        let first = temp_path("first.rtf");
        let second = temp_path("second.rtf");
        let unhandled = temp_path("fallback.loom_nonexistent_ext_999");
        fs::write(&first, br"{\rtf1\ansi First preview.\par}").unwrap();
        fs::write(&second, br"{\rtf1\ansi Second preview.\par}").unwrap();
        fs::write(&unhandled, b"plain").unwrap();

        let (event_tx, event_rx) = mpsc::channel::<&'static str>();
        let vis_tx = event_tx.clone();
        let host = PreviewHost::start(move |visible| {
            let _ = vis_tx.send(if visible { "vis:true" } else { "vis:false" });
        })
        .expect("start preview host");
        let hwnd = host.hwnd();

        let tx1 = event_tx.clone();
        assert!(host.show(first.to_string_lossy().into_owned(), "First".to_owned(), 0, 96, move |ok| {
            let _ = tx1.send(if ok { "reply1:true" } else { "reply1:false" });
        }));
        assert_eq!(event_rx.recv_timeout(Duration::from_secs(10)), Ok("reply1:true"));
        assert_eq!(event_rx.recv_timeout(Duration::from_secs(5)), Ok("vis:true"));

        let tx2 = event_tx.clone();
        assert!(host.show(second.to_string_lossy().into_owned(), "Second".to_owned(), 0, 96, move |ok| {
            let _ = tx2.send(if ok { "reply2:true" } else { "reply2:false" });
        }));
        assert_eq!(event_rx.recv_timeout(Duration::from_secs(10)), Ok("reply2:true"));
        assert!(event_rx.try_recv().is_err());

        let tx3 = event_tx.clone();
        assert!(host.show(unhandled.to_string_lossy().into_owned(), "Bad".to_owned(), 0, 96, move |ok| {
            let _ = tx3.send(if ok { "reply3:true" } else { "reply3:false" });
        }));
        assert_eq!(event_rx.recv_timeout(Duration::from_secs(5)), Ok("reply3:false"));
        assert_eq!(event_rx.recv_timeout(Duration::from_secs(5)), Ok("vis:false"));

        let tx4 = event_tx.clone();
        assert!(host.show(first.to_string_lossy().into_owned(), "Escape".to_owned(), 0, 96, move |ok| {
            let _ = tx4.send(if ok { "reply4:true" } else { "reply4:false" });
        }));
        assert_eq!(event_rx.recv_timeout(Duration::from_secs(10)), Ok("reply4:true"));
        assert_eq!(event_rx.recv_timeout(Duration::from_secs(5)), Ok("vis:true"));

        let _ = unsafe { PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0)) };
        assert_eq!(event_rx.recv_timeout(Duration::from_secs(5)), Ok("vis:false"));
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());

        drop(host);
        let _ = fs::remove_file(&first);
        let _ = fs::remove_file(&second);
        let _ = fs::remove_file(&unhandled);
    }
}
