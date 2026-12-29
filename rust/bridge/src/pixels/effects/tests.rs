use super::*;

fn bitmap(width: usize, height: usize, padding: usize) -> Page {
    Page {
        width,
        height,
        bytes_per_row: width * 4 + padding,
        is_opaque: false,
    }
}

#[test]
fn scaled_radii_truncate_and_skip_invalid_or_empty_corners() {
    assert_eq!([3.7, 0., -2., 0.4].map(|r| side(r, 2.)), [Some(7), None, None, None]);
    assert_eq!(side(0.4, 3.), Some(1));
    assert_eq!(side(4096.9, 1.), Some(4096));
    for r in [4097., f64::INFINITY, f64::NAN, 1e9] {
        assert_eq!(side(r, 1.), None);
    }
}

#[test]
fn each_disc_faces_inward_and_leaves_the_middle_and_padding_untouched() {
    let page = bitmap(20, 12, 16);
    let mut pixels = vec![255; page.bytes_per_row * page.height];
    for corner in 0..4 {
        let mask = disc(corner, 5).unwrap();
        let outer = [0, 4, 20, 24][corner];
        assert_eq!(mask[outer], 0);
        assert_eq!(mask[24 - outer], 255);
    }
    apply(&page, &[CORNERS, 1., 5., 5., 5., 5.], &mut pixels).unwrap();
    let alpha = |x: usize, y: usize| pixels[y * page.bytes_per_row + x * 4 + 3];
    for (x, y) in [(0, 0), (19, 0), (0, 11), (19, 11)] {
        assert_eq!(alpha(x, y), 0);
    }
    for (x, y) in [(10, 0), (0, 6), (19, 6), (10, 11), (10, 6)] {
        assert_eq!(alpha(x, y), 255);
    }
    for y in 0..12 {
        for x in 0..20 {
            assert_eq!(alpha(x, y), alpha(19 - x, y));
            assert_eq!(alpha(x, y), alpha(x, 11 - y));
        }
        assert_eq!(
            &pixels[y * page.bytes_per_row + 80..(y + 1) * page.bytes_per_row],
            &[255; 16]
        );
    }
}

#[test]
fn overlapping_discs_are_cropped_from_their_own_corner_in_order() {
    let page = bitmap(4, 3, 0);
    let mut pixels = [255; 48];
    apply(&page, &[CORNERS, 1., 9., 0., 0., 7.], &mut pixels).unwrap();
    assert_eq!(pixels[3], 0);
    assert_eq!(pixels[47], 0);
    let mask: Vec<_> = (0..49).collect();
    pixels.fill(255);
    multiply(&page, &mut pixels, 3, 7, &mask);
    for y in 0..3 {
        for x in 0..4 {
            assert_eq!(pixels[(y * 4 + x) * 4], mask[(y + 4) * 7 + x + 3]);
        }
    }
    let mut pair = [200, 100, 50, 128, 255, 255, 255, 255];
    multiply(&bitmap(2, 1, 0), &mut pair, 0, 1, &[128]);
    assert_eq!(pair, [100, 50, 25, 64, 255, 255, 255, 255]);
}

#[test]
fn masks_are_shared_by_key_and_evicted_as_a_group() {
    let cache = Cache(Mutex::new(BTreeMap::new()));
    let first = cache.get(0, 2).unwrap();
    assert!(Arc::ptr_eq(&first, &cache.get(0, 2).unwrap()));
    assert!(!Arc::ptr_eq(&first, &cache.get(1, 2).unwrap()));
    for n in 3..=65 {
        cache.get(0, n).unwrap();
    }
    assert_eq!(cache.0.lock().unwrap().len(), 1);
    assert!(cache.get(0, 0).is_none());
    assert_eq!(cache.0.lock().unwrap().len(), 1);
}

#[test]
fn malformed_effects_never_touch_the_destination() {
    let mut short = [255; 12];
    assert!(apply(&bitmap(2, 2, 0), &[CORNERS, 1., 1., 1., 1., 1.], &mut short).is_none());
    assert_eq!(short, [255; 12]);
    let mut pixels = [255; 16];
    multiply(&bitmap(2, 2, 0), &mut pixels, 0, 2, &[0; 3]);
    let header = [2., 2., 8., 0., 0., 2., 0., 2., 0., 0.];
    let command = [&header[..], &[CORNERS, 1., 1., 1., 1., 1.]].concat();
    assert!(!crate::pixels::draw(&command, &[], &[1.; 4], &mut pixels));
    assert!(!crate::pixels::draw(&command[..15], &[], &[], &mut pixels));
    assert!(
        apply(
            &bitmap(2, 2, 0),
            &[SHADOW, 1., 1., 0., 1., 0., 1., f64::NAN],
            &mut pixels
        )
        .is_none()
    );
    assert_eq!(pixels, [255; 16]);
}
