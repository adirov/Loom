use super::*;
use loom_raster_3d::Light;
pub type GlyphMask = fn(char, [usize; 2], bool) -> Option<Vec<u8>>;

struct Playback {
    asset: u32,
    spec: Play,
    player: Option<Box<dyn ModelPlayer>>,
}

struct Posing<'a, P> {
    external: &'a mut P,
    changes: &'a [(Id, Bounds)],
}

impl<P: ModelPoses> ModelPoses for Posing<'_, P> {
    fn evaluate(&mut self, dt: f32, models: &[(Id, u32)], changes: &mut Vec<(Id, Bounds)>) {
        self.external.evaluate(dt, models, changes);
        changes.extend_from_slice(self.changes);
    }
}

pub struct Driver {
    playing: std::collections::HashMap<u64, Playback>,
    pose_changes: Vec<(Id, Bounds)>,
    pub scene: Scene,
    pub(crate) ascii: Option<AsciiStyle>,
    pub(crate) ascii_nodes: std::collections::HashMap<u64, document::AsciiNode>,
    pub(crate) deformables: document::soft_scene::Deformables,
    pub(crate) materials: std::collections::HashMap<u64, document::material::MaterialProgram>,
    pub glyphs_available: bool,
    pub native_surface: bool,
    pub glyph_mask: Option<GlyphMask>,
    pub(crate) glyphs: Vec<char>,
    pub(crate) grass: document::glyphs::Grass,
    pub(crate) lettering: std::collections::HashMap<u64, loom_raster_3d::GlyphMaterial>,
    pub(crate) masked: Vec<char>,
    pub raster_size: Option<[usize; 2]>,
    pub(crate) sprites: std::collections::HashMap<u64, document::shaders::Sprites>,
    pub(crate) clouds: std::collections::HashMap<u64, document::particles::Cloud>,
    trust: Trust,
    pub(crate) resources: std::collections::HashMap<u32, std::sync::Arc<ModelResource>>,
    pub camera: GameCamera,
    pub config: Config,
    pub budget: TickBudget,
    pub pointer: Pointer,
    pub(crate) view: Option<(Projection, [f64; 2])>,
    panels: PagePanels,
    pub navigation: Navigation,
    walks: Vec<Walk>,
    pub phases: Phases,
    pub(crate) picture: crate::raster::Picture,
    pub time: f64,
    pub paused: bool,
    pub ticking: bool,
    pub wind: V,
    pub shadows: bool,
    pub shadow_strength: f32,
    pub shadow_ambient: f32,
    pub(crate) follow_instance: Option<(Option<u64>, V, f32)>,
    last_tick: f64,
    limit: f64,
}
pub struct Frame<'a> {
    pub snapshot: Snapshot<'a>,
    pub projection: Projection,
    pub light: &'a Light,
    pub picture: &'a loom_raster_3d::Scene,
    pub ascii: Option<AsciiFrame<'a>>,
    pub glyph_scalars: &'a [char],
    pub tick: Option<f64>,
    pub lively: bool,
    pub reads_time: bool,
    pub panels: &'a [PanelView],
}
pub struct AsciiFrame<'a> {
    pub style: &'a AsciiStyle,
    pub grid: loom_ascii_3d::Grid,
    pub rects: Vec<[f32; 4]>,
    pub level: usize,
    pub fog: u32,
}

impl Driver {
    pub(crate) fn play(&mut self, key: u64, request: Option<(u32, Play)>) {
        let Some((asset, spec)) = request else {
            if self.playing.remove(&key).is_some() { self.picture.changed_material.push(key); }
            return;
        };
        if let Some(current) = self.playing.get_mut(&key).filter(|p| p.asset == asset) {
            if current.spec != spec {
                current.spec = spec;
                if let Some(player) = &mut current.player { player.configure(&current.spec); }
            }
        } else {
            self.playing.insert(key, Playback { asset, spec, player: None });
        }
    }

    pub(crate) fn retain_players(&mut self, keep: impl Fn(&u64) -> bool) {
        self.playing.retain(|k, _| keep(k));
    }

    pub const MAX_SCENES: usize = 4;
    pub fn new(trust: Trust) -> Self {
        Self {
            playing: Default::default(),
            pose_changes: Vec::new(),
            deformables: Default::default(),
            materials: Default::default(),
            sprites: Default::default(),
            ascii: None,
            ascii_nodes: Default::default(),
            glyphs_available: true,
            native_surface: false,
            glyph_mask: None,
            glyphs: Vec::new(),
            grass: Default::default(),
            lettering: Default::default(),
            masked: Vec::new(),
            raster_size: None,
            clouds: Default::default(),
            scene: Scene::new(trust),
            trust,
            resources: Default::default(),
            camera: GameCamera::default(),
            config: Config::default(),
            budget: TickBudget::new(trust, f64::NAN),
            pointer: Pointer::default(),
            view: None,
            panels: PagePanels::new(trust),
            navigation: Navigation::default(),
            walks: Vec::new(),
            phases: Phases::default(),
            picture: crate::raster::Picture::new(trust),
            time: 0.,
            paused: false,
            ticking: true,
            wind: [0.; 3],
            shadows: true,
            shadow_strength: 0.65,
            shadow_ambient: 1.,
            follow_instance: None,
            last_tick: 0.,
            limit: trust.limits().ticks as f64,
        }
    }
    pub fn texture(&mut self, name: &str, texture: Option<&loom_raster_3d::Texture>) {
        self.picture.texture(name, texture)
    }
    pub fn model_asset(
        &mut self,
        id: u32,
        asset: Option<ModelAsset<'_>>,
    ) -> Result<(), loom_raster_3d::Error> {
        let resource = asset
            .map(|a| ModelResource::prepare(a, self.trust))
            .transpose()?;
        self.model_resource(id, resource)
    }
    pub fn model_resource(
        &mut self,
        id: u32,
        resource: Option<std::sync::Arc<ModelResource>>,
    ) -> Result<(), loom_raster_3d::Error> {
        if resource.as_ref().is_some_and(|r| r.trust != self.trust) {
            return Err(loom_raster_3d::Error::Limit);
        }
        if let (Some(current), Some(new)) = (self.resources.get(&id), resource.as_ref()) {
            if std::sync::Arc::ptr_eq(current, new) {
                return Ok(());
            }
        }
        for track in self.playing.values_mut().filter(|track| track.asset == id) {
            track.player = None;
        }
        self.picture.model(id, resource.as_deref());
        self.scene
            .install_bounds(id, resource.as_ref().and_then(|r| r.bounds));
        if let Some(r) = resource {
            self.resources.insert(id, r);
        } else {
            self.resources.remove(&id);
        }
        Ok(())
    }
    pub fn mesh(&mut self, id: u32, asset: Option<&loom_raster_3d::Mesh>) -> bool {
        self.picture.mesh(id, asset)
    }
    pub fn listener(&self) -> Option<([V; 3], bool)> {
        let (projection, _) = self.view?;
        let eye = self.picture.scene.view.eye;
        let forward = cross(projection.up, projection.right);
        let up = if forward[1].abs() > 0.999 { [0., 0., -1.] } else { [0., 1., 0.] };
        let axes = [eye, forward, up];
        axes.iter().flatten().all(|v| v.is_finite()).then_some((axes, self.paused))
    }

    pub fn sound_position(&self, identity: u64) -> Option<V> {
        let snapshot = self.scene.snapshot();
        let point = xyz(snapshot.get(snapshot.authored(identity)?)?.world[3]);
        point.iter().all(|v| v.is_finite()).then_some(point)
    }

    pub fn fixed_navigation(&mut self, h: f32, physics: &mut impl Physics) {
        self.walks.clear();
        self.navigation
            .step(h, physics.characters(), &mut self.walks);
        if !self.walks.is_empty() {
            physics.walk(&self.walks);
        }
    }
    pub fn panel_pictures(&mut self, pictures: &[(Id, Option<&loom_raster_3d::Texture>)]) {
        for &(id, picture) in pictures {
            if self.scene.is_panel(id) {
                self.panels.install(id, picture);
            }
        }
    }
    pub fn frame(
        &mut self,
        elapsed: f64,
        size: [f32; 2],
        commands: &[Command],
        physics: &mut impl Physics,
        poses: &mut impl ModelPoses,
    ) -> Frame<'_> {
        self.frame_layout(None, elapsed, size, commands, physics, poses)
    }
    pub(crate) fn frame_layout(
        &mut self,
        layout: Option<&loom_runtime::layout::page::PageLayout>,
        elapsed: f64,
        size: [f32; 2],
        commands: &[Command],
        physics: &mut impl Physics,
        poses: &mut impl ModelPoses,
    ) -> Frame<'_> {
        let step = if self.paused || !elapsed.is_finite() {
            0.
        } else {
            elapsed.clamp(0., 0.1)
        };
        self.walks.clear();
        for command in commands {
            if let Command::Game(game) = *command {
                match game {
                    GameCommand::Shake(amount) => self.camera.shake(amount),
                    GameCommand::SetCamera(camera) => self.camera.override_view = camera,
                    GameCommand::Navigate {
                        body,
                        target,
                        speed,
                    } => {
                        self.scene.update_navigation(&mut self.navigation);
                        if let Some((_, from)) = physics.characters().iter().find(|c| c.0 == body) {
                            if let Some(walk) = self.navigation.navigate(body, *from, target, speed)
                            {
                                self.walks.push(walk);
                            }
                        }
                    }
                }
            }
        }
        if !self.walks.is_empty() {
            physics.walk(&self.walks);
        }
        self.time += step;
        self.pose_changes.clear();
        let mut animating = false;
        for (&key, track) in &mut self.playing {
            let Some(id) = self.scene.authored(key) else { continue };
            if track.player.is_none() {
                let Some(rig) = self.resources.get(&track.asset).and_then(|r| r.animation.clone()) else { continue };
                let mut player = rig.player();
                player.configure(&track.spec);
                track.player = Some(player);
            }
            if let Some(player) = &mut track.player {
                if let Some(bounds) = player.advance(step as f32) {
                    self.pose_changes.push((id, bounds));
                }
                animating |= player.moving();
            }
        }
        let mut poses = Posing { external: poses, changes: &self.pose_changes };
        let snapshot = self.scene.evaluate(self.time, step as f32, commands, physics, &mut poses);
        let c = self.config.effective(60.);
        if let Some((key, offset, smoothing)) = self.follow_instance {
            let id = key.and_then(|k| snapshot.authored(k)).unwrap_or(Id {
                index: u32::MAX,
                generation: 0,
            });
            self.camera.follow = Some(Follow {
                id,
                offset,
                smoothing,
            });
        }
        let camera = self.camera.look(&snapshot, step, None);
        let projection = camera.project(size);
        self.view = Some((projection, size.map(f64::from)));
        self.phases
            .advance(self.time, self.wind, c.gust, c.atmosphere.velocity);
        if self.picture.scene.view.linear != c.linear {
            self.picture.changed_material.extend(self.picture.gloss.keys().copied());
            self.picture.scene.view.linear = c.linear;
        }
        self.picture.sync(&snapshot);
        for (&key, track) in &self.playing {
            if let Some(id) = snapshot.authored(key)
                && let Some(asset) = self.resources.get(&track.asset)
                && let Some(skin) = track.player.as_ref().and_then(|p| p.skin()) {
                self.picture.pose(id.index as usize, asset, skin);
            }
        }
        let deforming = self.deformables.paint(&snapshot, &mut self.picture, self.trust, step);
        let sprites_active = self.picture.animating_sprites(&snapshot);
        let picture = &mut self.picture.scene;
        let view = &mut picture.view;
        view.eye = camera.position;
        view.view_proj = projection.matrix;
        view.right = projection.right;
        view.up = projection.up;
        view.background = c.background;
        view.ascii = c.ascii && self.glyphs_available;
        view.vignette = c.vignette;
        view.clouds_moving = self.phases.moving;
        picture.detail.time = self.time;
        picture.detail.phases = loom_raster_3d::Phases {
            gust: self.phases.gust,
            wind: self.phases.wind,
            gust_turns: self.phases.turns,
            sway: self.phases.sway,
            direction: self.phases.direction,
        };
        picture.detail.frost = c.frost;
        picture.detail.wetness = c.wetness;
        let active = snapshot.lighting(&mut view.light, c.linear);
        c.atmosphere.configure(&mut view.light, &self.phases);
        view.light.strength = self.shadow_strength;
        view.light.shadow_ambient = self.shadow_ambient;
        view.light.fog = c.fog;
        view.light.fog_color = rgb(c.fog_color.unwrap_or(c.background));
        view.light.projection = (active && self.shadows)
            .then(|| projection.shadow(view.light.towards_sun.map(|x| -x), c.fog.map(|f| f[1])));
        let interval = [self.limit, c.tick_fps]
            .into_iter()
            .filter(|v| *v > 0.)
            .reduce(f64::min)
            .map_or(0., |r| 1. / r * 0.999);
        let elapsed = self.time - self.last_tick;
        let tick = if !self.paused && self.ticking && elapsed >= interval {
            self.last_tick = self.time;
            Some((elapsed.min(0.25) * 10000.).round() / 10000.)
        } else {
            None
        };
        self.grass.draw(&snapshot, &mut picture.detail);
        let had_glyphs = !picture.detail.glyphs.is_empty();
        picture.detail.glyphs.clear();
        if !self.materials.is_empty() || !self.lettering.is_empty() || had_glyphs {
            let viewport = self
                .raster_size
                .unwrap_or_else(|| size.map(|v| (v as usize).clamp(1, 1024)));
            for (item, slot) in picture.instances.iter_mut().zip(&self.picture.slots) {
                let Some(key) = snapshot.at(*slot).and_then(|(id, _)| snapshot.key(id)) else {
                    continue;
                };
                item.surface.glyph = self.lettering.get(&key).map(|spec| {
                    picture.detail.glyphs.push(spec.clone());
                    picture.detail.glyphs.len() - 1
                });
                if let Some(program) = self.materials.get(&key) {
                    item.surface.shader =
                        program.prepare(item.transform, &picture.view, viewport, size, self.time);
                }
            }
        }
        document::shaders::draw(&self.sprites, &snapshot, picture, size, self.raster_size);
        let particles_active = document::particles::draw(
            &self.clouds,
            &snapshot,
            picture,
            self.trust,
            self.wind.map(|v| v * self.phases.gust as f32),
        );
        if let Some(mask) = self.glyph_mask {
            document::particles::masks(&mut picture.detail, &self.glyphs, &mut self.masked, mask);
        }
        let ascii_moves = picture.view.ascii && self.ascii.as_ref().is_some_and(|style| {
            style.config.animates_without_nodes()
                || (style.config.animate && self.ascii_nodes.values().any(|n| matches!(n.style, 1 | 2)))
        });
        let animated_letters = !picture.view.linear && !picture.view.ascii && picture.detail.glyphs.iter().any(|g| g.live.rate > 0.);
        let lively = animating
            || animated_letters
            || ascii_moves
            || deforming
            || particles_active
            || snapshot.moving
            || snapshot.tweening
            || !self.camera.settled
            || sprites_active;
        let detail = &picture.detail;
        let reads_time = picture.view.light.clouds.is_some()
            || !detail.grass.is_empty()
            || !detail.particles.is_empty()
            || !detail.emitters.is_empty()
            || !self.sprites.is_empty()
            || animated_letters
            || self.materials.values().any(|program| program.reads_time());
        self.panels.compose(&snapshot, size, layout, picture);
        let ascii = self.ascii.as_ref().filter(|_| picture.view.ascii).and_then(|style| {
            let target = self.raster_size?;
            let scale = (target[0] as f32 / size[0]).min(target[1] as f32 / size[1]);
            let shadow = if picture.view.light.projection.is_some() { 4 << 20 } else { 0 };
            let available = self.trust.limits().texture_bytes.checked_sub(shadow)?;
            let frame = target[0].checked_mul(target[1])?.checked_mul(4)?;
            let grid = if self.native_surface {
                let budget = available.saturating_sub(frame.checked_mul(3)?).max(1 << 20);
                loom_ascii_3d::Grid::surface(target, scale, &style.config, budget, 14)?
            } else {
                loom_ascii_3d::Grid::desktop(target, scale, &style.config, available.checked_sub(frame)?)?
            };
            let camera = picture.view.view_proj;
            picture.view.view_proj = multiply(grid.projection(target), camera);
            picture.ascii_sets = Default::default();
            let mut rects = Vec::new();
            let mut level = 2;
            for (item, slot) in picture.instances.iter_mut().zip(&self.picture.slots) {
                let surface = &mut item.surface;
                surface.ascii_style = 0;
                surface.ascii_set = 0;
                if self.ascii_nodes.is_empty() {
                    continue;
                }
                let Some((id, placed)) = snapshot.at(*slot) else { continue };
                let Some(node) = snapshot.key(id).and_then(|key| self.ascii_nodes.get(&key)) else { continue };
                surface.ascii_style = node.style;
                surface.ascii_set = picture.ascii_sets.index_node(node.settings, node.tint);
                if node.style >= 6 && rects.len() < 32 && placed.shown
                    && let Some(bounds) = placed.bounds
                    && let Some(rect) = loom_ascii_3d::Grid::detail_rect(&camera, bounds.lo, bounds.hi)
                {
                    rects.push(rect);
                    level = level.max(node.settings[3] as usize);
                }
            }
            Some(AsciiFrame { style, grid, rects, level, fog: c.fog_color.unwrap_or(c.background) })
        });
        Frame {
            ascii,
            glyph_scalars: &self.glyphs,
            panels: &self.panels.views,
            snapshot,
            light: &picture.view.light,
            picture,
            projection,
            tick,
            lively,
            reads_time,
        }
    }
}
