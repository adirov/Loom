use super::{
    BodyDef, BodyType, Fields, Geometry, InstanceId, ShapeDef, Sides, Simulation, Simulations, V2,
    World,
};
use loom_scene_2d::{Options, Physics, Shape, Tiles};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq, Default)]
pub(in crate::display::scene) struct Material {
    pub(in crate::display::scene) friction: f32,
    pub(in crate::display::scene) collide: bool,
    sides: Sides,
}

impl Material {
    pub(in crate::display::scene) fn read(f: &Fields<'_>) -> Option<Self> {
        Some(Self {
            friction: super::number(f, "friction", 0.6, 0., 10.).ok()?,
            collide: super::flag(f, "collide", true).ok()?,
            sides: Sides::read(f).ok()?,
        })
    }
}

#[derive(Clone)]
pub(in crate::display::scene) struct MapSource {
    pub(in crate::display::scene) world: InstanceId,
    pub(in crate::display::scene) tiles: Arc<Mutex<Tiles>>,
    pub(in crate::display::scene) material: Material,
}

struct Space<'a> {
    world: &'a mut World,
    shape: ShapeDef,
    wake: bool,
}

impl Physics for Space<'_> {
    fn create_static(&mut self, [x, y]: [f32; 2], options: &Options) -> Option<i32> {
        self.shape.friction = options.friction;
        let id = self
            .world
            .create_body(&BodyDef::new(BodyType::Static, V2::new(x, y)));
        self.world.is_valid(id).then_some(id)
    }

    fn shape(&mut self, id: i32, shape: Shape) {
        let mut def = self.shape;
        let geometry = match shape {
            Shape::Box {
                center: [x, y],
                half: [half_width, half_height],
                one_way,
                trigger,
            } => {
                def.one_way = one_way;
                def.sensor = trigger.is_some();
                def.user_data = trigger.unwrap_or(0) as i32;
                Geometry::Box {
                    half_width,
                    half_height,
                    center: V2::new(x, y),
                    angle: 0.,
                    radius: 0.,
                }
            }
            Shape::Polygon { points, count } => Geometry::Polygon {
                points: points[..count as usize]
                    .iter()
                    .map(|&[x, y]| V2::new(x, y))
                    .collect(),
                radius: 0.,
            },
        };
        self.world.add_shape(id, &geometry, &def);
    }

    fn destroy(&mut self, id: i32) {
        self.world.destroy_body(id);
        self.wake = true;
    }

    fn wake_movers(&mut self) {
        self.wake = true;
    }
}

impl Simulation {
    fn update_tiles(&mut self, change: impl FnOnce(&mut Space<'_>)) {
        let mut space = Space {
            world: &mut self.world,
            shape: ShapeDef::default(),
            wake: false,
        };
        change(&mut space);
        if space.wake {
            for m in self
                .members
                .values()
                .filter(|m| m.body.kind != BodyType::Static)
            {
                self.world.wake(m.id);
            }
        }
    }

    pub(super) fn release_maps(&mut self) {
        while let Some(map) = self.maps.pop() {
            if let Ok(mut tiles) = map.lock() {
                self.update_tiles(|space| tiles.release(space));
            }
        }
    }
}

impl Simulations {
    pub(in crate::display::scene) fn sync_maps(&mut self, sources: &[MapSource]) {
        for (id, sim) in self.worlds.iter_mut() {
            if sim.maps.is_empty() {
                continue;
            }
            let same = sim.maps.iter().map(Arc::as_ptr).eq(sources
                .iter()
                .filter(|s| s.world == *id)
                .map(|s| Arc::as_ptr(&s.tiles)));
            if !same {
                sim.release_maps();
                self.changed = true;
            }
        }
        for source in sources {
            if let Ok(mut tiles) = source.tiles.lock() {
                self.edit_map(source, &mut tiles);
                let Some(sim) = self.worlds.get_mut(&source.world) else {
                    continue;
                };
                if !sim.maps.iter().any(|map| Arc::ptr_eq(map, &source.tiles)) {
                    sim.maps.push(source.tiles.clone());
                }
            }
        }
    }

    pub(in crate::display::scene) fn edit_map(&mut self, source: &MapSource, tiles: &mut Tiles) {
        if let Some(sim) = self.worlds.get_mut(&source.world) {
            let scale = sim.config.scale;
            let (category, mask) = source.material.sides.bits(&mut sim.names);
            sim.update_tiles(|space| {
                space.shape.category = category;
                space.shape.mask = mask;
                tiles.rebuild(scale, space);
            });
        }
    }
}
