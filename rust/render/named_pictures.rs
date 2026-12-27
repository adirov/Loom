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
    runtime::{Size, Snapshot},
};
use safer_ffi::prelude::*;
use std::{cell::Cell, collections::HashSet};

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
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

const SYMBOL_LIMIT: usize = 256;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct SymbolKey {
    name: String,
    points: u32,
    weight: u32,
    scale: u32,
    fills: bool,
}

#[derive(Default)]
pub struct NamedPictures {
    session: u64,
    pub proof_appearance: Option<bool>,
    catalog: std::collections::HashMap<(bool, String), HostPicture>,
    symbols: std::collections::HashMap<SymbolKey, (Option<symbol::SymbolImage>, u64)>,
    frame: u64,
    owned: Vec<still::DerivedImage>,
    slot_images: Vec<still::DerivedImage>,
    samples: Samples,
    reported: HashSet<String>,
    pub missing: std::collections::BTreeSet<String>,
    revision: Option<Revision>,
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

    fn is_live(&self) -> bool {
        super::STORE
            .try_with(|s| s.borrow().generation == self.session)
            .unwrap_or(false)
    }

    fn close_symbols(&mut self, keeps: impl Fn(u64) -> bool) {
        let is_live = self.is_live();
        self.symbols.retain(|_, (symbol, frame)| {
            let stays = is_live && keeps(*frame);
            if is_live && !stays && let Some(symbol) = symbol {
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
        self.close_symbols(|_| false);
        self.release_pictures();
    }

    pub fn prepare(&mut self, rows: &mut PageImages, page: &Snapshot<'_, '_>) -> Result<(), Error> {
        let revision = Revision::from(page);
        if self.revision != Some(revision) {
            let last = self.frame;
            self.close_symbols(|frame| frame == last);
            self.release_pictures();
            self.catalog.clear();
            self.session = loom_image_session();
            self.frame += 1;
            self.samples.begin_frame();
            self.missing.clear();
        }
        rows.prepare_placed(page, Affine::IDENTITY, |request, instance| {
            self.resolve(request, page.layout.layout.scale, Some((page, instance)))
        })?;
        self.revision = Some(revision);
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
        if let Some((known, frame)) = self.symbols.get_mut(&key) {
            *frame = self.frame;
            return *known;
        }
        if self.symbols.len() >= SYMBOL_LIMIT {
            let now = self.frame;
            self.close_symbols(|frame| frame == now);
        }
        let made = symbol::loom_image_symbol(raw, points, weight, scale, fills);
        let found = (made.id != 0).then_some(made);
        self.symbols.insert(key, (found, self.frame));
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
        (image.id != 0).then_some(Size {
            width: image.width,
            height: image.height,
        })
    }

    pub(crate) fn sprite(&mut self, name: &str) -> Option<(usize, usize, Vec<u8>)> {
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
        if image.id == 0 {
            return None;
        }
        still::image_rgba(image.id)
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
        if request.name.is_empty() {
            return Ok(None);
        }
        let mut frame = request.shape.frame;
        let [width, height] = request.asked.unwrap_or([frame.width, frame.height]);
        let name = char_p::Box::try_from(request.name.to_string()).ok();
        let mode = char_p::Box::try_from(request.mode.to_string()).ok();
        let mut image = RESOLVE
            .get()
            .zip(name.as_ref())
            .zip(mode.as_ref())
            .map(|((resolve, name), mode)| {
                resolve(
                    name.as_ref().into(),
                    mode.as_ref().into(),
                    width,
                    height,
                    scale,
                    request.current_rgba,
                )
            })
            .unwrap_or_default();
        if image.ticket != 0 {
            self.owned.push(still::DerivedImage {
                id: image.id,
                ticket: image.ticket,
            });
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
        if image.id == 0
            && let Some(name) = name.as_ref()
        {
            let element = source.and_then(|(page, instance)| instance.map(|i| (page, i)));
            image = self.symbol_fill(request, name.as_ref(), scale, element)?;
        } else if let Some((page, _)) = source {
            self.place_symbol(request, &mut image, hosted, scale, page);
            frame = request.shape.frame;
        }
        if image.id == 0 {
            if request.optional {
                return Ok(None);
            }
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
            id = self.samples.picture(id, request.sampling, [frame.width * scale, frame.height * scale]);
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
