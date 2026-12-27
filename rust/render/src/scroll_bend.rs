use crate::{
    Frame,
    clip::RoundedRect,
    geometry::{Affine, Edges},
    list::BoxShape,
};
use loom_motion::scroll_bend::{BAND, FADE, profile};

pub struct ScrollBend {
    pub head: Frame,
    pub edge: Frame,
    pub source: Frame,
    pub fade: f32,
    pub geometry: Vec<f32>,
}

impl ScrollBend {
    pub fn new(t: Affine, shape: BoxShape, clips: &[RoundedRect], scale: f64) -> Option<Self> {
        let Frame { x, y, width, height } = shape.frame;
        if !(t.is_finite() && t.straight() && t.b == 0. && t.c == 0. && width >= BAND && height >= BAND) {
            return None;
        }
        let profile = profile();
        let part = |top: f64, height: f64| t.bounds(Frame { x, y: y + top, width, height });
        let place = BoxShape {
            frame: t.bounds(shape.frame),
            radii: shape.radii.map(|r| (f64::from(r) * t.magnitude()) as f32),
            ..shape
        };
        let own = RoundedRect::pixels(place, scale);
        let mut shown = RoundedRect { radii: [0.; 4], ..own };
        for clip in clips.iter().chain([&own]) {
            let (cut, exact) = clip.quad(shown);
            if !exact || cut.rect != own.rect {
                return None;
            }
            shown = cut;
        }
        let strips = profile.points.iter().flat_map(|&(y, zoom)| [(y * t.d) as f32, zoom as f32]);
        Some(Self {
            head: part(0., height - BAND),
            edge: part(height - BAND, BAND),
            source: part(height - BAND, profile.length),
            fade: (FADE * t.d) as f32,
            geometry: shown.radii.into_iter().map(|r| (r / scale) as f32).chain(strips).collect(),
        })
    }

    pub fn meets(&self, area: Frame) -> bool {
        Edges::frame(self.edge).intersect(Edges::frame(area)).positive()
    }
}
