#[path = "proof_pictures.rs"]
mod proof_pictures;
#[path = "first_pictures.rs"]
mod first_pictures;
#[path = "desktop_symbol_fill.rs"]
mod symbol_fill;
use super::{loom_image_session, runtime_samples::Samples, still, symbol};
use loom_render::{
    Frame,
    geometry::Affine,
    list::{Error, Revision},
    page_images::{ImageAsset, ImageTransition, LeavingPicture, PageImages},
    page_paint::ImageRequest,
    placement::Placement,
    runtime::{KeptRange, Size, Snapshot},
    stand_in::StandIn,
};
use safer_ffi::prelude::*;
use std::{cell::{Cell, RefCell}, collections::{HashMap, HashSet}, rc::Rc};

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct HostPicture {
    pub id: u32,
    pub miss: u8,
    pub registered: bool,
    pub width: f64,
    pub height: f64,
    pub ticket: u64,
    pub template: bool,
    pub has_tint: bool,
    pub is_hosted: bool,
    pub is_lent: bool,
    pub fallback_tint: u32,
    pub fallback_end: u32,
    pub leaving: u32,
    pub leaving_width: f64,
    pub leaving_height: f64,
    pub arrival: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PictureState { Ready, Pending, Absent, Failed }

impl HostPicture {
    pub fn state(self) -> PictureState {
        match (self.id, self.miss) {
            (0, 0) => PictureState::Pending,
            (0, 1) => PictureState::Absent,
            (0, _) => PictureState::Failed,
            _ if self.width > 0. && self.height > 0. && self.width.is_finite() && self.height.is_finite() => PictureState::Ready,
            _ => PictureState::Failed,
        }
    }

    pub fn placeholder(&self) -> Option<u32> {
        (self.id == 0 && self.has_tint && self.fallback_tint & 255 != 0).then_some(self.fallback_tint)
    }

    pub fn is_inked(&self) -> bool {
        self.has_tint && self.fallback_tint == 0
    }

    fn leaving(&self) -> Option<LeavingPicture> {
        (self.leaving != 0).then_some(LeavingPicture {
            handle: self.leaving,
            size: Size { width: self.leaving_width, height: self.leaving_height },
            progress: self.arrival.clamp(0., 1.) as f32,
        })
    }
}

#[ffi_export]
pub fn loom_host_page_borrowed_picture(id: u32, scale: f64, template: bool, hosted: bool, lent: bool,
                                      leaving: u32, leaving_scale: f64, arrival: f64) -> HostPicture {
    super::STORE.with_borrow(|store| {
        let size = |handle: u32, scale: f64| {
            let media = store.items.get(handle.checked_sub(1)? as usize)?;
            if media.failed || !scale.is_finite() || scale <= 0. { return None; }
            if media.size == (0, 0) && media.handle == 0 && media.ticket == 0 { return None; }
            Some((f64::from(media.size.0) / scale, f64::from(media.size.1) / scale))
        };
        let Some((width, height)) = size(id, scale) else { return HostPicture { miss: 2, ..Default::default() }; };
        if width == 0. || height == 0. { return HostPicture::default(); }
        let mut picture = HostPicture { id, width, height, template, is_hosted: hosted, is_lent: lent, ..Default::default() };
        if let Some((w, h)) = size(leaving, leaving_scale) && w > 0. && h > 0. {
            (picture.leaving, picture.leaving_width, picture.leaving_height, picture.arrival) = (leaving, w, h, arrival);
        }
        picture
    })
}

#[cfg(feature = "capture")]
#[path = "hosted_frames.rs"]
mod hosted_frames;

type Relation = extern "C" fn(char_p::Raw, char_p::Raw) -> u8;
thread_local! { static RELATION: Cell<Option<Relation>> = const { Cell::new(None) }; }

#[ffi_export]
pub fn loom_host_page_image_relation(ask: Option<Relation>) {
    RELATION.set(ask);
}

fn same_content(old: &str, new: &str) -> Option<bool> {
    let ask = RELATION.get()?;
    let old = char_p::Box::try_from(old.to_owned()).ok()?;
    let new = char_p::Box::try_from(new.to_owned()).ok()?;
    match ask(old.as_ref().into(), new.as_ref().into()) {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

struct HostedFade {
    old: String,
    next: String,
    start: Option<f64>,
    seen: u64,
    time: f64,
}

type Resolve = extern "C" fn(char_p::Raw, char_p::Raw, f64, f64, f64, u32) -> HostPicture;
thread_local! { static RESOLVE: Cell<Option<Resolve>> = const { Cell::new(None) }; }

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct RegisteredAsset { pub version: u64, pub handle: u32 }

type AssetVersion = extern "C" fn(char_p::Raw) -> RegisteredAsset;
thread_local! {
    static ASSET_VERSION: Cell<Option<AssetVersion>> = const { Cell::new(None) };
    static ASSET_EPOCH: Cell<u64> = const { Cell::new(0) };
}

#[ffi_export]
pub fn loom_host_page_image_versions(source: Option<AssetVersion>) {
    ASSET_VERSION.set(source);
    loom_host_page_registered_image_changed();
}

#[ffi_export]
pub fn loom_host_page_registered_image_changed() {
    ASSET_EPOCH.set(ASSET_EPOCH.get().wrapping_add(1));
}

#[derive(Clone, Copy)]
struct Registration {
    epoch: u64,
    asset: RegisteredAsset,
    decoding: bool,
}

impl Registration {
    fn read(name: char_p::Ref<'_>, image: HostPicture) -> Option<Self> {
        let asset = ASSET_VERSION.get()?(name.into());
        if asset.version == 0 { return None; }
        let decoding = image.state() == PictureState::Pending && asset.handle != 0;
        if decoding && super::loom_image_state(asset.handle) != 0 { return None; }
        Some(Self { epoch: ASSET_EPOCH.get(), asset, decoding })
    }

    fn current(mut self, name: char_p::Ref<'_>) -> Option<Self> {
        if self.epoch != ASSET_EPOCH.get() {
            if ASSET_VERSION.get()?(name.into()) != self.asset { return None; }
            self.epoch = ASSET_EPOCH.get();
        }
        (!self.decoding || super::loom_image_state(self.asset.handle) == 0).then_some(self)
    }
}

#[derive(Clone, Copy)]
struct CheckedPicture {
    image: HostPicture,
    registration: Option<Registration>,
    epoch: u64,
}

#[derive(Clone, Eq, Hash, PartialEq)]
struct Asked {
    name: String,
    mode: String,
    size: [u64; 2],
    scale: u64,
    current: u32,
    slot: bool,
}

thread_local! { static CHILD: Cell<u64> = const { Cell::new(0) }; }

#[ffi_export]
pub fn loom_host_page_image_child() -> u64 {
    CHILD.get()
}

pub(crate) struct ChildImages(u64);

impl ChildImages {
    pub(crate) fn enter(handle: u64) -> Self {
        Self(CHILD.replace(handle))
    }
}

impl Drop for ChildImages {
    fn drop(&mut self) {
        CHILD.set(self.0);
    }
}

#[ffi_export]
pub fn loom_host_page_image_source(source: Option<Resolve>) {
    RESOLVE.set(source);
    loom_host_page_registered_image_changed();
}

thread_local! { static MEDIA: Cell<Option<Resolve>> = const { Cell::new(None) }; }

#[ffi_export]
pub fn loom_host_page_media_source(source: Option<Resolve>) {
    MEDIA.set(source);
}

fn slot_picture(
    name: &str,
    mode: &str,
    width: f64,
    height: f64,
    scale: f64,
    seconds: f64,
    current: u32,
) -> HostPicture {
    if let Some(resolve) = MEDIA.get().or_else(|| RESOLVE.get())
        && let (Ok(n), Ok(m)) = (
            char_p::Box::try_from(name.to_owned()),
            char_p::Box::try_from(mode.to_owned()),
        )
    {
        return resolve(
            n.as_ref().into(),
            m.as_ref().into(),
            width,
            height,
            scale,
            current,
        );
    }
    #[cfg(feature = "capture")]
    if std::env::var_os("LOOM_PROOF_SLOT_ROOT").is_some() || std::env::var_os("LOOM_PROOF_BENCH_PICTURES").is_some() {
        return hosted_frames::fixture(name, width.max(height) * scale, seconds);
    }
    let _ = seconds;
    HostPicture::default()
}

fn ticket(image: HostPicture) -> Option<still::DerivedImage> {
    (image.ticket != 0).then_some(still::DerivedImage { id: image.id, ticket: image.ticket })
}

const SYMBOL_LIMIT: usize = 256;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct SymbolKey {
    name: String,
    points: u32,
    weight: u32,
    scale: u32,
    fills: bool,
}

struct Symbol {
    image: Option<symbol::SymbolImage>,
    used: Rc<Cell<u64>>,
}

struct HostRequest {
    name: char_p::Box,
    mode: char_p::Box,
    size: [f64; 2],
    scale: f64,
    current: u32,
    slot: bool,
    answer: HostPicture,
    checked: Cell<Option<u64>>,
    registration: Cell<Option<Registration>>,
    stamp: u32,
    used: Cell<u64>,
}

impl HostRequest {
    fn answered(name: &str, mode: &str, size: [f64; 2], scale: f64, current: u32, slot: bool, frame: u64, checked: Option<CheckedPicture>) -> Option<Self> {
        let name = char_p::Box::try_from(name.to_string()).ok()?;
        let mode = char_p::Box::try_from(mode.to_string()).ok()?;
        let mut request = Self { name, mode, size, scale, current, slot, answer: HostPicture::default(), checked: Cell::new(None), registration: Cell::new(None), stamp: 0, used: Cell::new(frame) };
        let checked = checked.and_then(|mut seen| {
            if let Some(version) = seen.registration {
                seen.registration = Some(version.current(request.name.as_ref())?);
            } else if seen.epoch != ASSET_EPOCH.get() { return None; }
            Some(seen)
        }).unwrap_or_else(|| request.query());
        request.answer = checked.image;
        request.registration.set(checked.registration);
        request.stamp = super::loom_image_stamp(request.answer.id);
        Some(request)
    }

    fn holds(&self, answer: HostPicture) -> bool {
        answer == self.answer && (answer.id == 0 || super::loom_image_stamp(answer.id) == self.stamp)
    }

    fn current_registration(&self) -> Option<Registration> {
        let previous = self.registration.get()?;
        let version = previous.current(self.name.as_ref())?;
        if version.epoch != previous.epoch { self.registration.set(Some(version)); }
        Some(version)
    }

    fn registered(&self) -> Option<CheckedPicture> {
        let version = self.current_registration()?;
        Some(CheckedPicture { image: self.answer, registration: Some(version), epoch: version.epoch })
    }

    fn poll(&self) -> CheckedPicture {
        self.registered().unwrap_or_else(|| self.query())
    }

    fn query(&self) -> CheckedPicture {
        let [width, height] = self.size;
        let epoch = ASSET_EPOCH.get();
        let image = MEDIA.get().filter(|_| self.slot).or_else(|| RESOLVE.get()).map(|resolve| {
            resolve(self.name.as_ref().into(), self.mode.as_ref().into(), width, height, self.scale, self.current)
        }).unwrap_or_default();
        let registration = if image.registered && image.ticket == 0 && ASSET_EPOCH.get() == epoch {
            Registration::read(self.name.as_ref(), image)
        } else { None };
        CheckedPicture { image, registration, epoch }
    }
}

#[derive(Default)]
enum Origin {
    #[default]
    Other,
    Host(Rc<HostRequest>),
    Symbol(Rc<Cell<u64>>, Option<Rc<HostRequest>>),
}

struct Hold {
    id: u32,
    stamp: u32,
    origin: Origin,
}

pub type StandIns = Rc<RefCell<HashSet<String>>>;

#[derive(Default)]
pub struct NamedPictures {
    session: u64,
    pub proof_appearance: Option<bool>,
    pub stands_in: Option<StandIns>,
    catalog: std::collections::HashMap<(bool, String), HostPicture>,
    symbols: HashMap<SymbolKey, Symbol>,
    origin: Origin,
    holds: Vec<Hold>,
    last_holds: Vec<Hold>,
    frame: u64,
    owned: Vec<still::DerivedImage>,
    slot_images: Vec<still::DerivedImage>,
    samples: Samples,
    reported: HashSet<String>,
    grouped: Vec<u32>,
    pub missing: std::collections::BTreeSet<String>,
    revision: Option<Revision>,
    pending_gray: Vec<u32>,
    asked: HashMap<Asked, Rc<HostRequest>>,
    checked_answers: HashMap<Asked, CheckedPicture>,
    asked_slots: bool,
    fades: HashMap<u32, LeavingPicture>,
    pub(crate) time: f64,
    changes: HashMap<u64, HostedFade>,
    is_asked: bool,
    arrivals: u64,
    firsts: first_pictures::FirstPictures,
}

fn is_live(session: u64) -> bool {
    super::STORE
        .try_with(|s| s.borrow().generation == session)
        .unwrap_or(false)
}

impl NamedPictures {
    fn finish_requests(&mut self, all: bool) {
        if std::mem::take(&mut self.asked_slots) || all {
            self.checked_answers.clear();
            for (key, request) in self.asked.extract_if(|key, _| all || key.slot) {
                if let Some(answer) = request.checked.take().map(|epoch| CheckedPicture {
                    image: request.answer, registration: request.registration.get(), epoch,
                }).or_else(|| request.registered()) {
                    self.checked_answers.insert(key, answer);
                }
            }
        }
    }

    pub fn attachments_changed(&mut self) {
        self.begin_slots();
        self.checked_answers.retain(|_, answer| answer.registration.is_some());
        self.arrivals += 1;
    }

    pub fn begin_slots(&mut self) {
        self.finish_requests(false);
        for image in self.slot_images.drain(..) {
            still::loom_image_close_derived(image);
        }
    }

    pub fn slot(
        &mut self,
        name: &str,
        mode: &str,
        width: f64,
        height: f64,
        scale: f64,
        seconds: f64,
        current: u32,
    ) -> HostPicture {
        let image = if RESOLVE.get().is_some() {
            self.request(name, mode, [width, height], scale, current, true).map(|request| request.answer).unwrap_or_default()
        } else {
            slot_picture(name, mode, width, height, scale, seconds, current)
        };
        if image.id == 0 && let Some(dark) = self.proof_appearance {
            return self.proof_sized(name, dark, width, height);
        }
        if image.ticket != 0 {
            self.slot_images.push(still::DerivedImage {
                id: image.id,
                ticket: image.ticket,
            });
        }
        image
    }

    /// Asks the app and remembers the answer, so that `has_arrived` sees another one.
    fn request(&mut self, name: &str, mode: &str, size: [f64; 2], scale: f64, current: u32, slot: bool) -> Option<Rc<HostRequest>> {
        let key = Asked { name: name.to_owned(), mode: mode.to_owned(), size: size.map(f64::to_bits), scale: scale.to_bits(), current, slot };
        if let Some(known) = self.asked.get(&key) && known.answer.ticket == 0
            && (slot || self.is_asked && known.checked.get() == Some(ASSET_EPOCH.get()))
        {
            known.used.set(self.frame);
            return Some(known.clone());
        }
        let checked = self.checked_answers.remove(&key).or_else(|| self.asked.get(&key)?.registered());
        let request = HostRequest::answered(name, mode, size, scale, current, slot, self.frame, checked)?;
        if self.proof_appearance.is_some() {
            return Some(Rc::new(request));
        }
        self.asked_slots |= slot;
        if let Some(known) = self.asked.get(&key) && known.holds(request.answer) {
            known.used.set(self.frame);
            known.registration.set(request.registration.get());
            return Some(known.clone());
        }
        let request = Rc::new(request);
        self.asked.insert(key, request.clone());
        Some(request)
    }

    pub fn arrivals(&self) -> u64 {
        self.arrivals
    }

    pub fn forget_checks(&mut self) {
        self.is_asked = false;
        self.checked_answers.retain(|_, answer| answer.registration.is_some());
        for request in self.asked.values() {
            request.checked.set(None);
        }
    }

    pub fn has_arrived(&mut self) -> bool {
        self.checked_answers.retain(|_, answer| answer.registration.is_some());
        if self.changes.values().any(|change| change.start.is_some() && change.time != self.time)
            || !self.pending_gray.is_empty() && self.pending_gray.iter().any(|&id| self.samples.gray(id).is_some())
        {
            self.pending_gray.clear();
            self.is_asked = false;
            self.revision = None;
            self.arrivals += 1;
            return true;
        }
        if RESOLVE.get().is_none() {
            return false;
        }
        let frame = self.frame;
        let mut requests = self.asked.iter();
        let mut arrival = None;
        self.is_asked = true;
        for (key, request) in requests.by_ref() {
            if request.used.get() != frame || request.answer.ticket != 0 {
                request.checked.set(None);
                continue;
            }
            if let Some(version) = request.current_registration()
                && (request.answer.id == 0 || super::loom_image_stamp(request.answer.id) == request.stamp)
            {
                request.checked.set(Some(version.epoch));
                continue;
            }
            let polled = request.query();
            if !request.holds(polled.image) {
                request.checked.set(None);
                if let Some(image) = ticket(polled.image) {
                    still::loom_image_close_derived(image);
                } else {
                    arrival = Some((key.clone(), polled));
                }
                self.is_asked = false;
                break;
            }
            request.checked.set(Some(polled.epoch));
            request.registration.set(polled.registration);
        }
        if self.is_asked { return false; }
        for (_, request) in requests { request.checked.set(None); }
        self.finish_requests(true);
        if let Some((key, answer)) = arrival { self.checked_answers.insert(key, answer); }
        self.fades.clear();
        self.revision = None;
        self.arrivals += 1;
        true
    }

    /// A picture is taking the place of another one, so the next frame differs.
    pub fn is_fading(&self) -> bool {
        !self.fades.is_empty() || self.changes.values().any(|change| change.start.is_some())
    }

    fn leaving(&self, handle: u32) -> Option<LeavingPicture> {
        self.fades.get(&handle).copied()
    }

    fn is_live(&self) -> bool {
        is_live(self.session)
    }

    fn close_symbols(&mut self, keeps: impl Fn(u64) -> bool) {
        let is_live = self.is_live();
        self.symbols.retain(|_, symbol| {
            let stays = is_live && keeps(symbol.used.get());
            if is_live && !stays && let Some(symbol) = symbol.image {
                symbol::loom_image_symbol_close(symbol.id);
            }
            stays
        });
    }

    fn release_pictures(&mut self) {
        if self.is_live() {
            self.begin_slots();
            for image in self.owned.drain(..) {
                still::loom_image_close_derived(image);
            }
        } else {
            self.owned.clear();
            self.slot_images.clear();
        }
    }

    fn release(&mut self) {
        self.holds.clear();
        self.last_holds.clear();
        self.close_symbols(|_| false);
        self.release_pictures();
    }

    pub fn prepare(&mut self, rows: &mut PageImages, page: &Snapshot<'_, '_>) -> Result<(), Error> {
        self.prepare_scrolled(rows, page, &[])
    }

    fn keep(&mut self, at: u32) -> Option<u32> {
        let hold = self.last_holds.get_mut(at as usize)?;
        let origin = std::mem::take(&mut hold.origin);
        match &origin {
            Origin::Other => return None,
            Origin::Host(request) => {
                if !self.is_asked {
                    let answer = request.poll().image;
                    if !request.holds(answer) {
                        self.owned.extend(ticket(answer));
                        return None;
                    }
                }
                if request.answer.leaving != 0 {
                    return None;
                }
                request.used.set(self.frame);
            }
            Origin::Symbol(used, absent) => {
                used.set(self.frame);
                if let Some(absent) = absent {
                    absent.used.set(self.frame);
                }
            }
        }
        if super::loom_image_stamp(hold.id) != hold.stamp {
            return None;
        }
        if matches!(&origin, Origin::Host(request) if request.answer.is_hosted) {
            self.grouped.push(hold.id);
        }
        self.holds.push(Hold { origin, ..*hold });
        Some(self.holds.len() as u32 - 1)
    }

    fn transition(&mut self, page: &Snapshot<'_, '_>, request: &ImageRequest<'_>, element: u32) -> ImageTransition {
        let key = request.identity.0;
        let name = request.name.as_ref();
        let change = self.changes.remove(&key).filter(|previous| {
            previous.next == name || same_content(&previous.next, name) == Some(true)
        });
        let mut change = if let Some(change) = change {
            change
        } else {
            let Some((old, _, _)) = page.layout.image_fade(element) else { return ImageTransition::Page };
            match same_content(old, name) {
                None => return ImageTransition::Page,
                Some(true) => return ImageTransition::Immediate,
                Some(false) => HostedFade {
                    old: old.to_owned(), next: name.to_owned(), start: None, seen: self.frame, time: self.time,
                },
            }
        };
        if !page.layout.fades_hosted_image(element) {
            return ImageTransition::Immediate;
        }
        let duration = page.layout.image_fade_duration(element);
        let scale = page.layout.layout.scale;
        let frame = request.shape.frame;
        let size = request.asked.unwrap_or([frame.width, frame.height]);
        let mut get = |id| self.request(id, &request.mode, size, scale, request.current_rgba, false).map(|r| r.answer);
        let Some(previous) = get(&change.old).filter(|image| image.is_hosted && image.id != 0) else {
            return ImageTransition::Immediate;
        };
        let Some(image) = get(name) else { return ImageTransition::Immediate };
        let progress = match image.state() {
            PictureState::Pending => 0.,
            PictureState::Ready if image.id != previous.id => {
                let elapsed = self.time - *change.start.get_or_insert(self.time);
                if !elapsed.is_finite() || elapsed < 0. || elapsed >= duration { return ImageTransition::Immediate; }
                (elapsed / duration) as f32
            }
            _ => return ImageTransition::Immediate,
        };
        change.seen = self.frame;
        change.time = self.time;
        if change.next != name { change.next = name.to_owned(); }
        let answer = ImageTransition::Hosted(change.old.clone(), progress);
        self.changes.insert(key, change);
        answer
    }

    fn resolve_row(
        &mut self,
        request: &mut ImageRequest<'_>,
        page: &Snapshot<'_, '_>,
        instance: Option<u32>,
    ) -> Result<Option<(ImageAsset, Option<u32>)>, Error> {
        let Some(asset) = self.resolve(request, page.layout.layout.scale, Some((page, instance)))? else { return Ok(None) };
        let origin = std::mem::take(&mut self.origin);
        let stamp = super::loom_image_stamp(asset.handle);
        let stays = instance.is_some() && request.first.is_none() && !request.inline_emoji && stamp != 0 && !matches!(origin, Origin::Other);
        let hold = stays.then(|| {
            self.holds.push(Hold { id: asset.handle, stamp, origin });
            self.holds.len() as u32 - 1
        });
        Ok(Some((asset, hold)))
    }

    pub fn prepare_scrolled(&mut self, rows: &mut PageImages, page: &Snapshot<'_, '_>, kept: &[KeptRange]) -> Result<(), Error> {
        let revision = Revision::from(page);
        if self.revision.is_some_and(|old| old.session != revision.session || old.resources != revision.resources) {
            loom_host_page_registered_image_changed();
        }
        if self.revision != Some(revision) {
            let last = self.frame;
            let scrolling = !kept.is_empty() && self.symbols.len() < SYMBOL_LIMIT;
            self.close_symbols(|frame| frame == last || scrolling && last.saturating_sub(frame) <= 2);
            self.release_pictures();
            std::mem::swap(&mut self.holds, &mut self.last_holds);
            self.holds.clear();
            self.catalog.clear();
            self.session = loom_image_session();
            self.frame += 1;
            self.samples.begin_frame();
            self.missing.clear();
            self.pending_gray.clear();
            self.fades.clear();
            self.asked.retain(|_, request| request.used.get() == last);
        }
        self.grouped.clear();
        let is_new = rows.prepare_kept(page, Affine::IDENTITY, kept, self, Self::keep, Self::leaving,
            |pictures, request, element| pictures.transition(page, request, element), |pictures, request, instance| {
            pictures.resolve_row(request, page, instance)
        })?;
        if is_new {
            std::mem::swap(&mut rows.grouped, &mut self.grouped);
        }
        self.revision = Some(revision);
        self.is_asked = false;
        self.changes.retain(|_, change| change.seen == self.frame);
        self.firsts.keep(self.frame, |identity| page.session.instances().iter().any(|instance| instance.identity == identity));
        Ok(())
    }

    pub fn answer_inline(&mut self, rows: &mut PageImages, scale: f64) -> Result<(), Error> {
        self.settle();
        rows.answer_inline(|request| self.resolve(request, scale, None))
            .map(|_| ())
    }

    fn settle(&mut self) {
        let session = loom_image_session();
        if self.session != session || self.symbols.len() + self.owned.len() > 512 {
            self.release();
            self.catalog.clear();
            self.session = session;
        }
    }

    pub(super) fn symbol_image(
        &mut self,
        name: &str,
        raw: char_p::Ref<'_>,
        points: f32,
        weight: f32,
        scale: f32,
        fills: bool,
    ) -> Option<symbol::SymbolImage> {
        let key = SymbolKey {
            name: name.to_owned(),
            points: (points + 0.).to_bits(),
            weight: (weight + 0.).to_bits(),
            scale: (scale + 0.).to_bits(),
            fills,
        };
        if let Some(known) = self.symbols.get(&key) {
            known.used.set(self.frame);
            self.origin = Origin::Symbol(known.used.clone(), None);
            return known.image;
        }
        if self.symbols.len() >= SYMBOL_LIMIT {
            let now = self.frame;
            self.close_symbols(|frame| frame == now);
        }
        let made = symbol::loom_image_symbol(raw, points, weight, scale, fills);
        let found = (made.id != 0).then_some(made);
        let used = Rc::new(Cell::new(self.frame));
        self.origin = Origin::Symbol(used.clone(), None);
        self.symbols.insert(key, Symbol { image: found, used });
        found
    }

    pub(crate) fn is_symbol(name: &str) -> bool {
        !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.')
    }

    pub fn natural(&mut self, name: &str, symbol: Option<(f64, f32)>) -> Option<Size> {
        self.settle();
        let art = self.art(name);
        let Some((points, weight)) = symbol.filter(|s| Self::is_symbol(name) && s.0 > 0.) else {
            return art;
        };
        if let Some(art) = art {
            return Self::symbol_size(art, points);
        }
        let named = char_p::Box::try_from(name.to_owned()).ok().filter(|_| name.len() <= 128)?;
        let points = ((points * 2.).round() / 2.).max(1.) as f32;
        self.symbol_image(name, named.as_ref(), points, weight, 1., false)
            .map(|made| Size {
                width: made.w.into(),
                height: made.h.into(),
            })
    }

    fn art(&mut self, name: &str) -> Option<Size> {
        self.plain(name).map(|image| Size { width: image.width, height: image.height })
    }

    pub(crate) fn sprite(&mut self, name: &str, awaiting: &mut bool) -> Option<(usize, usize, Vec<u8>)> {
        let image = self.resolve_plain(name)?;
        if image.id == 0 {
            *awaiting |= image.state() == PictureState::Pending;
            return None;
        }
        let [w, h] = super::runtime_samples::dimensions(image.id);
        if !loom_render::scene_pictures::FillPicture::fits(w, h) {
            return None;
        }
        let pixels = still::image_rgba(image.id);
        *awaiting |= pixels.is_none() && super::awaits_pixels(image.id);
        pixels
    }

    pub(crate) fn texture(&mut self, name: &str, [width, height]: [f64; 2], scale: f64, accent: u32) -> Option<(u32, u32)> {
        let hosted = Some(self.slot(name, "fill", width, height, scale, 0., 0)).filter(|image| image.id != 0);
        let mut image = hosted.or_else(|| self.plain(name));
        if image.is_none() {
            if self.stands_in.is_some() {
                self.report(name);
                image = self.dot(Size { width, height }, scale, accent);
            } else {
                self.missing.insert(name.to_owned());
            }
        }
        image.map(|HostPicture { id, .. }| {
            super::loom_image_keep(id, 0);
            (id, super::loom_image_stamp(id))
        })
    }

    fn plain(&mut self, name: &str) -> Option<HostPicture> {
        let image = self.resolve_plain(name)?;
        (image.id != 0).then_some(image)
    }

    fn resolve_plain(&mut self, name: &str) -> Option<HostPicture> {
        let mut image = HostPicture::default();
        if let Some(resolve) = RESOLVE.get() {
            let named = char_p::Box::try_from(name.to_owned()).ok()?;
            let mode = char_p::Box::try_from(String::new()).ok()?;
            image = resolve(named.as_ref().into(), mode.as_ref().into(), 0., 0., 1., 0);
            if image.ticket != 0 {
                self.owned.push(still::DerivedImage {
                    id: image.id,
                    ticket: image.ticket,
                });
            }
        }
        if image.id == 0 && !name.starts_with('\x1f') && let Some(dark) = self.proof_appearance {
            image = self.proof(name, dark);
        }
        Some(image)
    }

    fn proof(&mut self, name: &str, dark: bool) -> HostPicture {
        *self.catalog.entry((dark, name.to_owned())).or_insert_with(|| {
            let picture = proof_pictures::picture(name, dark).unwrap_or_default();
            if picture.ticket != 0 {
                self.owned.push(still::DerivedImage { id: picture.id, ticket: picture.ticket });
            }
            picture
        })
    }

    fn proof_sized(&mut self, name: &str, dark: bool, width: f64, height: f64) -> HostPicture {
        if name.is_empty() || name.starts_with('\x1f') || name.len() > 120
            || !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0.
        {
            return HostPicture::default();
        }
        let (w, h) = (width.to_bits(), height.to_bits());
        self.proof(&format!("\x1f{w:x}x{h:x}\x1f{name}"), dark)
    }

    fn proof_frame(&mut self, name: &str, dark: bool, width: f64, height: f64) -> (HostPicture, bool) {
        let sized = self.proof_sized(name, dark, width, height);
        if sized.id != 0 || name.is_empty() || name.starts_with('\x1f') || name.len() > 120 {
            return (sized, sized.id != 0);
        }
        (self.proof(name, dark), false)
    }

    fn stand_in(
        &mut self,
        request: &ImageRequest<'_>,
        scale: f64,
        (page, instance): (&Snapshot<'_, '_>, Option<u32>),
    ) -> Option<HostPicture> {
        let instance = page.session.instances().get(instance? as usize)?;
        if instance.kind != loom_render::Kind::Image as u8 {
            return None;
        }
        let Frame { width, height, .. } = request.shape.frame;
        self.dot(Size { width, height }, scale, request.accent_rgba)
    }

    fn dot(&mut self, size: Size, scale: f64, color: u32) -> Option<HostPicture> {
        let dot = StandIn::dot(size, scale, color)?;
        let made = still::loom_image_derive(dot.bgra.as_slice().into(), dot.width);
        self.owned.push(made);
        Some(HostPicture { id: made.id, ticket: made.ticket, width: size.width, height: size.height, ..Default::default() })
    }

    fn report(&mut self, name: &str) {
        let is_new = match &self.stands_in {
            Some(names) => names.borrow_mut().insert(name.to_owned()),
            None => self.reported.insert(name.to_owned()),
        };
        if is_new {
            eprintln!("missing picture {name:?}");
        }
    }

    fn resolve(
        &mut self,
        request: &mut ImageRequest<'_>,
        scale: f64,
        source: Option<(&Snapshot<'_, '_>, Option<u32>)>,
    ) -> Result<Option<ImageAsset>, Error> {
        self.origin = Origin::Other;
        request.placeholder_gradient = None;
        if request.name.is_empty() {
            return Ok(None);
        }
        let frame = request.shape.frame;
        let [width, height] = request.asked.unwrap_or([frame.width, frame.height]);
        let emoji = request.inline_emoji.then(|| format!("emoji:{}", request.name));
        let own = (emoji.is_none() || request.name.contains(':')).then_some((request.name.as_ref(), request.mode.as_ref()));
        let asks = own.into_iter().chain(emoji.as_deref().map(|name| (name, "")));
        let gray = request.grayscale && request.tint_rgba.is_none();
        let current = if gray {
            loom_render::sampling::gray_rgba(request.current_rgba)
        } else {
            request.current_rgba
        };
        let mut absent = None;
        let host = asks.into_iter().find_map(|(name, mode)| {
            let asked = self.request(name, mode, [width, height], scale, current, false)?;
            if asked.answer.id == 0 {
                absent = Some(asked);
                return None;
            }
            Some(asked)
        });
        let missing = absent.as_ref().map(|asked| asked.answer).unwrap_or_default();
        let mut image = host.as_ref().map(|host| host.answer).unwrap_or_default();
        self.owned.extend(ticket(image));
        if request.first.is_none() {
            self.firsts.forget(request.identity);
        }
        if let Some(first) = request.first
            && let Some(held) = self.firsts.picture(request, first, Some(image).filter(|image| image.is_hosted && !image.is_lent), self.frame)
        {
            image = held;
        }
        if image.ticket != 0 && request.bitmap {
            return Ok(None);
        }
        if image.id == 0 && request.inline_emoji {
            let Some(dark) = self.proof_appearance else { return Ok(None) };
            if !request.name.contains(':') || self.proof(request.name.as_ref(), dark).id == 0 {
                return Ok(None);
            }
        }
        let is_vector = image.ticket != 0;
        let mut hosted = false;
        if image.id == 0 && let Some(dark) = self.proof_appearance {
            #[cfg(feature = "capture")]
            if let Some((page, _)) = source {
                image = hosted_frames::fixture(
                    request.name.as_ref(),
                    width.max(height) * scale,
                    page.seconds,
                );
            }
            if image.id == 0 {
                (image, hosted) = self.proof_frame(request.name.as_ref(), dark, width, height);
            } else {
                hosted = true;
            }
        }
        if image.id == 0 && request.optional {
            return Ok(None);
        }
        if image.id == 0
            && let Ok(name) = char_p::Box::try_from(request.name.to_string())
        {
            let element = source.and_then(|(page, instance)| instance.map(|i| (page, i)));
            image = self.symbol_fill(request, name.as_ref(), scale, element)?;
            if let Origin::Symbol(_, waits) = &mut self.origin {
                *waits = absent;
            }
        } else if let Some((page, _)) = source {
            self.place_symbol(request, &mut image, hosted, scale, page);
        }
        if image.id == 0
            && let Some((page, _)) = source
            && Self::is_symbol(&request.name)
            && let Some(fallback) = loom_render::page_font::symbol_fallback(page.session.values(), request.symbol)
            && fallback != request.name
        {
            request.name = fallback.to_owned().into();
            request.tint_rgba.get_or_insert(request.accent_rgba);
            let asset = self.resolve(request, scale, source);
            self.origin = Origin::Other;
            return asset;
        }
        if image.id == 0 {
            let name = request.name.as_ref();
            if self.stands_in.is_none() {
                self.missing.insert(name.to_owned());
            }
            if self.stands_in.is_some() || self.proof_appearance.is_none() {
                self.report(name);
            }
            if self.stands_in.is_some() {
                let Some(dot) = source.and_then(|source| self.stand_in(request, scale, source)) else {
                    return Ok(None);
                };
                request.placement = Placement::Stretch;
                image = dot;
            } else {
                if request.bitmap || self.proof_appearance.is_some() || source.is_some_and(|(_, instance)| instance.is_none()) {
                    return Ok(None);
                }
                if let Some(top) = missing.placeholder() && missing.fallback_end & 255 != 0 {
                    request.placeholder_gradient = Some([top, missing.fallback_end]);
                }
                return Ok(missing.placeholder().map(|color| ImageAsset {
                    handle: 0,
                    size: Size { width: frame.width, height: frame.height },
                    tint: Some(color),
                    time: 0.,
                    grows: 1.,
                    viewport: None,
                }));
            }
        }
        let tint = request
            .tint_rgba
            .or_else(|| {
                (image.template && !request.original_colors).then_some(if gray {
                    loom_render::sampling::gray_rgba(request.accent_rgba)
                } else {
                    request.accent_rgba
                })
            })
            .or(image.has_tint.then_some(if gray {
                loom_render::sampling::gray_rgba(image.fallback_tint)
            } else {
                image.fallback_tint
            }))
            .filter(|_| !image.is_inked());
        let hosted = hosted || image.is_hosted;
        if hosted && matches!(request.placement, Placement::Viewport(_)) {
            request.placement = Placement::Fill;
        }
        let mut id = image.id;
        let mut pending_gray = false;
        if hosted {
            request.sampling = Default::default();
        } else if gray && tint.is_none() {
            match self.samples.gray(id) {
                Some(grayed) => id = grayed,
                None => {
                    pending_gray = true;
                    self.pending_gray.push(id);
                }
            }
        }
        if id != image.id || pending_gray {
            self.origin = Origin::Other;
        } else if let Some(host) = host.filter(|host| host.answer.id == id && host.answer.ticket == 0) {
            self.origin = Origin::Host(host);
        }
        #[cfg(feature = "capture")]
        crate::desktop::window::resolved_image(&request.name, id);
        if hosted || image.is_hosted || is_vector {
            self.grouped.push(id);
        }
        if let Some(leaving) = image.leaving() {
            self.grouped.push(leaving.handle);
            self.fades.insert(id, leaving);
        }
        Ok(Some(ImageAsset {
            handle: id,
            size: Size {
                width: image.width,
                height: image.height,
            },
            tint,
            time: 0.,
            grows: 1.,
            viewport: None,
        }))
    }
}

impl Drop for NamedPictures {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_render::{Frame, list::BoxShape, placement::Placement, text::Value};

    #[test]
    fn a_page_may_outlive_the_pictures_of_its_thread() {
        thread_local! { static PAGE: std::cell::RefCell<NamedPictures> = std::cell::RefCell::default(); }
        std::thread::spawn(|| PAGE.with_borrow_mut(|page| page.session = loom_image_session())).join().unwrap();
    }

    #[test]
    fn image_requests_keep_their_child_during_nested_preparation() {
        extern "C" fn owner(_: char_p::Raw, _: char_p::Raw, _: f64, _: f64, _: f64, _: u32) -> HostPicture {
            HostPicture { ticket: loom_host_page_image_child(), ..Default::default() }
        }
        let previous = MEDIA.replace(Some(owner));
        let request = || slot_picture("icon", "fit", 20., 20., 1., 0., 0).ticket;
        assert_eq!(request(), 0);
        {
            let _first = ChildImages::enter(18);
            assert_eq!(request(), 18);
            {
                let _next = ChildImages::enter(21);
                assert_eq!(request(), 21);
            }
            assert_eq!(request(), 18);
        }
        assert_eq!(request(), 0);
        MEDIA.set(previous);
    }

    #[test]
    fn hosted_slots_only_take_matching_sized_variants_and_borrow_the_catalog_ticket() {
        let mut pictures = NamedPictures::default();
        let key = "\x1f4069000000000000x4046800000000000\x1fpreview";
        for (dark, name, id) in [(false, "preview", 1), (false, key, 2), (true, key, 3)] {
            pictures.catalog.insert((dark, name.into()), HostPicture { id, ticket: 4, ..Default::default() });
        }
        assert_eq!(pictures.slot("preview", "fill", 200., 45., 1., 0., 0).id, 0);
        pictures.proof_appearance = Some(false);
        assert_eq!(pictures.slot("preview", "fill", 200., 45., 1., 0., 0).id, 2);
        assert_eq!(pictures.slot("preview", "fill", 200., 60., 1., 0., 0).id, 0);
        assert_eq!(pictures.slot(key, "fill", 200., 45., 1., 0., 0).id, 0);
        pictures.proof_appearance = Some(true);
        assert_eq!(pictures.slot("preview", "fill", 200., 45., 2., 0., 0).id, 3);
        assert!(pictures.slot_images.is_empty());
    }

    #[test]
    fn requested_point_size_selects_a_recorded_host_variant() {
        let mut pictures = NamedPictures::default();
        for (key, id) in [
            ("preview", 1),
            ("\x1f4069000000000000x4046800000000000\x1fpreview", 2),
            ("\x1f4069000000000000x404e000000000000\x1fpreview", 3),
            ("\x1f4036400000000000x4036400000000000\x1fpreview", 4),
        ] {
            pictures.catalog.insert((false, key.into()), HostPicture { id, ..Default::default() });
        }
        assert_eq!(pictures.proof_frame("preview", false, 200., 45.).0.id, 2);
        assert_eq!(pictures.proof_frame("preview", false, 200., 60.).0.id, 3);
        assert_eq!(pictures.proof_frame("preview", false, 22.25, 22.25).0.id, 4);
        assert_eq!(pictures.proof_frame("preview", false, 200.5, 45.).0.id, 1);
        assert_eq!(pictures.proof_frame("preview", false, f64::NAN, 45.).0.id, 1);
        assert_eq!(pictures.proof_frame("\x1f4069000000000000x4046800000000000\x1fpreview", false, 1., 1.).0.id, 0);
    }

    #[test]
    fn a_texture_takes_the_picture_of_its_size_before_the_plain_one_and_reports_a_missing_one() {
        let mut pictures = NamedPictures::default();
        pictures.proof_appearance = Some(false);
        for (key, id) in [("preview", 1), ("\x1f4069000000000000x4046800000000000\x1fpreview", 2)] {
            pictures.catalog.insert((false, key.into()), HostPicture { id, ..Default::default() });
        }
        assert_eq!(pictures.texture("preview", [200., 45.], 2., 0).unwrap().0, 2);
        assert_eq!(pictures.texture("preview", [200., 60.], 2., 0).unwrap().0, 1);
        assert!(pictures.missing.is_empty());
        assert_eq!(pictures.texture("nowhere", [200., 60.], 2., 0), None);
        assert_eq!(pictures.missing.first().unwrap(), "nowhere");
    }

    #[test]
    fn a_texture_of_a_shot_gets_a_dot_for_a_missing_picture_and_names_it_once() {
        let _guard = super::super::tests::exclusive();
        let names = StandIns::default();
        for _ in 0..2 {
            let mut pictures = NamedPictures::default();
            pictures.proof_appearance = Some(false);
            pictures.stands_in = Some(names.clone());
            let (dot, _) = pictures.texture("nowhere", [20., 6.], 2., 0x2481ccff).unwrap();
            assert_eq!(still::image_rgba(dot).map(|(width, height, _)| [width, height]), Some([40, 12]));
            assert!(pictures.missing.is_empty() && pictures.reported.is_empty());
        }
        assert_eq!(names.borrow().iter().collect::<Vec<_>>(), ["nowhere"]);
    }

    #[test]
    fn appearance_changes_do_not_reuse_another_catalog_entry() {
        let mut pictures = NamedPictures::default();
        pictures.catalog.insert((false, "icon.test".into()), HostPicture {
            width: 12.,
            ..HostPicture::default()
        });
        pictures.catalog.insert((true, "icon.test".into()), HostPicture {
            width: 18.,
            ..HostPicture::default()
        });
        assert_eq!(pictures.proof("icon.test", false).width, 12.);
        assert_eq!(pictures.proof("icon.test", true).width, 18.);
    }

    fn request() -> ImageRequest<'static> {
        ImageRequest {
            identity: Default::default(),
            name: "not/a/known-picture".into(),
            shape: BoxShape {
                frame: Frame {
                    x: 0.,
                    y: 0.,
                    width: 24.,
                    height: 24.,
                },
                ..Default::default()
            },
            placement: Default::default(),
            sampling: Default::default(),
            mode: "".into(),
            tint_rgba: None,
            current_rgba: 0x000000ff,
            accent_rgba: 0x224466ff,
            tint: Value::Null,
            symbol: Value::Null,
            grayscale: false,
            inline_emoji: false,
            original_colors: false,
            asked: None,
            optional: false,
            bitmap: false,
            placeholder_gradient: None,
            first: None,
        }
    }

    #[test]
    fn hosted_pixels_keep_the_supplied_colors_while_plain_art_is_converted() {
        let _guard = super::super::tests::exclusive();
        let bitmap = crate::desktop::runtime_render::resources::DecodedPicture::rgba(1, 1, &[255, 0, 0, 255]).unwrap();
        let id = bitmap.handle().unwrap();
        let mut pictures = NamedPictures::default();
        pictures.proof_appearance = Some(false);
        for name in ["preview", "\x1f4038000000000000x4038000000000000\x1fpreview"] {
            pictures.catalog.insert((false, name.into()), HostPicture { id, width: 1., height: 1., ..Default::default() });
        }
        let mut image = request();
        image.name = "preview".into();
        image.grayscale = true;
        assert_eq!(pictures.resolve(&mut image, 1., None).unwrap().unwrap().handle, id);
        image.shape.frame.width = 23.;
        assert_ne!(pictures.resolve(&mut image, 1., None).unwrap().unwrap().handle, id);
    }

    #[test]
    fn only_a_picture_of_the_page_itself_is_attached_to_its_scroll_view() {
        let mut pictures = NamedPictures::default();
        pictures.proof_appearance = Some(false);
        for (name, id) in [("own", 1), ("\x1f4038000000000000x4038000000000000\x1flive", 2)] {
            pictures.catalog.insert((false, name.into()), HostPicture { id, width: 48., height: 24., ..Default::default() });
        }
        let attached = Placement::parse("viewport 0 0 48 96").unwrap();
        for (name, placement) in [("own", attached), ("live", Placement::Fill)] {
            let mut image = ImageRequest { name: name.into(), placement: attached, ..request() };
            assert!(pictures.resolve(&mut image, 1., None).unwrap().is_some());
            assert_eq!(image.placement, placement, "{name}");
        }
    }

    #[test]
    fn hosted_art_keeps_its_own_pixels_even_without_a_sized_catalog_entry() {
        let _guard = super::super::tests::exclusive();
        let bitmap = crate::desktop::runtime_render::resources::DecodedPicture::rgba(1, 1, &[255, 0, 0, 255]).unwrap();
        let id = bitmap.handle().unwrap();
        let mut pictures = NamedPictures::default();
        pictures.proof_appearance = Some(false);
        pictures.catalog.insert((false, "live".into()), HostPicture { id, width: 1., height: 1., is_hosted: true, ..Default::default() });
        let mut image = ImageRequest {
            name: "live".into(),
            placement: Placement::parse("viewport 0 0 48 96").unwrap(),
            grayscale: true,
            sampling: loom_render::sampling::Sampling::Nearest,
            ..request()
        };
        assert_eq!(pictures.resolve(&mut image, 1., None).unwrap().unwrap().handle, id);
        assert_eq!(image.placement, Placement::Fill);
        assert_eq!(image.sampling, loom_render::sampling::Sampling::Linear);
    }

    #[test]
    fn a_missing_host_picture_keeps_its_track_until_real_pixels_arrive() {
        let _guard = super::super::tests::exclusive();
        extern "C" fn waiting(_: char_p::Raw, _: char_p::Raw, width: f64, height: f64, _: f64, _: u32) -> HostPicture {
            HostPicture { width, height, has_tint: true, fallback_tint: 0xbbccdd99, ..Default::default() }
        }
        extern "C" fn ready(_: char_p::Raw, _: char_p::Raw, width: f64, height: f64, _: f64, _: u32) -> HostPicture {
            HostPicture { id: 7, width, height, ..Default::default() }
        }
        let previous = RESOLVE.replace(Some(waiting));
        let mut images = NamedPictures::default();
        images.session = loom_image_session();
        let mut image = request();
        image.tint_rgba = Some(0xff0000ff);
        let asset = images.resolve(&mut image, 1., None).unwrap().unwrap();
        assert_eq!((asset.size.width, asset.size.height, asset.tint), (24., 24., Some(0xbbccdd99)));
        assert_eq!(asset.handle, 0);
        assert!(images.owned.is_empty());
        let slot = images.slot("missing", "fill", 36., 19., 1., 0., 0);
        assert_eq!(slot.placeholder(), Some(0xbbccdd99));
        assert_eq!((slot.width, slot.height), (36., 19.));
        image.optional = true;
        assert!(images.resolve(&mut image, 1., None).unwrap().is_none());
        assert!(!images.has_arrived());
        RESOLVE.set(Some(ready));
        assert!(images.has_arrived());
        assert_eq!(images.resolve(&mut image, 1., None).unwrap().unwrap().handle, 7);
        RESOLVE.set(previous);
    }

    thread_local! { static SHOWN: Cell<HostPicture> = Cell::new(HostPicture::default()); }

    extern "C" fn shown(_: char_p::Raw, _: char_p::Raw, _: f64, _: f64, _: f64, _: u32) -> HostPicture {
        SHOWN.get()
    }

    fn solid(rgba: [u8; 4]) -> crate::desktop::runtime_render::resources::DecodedPicture {
        crate::desktop::runtime_render::resources::DecodedPicture::rgba(1, 1, &rgba).unwrap()
    }

    fn hosted(picture: &crate::desktop::runtime_render::resources::DecodedPicture) -> HostPicture {
        HostPicture { id: picture.handle().unwrap(), width: 24., height: 24., is_hosted: true, ..Default::default() }
    }

    #[test]
    fn an_attached_slot_stops_polling_its_fallback_without_forgetting_an_image_of_the_same_name() {
        let _guard = super::super::tests::exclusive();
        let previous = RESOLVE.replace(Some(shown));
        let old = SHOWN.replace(HostPicture::default());
        let picture = solid([0, 255, 0, 255]);
        let mut slots = NamedPictures::default();
        let mut both = NamedPictures::default();
        let mut image = request();
        for page in [&mut slots, &mut both] {
            page.session = loom_image_session();
            page.slot(&image.name, &image.mode, 24., 24., 1., 0., image.current_rgba);
        }
        both.resolve(&mut image, 1., None).unwrap();
        slots.begin_slots();
        both.begin_slots();
        SHOWN.set(hosted(&picture));
        let arrivals = (slots.has_arrived(), both.has_arrived());
        SHOWN.set(old);
        RESOLVE.set(previous);
        assert_eq!(arrivals, (false, true));
    }

    #[test]
    fn a_borrowed_picture_distinguishes_pending_pixels_from_a_retired_handle() {
        use crate::desktop::media::hosted::{loom_image_close, loom_image_create, loom_image_push};
        let _guard = super::super::tests::exclusive();
        let (id, old) = (loom_image_create(), loom_image_create());
        let answer = |scale| loom_host_page_borrowed_picture(id, scale, true, true, false, old, 1., 0.4);
        assert_eq!(answer(2.).state(), PictureState::Pending);
        assert_eq!(answer(0.).state(), PictureState::Failed);
        assert!(loom_image_push(id, 4, 2, Some([255u8; 32].as_slice().into())));
        let ready = answer(2.);
        assert_eq!((ready.state(), ready.width, ready.height, ready.leaving), (PictureState::Ready, 2., 1., 0));
        assert!(ready.template && ready.is_hosted && !ready.is_lent);
        assert!(loom_image_push(old, 2, 2, Some([128u8; 16].as_slice().into())));
        let fade = answer(2.);
        assert_eq!((fade.leaving, fade.leaving_width, fade.leaving_height, fade.arrival), (old, 2., 2., 0.4));
        loom_image_close(old);
        assert_eq!(answer(2.).leaving, 0);
        loom_image_close(id);
        assert_eq!(answer(2.).state(), PictureState::Failed);
    }

    #[test]
    fn a_registered_sticker_retries_when_its_decoder_finishes() {
        let _guard = super::super::tests::exclusive();
        thread_local! {
            static HANDLE: Cell<u32> = const { Cell::new(0) };
            static CALLS: Cell<u32> = const { Cell::new(0) };
        }
        extern "C" fn asset(_: char_p::Raw) -> RegisteredAsset { RegisteredAsset { version: 2, handle: HANDLE.get() } }
        extern "C" fn decode(_: char_p::Raw, _: char_p::Raw, _: f64, _: f64, _: f64, _: u32) -> HostPicture {
            CALLS.set(CALLS.get() + 1);
            let mut image = loom_host_page_borrowed_picture(HANDLE.get(), 1., false, true, false, 0, 1., 0.);
            image.registered = true;
            image
        }
        let handle = super::super::STORE.with_borrow_mut(|store| store.place(super::super::Media { ticket: 99, ..Default::default() })) + 1;
        HANDLE.set(handle);
        CALLS.set(0);
        let old_asset = ASSET_VERSION.replace(Some(asset));
        let old_resolver = RESOLVE.replace(Some(decode));
        let mut page = NamedPictures::default();
        page.session = loom_image_session();
        let slot = |page: &mut NamedPictures| {
            page.begin_slots();
            page.slot("lottie:data:delayed:loop", "fit", 64., 64., 1., 0., 0)
        };
        for _ in 0..6 {
            assert!(!page.has_arrived());
            assert_eq!(slot(&mut page).state(), PictureState::Pending);
        }
        assert_eq!(CALLS.get(), 1);
        super::super::STORE.with_borrow_mut(|store| store.items[(handle - 1) as usize].failed = true);
        assert!(page.has_arrived());
        assert_eq!(slot(&mut page).state(), PictureState::Failed);
        assert!(!page.has_arrived());
        assert_eq!(CALLS.get(), 2);
        RESOLVE.set(old_resolver);
        ASSET_VERSION.set(old_asset);
        super::super::STORE.with_borrow_mut(|store| store.release(handle - 1));
    }

    #[test]
    fn a_registered_sticker_waits_for_its_asset_before_asking_again() {
        let _guard = super::super::tests::exclusive();
        thread_local! {
            static COUNT: Cell<usize> = const { Cell::new(0) };
            static VERSION: Cell<u64> = const { Cell::new(1) };
        }
        extern "C" fn waiting(_: char_p::Raw, _: char_p::Raw, width: f64, height: f64, _: f64, _: u32) -> HostPicture {
            COUNT.set(COUNT.get() + 1);
            match VERSION.get() {
                1 => HostPicture { registered: true, ..Default::default() },
                2 | 22 => HostPicture { registered: true, miss: 2, ..Default::default() },
                id => HostPicture { id: id as u32, width, height, registered: true, ..Default::default() },
            }
        }
        extern "C" fn version(_: char_p::Raw) -> RegisteredAsset { RegisteredAsset { version: VERSION.get(), handle: 0 } }
        let previous_version = ASSET_VERSION.replace(Some(version));
        let previous = RESOLVE.replace(Some(waiting));
        let mut pictures = NamedPictures::default();
        pictures.session = loom_image_session();
        let slot = |pictures: &mut NamedPictures, side| {
            pictures.begin_slots();
            pictures.slot("lottie:data:gift:loop", "fit", side, side, 2., 0., 0xff)
        };
        COUNT.set(0);
        VERSION.set(1);
        for _ in 0..8 {
            loom_host_page_registered_image_changed();
            pictures.attachments_changed();
            assert!(!pictures.has_arrived());
            assert_eq!(slot(&mut pictures, 40.).state(), PictureState::Pending);
        }
        let pending = COUNT.take();
        VERSION.set(2);
        loom_host_page_registered_image_changed();
        assert!(pictures.has_arrived());
        assert_eq!(slot(&mut pictures, 40.).state(), PictureState::Failed);
        for _ in 0..4 {
            assert!(!pictures.has_arrived());
            slot(&mut pictures, 40.);
        }
        let failed = COUNT.take();
        VERSION.set(22);
        loom_host_page_registered_image_changed();
        assert!(!pictures.has_arrived());
        assert!(!pictures.has_arrived());
        assert_eq!(COUNT.take(), 1);
        assert_eq!(slot(&mut pictures, 56.).state(), PictureState::Failed);
        let resized = COUNT.take();
        VERSION.set(3);
        loom_host_page_registered_image_changed();
        assert!(pictures.has_arrived());
        VERSION.set(4);
        loom_host_page_registered_image_changed();
        let fresh = slot(&mut pictures, 56.);
        let resolved = COUNT.take();
        for _ in 0..8 {
            loom_host_page_registered_image_changed();
            assert!(!pictures.has_arrived());
            assert_eq!(slot(&mut pictures, 56.).id, fresh.id);
        }
        assert_eq!((resolved, COUNT.take()), (2, 0));

        let mut plain = NamedPictures::default();
        let picture = |page: &mut NamedPictures| page.request("lottie:data:gift:loop", "fit", [56.; 2], 2., 0xff, false).unwrap().answer;
        VERSION.set(1);
        assert_eq!(picture(&mut plain).state(), PictureState::Pending);
        VERSION.set(5);
        loom_host_page_registered_image_changed();
        assert!(plain.has_arrived());
        assert_eq!(picture(&mut plain).id, 5);
        assert!(!plain.has_arrived());
        assert_eq!(COUNT.take(), 2);
        ASSET_VERSION.set(previous_version);
        RESOLVE.set(previous);
        assert_eq!((pending, failed, resized), (1, 1, 1));
        assert_eq!((fresh.id, fresh.width, fresh.height), (4, 56., 56.));
    }

    #[test]
    fn a_picture_on_the_page_is_asked_for_again_until_the_app_has_another_one() {
        let _guard = super::super::tests::exclusive();
        let (old, new) = (solid([255, 0, 0, 255]), solid([0, 255, 0, 255]));
        let previous = RESOLVE.replace(Some(shown));
        let mut images = NamedPictures::default();
        images.session = loom_image_session();
        let mut image = request();
        SHOWN.set(hosted(&old));
        let mut handle = |images: &mut NamedPictures| images.resolve(&mut image, 1., None).unwrap().map(|asset| asset.handle);
        assert_eq!(handle(&mut images), old.handle().ok());
        assert!(!images.has_arrived());
        SHOWN.set(hosted(&new));
        assert!(images.has_arrived());
        assert_eq!(handle(&mut images), new.handle().ok());
        assert!(!images.has_arrived() && !images.is_fading());

        SHOWN.set(HostPicture { leaving: old.handle().unwrap(), leaving_width: 12., leaving_height: 6., arrival: 0.25, ..hosted(&new) });
        assert!(images.has_arrived());
        assert_eq!(handle(&mut images), new.handle().ok());
        let leaving = LeavingPicture { handle: old.handle().unwrap(), size: Size { width: 12., height: 6. }, progress: 0.25 };
        assert_eq!(images.leaving(new.handle().unwrap()), Some(leaving));
        assert!(images.is_fading());
        SHOWN.set(hosted(&new));
        assert!(images.has_arrived());
        assert_eq!(handle(&mut images), new.handle().ok());
        assert!(!images.is_fading());

        SHOWN.set(HostPicture::default());
        assert!(images.has_arrived());
        RESOLVE.set(previous);
    }

    #[test]
    fn a_view_with_holds_first_keeps_its_first_picture_until_its_name_or_tint_changes() {
        use loom_render::page_paint::First;
        let _guard = super::super::tests::exclusive();
        let pictures = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]].map(solid);
        let previous = RESOLVE.replace(Some(shown));
        let mut images = NamedPictures::default();
        images.session = loom_image_session();
        let mut pixel = |name: &'static str, tint, first, supply: HostPicture| {
            SHOWN.set(supply);
            let mut image = ImageRequest { name: name.into(), tint_rgba: tint, first, ..request() };
            images.has_arrived();
            let handle = images.resolve(&mut image, 1., None).unwrap()?.handle;
            still::image_rgba(handle).map(|(_, _, rgba)| [rgba[0], rgba[1], rgba[2]])
        };
        let [red, green, blue] = pictures.each_ref().map(hosted);
        let (is_red, is_green, is_blue) = (Some([255, 0, 0]), Some([0, 255, 0]), Some([0, 0, 255]));
        let held = Some(First::Shown);
        assert_eq!(pixel("one", None, held, HostPicture { is_lent: true, ..blue }), is_blue);
        assert_eq!(pixel("one", None, held, red), is_red);
        assert_eq!(pixel("one", None, held, green), is_red);
        assert_eq!(pixel("one", None, held, HostPicture::default()), is_red);
        assert_eq!(pixel("one", Some(0x112233ff), held, green), is_green);
        assert_eq!(pixel("two", None, held, blue), is_blue);
        assert_eq!(pixel("one", None, Some(First::Leaving), red), is_green);
        assert_eq!(pixel("one", None, held, red), is_red);
        assert_eq!(pixel("one", None, None, green), is_green);
        RESOLVE.set(previous);
    }

    #[test]
    fn an_arriving_picture_clears_the_portrait_gradient() {
        let _guard = super::super::tests::exclusive();
        extern "C" fn portrait(_: char_p::Raw, _: char_p::Raw, width: f64, height: f64, _: f64, _: u32) -> HostPicture {
            HostPicture { width, height, has_tint: true, fallback_tint: 0xff885eff, fallback_end: 0xff516aff, ..Default::default() }
        }
        extern "C" fn arrived(_: char_p::Raw, _: char_p::Raw, width: f64, height: f64, _: f64, _: u32) -> HostPicture {
            HostPicture { id: 9, width, height, ..Default::default() }
        }
        let previous = RESOLVE.replace(Some(portrait));
        let mut images = NamedPictures::default();
        images.session = loom_image_session();
        let mut image = request();
        assert_eq!(images.resolve(&mut image, 1., None).unwrap().unwrap().handle, 0);
        assert_eq!(image.placeholder_gradient, Some([0xff885eff, 0xff516aff]));
        RESOLVE.set(Some(arrived));
        assert!(images.has_arrived());
        assert_eq!(images.resolve(&mut image, 1., None).unwrap().unwrap().handle, 9);
        assert_eq!(image.placeholder_gradient, None);
        RESOLVE.set(previous);
    }

    #[test]
    fn missing_images_leave_other_named_images_drawable() {
        let _guard = super::super::tests::exclusive();
        let mut images = NamedPictures::default();
        images.session = loom_image_session();
        let mut request = request();
        assert!(images.resolve(&mut request, 1., None).unwrap().is_none());
        assert!(images.resolve(&mut request, 1., None).unwrap().is_none());
        assert_eq!(images.missing.len(), 1);
        assert_eq!(images.reported.len(), 1);
        let mut proof = NamedPictures::default();
        proof.proof_appearance = Some(false);
        assert!(proof.resolve(&mut request, 1., None).unwrap().is_none());
        assert!(proof.reported.is_empty());
        assert_eq!(proof.missing.first().unwrap(), "not/a/known-picture");
        request.inline_emoji = true;
        request.name = "emoji:registered".into();
        assert!(proof.resolve(&mut request, 1., None).unwrap().is_none());
        assert_eq!(proof.missing.len(), 1);
        proof.catalog.insert((false, request.name.to_string()), HostPicture {
            id: 7, width: 24., height: 24., ..HostPicture::default()
        });
        assert_eq!(proof.resolve(&mut request, 1., None).unwrap().unwrap().handle, 7);
        request.inline_emoji = false;
        request.name = "lock.fill".into();
        let asset = images.resolve(&mut request, 2., None).unwrap().unwrap();
        assert_eq!(asset.tint, Some(0x224466ff));
        assert!(asset.size.width > 0. && asset.size.height > 0.);
        assert_eq!((asset.size.width * 2.).fract(), 0.);
        assert_eq!((asset.size.height * 2.).fract(), 0.);
        assert_eq!(request.placement, loom_render::placement::Placement::Stretch);
    }

    #[test]
    fn an_emoji_in_a_text_is_asked_for_by_its_number_until_it_comes() {
        extern "C" fn supply(_: char_p::Raw, _: char_p::Raw, width: f64, height: f64, _: f64, _: u32) -> HostPicture {
            HostPicture { id: 7, width, height, ..Default::default() }
        }
        let _guard = super::super::tests::exclusive();
        let resolved = |name: &'static str, inline_emoji, asks: &[(&str, &str)]| {
            let mut images = NamedPictures::default();
            images.session = loom_image_session();
            let mut request = ImageRequest { name: name.into(), mode: "stretch".into(), inline_emoji, ..request() };
            assert!(images.resolve(&mut request, 2., None).unwrap().is_none());
            let asked: HashSet<_> = images.asked.keys().map(|asked| (asked.name.as_str(), asked.mode.as_str())).collect();
            assert_eq!(asked, asks.iter().copied().collect());
            assert!(images.asked.keys().all(|asked| (asked.size, asked.scale) == ([24_f64.to_bits(); 2], 2_f64.to_bits())));
            assert!(!images.has_arrived());
            loom_host_page_image_source(Some(supply));
            let arrived = images.has_arrived();
            let asset = images.resolve(&mut request, 2., None).unwrap().unwrap();
            loom_host_page_image_source(None);
            assert!(arrived && images.asked.values().all(|request| request.answer.id == 7));
            assert_eq!((asset.handle, asset.size.width, asset.size.height), (7, 24., 24.));
        };
        resolved("5368324170671202286", true, &[("emoji:5368324170671202286", "")]);
        resolved("lottie:coin", true, &[("lottie:coin", "stretch"), ("emoji:lottie:coin", "")]);
        resolved("not/a/known-picture", false, &[("not/a/known-picture", "stretch")]);
    }

    #[test]
    fn repeated_symbols_reuse_one_handle_per_look() {
        let _guard = super::super::tests::exclusive();
        let mut images = NamedPictures::default();
        images.session = loom_image_session();
        let mut first = request();
        first.name = "play.fill".into();
        let mut second = request();
        second.name = "play.fill".into();
        let one = images.resolve(&mut first, 1., None).unwrap().unwrap();
        let two = images.resolve(&mut second, 1., None).unwrap().unwrap();
        assert_eq!(one.handle, two.handle);
        assert_eq!(images.symbols.len(), 1);
        let mut retina = request();
        retina.name = "play.fill".into();
        let hi = images.resolve(&mut retina, 2., None).unwrap().unwrap();
        assert_ne!(one.handle, hi.handle);
        assert_eq!(images.symbols.len(), 2);
        images.release();
        assert!(images.symbols.is_empty());
    }

    #[test]
    fn pending_grayscale_reloads_once_pixels_arrive() {
        let _guard = super::super::tests::exclusive();
        let id = crate::desktop::media::hosted::loom_image_create();
        assert!(id > 0);
        let mut images = NamedPictures::default();
        images.session = loom_image_session();
        images.proof_appearance = Some(false);
        images.catalog.insert((false, "cover".into()), HostPicture { id, width: 2., height: 1., ..Default::default() });
        let mut req = ImageRequest { name: "cover".into(), grayscale: true, ..request() };
        assert_eq!(images.resolve(&mut req, 1., None).unwrap().unwrap().handle, id);
        assert_eq!(images.pending_gray, vec![id]);
        assert!(!images.has_arrived());
        let rgba = [255u8, 0, 0, 255, 255, 0, 0, 255];
        assert!(crate::desktop::media::hosted::loom_image_push(id, 2, 1, Some(rgba.as_slice().into())));
        assert!(images.has_arrived());
        assert!(images.pending_gray.is_empty());
        let gray_id = images.resolve(&mut req, 1., None).unwrap().unwrap().handle;
        assert_ne!(gray_id, id);
        let mut out = [0u8; 8];
        assert!(still::loom_image_read(gray_id, out.as_mut_slice().into()));
        assert_eq!(out, [0x82, 0x82, 0x82, 255, 0x82, 0x82, 0x82, 255]);
        crate::desktop::media::hosted::loom_image_close(id);
    }

    #[test]
    fn grayscale_grays_current_color_and_template_tint_unless_explicit_tint() {
        let _guard = super::super::tests::exclusive();
        thread_local! { static SEEN_CURRENT: Cell<u32> = const { Cell::new(0) }; }
        extern "C" fn capture(_: char_p::Raw, _: char_p::Raw, width: f64, height: f64, _: f64, current: u32) -> HostPicture {
            SEEN_CURRENT.set(current);
            HostPicture { id: 9, width, height, template: true, ..Default::default() }
        }
        let previous = RESOLVE.replace(Some(capture));
        let mut images = NamedPictures::default();
        images.session = loom_image_session();
        let mut req = ImageRequest {
            name: "own".into(),
            current_rgba: 0xff0000ff,
            accent_rgba: 0xff0000ff,
            grayscale: true,
            ..request()
        };
        let asset = images.resolve(&mut req, 1., None).unwrap().unwrap();
        assert_eq!(SEEN_CURRENT.get(), 0x828282ff);
        assert_eq!(asset.tint, Some(0x828282ff));
        req.tint_rgba = Some(0x00ff00ff);
        let tinted = images.resolve(&mut req, 1., None).unwrap().unwrap();
        assert_eq!(SEEN_CURRENT.get(), 0xff0000ff);
        assert_eq!(tinted.tint, Some(0x00ff00ff));
        RESOLVE.set(previous);
    }
}
