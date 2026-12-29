#![deny(unsafe_code)]

mod ascii_3d;
mod asset_values;
mod audio;
mod border;
mod time_picker;
mod charts;
mod code_editor;
mod color_picker;
mod compiler;
mod counter_roll;
mod editor_history;
mod grid_path;
mod language_server;
mod mac_display;
mod nav_grid;
mod markdown;
mod mixer;
mod page;
pub use loom_runtime::{
    controls::{
        caret_places::{CaretPlaces, GlyphEdges, Letter},
        typing::{Row, Rows},
    },
    identity::InstanceId,
};
pub use page::{TypingHost, effect_seen, page_presented, page_shown, page_wait, set_typing_host, with_page_snapshot, with_painted_page, with_presented_page};
mod morph;
mod physics_2d;
mod pixels;
mod pose;
mod radial;
mod reels;
mod raster;
mod regex;
mod signatures;
mod split;
mod segments;
mod step_slider;
mod shader;
mod shapes;
mod spelling;
mod text_morph;
mod text_tools;
mod wire_bytes;
mod svg;
mod vectors;
mod tile_gids;
mod tab_lens;
mod terrain_particles;

#[doc(hidden)]
pub use border::{answer, answer_into, loom_bridge_free, loom_page_advance, loom_page_open, physics_2d_kernels};
pub use border::{
    loom_physics_deformable_create, loom_physics_deformable_destroy, loom_physics_deformable_exec,
    loom_physics_deformable_read_out, loom_physics_stateless_exec, loom_physics_world_create,
    loom_physics_world_destroy, loom_physics_world_exec, loom_physics_world_read_out,
    loom_physics_world_update, physics_kernels,
};

use std::{
    any::Any,
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
    sync::{
        Arc, LazyLock, PoisonError, RwLock,
        atomic::{AtomicU64, Ordering},
    },
};

type Kept = HashMap<u64, Arc<dyn Any + Send + Sync>, BuildHasherDefault<NumberHasher>>;

#[derive(Default)]
struct NumberHasher(u64);

impl Hasher for NumberHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|&byte| self.write_u64(byte.into()));
    }

    fn write_u64(&mut self, number: u64) {
        self.0 = (self.0.rotate_left(8) ^ number).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

static KEPT: LazyLock<RwLock<Kept>> = LazyLock::new(RwLock::default);
static LAST: AtomicU64 = AtomicU64::new(0);

const DONE: u32 = 0;
const REFUSED: u32 = 1;
const FAILED: u32 = 2;

const REFUSED_ANSWER: LoomBridgeAnswer = LoomBridgeAnswer::empty(REFUSED);
const FAILED_ANSWER: LoomBridgeAnswer = LoomBridgeAnswer::empty(FAILED);

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoomBridgeAnswer {
    pub id: u64,
    length: usize,
    pub state: u32,
    pub reason: u32,
}

impl LoomBridgeAnswer {
    const fn empty(state: u32) -> Self {
        Self {
            id: 0,
            length: 0,
            state,
            reason: 0,
        }
    }
}

pub fn keep<T: Any + Send + Sync>(
    length: impl FnOnce(&T) -> usize,
    work: impl FnOnce() -> Option<T>,
) -> LoomBridgeAnswer {
    let Some(value) = work() else {
        return REFUSED_ANSWER;
    };
    let length = length(&value);
    let id = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    let mut kept = KEPT.write().unwrap_or_else(PoisonError::into_inner);
    kept.insert(id, Arc::new(value));
    LoomBridgeAnswer {
        id,
        length,
        state: DONE,
        reason: 0,
    }
}

pub fn bytes(work: impl FnOnce() -> Option<Vec<u8>>) -> LoomBridgeAnswer {
    keep(Vec::len, work)
}

pub fn is_kept(id: u64) -> bool {
    KEPT.read().unwrap_or_else(PoisonError::into_inner).contains_key(&id)
}

pub fn find<T: Any + Send + Sync>(id: u64) -> Option<Arc<T>> {
    if page::host::is_fast_id(id) {
        return page::host::find_fast_request(id)?.downcast().ok();
    }
    let kept = KEPT.read().unwrap_or_else(PoisonError::into_inner);
    kept.get(&id).cloned()?.downcast().ok()
}

pub(crate) fn with<T: Any, R>(id: u64, work: impl FnOnce(&T) -> R) -> Option<R> {
    let kept = KEPT.read().unwrap_or_else(PoisonError::into_inner);
    kept.get(&id)?.downcast_ref().map(work)
}

pub(crate) fn with_pair<A: Any, B: Any, R>(a: u64, b: u64, work: impl FnOnce(&A, &B) -> R) -> Option<R> {
    let kept = KEPT.read().unwrap_or_else(PoisonError::into_inner);
    let first = kept.get(&a)?.downcast_ref()?;
    let second = kept.get(&b)?.downcast_ref()?;
    Some(work(first, second))
}

fn read(bytes: &[u8], buffer: &mut [u8]) -> bool {
    let is_whole = buffer.len() == bytes.len();
    if is_whole {
        buffer.copy_from_slice(bytes);
    }
    is_whole
}

fn read_numbers(bytes: &[u8], buffer: &mut [u32]) -> bool {
    let (words, _) = bytes.as_chunks::<4>();
    let is_whole = buffer.len() == words.len();
    if is_whole {
        for (number, word) in buffer.iter_mut().zip(words) {
            *number = u32::from_le_bytes(*word);
        }
    }
    is_whole
}

fn free(id: u64) -> bool {
    let freed = KEPT
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&id);
    freed.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_never_given_twice() {
        let made = bytes(|| Some(vec![1, 2, 3]));
        assert_eq!((made.length, made.state), (3, DONE));
        assert!(free(made.id));
        assert!(!free(made.id));
        assert_ne!(bytes(|| Some(vec![])).id, made.id);
    }

    #[test]
    fn a_refusal_keeps_nothing() {
        let refused = bytes(|| None);
        assert_eq!((refused.id, refused.length, refused.state), (0, 0, REFUSED));
        assert!(!free(0));
    }

    #[test]
    fn an_object_is_found_by_its_own_type_until_it_is_freed() {
        let made = keep(|_| 0, || Some(String::from("kept")));
        let held = find::<String>(made.id).unwrap();
        assert!(find::<Vec<u8>>(made.id).is_none());
        assert!(free(made.id));
        assert!(find::<String>(made.id).is_none());
        assert_eq!(*held, "kept");
    }
}

mod picture;
pub use picture::with_decoded_picture;

mod picture_layer;
mod clock;
mod scroll;
mod menu;
mod surface_menu;
mod find_text;
mod flight;
mod access;
mod navigation;
mod glass;
mod tiled;
mod gltf;
