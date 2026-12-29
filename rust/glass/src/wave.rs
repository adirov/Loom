use crate::{swift_max, swift_min};
use std::{
    f64::consts::PI,
    hash::{BuildHasher, Hasher, RandomState},
};

const SEED_MIX: u64 = 0x9E37_79B9_7F4A_7C15;

pub const SHADOW_BLUR: f64 = 6.0;
pub const SHADOW_DROP: f64 = 2.0;
pub const RIM_WIDTH: f64 = 1.0;

#[repr(transparent)]
#[derive(Clone, Copy, Debug)]
pub struct WaveRandom {
    state: u64,
}

impl WaveRandom {
    pub fn new(seed: Option<i64>) -> Self {
        let start = match seed {
            Some(seed) => (seed as u64).wrapping_mul(SEED_MIX),
            None => RandomState::new().build_hasher().finish() | 1,
        };
        Self {
            state: if start == 0 { SEED_MIX } else { start },
        }
    }

    pub fn next_unit(&mut self) -> f64 {
        self.state ^= self.state >> 12;
        self.state ^= self.state << 25;
        self.state ^= self.state >> 27;
        (self.state.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / 9_007_199_254_740_992.0
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WaveFields {
    pub rest: Option<f64>,
    pub max: Option<f64>,
    pub crests: Option<f64>,
    pub amplitude: Option<f64>,
    pub travel: Option<f64>,
    pub flat: bool,
    pub animated: Option<bool>,
    pub seed: Option<i64>,
    pub disc: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaveSpec {
    pub rest: f64,
    pub max_level: f64,
    pub crests: usize,
    pub amplitude: f64,
    pub travel: f64,
    pub flat: bool,
    pub animated: bool,
    pub seed: Option<i64>,
    pub disc: Option<f64>,
}

impl Default for WaveSpec {
    fn default() -> Self {
        Self::new(WaveFields::default())
    }
}

fn number(value: Option<f64>, fallback: f64, low: f64, high: f64) -> f64 {
    value
        .filter(|v| v.is_finite())
        .map_or(fallback, |v| swift_min(high, swift_max(low, v)))
}

impl WaveSpec {
    pub fn new(fields: WaveFields) -> Self {
        Self {
            rest: number(fields.rest, 35.0, 1.0, 1024.0),
            max_level: number(fields.max, 1.5, 0.001, 1_000_000.0),
            crests: number(fields.crests, 3.0, 1.0, 3.0) as usize,
            amplitude: number(fields.amplitude, 20.0, 0.01, 1024.0),
            travel: number(fields.travel, 16.0, 0.0, 1024.0),
            flat: fields.flat,
            animated: fields.animated.unwrap_or(true),
            seed: fields.seed,
            disc: fields
                .disc
                .filter(|v| v.is_finite() && *v > 0.0)
                .map(|v| swift_min(1024.0, v)),
        }
    }

    pub fn overflow(&self) -> f64 {
        let motions = &WaveMotion::ALL[3 - self.crests..];
        let randomness = motions.iter().map(|m| m.max_randomness).fold(0.0, f64::max);
        let offset = motions.iter().map(|m| m.max_offset).fold(0.0, f64::max);
        let deepest = self.amplitude * randomness * 0.25 * 1.3 + self.travel * offset;
        (deepest + (SHADOW_DROP + 3.0 * SHADOW_BLUR + RIM_WIDTH * 0.5)).ceil()
    }

    pub fn height(&self) -> f64 {
        self.disc
            .map_or_else(|| self.rest + self.overflow(), DiscModel::side)
    }

    pub fn edge_inset(&self, width: f64) -> f64 {
        if width > 0.0 {
            swift_min(swift_min(self.rest, width) / 2.0 / width, 0.25)
        } else {
            0.0
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct WaveMotion {
    min_randomness: f64,
    max_randomness: f64,
    min_speed: f64,
    max_speed: f64,
    min_offset: f64,
    max_offset: f64,
}

impl WaveMotion {
    const ALL: [Self; 3] = [
        Self {
            min_randomness: 1.2,
            max_randomness: 1.7,
            min_speed: 1.0,
            max_speed: 5.8,
            min_offset: 0.1,
            max_offset: 1.0,
        },
        Self {
            min_randomness: 1.2,
            max_randomness: 1.5,
            min_speed: 1.0,
            max_speed: 4.4,
            min_offset: 0.1,
            max_offset: 0.55,
        },
        Self {
            min_randomness: 1.0,
            max_randomness: 1.3,
            min_speed: 0.9,
            max_speed: 3.2,
            min_offset: 0.0,
            max_offset: 0.0,
        },
    ];
}

type Points = Vec<(f64, f64)>;

#[derive(Clone, Debug)]
struct Crest {
    motion: WaveMotion,
    from: Points,
    to: Points,
    elapsed: f64,
    duration: f64,
    speed_level: f64,
}

impl Crest {
    fn next(&mut self, random: &mut WaveRandom) {
        self.to = self.points(random);
        let m = &self.motion;
        let speed = (m.min_speed + (m.max_speed - m.min_speed) * self.speed_level)
            * WaveModel::SPEED_MULTIPLIER;
        self.duration = 1.0 / swift_max(speed, 0.05);
        self.speed_level = 0.0;
    }

    fn points(&self, random: &mut WaveRandom) -> Points {
        let m = &self.motion;
        let randomness =
            m.min_randomness + (m.max_randomness - m.min_randomness) * self.speed_level;
        let count = WaveModel::POINT_COUNT;
        let segment = 1.0 / (count - 1) as f64;
        let range_start = 1.0 / (1.0 + randomness / 10.0);
        (0..count)
            .map(|i| {
                if i == 0 {
                    return (0.0, 0.0);
                }
                if i == count - 1 {
                    return (1.0, 0.0);
                }
                let offset = (range_start + random.next_unit() * (1.0 - range_start)) / 2.0;
                let y = (randomness * random.next_unit() - randomness * 0.5) * offset;
                (segment * i as f64 + segment - segment * offset, y)
            })
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct WaveModel {
    random: WaveRandom,
    crests: Vec<Crest>,
    target: f64,
    level: f64,
}

impl WaveModel {
    pub const POINT_COUNT: usize = 6;
    const LEVEL_SMOOTHING: f64 = 0.93;
    const SPEED_MULTIPLIER: f64 = 0.85;

    pub fn new(crests: usize, seed: Option<i64>) -> Self {
        let mut random = WaveRandom::new(seed);
        let crests = WaveMotion::ALL[3 - crests.min(3)..]
            .iter()
            .map(|&motion| {
                let mut crest = Crest {
                    motion,
                    from: Vec::new(),
                    to: Vec::new(),
                    elapsed: 0.0,
                    duration: 1.0,
                    speed_level: 0.0,
                };
                crest.from = crest.points(&mut random);
                crest.next(&mut random);
                crest
            })
            .collect();
        Self {
            random,
            crests,
            target: 0.0,
            level: 0.0,
        }
    }

    pub fn target(&self) -> f64 {
        self.target
    }

    pub fn level(&self) -> f64 {
        self.level
    }

    pub fn set_level(&mut self, value: f64) {
        self.target = swift_min(
            1.0,
            swift_max(if value.is_finite() { value } else { 0.0 }, 0.0),
        );
        for crest in &mut self.crests {
            crest.speed_level = swift_max(crest.speed_level, self.target);
        }
    }

    pub fn advance(&mut self, seconds: f64) {
        let smoothing = Self::LEVEL_SMOOTHING.powf(seconds * 60.0);
        self.level = self.level * smoothing + self.target * (1.0 - smoothing);
        for crest in &mut self.crests {
            crest.elapsed += seconds;
            while crest.elapsed >= crest.duration {
                crest.elapsed -= crest.duration;
                crest.from = std::mem::take(&mut crest.to);
                crest.next(&mut self.random);
            }
        }
    }

    pub fn ease(x: f64) -> f64 {
        let curve = |t: f64, a: f64, b: f64| {
            (((1.0 - 3.0 * b + 3.0 * a) * t + (3.0 * b - 6.0 * a)) * t + 3.0 * a) * t
        };
        let slope = |t: f64, a: f64, b: f64| {
            3.0 * (1.0 - 3.0 * b + 3.0 * a) * t * t + 2.0 * (3.0 * b - 6.0 * a) * t + 3.0 * a
        };
        let mut t = x;
        for _ in 0..4 {
            let s = slope(t, 0.42, 0.58);
            if s == 0.0 {
                break;
            }
            t -= (curve(t, 0.42, 0.58) - x) / s;
        }
        let value = curve(t, 0.0, 1.0);
        if value >= 0.997 { 1.0 } else { value }
    }

    pub fn parameters(&self, width: f64, spec: &WaveSpec) -> Vec<f32> {
        let inset = spec.edge_inset(width);
        let last = Self::POINT_COUNT - 1;
        let mut out = Vec::with_capacity(3 * (Self::POINT_COUNT * 4 + 2) + 4);
        for index in 0..3 {
            let crest = (index + self.crests.len()).checked_sub(3);
            let Some(crest) = crest.filter(|_| !spec.flat) else {
                for _ in 0..2 {
                    for i in 0..=last {
                        out.extend([
                            if i == last {
                                1.0
                            } else {
                                i as f32 / last as f32
                            },
                            0.0,
                        ]);
                    }
                }
                out.extend([0.0, 0.0]);
                continue;
            };
            let c = &self.crests[crest];
            let m = &c.motion;
            let lift = (if m.min_offset > 0.0 {
                (m.min_offset + (m.max_offset - m.min_offset) * self.level) * spec.travel
            } else {
                0.0
            }) / spec.amplitude;
            for points in [&c.from, &c.to] {
                for (i, p) in points.iter().enumerate() {
                    let y = if i == 0 || i == last { p.1 } else { p.1 + lift };
                    out.extend([(inset + p.0 * (1.0 - inset * 2.0)) as f32, y as f32]);
                }
            }
            out.extend([
                Self::ease(swift_max(0.0, swift_min(1.0, c.elapsed / c.duration))) as f32,
                0.0,
            ]);
        }
        out.extend([width as f32, spec.rest as f32, spec.amplitude as f32, 0.5]);
        out
    }
}

#[derive(Clone, Debug)]
struct Ring {
    from: Points,
    to: Points,
    elapsed: f64,
    duration: f64,
    peak: f64,
}

#[derive(Clone, Debug)]
pub struct DiscModel {
    random: WaveRandom,
    rings: [Ring; 2],
    presence_from: f64,
    presence_elapsed: f64,
    presence: f64,
    target: f64,
    level: f64,
    active: bool,
    settled: bool,
}

impl DiscModel {
    pub const POINT_COUNT: usize = 8;
    const CENTRE_SCALE: f64 = 0.45;
    const NEAR_SCALE: f64 = 0.57 * 1.1;
    const LEVEL_SMOOTHING: f64 = 0.9;
    const RESTING_PRESENCE: f64 = 0.75;
    const PRESENCE_IN: f64 = 0.35;
    const PRESENCE_OUT: f64 = 0.15;

    fn far_scale() -> f64 {
        let root = 1.0 + 5.0f64.sqrt();
        0.45 * root * root / 4.0
    }

    fn handle() -> f64 {
        let angle = 2.0 * PI / Self::POINT_COUNT as f64;
        4.0 / 3.0 * (angle / 4.0).tan() / (angle / 2.0).sin() / 2.0
    }

    pub fn new(seed: Option<i64>) -> Self {
        let mut random = WaveRandom::new(seed);
        let rings = [(); 2].map(|()| {
            let from = Self::points(&mut random);
            Ring {
                from,
                to: Self::points(&mut random),
                elapsed: 0.0,
                duration: 1.0 / 0.9,
                peak: 0.0,
            }
        });
        Self {
            random,
            rings,
            presence_from: Self::RESTING_PRESENCE,
            presence_elapsed: 0.0,
            presence: Self::RESTING_PRESENCE,
            target: 0.0,
            level: 0.0,
            active: false,
            settled: true,
        }
    }

    pub fn side(disc: f64) -> f64 {
        let reach = disc / Self::CENTRE_SCALE * Self::far_scale() * 1.05;
        2.0 * (reach / 2.0 + (SHADOW_DROP + 3.0 * SHADOW_BLUR + RIM_WIDTH * 0.5)).ceil()
    }

    pub fn presence(&self) -> f64 {
        self.presence
    }

    pub fn target(&self) -> f64 {
        self.target
    }

    pub fn level(&self) -> f64 {
        self.level
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn is_settled(&self) -> bool {
        self.settled
    }

    pub fn set_level(&mut self, value: f64) {
        self.target = swift_min(
            1.0,
            swift_max(if value.is_finite() { value } else { 0.0 }, 0.0),
        );
        for ring in &mut self.rings {
            ring.peak = swift_max(ring.peak, self.target);
        }
    }

    pub fn set_active(&mut self, value: bool) {
        if value != self.active {
            self.active = value;
            self.settled = false;
            self.presence_from = self.presence;
            self.presence_elapsed = 0.0;
        }
    }

    pub fn advance(&mut self, seconds: f64) {
        let smoothing = Self::LEVEL_SMOOTHING.powf(seconds * 60.0);
        self.level = self.level * smoothing + self.target * (1.0 - smoothing);
        for ring in &mut self.rings {
            ring.elapsed += seconds;
            while ring.elapsed >= ring.duration {
                ring.elapsed -= ring.duration;
                ring.from = std::mem::replace(&mut ring.to, Self::points(&mut self.random));
                ring.duration = 1.0 / (0.9 + 3.1 * ring.peak);
                ring.peak = 0.0;
            }
        }
        let (duration, goal) = if self.active {
            (Self::PRESENCE_IN, 1.0)
        } else {
            (Self::PRESENCE_OUT, Self::RESTING_PRESENCE)
        };
        self.presence_elapsed = swift_min(duration, self.presence_elapsed + seconds);
        self.presence = self.presence_from
            + (goal - self.presence_from) * WaveModel::ease(self.presence_elapsed / duration);
        self.settled = !self.active && self.presence_elapsed >= duration;
    }

    fn points(random: &mut WaveRandom) -> Points {
        let angle = 2.0 * PI / Self::POINT_COUNT as f64;
        let jitter = angle * 0.1;
        let least = 1.0 / 1.1;
        let start = angle * random.next_unit();
        (0..Self::POINT_COUNT)
            .map(|i| {
                let radius = (least + random.next_unit() * (1.0 - least)) / 2.0;
                let step = angle + angle * (jitter * random.next_unit() - jitter * 0.5);
                let phase = start + i as f64 * step;
                (phase.sin() * radius, phase.cos() * radius)
            })
            .collect()
    }

    pub fn parameters(&self, disc: f64, flat: bool) -> Vec<f32> {
        let circle: Points = (0..Self::POINT_COUNT)
            .map(|i| {
                let angle = 2.0 * PI * i as f64 / Self::POINT_COUNT as f64;
                (angle.sin() / 2.0, angle.cos() / 2.0)
            })
            .collect();
        let still = Ring {
            from: circle.clone(),
            to: circle,
            elapsed: 0.0,
            duration: 1.0 / 0.9,
            peak: 0.0,
        };
        let outer = (Self::NEAR_SCALE + (Self::far_scale() - Self::NEAR_SCALE) * self.level)
            * self.presence;
        let shapes = if flat {
            [(&still, Self::CENTRE_SCALE); 3]
        } else {
            [
                (&self.rings[0], outer),
                (&self.rings[1], (Self::CENTRE_SCALE * outer).sqrt()),
                (&still, Self::CENTRE_SCALE),
            ]
        };
        let mut out = Vec::with_capacity(3 * (Self::POINT_COUNT * 4 + 2) + 2);
        for (ring, scale) in shapes {
            for p in ring.from.iter().chain(&ring.to) {
                out.extend([p.0 as f32, p.1 as f32]);
            }
            out.extend([
                WaveModel::ease(swift_max(0.0, swift_min(1.0, ring.elapsed / ring.duration)))
                    as f32,
                scale as f32,
            ]);
        }
        out.extend([(disc / Self::CENTRE_SCALE) as f32, Self::handle() as f32]);
        out
    }
}
