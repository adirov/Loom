use super::SceneDrawing;
use crate::list::{Command, DisplayList, Error, Layer, MAX_COMMANDS, Quad};

impl SceneDrawing {
    pub(super) fn chart(
        &mut self,
        list: DisplayList<'_>,
        at: usize,
        scene_len: usize,
        following: &mut Vec<(usize, Command)>,
    ) -> Result<Command, Error> {
        let added = list.commands.len().saturating_sub(1);
        let tables = [
            (self.quads.len(), list.quads.len()),
            (self.text.len(), list.text.len()),
            (self.layers.len(), list.layers.len()),
            (self.pictures.len(), list.pictures.len()),
            (self.shadows.len(), list.shadows.len()),
            (self.paths.paths.len(), list.paths.len()),
        ];
        if scene_len
            .saturating_add(following.len())
            .saturating_add(added)
            > MAX_COMMANDS
            || tables
                .into_iter()
                .any(|(held, extra)| held.saturating_add(extra) > MAX_COMMANDS)
            || self.paths.verbs.len().saturating_add(list.verbs.len()) > 1 << 20
            || self.paths.coordinates.len().saturating_add(list.coordinates.len()) > 6 << 20
            || self.paths.dashes.len().saturating_add(list.dashes.len()) > 1 << 20
            || self.stops.len().saturating_add(list.stops.len()) > 1 << 20
        {
            return Err(Error::Limit);
        }
        list.validate()?;
        if list.layers.iter().any(|layer| matches!(layer, Layer::Shader { .. } | Layer::FillBlur { .. })) {
            return Err(Error::Effect);
        }
        self.mark_whole(false);
        let mut commands = self.embed(list)?.into_iter();
        let first = commands.next();
        following.extend(commands.map(|command| (at, command)));
        Ok(first.unwrap_or_else(|| self.quad(Quad::default())))
    }
}
