use super::{Rgba, Shell};
use crate::{hashing::Map, identity::InstanceId, layout::page::PageLayout, model::Frame};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostPicture {
    pub handle: u32,
    pub stamp: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostLayer {
    pub picture: Option<HostPicture>,
    pub leaving: Option<HostPicture>,
    pub arrival: f64,
    pub fill: Option<Rgba>,
    pub tint: Option<Rgba>,
    pub shape: Shell,
    pub ground: Option<Frame>,
    pub image: Frame,
    pub opacity: f64,
    pub turn: f64,
    pub blend: Option<(u32, bool)>,
    pub cuts: Vec<Shell>,
}

impl PageLayout {
    pub(crate) fn take_host_layers(&mut self, layers: Map<InstanceId, Vec<HostLayer>>) -> bool {
        if self.host_layers == layers {
            return false;
        }
        let before = std::mem::replace(&mut self.host_layers, layers);
        let changed: Vec<_> = before
            .keys()
            .chain(self.host_layers.keys().filter(|id| !before.contains_key(id)))
            .filter(|id| before.get(id) != self.host_layers.get(id))
            .filter_map(|&id| self.live(id))
            .collect();
        changed.into_iter().for_each(|element| self.repaint(element));
        true
    }

    pub fn host_layers(&self, element: u32) -> Option<&[HostLayer]> {
        if self.host_layers.is_empty() {
            return None;
        }
        self.host_layers.get(&self.identity(element)).map(Vec::as_slice)
    }
}
