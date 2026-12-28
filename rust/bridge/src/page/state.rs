use super::*;
use loom_runtime::model::{ActionId, ExprId, Value};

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

fn outcome(session: &Session<'_>, before: u64, mut out: frame::Writer) -> Option<Vec<u8>> {
    out.u32(session.animation_ms())?;
    out.floats(&[session.next_deadline().unwrap_or(f64::INFINITY)])?;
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
            let mut positions = None;
            match *request {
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
                [Input::Text("changed"), index, Input::List(known)] => {
                    let mut out = frame::Writer(Vec::new());
                    for (slot, &known) in (integer(index)?..).zip(known.iter()) {
                        changed(&mut out, session, SlotId(slot), integer(known)?)?;
                    }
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
                [Input::Text(mode @ ("eval" | "evalShared")), index, args] => {
                    let expression = ExprId(integer(index)?);
                    let args = list(args)?;
                    let state = session.state().to_vec();
                    return live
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
                        .ok()?;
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
                    let revision = live.page.snapshot().ok()?.revision;
                    live.page.set_keeps_hovered(true);
                    let mut inputs = [TimedInput { time: surface.now, event }; 3];
                    let first = super::interaction::press_handler(event);
                    let drag = match event {
                        Control::ClickPress { point, .. } if route == PointerRoute::Drag => Some(Control::DragBegin { point }),
                        Control::MovePress { point, .. } => Some(Control::DragMove { point, threshold: number(threshold)?, modifiers }),
                        Control::Release { point, .. } => Some(Control::DragEnd { point, threshold: number(threshold)?, modifiers }),
                        _ => None,
                    };
                    let sample_time = surface.now - number(age)?;
                    let mut start = 2;
                    for event in [drag, first].into_iter().flatten() {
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
                        | u8::from(live.page.checks_window()) << 4 | u8::from(route == PointerRoute::Editor) << 5;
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
                    pointer_result = Some((changed, flags, cursor, hold, glass, picked));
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
                [Input::Text("render"), settings, moved, ref motion @ ..] => {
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
                            let &[instance, distance] = list(entry)? else {
                                return None;
                            };
                            Some(Scroll {
                                instance: integer(instance)?,
                                distance: number(distance)?,
                            })
                        })
                        .collect::<Option<Vec<_>>>()?;
                    live.page.set_host_insets(insets(settings)?).ok()?;
                    live.page.set_looks_ahead(looks_ahead(settings));
                    live.page.set_flat_tabs(integer::<u16>(*list(settings)?.get(5)?)? & 2048 != 0);
                    live.page.set_host_rows(host_rows(settings)?);
                    live.page.set_loop_pause(loop_pause(settings)?);
                    let events = events.as_ref().map_or(&[][..], |events| &events[..]);
                    let mut surface = surface(settings)?;
                    let size = &mut surface.viewport;
                    if size.width == f64::INFINITY || size.height == f64::INFINITY {
                        if let Some(hosted) = &mut live.metrics.hosted {
                            hosted.use_resources(surface.resources);
                        }
                        live.page.fit_unbounded(&mut live.metrics, &mut surface).ok()?;
                    }
                    perform(live, surface, events, &scrolls, Output::Advance)?;
                    let shown = live.page.snapshot().ok()?;
                    if shown.layout.asks_for_more() && shown.session.effects().is_empty() {
                        perform(live, surface, &[], &[], Output::Advance)?;
                    }
                }
                [Input::Text("theme"), Input::Record(colors), backdrop] => {
                    let (backdrop, phase) = wallpaper(backdrop)?;
                    let colors = colors
                        .iter()
                        .map(|&(name, color)| {
                            let &[r, g, b, a] = list(color)? else {
                                return None;
                            };
                            Some((name, [number(r)?, number(g)?, number(b)?, number(a)?]))
                        })
                        .collect::<Option<Vec<_>>>()?;
                    let env = live.library.environment().with_palette(colors).ok()?;
                    live.page.set_wallpaper(backdrop, phase);
                    live.page.defer_environment(env).ok()?;
                }
                [Input::Text("rowMoves"), fades, backdrop] => {
                    let backdrop = match backdrop {
                        Input::Text(token) => Some(token),
                        Input::Null => None,
                        _ => return None,
                    };
                    live.page.follow_row_moves(integer::<u8>(fades)? != 0, backdrop);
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
                [Input::Text("followTold"), Input::Int(identity), index] => {
                    if !live.page.follow_told(identity as u64, None, Some(integer(index)?), &mut live.metrics).ok()? { return None; }
                }
                [Input::Text("rule"), time, name, args, slot] => {
                    let slot = integer::<usize>(slot).filter(|&i| i < session.state().len())?;
                    let now = number(time)?;
                    let event = Event::Handler(text(name)?, list(args)?);
                    live.page.with_session(|s| {
                        s.step(&[Event::Clock(now)])?;
                        s.step(&[event])
                    }).ok()?;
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
                        [Input::Int(7), slot, Input::Null, Input::Null, _, Input::Bool(true)] => {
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
                    if positions.is_some() && !ops.iter().all(|op| matches!(op, ListOp::Insert { .. } | ListOp::Remove { .. } | ListOp::Move { .. })) {
                        return None;
                    }
                    let command = match *list(input)? {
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
                    let written = match *list(input)? {
                        [Input::Int(12), slot, known, ..] => Some((SlotId(integer(slot)?), optional_integer(known)?)),
                        _ => None,
                    };
                    live.page
                        .with_session(|s| {
                            s.host_timers(hosted);
                            s.record_handlers(tracing);
                            s.step(&[Event::Clock(now)])?;
                            if matches!(command, Event::Clock(_)) {
                                return Ok(());
                            }
                            let was = written.and_then(|(slot, _)| s.slot_revision(slot));
                            if written.is_some_and(|(_, known)| known.is_some() && known != was) {
                                revision_result = Some(0);
                                return Ok(());
                            }
                            let events: Vec<_> = asked.into_iter().chain([command]).collect();
                            let mut apply = |s: &mut Session<'_>| {
                                if let Some((_, count, resolved)) = &mut positions {
                                    let current = s.revision() == before;
                                    let expected = ops.len() + ops.iter().filter(|op| matches!(op, ListOp::Move { .. })).count();
                                    *resolved = s.step_with_positions(&events)?;
                                    if current && resolved.len() == expected {
                                        *count = ops.len();
                                    } else {
                                        resolved.clear();
                                    }
                                } else {
                                    s.step(&events)?;
                                }
                                Ok(())
                            };
                            if s.effects().is_empty() { apply(s)?; } else { s.project(apply)?; }
                            revision_result = written.map(|(slot, known)| s.slot_revision(slot).filter(|_| known.is_some() || s.slot_revision(slot) != was).unwrap_or(0));
                            Ok(())
                        })
                        .map_err(|error| {
                            if error == loom_runtime::values::Error::Limit("timer limit") { *reason = Reason::TimerLimit; }
                        })
                        .ok()?;
                }
                _ => return None,
            }
            let mut reply = outcome(live.page.snapshot().ok()?.session, before, prefix)?;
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
            if let Some((changed, flags, cursor, hold, glass, picked)) = pointer_result {
                let mut writer = frame::Writer(reply);
                writer.byte(changed.into())?;
                writer.byte(flags | u8::from(picked.is_some()) << 6)?;
                writer.string(&cursor)?;
                writer.floats(&[hold.unwrap_or(-1.)])?;
                if let Some((id, index)) = picked { writer.u64(id)?; writer.count(index)?; }
                if let Some(glass) = glass { writer.put(&glass)?; }
                return Some(writer.0)
            }

            Some(reply)
        })
    })
}
