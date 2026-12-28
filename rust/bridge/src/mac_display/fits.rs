use loom_render::picture::PictureBitmap;
use loom_vectors::geometry::{Rect, Transform};

#[repr(C)]
#[derive(Default)]
pub(crate) struct BitmapInfo {
    width: usize,
    height: usize,
    center: [f64; 4],
    sliced: u32,
}

pub(crate) fn bitmap_info(handle: u64, page: u64, element: u32, [width, height]: [usize; 2]) -> Option<BitmapInfo> {
    let [width, height] = if handle == 0 {
        if page == 0 || width == 0 || height == 0 {
            return None;
        }
        PictureBitmap::byte_count([width, height]).ok()?;
        [width, height]
    } else {
        crate::find::<PictureBitmap>(handle)?.size()
    };
    let center = (page != 0)
        .then(|| crate::with_page_snapshot(page, |s| s.layout.mask_operand(element)?.slice_center(width, height)))
        .flatten()
        .flatten();
    Some(BitmapInfo {
        width,
        height,
        center: center.map_or([0., 0., 1., 1.], |r| [r.x, r.y, r.width, r.height]),
        sliced: u32::from(center.is_some()),
    })
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Placement {
    scale: f64,
    x: f64,
    y: f64,
}

pub(crate) fn path_fit([x, y, width, height]: [f64; 4], [w, h]: [f64; 2]) -> Placement {
    let transform = Transform::fit(Rect { x, y, width, height }, w, h);
    Placement { scale: transform.a, x: transform.tx, y: transform.ty }
}

#[test]
fn native_mask_requires_a_page_and_bounded_image() {
    for (page, w, h) in [(0, 20, 20), (1, 0, 1), (1, 1, 0), (1, 8193, 1), (1, 1, usize::MAX)] {
        assert!(bitmap_info(0, page, 0, [w, h]).is_none());
    }
    let info = bitmap_info(0, 1, 0, [20, 10]).unwrap();
    assert_eq!((info.width, info.height, info.center, info.sliced), (20, 10, [0., 0., 1., 1.], 0));
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct PatternFit {
    count: usize,
    first: [f64; 4],
}

pub(crate) fn pattern_fit(width: f64, height: f64, image: [usize; 2], flags: u32) -> Option<PatternFit> {
    PictureBitmap::byte_count(image).ok()?;
    if !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0. {
        return None;
    }
    let pattern = loom_runtime::display::Pattern {
        name: None, size: None, tiled: flags & 256 != 0, blends: false, opacity: 1., from_bottom: flags & 512 != 0,
    };
    let tiles = pattern.tiles(image.map(|v| v as f64), loom_runtime::model::Frame { x: 0., y: 0., width, height });
    let tile = tiles.first()?;
    Some(PatternFit { count: tiles.len(), first: [tile.x, tile.y, tile.width, tile.height] })
}

#[test]
fn wallpaper_fits_the_delivered_image() {
    let tiles = pattern_fit(300., 600., [100, 300], 256 | 512).unwrap();
    assert_eq!((tiles.count, tiles.first), (2, [0., 0., 200., 600.]));
    assert_eq!(pattern_fit(300., 200., [100, 200], 0).unwrap().first, [0., -50., 300., 600.]);
    assert!(pattern_fit(300., 600., [0, 20], 0).is_none());
}
