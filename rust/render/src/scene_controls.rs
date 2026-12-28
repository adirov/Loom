use super::SceneDrawing;
use crate::{
    TableRange,
    list::{Command, DisplayList, Error, Gradient, MAX_COMMANDS, Path, Quad},
};

fn moved(range: TableRange, by: usize) -> TableRange {
    TableRange {
        start: range.start.saturating_add(by as u32),
        ..range
    }
}

impl SceneDrawing {
    pub(super) fn embed(&mut self, list: DisplayList<'_>) -> Result<Vec<Command>, Error> {
        if self.commands.len() + list.commands.len() > MAX_COMMANDS {
            return Err(Error::Limit);
        }
        let [quads, text, layers, pictures, shadows, stops] = [
            self.quads.len(),
            self.text.len(),
            self.layers.len(),
            self.pictures.len(),
            self.shadows.len(),
            self.stops.len(),
        ];
        let paths = &mut self.paths;
        let [outlines, verbs, coordinates, dashes] = [
            paths.paths.len(),
            paths.verbs.len(),
            paths.coordinates.len(),
            paths.dashes.len(),
        ];
        let brush = |gradient: Option<Gradient>| {
            gradient.map(|gradient| Gradient {
                stops: moved(gradient.stops, stops),
                ..gradient
            })
        };
        let commands = list.commands.iter().map(|&command| {
            let at = |index: u32, by: usize| index.saturating_add(by as u32);
            Ok(match command {
                Command::Quad(i) => Command::Quad(at(i, quads)),
                Command::Text(i) => Command::Text(at(i, text)),
                Command::Picture(i) => Command::Picture(at(i, pictures)),
                Command::Shadow(i) => Command::Shadow(at(i, shadows)),
                Command::Path(i) => Command::Path(at(i, outlines)),
                Command::Group { layer, children } => Command::Group {
                    layer: at(layer, layers),
                    children,
                },
                _ => return Err(Error::Effect),
            })
        });
        let commands = commands.collect::<Result<_, _>>()?;
        self.quads.extend(list.quads.iter().map(|&quad| Quad {
            gradient: brush(quad.gradient),
            ..quad
        }));
        self.text.extend(list.text);
        self.layers.extend(list.layers);
        self.pictures.extend(list.pictures);
        self.shadows.extend(list.shadows);
        self.stops.extend(list.stops);
        paths.paths.extend(list.paths.iter().map(|&path| Path {
            verbs: moved(path.verbs, verbs),
            coordinates: moved(path.coordinates, coordinates),
            style: match path.style {
                crate::list::PathStyle::Stroke {
                    width,
                    cap,
                    join,
                    miter,
                    dash,
                } => crate::list::PathStyle::Stroke {
                    width,
                    cap,
                    join,
                    miter,
                    dash: moved(dash, dashes),
                },
                other => other,
            },
            gradient: brush(path.gradient),
            ..path
        }));
        paths.verbs.extend(list.verbs);
        paths.coordinates.extend(list.coordinates);
        paths.dashes.extend(list.dashes);
        Ok(commands)
    }
}
