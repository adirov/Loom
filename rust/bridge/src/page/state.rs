use super::*;
use loom_runtime::model::{ActionId, ExprId, Value};

fn row_heights(hints: &[Input<'_>]) -> Option<Vec<(u32, Vec<f64>)>> {
    hints.iter().map(|&entry| {
        let &[node, Input::List(values)] = list(entry)? else { return None };
        let heights = values.iter().map(|&value| number(value).filter(|n| n.is_finite())).collect::<Option<_>>()?;
        Some((integer(node)?, heights))
    }).collect()
}

fn shared(out: &mut frame::Writer, values: Values<'_>, value: Value) -> Option<()> {
    if let Some(slot) = values.snapshot_slot(value) {
        out.byte(9)?;
        return out.u32(slot.0);
    }
    let Value::List(range) = value else { return out.value(values, value, 0) };
    let items = values.list(range).ok()?;
    if !items.iter().any(|&item| values.snapshot_row(item).is_some()) {
        return out.value(values, value, 0);
    }
    out.byte(10)?;
    out.count(items.len())?;
    let mut index = 0;
    while index < items.len() {
        let item = items[index];
        if let Some((slot, start)) = values.snapshot_row(item) {
            let mut n = 1;
            while index + n < items.len()
                && values.snapshot_row(items[index + n]) == Some((slot, start + n))
            {
                n += 1;
            }
            out.count(n)?;
            out.u32(slot.0)?;
            out.count(start)?;
            index += n;
        } else {
            out.count(0)?;
            out.value(values, item, 1)?;
            index += 1;
        }
    }
    Some(())
}

fn changed(out: &mut frame::Writer, session: &Session<'_>, slot: SlotId, known: u64) -> Option<()> {
    let revision = session.slot_revision(slot)?;
    if known == revision {
        return out.byte(0);
    }
    let values = session.values();
    let value = *session.state().get(slot.0 as usize)?;
    if let Value::List(range) = value
        && let Some(edit) = session.list_edit_since(slot, known)
    {
        let rows = values.list(range).ok()?.get(edit.start..edit.new_end)?;
        out.byte(2)?;
        out.u64(revision)?;
        out.count(edit.start)?;
        out.count(edit.old_end)?;
        out.count(rows.len())?;
        for &row in rows {
            out.value(values, row, 1)?;
        }
        return Some(());
    }
    out.byte(1)?;
    out.u64(revision)?;
    shared(out, values, value)
}

fn changed_slots(out: &mut frame::Writer, session: &Session<'_>, before: u64) -> Option<()> {
    if before == session.revision() { return out.u32(0) }
    let start = out.0.len();
    out.u32(0)?;
    let mut count = 0u32;
    for i in 0..session.state().len() {
        let slot = SlotId(i.try_into().ok()?);
        if session.slot_revision(slot)? > before {
            out.u32(slot.0)?;
            count += 1;
        }
    }
    out.0[start..start + 4].copy_from_slice(&count.to_le_bytes());
    Some(())
}

pub(super) fn outcome(session: &Session<'_>, before: u64, mut out: frame::Writer) -> Option<Vec<u8>> {
    out.u32(session.animation_ms())?;
    out.floats(&[session.next_deadline().unwrap_or(f64::INFINITY)])?;
    changed_slots(&mut out, session, before)?;
    frame::effects(&mut out, session, true)?;
    Some(out.0)
}

fn glass_press(page: &mut Page<'_>, glass: loom_runtime::controls::page::GlassPress, external: bool) -> Option<Vec<u8>> {
    use loom_runtime::controls::page::GlassPress;
    let (tag, at) = match glass {
        GlassPress::Nobody => return Some(vec![0]),
        GlassPress::Glass(at) => (1, at),
        GlassPress::Outside(at) if external => (2, at),
        GlassPress::Outside(_) => return Some(vec![2]),
    };
    let mut frame = page.control_frame(at).ok()?;
    let snapshot = page.snapshot().ok()?;
    if tag == 1 {
        let element = snapshot.layout.element(at as usize)?;
        let shifted = snapshot.layout.shifted_frame(element);
        let base = snapshot.layout.layout.tree.n(element).frame;
        frame.x += base.x - shifted.x;
        frame.y += base.y - shifted.y;
    }
    let session = snapshot.session;
    let items = session.instances();
    let item = items.get(at as usize)?;
    let mut out = frame::Writer(vec![tag]);
    out.u32(item.node.0)?;
    out.u32(crate::mac_display::name(items, at as usize))?;
    out.floats(&[frame.x, frame.y, frame.width, frame.height])?;
    if tag == 2 {
        host::append_press(session, at, &mut out.0)?;
    }
    Some(out.0)
}

fn theme(live: &mut LivePage, colors: Input<'_>, backdrop: Input<'_>) -> Option<()> {
    let Input::Record(entries) = colors else { return None };
    let (backdrop, phase) = wallpaper(backdrop)?;
    let env = input::appearance(live.library.environment(), entries)?;
    live.page.defer_environment(env).ok()?;
    live.page.set_wallpaper(backdrop, phase);
    if let Some(hosted) = &mut live.metrics.hosted { hosted.context = None; }
    let affected = live.page.clear_host_text_layouts();
    if !affected.is_empty() {
        live.metrics.forget_hosted_texts(live.page.session(), &affected);
    }
    Some(())
}

fn fit_surface(live: &mut LivePage, surface: &mut Surface, reason: &mut Reason) -> Option<()> {
    let size = surface.viewport;
    if size.width == f64::INFINITY || size.height == f64::INFINITY {
        let measured = live.metrics.proposal(&mut live.page, surface, size, None, reason)?;
        if size.width == f64::INFINITY { surface.viewport.width = measured.width; }
        if size.height == f64::INFINITY { surface.viewport.height = measured.height; }
    }
    Some(())
}

pub(super) fn request(id: u64, data: &[u8]) -> LoomBridgeAnswer {
    reply(id, |guard, reason| {
        let live = guard.as_mut()?;
        packet(data, |root| {
            let request = list(root)?;
            let snap = live.page.snapshot().ok()?;
            let session = snap.session;
            let before = session.revision();
            let mut drop_result = None;
            let mut pointer_result = None;
            let mut flights = frame::Writer(Vec::new());
            let mut prefix = frame::Writer(Vec::new());
            let mut revision_result = None;
            let mut placement = None;
            let mut positions = None;
            let mut record = None;
            let (request, profile) = match request {
                [req @ .., Input::Text("profile")] if matches!(req.first(), Some(Input::Text("send"))) => (req, true),
                _ => (request, false),
            };
            #[cfg(feature = "language-server")]
            let probe = profile.then(loom_runtime::probe::Probe::start);
            match *request {
                #[cfg(feature = "language-server")]
                [Input::Text("openingProfile")] => {
                    return Some(std::mem::take(&mut live.metrics.hosted.as_mut()?.opening_profile));
                }
                [Input::Text("present"), generation, revision, Input::Bool(success)] => {
                    let generation = integer::<u64>(generation)?;
                    let revision = integer(revision)?;
                    *reason = Reason::Stale;
                    if generation != id { return None }
                    live.present(revision, success)?;
                    return Some(live.stamp(id, revision).0);
                }
                [Input::Text(mode @ ("readShared" | "listCount")), index] => {
                    let value = *session.state().get(integer::<usize>(index)?)?;
                    let mut out = frame::Writer(Vec::new());
                    if mode == "listCount" {
                        let count = match value {
                            Value::List(range) => Value::Int(i64::from(range.count)),
                            _ => Value::Null,
                        };
                        out.value(session.values(), count, 0)?;
                    } else {
                        shared(&mut out, session.values(), value)?;
                    }
                    return Some(out.0);
                }
                [Input::Text("stateChanges"), cursor] => {
                    let since = match cursor {
                        Input::Null => before,
                        Input::List([generation, revision]) => {
                            let revision = integer(*revision)?;
                            if integer::<u64>(*generation)? != id || revision > before {
                                *reason = Reason::Stale;
                                return None;
                            }
                            revision
                        }
                        _ => return None,
                    };
                    let mut out = frame::Writer(Vec::with_capacity(20));
                    out.u64(id)?;
                    out.u64(before)?;
                    changed_slots(&mut out, session, since)?;
                    return Some(out.0);
                }
                [Input::Text("changed"), index, Input::List(known)] => {
                    let mut out = frame::Writer(Vec::new());
                    for (slot, &known) in (integer(index)?..).zip(known.iter()) {
                        changed(&mut out, session, SlotId(slot), integer(known)?)?;
                    }
                    return Some(out.0);
                }
                [Input::Text("rowItems"), node] => {
                    let mut out = frame::Writer(Vec::new());
                    out.value(session.values(), session.lazy_items(integer(node)?).unwrap_or(Value::Null), 0)?;
                    return Some(out.0);
                }
                [Input::Text("read"), index] => {
                    let mut out = frame::Writer(Vec::new());
                    if matches!(index, Input::Null) {
                        out.count(session.state().len())?;
                        for &value in session.state() {
                            out.value(session.values(), value, 0)?;
                        }
                    } else {
                        out.value(
                            session.values(),
                            *session.state().get(integer::<usize>(index)?)?,
                            0,
                        )?;
                    }
                    return Some(out.0);
                }
                [Input::Text(mode @ ("eval" | "evalShared" | "evalProfile")), index, args] => {
                    let expression = ExprId(integer(index)?);
                    let args = list(args)?;
                    let state = if mode == "evalShared" { session.state().to_vec() } else { Vec::new() };
                    #[cfg(feature = "language-server")]
                    let probe = (mode == "evalProfile").then(loom_runtime::probe::Probe::start);
                    let result = live
                        .page
                        .with_session(|s| {
                            s.evaluate(expression, args, |values, value| {
                                let mut out = frame::Writer(Vec::new());
                                if mode == "evalShared" {
                                    if let Some(slot) = values.snapshot_slot(value) {
                                        out.0.push(9);
                                        out.0.extend_from_slice(&slot.0.to_le_bytes());
                                        return Ok(Some(out.0));
                                    }
                                    let is_list = matches!(value, Value::List(_));
                                    if let Some(slot) = state.iter().position(|&kept| is_list && kept == value) {
                                        return Ok(out.byte(11).and_then(|()| out.count(slot)).map(|()| out.0));
                                    }
                                }
                                Ok(out.value(values, value, 0).map(|()| out.0))
                            })
                        })
                        .ok()??;
                    #[cfg(feature = "language-server")]
                    if let Some(probe) = probe {
                        let mut out = frame::Writer(result);
                        out.profile(probe)?;
                        return Some(out.0);
                    }
                    return Some(result);
                }
                [Input::Text("holdRow"), owner, ref position @ ..] => {
                    let (key, offset, once) = match *position {
                        [key, offset, Input::Bool(once)] => (Some(key), number(offset)?, once),
                        [] => (None, 0., false),
                        _ => return None,
                    };
                    let scroll = match owner {
                        Input::Int(at) => Some(u32::try_from(at).ok()?),
                        Input::Null => if key.is_some() { Some(live.page.scroll_instance(None)?) } else { None },
                        _ => Some(queries::row_scope(&snap, id, owner, reason)??),
                    };
                    if let Some(at) = scroll {
                        *reason = Reason::Stale;
                        let e = snap.layout.element(at as usize)?;
                        let tree = &snap.layout.layout.tree;
                        if !tree.is_live(e) || tree.n(e).kind != loom_runtime::layout::tree::Kind::Scroll { return None }
                    }
                    live.page.hold_row(scroll, key, offset, once).ok()?;
                    return Some(vec![1]);
                }
                [Input::Text("writeField"), Input::List(&[Input::Int(generation), Input::Int(field)]), Input::Text(text)] => {
                    *reason = Reason::Stale;
                    if generation as u64 != id || !live.page.write_host_field(loom_runtime::identity::InstanceId(field as u64), text, live.surface, &mut live.metrics).ok()? {
                        return None;
                    }
                }
                [Input::Text("focusKey"), Input::Int(identity), Input::Text(key), Input::Bool(repeats)] => {
                    *reason = Reason::Stale;
                    super::interaction::focus_key(live, identity, key, repeats)?;
                }
                [Input::Text(command @ ("pointer" | "pointerWithRipples" | "pointerDown")), event, wx, wy, mods, now, Input::Bool(buttons), threshold, age, ref external @ ..] if matches!(external, [] | [Input::Bool(_)]) => {
                    use loom_runtime::controls::{Point, actions::Tap, batch::{Change, Input as Control, TimedInput}, page::PointerRoute};
                    let parts = list(event)?;
                    let mut policy = None;
                    let mut fired = false;
                    let mut event = match *parts {
                        [Input::Int(0), _, _, _, Input::Bool(window), Input::Bool(topmost)] => {
                            policy = Some((window, topmost));
                            super::interaction::control(Input::List(&parts[..4]))?
                        }
                        [Input::Int(12), x, y, Input::Bool(shown)] => {
                            fired = true;
                            Control::CheckHold { point: Point { x: number(x)?, y: number(y)? }, window_hit: shown, shown }
                        }
                        _ => super::interaction::control(event)?,
                    };
                    if live.page.checks_window() {
                        match &mut event {
                            Control::Release { point, window_local, cancelled: false } => *window_local = live.page.window_press_local(*point).ok()?,
                            Control::CheckHold { point, window_hit, .. } => *window_hit = live.page.window_press_local(*point).ok()?.is_some(),
                            _ => {}
                        }
                    }
                    let point = match event {
                        Control::ClickPress { point, .. } | Control::Hover { point, .. } => Some(point),
                        Control::MovePress { .. } | Control::Release { .. } | Control::CheckHold { .. } | Control::DoubleTap { .. } | Control::CancelPress | Control::HoverAction { .. } | Control::LeaveLook
                        | Control::Wheel { .. } | Control::ContextMenu { .. } | Control::Pinch { .. }
                        | Control::DragBegin { .. } | Control::DragMove { .. } | Control::DragEnd { .. } => None,
                        _ => return None,
                    };
                    let probe = match event {
                        Control::Release { point, cancelled: false, .. } if live.page.holding_text() => Some(point),
                        Control::ContextMenu { point, .. } => Some(point),
                        _ => point,
                    };
                    let (route, hit) = match probe {
                        Some(p) => live.pointer_target(p, matches!(event, Control::ClickPress { .. }), command == "pointer")?,
                        None => (PointerRoute::Page, None),
                    };
                    if route == PointerRoute::Platform && point.is_some() { return None; }
                    let glass = if let Control::ClickPress { point, .. } = event {
                        let (glass, opening) = live.page.press_targets(point).ok()?;
                        if command == "pointerDown" {
                            prefix.count(0)?;
                            if let Some(hit) = opening {
                                super::queries::write_hit(&mut live.page, hit, &mut prefix, false)?;
                                let size = u32::try_from(prefix.0.len() - 4).ok()?;
                                prefix.0[..4].copy_from_slice(&size.to_le_bytes());
                            }
                        }
                        glass_press(&mut live.page, glass, matches!(external, [Input::Bool(true)]))
                    } else if command == "pointerDown" {
                        return None;
                    } else {
                        None
                    };
                    let mut surface = live.surface;
                    surface.now = number(now)?;
                    if fired && let Some(due) = live.page.row_hold().map(|(due, _)| due).or_else(|| live.page.hold_deadline()) {
                        surface.now = surface.now.max(due);
                    }
                    let modifiers = integer(mods)?;
                    let window = Point { x: number(wx)?, y: number(wy)? };
                    let allows_focus = match event { Control::ClickPress { point, .. } => !live.page.declines_focus_at(point).ok()?, _ => false };
                    let held_thumb = live.page.holds_scroll_thumb();
                    let revision = live.page.snapshot().ok()?.revision;
                    live.page.set_keeps_hovered(true);
                    let mut inputs = [TimedInput { time: surface.now, event }; 4];
                    let first = super::interaction::press_handler(event);
                    let second = super::interaction::second_click(&live.page, parts);
                    let drag = match event {
                        Control::ClickPress { point, .. } if route == PointerRoute::Drag => Some(Control::DragBegin { point }),
                        Control::MovePress { point, .. } => Some(Control::DragMove { point, threshold: number(threshold)?, modifiers }),
                        Control::Release { point, .. } => Some(Control::DragEnd { point, threshold: number(threshold)?, modifiers }),
                        _ => None,
                    };
                    let sample_time = surface.now - number(age)?;
                    let mut start = 3;
                    for event in [drag, second, first].into_iter().flatten() {
                        start -= 1;
                        inputs[start] = TimedInput { time: sample_time, event };
                    }
                    let selection = hit.as_ref().is_some_and(|h| h.selectable);
                    let shape = hit.as_ref().and_then(text_hit::TextHit::cursor).map(str::to_owned);
                    let menu = if matches!(event, Control::ContextMenu { .. }) { hit.as_ref().and_then(text_hit::TextHit::action) } else { None };
                    let (snapshot, changes) = if let Some(action) = menu {
                        live.page.perform_text_action(action, "menu", &mut live.metrics).ok()?;
                        (live.page.snapshot().ok()?, &[][..])
                    } else {
                        live.metrics.pointer_hit = hit;
                        let result = live.page.step_inputs(&[], &inputs[start..], surface, &mut live.metrics,
                            |_, local, _| Tap { local: local.unwrap_or_default(), window, modifiers });
                        live.metrics.pointer_hit = None;
                        result.ok()?
                    };
                    let picked = changes.iter().find_map(|change| {
                        let Change::Pick { instance, index } = *change else { return None };
                        let item = snapshot.session.instances().get(instance as usize)?;
                        (item.kind == loom_runtime::layout::tree::Kind::Segments as u8).then_some((item.identity.0, index))
                    });
                    let uncovered = changes.iter().find_map(|change| {
                        let Change::Uncover { instance, .. } = *change else { return None };
                        Some(snapshot.session.instances().get(instance as usize)?.identity.0)
                    });
                    let changed = revision != snapshot.revision || !changes.is_empty() || live.metrics.missing
                        || snapshot.moves_on && !matches!(event, Control::Hover { .. });
                    let handled = match event {
                        Control::Wheel { .. } => changes.iter().any(|change| matches!(change, Change::Consumed)),
                        Control::Pinch { .. } => changes.iter().any(|change| matches!(change, Change::Pinch { .. })),
                        Control::DragMove { .. } | Control::DragEnd { .. } => changes.iter().any(|change| matches!(change, Change::Drag { .. })),
                        _ => false,
                    };
                    if let Some((window, topmost)) = policy {
                        live.page.check_press_target(window, topmost);
                    }
                    let monitors = matches!(event, Control::ClickPress { .. } | Control::Release { .. } | Control::CancelPress
                        | Control::Pinch { .. } | Control::DragBegin { .. } | Control::DragEnd { .. })
                        && live.page.monitors_pinches().ok()?;
                    let flags = u8::from(allows_focus) | u8::from(monitors) << 1 | u8::from(handled) << 2 | u8::from(selection) << 3
                        | u8::from(live.page.checks_window()) << 4 | u8::from(route == PointerRoute::Editor) << 5
                        | u8::from(held_thumb || live.page.holds_scroll_thumb()) << 7;
                    live.surface = surface;
                    let hold = match event {
                        Control::ClickPress { .. } => live.page.row_hold().map(|(_, delay)| delay)
                            .or_else(|| live.page.hold_deadline().map(|due| (due - surface.now).max(0.))),
                        _ => None,
                    };
                    let cursor = match (shape, point) {
                        (Some(name), _) => name,
                        (_, Some(at)) => live.page.cursor_at(at, buttons).ok()?.unwrap_or("").to_owned(),
                        _ => String::new(),
                    };
                    pointer_result = Some((changed, flags, cursor, hold, glass, picked, uncovered));
                }
                [Input::Text("drop"), Input::Text(phase), x, y, kinds, Input::List(paths), Input::Text(content), Input::Text(board)] => {
                    use loom_runtime::controls::{Point, drops::{DropContents, DropKinds}};
                    let point = Point { x: number(x)?, y: number(y)? };
                    let paths = paths.iter().map(|&path| text(path).map(str::to_owned)).collect::<Option<Vec<_>>>()?;
                    let drop = DropContents { kinds: DropKinds::from_bits(integer(kinds)?)?, files: paths, text: content.to_owned(), board: board.to_owned() };
                    drop_result = Some(match phase {
                        "over" => live.page.drag_over(point, &drop, live.surface, &mut live.metrics).ok()?,
                        "land" => live.page.drop_at(point, &drop, live.surface, &mut live.metrics).ok()?,
                        "leave" => { live.page.drag_left(&drop, live.surface, &mut live.metrics).ok()?; false }
                        _ => return None,
                    });
                }
                [Input::Text("projectChanges"), rows] => {
                    live.page.project_changes(projected_rows(rows)?, None).ok()?;
                }
                [Input::Text("projectChanges"), rows, Input::Int(id)] => {
                    live.page.project_changes(projected_rows(rows)?, Some(loom_runtime::identity::InstanceId(id as u64))).ok()?;
                }
                [Input::Text("leaseLists"), Input::List(nodes)] => {
                    let nodes = nodes.iter().copied().map(integer).collect::<Option<Vec<u32>>>()?;
                    live.page.with_session(|s| s.lease_lists(nodes)).ok()?;
                    return Some(vec![1]);
                }
                [Input::Text("retireRows"), Input::List(nodes)] => {
                    let nodes = nodes.iter().copied().map(integer).collect::<Option<Vec<u32>>>()?;
                    let gone = live.library.released_rows(session, &nodes)?;
                    let mut w = frame::Writer(Vec::new());
                    for row in gone { w.put(&row.to_le_bytes())?; }
                    return Some(w.0);
                }
                [Input::Text("placedTree"), settings, Input::List(changes)] => {
                    let mut surface = surface(settings)?;
                    let events = changes.iter().map(|&entry| {
                        let &[slot, value] = list(entry)? else { return None };
                        Some(Event::Set(SlotId(integer(slot)?), value))
                    }).collect::<Option<Vec<_>>>()?;
                    if !events.is_empty() {
                        live.page.with_session(|s| s.step(&events)).ok()?;
                    }
                    fit_surface(live, &mut surface, reason)?;
                    perform(live, surface, &[], &[], Output::Advance)?;
                    let snapshot = live.page.snapshot().ok()?;
                    let mut w = frame::Writer(Vec::new());
                    super::queries::write_row_tree(snapshot.session, snapshot.layout, 0, &mut w)?;
                    return Some(w.0);
                }
                [Input::Text("place"), settings, Input::List(options), Input::List(previous), Input::List(kept), Input::Bool(later), step, margin] => {
                    let &[Input::Bool(holds_hidden_pages), Input::Bool(resize), Input::Bool(reflow), resize_margin, least, per_view, Input::Bool(fractional), Input::List(hints), ref motion @ ..] = options else { return None };
                    let curve = match motion {
                        [] | [Input::Null] => None,
                        [event] => {
                            let Event::Animate(curve) = super::event(*event, &mut std::iter::empty())? else { return None };
                            Some(curve)
                        }
                        _ => return None,
                    };
                    let heights = row_heights(hints)?;
                    let options = loom_runtime::page::HostPlacement {
                        heights,
                        holds_hidden_pages, resize, reflow, fractional, curve,
                        margin: number(resize_margin).filter(|n| n.is_finite() && *n >= 0.)?,
                        least_pass_limit: integer(least)?,
                        measures_per_view: integer::<usize>(per_view)?.min(64),
                    };
                    let margin = match margin { Input::Null => None, _ => Some(number(margin).filter(|m| m.is_finite() && *m >= 0.)?) };
                    let step = integer::<u8>(step).filter(|&s| s <= 2)?;
                    let kept = kept.iter().map(|&entry| {
                        let &[Input::Int(id), index] = list(entry)? else { return None };
                        Some((id as u64, integer(index)?))
                    }).collect::<Option<Vec<_>>>()?;
                    let previous = previous.iter().map(|&row| {
                        let &[node, id, x, y, shown, keep, offset, reveal, Input::Bool(elastic), Input::Bool(stuck)] = list(row)? else { return None };
                        let values = [number(x)?, number(y)?, number(shown)?, number(keep)?, number(offset)?, number(reveal)?];
                        if !values[..5].iter().all(|v| v.is_finite()) || values[5].is_infinite() { return None }
                        let id = match id { Input::Int(id) => Some(id as u64), Input::Null => None, _ => return None };
                        Some((integer(node)?, id, values, elastic, stuck))
                    }).collect::<Option<Vec<_>>>()?;
                    live.page.set_host_insets(insets(settings)?).ok()?;
                    live.page.set_host_rows(host_rows(settings)?);
                    let layout = &live.page.snapshot().ok()?.layout.layout;
                    let before = [layout.measure_count, layout.place_count, layout.arrange_count, layout.move_count, layout.list_walks];
                    if live.presented == Some(0) { live.presented = None; }
                    let surface = surface(settings)?;
                    if let Some(hosted) = &mut live.metrics.hosted { hosted.prepare(&mut live.page, &surface); }
                    live.page.place_host_frames(&mut live.metrics, surface, options, &previous, kept, (later, step, margin)).ok()?;
                    let layout = &live.page.snapshot().ok()?.layout.layout;
                    let after = [layout.measure_count, layout.place_count, layout.arrange_count, layout.move_count, layout.list_walks];
                    let flags = u8::from(live.page.snapshot().ok()?.layout.awaits_rows())
                        | (u8::from(layout.has_deferred_resize()) << 1)
                        | (u8::from(layout.rows_resized) << 2);
                    placement = Some((before, after, flags));
                    if live.metrics.missing { return None; }
                }
                [Input::Text("render"), settings, moved, ref args @ ..] => {
                    let (appearance, motion) = match args {
                        [Input::List([colors, backdrop]), rest @ ..] => (Some((*colors, *backdrop)), rest),
                        _ => (None, args),
                    };
                    let events = match motion {
                        [] => None,
                        [duration] => {
                            let duration = number(*duration).filter(|&t| t.is_finite() && t > 0.)?;
                            Some([Event::Animate(Curve::named("easeOut", duration, 0.)), Event::Refresh])
                        }
                        _ => return None,
                    };
                    let scrolls = list(moved)?
                        .iter()
                        .map(|&entry| {
                            let &[instance, delta, ref origin @ ..] = list(entry)? else { return None };
                            let instance = integer::<u32>(instance)?;
                            let distance = match origin {
                                [] => number(delta)?,
                                &[start] => {
                                    let view = live.page.snapshot().ok()?.layout;
                                    let e = view.element(instance as usize)?;
                                    let current = view.layout.tree.scroll(e)?;
                                    let before = live.scrolls.anchor_shifts.get(&view.identity(e)).copied().unwrap_or_default();
                                    let shifted = current.anchor_shift - before;
                                    number(delta)? + (number(start)? - current.offset.y) + shifted
                                }
                                _ => return None,
                            };
                            Some(Scroll { instance, distance })
                        })
                        .collect::<Option<Vec<_>>>()?;
                    let mut surface = surface(settings)?;
                    if surface.layout_only { surface.now = live.surface.now; }
                    let (insets, rows, pause) = (insets(settings)?, host_rows(settings)?, loop_pause(settings)?);
                    if let Some((colors, backdrop)) = appearance {
                        live.page.validate_render(surface, &scrolls, insets).ok()?;
                        theme(live, colors, backdrop)?;
                    }
                    live.page.set_host_insets(insets).ok()?;
                    live.page.set_looks_ahead(looks_ahead(settings));
                    let flags: u32 = integer(*list(settings)?.get(5)?)?;
                    live.page.set_flat_tabs(flags & 2048 != 0);
                    live.page.set_tab_motion(flags & 131072 != 0);
                    live.page.set_host_rows(rows);
                    live.page.set_loop_pause(pause);
                    if let Some(names) = host_texts(settings)? {
                        let affected = live.page.set_host_texts(&names);
                        if !affected.is_empty() { live.metrics.forget_hosted_texts(live.page.session(), &affected); }
                    }
                    let pending = live.page.begin_host_frame();
                    let events: &[Event<'_>] = match &events {
                        Some(events) => events,
                        None if pending => &[Event::Refresh],
                        None => &[],
                    };
                    fit_surface(live, &mut surface, reason)?;
                    perform(live, surface, events, &scrolls, Output::Advance)?;
                    let shown = live.page.snapshot().ok()?;
                    if shown.layout.asks_for_more() && shown.session.effects().is_empty() {
                        perform(live, surface, &[], &[], Output::Advance)?;
                    }
                }
                [Input::Text("theme"), colors, backdrop] => theme(live, colors, backdrop)?,
                [Input::Text("mediaChanged"), Input::List(names)] => {
                    super::media_slots::changed(&mut live.page, names)?;
                    return Some(vec![1]);
                }
                [Input::Text("rowHeights"), Input::List(hints)] => {
                    live.page.set_host_heights(row_heights(hints)?);
                    return Some(vec![1]);
                }
                [Input::Text("rowMoves"), flags, backdrop] => {
                    let backdrop = match backdrop {
                        Input::Text(token) => Some(token),
                        Input::Null => None,
                        _ => return None,
                    };
                    let flags = integer::<u8>(flags)?;
                    live.page.suppress_row_motion(flags & 2 != 0);
                    live.page.hold_row_content(flags & 4 != 0);
                    live.page.follow_row_moves(flags & 1 != 0, backdrop);
                    return Some(vec![1]);
                }
                [Input::Text("swipes"), Input::List(rows)] => {
                    let rows = rows.iter().map(|&row| super::swipes::read(row)).collect::<Option<Vec<_>>>()?;
                    live.page.restore_swiped_rows(rows);
                    return Some(vec![1]);
                }
                [Input::Text("bindings"), Input::List(entries)] => {
                    let bindings = entries.iter().copied().map(binding).collect::<Option<Vec<_>>>()?;
                    live.page.with_session(|s| s.replace_bindings(&bindings)).ok()?;
                    return Some(vec![1]);
                }
                [Input::Text("suspend")] => {
                    live.page.suspend_sources();
                    return Some(vec![1]);
                }
                [Input::Text("resume")] => live.page.with_session(|s| s.activate_sources()).ok()?,
                [Input::Text("awaiting"), request, branch] => {
                    let waiting = session.awaiting(integer(request)?, integer(branch)?);
                    *reason = Reason::Stale;
                    return waiting.then(Vec::new);
                }
                [Input::Text("timers")] => {
                    let timers = session.timers();
                    let mut out = frame::Writer(Vec::new());
                    out.count(timers.len())?;
                    for (id, kind, key) in timers {
                        out.u64(id)?;
                        out.byte(kind)?;
                        out.byte(u8::from(key.is_some()))?;
                        if let Some(key) = key { out.string(key)?; }
                    }
                    return Some(out.0);
                }
                [Input::Text("awaits")] => {
                    let pending = session.pending_awaits();
                    let mut out = frame::Writer(Vec::new());
                    out.count(pending.len())?;
                    for (id, exclusive, timed, target) in pending {
                        out.u64(id)?;
                        out.byte(u8::from(exclusive))?;
                        out.byte(u8::from(timed))?;
                        out.string(target)?;
                    }
                    return Some(out.0);
                }
                [Input::Text("awaitTimeout"), seconds] => {
                    let seconds = number(seconds)?;
                    live.page.with_session(|s| s.set_default_await_timeout(seconds)).ok()?;
                    return Some(vec![1]);
                }
                [Input::Text("waive"), id] => {
                    let id = integer(id)?;
                    live.page
                        .with_session(|s| {
                            s.waive_timeout(id);
                            Ok(())
                        })
                        .ok()?;
                    return Some(vec![1]);
                }
                [Input::Text(control @ ("cancel" | "cancelAwaits"))] => {
                    live.page
                        .with_session(|s| {
                            if control == "cancel" {
                                s.cancel_timers();
                            } else {
                                s.cancel_awaits();
                            }
                            Ok(())
                        })
                        .ok()?;
                    return Some(vec![1]);
                }
                [Input::Text("flight"), ref args @ ..] => flights::deliver(live, args, &mut flights)?,
                [Input::Text("rule"), time, name, args, slot] => {
                    let slot = integer::<usize>(slot).filter(|&i| i < session.state().len())?;
                    let now = number(time)?;
                    let event = Event::Handler(text(name)?, list(args)?);
                    live.page.with_session(|s| s.step_at(now, vec![event], false, false, false)).ok()?;
                    let session = live.page.snapshot().ok()?.session;
                    let mut writer = frame::Writer(Vec::with_capacity(32));
                    writer.floats(&[session.next_deadline().unwrap_or(f64::INFINITY)])?;
                    writer.value(session.values(), *session.state().get(slot)?, 0)?;
                    return Some(writer.0);
                }
                [Input::Text("tick"), id] => {
                    let event = Event::Timer(integer(id)?);
                    if !session.accepts_callback(&event) {
                        *reason = Reason::Stale;
                        return None;
                    }
                    live.page.with_session(|s| s.step(&[event])).ok()?;
                }
                [Input::Text("send"), time, input, ref options @ ..] => {
                    let (hosted, tracing) = match options {
                        [] => (false, false),
                        [Input::Bool(enabled)] => (*enabled, false),
                        [Input::Bool(enabled), Input::Bool(trace)] => (*enabled, *trace),
                        _ => return None,
                    };
                    let now = number(time)?;
                    let (input, asked) = match list(input)? {
                        [event @ .., Input::Int(11), _, _, Input::Text(_), Input::List(_)] if !event.is_empty() => {
                            let (event, curve) = list(input)?.split_at(event.len());
                            (Input::List(event), Some(super::event(Input::List(curve), &mut std::iter::empty())?))
                        }
                        _ => (input, None),
                    };
                    let input = match list(input)? {
                        [Input::Int(0), slot, Input::Record(_), Input::Bool(true)] => {
                            record = Some((SlotId(integer(*slot)?), Vec::new()));
                            Input::List(&list(input)?[..3])
                        }
                        [Input::Int(7), slot, Input::Null, _, _, Input::Bool(true)] => {
                            let Value::List(rows) = session.state().get(integer::<usize>(*slot)?)? else { return None };
                            positions = Some((rows.count, 0, Vec::new()));
                            Input::List(&list(input)?[..5])
                        }
                        _ => input,
                    };
                    let ops = match *list(input)? {
                        [Input::Int(7), _, _, _, entries] => list(entries)?
                            .iter()
                            .copied()
                            .map(list_operation)
                            .collect::<Option<Vec<_>>>()?,
                        _ => Vec::new(),
                    };
                    if positions.is_some() && ops.iter().any(|op| matches!(op, ListOp::Splice { .. })) {
                        return None;
                    }
                    let command = match *list(input)? {
                        [Input::Int(9), action, args, Input::Text(name), Input::Bool(true)] => {
                            Event::UserAction(ActionId(integer(action)?), list(args)?, name)
                        }
                        [Input::Int(9), action, args, Input::Text(name)] => {
                            Event::ActionFor(ActionId(integer(action)?), list(args)?, name)
                        }
                        [Input::Int(9), action, args] | [Input::Int(9), action, args, Input::Null] => {
                            Event::Action(ActionId(integer(action)?), list(args)?)
                        }
                        [Input::Int(12), slot, Input::Null, _, _, rows] => Event::Set(SlotId(integer(slot)?), rows),
                        [Input::Int(12), slot, _, head, tail, items] => Event::Edit {
                            slot: SlotId(integer(slot)?),
                            head: integer(head)?,
                            tail: integer(tail)?,
                            items: list(items)?,
                        },
                        _ => event(input, &mut std::iter::once(ops.as_slice()))?,
                    };
                    if !session.accepts_callback(&command) {
                        *reason = Reason::Stale;
                        return None;
                    }
                    if matches!(command, Event::Refresh)
                        && let Some(host) = &mut live.metrics.hosted
                        && !host.controls.is_empty()
                    {
                        host.controls.clear();
                        live.page.invalidate_host_layout();
                    }
                    let action = matches!(command, Event::Action(..) | Event::ActionFor(..) | Event::UserAction(..));
                    let written = match *list(input)? {
                        [Input::Int(12), slot, known, ..] => Some((SlotId(integer(slot)?), optional_integer(known)?)),
                        _ => None,
                    };
                    live.page
                        .with_session(|s| {
                            let was = written.and_then(|(slot, _)| s.slot_revision(slot));
                            let current = s.next_deadline().is_none_or(|due| due > now);
                            let stale = written.is_some_and(|(_, known)| known.is_some() && (known != was || !current));
                            if stale || matches!(command, Event::Clock(_)) {
                                s.step_at(now, Vec::new(), hosted, tracing, false)?;
                                revision_result = stale.then_some(0);
                                return Ok(());
                            }
                            let events = asked.into_iter().chain([command]).collect();
                            let edits = s.step_at(now, events, hosted, tracing, (positions.is_some() || record.is_some()) && current)?;
                            if let Some((_, count, resolved)) = &mut positions {
                                let expected = ops.len() + ops.iter().filter(|op| matches!(op, ListOp::Move { .. })).count();
                                if current && edits.len() == expected {
                                    *resolved = edits;
                                    *count = ops.len();
                                }
                            } else if let Some((_, fields)) = &mut record {
                                *fields = edits;
                            }
                            revision_result = written.map(|(slot, known)| s.slot_revision(slot).filter(|_| known.is_some() || s.slot_revision(slot) != was).unwrap_or(0));
                            Ok(())
                        })
                        .map_err(|error| {
                            if let loom_runtime::values::Error::Limit(limit) = error {
                                *reason = match limit {
                                    "timer limit" => Reason::TimerLimit,
                                    "action instruction limit" => Reason::ActionLimit,
                                    "instruction limit" if action => Reason::ExpressionLimit,
                                    "value arena" => Reason::ArenaLimit,
                                    "state memory limit" => Reason::StateLimit,
                                    "element count" => Reason::ElementLimit,
                                    "evaluation time" => Reason::TimeLimit,
                                    "frame work" | "instruction limit" => Reason::FrameLimit,
                                    _ => *reason,
                                };
                            }
                        })
                        .ok()?;
                }
                _ => return None,
            }
            let session = live.page.snapshot().ok()?.session;
            if profile {
                let mut out = frame::Writer(Vec::new());
                #[cfg(feature = "language-server")]
                if let Some(probe) = probe { out.profile(probe)?; }
                prefix.count(out.0.len())?;
                prefix.put(&out.0)?;
            }
            let mut reply = outcome(session, before, prefix)?;
            if let Some((slot, fields)) = record {
                let mut writer = frame::Writer(reply);
                writer.count(fields.len())?;
                if !fields.is_empty() {
                    let Value::Record(id) = *session.state().get(slot.0 as usize)? else { return None };
                    let values = session.values();
                    let keys = values.record(id).ok()?.0;
                    for index in fields { writer.string(values.string(*keys.get(index)?).ok()?)?; }
                }
                return Some(writer.0);
            }
            if let Some((old, count, resolved)) = positions {
                let mut writer = frame::Writer(reply);
                writer.u32(old)?;
                writer.count(count)?;
                for position in resolved { writer.count(position)?; }
                return Some(writer.0);
            }
            reply.extend(flights.0);
            reply.extend(drop_result.map(u8::from));
            reply.extend(revision_result.into_iter().flat_map(u64::to_le_bytes));
            if let Some((before, after, flags)) = placement {
                for (start, end) in before.into_iter().zip(after) {
                    reply.extend(u32::try_from(end.checked_sub(start)?).ok()?.to_le_bytes());
                }
                reply.push(flags);
            }
            if let Some((changed, flags, cursor, hold, glass, picked, uncovered)) = pointer_result {
                let mut writer = frame::Writer(reply);
                writer.byte(changed.into())?;
                writer.byte(flags | u8::from(picked.is_some()) << 6)?;
                writer.string(&cursor)?;
                writer.floats(&[hold.unwrap_or(-1.)])?;
                if let Some((id, index)) = picked { writer.u64(id)?; writer.count(index)?; }
                if let Some(glass) = glass { writer.put(&glass)?; }
                if let Some(id) = uncovered { writer.u64(id)?; }
                return Some(writer.0)
            }

            Some(reply)
        })
    })
}
