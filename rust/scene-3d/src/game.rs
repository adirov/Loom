use super::*;
use loom_game::{CameraRig, NavMesh};
#[derive(Debug)]
pub struct TickBudget {
    pub budget_ms: f64,
    pub last_ms: f64,
    pub max_ms: f64,
    pub ticks: u64,
    pub overruns: u64,
    pub frozen: bool,
    pub diagnostic: String,
}
impl Default for TickBudget {
    fn default() -> Self {
        Self {
            budget_ms: 4.,
            last_ms: 0.,
            max_ms: 0.,
            ticks: 0,
            overruns: 0,
            frozen: false,
            diagnostic: String::new(),
        }
    }
}
impl TickBudget {
    pub fn new(trust: Trust, requested: f64) -> Self {
        let limit = match trust {
            Trust::Untrusted => 2.,
            Trust::User => 4.,
            Trust::App => 8.,
        };
        Self {
            budget_ms: if requested.is_finite() {
                requested.clamp(0.0001, limit)
            } else {
                limit
            },
            ..Self::default()
        }
    }
    pub fn record(&mut self, ms: f64) -> bool {
        self.ticks = self.ticks.saturating_add(1);
        if self.ticks <= 30 {
            return false;
        }
        self.last_ms = ms;
        self.max_ms = self.max_ms.max(ms);
        self.overruns = if ms > self.budget_ms {
            self.overruns.saturating_add(1)
        } else {
            self.overruns.saturating_sub(1)
        };
        if self.frozen || !(self.overruns >= 8 || ms > (self.budget_ms * 8.).max(100.)) {
            return false;
        }
        self.frozen = true;
        self.diagnostic = format!(
            "on fixedTick took {ms:.2} ms, over its {:.2} ms budget; document physics logic is frozen",
            self.budget_ms
        );
        true
    }
}
pub fn rounded(p: V) -> [f64; 3] {
    p.map(|x| (x as f64 * 1000.).round() / 1000.)
}
#[derive(Clone, Copy)]
pub struct CameraOverride {
    pub eye: V,
    pub target: V,
    pub up: V,
    pub fov: Option<f32>,
}
#[derive(Clone, Copy)]
pub enum GameCommand {
    Shake(f32),
    SetCamera(Option<CameraOverride>),
    Navigate { body: u32, target: V, speed: f32 },
}

impl GameCommand {
    pub fn read(
        name: &str,
        args: &[loom_runtime::model::Value],
        values: loom_runtime::values::Values<'_>,
        character: impl FnOnce(&str) -> Option<u32>,
    ) -> Option<Self> {
        use loom_runtime::model::Value;
        let number = |i: usize| {
            args.get(i)
                .and_then(|v| values.double(*v))
                .filter(|n| n.is_finite())
        };
        let vector = |i: usize| {
            let Value::List(range) = *args.get(i)? else {
                return None;
            };
            let components = values.list(range).ok()?.get(..3)?;
            let mut out = [0.; 3];
            for (f, v) in out.iter_mut().zip(components) {
                *f = values
                    .double(*v)
                    .filter(|n| n.is_finite())?
                    .clamp(-1e7, 1e7) as f32;
            }
            Some(out)
        };
        match name {
            "g3d.cameraShake" => Some(Self::Shake(number(0).unwrap_or(0.5).clamp(0., 1.) as f32)),
            "g3d.setCamera" => Some(Self::SetCamera(vector(0).zip(vector(1)).map(
                |(eye, target)| CameraOverride {
                    eye,
                    target,
                    up: vector(2).unwrap_or([0., 1., 0.]),
                    fov: number(3).map(|n| n.clamp(1., 170.) as f32),
                },
            ))),
            "g3d.navigate" => {
                let Value::String(id) = *args.first()? else {
                    return None;
                };
                Some(Self::Navigate {
                    body: character(values.string(id).ok()?)?,
                    target: [number(1)?, number(2)?, number(3)?].map(|n| n.clamp(-1e6, 1e6) as f32),
                    speed: number(4).unwrap_or(3.).clamp(0.01, 50.) as f32,
                })
            }
            _ => None,
        }
    }
}
#[derive(Clone, Copy)]
pub struct Follow {
    pub id: Id,
    pub offset: V,
    pub smoothing: f32,
}
#[derive(Clone)]
pub struct GameCamera {
    pub rig: CameraRig,
    pub rigged: bool,
    last_want: Option<V>,
    pub camera: Camera,
    pub follow: Option<Follow>,
    pub override_view: Option<CameraOverride>,
    pub settled: bool,
    last: Option<(Id, V)>,
}
impl Default for GameCamera {
    fn default() -> Self {
        Self {
            rig: {
                let mut r = CameraRig::default();
                r.shake_amplitude = [0.25; 3];
                r.seed(1);
                r
            },
            rigged: false,
            last_want: None,
            camera: Camera::default(),
            follow: None,
            override_view: None,
            settled: true,
            last: None,
        }
    }
}
impl GameCamera {
    pub fn preview(&self, scene: &Snapshot<'_>, dt: f64, velocity: Option<V>) -> Camera {
        self.clone().look(scene, dt, velocity)
    }
    pub fn shake(&mut self, amount: f32) {
        self.rig.shake(scalar(amount.into(), 0.5).clamp(0., 1.));
        self.settled = false
    }
    pub fn look(&mut self, scene: &Snapshot<'_>, dt: f64, velocity: Option<V>) -> Camera {
        let mut c = self.camera;
        self.settled = true;
        if let Some(f) = self.follow {
            if let Some(n) = scene.get(f.id) {
                let want = xyz(n.world[3]);
                let mut next = want;
                if self.rigged {
                    self.rig.smoothing = f.smoothing.clamp(0., 5.);
                    let changed = self.last.map(|x| x.0) != Some(f.id);
                    if changed || !self.rig.started() {
                        self.rig.reset(want);
                        self.last_want = None
                    }
                    let velocity = velocity.or_else(|| scene.body(f.id).map(|body| body.velocity));
                    let velocity = velocity.unwrap_or_else(|| {
                        self.last_want
                            .filter(|_| dt > 0.)
                            .map_or([0.; 3], |v| sub(want, v).map(|n| n / dt as f32))
                    });
                    self.last_want = Some(want);
                    if dt > 0. {
                        self.rig.step(want, velocity, dt as f32)
                    }
                    let left = sub(
                        sub(want, self.rig.anchor()).map(f32::abs),
                        scale(self.rig.dead_zone, 0.5),
                    );
                    self.settled =
                        self.rig.settled() && (dt > 0. || left.iter().all(|&v| v < 0.002));
                    next = add(self.rig.position(), self.rig.shake_offset());
                } else if let Some((id, current)) = self.last {
                    if id == f.id && f.smoothing > 0. {
                        next = if dt > 0. {
                            mix(
                                current,
                                want,
                                (1. - (-dt / f.smoothing.min(5.) as f64).exp()) as f32,
                            )
                        } else {
                            current
                        };
                        self.settled = length(sub(want, next)) < 0.002;
                        if self.settled && dt > 0. {
                            next = want
                        }
                    }
                }
                self.last = Some((f.id, next));
                c.target = next;
            }
            c.position = add(c.target, f.offset);
            c.target = add(c.target, self.camera.target)
        } else {
            self.last = None
        }
        if !(self.rigged && self.follow.is_some())
            && (self.rig.trauma() > 0. || self.rig.shake_offset() != [0.; 3])
        {
            if dt > 0. {
                self.rig.step_shake(dt as f32)
            }
            if self.rig.trauma() > 0. {
                self.settled = false
            }
            c.position = add(c.position, self.rig.shake_offset());
            c.target = add(c.target, self.rig.shake_offset());
        }
        if let Some(o) = self.override_view {
            c.position = o.eye;
            c.target = o.target;
            c.up = if length(o.up) > 1e-6 {
                normalized(o.up)
            } else {
                [0., 1., 0.]
            };
            c.fov = o.fov.unwrap_or(c.fov).clamp(1., 170.)
        }
        c
    }
}
pub(crate) struct Agent {
    body: u32,
    path: Vec<V>,
    index: usize,
    speed: f32,
}
impl Agent {
    pub(crate) fn new(body: u32, path: &[V], speed: f32) -> Self {
        Self { body, path: path.to_vec(), index: 0, speed }
    }

    pub(crate) fn velocity(&mut self, h: f32, p: V) -> Option<V> {
        while let Some(&q) = self.path.get(self.index) {
            let [x, _, z] = sub(q, p);
            let flat = [x, 0., z];
            let l = length(flat);
            if l <= (self.speed * h).max(0.05) {
                self.index += 1;
                continue;
            }
            return Some(scale(flat.map(|v| v / l), self.speed.min(l / h)));
        }
        None
    }
}
pub(crate) struct WalkableFace(pub usize, pub [V; 4]);
impl AsRef<[V]> for WalkableFace {
    fn as_ref(&self) -> &[V] {
        &self.1
    }
}
#[derive(Default)]
pub struct Navigation {
    pub(crate) polygons: Vec<WalkableFace>,
    pub mesh: Option<NavMesh>,
    agents: Vec<Agent>,
    path: Vec<V>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Walk {
    Move(u32, V),
    Arrive(u32),
    Stop(u32),
    Wake(u32),
}
impl Navigation {
    pub fn nearest(&mut self, p: V) -> Option<[f64; 3]> {
        Some(rounded(self.mesh.as_mut()?.nearest(p, f32::INFINITY)?.1))
    }
    pub fn path(&mut self, a: V, b: V) -> Option<&[V]> {
        self.mesh
            .as_mut()?
            .find_path(a, b, &mut self.path)
            .then_some(&self.path)
    }
    pub fn navigate(&mut self, body: u32, from: V, to: V, speed: f32) -> Option<Walk> {
        let at = self.agents.binary_search_by_key(&body, |a| a.body);
        if self.path(from, to).is_none() {
            if let Ok(i) = at {
                self.agents.remove(i);
                return Some(Walk::Stop(body));
            }
            return None;
        }
        let speed = scalar(speed.into(), 3.).clamp(0.01, 50.);
        match at {
            Ok(i) => {
                let a = &mut self.agents[i];
                a.index = 0;
                a.speed = speed;
                std::mem::swap(&mut a.path, &mut self.path)
            }
            Err(i) if self.agents.len() < 32 => self.agents.insert(
                i,
                Agent {
                    body,
                    path: std::mem::take(&mut self.path),
                    index: 0,
                    speed,
                },
            ),
            _ => return None,
        }
        Some(Walk::Wake(body))
    }
    pub fn step(&mut self, h: f32, characters: &[(u32, V)], out: &mut Vec<Walk>) {
        self.agents.retain_mut(|a| {
            let Some(&(_, p)) = characters.iter().find(|c| c.0 == a.body) else {
                return false;
            };
            if let Some(velocity) = a.velocity(h, p) {
                out.push(Walk::Move(a.body, velocity));
                return true;
            }
            out.push(Walk::Arrive(a.body));
            false
        })
    }
}
#[derive(Default)]
pub struct Pointer {
    pub pressing: bool,
    tap: Option<[f64; 2]>,
    hovered: Option<Id>,
}
impl Pointer {
    pub fn press(&mut self, point: [f64; 2], can_tap: bool) {
        self.pressing = true;
        self.tap = can_tap.then_some(point)
    }
    pub fn drag(&mut self, [x, y]: [f64; 2]) {
        if self.tap.is_some_and(|[a, b]| (x - a).hypot(y - b) > 4.) {
            self.tap = None
        }
    }
    pub fn release(&mut self, point: Option<[f64; 2]>) -> Option<[f64; 2]> {
        self.pressing = false;
        let [x, y] = self.tap.take()?;
        let [a, b] = point?;
        ((x - a).hypot(y - b) <= 4.).then_some([x, y])
    }
    pub fn hover(&mut self, id: Option<Id>, paused: bool, blocked: bool) -> bool {
        if paused || blocked || self.pressing || id == self.hovered {
            return false;
        }
        self.hovered = id;
        true
    }
}
#[derive(Clone, Copy)]
pub struct Config {
    pub background: u32,
    pub fog: Option<[f32; 2]>,
    pub fog_color: Option<u32>,
    pub seed: f64,
    pub idle_fps: f64,
    pub tick_fps: f64,
    pub frost: f32,
    pub gust: f32,
    pub wetness: f32,
    pub vignette: f32,
    pub contacts: bool,
    pub linear: bool,
    pub ascii: bool,
    pub atmosphere: Atmosphere,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            background: 0,
            fog: None,
            fog_color: None,
            seed: 1.,
            idle_fps: 0.,
            tick_fps: 0.,
            frost: 0.,
            gust: 1.,
            wetness: 0.,
            vignette: 0.,
            contacts: true,
            linear: false,
            ascii: false,
            atmosphere: Atmosphere::default(),
        }
    }
}
impl Config {
    pub fn effective(mut self, ambient_fps: f64) -> Self {
        self.seed = if self.seed.is_finite() {
            self.seed.abs().clamp(1., 9007199254740991.).trunc()
        } else {
            1.
        };
        self.idle_fps = if self.idle_fps.is_finite() && self.idle_fps > 0. {
            self.idle_fps.min(ambient_fps).round()
        } else {
            0.
        };
        self.tick_fps = if self.tick_fps.is_finite() {
            self.tick_fps.clamp(0., 240.)
        } else {
            0.
        };
        self.fog_color = Some(self.fog_color.unwrap_or(self.background));
        self.frost = scalar(self.frost.into(), 0.).clamp(0., 1.);
        self.gust = scalar(self.gust.into(), 1.).clamp(0., 6.);
        self.wetness = scalar(self.wetness.into(), 0.).clamp(0., 1.);
        if self.linear {
            self.ascii = false;
            self.contacts = false;
            self.atmosphere = Atmosphere::default()
        }
        self.vignette = if self.linear || self.ascii {
            0.
        } else {
            scalar(self.vignette.into(), 0.).clamp(0., 1.)
        };
        self
    }
}
