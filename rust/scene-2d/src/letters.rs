use crate::{Point, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LetterSettings {
    pub hertz: f32,
    pub damping: f32,
    pub gravity_scale: f32,
    pub catch_after: f32,
    pub collide: bool,
    pub density: f32,
    pub friction: f32,
    pub restitution: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
}
impl Default for LetterSettings {
    fn default() -> Self {
        Self {
            hertz: 5.,
            damping: 0.55,
            gravity_scale: 1.,
            catch_after: 1.2,
            collide: false,
            density: 1.,
            friction: 0.6,
            restitution: 0.,
            linear_damping: 0.,
            angular_damping: 0.05,
        }
    }
}
impl LetterSettings {
    pub fn validated(mut self) -> Self {
        let defaults = Self::default();
        for (v, d, lo, hi) in [
            (&mut self.hertz, defaults.hertz, 0.5, 30.),
            (&mut self.damping, defaults.damping, 0., 10.),
            (&mut self.gravity_scale, defaults.gravity_scale, -100., 100.),
            (&mut self.catch_after, defaults.catch_after, 0., 10.),
            (&mut self.density, defaults.density, 0.001, 1000.),
            (&mut self.friction, defaults.friction, 0., 10.),
            (&mut self.restitution, defaults.restitution, 0., 1.5),
            (&mut self.linear_damping, defaults.linear_damping, 0., 1000.),
            (
                &mut self.angular_damping,
                defaults.angular_damping,
                0.,
                1000.,
            ),
        ] {
            *v = crate::bounded(*v, d, lo, hi)
        }
        self
    }
    pub fn category(self) -> u32 {
        0x20000000
    }
    pub fn mask(self) -> u32 {
        if self.collide { !self.category() } else { 0 }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct LetterBody {
    pub position: [f32; 2],
    pub angle: f32,
    pub velocity: [f32; 2],
    pub spin: f32,
    pub shown: [f32; 2],
    pub rotation: [f32; 2],
}
pub trait LetterPhysics {
    fn create_letter(
        &mut self,
        position: [f32; 2],
        half: [f32; 2],
        settings: &LetterSettings,
    ) -> Option<i32>;
    fn catch(&mut self, id: i32, anchor: [f32; 2], hertz: f32, damping: f32) -> bool;
    fn body(&self, id: i32, alpha: f32) -> Option<LetterBody>;
    fn wake(&mut self, id: i32);
    fn destroy(&mut self, id: i32);
}
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct LetterTransform {
    pub offset: Point,
    pub rotation: Point,
}
#[derive(Default)]
struct Motion {
    uncaught: bool,
    distance: f64,
    angle: f32,
    speed: f32,
    spin: f32,
}
impl Motion {
    fn record(&mut self, caught: bool, offset: Point, b: LetterBody) {
        self.uncaught |= !caught;
        self.distance = self.distance.max(offset[0].abs()).max(offset[1].abs());
        self.angle = self.angle.max(b.rotation[1].atan2(b.rotation[0]).abs());
        self.speed = self
            .speed
            .max((b.velocity[0] * b.velocity[0] + b.velocity[1] * b.velocity[1]).sqrt());
        self.spin = self.spin.max(b.spin.abs());
    }
    fn snap(&self, age: f64, scale: f32) -> bool {
        let pi = f32::from_bits(0x40490fda);
        age > 6.
            || age > 0.25
                && !self.uncaught
                && self.distance < 1.
                && self.angle < pi / 180.
                && self.speed * scale < 25.
                && self.spin < 30. * pi / 180.
    }
}
struct Letter {
    body: i32,
    rest: Point,
    caught: bool,
}
pub struct Letters {
    letters: Vec<Letter>,
    settings: LetterSettings,
    started: f64,
    snap: Vec<[f64; 3]>,
    snap_start: Option<f64>,
    shown: Vec<LetterTransform>,
}
pub fn letter_snap_factor(start: f64, clock: f64) -> Option<f64> {
    let u = ((clock - start) / 0.12).min(1.);
    (u < 1.).then(|| (1. - u).powf(3.))
}
impl Letters {
    pub fn begin(
        world: &mut impl LetterPhysics,
        frames: &[Rect],
        origin: Point,
        scale: f32,
        used: usize,
        max: usize,
        settings: LetterSettings,
        clock: f64,
    ) -> Option<Self> {
        if frames.is_empty()
            || frames.len() > max.checked_sub(used)?
            || !scale.is_finite()
            || scale <= 0.
        {
            return None;
        }
        let settings = settings.validated();
        let mut set = Self {
            letters: Vec::with_capacity(frames.len()),
            settings,
            started: clock,
            snap: Vec::new(),
            snap_start: None,
            shown: vec![LetterTransform { offset: [0.; 2], rotation: [1., 0.] }; frames.len()],
        };
        for &[x, y, w, h] in frames {
            let rest = [origin[0] + (x + w / 2.), origin[1] + (y + h / 2.)];
            let half = [w, h].map(|v| ((v.abs() as f32) / scale / 2.).max(0.001));
            let Some(body) = world
                .create_letter(rest.map(|v| v as f32 / scale), half, &settings)
                .filter(|v| *v >= 0)
            else {
                set.end(world);
                return None;
            };
            set.letters.push(Letter {
                body,
                rest,
                caught: false,
            });
        }
        Some(set)
    }
    pub fn bodies(&self) -> impl ExactSizeIterator<Item = i32> + '_ {
        self.letters.iter().map(|letter| letter.body)
    }

    pub fn transforms(&self) -> &[LetterTransform] {
        &self.shown
    }

    pub fn wake(&self, world: &mut impl LetterPhysics) {
        for l in &self.letters {
            world.wake(l.body)
        }
    }
    pub fn end(&mut self, world: &mut impl LetterPhysics) {
        for l in self.letters.drain(..) {
            world.destroy(l.body)
        }
        self.shown.clear();
        self.snap.clear();
    }
    pub fn step(
        &mut self,
        world: &mut impl LetterPhysics,
        gravity: [f32; 2],
        scale: f32,
        alpha: f32,
        clock: f64,
    ) -> &[LetterTransform] {
        if let Some(start) = self.snap_start {
            let Some(left) = letter_snap_factor(start, clock) else {
                self.end(world);
                return &self.shown;
            };
            for (to, from) in self.shown.iter_mut().zip(&self.snap) {
                let a = from[2] * left;
                *to = LetterTransform {
                    offset: [from[0] * left, from[1] * left],
                    rotation: [a.cos(), a.sin()],
                };
            }
            return &self.shown;
        }
        let age = clock - self.started;
        let mut motion = Motion::default();
        for l in &mut self.letters {
            if !l.caught
                && let Some(b) = world.body(l.body, alpha)
                && (b.velocity[1] >= 0. && b.position[1] as f64 * scale as f64 >= l.rest[1] - 1.
                    || age >= self.settings.catch_after as f64)
            {
                let omega = 2. * f32::from_bits(0x40490fda) * self.settings.hertz;
                let anchor = std::array::from_fn(|i| {
                    l.rest[i] as f32 / scale
                        - gravity[i] * self.settings.gravity_scale / (omega * omega)
                });
                l.caught = world.catch(l.body, anchor, self.settings.hertz, self.settings.damping);
            }
        }
        for (l, to) in self.letters.iter().zip(&mut self.shown) {
            let Some(b) = world.body(l.body, alpha) else {
                motion.uncaught = true;
                continue;
            };
            let offset = std::array::from_fn(|i| b.shown[i] as f64 * scale as f64 - l.rest[i]);
            *to = LetterTransform {
                offset,
                rotation: b.rotation.map(f64::from),
            };
            motion.record(l.caught, offset, b);
        }
        if motion.snap(age, scale) {
            for l in self.letters.drain(..) {
                let pose = world.body(l.body, alpha).map_or([0.; 3], |b| {
                    [
                        b.position[0] as f64 * scale as f64 - l.rest[0],
                        b.position[1] as f64 * scale as f64 - l.rest[1],
                        b.angle as f64,
                    ]
                });
                self.snap.push(pose);
                world.destroy(l.body);
            }
            self.snap_start = Some(clock);
        }
        &self.shown
    }
}

#[derive(Default)]
pub struct Settlement {
    awake: bool,
}
impl Settlement {
    pub fn update(&mut self, sleeping: bool, handler: bool) -> bool {
        let emit = sleeping && self.awake && handler;
        self.awake = !sleeping;
        emit
    }
}
#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;
    #[test]
    fn testSettleFiresOnceAfterWake() {
        let mut state = Settlement::default();
        let mut events = 0;
        for (sleeping, handler, n) in [
            (true, true, 0),
            (false, true, 0),
            (false, true, 0),
            (true, true, 1),
            (true, true, 1),
            (false, true, 1),
            (true, false, 1),
        ] {
            events += usize::from(state.update(sleeping, handler));
            assert_eq!(events, n);
        }
    }
    #[test]
    fn testMotionTransitionsSnapAndFinish() {
        let record = |caught, dx, dy, angle: f32, v, spin| {
            let mut m = Motion::default();
            m.record(
                caught,
                [dx, dy],
                LetterBody {
                    position: [0.; 2],
                    angle,
                    velocity: [v, 0.],
                    spin,
                    shown: [0.; 2],
                    rotation: [angle.cos(), angle.sin()],
                },
            );
            m
        };
        let moving = record(true, 0.5, -0.5, 0., 0.1, 0.1);
        assert!(!moving.snap(0.25, 50.));
        assert!(moving.snap(0.26, 50.));
        let uncaught = record(false, 0., 0., 0., 0., 0.);
        assert!(!uncaught.snap(6., 50.));
        assert!(uncaught.snap(6.01, 50.));
        let pi = f32::from_bits(0x40490fda);
        for (angle, v, spin) in [(pi / 90., 0., 0.), (0., 0.5, 0.), (0., 0., 30. * pi / 180.)] {
            assert!(!record(true, 0., 0., angle, v, spin).snap(1., 50.));
        }
        assert_eq!(letter_snap_factor(1., 1.), Some(1.));
        let left = letter_snap_factor(1., 1.06).unwrap();
        assert!((left - 0.125).abs() < 1e-6);
        for (v, target) in [(10., 1.25), (-20., -2.5), (0.4, 0.05)] {
            assert!((v * left - target).abs() < 1e-6);
        }
        assert_eq!(letter_snap_factor(1., 1.12), None);
        assert_eq!(letter_snap_factor(1., 2.), None);
    }
}
