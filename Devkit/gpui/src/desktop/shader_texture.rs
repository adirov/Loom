pub use loom_render::shader_texture::{Inputs, MAX_BYTES, Picture, Texture, Wrap, fits};
use safer_ffi::prelude::*;
use std::{cell::RefCell, collections::HashMap, mem::take, sync::Arc};

#[derive(Default)]
struct Store {
    pictures: HashMap<u32, Arc<Picture>>,
    last: u32,
    given: Inputs,
}

thread_local! {
    static STORE: RefCell<Store> = RefCell::default();
}

pub fn inputs() -> Inputs {
    STORE.with_borrow_mut(|s| take(&mut s.given))
}

#[ffi_export]
pub fn loom_texture_open(
    columns: u32,
    rows: u32,
    bgra: c_slice::Ref<'_, u8>,
    numbers: c_slice::Ref<'_, f32>,
    is_reduced: bool,
) -> u32 {
    let Some(picture) = Picture::new(columns as usize, rows as usize, &bgra, &numbers, is_reduced)
    else {
        return 0;
    };
    STORE.with_borrow_mut(|s| {
        if s.pictures.values().map(|held| held.bytes()).sum::<usize>() + picture.bytes() > MAX_BYTES
        {
            return 0;
        }
        s.last = s.last.checked_add(1).unwrap_or(1);
        s.pictures.insert(s.last, Arc::new(picture));
        s.last
    })
}

#[ffi_export]
pub fn loom_texture_close(texture: u32) {
    STORE.with_borrow_mut(|s| s.pictures.remove(&texture));
}

impl Store {
    fn texture(&self, id: u32, wrap: u32, linear: bool) -> Option<Texture> {
        self.pictures
            .get(&id)
            .cloned()
            .zip(Wrap::new(wrap))
            .map(|(picture, wrap)| Texture::new(id, picture, wrap, linear))
    }
}

#[ffi_export]
pub fn loom_program_input(slot: u32, texture: u32, wrap: u32, linear: bool) {
    STORE.with_borrow_mut(|s| {
        let made = s.texture(texture, wrap, linear);
        if let Some(held) = s.given.get_mut(slot as usize) {
            *held = made;
        }
    });
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomTexel {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

#[ffi_export]
pub fn loom_texture_sample(
    texture: u32,
    wrap: u32,
    linear: bool,
    x: f32,
    y: f32,
    level: f32,
) -> LoomTexel {
    let [r, g, b, a] = STORE
        .with_borrow(|s| s.texture(texture, wrap, linear))
        .map_or([0.; 4], |texture| texture.sample([x, y], level));
    LoomTexel { r, g, b, a }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unusable_and_too_many_textures_are_refused() {
        let open = |columns: u32, rows: u32, bytes: usize, numbers: usize| {
            loom_texture_open(
                columns,
                rows,
                vec![0; bytes].as_slice().into(),
                vec![0.; numbers].as_slice().into(),
                false,
            )
        };
        for (columns, rows, bytes, numbers) in [
            (0, 1, 0, 0),
            (2, 2, 15, 0),
            (2, 2, 16, 4),
            (2, 2, 0, 3),
            (2049, 1, 2049 * 4, 0),
            (2048, 513, 2048 * 513 * 4, 0),
        ] {
            assert_eq!(open(columns, rows, bytes, numbers), 0, "{columns} {rows} {bytes} {numbers}");
        }
        let held: Vec<u32> = (0..9).map(|_| open(1024, 1024, 4 << 20, 0)).collect();
        assert!(held[..8].iter().all(|id| *id > 0) && held[8] == 0);
        loom_texture_close(held[0]);
        let last = open(1, 1, 0, 1);
        assert!(last > held[7]);
        loom_program_input(1, last, 3, false);
        loom_program_input(2, last, 0, false);
        loom_program_input(0, held[0], 0, false);
        let given = inputs();
        assert!(given[0].is_none() && given[1].as_ref().is_some_and(|input| input.wrap() == Wrap::Zero));
        assert!(inputs().iter().all(Option::is_none));
        for id in held.into_iter().chain([last]) {
            loom_texture_close(id);
        }
    }

    #[test]
    fn one_place_of_a_picture_is_read_for_a_list_of_records() {
        let id = loom_texture_open(
            1,
            1,
            [51, 102, 255, 255].as_slice().into(),
            [].as_slice().into(),
            true,
        );
        assert_eq!(
            loom_texture_sample(id, 0, true, 0.5, 0.5, 0.),
            LoomTexel {
                r: 1.,
                g: 0.4,
                b: 0.2,
                a: 1.
            }
        );
        assert_eq!(
            [(id, 3, 2.), (id, 9, 0.5), (0, 0, 0.5)]
                .map(|(id, wrap, x)| loom_texture_sample(id, wrap, true, x, 0.5, 0.)),
            [LoomTexel::default(); 3]
        );
        loom_texture_close(id);
    }
}
