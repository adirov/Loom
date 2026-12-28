use super::{Media, Pixmap, STORE};
use safer_ffi::prelude::*;

const MAX_SIDE: f32 = 1024.;

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SymbolImage {
    pub id: u32,
    pub w: f32,
    pub h: f32,
}

#[cfg(not(target_os = "macos"))]
pub struct Icon {
    pub light: &'static str,
    pub regular: &'static str,
    pub bold: &'static str,
    pub solid: &'static str,
}

#[cfg(not(target_os = "macos"))]
#[path = "symbol_set.rs"]
mod set;

#[cfg(not(target_os = "macos"))]
mod drawn {
    use super::{Icon, Pixmap, set};
    use resvg::{
        tiny_skia::{Pixmap as Canvas, Transform},
        usvg::{Options, Resolvers, Tree},
    };

    const UNIT: f32 = 1. / 200.;
    const PIXELS: f32 = 4096.;

    pub fn find(name: &str) -> Option<(&'static Icon, bool)> {
        let at = set::NAMES.binary_search_by(|(known, ..)| (*known).cmp(name)).ok()?;
        let (_, icon, solid) = set::NAMES[at];
        Some((&set::ICONS[usize::from(icon)], solid))
    }

    fn outline(icon: &Icon, weight: f32) -> &'static str {
        match weight {
            w if w < 350. => icon.light,
            w if w < 550. => icon.regular,
            _ => icon.bold,
        }
    }

    fn thickening(weight: f32) -> f32 {
        match weight {
            w if w < 550. => 0.,
            w if w < 650. => 6.,
            w if w < 750. => 10.,
            _ => 14.,
        }
    }

    fn box_ratios(name: &str, weight: f32) -> Option<[f32; 2]> {
        let at = set::BOXES.binary_search_by(|(known, _)| (*known).cmp(name)).ok()?;
        let column = match weight {
            w if w < 350. => 0,
            w if w < 550. => 2,
            w if w < 650. => 4,
            _ => 6,
        };
        let ratios = &set::BOXES[at].1;
        Some([f32::from(ratios[column]) / 1000., f32::from(ratios[column + 1]) / 1000.])
    }

    pub fn tree(path: &str, thickening: f32) -> Option<Tree> {
        let stroke = if thickening > 0. { format!(" stroke=\"#000\" stroke-width=\"{thickening}\" stroke-linejoin=\"round\"") } else { String::new() };
        let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 256 256\" width=\"256\" height=\"256\"><path d=\"{path}\"{stroke}/></svg>");
        Tree::from_str(&svg, &Options::default(), &Resolvers::default()).ok()
    }

    pub fn raster(name: &str, points: f32, weight: f32, scale: f32) -> Option<([f32; 2], Pixmap)> {
        let (icon, solid) = find(name)?;
        let (path, thick) = if solid { (icon.solid, thickening(weight)) } else { (outline(icon, weight), 0.) };
        let tree = tree(path, thick)?;
        let ink = tree.root().stroke_bounding_box().or_else(|| tree.root().bounding_box())?;
        let [width, height] = match box_ratios(name, weight) {
            Some([across, down]) => [(points * across).round().max(1.), (points * down).round().max(1.)],
            None => [ink.width() * points * UNIT, ink.height() * points * UNIT],
        };
        let (columns, rows) = ((width * scale).ceil().max(1.), (height * scale).ceil().max(1.));
        if columns > PIXELS || rows > PIXELS {
            return None;
        }
        let mut canvas = Canvas::new(columns as u32, rows as u32)?;
        let zoom = (width / ink.width()).min(height / ink.height()) * scale;
        let (x, y) = ((columns - ink.width() * zoom) / 2. - ink.x() * zoom, (rows - ink.height() * zoom) / 2. - ink.y() * zoom);
        resvg::render(&tree, Transform::from_row(zoom, 0., 0., zoom, x, y), &mut canvas.as_mut());
        Pixmap::from_rgba(canvas.width(), canvas.height(), canvas.take()).map(|pixels| ([width, height], pixels))
    }
}

#[cfg(not(target_os = "macos"))]
fn raster(name: &str, points: f32, weight: f32, scale: f32, _: bool) -> Option<([f32; 2], Pixmap)> {
    drawn::raster(name, points, weight, scale)
}

#[cfg(target_os = "macos")]
fn raster(name: &str, points: f32, weight: f32, scale: f32, fills_pixels: bool) -> Option<([f32; 2], Pixmap)> {
    let symbol = gpui_platform::system_symbol(name, points, gpui::FontWeight(weight), scale, fills_pixels)?;
    Some(([symbol.size.width.into(), symbol.size.height.into()], Pixmap::from_image(symbol.image)))
}

#[ffi_export]
pub fn loom_image_symbol(name: char_p::Ref<'_>, points: f32, weight: f32, scale: f32, fills_pixels: bool) -> SymbolImage {
    if !(points > 0. && points <= MAX_SIDE && scale > 0. && scale <= 8.) {
        return SymbolImage::default();
    }
    let Some(([w, h], pixels)) = raster(name.to_str(), points, weight, scale, fills_pixels) else { return SymbolImage::default() };
    let id = STORE.with_borrow_mut(|s| s.place(Media { size: (pixels.width, pixels.height), pixels: Some(pixels), ..Media::default() }));
    SymbolImage { id: id + 1, w, h }
}

#[ffi_export]
pub fn loom_image_symbol_close(id: u32) {
    let _ = STORE.try_with(|s| {
        let mut s = s.borrow_mut();
        let index = id.wrapping_sub(1);
        if s.items.get(index as usize).is_some_and(|media| {
            media.handle == 0
                && media.ticket == 0
                && media.derived_ticket == 0
                && media.pixels.is_some()
        }) {
            s.release(index);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::{reset, tests::exclusive};
    use super::*;

    fn symbol(name: &str, points: f32, weight: f32, scale: f32) -> SymbolImage {
        loom_image_symbol(std::ffi::CString::new(name).unwrap().as_c_str().into(), points, weight, scale, false)
    }

    fn covered(id: u32) -> u64 {
        STORE.with_borrow(|s| s.items[id as usize - 1].pixels.as_ref().unwrap().bytes().as_chunks::<4>().0.iter().map(|p| u64::from(p[3])).sum())
    }

    #[test]
    fn a_system_symbol_has_its_size_scale_and_weight() {
        let _guard = exclusive();
        reset();
        let (plain, sharp, heavy) = (symbol("lock.fill", 20., 400., 1.), symbol("lock.fill", 20., 400., 2.), symbol("lock.fill", 20., 900., 2.));
        assert!(plain.id > 0 && plain.w > 5. && plain.h > 10.);
        assert_eq!([plain.w, plain.h], [sharp.w, sharp.h]);
        STORE.with_borrow(|s| {
            let size = |image: SymbolImage| s.items[image.id as usize - 1].size;
            assert_eq!(size(plain), (plain.w.ceil() as u32, plain.h.ceil() as u32));
            assert_eq!(size(sharp), ((sharp.w * 2.).ceil() as u32, (sharp.h * 2.).ceil() as u32));
        });
        assert!(covered(sharp.id) > 3 * covered(plain.id) && covered(heavy.id) != covered(sharp.id));
        reset();
    }

    #[test]
    fn an_unknown_name_or_size_has_no_picture() {
        let _guard = exclusive();
        reset();
        for (name, points, scale) in [("no.such.symbol", 20., 1.), ("lock.fill", 0., 1.), ("lock.fill", 5000., 1.), ("lock.fill", 20., f32::NAN)] {
            assert_eq!(symbol(name, points, 400., scale).id, 0);
        }
        reset();
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_names_are_sorted_and_every_picture_has_ink() {
        use super::{drawn, set};
        assert!(set::NAMES.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for (name, icon, solid) in set::NAMES {
            let icon = &set::ICONS[usize::from(*icon)];
            let paths = if *solid { vec![icon.solid] } else { vec![icon.light, icon.regular, icon.bold] };
            for path in paths {
                let tree = drawn::tree(path, 0.).unwrap_or_else(|| panic!("{name} does not parse"));
                let ink = tree.root().bounding_box().unwrap_or_else(|| panic!("{name} has no ink"));
                assert!(ink.width() > 8. && ink.height() > 8. && ink.width() <= 256. && ink.height() <= 256., "{name}");
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_names_of_the_app_have_pictures() {
        let _guard = exclusive();
        reset();
        for name in [
            "lock.fill", "star.fill", "sparkles", "xmark", "chevron.down", "chevron.right", "chevron.left", "chevron.up", "lock.shield.fill", "magnifyingglass", "plus", "square.and.pencil",
            "eye.slash.fill", "arrow.clockwise", "checkmark.circle.fill", "music.note", "paperplane.fill", "play.fill", "stop.fill", "bell", "exclamationmark.triangle.fill", "folder.fill",
            "hammer.fill", "pencil", "puzzlepiece.extension", "bell.slash.fill", "cube.transparent", "ellipsis", "eye.slash", "pause.fill", "pin.fill", "speaker.slash.fill",
            "speaker.wave.2.fill", "trash", "bolt", "bubble.left", "info.circle", "phone", "qrcode", "doc.fill", "key.fill", "heart.fill", "sidebar.left", "sun.max", "moon",
            "checklist", "books.vertical", "book", "curlybraces", "gamecontroller", "nosign", "terminal", "sparkle", "repeat", "repeat.1", "shuffle", "rotate.3d", "squareshape.split.3x3", "music.quarternote.3", "leaf", "drop", "snowflake",
        ] {
            let image = symbol(name, 15., 600., 2.);
            assert!(image.id > 0 && image.w > 1. && image.h > 1. && image.w < 40. && image.h < 40., "{name}");
            assert!(covered(image.id) > 0, "{name}");
        }
        reset();
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn heavier_weights_cover_more_and_lighter_ones_less() {
        let _guard = exclusive();
        reset();
        let by = |name: &str, weight: f32| covered(symbol(name, 40., weight, 2.).id);
        assert!(by("lock", 300.) < by("lock", 400.) && by("lock", 400.) < by("lock", 700.));
        assert!(by("lock.fill", 400.) < by("lock.fill", 700.) && by("lock.fill", 700.) < by("lock.fill", 900.));
        assert_eq!(by("lock", 400.), by("lock", 500.));
        assert_eq!(by("lock", 100.), by("lock", 300.));
        reset();
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_name_without_a_picture_stays_without() {
        let _guard = exclusive();
        reset();
        for name in ["", "Lock.fill", "lock.fill.fill", "chevron.right.fill", "photo.artframe", "loom.no.such.symbol", "icon.chatActions"] {
            assert_eq!(symbol(name, 20., 400., 1.).id, 0, "{name}");
        }
        reset();
    }

    #[cfg(not(target_os = "macos"))]
    const MAC: &[(&str, f32, f32, f32, f32)] = &[("lock.fill", 15., 400., 14., 17.), ("lock.fill", 24., 700., 25., 28.), ("lock.fill", 12., 300., 11., 14.), ("star.fill", 12., 400., 16., 15.), ("star.fill", 24., 700., 32., 31.), ("chevron.right", 19., 400., 14., 20.), ("chevron.right", 24., 600., 19., 26.), ("xmark", 15., 300., 16., 15.), ("xmark", 12., 700., 13., 12.), ("plus", 24., 400., 26., 23.), ("magnifyingglass", 19., 700., 23., 22.), ("sidebar.left", 24., 400., 34., 25.), ("laptopcomputer", 12., 300., 20., 12.), ("laptopcomputer", 24., 700., 42., 25.), ("minus", 24., 400., 26., 6.), ("minus", 15., 700., 17., 6.), ("eye.slash.fill", 19., 400., 30., 23.), ("paperplane.fill", 15., 600., 19., 19.), ("ellipsis", 24., 300., 25., 9.), ("checkmark.circle.fill", 12., 400., 14., 14.), ("trash", 19., 700., 22., 25.), ("bell", 24., 400., 28., 28.)];

    #[cfg(not(target_os = "macos"))]
    fn extent(id: u32) -> [u32; 4] {
        STORE.with_borrow(|s| {
            let pixels = s.items[id as usize - 1].pixels.as_ref().unwrap();
            let (width, bytes) = (pixels.width, pixels.bytes());
            let mut at = [u32::MAX, u32::MAX, 0, 0];
            for (n, pixel) in bytes.as_chunks::<4>().0.iter().enumerate() {
                if pixel[3] > 0 {
                    let (x, y) = (n as u32 % width, n as u32 / width);
                    at = [at[0].min(x), at[1].min(y), at[2].max(x + 1), at[3].max(y + 1)];
                }
            }
            at
        })
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_box_of_a_symbol_is_the_size_the_mac_measured() {
        let _guard = exclusive();
        reset();
        for (name, points, weight, width, height) in MAC {
            let image = symbol(name, *points, *weight, 1.);
            assert!((image.w - width).abs() <= 1. && (image.h - height).abs() <= 1., "{name} {points} {weight}: {} x {} for {width} x {height}", image.w, image.h);
        }
        reset();
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn every_measured_name_has_its_box_and_only_one_has_no_picture() {
        use super::set;
        let _guard = exclusive();
        reset();
        let mut missing = Vec::new();
        for (name, ratios) in set::BOXES {
            let Ok(_) = set::NAMES.binary_search_by(|(known, ..)| known.cmp(name)) else {
                missing.push(*name);
                continue;
            };
            for (weight, column) in [(300., 0), (400., 2), (600., 4), (700., 6)] {
                let image = symbol(name, 20., weight, 1.);
                let (width, height) = ((20. * f32::from(ratios[column]) / 1000.).round(), (20. * f32::from(ratios[column + 1]) / 1000.).round());
                assert!(image.w == width && image.h == height, "{name} {weight}");
            }
        }
        assert_eq!(missing, ["photo.artframe"]);
        assert!(set::BOXES.windows(2).all(|pair| pair[0].0 < pair[1].0));
        reset();
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_drawing_is_centred_in_its_box_and_touches_it_on_one_side() {
        use super::set;
        let _guard = exclusive();
        reset();
        for (name, _) in set::BOXES {
            for weight in [300., 400., 700.] {
                let image = symbol(name, 60., weight, 1.);
                if image.id == 0 {
                    continue;
                }
                let [left, top, right, bottom] = extent(image.id);
                let (width, height) = (image.w.ceil() as u32, image.h.ceil() as u32);
                assert!(right <= width && bottom <= height, "{name} {weight}");
                let (across, down) = (left.abs_diff(width - right), top.abs_diff(height - bottom));
                assert!(across <= 2 && down <= 2, "{name} {weight}: {left} {top} {right} {bottom} in {width} x {height}");
                assert!(left.min(top) <= 2, "{name} {weight}: {left} {top} {right} {bottom} in {width} x {height}");
            }
        }
        reset();
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_name_that_is_not_measured_keeps_the_size_of_its_drawing() {
        let _guard = exclusive();
        reset();
        let image = symbol("trash.fill", 40., 400., 1.);
        assert!(image.id > 0 && image.w > 10. && image.h > 10.);
        let [left, top, right, bottom] = extent(image.id);
        assert!(left <= 1 && top <= 1 && right + 1 >= image.w.ceil() as u32 && bottom + 1 >= image.h.ceil() as u32);
        reset();
    }

    #[cfg(not(target_os = "macos"))]
    fn opaque(id: u32, across: f32, down: f32) -> bool {
        let [left, top, right, bottom] = extent(id);
        let (x, y) = ((left as f32 + (right - left) as f32 * across) as u32, (top as f32 + (bottom - top) as f32 * down) as u32);
        STORE.with_borrow(|s| {
            let pixels = s.items[id as usize - 1].pixels.as_ref().unwrap();
            pixels.bytes()[((y * pixels.width + x) * 4 + 3) as usize] > 128
        })
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_lock_in_a_shield_is_cut_out_of_the_shield() {
        let _guard = exclusive();
        reset();
        for weight in [300., 400., 700.] {
            let solid = symbol("lock.shield.fill", 100., weight, 1.);
            assert!(opaque(solid.id, 0.15, 0.2) && !opaque(solid.id, 0.34, 0.52) && opaque(solid.id, 0.5, 0.82), "{weight}");
            let outline = symbol("lock.shield", 100., weight, 1.);
            assert!(!opaque(outline.id, 0.5, 0.17) && opaque(outline.id, 0.4, 0.6) && !opaque(outline.id, 0.15, 0.3), "{weight}");
        }
        let covered = |weight: f32| covered(symbol("lock.shield.fill", 100., weight, 1.).id);
        assert!(covered(300.) != covered(400.) && covered(400.) != covered(700.));
        reset();
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_cross_is_cut_out_of_an_octagon_and_a_diamond_holds_its_cross_or_tick() {
        let _guard = exclusive();
        reset();
        for weight in [300., 400., 700.] {
            let octagon = symbol("xmark.octagon.fill", 100., weight, 1.);
            assert!(opaque(octagon.id, 0.5, 0.15) && opaque(octagon.id, 0.15, 0.5) && !opaque(octagon.id, 0.5, 0.5) && !opaque(octagon.id, 0.65, 0.65) && !opaque(octagon.id, 0.35, 0.65), "{weight}");
            let cross = symbol("xmark.diamond", 100., weight, 1.);
            let tick = symbol("checkmark.diamond", 100., weight, 1.);
            assert!(opaque(cross.id, 0.5, 0.02) && opaque(cross.id, 0.5, 0.5) && !opaque(cross.id, 0.5, 0.78) && !opaque(cross.id, 0.05, 0.05), "{weight}");
            assert!(opaque(tick.id, 0.5, 0.02) && opaque(tick.id, 0.56, 0.5) && !opaque(tick.id, 0.5, 0.2) && !opaque(tick.id, 0.5, 0.85), "{weight}");
        }
        reset();
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_dashed_square_and_a_frame_with_a_filled_third_are_drawn() {
        let _guard = exclusive();
        reset();
        for weight in [300., 400., 700.] {
            let dashed = symbol("square.dashed", 100., weight, 1.);
            assert!(dashed.id > 0 && opaque(dashed.id, 0.01, 0.5) && !opaque(dashed.id, 0.5, 0.5), "{weight}");
            let third = symbol("rectangle.bottomthird.inset.filled", 100., weight, 1.);
            assert!(opaque(third.id, 0.5, 0.01) && opaque(third.id, 0.5, 0.78) && !opaque(third.id, 0.5, 0.35), "{weight}");
        }
        reset();
    }
}
