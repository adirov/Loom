use android_activity::{AndroidApp, AndroidAppWaker};
use gpui::{Edges, Pixels, Point, WindowInsets, point, px};
use jni::{
    Env, EnvUnowned, JavaVM, NativeMethod, jni_sig, jni_str,
    objects::{JClass, JIntArray, JObject, JString, JValue},
    refs::Global,
};
use safer_ffi::prelude::*;
use std::{
    ffi::c_void,
    path::PathBuf,
    sync::{
        Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};

const DEFAULT_DENSITY: u32 = 420;
const BASE_DENSITY: f32 = 160.;
const DEFAULT_REFRESH: Duration = Duration::from_micros(16_667);

struct Host {
    app: AndroidApp,
    waker: AndroidAppWaker,
    activity: Global<JObject<'static>>,
}

static HOST: OnceLock<Host> = OnceLock::new();
static MEMORY_ASKED: AtomicBool = AtomicBool::new(false);
static SURROUNDINGS: Mutex<Surroundings> = Mutex::new(Surroundings { insets: [0; 4], system_dark: false, chrome_dark: false, refresh: 0 });
static SYSTEM_OBSERVER: Mutex<Option<extern "C" fn()>> = Mutex::new(None);
static CHROME: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, PartialEq)]
pub struct Surroundings {
    insets: [i32; 4],
    system_dark: bool,
    pub chrome_dark: bool,
    refresh: i32,
}

impl Surroundings {
    pub fn window_insets(self, scale: f32) -> WindowInsets {
        WindowInsets { ime: Edges { bottom: px(self.insets[3] as f32 / scale), ..Edges::default() }, ..WindowInsets::default() }
    }

    pub fn origin(self) -> Point<f32> {
        point(self.insets[0] as f32, self.insets[1] as f32)
    }

    pub fn refresh_interval(self) -> Duration {
        if self.refresh > 0 { Duration::from_secs_f64(1000. / f64::from(self.refresh)) } else { DEFAULT_REFRESH }
    }
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomAndroidInsets {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    found: bool,
}

pub fn app() -> &'static AndroidApp {
    &HOST.get().expect("the activity starts the host first").app
}

pub fn wake() {
    if let Some(host) = HOST.get() {
        host.waker.wake();
    }
}

pub fn scale() -> f32 {
    app().config().density().unwrap_or(DEFAULT_DENSITY) as f32 / BASE_DENSITY
}

pub fn surroundings() -> Surroundings {
    *SURROUNDINGS.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn in_window(x: f32, y: f32) -> Point<Pixels> {
    let origin = surroundings().origin();
    let scale = scale();
    point(px((x - origin.x) / scale), px((y - origin.y) / scale))
}

fn keep(env: &Env<'_>, state: &JIntArray<'_>) -> jni::errors::Result<()> {
    let mut values = [0; 6];
    state.get_region(env, 0, &mut values)?;
    let [left, top, right, bottom, dark, refresh] = values;
    let system_dark = dark != 0;
    let mut guard = SURROUNDINGS.lock().unwrap_or_else(PoisonError::into_inner);
    let previous = *guard;
    let chrome_dark = if CHROME.load(Ordering::Acquire) == 0 { system_dark } else { guard.chrome_dark };
    let next = Surroundings { insets: [left, top, right, bottom], system_dark, chrome_dark, refresh };
    *guard = next;
    drop(guard);
    if previous.system_dark != system_dark {
        if let Some(changed) = *SYSTEM_OBSERVER.lock().unwrap_or_else(PoisonError::into_inner) {
            changed();
        }
    }
    Ok(())
}

fn chrome_is_dark(color: u32) -> bool {
    let channel = |shift: u32| ((color >> shift) & 0xff) as f32 / 255.;
    let (r, g, b) = (channel(24), channel(16), channel(8));
    0.299 * r + 0.587 * g + 0.114 * b <= 0.5
}

fn set_chrome_color(color: u32) {
    with_activity(|env, activity| {
        env.call_method(activity, jni_str!("setChromeColor"), jni_sig!("(I)V"), &[JValue::Int(((color >> 8) | 0xff00_0000) as i32)])?;
        Ok(())
    });
}

extern "system" fn native_host_changed<'local>(mut env: EnvUnowned<'local>, _class: JClass<'local>, state: JIntArray<'local>) {
    let _ = env.with_env(|env| keep(env, &state)).into_outcome();
    wake();
}

extern "system" fn native_memory_asked<'local>(_env: EnvUnowned<'local>, _class: JClass<'local>) {
    ask_memory();
    wake();
}

pub fn ask_memory() {
    MEMORY_ASKED.store(true, Ordering::Release);
}

pub fn take_memory_ask() -> bool {
    MEMORY_ASKED.swap(false, Ordering::AcqRel)
}

pub fn init(app: &AndroidApp) -> anyhow::Result<()> {
    crate::ime::init(app);
    let vm = JavaVM::singleton()?;
    let raw_activity = app.activity_as_ptr();
    vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let local = unsafe { JObject::from_raw(env, raw_activity.cast()) };
        let activity = env.new_global_ref(&local)?;
        let class = env.get_object_class(&local)?;
        let methods = unsafe {
            [
                NativeMethod::from_raw_parts(jni_str!("nativeHostChanged"), jni_str!("([I)V"), native_host_changed as *mut c_void),
                NativeMethod::from_raw_parts(jni_str!("nativeMemoryAsked"), jni_str!("()V"), native_memory_asked as *mut c_void),
            ]
        };
        unsafe { env.register_native_methods(&class, &methods)? };
        let _ = HOST.set(Host { app: app.clone(), waker: app.create_waker(), activity });
        let state = env.call_method(&local, jni_str!("attachHost"), jni_sig!("()[I"), &[])?.l()?;
        let state = env.cast_local::<JIntArray>(state)?;
        keep(env, &state)
    })?;
    Ok(())
}

fn with_activity<R>(work: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> jni::errors::Result<R>) -> Option<R> {
    let host = HOST.get()?;
    let result = JavaVM::singleton().and_then(|vm| vm.attach_current_thread(|env| work(env, host.activity.as_ref())));
    result.inspect_err(|error| log::error!("activity: {error:?}")).ok()
}

fn text(name: &'static jni::strings::JNIStr) -> Option<String> {
    with_activity(|env, activity| {
        let value = env.call_method(activity, name, jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
        Ok(env.cast_local::<JString>(value)?.to_string())
    })
}

fn send(name: &'static jni::strings::JNIStr, value: &str) {
    with_activity(|env, activity| {
        let value = env.new_string(value)?;
        env.call_method(activity, name, jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&value)])?;
        Ok(())
    });
}

pub fn install_stamp() -> String {
    text(jni_str!("installStamp")).unwrap_or_default()
}

pub fn cache_path() -> Option<PathBuf> {
    text(jni_str!("cachePath")).map(PathBuf::from)
}

pub fn read_clipboard() -> Option<String> {
    text(jni_str!("readClipboard")).filter(|text| !text.is_empty())
}

pub fn write_clipboard(value: &str) {
    send(jni_str!("writeClipboard"), value);
}

pub fn open_link(link: &str) {
    send(jni_str!("openLink"), link);
}

#[ffi_export]
pub fn loom_android_leave() {
    with_activity(|env, activity| env.call_method(activity, jni_str!("leave"), jni_sig!("()V"), &[]).map(drop));
}

pub fn end() {
    with_activity(|env, activity| env.call_method(activity, jni_str!("end"), jni_sig!("()V"), &[]).map(drop));
}

#[ffi_export]
pub fn loom_android_restart() {
    with_activity(|env, activity| env.call_method(activity, jni_str!("restart"), jni_sig!("()V"), &[]).map(drop));
    unsafe { libc::_exit(0) }
}

pub fn show_keyboard(visible: bool) {
    with_activity(|env, activity| env.call_method(activity, jni_str!("showKeyboard"), jni_sig!("(Z)V"), &[JValue::Bool(visible)]).map(drop));
}

#[ffi_export]
pub fn loom_android_dark() -> bool {
    surroundings().system_dark
}

#[ffi_export]
pub fn loom_android_chrome(color: u32) {
    if color & 0xff == 0 || CHROME.swap(color, Ordering::AcqRel) == color {
        return;
    }
    let chrome_dark = chrome_is_dark(color);
    let changed = {
        let mut guard = SURROUNDINGS.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = guard.chrome_dark != chrome_dark;
        guard.chrome_dark = chrome_dark;
        changed
    };
    set_chrome_color(color);
    if changed {
        wake();
    }
}

#[ffi_export]
pub fn loom_android_observe_system(changed: extern "C" fn()) {
    *SYSTEM_OBSERVER.lock().unwrap_or_else(PoisonError::into_inner) = Some(changed);
}

#[ffi_export]
pub fn loom_android_insets() -> LoomAndroidInsets {
    let [x, y, w, h] = surroundings().insets.map(|side| side as f32 / scale());
    LoomAndroidInsets { x, y, w, h, found: true }
}

#[ffi_export]
pub fn loom_android_log(text: char_p::Ref<'_>) {
    log::info!("{}", text.to_str());
}
