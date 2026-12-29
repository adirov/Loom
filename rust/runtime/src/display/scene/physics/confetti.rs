use super::super::{Affine, Effect, MAX_LAYERS, Pen, Shell, Step};
use super::{Config, Frame, InstanceId, Simulations, Trust};
use crate::{display::Theme, model::Value, values::Values};
use loom_scene_2d::{
    Particles, burst, burst_power, confetti, emission_count, palette, particle_limit,
    particle_point, particle_random,
};

struct Emission {
    at: Option<[f32; 2]>,
    count: usize,
    power: f32,
    colors: Vec<String>,
}

pub(super) struct Confetti {
    pub(super) label: Option<u32>,
    particles: Particles,
    pending: Vec<Emission>,
    limit: usize,
    pub(super) seed: u64,
}

impl Confetti {
    pub(super) fn new(trust: Trust, seed: u64) -> Self {
        let access = match trust {
            Trust::App => loom_scene_2d::Trust::App,
            Trust::User => loom_scene_2d::Trust::User,
            Trust::Untrusted => loom_scene_2d::Trust::Untrusted,
        };
        Self {
            label: None,
            particles: Particles::default(),
            pending: vec![],
            limit: particle_limit(access, None),
            seed: seed.max(1),
        }
    }

    pub(super) fn active(&self) -> bool {
        !self.particles.items().is_empty() || !self.pending.is_empty()
    }

    pub(super) fn step(&mut self, dt: f32, cfg: &Config, height: f64) {
        if !self.particles.items().is_empty() {
            self.particles.step(
                dt,
                [cfg.gravity.x, cfg.gravity.y],
                cfg.bounds.then_some(height as f32),
            );
        }
    }

    pub(super) fn emit(&mut self, is_burst: bool, args: &[Value], values: Values<'_>) {
        if self.pending.len() >= 64 || self.particles.items().len() >= self.limit {
            return;
        }
        let number = |i: usize| args.get(i).and_then(|&n| values.double(n));
        let mut colors = vec![];
        let at = if is_burst {
            let (Some(x), Some(y)) = (particle_point(number(0)), particle_point(number(1))) else {
                return;
            };
            if let Some(&Value::List(range)) = args.get(4)
                && let Ok(list) = values.list(range)
            {
                for &value in list.iter().take(8) {
                    if let Value::String(id) = value
                        && let Ok(name) = values.string(id)
                        && name.len() <= 200
                    {
                        colors.push(name.to_owned());
                    }
                }
            }
            Some([x, y])
        } else {
            None
        };
        self.pending.push(Emission {
            at,
            count: emission_count(number(if is_burst { 2 } else { 0 }), is_burst),
            power: burst_power(number(3)),
            colors,
        });
    }
}

impl super::super::Scene {
    pub fn confetti(&self, instance: InstanceId) -> Option<(usize, Vec<u32>)> {
        let sims = self.simulations.lock().ok()?;
        let count = sims.worlds.values().map(|s| s.confetti.particles.items().len()).sum();
        let particles = sims.worlds.get(&instance)?.confetti.particles.items();
        Some((count, particles.iter().map(|p| p.sample().rgb).collect()))
    }
}

impl Simulations {
    pub(in crate::display::scene) fn name_container(&mut self, id: InstanceId, label: u32) {
        if let Some(sim) = self.worlds.get_mut(&id) {
            sim.confetti.label = super::name(label);
        }
    }

    pub(in crate::display::scene) fn paint_confetti(
        &mut self,
        id: InstanceId,
        frame: Frame,
        theme: &Theme,
        pen: &mut Pen<'_>,
    ) {
        let Some(sim) = self.worlds.get_mut(&id) else {
            return;
        };
        let fx = &mut sim.confetti;
        if !fx.active() {
            return;
        }
        for e in fx.pending.drain(..) {
            let colors = e
                .colors
                .iter()
                .map(|name| theme.resolve_color(name).map(|[r, g, b, _]| [r, g, b]))
                .collect::<Vec<_>>();
            fx.particles.spawn(
                e.count,
                fx.limit,
                &palette(&colors),
                &mut || particle_random(&mut fx.seed),
                |_, r| match e.at {
                    Some([x, y]) => burst(x, y, e.power, r),
                    None => confetti(frame.width as f32, r),
                },
            );
        }
        if fx.particles.items().is_empty() || pen.into.commands.len() >= MAX_LAYERS { return; }
        let clip = pen.level();
        pen.open(Effect::Clip(Shell { frame, radii: [0.; 4], smooth: false }));
        for particle in fx.particles.items() {
            if pen.into.commands.len().saturating_add(3) > MAX_LAYERS {
                break;
            }
            let sample = particle.sample();
            let [a, b, c, d] = sample.axes.map(f64::from);
            let [x, y] = sample.p.map(f64::from);
            let [_, r, g, blue] = sample.rgb.to_be_bytes();
            let mut color = [r, g, blue, 255].map(|v| f64::from(v) / 255.);
            color[3] = f64::from(sample.alpha);
            let center = [x + frame.x, y + frame.y];
            let pose = Affine {
                a,
                b,
                c,
                d,
                tx: center[0],
                ty: center[1],
            };
            let radii = [if sample.shape == 0 { 1. } else { 0.12 }; 4];
            let shell = Shell {
                frame: Frame {
                    x: -1.,
                    y: -1.,
                    width: 2.,
                    height: 2.,
                },
                radii,
                smooth: false,
            };
            let above = pen.level();
            pen.open(Effect::Transform(pose));
            pen.put(Step::Fill { shell, color });
            pen.close(above);
        }
        pen.close(clip);
    }
}
