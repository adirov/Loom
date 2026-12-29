use super::paint::Bounds;

pub fn frame(
    x: f64,
    y: f64,
    lead: f64,
    baseline: f64,
    left: f64,
    right: f64,
    ascent: f64,
    descent: f64,
) -> Bounds {
    Bounds {
        x: x + lead + left,
        y: y + baseline - ascent,
        width: right - left,
        height: ascent + descent,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turn {
    pub x: f64,
    pub y: f64,
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}

pub fn turn(frame: Bounds, dx: f64, dy: f64, cos: f64, sin: f64) -> Turn {
    let r = loom_motion::Rect::new(frame.x, frame.y, frame.width, frame.height);
    let (cx, cy) = (r.mid_x(), r.mid_y());
    Turn {
        x: -cx,
        y: -cy,
        a: cos,
        b: sin,
        c: -sin,
        d: cos,
        tx: cx + dx,
        ty: cy + dy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Affine;

    #[test]
    fn aligns_wrapped_and_rtl_letters_without_snapping_their_ink() {
        for scale in [1., 1.5, 2.] {
            let at = |lead, baseline, left, right| {
                frame(3.25, -5.75, lead, baseline, left, right, 12.5, 3.75)
            };
            for (bounds, x, y, width) in [
                (at(0., 12.5, -0.5, 7.25), 2.75, -5.75, 7.75),
                (at(12., 28.75, 15.75, 24.5), 31., 10.5, 8.75),
                (at(12., 28.75, 6., 15.75), 21.25, 10.5, 9.75),
                (at(12., 28.75, 6., 6.), 21.25, 10.5, 0.),
            ] {
                assert_eq!(
                    [bounds.x, bounds.y, bounds.width, bounds.height].map(|v| v * scale),
                    [x, y, width, 16.25].map(|v| v * scale)
                );
            }
        }
    }

    #[test]
    fn rotates_about_the_letter_center_and_keeps_translation_without_rotation() {
        let bounds = frame(3.25, -5.75, 12., 28.75, 6., 15.75, 12.5, 3.75);
        let (cx, cy) = (26.125, 18.625);
        let (dx, dy) = (-2.25, 5.5);
        let translate = |tx, ty| Affine { tx, ty, ..Affine::IDENTITY };
        for scale in [1., 1.5, 2.] {
            let display = Affine { a: scale, d: scale, ..Affine::IDENTITY };
            for (cos, sin) in [(1., 0.), (0., 1.), (-1., 0.), (0., -1.), (0.6, 0.8)] {
                let t = turn(bounds, dx, dy, cos, sin);
                let away = translate(t.x, t.y);
                let rotation = Affine { a: t.a, b: t.b, c: t.c, d: t.d, ..Affine::IDENTITY };
                let back = translate(t.tx, t.ty);
                let shown = away.then(rotation).then(back).then(display);
                let fallback = away.then(back).then(display);
                for (u, v) in [(0., 0.), (-4.875, -8.125), (4.875, 8.125)] {
                    let (x, y) = shown.apply(cx + u, cy + v);
                    assert!((x - scale * (cx + dx + cos * u - sin * v)).abs() < 1e-12);
                    assert!((y - scale * (cy + dy + sin * u + cos * v)).abs() < 1e-12);
                    assert_eq!(
                        fallback.apply(cx + u, cy + v),
                        (scale * (cx + dx + u), scale * (cy + dy + v))
                    );
                }
            }
        }
    }
}
