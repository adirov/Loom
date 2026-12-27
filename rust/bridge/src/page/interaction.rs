use super::{Measurements, PageHandle, bytes, find, frame, input::*, library, surface};
use loom_runtime::{
    controls::{
        Point,
        actions::Tap,
        batch::{Change, Input as Control, TimedInput},
        wheel::Phase,
    },
    session::Input,
};

fn scalar(value: Input<'_>) -> Option<f64> {
    let n = number(value)?;
    n.is_finite().then_some(n)
}

fn point(x: Input<'_>, y: Input<'_>) -> Option<Point> {
    Some(Point {
        x: scalar(x)?,
        y: scalar(y)?,
    })
}

fn optional_point(v: Input<'_>) -> Option<Option<Point>> {
    match v {
        Input::Null => Some(None),
        value => {
            let &[x, y] = list(value)? else {
                return None;
            };
            Some(Some(point(x, y)?))
        }
    }
}

fn control(v: Input<'_>) -> Option<Control<'_>> {
    Some(match list(v)? {
        &[Input::Int(0), x, y, clicks] => Control::ClickPress {
            point: point(x, y)?,
            clicks: integer(clicks)?,
        },
        &[Input::Int(1), x, y, local, Input::Bool(cancelled)] => Control::Release {
            point: point(x, y)?,
            window_local: optional_point(local)?,
            cancelled,
        },
        &[Input::Int(2), x, y, leave, Input::Bool(content_changed)] => Control::Hover {
            point: point(x, y)?,
            leave_local: optional_point(leave)?,
            content_changed,
        },
        &[
            Input::Int(3),
            x,
            y,
            dx,
            dy,
            phase,
            momentum,
            Input::Bool(precise),
            mods,
            Input::Bool(inverted),
        ] => Control::Wheel {
            point: point(x, y)?,
            dx: scalar(dx)?,
            dy: scalar(dy)?,
            phase: Phase::from_flags(integer(phase)?),
            momentum: Phase::from_flags(integer(momentum)?),
            precise,
            modifiers: integer(mods)?,
            inverted,
        },
        &[Input::Int(4), Input::Text(key)] if key.len() <= 128 => Control::Key(key),
        &[Input::Int(5), Input::Bool(forward)] => Control::Traverse { forward },
        &[Input::Int(6), x, y, threshold] => Control::MovePress {
            point: point(x, y)?,
            threshold: scalar(threshold)?.max(0.),
        },
        &[Input::Int(7)] => Control::CancelPress,
        &[Input::Int(9), Input::Bool(rolls)] => Control::RollsWheel(rolls),
        &[Input::Int(10)] => Control::WheelFrame,
        &[Input::Int(8), x, y, clicks] => Control::DoubleTap {
            point: point(x, y)?,
            clicks: integer(clicks)?,
        },
        _ => return None,
    })
}

pub(crate) fn dispatch(id: u64, data: Option<&[u8]>) -> super::LoomBridgeAnswer {
    bytes(|| {
        let handle = find::<PageHandle>(id)?;
        let mut guard = handle.try_lock().ok()?;
        packet(data?, |root| {
            let [settings, measurements, context, inputs, replies @ ..] = list(root)? else {
                return None;
            };
            let &[wx, wy, mods] = list(*context)? else {
                return None;
            };
            let window = point(wx, wy)?;
            let modifiers = integer(mods)?;
            let surface = surface(*settings)?;
            let rows = list(*inputs)?;
            if rows.is_empty() || rows.len() > 32 {
                return None;
            }
            let events = rows
                .iter()
                .map(|&v| {
                    Some(TimedInput {
                        time: surface.now,
                        event: control(v)?,
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            let updates = Measurements::new(*measurements)?;
            let live = guard.as_mut()?;
            let prior = live.page.snapshot().ok()?.revision;
            let reset = surface.resources != live.surface.resources;
            let total = live.metrics.size_with(&updates, reset)?;
            live.library.replace(library::Replies::read(replies)?)?;
            live.metrics.install(updates, reset, total);
            let result =
                live.page
                    .step_inputs(&[], &events, surface, &mut live.metrics, |_, local, _| {
                        Tap {
                            local: local.unwrap_or_default(),
                            window,
                            modifiers,
                        }
                    });
            let Ok((snap, changes)) = result else {
                *guard = None;
                return None;
            };
            if live.metrics.missing {
                *guard = None;
                return None;
            }
            live.surface = surface;
            let mut w = frame::Writer(b"LPU1".to_vec());
            let looks = changes.iter().filter_map(|change| match *change {
                Change::Focus(i) => Some((0, i)),
                Change::PressLook(i) => Some((1, i)),
                Change::HoverColor(i) => Some((2, i)),
                Change::HoverContent(i) => Some((3, i)),
                _ => None,
            });
            let changed = prior != snap.revision || !snap.session.effects().is_empty();
            w.byte(changes.contains(&Change::Consumed) as u8)?;
            w.count(looks.clone().count())?;
            for (tag, instance) in looks {
                w.byte(tag)?;
                w.u32(instance.unwrap_or(u32::MAX))?;
            }
            if changed {
                live.page.ensure_display().ok()?;
                w.put(&frame::encode(live.page.snapshot().ok()?)?)?;
            }
            Some(w.0)
        })
    })
}

pub(crate) fn accessibility_action(
    id: u64,
    revision: u64,
    row: u32,
    action: u32,
    data: Option<&[u8]>,
) -> super::LoomBridgeAnswer {
    use loom_runtime::page::AccessAction;
    bytes(|| {
        let (action, tap) = packet(data?, |root| match (action, list(root)?) {
            (0..=2, &[x, y, wx, wy]) => {
                let action = match action {
                    0 => AccessAction::Press,
                    1 => AccessAction::Increment,
                    _ => AccessAction::Decrement,
                };
                let tap = Tap {
                    local: point(x, y)?,
                    window: point(wx, wy)?,
                    modifiers: 0,
                };
                Some((action, tap))
            }
            (3..=6, &[index]) => {
                let action = match (action, integer(index)?) {
                    (3, index) => AccessAction::Named(index),
                    (4, place) => AccessAction::Swipe(place),
                    (5, 0) => AccessAction::MoveBack,
                    (5, 1) => AccessAction::MoveForward,
                    (6, index) => AccessAction::Link(index),
                    _ => return None,
                };
                Some((action, Tap::default()))
            }
            _ => None,
        })?;
        let handle = find::<PageHandle>(id)?;
        let mut guard = handle.try_lock().ok()?;
        let live = guard.as_mut()?;
        match live
            .page
            .accessibility_action(revision, row, action, tap, &mut live.metrics)
        {
            Ok(true) if !live.metrics.missing => {
                if live.page.take_unhandled_link().is_some() {
                    return None;
                }
                live.page.ensure_display().ok()?;
                frame::encode(live.page.snapshot().ok()?)
            }
            Ok(false) => None,
            _ => {
                *guard = None;
                None
            }
        }
    })
}
