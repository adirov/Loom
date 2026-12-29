use crate::{
    Frame,
    list::{BoxShape, Error},
    runtime::{DisplayLayer, PageLayout},
};
use loom_runtime::{
    layout::tree::{Kind, NIL, bit},
    model::Value,
    session::{EvaluatedProperty, Instance, Session},
    values::Values,
};

pub struct MediaSlot<'a> {
    pub identity: loom_runtime::identity::InstanceId,
    pub source: std::borrow::Cow<'a, str>,
    pub playback: Value,
    pub mode: std::borrow::Cow<'a, str>,
}

pub struct PresentedMedia<'a> {
    pub held: bool,
    pub layer: DisplayLayer,
    pub slot: MediaSlot<'a>,
    pub transform: crate::geometry::Affine,
    pub opacity: f64,
}

pub struct ImageRequest<'a> {
    pub identity: loom_runtime::identity::InstanceId,
    pub name: std::borrow::Cow<'a, str>,
    pub shape: BoxShape,
    pub placement: crate::placement::Placement,
    pub sampling: crate::sampling::Sampling,
    pub mode: std::borrow::Cow<'a, str>,
    pub tint_rgba: Option<u32>,
    pub accent_rgba: u32,
    pub current_rgba: u32,
    pub tint: Value,
    pub symbol: Value,
    pub grayscale: bool,
    pub inline_emoji: bool,
    pub original_colors: bool,
    pub asked: Option<[f64; 2]>,
    pub optional: bool,
    pub bitmap: bool,
    pub placeholder_gradient: Option<[u32; 2]>,
    pub first: Option<First>,
}

/// `holdsFirst`: the first picture of a name stays until the name, the tint or the gray changes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum First {
    Shown,
    Leaving,
}

pub struct PagePaint<'a> {
    pub(crate) vectors: &'a [crate::vector::VectorPicture<'a>],
    instances: &'a [Instance],
    properties: &'a [EvaluatedProperty],
    values: Values<'a>,
}

pub(crate) fn foreground(layout: &PageLayout, mut element: u32) -> loom_runtime::display::Ink {
    let mut foreground = layout.paint(element).foreground;
    while foreground.is_none() {
        element = layout.layout.n(element).parent;
        if element == NIL {
            break;
        }
        foreground = layout.paint(element).foreground;
    }
    foreground
}

impl<'a> PagePaint<'a> {
    pub fn new(session: &'a Session<'_>) -> Self {
        Self {
            vectors: session.document().vectors(),
            instances: session.instances(),
            properties: session.properties(),
            values: session.values(),
        }
    }

    fn properties(&self, layer: &DisplayLayer) -> Result<&'a [EvaluatedProperty], Error> {
        self.instances
            .get(layer.instance as usize)
            .and_then(|i| i.properties.slice(self.properties))
            .ok_or(Error::Index)
    }

    pub(crate) fn checkmark(
        &self,
        layer: &DisplayLayer,
    ) -> Result<Option<(&'a str, bool, bool)>, Error> {
        let props = self.properties(layer)?;
        let Some(name) = checkmark_name(self.values, props) else {
            return Ok(None);
        };
        let selected = self.values.double(last(props, 30)).unwrap_or_default() != 0.;
        let clipped = self.values.truth(last(props, 42)).map_err(|_| Error::Index)?;
        Ok(Some((name, selected, clipped)))
    }

    pub fn image_name(&self, layer: &DisplayLayer) -> Result<Option<&'a str>, Error> {
        match last(self.properties(layer)?, 29) {
            Value::String(id) => self.values.string(id).map(Some).map_err(|_| Error::Index),
            Value::Null => Ok(None),
            _ => Err(Error::Resource),
        }
    }

    fn text(&self, value: Value) -> Result<std::borrow::Cow<'a, str>, Error> {
        match value {
            Value::Null => Ok(std::borrow::Cow::Borrowed("")),
            Value::String(id) => self
                .values
                .string(id)
                .map(std::borrow::Cow::Borrowed)
                .map_err(|_| Error::Index),
            other => self
                .values
                .text(other)
                .map(std::borrow::Cow::Owned)
                .map_err(|_| Error::Index),
        }
    }

    pub fn shown_image_name(&self, layout: &PageLayout, layer: &DisplayLayer) -> Result<std::borrow::Cow<'a, str>, Error> {
        self.text(last(self.properties(layer)?, layout.state_image(layer.element).unwrap_or(29)))
    }

    pub fn image(
        &self,
        layout: &PageLayout,
        layer: &DisplayLayer,
        op: crate::runtime::Op,
    ) -> Result<ImageRequest<'a>, Error> {
        let crate::runtime::Op::Picture { frame, .. } = op else {
            return Err(Error::Resource);
        };
        let instance = self
            .instances
            .get(layer.instance as usize)
            .ok_or(Error::Index)?;
        if layout.element(layer.instance as usize) != Some(layer.element)
            || instance.kind != Kind::Image as u8
        {
            return Err(Error::Index);
        }
        let name_key = layout.state_image(layer.element).unwrap_or(29);
        let [name, mode, clip, sampling, tint, symbol, gray, colors, first] =
            image_properties(self.properties(layer)?, name_key);
        let name = self.text(name)?;
        let mode = self.text(mode)?;
        let placement = crate::placement::Placement::parse(&mode).unwrap_or_default();
        let paint = layout.paint(layer.element);
        let foreground = foreground(layout, layer.element);
        let packed = |color| crate::runtime::packed(color, 1.);
        let clip = self.values.truth(clip).map_err(|_| Error::Index)?;
        let shape = if clip || placement.clips() {
            self.corners(layout, &DisplayLayer { frame, ..*layer })?
        } else {
            BoxShape {
                frame,
                ..Default::default()
            }
        };
        let sampling = crate::sampling::Sampling::from(self.text(sampling)?.as_ref());
        Ok(ImageRequest {
            identity: instance.identity,
            name,
            shape,
            placement,
            sampling,
            mode,
            tint_rgba: paint.tint.shown().map(|ink| packed(layout.theme.rgba(ink))),
            accent_rgba: packed(layout.theme.color(foreground, "accent")),
            current_rgba: packed(layout.theme.color(foreground, "text")),
            tint,
            symbol,
            grayscale: self.values.truth(gray).map_err(|_| Error::Index)?,
            inline_emoji: false,
            original_colors: self.text(colors)? == "original",
            asked: layout.asked_size(layer.element),
            optional: false,
            bitmap: false,
            placeholder_gradient: None,
            first: self.values.truth(first).map_err(|_| Error::Index)?.then_some(First::Shown),
        })
    }

    pub fn sampling(&self, layer: &DisplayLayer) -> Result<crate::sampling::Sampling, Error> {
        let instance = self
            .instances
            .get(layer.instance as usize)
            .ok_or(Error::Index)?;
        let props = instance
            .properties
            .slice(self.properties)
            .ok_or(Error::Index)?;
        Ok(crate::sampling::Sampling::from(
            self.text(last(props, 251))?.as_ref(),
        ))
    }

    pub fn media_geometry(
        layout: &PageLayout,
        layer: &DisplayLayer,
    ) -> Result<(Frame, crate::runtime::Size), Error> {
        let tree = &layout.layout.tree;
        let node = tree.nodes.get(layer.element as usize).ok_or(Error::Index)?;
        let padding = layout.insets(layer.element);
        let inset = |frame: Frame| Frame {
            x: frame.x + padding.leading,
            y: frame.y + padding.top,
            width: (frame.width - padding.horizontal()).max(0.),
            height: (frame.height - padding.vertical()).max(0.),
        };
        let target = inset(node.frame);
        let [width, height] = layout.asked_size(layer.element).unwrap_or([target.width, target.height]);
        let request = crate::runtime::Size { width, height };
        Ok((inset(layer.frame), request))
    }

    pub fn presented_media<'s>(
        &'s self,
        layout: &'s PageLayout,
        display: &'s crate::runtime::Display,
    ) -> impl Iterator<Item = Result<(DisplayLayer, MediaSlot<'a>), Error>> + 's {
        let scene = display.drawing();
        let commands = scene.into_iter().flat_map(|drawing| &drawing.commands);
        let shown = commands.filter_map(move |command| {
            let crate::drawing::Step::Control {
                kind: Kind::Media,
                frame,
            } = command.step
            else {
                return None;
            };
            let layer = DisplayLayer {
                element: command.element,
                instance: command.instance,
                frame,
                clip: frame,
                opacity: 1.,
                ops: 0,
            };
            self.media_slot(&layer)
                .transpose()
                .map(|s| s.map(|slot| (layer, slot)))
        });
        let flat = display.layers.iter().take(if scene.is_none() {
            display.layers.len()
        } else {
            0
        });
        let mut flights = display.flight_groups().iter().peekable();
        let mut hidden_until = 0;
        shown.chain(flat.enumerate().filter_map(move |(index, layer)| {
            while let Some(group) = flights.next_if(|group| group.start as usize <= index) {
                if group.opacity <= 0.001 {
                    hidden_until = hidden_until.max(group.start.saturating_add(group.count) as usize);
                }
            }
            if index < hidden_until || layer.opacity <= 0. {
                return None;
            }
            self.visible_media_slot(layout, layer)
                .transpose()
                .map(|s| s.map(|slot| (*layer, slot)))
        }))
    }

    pub fn presented_media_places(
        &self,
        layout: &PageLayout,
        display: &crate::runtime::Display,
    ) -> Result<Vec<PresentedMedia<'a>>, Error> {
        self.media_places(layout, display, false)
    }

    pub fn visit_controls(
        &self,
        layout: &PageLayout,
        drawing: &crate::drawing::Scene,
        include_held: bool,
        wanted: impl Fn(Kind) -> bool,
        visit: impl FnMut(usize, Kind, DisplayLayer, crate::geometry::Affine, f64, bool, bool) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.walk_controls(layout, drawing, include_held, false, wanted, visit)
    }

    pub fn visit_texts(
        &self,
        layout: &PageLayout,
        drawing: &crate::drawing::Scene,
        mut visit: impl FnMut(DisplayLayer, crate::geometry::Affine, f64),
    ) -> Result<(), Error> {
        self.walk_controls(layout, drawing, false, true, |kind| kind == Kind::Text, |_, _, layer, transform, opacity, _, _| {
            visit(layer, transform, opacity);
            Ok(())
        })
    }

    fn walk_controls(
        &self,
        layout: &PageLayout,
        drawing: &crate::drawing::Scene,
        include_held: bool,
        texts: bool,
        wanted: impl Fn(Kind) -> bool,
        mut visit: impl FnMut(usize, Kind, DisplayLayer, crate::geometry::Affine, f64, bool, bool) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut transform = crate::geometry::Affine::IDENTITY;
        let mut opacity = 1.;
        let mut stack: Vec<(usize, crate::geometry::Affine, f64)> = Vec::new();
        let mut hidden_until = 0;
        let mut projected_until = 0;
        for (index, command) in drawing.commands.iter().enumerate() {
            if !include_held && index < hidden_until {
                continue;
            }
            while let Some(&(end, saved_t, saved_a)) = stack.last() {
                if end > index {
                    break;
                }
                stack.pop();
                transform = saved_t;
                opacity = saved_a;
            }
            let step = match command.step {
                crate::drawing::Step::Content(crate::runtime::Op::Picture { frame, .. })
                    if wanted(Kind::Image) && self.instances.get(command.instance as usize).is_some_and(|item| item.kind == Kind::Image as u8) =>
                {
                    crate::drawing::Step::Control { kind: Kind::Image, frame }
                }
                crate::drawing::Step::Content(crate::runtime::Op::Text { frame, .. }) if texts => {
                    crate::drawing::Step::Control { kind: Kind::Text, frame }
                }
                step => step,
            };
            match step {
                crate::drawing::Step::Group { effect, end } => match effect {
                    crate::drawing::Effect::Transform(_) | crate::drawing::Effect::Project { .. } => {
                        if matches!(effect, crate::drawing::Effect::Project { .. }) {
                            projected_until = projected_until.max(end as usize);
                        }
                        let Some(t) = drawing.flat_turn(effect) else { continue };
                        stack.push((end as usize, transform, opacity));
                        let next = crate::geometry::Affine {
                            a: t.a,
                            b: t.b,
                            c: t.c,
                            d: t.d,
                            tx: t.tx,
                            ty: t.ty,
                        };
                        transform = next.then(transform);
                    }
                    crate::drawing::Effect::Opacity(_) if drawing.exits.unseen.binary_search(&index).is_ok() => {
                        hidden_until = hidden_until.max(end as usize);
                    }
                    crate::drawing::Effect::Opacity(by) => {
                        stack.push((end as usize, transform, opacity));
                        opacity *= by;
                    }
                    crate::drawing::Effect::Clip(_) | crate::drawing::Effect::Viewport(_)
                        if layout
                            .layout
                            .tree
                            .nodes
                            .get(command.element as usize)
                            .is_some_and(|node| matches!(node.kind, Kind::Scroll | Kind::HScroll)) =>
                    {
                        stack.push((end as usize, transform, opacity));
                        let offset = layout.layout.tree.offset(command.element);
                        let [x, y] = crate::clip::scroll_shift(
                            transform,
                            [offset.x, offset.y],
                            layout.layout.scale,
                        );
                        let next = crate::geometry::Affine {
                            tx: x,
                            ty: y,
                            ..crate::geometry::Affine::IDENTITY
                        };
                        transform = next.then(transform);
                    }
                    _ => {}
                },
                crate::drawing::Step::Control { kind, frame } if wanted(kind) => {
                    let layer = DisplayLayer {
                        element: command.element,
                        instance: command.instance,
                        frame,
                        clip: frame,
                        opacity: 1.,
                        ops: 0,
                    };
                    let held = index < hidden_until && !layout.prepares_entering_media();
                    visit(index, kind, layer, transform, opacity, held, index < projected_until)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn media_places(
        &self,
        layout: &PageLayout,
        display: &crate::runtime::Display,
        include_held: bool,
    ) -> Result<Vec<PresentedMedia<'a>>, Error> {
        let mut found = Vec::new();
        if let Some(drawing) = display.drawing() {
            self.visit_controls(layout, drawing, include_held, |kind| kind == Kind::Media, |_, _, layer, transform, opacity, held, _| {
                if let Some(slot) = self.media_slot(&layer)? {
                    found.push(PresentedMedia { held, layer, slot, transform, opacity });
                }
                Ok(())
            })?;
            for command in &drawing.entering_media {
                let crate::drawing::Step::Control { frame, .. } = command.step else { continue };
                let (element, instance) = (command.element, command.instance);
                let layer = DisplayLayer { element, instance, frame, clip: frame, opacity: 0., ops: 0 };
                if let Some(slot) = self.media_slot(&layer)? {
                    found.push(PresentedMedia { held: false, layer, slot, transform: crate::geometry::Affine::IDENTITY, opacity: 0. });
                }
            }
            return Ok(found);
        }
        for entry in self.presented_media(layout, display) {
            let (layer, slot) = entry?;
            found.push(PresentedMedia {
                held: false,
                layer,
                slot,
                transform: crate::geometry::Affine::IDENTITY,
                opacity: layer.opacity,
            });
        }
        Ok(found)
    }

    pub fn visible_media_slot(
        &self,
        layout: &PageLayout,
        layer: &DisplayLayer,
    ) -> Result<Option<MediaSlot<'a>>, Error> {
        let Some(slot) = self.media_slot(layer)? else {
            return Ok(None);
        };
        let nodes = &layout.layout.tree.nodes;
        let mut element = layer.element;
        for _ in 0..nodes.len() {
            let parent = nodes.get(element as usize).ok_or(Error::Index)?.parent;
            if parent == loom_runtime::layout::tree::NIL {
                return Ok(Some(slot));
            }
            if parent as usize >= nodes.len() {
                return Err(Error::Index);
            }
            if layout.paint(parent).opacity <= 0. {
                return Ok(None);
            }
            element = parent;
        }
        Err(Error::Index)
    }

    pub fn media_slot(&self, layer: &DisplayLayer) -> Result<Option<MediaSlot<'a>>, Error> {
        let instance = self
            .instances
            .get(layer.instance as usize)
            .ok_or(Error::Index)?;
        if Kind::from_code(instance.kind) != Some(Kind::Media) {
            return Ok(None);
        }
        let props = self.properties(layer)?;
        let image = self.text(last(props, 29))?;
        Ok(Some(MediaSlot {
            identity: instance.identity,
            source: if image.is_empty() {
                self.text(last(props, 0))?
            } else {
                image
            },
            playback: last(props, 170),
            mode: self.text(last(props, 126))?,
        }))
    }

    pub fn hosted_pages<'page>(
        &self,
        display: &crate::runtime::Display,
        into: &mut Vec<crate::runtime::HostedPage<'page>>,
        mut resolve: impl FnMut(
            &DisplayLayer,
            MediaSlot<'a>,
        ) -> Result<Option<crate::runtime::RuntimeFrame<'page>>, Error>,
    ) -> Result<(), Error> {
        into.clear();
        if !display.is_complete() || display.layers.len() > crate::list::MAX_COMMANDS {
            return Err(Error::Limit);
        }
        for layer in &display.layers {
            let slot = match self.media_slot(layer) {
                Ok(Some(slot)) => slot,
                Ok(None) => continue,
                Err(e) => {
                    into.clear();
                    return Err(e);
                }
            };
            match resolve(layer, slot) {
                Ok(Some(page)) => into.push(crate::runtime::HostedPage {
                    instance: layer.instance,
                    page,
                }),
                Ok(None) => {}
                Err(e) => {
                    into.clear();
                    return Err(e);
                }
            }
        }
        into.sort_unstable_by_key(|h| h.instance);
        if into.windows(2).any(|p| p[0].instance == p[1].instance) {
            into.clear();
            return Err(Error::Index);
        }
        Ok(())
    }

    pub fn corners(&self, layout: &PageLayout, layer: &DisplayLayer) -> Result<BoxShape, Error> {
        if layout.element(layer.instance as usize) != Some(layer.element) {
            return Err(Error::Index);
        }
        if let Some((radii, smooth)) = layout.moving_corners(layer.element) {
            return fitted(layer.frame, radii, if smooth { "continuous" } else { "" });
        }
        let props = self.properties(layer)?;
        let values = self.values;
        let node = layout.layout.tree.n(layer.element);
        let flip = layout.pose(layer.element).flips
            || matches!(node.kind, Kind::Toggle | Kind::StepSlider)
            || (node.kind == Kind::Slider
                && !values.truth(last(props, 188)).map_err(|_| Error::Index)?);
        let mirrored = node.has(bit::RTL) && !flip;
        let mut all = values
            .double(last(props, 19))
            .filter(|n| n.is_finite())
            .unwrap_or(0.);
        let mut radii = [None; 4];
        let mut curve = "";
        if let Value::Record(id) = last(props, 109) {
            let (keys, items) = values.record(id).map_err(|_| Error::Index)?;
            for (&key, &value) in keys.iter().zip(items) {
                let name = values.string(key).map_err(|_| Error::Index)?;
                match name {
                    "all" => {
                        if let Some(n) = values.double(value) {
                            all = n
                        }
                    }
                    "curve" => {
                        if let Value::String(id) = value {
                            curve = values.string(id).map_err(|_| Error::Index)?;
                        }
                    }
                    "topLeading" => radii[0] = values.double(value),
                    "topTrailing" => radii[1] = values.double(value),
                    "bottomTrailing" => radii[2] = values.double(value),
                    "bottomLeading" => radii[3] = values.double(value),
                    _ => {}
                }
            }
        }
        let mut radii = radii.map(|r| r.unwrap_or(all).max(0.));
        if mirrored {
            radii.swap(0, 1);
            radii.swap(2, 3);
        }
        fitted(layer.frame, radii, curve)
    }
}

pub fn checkmark_name<'a>(values: Values<'a>, props: &[EvaluatedProperty]) -> Option<&'a str> {
    let Value::String(id) = last(props, 140) else {
        return None;
    };
    values.string(id).ok().filter(|name| !name.is_empty())
}

fn image_properties(props: &[EvaluatedProperty], name_key: u16) -> [Value; 9] {
    let mut values = [Value::Null; 9];
    for property in props.iter().filter(|p| p.action.is_none()) {
        if property.key == name_key {
            values[0] = property.value;
        }
        let index = match property.key {
            126 => 1,
            42 => 2,
            251 => 3,
            50 => 4,
            270 => 5,
            281 => 6,
            282 => 7,
            280 => 8,
            _ => continue,
        };
        values[index] = property.value;
    }
    values
}

fn last(props: &[EvaluatedProperty], key: u16) -> Value {
    props
        .iter()
        .rev()
        .find(|p| p.key == key && p.action.is_none())
        .map_or(Value::Null, |p| p.value)
}

fn fitted(frame: Frame, mut radii: [f64; 4], curve: &str) -> Result<BoxShape, Error> {
    let (w, h) = (frame.width, frame.height);
    if curve == "path" {
        let [tl, tr, br, bl] = radii;
        let mut factor = 1f64;
        for (side, total) in [(w, tl + tr), (w, bl + br), (h, tl + bl), (h, tr + br)] {
            if total > side {
                factor = factor.min(side.max(0.) / total);
            }
        }
        radii = radii.map(|v| v * factor);
    } else {
        let half = w.min(h).max(0.) * 0.5;
        radii = radii.map(|v| v.min(half));
    }
    let radii = radii.map(|v| v as f32);
    if radii.iter().any(|v| !v.is_finite()) {
        return Err(Error::Geometry);
    }
    Ok(BoxShape {
        frame,
        radii,
        smooth: curve == "continuous",
    })
}

pub(crate) fn visible_ops(
    display: &crate::runtime::Display,
    mut visit: impl FnMut(u32, &DisplayLayer, crate::runtime::Op) -> Result<(), Error>,
) -> Result<(), Error> {
    use crate::list::MAX_COMMANDS;
    if !display.is_complete()
        || display.layers.len() > MAX_COMMANDS
        || display.ops.len() > MAX_COMMANDS
    {
        return Err(Error::Limit);
    }
    if display
        .layers
        .first()
        .map_or(!display.ops.is_empty(), |l| l.ops != 0)
    {
        return Err(Error::Index);
    }
    if let Some(scene) = display.drawing() {
        // Delayed replicas record the same layer once per copy. Resource
        // lookup is keyed by the layer instance, so only register it once.
        use loom_runtime::display::{Effect, Step};
        let mut clip = None;
        let mut replica_ends = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (index, command) in scene.commands.iter().enumerate() {
            while replica_ends.last().is_some_and(|&end| end <= index) {
                replica_ends.pop();
            }
            if let Step::Group { effect, end } = command.step {
                if matches!(effect, Effect::Replica { .. }) { replica_ends.push(end as usize); }
                clip = match effect {
                    Effect::Clip(shell) => Some((end as usize, shell.frame)),
                    _ => None,
                };
            }
            if let Step::Content(op) = command.step {
                if !replica_ends.is_empty() && !seen.insert((command.element, command.instance)) {
                    continue;
                }
                let frame = op.frame();
                let layer = DisplayLayer {
                    element: command.element,
                    instance: command.instance,
                    frame,
                    clip: clip.filter(|(end, _)| index < *end).map_or(frame, |(_, clip)| clip),
                    opacity: 1.,
                    ops: 0,
                };
                visit(index as u32, &layer, op)?;
            }
        }
        return Ok(());
    }
    for (i, layer) in display.layers.iter().enumerate() {
        let end = display
            .layers
            .get(i + 1)
            .map_or(display.ops.len(), |next| next.ops as usize);
        let ops = display
            .ops
            .get(layer.ops as usize..end)
            .ok_or(Error::Index)?;
        if layer.opacity > 0. {
            for &op in ops {
                visit(u32::MAX, layer, op)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn image_properties_match_independent_last_declarations() {
        use loom_runtime::model::ActionId;
        let keys = [29, 177, 178, 126, 42, 251, 50, 270, 281, 282, 280, 5];
        for start in 0..32 {
            let props: Vec<_> = (0..start * 3).map(|i| EvaluatedProperty {
                key: keys[(i * 7 + start) % keys.len()],
                value: Value::Int(i as i64),
                action: (i % 5 == 3).then_some(ActionId(0)),
                binding: None,
            }).collect();
            for name_key in [29, 177, 178] {
                let expected = [name_key, 126, 42, 251, 50, 270, 281, 282, 280]
                    .map(|key| last(&props, key));
                assert_eq!(image_properties(&props, name_key), expected);
            }
        }
    }

    #[test]
    fn whole_corner_pairs_share_the_limiting_scale() {
        let frame = Frame {
            x: 0.,
            y: 0.,
            width: 20.,
            height: 32.,
        };
        assert_eq!(
            fitted(frame, [20., 20., 0., 0.], "path").unwrap().radii,
            [10., 10., 0., 0.]
        );
        assert_eq!(
            fitted(frame, [16., 0., 0., 6.], "path").unwrap().radii,
            [16., 0., 0., 6.]
        );
        let s = fitted(frame, [16., 0., 0., 6.], "continuous").unwrap();
        assert_eq!(s.radii, [10., 0., 0., 6.]);
        assert!(s.smooth);
    }
}
