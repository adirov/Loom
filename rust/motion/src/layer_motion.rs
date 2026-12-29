use crate::number::{max, min};
use crate::{Curve, Point, Rect, Size, transforms::Matrix};
use std::collections::{HashMap, HashSet};

pub fn axis_aligned(Matrix(m): Matrix) -> bool {
    [1, 2, 3, 4, 6, 7, 8, 9, 11].into_iter().all(|i| m[i] == 0.) && m[10] == 1. && m[15] == 1.
}
pub fn scale_axis(a: Matrix, b: Matrix) -> Option<(&'static str, f64)> {
    if !axis_aligned(a) || !axis_aligned(b) || a.0[12..15] != b.0[12..15] {
        return None;
    }
    match (a.0[0] != b.0[0], a.0[5] != b.0[5]) {
        (true, false) => Some(("transform.scale.x", a.0[0])),
        (false, true) => Some(("transform.scale.y", a.0[5])),
        _ => None,
    }
}
pub fn zoom_eligible(transform: Matrix, old: Size, new: Size) -> bool {
    axis_aligned(transform) && transform.0[0] > 0. && transform.0[5] > 0. && crate::follow::uniform(old, new, 0.02)
}

#[derive(Debug, PartialEq)]
pub struct PixelStepTrack {
    pub values: Vec<f64>,
    pub times: Vec<f64>,
}
impl PixelStepTrack {
    pub const MAXIMUM_STEPS: usize = 4096;
    pub fn new(from: f64, to: f64, scale: f64, controls: impl FnOnce() -> [f64; 4]) -> Option<Self> {
        if ![from, to, scale].iter().all(|v| v.is_finite()) {
            return None;
        }
        let scale = scale.max(1.);
        let start = (from * scale).round() / scale;
        let end = (to * scale).round() / scale;
        let step = if end > start { 1. } else { -1. } / scale;
        let count = ((end - start) / step).round();
        if !(1.0..=Self::MAXIMUM_STEPS as f64).contains(&count) {
            return None;
        }
        let count = count as usize;
        let controls = controls();
        let mut values = Vec::with_capacity(count + 1);
        let mut times = Vec::with_capacity(count + 2);
        values.push(start);
        times.push(0.);
        for index in 1..=count {
            let mid = start + step * (index as f64 - 0.5);
            times.push(Self::time(min(1., max(0., (mid - from) / (to - from))), controls));
            values.push(start + step * index as f64);
        }
        times.push(1.);
        Some(Self { values, times })
    }
    pub fn time(progress: f64, [x1, y1, x2, y2]: [f64; 4]) -> f64 {
        let cubic = |u: f64, a: f64, b: f64| 3. * a * u * (1. - u) * (1. - u) + 3. * b * u * u * (1. - u) + u * u * u;
        let (mut low, mut high) = (0., 1.);
        for _ in 0..40 {
            let u = (low + high) / 2.;
            if cubic(u, y1, y2) < progress { low = u } else { high = u }
        }
        cubic((low + high) / 2., x1, x2)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MatchedPlace {
    pub frame: Rect,
    pub corner: f64,
    pub retiring: Option<u64>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatchedMove {
    pub position: Point,
    pub size: Size,
    pub corner: Option<f64>,
    pub shadow_radius: Option<f64>,
    pub retire: Option<u64>,
}
impl MatchedPlace {
    pub fn movement(self, host_frame: Rect, anchor: Point, radius: f64, has_shadow_path: bool) -> MatchedMove {
        MatchedMove {
            position: Point {
                x: host_frame.min_x() + host_frame.width() * anchor.x,
                y: host_frame.min_y() + host_frame.height() * anchor.y,
            },
            size: host_frame.size,
            corner: (self.corner != radius).then_some(self.corner),
            shadow_radius: has_shadow_path
                .then_some(min(self.corner, min(host_frame.width() / 2., host_frame.height() / 2.))),
            retire: self.retiring,
        }
    }
}
pub fn matched_curve(style: Option<Curve>, seconds: f64, limit: f64, update: Option<Curve>, duration: f64) -> Curve {
    let choice = match_timing(style.is_some(), seconds, limit, update.is_some(), duration);
    match choice.source {
        1 => style.unwrap(),
        2 => update.unwrap(),
        3 => Curve::named("default", choice.seconds, 0.),
        _ => Curve::named("easeOut", choice.seconds, 0.),
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MatchTiming {
    pub source: u8,
    pub seconds: f64,
}

#[inline]
pub fn match_timing(style: bool, seconds: f64, limit: f64, update: bool, duration: f64) -> MatchTiming {
    if style {
        MatchTiming { source: 1, seconds: 0. }
    } else if seconds > 0. {
        MatchTiming { source: 3, seconds: min(seconds, limit) }
    } else if update {
        MatchTiming { source: 2, seconds: 0. }
    } else {
        MatchTiming { source: 0, seconds: duration }
    }
}

pub type MatchedViews = Matches<MatchedPlace>;

#[derive(Clone, Hash, PartialEq, Eq)]
enum MatchKey {
    Inline([u8; 16]),
    Text(String),
}

impl MatchKey {
    fn new(id: &str) -> Self {
        let text = loom_strings::canonical(id);
        if text.len() > 15 {
            return Self::Text(text.into_owned());
        }
        let mut bytes = [0; 16];
        bytes[..text.len()].copy_from_slice(text.as_bytes());
        bytes[15] = text.len() as u8;
        Self::Inline(bytes)
    }
}

#[derive(Clone, Default)]
pub struct Matches<P> {
    shown: Vec<(Option<MatchKey>, u64, P)>,
    before: Vec<(Option<MatchKey>, u64, P)>,
    left: HashMap<MatchKey, (u64, P)>,
    indexed: bool,
    taken: HashSet<u64>,
}

impl<P: Copy> Matches<P> {
    pub fn is_empty(&self) -> bool {
        self.before.is_empty()
    }
    pub fn begin(&mut self, leaving: bool) {
        if !leaving {
            self.taken.clear()
        }
        std::mem::swap(&mut self.shown, &mut self.before);
        self.shown.clear();
        self.left.clear();
        self.indexed = false;
    }
    pub fn note(&mut self, id: &str, link: u64, place: P) {
        self.shown.push((Some(MatchKey::new(id)), link, place))
    }
    pub fn add_left(&mut self, id: &str, link: u64, place: P) {
        if !id.is_empty() {
            self.before.push((Some(MatchKey::new(id)), link, place))
        }
    }
    pub fn take(&mut self, id: &str, attached: impl Fn(u64) -> bool) -> Option<P> {
        self.take_with(id, |link, _| attached(link)).map(|(place, _)| place)
    }
    pub fn take_with(&mut self, id: &str, attached: impl Fn(u64, P) -> bool) -> Option<(P, bool)> {
        if id.is_empty() || self.before.is_empty() {
            return None;
        }
        if !self.indexed {
            for (key, link, place) in &mut self.before {
                if !attached(*link, *place) && let Some(key) = key.take() {
                    self.left.insert(key, (*link, *place));
                }
            }
            self.indexed = true;
        }
        let (link, place) = self.left.remove(&MatchKey::new(id))?;
        Some((place, self.taken.insert(link)))
    }
    pub fn is_taken(&self, link: u64) -> bool {
        self.taken.contains(&link)
    }
    pub fn clear(&mut self) {
        self.before.clear();
        self.shown.clear();
        self.taken.clear();
        self.left.clear();
        self.indexed = false;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelAxis {
    PositionX,
    PositionY,
    TranslationX,
    TranslationY,
}

#[derive(Clone, Copy, PartialEq)]
struct PixelKey {
    axis: PixelAxis,
    from: f64,
    to: f64,
    scale: f64,
    curve: Curve,
}

#[derive(Default)]
pub struct PixelSteps {
    tracks: Vec<(PixelKey, std::sync::Arc<PixelStepTrack>)>,
}

pub enum PixelAction {
    Discrete(PixelAxis, std::sync::Arc<PixelStepTrack>),
    Transform(Matrix),
}

impl PixelSteps {
    pub const CACHE_LIMIT: usize = 64;

    pub fn track(
        &mut self,
        axis: PixelAxis,
        from: f64,
        to: f64,
        scale: f64,
        curve: Curve,
    ) -> Option<std::sync::Arc<PixelStepTrack>> {
        let key = PixelKey { axis, from, to, scale, curve };
        if let Some((_, track)) = self.tracks.iter().find(|(k, _)| *k == key) {
            return Some(track.clone());
        }
        let made = std::sync::Arc::new(PixelStepTrack::new(from, to, scale, || match curve.kind {
            crate::CurveKind::Bezier(points) => points,
            crate::CurveKind::Preset(p) => p.control_points().map(|n| f64::from(n as f32)),
            crate::CurveKind::Spring { .. } => [0., 0., 1., 1.],
        })?);
        if self.tracks.len() >= Self::CACHE_LIMIT {
            self.tracks.clear();
        }
        self.tracks.push((key, made.clone()));
        Some(made)
    }

    pub fn position(&mut self, from: Point, to: Point, scale: f64, curve: Curve, mut put: impl FnMut(PixelAction)) {
        if matches!(curve.kind, crate::CurveKind::Spring { .. }) {
            return;
        }
        for (axis, a, b) in [(PixelAxis::PositionX, from.x, to.x), (PixelAxis::PositionY, from.y, to.y)] {
            if let Some(t) = self.track(axis, a, b, scale, curve) {
                put(PixelAction::Discrete(axis, t))
            }
        }
    }

    pub fn transform(&mut self, from: Matrix, to: Matrix, scale: f64, curve: Curve, mut put: impl FnMut(PixelAction)) {
        if matches!(curve.kind, crate::CurveKind::Spring { .. }) {
            return;
        }
        let mut aligned = from;
        aligned.0[12..14].copy_from_slice(&to.0[12..14]);
        if aligned != to {
            put(PixelAction::Transform(from));
            return;
        }
        for (i, axis) in [(12, PixelAxis::TranslationX), (13, PixelAxis::TranslationY)] {
            if let Some(t) = self.track(axis, from.0[i], to.0[i], scale, curve) {
                put(PixelAction::Discrete(axis, t))
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct LayerGeometry {
    pub bounds: Rect,
    pub transform: bool,
    pub children_transformed: bool,
    pub placement: Placement,
}

#[derive(Clone, Copy)]
pub enum Placement {
    Model { position: Point, anchor: Point },
    Native(Rect),
}

pub fn plain_origin(chain: &[LayerGeometry], ancestor_origin: Option<Point>) -> Option<Point> {
    if ancestor_origin? != Point::default() {
        return None;
    }
    let mut origin = Point::default();
    for layer in chain {
        if layer.bounds.origin != Point::default() || layer.transform || layer.children_transformed {
            return None;
        }
        match layer.placement {
            Placement::Native(frame) => {
                origin.x += frame.min_x();
                origin.y += frame.min_y();
            }
            Placement::Model { position, anchor } => {
                origin.x += position.x - layer.bounds.width() * anchor.x;
                origin.y += position.y - layer.bounds.height() * anchor.y;
            }
        }
    }
    Some(origin)
}

pub fn mirror_sign(track: &str, layer_scale: f64, scale: f64, x: f64, y: f64) -> f64 {
    let side = match track {
        "scale" | "rotation" => 1.,
        "scaleX" => scale * x,
        "scaleY" => scale * y,
        _ => return 1.,
    };
    if (layer_scale < 0.) == (side < 0.) { 1. } else { -1. }
}

pub struct ZoomCandidate {
    pub animated: bool,
    pub created: bool,
    pub grouped: bool,
    pub lazy_grid_cell: bool,
    pub has_children: bool,
    pub has_sublayers: bool,
    pub pressed: bool,
    pub has_keyframes: bool,
    pub rotation_3d: bool,
    pub custom_transform: bool,
    pub rotation: f64,
    pub scale: [f64; 3],
    pub offset: Point,
}

impl ZoomCandidate {
    pub fn eligible(&self) -> bool {
        self.animated
            && !self.created
            && !self.grouped
            && self.lazy_grid_cell
            && (self.has_children || self.has_sublayers)
            && !self.pressed
            && !self.has_keyframes
            && !self.rotation_3d
            && !self.custom_transform
            && self.rotation == 0.
            && self.scale == [1.; 3]
            && self.offset == Point::default()
    }
}

pub fn tint_curve(
    animating: bool,
    shader: bool,
    geometry_only: bool,
    tint: Option<Curve>,
    base: Option<Curve>,
) -> Option<Curve> {
    if !animating || shader { None } else { tint.or(base.filter(|_| !geometry_only)) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerAction {
    None,
    Interpolate,
    Transform,
    SharedPosition,
    SharedBounds,
    MaskedBounds,
}

pub fn curved_action(key: &str, transform_value: bool, recording: bool, image_mask: bool) -> LayerAction {
    match key {
        "transform" if transform_value => LayerAction::Transform,
        "bounds" if image_mask => LayerAction::MaskedBounds,
        "position" if !recording && !image_mask => LayerAction::SharedPosition,
        "bounds" if !recording => LayerAction::SharedBounds,
        "position" | "bounds" | "opacity" | "transform" | "backgroundColor" | "cornerRadius" | "borderWidth"
        | "borderColor" | "shadowOpacity" | "shadowRadius" | "shadowOffset" => LayerAction::Interpolate,
        _ => LayerAction::None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RevealMove {
    pub start: f64,
    pub content_x: f64,
    pub target: f64,
    pub follow_shift: f64,
}

impl RevealMove {
    pub fn new(
        from: f64,
        to: f64,
        content_x: f64,
        scale: f64,
        interrupted_presentation: Option<f64>,
        shift: f64,
    ) -> Self {
        let scale = max(1., scale);
        let start =
            interrupted_presentation.map_or_else(|| (-from * scale).round() / scale, |position| position - shift);
        Self { start, content_x, target: to, follow_shift: -start - to }
    }
}
