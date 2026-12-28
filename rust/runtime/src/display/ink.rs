use super::list::{MAX_LAYERS, crossing, empty};
use super::{Effect, MaskKind, Op, Scene, Step};
use crate::model::Frame;
use crate::values::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InkStep {
    Begin(u32),
    Paint(u32),
    Stencil(u32),
    End(u32),
}

struct Group {
    index: u32,
    end: usize,
    stencil: Option<(usize, Frame)>,
    outer: Option<Frame>,
    first: usize,
}

#[derive(Default)]
pub struct InkPlan {
    steps: Vec<InkStep>,
    groups: Vec<Group>,
}

impl InkPlan {
    pub fn replay(&mut self, scene: &Scene, dirty: Frame) -> Result<&[InkStep]> {
        self.steps.clear();
        self.groups.clear();
        if !scene.is_complete() || scene.commands.len() > MAX_LAYERS {
            return Err(Error::Limit("ink commands"));
        }
        let mut damage = Some(dirty);
        let mut index = 0;
        while !empty(dirty) {
            while self.groups.last().is_some_and(|g| g.end == index) {
                let group = self.groups.pop().ok_or(Error::InvalidReference)?;
                if self.steps.len() == group.first + 1 {
                    self.steps.truncate(group.first);
                } else {
                    self.steps.push(InkStep::End(group.index));
                }
                damage = group.outer;
            }
            let Some(command) = scene.commands.get(index) else {
                break;
            };
            if let Some(group) = self.groups.last_mut()
                && let Some((split, bounds)) = group.stencil
                && split == index
            {
                self.steps.push(InkStep::Stencil(group.index));
                damage = Some(bounds);
                group.stencil = None;
            }
            let at = index as u32;
            index += 1;
            let Step::Group { effect, end } = command.step else {
                if damage.is_none_or(|rect| {
                    bounds(command.step).is_none_or(|b| !empty(crossing(rect, b)))
                }) {
                    self.steps.push(InkStep::Paint(at));
                }
                continue;
            };
            let end = end as usize;
            let limit = self
                .groups
                .last()
                .map_or(scene.commands.len(), |g| g.stencil.map_or(g.end, |s| s.0));
            if end < index || end > limit {
                return Err(Error::InvalidReference);
            }
            let outer = damage;
            let mut stencil = None;
            match effect {
                Effect::Mask {
                    kind,
                    bounds,
                    stencil: start,
                    operand,
                } => {
                    let mask = scene
                        .masks
                        .get(operand as usize)
                        .ok_or(Error::InvalidReference)?;
                    if mask.kind() != kind {
                        return Err(Error::InvalidReference);
                    }
                    if kind == MaskKind::Content {
                        let start = start as usize;
                        if !(index..=end).contains(&start) {
                            return Err(Error::InvalidReference);
                        }
                        if start == index || start == end {
                            index = end;
                            continue;
                        }
                        stencil = Some((start, bounds));
                    }
                    damage = Some(damage.map_or(bounds, |d| crossing(d, bounds)));
                }
                Effect::Clip(shell) => {
                    damage = Some(damage.map_or(shell.frame, |d| crossing(d, shell.frame)))
                }
                Effect::Capture(frame) | Effect::TextReveal { frame, .. } => {
                    damage = Some(damage.map_or(frame, |d| crossing(d, frame)))
                }
                Effect::Transform(matrix) => {
                    let Some(inverse) = matrix.inverse() else {
                        index = end;
                        continue;
                    };
                    damage = damage.map(|rect| inverse.bounds(rect));
                }
                Effect::AlphaFilter(filter) => {
                    scene.filters.get(filter as usize).ok_or(Error::InvalidReference)?;
                    damage = None;
                }
                Effect::Project { matrix, .. } => {
                    scene.matrices.get(matrix as usize).ok_or(Error::InvalidReference)?;
                    damage = None;
                }
                Effect::Shader { shader, .. } => {
                    scene.shaders.get(shader as usize).ok_or(Error::InvalidReference)?;
                    damage = None;
                }
                Effect::Replicate { .. } | Effect::Replica { .. } | Effect::Blur(_) | Effect::Shadow { .. } => damage = None,
                Effect::Mix(_) | Effect::Opacity(_) | Effect::Composite(_) | Effect::Viewport(_) => {}
            }
            if damage.is_some_and(empty) {
                damage = outer;
                index = end;
                continue;
            }
            let first = self.steps.len();
            self.groups.push(Group {
                index: at,
                end,
                stencil,
                outer,
                first,
            });
            self.steps.push(InkStep::Begin(at));
        }
        Ok(&self.steps)
    }
}

fn bounds(step: Step) -> Option<Frame> {
    match step {
        Step::Fill { shell, .. } | Step::Shade { shell, .. } | Step::Shader { shell, .. } | Step::Backdrop { shell, .. } => {
            Some(shell.frame)
        }
        Step::Control { frame, .. } => Some(frame),
        Step::Content(op) => match op {
            Op::Fill { frame, .. } | Op::Corners { frame, .. } | Op::Picture { frame, .. } => {
                Some(frame)
            }
            _ => None,
        },
        _ => None,
    }
}
