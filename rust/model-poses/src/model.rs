use crate::{Player, Scratch};
use loom_scene_3d::{AnimationSource, AssetError, ModelBuilder, ModelPlayer, ModelResource, Play, Rest};
use std::sync::Arc;
use crate::bones::{Bones, BoundPart, Reaches};
use crate::bounds::{Bounds, Ext, high, magnitude};
use crate::clip::Clip;
use crate::morph::{Layout, Morph, Reach};
use loom_model_payload::{self as payload, Error, clip_key};
use loom_scene_3d::{ModelAsset, Submesh, Trust};
use loom_terrain_particles::rig::LocalPose;
use loom_terrain_particles::rig_math::{Mat4, Vec3, dot, sub, translation};
use loom_terrain_particles::skeleton::Skeleton;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

pub const FARTHEST_POSITION: f32 = 1e9;

pub struct Model<'a> {
    asset: ModelAsset<'a>,
    morphs: Vec<Option<Morph>>,
    clips: Vec<Clip>,
    clip_names: HashMap<String, usize>,
    bones: Bones,
    pub(crate) layout: Layout,
    bind_bounds: Bounds,
    bounds: Bounds,
}

impl<'a> Model<'a> {
    pub fn new(model: &payload::Model<'a>, trust: Trust) -> Result<Self, Error> {
        let too_far = |v: f32| v.abs() > FARTHEST_POSITION;
        if model
            .meshes()
            .iter()
            .any(|mesh| mesh.positions.floats().any(too_far))
        {
            return Err(Error::LimitExceeded);
        }
        let joints = model.joints();
        let transforms: Vec<[f32; 26]> = joints
            .iter()
            .map(|joint| joint.transform.rows()[0].map(f32::from_le_bytes))
            .collect();
        let bind = transforms
            .iter()
            .map(|t| LocalPose {
                translation: std::array::from_fn(|i| t[i]),
                rotation: std::array::from_fn(|i| t[3 + i]),
                scale: std::array::from_fn(|i| t[7 + i]),
            })
            .collect();
        let inverse_bind = transforms
            .iter()
            .map(|t| {
                std::array::from_fn(|column| std::array::from_fn(|row| t[10 + column * 4 + row]))
            })
            .collect();
        let reaches = Reach::all(model);
        let asset = ModelAsset::prepare_with_bounds(model, trust, |mesh, i, p| {
            reaches[mesh]
                .as_ref()
                .map_or(Bounds { lo: p, hi: p }, |reach| reach.around(i, p))
        })?;
        let mut parts = Vec::new();
        for (i, submesh) in asset.meshes.iter().enumerate() {
            if submesh.joints.is_empty() {
                parts.push(BoundPart::new(i, None, submesh.bounds));
                continue;
            }
            let ranks = submesh.rank_bounds();
            for joint in 0..joints.len() {
                let rank = asset.skeleton().subtree(joint).start;
                if let Some(&Some(bounds)) = ranks.get(rank) {
                    parts.push(BoundPart::new(i, Some(joint), bounds));
                }
            }
        }
        let bind_bounds = asset.bounds.unwrap_or(Bounds::EMPTY);
        let mut result = Self {
            asset,
            morphs: model.meshes().iter().map(Morph::new).collect(),
            clips: Vec::with_capacity(model.clips().len()),
            clip_names: HashMap::new(),
            bones: Bones::new(bind, inverse_bind, parts).ok_or(Error::Malformed)?,
            layout: Layout::new(model.meshes(), joints.len()),
            bind_bounds,
            bounds: bind_bounds,
        };
        result.add_clips(model);
        if !joints.is_empty() && !result.clips.is_empty() {
            result.bounds = result.animated_bounds(&reaches);
        }
        Ok(result)
    }

    fn add_clips(&mut self, model: &payload::Model<'_>) {
        let morphs: HashMap<_, _> = model
            .morph_clips()
            .iter()
            .map(|clip| (clip_key(clip.name), clip))
            .collect();
        let with_joints: HashSet<_> = model
            .clips()
            .iter()
            .map(|clip| clip_key(clip.name))
            .collect();
        let named = model.clips().iter().map(|clip| {
            let key = clip_key(clip.name);
            let morph = morphs.get(&key).copied();
            (key, Clip::new(Some(clip), morph))
        });
        let others = model
            .morph_clips()
            .iter()
            .map(|clip| (clip_key(clip.name), clip))
            .filter(|(key, _)| !with_joints.contains(key))
            .map(|(key, clip)| (key, Clip::new(None, Some(clip))));
        for (key, clip) in named.chain(others) {
            self.clip_names.insert(key.into_owned(), self.clips.len());
            self.clips.push(clip);
        }
    }

    pub fn asset(&self) -> &ModelAsset<'a> {
        &self.asset
    }

    pub fn morph(&self, mesh: usize) -> Option<&Morph> {
        self.morphs.get(mesh)?.as_ref()
    }

    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    pub fn clip(&self, name: &str) -> Option<usize> {
        self.clip_names.get(&*clip_key(name)).copied()
    }

    pub fn joint(&self, name: &str) -> Option<usize> {
        self.asset.joint(name)
    }

    pub fn bind(&self) -> &[LocalPose] {
        self.bones.bind()
    }

    pub fn skeleton(&self) -> &Skeleton {
        self.asset.skeleton()
    }

    pub fn bind_bounds(&self) -> Bounds {
        self.bind_bounds
    }

    pub fn bounds(&self) -> Bounds {
        self.bounds
    }

    pub(crate) fn subtree(&self, joint: usize) -> Range<usize> {
        if joint < self.bind().len() {
            self.skeleton().subtree(joint)
        } else {
            0..0
        }
    }

    pub(crate) fn rank(&self, joint: usize) -> usize {
        self.skeleton().subtree(joint).start
    }

    pub fn compose(&self, local: &[LocalPose], global: &mut [Mat4]) {
        self.skeleton().compose(0..self.bind().len(), local, global);
    }

    pub fn skin(&self, global: &[Mat4], skin: &mut [Mat4]) {
        self.bones.skin(global, skin);
    }

    pub fn posed_bounds(&self, skin: &[Mat4], hidden: impl Fn(usize) -> bool) -> Option<Bounds> {
        self.bones.posed_bounds(skin, hidden)
    }

    fn animated_bounds(&self, reaches: &[Option<Reach>]) -> Bounds {
        let count = self.bind().len();
        let mut global = vec![[[0.0; 4]; 4]; count];
        self.compose(self.bind(), &mut global);
        let mut skin = SkinBounds::new(&global);
        for (submesh, reach) in self
            .asset
            .meshes
            .iter()
            .zip(reaches)
            .filter(|(submesh, _)| !submesh.joints.is_empty())
        {
            skin.include(submesh, reach.as_ref());
        }
        self.bones.animated_bounds(
            self.skeleton(),
            self.clips.iter().map(|clip| (clip, clip.duration())),
            self.bind_bounds,
            skin.finish(),
        )
    }
}

pub struct SkinBounds {
    places: Vec<Vec3>,
    radii: Vec<f32>,
    least: f32,
    most: f32,
    card_reach: f32,
}

impl SkinBounds {
    pub fn new(global: &[Mat4]) -> Self {
        Self {
            places: global.iter().map(|m| translation(*m)).collect(),
            radii: vec![-1.; global.len()],
            least: 1.,
            most: 1.,
            card_reach: 0.,
        }
    }

    pub fn include(&mut self, submesh: &Submesh<'_>, reach: Option<&Reach>) {
        let (places, radii) = (&self.places, &mut self.radii);
        let (mut least, mut most, mut card_reach) = (self.least, self.most, self.card_reach);
        for (i, &position) in submesh.positions.iter().enumerate() {
            let [x, y, z, w] = submesh.weights[i];
            let sum = x + y + z + w;
            (least, most) = (least.min(sum), most.max(sum));
            if let Some(&card) = submesh.cards.get(i) {
                let [x, y] = [card, card >> 16].map(|v| f32::from(v as u16 as i16) / 1024.0);
                card_reach = card_reach.max((x * x + y * y).sqrt());
            }
            for (joint, weight) in submesh.joints[i * 4..][..4].iter().zip(submesh.weights[i]) {
                if weight > 0.0 {
                    let joint = usize::from(u16::from_le_bytes(*joint));
                    let far = match reach {
                        None => sub(position, places[joint]),
                        Some(reach) => {
                            let b = reach.around(i, position);
                            let size = |v| sub(v, places[joint]).map(magnitude);
                            high(size(b.lo), size(b.hi))
                        }
                    };
                    radii[joint] = radii[joint].max(dot(far, far));
                }
            }
        }

        (self.least, self.most, self.card_reach) = (least, most, card_reach);
    }

    pub fn finish(&mut self) -> Reaches<'_> {
        let radii = &mut self.radii;
        for radius in radii.iter_mut().filter(|radius| **radius > 0.0) {
            *radius = radius.sqrt();
        }

        Reaches {
            joints: radii,
            card: self.card_reach,
            least_weight: self.least,
            most_weight: self.most,
        }
    }
}

impl ModelBuilder for Model<'static> {
    fn build(payload: &payload::Model<'_>, trust: Trust) -> Result<Arc<ModelResource>, AssetError> {
        if payload.clips().is_empty() || payload.joints().is_empty() || payload.joints().len() > 256 || !payload.morph_clips().is_empty() {
            return Rest::build(payload, trust);
        }
        let Model { mut asset, morphs, clips, clip_names, bones, layout, bind_bounds, bounds } =
            Model::new(payload, trust).map_err(AssetError::Payload)?;
        let rig = Model {
            asset: asset.take_rig().map_err(AssetError::Payload)?,
            morphs, clips, clip_names, bones, layout, bind_bounds, bounds,
        };
        let mut resource = ModelResource::prepare(asset, trust).map_err(AssetError::Raster)?;
        let unique = Arc::get_mut(&mut resource).ok_or(AssetError::Missing)?;
        unique.animation = Some(Arc::new(rig));
        Ok(resource)
    }
}

struct Playback {
    model: Arc<Model<'static>>,
    player: Player,
    scratch: Scratch,
    skin: Option<Arc<[Mat4]>>,
}

impl AnimationSource for Model<'static> {
    fn player(self: Arc<Self>) -> Box<dyn ModelPlayer> {
        Box::new(Playback {
            player: Player::new(&self),
            model: self,
            scratch: Scratch::default(),
            skin: None,
        })
    }
}

impl ModelPlayer for Playback {
    fn configure(&mut self, spec: &Play) {
        let model = &*self.model;
        if let Some(clip) = model.clip(&spec.clip) {
            if self.player.clip() != Some(clip) || self.player.is_looped() != spec.looped || !self.player.is_playing() {
                self.player.play(model, clip, spec.looped, spec.blend, Some(spec.speed), spec.start);
            } else {
                self.player.set_speed(spec.speed);
                if let Some(time) = spec.start { self.player.set_time(model, time); }
            }
        } else {
            self.player.stop();
        }
        if spec.stopped { self.player.stop(); }
    }

    fn advance(&mut self, dt: f32) -> Option<Bounds> {
        let model = &*self.model;
        self.player.advance(model, dt);
        if !self.player.is_dirty() { return None; }
        let skin = self.skin.get_or_insert_with(|| vec![[[0.; 4]; 4]; model.bind().len()].into());
        self.player.evaluate(model, &mut self.scratch, Arc::make_mut(skin));
        model.posed_bounds(skin, |_| false)
    }

    fn moving(&self) -> bool { self.player.is_active(&*self.model) }

    fn skin(&self) -> Option<&Arc<[Mat4]>> { self.skin.as_ref() }
}
