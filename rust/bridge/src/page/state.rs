use super::*;
use loom_runtime::model::{ActionId, ExprId};

fn outcome(session: &Session<'_>, before: u64) -> Option<Vec<u8>> {
    let mut out = frame::Writer(Vec::new());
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
    frame::effects(&mut out, session)?;
    Some(out.0)
}

pub(super) fn request(id: u64, data: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        let handle = find::<PageHandle>(id)?;
        let mut guard = handle.try_lock().ok()?;
        let live = guard.as_mut()?;
        packet(data, |root| {
            let request = list(root)?;
            let snap = live.page.snapshot().ok()?;
            let session = snap.session;
            let before = session.revision();
            match *request {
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
                                }
                                Ok(out.value(values, value, 0).map(|()| out.0))
                            })
                        })
                        .ok()?;
                }
                [Input::Text("render"), settings, moved] => {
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
                    live.page.set_host_rows(host_rows(settings)?);
                    perform(live, surface(settings)?, &[], &scrolls, Output::Advance)?;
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
                    live.page
                        .with_session(|s| s.refresh_environment(env))
                        .ok()?;
                }
                [Input::Text("suspend")] => {
                    live.page.suspend_sources();
                    return Some(vec![1]);
                }
                [Input::Text("resume")] => live.page.with_session(|s| s.activate_sources()).ok()?,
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
                [Input::Text("send"), time, input] => {
                    let now = number(time)?;
                    let ops = match *list(input)? {
                        [Input::Int(7), _, _, _, entries] => list(entries)?
                            .iter()
                            .copied()
                            .map(list_operation)
                            .collect::<Option<Vec<_>>>()?,
                        _ => Vec::new(),
                    };
                    let command = match *list(input)? {
                        [Input::Int(9), action, args] => {
                            Event::Action(ActionId(integer(action)?), list(args)?)
                        }
                        _ => event(input, &mut std::iter::once(ops.as_slice()))?,
                    };
                    live.page
                        .with_session(|s| {
                            s.step(&[Event::Clock(now)])?;
                            if matches!(command, Event::Clock(_)) {
                                return Ok(());
                            }
                            if s.effects().is_empty() {
                                s.step(&[command])
                            } else {
                                s.project(|s| s.step(&[command]))
                            }
                        })
                        .ok()?;
                }
                _ => return None,
            }
            outcome(live.page.snapshot().ok()?.session, before)
        })
    })
}
