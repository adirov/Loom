use crate::{
    activity,
    dispatcher::AndroidDispatcher,
    display::AndroidDisplay,
    fonts,
    input::{self, Received},
    signal,
    text_input::{Press, TextInput},
    window::{AndroidWindow, Surface, WindowInner, appearance},
};
use android_activity::{MainEvent, PollEvent};
use futures::channel::oneshot;
use gpui::{
    ActivityGuard, AnyWindowHandle, AppLifecyclePhase, ClipboardItem, ClipboardKind, CursorStyle, ForegroundExecutor, GestureTuning, Keystroke, Modifiers, OperatingSystem, PathPromptOptions,
    Platform, PlatformCallbacks, PlatformDisplay, PlatformGestures, PlatformInfo, PlatformKeyboardLayout, PlatformTarget, PlatformTextSystem, PlatformWindow, RunnableVariant, ScrollPhysics, Task,
    TouchPhase, WakeQueueReceiver, WindowAppearance, WindowKind, WindowParams, run_runnable,
};
use gpui_renderer_wgpu::GpuContext;
use std::{
    cell::{Cell, RefCell},
    ffi::OsString,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

const TASK_SHARE: Duration = Duration::from_millis(8);

struct Gestures;

impl PlatformGestures for Gestures {
    fn tuning(&self) -> GestureTuning {
        GestureTuning { scroll_physics: ScrollPhysics::android(), ..GestureTuning::default() }
    }
}

struct KeyboardLayout;

impl PlatformKeyboardLayout for KeyboardLayout {
    fn id(&self) -> &str {
        "android"
    }

    fn name(&self) -> &str {
        "Android"
    }
}

pub struct AndroidPlatform {
    foreground_executor: ForegroundExecutor,
    tasks: RefCell<WakeQueueReceiver<RunnableVariant>>,
    callbacks: Rc<PlatformCallbacks>,
    display: Rc<AndroidDisplay>,
    gpu: GpuContext,
    surface: RefCell<Option<Surface>>,
    window: RefCell<Option<(AnyWindowHandle, Rc<WindowInner>)>>,
    text_input: RefCell<TextInput>,
    is_quitting: Cell<bool>,
    is_resumed: Cell<bool>,
}

fn unsupported<T>(what: &str) -> anyhow::Result<T> {
    Err(anyhow::anyhow!("{what} is not supported on Android"))
}

fn refused<T>(what: &str) -> oneshot::Receiver<anyhow::Result<T>> {
    let (sender, receiver) = oneshot::channel();
    let _ = sender.send(unsupported(what));
    receiver
}

impl AndroidPlatform {
    pub fn new() -> Self {
        let (dispatcher, tasks) = AndroidDispatcher::new();
        Self {
            foreground_executor: ForegroundExecutor::new(Arc::new(dispatcher)),
            tasks: RefCell::new(tasks),
            callbacks: Rc::default(),
            display: Rc::default(),
            gpu: Rc::default(),
            surface: RefCell::default(),
            window: RefCell::default(),
            text_input: RefCell::default(),
            is_quitting: Cell::new(false),
            is_resumed: Cell::new(false),
        }
    }

    fn window(&self) -> Option<Rc<WindowInner>> {
        self.window.borrow().as_ref().map(|(_, window)| window.clone()).filter(|window| !window.is_closed())
    }

    fn poll(&self, timeout: Option<Duration>) -> Vec<AppLifecyclePhase> {
        let mut phases = Vec::new();
        activity::app().poll_events(timeout, |event| {
            let PollEvent::Main(event) = event else { return };
            match event {
                MainEvent::InitWindow { .. } => {
                    let surface = activity::app().native_window().map(Surface::new);
                    if let (Some(window), Some(surface)) = (self.window(), &surface) {
                        window.attach(surface);
                    }
                    self.surface.replace(surface);
                }
                MainEvent::TerminateWindow { .. } => {
                    if let Some(window) = self.window() {
                        window.detach();
                    }
                    self.surface.replace(None);
                }
                MainEvent::Resume { .. } => {
                    self.is_resumed.set(true);
                    phases.push(AppLifecyclePhase::Active);
                }
                MainEvent::Pause => {
                    self.is_resumed.set(false);
                    phases.push(AppLifecyclePhase::Inactive);
                }
                MainEvent::Start => phases.push(AppLifecyclePhase::Foreground),
                MainEvent::Stop => phases.push(AppLifecyclePhase::Background),
                MainEvent::LowMemory => activity::ask_memory(),
                MainEvent::Destroy => self.is_quitting.set(true),
                _ => {}
            }
        });
        phases
    }

    fn run_tasks(&self) -> (bool, bool) {
        let (start, mut has_run) = (Instant::now(), false);
        loop {
            let task = self.tasks.borrow_mut().try_pop_or_disarm(|| {});
            let Ok(Some(task)) = task else { return (has_run, false) };
            run_runnable(task);
            has_run = true;
            if start.elapsed() >= TASK_SHARE {
                return (has_run, true);
            }
        }
    }

    fn receive(&self, window: &WindowInner) -> bool {
        let all = input::read(activity::app());
        let is_any = !all.is_empty();
        for received in all {
            match received {
                Received::Input(input) => {
                    if let gpui::PlatformInput::Touch(touch) = &input {
                        match touch.phase {
                            TouchPhase::Moved => window.finger_moved(),
                            TouchPhase::Ended | TouchPhase::Cancelled => window.finger_left(),
                            _ => {}
                        }
                    }
                    let tap = match &input {
                        gpui::PlatformInput::Touch(touch) if touch.phase == TouchPhase::Ended => Some(touch.position),
                        _ => None,
                    };
                    window.dispatch(input);
                    let field = tap.and_then(|_| window.callbacks.input_handler.with(|handler| handler.element_bounds()).flatten());
                    if tap.zip(field).is_some_and(|(at, field)| field.contains(&at)) {
                        self.text_input.borrow().show_again();
                    }
                }
                Received::Key { stroke, pressed, held } => window.key(stroke, pressed, held),
                Received::Modifiers(modifiers) => window.change_modifiers(modifiers),
                Received::Back => window.press("escape", Modifiers::default()),
            }
        }
        is_any
    }

    fn type_text(&self, window: &WindowInner) -> bool {
        let commands = self.text_input.borrow_mut().commands();
        let is_any = !commands.is_empty();
        for command in commands {
            let press = self.text_input.borrow_mut().needs_key(&command);
            match press {
                Some(Press::Key(name, shift)) => window.press(name, Modifiers { shift, ..Modifiers::default() }),
                Some(Press::Rest) => {}
                None => {
                    window.callbacks.input_handler.with(|handler| self.text_input.borrow_mut().apply(command, handler));
                }
            }
        }
        let followed = window.callbacks.input_handler.with(|handler| self.text_input.borrow_mut().follow(Some(handler)));
        if followed.is_none() {
            self.text_input.borrow_mut().follow(None);
        }
        is_any
    }

    fn timeout(&self, has_tasks: bool) -> Option<Duration> {
        if has_tasks {
            return Some(Duration::ZERO);
        }
        let wait = self.window()?.next_frame()?.saturating_duration_since(Instant::now());
        Some(Duration::from_millis(wait.as_micros().div_ceil(1_000) as u64))
    }

    fn pass(&self, timeout: Option<Duration>) -> bool {
        for phase in self.poll(timeout) {
            self.callbacks.app_lifecycle.with(|callback| callback(phase));
        }
        if self.is_quitting.get() {
            return false;
        }
        if activity::take_memory_ask() {
            self.callbacks.memory_warning.with(|callback| callback());
            if let Some(window) = self.window() {
                window.give_back();
            }
        }
        if let Some(interval) = self.window().and_then(|window| window.refreshed()) {
            self.display.follow(interval);
            self.callbacks.displays_changed.with(|callback| callback());
        }
        let (has_run, has_tasks) = self.run_tasks();
        let Some(window) = self.window() else {
            input::read(activity::app());
            return has_tasks;
        };
        window.update(self.is_resumed.get());
        if has_run | self.receive(&window) | self.type_text(&window) {
            window.worked();
        }
        window.show_frame();
        has_tasks
    }
}

impl Platform for AndroidPlatform {
    fn platform_info(&self) -> PlatformInfo {
        PlatformInfo { os: OperatingSystem::Android, target: PlatformTarget::Native }
    }

    fn gestures(&self) -> Option<Rc<dyn PlatformGestures>> {
        Some(Rc::new(Gestures))
    }

    fn foreground_executor(&self) -> ForegroundExecutor {
        self.foreground_executor.clone()
    }

    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        fonts::system()
    }

    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        while self.surface.borrow().is_none() && !self.is_quitting.get() {
            self.poll(None);
        }
        if !self.is_quitting.get() {
            on_finish_launching();
        }
        signal::follow_screen();
        let mut has_tasks = true;
        while !self.is_quitting.get() {
            has_tasks = self.pass(self.timeout(has_tasks));
        }
        self.callbacks.quit.with(|callback| callback());
        if let Some(window) = self.window() {
            window.detach();
        }
    }

    fn quit(&self) {
        self.is_quitting.set(true);
        activity::wake();
    }

    fn callbacks(&self) -> Rc<PlatformCallbacks> {
        self.callbacks.clone()
    }

    fn restart(&self, _binary_path: Option<PathBuf>, _arguments: Vec<OsString>) {}

    fn activate(&self, _ignoring_other_apps: bool) {}

    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        vec![self.display.clone()]
    }

    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(self.display.clone())
    }

    fn active_window(&self) -> Option<AnyWindowHandle> {
        self.window().filter(|window| window.is_active())?;
        self.window.borrow().as_ref().map(|(handle, _)| *handle)
    }

    fn open_window(&self, handle: AnyWindowHandle, params: WindowParams) -> anyhow::Result<Box<dyn PlatformWindow>> {
        if !matches!(params.kind, WindowKind::Normal) || self.window().is_some() {
            return unsupported("a second window");
        }
        let surface = self.surface.borrow().clone().ok_or_else(|| anyhow::anyhow!("the activity has no surface"))?;
        let window = AndroidWindow::new(self.gpu.clone(), surface, self.display.clone())?;
        self.window.replace(Some((handle, window.inner())));
        Ok(Box::new(window))
    }

    fn window_appearance(&self) -> WindowAppearance {
        appearance()
    }

    fn open_url(&self, url: &str) {
        activity::open_link(url);
    }

    fn prompt_for_paths(&self, _options: PathPromptOptions) -> oneshot::Receiver<anyhow::Result<Option<Vec<PathBuf>>>> {
        refused("choosing files")
    }

    fn prompt_for_new_path(&self, _directory: &Path, _suggested_name: Option<&str>) -> oneshot::Receiver<anyhow::Result<Option<PathBuf>>> {
        refused("choosing a place for a file")
    }

    fn reveal_path(&self, _path: &Path) {}

    fn open_with_system(&self, _path: &Path) {}

    fn prevent_idle_sleep(&self, _reason: &str) -> Task<anyhow::Result<ActivityGuard>> {
        Task::ready(unsupported("idle sleep prevention"))
    }

    fn compositor_name(&self) -> &'static str {
        "Android"
    }

    fn app_path(&self) -> anyhow::Result<PathBuf> {
        activity::app().internal_data_path().ok_or_else(|| anyhow::anyhow!("the app has no folder"))
    }

    fn set_cursor_style(&self, _style: CursorStyle) {}

    fn hide_cursor_until_mouse_moves(&self) {}

    fn is_cursor_visible(&self) -> bool {
        false
    }

    fn should_auto_hide_scrollbars(&self) -> bool {
        true
    }

    fn read_clipboard(&self, _kind: ClipboardKind) -> Option<ClipboardItem> {
        activity::read_clipboard().map(ClipboardItem::new_string)
    }

    fn write_clipboard(&self, _kind: ClipboardKind, item: ClipboardItem) {
        if let Some(text) = item.text() {
            activity::write_clipboard(&text);
        }
    }

    fn write_credentials(&self, _key: &str, _username: &str, _password: &[u8]) -> Task<anyhow::Result<()>> {
        Task::ready(unsupported("credential storage"))
    }

    fn read_credentials(&self, _key: &str) -> Task<anyhow::Result<Option<(String, Vec<u8>)>>> {
        Task::ready(Ok(None))
    }

    fn delete_credentials(&self, _key: &str) -> Task<anyhow::Result<()>> {
        Task::ready(unsupported("credential storage"))
    }

    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(KeyboardLayout)
    }
}

pub fn stroke(name: &str, modifiers: Modifiers) -> Keystroke {
    Keystroke { modifiers, key: name.to_owned(), key_char: None }
}
