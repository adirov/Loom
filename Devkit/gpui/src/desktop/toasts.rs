use safer_ffi::prelude::*;
use std::{
    collections::HashSet,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Data::Xml::Dom::XmlDocument,
    Foundation::{IPropertyValue, TypedEventHandler},
    UI::Notifications::{NotificationSetting, ToastActivatedEventArgs, ToastNotification, ToastNotificationManager, ToastNotifier},
    core::{HRESULT, HSTRING, IInspectable, Interface, Ref, Result},
};
use windows_registry::CURRENT_USER;

const UNAVAILABLE: u32 = 0;
const ENABLED: u32 = 1;
const DISABLED: u32 = 2;
const NOTHING_SHOWN_YET: HRESULT = HRESULT::from_win32(1168);
const SWEPT_EVERY: usize = 32;
const GONE_AFTER: Duration = Duration::from_secs(5);

type Activated = extern "C" fn(char_p::Raw, char_p::Raw);

struct Shown {
    tag: String,
    group: String,
    toast: ToastNotification,
    token: i64,
    missed: Option<Instant>,
}

impl Drop for Shown {
    fn drop(&mut self) {
        let _ = self.toast.RemoveActivated(self.token);
    }
}

#[derive(Clone)]
struct Toasts {
    app: HSTRING,
    input: HSTRING,
    notifier: ToastNotifier,
    activated: Activated,
    shown: Arc<Mutex<Vec<Shown>>>,
}

static TOASTS: Mutex<Option<Toasts>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Toasts>> {
    TOASTS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn toasts<T>(f: impl FnOnce(Toasts) -> Result<T>) -> Option<T> {
    let toasts = lock().clone()?;
    f(toasts).ok()
}

fn key(app: &str) -> String {
    format!(r"Software\Classes\AppUserModelId\{app}")
}

fn register(app: &str, name: &str, icon: &str) -> Result<()> {
    let key = CURRENT_USER.create(key(app))?;
    key.set_string("DisplayName", name)?;
    match std::path::absolute(icon) {
        Ok(icon) if icon.is_file() => key.set_string("IconUri", icon.to_string_lossy()),
        _ => key.remove_value("IconUri").or(Ok(())),
    }
}

fn activate(event: &IInspectable, input: &HSTRING, activated: Activated) -> Result<()> {
    let event: ToastActivatedEventArgs = event.cast()?;
    let typed = event
        .UserInput()
        .and_then(|values| values.Lookup(input))
        .and_then(|value| value.cast::<IPropertyValue>())
        .and_then(|value| value.GetString())
        .unwrap_or_default();
    if let (Ok(arguments), Ok(typed)) = (char_p::Box::try_from(event.Arguments()?.to_string()), char_p::Box::try_from(typed.to_string())) {
        activated(arguments.as_ref().into(), typed.as_ref().into());
    }
    Ok(())
}

impl Toasts {
    fn connect(app: &str, name: &str, icon: &str, input: &str, activated: Activated) -> Result<Self> {
        register(app, name, icon)?;
        let app = HSTRING::from(app);
        Ok(Self {
            notifier: ToastNotificationManager::CreateToastNotifierWithId(&app)?,
            input: HSTRING::from(input),
            app,
            activated,
            shown: Arc::default(),
        })
    }

    fn setting(&self) -> u32 {
        match self.notifier.Setting() {
            Ok(NotificationSetting::Enabled) => ENABLED,
            Ok(_) => DISABLED,
            Err(error) if error.code() == NOTHING_SHOWN_YET => ENABLED,
            Err(_) => UNAVAILABLE,
        }
    }

    fn show(&self, xml: &str, tag: &str, group: &str) -> Result<()> {
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        toast.SetTag(&HSTRING::from(tag))?;
        toast.SetGroup(&HSTRING::from(group))?;
        let (input, activated) = (self.input.clone(), self.activated);
        let token = toast.Activated(&TypedEventHandler::new(move |_, event: Ref<IInspectable>| activate(event.ok()?, &input, activated)))?;
        let entry = Shown { tag: tag.into(), group: group.into(), toast, token, missed: None };
        self.remove(tag, group)?;
        self.notifier.Show(&entry.toast)?;
        let kept = {
            let mut shown = self.shown();
            shown.push(entry);
            shown.len()
        };
        if kept.is_multiple_of(SWEPT_EVERY) {
            let toasts = self.clone();
            thread::spawn(move || toasts.sweep());
        }
        Ok(())
    }

    fn shown(&self) -> MutexGuard<'_, Vec<Shown>> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn forget(&self, gone: impl Fn(&mut Shown) -> bool) {
        let gone: Vec<Shown> = self.shown().extract_if(.., |shown| gone(shown)).collect();
        drop(gone);
    }

    fn sweep(&self) {
        let taken = Instant::now();
        let Ok(history) = self.history() else { return };
        let history: HashSet<(String, String)> = history.into_iter().collect();
        self.forget(|shown| {
            if history.contains(&(shown.group.clone(), shown.tag.clone())) {
                shown.missed = None;
                return false;
            }
            taken.saturating_duration_since(*shown.missed.get_or_insert(taken)) >= GONE_AFTER
        });
    }

    fn history(&self) -> Result<Vec<(String, String)>> {
        let history = ToastNotificationManager::History()?.GetHistoryWithId(&self.app)?;
        history.into_iter().map(|toast| Ok((toast.Group()?.to_string(), toast.Tag()?.to_string()))).collect()
    }

    fn tags(&self, group: &str) -> Result<Vec<String>> {
        Ok(self.history()?.into_iter().filter(|(of, _)| of == group).map(|(_, tag)| tag).collect())
    }

    fn remove(&self, tag: &str, group: &str) -> Result<()> {
        self.forget(|shown| shown.tag == tag && shown.group == group);
        ToastNotificationManager::History()?.RemoveGroupedTagWithId(&HSTRING::from(tag), &HSTRING::from(group), &self.app)
    }

    fn clear(&self) -> Result<()> {
        self.forget(|_| true);
        ToastNotificationManager::History()?.ClearWithId(&self.app)
    }
}

#[ffi_export]
pub fn loom_toasts_connect(app: char_p::Ref<'_>, name: char_p::Ref<'_>, icon: char_p::Ref<'_>, input: char_p::Ref<'_>, activated: extern "C" fn(char_p::Raw, char_p::Raw)) -> bool {
    let connected = Toasts::connect(app.to_str(), name.to_str(), icon.to_str(), input.to_str(), activated).ok();
    let available = connected.is_some();
    *lock() = connected;
    available
}

#[ffi_export]
pub fn loom_toasts_setting() -> u32 {
    toasts(|toasts| Ok(toasts.setting())).unwrap_or(UNAVAILABLE)
}

#[ffi_export]
pub fn loom_toasts_unrestricted() -> bool {
    loom_win32_shell::toasts_unrestricted()
}

#[ffi_export]
pub fn loom_toasts_show(xml: char_p::Ref<'_>, tag: char_p::Ref<'_>, group: char_p::Ref<'_>) -> bool {
    toasts(|toasts| toasts.show(xml.to_str(), tag.to_str(), group.to_str())).is_some()
}

#[ffi_export]
pub fn loom_toasts_list(group: char_p::Ref<'_>, tag: extern "C" fn(char_p::Raw)) -> bool {
    let Some(tags) = toasts(|toasts| toasts.tags(group.to_str())) else { return false };
    for shown in tags {
        if let Ok(shown) = char_p::Box::try_from(shown) {
            tag(shown.as_ref().into());
        }
    }
    true
}

#[ffi_export]
pub fn loom_toasts_remove(tag: char_p::Ref<'_>, group: char_p::Ref<'_>) {
    toasts(|toasts| toasts.remove(tag.to_str(), group.to_str()));
}

#[ffi_export]
pub fn loom_toasts_clear() {
    toasts(|toasts| toasts.clear());
}

#[cfg(test)]
mod tests {
    use super::*;
    use winsafe::HPROCESS;

    extern "C" fn ignore(_: char_p::Raw, _: char_p::Raw) {}

    #[test]
    fn connecting_names_the_app_for_the_user_and_bad_xml_is_refused() {
        let app = "org.telegram.loom.tests";
        let toasts = Toasts::connect(app, "Loom tests", "", "text", ignore).unwrap();
        assert_eq!(CURRENT_USER.open(key(app)).unwrap().get_string("DisplayName").unwrap(), "Loom tests");
        assert!(toasts.show("<toast><visual>", "1", "tests").is_err());
        assert!(toasts.show("<toast/>", &"1".repeat(65), "tests").is_err());
        CURRENT_USER.remove_tree(key(app)).unwrap();
    }

    struct Listener(Toasts);

    impl Listener {
        fn new(name: &str) -> Self {
            let app = format!("org.telegram.loom.{name}.{}", std::process::id());
            Self(Toasts::connect(&app, "Loom tests", "", "text", ignore).unwrap())
        }

        fn show(&self, tag: usize) {
            let xml = "<toast><visual><binding template='ToastGeneric'><text>Text</text></binding></visual><audio silent='true'/></toast>";
            self.0.show(xml, &tag.to_string(), "tests").unwrap();
        }

        fn heard(&self) -> Vec<usize> {
            let mut tags: Vec<usize> = self.0.shown().iter().map(|shown| shown.tag.parse().unwrap()).collect();
            tags.sort_unstable();
            tags
        }

        fn settle(&self) {
            self.0.sweep();
            thread::sleep(GONE_AFTER);
            self.0.sweep();
        }

        fn dismiss(&self, tag: usize) {
            let history = ToastNotificationManager::History().unwrap();
            history.RemoveGroupedTagWithId(&HSTRING::from(tag.to_string()), &HSTRING::from("tests"), &self.0.app).unwrap();
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            let _ = self.0.clear();
            let _ = CURRENT_USER.remove_tree(key(&self.0.app.to_string()));
        }
    }

    #[test]
    fn a_notification_that_windows_still_has_is_answered_however_old() {
        let toasts = Listener::new("kept");
        (0..5 * SWEPT_EVERY).for_each(|tag| toasts.show(tag));
        thread::sleep(Duration::from_secs(1));
        toasts.settle();
        let mut still: Vec<usize> = toasts.0.tags("tests").unwrap().iter().map(|tag| tag.parse().unwrap()).collect();
        still.sort_unstable();
        assert!(!still.is_empty());
        assert_eq!(toasts.heard(), still);
    }

    #[test]
    fn a_notification_that_is_gone_is_no_longer_listened_to() {
        let toasts = Listener::new("gone");
        (0..4).for_each(|tag| toasts.show(tag));
        toasts.show(1);
        assert_eq!(toasts.heard(), [0, 1, 2, 3]);
        toasts.0.remove("2", "tests").unwrap();
        assert_eq!(toasts.heard(), [0, 1, 3]);
        toasts.dismiss(0);
        toasts.0.sweep();
        toasts.0.sweep();
        assert_eq!(toasts.heard(), [0, 1, 3]);
        toasts.settle();
        assert_eq!(toasts.heard(), [1, 3]);
        toasts.0.clear().unwrap();
        assert!(toasts.heard().is_empty());
    }

    #[test]
    fn notifications_that_are_gone_give_their_handles_back() {
        let toasts = Listener::new("handles");
        let handles = || HPROCESS::GetCurrentProcess().GetProcessHandleCount().unwrap();
        let show_and_dismiss = |tags: std::ops::Range<usize>| {
            for tag in tags {
                toasts.show(tag);
                toasts.dismiss(tag);
            }
            toasts.settle();
            handles()
        };
        let before = show_and_dismiss(0..4 * SWEPT_EVERY);
        let after = show_and_dismiss(4 * SWEPT_EVERY..16 * SWEPT_EVERY);
        assert!(after < before + 300, "{before} {after}");
    }

    #[test]
    fn a_program_shows_its_icon_only_while_the_picture_exists() {
        let app = format!("org.telegram.loom.test.{}", std::process::id());
        let icon = std::env::temp_dir().join(format!("{app}.png"));
        std::fs::write(&icon, []).unwrap();
        let shown = |name: &str, icon: &str| {
            register(&app, name, icon).unwrap();
            let key = CURRENT_USER.open(key(&app)).unwrap();
            (key.get_string("DisplayName").unwrap(), key.get_string("IconUri").ok())
        };
        let path = icon.to_str().unwrap();
        let (with, slashes) = (shown("One", path), shown("Two", &path.replace('\\', "/")));
        std::fs::remove_file(&icon).unwrap();
        let (gone, without) = (shown("Three", path), shown("Four", ""));
        CURRENT_USER.remove_tree(key(&app)).unwrap();
        assert_eq!(with, ("One".into(), Some(path.into())));
        assert_eq!(slashes, ("Two".into(), Some(path.into())));
        assert_eq!(gone, ("Three".into(), None));
        assert_eq!(without, ("Four".into(), None));
    }
}
