use super::{Blended, Motion, Pace, Shown, Track};
use crate::display::{Loop, LoopPart, finite::Tracks};
use crate::layout::tree::Kind;

#[derive(Default)]
pub(in crate::display) struct Playback {
    pub resize: Option<(f64, f64, [f64; 4])>,
    pub slide: Option<Loop>,
    pub turn: Option<Loop>,
    pub fade: Option<Loop>,
    pub fill: Option<Loop>,
    pub shadow: Option<Loop>,
    pub border: Option<Loop>,
}

impl<T: Copy + Blended> Track<T> {
    fn samples<const N: usize>(&self, tracks: &mut Tracks, path: u8, scale: f64, read: impl Fn(T) -> [f64; N]) {
        let Some(&(from, Pace { start, curve })) = self.start.as_deref() else { return };
        if read(from) == read(self.target) { return; }
        tracks.sample(path, start + curve.delay, curve.duration, scale,
            |t| read(from.blended(self.target, curve.progress(curve.delay + t))));
    }
}

impl Track<[f64; 2]> {
    pub(super) fn sampled_trim(&self) -> Option<Loop> {
        let mut tracks = Tracks::default();
        self.samples(&mut tracks, 7, 2048., |v| [v[0].clamp(0., 1.)]);
        self.samples(&mut tracks, 8, 2048., |v| [v[1].clamp(0., 1.)]);
        (!tracks.rows.is_empty()).then(|| tracks.play(LoopPart::Line))
    }
}

impl Motion {
    fn slides_vertically(&self) -> bool {
        let Some((center, shift)) = self.center.start.as_deref() else { return false };
        let [width, height] = self.size.target.0;
        let Some((size, pace)) = self.size.start.as_deref() else { return center[0] == self.center.target[0] };
        size.0[1] == height && pace.start == shift.start && pace.curve == shift.curve
            && (center[0] - size.0[0] * 0.5 - self.center.target[0] + width * 0.5).abs() < 1e-6
    }

    fn bottom_resize(&self, framed: bool) -> Option<(f64, f64, [f64; 4])> {
        let &(size, pace) = self.size.start.as_deref()?;
        let &(center, shift) = self.center.start.as_deref()?;
        let [width, height] = self.size.target.0;
        let [old_width, old_height] = size.0;
        if old_width <= 0. || old_height <= 0. || width <= 0. || height <= 0. || old_height == height
            || !framed && old_width != width
            || (center[0] - old_width * 0.5 - self.center.target[0] + width * 0.5).abs() > 1e-6
            || (center[1] + old_height * 0.5 - self.center.target[1] - height * 0.5).abs() > 1e-6
            || shift.start != pace.start || shift.curve != pace.curve || pace.curve.delay != 0.
        {
            return None;
        }
        let points = match pace.curve.kind {
            loom_motion::CurveKind::Preset(preset) => preset.control_points(),
            loom_motion::CurveKind::Bezier(points) => points,
            _ => return None,
        };
        Some((pace.start, pace.curve.duration, points))
    }

    pub(in crate::display) fn hand_over(&mut self, kind: Kind, bare: bool, container: bool, framed: bool, stroked: bool, model: &Shown, shadow_alpha: f64, plain_border: bool) -> bool {
        let shadow_runs = self.shadow.as_deref().is_some_and(|s| s.runs());
        let dress_blocks = self.dress.as_deref().is_some_and(|d| d.blur.runs() || d.trim.runs() && !stroked);
        if !self.runs() || self.playing().is_some() || self.settling().is_some() || self.depth.is_some()
            || dress_blocks || shadow_runs && (model.shadow.is_none() || kind == Kind::Slider)
            || self.path.as_ref().is_some_and(|path| path.running()) || self.sides.as_ref().is_some_and(|s| s.runs())
            || self.shader.as_ref().is_some_and(|shader| shader.runs())
        {
            return false;
        }
        let vertical = container && !framed && self.size.runs() && self.slides_vertically();
        let resizes = !vertical && self.size.runs();
        let resize = (resizes && container && !self.fill.runs() && !self.radii.runs()).then(|| self.bottom_resize(framed)).flatten();
        let paints = self.fill.runs() || self.radii.runs() || resizes && resize.is_none();
        let uniform = |r: [f64; 4]| r == [r[0]; 4];
        if paints && (!bare || !uniform(model.radii) || self.radii.start.as_deref().is_some_and(|(from, _)| !uniform(from.values))
            || model.frame.width <= 0. || model.frame.height <= 0. || !self.fill.runs() && model.fill.color.is_none())
        {
            return false;
        }
        let mut plan = Playback { resize, ..Playback::default() };
        if let Some(dress) = self.dress.as_deref().filter(|d| d.border.runs() || d.edge.runs()) {
            if !plain_border || !uniform(model.radii) || model.border <= 0. { return false; }
            let mut border = Tracks::default();
            dress.border.samples(&mut border, 25, 1., |v| [v.max(0.)]);
            dress.edge.samples(&mut border, 26, 255., |v| v.color.unwrap_or([0.; 4]));
            if !border.rows.is_empty() { plan.border = Some(border.play(LoopPart::Border)); }
        }
        if let Some(s) = self.shadow.as_deref().filter(|s| s.runs()) {
            let mut shadow = Tracks::default();
            s.opacity.samples(&mut shadow, 16, 255., |v| [shadow_alpha * v.clamp(0., 1.)]);
            s.radius.samples(&mut shadow, 23, 1., |v| [v.max(0.)]);
            s.offset.samples(&mut shadow, 24, 1., |v| v);
            if !shadow.rows.is_empty() { plan.shadow = Some(shadow.play(LoopPart::Shadow)); }
        }
        let mut slide = Tracks::default();
        let mut turn = Tracks::default();
        let mut fade = Tracks::default();
        let mut fill = Tracks::default();
        let extent = model.frame.width.hypot(model.frame.height).max(1.);
        for i in 0..2 {
            let path = 5 + i as u8;
            if resize.is_none() && (!vertical || i == 1) {
                self.center.samples(&mut slide, path, 1., |v| [v[i] - self.center.target[i]]);
            } else if !framed && i == 1 {
                self.size.samples(&mut slide, path, 1., |v| [self.size.target.0[i] - v.0[i]]);
            }
            if let Some(dress) = self.dress.as_deref() {
                dress.turn.samples(&mut turn, path, 1., |v| [v.offset[i]]);
            }
            if resizes && resize.is_none() {
                self.size.samples(&mut fill, path, 1., |v| [(self.size.target.0[i] - v.0[i]) * 0.5]);
            }
        }
        if let Some(dress) = self.dress.as_deref() {
            if dress.turn.start.as_deref().is_some_and(|(v, _)| v.scale[0] == v.scale[1]) && model.turn.scale[0] == model.turn.scale[1] {
                dress.turn.samples(&mut turn, 1, extent, |v| [v.scale[0]]);
            } else {
                dress.turn.samples(&mut turn, 2, extent, |v| [v.scale[0]]);
                dress.turn.samples(&mut turn, 3, extent, |v| [v.scale[1]]);
            }
            dress.turn.samples(&mut turn, 4, extent, |v| [v.angle.to_radians()]);
        }
        self.opacity.samples(&mut fade, 0, 255., |v| [v.clamp(0., 1.)]);
        self.fill.samples(&mut fill, 17, 255., |v| v.color.unwrap_or([0.; 4]));
        if resizes && kind == Kind::Circle {
            self.size.samples(&mut fill, 18, 1., |v| [v.0[0].min(v.0[1]) * 0.5]);
        } else {
            self.radii.samples(&mut fill, 18, 1., |v| [v.values[0].max(0.)]);
        }
        if resizes && resize.is_none() { self.size.samples(&mut fill, 19, 1., |v| v.0); }
        if !slide.rows.is_empty() { plan.slide = Some(slide.play(LoopPart::Turn)); }
        if !turn.rows.is_empty() { plan.turn = Some(turn.play(LoopPart::Turn)); }
        if !fade.rows.is_empty() { plan.fade = Some(fade.play(LoopPart::Fade)); }
        if !fill.rows.is_empty() { plan.fill = Some(fill.play(LoopPart::Fill)); }
        if let Some(trim_loop) = self.dress.as_deref().filter(|d| d.trim.runs()).and_then(|d| d.trim.sampled_trim()) {
            self.keyed_mut().trim_loop = Some(trim_loop);
        }
        if resize.is_none() && self.trim_loop().is_none() && plan.slide.is_none() && plan.turn.is_none() && plan.fade.is_none() && plan.fill.is_none() && plan.shadow.is_none() && plan.border.is_none() { return false; }
        self.keyed_mut().playback = Some(Box::new(plan));
        true
    }
}

impl super::Movers {
    pub(crate) fn projected(&self, e: u32) -> Option<Shown> {
        if self.projected_elements.is_empty() { return None; }
        let m = self.motions.get(&e)?;
        if m.paint != self.paint || m.playback().is_none() { return None; }
        let mut shown = *m.shown.as_deref()?;
        m.look_in_place(&mut shown, self.read_time);
        Some(shown)
    }
}

impl crate::layout::page::PageLayout {
    pub fn bottom_follower(&self, parent: u32, child: u32) -> bool {
        let Some(parent) = self.movers.motions.get(&parent) else { return false };
        let Some(child) = self.movers.motions.get(&child) else { return false };
        let Some((size, pace)) = parent.size.start.as_deref() else { return false };
        let Some((center, shift)) = child.center.start.as_deref() else { return false };
        shift.curve == pace.curve
            && child.slides_vertically()
            && (center[1] - child.center.target[1] + parent.size.target.0[1] - size.0[1]).abs() < 1e-6
    }

    pub fn bottom_resize(&self, e: u32) -> Option<(f64, [f64; 4])> {
        let (_, duration, points) = self.movers.playback(e)?.resize?;
        Some((duration, points))
    }

    pub(crate) fn projected_frame(&self, e: u32) -> crate::model::Frame {
        let own = self.layout.tree.n(e).frame;
        let Some(shown) = self.movers.projected(e) else { return own };
        let layer = self.layer(e, own);
        let mut frame = crate::model::Frame {
            x: own.x + shown.frame.x - layer.x,
            y: own.y + shown.frame.y - layer.y,
            width: own.width - layer.width + shown.frame.width,
            height: own.height - layer.height + shown.frame.height,
        };
        if self.bottom_resize(e).is_some() {
            frame.x = own.x;
            frame.y = own.y + own.height - frame.height;
        } else if let Some(parent) = self.layout.tree.host(e)
            && self.bottom_resize(parent).is_some() && self.bottom_follower(parent, e)
        {
            frame.x = own.x;
            frame.y = own.y + (self.layout.tree.n(parent).frame.y - self.projected_frame(parent).y);
        }
        frame
    }
}
