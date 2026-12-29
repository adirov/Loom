#[cfg(test)]
use super::{PageHandle, find};
use super::{LivePage, Reason, frame::Writer, host, input::integer, number, row_ways};
use loom_runtime::{controls::Point, display::FoundMark, layout::{drafts::{Draft, DraftField}, tree::Kind}, model::Frame, session::Input};

use loom_motion::element_transition::Pose;
use loom_runtime::display::Affine;
use loom_runtime::hashing::Map;

struct PlacedAnchor {
    scroll: u32,
    shift: f64,
    row: Option<(u32, usize, f64)>,
    matched: bool,
    basis: Option<f64>,
}

impl PlacedAnchor {
    fn list(&mut self, tree: &loom_runtime::layout::tree::Tree, rows: u32, node: u32, table: Option<&loom_runtime::layout::rows::Rows>) {
        let Some((wanted, index, place)) = self.row else { return };
        if wanted != node { return }
        let Some(mut at) = tree.host(rows) else { return };
        if tree.n(at).kind == Kind::HList { return }
        let mut leading = tree.style(at).padding.top;
        while at != self.scroll {
            if matches!(tree.n(at).kind, Kind::Scroll | Kind::HScroll) { return }
            leading += tree.n(at).frame.y;
            let Some(parent) = tree.host(at) else { return };
            at = parent;
        }
        if self.matched {
            self.row = None;
            self.basis = None;
            return;
        }
        self.matched = true;
        if let Some(table) = table && index <= table.offsets.len() {
            self.basis = Some(leading + table.offsets.get(index).copied().unwrap_or(table.total) - place);
        }
    }
}

#[derive(Clone)]
struct Picture {
    name: std::sync::Arc<str>,
    place: Affine,
    size: [f64; 2],
    opacity: f64,
    projected: bool,
    hidden: bool,
}

impl Picture {
    fn write(&self, w: &mut Writer, by: Affine, alpha: f64) -> Option<()> {
        let t = self.place.then(by);
        w.string(&self.name)?;
        w.floats(&[t.a, t.b, t.c, t.d, t.tx, t.ty, self.size[0], self.size[1], self.opacity * alpha])?;
        w.byte(self.projected.into())
    }
}

#[derive(Default)]
pub(super) struct Art {
    held: Map<u64, (Option<Pose>, Vec<(Picture, Option<u32>)>)>,
}

impl Art {
    fn write(&mut self, s: loom_runtime::page::Snapshot<'_, '_>, w: &mut Writer) -> Option<()> {
        let scene = s.display.drawing()?;
        let paint = loom_render::page_paint::PagePaint::new(s.session);
        let mut pictures = Vec::new();
        let mut flips = scene.swaps().iter().filter(|swap| swap.motion.is_some_and(|motion| {
            motion.movement == loom_render::drawing::SwapMove::Flip && motion.progress >= 0.5
        })).peekable();
        let mut flip_end = 0;
        let wanted = |kind| matches!(kind, Kind::Media | Kind::Image);
        paint.visit_controls(s.layout, scene, true, wanted, |index, kind, layer, t, opacity, hidden, projected| {
            if loom_runtime::controls::field_capture::protected_ancestor(s.session, layer.instance as usize) { return Ok(()) }
            let name = match kind {
                Kind::Image => Some(paint.shown_image_name(s.layout, &layer)?),
                _ => paint.media_slot(&layer)?.map(|slot| slot.source),
            };
            if let Some(name) = name {
                let f = if kind == Kind::Media {
                    loom_render::page_paint::PagePaint::media_geometry(s.layout, &layer)?.0
                } else {
                    layer.frame
                };
                let (tx, ty) = t.apply(f.x, f.y);
                let place = Affine { a: t.a, b: t.b, c: t.c, d: t.d, tx, ty };
                while let Some(swap) = flips.next_if(|swap| swap.range.start as usize <= index) {
                    flip_end = flip_end.max(swap.range.start as usize + swap.range.count as usize);
                }
                pictures.push((index, Picture { name: name.as_ref().into(), place, size: [f.width, f.height], opacity, projected: projected || index < flip_end, hidden }));
            }
            Ok(())
        }).ok()?;
        let mut exits: Vec<_> = scene.exits.samples.iter().map(|sample| (sample.painted_at(&scene.commands), sample)).collect();
        exits.sort_by_key(|exit| exit.0);
        let mut active = Map::default();
        let mut next = pictures.iter().peekable();
        let identity = Affine::moved(0., 0.);
        for (at, sample) in exits {
            while next.peek().is_some_and(|(index, _)| *index < at) {
                let picture = &next.next()?.1;
                if !picture.hidden { picture.write(w, identity, 1.)?; }
            }
            if let Some(held) = self.held.remove(&sample.id) {
                let (pose, by) = sample.since(held.0);
                for (picture, child) in &held.1 {
                    if child.is_some_and(|part| scene.exits.skipped.contains(&(sample.id, part))) { continue; }
                    let [width, height] = picture.size;
                    let bounds = picture.place.then(by).bounds(Frame { x: 0., y: 0., width, height });
                    if bounds.x < s.viewport.width && bounds.y < s.viewport.height && bounds.x + bounds.width > 0. && bounds.y + bounds.height > 0. {
                        picture.write(w, by, pose.opacity)?;
                    }
                }
                active.insert(sample.id, held);
            }
        }
        for (_, picture) in next { if !picture.hidden { picture.write(w, identity, 1.)?; } }
        for source in &scene.exits.sources {
            let start = pictures.partition_point(|(index, _)| *index < source.start);
            let end = pictures.partition_point(|(index, _)| *index < source.end);
            if start < end {
                let group = pictures[start..end].iter().map(|(index, picture)| {
                    let matched = source.matched.iter().find(|(range, _)| range.contains(index));
                    let child = matched.map(|(_, child)| *child).or_else(|| {
                        source.lifted.iter().map(|&at| &scene.exits.sources[at])
                            .find(|view| (view.start..view.end).contains(index)).map(|view| view.element)
                    });
                    (picture.clone(), child)
                }).collect();
                active.insert(source.id, (source.entered, group));
            }
        }
        self.held = active;
        Some(())
    }
}

const SHOWN_RECTS: usize = 32;

pub(super) struct ShownRect {
    name: String,
    skips_hidden: bool,
    id: loom_runtime::identity::InstanceId,
    frame: Frame,
}

impl ShownRect {
    pub(super) fn follow(&mut self, page: &mut loom_runtime::page::Page<'_>) -> Option<()> {
        let snapshot = page.snapshot().ok()?;
        let [Some(at), None] = snapshot.layout.unique_instance(snapshot.session, &self.name, None).ok()? else { return None };
        if snapshot.session.instances().get(at as usize)?.identity != self.id { return None }
        if self.skips_hidden && is_hidden(page, at)? { return None }
        self.frame = page.scroll_frame(at, None).ok()??;
        Some(())
    }
}

fn is_hidden(page: &loom_runtime::page::Page<'_>, at: u32) -> Option<bool> {
    let layout = page.snapshot().ok()?.layout;
    Some(layout.layout.tree.style(layout.element(at as usize)?).has(loom_runtime::layout::style::flag::HIDDEN))
}

fn unique(snapshot: &loom_runtime::page::Snapshot<'_, '_>, name: &str, root: Option<u32>, reason: &mut Reason) -> Option<u32> {
    unique_match(snapshot.layout.unique_instance(snapshot.session, name, root).ok()?, reason)
}

fn unique_match(matches: [Option<u32>; 2], reason: &mut Reason) -> Option<u32> {
    match matches {
        [Some(at), None] => Some(at),
        [None, _] => { *reason = Reason::Absent; None }
        _ => { *reason = Reason::Ambiguous; None }
    }
}

pub(super) fn row_scope(snapshot: &loom_runtime::page::Snapshot<'_, '_>, id: u64, scope: Input<'_>, reason: &mut Reason) -> Option<Option<u32>> {
    match scope {
        Input::Null => Some(None),
        Input::Text(name) if !name.is_empty() => unique(snapshot, name, None, reason).map(Some),
        Input::List([generation, revision, Input::Int(identity)]) => {
            *reason = Reason::Stale;
            if integer::<u64>(*generation)? != id || integer::<u64>(*revision)? != snapshot.revision { return None }
            snapshot.layout.mounted_instance(loom_runtime::identity::InstanceId(*identity as u64)).map(Some)
        }
        _ => None,
    }
}

fn mounted_row(snapshot: &loom_runtime::page::Snapshot<'_, '_>, scope: Option<u32>, key: Input<'_>, reason: &mut Reason, placed: impl Fn(u32) -> Option<u32>) -> Option<u32> {
    let layout = snapshot.layout;
    let root = match scope { Some(at) => Some(layout.element(at as usize)?), None => None };
    let mut row = None;
    *reason = Reason::Absent;
    snapshot.session.mounted_rows(key, |parent, at| {
        let Some(list) = placed(parent).and_then(|at| layout.element(at as usize)) else { return true };
        if !layout.layout.tree.is_lazy(list) || !layout.layout.tree.is_live(list) || root.is_some_and(|root| root != list && !layout.is_inside(list, root)) { return true }
        if row.is_some() { *reason = Reason::Ambiguous; row = None; return false }
        row = Some(at);
        true
    }).ok()?;
    row
}

fn row_part(snapshot: &loom_runtime::page::Snapshot<'_, '_>, scope: Option<u32>, key: Input<'_>, name: &str, reason: &mut Reason) -> Option<u32> {
    let row = mounted_row(snapshot, scope, key, reason, Some)?;
    unique(snapshot, name, Some(row), reason)
}

fn keyboard_row(snapshot: &loom_runtime::page::Snapshot<'_, '_>, scroll: u32, name: &str, reason: &mut Reason) -> Option<u32> {
    let placed = |at| snapshot.layout.laid_instance(snapshot.session, at);
    let row = mounted_row(snapshot, Some(scroll), Input::Text(name), reason, placed)?;
    let matches = snapshot.layout.unique_row_part(snapshot.session, name, row).ok()?;
    placed(unique_match(matches, reason)?)
}

fn row_details(page: &mut loom_runtime::page::Page<'_>, at: u32, slide: Option<loom_runtime::page::Scroll>, request: Input<'_>, w: &mut Writer, reason: &mut Reason) -> Option<()> {
    let mut target = at;
    match request {
        Input::Text("frames") | Input::List([_, _]) => {
            let point = match request {
                Input::List([x, y]) => Some(Point { x: number(*x)?, y: number(*y)? }),
                _ => None,
            };
            let snapshot = page.snapshot().ok()?;
            let mut candidates = Vec::new();
            for (index, item) in snapshot.session.instances().iter().enumerate().skip(at as usize + 1) {
                if item.parent.is_none_or(|parent| parent < at) { break }
                let Some(e) = snapshot.layout.element(index) else { continue };
                if !snapshot.layout.layout.tree.is_live(e) || snapshot.layout.is_hidden(e) { continue }
                let id = if point.is_some() {
                    use loom_runtime::model::Value;
                    let scale = item.properties.slice(snapshot.session.properties())?.iter().rev().find(|p| p.key == 81);
                    if !matches!(scale.map(|p| p.value), Some(Value::Double(v)) if v != 1.)
                        && !matches!(scale.map(|p| p.value), Some(Value::Int(v)) if v != 1) { continue }
                    String::new()
                } else {
                    let name = snapshot.layout.id(snapshot.session, e);
                    if name.is_empty() { continue }
                    name
                };
                candidates.push((index as u32, id));
            }
            if let Some(point) = point {
                *reason = Reason::Absent;
                target = candidates.into_iter().rev().find_map(|(index, _)| {
                    let rect = page.visible_frame(index, slide, 0.).ok()??;
                    (point.x >= rect.x && point.x < rect.x + rect.width && point.y >= rect.y && point.y < rect.y + rect.height).then_some(index)
                })?;
            } else {
                w.count(candidates.len())?;
                for (index, name) in candidates {
                    let frame = page.scroll_frame(index, slide).ok()??;
                    w.string(&name)?;
                    w.floats(&[frame.x, frame.y, frame.width, frame.height])?;
                }
                return Some(())
            }
        }
        Input::Text("target" | "part" | "inspect") => {}
        _ => return None,
    }
    let frame = page.scroll_frame(target, slide).ok()??;
    let snapshot = page.snapshot().ok()?;
    let item = snapshot.session.instances().get(target as usize)?;
    w.u64(snapshot.revision)?;
    w.u64(item.identity.0)?;
    w.u32(item.node.0)?;
    w.floats(&[frame.x, frame.y, frame.width, frame.height])?;
    if matches!(request, Input::Text("inspect")) {
        return write_row_tree(snapshot.session, snapshot.layout, target, w);
    }
    w.count(0)?;
    if matches!(request, Input::Text("target")) {
        let name = item.properties.slice(snapshot.session.properties())?.iter().rev().find(|p| p.key == 48)?;
        w.byte(item.kind)?;
        w.count(1)?;
        w.put(&name.key.to_le_bytes())?;
        return w.value(snapshot.session.values(), name.value, 0);
    }
    host::append_element(snapshot.session, target, &mut w.0)
}

fn slide(scroll: Input<'_>, distance: Input<'_>) -> Option<Option<loom_runtime::page::Scroll>> {
    Some(super::interaction::slide(scroll, distance)?.map(|(instance, distance)| loom_runtime::page::Scroll { instance, distance }))
}

fn hosted_editor(kind: u8) -> bool {
    Kind::from_code(kind).is_some_and(Kind::is_input)
}

#[cfg(test)]
pub(super) fn query(id: u64, request: &[Input<'_>]) -> Option<Vec<u8>> {
    let handle = find::<PageHandle>(id)?;
    let mut guard = handle.try_lock().ok()?;
    answer(id, guard.as_mut()?, request, &mut Reason::Invalid)
}

pub(super) fn answer(id: u64, live: &mut LivePage, request: &[Input<'_>], reason: &mut Reason) -> Option<Vec<u8>> {
    if let [Input::Text("editing"), args @ ..] = request {
        return super::interaction::editing(id, live, args, reason);
    }
    if let [Input::Text("glideOwner")] = request {
        let mut w = Writer(Vec::new());
        if let Some((owner, at)) = live.page.glide_owner() {
            w.u64(owner.0)?;
            w.u32(at)?;
        }
        return Some(w.0);
    }
    if let [Input::Text("movingParts"), Input::List(ways)] = request {
        let mut w = Writer(Vec::with_capacity(ways.len()));
        for part in row_ways::rows(&live.page, ways)? {
            w.byte(part.is_some_and(|id| live.page.moves_itself(id)).into())?;
        }
        return Some(w.0);
    }
    if let [Input::Text("advanceScrolls"), now, Input::Bool(reduces_motion), ref owner] = *request {
        let time = number(now).filter(|t| t.is_finite())?;
        let owner = match owner {
            Input::Int(id) => Some(loom_runtime::identity::InstanceId(*id as u64)),
            Input::Null => None,
            _ => return None,
        };
        let (moves, jumped) = live.page.advance_host_scrolls(&mut live.metrics, time, reduces_motion, owner).ok()?;
        return Some(vec![u8::from(moves), u8::from(jumped)]);
    }
    if let [Input::Text("scrollFlight"), Input::Int(owner), ref rest @ ..] = *request {
        let id = loom_runtime::identity::InstanceId(owner as u64);
        match rest {
            [Input::Bool(keyed)] => live.page.interrupt_scroll(id, *keyed)?,
            [step, Input::Bool(glides)] => live.page.scroll_by_key(id, number(*step)?, *glides)?,
            _ => return None,
        }
        return Some(Vec::new());
    }
    if let [Input::Text("scrollOffsets"), owner] = *request {
        let id = match owner {
            Input::Int(id) => loom_runtime::identity::InstanceId(id as u64),
            Input::List(_) => row_ways::rows(&live.page, &[owner])?.pop()??,
            _ => return None,
        };
        let (shown, goal) = live.page.scroll_offsets(id)?;
        let mut w = Writer(Vec::new());
        w.floats(&[shown.x, shown.y])?;
        if let Some(y) = goal { w.floats(&[y])?; }
        return Some(w.0);
    }
    if let [Input::Text("scope"), args @ ..] = request {
        let snapshot = live.page.snapshot().ok()?;
        let revision = snapshot.revision;
        let mut out = live.stamp(id, revision);
        if let [Input::Bool(true)] = args {
            if Some(revision) != live.presented { *reason = Reason::Pending; return None }
            return Some(out.0);
        }
        if args.is_empty() { return Some(out.0) }
        let &[generation, expected, parent, name] = args else { return None };
        let generation = integer::<u64>(generation)?;
        let expected = integer::<u64>(expected)?;
        let parent = match parent {
            Input::Null => None,
            Input::Int(raw) => Some(loom_runtime::identity::InstanceId(raw as u64)),
            _ => return None,
        };
        if generation != id || expected != revision { *reason = Reason::Stale; return None }
        let root = if let Some(parent) = parent {
            *reason = Reason::Stale;
            Some(snapshot.layout.mounted_instance(parent)?)
        } else { None };
        let at = match name {
            Input::Text(name) if !name.is_empty() => {
                *reason = Reason::Unavailable;
                unique(&snapshot, name, root, reason)?
            }
            Input::Null if root.is_some() => root?,
            _ => { *reason = Reason::Invalid; return None }
        };
        out.u64(snapshot.session.instances().get(at as usize)?.identity.0)?;
        out.u32(at)?;
        return Some(out.0);
    }
    let page = &mut live.page;
    if !matches!(request.first(), Some(Input::Text("popoverAnchor" | "pageMenu" | "motionRow" | "renderedRows" | "keyboardRow" | "rect" | "frame" | "rowHandles" | "namedLayer" | "pinRows" | "heldRow" | "measure" | "measureHost" | "offscreen")))
        && let Some(end) = page.motion_end()
        && let Ok(time) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        && (live.surface.now..=end).contains(&time.as_secs_f64())
    {
        page.sample_motion(time.as_secs_f64());
    }
    let mut w = Writer(Vec::new());
    match *request {
        [Input::Text("protectedAccess"), x, y, width, height] => {
            use super::interaction::scalar;
            struct Protected;
            impl loom_runtime::access::AccessHost for Protected {
                fn hides_text(&self) -> bool { true }
            }
            let area = Frame { x: scalar(x)?, y: scalar(y)?, width: scalar(width)?, height: scalar(height)? };
            page.ensure_display().ok()?;
            let rows = page.told(&Protected, area, &mut live.metrics).ok()??;
            return super::frame::told(&rows, &[], page.snapshot().ok()?, true);
        }
        [Input::Text("keepViewSize"), width, height] => {
            use super::interaction::scalar;
            let size = loom_runtime::layout::box_model::Size { width: scalar(width)?, height: scalar(height)? };
            if size.width < 0. || size.height < 0. { return None }
            page.keep_view_size(size);
            w.byte(1)?;
        }
        [Input::Text("timerWall"), wall, ref hosts @ ..] => {
            let roots = match hosts {
                [] => None,
                [Input::List(ids)] => Some(ids.iter().map(|id| match *id {
                    Input::Int(raw) => Some(loom_runtime::identity::InstanceId(raw as u64)),
                    _ => None,
                }).collect::<Option<Vec<_>>>()?),
                _ => return None,
            };
            page.set_host_timer_wall(number(wall)?, roots);
            w.byte(1)?;
        }
        [Input::Text("revision")] => w.u64(page.snapshot().ok()?.revision)?,
        [Input::Text("captureAllowed"), Input::Text(name), Input::Bool(subtree)] => {
            let s = page.snapshot().ok()?;
            if Some(s.revision) != live.presented { *reason = Reason::Pending; return None }
            use loom_runtime::controls::field_capture::{protected_ancestor, protected_group, protected_page};
            let protected = if name.is_empty() {
                protected_page(s.session)
            } else {
                let at = unique(&s, name, None, reason)? as usize;
                if subtree { protected_group(&s, at) } else { protected_ancestor(s.session, at) }
            };
            w.byte(u8::from(!protected))?;
        }
        [Input::Text(kind @ ("pictureClip" | "pictureClipInPage")), Input::Text(name)] => {
            use loom_runtime::display::{Effect, Op, Step};
            let s = page.snapshot().ok()?;
            let scene = s.display.drawing()?;
            for (index, command) in scene.commands.iter().enumerate() {
                let Step::Content(Op::Picture { frame, .. }) = command.step else { continue };
                let Some(item) = s.session.instances().get(command.instance as usize) else { continue };
                if item.kind != Kind::Image as u8 || loom_runtime::controls::field_capture::protected_ancestor(s.session, command.instance as usize) {
                    continue;
                }
                let props = item.properties.slice(s.session.properties())?;
                let Some(source) = props.iter().rev().find(|p| p.key == 29) else { continue };
                if s.session.values().text(source.value).ok()? != name { continue }
                for group in scene.commands[..index].iter().rev() {
                    if let Step::Group { effect: Effect::Clip(shell), end } = group.step
                        && end as usize > index && shell.radii.iter().any(|&radius| radius > 0.)
                    {
                        let mut clip = shell.frame;
                        if kind == "pictureClip" {
                            clip.x -= frame.x;
                            clip.y -= frame.y;
                        }
                        w.floats(&[clip.x, clip.y, clip.width, clip.height])?;
                        break;
                    }
                }
                break;
            }
        }
        [Input::Text("presentedArt")] => live.art.write(page.snapshot().ok()?, &mut w)?,
        [Input::Text("shaking"), Input::Text(name), Input::Bool(pending)] => {
            let s = page.snapshot().ok()?;
            let e = s.layout.element(unique(&s, name, None, reason)? as usize)?;
            w.byte(s.layout.is_shaking(e, pending.then_some(name)).into())?;
        }
        [Input::Text("swappingChildren"), Input::Text(name)] => {
            let s = page.snapshot().ok()?;
            let instance = unique(&s, name, None, reason)?;
            let id = s.session.instances().get(instance as usize)?.identity;
            let swaps = s.display.drawing()?.swaps();
            w.byte(swaps.iter().any(|swap| swap.id == id.0 && swap.motion.is_some()).into())?;
        }
        [Input::Text("transitioning")] => {
            let s = page.snapshot().ok()?;
            w.byte((s.layout.has_entrances() || s.display.drawing()?.exits.is_leaving()).into())?;
        }
        [Input::Text("tabPose"), Input::Text(name)] => {
            let s = page.snapshot().ok()?;
            let e = s.layout.element(unique(&s, name, None, reason)? as usize)?;
            if let Some(pose) = s.layout.tab_pose_for_item(e) { w.floats(&pose)?; }
        }
        [Input::Text("tabItem"), Input::Text(name)] => {
            let s = page.snapshot().ok()?;
            let e = s.layout.element(unique(&s, name, None, reason)? as usize)?;
            w.floats(&s.layout.tab_item(e)?)?;
        }
        [Input::Text("tabSpring")] => {
            if let Some(curve) = page.snapshot().ok()?.layout.tab_stretch_curve() {
                let loom_motion::CurveKind::Spring { mass, stiffness, damping, spring_duration } = curve.kind else { return None };
                w.floats(&[mass, stiffness, damping, spring_duration, curve.duration, curve.delay])?;
            }
        }
        [Input::Text("tabInteraction")] => {
            let (stretch, glow, picked) = page.snapshot().ok()?.layout.tab_interaction()?;
            w.byte(glow.map_or(0, |pressed| 1 + u8::from(pressed)) | u8::from(picked) << 2)?;
            if let Some(target) = stretch { w.floats(&target)?; }
        }
        [Input::Text("tabGlow")] => {
            if let Some((pressed, point)) = page.snapshot().ok()?.layout.tab_glow() {
                w.byte(pressed.into())?;
                w.floats(&point)?;
            }
        }
        [Input::Text("tabStretch")] => w.floats(&page.snapshot().ok()?.layout.tab_stretch()?)?,
        [Input::Text("tabLens"), time] => {
            if let Some((pose, moves)) = page.snapshot().ok()?.layout.tab_lens(number(time)?) {
                w.floats(&pose)?;
                w.byte(moves.into())?;
            }
        }
        [Input::Text(query @ ("tabState" | "tabMarker"))] => {
            let layout = page.snapshot().ok()?.layout;
            w.byte(u8::from(layout.tab_pressed()) | u8::from(layout.holds_tab()) << 1)?;
            if query == "tabMarker" {
                if let Some(marker) = layout.tab_marker() { w.floats(&marker)?; }
            }
        }
        [Input::Text("pointerTarget"), Input::Text(name)] => {
            let at = page.named_instance(name)?;
            let snapshot = page.snapshot().ok()?;
            if loom_runtime::controls::field_capture::protected_ancestor(snapshot.session, at as usize) { return None; }
            w.floats(&snapshot.layout.pointer_target(snapshot.layout.element(at as usize)?)?)?;
        }
        [Input::Text("presentation"), Input::Text(name), Input::Int(total)] => {
            let at = page.named_instance(name)?;
            let snapshot = page.snapshot().ok()?;
            if loom_runtime::controls::field_capture::protected_ancestor(snapshot.session, at as usize) { return None; }
            let layout = snapshot.layout;
            let (shown, covers, moves, side, path, mask) = layout.presentation(layout.element(at as usize)?);
            let f = shown.frame;
            w.floats(&[f.x, f.y, f.width, f.height, shown.opacity])?;
            w.floats(&shown.turn.offset)?;
            w.floats(&shown.fill.color.unwrap_or([0.; 4]))?;
            w.byte(covers.into())?;
            w.byte(moves.into())?;
            w.floats(&[shown.turn.scale[0], shown.border])?;
            w.floats(&shown.radii)?;
            w.byte(shown.smooth_corners.into())?;
            for field in [side, shown.trim.map(|t| t[1]), shown.window.map(|r| r.frame.width), shown.blur,
                          shown.shadow.map(|s| s.radius), shown.shadow.map(|s| s.opacity), shown.shadow.map(|s| s.offset[0]),
                          shown.reveal.map(|r| r.progress), shown.reveal.map(|r| r.count(usize::try_from(total).unwrap_or(0)) as f64), mask.map(|(_, end)| end)] {
                w.byte(field.is_some().into())?;
                if let Some(value) = field { w.floats(&[value])?; }
            }
            for data in [path, mask.map(|(path, _)| path)] {
                if let Some(data) = data {
                    let path = loom_vectors::path::Path::parse(data.as_bytes())?;
                    w.count(path.points.len() * 2)?;
                    for point in path.points { w.floats(&point)?; }
                } else {
                    w.count(0)?;
                }
            }
        }
        [Input::Text(kind @ ("shakeOffset" | "ringFraction" | "counterRolling")), Input::Text(name)] => {
            let at = page.named_instance(name)? as usize;
            let s = page.snapshot().ok()?;
            if loom_runtime::controls::field_capture::protected_ancestor(s.session, at) { return None; }
            let element = s.layout.element(at)?;
            match kind {
                "shakeOffset" => w.floats(&[s.layout.shake_offset(element)?])?,
                "ringFraction" => w.floats(&[s.layout.ring_fraction(s.display.drawing()?, element)?])?,
                _ => w.byte(s.layout.counter_rolling(element).into())?,
            }
        }
        [Input::Text("nextWake")] | [Input::Text("nextWake" | "frameWake"), Input::Double(_)] => {
            let scene = page.snapshot().ok()?.display.drawing()?;
            let wake = match request[0] {
                Input::Text("frameWake") if live.surface.renders_frames => scene.wake,
                Input::Text("frameWake") => scene.frame_wake(),
                _ => scene.next_wake(),
            };
            if let Some(wake) = wake {
                let elapsed = match (request.get(1), scene.frame_time()) {
                    (Some(Input::Double(now)), Some(at)) => (now - at).max(0.),
                    _ => 0.,
                };
                w.floats(&[(wake - elapsed).max(0.)])?;
            }
        }
        [Input::Text("chartLegend"), index, time] => {
            let s = page.snapshot().ok()?;
            let (i, _) = s.session.instances().iter().enumerate().filter(|(_, item)| item.kind == Kind::ChartLegend as u8).nth(integer(index)?)?;
            let e = s.layout.element(i)?;
            let frames = s.layout.chart_chips(e);
            let shift = s.layout.chart_shake(e, number(time)?);
            w.byte(shift.is_some().into())?;
            w.count(frames.len())?;
            if !frames.is_empty() {
                let command = s.display.drawing()?.commands.iter().find(|c| c.element == e && matches!(c.step, loom_runtime::display::Step::Control { .. }))?;
                let chart = command.chart(s.session, s.layout).ok()??;
                let legend = chart.chart_legend(live.surface.dark).ok()??;
                for (index, f) in frames.iter().enumerate() {
                    let offset = shift.filter(|&(n, _)| n == index).map_or(0., |(_, by)| by);
                    w.floats(&[f.x, f.y, f.width, f.height, offset])?;
                    w.byte(legend.chips.get(index)?.active.into())?;
                }
            }
        }
        [Input::Text("chartTransition"), index] => {
            let s = page.snapshot().ok()?;
            let instance = s.session.instances().iter().enumerate().filter(|(_, i)| i.kind == Kind::Chart as u8).nth(integer(index)?)?.0;
            let element = s.layout.element(instance)?;
            let (loading, reduced, reveal) = s.layout.chart_placeholder(element);
            w.byte(reduced.into())?;
            if loading {
                w.byte(0)?;
                w.string("loading")?;
                w.count(0)?;
                w.byte(0)?;
            } else {
                let command = s.display.drawing()?.commands.iter().find(|c| c.instance as usize == instance && matches!(c.step, loom_runtime::display::Step::Control { kind: Kind::Chart, .. }))?;
                let loom_runtime::display::Step::Control { frame, .. } = command.step else { return None };
                let source = command.chart(s.session, s.layout).ok()??;
                let describe = |w: &mut Writer, source: &loom_runtime::display::ChartSource<'_>| {
                    let shown = if source.shows_pie() { loom_charts::ChartKind::Pie } else { source.kind };
                    w.string(&format!("{shown:?}"))?;
                    let chart = source.stroke_chart(frame, live.surface.grid.backing, live.surface.dark).ok()??;
                    w.count(chart.sectors.len() * 6)?;
                    for sector in &chart.sectors {
                        let s = sector.slice;
                        w.floats(&[s.series as f64, s.sum, s.fraction, s.start_angle, s.end_angle, s.percent as f64])?;
                    }
                    Some(())
                };
                w.byte(source.zoomed_to_pie().into())?;
                describe(&mut w, &source)?;
                if let Some(progress) = reveal {
                    w.byte(1)?;
                    w.string("loading")?;
                    w.count(0)?;
                    w.floats(&[progress])?;
                } else if let Some((old, progress)) = source.previous(s.layout, element) {
                    w.byte(1)?;
                    describe(&mut w, &old)?;
                    w.floats(&[progress])?;
                } else {
                    w.byte(0)?;
                }
            }
        }
        [Input::Text("chart"), index] => {
            let s = page.snapshot().ok()?;
            let c = s.display.drawing()?.commands.iter().filter(|c| matches!(c.step, loom_runtime::display::Step::Control { kind: Kind::Chart, .. })).nth(integer(index)?)?;
            let loom_runtime::display::Step::Control { frame, .. } = c.step else { return None };
            let source = c.chart(s.session, s.layout).ok()??;
            let motion = source.motion?;
            let chart = source.stroke_chart(frame, live.surface.grid.backing, live.surface.dark).ok()??;
            let target = source.target_range().ok()?;
            let (left, right) = source.axes()?;
            let area = chart.local_plot;
            w.byte(s.layout.chart_moves(c.element).into())?;
            w.byte(source.shows_pie().into())?;
            w.floats(&[area.x, area.y, area.width, area.height, target.lower, target.upper,
                motion.range.lower, motion.range.upper, left.lower, left.upper])?;
            w.byte(right.is_some().into())?;
            if let Some(right) = right { w.floats(&[right.lower, right.upper])?; }
            for items in [&motion.weights, &motion.pops] {
                w.count(items.len())?;
                w.floats(items)?;
            }
            for right in [false, true] {
                let ticks = chart.vertical.iter().filter(|tick| tick.2 == right);
                w.count(ticks.clone().count())?;
                for tick in ticks { w.string(&tick.1)?; }
            }
            w.count(chart.strokes.len())?;
            for (_, points) in chart.strokes {
                w.count(points.len() * 2)?;
                for p in points { w.floats(&[p.x, p.y])?; }
            }
            w.count(chart.sectors.len())?;
            for sector in chart.sectors { w.floats(&[sector.angle])?; }
            if let Some(f) = motion.tooltip.get() { w.floats(&[f.x, f.y, f.width, f.height])?; }
        }
        [Input::Text(kind @ ("pie" | "pieTotal")), index] => {
            let snapshot = page.snapshot().ok()?;
            let scene = snapshot.display.drawing()?;
            let command = scene.commands.iter().filter(|c| matches!(c.step, loom_runtime::display::Step::Control { kind: Kind::PieChart, .. })).nth(integer(index)?)?;
            let mut sectors = Vec::new();
            let pie = command.pie_layers(snapshot.layout, scene, |ring| sectors.push(ring.sector))?;
            if kind == "pieTotal" {
                let line = pie.fitted.get()?;
                w.floats(&[pie.layout.total_limit(), line.width, f64::from(line.size)])?;
                w.count(line.cells.len())?;
                for (c, cell) in pie.text.chars().zip(&line.cells) {
                    w.string(c.encode_utf8(&mut [0; 4]))?;
                    w.floats(cell)?;
                }
                if let Some(glyphs) = &line.rolling {
                    w.count(glyphs.len())?;
                    for (text, x) in glyphs {
                        w.string(text)?;
                        w.floats(&[*x])?;
                    }
                }
            } else {
                w.count(sectors.len())?;
                for s in sectors { w.floats(&[s.count as f64, s.radius, s.middle()])?; }
                w.floats(&[pie.total, pie.drifted])?;
                w.byte(pie.rolls.into())?;
                w.byte(pie.leaving.into())?;
                w.string(pie.hovered.unwrap_or_default())?;
                if let Some((text, opacity)) = pie.badge {
                    w.string(text)?;
                    w.floats(&[opacity])?;
                }
            }
        }
        [Input::Text("sceneMotion")] => w.byte(page.snapshot().ok()?.session.scene_moving().into())?,
        [Input::Text("sceneUsage"), Input::Bool(redraw)] => {
            let snapshot = page.snapshot().ok()?;
            let scene = snapshot.display.drawing()?;
            w.u64(scene.turn())?;
            w.count(scene.kept_commands())?;
            if redraw { page.show_rows_again(); }
        }
        [Input::Text("listChildren"), Input::Bool(enabled)] => page.list_children(enabled, true),
        [Input::Text("listChildren"), Input::Bool(enabled), Input::Bool(reuse)] => page.list_children(enabled, reuse),
        [Input::Text("rowReplay")] => {
            let scene = page.snapshot().ok()?.display.drawing()?;
            w.count(scene.replayed_rows)?;
            w.count(scene.resting_rows)?;
        }
        [Input::Text("listedChildren")] => w.count(page.snapshot().ok()?.display.drawing()?.listed)?,
        [Input::Text("fillDraws")] => w.u64(page.snapshot().ok()?.display.drawing()?.fill_draws.load(std::sync::atomic::Ordering::Relaxed))?,
        [Input::Text("particleLayer")] => {
            let s = page.snapshot().ok()?;
            let scene = s.display.drawing()?;
            let item = s.session.instances().iter().enumerate().find(|(at, _)| {
                s.layout.element(*at).is_some_and(|e| s.layout.draws_particles(e) && scene.has_particles(s.layout, e))
            })?.1;
            w.u64(item.identity.0)?;
        }
        [Input::Text("particles"), index] => {
            let snapshot = page.snapshot().ok()?;
            let (at, item) = snapshot.session.instances().iter().enumerate()
                .filter(|(at, _)| snapshot.layout.element(*at).is_some_and(|e| snapshot.layout.draws_particles(e))).nth(integer(index)?)?;
            let scene = snapshot.display.drawing()?;
            let element = snapshot.layout.element(at)?;
            let (runs, sources, sparks) = scene.particles(snapshot.layout, element)?;
            let (additive, textures) = scene.particle_textures(snapshot.layout, element)?;
            w.u64(item.identity.0)?;
            w.count(runs)?;
            w.count(sources)?;
            w.byte(additive.into())?;
            w.count(textures.len())?;
            for (name, side) in textures {
                w.string(name)?;
                w.floats(&[side])?;
            }
            for spark in sparks { w.floats(&spark)?; }
        }
        [Input::Text("needsHostTexts")] => w.byte((!page.needed_host_texts().is_empty()).into())?,
        [Input::Text("neededHostTexts")] => {
            let needed = page.needed_host_texts();
            let count = needed.len().min(loom_runtime::layout::host_text::MAX_BATCH);
            w.count(count)?;
            for (name, generation) in &needed[..count] {
                w.string(name)?;
                w.put(&generation.to_le_bytes())?;
            }
        }
        [Input::Text("hostTextLayouts"), Input::List(items)] => {
            let decoded = decode_host_text_batch(items)?;
            let affected = page.put_host_text_layouts(decoded);
            if !affected.is_empty() {
                live.metrics.forget_hosted_texts(page.session(), &affected);
            }
            w.byte(1)?;
        }
        [Input::Text("dropHostTexts"), Input::List(items)] => {
            let names = items.iter().copied().map(super::text).collect::<Option<Vec<_>>>()?;
            let affected = page.drop_host_texts(&names);
            if !affected.is_empty() {
                live.metrics.forget_hosted_texts(page.session(), &affected);
            }
            w.byte(1)?;
        }
        [Input::Text("needsWallpaper")] => w.byte(page.snapshot().ok()?.layout.needs_theme_wallpaper().into())?,
        [Input::Text("leaving")] => w.byte(page.snapshot().ok()?.display.drawing().is_some_and(|scene| scene.exits.is_leaving()).into())?,
        [Input::Text("wallpaperPhase"), Input::Text(id)] => {
            let at = page.named_instance(id)?;
            let layout = page.snapshot().ok()?.layout;
            w.u64(layout.wallpaper_phase(layout.element(at as usize)?)? as u64)?;
        }
        [Input::Text("loadMore")] => {
            for id in page.host_load_more().ok()? {
                w.string(&id)?;
            }
        }
        [Input::Text("native"), Input::List(kinds), ..] => {
            let wanted = super::media_slots::requested(kinds)?;
            let snapshot = page.snapshot().ok()?;
            let protected = match &request[2..] {
                [] => &[][..],
                [Input::List(nodes)] => *nodes,
                _ => return None,
            };
            let instances = snapshot.session.instances();
            let field = !protected.is_empty() && instances.iter().any(|i| {
                i.kind == loom_runtime::layout::tree::Kind::TextField as u8 &&
                    protected.iter().any(|n| matches!(n, Input::Int(node) if *node == i64::from(i.node.0)))
            });
            let mut state = 0;
            for (at, _) in instances.iter().enumerate().filter(|(_, i)| wanted[usize::from(i.kind)]) {
                if super::media_slots::skip(&snapshot, at) { continue }
                if !super::media_slots::is_slot(&snapshot, at) { state = 1; break }
                state = 3;
            }
            w.byte(if field { 2 } else { state })?;
        }
        [Input::Text("mediaSlots")] => super::media_slots::write(page, &[Input::Int(loom_runtime::layout::tree::Kind::Media as i64)], &mut w)?,
        [Input::Text("mediaSlots"), Input::List(kinds), Input::Int(since), Input::Bool(controls), ref rest @ ..] => {
            let presented = match rest { [] => &[], [Input::List(presented)] => *presented, _ => return None };
            live.media.write(page, kinds, since as u64, controls, presented, &mut w)?
        }
        [Input::Text("mediaSlots"), Input::List(kinds)] => super::media_slots::write(page, kinds, &mut w)?,
        [Input::Text("visiblePlayback"), Input::List(players), x, y, width, height, Input::Int(owner), distance] => {
            let viewport = loom_motion::Rect::new(number(x)?, number(y)?, number(width)?, number(height)?);
            let slide = super::Slide { instance: u32::try_from(owner).ok()?, distance: number(distance)? };
            super::media_slots::visible_playback(page, players, viewport, slide.scroll(), &mut w)?;
        }
        [Input::Text("mediaInside"), target] => {
            let at = match target {
                Input::Text(name) => page.named_instance(name)?,
                Input::List([Input::Int(node), Input::Int(ordinal)]) => resolve(page, *node, *ordinal)?,
                _ => return None,
            };
            let snapshot = page.snapshot().ok()?;
            let layout = snapshot.layout;
            let root = layout.element(at as usize)?;
            let slots = snapshot.session.instances().iter().enumerate().filter(|(i, item)| {
                item.kind == Kind::Media as u8 && layout.element(*i).is_some_and(|e| e == root || layout.is_inside(e, root))
            });
            for (_, item) in slots { w.u64(item.identity.0)?; }
        }
        [Input::Text("platformNodes"), Input::Bool(pins)] => {
            let session = page.snapshot().ok()?.session;
            let all = session.instances();
            let mut keep = vec![false; all.len()];
            let mut lists = false;
            let mut drops = false;
            for (at, item) in all.iter().enumerate() {
                if item.kind == 30 && item.properties.slice(session.properties())?.iter().any(|p| p.key == 192 && session.values().truth(p.value).unwrap_or(true)) { return None }
                drops |= item.properties.slice(session.properties())?.iter().any(|p| matches!(p.key, 184 | 185) && p.action.is_some());
                let lazy = item.kind == 16 && session.lazy_rows(item.identity).is_some();
                if !lazy && !matches!(item.kind, 12 | 30) { continue }
                lists |= lazy;
                let mut parent = Some(at);
                while let Some(index) = parent {
                    if keep[index] { break }
                    let ancestor = all.get(index)?;
                    if ancestor.row_index.is_some() { return None }
                    keep[index] = true;
                    parent = ancestor.parent.map(|p| p as usize);
                }
            }
            if !lists && !pins { return None }
            *keep.first_mut()? = true;
            w.byte(drops.into())?;
            w.count(keep.iter().filter(|&&kept| kept).count())?;
            let mut nodes = std::collections::HashSet::new();
            for (_, item) in all.iter().enumerate().filter(|(at, _)| keep[*at]) {
                if !nodes.insert(item.node) { return None }
                w.u64(item.identity.0)?;
                w.u32(item.node.0)?;
                w.u32(item.parent.map_or(u32::MAX, |parent| all[parent as usize].node.0))?;
                let mut props = item.properties.slice(session.properties())?.iter().filter(|p| {
                    matches!(item.kind, 12 | 30 | 13 | 33) && p.action.is_none() && p.binding.is_none()
                });
                w.count(props.clone().count())?;
                for p in &mut props {
                    w.put(&p.key.to_le_bytes())?;
                    w.value(session.values(), p.value, 0)?;
                }
            }
        }
        [Input::Text("stepIndex"), target, Input::Int(direction @ (-1 | 1))] => {
            use loom_runtime::controls::{actions::Actions, widgets};
            let at = focus_target(page, target)??;
            let session = page.snapshot().ok()?.session;
            if session.instances().get(at as usize)?.kind != Kind::StepSlider as u8 { return None }
            if let Some(Input::Int(next)) = Actions::default().adjustment(session, at, widgets::Kind::StepSlider, direction as i32).ok()? {
                w.u32(next.try_into().ok()?)?;
            }
        }
        [Input::Text("tabBoundary"), Input::Bool(back)] => {
            let current = page.focused_identity();
            let edge = page.tab_stop(None, back).ok()?;
            let items = page.snapshot().ok()?.session.instances();
            let boundary = edge.and_then(|at| items.get(at as usize)).is_some_and(|item| Some(item.identity) == current);
            w.byte(boundary.into())?;
        }
        [Input::Text("focusRoute"), from, Input::Text(key)] if key.len() <= 128 => {
            let id = match from {
                Input::Null => page.focused_identity().map(|id| id.0 as i64),
                Input::Int(id) => Some(id),
                _ => return None,
            };
            let takes = if let Some(id) = id {
                instance(page, id).and_then(|at| page.focus_takes_key(at, key)).or_else(|| { *reason = Reason::Stale; None })?
            } else { false };
            w.byte(takes.into())?;
        }
        [Input::Text("tabStop"), direction, from] => {
            let current = focus_target(page, from).or_else(|| { *reason = Reason::Stale; None })?;
            let stop = match direction {
                Input::Bool(forward) => page.tab_stop(current, forward),
                Input::Text("editor") => {
                    let after = current.or_else(|| page.focused_identity().and_then(|id| instance(page, id.0 as i64)));
                    page.first_editor(after)
                }
                _ => return None,
            };
            if let Some(next) = stop.ok()? {
                let items = page.snapshot().ok()?.session.instances();
                let item = items.get(next as usize)?;
                w.u64(u64::from(item.node.0) << 32 | u64::from(crate::mac_display::name(items, next as usize)))?;
                w.u32(next)?;
                w.u64(item.identity.0)?;
                for (scroll, delta) in page.tab_reveal(next).ok()? {
                    w.u32(scroll)?;
                    w.floats(&[delta])?;
                }
            } else {
                w.u64(u64::MAX)?;
            }
        }
        [Input::Text("tabRing"), ref target @ ..] => {
            let (identity, args) = match target {
                [] => (page.focused_identity()?.0 as i64, target),
                [Input::Int(id), args @ ..] => (*id, args),
                _ => return None,
            };
            let slide = match args {
                [] => None,
                &[scroll, distance] => super::interaction::slide(scroll, distance)?,
                _ => return None,
            };
            if let Some(at) = instance(page, identity).filter(|&at| page.tab_visible(at)) {
                w.u32(at)?;
                if let Some(ring) = page.tab_ring(at, slide) {
                    w.floats(&[ring.frame.x, ring.frame.y, ring.frame.width, ring.frame.height, ring.radius])?;
                }
            } else {
                w.u32(u32::MAX)?;
            }
        }
        [Input::Text("firstEditor")] => {
            if let Some(at) = page.first_editor(None).ok()? {
                w.u64(page.snapshot().ok()?.session.instances().get(at as usize)?.identity.0)?;
            }
        }
        [Input::Text("fieldOrder")] => {
            for item in page.snapshot().ok()?.session.instances() {
                if hosted_editor(item.kind) {
                    w.put(&item.identity.0.to_le_bytes())?;
                }
            }
        }
        [Input::Text("field"), Input::Int(instance)] => {
            let at = u32::try_from(instance).ok()?;
            let session = page.snapshot().ok()?.session;
            let item = session.instances().get(at as usize)?;
            if !hosted_editor(item.kind) && !matches!(Kind::from_code(item.kind), Some(Kind::Scroll | Kind::HScroll)) {
                return None;
            }
            let locals = session.instance_locals(at)?;
            w.u32(item.node.0)?;
            w.count(locals.len())?;
            for &value in locals {
                w.value(session.values(), value, 0)?;
            }
        }
        [Input::Text("isBusy"), Input::Int(field)] => {
            let at = instance(page, field)?;
            w.put(&[loom_runtime::access::waits(page.snapshot().ok()?.session, at).ok()?.into()])?;
        }
        [Input::Text("wheelAxis")] => {
            use loom_runtime::controls::wheel::Axis;
            w.string(match page.wheel_axis()? {
                Axis::Vertical => "vertical",
                Axis::Horizontal => "horizontal",
            })?;
        }
        [Input::Text("rowIcon"), Input::Text(name)] => {
            use loom_runtime::display::{Effect, Step};
            let snapshot = page.snapshot().ok()?;
            let scene = snapshot.display.drawing()?;
            for (index, command) in scene.commands.iter().enumerate().rev() {
                let Step::RowLabel { label, frame } = command.step else { continue };
                let icon = scene.row_labels.get(label as usize)?;
                if icon.size.is_some() || icon.text.as_ref() != name { continue }
                if loom_runtime::controls::field_capture::protected_ancestor(snapshot.session, command.instance as usize) { return None; }
                let mut place = Affine::moved(0., 0.);
                for group in scene.commands[..index].iter().rev() {
                    if let Step::Group { effect: Effect::Transform(turn), end } = group.step && end as usize > index {
                        place = place.then(turn);
                    }
                }
                let shown = place.bounds(frame);
                w.floats(&[shown.x, shown.y, shown.width, shown.height])?;
                break;
            }
        }
        [Input::Text("swipes")] => {
            let rows = page.swiped_rows();
            let held = page.held_swipe();
            let calls = std::mem::take(&mut live.swipe_calls);
            super::swipes::write(&mut w, page.snapshot().ok()?.session, rows, held, calls)?;
        }
        [Input::Text("cleared")] => super::swipes::write_keys(&mut w, page.take_cleared_tokens().into_iter().map(super::swipes::without_argument).collect())?,
        [Input::Text("drawingActivity")] => {
            let s = page.snapshot().ok()?;
            let active = s.session.instances().iter().enumerate().filter_map(|(i, item)| {
                (s.layout.plays_keyframes(s.layout.element(i)?, s.seconds)
                    && !loom_runtime::controls::field_capture::protected_ancestor(s.session, i))
                    .then(|| super::swipes::without_argument((item.identity, item.node.0)))
            });
            super::swipes::write_keys(&mut w, active.collect())?;
        }
        [Input::Text("pressedBar")] => {
            if let Some(at) = page.pressed_scroll_bar() {
                let item = page.session().instances().get(at as usize)?;
                w.u64(item.identity.0)?;
                w.u32(item.node.0)?;
                w.byte(page.holds_scroll_thumb().into())?;
            }
        }
        [Input::Text("activation")] => {
            if let Some((id, node)) = live.activation.take() {
                w.put(&id.to_le_bytes())?;
                w.u32(node)?;
            }
        }
        [Input::Text("keys")] => super::swipes::write_keys(&mut w, std::mem::take(&mut live.key_calls))?,
        [Input::Text("rowChanges"), Input::Int(node), Input::Int(count), previous] => {
            let session = page.snapshot().ok()?.session;
            let node = u32::try_from(node).ok()?;
            let mut lists = session.instances().iter().filter(|item| item.node.0 == node && session.lazy_rows(item.identity).is_some());
            let id = lists.next()?.identity;
            let (total, next) = session.lazy_rows(id)?;
            if lists.next().is_some() || u32::try_from(count).ok()? != total {
                return None;
            }
            let retained = session.retained_rows(id)?;
            let previous = super::list(previous)?;
            let mut old = previous.iter().copied().map(integer::<u32>).collect::<Option<Vec<_>>>()?;
            old.sort_unstable();
            let leaving: Vec<_> = old.iter().copied().filter(|i| !next.contains(i) && retained.binary_search(i).is_err()).collect();
            let mut arriving: Vec<_> = next.chain(retained.iter().copied()).filter(|i| old.binary_search(i).is_err()).collect();
            if !retained.is_empty() {
                arriving.sort_unstable();
            }
            for rows in [leaving, arriving] {
                w.count(rows.len())?;
                for index in rows {
                    w.u32(index)?;
                }
            }
        }
        [Input::Text("rowHandles"), Input::List(ways)] => {
            let snapshot = page.snapshot().ok()?;
            for row in row_ways::rows(page, ways)? {
                let at = row.and_then(|id| snapshot.layout.mounted_instance(id));
                w.u64(row.map_or(0, |id| id.0))?;
                w.u32(at.unwrap_or(u32::MAX))?;
            }
        }
        [Input::Text("presentation"), owner, x, y] => {
            let identity = identity(page, owner)?;
            let at = instance(page, identity)?;
            let hit = page.presentation_hit(at, Point { x: number(x)?, y: number(y)? }).ok()??;
            w.put(&identity.to_le_bytes())?;
            w.byte(hit.into())?;
        }
        [Input::Text("foreground"), x, y] => {
            w.byte(page.foreground_hit(Point { x: number(x)?, y: number(y)? }).ok()?.into())?;
        }
        [Input::Text("takesDrops")] => w.byte(page.takes_drops().ok()?.into())?,
        [Input::Text("dropShield"), x, y, width, height] => {
            let area = loom_runtime::model::Frame { x: number(x)?, y: number(y)?, width: number(width)?, height: number(height)? };
            if let Some(shield) = page.drop_shield(area).ok()? {
                w.byte(shield.kinds.bits())?;
                w.floats(&[shield.area.x, shield.area.y, shield.area.width, shield.area.height])?;
            }
        }
        [Input::Text("textureSource"), Input::Text(name), Input::Text(consumer)] => {
            let snapshot = page.snapshot().ok()?;
            let layout = snapshot.layout;
            let element = |id| layout.element(page.named_instance(id)? as usize);
            let reader = if consumer.is_empty() { u32::MAX } else { element(consumer)? };
            let source = loom_runtime::controls::field_capture::texture_source(&snapshot, reader, name)?;
            w.byte(u8::from(source != element(name)? || !layout.layout.tree.is_live(source)))?;
        }
        [Input::Text("headerAt"), Input::Int(id), offset] => {
            let at = instance(page, id)?;
            let snapshot = page.snapshot().ok()?;
            let rows = snapshot.layout.element(at as usize)?;
            let offset = number(offset).filter(|n| n.is_finite())?;
            let (index, dy) = snapshot.layout.header_at(rows, snapshot.viewport, offset).unwrap_or((u32::MAX, 0.));
            w.u32(index)?;
            w.floats(&[dy])?;
        }
        [Input::Text("gridEdit"), Input::Int(id), offset] => {
            page.capture_host_grid(loom_runtime::identity::InstanceId(id as u64), number(offset).filter(|n| n.is_finite())?);
        }
        [Input::Text("moveDisplayRow"), list, from, to, ref options @ ..] => {
            let (held, _profile) = match options {
                [] => (false, false),
                [Input::Bool(held), Input::Bool(profile)] => (*held, *profile),
                _ => return None,
            };
            let id = identity(page, list)?;
            #[cfg(feature = "language-server")]
            let probe = _profile.then(loom_runtime::probe::Probe::start);
            let instance = instance(page, id)?;
            let id = loom_runtime::identity::InstanceId(id as u64);
            let (from, to) = (integer(from)?, integer(to)?);
            if !page.drags_rows_of(id) && !page.take_cancelled_row_move(id, from, to) {
                let sized = page.with_session(|s| {
                    let node = s.instances()[instance as usize].node;
                    let tree = &s.document().tree;
                    let sized = tree.node(node).and_then(|n| n.properties.slice(&tree.properties))
                        .is_some_and(|props| props.iter().any(|p| p.key == 290));
                    s.step(&[loom_runtime::session::Event::Reorder { instance, from, to }])?;
                    if !held { s.release_display_order(id); }
                    Ok(sized && s.lazy_rows(id).is_some())
                }).ok()?;
                if sized { page.host_row_facts(id).ok()?; }
            }
            w.byte(1)?;
            #[cfg(feature = "language-server")]
            if let Some(probe) = probe { w.profile(probe)?; }
        }
        [Input::Text("releaseDisplayOrder"), Input::Int(id)] => {
            let id = loom_runtime::identity::InstanceId(id as u64);
            if !page.drags_rows_of(id) {
                page.with_session(|s| { s.release_display_order(id); Ok(()) }).ok()?;
            }
            w.byte(1)?;
        }
        [Input::Text("rowOrder"), Input::Int(node), Input::Int(name)] => {
            let at = resolve(page, node, name)?;
            let session = page.snapshot().ok()?.session;
            let list = session.instances().get(at as usize).filter(|item| item.kind == Kind::ForEach as u8)?;
            w.u32(at)?;
            w.byte(session.display_order(list.identity).is_some().into())?;
            for (index, item) in session.instances().iter().enumerate() {
                if item.parent == Some(at) && let Some(key) = item.row_key {
                    w.value(session.values(), key, 0)?;
                    w.u64(item.identity.0)?;
                    w.value(session.values(), *session.instance_locals(index.try_into().ok()?)?.last()?, 0)?;
                }
            }
        }
        [Input::Text("rowHole")] => {
            if let Some(hole) = page.lifted_row_hole() {
                w.count(hole)?;
            }
        }
        [Input::Text("reordering")] => w.byte(u8::from(page.is_reordering()))?,
        [Input::Text("surface"), Input::Text(name)] => {
            let at = page.named_instance(name)?;
            let snapshot = page.snapshot().ok()?;
            let layout = snapshot.layout;
            let session = snapshot.session;
            let items = session.instances();
            let item = items.get(at as usize)?;
            if loom_runtime::controls::field_capture::texture_source(&snapshot, u32::MAX, name)? != layout.element(at as usize)? { return None; }
            let row = std::iter::successors(Some(item), |i| i.parent.and_then(|p| items.get(p as usize))).find(|i| {
                Kind::from_code(i.kind) == Some(Kind::Group) && i.parent.and_then(|p| items.get(p as usize)).is_some_and(|parent| {
                    Kind::from_code(parent.kind) == Some(Kind::ForEach) &&
                        parent.properties.slice(session.properties()).is_some_and(|props| props.iter().any(|p| p.key == 114 && p.action.is_some()))
                })
            }).map(|i| i.identity);
            w.put(&item.identity.0.to_le_bytes())?;
            let f = page.inspected_frame(at).ok()?;
            let clip = page.anchor(at, None).ok()??;
            w.floats(&[f.x, f.y, f.width, f.height, clip.x, clip.y, clip.width, clip.height])?;
            w.byte(row.is_some_and(|id| page.is_movable_row_for_identity(id).unwrap_or(false)).into())?;
        }
        [Input::Text("textRoll"), Input::Int(identity)] => {
            let s = page.snapshot().ok()?;
            let at = s.layout.mounted_instance(loom_runtime::identity::InstanceId(identity as u64))?;
            if loom_runtime::controls::field_capture::protected_ancestor(s.session, at as usize) { return None; }
            let roll = s.layout.text_roll(s.layout.element(at as usize)?);
            w.byte(roll.is_some().into())?;
            if let Some(roll) = roll.filter(|roll| roll.at.is_some()) { w.floats(&[roll.progress])?; }
        }
        [Input::Text("elementName"), Input::Int(identity)] => {
            let snapshot = page.snapshot().ok()?;
            let at = snapshot.layout.mounted_instance(loom_runtime::identity::InstanceId(identity as u64))?;
            let element = snapshot.layout.element(at as usize)?;
            w.string(&snapshot.layout.id(snapshot.session, element))?;
        }
        [Input::Text("namedParts"), Input::Text(name)] => {
            let snapshot = page.snapshot().ok()?;
            let layout = snapshot.layout;
            let tree = &layout.layout.tree;
            let mut pending = vec![layout.element(page.named_instance(name)? as usize)?];
            while let Some(element) = pending.pop() {
                if !tree.is_live(element) || tree.style(element).has(loom_runtime::layout::style::flag::HIDDEN) { continue; }
                let id = layout.id(snapshot.session, element);
                if !id.is_empty() { w.string(&id)?; }
                pending.extend_from_slice(tree.children(element));
            }
        }
        [Input::Text("keepPressedHost"), way] => {
            let id = match way {
                Input::Null => None,
                _ => row_ways::rows(page, &[way])?.pop()?,
            };
            page.keep_pressed_host(id);
            w.byte(1)?;
        }
        [Input::Text("keepSpokenRow"), Input::Text(name)] => {
            page.keep_spoken_row(name);
            w.byte(1)?;
        }
        [Input::Text("revealLists")] => {
            let session = page.snapshot().ok()?.session;
            for row in session.instances() {
                if session.lazy_rows(row.identity).is_some() {
                    w.u64(row.identity.0)?;
                    w.u64(session.row_facts_revision(row.identity).ok()?)?;
                }
            }
        }
        [Input::Text(kind @ ("audioEmitter" | "bodyDisplacement")), Input::Text(id)] => {
            let at = page.named_instance(id)?;
            let snapshot = page.snapshot().ok()?;
            let item = snapshot.session.instances().get(at as usize)?;
            if kind == "audioEmitter" {
                w.string(live.audio.emitter_key(item.identity.0)?)?;
            } else {
                w.floats(&snapshot.display.drawing()?.body_displacement(item.identity)?)?;
            }
        }
        [Input::Text("codeCells"), Input::Text(id), time] => {
            let at = page.named_instance(id)?;
            let snapshot = page.snapshot().ok()?;
            let cells = snapshot.display.drawing()?.shown_code_cells(snapshot.session, at, number(time)?)?;
            w.put(&cells)?;
        }
        [Input::Text("linearBar"), Input::Text(id)] => {
            let at = page.named_instance(id)? as usize;
            let snapshot = page.snapshot().ok()?;
            let scene = snapshot.display.drawing()?;
            let identity = snapshot.session.instances().get(at)?.identity;
            let (bar, ranges, wait) = scene.linear_bar(identity)?;
            w.floats(&[wait.unwrap_or(-1.)])?;
            w.byte(scene.scrubber_name(snapshot.layout.element(at)?).is_some().into())?;
            w.byte(bar.preview.is_some().into())?;
            w.count(ranges.len())?;
            for r in [bar.container, bar.progress, bar.fetching].into_iter().chain(bar.preview).chain(ranges.iter().copied()) {
                w.floats(&[r.min_x(), r.min_y(), r.width(), r.height()])?;
            }
        }
        [Input::Text("voicePlayback"), Input::Text(id)] => {
            let at = page.named_instance(id)?;
            let snapshot = page.snapshot().ok()?;
            let item = snapshot.session.instances().get(at as usize)?;
            let voice = snapshot.display.drawing()?.voice_playback(item.identity)?;
            w.count(voice.bands.len())?;
            for band in voice.bands {
                w.floats(&band.scale)?;
                w.floats(&[f64::from(band.fill[3])])?;
                w.byte(band.circle.into())?;
                w.byte(band.path.into())?;
                w.byte(band.changing_level.into())?;
                if let Some((start, duration)) = band.cycle {
                    w.byte(1)?;
                    w.floats(&[start, duration])?;
                } else {
                    w.byte(0)?;
                }
            }
            if let Some((start, curve, end)) = voice.spring
                && let loom_motion::CurveKind::Spring { damping, .. } = curve.kind
            {
                w.floats(&[start, damping, end])?;
            }
        }
        [Input::Text("pressScale"), Input::Int(node), Input::Int(name)] => {
            let at = resolve(page, node, name)?;
            let layout = page.snapshot().ok()?.layout;
            let (scale, start) = layout.press_scale(layout.element(at as usize)?)?;
            w.floats(&[scale.from, scale.to, start, loom_motion::PRESS_DURATION])?;
            w.floats(&loom_motion::PressScale::SPRING)?;
        }
        [Input::Text("revealRow"), Input::Text(name), scale, Input::Bool(animated), Input::Bool(flash)] => {
            w.byte(page.reveal_row(name, number(scale)?, animated, flash).into())?;
        }
        [Input::Text("revealMotions")] => {
            let motions = page.snapshot().ok()?.layout.reveal_flights().collect::<Vec<_>>();
            w.count(motions.len())?;
            for (name, flight) in motions {
                let curve = flight.curve();
                let spring = match curve.kind {
                    loom_motion::CurveKind::Spring { spring_duration, .. } => spring_duration,
                    loom_motion::CurveKind::Bezier(_) => 0.,
                    _ => -1.,
                };
                let (start, end) = (flight.start(), flight.end());
                w.string(name)?;
                w.floats(&[flight.to, flight.place(start), flight.residual(start), flight.residual(end), curve.duration, spring])?;
            }
        }
        [Input::Text("revealFlash"), Input::Text(name)] => {
            let at = page.named_instance(name)?;
            let snapshot = page.snapshot().ok()?;
            let (frame, card) = snapshot.layout.reveal_flash(at)?;
            w.floats(&[frame.x, frame.y, frame.width, frame.height])?;
            if let Some((host, bounds)) = card {
                let items = snapshot.session.instances();
                w.u32(items.get(host as usize)?.node.0)?;
                w.u32(crate::mac_display::name(items, host as usize))?;
                w.floats(&[bounds.x, bounds.y])?;
            }
        }
        [Input::Text("namedGlass"), Input::Text(name)] if !name.is_empty() => {
            let s = page.snapshot().ok()?;
            for (at, item) in s.session.instances().iter().enumerate() {
                if item.properties.slice(s.session.properties())?.iter().any(|p| p.key == 87)
                    && let Some(element) = s.layout.element(at)
                    && s.layout.id(s.session, element) == name
                {
                    w.put(&item.identity.0.to_le_bytes())?;
                }
            }
        }
        [Input::Text("namedLayer"), key] => {
            let at = match key {
                Input::Text(name) => page.named_instance(name)?,
                Input::List([generation, revision, identity, offset]) => {
                    let snapshot = page.snapshot().ok()?;
                    let root = row_scope(&snapshot, id, Input::List(&[*generation, *revision, *identity]), reason)??;
                    let at = root.checked_add(integer::<u32>(*offset)?)?;
                    if at != root && !snapshot.layout.is_inside(snapshot.layout.element(at as usize)?, snapshot.layout.element(root as usize)?) { return None }
                    at
                }
                _ => row_scope(&page.snapshot().ok()?, id, key, reason)??,
            } as usize;
            let items = page.snapshot().ok()?.session.instances();
            let item = items.get(at)?;
            w.put(&item.identity.0.to_le_bytes())?;
            w.u32(item.node.0)?;
            w.u32(crate::mac_display::name(items, at))?;
        }
        [Input::Text("flightKnown"), Input::Text(name)] => super::flights::known(&page.snapshot().ok()?, name, &mut w)?,
        [Input::Text("flightSource"), Input::Text(name)] |
        [Input::Text("flightSource"), Input::Text(name), Input::Text("mount")] => super::flights::source(&page.snapshot().ok()?, name, request.len() == 3, &mut w)?,
        [Input::Text("flightCovers"), Input::List(ids)] |
        [Input::Text("flightCovers"), Input::List(ids), Input::Text("mount")] => super::flights::covers(&page.snapshot().ok()?, ids, request.len() == 3, &mut w)?,
        [Input::Text("flightRoute"), Input::Int(id)] |
        [Input::Text("flightRoute"), Input::Int(id), Input::Text("mount")] => super::flights::route(&page.snapshot().ok()?, id as u64, request.len() == 3, &mut w)?,
        [Input::Text("pinEntries")] => {
            let session = page.snapshot().ok()?.session;
            let pins = session.instances().iter().enumerate().filter_map(|(at, instance)| {
                let props = instance.properties.slice(session.properties())?;
                let spec = props.iter().rev().find(|p| p.key == 292 && p.action.is_none())?.value;
                (spec != loom_runtime::model::Value::Null).then_some((at as u32, spec))
            }).collect::<Vec<_>>();
            w.count(pins.len())?;
            for (at, spec) in pins {
                let f = page.original_pin_frame(at).ok()?;
                let session = page.snapshot().ok()?.session;
                let instance = session.instances().get(at as usize)?;
                instance.parent?;
                w.put(&instance.identity.0.to_le_bytes())?;
                w.u32(instance.node.0)?;
                w.u32(crate::mac_display::name(session.instances(), at as usize))?;
                w.floats(&[f.x, f.y, f.width, f.height])?;
                w.value(session.values(), spec, 0)?;
            }
        }
        [Input::Text("adjustStep"), Input::Int(id), Input::Int(direction @ (-1 | 1))] => {
            w.count(page.adjust_step(id as u64, direction as i32)?)?;
        }
        [Input::Text("stepThumb"), Input::Int(id), now] => {
            let now = number(now).filter(|time| time.is_finite())?;
            if let Some((position, wake)) = page.step_thumb(id as u64, now) {
                w.floats(&[position])?;
                if let Some(wake) = wake { w.floats(&[wake])? }
            }
        }
        [Input::Text("turnScrollBar"), Input::Int(id), target, now] => {
            use loom_runtime::page::AccessAction;
            let action = match target {
                Input::Text("increment") => AccessAction::Increment,
                Input::Text("decrement") => AccessAction::Decrement,
                value => AccessAction::ScrollTo(number(value).filter(|v| v.is_finite())?),
            };
            if !page.turn_told(id as u64, action, number(now)?, &mut live.metrics).ok()? { return None }
            w.byte(1)?;
        }
        [Input::Text("scrollPins"), offset, ref args @ ..] => {
            use loom_runtime::{display::PinSpan, identity::InstanceId};
            let offset = number(offset)?;
            let previous = if let [scale, Input::List(entries), Input::Bool(scrolling)] = args {
                let spans = entries.iter().map(|&entry| {
                    let Input::List(&[Input::Int(id), shift, before, after, Input::Bool(content), Input::Bool(snap_difference), Input::Bool(fractional)]) = entry else { return None };
                    Some((InstanceId(id as u64), number(shift)?, PinSpan {
                        before: number(before)?, after: number(after)?, content, snap_difference, fractional,
                    }))
                }).collect::<Option<Vec<_>>>()?;
                page.track_pins(&spans, offset, number(*scale)?).ok()?.filter(|_| *scrolling)
            } else if args.is_empty() && page.slide_pins(offset) {
                None
            } else {
                w.byte(0)?;
                return Some(w.0);
            };
            let pins = page.pin_scroll()?;
            w.byte(1)?;
            w.floats(&[offset, pins.offset])?;
            if args.is_empty() {
                w.count(0)?;
            } else {
                let updates: Vec<_> = pins.updates(previous.as_deref()).collect();
                w.count(updates.len())?;
                for (id, shift, fixed) in updates {
                    w.u64(id.0)?;
                    w.floats(&[shift])?;
                    w.byte(fixed.into())?;
                }
            }
        }
        [Input::Text("positionPins"), Input::List(entries)] => {
            let pins = entries.iter().map(|&entry| {
                let Input::List(&[Input::Int(id), shift]) = entry else { return None };
                Some((loom_runtime::identity::InstanceId(id as u64), number(shift)?))
            }).collect::<Option<std::collections::HashMap<_,_>>>()?;
            page.position_pins(pins).ok()?;
            w.byte(1)?;
        }
        [Input::Text("editorWheel"), way, offset, limit] => {
            let field = row_ways::rows(page, &[way])?.pop()??;
            page.set_editor_wheel(field, number(offset)?, number(limit)?)?;
            w.byte(1)?;
        }
        [Input::Text("editorWheel")] => w.floats(&[page.take_editor_wheel()?])?,
        [Input::Text("searchState"), way] => {
            let field = row_ways::rows(page, &[way])?.pop()??;
            let (text, open, responder) = page.search_state(field)?;
            w.u64(field.0)?;
            w.string(&text)?;
            w.byte(open.into())?;
            w.byte(responder.into())?;
        }
        [Input::Text("tokenRect"), way, Input::Int(id), Input::List(removed)] => {
            let field = row_ways::rows(page, &[way])?.pop()??;
            let removed = removed.iter().copied().map(integer).collect::<Option<Vec<usize>>>()?;
            if let Some(frame) = page.snapshot().ok()?.layout.token_rect(field, id, &removed) {
                w.floats(&[frame.x, frame.y, frame.width, frame.height])?;
            }
        }
        [Input::Text("tokenAt"), Input::Text(name), x, y] => {
            let s = page.snapshot().ok()?;
            let instance = unique(&s, name, None, reason)?;
            if loom_runtime::controls::field_capture::protected_ancestor(s.session, instance as usize) { return None; }
            let point = Point { x: number(x)?, y: number(y)? };
            let hit = s.layout.token_at(s.session, instance, point).ok()?;
            w.byte(hit.is_some().into())?;
            if let Some((token, _)) = hit { w.u64(token.id as u64)?; }
        }
        [Input::Text("tokenEdit"), way, Input::Text(text)] => {
            let field = row_ways::rows(page, &[way])?.pop()??;
            page.host_token_edit(field, text)?;
            w.byte(1)?;
        }
        [Input::Text("fieldWake"), since] => {
            let now = page.snapshot().ok()?.layout.field_time()?;
            w.floats(&[loom_runtime::controls::field_display::Blink::delay((now - number(since)?).max(0.))])?;
        }
        [Input::Text("spelling"), way, Input::Text(text), Input::List(marks)] => {
            let field = row_ways::rows(page, &[way])?.pop()??;
            let length = text.encode_utf16().count();
            let mut spans = Vec::new();
            let mut previous = 0;
            for &mark in marks {
                let Input::List(&[start, end]) = mark else { return None };
                let span = integer::<usize>(start)?..integer::<usize>(end)?;
                if span.start < previous || span.is_empty() || span.end > length { return None }
                previous = span.end;
                spans.push(span);
            }
            page.mark_misspelled(field, text, &spans).ok()?;
            w.byte(1)?;
        }
        [Input::Text("markText"), way, from, to, color] => {
            let text = loom_runtime::layout::page::MarkedText { from: integer(from)?, to: integer(to)?, color: integer(color)?, stamp: 0 };
            let id = row_ways::rows(page, &[way])?.pop()?;
            page.mark_text(id.map(|id| (id, text)), Vec::new());
            w.byte(1)?;
        }
        [Input::Text("markText"), way, from, to, color, Input::List(boxes)] => {
            if boxes.len() > 4096 { return None; }
            let mut rects = Vec::with_capacity(boxes.len());
            for item in boxes {
                let &Input::List(&[x, y, width, height]) = item else { return None };
                let (x, y, width, height) = (number(x)?, number(y)?, number(width)?, number(height)?);
                if ![x, y, width, height].into_iter().all(f64::is_finite) || width < 0. || height < 0. {
                    return None;
                }
                rects.push(loom_runtime::model::Frame { x, y, width, height });
            }
            let text = loom_runtime::layout::page::MarkedText { from: integer(from)?, to: integer(to)?, color: integer(color)?, stamp: 0 };
            let id = row_ways::rows(page, &[way])?.pop()?;
            let has_id = id.is_some();
            page.mark_text(id.map(|id| (id, text)), if has_id { rects } else { Vec::new() });
            w.byte(1)?;
        }
        [Input::Text("markText")] => {
            page.mark_text(None, Vec::new());
            w.byte(1)?;
        }
        [Input::Text("scrollPathPage"), ref offset @ ..] => {
            let offset = match offset {
                [] => None,
                [Input::Null] => Some(None),
                &[offset] => Some(Some(number(offset)?)),
                _ => return None,
            };
            page.follow_other_page(offset).ok()?;
            w.byte(1)?;
        }
        [Input::Text("slideRows"), Input::List(slides)] => {
            let (mut ways, mut moves) = (Vec::with_capacity(slides.len()), Vec::with_capacity(slides.len()));
            for &slide in slides {
                let Input::List(&[way, offset, fades, height, start, seconds, Input::Text(curve)]) = slide else { return None };
                ways.push(way);
                moves.push(loom_runtime::display::RowSlide {
                    offset: match offset {
                        Input::Null => None,
                        Input::List(&[x, y]) => Some([number(x)?, number(y)?]),
                        _ => return None,
                    },
                    fades: integer::<u8>(fades)? != 0,
                    height: match height {
                        Input::Null => None,
                        height => Some(number(height)?),
                    },
                    start: number(start)?,
                    curve: loom_motion::Curve::named(curve, number(seconds)?, 0.),
                });
            }
            let rows = row_ways::rows(page, &ways)?;
            page.slide_rows(rows.into_iter().zip(moves).filter_map(|(row, slide)| Some((row?, slide))));
            w.byte(1)?;
        }
        [Input::Text("glassPresses"), Input::List(presses)] => {
            let mut ways = Vec::with_capacity(presses.len());
            let mut poses = Vec::with_capacity(presses.len());
            for &press in presses {
                let Input::List(&[way, x, y, right, down]) = press else { return None };
                let pose = [number(x)?, number(y)?, number(right)?, number(down)?];
                if !pose.iter().all(|&v| (v as f32).is_finite()) { return None; }
                ways.push(way);
                poses.push(pose);
            }
            let ids = row_ways::rows(page, &ways)?;
            page.forward_glass_presses(ids.into_iter().zip(poses).filter_map(|(id, pose)| Some((id?, pose))));
            w.byte(1)?;
        }
        [Input::Text("drafts"), Input::List(drafts)] => {
            let (drafts, code) = match drafts.split_last() {
                Some((&Input::List(&[way @ Input::List(_), Input::List(digits)]), rest)) => {
                    if digits.len() > u8::MAX as usize { return None }
                    let cells = digits.iter().map(|d| match *d {
                        Input::Null => Some(None),
                        n => Some(Some(integer::<u8>(n).filter(|&n| n < 10)?)),
                    }).collect::<Option<Vec<_>>>()?;
                    (rest, row_ways::rows(page, &[way])?.pop()?.map(|id| (id, cells)))
                }
                _ => (drafts, None),
            };
            let pairs = drafts.iter().map(|&draft| match draft {
                Input::List(&[place, Input::Text(text)]) => Some((place, text)),
                _ => None,
            }).collect::<Option<Vec<_>>>()?;
            let ways = pairs.iter().map(|pair| pair.0).filter(|place| matches!(place, Input::List(_))).collect::<Vec<_>>();
            let mut found = row_ways::rows(page, &ways)?.into_iter();
            let drafts = pairs.into_iter().filter_map(|(place, text)| {
                let field = match place {
                    Input::Text(name) => DraftField::Named(name.to_owned()),
                    _ => DraftField::Nameless(found.next()??),
                };
                Some(Draft { field, text: text.to_owned() })
            }).collect();
            page.take_drafts(drafts);
            if let Some((id, cells)) = code { page.take_code_cells(id, &cells).ok()?; }
            w.byte(1)?;
        }
        [Input::Text("revealFocus" | "restoreScroll")] => {
            page.reveal_focus_next();
            w.byte(1)?;
        }
        [Input::Text("ring"), way] => {
            let id = match way {
                Input::Null => None,
                way => Some(row_ways::rows(page, &[way])?.pop()??),
            };
            w.byte(page.ring(id).ok()?.into())?;
        }
        [Input::Text("switchSide"), way, side] => {
            let id = row_ways::rows(page, &[way])?.pop()??;
            if let Input::Bool(side) = side {
                page.turn_switch(id, side).ok()?;
            }
            w.byte(page.switch_side(id)?.into())?;
        }
        [Input::Text("watchRow"), way] => {
            let id = row_ways::rows(page, &[way])?.pop()??;
            page.watch_leaving_row(id);
            w.put(&id.0.to_le_bytes())?;
        }
        [Input::Text("landMotions"), Input::List(ways)] => {
            let ids = row_ways::rows(page, ways)?;
            page.land_motions(ids.into_iter().flatten());
            w.byte(1)?;
        }
        [Input::Text("conceal"), Input::List(hidden), Input::List(lifting), ref shift @ ..] => {
            let (slide, images) = match shift {
                [] => ([0.; 2], &[][..]),
                [x, y] => ([number(*x)?, number(*y)?], &[][..]),
                [x, y, Input::List(covers)] => ([number(*x)?, number(*y)?], *covers),
                _ => return None,
            };
            if !slide.iter().all(|x| x.is_finite()) { return None; }
            let hidden = row_ways::rows(page, hidden)?;
            let lifting = row_ways::rows(page, lifting)?;
            let mut paths = Vec::with_capacity(images.len());
            for image in images {
                let Input::List([path, ..]) = image else { return None };
                paths.push(*path);
            }
            let mut covers = Vec::with_capacity(images.len());
            if !paths.is_empty() {
                for (&image, element) in images.iter().zip(row_ways::rows(page, &paths)?) {
                    let Input::List(&[_, id, x, y, w, h, alpha]) = image else { return None };
                    let Some(element) = element else { continue };
                    let crop = Frame { x: number(x)?, y: number(y)?, width: number(w)?, height: number(h)? };
                    let opacity = number(alpha)?;
                    if crop.width <= 0. || crop.height <= 0. || !(0. ..=1.).contains(&opacity) { return None; }
                    covers.push(loom_runtime::display::FlightCover { element, picture: integer(id)?, crop, opacity });
                }
            }
            w.byte(page.place_flights(hidden.into_iter().flatten(), lifting.into_iter().flatten(), slide, covers).into())?;
        }
        [Input::Text("conceal"), Input::List(ways)] => {
            let ids = row_ways::rows(page, ways)?;
            w.byte(page.conceal(ids.into_iter().flatten()).into())?;
        }
        [Input::Text("hold"), way, time] => {
            let id = match way {
                Input::Null => None,
                way => row_ways::rows(page, &[way])?.pop()?,
            };
            page.hold_for_host(id, number(time)?).ok()?;
            w.byte(1)?;
        }
        [Input::Text("structuralAnimation"), duration] => {
            page.set_structural_animation(number(duration)?.max(0.));
            w.byte(1)?;
        }
        [Input::Text("followPointer")] => {
            page.follow_pointer();
            w.byte(1)?;
        }
        [Input::Text("skipEntrances")] => {
            page.skip_next_entrances();
            w.byte(1)?;
        }
        [Input::Text("physicsPaused")] => {
            w.byte(super::audio::physics_paused(&page.snapshot().ok()?).into())?;
        }
        [Input::Text("bodyHidden"), way] => {
            let id = row_ways::rows(page, &[way])?.pop()??;
            w.byte(page.snapshot().ok()?.display.drawing()?.broken_body(id).into())?;
        }
        [Input::Text("bodyCamera"), way] => {
            let id = row_ways::rows(page, &[way])?.pop()??;
            w.floats(&page.snapshot().ok()?.display.drawing()?.body_camera(id)?)?;
        }
        [Input::Text("bodyPose"), way] => {
            let id = row_ways::rows(page, &[way])?.pop()??;
            w.floats(&page.snapshot().ok()?.display.drawing()?.body_pose(id)?)?;
        }
        [Input::Text("gamePictures")] => {
            let s = page.snapshot().ok()?;
            let scene = s.display.drawing()?;
            let (count, drawn, pending) = scene.game_picture_stats();
            if scene.physics_stats()?.0 == 0 && count == 0 && drawn == 0 { return None; }
            w.count(count)?;
            w.u64(drawn)?;
            w.byte(pending.into())?;
            w.count(scene.next_wake().is_some() as usize)?;
        }
        [Input::Text("gameRunning")] => {
            let snapshot = page.snapshot().ok()?;
            w.byte((snapshot.session.scene_moving() || snapshot.display.drawing()?.physics_stats()?.5).into())?;
        }
        [Input::Text("p2d.keys"), ref args @ ..] => {
            return super::scene_keys::command(page.snapshot().ok()?, "p2d.keys", args);
        }
        [Input::Text("gameKey"), ref args @ ..] => {
            let reply = super::scene_keys::named(page.snapshot().ok()?, args)?;
            if reply.first() == Some(&1) && matches!(args, [_, Input::Int(flags)] if flags & i64::from(loom_runtime::controls::held_keys::REPEAT) == 0) {
                page.show_rows_again();
            }
            return Some(reply);
        }
        [Input::Text("confetti"), Input::Text(name)] => {
            let at = page.named_instance(name)? as usize;
            let s = page.snapshot().ok()?;
            if loom_runtime::controls::field_capture::protected_ancestor(s.session, at) { return None; }
            let (total, colors) = s.display.drawing()?.confetti(s.session.instances().get(at)?.identity)?;
            w.count(total)?;
            w.count(colors.len())?;
            for rgb in colors { w.count(rgb as usize)?; }
        }
        [Input::Text("physicalLetters"), Input::Text(name)] => {
            let at = page.named_instance(name)? as usize;
            let s = page.snapshot().ok()?;
            if loom_runtime::controls::field_capture::protected_ancestor(s.session, at) { return None; }
            let shown = s.layout.physical_letters(s.layout.element(at)?)?;
            w.count(shown.letters.len())?;
            for letter in &shown.letters {
                let f = letter.frame;
                w.floats(&[f.x, f.y, f.width, f.height])?;
            }
        }
        [Input::Text("letterStats")] => {
            let s = page.snapshot().ok()?;
            if loom_runtime::controls::field_capture::protected_page(s.session) { return None; }
            let (sets, bodies) = s.display.drawing()?.letter_stats()?;
            w.count(sets)?;
            w.count(bodies)?;
        }
        [Input::Text("physicsStats")] => {
            let (worlds, bodies, steps, updates, held, active) = page.snapshot().ok()?.display.drawing()?.physics_stats()?;
            w.count(worlds)?;
            w.count(bodies)?;
            w.u64(steps as u64)?;
            w.u64(updates)?;
            w.byte(held.into())?;
            w.byte(active.into())?;
        }
        [Input::Text("physicsPointer"), phase, x, y, way] => {
            let scene = row_ways::rows(page, &[way])?.pop()??;
            let (event, id, fields) = page.scene_pointer(scene.0, integer(phase)?, [number(x)?, number(y)?])?;
            super::write_physics_event(&mut w, event, &id, fields)?;
        }
        [Input::Text("physicsPointer"), phase, x, y] => {
            let (event, id, fields) = page.physics_pointer(integer(phase)?, [number(x)?, number(y)?])?;
            super::write_physics_event(&mut w, event, &id, fields)?;
        }
        [Input::Text("movingOffset"), Input::Text(name)] => {
            let at = page.named_instance(name)?;
            let snapshot = page.snapshot().ok()?;
            if loom_runtime::controls::field_capture::protected_ancestor(snapshot.session, at as usize) { return None; }
            let layout = snapshot.layout;
            w.floats(&layout.moving_offset_delta(layout.element(at as usize)?))?;
        }
        [Input::Text("shownIndicator"), way] => {
            let id = row_ways::rows(page, &[way])?.pop()??;
            w.floats(&[page.indicator_strength(id)?])?;
        }
        [Input::Text("pointerPose"), way] => {
            let id = row_ways::rows(page, &[way])?.pop()??;
            w.floats(&page.pointer_pose(id)?)?;
        }
        [Input::Text("pointerFlags")] => {
            let (frozen, suspended) = page.pointer_flags();
            w.byte(u8::from(frozen) | (u8::from(suspended) << 1))?;
        }
        [Input::Text("pointerTransform"), ref args @ ..] => {
            use loom_runtime::page::PointerTransform;
            let action = match args {
                [] => PointerTransform::Frame,
                [Input::Text("roll"), Input::Text(name), roll] => PointerTransform::Roll(name, number(*roll)?),
                [Input::Text("freeze"), Input::Bool(value)] => PointerTransform::Freeze(*value),
                [Input::Text("suspend"), Input::Bool(value)] => PointerTransform::Suspend(*value),
                [Input::Text("reset")] => PointerTransform::Reset,
                _ => return None,
            };
            let (changed, moving) = page.pointer_transform(action);
            w.byte(u8::from(changed) | (u8::from(moving) << 1))?;
        }
        [Input::Text("shownOpacity"), way, time] => {
            let id = row_ways::rows(page, &[way])?.pop()??;
            w.put(&page.shown_opacity(id, number(time)?)?.to_le_bytes())?;
        }
        [Input::Text("shownShaderFrames"), way] => {
            let id = row_ways::rows(page, &[way])?.pop()??;
            w.u64(page.shown_shader_frames(id))?;
        }
        [Input::Text("gradientSpaces"), Input::Int(version), Input::List(spaces)] => {
            let asker = live.metrics.hosted.as_ref()?.asker;
            let spaces = spaces.iter().map(|&space| {
                let Input::List(&[Input::Text(name), offset, Input::Int(generation)]) = space else { return None };
                Some((name, number(offset).filter(|y| y.is_finite())?, generation))
            }).collect::<Option<Vec<_>>>()?;
            page.set_gradient_spaces(version, spaces, move |name, points| asker.gradient_colors(name, points));
            w.byte(1)?;
        }
        [Input::Text("fadeRow"), Input::Int(id), x, y, start, seconds] => {
            let id = loom_runtime::identity::InstanceId(id as u64);
            page.fade_leaving_row(id, [number(x)?, number(y)?], number(start)?, number(seconds)?);
            w.byte(1)?;
        }
        [Input::Text("dropRows"), Input::List(ids)] => {
            let ids = ids.iter().map(|&id| match id {
                Input::Int(id) => Some(loom_runtime::identity::InstanceId(id as u64)),
                _ => None,
            }).collect::<Option<Vec<_>>>()?;
            page.drop_leaving_rows(ids);
            w.byte(1)?;
        }
        [Input::Text("uncover"), Input::List(texts)] => {
            let (mut ways, mut times) = (Vec::with_capacity(texts.len()), Vec::with_capacity(texts.len()));
            for &text in texts {
                let Input::List(&[way, since]) = text else { return None };
                ways.push(way);
                times.push(match since {
                    Input::Null => None,
                    since => Some(number(since)?),
                });
            }
            for (id, since) in row_ways::rows(page, &ways)?.into_iter().zip(times) {
                w.byte(match id {
                    Some(id) => page.uncover_text(id, since).ok()?.into(),
                    None => 0,
                })?;
            }
        }
        [Input::Text("raiseInScrolls"), Input::List(scrolls)] => {
            let mut parts = Vec::new();
            for (scroll, &ways) in scrolls.iter().enumerate() {
                let Input::List(ways) = ways else { return None };
                parts.extend(row_ways::rows(page, ways)?.into_iter().flatten().map(|id| (id, scroll)));
            }
            page.raise_in_scrolls(parts);
            w.byte(1)?;
        }
        [Input::Text("found"), Input::List(marks)] => {
            let marks = marks.iter().map(|&mark| found_mark(mark)).collect::<Option<Vec<_>>>()?;
            let ways = marks.iter().map(|mark| mark.0).collect::<Vec<_>>();
            let rows = row_ways::rows(page, &ways)?;
            let marks = rows.into_iter().zip(marks).filter_map(|(row, (_, color, frames))| {
                Some(FoundMark { instance: instance(page, row?.0 as i64)?, frames, color })
            }).collect::<Vec<_>>();
            page.mark_found(&marks);
            w.byte(1)?;
        }
        [Input::Text("captureMoves"), slot, field, Input::List(keys), Input::Bool(enters)] => {
            live.moves.capture(page, slot, field, keys, enters, &mut w)?;
        }
        [Input::Text("presentMoves"), Input::Bool(throughout), Input::Bool(offscreen)] => {
            live.moves.present(page, throughout, offscreen, &mut w)?;
        }
        [Input::Text("fieldAt"), Input::Int(kind), x, y] => {
            let point = Point { x: number(x)?, y: number(y)? };
            w.put(&page.field_at(u8::try_from(kind).ok()?, point).ok()??.to_le_bytes())?;
        }
        [Input::Text(kind @ ("hitIDs" | "hitRows" | "hitTargets")), x, y, ref rest @ ..] => {
            let transforms = hit_poses(page, rest)?;
            let hits = page.transformed_hits_at(Point { x: number(x)?, y: number(y)? }, &transforms).ok()?;
            let snapshot = page.snapshot().ok()?;
            for hit in hits {
                let at = hit.instance as usize;
                if kind != "hitIDs" {
                    let item = snapshot.session.instances().get(at)?;
                    w.put(&item.identity.0.to_le_bytes())?;
                    if kind == "hitTargets" { w.u32(item.node.0)?; }
                    w.floats(&[hit.point.x, hit.point.y])?;
                } else {
                    let name = snapshot.layout.id(snapshot.session, snapshot.layout.element(at)?);
                    if !name.is_empty() { w.string(&name)?; }
                }
            }
        }
        [Input::Text(kind @ ("hitDrag" | "hitStrip" | "hitPager" | "hitPress" | "hitPressOrTap")), x, y] => {
            let hit = page.hit_target(Point { x: number(x)?, y: number(y)? }, |_, target| match kind {
                "hitDrag" => target.on_drag.is_some(),
                "hitPager" => target.scroll_policy.pager,
                "hitStrip" => !target.scroll_policy.pager && target.scroll.is_some_and(|s| s.horizontal && s.furthest > 1.),
                _ => !target.control.disabled && (target.on_press.is_some() || kind == "hitPressOrTap" && target.control.tap),
            }).ok()?;
            if kind == "hitPager" {
                w.u32(hit?.instance)?;
            } else if matches!(kind, "hitDrag" | "hitStrip") {
                w.byte(hit.is_some().into())?;
            } else {
                let at = hit?.instance;
                let session = page.snapshot().ok()?.session;
                w.u32(crate::mac_display::name(session.instances(), at as usize))?;
                host::append_element(session, at, &mut w.0)?;
            }
        }
        [Input::Text("finger"), x, y, Input::Bool(in_scroll)] => {
            use loom_runtime::controls::gesture::Reach;
            let point = Point { x: number(x)?, y: number(y)? };
            w.byte(match page.finger_reach(point, in_scroll).ok()? {
                Reach::Scroll => 0,
                Reach::PressImmediate => 1,
                Reach::Immediate => 2,
                Reach::AfterHold => 3,
            })?;
        }
        [Input::Text("control"), x, y] => {
            let point = Point { x: number(x)?, y: number(y)? };
            w.byte(page.control_hit(point).ok()?.is_some().into())?;
        }
        [Input::Text("takesClick"), x, y] => {
            w.byte(page.takes_click(Point { x: number(x)?, y: number(y)? }, false).ok()?.into())?;
        }
        [Input::Text(kind @ ("tap" | "menu" | "menuText")), x, y] => {
            let point = Point { x: number(x)?, y: number(y)? };
            let hit = match kind {
                "tap" => page.control_hit(point),
                _ => page.context_hit(point, kind == "menuText"),
            }.ok()??;
            write_hit(page, hit, &mut w, false)?;
        }
        [Input::Text(what @ ("inlineAction" | "concealed")), x, y] => {
            let point = Point { x: number(x)?, y: number(y)? };
            let (_, hit) = live.pointer_target(point, false, false)?;
            let hit = hit?;
            if what == "concealed" {
                (hit.press == Some(super::TextPress::Hidden)).then_some(())?;
                w.byte(1)?;
            } else {
                let action = hit.action()?;
                let rect = action.frame;
                w.count(action.index)?;
                w.floats(&[rect.x, rect.y, rect.width, rect.height])?;
                let frame = live.page.control_frame(hit.instance).ok()?;
                write_lent_target(&live.page, hit.instance, frame, false, &mut w)?;
            }
        }
        [Input::Text(name @ ("contextMenu" | "pageMenu")), x, y, Input::Bool(text_menu), ref args @ ..] => {
            let point = Point { x: number(x)?, y: number(y)? };
            let slide = match args {
                [] => None,
                &[scroll, distance] if name == "pageMenu" => slide(scroll, distance)?,
                _ => return None,
            };
            if name == "pageMenu" && Some(page.snapshot().ok()?.revision) != live.presented { *reason = Reason::Pending; return None }
            let (text, menu) = page.menu_hits(point, slide).ok()?;
            if name == "pageMenu" {
                let action = if slide.is_none() {
                    live.pointer_target(point, false, false)?.1.as_ref().is_some_and(|h| h.action().is_some())
                } else if let Some(hit) = text {
                    let s = page.snapshot().ok()?;
                    s.layout.text_spot(s.session, hit.instance, hit.point).ok()?.and_then(|spot| live.metrics.text_hit(&spot, s.session)).is_some_and(|h| h.action().is_some())
                } else { false };
                if action { return Some(vec![3]) }
            }
            if text_menu && text.is_some() { return Some(vec![1]) }
            let Some(hit) = menu else { return Some(vec![0]) };
            let page = &mut live.page;
            let Some(frame) = page.visible_frame(hit.instance, slide, 0.).ok()? else { return Some(vec![0]) };
            if point.x < frame.x || point.x >= frame.x + frame.width || point.y < frame.y || point.y >= frame.y + frame.height { return Some(vec![0]) }
            w.byte(2)?;
            write_hit_frame(page, hit, &mut w, true, frame)?;
        }
        [Input::Text("requestSegment"), Input::Int(id), index] => {
            page.request_segment(instance(page, id)?, integer(index)?)?;
        }
        [Input::Text("glassSegments"), Input::Text(id)] => {
            let at = page.named_instance(id)?;
            let snapshot = page.snapshot().ok()?;
            let scene = snapshot.display.drawing()?;
            let element = snapshot.layout.element(at as usize)?;
            let (titles, _) = snapshot.layout.segment_titles(element)?;
            let glass = scene.glass.iter().filter(|(_, style)| style.lens && scene.allows_lenses());
            w.u32(glass.clone().count().try_into().ok()?)?;
            w.byte(u8::from(loom_render::scene_lens::has_segment_size(titles) && glass.into_iter().any(|(range, _)| {
                scene.commands.get((range.start + range.count) as usize).is_some_and(|command| {
                    command.element == element && matches!(command.step, loom_runtime::display::Step::Control { kind: Kind::Segments, .. })
                })
            })))?;
        }
        [Input::Text("segmentInteraction"), Input::Text(id)] => {
            let at = page.named_instance(id)? as usize;
            let snapshot = page.snapshot().ok()?;
            let name = snapshot.session.instances().get(at)?.identity;
            let strip = snapshot.display.drawing()?.strip_state(name)?;
            w.byte(strip.tracking().into())?;
            w.byte(strip.lifted.into())?;
            w.floats(&[strip.scroll_offset, strip.layout.maximum])?;
        }
        [Input::Text("segmentSelection"), Input::Text(id)] => {
            let at = page.named_instance(id)? as usize;
            let snapshot = page.snapshot().ok()?;
            let name = snapshot.session.instances().get(at)?.identity;
            let (index, pill, moving) = snapshot.display.drawing()?.strip_selection(name)?;
            w.count(index.map_or(0, |i| i + 1))?;
            w.byte(moving.into())?;
            if let Some(frame) = pill {
                w.floats(&[frame.x, frame.y, frame.width, frame.height])?;
            }
        }
        [Input::Text("scrollsTitles"), way] => {
            let id = row_ways::rows(page, &[way])?.pop()??;
            let limit = page.snapshot().ok()?.display.drawing()?.strip_limit(id)?;
            w.byte((limit > 0.).into())?;
        }
        [Input::Text("segmentSlots"), way @ Input::List(_)] => {
            let id = row_ways::rows(page, &[way])?.pop()??;
            write_slots(&mut w, &page.strip_slots(id)?)?;
        }
        [Input::Text("segmentSlots"), Input::Text(id)] => {
            write_segments(page, page.named_instance(id)?, &mut w)?;
        }
        [Input::Text("segmentSlots"), Input::Int(identity)] => {
            let at = page.snapshot().ok()?.layout.mounted_instance(loom_runtime::identity::InstanceId(identity as u64))?;
            write_segments(page, at, &mut w)?;
        }
        [Input::Text("segmentSlots"), Input::Int(node), Input::Int(name)] => {
            let at = resolve(page, node, name)?;
            write_segments(page, at, &mut w)?;
        }
        [Input::Text("offscreen"), width] => {
            let width = number(width)?;
            let snapshot = page.snapshot().ok()?;
            let was = std::mem::take(&mut live.metrics.missing);
            let result = super::offscreen::inspect(snapshot.session, &mut live.metrics, &live.surface, width, &mut w);
            let missing = std::mem::replace(&mut live.metrics.missing, was);
            if missing { return None; }
            result?;
        }
        [Input::Text("invalidateLayout")] => page.invalidate_host_layout(),
        [Input::Text("hostElement"), way, width, height, Input::Bool(stale), ref origin @ ..] => {
            page.prepare_host_rows().ok()?;
            let identity = row_ways::rows(page, &[way])?.pop()??;
            let limit = |n: f64| if n < 0. { f64::INFINITY } else { n };
            let proposal = super::Size { width: limit(number(width)?), height: limit(number(height)?) };
            let origin = match origin {
                [] => None,
                &[x, y] => Some(Point { x: number(x).filter(|x| x.is_finite())?, y: number(y).filter(|y| y.is_finite())? }),
                _ => return None,
            };
            let before = page.snapshot().ok()?.layout.layout.measure_count;
            let (size, frame, measured, range) = page.host_element(&mut live.metrics, Some(identity), proposal, origin, stale).ok()?;
            let layout = page.snapshot().ok()?.layout;
            w.floats(&[size.width, size.height, frame.x, frame.y, frame.width, frame.height, measured.width, measured.height])?;
            w.count(layout.layout.measure_count.checked_sub(before)?)?;
            w.byte(range)?;
        }
        [Input::Text(mode @ ("measure" | "measureHost")), width, ref rest @ ..] => {
            let limit = |n: f64| if n == -1. { Some(f64::INFINITY) } else { (n >= 0.).then_some(n) };
            let proposal = super::Size {
                width: limit(number(width)?)?,
                height: match rest.first() {
                    Some(value) => limit(number(*value)?)?,
                    None => f64::INFINITY,
                },
            };
            let mut surface = live.surface;
            match rest {
                [] | [_] => {}
                [_, resources, backing, factor, Input::Bool(rtl)] => {
                    surface.resources = integer(*resources)?;
                    surface.grid = super::Grid { backing: number(*backing)?, factor: number(*factor)? };
                    surface.right_to_left = *rtl;
                }
                _ => return None,
            }
            let before = page.snapshot().ok()?.layout.layout.measure_count;
            let mut settled = Vec::new();
            let size = live.metrics.proposal(page, &surface, proposal, (mode == "measureHost").then_some(&mut settled), reason)?;
            w.floats(&[size.width, size.height])?;
            if mode == "measureHost" {
                let snapshot = page.snapshot().ok()?;
                let layout = snapshot.layout;
                w.count(layout.layout.measure_count.checked_sub(before)?)?;
                w.byte(layout.layout.tree.n(layout.root()).range as u8)?;
                for (element, old) in settled {
                    let frame = layout.layout.tree.n(element).frame;
                    if frame == old { continue; }
                    let index = layout.instance(element)? as usize;
                    w.count(index)?;
                    w.u32(snapshot.session.instances().get(index)?.node.0)?;
                    w.floats(&[frame.x, frame.y, frame.width, frame.height])?;
                }
            }
        }
        [Input::Text("cursor"), x, y, Input::Bool(buttons), Input::Bool(hidden), action,
            Input::Bool(link), Input::Bool(field), Input::Bool(selectable)] => {
            let action = match action {
                Input::Text(s) => Some(s),
                Input::Null => None,
                _ => return None,
            };
            let shape = loom_runtime::controls::hover::over_text(hidden, || action, || link, field, || selectable);
            let point = Point { x: number(x)?, y: number(y)? };
            w.string(match shape {
                Some(name) => name,
                None => page.cursor_at(point, buttons).ok()??,
            })?;
        }
        [Input::Text("pointer"), x, y, Input::Bool(buttons)] => {
            let point = Point { x: number(x)?, y: number(y)? };
            let (_, hit) = live.pointer_target(point, false, false)?;
            let text = hit.as_ref().and_then(super::text_hit::TextHit::cursor);
            let action = hit.as_ref().and_then(super::text_hit::TextHit::action);
            let previous = live.page.hovered_text_action();
            let changed = action.map_or(previous.is_some(), |a| !a.is_same(previous));
            let cursor = match text {
                Some(name) => Some(loom_runtime::controls::hover::cursor_kind(name)),
                None => live.page.cursor_kind_at(point, buttons).ok()?,
            };
            let (look, tooltip) = live.page.pointer_look(point).ok()?;
            w.byte(u8::from(!look.held && (look.changed || changed)) | (u8::from(text.is_some()) << 1))?;
            w.u32(cursor.unwrap_or(u32::MAX))?;
            for id in [look.color, look.content, look.tooltip.map(|t| t.0)] {
                w.u64(id.map_or(u64::MAX, |id| id.0))?;
            }
            w.string(tooltip)?;
        }
        [Input::Text(kind @ ("textTarget" | "selectableTarget" | "markupTarget")), ref args @ ..] => {
            let (at, point) = match args {
                [x, y, rest @ ..] => {
                    let poses = hit_poses(page, rest)?;
                    let point = Point { x: number(*x)?, y: number(*y)? };
                    let hit = page.transformed_text_hit(point, &poses, |session, at, target| match kind {
                        "selectableTarget" => target.selectable,
                        "markupTarget" => session.instances()[at as usize].properties.slice(session.properties()).is_some_and(|props| {
                            use loom_runtime::model::Value;
                            const MARKDOWN: u16 = 67;
                            const SPANS: u16 = 125;
                            let last = |key| props.iter().rev().find(|p| p.key == key && p.action.is_none()).map_or(Value::Null, |p| p.value);
                            !matches!(last(SPANS), Value::Null) || match last(MARKDOWN) {
                                Value::Null | Value::Bool(false) => false,
                                Value::String(id) => session.values().string(id).is_ok_and(|mode| !mode.is_empty()),
                                _ => true,
                            }
                        }),
                        _ => true,
                    }).ok()??;
                    (hit.instance, Some(hit.point))
                }
                [Input::Int(identity)] => (instance(page, *identity)?, None),
                _ => return None,
            };
            let origin = page.control_frame(at).ok()?;
            let snapshot = page.snapshot().ok()?;
            let mut frame = snapshot.layout.text_spot(snapshot.session, at, point.unwrap_or_default()).ok()??.inner;
            if let Some(local) = point { w.floats(&[local.x - frame.x, local.y - frame.y])?; }
            frame.x += origin.x;
            frame.y += origin.y;
            write_lent_target(page, at, frame, false, &mut w)?;
        }
        [Input::Text("text"), x, y] => {
            let point = Point { x: number(x)?, y: number(y)? };
            let hit = page.text_hit(point).ok()??;
            let snapshot = page.snapshot().ok()?;
            let item = snapshot.session.instances().get(hit.instance as usize)?;
            w.u32(item.node.0)?;
            w.floats(&[hit.point.x, hit.point.y])?;
        }
        [Input::Text("textLeaf"), Input::Int(node), Input::Text(id), Input::Int(row)] => {
            let at = if id.is_empty() {
                resolve(page, node, row.wrapping_add(1).wrapping_shl(12))?
            } else {
                page.named_instance(id)?
            };
            let snapshot = page.snapshot().ok()?;
            let item = snapshot.session.instances().get(at as usize)?;
            if i64::from(item.node.0) != node || Kind::from_code(item.kind) != Some(Kind::Text) {
                return None;
            }
            let element = snapshot.layout.element(at as usize)?;
            let mut bytes = Vec::new();
            host::element_into(&snapshot, at, &mut bytes)?;
            w.floats(&[snapshot.layout.text_frame_in_page(element).width])?;
            w.put(&bytes)?;
        }
        [Input::Text("keyboardFocus")] => {
            if let Some(id) = page.focused_identity() {
                let snapshot = page.snapshot().ok()?;
                let at = snapshot.layout.mounted_instance(id)?;
                let item = snapshot.session.instances().get(at as usize)?;
                if !hosted_editor(item.kind) {
                    w.u64(id.0)?;
                    w.u32(item.node.0)?;
                }
            }
        }
        [Input::Text("inputTarget"), Input::Int(index), Input::Int(identity)] => {
            let at = u32::try_from(index).ok()?;
            let session = page.snapshot().ok()?.session;
            if session.instances().get(at as usize)?.identity.0 != identity as u64 {
                return None;
            }
            write_target(session, at, &mut w)?;
        }
        [Input::Text("popoverAnchor"), Input::Text(name), scroll, distance, ref args @ ..] => {
            if name.is_empty() { *reason = Reason::Invalid; return None }
            let snapshot = page.snapshot().ok()?;
            let pressed = match args {
                [Input::Bool(true) | Input::Text("opening")] => page.activated(),
                _ => None,
            };
            let mut activation = None;
            if let Some(pressed) = pressed {
                *reason = Reason::Stale;
                let at = snapshot.layout.mounted_instance(pressed)?;
                let items = snapshot.session.instances();
                activation = std::iter::successors(Some(at), |&at| items.get(at as usize)?.parent)
                    .find(|&at| snapshot.layout.instance_has_id(snapshot.session, at, name).unwrap_or(false));
            }
            if live.presented.is_none() || Some(snapshot.revision) != live.presented && activation.is_none() {
                *reason = Reason::Pending;
                return None;
            }
            let mut named = || {
                let at = unique(&snapshot, name, None, reason)?;
                Some((at, snapshot.layout.laid_instance(snapshot.session, at)?))
            };
            let (at, placed) = match args {
                [] | [Input::Null] => named()?,
                [Input::Text("opening")] => match activation {
                    Some(at) => (at, at),
                    None => named()?,
                },
                [Input::Bool(true)] => { *reason = Reason::Stale; let at = activation?; (at, at) }
                [Input::List([generation, Input::Int(identity)])] => {
                    *reason = Reason::Stale;
                    if integer::<u64>(*generation)? != id { return None }
                    let at = snapshot.layout.mounted_instance(loom_runtime::identity::InstanceId(*identity as u64))?;
                    if !snapshot.layout.instance_has_id(snapshot.session, at, name).ok()? { return None }
                    (at, at)
                }
                _ => return None,
            };
            if !args.is_empty() {
                w.u64(id)?;
                w.u64(snapshot.session.instances().get(at as usize)?.identity.0)?;
            }
            *reason = Reason::Absent;
            let f = page.visible_frame(placed, slide(scroll, distance)?, 0.).ok()??;
            w.floats(&[f.x, f.y, f.width, f.height])?;
        }
        [Input::Text("highlighted")] => {
            let snapshot = page.snapshot().ok()?;
            let layout = snapshot.layout;
            if let Some(at) = layout.highlighted() {
                let element = layout.element(at as usize)?;
                w.string(&layout.id(snapshot.session, element))?;
            }
        }
        [Input::Text("hoverMoves"), x, y, scroll, distance] => {
            let point = Point { x: number(x)?, y: number(y)? };
            w.byte(page.hover_moves(point, super::interaction::slide(scroll, distance)?).ok()?.into())?;
        }
        [Input::Text("tooltips"), x, y, width, height, scroll, distance] => {
            let clip = loom_runtime::model::Frame { x: number(x)?, y: number(y)?, width: number(width)?, height: number(height)? };
            let slide = match scroll {
                Input::Null => None,
                Input::Int(index) => Some((u32::try_from(index).ok()?, number(distance)?)),
                _ => return None,
            };
            let regions = page.slid_tooltip_regions(clip, slide).ok()?;
            w.count(regions.len())?;
            for region in regions {
                let f = region.rect;
                w.floats(&[f.x, f.y, f.width, f.height])?;
                w.string(&region.text)?;
            }
        }
        [Input::Text("holdsRow"), Input::Text(name)] => {
            let at = page.named_instance(name)?;
            let layout = page.snapshot().ok()?.layout;
            w.byte(layout.holds_row(layout.element(at as usize)?).into())?;
        }
        [Input::Text("heldRow"), Input::Int(instance), slide] => {
            let snapshot = page.snapshot().ok()?;
            let at = if instance == -1 { page.scroll_instance(None)? as usize } else { usize::try_from(instance).ok()? };
            if loom_runtime::controls::field_capture::protected_ancestor(snapshot.session, at) { return None; }
            let scroll = snapshot.layout.element(at)?;
            let (id, index, y) = snapshot.layout.held_row_in_view(scroll, number(slide)?)?;
            let index = u32::try_from(index).ok()?;
            w.floats(&[y])?;
            let end = index.checked_add(1)?;
            page.with_session(|session| session.with_row_keys(id, index..end, |values, keys| {
                w.value(values, *keys.first()?, 0)
            })).ok()??;
        }
        [Input::Text("inspect"), Input::Int(skip), Input::Int(limit), Input::Bool(details), ref rest @ ..] => {
            let root = match rest {
                [] => None,
                [Input::Text(name)] => Some(page.named_instance(name)?),
                _ => return None,
            };
            inspect(page, root, usize::try_from(skip).ok()?, usize::try_from(limit).ok()?.min(256), details, &mut w)?;
        }
        [Input::Text("mountedRowCount")] => {
            let snapshot = page.snapshot().ok()?;
            let layout = snapshot.layout;
            let tree = &layout.layout.tree;
            let count = snapshot.session.instances().iter().enumerate().filter(|(index, item)| {
                item.row_key.is_some() && layout.element(*index).is_some_and(|e| tree.is_live(e) && !layout.is_hidden(e))
            }).count();
            w.count(count)?;
        }
        [Input::Text("renderedRows"), ref args @ ..] => {
            let (scope, slide, filter) = match args {
                [] => (None, None, &[][..]),
                [scope, scroll, distance, rest @ ..] => {
                    let snapshot = page.snapshot().ok()?;
                    let root = row_scope(&snapshot, id, *scope, reason)?;
                    if Some(snapshot.revision) != live.presented { *reason = Reason::Pending; return None }
                    (root, slide(*scroll, *distance)?, rest)
                }
                _ => return None,
            };
            let (hit, clip) = match filter {
                [] => (None, None),
                [x, y] => {
                    let point = Point { x: number(*x)?, y: number(*y)? };
                    let Some(hit) = page.hit_row(point, slide, scope).ok()? else { return Some(Vec::new()) };
                    (Some((hit, point)), None)
                }
                [x, y, width, height, top] => (None, Some((Frame { x: number(*x)?, y: number(*y)?, width: number(*width)?, height: number(*height)? }, number(*top)?))),
                _ => return None,
            };
            let snapshot = page.snapshot().ok()?;
            let root = match scope { Some(at) => Some(snapshot.layout.element(at as usize)?), None => None };
            let session = snapshot.session;
            let items = session.instances();
            let tree = &snapshot.layout.layout.tree;
            let mut rows = Vec::new();
            let mut pending = Vec::new();
            let range = hit.map_or(0..items.len(), |(row, _)| row as usize..row as usize + 1);
            for at in range {
                let item = items.get(at)?;
                let (Some(key), Some(index), Some(parent)) = (item.row_key, item.row_index, item.parent) else { continue };
                let list = snapshot.layout.element(parent as usize)?;
                if root.is_some_and(|root| root != list && !snapshot.layout.is_inside(list, root)) { continue }
                if !tree.is_lazy(list) || !tree.is_live(list) { continue; }
                pending.clear();
                pending.push(snapshot.layout.element(at)?);
                while let Some(content) = pending.pop() {
                    if !tree.is_live(content) { continue; }
                    if tree.n(content).kind.transparent() {
                        pending.extend(tree.children(content).iter().rev().copied());
                    } else {
                        rows.push((snapshot.layout.instance(content)?, items.get(parent as usize)?.node.0, index, key));
                        break;
                    }
                }
            }
            for (at, node, index, key) in rows {
                if let Some((area, top)) = clip {
                    let Some(visible) = page.visible_frame(at, slide, top).ok()? else { continue };
                    if loom_runtime::controls::popover::clipped_anchor(visible, area).is_none() { continue }
                }
                if let Some((_, p)) = hit {
                    let Some(r) = page.visible_frame(at, slide, 0.).ok()? else { continue };
                    if p.x < r.x || p.y < r.y || p.x >= r.x + r.width || p.y >= r.y + r.height { continue }
                }
                let Some(f) = page.scroll_frame(at, slide).ok()? else { continue };
                w.u32(node)?;
                w.u32(index)?;
                w.value(page.snapshot().ok()?.session.values(), key, 0)?;
                w.floats(&[f.x, f.y, f.width, f.height])?;
            }
        }
        [Input::Text("slidePosition"), Input::Int(instance)] => {
            let (position, from, to, curve) = page.slide_motion(u32::try_from(instance).ok()?)?;
            w.floats(&[position])?;
            if let loom_motion::CurveKind::Spring { mass, stiffness, damping, .. } = curve.kind {
                w.floats(&[from, to, curve.duration, mass, stiffness, damping])?;
            }
        }
        [Input::Text("pinRows"), Input::Int(instance), ref from @ ..] => {
            let snapshot = page.snapshot().ok()?;
            let scroll = snapshot.layout.element(usize::try_from(instance).ok()?)?;
            let (list, origin, rows) = snapshot.layout.pin_rows(scroll)?;
            match *from {
                [] => {}
                [Input::Text("mounted")] => {
                    let (_, window) = snapshot.session.lazy_rows(list)?;
                    let retained = snapshot.session.retained_rows(list)?;
                    w.count(window.len() + retained.len())?;
                    for index in window.chain(retained.iter().copied()) { w.u32(index)?; }
                }
                [at] => {
                    let now = number(at)?;
                    if let Some(flight) = snapshot.layout.scroll_flight(scroll) {
                        let steps = ((flight.end() - now) * 60.).ceil().clamp(0., 4096.) as usize;
                        w.count(steps + 1)?;
                        for n in 0..steps { w.floats(&[flight.place(now + n as f64 / 60.)])?; }
                        w.floats(&[flight.to])?;
                    } else { w.count(0)?; }
                }
                _ => return None,
            }
            w.floats(&[origin])?;
            w.count(rows.offsets.len())?;
            let end = rows.offsets.len().try_into().ok()?;
            let estimate = rows.resolved_estimate();
            for (&offset, &height) in rows.offsets.iter().zip(&rows.heights) {
                w.floats(&[offset, loom_runtime::layout::rows::known(height, estimate)])?;
            }
            page.with_session(|session| session.with_row_keys(list, 0..end, |values, keys| {
                keys.iter().try_for_each(|&key| w.value(values, key, 0))
            })).ok()??;
        }
        [Input::Text("paintRows"), node] => {
            let snapshot = page.snapshot().ok()?;
            let list = snapshot.layout.element(list_at(snapshot.session, integer(node)?)?)?;
            let range = snapshot.layout.paint_rows(list, snapshot.viewport)?;
            w.u32(range.start)?;
            w.u32(range.end)?;
        }
        [Input::Text("rows"), Input::Int(instance), slide] => {
            let snapshot = page.snapshot().ok()?;
            let scroll = snapshot.layout.element(usize::try_from(instance).ok()?)?;
            let (node, range) = snapshot.layout.visible_rows(scroll, number(slide)?)?;
            w.u32(node)?;
            w.count(range.start)?;
            w.count(range.end)?;
        }
        [Input::Text("contains"), Input::Text(name), Input::Bool(pending)] => {
            w.byte(page.snapshot().ok()?.session.may_have_element(name, pending).ok()?.into())?;
        }
        [Input::Text("built"), Input::Text(name)] => {
            w.byte(page.snapshot().ok()?.session.has_built_element(name).ok()?.into())?;
        }
        [Input::Text("findReveal"), node, name, scale, Input::List(rects), ref rest @ ..] => {
            let local = match rest {
                [] => false,
                [Input::Bool(flag)] => *flag,
                _ => return None,
            };
            let snapshot = page.snapshot().ok()?;
            let items = snapshot.session.instances();
            let at = match (node, name) {
                (Input::Int(node), Input::Int(name)) => items.iter().enumerate().position(|(i, item)| {
                    i64::from(item.node.0) == node && i64::from(crate::mac_display::name(items, i)) == name
                })?,
                (path @ Input::List(_), Input::Null) => {
                    let id = row_ways::rows(page, &[path])?.pop()??;
                    snapshot.layout.mounted_instance(id)? as usize
                }
                _ => return None,
            };
            let origin = if local {
                snapshot.layout.text_frame_in_page(snapshot.layout.element(at)?)
            } else {
                loom_runtime::model::Frame::default()
            };
            let frame = |value| {
                let [x, y, width, height] = *super::list(value)? else { return None; };
                let rect = loom_runtime::model::Frame { x: number(x)? + origin.x, y: number(y)? + origin.y, width: number(width)?, height: number(height)? };
                (rect.width >= 0. && rect.height > 0. && (rect.x + rect.width).is_finite() && (rect.y + rect.height).is_finite()).then_some(rect)
            };
            let (head, rest) = rects.split_first()?;
            let first = frame(*head)?;
            let mut span = first;
            for &row in rest {
                let r = frame(row)?;
                let right = (span.x + span.width).max(r.x + r.width);
                let bottom = (span.y + span.height).max(r.y + r.height);
                span.x = span.x.min(r.x);
                span.y = span.y.min(r.y);
                span.width = right - span.x;
                span.height = bottom - span.y;
            }
            for (at, across, target) in snapshot.layout.reveal_text(at, first, span, number(scale)?)? {
                w.u32(at)?;
                w.byte(u8::from(across))?;
                w.floats(&[target])?;
            }
        }
        [Input::Text("boundLists"), slot, field] => {
            let session = page.snapshot().ok()?.session;
            let field = match field { Input::Null => None, Input::Text(name) => Some(name), _ => return None };
            for at in session.bound_lists(loom_runtime::model::SlotId(integer(slot)?), field).ok()? {
                w.u64(session.instances().get(at as usize)?.identity.0)?;
            }
        }
        [Input::Text(mode @ ("listFacts" | "stickyRows")), Input::Int(id)] => {
            let id = loom_runtime::identity::InstanceId(id as u64);
            let facts = page.host_row_facts(id).ok()?;
            if mode == "stickyRows" {
                w.byte(facts.fixed.into())?;
                w.count(facts.sticky.len())?;
                for &row in &facts.sticky { w.count(row)?; }
            } else {
                w.count(facts.heights.len())?;
                w.floats(&facts.heights)?;
                w.count(facts.sections.len())?;
                for &row in &facts.sections { w.count(row)?; }
            }
        }
        [Input::Text("listKeys"), Input::Int(id)] => {
            let id = loom_runtime::identity::InstanceId(id as u64);
            let count = page.snapshot().ok()?.session.lazy_rows(id)?.0;
            w.u32(count)?;
            page.with_session(|s| s.with_row_keys(id, 0..count, |values, keys| {
                keys.iter().try_for_each(|&key| w.value(values, key, 0))
            })).ok()??;
        }
        [Input::Text("listIndex"), Input::Int(id), key, hint] => {
            let id = loom_runtime::identity::InstanceId(id as u64);
            let hint = super::optional_integer(hint)?;
            w.u32(page.with_session(|s| s.lazy_index_in(id, key, hint)).ok()??)?;
        }
        [Input::Text("listRow"), Input::Int(id), Input::Text(name)] => {
            let id = loom_runtime::identity::InstanceId(id as u64);
            let (index, evaluations) = page.with_session(|s| {
                s.row_with_id(id, name).map(|row| (row, s.evaluations()))
            }).ok()?;
            w.u64(evaluations)?;
            if let Some(index) = index { w.u32(index)?; }
        }
        [Input::Text("rowIndex"), scope @ Input::List(_), key, hint] => {
            let snapshot = page.snapshot().ok()?;
            let root = row_scope(&snapshot, id, scope, reason)??;
            let list = snapshot.session.instances().get(root as usize)?.identity;
            let hint = super::optional_integer(hint)?;
            *reason = Reason::Absent;
            w.u32(page.with_session(|s| s.lazy_index_in(list, key, hint)).ok()??)?;
        }
        [Input::Text("keyboardRow"), scope, Input::Text(name), inset, direction, previous] => {
            let snapshot = page.snapshot().ok()?;
            if Some(snapshot.revision) != live.presented { *reason = Reason::Pending; return None }
            let scroll = row_scope(&snapshot, id, scope, reason)??;
            let scroll = match scope {
                Input::Text(_) => snapshot.layout.laid_instance(snapshot.session, scroll)?,
                _ => scroll,
            };
            let row = keyboard_row(&snapshot, scroll, name, reason)?;
            let previous = match previous {
                Input::Null => None,
                Input::Text(id) => keyboard_row(&snapshot, scroll, id, &mut Reason::Absent),
                _ => return None,
            };
            if let Some(y) = snapshot.layout.keyboard_offset(scroll, row, number(inset)?, super::optional_integer(direction)?, previous) {
                w.floats(&[y])?;
            }
        }
        [Input::Text("motionRow"), scope, key, Input::Text(name), scroll, distance, ref detail @ ..] => {
            let snapshot = page.snapshot().ok()?;
            let root = row_scope(&snapshot, id, scope, reason)?;
            if Some(snapshot.revision) != live.presented { *reason = Reason::Pending; return None }
            let at = row_part(&snapshot, root, key, name, reason)?;
            let slide = slide(scroll, distance)?;
            if let [request] = detail {
                row_details(page, at, slide, *request, &mut w, reason)?;
                return Some(w.0)
            }
            if !detail.is_empty() { return None }
            w.u64(snapshot.session.instances().get(at as usize)?.identity.0)?;
            let full = page.scroll_frame(at, slide).ok()??;
            let visible = page.visible_frame(at, slide, 0.).ok()??;
            w.floats(&[full.x, full.y, full.width, full.height, visible.x, visible.y, visible.width, visible.height])?;
        }
        [Input::Text("headerInputs"), node] => {
            let node = integer(node)?;
            let plan = page.with_session(|s| s.header_inputs(node)).ok()?;
            w.byte(plan.headed.into())?;
            w.count(plan.sticky.len())?;
            for id in plan.sticky { w.u32(id)?; }
            for expr in plan.expressions { w.u32(expr)?; }
            w.u32(u32::MAX)?;
            w.byte(plan.reads_index.into())?;
            w.byte(plan.reach)?;
            if let Some(index) = plan.single { w.u32(index)?; }
        }
        [Input::Text("rowHeaders"), node, start, count, displayed, Input::List(locals), Input::Bool(profile)] => {
            let (node, start, count) = (integer(node)?, integer(start)?, integer(count)?);
            #[cfg(feature = "language-server")]
            let probe = profile.then(loom_runtime::probe::Probe::start);
            let (reads, headers) = page.with_session(|s| s.projected_headers(
                node, start, count, displayed, locals, profile
            )).ok()?;
            w.u32(reads)?;
            w.count(headers.len())?;
            for (index, kind) in headers { w.u32(index)?; w.byte(kind)?; }
            #[cfg(feature = "language-server")]
            if let Some(probe) = probe { w.profile(probe)?; }
        }
        [Input::Text("rowReadsIndex"), node, Input::Bool(actions)] => {
            let node = integer(node)?;
            w.byte(page.with_session(|s| s.row_reads_index(node, actions)).ok()?.into())?;
        }
        [Input::Text("rowIndex"), node, key, hint] => {
            let node = integer(node)?;
            let hint = super::optional_integer(hint)?;
            w.u32(page.with_session(|s| s.lazy_index(node, key, hint)).ok()??)?;
        }
        [Input::Text("findInputs"), node] => {
            let snapshot = page.snapshot().ok()?;
            let id = search_identity(snapshot.session, integer(node)?)?;
            let (revision, _, slots) = snapshot.session.search_inputs(id).ok()?;
            w.u64(revision)?;
            for slot in slots { w.u32(slot.0.into())?; }
        }
        [Input::Text("findScope"), Input::Int(node)] => {
            let snapshot = page.snapshot().ok()?;
            let (_, id, width) = search_list(&snapshot, u32::try_from(node).ok()?)?;
            w.u32(snapshot.session.lazy_rows(id)?.0)?;
            w.floats(&[width])?;
            w.u64(snapshot.session.search_inputs(id).ok()?.1)?;
            w.u64(id.0)?;
        }
        [Input::Text(mode @ ("findRowTree" | "findRow")), node, index, width, limit] => {
            let node = integer::<u32>(node)?;
            let index = integer::<u32>(index)?;
            let limit = integer::<usize>(limit)?;
            let width = match width {
                Input::Null if mode == "findRow" => return None,
                Input::Null => None,
                raw => Some(number(raw).filter(|w| w.is_finite() && *w > 0.)?),
            };
            let snapshot = page.snapshot().ok()?;
            let id = search_identity(snapshot.session, node)?;
            let asker = live.metrics.hosted.as_ref()?.asker;
            let library = std::sync::Arc::new(super::library::Library::hosted(asker, true));
            let mut isolated = super::Hosted::new(asker, true);
            page.with_session(|session| session.project_search_row(id, index, Some(library.environment()), limit, |row| {
                let mut layout = loom_runtime::layout::page::PageLayout::default();
                if let Some(width) = width {
                    let mut host = RowMeasure(&mut isolated);
                    let measured = layout.measure_root(row, &mut host, super::Size { width, height: f64::INFINITY })?;
                    if !measured.width.is_finite() || !(measured.height > 0. && measured.height <= 32768.) { return Ok(None); }
                    layout.layout(row, &mut host, super::Size { width, height: measured.height })?;
                    if mode == "findRow" {
                        return Ok(search_row(&mut w, row, &layout, 1));
                    }
                    if w.floats(&[width, measured.height]).is_none() { return Ok(None); }
                }
                Ok((|| {
                    w.value(row.values(), row.instances().get(1)?.row_key?, 0)?;
                    write_row_tree(row, &layout, 1, &mut w)
                })())
            })).ok()??;
        }
        [Input::Text("findRow"), Input::Int(node), Input::Int(index)] => {
            let snapshot = page.snapshot().ok()?;
            let (list, id, width) = search_list(&snapshot, u32::try_from(node).ok()?)?;
            let index = u32::try_from(index).ok()?;
            if let Some((at, _)) = snapshot.session.instances().iter().enumerate().find(|(_, i)| i.parent == Some(list) && i.row_index == Some(index)) {
                search_row(&mut w, snapshot.session, snapshot.layout, at)?;
            } else {
                let mut host = RowMeasure(live.metrics.hosted.as_mut()?);
                page.with_session(|session| session.with_search_row(id, index, |row| {
                    let mut layout = loom_runtime::layout::page::PageLayout::default();
                    layout.layout(row, &mut host, super::Size { width, height: 32768. })?;
                    Ok(search_row(&mut w, row, &layout, 1))
                })).ok()??;
            }
        }
        [Input::Text("findRowTarget"), Input::Int(node), Input::Int(index)] => {
            let snapshot = page.snapshot().ok()?;
            let (mut at, id, _) = search_list(&snapshot, u32::try_from(node).ok()?)?;
            loop {
                let item = snapshot.session.instances().get(at as usize)?;
                if item.kind == loom_runtime::layout::tree::Kind::Scroll as u8 {
                    let scroll = snapshot.layout.element(at as usize)?;
                    let (list, origin, rows) = snapshot.layout.pin_rows(scroll)?;
                    if list != id { return None; }
                    let height = snapshot.layout.layout.tree.n(scroll).frame.height;
                    w.u32(at)?;
                    w.floats(&[origin + rows.offsets.get(usize::try_from(index).ok()?)? - height / 2.])?;
                    break;
                }
                at = item.parent?;
            }
        }
        [Input::Text("findLeaves")] => {
            use loom_runtime::layout::{style::flag, tree::Kind};
            let snapshot = page.snapshot().ok()?;
            let session = snapshot.session;
            let tree = &snapshot.layout.layout.tree;
            let instances = session.instances();
            let mut ancestors = Vec::with_capacity(instances.len());
            let mut bytes = Vec::new();
            let mut count = 0u32;
            let mut missing = false;
            w.byte(0)?;
            w.u32(0)?;
            for (at, item) in instances.iter().enumerate() {
                let (parent, scroll) = match item.parent {
                    Some(i) => *ancestors.get(i as usize)?,
                    None => (true, u32::MAX),
                };
                let element = snapshot.layout.element(at)?;
                let chosen = tree.n(element).kind.transparent()
                    || tree.host(element).is_none_or(|pe| tree.n(pe).kind != Kind::Fits || tree.chosen(pe) == element);
                let visible = parent && chosen && tree.is_live(element) && !tree.style(element).has(flag::HIDDEN)
                    && !is_transparent(session, item.properties.slice(session.properties())?);
                let kind = Kind::from_code(item.kind);
                ancestors.push((visible, if matches!(kind, Some(Kind::Scroll | Kind::HScroll)) { at as u32 } else { scroll }));
                if !visible {
                    continue;
                }
                if tree.is_lazy(element) && tree.children(element).len() < tree.rows(element).count() {
                    missing = true;
                }
                if kind != Some(Kind::Text) || item.properties.slice(session.properties())?.iter().any(|p| {
                    p.key == 244 && !matches!(p.value, loom_runtime::model::Value::Null)
                }) {
                    continue;
                }
                if count >= 65536 {
                    missing = true;
                    break;
                }
                host::element_into(&snapshot, at as u32, &mut bytes)?;
                let (clip_state, content, clip) = snapshot.layout.text_document_clip(element);
                w.u32(item.node.0)?;
                w.u32(crate::mac_display::name(instances, at))?;
                w.u32(scroll)?;
                w.count(bytes.len())?;
                w.put(&bytes)?;
                w.byte(u8::from(snapshot.layout.is_uncovered(element)))?;
                w.byte(clip_state)?;
                w.floats(&[content.width, content.height, clip.x, clip.y, clip.width, clip.height])?;
                count += 1;
            }
            w.0[0] = u8::from(missing);
            w.0[1..5].copy_from_slice(&count.to_le_bytes());
        }
        [Input::Text("restPager"), instance] => {
            page.rest_pager(integer(instance)?)?;
            w.byte(1)?;
        }
        [Input::Text("keepPage"), instance, index] => {
            page.keep_page(integer(instance)?, integer(index)?)?;
            w.byte(1)?;
        }
        [Input::Text(mode @ ("pagerLayout" | "pagerState")), instance] => {
            use loom_runtime::layout::tree::bit;
            let instance = integer::<u32>(instance)?;
            let snapshot = page.snapshot().ok()?;
            let layout = &snapshot.layout.layout;
            let tree = &layout.tree;
            let e = snapshot.layout.element(instance as usize)?;
            if !tree.is_pager(e) || !tree.n(e).has(bit::LAID) { return None; }
            let pages = tree.n(e).laid;
            let state = tree.scroll(e)?;
            if mode == "pagerLayout" {
                w.count(layout.measure_count)?;
                w.byte(direction(tree.n(e)))?;
            }
            w.count(pages.len())?;
            w.count((state.pager_shown + 1) as usize)?;
            w.count((state.pager_keep + 1) as usize)?;
            if mode == "pagerState" {
                if let Some((x, ..)) = page.slide_motion(instance) {
                    w.floats(&[x])?;
                }
                return Some(w.0);
            }
            let frame = tree.n(e).frame;
            w.floats(&[frame.x, frame.y, frame.width, frame.height])?;
            for i in 0..pages.len() {
                let child = tree.id(pages, i);
                let node = tree.n(child);
                let attached = i as i32 == state.pager_shown || i as i32 == state.pager_keep;
                let pending = !node.has(bit::MEASURED) || node.has(bit::PENDING | bit::DEFERRED | bit::HELD)
                    || tree.held.iter().any(|&held| snapshot.layout.is_inside(held, child));
                w.byte(direction(node) | (u8::from(attached) << 2) | (u8::from(pending) << 3))?;
                let f = node.frame;
                w.floats(&[f.x, f.y, f.width, f.height, node.proposal.width, node.proposal.height])?;
            }
        }
        [Input::Text(mode @ ("openingFrames" | "hostFrames" | "placedFrames"))] => {
            use loom_runtime::layout::tree::bit;
            let snapshot = page.snapshot().ok()?;
            let tree = &snapshot.layout.layout.tree;
            let placement = mode == "placedFrames";
            let host = placement || mode == "hostFrames";
            let mut rows = std::collections::HashMap::<u32, Vec<u32>>::new();
            let instances = snapshot.session.instances();
            if host {
                for item in instances {
                    if let (Some(parent), Some(index)) = (item.parent, item.row_index) {
                        rows.entry(parent).or_default().push(index);
                    }
                }
            }
            let (mut lazy, mut told) = (None, vec![]);
            let mut placed = Vec::new();
            for (at, item) in instances.iter().enumerate() {
                if let Some(list) = lazy {
                    if item.parent.is_some_and(|parent| parent >= list) {
                        use loom_runtime::layout::tree::Kind;
                        let kind = Kind::from_code(item.kind)?;
                        if kind.is_input() || matches!(kind, Kind::Scene3D | Kind::Media) {
                            return None;
                        }
                        continue;
                    }
                    lazy = None;
                }
                let element = snapshot.layout.element(at)?;
                if !tree.is_live(element) {
                    return None;
                }
                let node = tree.n(element);
                let list = tree.is_lazy(element);
                let movable = !list
                    && item.kind == Kind::ForEach as u8
                    && item
                        .properties
                        .slice(snapshot.session.properties())
                        .is_some_and(|properties| properties.iter().any(|property| property.key == 114));
                let host_list = host && (list || movable);
                if list && !host { lazy = Some(at as u32); }
                let scroll = tree.scroll(element).filter(|_| host && matches!(node.kind, Kind::Scroll | Kind::HScroll | Kind::TokenField));
                w.u32(item.node.0)?;
                w.byte(item.kind)?;
                let measured = placement && node.has(bit::MEASURED);
                let pager = placement && tree.is_pager(element);
                let table = (placement && list).then(|| tree.rows(element)).filter(|r| {
                    r.offsets.len() == r.elements.len() && r.heights.len() == r.elements.len()
                });
                w.byte(u8::from(node.has(bit::RTL)) | u8::from(node.has(bit::MIRRORED)) << 1
                    | u8::from(scroll.is_some()) << 2 | u8::from(host_list) << 3
                    | u8::from(measured) << 4 | u8::from(pager) << 5 | u8::from(table.is_some()) << 6
                    | u8::from(scroll.is_some() && tree.sticks_to_bottom(element)) << 7)?;
                w.u32(u32::from(node.choice))?;
                let f = if placement && tree.style(element).has(loom_runtime::layout::style::flag::HIDDEN)
                    && tree.host(element).is_none_or(|parent| tree.n(parent).kind != Kind::Fits)
                {
                    Frame::default()
                } else {
                    node.frame
                };
                w.floats(&[f.x, f.y, f.width, f.height])?;
                if let Some(s) = scroll {
                    told.push((item.identity, [s.offset.x, s.offset.y]));
                    w.floats(&[s.content.width, s.content.height, s.offset.x, s.offset.y, s.lead])?;
                    if placement {
                        w.u64(item.identity.0)?;
                        if let Some(anchor) = live.scrolls.anchors.get(&item.identity)
                            && (s.anchor_shift != anchor.shift || anchor.placed.is_some()) {
                            let row = if pager { None } else { anchor.row };
                            placed.push(PlacedAnchor { scroll: element, shift: s.anchor_shift, row, matched: false, basis: None });
                        }
                    }
                }
                if measured {
                    w.floats(&[node.proposal.width, node.proposal.height, node.answer.width, node.answer.height])?;
                    w.byte(node.range as u8)?;
                }
                if placement && node.kind == Kind::Text {
                    let width = if node.text_width == -1. { tree.memo(element)?.text_width } else { f64::from(node.text_width) };
                    w.floats(&[width])?;
                }
                if pager {
                    let s = scroll?;
                    w.u32(s.pager_shown as u32)?;
                    w.u32(s.pager_keep as u32)?;
                    w.floats(&[s.pager_offset, s.reveal_from, s.pager_shift])?;
                    w.byte(s.measures_pages.into())?;
                }
                if placement && list {
                    for anchor in &mut placed { anchor.list(tree, element, item.node.0, table); }
                }
                if let Some(r) = table {
                    w.count(r.cells.map_or(0, |g| g.columns))?;
                    if let Some(g) = r.cells {
                        w.floats(&[g.width, g.spacing, g.row_spacing, g.total, g.height])?;
                    }
                    w.floats(&[r.base, r.total, r.estimate, r.header_estimate])?;
                    w.count(r.heights.len())?;
                    w.floats(&r.offsets)?;
                    w.floats(&r.heights)?;
                    w.count(r.headers.len())?;
                    for &header in &r.headers { w.count(header)?; }
                }
                if host_list {
                    let (visible, pin) = if list {
                        snapshot.layout.row_window(element, snapshot.viewport)
                    } else {
                        let count = rows.get(&(at as u32)).map_or(0, Vec::len).try_into().ok()?;
                        (0..count, None)
                    };
                    let (index, dy) = pin.unwrap_or((u32::MAX, 0.));
                    if placement {
                        w.u64(item.identity.0)?;
                        w.byte(snapshot.layout.has_headers(element).into())?;
                        let nodes = snapshot.layout.header_nodes(element);
                        w.count(nodes.len())?;
                        for &node in nodes { w.u32(node)?; }
                    }
                    w.u32(visible.start)?;
                    w.u32(visible.end)?;
                    w.u32(index)?;
                    w.floats(&[dy])?;
                    let realized = rows.get(&(at as u32)).map_or(&[][..], Vec::as_slice);
                    w.count(realized.len())?;
                    for index in realized { w.u32(*index)?; }
                }
            }
            for report in placed {
                if let Some(anchor) = live.scrolls.anchors.get_mut(&snapshot.layout.identity(report.scroll)) {
                    let moved_index = report.basis.map_or(0., |basis| basis - anchor.origin);
                    anchor.placed = Some(report.shift - moved_index);
                }
            }
            if host { page.tell_offsets(told); }
        }
        [Input::Text("frame"), way @ Input::List(_)] => {
            let id = row_ways::rows(page, &[way])?.pop()??;
            let at = page.snapshot().ok()?.layout.mounted_instance(id)?;
            let f = page.unposed_frame(at).ok()?;
            w.floats(&[f.x, f.y, f.width, f.height])?;
        }
        [Input::Text(op @ ("frame" | "drawnFrame")), Input::Text(name)] if !name.is_empty() => {
            *reason = Reason::Unavailable;
            let snapshot = page.snapshot().ok()?;
            let at = snapshot.layout.laid_instance(snapshot.session, unique(&snapshot, name, None, reason)?)?;
            let f = if op == "frame" {
                page.control_frame(at).ok()?
            } else {
                let frame = page.scroll_frame(at, None).ok()?;
                *reason = Reason::Absent;
                frame?
            };
            w.floats(&[f.x, f.y, f.width, f.height])?;
        }
        [Input::Text("rect"), Input::Int(key), ref tail @ ..] => {
            let at = match tail {
                [] => instance(page, key)?,
                [Input::Int(ordinal)] => resolve(page, key, *ordinal)?,
                _ => return None,
            };
            let f = page.inspected_frame(at).ok()?;
            w.floats(&[f.x, f.y, f.width, f.height])?;
        }
        [Input::Text("rect"), Input::Text(name), Input::Bool(skip_hidden), ref placement @ ..] => {
            let slide = match placement {
                [] => None,
                [scroll, distance] => Some(slide(*scroll, *distance)?),
                _ => return None,
            };
            let stays = matches!(slide, Some(None));
            let known = live.shown_rects.iter().position(|shown| stays && shown.name == name && shown.skips_hidden == skip_hidden);
            if slide.is_some() && Some(page.revision().ok()?) != live.presented {
                *reason = Reason::Pending;
                live.presented?;
                let f = live.shown_rects.get(known?)?.frame;
                w.floats(&[f.x, f.y, f.width, f.height])?;
                return Some(w.0);
            }
            if let Some(known) = known { live.shown_rects.remove(known); }
            let at = if slide.is_none() { page.named_instance(name)? } else { unique(&page.snapshot().ok()?, name, None, reason)? };
            let snapshot = page.snapshot().ok()?;
            let laid = snapshot.layout.laid_instance(snapshot.session, at)?;
            if skip_hidden && is_hidden(page, laid)? { return None; }
            let f = match slide {
                None => page.inspected_frame(laid).ok()?,
                Some(slide) => page.scroll_frame(laid, slide).ok()??,
            };
            if stays {
                let id = page.snapshot().ok()?.session.instances().get(at as usize)?.identity;
                if live.shown_rects.len() == SHOWN_RECTS { live.shown_rects.remove(0); }
                live.shown_rects.push(ShownRect { name: name.to_owned(), skips_hidden: skip_hidden, id, frame: f });
            }
            w.floats(&[f.x, f.y, f.width, f.height])?;
        }
        [Input::Text("style"), Input::Text(name)] => {
            let at = page.named_instance(name)?;
            let snapshot = page.snapshot().ok()?;
            host::append_element(snapshot.session, at, &mut w.0)?;
        }
        [Input::Text("keyframes"), Input::Text(name)] => {
            let at = page.named_instance(name)?;
            let session = page.snapshot().ok()?.session;
            let item = session.instances().get(at as usize)?;
            let props = item.properties.slice(session.properties())?;
            let frames = props.iter().rev().find(|p| p.key == host::KEYFRAMES_KEY)?;
            w.value(session.values(), frames.value, 0)?;
        }
        [Input::Text("elements"), since] => {
            let snapshot = page.snapshot().ok()?;
            let session = snapshot.session;
            let prior = match since {
                Input::Int(n) => Some(n as u64),
                Input::Null => None,
                _ => return None,
            };
            w.u64(session.evaluations())?;
            w.u64(session.row_updates())?;
            w.u64(session.revision())?;
            if prior == Some(session.revision()) { return Some(w.0); }
            let immediate = prior.and_then(|revision| revision.checked_add(1)) == Some(session.revision());
            let previous = session.previous_elements(prior);
            let delta = session.host_changes(prior);
            w.byte(match delta { None => 1, Some((_, true)) => 2, _ => 0 })?;
            let changes = delta.map(|(indices, _)| indices);
            let mut changed = vec![changes.is_none(); session.instances().len()];
            for &index in changes.unwrap_or_default() { *changed.get_mut(index as usize)? = true; }
            if let Some(indices) = changes {
                let mut inherited = vec![false; changed.len()];
                for &index in indices {
                    let item = &session.instances()[index as usize];
                    inherited[index as usize] = item.properties.slice(session.properties())?.iter().any(|p| host::is_inherited(p.key));
                }
                if inherited.contains(&true) {
                    for (at, item) in session.instances().iter().enumerate() {
                        if item.parent.is_some_and(|parent| inherited[parent as usize]) {
                            inherited[at] = true;
                            changed[at] = true;
                        }
                    }
                }
            }
            let mut kept = Vec::new();
            if changes.is_some() {
                kept.extend(session.instances().iter().zip(&changed).map(|(item, &dirty)| !dirty && item.locals.count == 0));
            } else if immediate && let Some(window) = session.rearranged().filter(|e| !e.from_list_ops && e.dirty.is_empty() && !e.reused_in_fresh) {
                kept = window.order.iter().cloned().flatten().map(|at| at < window.before).collect();
                if kept.len() != changed.len() { return None; }
                for ((keep, item), flag) in kept.iter().zip(session.instances()).zip(&mut changed) {
                    if *keep { *flag = item.kind == 16 && window.lists.contains(&item.identity); }
                }
            }
            w.count(changed.len())?;
            for (at, (item, changed)) in session.instances().iter().zip(changed).enumerate() {
                w.u64(item.identity.0)?;
                let origin = previous.as_ref().map(|ids| ids[at]).filter(|&id| id != item.identity);
                let rows = (item.kind == 16).then(|| session.lazy_rows(item.identity)).flatten();
                w.u32(rows.map_or(u32::MAX, |(count, _)| count))?;
                let order = (item.kind == 16).then(|| session.display_order(item.identity)).flatten();
                let inserted = item.row_index.zip(item.parent).is_some_and(|(row, at)| {
                    snapshot.layout.gained_row(session.instances()[at as usize].identity, row)
                });
                w.byte(u8::from(item.row_key.is_some()) | (u8::from(changed) << 1) | (u8::from(order.is_some()) << 2) | (u8::from(inserted) << 3) | (u8::from(origin.is_some()) << 4))?;
                if let Some(id) = origin { w.u64(id.0)?; }
                if let Some(key) = item.row_key { w.value(session.values(), key, 0)?; }
                if let Some(order) = order {
                    w.count(order.len())?;
                    for &index in order { w.u32(index)?; }
                }
            }
            write_tree(session, snapshot.layout, 0, &mut w, &kept, host::append_inspected)?;
        }
        [Input::Text("placedTree")] => {
            let snapshot = page.snapshot().ok()?;
            write_row_tree(snapshot.session, snapshot.layout, 0, &mut w)?;
        }
        [Input::Text("awaitsRows"), Input::Int(id)] => {
            w.byte(page.snapshot().ok()?.layout.awaits_rows_in(loom_runtime::identity::InstanceId(id as u64)).into())?;
        }
        [Input::Text("finishResize")] => w.byte(page.finish_host_resize().into())?,
        [Input::Text("staleText"), Input::List(ordinals)] => {
            let snapshot = page.snapshot().ok()?;
            let mut wanted = ordinals.iter().map(|&v| integer::<usize>(v)).peekable();
            let mut instances = Vec::new();
            let mut keys = std::collections::HashSet::new();
            for (ordinal, (at, _)) in snapshot.session.instances().iter().enumerate()
                .filter(|(_, item)| Kind::from_code(item.kind) == Some(Kind::Text)).enumerate() {
                if wanted.peek() != Some(&Some(ordinal)) { continue; }
                wanted.next();
                instances.push(at as u32);
                let mut key = Vec::new();
                host::append_text_measure(snapshot.session, at as u32, &mut key)?;
                keys.insert(key);
            }
            if wanted.next().is_some() { return None; }
            let metrics = live.metrics.hosted.as_mut()?;
            metrics.texts.retain(|key, _| !key.get(8..).is_some_and(|v| keys.contains(v)));
            page.invalidate_text_measurements(&instances);
        }
        [Input::Text("motionRow"), Input::Text(name), selector] => {
            let snapshot = page.snapshot().ok()?;
            if Some(snapshot.revision) != live.presented { *reason = Reason::Pending; return None }
            let at = unique(&snapshot, name, None, reason)?;
            let detail = match selector {
                Input::Int(index) => {
                    let items = snapshot.session.instances();
                    let row = std::iter::successors(Some(at), |&i| items[i as usize].parent).find_map(|i| items[i as usize].row_index)?;
                    if i64::from(row) != index { *reason = Reason::Stale; return None }
                    Input::Text("inspect")
                }
                Input::Null => Input::Text("target"),
                _ => return None,
            };
            row_details(page, at, None, detail, &mut w, reason)?;
        }
        [Input::Text("lentRow"), Input::Text(name), ref scope @ ..] => {
            let at = match scope {
                [] => page.named_instance(name)?,
                [Input::Int(identity)] => page.named_descendant(name, instance(page, *identity)?)?,
                _ => return None,
            };
            let frame = page.inspected_frame(at).ok()?;
            write_lent_target(page, at, frame, true, &mut w)?;
        }
        [Input::Text("lentRow"), Input::Int(node), Input::Int(name)] => {
            let at = resolve(page, node, name)?;
            write_lent_row(page, at, &mut w)?;
        }
        [Input::Text("lentRow"), Input::Int(identity)] => {
            let at = instance(page, identity)?;
            write_lent_row(page, at, &mut w)?;
        }
        [Input::Text("horizontalSwipe"), x, y] => {
            let (kind, local_x, width) = page.horizontal_swipe(loom_runtime::controls::Point { x: number(x)?, y: number(y)? }).ok()?;
            w.byte(kind)?;
            if kind == 2 { w.floats(&[local_x, width])?; }
        }
        [Input::Text("pagerBlocksSwipeBack")] => {
            w.byte(u8::from(page.pager_blocks_swipe_back().ok()?))?;
        }
        _ => return None,
    }
    Some(w.0)
}

fn inspect(page: &mut loom_runtime::page::Page<'_>, root: Option<u32>, skip: usize, limit: usize, details: bool, w: &mut Writer) -> Option<()> {
    use loom_runtime::layout::style::flag;
    let mut rows = Vec::new();
    {
        let layout = page.snapshot().ok()?.layout;
        let tree = &layout.layout.tree;
        let mut todo = vec![(layout.element(root.unwrap_or(0) as usize)?, 0u32, String::from("@0"), None)];
        let mut seen = 0;
        while let Some((e, depth, path, selected)) = todo.pop() {
            if !tree.is_live(e) || !details && tree.style(e).has(flag::HIDDEN) { continue; }
            let kind = tree.n(e).kind;
            if !kind.transparent() && selected.is_some_and(|chosen| e != chosen) { continue; }
            if seen >= skip {
                let node = tree.n(e);
                let measured = root.is_some() && node.has(loom_runtime::layout::tree::bit::MEASURED);
                rows.push((layout.instance(e)?, depth, path.clone(), direction(node), measured.then_some(node.proposal)));
                if rows.len() > limit { break; }
            }
            seen += 1;
            let chosen = if kind == Kind::Fits { Some(tree.chosen(e)) } else { selected.filter(|_| kind.transparent()) };
            let level = depth + u32::from(!kind.transparent());
            for (i, &child) in tree.children(e).iter().enumerate().rev() {
                todo.push((child, level, format!("{path}.{i}"), chosen));
            }
        }
    }
    w.u32(0)?;
    for (index, (at, depth, path, direction, proposal)) in rows.into_iter().enumerate() {
        if index == limit || w.0.len() >= 512 << 10 {
            w.0[..4].copy_from_slice(&u32::try_from(skip + index).ok()?.to_le_bytes());
            break;
        }
        let f = page.inspected_frame_in(at, root).unwrap_or_default();
        let session = page.snapshot().ok()?.session;
        let item = session.instances().get(at as usize)?;
        let start = w.0.len();
        w.u32(0)?;
        w.u32(depth)?;
        w.string(&path)?;
        w.put(&item.identity.0.to_le_bytes())?;
        w.u32(item.node.0)?;
        w.byte(direction | (u8::from(proposal.is_some()) << 2))?;
        w.floats(&[f.x, f.y, f.width, f.height])?;
        if let Some(size) = proposal {
            w.floats(&[size.width, size.height])?;
        }
        write_target(session, at, w)?;
        close_record(&mut w.0, start)?;
    }
    Some(())
}

fn close_record(out: &mut [u8], start: usize) -> Option<()> {
    let size = u32::try_from(out.len().checked_sub(start + 4)?).ok()?;
    out.get_mut(start..start + 4)?.copy_from_slice(&size.to_le_bytes());
    Some(())
}

pub(super) fn write_hit(page: &mut loom_runtime::page::Page<'_>, hit: loom_runtime::controls::hit::Hit, w: &mut Writer, with_segment: bool) -> Option<()> {
    let frame = page.anchor(hit.instance, None).ok()??;
    write_hit_frame(page, hit, w, with_segment, frame)
}

fn write_hit_frame(page: &loom_runtime::page::Page<'_>, hit: loom_runtime::controls::hit::Hit, w: &mut Writer, with_segment: bool, frame: Frame) -> Option<()> {
    let at = hit.instance;
    let session = page.snapshot().ok()?.session;
    let item = session.instances().get(at as usize)?;
    w.put(&item.identity.0.to_le_bytes())?;
    w.u32(item.node.0)?;
    w.floats(&[hit.point.x, hit.point.y, frame.x, frame.y, frame.width, frame.height])?;
    if with_segment {
        let segment = if item.kind == loom_runtime::layout::tree::Kind::Segments as u8 {
            page.strip_slot(item.identity, hit.point.x).map_or(-1, |i| i as i64)
        } else { -1 };
        w.put(&segment.to_le_bytes())?;
    }
    write_target(session, at, w)
}

pub(super) fn write_row_tree(session: &super::Session<'_>, layout: &loom_runtime::layout::page::PageLayout, at: u32, w: &mut Writer) -> Option<()> {
    write_tree(session, layout, at, w, &[], host::append_element)
}

fn write_tree(
    session: &super::Session<'_>,
    layout: &loom_runtime::layout::page::PageLayout,
    at: u32,
    w: &mut Writer,
    kept: &[bool],
    append: impl Fn(&super::Session<'_>, u32, &mut Vec<u8>) -> Option<()>,
) -> Option<()> {
    let tree = &layout.layout.tree;
    let mut written = Map::default();
    for (index, item) in session.instances().iter().enumerate().skip(at as usize) {
        if index as u32 != at && item.parent.is_none_or(|parent| parent < at) {
            break;
        }
        w.u32(item.parent.unwrap_or(at).saturating_sub(at))?;
        if kept.get(index) == Some(&true) {
            w.u32(u32::MAX)?;
            continue;
        }
        let node = layout.element(index).filter(|element| tree.is_live(*element)).map(|element| tree.n(element));
        write_page_frame(item, node, false, w)?;
        let start = w.0.len();
        w.u32(0)?;
        write_locals(session, index as u32, w, Some(&mut written))?;
        append(session, index as u32, &mut w.0)?;
        close_record(&mut w.0, start)?;
    }
    Some(())
}

pub(super) fn write_target(session: &loom_runtime::session::Session<'_>, at: u32, w: &mut Writer) -> Option<()> {
    write_locals(session, at, w, None)?;
    host::append_element(session, at, &mut w.0)
}

fn write_locals(
    session: &super::Session<'_>, at: u32, w: &mut Writer,
    mut written: Option<&mut Map<(bool, u32, u32), usize>>,
) -> Option<()> {
    use loom_runtime::model::Value;
    let locals = session.instance_locals(at)?;
    w.count(locals.len())?;
    for &value in locals {
        let key = match value {
            Value::List(range) => Some((false, range.start, range.count)),
            Value::Record(id) => Some((true, id, 0)),
            _ => None,
        };
        if let (Some(written), Some(key)) = (&mut written, key) {
            if let Some(&index) = written.get(&key) {
                w.byte(255)?;
                w.count(index)?;
                continue;
            }
            written.insert(key, written.len());
        }
        w.value(session.values(), value, 0)?;
    }
    Some(())
}

fn direction(node: &loom_runtime::layout::tree::Node) -> u8 {
    use loom_runtime::layout::tree::bit;
    u8::from(node.has(bit::RTL)) | u8::from(node.has(bit::MIRRORED)) << 1
}

fn write_page_frame(
    item: &loom_runtime::session::Instance,
    node: Option<&loom_runtime::layout::tree::Node>,
    disabled: bool,
    w: &mut Writer,
) -> Option<()> {
    w.u32(item.node.0)?;
    w.byte(item.kind)?;
    w.byte(node.map_or(0, direction) | (u8::from(disabled) << 3))?;
    w.u32(node.map_or(0, |n| u32::from(n.choice)))?;
    let f = node.map(|n| n.frame).unwrap_or_default();
    w.floats(&[f.x, f.y, f.width, f.height])
}

fn write_lent_row(page: &mut loom_runtime::page::Page<'_>, at: u32, w: &mut Writer) -> Option<()> {
    let frame = page.control_frame(at).ok()?;
    write_lent_target(page, at, frame, false, w)
}

fn write_lent_target(page: &loom_runtime::page::Page<'_>, at: u32, frame: loom_runtime::model::Frame, with_path: bool, w: &mut Writer) -> Option<()> {
    let snapshot = page.snapshot().ok()?;
    let session = snapshot.session;
    let items = session.instances();
    let item = items.get(at as usize)?;
    let tree = &snapshot.layout.layout.tree;
    let element = snapshot.layout.element(at as usize)?;
    let own = tree.n(element);
    let strip = with_path && own.kind == loom_runtime::layout::tree::Kind::HScroll;
    w.put(&item.identity.0.to_le_bytes())?;
    w.u32(item.node.0)?;
    w.u32(crate::mac_display::name(items, at as usize))?;
    w.byte(direction(own) | (u8::from(with_path) << 2) | (u8::from(strip) << 3))?;
    w.floats(&[frame.x, frame.y, frame.width, frame.height])?;
    if strip {
        let content = tree.content(element);
        let offset = tree.offset(element);
        w.floats(&[offset.x, offset.y, content.width, content.height])?;
    }
    if with_path {
        let start = w.0.len();
        w.u32(0)?;
        let mut current = Some(at);
        while let Some(index) = current {
            let item = items.get(index as usize)?;
            let element = snapshot.layout.element(index as usize)?;
            const DISABLED_KEY: u16 = 58;
            let props = item.properties.slice(session.properties())?;
            let disabled = props.iter().rev().find(|p| p.key == DISABLED_KEY)
                .is_some_and(|p| session.values().truth(p.value).unwrap_or(true));
            write_page_frame(item, Some(snapshot.layout.layout.tree.n(element)), disabled, w)?;
            current = item.parent;
        }
        close_record(&mut w.0, start)?;
    }
    write_target(session, at, w)
}

pub(super) fn instance(page: &loom_runtime::page::Page<'_>, identity: i64) -> Option<u32> {
    page.snapshot().ok()?.session.instances().iter().position(|item| item.identity.0 == identity as u64).map(|at| at as u32)
}

fn identity(page: &loom_runtime::page::Page<'_>, owner: Input<'_>) -> Option<i64> {
    match owner {
        Input::Int(key) => Some(key),
        Input::List(_) => Some(row_ways::rows(page, &[owner])?.pop()??.0 as i64),
        _ => None,
    }
}

fn found_mark(mark: Input<'_>) -> Option<(Input<'_>, [f64; 4], Vec<Frame>)> {
    let Input::List(&[way, Input::List(color), Input::List(sides)]) = mark else { return None };
    let numbers = |list: &[Input<'_>]| list.iter().map(|&side| number(side).filter(|side| side.is_finite())).collect::<Option<Vec<_>>>();
    let frames = numbers(sides)?.as_chunks().0.iter().map(|&[x, y, width, height]| Frame { x, y, width, height }).collect();
    Some((way, numbers(color)?.try_into().ok()?, frames))
}

fn decode_host_text_batch(
    items: &[Input<'_>],
) -> Option<Vec<(String, i64, loom_runtime::layout::host_text::HostTextEntry)>> {
    use loom_runtime::layout::{
        box_model::Size,
        host_text::{
            HostTextEntry, HostTextFont, HostTextLayout, HostTextPiece, HostTextStep,
            MAX_BATCH, MAX_NAME_BYTES, MAX_STEPS,
        },
    };
    if items.len() > MAX_BATCH {
        return None;
    }
    let rgba = |v: Input<'_>| -> Option<[f64; 4]> {
        let &[r, g, b, a] = super::list(v)? else { return None };
        Some([number(r)?, number(g)?, number(b)?, number(a)?])
    };
    let mut out = Vec::with_capacity(items.len());
    for &item in items {
        let fields = super::list(item)?;
        let name = super::text(*fields.first()?)?;
        let generation: i64 = integer(*fields.get(1)?)?;
        let kind: u8 = integer(*fields.get(2)?)?;
        let bad_name = name.is_empty() || name.len() > MAX_NAME_BYTES;
        let entry = match kind {
            1 if fields.len() == 3 => HostTextEntry::Complex,
            2 if fields.len() == 3 => HostTextEntry::Plain,
            0 if fields.len() == 8 => {
                let width = number(fields[3])?;
                let height = number(fields[4])?;
                let baseline = match fields[5] {
                    Input::Null => None,
                    v => Some(number(v)?),
                };
                let lines: u32 = integer(fields[6])?;
                let raw_steps = super::list(fields[7])?;
                if bad_name || raw_steps.len() > MAX_STEPS {
                    HostTextEntry::Complex
                } else {
                    let mut steps = Vec::with_capacity(raw_steps.len());
                    for &raw in raw_steps {
                        let step = super::list(raw)?;
                        let tag: u8 = integer(*step.first()?)?;
                        match tag {
                            0 if step.len() == 9 || (step.len() == 6 && matches!(step[5], Input::Null)) => {
                                let rect = Frame {
                                    x: number(step[1])?,
                                    y: number(step[2])?,
                                    width: number(step[3])?,
                                    height: number(step[4])?,
                                };
                                let color = if step.len() == 9 {
                                    Some([number(step[5])?, number(step[6])?, number(step[7])?, number(step[8])?])
                                } else {
                                    None
                                };
                                steps.push(HostTextStep::Fill { rect, color });
                            }
                            1 if step.len() == 11 => {
                                let color = match step[8] {
                                    Input::Null => None,
                                    v => Some(rgba(v)?),
                                };
                                steps.push(HostTextStep::Letters(HostTextPiece {
                                    text: super::text(step[1])?.to_owned(),
                                    font: HostTextFont {
                                        family: super::text(step[2])?.to_owned(),
                                        size: number(step[3])?,
                                        weight: number(step[4])?,
                                        features: super::text(step[5])?.to_owned(),
                                    },
                                    kern: number(step[6])?,
                                    flags: integer(step[7])?,
                                    color,
                                    x: number(step[9])?,
                                    baseline: number(step[10])?,
                                }));
                            }
                            _ => return None,
                        }
                    }
                    let layout = HostTextLayout { size: Size { width, height }, baseline, lines, steps };
                    if layout.validate() { HostTextEntry::Ready(layout) } else { HostTextEntry::Complex }
                }
            }
            _ => return None,
        };
        if !bad_name {
            out.push((name.to_owned(), generation, entry));
        }
    }
    Some(out)
}

fn hit_poses(page: &loom_runtime::page::Page<'_>, rest: &[Input<'_>]) -> Option<Vec<(u32, [f64; 9])>> {
    let mut poses = Vec::new();
    for pose in rest {
        let Input::List([Input::Int(node), Input::Int(name), matrix @ ..]) = pose else { return None };
        let mut values = [0.; 9];
        if matrix.len() != values.len() { return None; }
        for (dst, &src) in values.iter_mut().zip(matrix) {
            *dst = number(src)?;
            if !dst.is_finite() { return None; }
        }
        if let Some(instance) = resolve(page, *node, *name) { poses.push((instance, values)); }
    }
    Some(poses)
}

fn focus_target(page: &loom_runtime::page::Page<'_>, target: Input<'_>) -> Option<Option<u32>> {
    match target {
        Input::Null => Some(None),
        Input::Int(identity) => Some(Some(instance(page, identity)?)),
        Input::List([Input::Int(node), Input::Int(name)]) => Some(Some(resolve(page, *node, *name)?)),
        _ => None,
    }
}

fn resolve(page: &loom_runtime::page::Page<'_>, node: i64, name: i64) -> Option<u32> {
    let items = page.snapshot().ok()?.session.instances();
    items.iter().enumerate().position(|(i, item)| {
        i64::from(item.node.0) == node && i64::from(crate::mac_display::name(items, i)) == name
    }).map(|at| at as u32)
}

fn write_segments(page: &mut loom_runtime::page::Page<'_>, at: u32, w: &mut Writer) -> Option<()> {
    let frame = page.control_frame(at).ok()?;
    let identity = page.snapshot().ok()?.session.instances().get(at as usize)?.identity;
    let slots = page.strip_slots(identity)?;
    w.floats(&[frame.x, frame.y, frame.width, frame.height])?;
    write_slots(w, &slots)
}

fn write_slots(w: &mut Writer, slots: &[Frame]) -> Option<()> {
    w.count(slots.len())?;
    for s in slots { w.floats(&[s.x, s.y, s.width, s.height])?; }
    Some(())
}

#[test]
fn only_an_ordinary_search_gives_the_host_its_draft() {
    use Input::{Int, List, Null, Text};
    for (field, readable) in [
        (r#"SearchField("Find", text: $word)"#, true),
        (r#"SearchField("Find", text: $word).secure()"#, false),
        (r#"TextField("Name", text: $word)"#, false),
    ] {
        let id = super::motion_tests::test_page(&format!("state word = \"cat\"\n{field}"));
        let node = super::with_page_snapshot(id, |s| s.session.instances()[0].node.0).unwrap();
        let path = [Int(node.into()), Int(0), Null];
        let answer = query(id, &[Text("searchState"), List(&path)]);
        if readable {
            assert_eq!(&answer.unwrap()[8..], b"\x03\0\0\0cat\0\0");
        } else {
            assert!(answer.is_none());
        }
        assert!(crate::free(id));
    }
}

#[test]
fn keyboard_steps_resolve_the_focused_instance_and_stop_at_the_ends() {
    let id = super::motion_tests::test_page(r#"state v = 0
VStack {
    StepSlider(value: $v, steps: ["One", "Two"]).id("first")
    StepSlider(value: 1, steps: ["One", "Two"]).onChange { v = newValue }.id("second")
}"#);
    let named = |key| query(id, &[Input::Text("namedLayer"), Input::Text(key)]).unwrap();
    let first = named("first");
    let identity = Input::Int(i64::from_le_bytes(first[..8].try_into().unwrap()));
    let second = named("second");
    let number = |bytes: &[u8]| Input::Int(u32::from_le_bytes(bytes.try_into().unwrap()).into());
    let address = [number(&second[8..12]), number(&second[12..])];
    let step = |target, d| query(id, &[Input::Text("stepIndex"), target, Input::Int(d)]);
    assert_eq!(step(identity, 1).unwrap(), 1u32.to_le_bytes());
    assert!(step(identity, -1).unwrap().is_empty());
    assert_eq!(step(Input::List(&address), -1).unwrap(), 0u32.to_le_bytes());
    assert!(step(Input::List(&address), 1).unwrap().is_empty());
    assert!(step(identity, 2).is_none());
    assert!(crate::free(id));
}

#[test]
fn context_hits_keep_the_local_point_and_skip_disabled_rows() {
    let id = super::motion_tests::test_page(r#"state hits = 0
VStack(spacing: 0) {
    Rect().frame(width: 80, height: 40).onMenu { hits += 1 }
    Rect().frame(width: 80, height: 40).onMenu { hits += 1 }.disabled(true)
}"#);
    let hit = |y| query(id, &[Input::Text("menu"), Input::Int(202), Input::Int(y)]);
    let bytes = hit(649).unwrap();
    assert_eq!(f64::from_le_bytes(bytes[12..20].try_into().unwrap()), 32.);
    assert_eq!(f64::from_le_bytes(bytes[20..28].try_into().unwrap()), 9.);
    assert!(hit(692).is_none());
    assert!(crate::free(id));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::motion_tests::test_page;

    #[test]
    fn a_finger_drags_a_slider_at_once_but_waits_on_a_row_inside_a_list() {
        let id = test_page(r#"state v = 0.0
VStack(spacing: 0) {
    Slider(value: $v).frame(width: 80, height: 40)
    Rect().frame(width: 80, height: 40).onDrag { }
}"#);
        let reach = |y, scroll| query(id, &[Input::Text("finger"), Input::Int(202), Input::Int(y), Input::Bool(scroll)]);
        assert_eq!(reach(649, true), Some(vec![2]));
        assert_eq!(reach(692, false), Some(vec![2]));
        assert_eq!(reach(692, true), Some(vec![3]));
        assert_eq!(reach(800, false), Some(vec![0]));
        assert!(crate::free(id));
    }

    #[test]
    fn rows_of_a_short_list_can_be_captured_and_moved() {
        let id = test_page(r#"ScrollView {
            VStack(spacing: 0) {
                for row in ["a", "b", "c"] key row { Rect().frame(width: 40, height: 20).id(row) }
            }
        }.frame(width: 100, height: 200)"#);
        let handle = find::<PageHandle>(id).unwrap();
        {
            let guard = handle.lock().unwrap();
            let snapshot = guard.as_ref().unwrap().page.snapshot().unwrap();
            let rows: Vec<_> = snapshot.session.instances().iter().enumerate().filter_map(|(at, row)| {
                let list = snapshot.layout.element(row.parent? as usize)?;
                Some((list, row.row_index?, snapshot.layout.element(at)?))
            }).collect();
            assert_eq!(rows.len(), 3);
            for (list, index, row) in rows {
                assert!(!snapshot.layout.layout.tree.is_lazy(list) && snapshot.layout.can_follow_row_moves(list));
                let (top, offset, clip) = snapshot.layout.visible_row_place(list, index as usize, row).unwrap();
                assert_eq!((top, offset, clip.height), (f64::from(index) * 20., 0., 1360.));
            }
        }
        assert!(crate::free(id));
    }

    #[test]
    fn placed_frames_publish_a_short_on_move_list_for_external_moves() {
        let id = test_page(r#"VStack(spacing: 0) {
            for row in ["a", "b", "c"] key row {
                Rect().frame(width: 40, height: 20).id(row)
            }.onMove { }
        }"#);
        let (node, list) = crate::with_page_snapshot(id, |snapshot| {
            let item = snapshot.session.instances().iter().find(|item| item.kind == Kind::ForEach as u8).unwrap();
            (item.node.0, item.identity)
        }).unwrap();
        let frames = query(id, &[Input::Text("placedFrames")]).unwrap();
        let node = node.to_le_bytes();
        let start = frames.windows(6).position(|bytes| {
            bytes[..4] == node && bytes[4] == Kind::ForEach as u8 && bytes[5] & 8 != 0
        }).expect("short onMove list has a page instance");
        assert!(frames[start + 6..].windows(8).any(|bytes| bytes == list.0.to_le_bytes()));
        assert_eq!(query(id, &[Input::Text("moveDisplayRow"), Input::Int(list.0 as i64), Input::Int(0), Input::Int(2)]), Some(vec![1]));
        let order = crate::with_page_snapshot(id, |snapshot| snapshot.session.display_order(list).map(<[u32]>::to_vec)).unwrap();
        assert_eq!(order, Some(vec![1, 2, 0]));
        assert!(crate::free(id));
    }

    #[test]
    fn clipped_menu_and_popover_reject_the_next_occupant_of_a_name() {
        let id = test_page(r#"state swapped = false
            ScrollView {
                VStack(spacing: 0) {
                    if swapped { Rect().frame(width: 80, height: 30).id("sticker").onMenu { swapped = false } }
                    else { Rect().frame(width: 80, height: 30).id("sticker").onMenu { swapped = true } }
                    Rect().frame(width: 80, height: 800)
                }
            }.id("list")"#);
        let handle = find::<PageHandle>(id).unwrap();
        let scroll = Input::Int(handle.lock().unwrap().as_ref().unwrap().page.named_instance("list").unwrap().into());
        let present = || {
            let revision = super::super::with_page_snapshot(id, |s| s.revision).unwrap();
            assert!(super::super::page_presented(id, revision));
        };
        let anchor = |old, distance| query(id, &[Input::Text("popoverAnchor"), Input::Text("sticker"), scroll, Input::Double(distance), old]);
        assert!(anchor(Input::Null, 0.).is_none());
        present();
        let a = anchor(Input::Null, 10.).unwrap();
        let number = |at| f64::from_le_bytes(a[at..at + 8].try_into().unwrap());
        assert_eq!(number(40), 20.);
        let receipt = [Input::Int(id as i64), Input::Int(i64::from_le_bytes(a[8..16].try_into().unwrap()))];
        let follow = |distance| anchor(Input::List(&receipt), distance);
        assert_eq!(follow(10.).as_ref(), Some(&a));
        assert!(follow(31.).is_none());
        let menu = |dy| query(id, &[Input::Text("pageMenu"), Input::Double(number(16) + 4.), Input::Double(number(24) + dy), Input::Bool(false), scroll, Input::Double(10.)]).unwrap();
        let hit = menu(4.);
        assert_eq!(hit[0], 2);
        assert_eq!(hit[1..9], a[8..16]);
        assert_eq!(hit[29..61], a[16..48]);
        assert_eq!(menu(25.), [0]);
        super::super::motion_tests::change(id, 2., true);
        assert!(follow(0.).is_none());
        present();
        assert_ne!(anchor(Input::Null, 10.).unwrap()[8..16], a[8..16]);
        let mut reason = Reason::Invalid;
        let mut guard = handle.lock().unwrap();
        assert!(answer(id, guard.as_mut().unwrap(), &[Input::Text("popoverAnchor"), Input::Text("sticker"), scroll, Input::Double(0.), Input::List(&receipt)], &mut reason).is_none());
        assert!(matches!(reason, Reason::Stale));
        drop(guard);
        assert!(crate::free(id));
    }

    #[test]
    fn sliding_sticker_menu_clips_in_scroll_points_before_projection() {
        let id = test_page(r#"ZStack(alignment: .topLeading) { ScrollView {
            VStack(spacing: 0) {
                Rect().frame(width: 60, height: 30).id("sticker").onMenu {}
                Rect().frame(width: 60, height: 200)
            }
        }.frame(width: 80, height: 60).contentInsets(top: 10, bottom: 5).anchor(.topLeading).scale(2).offset(x: 40, y: 50).id("list") }.fillWidth().fillHeight()"#);
        let handle = find::<PageHandle>(id).unwrap();
        let (revision, list) = {
            let live = handle.lock().unwrap();
            let page = &live.as_ref().unwrap().page;
            (page.snapshot().unwrap().revision, page.named_instance("list").unwrap())
        };
        assert!(super::super::page_presented(id, revision));
        let anchor = |dy| query(id, &[Input::Text("popoverAnchor"), Input::Text("sticker"), Input::Int(list.into()), Input::Double(dy)]);
        let rect = |bytes: &[u8]| [0, 8, 16, 24].map(|at| f64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()));
        let [x, y, width, height] = rect(&anchor(0.).unwrap());
        assert_eq!([width, height], [120., 60.]);
        assert_eq!(rect(&anchor(15.).unwrap()), [x, y, width, 30.]);
        let menu = |py| query(id, &[Input::Text("pageMenu"), Input::Double(x + 4.), Input::Double(py),
            Input::Bool(false), Input::Int(list.into()), Input::Double(15.)]).unwrap();
        assert_eq!(menu(y - 1.), [0]);
        let hit = menu(y + 1.);
        assert_eq!(hit[0], 2);
        assert_eq!(rect(&hit[29..61]), [x, y, width, 30.]);
        assert!(anchor(30.).is_none());
        assert!(crate::free(id));
    }

    #[test]
    fn popover_anchor_follows_the_visible_slice_during_scroll() {
        let id = test_page(r#"ScrollView {
            VStack(spacing: 0) {
                Rect().frame(width: 20, height: 20).id("target")
                Rect().frame(width: 20, height: 240)
            }
        }.frame(width: 100, height: 80).id("list")"#);
        let handle = find::<PageHandle>(id).unwrap();
        let list = handle.lock().unwrap().as_ref().unwrap().page.named_instance("list").unwrap();
        let anchor = |distance| query(id, &[Input::Text("popoverAnchor"), Input::Text("target"), Input::Int(list as i64), Input::Double(distance)])
            .map(|rect| f64::from_le_bytes(rect[24..].try_into().unwrap()));
        let presented = |distance| query(id, &[Input::Text("rect"), Input::Text("target"), Input::Bool(true), Input::Int(list as i64), Input::Double(distance)])
            .map(|rect| f64::from_le_bytes(rect[8..16].try_into().unwrap()));
        let revision = || query(id, &[Input::Text("revision")]).unwrap();
        let before = revision();
        assert_eq!(presented(0.), None);
        assert!(super::super::page_presented(id, u64::from_le_bytes(before.clone().try_into().unwrap())));
        let top = presented(0.).unwrap();
        assert_eq!(presented(10.), Some(top - 10.));
        assert_eq!(presented(25.), Some(top - 25.));
        assert_eq!(presented(0.), Some(top));
        assert_eq!(revision(), before);
        assert_eq!(anchor(0.), Some(20.));
        assert_eq!(anchor(10.), Some(10.));
        assert_eq!(anchor(25.), None);
        assert!(crate::free(id));
    }

    #[test]
    fn glass_press_stops_at_the_nearest_pane_or_the_first_transparent_branch() {
        use loom_runtime::controls::page::GlassPress;
        let nested = r#"ZStack {
            ZStack { Rect().frame(width: 30, height: 30).onTap { } }
                .frame(width: 60, height: 60).glass(interactive: true)
        }.frame(width: 90, height: 90).glass(interactive: true)"#;
        let child = "Rect().frame(width: 30, height: 30).glass(interactive: true, ancestorPress: true)";
        for (source, width) in [
            (nested.to_owned(), Some(60.)),
            (nested.replace("60).glass", "60).disabled(true).glass"), None),
            (format!("ZStack {{ if true {{ {child} }}
{child}.disabled(true) }}.onTap {{ }}"), Some(30.)),
            (format!("ZStack {{ ZStack {{ {child} }} }}.onTap {{ }}"), Some(0.)),
            (format!("ZStack {{ {child} }}.disabled(true).onTap {{ }}"), None),
        ] {
            let id = test_page(&source);
            let handle = find::<PageHandle>(id).unwrap();
            {
                let mut guard = handle.lock().unwrap();
                let page = &mut guard.as_mut().unwrap().page;
                let answer = page.glass_press(Point { x: 210., y: 680. }).unwrap();
                let actual = match answer {
                    GlassPress::Glass(at) => Some(page.control_frame(at).unwrap().width),
                    GlassPress::Outside(_) => Some(0.),
                    GlassPress::Nobody => None,
                };
                assert_eq!(actual, width, "{source}");
            }
            assert!(crate::free(id));
        }
    }

    #[test]
    fn native_editor_hover_keeps_the_page_cursor_and_platform_press() {
        use loom_runtime::controls::page::PointerRoute;
        let id = test_page(r#"state q = ""
SearchField("Search", text: $q).fillWidth().fillHeight()"#);
        let handle = find::<PageHandle>(id).unwrap();
        {
            let mut guard = handle.lock().unwrap();
            let page = &mut guard.as_mut().unwrap().page;
            let inside = Point { x: 10., y: 10. };
            assert!(page.pointer_route(inside, false).unwrap() == PointerRoute::Page);
            assert_eq!(page.cursor_at(inside, true).unwrap(), Some("iBeam"));
            assert!(page.pointer_route(inside, true).unwrap() == PointerRoute::Platform);
        }
        assert!(crate::free(id));
    }

    #[test]
    fn page_hover_follows_depth_order_and_source_order_on_ties() {
        use loom_runtime::controls::page::PointerRoute;
        for (z, expected) in [(1, "pointingHand"), (0, "resizeLeftRight")] {
            let id = test_page(&format!(r#"meta hitTestDepthContainer = "root"
ZStack {{
    Rect().fillWidth().fillHeight().cursor("pointingHand").zIndex({z})
    Rect().fillWidth().fillHeight().cursor("resizeLeftRight")
}}.fillWidth().fillHeight().id("root")"#));
            let handle = find::<PageHandle>(id).unwrap();
            {
                let mut guard = handle.lock().unwrap();
                let page = &mut guard.as_mut().unwrap().page;
                let inside = Point { x: 10., y: 10. };
                assert!(page.pointer_route(inside, false).unwrap() == PointerRoute::Page);
                assert_eq!(page.cursor_at(inside, true).unwrap(), Some(expected));
            }
            assert!(crate::free(id));
        }
    }

    #[test]
    fn token_time_and_code_fields_share_the_hosted_editor_order_and_locals() {
        let id = test_page(r#"state q = ""
VStack {
    SearchField("Search", text: $q)
    for label in ["A", "B"] key label { TokenField(label, text: $q, tokens: []).frame(width: 180) }
    TextField("Plain", text: $q)
    TimePicker(time: ["hours": 12, "minutes": 5, "seconds": nil])
    CodeField(count: 5).secretField("auth")
    KeyEntry(text: "a", selection: 1)
}"#);
        let handle = find::<PageHandle>(id).unwrap();
        let mut order = Vec::new();
        let mut tokens = Vec::new();
        {
            let guard = handle.lock().unwrap();
            let session = guard.as_ref().unwrap().page.snapshot().unwrap().session;
            for (index, item) in session.instances().iter().enumerate() {
                if matches!(Kind::from_code(item.kind), Some(Kind::TextField | Kind::SearchField | Kind::TokenField | Kind::TimePicker | Kind::CodeField | Kind::KeyEntry)) {
                    order.extend_from_slice(&item.identity.0.to_le_bytes());
                }
                if item.kind == Kind::TokenField as u8 {
                    tokens.push((index, item.node.0));
                }
            }
        }
        assert_eq!(tokens.len(), 2);
        assert_eq!(query(id, &[Input::Text("fieldOrder")]).unwrap(), order);
        for (index, node) in tokens {
            let field = query(id, &[Input::Text("field"), Input::Int(index as i64)]).unwrap();
            assert_eq!(field[..4], node.to_le_bytes());
            assert_ne!(field[4..8], [0; 4]);
        }
        assert!(crate::free(id));
    }

    #[test]
    fn a_field_is_busy_with_everything_around_it() {
        let id = test_page(r#"VStack {
            VStack { CodeField(count: 4) }.busy(true)
            KeyEntry(text: "1").busy(true)
            VStack { TimePicker(time: 600) }.busy(false)
        }"#);
        let order = query(id, &[Input::Text("fieldOrder")]).unwrap();
        let busy = |field| query(id, &[Input::Text("isBusy"), Input::Int(field)]);
        let fields: Vec<_> = order.chunks(8).map(|field| busy(i64::from_le_bytes(field.try_into().unwrap())).unwrap()).collect();
        assert_eq!(fields, [[1], [1], [0]]);
        assert!(busy(-1).is_none());
        assert!(crate::free(id));
    }

    #[test]
    fn the_rows_of_a_record_share_one_copy_of_it_in_the_tree() {
        let items = (0..200).map(|i| format!(r#"["id": "{i}", "width": {i}]"#)).collect::<Vec<_>>().join(", ");
        let id = test_page(&format!(r#"state groups = [["id": "a", "mark": "shared group", "items": [{items}]]]
VStack {{
    for group in groups key group.id {{
        for item in group.items key item.id {{ ZStack {{ Rect().frame(width: item.width, height: 2) }} }}
    }}
}}"#));
        let tree = query(id, &[Input::Text("elements"), Input::Null]).unwrap();
        assert_eq!(tree.windows(12).filter(|part| part == b"shared group").count(), 2, "once in the list and once for all of its rows");
        assert!(crate::free(id));
    }

    #[test]
    fn inspect_page_walks_in_display_order_and_resumes_after_the_limit() {
        let id = test_page(r#"VStack {
            Rect().frame(height: 10).id("first")
            VStack { Rect().frame(height: 12).id("absent") }.hidden(true)
            Rect().frame(height: 14).id("second")
        }.id("top")"#);
        let inspect = |skip, limit, details| query(id, &[Input::Text("inspect"), Input::Int(skip), Input::Int(limit), Input::Bool(details)]).unwrap();
        let first = inspect(0, 2, false);
        let next = i64::from(u32::from_le_bytes(first[..4].try_into().unwrap()));
        let has = |packet: &[u8], text: &str| packet.windows(text.len()).any(|part| part == text.as_bytes());
        assert_eq!(next, 2);
        assert!(has(&first, "top") && has(&first, "first") && !has(&first, "second"));
        let last = inspect(next, 32, false);
        assert_eq!(&last[..4], &[0; 4]);
        assert!(has(&last, "second") && !has(&last, "first") && !has(&last, "absent"));
        assert!(has(&inspect(0, 32, true), "absent"));
        assert!(crate::free(id));
    }

    #[test]
    fn a_spoken_row_survives_layout_without_retaining_its_neighbors() {
        let items = (0..80).map(|i| format!("row-{i}")).collect::<Vec<_>>();
        let source = r#"ScrollView {
    List(spacing: 0) {
        for item in items key item { Rect().frame(height: 40).fillWidth().id(item) }
    }
}.frame(width: 180, height: 100)"#;
        let id = test_page(&format!("state items = {items:?}\n{source}"));
        let built = |name| query(id, &[Input::Text("lentRow"), Input::Text(name)]).is_some();
        assert!(!built("row-70"));
        assert!(query(id, &[Input::Text("keepSpokenRow"), Input::Text("row-70")]).is_some());
        let handle = find::<PageHandle>(id).unwrap();
        for dark in [false, true, false] {
            {
                let mut guard = handle.lock().unwrap();
                let live = guard.as_mut().unwrap();
                let surface = super::super::Surface { dark, ..live.surface };
                super::super::perform(live, surface, &[], &[], super::super::Output::Advance).unwrap();
            }
            assert!(built("row-0") && built("row-70"));
            assert!(!built("row-69") && !built("row-71"));
        }
        assert!(crate::free(id));
    }

    #[test]
    fn rendered_rows_skip_empty_branches_before_the_first_view() {
        let id = test_page(r#"state showPrefix = false
state items = ["row-1", "row-2"]
ScrollView {
    List(spacing: 0) {
        for item in items key item {
            if showPrefix { Rect().frame(height: 10).fillWidth() }
            HStack { Rect() }.frame(height: 50).fillWidth().id(item)
        }
    }
}.fillWidth().fillHeight()"#);
        let handle = find::<PageHandle>(id).unwrap();
        for dark in [false, true] {
            {
                let mut guard = handle.lock().unwrap();
                let live = guard.as_mut().unwrap();
                let surface = super::super::Surface { dark, viewport: super::super::Size { width: 300., height: 120. }, ..live.surface };
                super::super::perform(live, surface, &[], &[], super::super::Output::Advance).unwrap();
            }
            let rows = query(id, &[Input::Text("renderedRows")]).unwrap();
            for key in ["row-1", "row-2"] {
                let frame = query(id, &[Input::Text("rect"), Input::Text(key), Input::Bool(true)]).unwrap();
                assert!(rows.windows(frame.len()).any(|part| part == frame));
                let layer = query(id, &[Input::Text("namedLayer"), Input::Text(key)]).unwrap();
                let identity = i64::from_le_bytes(layer[..8].try_into().unwrap());
                assert_eq!(query(id, &[Input::Text("rect"), Input::Int(identity)]).unwrap(), frame);
                let node = u32::from_le_bytes(layer[8..12].try_into().unwrap());
                let ordinal = u32::from_le_bytes(layer[12..16].try_into().unwrap());
                assert_eq!(query(id, &[Input::Text("rect"), Input::Int(node.into()), Input::Int(ordinal.into())]).unwrap(), frame);
            }
        }
        assert!(crate::free(id));
    }

    #[test]
    fn backing_uses_media_identities_only_from_the_requested_branch() {
        let id = test_page(r#"VStack {
            HStack { Media("one").id("inside") }.id("row")
            Media("two").id("outside")
        }"#);
        let named = |key| query(id, &[Input::Text("namedLayer"), Input::Text(key)]).unwrap();
        let slots = |key| query(id, &[Input::Text("mediaInside"), Input::Text(key)]).unwrap();
        assert_eq!(slots("row"), named("inside")[..8]);
        assert_eq!(slots("outside"), named("outside")[..8]);
        let layer = named("inside");
        let address = layer[8..].chunks_exact(4).map(|v| Input::Int(i64::from(u32::from_le_bytes(v.try_into().unwrap())))).collect::<Vec<_>>();
        assert_eq!(query(id, &[Input::Text("mediaInside"), Input::List(&address)]).unwrap(), slots("row"));
        assert!(crate::free(id));
    }

    #[test]
    fn playback_follows_the_containing_row_not_the_media_or_another_row() {
        let id = test_page(r#"VStack(spacing: 0) {
            ZStack { Media("one").frame(width: 10, height: 10).id("a") }.frame(height: 40).id("row")
            ZStack { Media("two").frame(width: 10, height: 10).id("b") }.frame(height: 40).id("row")
        }"#);
        let key = |name| {
            let bytes = query(id, &[Input::Text("namedLayer"), Input::Text(name)]).unwrap();
            i64::from_le_bytes(bytes[..8].try_into().unwrap())
        };
        let (a, b) = (key("a"), key("b"));
        let keys = [Input::List(&[Input::Int(a), Input::Text("row")]), Input::List(&[Input::Int(b), Input::Text("row")])];
        let frame = query(id, &[Input::Text("rect"), Input::Text("a"), Input::Bool(true)]).unwrap();
        let top = f64::from_le_bytes(frame[8..16].try_into().unwrap()) - 15.;
        let visible = |y| query(id, &[Input::Text("visiblePlayback"), Input::List(&keys), Input::Int(0), Input::Double(y), Input::Int(1000), Input::Int(1), Input::Int(0), Input::Int(0)]).unwrap();
        assert_eq!(visible(top + 39.), a.to_le_bytes());
        assert_eq!(visible(top + 40.), b.to_le_bytes());
        assert!(visible(top + 80.).is_empty());
        assert!(crate::free(id));
    }

    #[test]
    fn playback_tracks_the_visible_edge_when_a_host_moves_a_pin() {
        let id = test_page(r#"VStack {
            ZStack { Media("video").frame(width: 10, height: 10).id("movie") }.frame(height: 40).id("pin")
        }"#);
        let key = |name| {
            let bytes = query(id, &[Input::Text("namedLayer"), Input::Text(name)]).unwrap();
            i64::from_le_bytes(bytes[..8].try_into().unwrap())
        };
        let (pin, movie) = (key("pin"), key("movie"));
        let viewport = query(id, &[Input::Text("rect"), Input::Text("pin"), Input::Bool(true)]).unwrap();
        let y = f64::from_le_bytes(viewport[8..16].try_into().unwrap());
        let players = [Input::List(&[Input::Int(movie), Input::Text("pin")])];
        let visible = || query(id, &[Input::Text("visiblePlayback"), Input::List(&players), Input::Int(0), Input::Double(y), Input::Int(1000), Input::Int(40), Input::Int(0), Input::Int(0)]).unwrap();
        assert_eq!(visible(), movie.to_le_bytes());
        for shift in [40, 39, -40, -39] {
            let entry = [Input::Int(pin), Input::Int(shift)];
            query(id, &[Input::Text("positionPins"), Input::List(&[Input::List(&entry)])]).unwrap();
            assert_eq!(visible().is_empty(), shift.abs() == 40);
        }
        query(id, &[Input::Text("positionPins"), Input::List(&[])]).unwrap();
        assert_eq!(visible(), movie.to_le_bytes());
        assert!(crate::free(id));
    }

    #[test]
    fn secure_hosts_expose_only_control_labels_and_no_values() {
        let id = test_page(r#"state word = "hidden entry"
        VStack {
            Rect().frame(width: 100, height: 20).accessibilityLabel("Volume").accessibilityValue("hidden value").onTap { emit("choose") }
            TextField("Password", text: $word).frame(width: 100, height: 20)
        }"#);
        let bytes = query(id, &[Input::Text("protectedAccess"), Input::Int(0), Input::Int(0), Input::Int(420), Input::Int(1360)]).unwrap();
        assert!(crate::free(id));
        assert!(bytes.windows(8).any(|part| part == b"Password"));
        assert!(bytes.windows(6).any(|part| part == b"Volume"));
        assert!(!bytes.windows(6).any(|part| part == b"hidden"));
        assert_eq!(bytes.len(), 12 + u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize);
    }

    #[test]
    fn shader_texture_checks_the_named_layer_and_its_branch() {
        let id = test_page(r#"VStack {
            Rect().frame(width: 8, height: 8).id("art")
            ZStack { Rect().id("hidden") }.hidden(true)
            ZStack { Rect().preventsCapture() }.id("protected")
            ZStack { TextField("Password").secretField("pin") }.id("secret")
            ZStack { Rect().id("reader") }.id("around")
        }"#);
        let allowed = |source, consumer| {
            query(id, &[Input::Text("textureSource"), Input::Text(source), Input::Text(consumer)]) == Some(vec![0])
        };
        assert!(allowed("art", "reader"));
        assert!(allowed("art", ""));
        for source in ["missing", "hidden", "protected", "secret", "reader", "around"] {
            assert!(!allowed(source, "reader"), "{source}");
        }
        assert!(!allowed("reader", "around"));
        assert!(!allowed("art", "unknown"));
        assert!(crate::free(id));
    }

    #[test]
    fn presentation_uses_the_mounted_occurrence_and_its_local_point() {
        use Input::{Int, Text};
        let id = test_page(r#"HStack(spacing: 0) {
            Rect().fill(.accent).frame(width: 60, height: 60).id("plain")
            Rect().fill(.accent).frame(width: 60, height: 60).id("raised").aboveNatives()
        }"#);
        let key = |name| {
            let bytes = query(id, &[Text("lentRow"), Text(name)]).unwrap();
            i64::from_le_bytes(bytes[..8].try_into().unwrap())
        };
        let hit = |owner, x| query(id, &[Text("presentation"), Int(owner), Int(x), Int(10)]);
        let (plain, raised) = (key("plain"), key("raised"));
        assert_eq!(hit(plain, 10).unwrap()[8], 0);
        assert_eq!(hit(raised, 10).unwrap()[8], 1);
        assert_eq!(hit(raised, 70).unwrap()[8], 0);
        assert_eq!(hit(-1, 10), None);
        assert!(crate::free(id));
    }

    #[test]
    fn named_surfaces_follow_clips_and_exclude_hidden_or_protected_layers() {
        let id = test_page(r#"ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Rect().frame(width: 30, height: 30).background(.accent).offset(x: 20).id("photo")
                Rect().frame(width: 8, height: 8).id("badge")
            }.frame(width: 40, height: 40).clip().id("row")
            ZStack { Rect().id("hidden") }.opacity(0)
            ZStack { Rect().preventsCapture() }.id("private")
        }"#);
        let surface = |name| query(id, &[Input::Text("surface"), Input::Text(name)]);
        let photo = surface("photo").unwrap();
        let layer = query(id, &[Input::Text("namedLayer"), Input::Text("photo")]).unwrap();
        assert_eq!(photo[..8], layer[..8]);
        assert_eq!(f64::from_le_bytes(photo[24..32].try_into().unwrap()), 30.);
        assert_eq!(f64::from_le_bytes(photo[56..64].try_into().unwrap()), 20.);
        for key in ["absent", "hidden", "private"] { assert!(surface(key).is_none(), "{key}"); }
        let names = query(id, &[Input::Text("namedParts"), Input::Text("row")]).unwrap();
        assert!(names.windows(5).any(|part| part == b"badge"));
        assert!(!names.windows(7).any(|part| part == b"private"));
        assert!(crate::free(id));
    }

    #[test]
    fn lent_children_are_scoped_to_the_live_parent() {
        let id = test_page(r#"VStack {
            VStack { Rect().frame(height: 10).id("label") }.id("first")
            VStack { Rect().frame(height: 20).id("label") }.id("last")
        }"#);
        let named = |key| query(id, &[Input::Text("lentRow"), Input::Text(key)]).unwrap();
        let identity = |key| i64::from_le_bytes(named(key)[..8].try_into().unwrap());
        let within = |key, parent| query(id, &[Input::Text("lentRow"), Input::Text(key), Input::Int(parent)]);
        let first = identity("first");
        let last = identity("last");
        assert_eq!(within("label", first).unwrap(), named("label"));
        assert_ne!(&within("label", last).unwrap()[..8], &named("label")[..8]);
        assert_eq!(within("last", last).unwrap(), named("last"));
        assert!(within("first", last).is_none());
        assert!(within("label", -1).is_none());
        assert!(crate::free(id));
    }

    #[test]
    fn named_frames_follow_control_and_parent_availability() {
        use loom_runtime::{model::SlotId, session::Event};
        let id = test_page(r#"state locked = true
VStack { Rect().frame(width: 40, height: 30).id("row").disabled(locked) }.disabled(!locked)"#);
        let handle = find::<PageHandle>(id).unwrap();
        for dark in [false, true] {
            for locked in [false, true] {
                {
                    let mut guard = handle.lock().unwrap();
                    let live = guard.as_mut().unwrap();
                    let surface = super::super::Surface { dark, ..live.surface };
                    let change = Event::Set(SlotId(0), Input::Bool(locked));
                    super::super::perform(live, surface, &[change], &[], super::super::Output::Advance).unwrap();
                }
                let row = query(id, &[Input::Text("lentRow"), Input::Text("row")]).unwrap();
                let path = &row[53..];
                assert_eq!(path[5] & 8 != 0, locked);
                assert_eq!(path[42 + 5] & 8 != 0, !locked);
            }
        }
        assert!(crate::free(id));
    }

    #[test]
    fn named_queries_follow_display_geometry_and_visibility() {
        let id = test_page(r#"ZStack {
            Rect().frame(width: 60, height: 20).id("child")
            Rect().frame(width: 10, height: 10).hidden(true).id("hidden")
        }.scale(0.5)"#);
        let handle = find::<PageHandle>(id).unwrap();
        for dark in [false, true] {
            {
                let mut guard = handle.lock().unwrap();
                let live = guard.as_mut().unwrap();
                let surface = super::super::Surface { dark, ..live.surface };
                super::super::perform(live, surface, &[], &[], super::super::Output::Advance).unwrap();
            }
            let rect = |name| query(id, &[Input::Text("rect"), Input::Text(name), Input::Bool(true)]);
            let frame = rect("child").unwrap();
            let lend = |name| query(id, &[Input::Text("lentRow"), Input::Text(name)]);
            let target = lend("child").unwrap();
            assert_eq!(&target[17..49], frame.as_slice());
            assert_eq!(target[16] & 4, 4);
            let path = u32::from_le_bytes(target[49..53].try_into().unwrap());
            assert!(path >= 2 * 42);
            assert_eq!(f64::from_le_bytes(target[79..87].try_into().unwrap()), 60.);
            assert_eq!(f64::from_le_bytes(target[87..95].try_into().unwrap()), 20.);
            assert!(lend("unknown").is_none());
            assert_eq!(f64::from_le_bytes(frame[16..24].try_into().unwrap()), 30.);
            assert_eq!(f64::from_le_bytes(frame[24..32].try_into().unwrap()), 10.);
            assert!(rect("hidden").is_none());
            assert!(rect("absent").is_none());
            assert_eq!(query(id, &[Input::Text("namedLayer"), Input::Text("child")]).unwrap().len(), 16);
        }
        assert!(crate::free(id));
    }

    #[test]
    fn first_editor_uses_tab_order_after_a_control_even_with_equal_field_names() {
        use Input::{Bool, Int, Null, Text};
        let id = test_page(r#"state draft = ""
            VStack {
                for i in range(3) key i {
                    TextField("Field", text: $draft).frame(width: 120, height: 24).disabled(i == 1).id("same")
                    if i == 0 { Rect().frame(width: 80, height: 20).onTap { emit("pick") } }
                }
            }"#);
        let stop = |direction, from| {
            let row = query(id, &[Text("tabStop"), direction, from]).unwrap();
            i64::from_le_bytes(row[12..20].try_into().unwrap())
        };
        let first = stop(Text("editor"), Null);
        let button = stop(Bool(true), Int(first));
        let second = stop(Text("editor"), Int(button));
        assert_ne!(first, second);
        assert_eq!(stop(Bool(true), Int(button)), second);
        assert_eq!(stop(Bool(false), Int(second)), button);
        assert_eq!(stop(Bool(false), Int(button)), first);
        assert_eq!(stop(Text("editor"), Int(second)), first);
        assert!(crate::free(id));
    }

    #[test]
    fn focused_arrows_precede_shortcuts_without_following_a_replacement() {
        use crate::page::{Event, Output, SlotId, perform};
        use Input::{Bool, Int, Null, Text};
        let id = test_page(r#"state rows = [1, 2, 3]
            state choice = 0
            VStack {
                for i in rows key i {
                    Segments(titles: ["One", "Two"], binding: $choice).frame(width: 120, height: 32).disabled(i == 2).id("same")
                }
            }"#);
        let tab = |forward, from| {
            let row = query(id, &[Text("tabStop"), Bool(forward), from]).unwrap();
            i64::from_le_bytes(row[12..20].try_into().unwrap())
        };
        let route = |who, key| query(id, &[Text("focusRoute"), Int(who), Text(key)]);
        let first = tab(true, Null);
        let last = tab(true, Int(first));
        assert_ne!(first, last);
        assert_eq!(tab(false, Int(last)), first);
        assert_eq!(route(first, "right"), Some(vec![1]));
        assert_eq!(route(last, "up"), Some(vec![0]));
        let handle = find::<PageHandle>(id).unwrap();
        {
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            let mut surface = live.surface;
            surface.viewport.width += 40.;
            perform(live, surface, &[Event::Set(SlotId(0), Input::List(&[Int(4), Int(2), Int(3)]))], &[], Output::Advance).unwrap();
        }
        assert_eq!(route(first, "right"), None);
        assert_eq!(route(last, "escape"), Some(vec![1]));
        assert_ne!(tab(true, Null), first);
        assert!(crate::free(id));
    }

    #[test]
    fn repeated_tab_stops_do_not_follow_a_removed_or_disabled_occurrence() {
        use crate::page::{Event, Output, SlotId, perform};
        use Input::{Text, Bool, Int, Null};
        let id = test_page(r#"state shown = true
            state locked = false
            state draft = ""
            VStack {
                for i in range(2) key i {
                    if shown || i == 1 { TextField("Message", text: $draft).frame(width: 120, height: 28).disabled(locked).id("same") }
                    Rect().frame(width: 60, height: 8).disabled(true).onTap { emit("disabled") }
                }
            }"#);
        let tab = |forward, from| {
            let row = query(id, &[Text("tabStop"), Bool(forward), from])?;
            Some(i64::from_le_bytes(row.get(12..20)?.try_into().ok()?))
        };
        let ring = |target| query(id, &[Text("tabRing"), target]).unwrap();
        let first = tab(true, Null).unwrap();
        let second = tab(true, Int(first)).unwrap();
        assert_ne!(first, second);
        assert_eq!(tab(false, Int(second)), Some(first));
        let handle = find::<PageHandle>(id).unwrap();
        let change = |slot, value| {
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            let mut surface = live.surface;
            surface.viewport.width += 40.;
            perform(live, surface, &[Event::Set(SlotId(slot), Bool(value))], &[], Output::Advance).unwrap();
        };
        change(0, false);
        assert_eq!(ring(Int(first)), u32::MAX.to_le_bytes());
        assert_eq!(tab(true, Int(first)), None);
        assert_eq!(tab(true, Null), Some(second));
        change(1, true);
        assert_eq!(ring(Int(second)), u32::MAX.to_le_bytes());
        assert_eq!(tab(false, Null), None);
        assert!(crate::free(id));
    }

    #[test]
    fn tab_queries_follow_the_swift_focus_recording_until_activation() {
        use crate::page::{Event, Output, Size, SlotId, Surface, perform};

        let recording = include_str!("../../../runtime/tests/fixtures/focus-keys.txt");
        let (document, cases) = recording.split_once("\ncase ").unwrap();
        let mut checked = 0;
        for case in cases.split("\ncase ") {
            let (name, steps) = case.split_once('\n').unwrap();
            let id = host::tests::hosted(document.trim_end(), 0);
            let handle = find::<PageHandle>(id).unwrap();
            let viewport = Size { width: 400., height: 400. };
            let mut surface = Surface { viewport, reduces_motion: true, ..Surface::default() };
            let advance = |surface, events: &[Event<'_>]| {
                let mut guard = handle.lock().unwrap();
                perform(guard.as_mut().unwrap(), surface, events, &[], Output::Advance).unwrap();
            };
            advance(surface, &[]);
            let mut from = Input::Null;
            for line in steps.lines() {
                let (step, expected) = line.split_once(" | ").unwrap();
                surface.now += 1.;
                let mut stop = None;
                match step.split(' ').collect::<Vec<_>>()[..] {
                    ["key", "space" | "return" | "enter"] => break,
                    ["key", key @ ("tab" | "shift+tab")] => {
                        let reply = query(id, &[Input::Text("tabStop"), Input::Bool(key == "tab"), from]).unwrap();
                        assert_eq!(reply.len(), 20, "{name}: {step}");
                        let word = |bytes: &[u8]| u32::from_le_bytes(bytes.try_into().unwrap());
                        let (node, key) = (word(&reply[4..8]), word(&reply[..4]));
                        let guard = handle.lock().unwrap();
                        let page = &guard.as_ref().unwrap().page;
                        let at = word(&reply[8..12]);
                        assert_eq!(resolve(page, node.into(), key.into()), Some(at), "{name}: {step}");
                        stop = Some(at);
                        from = Input::Int(i64::from_le_bytes(reply[12..20].try_into().unwrap()));
                    }
                    ["width", width] => {
                        surface.viewport.width = width.parse().unwrap();
                        advance(surface, &[]);
                    }
                    ["set", slot, value] => {
                        let index = {
                            let guard = handle.lock().unwrap();
                            let session = guard.as_ref().unwrap().page.snapshot().unwrap().session;
                            session.document().slots.iter().position(|s| session.values().string(s.name) == Ok(slot)).unwrap()
                        };
                        let value = value.parse().map_or_else(|_| Input::Bool(value.parse().unwrap()), Input::Int);
                        advance(surface, &[Event::Set(SlotId(index as u32), value)]);
                    }
                    _ => panic!("{step}"),
                }
                let mut actual = "- | -".to_owned();
                if let Input::Int(_) = from {
                    let reply = query(id, &[Input::Text("tabRing"), from]).unwrap();
                    let at = u32::from_le_bytes(reply[..4].try_into().unwrap());
                    if let Some(stop) = stop { assert_eq!(stop, at, "{name}: {step}"); }
                    if at == u32::MAX {
                        from = Input::Null;
                    } else {
                        assert_eq!(reply.len(), 44, "{name}: {step}");
                        let guard = handle.lock().unwrap();
                        let shown = guard.as_ref().unwrap().page.snapshot().unwrap();
                        let target = shown.layout.id(shown.session, shown.layout.element(at as usize).unwrap());
                        let side = |bytes: &[u8]| format!("{:?}", f64::from_le_bytes(bytes.try_into().unwrap()));
                        let frame = reply[4..36].chunks_exact(8).map(side).collect::<Vec<_>>().join(" ");
                        actual = format!("{target} | {frame}");
                    }
                }
                assert_eq!(actual, expected.strip_suffix(" | -").unwrap(), "{name}: {step}");
                checked += 1;
            }
            assert!(crate::free(id));
        }
        assert_eq!(checked, 151);
    }

    #[test]
    fn a_tab_stop_on_another_page_loses_the_focus_ring() {
        let id = test_page(r#"state p = 1
Pager(selection: $p) {
    VStack { Rect().frame(width: 80, height: 40).onTap {}.id("first") }
    VStack { Rect().frame(width: 80, height: 40).onTap {}.id("second") }
}"#);
        let handle = find::<PageHandle>(id).unwrap();
        for (name, visible) in [("first", false), ("second", true)] {
            let (at, identity) = {
                let guard = handle.lock().unwrap();
                let page = &guard.as_ref().unwrap().page;
                let at = page.named_instance(name).unwrap();
                (at, page.snapshot().unwrap().session.instances()[at as usize].identity.0)
            };
            let reply = query(id, &[Input::Text("tabRing"), Input::Int(identity as i64)]).unwrap();
            assert_eq!(u32::from_le_bytes(reply[..4].try_into().unwrap()), if visible { at } else { u32::MAX });
        }
        assert!(crate::free(id));
    }

    #[test]
    fn only_the_selected_fitting_alternative_requests_more_rows() {
        for (width, expected) in [(1, "wide"), (10000, "narrow")] {
            let id = test_page(&format!(r#"ViewThatFits {{
    ScrollView {{ Rect().frame(height: 20) }}.frame(width: {width}).loadMore(id: "wide")
    ScrollView {{ Rect().frame(height: 20) }}.loadMore(id: "narrow")
}}"#));
            let handle = find::<PageHandle>(id).unwrap();
            let mut guard = handle.lock().unwrap();
            let page = &mut guard.as_mut().unwrap().page;
            assert_eq!(page.host_load_more().unwrap(), [expected]);
            assert!(page.host_load_more().unwrap().is_empty());
            assert!(crate::free(id));
        }
    }

    #[test]
    fn the_tab_ring_follows_the_drawn_frame_of_a_moved_view() {
        let id = test_page(r#"Rect().frame(width: 80, height: 40).onTap {}.offset(x: 30, y: 50).id("moved")"#);
        let handle = find::<PageHandle>(id).unwrap();
        let (identity, frame) = {
            let mut guard = handle.lock().unwrap();
            let page = &mut guard.as_mut().unwrap().page;
            let at = page.named_instance("moved").unwrap();
            let frame = page.inspected_frame(at).unwrap();
            (page.snapshot().unwrap().session.instances()[at as usize].identity.0, frame)
        };
        let reply = query(id, &[Input::Text("tabRing"), Input::Int(identity as i64)]).unwrap();
        let shown: Vec<f64> = reply[4..36].chunks_exact(8).map(|bytes| f64::from_le_bytes(bytes.try_into().unwrap())).collect();
        assert_eq!(shown, [frame.x - 3., frame.y - 3., frame.width + 6., frame.height + 6.]);
        assert!(crate::free(id));
    }

    #[test]
    fn keyboard_scroll_follows_the_selected_page_even_when_the_other_list_is_measured() {
        let id = test_page(r#"state p = 1
Pager(selection: $p) {
    ScrollView { Rect().frame(height: 2000) }.id("first")
    ZStack { ScrollView { Rect().frame(height: 2000) }.id("second") }
}"#);
        let handle = find::<PageHandle>(id).unwrap();
        {
            let mut guard = handle.lock().unwrap();
            let page = &mut guard.as_mut().unwrap().page;
            let selected = page.named_instance("second");
            assert!(selected.is_some());
            assert_eq!(page.wheel_hit(None, false, false, None).unwrap(), selected);
            assert_eq!(page.wheel_hit(None, true, false, None).unwrap(), None);
        }
        assert!(crate::free(id));
    }

    #[test]
    fn dragging_back_to_the_selected_page_does_not_start_a_release_slide() {
        let doc = super::super::motion_tests::test_document(r#"state selected = 0
Pager(selection: $selected) { Rect(); Rect() }.id("pager")"#);
        let id = super::super::host::tests::hosted_document(&doc, 0);
        let handle = find::<PageHandle>(id).unwrap();
        let instance = handle.lock().unwrap().as_ref().unwrap().page.named_instance("pager").unwrap();
        let step = |scrolls: &[loom_runtime::page::Scroll]| {
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            super::super::perform(live, live.surface, &[], scrolls, super::super::Output::Advance).unwrap();
            let snapshot = live.page.snapshot().unwrap();
            let x = snapshot.layout.layout.tree.offset(snapshot.layout.element(instance as usize).unwrap()).x;
            drop(guard);
            let state = query(id, &[Input::Text("pagerState"), Input::Int(instance.into())]).unwrap();
            let kept = i32::from_le_bytes(state[8..12].try_into().unwrap()) - 1;
            let slide = state.get(12..20).map(|bytes| f64::from_le_bytes(bytes.try_into().unwrap()));
            (x, kept, slide)
        };
        let drag = loom_runtime::page::Scroll { instance, distance: 120. };
        assert_eq!(step(&[drag]), (120., 1, None));
        assert_eq!(query(id, &[Input::Text("restPager"), Input::Int(instance.into())]), Some(vec![1]));
        assert_eq!(step(&[]), (0., -1, None));
        assert_eq!(step(&[drag]), (120., 1, None));
        assert_eq!(step(&[loom_runtime::page::Scroll { instance, distance: -120. }]), (120., 1, Some(120.)));
        assert!(crate::free(id));
    }

    #[test]
    fn hosted_pager_defers_the_neighbour_until_the_first_drag_step() {
        let doc = super::super::motion_tests::test_document(r#"state selected = 0
Pager(selection: $selected) {
    Rect().id("first")
    ZStack { ScrollView { Rect().frame(height: 800) }.id("inner") }.id("next")
    Rect().id("last")
}.id("pager")"#);
        let id = super::super::host::tests::hosted_document(&doc, 0);
        let handle = find::<PageHandle>(id).unwrap();
        let height = || {
            let mut guard = handle.lock().unwrap();
            let page = &mut guard.as_mut().unwrap().page;
            let at = page.named_instance("inner").unwrap();
            let snapshot = page.snapshot().unwrap();
            snapshot.layout.layout.tree.content(snapshot.layout.element(at as usize).unwrap()).height
        };
        assert_eq!(height(), 0.);
        let instance = handle.lock().unwrap().as_ref().unwrap().page.named_instance("pager").unwrap();
        let selection = || {
            let bytes = query(id, &[Input::Text("pagerLayout"), Input::Int(instance.into())]).unwrap();
            let index = |at: usize| i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) - 1;
            (index(9), index(13))
        };
        assert_eq!(selection(), (0, -1));
        let keep = |index| query(id, &[Input::Text("keepPage"), Input::Int(instance.into()), Input::Int(index)]);
        assert!(keep(3).is_none());
        assert!(keep(-2).is_none());
        assert_eq!(keep(1), Some(vec![1]));
        let step = |distance| {
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            let scroll = loom_runtime::page::Scroll { instance, distance };
            super::super::perform(live, live.surface, &[], if distance == 0. { &[] } else { std::slice::from_ref(&scroll) }, super::super::Output::Advance).unwrap();
            let snapshot = live.page.snapshot().unwrap();
            let e = snapshot.layout.element(instance as usize).unwrap();
            let tree = &snapshot.layout.layout.tree;
            (tree.offset(e).x, tree.scroll(e).unwrap().pager_keep)
        };
        assert_eq!(step(0.), (0., 1));
        assert_eq!(selection(), (0, 1));
        assert_eq!(height(), 800.);
        assert_eq!(step(90.), (90., 1));
        assert!(crate::free(id));
    }

    #[test]
    fn opening_frames_require_the_editor_to_be_outside_the_virtual_rows() {
        let id = test_page(r#"state query = ""
ScrollView { List { for i in range(100) key i { SearchField("Name", text: $query).frame(height: 32) }.rowHeight(32) } }"#);
        assert!(query(id, &[Input::Text("openingFrames")]).is_none());
        assert!(crate::free(id));
    }

    #[test]
    fn host_frames_keep_scroll_geometry_realized_row_indices_and_following_siblings() {
        let id = test_page("VStack { ScrollView { List { for i in range(200) key i { Rect().frame(height: 30) } } }.frame(height: 90)\nRect().frame(width: 20, height: 10) }");
        let bytes = query(id, &[Input::Text("hostFrames")]).unwrap();
        let mut frame = bytes.as_slice();
        let mut scrolls = 0;
        let mut lists = 0;
        while !frame.is_empty() {
            let flags = frame[5];
            if frame.len() == 42 {
                assert_eq!(frame[4], 17);
                assert_eq!(f64::from_le_bytes(frame[34..42].try_into().unwrap()), 10.);
            }
            frame = &frame[42..];
            if flags & 4 != 0 {
                scrolls += 1;
                assert!(f64::from_le_bytes(frame[8..16].try_into().unwrap()) > 90.);
                frame = &frame[40..];
            }
            if flags & 8 != 0 {
                lists += 1;
                let number = |offset: usize| u32::from_le_bytes(frame[offset..offset + 4].try_into().unwrap());
                assert_eq!(number(0), 0);
                assert_eq!(number(4), 3);
                assert_eq!(number(8), u32::MAX);
                let count = number(20) as usize;
                assert!((3..200).contains(&count));
                for row in 0..count {
                    assert_eq!(number(24 + row * 4), row as u32);
                }
                frame = &frame[24 + count * 4..];
            }
        }
        assert_eq!((scrolls, lists), (1, 1));
        assert!(crate::free(id));
    }

    #[test]
    fn opening_frames_leave_out_lazy_rows_and_keep_following_siblings() {
        let id = test_page("VStack { ScrollView { List { for i in range(200) key i { Rect().frame(height: 30) } } }.frame(height: 90)\nRect().frame(width: 20, height: 10) }");
        let frames = query(id, &[Input::Text("openingFrames")]).unwrap();
        let records = frames.chunks_exact(42);
        assert!(records.remainder().is_empty());
        let kinds = records.map(|row| row[4]).collect::<Vec<_>>();
        assert_eq!(kinds, [0, 12, 13, 16, 17]);
        let tail = &frames[frames.len() - 16..];
        assert_eq!(f64::from_le_bytes(tail[..8].try_into().unwrap()), 20.0);
        assert_eq!(f64::from_le_bytes(tail[8..].try_into().unwrap()), 10.0);
        assert!(crate::free(id));
    }
}

#[test]
fn resting_pointer_uses_the_presented_row_without_opening_another() {
    use super::{Output, motion_tests, request_scroll, step, with_page_snapshot};
    use loom_runtime::layout::request::{Aim, ScrollRequest};
    let id = motion_tests::test_page(r#"ScrollView {
        List(spacing: 0) {
            for i in range(10000) key i {
                Rect().frame(height: 30).fillWidth().tooltip(str(i)).hoverColor(.red).cursor("pointingHand")
            }
        }
    }.fillWidth().fillHeight().id("feed")"#);
    let read = |y| query(id, &[Input::Text("pointer"), Input::Int(40), Input::Int(y), Input::Bool(true)]).unwrap();
    let visible = || with_page_snapshot(id, |s| {
        let mounted = s.session.instances().iter().map(|i| i.identity.0).collect::<Vec<_>>();
        (s.revision, mounted, s.session.evaluations(), s.session.row_updates())
    }).unwrap();
    let mut last = None;
    for row in [0, 1, 19, 801, 9021] {
        if row != 0 {
            request_scroll(id, ScrollRequest { id: "feed".into(), aim: Aim::Offset(30. * row as f64), animated: false }, None, true).unwrap();
            assert_eq!(step(id, Some(&motion_tests::packet(None, None)), Output::Advance).state, crate::DONE);
        }
        let before = visible();
        assert!(before.1.len() < 200);
        let answer = read(45);
        let identity = u64::from_le_bytes(answer[5..13].try_into().unwrap());
        assert_ne!(last, Some(identity));
        last = Some(identity);
        assert!(before.1.contains(&identity));
        assert_eq!(&answer[5..13], &answer[21..29]);
        assert_eq!(&answer[33..], (row + 1).to_string().as_bytes());
        assert_eq!(u32::from_le_bytes(answer[1..5].try_into().unwrap()), loom_runtime::controls::hover::cursor_kind("pointingHand"));
        assert_eq!(read(45), answer);
        assert_eq!(&read(-1)[5..29], &[255; 24]);
        assert_eq!(visible(), before);
    }
    assert!(crate::free(id));
}

#[test]
fn a_press_keeps_the_next_row_from_lighting_or_showing_a_tip() {
    use super::motion_tests;
    let id = motion_tests::test_page(r#"VStack(spacing: 0) {
        Rect().frame(height: 60).fillWidth().hoverColor(.red).tooltip("new")
        Rect().fillHeight().fillWidth().onTap {}
    }.fillWidth().fillHeight()"#);
    let look = || query(id, &[Input::Text("pointer"), Input::Int(30), Input::Int(20), Input::Bool(false)]).unwrap();
    assert_eq!(&look()[33..], b"new");
    motion_tests::touch(id, 0.1, true);
    let answer = look();
    assert_eq!(answer[0], 0);
    assert_eq!(&answer[5..29], &[255; 24]);
    assert!(answer[33..].is_empty());
    motion_tests::touch(id, 0.2, false);
    assert_eq!(&look()[33..], b"new");
    assert!(crate::free(id));
}

#[test]
fn cursor_uses_text_before_button_and_host_cursor_targets() {
    let id = super::motion_tests::test_page(r#"state hits = 0
Rect().frame(width: 80, height: 40).onTap { hits += 1 }"#);
    let hit = |buttons, hidden, action, link, selectable| {
        query(id, &[Input::Text("cursor"), Input::Int(202), Input::Int(680),
            Input::Bool(buttons), Input::Bool(hidden), action, Input::Bool(link),
            Input::Bool(false), Input::Bool(selectable)]).map(|v| v[4..].to_vec())
    };
    assert!(hit(false, false, Input::Null, false, false).is_none());
    assert_eq!(hit(true, false, Input::Null, false, false).unwrap(), b"pointingHand");
    assert_eq!(hit(true, false, Input::Null, false, true).unwrap(), b"iBeam");
    assert_eq!(hit(true, false, Input::Text("iBeam"), true, true).unwrap(), b"iBeam");
    assert_eq!(hit(true, true, Input::Text("iBeam"), false, true).unwrap(), b"pointingHand");
    assert!(crate::free(id));
}

#[test]
fn text_target_lends_the_hit_label_with_its_padding_and_identity() {
    let document = super::motion_tests::test_document(r#"VStack {
        for item in ["Alpha", "Beta"] key item {
            Text(item).selectable().padding(4).frame(width: 120, height: 32).id(item)
        }
    }"#);
    let hex: String = document.iter().map(|byte| format!("{byte:02x}")).collect();
    let id = host::tests::hosted(&hex, 1);
    let mut ids = Vec::new();
    for name in ["Alpha", "Beta"] {
        let frame = query(id, &[Input::Text("rect"), Input::Text(name), Input::Bool(true)]).unwrap();
        let origin = |at| f64::from_le_bytes(frame[at..at+8].try_into().unwrap()) as i64;
        let hit = query(id, &[Input::Text("textTarget"), Input::Int(origin(0) + 20), Input::Int(origin(8) + 14)]).unwrap();
        assert_eq!(f64::from_le_bytes(hit[0..8].try_into().unwrap()), 16.);
        assert_eq!(f64::from_le_bytes(hit[8..16].try_into().unwrap()), 10.);
        let identity = i64::from_le_bytes(hit[16..24].try_into().unwrap());
        let kept = query(id, &[Input::Text("textTarget"), Input::Int(identity)]).unwrap();
        assert_eq!(&hit[16..], kept.as_slice());
        assert!(kept.windows(name.len()).any(|part| part == name.as_bytes()));
        ids.push(identity);
    }
    assert_ne!(ids[0], ids[1]);
    assert!(query(id, &[Input::Text("textTarget"), Input::Int(-1)]).is_none());
    assert!(crate::free(id));
}

#[test]
fn text_leaf_respects_the_requested_node_and_current_display_name() {
    let document = super::motion_tests::test_document(r#"VStack { Text("alpha").id("first"); Text("beta") }"#);
    let hex: String = document.iter().map(|byte| format!("{byte:02x}")).collect();
    let id = host::tests::hosted(&hex, 1);
    let (first, next) = {
        let handle = find::<PageHandle>(id).unwrap();
        let guard = handle.try_lock().unwrap();
        let snapshot = guard.as_ref().unwrap().page.snapshot().unwrap();
        let mut text = snapshot.session.instances().iter().filter(|i| i.kind == Kind::Text as u8);
        (i64::from(text.next().unwrap().node.0), i64::from(text.next().unwrap().node.0))
    };
    let read = |node, name| query(id, &[Input::Text("textLeaf"), Input::Int(node), Input::Text(name), Input::Int(-1)]);
    assert!(read(first, "first").unwrap().windows(5).any(|s| s == b"alpha"));
    assert!(read(next, "").unwrap().windows(4).any(|s| s == b"beta"));
    assert!(read(next, "first").is_none());
    assert!(read(first, "missing").is_none());
    assert!(crate::free(id));
}

#[test]
fn text_search_reads_visible_instances_with_their_scroll_owner() {
    let document = super::motion_tests::test_document(r#"ScrollView {
    VStack {
        Text("alpha")
        VStack { Text("invisible") }.opacity(0)
        Text("omega")
    }
}"#);
    let hex: String = document.iter().map(|byte| format!("{byte:02x}")).collect();
    let id = host::tests::hosted(&hex, 1);
    let data = query(id, &[Input::Text("findLeaves")]).unwrap();
    assert_eq!(u32::from_le_bytes(data[1..5].try_into().unwrap()), 2);
    assert_ne!(u32::from_le_bytes(data[13..17].try_into().unwrap()), u32::MAX);
    assert!(data.windows(5).any(|word| word == b"alpha"));
    assert!(data.windows(5).any(|word| word == b"omega"));
    assert!(!data.windows(9).any(|word| word == b"invisible"));
    assert!(crate::free(id));
}

struct RowMeasure<'a>(&'a mut super::Hosted);

impl super::TextHost for RowMeasure<'_> {
    fn text(&mut self, _: super::TextItem<'_>, _: f64) -> super::TextAnswer {
        super::TextAnswer { size: super::Size::default(), reusable: false }
    }

    fn image(&mut self, _: &str) -> super::Size { super::Size::default() }

    fn page_text_uses_session(&self) -> bool { true }

    fn page_text(&mut self, item: super::TextItem<'_>, width: f64, session: &super::Session<'_>, _: &[super::EvaluatedProperty], _: loom_runtime::model::Value, line_breaks: Option<bool>) -> super::TextAnswer {
        self.0.text(&item, width, session, line_breaks).unwrap_or_else(|| self.text(item, width))
    }
}

fn list_at(session: &super::Session<'_>, node: u32) -> Option<usize> {
    let mut lists = session.instances().iter().enumerate().filter(|(_, i)| i.node.0 == node && session.lazy_rows(i.identity).is_some());
    let (at, _) = lists.next()?;
    lists.next().is_none().then_some(at)
}

fn search_identity(session: &super::Session<'_>, node: u32) -> Option<super::InstanceId> {
    if session.trust() != super::Trust::App { return None; }
    Some(session.instances()[list_at(session, node)?].identity)
}

fn is_transparent(session: &super::Session<'_>, props: &[loom_runtime::session::EvaluatedProperty]) -> bool {
    props
        .iter()
        .rev()
        .find(|p| p.key == 22 && p.action.is_none())
        .is_some_and(|p| session.values().double(p.value).is_some_and(|v| v <= 0.))
}

fn search_list(snapshot: &loom_runtime::page::Snapshot<'_, '_>, node: u32) -> Option<(u32, super::InstanceId, f64)> {
    let session = snapshot.session;
    let at = list_at(session, node)?;
    let item = &session.instances()[at];
    use loom_runtime::layout::{tree::Kind, style::flag};
    if session.trust() != super::Trust::App || session.instances().get(item.parent? as usize)?.kind != Kind::List as u8 {
        return None;
    }
    let mut ancestor = Some(at as u32);
    while let Some(i) = ancestor {
        let source = session.instances().get(i as usize)?;
        let element = snapshot.layout.element(i as usize)?;
        let tree = &snapshot.layout.layout.tree;
        let inactive = !tree.n(element).kind.transparent()
            && tree.host(element).is_some_and(|pe| tree.n(pe).kind == Kind::Fits && tree.chosen(pe) != element);
        if inactive || tree.is_pager(element) || !tree.is_live(element) || tree.style(element).has(flag::HIDDEN)
            || is_transparent(session, source.properties.slice(session.properties())?) {
            return None;
        }
        ancestor = source.parent;
    }
    let parent = snapshot.layout.element(item.parent? as usize)?;
    let width = snapshot.layout.layout.tree.n(parent).frame.width;
    (width.is_finite() && width > 0.).then_some((at.try_into().ok()?, item.identity, width))
}

fn search_row(w: &mut Writer, session: &super::Session<'_>, layout: &loom_runtime::layout::page::PageLayout, at: usize) -> Option<()> {
    use loom_runtime::layout::{style::flag, tree::Kind};
    let items = session.instances();
    let row = items.get(at)?;
    w.value(session.values(), row.row_key?, 0)?;
    w.byte(0)?;
    let start = w.0.len();
    w.u32(0)?;
    let tree = &layout.layout.tree;
    let mut visible = vec![true];
    let mut count = 0u32;
    let mut bytes = Vec::new();
    for (i, item) in items.iter().enumerate().skip(at + 1) {
        let Some(parent) = item.parent.and_then(|p| (p as usize).checked_sub(at)) else { break };
        let element = layout.element(i)?;
        let props = item.properties.slice(session.properties())?;
        let chosen = tree.n(element).kind.transparent()
            || tree.host(element).is_none_or(|pe| tree.n(pe).kind != Kind::Fits || tree.chosen(pe) == element);
        let shown = *visible.get(parent)? && chosen && tree.is_live(element) && !tree.style(element).has(flag::HIDDEN)
            && !is_transparent(session, props);
        visible.push(shown);
        if !shown || item.kind != Kind::Text as u8 || props.iter().any(|p| p.key == 244 && !matches!(p.value, loom_runtime::model::Value::Null)) {
            continue;
        }
        let frame = tree.n(element).frame;
        if frame.width <= 0. || frame.height <= 0. { continue; }
        bytes.clear();
        host::append_element(session, i as u32, &mut bytes)?;
        w.u32(item.node.0)?;
        w.u32(crate::mac_display::name(items, i))?;
        w.u32(u32::MAX)?;
        w.floats(&[frame.width, frame.height])?;
        w.count(bytes.len())?;
        w.put(&bytes)?;
        w.byte(u8::from(layout.is_uncovered(element)))?;
        count += 1;
    }
    w.0[start..start + 4].copy_from_slice(&count.to_le_bytes());
    Some(())
}

#[test]
fn keyed_motion_follows_a_hold_during_a_fling_then_rejects_the_old_layer() {
    use super::{Event, SlotId, Output};
    let page = super::motion_tests::test_page(include_str!("../../../../Tests/Fixtures/row-owners.loom"));
    let handle = find::<PageHandle>(page).unwrap();
    let show = |start: i64| {
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        let values: Vec<_> = (start..100).map(Input::Int).collect();
        let surface = super::Surface { viewport: super::Size { width: 200., height: 90. }, ..live.surface };
        super::perform(live, surface, &[Event::Set(SlotId(0), Input::List(&values))], &[], Output::Advance).unwrap();
        let revision = live.page.snapshot().unwrap().revision;
        live.present(revision, true).unwrap();
        live.page.named_instance("right").unwrap()
    };
    let mut previous: Option<[Input; 3]> = None;
    let read = |bytes: &[u8], at| u64::from_le_bytes(bytes[at..at+8].try_into().unwrap());
    for start in [0, -2, -6] {
        let scroll = show(start);
        let by = Input::Double(12.);
        let pos = Input::Int(scroll.into());
        let key = Input::Int(1);
        let scope = Input::Text("right");
        let count = || super::with_page_snapshot(page, |s| (s.revision, s.session.instances().len())).unwrap();
        let before = count();
        let motion = query(page, &[Input::Text("motionRow"), scope, key, Input::Text("m1"), pos, by, Input::Text("target")]).unwrap();
        assert_eq!(read(&motion, 0), before.0);
        assert_eq!(&motion[52..56], &[0; 4]);
        assert_eq!(motion.len(), 70);
        let frames = query(page, &[Input::Text("motionRow"), scope, key, Input::Text("m1"), pos, by, Input::Text("frames")]).unwrap();
        assert_eq!(frames[..4], 1u32.to_le_bytes());
        assert_eq!(frames[8..12], *b"part");
        let token = [Input::Int(page as i64), Input::Int(before.0 as i64), Input::Int(read(&motion, 8) as i64)];
        let layer = query(page, &[Input::Text("namedLayer"), Input::List(&token)]).unwrap();
        assert_eq!(layer[..8], motion[8..16]);
        let child = query(page, &[Input::Text("motionRow"), scope, key, Input::Text("part"), pos, by]).unwrap();
        let x = f64::from_bits(read(&child, 40)) + 3.;
        let y = f64::from_bits(read(&child, 48)) + 3.;
        assert!(x >= 100.);
        assert_eq!(y, 31.);
        assert_eq!(f64::from_bits(read(&motion, 28)), y - 3.);
        let point = [Input::Double(x), Input::Double(y)];
        let press = |point| query(page, &[Input::Text("motionRow"), scope, key, Input::Text("m1"), pos, by, Input::List(point)]);
        let target = press(&point).unwrap();
        assert_eq!(target[8..16], child[..8]);
        assert_eq!(target[20..52], child[8..40]);
        assert_eq!(target[52..56], [0; 4]);
        assert!(press(&[Input::Double(x - 100.), point[1]]).is_none());
        let hit = query(page, &[Input::Text("renderedRows"), scope, pos, by, Input::Double(x), Input::Double(y)]).unwrap();
        assert_eq!(read(&hit, 9), 1);
        assert_eq!(read(&hit, 25), read(&child, 16));
        let visible = query(page, &[Input::Text("renderedRows"), scope, pos, by, Input::Int(0), Input::Int(0), Input::Int(200), Input::Int(90), Input::Int(28)]).unwrap();
        assert_eq!(visible.len(), 2 * 49);
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        assert_eq!(live.page.wheel_hit(Some(Point { x, y }), false, false, slide(pos, by).unwrap()).unwrap(), Some(scroll));
        if let Some(stale) = previous {
            let mut reason = Reason::Invalid;
            assert!(answer(page, live, &[Input::Text("namedLayer"), Input::List(&stale)], &mut reason).is_none());
            assert!(matches!(reason, Reason::Stale));
        }
        previous = Some(token);
        drop(guard);
        super::state_tests::hold(page, pos, Some((1, 40., false)));
        assert_eq!(before, count());
    }
    show(30);
    assert!(query(page, &[Input::Text("motionRow"), Input::Text("right"), Input::Int(1), Input::Text("m1"), Input::Null, Input::Int(0), Input::Text("target")]).is_none());
    assert!(query(page, &[Input::Text("namedLayer"), Input::List(&previous.unwrap())]).is_none());
    assert!(crate::free(page));
}

#[test]
fn scoped_rows_follow_the_presented_list_and_refuse_recycled_handles() {
    let id = super::motion_tests::test_page(r#"
        HStack(spacing: 0) {
            ScrollView { List(spacing: 0) { for i in range(100) key i {
                VStack { Rect().frame(width: 24, height: 40).id("part") }
            } } }.frame(width: 100, height: 90).id("left")
            ScrollView { List(spacing: 0) { for i in range(100) key i {
                VStack { Rect().frame(width: 24, height: 40).id("part") }
            } } }.frame(width: 100, height: 90).id("right")
        }
    "#);
    let window = || super::with_page_snapshot(id, |s| {
        let lists = s.session.instances().iter().filter_map(|i| {
            let (_, window) = s.session.lazy_rows(i.identity)?;
            Some((i.identity.0, window))
        }).collect::<Vec<_>>();
        (s.revision, s.session.instances().len(), lists)
    }).unwrap();
    let before = window();
    assert_eq!(before.2.len(), 2);
    assert!(super::page_presented(id, before.0));
    let list = |n: usize| [Input::Int(id as i64), Input::Int(before.0 as i64), Input::Int(before.2[n].0 as i64)];
    let (left, right) = (list(0), list(1));
    let handle = find::<PageHandle>(id).unwrap();
    let scroll = handle.lock().unwrap().as_ref().unwrap().page.named_instance("right").unwrap();
    let part = |scope, distance| query(id, &[Input::Text("motionRow"), scope, Input::Int(0), Input::Text("part"), Input::Int(scroll.into()), Input::Double(distance)]);
    let x = |bytes: &[u8], at| f64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
    let a = part(Input::List(&left), 12.).unwrap();
    let b = part(Input::List(&right), 12.).unwrap();
    assert_eq!(a.len(), 72);
    assert_ne!(a[..8], b[..8]);
    assert_eq!(x(&b, 8) - x(&a, 8), 100.);
    assert_eq!(x(&b, 16) - x(&a, 16), -12.);
    assert_eq!((x(&a, 64), x(&b, 64)), (40., 28.));
    assert!(part(Input::Null, 0.).is_none());
    let index = query(id, &[Input::Text("rowIndex"), Input::List(&right), Input::Int(99), Input::Null]).unwrap();
    assert_eq!(index, 99_u32.to_le_bytes());
    let rows = |extra: &[Input<'_>]| query(id, &[&[Input::Text("renderedRows"), Input::List(&right), Input::Int(scroll.into()), Input::Double(12.)][..], extra].concat()).unwrap();
    let point = [Input::Double(x(&b, 40) + 3.), Input::Double(x(&b, 48) + 4.)];
    let hit = rows(&point);
    assert_eq!(hit.len(), 49);
    assert_eq!(x(&hit, 25), x(&b, 16));
    let visible = |top| rows(&[Input::Int(0), Input::Int(0), Input::Int(1000), Input::Int(1000), Input::Int(top)]);
    assert_eq!(visible(0).len(), 3 * 49);
    assert_eq!(visible(28).len(), 2 * 49);
    assert!(rows(&[Input::Double(x(&a, 40) + 3.), point[1]]).is_empty());
    assert_eq!(before, window());
    let mut stale = right;
    stale[1] = Input::Int(before.0 as i64 - 1);
    let mut reason = Reason::Invalid;
    let mut guard = handle.lock().unwrap();
    assert!(answer(id, guard.as_mut().unwrap(), &[Input::Text("motionRow"), Input::List(&stale), Input::Int(0), Input::Text("part"), Input::Null, Input::Double(0.)], &mut reason).is_none());
    assert!(matches!(reason, Reason::Stale));
    drop(guard);
    assert!(crate::free(id));
}

#[test]
fn scroll_flight_keeps_an_action_until_the_host_grabs_the_same_list() {
    use super::{Output, motion_tests, request_scroll, step, with_page_snapshot};
    use loom_runtime::layout::request::{Aim, ScrollRequest};
    let id = motion_tests::test_page(r#"ScrollView { Rect().frame(width: 420, height: 2400) }.id("feed")"#);
    let owner = with_page_snapshot(id, |s| s.session.instances()[0].identity.0).unwrap();
    let read = || with_page_snapshot(id, |s| s.layout.scroll_goal(s.layout.element(0).unwrap())).unwrap();
    let interrupt = |keyed| query(id, &[Input::Text("scrollFlight"), Input::Int(owner as i64), Input::Bool(keyed)]);
    assert!(read().is_none());
    request_scroll(id, ScrollRequest { id: "feed".into(), aim: Aim::Offset(360.), animated: true }, None, true).unwrap();
    assert_eq!(step(id, Some(&motion_tests::packet(None, None)), Output::Advance).state, crate::DONE);
    assert_eq!(read(), Some(360.));
    assert!(interrupt(true).is_some());
    assert_eq!(read(), Some(360.));
    assert!(interrupt(false).is_some());
    assert!(read().is_none());
    assert!(crate::free(id));
}

#[test]
fn scroll_offsets_agree_before_and_after_the_host_knows_the_instance() {
    use super::{Output, motion_tests, step, with_page_snapshot};
    let id = motion_tests::test_page("ScrollView { Rect().frame(width: 420, height: 2400) }");
    let (node, scroll, child) = with_page_snapshot(id, |s| {
        let items = s.session.instances();
        (items[0].node.0, items[0].identity.0, items[1].identity.0)
    }).unwrap();
    let path = [Input::Int(node.into()), Input::Int(0), Input::Null];
    let read = |owner| query(id, &[Input::Text("scrollOffsets"), owner]);
    assert_eq!(read(Input::List(&path)).unwrap(), [0; 16]);
    assert_eq!(step(id, Some(&motion_tests::packet(None, Some(0))), Output::Advance).state, crate::DONE);
    let shown = read(Input::List(&path)).unwrap();
    assert_eq!(shown, [0_f64.to_le_bytes(), 23_f64.to_le_bytes()].concat());
    assert_eq!(read(Input::Int(scroll as i64)), Some(shown));
    assert!(read(Input::Int(child as i64)).is_none());
    assert!(crate::free(id));
}

#[test]
fn keyboard_row_uses_the_key_and_preserves_the_previous_height() {
    let id = super::motion_tests::test_page(r#"
        HStack {
            ScrollView { List(spacing: 0) { for k in ["a", "b", "c", "d"] key k {
                Rect().frame(width: 100, height: 70).id(k)
            } } }.frame(width: 100, height: 100).id("other")
            ScrollView { List(spacing: 0) { for k in ["a", "b", "c", "d"] key k {
                Rect().frame(width: 100, height: 80).id(k)
            } } }.frame(width: 100, height: 100).id("chats")
        }
    "#);
    let (rev, node, identity) = super::with_page_snapshot(id, |s| {
        let root = &s.session.instances()[0];
        (s.revision, root.node.0, root.identity.0)
    }).unwrap();
    assert!(super::page_presented(id, rev));
    let reveal = |scope, key, direction| query(id, &[Input::Text("keyboardRow"), Input::Text(scope), Input::Text(key), Input::Int(7), direction, Input::Text("a")]);
    let offset = |key, direction| reveal("chats", key, direction);
    let y = |bytes: Vec<u8>| f64::from_le_bytes(bytes.try_into().unwrap());
    assert_eq!(y(reveal("other", "b", Input::Null).unwrap()), 40.);
    assert!(reveal("absent", "b", Input::Null).is_none());
    assert_eq!(y(offset("a", Input::Null).unwrap()), -7.);
    assert_eq!(y(offset("b", Input::Null).unwrap()), 60.);
    assert_eq!(y(offset("b", Input::Int(1)).unwrap()), -7.);
    assert_eq!(y(offset("b", Input::Int(-1)).unwrap()), 140.);
    assert!(offset("gone", Input::Null).is_none());
    let root = [Input::Int(node.into()), Input::Int(0), Input::Null];
    let answer = query(id, &[Input::Text("rowHandles"), Input::List(&[Input::List(&root)])]).unwrap();
    assert_eq!(answer.len(), 12);
    assert_eq!(answer[..8], identity.to_le_bytes());
    assert_eq!(answer[8..], 0u32.to_le_bytes());
    assert!(crate::free(id));
}

#[test]
fn a_row_outside_a_lazy_list_moves_by_the_path_of_its_loop() {
    let id = super::motion_tests::test_page(r#"
        HStack(spacing: 0) {
            for tab in ["a", "b", "c"] key tab { Rect().frame(width: 20, height: 20) }.onMove { emit("move", from, to) }
        }
    "#);
    let nodes = super::with_page_snapshot(id, |s| s.session.instances()[..2].iter().map(|i| i64::from(i.node.0)).collect::<Vec<_>>()).unwrap();
    let step = |at: usize| [Input::Int(nodes[at]), Input::Int(0), Input::Null];
    let path = [step(0), step(1)].concat();
    let order = || super::with_page_snapshot(id, |s| s.session.display_order(s.session.instances()[1].identity).map(<[u32]>::to_vec)).unwrap();
    let moves = |list, from| query(id, &[Input::Text("moveDisplayRow"), Input::List(list), Input::Int(from), Input::Int(2)]);
    assert_eq!(order(), None);
    assert_eq!(moves(&path, 0), Some(vec![1]));
    assert_eq!(order(), Some(vec![1, 2, 0]));
    assert_eq!(moves(&path, 3), None);
    assert_eq!(moves(&step(0), 0), None);
    assert_eq!(order(), Some(vec![1, 2, 0]));
    assert!(crate::free(id));
}

#[test]
fn mixed_row_keys_resolve_without_moving_the_list_window() {
    let id = super::motion_tests::test_page(r#"
        ScrollView {
            List {
                for row in ["service-123", "service-124"] + range(200) key row {
                    Rect().frame(height: 40)
                }
            }
        }.frame(width: 300, height: 120)
    "#);
    let window = || super::with_page_snapshot(id, |s| {
        let list = s.session.instances().iter().find(|i| s.session.lazy_rows(i.identity).is_some()).unwrap();
        (Input::Int(list.node.0.into()), s.session.lazy_rows(list.identity).unwrap().1)
    }).unwrap();
    let (node, before) = window();
    assert!(!before.contains(&179));
    let index = |key, hint| {
        let bytes = query(id, &[Input::Text("rowIndex"), node, key, hint])?;
        Some(u32::from_le_bytes(bytes.try_into().unwrap()))
    };
    assert_eq!(index(Input::Text("service-124"), Input::Null), Some(1));
    assert_eq!(index(Input::Int(0), Input::Null), Some(2));
    assert_eq!(index(Input::Int(177), Input::Int(177)), Some(179));
    assert_eq!(index(Input::Text("177"), Input::Int(179)), None);
    assert_eq!(window().1, before);
    assert!(crate::free(id));
}

#[test]
fn find_reads_one_unmounted_row_without_changing_the_live_window() {
    let document = super::motion_tests::test_document(r#"ScrollView { List { for i in range(200) key i { Text("term \(i)").frame(height: 40) } } }.frame(width: 300, height: 120)"#);
    let hex: String = document.iter().map(|byte| format!("{byte:02x}")).collect();
    let id = host::tests::hosted(&hex, 1);
    let before = query(id, &[Input::Text("findLeaves")]).unwrap();
    let handle = find::<PageHandle>(id).unwrap();
    let node = {
        let mut guard = handle.lock().unwrap();
        let snapshot = guard.as_mut().unwrap().page.snapshot().unwrap();
        snapshot.session.instances().iter().find(|i| snapshot.session.lazy_rows(i.identity).is_some()).unwrap().node.0
    };
    let get = |name, row| query(id, &[Input::Text(name), Input::Int(i64::from(node)), Input::Int(row)]);
    let scope = query(id, &[Input::Text("findScope"), Input::Int(i64::from(node))]).unwrap();
    assert_eq!(u32::from_le_bytes(scope[..4].try_into().unwrap()), 200);
    let node_of_text = u32::from_le_bytes(before[5..9].try_into().unwrap());
    let ordinal = u32::from_le_bytes(before[9..13].try_into().unwrap());
    let rect = [Input::Int(1), Input::Int(40), Input::Int(52), Input::Int(16)];
    let target = query(id, &[Input::Text("findReveal"), Input::Int(node_of_text.into()), Input::Int(ordinal.into()), Input::Int(2), Input::List(&[Input::List(&rect)])]).unwrap();
    assert_eq!(target.len(), 13);
    assert_eq!(target[4], 0);
    assert!(f64::from_le_bytes(target[5..].try_into().unwrap()).is_finite());
    let live = get("findRow", 0).unwrap();
    assert!(live.windows(6).any(|s| s == b"term 0"));
    let next = get("findRow", 177).unwrap();
    assert!(next.windows(8).any(|s| s == b"term 177"));
    assert!(get("findRow", 201).is_none());
    let projected = |row, limit| query(id, &[
        Input::Text("findRowTree"), Input::Int(i64::from(node)), Input::Int(row),
        Input::Int(300), Input::Int(limit),
    ]);
    let isolated = projected(177, 2048).unwrap();
    assert!(isolated.windows(8).any(|s| s == b"term 177"));
    assert!(projected(177, 1).is_none());
    assert!(projected(200, 2048).is_none());
    assert_eq!(query(id, &[Input::Text("findScope"), Input::Int(i64::from(node))]).unwrap(), scope);
    assert!(get("findRowTarget", 177).is_some());
    assert_eq!(query(id, &[Input::Text("findLeaves")]).unwrap(), before);
    assert!(crate::free(id));
}

#[test]
fn holding_a_key_inside_an_underestimated_row_measures_it_first() {
    let id = super::motion_tests::test_page(include_str!("../../../../Tests/Fixtures/held-underestimated.loom"));
    let handle = find::<PageHandle>(id).unwrap();
    let scroll = {
        let mut guard = handle.lock().unwrap();
        let snapshot = guard.as_mut().unwrap().page.snapshot().unwrap();
        Input::Int(snapshot.session.instances().iter().position(|i| i.kind == 12).unwrap() as i64)
    };
    super::state_tests::hold(id, scroll, Some((50, -456., false)));
    {
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        super::perform(live, live.surface, &[], &[], super::Output::Advance).unwrap();
    }
    let shown = query(id, &[Input::Text("heldRow"), scroll, Input::Double(0.)]).unwrap();
    assert_eq!(i64::from_le_bytes(shown[9..].try_into().unwrap()), 50);
    assert_eq!(f64::from_le_bytes(shown[..8].try_into().unwrap()), -456.);
    assert!(crate::free(id));
}

#[test]
fn holding_a_key_keeps_the_same_row_in_the_window_across_insertions() {
    use super::{Event, SlotId, Output};
    let id = super::motion_tests::test_page("state rows = []\nScrollView { List(spacing: 0) { for i in rows key i { Rect().frame(height: 40) } } }.frame(width: 200, height: 150)");
    let handle = find::<PageHandle>(id).unwrap();
    let show = |items: std::ops::Range<i64>, height| {
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        let values: Vec<_> = items.map(Input::Int).collect();
        let surface = super::Surface { viewport: super::Size {width: 200., height}, ..live.surface };
        super::perform(live, surface, &[Event::Set(SlotId(0), Input::List(&values))], &[], Output::Advance).unwrap();
    };
    show(0..100, 150.);
    let scroll = {
        let mut guard = handle.lock().unwrap();
        let snapshot = guard.as_mut().unwrap().page.snapshot().unwrap();
        let at = snapshot.session.instances().iter().position(|i| i.kind == 12).unwrap();
        Input::Int(at as i64)
    };
    let held = || query(id,&[Input::Text("heldRow"),scroll,Input::Double(0.)]).unwrap();
    let first = held();
    for (slide, key, y) in [(18., 0, -18.), (39.5, 1, 0.5), (48., 1, -8.), (80., 2, 0.)] {
        let shown = query(id, &[Input::Text("heldRow"), scroll, Input::Double(slide)]).unwrap();
        assert_eq!(i64::from_le_bytes(shown[9..].try_into().unwrap()), key);
        assert_eq!(f64::from_le_bytes(shown[..8].try_into().unwrap()), y);
    }
    super::state_tests::hold(id, scroll, Some((67, 8., false)));
    show(-5..100, 150.);
    let row = held();
    assert_ne!(first,row);
    assert_eq!(f64::from_le_bytes(row[..8].try_into().unwrap()),8.);
    assert_eq!(i64::from_le_bytes(row[9..].try_into().unwrap()), 67);
    show(-12..100, 150.);
    assert_eq!(held(),row);
    show(-12..100, 1360.);
    let bottom = held();
    assert_eq!(f64::from_le_bytes(bottom[..8].try_into().unwrap()), 0.);
    assert_eq!(i64::from_le_bytes(bottom[9..].try_into().unwrap()), 66);
    super::state_tests::hold(id, scroll, Some((67, -130., false)));
    show(-12..100, 150.);
    super::state_tests::hold(id, scroll, None);
    let clipped = held();
    assert_eq!(i64::from_le_bytes(clipped[9..].try_into().unwrap()), 70);
    assert_eq!(f64::from_le_bytes(clipped[..8].try_into().unwrap()), -10.);
    super::state_tests::hold(id, Input::Null, Some((30, 4., true)));
    show(0..100, 150.);
    let restored = query(id, &[Input::Text("heldRow"), Input::Int(-1), Input::Double(0.)]).unwrap();
    assert_eq!(i64::from_le_bytes(restored[9..].try_into().unwrap()), 29);
    assert_eq!(f64::from_le_bytes(restored[..8].try_into().unwrap()), -36.);
    let rows = query(id, &[Input::Text("renderedRows")]).unwrap();
    let target = rows.chunks_exact(49).find(|entry| i64::from_le_bytes(entry[9..17].try_into().unwrap()) == 30).unwrap();
    assert_eq!(f64::from_le_bytes(target[25..33].try_into().unwrap()), 4.);
    assert!(crate::free(id));
}

#[test]
fn measure_honors_both_limits_without_replacing_placed_frames() {
    let document = super::motion_tests::test_document(r#"Rect().fillWidth().fillHeight().id("box")"#);
    let hex: String = document.iter().map(|byte| format!("{byte:02x}")).collect();
    let id = host::tests::hosted(&hex, 1);
    let frame = || query(id, &[Input::Text("frame"), Input::Text("box")]).unwrap();
    let before = frame();
    let measure = |height| query(id, &[Input::Text("measure"), Input::Double(91.5), height]);
    let answer = measure(Input::Int(43)).unwrap();
    assert_eq!(answer, [91.5_f64.to_le_bytes(), 43_f64.to_le_bytes()].concat());
    assert!(measure(Input::Null).is_none());
    assert!(measure(Input::Double(f64::NAN)).is_none());
    assert!(measure(Input::Int(-2)).is_none());
    assert_eq!(measure(Input::Int(-1)), query(id, &[Input::Text("measure"), Input::Double(91.5)]));
    assert_eq!(frame(), before);
    assert!(crate::free(id));
}

#[test]
fn context_menu_handles_segments_empty_space_and_natural_measure() {
    let document = super::motion_tests::test_document(r#"state picked = -1
VStack(spacing: 0) {
    Segments(titles: ["One", "Two", "Three"], selected: 0).frame(width: 240, height: 34).onMenu { picked = segment }.id("s")
    Rect().frame(width: 240, height: 40)
    Text("hello")
}"#);
    let hex: String = document.iter().map(|byte| format!("{byte:02x}")).collect();
    let id = host::tests::hosted(&hex, 1);
    let choice = query(id, &[Input::Text("segmentSelection"), Input::Text("s")]).unwrap();
    assert_eq!(&choice[..5], &[1, 0, 0, 0, 0]);
    assert_eq!(choice.len(), 37);
    let interaction = query(id, &[Input::Text("segmentInteraction"), Input::Text("s")]).unwrap();
    assert_eq!(interaction, [0; 18]);
    let slots = query(id, &[Input::Text("segmentSlots"), Input::Text("s")]).unwrap();
    let f64_at = |b: &[u8], i: usize| f64::from_le_bytes(b[i..i + 8].try_into().unwrap());
    let (fx, fy) = (f64_at(&slots, 0), f64_at(&slots, 8));
    let count = u32::from_le_bytes(slots[32..36].try_into().unwrap()) as usize;
    assert_eq!(count, 3);
    for expected in 0..3usize {
        let off = 36 + expected * 32;
        let sx = f64_at(&slots, off) + f64_at(&slots, off + 16) / 2.;
        let hit = query(id, &[Input::Text("contextMenu"), Input::Double(fx + sx), Input::Double(fy + 17.), Input::Bool(true)]).unwrap();
        assert_eq!(hit[0], 2);
        assert_eq!(i64::from_le_bytes(hit[61..69].try_into().unwrap()), expected as i64);
    }
    let miss = query(id, &[Input::Text("contextMenu"), Input::Double(fx + 20.), Input::Double(fy + 50.), Input::Bool(true)]).unwrap();
    assert_eq!(miss, [0]);
    let text_fb = query(id, &[Input::Text("contextMenu"), Input::Double(fx + 120.), Input::Double(fy + 80.), Input::Bool(true)]).unwrap();
    assert_eq!(text_fb, [1]);
    let text_no_menu = query(id, &[Input::Text("contextMenu"), Input::Double(fx + 120.), Input::Double(fy + 80.), Input::Bool(false)]).unwrap();
    assert_eq!(text_no_menu, [0]);
    let measured = query(id, &[Input::Text("measure"), Input::Double(-1.)]).unwrap();
    assert_eq!(measured.len(), 16);
    assert!(f64_at(&measured, 0) >= 240. && f64_at(&measured, 8) >= 74.);
    assert!(crate::free(id));
}

#[test]
fn find_handles_offscreen_scroll_reveal_clip_and_inactive_lists() {
    let hex_of = |src: &str| {
        let doc = super::motion_tests::test_document(src);
        doc.iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    let id = host::tests::hosted(&hex_of(r#"VStack(spacing: 0) {
        ScrollView {
            VStack(spacing: 0) {
                Rect().frame(height: 180)
                Text("target")
                Rect().frame(height: 180)
            }
        }.frame(width: 200, height: 100)
    }"#), 1);
    let data = query(id, &[Input::Text("findLeaves")]).unwrap();
    assert_eq!(u32::from_le_bytes(data[1..5].try_into().unwrap()), 1);
    let node = u32::from_le_bytes(data[5..9].try_into().unwrap());
    let ordinal = u32::from_le_bytes(data[9..13].try_into().unwrap());
    let rect = [Input::Double(0.), Input::Double(0.), Input::Double(40.), Input::Double(16.)];
    let reveal = query(id, &[Input::Text("findReveal"), Input::Int(node.into()), Input::Int(ordinal.into()), Input::Double(2.), Input::List(&[Input::List(&rect)]), Input::Bool(true)]).unwrap();
    assert_eq!(reveal.len(), 13);
    assert_eq!(reveal[4], 0);
    assert!(f64::from_le_bytes(reveal[5..].try_into().unwrap()) > 100.);
    assert!(crate::free(id));
    for src in [
        r#"ViewThatFits { ScrollView { List { for i in range(10) { Text("a") } } }.frame(width: 1000) Text("b") }"#,
        r#"state p = 0
Pager(selection: $p) { Text("a") ScrollView { List { for i in range(10) { Text("b") } } } }"#,
    ] {
        let id = host::tests::hosted(&hex_of(src), 1);
        let handle = find::<PageHandle>(id).unwrap();
        let node = {
            let mut g = handle.lock().unwrap();
            let s = g.as_mut().unwrap().page.snapshot().unwrap();
            s.session.instances().iter().find(|i| s.session.lazy_rows(i.identity).is_some()).unwrap().node.0
        };
        assert!(query(id, &[Input::Text("findScope"), Input::Int(i64::from(node))]).is_none());
        assert!(crate::free(id));
    }
}

#[test]
fn horizontal_swipe_and_pager_swipe_back_answer_from_rust() {
    let hex_of = |src: &str| {
        let doc = super::motion_tests::test_document(src);
        doc.iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    let id = host::tests::hosted(&hex_of(r##"VStack(spacing: 0) {
        Segments(titles: ["Alpha One", "Beta Two", "Gamma Three", "Delta Four", "Epsilon Five"], selected: 0).frame(width: 140, height: 34).id("s")
        ScrollView(.horizontal) { HStack(spacing: 0) { Rect().frame(width: 400, height: 40) } }.frame(width: 140, height: 40)
        Rect().frame(width: 140, height: 40).reveal(trailing: [["id": "del", "title": "Del", "color": "#ff0000"]]) { }
        Rect().frame(width: 140, height: 40)
    }"##), 1);
    let f64_at = |b: &[u8], i: usize| f64::from_le_bytes(b[i..i + 8].try_into().unwrap());
    let slots = query(id, &[Input::Text("segmentSlots"), Input::Text("s")]).unwrap();
    let (fx, fy) = (f64_at(&slots, 0), f64_at(&slots, 8));
    let strip = query(id, &[Input::Text("horizontalSwipe"), Input::Double(fx + 70.), Input::Double(fy + 17.)]).unwrap();
    assert_eq!(strip, [1]);
    let hscroll = query(id, &[Input::Text("horizontalSwipe"), Input::Double(fx + 70.), Input::Double(fy + 54.)]).unwrap();
    assert_eq!(hscroll, [1]);
    let reveal = query(id, &[Input::Text("horizontalSwipe"), Input::Double(fx + 130.), Input::Double(fy + 94.)]).unwrap();
    assert_eq!(reveal[0], 2);
    assert!(f64_at(&reveal, 1) > 0. && f64_at(&reveal, 9) == 140.);
    let plain = query(id, &[Input::Text("horizontalSwipe"), Input::Double(fx + 70.), Input::Double(fy + 134.)]).unwrap();
    assert_eq!(plain, [0]);
    assert!(crate::free(id));
    for (page_index, expected) in [(0, 0u8), (1, 1u8)] {
        let src = format!("state p = {page_index}\nPager(selection: $p) {{ Text(\"a\") Text(\"b\") }}");
        let id = host::tests::hosted(&hex_of(&src), 1);
        assert_eq!(query(id, &[Input::Text("pagerBlocksSwipeBack")]).unwrap(), [expected]);
        let hit = |x| query(id, &[Input::Text("hitPager"), Input::Double(x), Input::Double(1.)]);
        assert!(hit(1.).is_some());
        assert!(hit(-1.).is_none());
        assert!(crate::free(id));
    }
}

#[test]
fn text_target_stops_at_the_named_control_in_front_of_the_label() {
    let document = super::motion_tests::test_document(r#"
        meta textInteractionOccluder = "cover"
        ZStack(alignment: .topLeading) {
            Text("[Select outside](route)").markdown().selectable().frame(width: 120, height: 32).id("label")
            Rect().frame(width: 40, height: 32).id("cover")
        }
    "#);
    let id = host::tests::hosted_document(&document, 1);
    let frame = query(id, &[Input::Text("rect"), Input::Text("label"), Input::Bool(true)]).unwrap();
    let origin = |at| f64::from_le_bytes(frame[at..at + 8].try_into().unwrap()) as i64;
    let hit = |x| query(id, &[Input::Text("textTarget"), Input::Int(origin(0) + x), Input::Int(origin(8) + 10)]);
    assert!(hit(20).is_none());
    assert!(hit(60).is_some());
    for kind in ["selectableTarget", "markupTarget"] {
        let target = |x| query(id, &[Input::Text(kind), Input::Int(origin(0) + x), Input::Int(origin(8) + 10)]);
        assert!(target(20).is_none());
        assert_eq!(target(60), hit(60));
    }
    let cover = query(id, &[Input::Text("lentRow"), Input::Text("cover")]).unwrap();
    let node = u32::from_le_bytes(cover[8..12].try_into().unwrap());
    let pose = [i64::from(node), 0, 1, 0, 0, 0, 1, 0, 40, 0, 1].map(Input::Int);
    let moved = |x| query(id, &[Input::Text("textTarget"), Input::Int(origin(0) + x), Input::Int(origin(8) + 10), Input::List(&pose)]);
    assert!(moved(20).is_some());
    assert!(moved(60).is_none());
    assert!(hit(20).is_none());
    assert!(hit(60).is_some());
    assert!(crate::free(id));
}

#[test]
fn reveal_flash_covers_a_rows_separator_and_stays_inside_its_rounded_card() {
    let document = super::motion_tests::test_document(r#"
        ZStack {
            VStack(spacing: 0) {
                Rect().frame(width: 80, height: 40).id("row")
                Divider()
                Rect().frame(width: 80, height: 40).id("end")
                Spacer().frame(height: 1)
            }.frame(width: 120, height: 82).cornerRadius(20).clip().id("card")
        }
    "#);
    let id = host::tests::hosted_document(&document, 1);
    let card = query(id, &[Input::Text("namedLayer"), Input::Text("card")]).unwrap();
    for (name, y) in [("row", 0.), ("end", 41.)] {
        let flash = query(id, &[Input::Text("revealFlash"), Input::Text(name)]).unwrap();
        let read = |at| f64::from_le_bytes(flash[at..at + 8].try_into().unwrap());
        assert_eq!(&flash[32..40], &card[8..16]);
        assert_eq!([read(0) - read(40), read(8) - read(48), read(16), read(24)], [0., y, 120., 41.]);
    }
    assert!(crate::free(id));
}

#[test]
fn theme_wallpaper_is_only_needed_while_a_live_paper_reads_it() {
    use super::{Output, motion_tests};
    let id = motion_tests::test_page(r##"
        state show = true
        VStack {
            Rect().gradient(type: "wallpaper", colors: ["#ff0000"]).frame(width: 10, height: 10).id("explicit")
            if show { Rect().gradient(type: "wallpaper", phase: 5).frame(width: 10, height: 10).id("host") }
        }
    "##);
    let needed = || query(id, &[Input::Text("needsWallpaper")]).unwrap();
    assert_eq!(needed(), [1]);
    let phase = |key| query(id, &[Input::Text("wallpaperPhase"), Input::Text(key)]);
    assert_eq!(phase("host").unwrap(), 5i64.to_le_bytes());
    assert_eq!(phase("explicit").unwrap(), 0i64.to_le_bytes());
    for show in [false, true] {
        assert_eq!(super::step(id, Some(&motion_tests::packet(Some(show), None)), Output::Advance).state, crate::DONE);
        assert_eq!(needed(), [u8::from(show)]);
        assert_eq!(phase("host").is_some(), show);
    }
    assert!(crate::free(id));
}

#[test]
fn a_page_tells_while_a_view_leaves() {
    use super::{Output, motion_tests};
    let id = motion_tests::test_page(r##"
        state show = true
        VStack { if show { Rect().fill("#ff0000").frame(width: 10, height: 10).transition("|fade/9/linear") } }
    "##);
    for show in [true, false] {
        assert_eq!(super::step(id, Some(&motion_tests::packet(Some(show), None)), Output::Advance).state, crate::DONE);
        assert_eq!(query(id, &[Input::Text("leaving")]).unwrap(), [u8::from(!show)]);
    }
    assert!(crate::free(id));
    let still = motion_tests::test_page(r##"
        state show = true
        VStack { if show { Rect().fill("#ff0000").frame(width: 10, height: 10) } }
    "##);
    assert_eq!(super::step(still, Some(&motion_tests::packet(Some(false), None)), Output::Advance).state, crate::DONE);
    assert_eq!(query(still, &[Input::Text("leaving")]).unwrap(), [0]);
    assert!(crate::free(still));
}

#[test]
fn drop_registration_tracks_mounted_handlers() {
    use super::{Output, motion_tests};
    let id = motion_tests::test_page(r#"
        state show = false
        VStack { if show { Rect().frame(width: 100, height: 100).onDropHover { } } }
    "#);
    for show in [false, true, false] {
        assert_eq!(super::step(id, Some(&motion_tests::packet(Some(show), None)), Output::Advance).state, crate::DONE);
        assert_eq!(query(id, &[Input::Text("takesDrops")]).unwrap(), [u8::from(show)]);
    }
    assert!(crate::free(id));
}

#[test]
fn drawn_code_cells_report_only_opaque_public_digits() {
    let id = super::motion_tests::test_page(r#"
        state code = "37"
        VStack(spacing: 0) {
            CodeField(count: 4, code: $code).id("code")
            CodeField(count: 4).secretField("private").id("private")
            VStack { CodeField(count: 4).id("hidden") }.preventsCapture()
        }
    "#);
    let read = |name, time| query(id, &[Input::Text("codeCells"), Input::Text(name), Input::Double(time)]);
    assert_eq!(read("code", 1.).unwrap(), [3, 7, 255, 255]);
    let handle = find::<PageHandle>(id).unwrap();
    let path = {
        let guard = handle.lock().unwrap();
        let page = &guard.as_ref().unwrap().page;
        let instance = page.named_instance("code").unwrap() as usize;
        let nodes = page.snapshot().unwrap().session.instances();
        let step = |n: usize| [Input::Int(nodes[n].node.0.into()), Input::Int(0), Input::Null];
        [step(nodes[instance].parent.unwrap() as usize), step(instance)].concat()
    };
    let transfer = |digit| query(id, &[Input::Text("drafts"), Input::List(&[Input::List(&[
        Input::List(&path), Input::List(&[Input::Int(3), Input::Null, Input::Int(digit), Input::Null])
    ])])]);
    assert!(transfer(10).is_none());
    assert_eq!(transfer(8).unwrap(), [1]);
    let present = || super::step(id, Some(&super::motion_tests::packet(None, None)), super::Output::Advance).state;
    assert_eq!(present(), crate::DONE);
    assert_eq!(read("code", 2.).unwrap(), [3, 7, 255, 255]);
    assert_eq!(transfer(7).unwrap(), [1]);
    assert_eq!(present(), crate::DONE);
    assert_eq!(read("code", 2.).unwrap(), [3, 255, 7, 255]);
    assert!(read("code", f64::NAN).is_none());
    assert!(read("private", 1.).is_none());
    assert!(read("hidden", 1.).is_none());
    assert!(crate::free(id));
}

#[test]
fn linear_bar_reports_the_drawn_parts_and_only_live_tracks() {
    use super::{Output, motion_tests};
    let id = motion_tests::test_page(r#"
        state show = true
        VStack(spacing: 0) {
            Slider(0.25, min: 0, max: 1, lineWidth: 4)
                .linear(show ? ["fetching": 0.5, "ranges": [[0.2, 0.8], [0.9, 1]], "preview": 0.6] : null)
                .frame(width: 200, height: 40).id("track")
        }
    "#);
    let read = || query(id, &[Input::Text("linearBar"), Input::Text("track")]);
    let bytes = read().unwrap();
    assert_eq!(&bytes[..8], &(-1f64).to_le_bytes());
    assert_eq!(&bytes[8..14], &[0, 1, 1, 0, 0, 0]);
    let parts = bytes[14..].chunks_exact(8).map(|v| f64::from_le_bytes(v.try_into().unwrap())).collect::<Vec<_>>();
    assert_eq!(&parts[..8], &[0., 36., 200., 4., 0., 0., 50., 4.]);
    assert_eq!([parts[10], parts[14], parts[16]], [100., 120., 40.]);
    assert!((parts[18] - 120.).abs() < 1e-9);
    assert_eq!(super::step(id, Some(&motion_tests::packet(Some(false), None)), Output::Advance).state, crate::DONE);
    assert!(read().is_none());
    assert!(crate::free(id));
}

#[test]
fn voice_playback_reports_the_current_cycle_and_held_scale() {
    use super::{Output, motion_tests};
    let id = motion_tests::test_page(r#"
        state on = false
        VoiceBlob(level: 0.15, max: 0.3, animated: on).frame(width: 48, height: 48).id("blob")
    "#);
    let read = || query(id, &[Input::Text("voicePlayback"), Input::Text("blob")]).unwrap();
    let value = |bytes: &[u8]| f64::from_le_bytes(bytes[..8].try_into().unwrap());
    assert_eq!(read()[..4], 3u32.to_le_bytes());
    for on in [true, false] {
        assert_eq!(super::step(id, Some(&motion_tests::packet(Some(on), None)), Output::Advance).state, crate::DONE);
        let bytes = read();
        assert_eq!(bytes[31], u8::from(on));
        if on {
            assert!((value(&bytes[40..]) - 1. / 4.25).abs() < 1e-6);
        } else {
            assert_eq!(value(&bytes[bytes.len() - 16..]), 500.);
            assert!((value(&bytes[bytes.len() - 8..]) - 0.1).abs() < 1e-9);
        }
    }
    assert!(crate::free(id));
}

#[cfg(test)]
#[test]
fn host_text_layouts_round_trip_validate_replace_and_drop() {
    use super::{Output, frame, library, motion_tests, step, with_page_snapshot};
    use loom_runtime::layout::host_text::{HostTextEntry, HostTextStep};

    let document = motion_tests::test_document(r#"
        state gen = 1
        VStack {
            Text("Other")
            Text(spans: [["host": "msg/1", "gen": gen, "text": "12:34"]])
        }
    "#);
    let id = host::tests::hosted_document(&document, 1);
    let send_step = |names: Option<&[Input<'_>]>, gen_val: Option<i64>| {
        let fields = [Input::Int(0), Input::Bool(false)];
        let mut settings = vec![
            Input::Int(320), Input::Int(240), Input::Int(0), Input::Int(1), Input::Int(2), Input::Int(0),
            Input::Null, Input::Int(1), Input::Null, Input::Null, Input::List(&[]), Input::List(&fields), Input::Null,
        ];
        settings.extend(names.map(Input::List));
        let set_event = gen_val.map(|g| [Input::Int(0), Input::Int(0), Input::Int(g)]);
        let events: Vec<Input<'_>> = set_event.as_ref().map(|e| vec![Input::List(e)]).unwrap_or_default();
        let mut w = frame::Writer(b"LPI1".to_vec());
        library::input(&mut w, Input::List(&[Input::List(&settings), Input::List(&[]), Input::List(&events), Input::List(&[])])).unwrap();
        assert_eq!(step(id, Some(&w.0), Output::Advance).state, crate::DONE);
    };
    let read_needed = || -> Vec<(String, i64)> {
        let bytes = query(id, &[Input::Text("neededHostTexts")]).unwrap();
        let mut at = 0;
        let count = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        at += 4;
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let len = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            at += 4;
            let name = std::str::from_utf8(&bytes[at..at + len]).unwrap().to_owned();
            at += len;
            let gen_val = i64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
            at += 8;
            out.push((name, gen_val));
        }
        assert_eq!(at, bytes.len());
        out
    };
    let motion_flag = || query(id, &[Input::Text("needsHostTexts")]) == Some(vec![1]);

    assert!(!motion_flag());
    assert!(read_needed().is_empty());

    let unused_owned: Vec<String> = (0..200).map(|i| format!("unused/{i}")).collect();
    let mut reg_names: Vec<Input<'_>> = vec![Input::Text("msg/1")];
    reg_names.extend(unused_owned.iter().map(|s| Input::Text(s.as_str())));
    send_step(Some(&reg_names), None);
    assert!(motion_flag());
    assert_eq!(read_needed(), vec![("msg/1".to_owned(), 1)]);

    let fill_step = [
        Input::Int(0), Input::Double(1.25), Input::Double(2.5), Input::Double(30.75), Input::Double(14.5),
        Input::Double(0.25), Input::Double(0.5), Input::Double(0.75), Input::Double(0.9),
    ];
    let explicit_color = [Input::Double(0.1), Input::Double(0.2), Input::Double(0.3), Input::Double(1.0)];
    let letter_step_a = [
        Input::Int(1), Input::Text("12:34"), Input::Text(".SystemUIFont"), Input::Double(11.5),
        Input::Double(600.), Input::Text("tnum"), Input::Double(-0.25), Input::Int(1 | 8),
        Input::List(&explicit_color), Input::Double(3.125), Input::Double(12.75),
    ];
    let letter_step_b = [
        Input::Int(1), Input::Text(" ok"), Input::Text("Georgia"), Input::Double(13.),
        Input::Double(400.), Input::Text(""), Input::Double(0.), Input::Int(0),
        Input::Null, Input::Double(34.5), Input::Double(12.75),
    ];
    let cover_step = [
        Input::Int(0), Input::Double(5.), Input::Double(1.), Input::Double(12.), Input::Double(10.), Input::Null,
    ];
    let steps = [Input::List(&fill_step), Input::List(&letter_step_a), Input::List(&letter_step_b), Input::List(&cover_step)];
    let good_entry = [
        Input::Text("msg/1"), Input::Int(1), Input::Int(0), Input::Double(60.5), Input::Double(17.25),
        Input::Double(12.75), Input::Int(1), Input::List(&steps),
    ];
    let bad_nan = [
        Input::Text("msg/nan"), Input::Int(1), Input::Int(0), Input::Double(f64::NAN), Input::Double(17.),
        Input::Null, Input::Int(1), Input::List(&[]),
    ];
    let bad_empty = [
        Input::Text(""), Input::Int(1), Input::Int(0), Input::Double(10.), Input::Double(10.),
        Input::Null, Input::Int(1), Input::List(&[]),
    ];
    let bad_flags = [Input::Text("msg/1"), Input::Int(1), Input::Int(9)];
    let bad_step_tag = [Input::Int(7)];
    let bad_steps = [Input::List(&bad_step_tag)];
    let bad_step_entry = [
        Input::Text("msg/1"), Input::Int(1), Input::Int(0), Input::Double(10.), Input::Double(10.),
        Input::Null, Input::Int(1), Input::List(&bad_steps),
    ];

    for bad in [&bad_flags[..], &bad_step_entry[..]] {
        assert!(query(id, &[Input::Text("hostTextLayouts"), Input::List(&[Input::List(bad)])]).is_none());
    }
    assert_eq!(read_needed(), vec![("msg/1".to_owned(), 1)]);

    let cached_texts = || {
        let handle = find::<PageHandle>(id).unwrap();
        let guard = handle.try_lock().unwrap();
        guard.as_ref().unwrap().metrics.hosted_text_count()
    };
    let resources_before = with_page_snapshot(id, |s| s.resources).unwrap();
    let count_before = cached_texts();
    assert!(count_before >= 2);
    assert_eq!(
        query(
            id,
            &[
                Input::Text("hostTextLayouts"),
                Input::List(&[Input::List(&bad_nan), Input::List(&bad_empty), Input::List(&good_entry)]),
            ],
        ),
        Some(vec![1])
    );
    assert!(matches!(
        with_page_snapshot(id, |s| s.layout.host_text_layouts.get("msg/nan", 1).cloned()).unwrap(),
        Some(HostTextEntry::Complex)
    ));
    assert!(with_page_snapshot(id, |s| s.layout.host_text_layouts.get("", 1).is_none()).unwrap());
    assert_eq!(cached_texts(), count_before - 1);
    assert_eq!(with_page_snapshot(id, |s| s.resources).unwrap(), resources_before);
    assert!(!motion_flag());
    assert!(read_needed().is_empty());

    let stored = with_page_snapshot(id, |s| s.layout.host_text_layouts.get("msg/1", 1).cloned()).unwrap();
    let Some(HostTextEntry::Ready(layout)) = stored else { panic!("expected ready layout") };
    assert_eq!((layout.size.width, layout.size.height, layout.baseline, layout.lines), (60.5, 17.25, Some(12.75), 1));
    assert_eq!(layout.steps.len(), 4);
    assert!(matches!(layout.steps[0], HostTextStep::Fill { rect, color } if rect.x == 1.25 && color == Some([0.25, 0.5, 0.75, 0.9])));
    assert!(matches!(&layout.steps[1], HostTextStep::Letters(p) if p.text == "12:34" && p.font.size == 11.5 && p.font.features == "tnum" && p.color == Some([0.1, 0.2, 0.3, 1.0])));
    assert!(matches!(&layout.steps[2], HostTextStep::Letters(p) if p.text == " ok" && p.color.is_none()));
    assert!(matches!(layout.steps[3], HostTextStep::Fill { rect, color } if rect.x == 5. && color.is_none()));

    assert_eq!(
        query(id, &[Input::Text("dropHostTexts"), Input::List(&[Input::Text("msg/1")])]),
        Some(vec![1])
    );
    assert!(motion_flag());
    assert_eq!(read_needed(), vec![("msg/1".to_owned(), 1)]);
    assert!(with_page_snapshot(id, |s| s.layout.host_text_layouts.get("msg/1", 1).is_none()).unwrap());

    let plain = [Input::Text("msg/1"), Input::Int(1), Input::Int(2)];
    assert_eq!(query(id, &[Input::Text("hostTextLayouts"), Input::List(&[Input::List(&plain)])]), Some(vec![1]));
    assert!(!motion_flag());
    assert!(matches!(
        with_page_snapshot(id, |s| s.layout.host_text_layouts.get("msg/1", 1).cloned()).unwrap(),
        Some(HostTextEntry::Plain)
    ));

    send_step(None, Some(2));
    assert!(motion_flag());
    assert_eq!(read_needed(), vec![("msg/1".to_owned(), 2)]);
    assert!(matches!(
        with_page_snapshot(id, |s| s.layout.host_text_layouts.get("msg/1", 1).cloned()).unwrap(),
        Some(HostTextEntry::Plain)
    ));

    let complex = [Input::Text("msg/1"), Input::Int(2), Input::Int(1)];
    assert_eq!(query(id, &[Input::Text("hostTextLayouts"), Input::List(&[Input::List(&complex)])]), Some(vec![1]));
    assert!(matches!(
        with_page_snapshot(id, |s| s.layout.host_text_layouts.get("msg/1", 2).cloned()).unwrap(),
        Some(HostTextEntry::Complex)
    ));
    assert!(matches!(
        with_page_snapshot(id, |s| s.layout.host_text_layouts.get("msg/1", 1).cloned()).unwrap(),
        Some(HostTextEntry::Plain)
    ));

    send_step(Some(&[]), None);
    assert!(!motion_flag());
    assert!(read_needed().is_empty());
    assert!(with_page_snapshot(id, |s| s.layout.host_text_layouts.is_empty()).unwrap());
    assert!(crate::free(id));

    let many_doc = motion_tests::test_document(r#"
        VStack(spacing: 0) {
            for i in range(0, 520) {
                Text(spans: [["host": "m/" + str(i), "gen": 1, "text": "x"]]).frame(height: 10)
            }
        }
    "#);
    let many_id = host::tests::hosted_document(&many_doc, 1);
    let many_owned: Vec<String> = (0..520).map(|i| format!("m/{i}")).collect();
    let many_names: Vec<Input<'_>> = many_owned.iter().map(|s| Input::Text(s.as_str())).collect();
    let fields = [Input::Int(0), Input::Bool(false)];
    let settings = [
        Input::Int(320), Input::Int(20000), Input::Int(0), Input::Int(1), Input::Int(2), Input::Int(0),
        Input::Null, Input::Int(1), Input::Null, Input::Null, Input::List(&[]), Input::List(&fields), Input::Null,
        Input::List(&many_names),
    ];
    let mut w = frame::Writer(b"LPI1".to_vec());
    library::input(&mut w, Input::List(&[Input::List(&settings), Input::List(&[]), Input::List(&[]), Input::List(&[])])).unwrap();
    assert_eq!(step(many_id, Some(&w.0), Output::Advance).state, crate::DONE);
    let bytes = query(many_id, &[Input::Text("neededHostTexts")]).unwrap();
    let count = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
    assert_eq!(count, loom_runtime::layout::host_text::MAX_BATCH);
    let many_entries: Vec<[Input<'_>; 3]> = (0..count).map(|i| [Input::Text(many_owned[i].as_str()), Input::Int(1), Input::Int(2)]).collect();
    let many_batch: Vec<Input<'_>> = many_entries.iter().map(|e| Input::List(e)).collect();
    assert_eq!(query(many_id, &[Input::Text("hostTextLayouts"), Input::List(&many_batch)]), Some(vec![1]));
    assert_eq!(query(many_id, &[Input::Text("needsHostTexts")]), Some(vec![0]));
    let bytes = query(many_id, &[Input::Text("neededHostTexts")]).unwrap();
    assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 0);
    assert!(crate::free(many_id));
}

#[test]
fn mark_text_stores_validates_and_clears_host_selection_rects() {
    use crate::with_page_snapshot;
    let doc = super::motion_tests::test_document(r#"VStack { Text("hello").selectable().id("t") }"#);
    let id = super::host::tests::hosted_document(&doc, 1);
    let (n0, n1) = with_page_snapshot(id, |s| (i64::from(s.session.instances()[0].node.0), i64::from(s.session.instances()[1].node.0))).unwrap();
    let way = [Input::Int(n0), Input::Int(0), Input::Null, Input::Int(n1), Input::Int(0), Input::Null];
    let rect_a = [Input::Double(2.), Input::Double(3.), Input::Double(40.), Input::Double(16.)];
    let rect_b = [Input::Double(0.), Input::Double(19.), Input::Double(25.), Input::Double(16.)];
    let bad = [Input::Double(0.), Input::Double(0.), Input::Double(-1.), Input::Double(10.)];
    assert_eq!(query(id, &[Input::Text("markText"), Input::List(&way), Input::Int(0), Input::Int(5), Input::Int(0x1122_3344), Input::List(&[Input::List(&bad)])]), None);
    let boxes1 = [Input::List(&rect_a)];
    assert_eq!(query(id, &[Input::Text("markText"), Input::List(&way), Input::Int(0), Input::Int(5), Input::Int(0x1122_3344), Input::List(&boxes1)]), Some(vec![1]));
    let (m1, r1) = with_page_snapshot(id, |s| (s.layout.marked_text(1), s.layout.marked_rects(1).to_vec())).unwrap();
    assert_eq!(r1, vec![loom_runtime::model::Frame { x: 2., y: 3., width: 40., height: 16. }]);
    let stamp1 = m1.unwrap().stamp;
    assert_ne!(stamp1, 0);
    let boxes2 = [Input::List(&rect_a), Input::List(&rect_b)];
    assert_eq!(query(id, &[Input::Text("markText"), Input::List(&way), Input::Int(0), Input::Int(5), Input::Int(0x1122_3344), Input::List(&boxes2)]), Some(vec![1]));
    let (m2, r2) = with_page_snapshot(id, |s| (s.layout.marked_text(1), s.layout.marked_rects(1).to_vec())).unwrap();
    assert_eq!(r2.len(), 2);
    assert_ne!(m2.unwrap().stamp, stamp1);
    assert_eq!(query(id, &[Input::Text("markText")]), Some(vec![1]));
    let (m3, r3) = with_page_snapshot(id, |s| (s.layout.marked_text(1), s.layout.marked_rects(1).to_vec())).unwrap();
    assert_eq!(m3, None);
    assert!(r3.is_empty());
    assert!(crate::free(id));
}
