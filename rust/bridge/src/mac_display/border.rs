#![allow(unsafe_code)]
use super::{Sink, open, present};
use crate::{FAILED_ANSWER, LoomBridgeAnswer};
use std::panic::catch_unwind;

#[unsafe(no_mangle)]
extern "C" fn loom_ca_open() -> LoomBridgeAnswer {
    catch_unwind(open).unwrap_or(FAILED_ANSWER)
}
#[unsafe(no_mangle)]
extern "C" fn loom_ca_open_direct() -> LoomBridgeAnswer {
    catch_unwind(|| super::open_with_controls(true)).unwrap_or(FAILED_ANSWER)
}
#[unsafe(no_mangle)]
extern "C" fn loom_ca_present(
    handle: u64,
    page: u64,
    scale: f64,
    context: usize,
    sink: Option<Sink>,
) -> u32 {
    catch_unwind(|| present(handle, page, scale, context, sink?))
        .ok()
        .flatten()
        .unwrap_or(2)
}

#[repr(C)]
#[derive(Default)]
struct BitmapInfo {
    width: usize,
    height: usize,
    center: [f64; 4],
    sliced: u32,
}

#[unsafe(no_mangle)]
extern "C" fn loom_ca_bitmap_info(
    handle: u64,
    page: u64,
    element: u32,
    width: usize,
    height: usize,
) -> BitmapInfo {
    catch_unwind(|| {
        let [width, height] = if handle == 0 {
            if page == 0 || width == 0 || height == 0 {
                return None;
            }
            loom_render::picture::PictureBitmap::byte_count([width, height]).ok()?;
            [width, height]
        } else {
            crate::find::<loom_render::picture::PictureBitmap>(handle)?.size()
        };
        let center = (page != 0)
            .then(|| {
                crate::with_page_snapshot(page, |s| {
                    s.layout.mask_operand(element)?.slice_center(width, height)
                })
            })
            .flatten()
            .flatten();
        Some(BitmapInfo {
            width,
            height,
            center: center.map_or([0., 0., 1., 1.], |r| [r.x, r.y, r.width, r.height]),
            sliced: u32::from(center.is_some()),
        })
    })
    .ok()
    .flatten()
    .unwrap_or_default()
}

#[repr(C)]
struct Placement {
    scale: f64,
    x: f64,
    y: f64,
}

#[unsafe(no_mangle)]
extern "C" fn loom_ca_path_fit(x: f64, y: f64, width: f64, height: f64, w: f64, h: f64) -> Placement {
    use loom_vectors::geometry::{Rect, Transform};
    let transform = Transform::fit(Rect { x, y, width, height }, w, h);
    Placement { scale: transform.a, x: transform.tx, y: transform.ty }
}

#[test]
fn native_mask_requires_a_page_and_bounded_image() {
    for (page, w, h) in [(0, 20, 20), (1, 0, 1), (1, 1, 0), (1, 8193, 1), (1, 1, usize::MAX)] {
        let info = loom_ca_bitmap_info(0, page, 0, w, h);
        assert_eq!((info.width, info.height), (0, 0));
    }
}
