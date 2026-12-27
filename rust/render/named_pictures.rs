#[path = "proof_pictures.rs"]
mod proof_pictures;
#[path = "desktop_symbol_fill.rs"]
mod symbol_fill;
use super::{loom_image_session, runtime_samples::Samples, still, symbol};
use loom_render::{
    geometry::Affine,
    list::{Error, Revision},
    page_images::{ImageAsset, PageImages},
    page_paint::ImageRequest,
    runtime::{KeptRange, Size, Snapshot},
};
use safer_ffi::prelude::*;
use std::{cell::Cell, collections::{HashMap, HashSet}, rc::Rc};

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct HostPicture {
    pub id: u32,
    pub width: f64,
    pub height: f64,
    pub ticket: u64,
    pub template: bool,
    pub has_tint: bool,
    pub fallback_tint: u32,
}

#[cfg(feature = "capture")]
#[path = "hosted_frames.rs"]
mod hosted_frames;

type Resolve = extern "C" fn(char_p::Raw, char_p::Raw, f64, f64, f64, u32) -> HostPicture;
thread_local! { static RESOLVE: Cell<Option<Resolve>> = const { Cell::new(None) }; }

#[derive(Clone, Eq, Hash, PartialEq)]
struct Asked {
    name: String,
    mode: String,
    size: [u64; 2],
    scale: u64,
    current: u32,
}

impl Asked {
    fn answer(&self, resolve: Resolve) -> Option<HostPicture> {
        let name = char_p::Box::try_from(self.name.clone()).ok()?;
        let mode = char_p::Box::try_from(self.mode.clone()).ok()?;
        let [width, height] = self.size.map(f64::from_bits);
        let picture = resolve(name.as_ref().into(), mode.as_ref().into(), width, height, f64::from_bits(self.scale), self.current);
        (picture.id != 0).then_some(picture)
    }
}

#[ffi_export]
pub fn loom_host_page_image_source(source: Option<Resolve>) {
    RESOLVE.set(source);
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
    answer: HostPicture,
}

impl HostRequest {
    fn answered(name: &str, mode: &str, size: [f64; 2], scale: f64, current: u32) -> Option<Self> {
        let name = char_p::Box::try_from(name.to_string()).ok()?;
        let mode = char_p::Box::try_from(mode.to_string()).ok()?;
        let mut request = Self { name, mode, size, scale, current, answer: HostPicture::default() };
        request.answer = request.ask();
        (request.answer.id != 0).then_some(request)
    }

    fn ask(&self) -> HostPicture {
        let [width, height] = self.size;
        RESOLVE.get().map(|resolve| {
            resolve(self.name.as_ref().into(), self.mode.as_ref().into(), width, height, self.scale, self.current)
        }).unwrap_or_default()
    }
}

#[derive(Default)]
enum Origin {
    #[default]
    Other,
    Host(HostRequest),
    Symbol(Rc<Cell<u64>>, Option<Rc<Cell<u64>>>),
}

struct Hold {
    id: u32,
    stamp: u32,
    origin: Origin,
}

struct AnimatedImage {
    instance: u32,
    handle: u32,
    stamp: u32,
}

#[derive(Default)]
pub struct NamedPictures {
    session: u64,
    pub proof_appearance: Option<bool>,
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
    pub missing: std::collections::BTreeSet<String>,
    revision: Option<Revision>,
    absent: HashMap<Asked, Rc<Cell<u64>>>,
    arrivals: u64,
    animated: Vec<AnimatedImage>,
}

impl NamedPictures {
    pub fn begin_slots(&mut self) {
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
        let image = slot_picture(name, mode, width, height, scale, seconds, current);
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

    pub fn arrivals(&self) -> u64 {
        self.arrivals
    }

    pub fn has_arrived(&mut self) -> bool {
        let Some(resolve) = RESOLVE.get() else { return false };
        let Some(picture) = self.absent.iter().filter(|(_, used)| used.get() == self.frame).find_map(|(asked, _)| asked.answer(resolve)) else { return false };
        if picture.ticket != 0 {
            still::loom_image_close_derived(still::DerivedImage { id: picture.id, ticket: picture.ticket });
        }
        self.absent.clear();
        self.revision = None;
        self.arrivals += 1;
        true
    }

    fn is_live(&self) -> bool {
        super::STORE
            .try_with(|s| s.borrow().generation == self.session)
            .unwrap_or(false)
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
                let answer = request.ask();
                if answer != request.answer {
                    self.owned.extend(ticket(answer));
                    return None;
                }
            }
            Origin::Symbol(used, absent) => {
                used.set(self.frame);
                if let Some(absent) = absent {
                    absent.set(self.frame);
                }
            }
        }
        if super::loom_image_stamp(hold.id) != hold.stamp {
            return None;
        }
        self.holds.push(Hold { origin, ..*hold });
        Some(self.holds.len() as u32 - 1)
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
        let stays = instance.is_some() && !request.inline_emoji && stamp != 0 && !matches!(origin, Origin::Other);
        let hold = stays.then(|| {
            self.holds.push(Hold { id: asset.handle, stamp, origin });
            self.holds.len() as u32 - 1
        });
        Ok(Some((asset, hold)))
    }

    pub fn prepare_scrolled(&mut self, rows: &mut PageImages, page: &Snapshot<'_, '_>, kept: &[KeptRange]) -> Result<(), Error> {
        let revision = Revision::from(page);
        if self.revision != Some(revision) {
            let last = self.frame;
            self.close_symbols(|frame| frame == last);
            self.release_pictures();
            std::mem::swap(&mut self.holds, &mut self.last_holds);
            self.holds.clear();
            self.catalog.clear();
            self.session = loom_image_session();
            self.frame += 1;
            self.samples.begin_frame();
            self.missing.clear();
            self.absent.retain(|_, used| used.get() == last);
        }
        if rows.prepare_kept(page, Affine::IDENTITY, kept, self, Self::keep, |pictures, request, instance| {
            pictures.resolve_row(request, page, instance)
        })? {
            self.animated.clear();
            for (instance, pictures) in rows.placed_pictures() {
                let mut previous = 0;
                for picture in pictures {
                    let handle = picture.handle;
                    if handle != previous && super::read(handle, |m| m.frames > 1 && m.duration > 0.) {
                        self.animated.push(AnimatedImage { instance, handle, stamp: 0 });
                    }
                    previous = handle;
                }
            }
        }
        self.revision = Some(revision);
        Ok(())
    }

    pub fn advance(&mut self, rows: &mut PageImages, time: f64, players: &mut super::media_players::MediaPlayers) {
        for image in &mut self.animated {
            if rows.set_picture_time(image.instance, image.handle, time) {
                players.play_image(image.handle, &mut image.stamp);
            }
        }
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

    pub(crate) fn sprite(&mut self, name: &str) -> Option<(usize, usize, Vec<u8>)> {
        still::image_rgba(self.plain(name)?.id)
    }

    pub(crate) fn texture(&mut self, name: &str, [width, height]: [f64; 2], scale: f64) -> Option<(u32, u32)> {
        let hosted = Some(self.slot(name, "fill", width, height, scale, 0., 0)).filter(|image| image.id != 0);
        let image = hosted.or_else(|| self.plain(name));
        if image.is_none() {
            self.missing.insert(name.to_owned());
        }
        image.map(|HostPicture { id, .. }| {
            super::loom_image_keep(id, 0);
            (id, super::loom_image_stamp(id))
        })
    }

    fn plain(&mut self, name: &str) -> Option<HostPicture> {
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
        (image.id != 0).then_some(image)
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

    fn resolve(
        &mut self,
        request: &mut ImageRequest<'_>,
        scale: f64,
        source: Option<(&Snapshot<'_, '_>, Option<u32>)>,
    ) -> Result<Option<ImageAsset>, Error> {
        self.origin = Origin::Other;
        if request.name.is_empty() {
            return Ok(None);
        }
        let frame = request.shape.frame;
        let [width, height] = request.asked.unwrap_or([frame.width, frame.height]);
        let emoji = request.inline_emoji.then(|| format!("emoji:{}", request.name));
        let own = (emoji.is_none() || request.name.contains(':')).then_some((request.name.as_ref(), request.mode.as_ref()));
        let asks = own.into_iter().chain(emoji.as_deref().map(|name| (name, "")));
        let host = asks
            .clone()
            .find_map(|(name, mode)| HostRequest::answered(name, mode, [width, height], scale, request.current_rgba));
        let mut image = host.as_ref().map(|host| host.answer).unwrap_or_default();
        self.owned.extend(ticket(image));
        if image.ticket != 0 && request.bitmap {
            return Ok(None);
        }
        let mut absent = None;
        if image.id == 0 && self.proof_appearance.is_none() {
            for (name, mode) in asks {
                let used = self.absent.entry(Asked {
                    name: name.to_string(),
                    mode: mode.to_string(),
                    size: [width, height].map(f64::to_bits),
                    scale: scale.to_bits(),
                    current: request.current_rgba,
                }).or_default();
                used.set(self.frame);
                absent = Some(used.clone());
            }
        }
        if image.id == 0 && request.inline_emoji {
            let Some(dark) = self.proof_appearance else { return Ok(None) };
            if !request.name.contains(':') || self.proof(request.name.as_ref(), dark).id == 0 {
                return Ok(None);
            }
        }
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
            self.missing.insert(name.to_owned());
            if self.proof_appearance.is_none() && self.reported.insert(name.to_owned()) {
                eprintln!("missing picture {name:?}");
            }
            return Ok(None);
        }
        let tint = request.tint_rgba.or_else(|| {
            (image.template && !request.original_colors).then_some(request.accent_rgba)
        }).or(image.has_tint.then_some(image.fallback_tint));
        let mut id = image.id;
        if !hosted {
            if request.grayscale && tint.is_none() {
                id = self.samples.gray(id).unwrap_or(id);
            }
            if request.sampling != loom_render::sampling::Sampling::Linear
                && !matches!(request.placement, loom_render::placement::Placement::Slice(_))
            {
                let source = Size { width: image.width, height: image.height };
                request.placement.parts(source, request.shape.frame, Affine::IDENTITY, scale, None, |_, placed| {
                    id = self.samples.picture(id, request.sampling, [placed.width * scale, placed.height * scale]);
                })?;
            }
        }
        if id != image.id {
            self.origin = Origin::Other;
        } else if let Some(host) = host.filter(|host| host.answer.id == id && host.answer.ticket == 0) {
            self.origin = Origin::Host(host);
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
    use loom_render::{Frame, list::BoxShape, text::Value};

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
        assert_eq!(pictures.texture("preview", [200., 45.], 2.).unwrap().0, 2);
        assert_eq!(pictures.texture("preview", [200., 60.], 2.).unwrap().0, 1);
        assert!(pictures.missing.is_empty());
        assert_eq!(pictures.texture("nowhere", [200., 60.], 2.), None);
        assert_eq!(pictures.missing.first().unwrap(), "nowhere");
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
            let asked: HashSet<_> = images.absent.keys().map(|asked| (asked.name.as_str(), asked.mode.as_str())).collect();
            assert_eq!(asked, asks.iter().copied().collect());
            assert!(images.absent.keys().all(|asked| (asked.size, asked.scale) == ([24_f64.to_bits(); 2], 2_f64.to_bits())));
            assert!(!images.has_arrived());
            loom_host_page_image_source(Some(supply));
            let arrived = images.has_arrived();
            let asset = images.resolve(&mut request, 2., None).unwrap().unwrap();
            loom_host_page_image_source(None);
            assert!(arrived && images.absent.is_empty());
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
}
