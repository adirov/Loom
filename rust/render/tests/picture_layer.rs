use loom_render::{
    Frame,
    geometry::Affine,
    picture::PictureBitmap,
    picture_layer::{CornerClip, PictureLayer},
};

fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn masks_use_alpha_and_absolute_device_coordinates() {
    let f = frame(-1., 3., 2., 1.);
    let a = Affine::IDENTITY;
    let mut layer = PictureLayer::covering(f).unwrap();
    let mut mask = layer.empty();
    let src = PictureBitmap::from_bgra(2, 1, 8, vec![3, 2, 1, 255, 8, 6, 4, 255]).unwrap();
    let alpha = PictureBitmap::from_bgra(2, 1, 8, vec![40, 0, 0, 128, 0, 0, 0, 0]).unwrap();
    layer.draw_image(&src, f, a, true, None, None).unwrap();
    mask.draw_image(&alpha, f, a, true, None, None).unwrap();
    layer.keep_alpha(&mask).unwrap();
    assert_eq!(layer.bgra(), [2, 1, 1, 128, 0, 0, 0, 0]);
    assert!(
        layer
            .keep_alpha(&PictureLayer::covering(frame(0., 0., 2., 1.)).unwrap())
            .is_err()
    );
}

#[test]
fn corner_masks_select_each_corner_at_both_device_scales() {
    let image = PictureBitmap::from_bgra(1, 1, 4, vec![255; 4]).unwrap();
    let f = frame(0., 0., 8., 8.);
    for scale in [1., 2.] {
        let place = Affine {
            a: scale,
            d: scale,
            ..Affine::IDENTITY
        };
        let side = (8. * scale) as usize;
        for corner in 0..4 {
            let clip = CornerClip {
                frame: f,
                radius: 4.,
                corners: std::array::from_fn(|i| i == corner),
                smooth: false,
            };
            let mut layer = PictureLayer::covering(place.bounds(f)).unwrap();
            let mut cut = layer.empty();
            layer
                .draw_image(&image, f, place, false, Some(0xff0000ff), Some(clip))
                .unwrap();
            cut.draw_image(&image, f, place, false, Some(0xff0000ff), None)
                .unwrap();
            cut.keep_corners(clip, place).unwrap();
            assert_eq!(layer.bgra(), cut.bgra());
            for (i, pixel) in [0, side - 1, side * (side - 1), side * side - 1]
                .into_iter()
                .enumerate()
            {
                assert_eq!(
                    &layer.bgra()[4 * pixel..4 * pixel + 4],
                    if i == corner {
                        &[0; 4]
                    } else {
                        &[0, 0, 255, 255]
                    }
                );
            }
        }
    }
}

#[test]
fn canvas_dimensions_are_checked_before_allocation() {
    assert!(PictureLayer::covering(frame(0., 0., 4097., 4096.)).is_err());
    assert!(PictureLayer::covering(frame(0.1, 0., 8192., 1.)).is_err());
    assert!(PictureLayer::covering(frame(1e9, 0., 1., 1.)).is_err());
}

#[test]
fn transformed_masked_layers_match_swift_at_one_and_two_x() {
    let src = PictureBitmap::from_bgra(
        2,
        2,
        12,
        vec![
            5, 10, 20, 64, 3, 45, 7, 128, 245, 245, 245, 245, 200, 8, 16, 255, 23, 7, 0, 30, 245,
            245, 245, 245,
        ],
    )
    .unwrap();
    let mut output = Vec::new();
    for scale in [1., 2.] {
        for nearest in [false, true] {
            let rect = frame(-1.5, -0.25, 9.5, 7.);
            let transform = Affine {
                a: scale,
                b: scale / 8.,
                c: -scale / 4.,
                d: scale,
                tx: 0.5,
                ty: 0.125,
            };
            let clip = CornerClip {
                frame: rect,
                radius: 3.5,
                corners: [true, false, false, true],
                smooth: false,
            };
            let mut canvas =
                PictureLayer::covering(frame(-2. * scale, -scale, 10. * scale, 9. * scale))
                    .unwrap();
            let mut mask = canvas.empty();
            let mut result = canvas.empty();
            canvas
                .draw_image(&src, rect, transform, nearest, None, Some(clip))
                .unwrap();
            mask.draw_image(&src, rect, transform, !nearest, Some(0xff0000ff), None)
                .unwrap();
            mask.keep_corners(clip, transform).unwrap();
            canvas.keep_alpha(&mask).unwrap();
            result.composite(&canvas, 0.75).unwrap();
            output.extend_from_slice(result.bgra());
        }
    }
    let reference = include_bytes!("../proof/picture-layer/swift.bgra");
    assert_eq!(output.len(), reference.len());
    assert_eq!(output.iter().zip(reference).position(|(a, b)| a != b), None);
}

#[test]
fn border_holes_and_crossfades_share_the_absolute_layer_origin() {
    let bounds = frame(3., 2., 3., 1.);
    let round = |frame| CornerClip {
        frame,
        radius: 0.,
        corners: [true; 4],
        smooth: false,
    };
    let mut layer = PictureLayer::covering(bounds).unwrap();
    let mut old = layer.empty();
    layer
        .fill_round(
            round(bounds),
            Some(round(frame(4., 2., 1., 1.))),
            Affine::IDENTITY,
            [0.5, 0., 0., 1.],
        )
        .unwrap();
    assert_eq!(layer.bgra(), [128, 0, 0, 255, 0, 0, 0, 0, 128, 0, 0, 255]);
    old.fill_round(round(bounds), None, Affine::IDENTITY, [0., 0., 1., 1.])
        .unwrap();
    layer.cross(&old, 0.).unwrap();
    assert_eq!(layer.bgra(), old.bgra());
}
