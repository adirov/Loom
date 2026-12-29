use crate::{Model, Player, Scratch};
use loom_scene_3d::{Bounds, Id, ModelPoses};
use loom_terrain_particles::rig_math::Mat4;
use std::collections::HashMap;

struct Instance<'a> {
    asset: u32,
    model: &'a Model<'a>,
    player: Player,
    skin: Vec<Mat4>,
    bounds: Option<Bounds>,
}

#[derive(Default)]
pub struct Poses<'a> {
    instances: HashMap<Id, Instance<'a>>,
    scratch: Scratch,
}

impl<'a> Poses<'a> {
    pub fn bind(&mut self, id: Id, asset: u32, model: &'a Model<'a>) -> &mut Player {
        let instance = Instance {
            asset,
            model,
            player: Player::new(model),
            skin: vec![[[0.; 4]; 4]; model.bind().len()],
            bounds: None,
        };
        &mut self
            .instances
            .entry(id)
            .insert_entry(instance)
            .into_mut()
            .player
    }

    pub fn remove(&mut self, id: Id) {
        self.instances.remove(&id);
    }

    pub fn player(&mut self, id: Id) -> Option<&mut Player> {
        Some(&mut self.instances.get_mut(&id)?.player)
    }

    pub fn skin(&self, id: Id) -> Option<&[Mat4]> {
        Some(&self.instances.get(&id)?.skin)
    }
}

impl ModelPoses for Poses<'_> {
    fn evaluate(&mut self, dt: f32, models: &[(Id, u32)], changes: &mut Vec<(Id, Bounds)>) {
        for &(id, asset) in models {
            let Some(instance) = self.instances.get_mut(&id).filter(|v| v.asset == asset) else {
                continue;
            };
            let Instance {
                model,
                player,
                skin,
                bounds,
                ..
            } = instance;
            player.advance(*model, dt);
            if !player.is_dirty() {
                continue;
            }
            player.evaluate(model, &mut self.scratch, skin);
            if let Some(next) = model.posed_bounds(skin, |_| false) {
                if *bounds != Some(next) {
                    changes.push((id, next));
                    *bounds = Some(next);
                }
            }
        }
    }
}
