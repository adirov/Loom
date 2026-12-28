use crate::{Frame, geometry::Edges, list::BoxShape};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RoundedRect {
    pub rect: Edges,
    pub radii: [f64; 4],
    pub smooth: bool,
}

pub fn is_fractional(layout: &crate::runtime::PageLayout, element: u32) -> bool {
    layout.is_fractional(element)
}

pub fn fractional_layer(layout: &crate::runtime::PageLayout, element: u32, bounds: Frame, scale: f64) -> bool {
    is_fractional(layout, element) && off_grid(bounds, scale)
}

pub fn off_grid(bounds: Frame, scale: f64) -> bool {
    [bounds.x, bounds.y, bounds.x + bounds.width, bounds.y + bounds.height]
        .into_iter()
        .any(|edge| {
            let at = edge * scale;
            (at - at.round()).abs() >= 0.01
        })
}

#[test]
fn fractional_clip_tracks_the_device_scale() {
    let frame = Frame { x: 0.5, y: 0.5, width: 242., height: 66. };
    assert!(off_grid(frame, 1.));
    assert!(!off_grid(frame, 2.));
    assert!(off_grid(Frame { x: -0.25, ..frame }, 2.));
}

impl Edges {
    pub fn frame(f: Frame) -> Self {
        Self {
            left: f.x,
            top: f.y,
            right: f.x + f.width,
            bottom: f.y + f.height,
        }
    }

    pub fn points(self, scale: f64) -> Frame {
        let x = self.left / scale;
        let y = self.top / scale;
        Frame {
            x,
            y,
            width: self.right / scale - x,
            height: self.bottom / scale - y,
        }
    }

    pub fn positive(self) -> bool {
        self.right > self.left && self.bottom > self.top
    }

    pub fn intersect(self, b: Self) -> Self {
        Self {
            left: self.left.max(b.left),
            right: self.right.min(b.right),
            top: self.top.max(b.top),
            bottom: self.bottom.min(b.bottom),
        }
    }

    pub fn outward(self) -> Self {
        Self {
            left: (self.left + 1. / 256.).floor(),
            top: (self.top + 1. / 256.).floor(),
            right: (self.right - 1. / 256.).ceil(),
            bottom: (self.bottom - 1. / 256.).ceil(),
        }
    }

    pub fn union(self, b: Self) -> Self {
        Self {
            left: self.left.min(b.left),
            right: self.right.max(b.right),
            top: self.top.min(b.top),
            bottom: self.bottom.max(b.bottom),
        }
    }

    fn limit(self) -> f64 {
        (self.right - self.left).min(self.bottom - self.top).max(0.) / 2.
    }

    pub fn rebase(self, to: Self, angle: f64) -> [f64; 2] {
        if self == to {
            return [0., 1.];
        }
        let (y, x) = ((angle - 90.) * std::f64::consts::PI / 180.).sin_cos();
        let span =
            |r: Self| (x.abs() * (r.right - r.left) + y.abs() * (r.bottom - r.top)).max(0.001);
        let dx = (self.left + self.right) * 0.5 - (to.left + to.right) * 0.5;
        let dy = (self.top + self.bottom) * 0.5 - (to.top + to.bottom) * 0.5;
        [
            (dx * x + dy * y - span(self) / 2.) / span(to) + 0.5,
            span(self) / span(to),
        ]
    }
}

impl crate::list::Quad {
    pub fn on_pixels(mut self, scale: f64) -> Self {
        if !self.shape.needs_contour() {
            self.shape = RoundedRect::pixels(self.shape, scale).points(scale);
        }
        if self.border > 0. {
            self.border = ((f64::from(self.border) * scale - 0.5).ceil().max(1.) / scale) as f32;
        }
        self
    }
}

impl RoundedRect {
    pub fn pixels(shape: BoxShape, scale: f64) -> Self {
        let rect = Edges::frame(shape.frame).device(scale, false);
        let limit = rect.limit();
        Self {
            rect,
            radii: shape.radii.map(|v| (f64::from(v) * scale).clamp(0., limit)),
            smooth: shape.smooth,
        }
    }

    pub fn points(self, scale: f64) -> BoxShape {
        BoxShape {
            frame: self.rect.points(scale),
            radii: self.radii.map(|v| (v / scale) as f32),
            smooth: self.smooth,
        }
    }

    pub fn moved_back(self, [x, y]: [f64; 2]) -> Self {
        let Edges { left, top, right, bottom } = self.rect;
        Self { rect: Edges { left: left - x, top: top - y, right: right - x, bottom: bottom - y }, ..self }
    }

    pub fn reaches(self, v: Edges) -> bool {
        let r = self.radii.into_iter().fold(0., f64::max);
        let b = self.rect;
        (v.left < b.left + r || v.right > b.right - r)
            && (v.top < b.top + r || v.bottom > b.bottom - r)
    }

    pub fn quad(self, view: Self) -> (Self, bool) {
        let shared = view.rect.intersect(self.rect);
        if !shared.positive() {
            return (
                Self {
                    rect: Edges::default(),
                    ..view
                },
                true,
            );
        }
        if !self.reaches(shared) {
            return (view, true);
        }
        let (mut meets, mut crosses, mut cuts) = (false, false, false);
        let radii = std::array::from_fn(|i| {
            let right = i == 1 || i == 2;
            let bottom = i >= 2;
            let offset = |r: Edges| {
                let dx = if right {
                    r.right - shared.right
                } else {
                    shared.left - r.left
                };
                let dy = if bottom {
                    r.bottom - shared.bottom
                } else {
                    shared.top - r.top
                };
                dx.max(dy)
            };
            let own = offset(view.rect);
            let outer = offset(self.rect);
            let ends = own < 0.5;
            let rounds = self.radii[i] > 0. && outer < 0.5;
            meets |= rounds;
            crosses |= !rounds && outer < self.radii[i];
            cuts |= !ends && own < view.radii[i];
            (if ends { view.radii[i] } else { 0. }).max(if rounds { self.radii[i] } else { 0. })
        });
        if !meets {
            return (view, !crosses);
        }
        let exact = !crosses && !cuts && radii.iter().all(|r| *r <= shared.limit());
        (
            Self {
                rect: shared,
                radii,
                smooth: view.smooth || self.smooth,
            },
            exact,
        )
    }

    fn edge(self, right: bool, y: f64) -> f64 {
        let arc = |r: f64, d: f64| {
            let inset = r - d.max(0.);
            if inset <= 0. {
                0.
            } else {
                r - (r * r - inset * inset).sqrt()
            }
        };
        let i = usize::from(right);
        let inset =
            arc(self.radii[i], y - self.rect.top).max(arc(self.radii[3 - i], self.rect.bottom - y));
        if right {
            self.rect.right - inset
        } else {
            self.rect.left + inset
        }
    }

    pub fn pieces<E>(
        self,
        view: Self,
        mut visit: impl FnMut(Edges, bool) -> Result<(), E>,
    ) -> Result<(), E> {
        let [tl, tr, br, bl] = self.radii.map(f64::ceil);
        let r = self.rect;
        let v = view.rect;
        let top = r.top + tl.max(tr);
        let bottom = top.max(r.bottom - bl.max(br));
        let mut add = |left, top, right, bottom, own| {
            let shared = Edges {
                left,
                top,
                right,
                bottom,
            }
            .intersect(v);
            if shared.positive() {
                visit(shared, own)
            } else {
                Ok(())
            }
        };
        for (a, b, y0, y1) in [(tl, tr, r.top, top), (bl, br, bottom, r.bottom)] {
            if y0 == bottom && bottom > top {
                add(r.left, top, r.right, bottom, true)?;
            }
            let left = r.left + a;
            let right = left.max(r.right - b);
            for (x0, x1, end_side) in [(r.left, left, false), (right, r.right, true)] {
                if end_side {
                    add(left, y0, right, y1, true)?;
                }
                if x0 >= x1 || x1 <= v.left || x0 >= v.right {
                    continue;
                }
                let first = y0.max(v.top);
                let end = y1.min(v.bottom);
                if first >= end {
                    continue;
                }
                let side = if end_side { -1. } else { 1. };
                let step = ((end - first) / 16_384.).ceil().max(1.);
                let last_row = ((end - first) / step).ceil().max(1.) - 1.;
                let last_y = first + last_row * step;
                let worst = (side * self.edge(end_side, first + 0.5))
                    .max(side * self.edge(end_side, last_y + 0.5));
                let near_v = side * if end_side { v.right } else { v.left };
                if near_v >= worst {
                    add(x0, first, x1, end, true)?;
                    continue;
                }
                let start = (x0 * side).min(x1 * side);
                let limit = (x0 * side).max(x1 * side);
                let i = usize::from(!end_side);
                let bend = view.radii[i].max(view.radii[3 - i]);
                let bends =
                    bend > 0. && side * (if end_side { v.left } else { v.right }) - bend < limit;
                let mut close = |from, to, high: f64| {
                    let x = side * high.round().clamp(start, limit);
                    add(x0, from, x, to, end_side)?;
                    add(x, from, x1, to, !end_side)
                };
                let (mut from, mut low, mut high) = (first, limit, limit);
                for row in 0..16_384 {
                    let y = first + f64::from(row) * step;
                    if y >= end {
                        break;
                    }
                    let near = side * self.edge(end_side, y + 0.5);
                    let own = side * view.edge(end_side, y + 0.5) >= near;
                    if !bends && own == (high == start) {
                        continue;
                    }
                    let far = if bends {
                        side * view.edge(!end_side, y + 0.5)
                    } else {
                        limit
                    };
                    let (least, most) = if own {
                        (start, start)
                    } else {
                        (near.min(far), near.max(far))
                    };
                    if least > high || most < low {
                        close(from, y, high)?;
                        (from, low, high) = (y, least, most);
                    }
                    low = low.max(least);
                    high = high.min(most);
                }
                close(from, y1, high)?;
            }
        }
        Ok(())
    }
}

impl BoxShape {
    pub fn clipped(self, clips: &[RoundedRect], scale: f64) -> Self {
        if clips.is_empty() {
            return self;
        }
        let whole = Edges::frame(self.frame).device(scale, false);
        let mut view = RoundedRect {
            rect: whole,
            radii: self.radii.map(|v| f64::from(v) * scale),
            smooth: self.smooth,
        };
        for clip in clips {
            view = clip.quad(view).0;
        }
        let mut shape = view.points(scale);
        if view.rect == whole {
            shape.frame = self.frame;
        }
        shape
    }
}

pub fn scroll_shift(t: crate::geometry::Affine, offset: [f64; 2], backing: f64) -> [f64; 2] {
    let delta = |value: f64, zoom: f64| {
        let pixels = zoom * backing;
        if t.straight() && pixels > 0. && (value * pixels).is_finite() {
            value - (value * pixels).round() / pixels
        } else {
            0.
        }
    };
    [delta(offset[0], t.a), delta(offset[1], t.d)]
}

#[test]
fn scroll_displacement_snaps_after_zoom_without_rounding_the_parent() {
    use crate::geometry::Affine;
    let zoom = Affine { a: 1.125, d: 0.75, tx: 0.25, ..Affine::IDENTITY };
    assert_eq!(scroll_shift(zoom, [4., -2.], 1.), [4. - 5. / 1.125, -2. + 2. / 0.75]);
    assert_eq!(scroll_shift(zoom, [4., -2.], 2.), [0., 0.]);
    assert_eq!(scroll_shift(Affine { b: 1., ..zoom }, [4., -2.], 1.), [0., 0.]);
}

pub fn can_fill_mask(kind: Option<crate::Kind>, radii: [f64; 4], mask: [f64; 4]) -> bool {
    radii == [0.; 4] || (kind == Some(crate::Kind::Circle) && radii == mask)
}

#[test]
fn bare_circle_fills_its_matching_mask_once() {
    use crate::Kind;
    let circle = Some(Kind::Circle);
    assert!(can_fill_mask(circle, [20.; 4], [20.; 4]));
    assert!(!can_fill_mask(circle, [20.; 4], [19.; 4]));
    assert!(!can_fill_mask(circle, [20.; 4], [20., 0., 20., 20.]));
    assert!(!can_fill_mask(Some(Kind::Rect), [20.; 4], [20.; 4]));
    assert!(can_fill_mask(Some(Kind::Rect), [0.; 4], [20.; 4]));
}

pub fn path_fits_fill(bounds: Frame, path: Frame) -> bool {
    path.x >= -0.01
        && path.y >= -0.01
        && path.x + path.width <= bounds.width + 0.01
        && path.y + path.height <= bounds.height + 0.01
}

#[test]
fn paths_are_local_to_the_fill_and_must_fit_without_clipping() {
    let bounds = Frame { x: 52., y: 393., width: 16., height: 16. };
    let path = Frame { x: 0., y: 0., ..bounds };
    assert!(path_fits_fill(bounds, path));
    assert!(path_fits_fill(bounds, Frame { x: -0.001, ..path }));
    assert!(!path_fits_fill(bounds, Frame { y: -0.5, ..path }));
    assert!(!path_fits_fill(bounds, Frame { width: 17., ..path }));
}
