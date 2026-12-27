use crate::{
    Frame,
    list::Error,
    runtime::{Display, DisplayLayer, Op},
};
use loom_runtime::{
    display::{Command, Effect, KeptCommands, KeptRange, Scene, Step},
    layout::tree::Kind,
};

#[derive(Default)]
pub struct FieldLabels {
    instances: Vec<u32>,
    entries: Vec<Option<(Frame, Op)>>,
}

impl FieldLabels {
    pub fn read(scene: &Scene, display: &Display) -> Result<Self, Error> {
        let mut instances = Vec::new();
        for cmd in &scene.commands {
            if matches!(
                cmd.step,
                Step::Control {
                    kind: Kind::TextField | Kind::SearchField | Kind::TokenField,
                    ..
                }
            ) {
                instances.push(cmd.instance);
            }
        }
        if instances.is_empty() {
            return Ok(Self::default());
        }
        instances.sort_unstable();
        instances.dedup();
        let mut entries = vec![None; instances.len()];
        for (i, layer) in display.layers.iter().enumerate() {
            let end = display
                .layers
                .get(i + 1)
                .map_or(display.ops.len(), |next| next.ops as usize);
            let ops = display
                .ops
                .get(layer.ops as usize..end)
                .ok_or(Error::Index)?;
            if let Ok(pos) = instances.binary_search(&layer.instance)
                && let Some(op) = ops.iter().find(|op| matches!(op, Op::Text { .. }))
            {
                entries[pos] = Some((layer.frame, *op));
            }
        }
        Ok(Self { instances, entries })
    }

    pub fn at(&self, instance: u32, frame: Frame) -> Option<Op> {
        let pos = self.instances.binary_search(&instance).ok()?;
        let (base, op) = self.entries[pos]?;
        if base == frame {
            return Some(op);
        }
        match op {
            Op::Text { frame: area, color, align } => {
                let left = area.x - base.x;
                let top = area.y - base.y;
                let right = ((base.x + base.width) - (area.x + area.width)).max(0.);
                let bottom = ((base.y + base.height) - (area.y + area.height)).max(0.);
                Some(Op::Text {
                    frame: Frame {
                        x: frame.x + left,
                        y: frame.y + top,
                        width: (frame.width - left - right).max(0.),
                        height: (frame.height - top - bottom).max(0.),
                    },
                    color,
                    align,
                })
            }
            _ => Some(op),
        }
    }
}

pub(crate) fn visit_text(
    display: &Display,
    kept: &[KeptRange],
    mut visit: impl FnMut(&DisplayLayer, Op, u32, Option<u32>) -> Result<(), Error>,
) -> Result<(), Error> {
    if !display.is_complete()
        || display.layers.len() > crate::list::MAX_COMMANDS
        || display.ops.len() > crate::list::MAX_COMMANDS
    {
        return Err(Error::Limit);
    }
    let Some(scene) = display.drawing() else {
        return super::page_paint::visible_ops(display, |index, layer, op| visit(layer, op, index, None));
    };
    if scene.commands.len() > crate::list::MAX_COMMANDS {
        return Err(Error::Limit);
    }
    let fields = FieldLabels::read(scene, display)?;
    let mut kept = KeptCommands::new(kept);
    let mut end_of_copy = 0;
    let mut copied = None;
    let mut hidden_until = 0;
    for (at, &Command { element, instance, step }) in scene.commands.iter().enumerate() {
        let (frame, op) = match step {
            Step::Group { effect: Effect::Replica { .. }, end } => {
                end_of_copy = end_of_copy.max(end as usize);
                continue;
            }
            Step::Group { effect: Effect::Opacity(by), end } if by <= 0.001 => {
                hidden_until = hidden_until.max(end as usize);
                continue;
            }
            Step::Content(op @ Op::Text { frame, .. }) => (frame, op),
            Step::Control {
                kind: Kind::TextField | Kind::SearchField | Kind::TokenField,
                frame,
            } => match fields.at(instance, frame) {
                Some(op) => (frame, op),
                None => continue,
            },
            _ => continue,
        };
        if at < end_of_copy && !copied.get_or_insert_with(std::collections::HashSet::new).insert((instance, element)) {
            continue;
        }
        let layer = DisplayLayer {
            element,
            instance,
            frame,
            clip: frame,
            opacity: if at < hidden_until { 0. } else { 1. },
            ops: 0,
        };
        visit(&layer, op, at as u32, kept.before(at as u32))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::Align;

    #[test]
    fn field_label_tracks_animated_control_frame() {
        let base = Frame { x: 70., y: 20., width: 200., height: 30. };
        let area = Frame { x: 78., y: 20., width: 184., height: 30. };
        let animated = Frame { x: 40., y: 20., width: 230., height: 30. };
        let mut display = Display::default();
        display.layers.push(DisplayLayer {
            element: 1,
            instance: 5,
            frame: base,
            clip: base,
            opacity: 1.,
            ops: 0,
        });
        display.ops.push(Op::Text { frame: area, color: [1.; 4], align: Align::Start });
        let mut scene = Scene::default();
        scene.commands.push(Command {
            element: 1,
            instance: 5,
            step: Step::Control { kind: Kind::TextField, frame: animated },
        });
        let labels = FieldLabels::read(&scene, &display).unwrap();
        assert_eq!(
            labels.at(5, animated),
            Some(Op::Text {
                frame: Frame { x: 48., y: 20., width: 214., height: 30. },
                color: [1.; 4],
                align: Align::Start,
            })
        );
        assert_eq!(
            labels.at(5, base),
            Some(Op::Text { frame: area, color: [1.; 4], align: Align::Start })
        );
    }
}
