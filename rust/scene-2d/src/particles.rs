use crate::Trust;

pub const PALETTE: [u32; 8] = [
    0xff3b30, 0xff9500, 0xffcc00, 0x34c759, 0x007aff, 0xaf52de, 0xff2d55, 0x5ac8fa,
];
pub fn particle_random(rng: &mut u64) -> f32 {
    *rng ^= *rng << 13;
    *rng ^= *rng >> 7;
    *rng ^= *rng << 17;
    (*rng % 10000) as f32 / 10000.
}
pub fn particle_limit(trust: Trust, budget: Option<usize>) -> usize {
    budget.unwrap_or(usize::MAX).min(match trust {
        Trust::Untrusted => 300,
        Trust::User => 2000,
        Trust::App => 6000,
    })
}
pub fn particle_point(n: Option<f64>) -> Option<f32> {
    n.filter(|x| x.is_finite())
        .map(|x| x.clamp(-1e9, 1e9) as f32)
}
pub fn emission_count(n: Option<f64>, burst: bool) -> usize {
    particle_point(n)
        .unwrap_or(if burst { 80. } else { 150. })
        .clamp(1., 6000.) as usize
}
pub fn burst_power(n: Option<f64>) -> f32 {
    particle_point(n).unwrap_or(900.).clamp(0., 5000.)
}
pub fn confetti(width: f32, r: &mut impl FnMut() -> f32) -> [f32; 4] {
    [
        r() * width,
        -10. - r() * 120.,
        (r() - 0.5) * 200.,
        100. + r() * 200.,
    ]
}
const PI: f32 = f32::from_bits(0x40490fda);
pub fn burst(x: f32, y: f32, power: f32, r: &mut impl FnMut() -> f32) -> [f32; 4] {
    let a = -PI / 2. + (r() - 0.5) * 1.8;
    let s = power * (0.45 + r() * 0.55);
    [x, y, a.cos() * s, a.sin() * s]
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Particle {
    pub p: [f32; 2],
    pub v: [f32; 2],
    pub angle: f32,
    pub spin: f32,
    pub phase: f32,
    pub flip_speed: f32,
    pub life: f32,
    pub max_life: f32,
    pub half: [f32; 2],
    pub rgb: u32,
    pub shape: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub p: [f32; 2],
    pub axes: [f32; 4],
    pub rgb: u32,
    pub alpha: f32,
    pub shape: u32,
}
impl Particle {
    pub fn sample(&self) -> Sample {
        let c = self.angle.cos();
        let s = self.angle.sin();
        let flip = self.phase.cos();
        let vertical = |v: f32| {
            if v.is_nan() {
                v
            } else {
                v * self.half[1] * flip
            }
        };
        Sample {
            p: self.p,
            axes: [
                c * self.half[0],
                s * self.half[0],
                vertical(-s),
                vertical(c),
            ],
            rgb: self.rgb,
            alpha: (self.life / 0.6).min(1.).max(0.),
            shape: self.shape,
        }
    }
}
static NEXT_PARTICLES_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_particles_id() -> u64 {
    NEXT_PARTICLES_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub struct Particles {
    items: Vec<Particle>,
    id: u64,
    version: u64,
}
impl Default for Particles {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            id: next_particles_id(),
            version: 0,
        }
    }
}
impl Particles {
    pub(crate) fn id(&self) -> u64 {
        self.id
    }
    pub(crate) fn version(&self) -> u64 {
        self.version
    }
    pub fn items(&self) -> &[Particle] {
        &self.items
    }
    pub fn clear(&mut self) {
        if !self.items.is_empty() {
            self.items.clear();
            self.version = self.version.wrapping_add(1);
        }
    }
    pub fn spawn<R: FnMut() -> f32>(
        &mut self,
        count: usize,
        limit: usize,
        colors: &[u32],
        random: &mut R,
        mut make: impl FnMut(usize, &mut R) -> [f32; 4],
    ) {
        let count = count.min(limit.min(6000).saturating_sub(self.items.len()));
        if count > 0 {
            self.version = self.version.wrapping_add(1);
        }
        self.items.reserve(count);
        let colors = if colors.is_empty() {
            &PALETTE[..]
        } else {
            colors
        };
        for k in 0..count {
            let [x, y, vx, vy] = make(k, random);
            let angle = random() * 2. * PI;
            let spin = (random() - 0.5) * 16.;
            let phase = random() * 2. * PI;
            let flip_speed = 6. + random() * 10.;
            let life = 2.4 + random() * 1.6;
            let kind = (random() * 3.) as u32 % 3;
            let size = 4. + random() * 4.;
            let rgb = colors[(random() * colors.len() as f32) as usize % colors.len()] & 0xffffff;
            self.items.push(Particle {
                p: [x, y],
                v: [vx, vy],
                angle,
                spin,
                phase,
                flip_speed,
                life,
                max_life: life,
                half: [
                    size * if kind == 1 { 0.35 } else { 0.6 },
                    size * if kind == 2 { 0.5 } else { 1. },
                ],
                rgb,
                shape: u32::from(kind == 2),
            });
        }
    }
    fn step_one(p: &mut Particle, dt: f32, damp: f32, gravity: [f32; 2], floor: Option<f32>) -> bool {
        p.life -= dt;
        if p.life <= 0. {
            return false;
        }
        p.phase += p.flip_speed * dt;
        let sway = (p.phase * 0.5).sin() * 120.;
        p.v[0] = (p.v[0] + gravity[0] * dt) * damp + sway * dt;
        p.v[1] = (p.v[1] + gravity[1] * dt) * damp;
        for axis in 0..2 {
            p.p[axis] += p.v[axis] * dt
        }
        p.angle += p.spin * dt;
        if let Some(f) = floor
            && p.p[1] > f - p.half[1]
        {
            p.p[1] = f - p.half[1];
            p.v[1] = -p.v[1].abs() * 0.15;
            p.v[0] *= 0.5;
            p.spin *= 0.5;
            p.flip_speed *= 0.6;
        }
        true
    }
    pub fn step(&mut self, dt: f32, gravity: [f32; 2], floor: Option<f32>) {
        if !self.items.is_empty() {
            self.version = self.version.wrapping_add(1);
        }
        let damp = 1. / (1. + 2.6 * dt);
        let mut i = 0;
        while i < self.items.len() {
            if !Self::step_one(&mut self.items[i], dt, damp, gravity, floor) {
                self.items.swap_remove(i);
                continue;
            }
            i += 1;
        }
    }
    pub(crate) fn step_and_sample(
        &mut self,
        dt: f32,
        gravity: [f32; 2],
        floor: Option<f32>,
        out: &mut Vec<Sample>,
    ) {
        out.clear();
        if self.items.is_empty() {
            return;
        }
        self.version = self.version.wrapping_add(1);
        out.reserve(self.items.len());
        let damp = 1. / (1. + 2.6 * dt);
        let mut i = 0;
        while i < self.items.len() {
            if !Self::step_one(&mut self.items[i], dt, damp, gravity, floor) {
                self.items.swap_remove(i);
                continue;
            }
            out.push(self.items[i].sample());
            i += 1;
        }
    }
}

pub fn palette(colors: &[Option<[f64; 3]>]) -> Vec<u32> {
    colors
        .iter()
        .take(8)
        .flatten()
        .map(|v| {
            let [r, g, b] = v.map(|x| (x * 255.).round().clamp(0., 255.) as u32);
            r << 16 | g << 8 | b
        })
        .collect()
}
impl Particle {
    pub fn color(&self) -> u32 {
        self.sample().color()
    }
}
impl Sample {
    pub fn color(&self) -> u32 {
        let a = self.alpha;
        let [_, r, g, b] = self.rgb.to_be_bytes();
        u32::from_le_bytes([r, g, b, 255].map(|c| (f32::from(c) * a) as u8))
    }
}
impl Particles {
    pub fn capacity(&self) -> usize {
        self.items.capacity()
    }
}
