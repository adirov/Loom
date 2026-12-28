use super::{Media, Pixmap, STORE, swap_red_blue};
use safer_ffi::{prelude::*, slice};

pub const HANDLE: u64 = u64::MAX;
pub const MAX_SIDE: u32 = 2048;
pub const MAX_PAGE_SIDE: u32 = 8192;
const SHARED_MIN_BYTES: usize = 4096;

fn hosted(items: &mut [Media], id: u32) -> Option<&mut Media> {
    items.get_mut(id.wrapping_sub(1) as usize).filter(|media| media.handle == HANDLE)
}

#[ffi_export]
pub fn loom_image_create() -> u32 {
    STORE.with_borrow_mut(|s| {
        let media = Media { handle: HANDLE, frames: 1, ..Media::default() };
        if let Some(index) = s.vacant.pop() {
            s.items[index as usize] = media;
            return index + 1;
        }
        s.items.push(media);
        s.items.len() as u32
    })
}

#[ffi_export]
pub fn loom_image_preserve(source: u32, previous: u32) -> u32 {
    let pixels = STORE.with_borrow(|s| {
        let pixels = s.items.get(source.checked_sub(1)? as usize)?.pixels.as_ref()?;
        Some(Pixmap { width: pixels.width, height: pixels.height, image: pixels.image.clone() })
    });
    let Some(pixels) = pixels else { return 0 };
    if previous != 0 {
        return STORE.with_borrow_mut(|s| {
            hosted(&mut s.items, previous).map(|slot| slot.pixels.as_ref().is_some_and(|old| std::sync::Arc::ptr_eq(&old.image, &pixels.image)))
        }).map_or(0, |same| if same || install(previous, pixels) { previous } else { 0 });
    }
    let id = loom_image_create();
    if install(id, pixels) { return id; }
    loom_image_close(id);
    0
}

#[ffi_export]
pub fn loom_image_push(id: u32, width: u32, height: u32, rgba: Option<slice::Ref<'_, u8>>) -> bool {
    let Some(rgba) = rgba else { return false };
    let sides = 1..=MAX_SIDE;
    if !sides.contains(&width) || !sides.contains(&height) || rgba.len() != width as usize * height as usize * 4 {
        return false;
    }
    show(id, width, height, swap_red_blue(&rgba))
}

#[ffi_export]
pub fn loom_image_push_rows(id: u32, width: u32, height: u32, stride: u32, bgra: Option<slice::Ref<'_, u8>>) -> bool {
    let Some(bgra) = bgra else { return false };
    let (sides, row, stride) = (1..=MAX_PAGE_SIDE, width as usize * 4, stride as usize);
    if !sides.contains(&width) || !sides.contains(&height) || stride < row || bgra.len() / stride < height as usize {
        return false;
    }
    let pixels = if stride == row {
        bgra[..row * height as usize].to_vec()
    } else {
        bgra.chunks_exact(stride).take(height as usize).map(|line| &line[..row]).collect::<Vec<_>>().concat()
    };
    show(id, width, height, pixels)
}

#[cfg(target_os = "linux")]
pub fn show_page(id: u32, (width, height): (u32, u32), bgra: Vec<u8>) -> bool {
    show(id, width, height, bgra)
}

pub fn show_snapshot(id: u32, width: u32, height: u32, rgba: Vec<u8>) -> bool {
    width <= MAX_SIDE && height <= MAX_SIDE && Pixmap::from_rgba(width, height, rgba).is_some_and(|pixels| install(id, pixels))
}

fn show(id: u32, width: u32, height: u32, bgra: Vec<u8>) -> bool {
    Pixmap::from_bgra(width, height, bgra).is_some_and(|pixels| install(id, pixels))
}

fn install(id: u32, pixels: Pixmap) -> bool {
    let (width, height) = (pixels.width, pixels.height);
    STORE.with_borrow_mut(|s| {
        let Some(media) = hosted(&mut s.items, id) else { return false };
        let Some(ticket) = s.last_ticket.checked_add(1) else { return false };
        let shares = media.tick == 0 && pixels.bytes().len() > SHARED_MIN_BYTES;
        s.last_ticket = ticket;
        media.host_ticket = ticket;
        media.size = (width, height);
        media.replace_pixels(if shares { s.still_images.intern(pixels) } else { pixels });
        media.tick += 1;
        media.stamp = super::next_stamp();
        media.reduced = None;
        media.reducing = false;
        media.texture = None;
        media.used.clear();
        s.retired.extend(media.prepared.drain().map(|(_, image)| image));
        s.retired.append(&mut media.strips);
        true
    })
}

#[ffi_export]
pub fn loom_image_session() -> u64 {
    STORE.with_borrow(|s| s.generation)
}

#[ffi_export]
pub fn loom_image_close(id: u32) {
    STORE.with_borrow_mut(|s| {
        if hosted(&mut s.items, id).is_some() {
            s.release(id - 1);
        } else if !s.leave(id) {
            close_made(s, id);
        }
    });
}

fn close_made(s: &mut super::Store, id: u32) {
    let index = id.wrapping_sub(1);
    let Some(media) = s.items.get(index as usize) else { return };
    if media.handle != 0 || media.derived_ticket != 0 || media.pixels.is_none() {
        return;
    }
    if media.ticket != 0 {
        let mut sampled = false;
        for samples in s.samples.values_mut() {
            if let Some(at) = samples.iter().position(|&sample| sample == index) {
                samples.swap_remove(at);
                sampled = true;
                break;
            }
        }
        if !sampled {
            return;
        }
    }
    s.release(index);
}

#[cfg(test)]
mod tests {
    use super::{super::{loom_image_height, loom_image_state, loom_image_width, reset, tests::exclusive}, *};

    fn push(id: u32, width: u32, height: u32, rgba: &[u8]) -> bool {
        loom_image_push(id, width, height, Some(rgba.into()))
    }

    fn shown(id: u32) -> Option<Vec<u8>> {
        STORE.with_borrow_mut(|s| Some(s.items[id as usize - 1].pixels.as_ref()?.bytes().to_vec()))
    }

    #[test]
    fn host_frames_keep_premultiplied_channels_before_and_after_paint() {
        use super::super::{prepare, still::loom_image_read};
        let _guard = exclusive();
        reset();
        let id = loom_image_create();
        for count in [1, 3, 15, 16, 17, 127, 256] {
            let rgba: Vec<_> = (0..count).flat_map(|i| [i as u8, (i / 2) as u8, (i / 3) as u8, i as u8]).collect();
            let bgra: Vec<_> = (0..count).flat_map(|i| [(i / 3) as u8, (i / 2) as u8, i as u8, i as u8]).collect();
            assert!(push(id, count, 1, &rgba));
            let mut out = vec![0; rgba.len()];
            assert!(loom_image_read(id, out.as_mut_slice().into()));
            assert_eq!(out, bgra);
            STORE.with_borrow_mut(|s| {
                let pixels = s.items[id as usize - 1].pixels.as_ref().unwrap();
                let reference = Pixmap::from_rgba(count, 1, rgba).unwrap();
                for tint in [0, 0x78a9c8ac] {
                    let actual = prepare(pixels, tint).unwrap();
                    let expected = prepare(&reference, tint).unwrap();
                    assert_eq!(actual.as_bytes(0), expected.as_bytes(0));
                }
            });
            assert!(loom_image_read(id, out.as_mut_slice().into()));
            assert_eq!(out, bgra);
        }
        loom_image_close(id);
        reset();
    }

    #[test]
    fn a_host_picture_keeps_its_id_while_its_pixels_change() {
        let _guard = exclusive();
        reset();
        let id = loom_image_create();
        assert!(push(id, 1, 2, &[1, 2, 3, 255, 4, 5, 6, 255]));
        assert_eq!((loom_image_state(id), loom_image_width(id), loom_image_height(id)), (1, 1, 2));
        assert!(push(id, 2, 1, &[7, 8, 9, 255, 1, 1, 1, 255]));
        assert_eq!((loom_image_width(id), loom_image_height(id)), (2, 1));
        assert_eq!(shown(id).unwrap(), [9, 8, 7, 255, 1, 1, 1, 255]);
        STORE.with_borrow(|s| assert!(!s.items[0].needs(0)));
        reset();
    }

    #[test]
    fn artwork_shares_a_frame_but_keeps_its_own_handle_until_released() {
        let _guard = exclusive();
        reset();
        let source = loom_image_create();
        assert_eq!(loom_image_preserve(source, 0), 0);
        assert!(push(source, 1, 1, &[1, 2, 3, 255]));
        let slot = loom_image_preserve(source, 0);
        assert_ne!(source, slot);
        assert!(shares_pixels(source, slot));
        let stamp = super::super::loom_image_stamp(slot);
        assert_eq!(loom_image_preserve(source, slot), slot);
        assert_eq!(super::super::loom_image_stamp(slot), stamp);
        assert!(push(source, 1, 1, &[3, 4, 5, 255]));
        assert_eq!(shown(slot).unwrap(), [3, 2, 1, 255]);
        assert_eq!(loom_image_preserve(source, slot), slot);
        loom_image_close(source);
        assert_eq!(shown(slot).unwrap(), [5, 4, 3, 255]);
        assert_eq!(loom_image_preserve(source, slot), 0);
        loom_image_close(slot);
        reset();
    }

    fn shares_pixels(first: u32, second: u32) -> bool {
        STORE.with_borrow(|store| {
            let first_image = &store.items[first as usize - 1].pixels.as_ref().unwrap().image;
            let second_image = &store.items[second as usize - 1].pixels.as_ref().unwrap().image;
            std::sync::Arc::ptr_eq(first_image, second_image)
        })
    }

    #[test]
    fn equal_host_frames_share_pixels_until_either_host_changes() {
        let _guard = exclusive();
        reset();
        let [first, second] = [0; 2].map(|_| loom_image_create());
        let data = [1, 2, 3, 255, 4, 5, 6, 255].repeat(1024);
        assert!(push(first, 64, 32, &data));
        assert!(push(second, 64, 32, &data));
        assert!(shares_pixels(first, second));
        let replacement = [7, 8, 9, 255, 1, 2, 3, 255].repeat(1024);
        assert!(push(first, 64, 32, &replacement));
        assert!(!shares_pixels(first, second));
        assert_eq!(shown(second).unwrap(), swap_red_blue(&data));
        loom_image_close(first);
        assert_eq!(shown(second).unwrap(), swap_red_blue(&data));
        loom_image_close(second);
        reset();
    }

    #[test]
    fn small_and_replaced_host_frames_do_not_enter_the_shared_pool() {
        let _guard = exclusive();
        reset();
        let [small_first, small_second, large_first, large_second] =
            [0; 4].map(|_| loom_image_create());
        let small_pixels = [1, 2, 3, 255].repeat(1024);
        assert!(push(small_first, 32, 32, &small_pixels));
        assert!(push(small_second, 32, 32, &small_pixels));
        assert!(!shares_pixels(small_first, small_second));

        let large_pixels = [4, 5, 6, 255].repeat(2048);
        assert!(push(large_first, 64, 32, &large_pixels));
        assert!(push(large_second, 64, 32, &large_pixels));
        assert!(shares_pixels(large_first, large_second));
        assert!(push(large_first, 64, 32, &large_pixels));
        assert!(!shares_pixels(large_first, large_second));
        assert_eq!(shown(large_second).unwrap(), swap_red_blue(&large_pixels));
        reset();
    }

    #[test]
    fn a_closed_id_is_given_to_the_next_picture() {
        let _guard = exclusive();
        reset();
        let [first, second] = [0; 2].map(|_| loom_image_create());
        assert_ne!(first, second);
        assert!(push(first, 1, 1, &[0; 4]));
        loom_image_close(first);
        loom_image_close(first);
        assert!(!push(first, 1, 1, &[0; 4]));
        assert_eq!(loom_image_create(), first);
        assert!(shown(first).is_none());
        assert_eq!(loom_image_create(), 3);
        reset();
    }

    #[test]
    fn a_reused_host_id_ignores_the_previous_reduction() {
        use super::super::{Done, apply, soft::reduced};
        use crate::desktop::blur::SOURCE_SIDE;
        use std::sync::Arc;

        let _guard = exclusive();
        reset();
        let id = loom_image_create();
        let index = id - 1;
        let width = SOURCE_SIDE + 1;
        let complete_reduction = || {
            STORE.with_borrow_mut(|s| {
                let media = &mut s.items[index as usize];
                let image = Arc::clone(&media.pixels.as_ref().unwrap().image);
                media.reducing = true;
                let result = Done::Reduced(
                    media.request(s.generation, index),
                    Arc::downgrade(&image),
                    reduced(&image, media.size),
                );
                (media.tick, image, result)
            })
        };
        assert!(push(id, width, 1, &[10, 0, 0, 255].repeat(width as usize)));
        let (previous_tick, previous_image, previous) = complete_reduction();
        loom_image_close(id);
        assert_eq!(loom_image_create(), id);
        assert!(push(id, width, 1, &[20, 0, 0, 255].repeat(width as usize)));
        let (current_tick, _, current) = complete_reduction();
        assert_eq!(previous_tick, current_tick);

        drop(apply(vec![previous]));
        STORE.with_borrow(|s| {
            let media = &s.items[index as usize];
            assert!(
                media.reducing,
                "результат закрытого кадра снял флаг обработки нового кадра"
            );
            assert!(media.reduced.is_none());
        });
        drop(previous_image);

        drop(apply(vec![current]));
        STORE.with_borrow(|s| {
            let media = &s.items[index as usize];
            assert!(!media.reducing);
            assert_eq!(
                media.reduced.as_ref().unwrap().bytes().get(..4),
                Some([0, 0, 20, 255].as_slice())
            );
        });
        reset();
    }

    #[test]
    fn reused_host_generation_rejects_reduction_even_with_shared_identical_pixels() {
        use super::super::{Done, apply, soft::reduced};
        use crate::desktop::blur::SOURCE_SIDE;
        use std::sync::Arc;
        let _guard = exclusive();
        reset();
        let id = loom_image_create();
        let index = id - 1;
        let width = SOURCE_SIDE + 1;
        let height = 3;
        let data = [10, 0, 0, 255].repeat(width as usize * height as usize);
        let finish_reduction = || {
            STORE.with_borrow_mut(|store| {
                let media = &mut store.items[index as usize];
                let image = media.pixels.as_ref().unwrap().image.clone();
                media.reducing = true;
                let result = Done::Reduced(
                    media.request(store.generation, index),
                    Arc::downgrade(&image),
                    reduced(&image, media.size),
                );
                (image, result)
            })
        };
        assert!(push(id, width, height, &data));
        let (previous_image, previous) = finish_reduction();
        loom_image_close(id);
        assert_eq!(loom_image_create(), id);
        assert!(push(id, width, height, &data));
        let (current_image, current) = finish_reduction();
        assert!(Arc::ptr_eq(&previous_image, &current_image));
        drop(apply(vec![previous]));
        STORE.with_borrow(|s| {
            let media = &s.items[index as usize];
            assert!(media.reducing && media.reduced.is_none());
        });
        drop(apply(vec![current]));
        STORE.with_borrow(|s| {
            let media = &s.items[index as usize];
            assert!(!media.reducing && media.reduced.is_some());
        });
        reset();
    }

    #[test]
    fn rows_of_a_picture_keep_their_colors_without_the_padding() {
        let _guard = exclusive();
        reset();
        let id = loom_image_create();
        let push = |width, height, stride, bgra: &[u8]| loom_image_push_rows(id, width, height, stride, Some(bgra.into()));
        let tight = [1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 128];
        assert!(push(2, 2, 8, &tight));
        assert_eq!((shown(id).unwrap(), loom_image_width(id), loom_image_height(id)), (tight.to_vec(), 2, 2));
        let padded = [1, 2, 3, 255, 4, 5, 6, 255, 0, 0, 0, 0, 7, 8, 9, 255, 10, 11, 12, 128, 0, 0, 0, 0];
        assert!(push(1, 1, 4, &tight) && push(2, 2, 12, &padded));
        assert_eq!(shown(id).unwrap(), tight);
        assert!(push(3840, 2160, 3840 * 4, &vec![9; 3840 * 2160 * 4]));
        assert_eq!((loom_image_width(id), loom_image_height(id)), (3840, 2160));
        for (width, height, stride) in [(0, 1, 4), (1, 0, 4), (2, 2, 7), (2, 3, 8), (2, 1, 0), (MAX_PAGE_SIDE + 1, 1, u32::MAX)] {
            assert!(!push(width, height, stride, &tight), "{width} {height} {stride}");
        }
        assert_eq!((loom_image_width(id), loom_image_height(id)), (3840, 2160));
        reset();
    }

    #[test]
    fn pixels_that_do_not_fill_the_size_are_refused() {
        let _guard = exclusive();
        reset();
        let id = loom_image_create();
        assert!(!push(id, 0, 1, &[]));
        assert!(!push(id, 2, 1, &[0; 4]));
        assert!(!push(id, MAX_SIDE + 1, 1, &[0; (MAX_SIDE as usize + 1) * 4]));
        assert!(!push(id + 1, 1, 1, &[0; 4]));
        reset();
    }
}
