#![forbid(unsafe_code)]

use super::{
    LottieImage, STORE, hosted, loom_image_frame_count, loom_image_height,
    loom_image_lottie_exists, loom_image_session, loom_image_stamp, loom_image_width, still,
};
pub(in crate::desktop) use super::soft::loom_image_blur;
pub use loom_render::sampling::Sampling;
use loom_render::sampling::{Step, bytes, gray_bgra, sample};
use std::{cell::RefCell, collections::HashMap, marker::PhantomData, rc::Rc};

const KEEP: usize = 2;

enum CopyImage {
    Still(still::DerivedImage),
    Animated(LottieImage),
}

impl CopyImage {
    fn live(&self) -> Option<u32> {
        match self {
            Self::Still(ticket) => still::loom_image_derived_exists(*ticket).then_some(ticket.id),
            Self::Animated(ticket) => loom_image_lottie_exists(*ticket).then_some(ticket.id),
        }
    }
}

impl Drop for CopyImage {
    fn drop(&mut self) {
        let _ = STORE.try_with(|_| match self {
            Self::Still(ticket) => still::loom_image_close_derived(*ticket),
            Self::Animated(ticket) if loom_image_lottie_exists(*ticket) => {
                hosted::loom_image_close(ticket.id)
            }
            _ => {}
        });
    }
}

struct Nearest {
    target: [usize; 2],
    image: CopyImage,
    frame: u64,
}

#[derive(Default)]
struct Variants {
    stamp: u32,
    ticket: u64,
    nearest: Vec<Nearest>,
    levels: HashMap<Step, CopyImage>,
    gray: Option<CopyImage>,
}

impl Variants {
    fn retire(self, closing: &mut Vec<CopyImage>) {
        closing.extend(self.nearest.into_iter().map(|n| n.image));
        closing.extend(self.levels.into_values());
        closing.extend(self.gray);
    }
}

#[derive(Default)]
pub struct Samples {
    session: u64,
    frame: u64,
    entries: HashMap<u32, Variants>,
    closing: Vec<CopyImage>,
    owner: PhantomData<Rc<()>>,
}

pub(in crate::desktop) fn dimensions(id: u32) -> [usize; 2] {
    [
        loom_image_width(id) as usize,
        loom_image_height(id) as usize,
    ]
}

pub(in crate::desktop) fn copy(id: u32, size: [usize; 2]) -> Option<Vec<u8>> {
    let mut pixels = vec![0; bytes(size).ok()?];
    still::loom_image_read(id, pixels.as_mut_slice().into()).then_some(pixels)
}

fn make(pixels: &[u8], width: usize, registered: Option<LottieImage>) -> Option<CopyImage> {
    let width = width.try_into().ok()?;
    if let Some(image) = registered {
        let id = still::loom_image_lottie_sample(image, pixels.into(), width);
        (id != 0).then_some(CopyImage::Animated(LottieImage {
            id,
            ticket: image.ticket,
        }))
    } else {
        let ticket = still::loom_image_derive(pixels.into(), width);
        (ticket.id != 0).then_some(CopyImage::Still(ticket))
    }
}

thread_local! {
    static DRAWN: RefCell<Samples> = RefCell::default();
}

pub fn swap(samples: &mut Samples) {
    DRAWN.with_borrow_mut(|drawn| std::mem::swap(drawn, samples));
}

pub fn drawn(id: u32, sampling: Sampling, shown: [f64; 2]) -> u32 {
    DRAWN.with_borrow_mut(|samples| samples.picture(id, sampling, shown))
}

impl Samples {
    fn refresh(&mut self) {
        let session = loom_image_session();
        if self.session != session {
            self.session = session;
            self.entries.clear();
            self.closing.clear();
        }
    }

    pub fn begin_frame(&mut self) {
        self.refresh();
        self.frame = self.frame.wrapping_add(1);
        self.closing.clear();
        for variants in self.entries.values_mut() {
            let entries = &mut variants.nearest;
            if entries.len() > KEEP {
                entries.drain(..entries.len() - KEEP);
            }
        }
    }

    pub fn begin_drawing(&mut self) {
        self.begin_frame();
        self.entries.retain(|&id, entry| loom_image_stamp(id) == entry.stamp);
    }

    pub fn discard(&mut self, id: u32) {
        if let Some(old) = self.entries.remove(&id) {
            old.retire(&mut self.closing);
        }
    }

    fn variants(&mut self, id: u32, ticket: u64) -> &mut Variants {
        self.refresh();
        let stamp = loom_image_stamp(id);
        let entry = self.entries.entry(id).or_default();
        if entry.stamp != stamp || entry.ticket != ticket {
            std::mem::replace(
                entry,
                Variants {
                    stamp,
                    ticket,
                    ..Default::default()
                },
            )
            .retire(&mut self.closing);
        }
        entry
    }

    pub fn gray(&mut self, id: u32) -> Option<u32> {
        let size = dimensions(id);
        bytes(size).ok()?;
        let entry = self.variants(id, 0);
        if let Some(known) = entry.gray.as_ref().and_then(CopyImage::live) {
            return Some(known);
        }
        let mut pixels = copy(id, size)?;
        gray_bgra(&mut pixels, size, size[0] * 4).ok()?;
        entry.gray = make(&pixels, size[0], None);
        entry.gray.as_ref()?.live()
    }

    pub fn picture(&mut self, id: u32, sampling: Sampling, shown: [f64; 2]) -> u32 {
        self.resolve(id, sampling, shown, None).unwrap_or(id)
    }

    pub fn registered(&mut self, id: u32, ticket: u64, sampling: Sampling, shown: [f64; 2]) -> u32 {
        let image = LottieImage { id, ticket };
        if !loom_image_lottie_exists(image) {
            return id;
        }
        self.resolve(id, sampling, shown, Some(image)).unwrap_or(id)
    }

    fn resolve(
        &mut self,
        id: u32,
        sampling: Sampling,
        shown: [f64; 2],
        registered: Option<LottieImage>,
    ) -> Option<u32> {
        if sampling == Sampling::Linear || loom_image_frame_count(id) > 1 {
            return None;
        }
        let size = dimensions(id);
        let step = sampling.target(size, shown)?;
        let frame = self.frame;
        let entry = self.variants(id, registered.map_or(0, |image| image.ticket));
        match step {
            Step::Nearest(target) => {
                if let Some(index) = entry.nearest.iter().position(|n| n.target == target) {
                    let mut known = entry.nearest.remove(index);
                    if let Some(handle) = known.image.live() {
                        known.frame = frame;
                        entry.nearest.push(known);
                        return Some(handle);
                    }
                }
            }
            _ => {
                if let Some(handle) = entry.levels.get(&step).and_then(CopyImage::live) {
                    return Some(handle);
                }
            }
        }
        let (pixels, width) = sample(step, copy(id, size)?, size).ok()?;
        let image = make(&pixels, width, registered)?;
        let handle = image.live()?;
        if let Step::Nearest(target) = step {
            entry.nearest.push(Nearest {
                target,
                frame,
                image,
            });
            if entry.nearest.len() > KEEP && entry.nearest[0].frame != frame {
                let old = entry.nearest.remove(0);
                self.closing.push(old.image);
            }
        } else {
            entry.levels.insert(step, image);
        }
        Some(handle)
    }
}

#[cfg(test)]
#[path = "sample_tests.rs"]
mod runtime_render_tests;

use safer_ffi::{layout::Opaque, prelude::*};

#[ffi_export]
pub fn loom_samples_open() -> repr_c::Box<Opaque<Samples>> {
    Box::new(Samples::default()).into()
}

#[ffi_export]
pub fn loom_samples_close(_cache: repr_c::Box<Opaque<Samples>>) {}

#[ffi_export]
pub fn loom_samples_begin(cache: &mut Opaque<Samples>) {
    cache.begin_frame();
}

#[ffi_export]
pub fn loom_samples_discard(cache: &mut Opaque<Samples>, id: u32) {
    cache.discard(id);
}

#[ffi_export]
pub fn loom_samples_nearest_count(cache: &Opaque<Samples>, id: u32) -> usize {
    if id == 0 {
        cache.entries.values().map(|entry| entry.nearest.len()).sum()
    } else {
        cache.entries.get(&id).map_or(0, |entry| entry.nearest.len())
    }
}

#[ffi_export]
pub fn loom_samples_get(cache: &mut Opaque<Samples>, id: u32, nearest: bool, w: f64, h: f64, ticket: u64) -> u32 {
    let sampling = if nearest { Sampling::Nearest } else { Sampling::Trilinear };
    if ticket == 0 {
        cache.picture(id, sampling, [w, h])
    } else {
        cache.registered(id, ticket, sampling, [w, h])
    }
}
