use crate::*;

pub enum Command<'a> {
    Sprite(SpriteCommand<'a>),
    Camera(Option<CameraOptions<'a>>),
    Shake(f32),
    Tile {
        map: usize,
        point: Point,
        layer: Option<&'a str>,
        gid: u32,
    },
    Burst {
        at: [f32; 2],
        count: usize,
        power: f32,
        palette: &'a [u32],
    },
    Confetti(usize),
}
pub struct FrameInput {
    pub size: Point,
    pub world_size: Option<Point>,
    pub device_scale: f64,
    pub physics_scale: f32,
    pub target: Option<Point>,
    pub velocity: [f32; 2],
    pub gravity: [f32; 2],
    pub bounds: bool,
    pub paused: bool,
    pub dt: f64,
    pub alpha: f32,
    pub trust: Trust,
    pub seed: u64,
    pub particle_budget: Option<usize>,
    pub other_particles: usize,
    pub sprite_events: bool,
    pub sprite_ends: bool,
}
pub struct Snapshot<'a> {
    pub sprites: &'a SpriteFrame,
    pub camera: Option<CameraView>,
    pub tiles: &'a [(usize, Action)],
    pub particles: &'a [Sample],
    pub pending_chunks: bool,
}
pub struct Scene {
    pub sprites: Sprites,
    pub camera: CameraState,
    maps: Vec<Option<Tiles>>,
    paths: Paths,
    pub particles: Particles,
    rng: u64,
    tile_actions: Vec<(usize, Action)>,
    samples: Vec<Sample>,
    sampled_particles_id: u64,
    sampled_particles_version: u64,
}
impl Default for Scene {
    fn default() -> Self {
        let particles = Particles::default();
        let sampled_particles_id = particles.id();
        let sampled_particles_version = particles.version();
        Self {
            sprites: Sprites::default(),
            camera: CameraState::default(),
            maps: Vec::new(),
            paths: Paths::default(),
            particles,
            rng: 1,
            tile_actions: Vec::new(),
            samples: Vec::new(),
            sampled_particles_id,
            sampled_particles_version,
        }
    }
}
impl Scene {
    pub fn seed(&mut self, seed: u64) {
        self.rng = seed
    }
    pub fn add_map(&mut self, t: Tiles) -> usize {
        let id = self.maps.len();
        self.maps.push(Some(t));
        id
    }
    pub fn map(&self, id: usize) -> Option<&Tiles> {
        self.maps.get(id)?.as_ref()
    }
    pub fn tile(&self, point: Point, layer: Option<&str>) -> Option<(usize, u32)> {
        self.maps
            .iter()
            .enumerate()
            .find_map(|(i, m)| Some((i, m.as_ref()?.tile(point, layer)?)))
    }
    pub fn objects<'a>(
        &'a self,
        kind: Option<&'a str>,
    ) -> impl Iterator<Item = (&'a crate::game::MapObject, Rect)> + 'a {
        self.maps
            .iter()
            .flatten()
            .flat_map(move |m| m.objects(kind))
            .take(crate::game::MAX_OBJECTS)
    }
    pub fn path(&mut self, a: Point, b: Point, diagonal: bool, trust: Trust) -> Option<&[Point]> {
        let first = self.maps.iter().position(Option::is_some)?;
        let i = self
            .maps
            .iter()
            .position(|m| {
                m.as_ref()
                    .is_some_and(|t| t.map().layers.iter().any(|l| l.collides))
            })
            .unwrap_or(first);
        self.paths
            .in_map(self.maps[i].as_mut()?, a, b, diagonal, trust)
    }
    pub fn remove_map(&mut self, id: usize, world: &mut impl Physics) {
        if let Some(mut m) = self.maps.get_mut(id).and_then(Option::take) {
            m.release(world)
        }
    }
    pub fn frame<'a>(
        &'a mut self,
        commands: &[Command],
        input: &FrameInput,
        world: &mut impl Physics,
    ) -> Snapshot<'a> {
        let limit = particle_limit(input.trust, input.particle_budget).saturating_sub(
            if input.particle_budget.is_some() {
                input.other_particles
            } else {
                0
            },
        );
        let rng = &mut self.rng;
        let mut random = || particle_random(rng);
        for cmd in commands {
            match cmd {
                Command::Sprite(_) => (),
                Command::Camera(options) => self.camera.configure(
                    options.clone(),
                    input.world_size,
                    input.size,
                    input.seed,
                    input.paused,
                    input.target,
                ),
                Command::Shake(amount) => self.camera.shake(*amount),
                Command::Tile {
                    map,
                    point,
                    layer,
                    gid,
                } => {
                    if let Some(Some(t)) = self.maps.get_mut(*map) {
                        t.edit(*point, *layer, *gid);
                    }
                }
                Command::Burst {
                    at,
                    count,
                    power,
                    palette,
                } => self.particles.spawn(
                    (*count).clamp(1, 6000),
                    limit,
                    palette,
                    &mut random,
                    |_, r| burst(at[0], at[1], burst_power(Some(*power as f64)), r),
                ),
                Command::Confetti(count) => self.particles.spawn(
                    (*count).clamp(1, 6000),
                    limit,
                    &[],
                    &mut random,
                    |_, r| confetti(input.size[0] as f32, r),
                ),
            }
        }
        let dt = if input.paused { 0. } else { input.dt };
        let mut resampled = false;
        if dt > 0. {
            self.camera
                .step(dt as f32, input.size, input.target, input.velocity);
            if !self.particles.items().is_empty() {
                self.particles.step_and_sample(
                    dt as f32,
                    input.gravity,
                    input.bounds.then_some(input.size[1] as f32),
                    &mut self.samples,
                );
                resampled = true;
            }
        }
        let camera = self
            .camera
            .show(input.alpha, input.size, input.target, input.device_scale);
        let visible = camera.map_or([0., 0., input.size[0], input.size[1]], CameraView::visible);
        self.tile_actions.clear();
        let mut pending_chunks = false;
        for (i, m) in self.maps.iter_mut().enumerate() {
            if let Some(m) = m {
                m.rebuild(input.physics_scale, world);
                self.tile_actions
                    .extend(m.cull(visible, input.trust).iter().map(|a| (i, *a)));
                pending_chunks |= m.pending();
            }
        }
        let sprites = self.sprites.frame_iter(
            commands.iter().filter_map(|c| {
                if let Command::Sprite(s) = c {
                    Some(*s)
                } else {
                    None
                }
            }),
            dt,
            input.sprite_events,
            input.sprite_ends,
        );
        let pid = self.particles.id();
        let pver = self.particles.version();
        if !resampled
            && (self.sampled_particles_id != pid || self.sampled_particles_version != pver)
        {
            self.samples.clear();
            self.samples
                .extend(self.particles.items().iter().map(Particle::sample));
        }
        self.sampled_particles_id = pid;
        self.sampled_particles_version = pver;
        Snapshot {
            sprites,
            camera,
            tiles: &self.tile_actions,
            particles: &self.samples,
            pending_chunks,
        }
    }
}
