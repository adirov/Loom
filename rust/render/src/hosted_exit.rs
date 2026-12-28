use crate::{
    geometry::Affine,
    list::{Error, Picture},
    runtime::Snapshot,
};
use loom_runtime::{display::Departure, page::hosted::HostedExit};
use std::collections::HashMap;

const MAX_EXITS: usize = 512;
const MAX_FOLLOWERS: usize = 512;

#[derive(Clone)]
pub struct MediaFrame {
    pub element: u64,
    pub source: String,
    pub mode: String,
    pub current: u32,
    pub width: f64,
    pub height: f64,
    pub picture: Option<Picture>,
    pub followers: Vec<u64>,
    pub owner_parent: Option<u64>,
}

#[derive(Default)]
pub struct Exits {
    session: Option<(u64, u64)>,
    time: f64,
    previous: Vec<(Departure, MediaFrame)>,
    grouped: Vec<(u64, MediaFrame)>,
    hidden: Vec<(usize, crate::drawing::ExitOpacity)>,
    swaps: Vec<(usize, usize)>,
    sampled: usize,
    painted: Vec<u64>,
    active: Vec<(HostedExit<MediaFrame>, Option<u64>)>,
}

pub fn painted(snapshot: &Snapshot<'_, '_>) -> impl Iterator<Item = (u32, u64)> {
    let instances = snapshot.session.instances();
    let drawing = snapshot.display.drawing();
    let mut is_new = vec![true; drawing.map_or(0, |_| instances.len())];
    let commands = drawing.into_iter().flat_map(|drawing| &drawing.commands);
    commands.filter_map(move |command| {
        let at = command.instance as usize;
        let is_first = is_new.get_mut(at).is_some_and(std::mem::take);
        is_first.then(|| (command.instance, instances[at].identity.0))
    })
}

fn drawn_in(snapshot: &Snapshot<'_, '_>, views: &[(u32, u64)]) -> Vec<u64> {
    let tree = &snapshot.layout.layout.tree;
    let mut found = Vec::new();
    let mut open: Vec<u32> = views.iter().rev().map(|view| view.0).collect();
    while let Some(e) = open.pop().filter(|_| found.len() < MAX_FOLLOWERS) {
        found.extend(snapshot.layout.instance(e).map(|at| snapshot.session.instances()[at as usize].identity.0));
        open.extend(tree.children(e).iter().rev());
    }
    found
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
            self.painted.clear();
            self.active.clear();
            self.grouped.clear();
            self.hidden.clear();
            self.swaps.clear();
            self.session = Some(surface);
        }
        self.time = now;
        let drawing = snapshot.display.drawing();
        let active = |owner: u64| drawing.is_some_and(|scene| scene.exits.samples.iter().any(|s| s.id == owner));
        if self.hidden.is_empty() {
            self.grouped.retain(|(owner, _)| active(*owner));
            self.sampled = self.grouped.len();
        } else {
            self.reveal_groups(active);
        }
        if self.previous.is_empty() && self.active.is_empty() {
            return Ok(());
        }
        let current: HashMap<_, _> = snapshot
            .session
            .instances()
            .iter()
            .enumerate()
            .map(|(at, i)| (i.identity.0, at))
            .collect();
        let is_shown = |owner: u64| {
            current.get(&owner).is_some_and(|&at| snapshot.layout.element(at).is_none_or(|e| snapshot.layout.is_in_shown_rows(e, snapshot.viewport)))
        };
        self.active.retain(|(exit, owner_parent)| {
            !current.contains_key(&exit.id())
                && owner_parent.is_none_or(|parent| current.contains_key(&parent))
        });
        let out_of_sight = snapshot.display.drawing().map_or(&[][..], |scene| &scene.exits.out_of_sight);
        let mut painted = std::mem::take(&mut self.painted);
        let mut place = 0;
        for (departure, mut frame) in self.previous.drain(..) {
            let owner_parent = frame.owner_parent;
            if current.contains_key(&departure.element.0)
                || current.contains_key(&departure.owner.0)
                || owner_parent.is_some_and(|parent| !is_shown(parent))
                || out_of_sight.contains(&departure.owner.0)
            {
                continue;
            }
            let mut places = (place..painted.len()).chain(0..place);
            let found = places.find(|&at| painted[at] == departure.element.0);
            place = found.unwrap_or(painted.len());
            let after = painted.get(place + 1..).unwrap_or_default();
            let sunk = snapshot.display.drawing().and_then(|scene| scene.exits.sunk.iter().find(|sunk| sunk.0 == departure.element.0));
            frame.followers = match sunk {
                Some((_, views, _)) => drawn_in(snapshot, views),
                None => after[..after.len().min(MAX_FOLLOWERS)].to_vec(),
            };
            if let Some(exit) = HostedExit::start(departure.during(snapshot.layout), frame, now) {
                if self.active.len() >= MAX_EXITS {
                    return Err(Error::Limit);
                }
                self.active.push((exit, owner_parent));
            }
        }
        painted.clear();
        self.painted = painted;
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

    pub fn remember_group(&mut self, owner: u64, frame: &MediaFrame) {
        if self.grouped.len() < MAX_EXITS && frame.source.len() <= 4096 && frame.mode.len() <= 128 {
            self.grouped.push((owner, frame.clone()));
        }
    }

    pub fn remember_source(&mut self, source: &crate::drawing::ExitSource, frame: &MediaFrame) -> bool {
        let index = self.grouped.len();
        self.remember_group(source.id, frame);
        let reveal = source.fades.first().filter(|(span, _)| {
            frame.picture.is_none() && source.is_unseen && span.start == source.start
        });
        if let Some((_, track)) = reveal && self.grouped.len() > index {
            self.hidden.push((index, track.clone()));
        }
        reveal.is_some()
    }

    fn reveal_groups(&mut self, active: impl Fn(u64) -> bool) {
        for (left, right) in self.swaps.drain(..).rev() {
            self.grouped.swap(left, right);
        }
        let mut hidden = self.hidden.iter_mut().peekable();
        let mut kept = 0;
        let mut shown = 0;
        for at in 0..self.grouped.len() {
            let track = hidden.next_if(|(index, _)| *index == at);
            if !active(self.grouped[at].0) {
                if let Some((index, _)) = track {
                    *index = MAX_EXITS;
                }
                continue;
            }
            self.grouped.swap(kept, at);
            let visible = track.is_none_or(|(index, fade)| {
                *index = kept;
                fade.factor(self.time) > 0.001
            });
            if visible {
                if shown != kept {
                    self.grouped.swap(shown, kept);
                    self.swaps.push((shown, kept));
                }
                shown += 1;
            }
            kept += 1;
        }
        self.grouped.truncate(kept);
        self.hidden.retain(|(index, _)| *index < kept);
        self.sampled = shown;
    }

    pub fn grouped(&self) -> &[(u64, MediaFrame)] {
        &self.grouped[..self.sampled]
    }

    pub fn playing(&mut self) -> impl Iterator<Item = &mut MediaFrame> {
        self.grouped[..self.sampled].iter_mut().map(|(_, frame)| frame)
    }

    pub fn remember_order(&mut self, snapshot: &Snapshot<'_, '_>) {
        if self.painted.is_empty() && !self.previous.is_empty() {
            self.painted.extend(painted(snapshot).map(|(_, id)| id));
        }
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
