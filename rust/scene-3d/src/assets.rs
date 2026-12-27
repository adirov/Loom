use super::*;
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

#[derive(Debug, PartialEq, Eq)]
pub enum AssetError {
    Payload(loom_model_payload::Error),
    Raster(loom_raster_3d::Error),
    Missing,
}
pub struct ModelResource {
    pub bounds: Option<Bounds>,
    pub clips: Vec<String>,
    pub joints: Vec<String>,
    pub(crate) parts: Vec<loom_raster_3d::Instance>,
    cost: usize,
    pub(crate) trust: Trust,
}
impl ModelResource {
    pub fn byte_cost(&self) -> usize { self.cost }

    pub fn prepare(
        asset: ModelAsset<'_>,
        trust: Trust,
    ) -> Result<Arc<Self>, loom_raster_3d::Error> {
        let bounds = asset.bounds;
        let clips = asset
            .clip_names
            .iter()
            .map(|&s| s.to_owned())
            .collect::<Vec<_>>();
        let joints = asset
            .joint_names
            .iter()
            .map(|&s| s.to_owned())
            .collect::<Vec<_>>();
        let textures = asset
            .textures
            .iter()
            .map(|(_, _, bytes)| bytes.len())
            .sum::<usize>();
        let parts = asset.into_instances(trust)?;
        let vertices = parts
            .iter()
            .map(|p| p.mesh.vertices().len() * 64 + p.mesh.indices().len() * 4)
            .sum::<usize>();
        let metadata = clips
            .iter()
            .chain(&joints)
            .map(|s| s.len() + std::mem::size_of::<String>())
            .sum::<usize>();
        let cost = vertices
            .saturating_add(textures)
            .saturating_add(metadata)
            .saturating_add(joints.len() * 144);
        Ok(Arc::new(Self {
            bounds,
            clips,
            joints,
            parts,
            cost,
            trust,
        }))
    }
}
struct Entry {
    scope: Option<String>,
    name: String,
    trust: Trust,
    asset: Arc<ModelResource>,
    cost: usize,
}
#[derive(Default)]
pub struct ModelLibrary {
    registered: HashMap<String, Arc<[u8]>>,
    cache: VecDeque<Entry>,
    bytes: usize,
}
impl ModelLibrary {
    pub const MAX_ASSETS: usize = 64;
    pub const MAX_BYTES: usize = 128 << 20;
    pub fn register(&mut self, name: &str, data: Option<Arc<[u8]>>) {
        if let Some(data) = data {
            self.registered.insert(name.into(), data);
        } else {
            self.registered.remove(name);
        }
        self.cache.retain(|e| {
            if e.name == name {
                self.bytes -= e.cost;
                false
            } else {
                true
            }
        });
    }
    pub fn registered(&self, name: &str) -> bool {
        self.registered.contains_key(name)
    }
    pub fn clear_cache(&mut self) {
        self.cache.clear();
        self.bytes = 0;
    }
    pub fn cached(&self) -> (usize, usize) {
        (self.cache.len(), self.bytes)
    }
    pub fn asset(
        &mut self,
        name: &str,
        scope: Option<&str>,
        data: Option<&[u8]>,
        trust: Trust,
    ) -> Result<Arc<ModelResource>, AssetError> {
        if let Some(e) = self
            .cache
            .iter()
            .find(|e| e.trust == trust && e.scope.as_deref() == scope && e.name == name)
        {
            return Ok(e.asset.clone());
        }
        let raw = data
            .or_else(|| {
                if scope.is_none() {
                    self.registered.get(name).map(AsRef::as_ref)
                } else {
                    None
                }
            })
            .ok_or(AssetError::Missing)?;
        let payload =
            loom_model_payload::decode(raw, trust.payload_limits()).map_err(AssetError::Payload)?;
        let asset = ModelAsset::prepare(&payload, trust).map_err(AssetError::Payload)?;
        let asset = ModelResource::prepare(asset, trust).map_err(AssetError::Raster)?;
        let cost = asset.cost.max(raw.len());
        if cost <= Self::MAX_BYTES {
            while self.cache.len() >= Self::MAX_ASSETS || self.bytes > Self::MAX_BYTES - cost {
                if let Some(old) = self.cache.pop_front() {
                    self.bytes -= old.cost;
                } else {
                    break;
                }
            }
            self.cache.push_back(Entry {
                name: name.into(),
                scope: scope.map(str::to_owned),
                trust,
                asset: asset.clone(),
                cost,
            });
            self.bytes += cost;
        }
        Ok(asset)
    }
}
