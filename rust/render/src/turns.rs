use crate::{
    Frame,
    drawing::{Effect, Scene, Step},
    geometry::{Affine, Edges},
    runtime::PageLayout,
};

const NEAR: f64 = 1e-6;
const MOST_PIXELS: f64 = 8e6;
const LONGEST_SIDE: f64 = 4000.;
const FARTHEST: f64 = 1e5;
const STEADY: f64 = 4096.;

pub fn even(t: Affine) -> bool {
    t.b.abs() < 1e-9 && t.c.abs() < 1e-9 && t.a > 0. && (t.a - t.d).abs() <= t.a * 1e-4
}

pub fn uniform(t: Affine) -> bool {
    let (x, y) = (t.a.hypot(t.b), t.c.hypot(t.d));
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-4 * x.max(y);
    x > 0. && near(x, y) && (t.a * t.c + t.b * t.d).abs() <= 1e-4 * x * y
}

fn detail(t: Affine) -> f64 {
    t.magnitude()
        .max(t.a.hypot(t.b).max(t.c.hypot(t.d)).min(1.))
}

pub fn turned_scale(t: Affine) -> f64 {
    if uniform(t) {
        ((t.magnitude() * STEADY).round() / STEADY).max(1. / STEADY)
    } else {
        ((detail(t) * 16.).round() / 16.).max(1. / 16.)
    }
}

fn scaled(size: f64) -> Affine {
    Affine { a: size, d: size, ..Affine::IDENTITY }
}

fn moved(x: f64, y: f64) -> Affine {
    Affine { tx: x, ty: y, ..Affine::IDENTITY }
}

#[derive(Clone, Copy)]
pub struct Place {
    pub frame: Frame,
    pub parent: [f64; 2],
}

impl Place {
    pub fn of(layout: &PageLayout, element: u32, [x, y]: [f64; 2]) -> Option<Self> {
        let own = layout.layout.tree.nodes.get(element as usize)?.frame;
        Some(Self { frame: Frame { x, y, width: own.width, height: own.height }, parent: [x - own.x, y - own.y] })
    }
}

#[derive(Clone, Copy)]
pub struct Tilt {
    pub place: Place,
    pub flat: Affine,
    bend: Projection,
}

impl Tilt {
    pub fn new(matrix: [f64; 16], anchor: [f64; 2], place: Place, pose: Affine, under: Affine) -> Self {
        let ([ax, ay], [px, py]) = (anchor, place.parent);
        Self::bent(matrix, anchor, place, moved(ax, ay).then(pose).then(moved(-px, -py)), moved(px, py).then(under))
    }

    pub fn leaned(self, matrix: [f64; 16], anchor: [f64; 2]) -> Self {
        let Place { frame, .. } = self.place;
        let leaned = Self::bent(matrix, anchor, self.place, moved(anchor[0] - frame.x, anchor[1] - frame.y), self.flat);
        Self { bend: leaned.bend.then(self.bend), ..leaned }
    }

    fn bent(matrix: [f64; 16], [ax, ay]: [f64; 2], place: Place, rest: Affine, under: Affine) -> Self {
        let Place { frame, .. } = place;
        let (own, [x, y]) = (Projection::of(matrix), [ax - frame.x, ay - frame.y]);
        let before = moved(-x, -y);
        let flat = before.then(own.flattened(frame.width / 2. - x, frame.height / 2. - y)).then(rest).then(under);
        let whole = Projection::flat(before).then(own).then(Projection::flat(rest));
        let bend = flat.inverse().map_or(Projection::flat(Affine::IDENTITY), |back| {
            Projection::flat(back).then(whole).then(Projection::flat(under))
        });
        Self { place, flat, bend }
    }

    pub fn whole(self) -> Projection {
        Projection::flat(self.flat).then(self.bend)
    }

    pub fn raster(self, visible: Edges, device: f64) -> (f64, Edges) {
        let Frame { width, height, .. } = self.place.frame;
        let whole = Edges { left: 0., top: 0., right: width, bottom: height };
        let far = FARTHEST + width.max(height);
        let deep = self.whole();
        let shown = deep.seen(Edges { left: -far, top: -far, right: far, bottom: far }, visible).unwrap_or(whole);
        let near = shown.intersect(whole);
        let part = if !whole.positive() { whole } else if near.positive() { near } else { shown };
        let most = (MOST_PIXELS / (width * height)).sqrt().min(LONGEST_SIDE / width.max(height)) / device;
        (most.min(((deep.stretch(part) * 4.).ceil() / 4.).max(0.25)), shown)
    }
}

struct Turn {
    element: u32,
    origin: [f64; 2],
    pose: Affine,
    under: Affine,
    tilt: Option<Tilt>,
}

impl Turn {
    fn inside(self, visible: Edges, device: f64) -> (Affine, Edges) {
        let (canvas, [x, y]) = (self.pose.then(self.under), self.origin);
        let (size, shown) = match (self.tilt, moved(x, y).then(canvas).inverse()) {
            (Some(tilt), _) => tilt.raster(visible, device),
            (None, Some(back)) if !even(canvas) => (turned_scale(canvas), Edges::frame(back.bounds(visible.points(1.)))),
            _ => return (canvas, visible),
        };
        if size > 0. && size.is_finite() {
            (moved(-x, -y).then(scaled(size)), Edges::frame(scaled(size).bounds(shown.points(1.))))
        } else {
            (canvas, visible)
        }
    }
}

#[derive(Default)]
pub struct OpenTurns(Vec<(u32, usize)>);

impl OpenTurns {
    pub fn enter(&mut self, scene: &Scene, index: usize) {
        while self.0.last().is_some_and(|&(end, _)| end as usize <= index) {
            self.0.pop();
        }
        if let Some(Step::Group { effect, end }) = scene.commands.get(index).map(|command| command.step)
            && matches!(effect, Effect::Transform(_) | Effect::Replica { .. } | Effect::Project { .. } | Effect::Clip(_))
        {
            self.0.push((end, index));
        }
    }

    pub fn scale(&self, scene: &Scene, layout: &PageLayout, window: Edges, device: f64) -> f64 {
        let (mut canvas, mut visible) = (Affine::IDENTITY, window);
        let mut open: Option<Turn> = None;
        for &(_, at) in &self.0 {
            let command = &scene.commands[at];
            let Step::Group { effect, .. } = command.step else { continue };
            let joins = matches!(effect, Effect::Project { .. })
                && open.as_ref().is_some_and(|turn| turn.element == command.element);
            if !joins && let Some(turn) = open.take() {
                (canvas, visible) = turn.inside(visible, device);
            }
            let placed = |t: crate::drawing::Affine| Affine { a: t.a, b: t.b, c: t.c, d: t.d, tx: t.tx, ty: t.ty };
            let turn = |pose| Turn { element: command.element, origin: scene.turn_origin(at), pose, under: canvas, tilt: None };
            match effect {
                Effect::Transform(transform) => open = Some(turn(placed(transform))),
                Effect::Replica { transform, .. } => canvas = placed(transform).then(canvas),
                Effect::Clip(shell) => visible = visible.intersect(Edges::frame(canvas.bounds(shell.frame))),
                Effect::Project { matrix, anchor } => {
                    let Some(matrix) = scene.matrices.get(matrix as usize) else { continue };
                    let turn = open.get_or_insert_with(|| turn(Affine::IDENTITY));
                    match (Projection::around(matrix.0, anchor).affine(), turn.tilt) {
                        (Some(flat), None) => turn.pose = flat.then(turn.pose),
                        (_, tilt) => {
                            let Some(place) = Place::of(layout, turn.element, turn.origin) else { continue };
                            turn.tilt = Some(match tilt {
                                Some(tilt) => tilt.leaned(matrix.0, anchor),
                                None => Tilt::new(matrix.0, anchor, place, turn.pose, turn.under),
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        device * open.map_or(canvas, |turn| turn.inside(visible, device).0).magnitude()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection(pub [f64; 9]);

impl Projection {
    pub fn flat(t: Affine) -> Self {
        Self([t.a, t.b, 0., t.c, t.d, 0., t.tx, t.ty, 1.])
    }

    fn of(m: [f64; 16]) -> Self {
        Self([m[0], m[1], m[3], m[4], m[5], m[7], m[12], m[13], m[15]])
    }

    pub fn around(m: [f64; 16], [x, y]: [f64; 2]) -> Self {
        Self::flat(moved(-x, -y)).then(Self::of(m)).then(Self::flat(moved(x, y)))
    }

    pub fn then(self, next: Self) -> Self {
        let (a, b) = (self.0, next.0);
        Self(std::array::from_fn(|i| {
            let (row, column) = (i / 3 * 3, i % 3);
            a[row] * b[column] + a[row + 1] * b[column + 3] + a[row + 2] * b[column + 6]
        }))
    }

    pub fn affine(self) -> Option<Affine> {
        let [a, b, p, c, d, q, tx, ty, r] = self.0;
        (p == 0. && q == 0. && r > 0.).then(|| Affine { a: a / r, b: b / r, c: c / r, d: d / r, tx: tx / r, ty: ty / r })
    }

    fn flattened(self, x: f64, y: f64) -> Affine {
        let [a, b, p, c, d, q, tx, ty, r] = self.0;
        let w = (x * p + y * q + r).max(NEAR);
        let (u, v) = ((x * a + y * c + tx) / w, (x * b + y * d + ty) / w);
        let (a, b, c, d) = ((a - u * p) / w, (b - v * p) / w, (c - u * q) / w, (d - v * q) / w);
        Affine { a, b, c, d, tx: u - a * x - c * y, ty: v - b * x - d * y }
    }

    pub fn is_finite(self) -> bool {
        self.0.iter().all(|&v| (v as f32).is_finite())
    }

    pub fn scaled_device(self, scale: f64) -> Self {
        let [a, b, p, c, d, q, tx, ty, r] = self.0;
        Self([a, b, p / scale, c, d, q / scale, tx * scale, ty * scale, r])
    }

    pub fn back(self) -> Option<[[f64; 3]; 3]> {
        let [a, b, p, c, d, q, tx, ty, r] = self.0;
        let rows = [
            [d * r - q * ty, p * ty - b * r, b * q - p * d],
            [q * tx - c * r, a * r - p * tx, p * c - a * q],
            [c * ty - d * tx, b * tx - a * ty, a * d - b * c],
        ];
        let det = a * rows[0][0] + b * rows[1][0] + p * rows[2][0];
        if !det.is_finite() || det == 0. {
            return None;
        }
        let inv = rows.map(|row| row.map(|v| v / det));
        inv.as_flattened().iter().all(|v| v.is_finite()).then_some(inv)
    }

    fn stretch(self, part: Edges) -> f64 {
        let [a, b, p, c, d, q, tx, ty, r] = self.0;
        corners(part).into_iter().fold(0., |most: f64, [x, y]| {
            let w = (x * p + y * q + r).max(NEAR);
            let (u, v) = ((x * a + y * c + tx) / w, (x * b + y * d + ty) / w);
            most.max((a - u * p).hypot(b - v * p) / w).max((c - u * q).hypot(d - v * q) / w)
        })
    }

    fn seen(self, part: Edges, window: Edges) -> Option<Edges> {
        let [a, b, p, c, d, q, tx, ty, r] = self.0;
        let sides = [
            [p, q, r - NEAR],
            [a - window.left * p, c - window.left * q, tx - window.left * r],
            [window.right * p - a, window.right * q - c, window.right * r - tx],
            [b - window.top * p, d - window.top * q, ty - window.top * r],
            [window.bottom * p - b, window.bottom * q - d, window.bottom * r - ty],
        ];
        let mut shape = corners(part).to_vec();
        for [x, y, one] in sides.into_iter().filter(|side| side.iter().all(|v| v.is_finite())) {
            let side = |[u, v]: [f64; 2]| u * x + v * y + one;
            let mut kept = Vec::with_capacity(shape.len() + 1);
            for (i, &from) in shape.iter().enumerate() {
                let to = shape[(i + 1) % shape.len()];
                let (start, end) = (side(from), side(to));
                if start >= 0. {
                    kept.push(from);
                }
                if (start >= 0.) != (end >= 0.) {
                    let t = start / (start - end);
                    kept.push([from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t]);
                }
            }
            shape = kept;
        }
        let first = shape.first().filter(|_| shape.len() > 2)?;
        let start = Edges { left: first[0], top: first[1], right: first[0], bottom: first[1] };
        let reach = |all: Edges, &[x, y]: &[f64; 2]| Edges {
            left: all.left.min(x),
            top: all.top.min(y),
            right: all.right.max(x),
            bottom: all.bottom.max(y),
        };
        Some(shape.iter().fold(start, reach).intersect(part)).filter(|seen| seen.positive())
    }
}

fn corners(part: Edges) -> [[f64; 2]; 4] {
    [[part.left, part.top], [part.right, part.top], [part.right, part.bottom], [part.left, part.bottom]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_turned_in_depth_grows_at_its_near_side_and_a_flat_one_stays_affine() {
        let card = Frame { x: 10., y: 0., width: 100., height: 50. };
        let flat = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 3., 4., 0., 1.];
        let moved = Projection::around(flat, [60., 25.]).affine().unwrap();
        assert_eq!((moved.a, moved.tx, moved.ty), (1., 3., 4.));
        let (sine, cosine) = 1_f64.sin_cos();
        let deep = [cosine, 0., -sine, sine / 400., 0., 1., 0., 0., sine, 0., cosine, -cosine / 400., 0., 0., 0., 1.];
        let turned = Projection::around(deep, [60., 25.]);
        assert!(turned.affine().is_none() && turned.is_finite());
        let place = Place { frame: card, parent: [0.; 2] };
        let window = Edges { left: -1e4, top: -1e4, right: 1e4, bottom: 1e4 };
        let tilt = |place| Tilt::new(deep, [60., 25.], place, Affine::IDENTITY, Affine::IDENTITY);
        let flat = super::moved(-10., 0.).then(tilt(place).flat);
        assert!(flat.straight() && (flat.a - cosine).abs() < 1e-12 && (flat.d - 1.).abs() < 1e-12);
        assert!((flat.tx - 60. * (1. - cosine)).abs() < 1e-9 && flat.ty.abs() < 1e-9);
        let [left, right] = [10., 110.].map(|x| x * turned.0[2] + turned.0[8]);
        assert!(((left + right) / 2. - 1.).abs() < 1e-12 && left != right);
        assert_eq!(tilt(place).raster(window, 2.).0 * 4. % 1., 0.);
        assert!(tilt(Place { frame: Frame { width: 1e5, ..card }, ..place }).raster(window, 2.).0 < 0.03);
    }

    fn turned(degrees: f64, frame: Frame, parent: [f64; 2]) -> Tilt {
        let (sine, cosine) = (degrees / 180. * std::f64::consts::PI).sin_cos();
        let deep = [cosine, 0., -sine, -sine * (-1. / 400.), 0., 1., 0., 0., sine, 0., cosine, cosine * (-1. / 400.), 0., 0., 0., 1.];
        let anchor = [frame.x + frame.width / 2., frame.y + frame.height / 2.];
        Tilt::new(deep, anchor, Place { frame, parent }, Affine::IDENTITY, Affine::IDENTITY)
    }

    #[test]
    fn a_card_on_its_back_is_measured_in_the_order_of_swift() {
        let window = Edges { left: 0., top: 0., right: 400., bottom: 520. };
        let size = |(x, y), parent| turned(180., Frame { x, y, width: 80., height: 80. }, parent).raster(window, 1.).0;
        let places = [(140., 270.), (265., 270.), (140., 20.), (15., 270.), (10., 20.), (0., 0.)];
        assert_eq!(places.map(|place| size(place, [0.; 2])), [1.25, 1.25, 1.25, 1., 1., 1.]);
    }

    #[test]
    fn a_card_seen_from_its_edge_stays_flat() {
        let card = Tilt::new(
            [0., 0., -1., 0.01, 0., 1., 0., 0., 1., 0., 0., 0., 0., 0., 0., 1.],
            [40., 40.],
            Place { frame: Frame { x: 0., y: 0., width: 80., height: 80. }, parent: [0.; 2] },
            Affine::IDENTITY,
            Affine::IDENTITY,
        );
        assert!(card.flat.inverse().is_none());
        assert_eq!(card.whole(), Projection::flat(card.flat));
    }

    #[test]
    fn a_tilted_card_is_measured_where_the_window_shows_it() {
        let window = Edges { left: 0., top: 0., right: 400., bottom: 700. };
        let size = |x, degrees| turned(degrees, Frame { x, y: 100., width: 200., height: 120. }, [0.; 2]).raster(window, 1.).0;
        assert_eq!([-100., 100., 300.].map(|x| size(x, 40.)), [1., 1.25, 1.25]);
        assert_eq!([-100., 100., 300.].map(|x| size(x, -40.)), [1.25, 1.25, 1.]);
    }
}
