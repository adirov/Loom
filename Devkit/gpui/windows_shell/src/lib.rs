#![allow(unsafe_code)]

mod pictures;
pub mod assistive;
pub mod caption;
pub mod fault;
#[cfg(feature = "device-loss")]
pub mod graphics;
pub mod hello;
pub mod menus;
pub mod passkey_creation;
pub mod preview;
mod quiet_hours;
pub mod raw_input;
pub mod resources;
pub mod screen_share;
pub mod session;
pub mod speech;
pub mod spelling;
pub mod web;
pub mod webcam;

pub use pictures::{Picture, icon, nv12, thumbnail};
use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::LazyLock;
use windows::ApplicationModel::DataTransfer::DataTransferManager;
use windows::UI::Notifications::{ToastNotificationManager, ToastNotificationMode};
use windows::Win32::{
    Foundation::{E_INVALIDARG, HANDLE, HWND},
    Globalization::LCIDToLocaleName,
    Media::Audio::{Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender},
    Storage::{
        EnhancedStorage::PKEY_AppUserModel_ID,
        Packaging::Appx::{APPLICATION_USER_MODEL_ID_MAX_LENGTH, GetApplicationUserModelId},
    },
    System::Com::{CLSCTX_ALL, CoCreateInstance, CoIncrementMTAUsage, CoTaskMemFree as free},
    UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL},
    UI::Shell::{
        ASSOCF_INIT_IGNOREUNKNOWN, ASSOCF_IS_PROTOCOL, ASSOCSTR_PROGID, AssocQueryStringW, BHID_Transfer, FOLDERID_RecycleBinFolder, IDataTransferManagerInterop, IShellItem,
        ITransferSource, KF_FLAG_DEFAULT, PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow}, QUERY_USER_NOTIFICATION_STATE, QUNS_ACCEPTS_NOTIFICATIONS,
        SEE_MASK_FLAG_NO_UI, SEE_MASK_IDLIST, SEE_MASK_NOASYNC, SHCreateItemFromParsingName, SHELLEXECUTEINFOW, SHGetIDListFromObject,
        SHGetKnownFolderItem, SHQueryUserNotificationState, SIGDN_FILESYSPATH, ShellExecuteExW, TSF_NORMAL,
    },
    UI::WindowsAndMessaging::InternalGetWindowText,
};
use windows::core::{HSTRING, PWSTR, Result, factory};

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHParseDisplayName(
        name: *const u16,
        bind_context: *mut c_void,
        pidl: *mut *mut c_void,
        attributes_in: u32,
        attributes_out: *mut u32,
    ) -> i32;
    fn SHOpenFolderAndSelectItems(
        folder: *const c_void,
        count: u32,
        items: *const *const c_void,
        flags: u32,
    ) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(value: *mut c_void);
}

fn wide(path: &str) -> Vec<u16> {
    OsStr::new(path).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn reveal(folder: &str, files: &[String]) -> bool {
    unsafe {
        let folder_wide = wide(folder);
        let mut folder_pidl: *mut c_void = std::ptr::null_mut();
        if SHParseDisplayName(
            folder_wide.as_ptr(),
            std::ptr::null_mut(),
            &mut folder_pidl,
            0,
            std::ptr::null_mut(),
        ) < 0
            || folder_pidl.is_null()
        {
            return false;
        }
        let mut allocated: Vec<*mut c_void> = Vec::new();
        let mut items: Vec<*const c_void> = Vec::new();
        for file in files {
            let file_wide = wide(file);
            let mut pidl: *mut c_void = std::ptr::null_mut();
            if SHParseDisplayName(
                file_wide.as_ptr(),
                std::ptr::null_mut(),
                &mut pidl,
                0,
                std::ptr::null_mut(),
            ) >= 0
                && !pidl.is_null()
            {
                allocated.push(pidl);
                items.push(pidl);
            }
        }
        let shown = if items.is_empty() {
            Path::new(folder).is_dir() && open(folder).is_ok()
        } else {
            SHOpenFolderAndSelectItems(folder_pidl, items.len() as u32, items.as_ptr(), 0) >= 0
        };
        for pidl in allocated {
            CoTaskMemFree(pidl);
        }
        CoTaskMemFree(folder_pidl);
        shown
    }
}

static APARTMENT: LazyLock<bool> = LazyLock::new(|| unsafe { CoIncrementMTAUsage() }.is_ok());

pub fn audible() -> Result<bool> {
    LazyLock::force(&APARTMENT);
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let volume: IAudioEndpointVolume = devices.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
        Ok(!volume.GetMute()?.as_bool() && volume.GetMasterVolumeLevelScalar()? > 0.)
    }
}

fn unrestricted(mode: Result<ToastNotificationMode>, state: Result<QUERY_USER_NOTIFICATION_STATE>) -> bool {
    matches!((mode, state), (Ok(ToastNotificationMode::Unrestricted), Ok(QUNS_ACCEPTS_NOTIFICATIONS)))
}

fn notification_mode() -> Result<ToastNotificationMode> {
    ToastNotificationManager::GetDefault()?.NotificationMode()
}

fn known(mode: Result<ToastNotificationMode>, quiet_hours: impl FnOnce() -> Option<ToastNotificationMode>) -> Result<ToastNotificationMode> {
    mode.or_else(|error| quiet_hours().ok_or(error))
}

pub fn toasts_unrestricted() -> bool {
    unrestricted(known(notification_mode(), quiet_hours::mode), unsafe { SHQueryUserNotificationState() })
}

fn item(path: &str) -> Result<IShellItem> {
    if path.split('\\').any(|name| name.ends_with(['.', ' '])) {
        return Err(E_INVALIDARG.into());
    }
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }
}

pub fn open(path: &str) -> Result<()> {
    unsafe {
        let list = SHGetIDListFromObject(&item(path)?)?;
        let opened = ShellExecuteExW(&mut SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_IDLIST | SEE_MASK_NOASYNC,
            nShow: 1,
            lpIDList: list.cast(),
            ..Default::default()
        });
        free(Some(list.cast()));
        opened
    }
}

pub fn recycle(path: &str) -> Result<String> {
    unsafe {
        let item = item(path)?;
        let bin: IShellItem = SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
        let source: ITransferSource = item.GetParent()?.BindToHandler(None, &BHID_Transfer)?;
        let name = source.RecycleItem(&item, &bin, TSF_NORMAL.0 as u32)?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = name.to_string();
        free(Some(name.0.cast()));
        Ok(path?)
    }
}

pub fn program(scheme: &str) -> Option<String> {
    let mut text = [0; 256];
    let mut length = text.len() as u32;
    let found = unsafe { AssocQueryStringW(ASSOCF_IS_PROTOCOL | ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_PROGID, &HSTRING::from(scheme), None, Some(PWSTR(text.as_mut_ptr())), &mut length) };
    (found.0 == 0).then(|| String::from_utf16_lossy(&text[..length as usize]).trim_end_matches('\0').to_owned())
}

pub fn process_app(process: u64) -> Option<String> {
    let mut text = [0; APPLICATION_USER_MODEL_ID_MAX_LENGTH as usize];
    let mut length = text.len() as u32;
    let found = unsafe { GetApplicationUserModelId(HANDLE(process as _), &mut length, Some(PWSTR(text.as_mut_ptr()))) };
    found.is_ok().then(|| String::from_utf16_lossy(&text[..length as usize]).trim_end_matches('\0').to_owned())
}

pub fn window_app(window: u64) -> Result<String> {
    LazyLock::force(&APARTMENT);
    let id = unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(HWND(window as _))?.GetValue(&PKEY_AppUserModel_ID)? };
    Ok(id.to_string())
}

pub fn window_title(window: u64) -> String {
    let mut text = [0; 1024];
    let length = unsafe { InternalGetWindowText(HWND(window as _), &mut text) };
    String::from_utf16_lossy(&text[..length as usize])
}

fn described(layout: HKL) -> (u64, String) {
    let handle = layout.0 as u64;
    let mut name = [0; 85];
    let length = unsafe { LCIDToLocaleName(handle as u32 & 0xffff, Some(&mut name), 0) };
    (handle, String::from_utf16_lossy(&name[..length as usize]).trim_end_matches('\0').to_owned())
}

pub fn layouts() -> Vec<(u64, String)> {
    let mut layouts = vec![HKL::default(); unsafe { GetKeyboardLayoutList(None) } as usize];
    let count = unsafe { GetKeyboardLayoutList(Some(&mut layouts)) };
    layouts.into_iter().take(count as usize).map(described).collect()
}

pub fn active_layout() -> (u64, String) {
    described(unsafe { GetKeyboardLayout(0) })
}

pub fn share_manager(window: u64) -> Result<DataTransferManager> {
    unsafe { factory::<DataTransferManager, IDataTransferManagerInterop>()?.GetForWindow(HWND(window as _)) }
}

pub fn show_share(window: u64) -> Result<()> {
    unsafe { factory::<DataTransferManager, IDataTransferManagerInterop>()?.ShowShareUIForWindow(HWND(window as _)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::E_NOINTERFACE;

    #[test]
    fn toasts_are_unrestricted_only_when_the_mode_and_the_shell_both_say_so() {
        let modes: Vec<_> = (0..4).map(|mode| Ok(ToastNotificationMode(mode))).chain([Err(E_INVALIDARG.into())]).collect();
        let states: Vec<_> = (0..9).map(|state| Ok(QUERY_USER_NOTIFICATION_STATE(state))).chain([Err(E_INVALIDARG.into())]).collect();
        let pairs = modes.iter().flat_map(|mode| states.iter().map(move |state| (mode.clone(), state.clone())));
        let free: Vec<_> = pairs.filter(|(mode, state)| unrestricted(mode.clone(), state.clone())).collect();
        assert_eq!(free, [(Ok(ToastNotificationMode::Unrestricted), Ok(QUNS_ACCEPTS_NOTIFICATIONS))]);
    }

    #[test]
    fn a_windows_without_a_notification_mode_answers_from_its_quiet_hours() {
        let missing = || Err(E_NOINTERFACE.into());
        for mode in (0..3).map(ToastNotificationMode) {
            assert_eq!(known(missing(), || Some(mode)), Ok(mode));
            assert_eq!(known(Ok(mode), || None), Ok(mode));
        }
        assert_eq!(known(missing(), || None), missing());
    }

    #[test]
    fn the_quiet_hours_are_the_notification_mode() {
        if let (Some(quiet), Ok(mode)) = (quiet_hours::mode(), notification_mode()) {
            assert_eq!(quiet, mode);
        }
    }
}
