use crate::{Point, Rect};
use loom_game::CameraRig;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CameraOptions<'a> {
    pub fixed: bool,
    pub target: &'a str,
    pub at: Option<Point>,
    pub bounds: Option<Rect>,
    pub zoom: Option<f64>,
    pub smoothing: Option<f64>,
    pub dead_zone: Option<Point>,
    pub look_ahead: Option<Point>,
    pub look_ahead_x: Option<f64>,
    pub look_ahead_smoothing: Option<f64>,
    pub shake: Option<f64>,
    pub decay: Option<f64>,
}
fn number(v: Option<f64>, default: f32, lo: f32, hi: f32) -> f32 {
    v.filter(|n| n.is_finite())
        .map_or(default, |n| (n as f32).clamp(lo, hi))
}
fn vector(v: Option<Point>) -> Option<[f32; 2]> {
    v.filter(|p| p.iter().all(|x| x.is_finite()))
        .map(|p| p.map(|v| v.clamp(-20000., 20000.) as f32))
}
pub fn world_size(size: Point) -> Option<Point> {
    size.iter()
        .all(|v| v.is_finite() && *v > 0.)
        .then(|| size.map(|v| v.min(1e6)))
}
#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    pub target: String,
    pub fixed: Option<[f32; 2]>,
    pub zoom: f32,
    pub bounds: Option<[f32; 4]>,
}
impl Camera {
    pub fn new(o: CameraOptions, size: Option<Point>, rig: &mut CameraRig) -> Self {
        rig.smoothing = number(o.smoothing, 0.15, 0., 5.);
        let [x, y] = vector(o.dead_zone).unwrap_or_default();
        rig.dead_zone = [x.abs(), y.abs(), 0.];
        let [x, y] = vector(o.look_ahead).unwrap_or_else(|| {
            [
                o.look_ahead_x.filter(|n| n.is_finite()).unwrap_or_default() as f32,
                0.,
            ]
        });
        rig.look_ahead = [x, y, 0.];
        rig.look_ahead_smoothing = number(o.look_ahead_smoothing, 0.3, 0., 5.);
        let a = number(o.shake, 10., 0., 400.);
        rig.shake_amplitude = [a, a, 0.];
        rig.shake_decay = number(o.decay, 1.6, 0.01, 20.);
        let bounds = o
            .bounds
            .map(|b| b.map(|v| v as f32))
            .filter(|b| b.iter().all(|x| x.is_finite()) && b[2] > 0. && b[3] > 0.)
            .or_else(|| size.map(|[w, h]| [0., 0., w as f32, h as f32]));
        rig.bounds_min = bounds.map(|[x, y, _, _]| [x, y, 0.]);
        rig.bounds_max = bounds.map(|[x, y, w, h]| [x + w, y + h, 0.]);
        Self {
            target: o.target.to_owned(),
            fixed: o.fixed.then(|| vector(o.at).unwrap_or_default()),
            zoom: number(o.zoom, 1., 0.1, 8.),
            bounds,
        }
    }
    pub fn half(&self, size: Point) -> [f32; 3] {
        [
            size[0] as f32 / (2. * self.zoom),
            size[1] as f32 / (2. * self.zoom),
            0.,
        ]
    }
    pub fn snapped(&self, p: Point, scale: f64) -> Point {
        let z = self.zoom as f64;
        p.map(|x| (x * z * scale).round() / (z * scale))
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraView {
    pub center: Point,
    pub size: Point,
    pub zoom: f32,
}
impl CameraView {
    pub fn offset(self) -> Point {
        std::array::from_fn(|i| {
            let d = self.center[i] - self.size[i] / 2.;
            if d.is_nan() {
                -d
            } else {
                -(self.zoom as f64) * d
            }
        })
    }
    pub fn content_origin(self) -> Point {
        std::array::from_fn(|i| self.center[i] - self.size[i] / 2. / self.zoom as f64)
    }
    pub fn visible(self) -> Rect {
        let [w, h] = self.size.map(|v| v / self.zoom as f64);
        [self.center[0] - w / 2., self.center[1] - h / 2., w, h]
    }
    pub fn content(self, q: Point) -> Point {
        std::array::from_fn(|i| self.center[i] + (q[i] - self.size[i] / 2.) / self.zoom as f64)
    }
    pub fn shown(self, p: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| {
            (p[i] - self.center[i] as f32) * self.zoom + self.size[i] as f32 / 2.
        })
    }
}

#[derive(Clone, Default)]
pub struct CameraState {
    camera: Option<Camera>,
    rig: CameraRig,
    shown: Option<CameraView>,
}
impl CameraState {
    pub fn rig(&self) -> &CameraRig {
        &self.rig
    }
    pub fn camera(&self) -> Option<&Camera> {
        self.camera.as_ref()
    }
    pub fn view(&self) -> Option<CameraView> {
        self.shown
    }
    pub fn moving(&self) -> bool {
        self.camera.is_some() && !self.rig.settled()
    }
    pub fn configure(
        &mut self,
        options: Option<CameraOptions>,
        world: Option<Point>,
        size: Point,
        seed: u64,
        paused: bool,
        position: Option<Point>,
    ) {
        let Some(options) = options else {
            self.camera = None;
            self.shown = None;
            return;
        };
        let c = Camera::new(options, world, &mut self.rig);
        self.rig.seed(seed);
        let restart = self
            .camera
            .as_ref()
            .is_none_or(|old| old.target != c.target);
        let moved = self.camera.as_ref().and_then(|c| c.fixed) != c.fixed;
        if restart || moved {
            self.shown = None
        }
        self.camera = Some(c);
        self.place(size, position, restart || moved && paused, moved);
    }
    fn target(&self, size: Point, position: Option<Point>) -> Option<[f32; 3]> {
        let c = self.camera.as_ref()?;
        let p = c.fixed.or_else(|| {
            if c.target.is_empty() {
                Some(size.map(|v| (v / 2.) as f32))
            } else {
                position.map(|p| p.map(|x| x as f32))
            }
        })?;
        Some([p[0], p[1], 0.])
    }
    fn place(&mut self, size: Point, position: Option<Point>, snap: bool, aim: bool) {
        let Some(c) = &self.camera else { return };
        self.rig.fit(c.half(size));
        if let Some(p) = self.target(size, position) {
            if snap {
                self.rig.reset(p)
            } else if aim {
                self.rig.aim(p)
            }
        }
    }
    pub fn resize(&mut self, size: Point, position: Option<Point>, paused: bool) {
        if let Some(c) = &self.camera {
            let centered = c.target.is_empty();
            self.place(
                size,
                position,
                self.rig.view_half == [0.; 3] || centered && paused,
                centered,
            );
        }
    }
    pub fn shake(&mut self, amount: f32) {
        self.rig.shake(crate::bounded(amount, 0.5, 0., 1.))
    }
    pub fn step(&mut self, dt: f32, size: Point, position: Option<Point>, velocity: [f32; 2]) {
        if let Some(c) = &self.camera {
            self.rig.view_half = c.half(size);
            if let Some(p) = self.target(size, position) {
                let [x, y] = if c.target.is_empty() {
                    [0.; 2]
                } else {
                    velocity
                };
                self.rig.step(p, [x, y, 0.], dt);
            }
        }
    }
    pub fn show(
        &mut self,
        alpha: f32,
        size: Point,
        position: Option<Point>,
        scale: f64,
    ) -> Option<CameraView> {
        let c = self.camera.as_ref()?;
        if !self.rig.started() {
            let p = self.target(size, position)?;
            self.rig.view_half = c.half(size);
            self.rig.reset(p);
        }
        let [x, y, _] = self.rig.interpolated(alpha);
        self.shown = Some(CameraView {
            center: c.snapped([x as f64, y as f64], scale),
            size,
            zoom: c.zoom,
        });
        self.shown
    }
}

#[derive(Clone, Copy)]
pub enum SpatialSource {
    Body([f32; 2]),
    CameraChild { frame: Rect, offset: Point },
    Outside,
}
impl SpatialSource {
    pub fn contains(self) -> bool {
        !matches!(self, Self::Outside)
    }

    pub fn position(
        self,
        camera: Option<CameraView>,
        physics_scale: f32,
        container_origin: Point,
        shown_in_host: impl FnOnce(Point) -> Point,
    ) -> Option<[f32; 3]> {
        let local = match self {
            Self::Body(position) => position.map(|v| v * physics_scale),
            Self::CameraChild { frame, offset } => std::array::from_fn(|i| {
                (frame[i] + frame[i + 2] / 2. + offset[i] - container_origin[i]) as f32
            }),
            Self::Outside => return None,
        };
        let seen = camera.map_or(local, |view| view.shown(local));
        let [x, y] = shown_in_host(seen.map(f64::from));
        Some([x as f32, y as f32, 0.])
    }
}
