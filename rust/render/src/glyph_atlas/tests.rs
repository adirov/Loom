use super::*;

fn line(advance: f64, ascent: f64, descent: f64) -> Measurement {
    Measurement { advance, ascent, descent, ink: None }
}

fn lines(count: usize, scale: f64, measurement: Measurement) -> Option<Plan<usize>> {
    Plan::new(scale, false, (0..count).map(|i| (i, measurement)))
}

fn path(ink: [f64; 4]) -> Measurement {
    Measurement { ink: Some(ink), ..Measurement::default() }
}

#[test]
fn fractional_ink_and_null_ink_share_the_rounded_cell() {
    let g = Measurement { ink: Some([-1.25, -2.25, 5.5, 8.5]), ..line(3., 5., 2.) };
    let input = [(("g", "line-g"), g), ((" ", "line-space"), line(7.25, 5.25, 1.))];
    let plan = Plan::new(2., false, input.into_iter()).unwrap();
    assert_eq!(plan.entries.iter().map(|e| e.value).collect::<Vec<_>>(), [("g", "line-g"), (" ", "line-space")]);
    assert!(plan.entries.iter().all(|e| e.outline.is_none()));
    assert_eq!(plan.origin, [5, 15]);
    assert_eq!(plan.cell, [22, 22]);
    assert_eq!([plan.width(), plan.height()], [44, 22]);

    let (by_glyph, ordered) = plan.cells(|_, (name, _)| Arc::from(*name));
    let first = AtlasCell { uv: [0., 0., 0.5, 1.], size: [11., 11.], offset: [3., -2.] };
    let second = AtlasCell { uv: [0.5, 0., 0.5, 1.], ..first.clone() };
    assert_eq!(ordered, [first.clone(), second.clone()]);
    assert_eq!(by_glyph, HashMap::from([(Arc::from("g"), first), (Arc::from(" "), second)]));
}

#[test]
fn outlines_skip_missing_glyphs_and_keep_their_own_bounds() {
    let input = [
        (("a", "path-a"), path([-1.25, -3.25, 2.25, 3.75])),
        ((" ", ""), Measurement::default()),
        (("b", "path-b"), path([0., 0., 1., 1.])),
    ];
    let plan = Plan::new(2., true, input.into_iter()).unwrap();
    assert_eq!(plan.scale, 2.);
    assert_eq!(plan.entries.iter().map(|e| e.value).collect::<Vec<_>>(), [("a", "path-a"), ("b", "path-b")]);
    assert_eq!(plan.entries[0].outline, Some([-2.5, -4.5, 5., 6.5]));
    assert_eq!(plan.entries[1].outline, Some([-1., -1., 3.5, 3.5]));
    assert_eq!(plan.origin, [1, 1]);
    assert_eq!(plan.cell, [12, 15]);
    assert_eq!([plan.width(), plan.height()], [24, 15]);

    let (by_glyph, ordered) = plan.cells(|_, (name, _)| Arc::from(*name));
    let first = AtlasCell {
        uv: [1. / 24., 1. / 15., 10. / 24., 13. / 15.],
        size: [5., 6.5],
        offset: [0., -1.25],
    };
    let second = AtlasCell {
        uv: [13. / 24., 1. / 15., 7. / 24., 7. / 15.],
        size: [3.5, 3.5],
        offset: [0.75, 0.75],
    };
    assert_eq!(ordered, [first.clone(), second.clone()]);
    assert_eq!(by_glyph, HashMap::from([(Arc::from("a"), first), (Arc::from("b"), second)]));
}

#[test]
fn grid_wraps_after_sixteen_columns() {
    let plan = lines(17, 0.5, line(2., 1., 1.)).unwrap();
    assert_eq!(plan.scale, 1.);
    assert_eq!([plan.columns, plan.rows], [16, 2]);
    assert_eq!([plan.width(), plan.height()], [64, 8]);
    let (by_glyph, ordered) = plan.cells(|_, n| n.to_string().into());
    assert_eq!(ordered.len(), 17);
    assert_eq!(by_glyph["15"].uv, [15. / 16., 0., 1. / 16., 0.5]);
    assert_eq!(by_glyph["16"].uv, [0., 0.5, 1. / 16., 0.5]);
    assert_eq!(ordered.last(), by_glyph.get("16"));
}

#[test]
fn grid_reduces_columns_to_fit_texture_width() {
    let plan = lines(3, 1., line(1022., 1., 1.)).unwrap();
    assert_eq!([plan.columns, plan.rows], [2, 2]);
    assert_eq!([plan.width(), plan.height()], [2048, 8]);
}

#[test]
fn texture_dimension_and_pixel_count_limits() {
    let plan = lines(1, 1., line(2046., 510., 0.)).unwrap();
    assert_eq!([plan.width(), plan.height()], [2048, 512]);
    assert!(lines(1, 1., line(2047., 0., 0.)).is_none());
    assert!(lines(1, 1., line(0., 2047., 0.)).is_none());
    assert!(lines(1, 1., line(2046., 511., 0.)).is_none());

    let clamped = lines(1, 5., Measurement::default()).unwrap();
    assert_eq!(clamped.scale, 4.);
    assert_eq!([clamped.width(), clamped.height()], [8, 8]);
}

#[test]
fn rejects_empty_plans_and_invalid_measurements() {
    let empty = Measurement::default();
    assert!(lines(0, 1., empty).is_none());
    assert!(Plan::<()>::new(1., true, std::iter::empty()).is_none());
    assert!(Plan::new(1., true, [((), empty)].into_iter()).is_none());
    assert!(lines(1, f64::NAN, empty).is_none());
    assert!(Plan::new(f64::INFINITY, true, [((), empty)].into_iter()).is_none());
    assert!(lines(1, 1., line(f64::NAN, 0., 0.)).is_none());
    assert!(lines(1, 1., line(0., f64::INFINITY, 0.)).is_none());
    assert!(lines(1, 1., line(f64::MAX, 0., 0.)).is_none());
    assert!(lines(1, 1., path([0., 0., f64::INFINITY, 1.])).is_none());
    assert!(outline([f64::INFINITY, f64::INFINITY, 0., 0.], 1.).is_none());
    assert!(outline([-f64::MAX / 2., -f64::MAX / 2., f64::MAX, f64::MAX], 1.).is_none());
    assert!(outline([1e40, 0., 10., 10.], 1.).is_none());
}
