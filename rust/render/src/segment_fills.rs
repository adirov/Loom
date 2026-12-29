use super::{BoxShape, Command, Error, Frame, Kind, Label, MAX_COMMANDS, PageImages, Quad, Snapshot, Step, StepFills, packed};
use crate::{
    geometry::Affine,
    list::{Layer, Picture, frame_ok},
    placement::Placement,
    runtime::Size,
    scene_lens::has_segment_size,
};

impl StepFills {
    pub fn prepare_segments(
        items: &mut Vec<(u32, Self)>,
        snapshot: &Snapshot<'_, '_>,
        images: &PageImages,
        mut line: impl FnMut(&str, f32, f32, Option<f64>) -> Result<Label, Error>,
    ) -> Result<(), Error> {
        let Some(scene) = snapshot.display.drawing() else {
            return Ok(());
        };
        let page = snapshot.layout;
        let scale = page.layout.scale;
        let mut budget = MAX_COMMANDS;
        let mut labels = Vec::new();
        let mut widths = Vec::new();
        for command in &scene.commands {
            let Step::Control { kind: Kind::Segments, frame } = command.step else {
                continue;
            };
            let element = command.element;
            let (titles, rtl) = page.segment_titles(element).ok_or(Error::Resource)?;
            if titles.labels.is_empty() || has_segment_size(titles) {
                continue;
            }
            if !frame_ok(frame) {
                return Err(Error::Geometry);
            }
            if titles.labels.len() > budget {
                return Err(Error::Limit);
            }
            widths.clear();
            for (tab, text) in titles.labels.iter().enumerate() {
                let text = if text.is_empty() { "\u{200b}" } else { text };
                let label = line(text, titles.font_size(), 500., None)?;
                let size = Size { width: label.width.ceil(), height: label.height };
                widths.push(titles.item(tab, size).width);
                labels.push((label, size));
            }
            let layout = titles.layout(frame, rtl, &widths);
            let place = |rect: Frame| Frame { x: frame.x + rect.x, y: frame.y + rect.y, ..rect };
            let shown = scene.shown_segment(page, element);
            let white = page.theme.token("white");
            let mut drawing = Self::default();
            if layout.maximum > 0. {
                drawing.layers.push(Layer::RoundedClip(BoxShape::segment(frame)));
                drawing.commands.push(Command::Group { layer: 0, children: 0 });
            }
            if let Some(pill) = scene.selection_pill(page, element, &layout)
                && pill.width > 0. && pill.height > 0.
            {
                drawing.quads.push(Quad {
                    shape: BoxShape::segment(place(pill)),
                    color: packed(titles.pill_color(&page.theme, white), 1.),
                    ..Quad::default()
                });
                drawing.commands.push(Command::Quad(0));
            }
            let offset = scene.segment_offset(page, element);
            let icons = scene.segment_icons(page, element);
            let mut icons = icons.iter().enumerate().peekable();
            for (tab, ((label, size), slot)) in labels.drain(..).zip(layout.slots(offset)).enumerate() {
                let origin = titles.label(&layout, titles.item(tab, size), slot, scale);
                let rect = |icon| place(titles.contents(&layout, tab, size, origin, scale, icon));
                let text = rect(None);
                drawing.label(label, text.x, text.y, packed(titles.ink(&page.theme, shown == Some(tab), white), 1.));
                while let Some((index, icon)) = icons.next_if(|(_, icon)| icon.tab == tab) {
                    if icon.opacity <= 0. {
                        continue;
                    }
                    let Some(asset) = images.segment_icons.get(&(element, index)) else {
                        continue;
                    };
                    let frame = rect(Some(icon));
                    Placement::Fit.parts(asset.size, frame, Affine::IDENTITY, scale, asset.viewport, |_, image| {
                        drawing.commands.push(Command::Picture(drawing.pictures.len() as u32));
                        drawing.pictures.push(Picture {
                            handle: asset.handle,
                            time: asset.time,
                            shape: BoxShape { frame, ..BoxShape::default() },
                            image,
                            tint: asset.tint,
                            opacity: icon.opacity as f32,
                            grows: asset.grows,
                        });
                    })?;
                }
            }
            let count = drawing.commands.len();
            budget = budget.checked_sub(count).ok_or(Error::Limit)?;
            if let Some(Command::Group { children, .. }) = drawing.commands.first_mut() {
                *children = (count - 1) as u32;
            }
            items.push((command.instance, drawing));
        }
        Ok(())
    }
}
