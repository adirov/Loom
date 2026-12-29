use super::{named_pictures::HostPicture, still};
use loom_render::motion::{FrameAsk, FrameInfo, FrameShown, FrameStore, MAX_KEY_BYTES, frame_key};
use safer_ffi::prelude::*;
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::HashSet,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

struct Picture(still::DerivedImage);

impl Drop for Picture {
    fn drop(&mut self) {
        if super::STORE.try_with(|_| ()).is_ok() {
            still::loom_image_close_derived(self.0);
        }
    }
}

thread_local! {
    static STORE: RefCell<FrameStore<Picture>> = RefCell::default();
    static ARRIVED: Cell<u64> = const { Cell::new(0) };
    static FORGOTTEN: Cell<u64> = const { Cell::new(0) };
    static NEVER_KEY: RefCell<HashSet<u64>> = RefCell::default();
    static REFUSED: RefCell<HashSet<String>> = RefCell::default();
}

static OWNERS: AtomicU64 = AtomicU64::new(1);

pub fn owner() -> u64 {
    OWNERS.fetch_add(1, Ordering::Relaxed)
}

pub fn arrived() -> u64 {
    ARRIVED.get()
}

fn now() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

pub fn age() {
    STORE.with_borrow_mut(|store| store.age(now()));
}

pub fn begin(owner: u64, is_active: bool) {
    let (now, generation) = (now(), super::GENERATION.load(Ordering::Acquire));
    STORE.with_borrow_mut(|store| {
        if FORGOTTEN.replace(generation) != generation {
            store.retain_pixels(|picture| still::loom_image_derived_exists(picture.0));
        }
        store.begin(owner, now, is_active, false);
    });
}

pub fn show(owner: u64, element: u64, name: &str, width: u32, height: u32) -> (HostPicture, FrameShown) {
    if frame_key(name).is_none_or(|key| key.len() > MAX_KEY_BYTES)
        && REFUSED.with_borrow_mut(|refused| refused.len() < 64 && refused.insert(name.chars().take(200).collect()))
    {
        eprintln!("loom: refused {name:.200}: the name is frames:KEY:loop|once|still[:option=value], KEY has no colon and at most {MAX_KEY_BYTES} bytes");
    }
    STORE.with_borrow_mut(|store| {
        let shown = store.show(owner, element, name, width, height);
        let image = match store.pixels(owner, element) {
            Some(picture) => HostPicture { id: picture.0.id, width: f64::from(width), height: f64::from(height), has_tint: !shown.tintable, ..Default::default() },
            None => HostPicture::default(),
        };
        (image, shown)
    })
}

pub fn end(owner: u64) {
    STORE.with_borrow_mut(|store| store.end(owner));
}

pub fn close(owner: u64) {
    let _ = STORE.try_with(|store| store.try_borrow_mut().map(|mut store| store.close(owner)));
}

#[ffi_export]
pub fn loom_frames_never_key(page: u64, never_key: bool) {
    NEVER_KEY.with_borrow_mut(|pages| {
        if !never_key {
            pages.remove(&page);
        } else if pages.insert(page) {
            pages.retain(|&known| known == page || loom_bridge::is_kept(known));
        }
    });
}

pub fn is_never_key(page: u64) -> bool {
    NEVER_KEY.with_borrow(|pages| pages.contains(&page))
}

fn answered() {
    ARRIVED.set(ARRIVED.get().wrapping_add(1));
    crate::desktop::window::loom_host_redraw();
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomFrameAsk {
    pub kind: u32,
    pub width: u32,
    pub height: u32,
    pub first: u32,
    pub count: u32,
    pub step: u32,
    pub request: u64,
    pub key_length: u32,
}

#[ffi_export]
pub fn loom_frames_take_ask(mut key: c_slice::Mut<'_, u8>) -> LoomFrameAsk {
    let Some(ask) = STORE.with_borrow_mut(FrameStore::take_ask) else {
        return LoomFrameAsk::default();
    };
    let (mut answer, name) = match ask {
        FrameAsk::Open { key } => (LoomFrameAsk { kind: 1, ..Default::default() }, key),
        FrameAsk::Frames { request, frame, first, count, step } => {
            let answer = LoomFrameAsk {
                kind: 2,
                request,
                width: frame.width,
                height: frame.height,
                first: first as u32,
                count: count as u32,
                step: step as u32,
                key_length: 0,
            };
            (answer, frame.key)
        }
        FrameAsk::Close { key } => (LoomFrameAsk { kind: 3, ..Default::default() }, key),
    };
    let length = name.len().min(key.len());
    key[..length].copy_from_slice(&name.as_bytes()[..length]);
    answer.key_length = length as u32;
    answer
}

fn text<'a>(key: &'a c_slice::Ref<'_, u8>) -> &'a str {
    std::str::from_utf8(key).unwrap_or_default()
}

#[ffi_export]
pub fn loom_frames_opened(key: c_slice::Ref<'_, u8>, width: u32, height: u32, frames: u32, rate: u32, tintable: bool) {
    let info = FrameInfo { width, height, frames: frames as usize, rate, tintable };
    STORE.with_borrow_mut(|store| store.opened(text(&key), info));
    answered();
}

#[ffi_export]
pub fn loom_frames_open_failed(key: c_slice::Ref<'_, u8>) {
    STORE.with_borrow_mut(|store| store.open_failed(text(&key)));
    answered();
}

#[ffi_export]
pub fn loom_frames_deliver(request: u64, row_bytes: u32, bytes: c_slice::Ref<'_, u8>) -> bool {
    let row_bytes = row_bytes as usize;
    let accepted = STORE.with_borrow_mut(|store| {
        store.deliver_with(request, row_bytes, &bytes, |frame, pixels| {
            let row = frame.width as usize * 4;
            let tight: Cow<'_, [u8]> = if row_bytes == row {
                pixels.into()
            } else {
                pixels.chunks_exact(row_bytes).flat_map(|line| &line[..row]).copied().collect()
            };
            let image = still::loom_image_derive((&tight[..]).into(), frame.width);
            (image.id != 0).then(|| Picture(image))
        })
    });
    answered();
    accepted
}

#[ffi_export]
pub fn loom_frames_failed(request: u64) {
    STORE.with_borrow_mut(|store| store.frames_failed(request));
    answered();
}
