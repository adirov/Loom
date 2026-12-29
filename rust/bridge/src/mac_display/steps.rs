use super::{Node, PathRows, Place, Snapshot, Style, Tree};
use crate::page::ControlResources;
use loom_render::{
    TableRange,
    list::{Command, DisplayList, Error, Gradient, Layer, Quad, Surface},
    page_images::PageImages,
    step_fills::{Label, StepFills},
};
use loom_runtime::{
    controls::step_slider,
    display::{Pixels, Scene, pie_particle_places},
    hashing::Map,
    layout::tree::Kind,
    model::{Frame, Value},
};
use std::sync::Arc;

/// The chart pictures of the last frame. A chart with the same drawing keeps its picture.
#[derive(Default)]
pub(super) struct ChartCache {
    now: Map<(u64, usize), ChartPicture>,
    before: Map<(u64, usize), ChartPicture>,
}

struct ChartPicture {
    surface: Surface,
    drawing: Arc<StepFills>,
    ink: Vec<Command>,
    image: Arc<Pixels>,
}

impl ChartCache {
    const PREVIEW: usize = 2;

    pub(super) fn begin(&mut self) {
        std::mem::swap(&mut self.now, &mut self.before);
        self.now.clear();
    }

    /// Lets go of the pictures of charts that left the page.
    pub(super) fn end(&mut self) {
        self.before.clear();
    }

    fn picture(
        &mut self,
        key: (u64, usize),
        drawing: &Arc<StepFills>,
        ink: Vec<Command>,
        frame: Frame,
        scale: f64,
        remaining: &mut usize,
    ) -> Option<Arc<Pixels>> {
        let surface =
            Surface { width: frame.width as f32, height: frame.height as f32, scale: scale as f32, effects: true };
        let width = (surface.width * surface.scale).ceil() as u32;
        let height = (surface.height * surface.scale).ceil() as u32;
        *remaining = remaining.checked_sub(width.checked_mul(height)? as usize)?;
        let list = DisplayList { commands: &ink, text: &[], ..drawing.list() };
        let kept = self.before.remove(&key).filter(|old| {
            old.surface == surface && same_ink(&DisplayList { commands: &old.ink, text: &[], ..old.drawing.list() }, &list)
        });
        let image = if let Some(old) = kept {
            old.image
        } else {
            let image = loom_render::software::paint(surface, list, &Default::default()).ok()?;
            if image.bgra().len() != (width * height) as usize * 4 {
                return None;
            }
            Arc::new(Pixels { width, height, bgra: image.bgra().to_vec() })
        };
        self.now.insert(key, ChartPicture { surface, drawing: drawing.clone(), ink, image: image.clone() });
        Some(image)
    }
}

/// Compares what the commands draw, not where their rows are, so a moving crosshair keeps the plot.
fn same_ink(a: &DisplayList<'_>, b: &DisplayList<'_>) -> bool {
    fn rows<T: PartialEq>(a: &[T], at: TableRange, b: &[T], to: TableRange) -> bool {
        let cut = |start: u32, count: u32| start as usize..start as usize + count as usize;
        matches!(
            (a.get(cut(at.start, at.count)), b.get(cut(to.start, to.count))),
            (Some(a), Some(b)) if a == b
        )
    }
    let gradient = |x: Option<Gradient>, y: Option<Gradient>| match (x, y) {
        (None, None) => true,
        (Some(x), Some(y)) => x.angle == y.angle && rows(a.stops, x.stops, b.stops, y.stops),
        _ => false,
    };
    a.commands.len() == b.commands.len()
        && a.commands.iter().zip(b.commands).all(|(x, y)| match (*x, *y) {
            (Command::Quad(x), Command::Quad(y)) => {
                a.whole.quads.get(x as usize) == b.whole.quads.get(y as usize) && matches!((a.quads.get(x as usize), b.quads.get(y as usize)), (Some(x), Some(y))
                    if Quad { gradient: None, ..*x } == (Quad { gradient: None, ..*y }) && gradient(x.gradient, y.gradient))
            }
            (Command::Path(x), Command::Path(y)) => {
                matches!((a.paths.get(x as usize), b.paths.get(y as usize)), (Some(x), Some(y))
                    if x.style == y.style
                        && x.color == y.color
                        && x.transform == y.transform
                        && gradient(x.gradient, y.gradient)
                        && rows(a.verbs, x.verbs, b.verbs, y.verbs)
                        && rows(a.coordinates, x.coordinates, b.coordinates, y.coordinates))
            }
            (Command::Shadow(x), Command::Shadow(y)) => {
                matches!((a.shadows.get(x as usize), b.shadows.get(y as usize)), (Some(x), Some(y)) if x == y)
            }
            (Command::Group { layer: x, children: n }, Command::Group { layer: y, children: m }) => {
                n == m
                    && a.whole.layers.get(x as usize) == b.whole.layers.get(y as usize)
                    && match (a.layers.get(x as usize), b.layers.get(y as usize)) {
                        (Some(Layer::Clip(x)), Some(Layer::Clip(y))) => x == y,
                        (Some(Layer::RoundedClip(x)), Some(Layer::RoundedClip(y))) => x == y,
                        _ => false,
                    }
            }
            _ => false,
        })
}

fn rgba(color: u32) -> [f64; 4] {
    color.to_be_bytes().map(|v| f64::from(v) / 255.)
}

pub(super) fn chart_preview(
    page: &Snapshot<'_, '_>,
    cmd: &loom_runtime::display::Command,
    frame: Frame,
    scale: f64,
    remaining: &mut usize,
    identity: u64,
    cache: &mut ChartCache,
) -> Option<Option<Arc<Pixels>>> {
    let source = cmd.chart(page.session, page.layout).ok()??;
    let local = Frame { x: 0., y: 0., ..frame };
    let Some(drawing) = StepFills::step_preview(&source, page, local).ok()? else {
        return Some(None);
    };
    let ink = drawing.list().commands.to_vec();
    Some(Some(cache.picture((identity, ChartCache::PREVIEW), &Arc::new(drawing), ink, frame, scale, remaining)?))
}

fn pie_sections<'a>(
    page: &'a Snapshot<'_, '_>,
    scene: &'a Scene,
    cmd: &loom_runtime::display::Command,
    frame: Frame,
    identity: u64,
    labels: &mut ControlResources<'_>,
    tree: &mut Tree,
    reserve: &mut impl FnMut(u64, u32) -> Option<(Place, u64)>,
    parts: &mut Vec<Node>,
) -> Option<loom_runtime::display::PieLabels<'a>> {
    let mut rings = Vec::new();
    let pie = cmd.pie_layers(page.layout, scene, |ring| rings.push(ring))?;
    let origin = pie.layout.chart_frame();
    let area = Frame {
        x: frame.x + origin.x, y: frame.y + origin.y, width: origin.width, height: origin.height,
    };
    let node = |kind| {
        let mut n = Node { identity, instance: cmd.instance, ..Node::default() };
        n.style.kind = kind;
        n.style.rect(area);
        n
    };
    let close = [4., 0., 0., 0., 0., 0., 0.];
    let arc = |radius, from, to| [super::ARC_ROW, 100., 100., radius, from, to, f64::from(to < from)];
    for ring in rings {
        let sector = ring.sector;
        let outer = arc(sector.radius, sector.start, sector.end);
        let inner = arc(pie.layout.inner_radius(), sector.end, sector.start);
        let mut mask = node(21);
        mask.path = PathRows::Owned(vec![outer, inner, close]);
        mask.style.flags = 4;
        mask.style.color = [1.; 4];
        mask.children = tree.take_children();
        let mut gradient = node(16);
        gradient.style.args = [0.5, 0.5, 1., 1., 0., 0.];
        gradient.stops = tree.take_stops();
        gradient.stops.extend(ring.stops.map(|(at, [r, g, b, a])| [at, r, g, b, a]));
        let (place, id) = reserve(identity, 16)?;
        tree.add(id, gradient, place);
        mask.children.push(id);
        if ring.width > 0. {
            let mut outline = node(20);
            outline.style.flags = 8 | 16;
            outline.style.radii = ring.stroke;
            outline.style.args = [ring.width, 0., 1., 0., 0., 0.];
            outline.path = PathRows::Owned(vec![[0., 100., 100., 0., 0., 0., 0.], outer, close]);
            let (place, id) = reserve(identity, 20)?;
            tree.add(id, outline, place);
            mask.children.push(id);
        }
        if let Some(particle) = pie.particles.iter().find(|p| p.sector.index == sector.index)
            && let Some(name) = scene.arts.get(particle.art as usize)
            && let Some(size) = labels.icon(name)
        {
            for place in pie_particle_places(particle.sector, [size.width, size.height], pie.drifted) {
                if place.alpha <= 0. || place.size.iter().any(|v| !v.is_finite() || *v <= 0. || *v > 1e7) {
                    continue;
                }
                let (sin, cos) = place.rotation.sin_cos();
                let [x, y] = place.position.map(|v| v - 100.);
                let [width, height] = place.size;
                let mut node = Node { identity, instance: cmd.instance, resource: page.resources, ..Node::default() };
                node.style.kind = super::particles::IMAGE;
                node.style.flags = 2;
                node.style.args[0] = place.rotation;
                node.style.color[3] = place.alpha;
                node.style.rect(Frame {
                    x: frame.x + origin.x + 100. + x * cos - y * sin - width / 2.,
                    y: frame.y + origin.y + 100. + x * sin + y * cos - height / 2.,
                    width, height,
                });
                node.name = name.to_string();
                let (slot, id) = reserve(identity, node.style.kind)?;
                tree.add(id, node, slot);
                mask.children.push(id);
            }
        }
        parts.push(mask);
    }
    Some(pie)
}

pub(super) fn chart(
    page: &Snapshot<'_, '_>,
    scene: &Scene,
    cmd: &loom_runtime::display::Command,
    frame: Frame,
    identity: u64,
    labels: &mut ControlResources<'_>,
    scale: f64,
    remaining: &mut usize,
    cache: &mut ChartCache,
    kind: Kind,
    tree: &mut Tree,
    reserve: &mut impl FnMut(u64, u32) -> Option<(Place, u64)>,
) -> Option<Vec<Node>> {
    let local = Frame { x: 0., y: 0., ..frame };
    let mut lines = Vec::new();
    let mut parts = Vec::new();
    let mut has_error = false;
    let drawing = {
        let host = std::cell::RefCell::new(&mut *labels);
        let mut line = |text: &str, size: f32, weight: f32, limit: Option<f64>| {
            let weight = match weight as u32 {
                700 => Some("bold"),
                600 => Some("semibold"),
                500 => Some("medium"),
                _ => None,
            };
            let design = (kind == Kind::PieChart && weight == Some("bold")).then_some("rounded");
            let bounds = host.borrow_mut().measure(text, size, weight, design).ok_or(Error::Index)?;
            let label = Label {
                block: u32::try_from(lines.len()).map_err(|_| Error::Limit)?,
                width: limit.map_or(bounds.width, |w| bounds.width.min(w)),
                height: bounds.height,
                ascent: bounds.height * 0.8,
            };
            lines.push((text.to_owned(), size, weight, design, label.width, bounds.height, label.ascent));
            Ok(label)
        };
        if kind == Kind::PieChart {
            let pie = pie_sections(page, scene, cmd, frame, identity, &mut host.borrow_mut(), tree, reserve, &mut parts)?;
            Some(StepFills::pie(pie, local, |title, size, limit, rounded| {
                line(title, size, if rounded { 700. } else { 400. }, limit)
            }).ok()?)
        } else {
            let source = cmd.chart(page.session, page.layout).ok()??;
            if kind == Kind::ChartLegend {
                StepFills::chart_legend(&source, page, local, |text| {
                    host.borrow_mut().measure(text, 14., Some("medium"), None).map(|s| s.width.ceil()).ok_or(Error::Index)
                }, |text, size, weight| line(text, size, weight, None)).ok()?
            } else if let Some(message) = source.error_message().ok()? {
                has_error = true;
                let color = loom_render::runtime::packed(page.layout.theme.token("secondary"), 1.);
                Some(StepFills::chart_error(local, line(message, 13., 400., None).ok()?, color))
            } else {
                StepFills::step_chart(&source, page, local, |text, size, weight| line(text, size, weight, None)).ok()?
            }
        }
    };
    let Some(drawing) = drawing else { return Some(Vec::new()) };
    let drawing = Arc::new(drawing);
    let list = drawing.list();
    for (index, plane) in drawing.chart_planes().into_iter().enumerate() {
        let mut ink = Vec::new();
        let mut text = Vec::new();
        for (at, command) in plane.iter().enumerate() {
            match *command {
                Command::Text(i) => {
                    let line = list.text.get(i as usize)?;
                    let (title, size, weight, design, width, height, ascent) = lines.get(line.block as usize)?;
                    let mut node = Node { identity, instance: cmd.instance, resource: page.resources, ..Node::default() };
                    let rect = Frame {
                        x: frame.x + f64::from(line.x),
                        y: frame.y + f64::from(line.baseline) - ascent,
                        width: width.ceil().min(frame.width),
                        height: *height,
                    };
                    if has_error {
                        node.style.kind = 9;
                        node.style.rect(Frame {
                            x: rect.x - 0.5,
                            y: rect.y - 0.5,
                            width: (width + 2.).ceil().min((frame.width - 32.).max(0.)),
                            height: (height + 2.).ceil(),
                        });
                        node.style.color = rgba(line.tint?);
                        node.style.args = [f64::from(*size), 0., 1., 0.5, 2., scale];
                        node.name = title.to_owned();
                    } else {
                        let mut color = line.tint?.to_be_bytes();
                        color[3] = (f32::from(color[3]) * line.opacity).round() as u8;
                        place_label(&mut node, labels, i, title, *size, *weight, *design, u32::from_be_bytes(color), rect, scale)?;
                    }
                    text.push(node);
                }
                Command::Group { layer, children } => {
                    let rows = plane.get(at + 1 .. at + 1 + children as usize)?;
                    let children = rows.iter().filter(|c| !matches!(c, Command::Text(_))).count() as u32;
                    if children != 0 {
                        ink.push(Command::Group { layer, children });
                    }
                }
                other => ink.push(other),
            }
        }
        if !ink.is_empty() {
            let image = cache.picture((identity, index), &drawing, ink, frame, scale, remaining)?;
            let mut node = Node { identity, instance: cmd.instance, ..Node::default() };
            node.style.kind = 22;
            node.style.rect(frame);
            node.style.args = [f64::from(image.width), f64::from(image.height), 0., 0., frame.width, frame.height];
            node.pixels = Some(image);
            parts.push(node);
        }
        parts.extend(text);
    }
    Some(parts)
}

pub(super) fn slider(
    page: &Snapshot<'_, '_>,
    cmd: &loom_runtime::display::Command,
    frame: Frame,
    identity: u64,
    labels: &mut ControlResources<'_>,
    scale: f64,
) -> Option<Vec<Node>> {
    let session = page.session;
    let item = session.instances().get(cmd.instance as usize)?;
    let props = item.properties.slice(session.properties())?;
    let value = |key| {
        props
            .iter()
            .rev()
            .find(|p| p.key == key && p.action.is_none())
            .map_or(Value::Null, |p| p.value)
    };
    let values = session.values();
    let mut options = step_slider::options(values, value(65)).ok()?;
    if options.len() > (loom_render::list::MAX_COMMANDS - 5) / 4 || options.any(|v| !v.is_ok_and(|o| o.image == Value::Null)) {
        return None;
    }
    let index = props
        .iter()
        .rev()
        .find(|p| matches!(p.key, 30 | 37) && p.action.is_none())
        .and_then(|p| values.double(p.value))
        .unwrap_or(0.);
    let mut lines = Vec::new();
    let drawing = StepFills::steps(
        page,
        cmd.element,
        frame,
        value(65),
        value(66),
        value(154),
        index,
        page.display.thumb(item.identity),
        &PageImages::default(),
        &mut |title, size, _| {
            let bounds = labels.measure(title, size, None, None).ok_or(Error::Index)?;
            let block = lines.len() as u32;
            lines.push((title.to_owned(), size, bounds));
            Ok(Label {
                block,
                width: bounds.width,
                height: bounds.height,
                ascent: 0.,
            })
        },
    )
    .ok()?;
    let list = drawing.list();
    let mut parts = Vec::with_capacity(list.commands.len() + 1);
    for command in list.commands {
        let mut node = Node {
            identity,
            instance: cmd.instance,
            ..Node::default()
        };
        match *command {
            Command::Quad(i) => {
                let q = list.quads.get(i as usize)?;
                node.style = Style {
                    kind: 28,
                    color: rgba(q.color),
                    radii: q.shape.radii.map(f64::from),
                    flags: u32::from(q.border > 0.),
                    ..Style::default()
                };
                node.style.rect(q.shape.frame);
                if q.border > 0. {
                    parts.push(node.clone());
                    node.style.kind = 31;
                    node.style.color = rgba(q.border_color);
                    node.style.args[0] = f64::from(q.border);
                }
            }
            Command::Text(i) => {
                let line = list.text.get(i as usize)?;
                let (text, size, bounds) = lines.get(line.block as usize)?;
                let color = line.tint?;
                node.resource = page.resources;
                let frame = Frame {
                    x: f64::from(line.x),
                    y: f64::from(line.baseline),
                    width: bounds.width.ceil(),
                    height: bounds.height,
                };
                place_label(&mut node, labels, i, text, *size, None, None, color, frame, scale)?;
            }
            _ => return None,
        }
        parts.push(node);
    }
    Some(parts)
}

fn place_label(
    node: &mut Node,
    labels: &mut ControlResources<'_>,
    index: u32,
    title: &str,
    font: f32,
    weight: Option<&str>,
    design: Option<&str>,
    color: u32,
    frame: Frame,
    scale: f64,
) -> Option<()> {
    node.resource_instance = labels.store(title, font, weight, design, color)?;
    node.identity |= (u64::from(index) + 1) << 40;
    node.name = title.to_owned();
    node.style.kind = 9;
    node.style.rect(frame);
    node.style.color = rgba(color);
    let weight = match weight {
        Some("bold") => 0.4,
        Some("semibold") => 0.3,
        Some("medium") => 0.23,
        _ => 0.,
    };
    node.style.args = [f64::from(font), weight, 1., 0., 0., scale];
    Some(())
}

pub(super) fn segments(
    scene: &loom_runtime::display::Scene,
    page: &Snapshot<'_, '_>,
    cmd: &loom_runtime::display::Command,
    frame: Frame,
    identity: u64,
    labels: &mut ControlResources<'_>,
    scale: f64,
) -> Option<(Vec<Node>, f64, Option<Frame>)> {
    let (titles, rtl) = page.layout.segment_titles(cmd.element)?;
    if titles.glass.is_some() {
        return None;
    }
    let size = titles.font_size();
    let mut bounds = Vec::with_capacity(titles.labels.len());
    let mut widths = Vec::with_capacity(titles.labels.len());
    for title in &titles.labels {
        let mut label = labels.measure(title, size, Some("medium"), None)?;
        label.width = label.width.ceil();
        widths.push(titles.item(bounds.len(), label).width);
        bounds.push(label);
    }
    let layout = titles.layout(frame, rtl, &widths);
    let offset = scene.segment_offset(page.layout, cmd.element);
    let placed = |r: Frame| Frame {
        x: frame.x + r.x,
        y: frame.y + r.y,
        ..r
    };
    let theme = &page.layout.theme;
    let mut parts = Vec::with_capacity(titles.labels.len() + 2);
    let mut style = Style {
        kind: 40,
        ..Style::default()
    };
    style.rect(frame);
    style.args[5] = scale;
    let mut track = Node {
        identity: identity | (u64::from(theme.dark) << 55),
        instance: cmd.instance,
        ..Node::default()
    };
    if let Some(color) = titles.track(theme) {
        style.kind = 28;
        style.color = color;
        style.radii = [frame.height / 2.; 4];
    } else {
        (track.resource_instance, track.look) = labels.panel(page.session, cmd.instance)?;
        track.resource = page.resources;
    }
    track.style = style;
    parts.push(track);
    let playback = scene.selection_playback(page.layout, cmd.element, &layout);
    let shown = scene.shown_segment(page.layout, cmd.element);
    if let Some(pill) = playback.as_ref().map(|(frame, _)| *frame).or_else(|| scene.selection_pill(page.layout, cmd.element, &layout)) {
        let mut style = Style {
            kind: 28,
            color: titles.pill_color(theme, [1.; 4]),
            radii: [pill.height / 2.; 4],
            flags: 1,
            ..Style::default()
        };
        style.rect(placed(pill));
        parts.push(Node {
            looped: playback.map(|(_, plan)| Box::new((plan, loom_runtime::display::LoopPart::Turn))),
            identity,
            instance: cmd.instance,
            style,
            ..Node::default()
        });
    }
    let icons = scene.segment_icons(page.layout, cmd.element);
    let mut pictures = icons.into_iter().peekable();
    for (index, (slot, label)) in layout.slots(offset).zip(bounds).enumerate() {
        let mut node = Node {
            identity,
            instance: cmd.instance,
            resource: page.resources,
            ..Node::default()
        };
        let origin = titles.label(&layout, titles.item(index, label), slot, scale);
        let rect = titles.contents(&layout, index, label, origin, scale, None);
        place_label(
            &mut node,
            labels,
            index as u32,
            &titles.labels[index],
            size,
            Some("medium"),
            None,
            loom_render::runtime::packed(titles.ink(theme, shown == Some(index), [1.; 4]), 1.),
            placed(rect),
            scale,
        )?;
        parts.push(node);
        while let Some(icon) = pictures.next_if(|icon| icon.tab == index) {
            if icon.opacity <= 0. { continue; }
            let rect = titles.contents(&layout, index, label, origin, scale, Some(&icon));
            let resource_instance = labels.keep(crate::page::host::segment_picture(&icon.name)?)?;
            const FRAME_PICTURE: u64 = 1 << 54;
            const KEPT_PICTURE: u64 = 1 << 55;
            let copies = u64::from(super::MOST_COPIES) + 1;
            let picture = if (1..KEPT_PICTURE / copies).contains(&icon.serial) {
                KEPT_PICTURE | (icon.serial * copies) | (identity >> super::COPY_SHIFT)
            } else {
                FRAME_PICTURE | u64::from(resource_instance)
            };
            let mut image = Node {
                identity: picture,
                instance: cmd.instance,
                resource: page.resources,
                resource_instance,
                name: icon.name,
                ..Node::default()
            };
            image.style.kind = 10;
            image.style.flags = 64;
            image.style.args[0] = icon.opacity;
            image.style.rect(placed(rect));
            parts.push(image);
        }
    }
    Some((
        parts,
        if titles.disabled { 0.45 } else { 1. },
        (layout.maximum > 0.).then_some(frame),
    ))
}

#[cfg(test)]
mod tests {
    use super::super::Presenter;
    use crate::page::{host::tests::hosted_document, motion_tests::{hover, test_document}};

    #[test]
    fn direct_pie_uses_sector_paths_and_native_labels_instead_of_a_control() {
        let document = test_document(r##"ZStack {
            PieChart([["id": 1, "count": 60, "color": "#3478F6"],
                      ["id": 2, "count": 40, "color": "#FF9500"]], text: "12").lineWidth(1).frame(width: 300, height: 200)
        }"##);
        let id = crate::page::host::tests::hosted_surface(&document, 4, 4);
        let mut presenter = Presenter::default();
        for direct in [false, true] {
            presenter.direct_controls = direct;
            let tree = crate::page::with_display(id, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
                .flatten()
                .unwrap();
            let nodes = || tree.nodes.iter().map(|(_, n)| n);
            assert!(!nodes().any(|n| n.style.kind == 13));
            assert_eq!(nodes().filter(|n| n.style.kind == 21 && n.style.flags & 4 != 0 && n.path.len() == 3).count(), 2);
            assert_eq!(nodes().filter(|n| n.style.kind == 20 && n.style.flags & 8 != 0).count(), 2);
            for label in ["60%", "40%", "1", "2"] {
                assert!(nodes().any(|n| n.style.kind == 9 && n.name == label && n.resource_instance != 0), "{label}: {:?}", nodes().filter(|n| n.style.kind == 9).map(|n| &n.name).collect::<Vec<_>>());
            }
        }
        crate::free(id);
    }

    #[test]
    fn direct_chart_layers_include_the_plot_and_hosted_labels() {
        for kind in ["line", "bars", "stackedBars", "percent", "step", "pie", "area", "stackedArea"] {
            let document = test_document(&format!(
                r##"VStack {{
                    Chart(type: .{kind}, series: [["id":"a", "name":"Alpha", "color":"#2ea6ff", "values":[10,20,30,40]]],
                          x: [1704067200,1704153600,1704240000,1704326400]).frame(width: 240, height: 180)
                    ChartLegend(series: [["id":"a", "name":"Alpha", "color":"#2ea6ff"], ["id":"b", "name":"Beta", "color":"#ff4455"]]).frame(width: 240, height: 40)
                }}"##
            ));
            let id = hosted_document(&document, 4);
            let mut presenter = Presenter::default();
            presenter.direct_controls = true;
            let tree = crate::page::with_display(id, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
                .flatten()
                .unwrap();
            let nodes = || tree.nodes.iter().map(|(_, n)| n);
            assert!(!nodes().any(|n| n.style.kind == 13), "{kind}");
            let image = nodes().filter_map(|n| n.pixels.as_deref()).find(|img| img.height == 360).unwrap();
            assert!(image.bgra.chunks_exact(4).any(|p| p[0] > p[2] && p[3] > 0), "{kind}");
            assert!(nodes().any(|n| n.style.kind == 9 && n.name == "✓ Alpha"), "{kind}");
            assert!(nodes().any(|n| n.style.kind == 9 && n.name == "✓ Beta"), "{kind}");
            assert!(nodes().any(|n| n.style.kind == 9 && !matches!(n.name.as_str(), "✓ Alpha" | "✓ Beta")), "{kind}");
            crate::free(id);
        }
    }

    #[test]
    fn a_chart_is_painted_again_only_when_its_drawing_size_or_scale_changes() {
        use std::sync::Arc;
        let open = |last: u32, height: u32| {
            hosted_document(&test_document(&format!(
                r##"VStack {{
                    Chart(type: .line, series: [["id":"a", "name":"Alpha", "color":"#2ea6ff", "values":[10,20,30,{last}]]],
                          x: [1704067200,1704153600,1704240000,1704326400]).frame(width: 240, height: {height})
                    ChartPreview(type: .line, series: [["id":"a", "name":"Alpha", "color":"#2ea6ff", "values":[10,20,30,{last}]]],
                          x: [1,2,3,4], range: [0.1,0.8]).frame(width: 240, height: 48)
                }}"##
            )), 4)
        };
        let paint = |presenter: &mut Presenter, id, scale| -> Vec<_> {
            presenter.direct_controls = true;
            let tree = crate::page::with_display(id, |s, labels| presenter.collect_frame(s, scale, &mut None, Some(labels)))
                .flatten()
                .unwrap();
            tree.nodes.iter().filter_map(|(_, n)| n.pixels.clone()).collect()
        };
        let mut presenter = Presenter::default();
        let first = open(40, 180);
        let images = paint(&mut presenter, first, 2.);
        assert!(images.len() >= 2);
        for _ in 0..2 {
            let again = paint(&mut presenter, first, 2.);
            assert_eq!(again.len(), images.len());
            assert!(images.iter().zip(&again).all(|(a, b)| Arc::ptr_eq(a, b)));
        }
        let mut last = images;
        for (id, scale) in [(first, 1.), (open(15, 180), 1.), (open(15, 200), 1.), (first, 2.)] {
            let next = paint(&mut presenter, id, scale);
            assert_eq!(next, paint(&mut Presenter::default(), id, scale));
            assert_ne!(next[0], last[0]);
            last = next;
        }
        for x in [130., 180.] {
            hover(first, x, 200.);
            let next = paint(&mut presenter, first, 2.);
            assert_eq!(next, paint(&mut Presenter::default(), first, 2.));
            assert!(next.len() > last.len());
            assert!(Arc::ptr_eq(&next[0], &last[0]));
        }
    }

    #[test]
    fn a_kept_chart_picture_follows_the_theme_its_place_and_its_page() {
        use std::sync::Arc;
        let chart = r##"Chart(type: .line, series: [["id":"a", "name":"Alpha", "color":"#2ea6ff", "values":[10,20,30,5]]],
                              x: [1704067200,1704153600,1704240000,1704326400]).frame(width: 240, height: 120)
                        ChartPreview(type: .line, series: [["id":"a", "name":"Alpha", "color":"#2ea6ff", "values":[10,20,30,5]]],
                              x: [1,2,3,4], range: [0.1,0.8]).frame(width: 240, height: 48)"##;
        let open = |body: &str, flags| {
            crate::page::host::tests::hosted_surface(&test_document(&format!("VStack {{ {body} }}")), 4, flags)
        };
        let paint = |presenter: &mut Presenter, id| -> Vec<_> {
            presenter.direct_controls = true;
            let tree = crate::page::with_display(id, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
                .flatten()
                .unwrap();
            presenter.charts.end();
            tree.nodes.iter().filter_map(|(_, n)| n.pixels.clone()).collect()
        };
        let one = open(chart, 0);
        let mut presenter = Presenter::default();
        let light = paint(&mut presenter, one);
        assert!(light.len() >= 2);
        // The same page in dark mode, below another view, and twice.
        for id in [open(chart, 1), open(&format!("Text(\"Above\")\n{chart}"), 0), open(&format!("{chart}\n{chart}"), 0), one] {
            let next = paint(&mut presenter, id);
            assert_eq!(next, paint(&mut Presenter::default(), id));
        }
        assert_ne!(light, paint(&mut presenter, open(chart, 1)));
        let twice = open(&format!("{chart}\n{chart}"), 0);
        let pair = paint(&mut presenter, twice);
        assert_eq!(pair.len(), light.len() * 2);
        hover(twice, 160., 110.);
        let crossed = paint(&mut presenter, twice);
        assert_eq!(crossed, paint(&mut Presenter::default(), twice));
        assert!(crossed.len() > pair.len());
        assert!(pair.iter().all(|old| crossed.iter().any(|new| Arc::ptr_eq(old, new))));
        // A chart that left the page leaves no picture behind.
        let held: Vec<_> = crossed.iter().map(Arc::downgrade).collect();
        drop((pair, crossed));
        assert!(paint(&mut presenter, open("Text(\"Empty\")", 0)).is_empty());
        assert!(held.iter().all(|image| image.strong_count() == 0));
        assert!(presenter.charts.now.is_empty() && presenter.charts.before.is_empty());
        assert_eq!(paint(&mut presenter, one), light);
    }

    #[test]
    fn chart_error_is_a_smoothed_line_without_a_host_control() {
        let document = test_document(r#"Chart(type: .line, series: [], x: [], error: "Try again").frame(width: 180, height: 120)"#);
        let id = hosted_document(&document, 4);
        for direct_controls in [false, true] {
            let mut presenter = Presenter::default();
            presenter.direct_controls = direct_controls;
            let tree = crate::page::with_display(id, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
                .flatten().unwrap();
            assert!(!tree.nodes.iter().any(|(_, n)| n.style.kind == 13));
            let label = &tree.nodes.iter().find(|(_, n)| n.style.kind == 9).unwrap().1;
            assert_eq!(label.name, "Try again");
            assert_eq!(label.style.args, [13., 0., 1., 0.5, 2., 2.]);
        }
        crate::free(id);
    }

    #[test]
    fn direct_loading_chart_keeps_the_scene_shades() {
        let document = test_document(r#"Chart(type: .line, series: [], x: [], loading: true, skeletonSeries: 3)"#);
        let id = hosted_document(&document, 4);
        let mut presenter = Presenter::default();
        presenter.direct_controls = true;
        let tree = crate::page::with_display(id, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
            .flatten()
            .unwrap();
        assert!(!tree.nodes.iter().any(|(_, n)| n.style.kind == 13));
        assert!(tree.nodes.len() >= 18);
        crate::free(id);
    }

    #[test]
    fn direct_chart_previews_supply_pixels_instead_of_requesting_host_controls() {
        for kind in ["line", "bars", "stackedBars", "percent", "step", "pie", "area", "stackedArea"] {
            let document = test_document(&format!(
                r##"VStack {{ ChartPreview(
                    type: .{kind},
                    series: [["id":"a", "name":"Alpha", "color":"#2ea6ff", "values":[10,20,30,40]]],
                    x: [1,2,3,4], range: [0.1,0.8]
                ).frame(width: 240, height: 48) }}"##
            ));
            let id = crate::page::host::tests::hosted_surface(&document, 1, 0);
            let mut presenter = Presenter::default();
            presenter.direct_controls = true;
            let tree = crate::page::with_display(id, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
                .flatten()
                .unwrap();
            let nodes = || tree.nodes.iter().map(|(_, n)| n);
            assert!(!nodes().any(|n| n.style.kind == 13), "{kind}");
            let image = nodes().find_map(|n| n.pixels.as_deref()).unwrap();
            assert_eq!((image.width, image.height), (480, 96), "{kind}");
            assert!(image.bgra.chunks_exact(4).any(|p| p[0] > p[2] && p[3] > 0), "{kind}");
            crate::free(id);
        }
    }

    #[test]
    fn a_hosted_tab_bar_inks_its_icons_around_the_lens_and_again_inside_it() {
        use loom_runtime::display::{Effect, MaskKind, MaskOperand, Outline, Scene, Step};
        let source = r##"meta tabGroup = "tabs"
            meta tabGroupState = "group"
            meta tabGroupElasticSelection = true
            meta tabGroupInk = "text"
            meta tabGroupSelectedInk = "accent"
            state group = ["selected": 0, "reorder": false, "hidden": false]
            ZStack(alignment: .topLeading) { ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    for i in range(4) key i {
                        ZStack(alignment: .topLeading) {
                            ZStack(alignment: .topLeading) { Rect().fill("#808080").frame(width: 20, height: 20) }
                                .frame(width: 20, height: 20).margin(leading: 27, top: 10).id("tabs.icon." + str(i))
                        }.frame(width: 74, height: 40).margin(leading: 4 + i * 74, top: 4).background("#00000000").id("tabs.item." + str(i))
                            .accessibility(str(i), role: "radioButton", value: i == 0)
                    }
                }.id("tabs.items").frame(width: 304, height: 48)
            }.id("tabs").frame(width: 304, height: 48).glass(radius: 24).accessibility("Tabs", role: "tabGroup") }.frame(width: 320, height: 100)"##;
        let [gray, text, accent] = [[128. / 255.; 3], [0.; 3], [0x24, 0x81, 0xcc].map(|part| f64::from(part) / 255.)];
        let fills = |scene: &Scene, range: std::ops::Range<usize>, ink: [f64; 3]| {
            let icons = scene.commands[range].iter().filter_map(|command| match command.step {
                Step::Fill { shell, color } if shell.frame.width == 20. && color[..3] == ink && color[3] == 1. => Some(shell.frame.x),
                _ => None,
            });
            icons.collect::<Vec<_>>()
        };
        let copies = |scene: &Scene| {
            let groups = scene.commands.iter().enumerate().filter_map(|(at, command)| match command.step {
                Step::Group { effect: Effect::Replica { .. }, end } => Some(at..end as usize),
                _ => None,
            });
            groups.collect::<Vec<_>>()
        };
        let check_hole = |scene: &Scene, outside: &std::ops::Range<usize>, inset: f64| {
            let [look] = scene.tabs[..] else { panic!("one lens") };
            let Step::Group { effect: Effect::Mask { kind: MaskKind::Path, bounds, operand, .. }, end } = scene.commands[outside.start + 1].step else {
                panic!("the copy around the lens is masked")
            };
            let Some(MaskOperand::Path { data, even_odd: true, .. }) = scene.masks.get(operand as usize) else { panic!("the mask is a path with a hole") };
            assert_eq!((bounds, end as usize), (look.reach(), outside.end));
            let hole = Outline::Text(data).with_prefix(|_, points, whole| {
                assert!(whole);
                let span = |axis: usize| points[4..].iter().fold([f64::MAX, f64::MIN], |[low, high], point| [low.min(point[axis]), high.max(point[axis])]);
                let ([left, right], [top, bottom]) = (span(0), span(1));
                [left + bounds.x, top + bounds.y, right - left, bottom - top]
            });
            let lens = look.frame;
            for (found, wanted) in hole.unwrap().into_iter().zip([lens.x + inset, lens.y + inset, lens.width - 2. * inset, lens.height - 2. * inset]) {
                assert!((found - wanted).abs() < 1e-6, "{found} {wanted}");
            }
        };
        let translucent = source.replace("\"accent\"", "\"#2481cc80\"");
        let native = |source: &str| crate::page::motion_tests::hosted(crate::page::host::tests::deferred_document(&test_document(source), 1));
        let half = native(&translucent);
        let hosted = native(source);
        let drawn = crate::page::motion_tests::test_page(source);
        for id in [hosted, drawn, half] {
            let time = [b"LPI0".as_slice(), &0.1f64.to_le_bytes()].concat();
            assert_eq!(crate::page::step(id, Some(&time), crate::page::Output::Advance).state, crate::DONE);
        }
        let mut presenter = Presenter::default();
        let tree = crate::page::with_display(hosted, |s, labels| {
            let mut own = Scene::default();
            let scene = s.layout.native_display_scene(s.display, &mut own).unwrap();
            let [outside, inside] = &copies(scene)[..] else { panic!("two copies of the icons: {:?}", copies(scene)) };
            assert_eq!((outside.end, inside.end), (inside.start, scene.commands.len()));
            let [look] = scene.tabs[..] else { panic!("one lens") };
            check_hole(scene, outside, 1.);
            let Step::Group { effect: Effect::Clip(clip), end } = scene.commands[inside.start + 1].step else { panic!("the copy is clipped") };
            assert_eq!((clip, end as usize), (look.lens(), inside.end));
            let around = fills(scene, outside.clone(), text);
            assert_eq!(around.len(), 4);
            assert_eq!(fills(scene, inside.clone(), accent), around);
            assert_eq!(fills(scene, 0..outside.start, text), [0.; 0]);
            assert_eq!(fills(scene, 0..inside.end, gray), [0.; 0]);
            let shown = scene.commands[..outside.start].iter().filter(|command| matches!(command.step, Step::Fill { shell, color } if shell.frame.width == 20. && color[3] > 0.));
            assert_eq!(shown.count(), 0);
            assert!(clip.frame.x < around[0] && clip.frame.x + clip.frame.width > around[0] + 20. && clip.frame.x + clip.frame.width < around[1]);
            presenter.collect_frame(s, 2., &mut None, Some(labels))
        }).flatten().unwrap();
        assert_eq!(tree.nodes.iter().filter(|(_, n)| n.style.kind == 6 && n.style.flags == 64).count(), 2);
        assert_eq!(tree.nodes.iter().filter(|(_, n)| n.style.kind == 21 && n.style.flags == 6 && n.path.len() > 8).count(), 1);
        crate::page::with_display(half, |s, _| {
            let mut own = Scene::default();
            let scene = s.layout.native_display_scene(s.display, &mut own).unwrap();
            let [outside, _] = &copies(scene)[..] else { panic!("two copies") };
            check_hole(scene, outside, 0.);
        }).unwrap();
        crate::free(half);
        crate::free(hosted);
        crate::page::with_display(drawn, |s, _| {
            let scene = s.display.drawing().unwrap();
            assert_eq!(scene.tabs.len(), 1);
            assert_eq!(copies(scene), []);
            assert_eq!(fills(scene, 0..scene.commands.len(), gray).len(), 4);
        }).unwrap();
        crate::free(drawn);
    }

    #[test]
    fn glass_segments_place_gift_pictures_beside_the_label_in_both_directions() {
        for direction in ["leftToRight", "rightToLeft"] {
            let document = test_document(&format!(
                r#"Segments(titles: [["id": "0", "title": "Media", "icons": []], ["id": "1", "title": "Gifts", "icons": ["gift:A", "gift:B"]]], selected: 1, fit: true)
                    .layoutDirection(.{direction}).glass(radius: 20, tintAlpha: 0.3).frame(width: 240, height: 40).id("tabs")"#
            ));
            let id = crate::page::host::tests::hosted_surface(&document, 1, if direction == "rightToLeft" { 2 } else { 0 });
            let mut presenter = Presenter::default();
            let tree = crate::page::with_display(id, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels))).flatten().unwrap();
            let nodes = || tree.nodes.iter().map(|(_, n)| n);
            assert!(!nodes().any(|n| n.style.kind == 13));
            let glass = nodes().filter(|n| n.style.kind == 40).count();
            assert_eq!(glass, 1);
            let label = nodes().find(|n| n.name == "Gifts").unwrap().style.frame;
            let icons = nodes().filter(|n| n.style.kind == 10).collect::<Vec<_>>();
            assert_eq!(icons.len(), 2);
            assert_ne!(icons[0].identity, icons[1].identity);
            for (icon, name) in icons.into_iter().zip(["gift:A", "gift:B"]) {
                let mut bytes = [0; 128];
                let row = crate::page::element_into(id, icon.resource_instance, &mut bytes);
                assert_eq!((row.state, row.id), (crate::DONE, 0));
                assert!(bytes[..row.length].windows(name.len()).any(|w| w == name.as_bytes()));
                let [x, _, width, height] = icon.style.frame;
                assert_eq!((width, height), (18., 18.));
                assert!(x + width <= label[0] || label[0] + label[2] <= x);
            }
            assert!(crate::free(id));
        }
    }

    #[test]
    fn reordered_segment_pictures_keep_their_layers_even_with_repeated_names() {
        let document = test_document(r#"
            state swap = false
            Segments(titles: [["id": "g", "title": "Gifts", "icons": swap ? ["gift:B", "gift:A", "gift:A"] : ["gift:A", "gift:B", "gift:A"]]], selected: 0).id("tabs")
        "#);
        let id = hosted_document(&document, 1);
        let mut presenter = Presenter::default();
        let mut pictures = |swap| {
            let packet = crate::page::motion_tests::packet(Some(swap), None);
            assert_eq!(crate::page::step(id, Some(&packet), crate::page::Output::Host).state, crate::DONE);
            let tree = crate::page::with_display(id, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels))).flatten().unwrap();
            let pictures = tree.nodes.iter().filter(|(_, n)| n.style.kind == 10)
                .map(|(layer, n)| (*layer, n.name.clone())).collect::<Vec<_>>();
            presenter.previous = tree;
            pictures
        };
        let before = pictures(false);
        assert_eq!(before.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>(), ["gift:A", "gift:B", "gift:A"]);
        assert_ne!(before[0].0, before[2].0);
        assert_eq!(pictures(true), [before[1].clone(), before[0].clone(), before[2].clone()]);
        assert_eq!(pictures(false), before);
        assert!(crate::free(id));
    }

    #[test]
    fn segment_labels_and_the_selection_use_the_same_slots_in_both_directions() {
        for (direction, compact) in [("leftToRight", false), ("rightToLeft", false), ("leftToRight", true), ("rightToLeft", true)] {
            let height = if compact { 30 } else { 40 };
            let document = test_document(&format!(
                r#"ZStack {{ Segments(titles: ["Left", "Right"], selected: 0, compact: {compact}).layoutDirection(.{direction}).frame(width: 220, height: {height}) }}"#
            ));
            let id = crate::page::host::tests::hosted_surface(&document, 1, if direction == "rightToLeft" { 2 } else { 0 });
            let mut presenter = Presenter::default();
            let tree = crate::page::with_display(id, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
                .flatten()
                .unwrap();
            let nodes = || tree.nodes.iter().map(|(_, n)| n);
            assert!(!nodes().any(|n| n.style.kind == 13));
            let glass = nodes().find(|n| n.style.kind == 40).unwrap();
            let mut bytes = [0; 128];
            let row = crate::page::element_into(id, glass.resource_instance, &mut bytes);
            assert_eq!((row.state, row.id), (crate::DONE, 0));
            assert!(bytes[..row.length].windows(5).any(|word| word == b"glass"));
            let pill = nodes().find(|n| n.style.kind == 28 && n.style.color[3] < 0.2).unwrap();
            assert_eq!(pill.style.frame[3], f64::from(height - 6));
            let first = nodes().find(|n| n.name == "Left").unwrap();
            let second = nodes().find(|n| n.name == "Right").unwrap();
            let center = |frame: [f64; 4]| frame[0] + frame[2] / 2.;
            assert!((center(first.style.frame) - center(pill.style.frame)).abs() < 1.);
            assert_eq!(center(first.style.frame) < center(second.style.frame), direction == "leftToRight");
            assert!(crate::free(id));
        }
    }

    #[test]
    fn step_titles_and_markers_draw_as_native_text_and_the_thumb_has_a_border() {
        let id = hosted_document(
            &test_document(
                r#"VStack {
            StepSlider(value: 1, steps: ["One", "Two", "Three"]).frame(width: 260, height: 60)
            StepSlider(value: 0, steps: [["label":"a"], ["label":"b"]], markers: [10, 16]).frame(width: 260, height: 38)
        }"#,
            ),
            4,
        );
        let mut presenter = Presenter::default();
        let tree = crate::page::with_display(id, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
            .flatten()
            .unwrap();
        let nodes = || tree.nodes.iter().map(|(_, n)| n);
        assert!(!nodes().any(|n| n.style.kind == 13));
        assert_eq!(nodes().filter(|n| n.style.kind == 31 && n.style.args[0] == 0.5).count(), 2);
        let texts: Vec<_> = nodes().filter(|n| n.style.kind == 9).collect();
        assert_eq!(
            texts.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(),
            ["One", "Two", "Three", "A", "A"]
        );
        for text in texts {
            let mut bytes = [0; 128];
            assert!(nodes().any(|n| n.instance == text.instance && n.style.kind == 31));
            let row = crate::page::element_into(id, text.resource_instance, &mut bytes);
            assert_eq!((row.state, row.id, bytes[0]), (crate::DONE, 0, 3));
            assert!(
                bytes[..row.length]
                    .windows(text.name.len())
                    .any(|word| word == text.name.as_bytes())
            );
        }
        assert!(crate::free(id));
    }
}
