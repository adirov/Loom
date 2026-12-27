use crate::{
    geometry::Affine,
    list::{Error, Picture},
    runtime::Snapshot,
};
use loom_runtime::{display::Departure, page::hosted::HostedExit};
use std::collections::HashSet;

const MAX_EXITS: usize = 512;

pub struct MediaFrame {
    pub element: u64,
    pub source: String,
    pub mode: String,
    pub current: u32,
    pub width: f64,
    pub height: f64,
    pub picture: Option<Picture>,
    pub sinks: bool,
    pub followers: Vec<u64>,
    pub owner_parent: Option<u64>,
}

#[derive(Default)]
pub struct Exits {
    session: Option<(u64, u64)>,
    time: f64,
    previous: Vec<(Departure, MediaFrame)>,
    active: Vec<(HostedExit<MediaFrame>, Option<u64>)>,
}

impl Exits {
    pub fn has_active(&self) -> bool {
        !self.active.is_empty()
    }

    pub fn begin(&mut self, snapshot: &Snapshot<'_, '_>) -> Result<(), Error> {
        let now = snapshot.seconds;
        if !now.is_finite() {
            return Err(Error::Resource);
        }
        let surface = (snapshot.session_id, snapshot.layout.layout.scale.to_bits());
        if self.session != Some(surface) || now < self.time {
            self.previous.clear();
            self.active.clear();
            self.session = Some(surface);
        }
        self.time = now;
        if self.previous.is_empty() && self.active.is_empty() {
            return Ok(());
        }
        let current: HashSet<_> = snapshot
            .session
            .instances()
            .iter()
            .map(|i| i.identity.0)
            .collect();
        self.active.retain(|(exit, owner_parent)| {
            !current.contains(&exit.id())
                && owner_parent.is_none_or(|parent| current.contains(&parent))
        });
        for (departure, frame) in self.previous.drain(..) {
            let owner_parent = frame.owner_parent;
            if current.contains(&departure.element.0)
                || current.contains(&departure.owner.0)
                || owner_parent.is_some_and(|parent| !current.contains(&parent))
            {
                continue;
            }
            if let Some(exit) = HostedExit::start(departure.during(snapshot.layout), frame, now) {
                if self.active.len() >= MAX_EXITS {
                    return Err(Error::Limit);
                }
                self.active.push((exit, owner_parent));
            }
        }
        Ok(())
    }

    pub fn remember(&mut self, departure: Departure, frame: MediaFrame) -> Result<(), Error> {
        if self.previous.len() >= MAX_EXITS || frame.source.len() > 4096 || frame.mode.len() > 128 {
            return Err(Error::Limit);
        }
        let shown_by_its_group = departure.element != departure.owner && frame.picture.is_some();
        if !shown_by_its_group {
            self.previous.push((departure, frame));
        }
        Ok(())
    }

    pub fn sample<E>(
        &mut self,
        mut draw: impl FnMut(&MediaFrame, Option<Picture>) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut result = Ok(());
        self.active.retain_mut(|(exit, _)| {
            exit.sample(self.time, |frame, pose| {
                if result.is_err() || pose.opacity <= 0. || pose.scale <= 0. {
                    return;
                }
                let picture = frame.picture.map(|mut picture| {
                    let rect = picture.shape.frame;
                    let t = Affine {
                        a: pose.scale,
                        d: pose.scale,
                        tx: pose.offset.x + (1. - pose.scale) * (rect.x + rect.width / 2.),
                        ty: pose.offset.y + (1. - pose.scale) * (rect.y + rect.height / 2.),
                        ..Affine::IDENTITY
                    };
                    picture.opacity *= pose.opacity as f32;
                    picture.transformed(t)
                });
                result = draw(frame, picture);
            })
        });
        result
    }
}
