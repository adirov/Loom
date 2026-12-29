use crate::identity::InstanceId;
use crate::layout::page::PageLayout;

use crate::model::Frame;

#[derive(Clone, Copy, PartialEq)]
pub struct FlightCover {
    pub element: InstanceId,
    pub picture: u32,
    pub crop: Frame,
    pub opacity: f64,
}

#[derive(Default)]
pub(crate) struct Concealed {
    hidden: Vec<u32>,
    pub(super) sources: Vec<InstanceId>,
    pub(super) airborne: Vec<u32>,
    pub(super) slide: [f64; 2],
    covers: Vec<FlightCover>,
}

impl Concealed {
    #[inline(always)]
    pub(super) fn is_empty(&self) -> bool {
        self.hidden.is_empty() && self.airborne.is_empty() && self.covers.is_empty()
    }

    #[inline(always)]
    pub(super) fn holds(&self, e: u32) -> bool {
        !self.hidden.is_empty() && self.hidden.contains(&e)
    }

    pub fn forget(&mut self, e: u32) {
        self.hidden.retain(|&held| held != e);
        self.airborne.retain(|&held| held != e);
    }
}

impl PageLayout {
    pub fn flight_cover(&self, e: u32) -> Option<FlightCover> {
        self.concealed.covers.iter().find(|c| c.element == self.identity(e)).copied()
    }

    pub(crate) fn conceal(&mut self, ids: impl IntoIterator<Item = InstanceId>, lifting: impl IntoIterator<Item = InstanceId>, slide: [f64; 2], covers: Vec<FlightCover>) -> bool {
        self.ensure_by_identity();
        let sources = ids.into_iter().collect::<Vec<_>>();
        let mut next = sources.iter().filter_map(|&id| self.live(id)).collect::<Vec<_>>();
        self.concealed.sources = sources;
        let mut airborne = Vec::new();
        for e in lifting.into_iter().filter_map(|id| self.live(id)) {
            if !next.contains(&e) {
                airborne.push(e);
                next.push(e);
            }
        }
        next.sort_unstable();
        next.dedup();
        let slide = if airborne.is_empty() { [0.; 2] } else { slide };
        if next == self.concealed.hidden && airborne == self.concealed.airborne && slide == self.concealed.slide && covers == self.concealed.covers {
            return false;
        }
        self.concealed.airborne = airborne;
        self.concealed.covers = covers;
        self.concealed.slide = slide;
        let before = std::mem::replace(&mut self.concealed.hidden, next);
        for at in 0..self.concealed.hidden.len() {
            self.layout.tree.forget_reach(self.concealed.hidden[at]);
        }
        for e in before {
            self.layout.tree.forget_reach(e);
        }
        true
    }
}
