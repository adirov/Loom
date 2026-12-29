use crate::{PI, V};
use loom_raster_3d::GrassBlade;

struct Puff {
    origin: V,
    velocity: V,
    born: f64,
    life: f32,
    size: f32,
    glyph: u32,
    color: u32,
}

#[derive(Default)]
pub struct Dust {
    particles: Vec<Puff>,
    next: usize,
    spawned: u32,
    end: Option<f64>,
}

impl Dust {
    pub const CAPACITY: usize = 384;
    const GLYPHS: &'static [u8] = b".:'o*~";

    pub fn spawn(&mut self, [x, y, z]: V, color: u32, time: f64) -> (usize, f64) {
        let mut end = self.end.unwrap_or(f64::NEG_INFINITY);
        for k in 0..Self::GLYPHS.len() {
            self.spawned = self.spawned.wrapping_add(1);
            let mut h = self.spawned.wrapping_mul(0x9e37_79b9);
            h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
            h ^= h >> 12;
            let unit = |shift: u32| ((h >> shift) & 255) as f32 / 255.;
            let angle = (k as f32 + unit(0) * 0.8) * (2. * PI / Self::GLYPHS.len() as f32);
            let (sin, cos) = angle.sin_cos();
            let speed = 0.35 + unit(8) * 0.35;
            let p = Puff {
                origin: [x + cos * 0.06, y, z + sin * 0.06],
                velocity: [cos * speed, 0.45 + unit(16) * 0.35, sin * speed],
                born: time,
                life: 0.45 + unit(24) * 0.3,
                size: 0.13 + unit(4) * 0.08,
                glyph: Self::GLYPHS[h as usize % Self::GLYPHS.len()] as u32,
                color,
            };
            end = end.max(time + f64::from(p.life));
            if self.particles.len() < Self::CAPACITY {
                self.particles.push(p);
            } else {
                self.particles[self.next] = p;
                self.next = (self.next + 1) % Self::CAPACITY;
            }
        }
        self.end = Some(end);
        (self.particles.len(), end)
    }

    pub fn cards(&self, time: f64, out: &mut [GrassBlade]) -> usize {
        let mut n = 0;
        for p in &self.particles {
            let t = (time - p.born) as f32;
            if !(t >= 0. && t < p.life) {
                continue;
            }
            let k = t / p.life;
            let height = p.size * (1. - k * k);
            if height <= 0.015 {
                continue;
            }
            let Some(card) = out.get_mut(n) else { break };
            let spread = (1. - (-3. * t).exp()) / 3.;
            let [x, y, z] = p.origin;
            let [vx, vy, vz] = p.velocity;
            *card = GrassBlade {
                root: [
                    x + vx * spread,
                    y.max(y + (vy * t - 0.9 * t * t)) - height * 0.3,
                    z + vz * spread,
                ],
                height,
                color: p.color,
                glyph: p.glyph,
            };
            n += 1;
        }
        n
    }
}

#[test]
fn footsteps_expire_and_only_the_latest_sixty_four_remain() {
    let mut dust = Dust::default();
    let mut cards = [GrassBlade {
        root: [0.; 3],
        height: 0.,
        color: 0,
        glyph: 0,
    }; Dust::CAPACITY];
    assert_eq!(dust.cards(0., &mut cards), 0);
    let mut end = 0.;
    for i in 0..65 {
        (_, end) = dust.spawn([0.; 3], i, 1.);
    }
    assert_eq!(dust.cards(0., &mut cards), 0);
    assert_eq!(dust.cards(1., &mut cards), Dust::CAPACITY);
    assert!(
        cards
            .iter()
            .all(|c| c.color > 0 && c.height < 0.25 && Dust::GLYPHS.contains(&(c.glyph as u8)))
    );
    assert_eq!(cards.iter().filter(|c| c.color == 64).count(), 6);
    assert_eq!(dust.cards(end, &mut cards), 0);
}
