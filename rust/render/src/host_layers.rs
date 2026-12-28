use super::{BoxShape, Command, Error, Frame, Kind, MAX_COMMANDS, Quad, Snapshot, Step, StepFills, packed};
use crate::{
    geometry::Affine,
    list::{Layer, Picture},
    page_paint::PagePaint,
    runtime::DisplayLayer,
};
use loom_runtime::display::{HostLayer, Shell};

fn clip(shape: BoxShape) -> Layer {
    if shape.radii == [0.; 4] {
        Layer::Clip(shape.frame)
    } else {
        Layer::RoundedClip(shape)
    }
}

impl StepFills {
    pub fn prepare_host_layers(items: &mut Vec<(u32, Self)>, page: &Snapshot<'_, '_>) -> Result<(), Error> {
        let Some(scene) = page.display.drawing() else {
            return Ok(());
        };
        let mut budget = MAX_COMMANDS;
        for command in &scene.commands {
            let Step::Control { kind: Kind::Media, frame } = command.step else {
                continue;
            };
            let Some(layers) = page.layout.host_layers(command.element) else {
                continue;
            };
            let mut drawing = Self::default();
            let mut open = Vec::new();
            if page.layout.paint(command.element).clips {
                let layer = DisplayLayer {
                    element: command.element,
                    instance: command.instance,
                    frame,
                    clip: frame,
                    opacity: 1.,
                    ops: 0,
                };
                let shape = PagePaint::new(page.session).corners(page.layout, &layer)?;
                drawing.open(&mut open, clip(shape));
            }
            for layer in layers {
                drawing.host_layer(layer, [frame.x, frame.y], page.seconds);
            }
            drawing.close(&mut open, 0);
            budget = budget.checked_sub(drawing.commands.len()).ok_or(Error::Limit)?;
            items.push((command.instance, drawing));
        }
        Ok(())
    }

    fn open(&mut self, open: &mut Vec<usize>, layer: Layer) {
        open.push(self.commands.len());
        self.commands.push(Command::Group { layer: self.layers.len() as u32, children: 0 });
        self.layers.push(layer);
    }

    fn close(&mut self, open: &mut Vec<usize>, kept: usize) {
        for at in open.drain(kept..).rev() {
            let count = self.commands.len() - at - 1;
            if let Command::Group { children, .. } = &mut self.commands[at] {
                *children = count as u32;
            }
        }
    }

    fn host_layer(&mut self, layer: &HostLayer, [x, y]: [f64; 2], time: f64) {
        let moved = |frame: Frame| Frame { x: frame.x + x, y: frame.y + y, ..frame };
        let boxed = |shell: Shell| BoxShape {
            frame: moved(shell.frame),
            radii: shell.radii.map(|radius| radius as f32),
            smooth: shell.smooth,
        };
        let shape = boxed(layer.shape);
        let mut open = Vec::new();
        for &cut in &layer.cuts {
            self.open(&mut open, clip(boxed(cut)));
        }
        if layer.turn != 0. {
            let Frame { x, y, width, height } = shape.frame;
            let [x, y] = [x + width / 2., y + height / 2.];
            let (sin, cos) = layer.turn.to_radians().sin_cos();
            let turn = Affine { a: cos, b: sin, c: -sin, d: cos, tx: x - x * cos + y * sin, ty: y - x * sin - y * cos };
            self.open(&mut open, Layer::Transform(turn));
        }
        let mut opacity = layer.opacity;
        if let Some((mode, linear)) = layer.blend {
            self.open(&mut open, Layer::Blend { mode, linear });
            self.open(&mut open, Layer::Opacity(opacity as f32));
            opacity = 1.;
        }
        if let Some(ink) = layer.fill {
            let quad = Quad { shape, color: packed(ink, opacity), ..Quad::default() };
            let kept = open.len();
            let quad = if let Some(ground) = layer.ground {
                self.open(&mut open, clip(shape));
                Quad { shape: BoxShape { frame: moved(ground), ..BoxShape::default() }, ..quad }
            } else {
                quad
            };
            self.commands.push(Command::Quad(self.quads.len() as u32));
            self.quads.push(quad);
            self.close(&mut open, kept);
        }
        let shown = layer.picture.map(|picture| (picture.handle, opacity * layer.arrival, layer.tint));
        for (handle, opacity, tint) in layer.leaving.map(|picture| (picture.handle, opacity, None)).into_iter().chain(shown) {
            self.commands.push(Command::Picture(self.pictures.len() as u32));
            self.pictures.push(Picture {
                handle,
                time,
                shape,
                image: moved(layer.image),
                tint: tint.map(|ink| packed(ink, 1.)),
                opacity: opacity as f32,
                grows: 1.,
            });
        }
        self.close(&mut open, 0);
    }
}
