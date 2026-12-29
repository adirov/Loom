use super::{Measurements, PageHandle, find, frame, input::*, library, surface};
use loom_runtime::{
    layout::page::PageLayout,
    page::Surface,
    controls::{
        input_keys::{System, code},
        field_drag::FieldRoom,
        key_entry::Action,
        typing::{Caret, Found, Keeper, Press, Report, Rows, Segmented, Typed},
        Point,
        actions::Tap,
        batch::{Change, Input as Control, Pinch, TimedInput},
        keyboard::SHIFT,
        wheel::Phase,
    },
    display::Sign,
    model::Frame,
    session::Input,
};
use std::sync::OnceLock;

const SYSTEM: System = if cfg!(windows) { System::Windows } else { System::Linux };

pub(super) fn scalar(value: Input<'_>) -> Option<f64> {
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

pub struct FieldRows<'a> {
    pub layout: &'a PageLayout,
    pub other: Option<(loom_runtime::identity::InstanceId, &'a str)>,
}

#[derive(Clone, Copy)]
pub struct TypingHost {
    pub clusters: fn(&str) -> Vec<usize>,
    pub words: fn(&str) -> Vec<usize>,
    pub rows: fn(FieldRows) -> Rows,
    pub speech: fn(&PageLayout, loom_runtime::identity::InstanceId, &loom_runtime::access::SpokenField<'_>) -> Option<loom_runtime::controls::field_speech::FieldSpeech>,
    pub spot: fn(&PageLayout, Point, bool) -> Option<Caret>,
    pub room: fn(&PageLayout) -> Option<FieldRoom>,
}

static TYPING: OnceLock<TypingHost> = OnceLock::new();

pub fn set_typing_host(host: TypingHost) {
    let _ = TYPING.set(host);
}

fn character_ends(text: &str) -> Vec<usize> {
    loom_strings::characters(text).scan(0, |end, character| {
        *end += character.len();
        Some(*end)
    }).collect()
}

fn field_rules(host: Option<&TypingHost>) -> Segmented {
    Segmented { clusters: host.map_or(character_ends, |host| host.clusters), words: host.map_or(|_| vec![], |host| host.words) }
}

fn typed(v: Input<'_>) -> Option<Typed<'_>> {
    Some(match list(v)? {
        &[Input::Int(11), key, letter, flags] => Typed::Key {
            code: match key {
                Input::Text(name) => code(name).unwrap_or(u16::MAX),
                _ => integer(key)?,
            },
            letter: match letter {
                Input::Text(letter) => Some(letter),
                _ => None,
            },
            flags: integer(flags)?,
        },
        &[Input::Int(12), Input::Text(text)] => Typed::Text(text),
        &[Input::Int(13), Input::Text(text)] => Typed::Paste(text),
        &[Input::Int(14), Input::Text(text), start, end] => Typed::Marked {
            text,
            start: integer(start)?,
            end: integer(end)?,
        },
        &[Input::Int(12), Input::Text(text), from, to] => Typed::Replace {
            range: [integer(from)?, integer(to)?], text, marked: None,
        },
        &[Input::Int(14), Input::Text(text), from, to, start, end] => Typed::Replace {
            range: [integer(from)?, integer(to)?], text, marked: Some([integer(start)?, integer(end)?]),
        },
        &[Input::Int(18), start, end] => Typed::Select([integer(start)?, integer(end)?]),
        &[Input::Int(15)] => Typed::Unmark,
        &[Input::Int(16), target, Input::Int(found)] => {
            use loom_runtime::{controls::typing::InputTarget, identity::InstanceId};
            let target = match target {
                Input::Text(name) => InputTarget::Name(name),
                Input::Int(id) => InputTarget::Mounted(InstanceId(id as u64)),
                _ => return None,
            };
            Typed::Find(target, match found {
                0 => Found::Caret,
                1 => Found::All,
                2 => Found::EmptyCell,
                _ => return None,
            })
        }
        &[Input::Int(16), place] => Typed::Focus(integer(place), None),
        &[Input::Int(16), place, x, y, Input::Int(clicks), Input::Bool(extends)] => {
            Typed::Focus(integer(place), Some(Press { point: point(x, y)?, clicks, extends }))
        }
        &[Input::Int(21), x, y, Input::Bool(extends)] => Typed::Drag(Press { point: point(x, y)?, clicks: 1, extends }),
        _ => return None,
    })
}

fn track_editor(live: &mut super::LivePage) {
    let focus = live.page.focused_identity();
    if live.editing.0 != focus {
        live.editing = (focus, live.editing.1.wrapping_add(1));
    }
}

fn owns_edit(id: u64, live: &mut super::LivePage, handle: Input<'_>) -> bool {
    let Some(&[Input::Int(page), Input::Int(identity), Input::Int(lease)]) = list(handle) else { return false };
    let field = Some(loom_runtime::identity::InstanceId(identity as u64));
    page as u64 == id && live.editing == (field, lease as u64) && live.page.focused_identity() == field
}

pub(super) fn editing(id: u64, live: &mut super::LivePage, args: &[Input<'_>], reason: &mut super::Reason) -> Option<Vec<u8>> {
    match *args {
        [handle @ Input::List(_), ..] if !owns_edit(id, live, handle) => {
            *reason = super::Reason::Stale;
            None
        }
        [Input::List(_), Input::Text("paste")] => {
            let mut w = frame::Writer(Vec::new());
            if let Some((id, secret)) = live.page.paste_target().ok()? {
                w.string(id)?;
                w.byte(u8::from(secret))?;
            }
            Some(w.0)
        }
        [Input::List(_), Input::Text("owner")] => Some(live.editing.0?.0.to_le_bytes().to_vec()),
        [Input::List(_), Input::Text("bounds")] => {
            let at = live.page.snapshot().ok()?.layout.mounted_instance(live.editing.0?)?;
            let mut w = frame::Writer(Vec::with_capacity(32));
            if let Some(Frame { x, y, width, height }) = live.page.visible_frame(at, None, 0.).ok()? {
                w.floats(&[x, y, width, height])?;
            }
            Some(w.0)
        }
        [Input::List(_), ref question @ ..] => field_reply(live, question, Vec::new()),
        [] | [Input::Text("drag")] => {
            if live.editing.0.is_none() || live.page.focused_identity() != live.editing.0 { return Some(Vec::new()) }
            let mut header = Vec::with_capacity(128);
            header.extend_from_slice(&live.editing.1.to_le_bytes());
            header.extend_from_slice(&[0; 4]);
            let Some(mut data) = field_reply(live, args, header) else {
                if live.page.field_edit().is_some() {
                    *reason = super::Reason::Unavailable;
                    return None;
                }
                return Some(Vec::new());
            };
            let length = u32::try_from(data.len() - 8 - args.len()).ok()?;
            data[8..12].copy_from_slice(&length.to_le_bytes());
            Some(data)
        }
        _ => None,
    }
}

fn field(live: &mut super::LivePage, question: &[Input<'_>]) -> Option<Vec<u8>> {
    field_reply(live, question, b"LPU1".to_vec())
}

fn field_reply(live: &mut super::LivePage, question: &[Input<'_>], header: Vec<u8>) -> Option<Vec<u8>> {
    let mut w = frame::Writer(header);
    let question = if let [Input::Text("drag")] = question {
        let offered = live.page.offered_drag().is_some();
        w.byte(u8::from(offered))?;
        &[][..]
    } else {
        question
    };
    let identity = live.page.focused_identity()?;
    let offset = match question {
        &[start, _] => Some(integer(start)?),
        _ => None,
    };
    if let Some((caret, Frame { x, y, width, height })) = live.page.code_caret(offset) {
        if question.is_empty() {
            w.put(&identity.0.to_le_bytes())?;
        }
        w.floats(&[x, y, width, height])?;
        w.count(caret)?;
        return (question.len() != 3).then_some(w.0);
    }
    if let Some(Frame { x, y, width, height }) = live.page.entry_frame() {
        if question.is_empty() {
            w.put(&identity.0.to_le_bytes())?;
        }
        w.floats(&[x, y, width, height])?;
        return Some(w.0);
    }
    if question.is_empty() && live.page.types_time() {
        w.put(&identity.0.to_le_bytes())?;
        return Some(w.0);
    }
    if question.is_empty() {
        live.page.follow_field_text(&field_rules(TYPING.get())).ok()?;
    }
    let layout = live.page.snapshot().ok()?.layout;
    let rows = match TYPING.get() {
        Some(host) => (host.rows)(FieldRows { layout, other: None }),
        None if question.is_empty() => Default::default(),
        None => return None,
    };
    let frame = |units, upstream| {
        let Frame { x, y, width, height } = rows.frame(units, upstream);
        [x, y, width, height]
    };
    match question {
        [] => {
            let secret = live.page.types_secret();
            let edit = live.page.field_edit()?;
            let text = if secret { "" } else { edit.text() };
            let marked = edit.marked().map_or([u32::MAX; 2], |marked| [marked.start as u32, marked.end as u32]);
            w.put(&identity.0.to_le_bytes())?;
            w.count(text.len())?;
            w.put(text.as_bytes())?;
            w.u32(u32::from(secret))?;
            for number in [edit.anchor() as u32, edit.caret() as u32, marked[0], marked[1], edit.undo_depth() as u32] {
                w.u32(number)?;
            }
            w.floats(&frame(edit.selection(), edit.upstream))?;
        }
        &[start, end] => w.floats(&frame(integer(start)?..integer(end)?, false))?,
        &[x, y, Input::Null] => {
            w.count((TYPING.get()?.spot)(layout, point(x, y)?, false)?.index)?
        }
        _ => return None,
    }
    Some(w.0)
}

fn type_into(live: &mut super::LivePage, input: Typed<'_>, surface: Surface) -> Option<Vec<u8>> {
    typed_reply(live, input, surface, false)
}

fn typed_reply(live: &mut super::LivePage, input: Typed<'_>, surface: Surface, report: bool) -> Option<Vec<u8>> {
    let before = live.page.snapshot().ok()?.session.revision();
    let system = SYSTEM;
    let press = match input {
        Typed::Focus(_, press) => press,
        _ => None,
    };
    let host = TYPING.get();
    let rules = field_rules(host);
    let selected = press.is_some_and(|p| p.clicks == 1 && !p.extends) && live.page.field_edit().is_some_and(|edit| !edit.selection().is_empty() && edit.marked().is_none());
    let rows = host
        .filter(|_| selected || matches!(input, Typed::Key { .. }))
        .zip(live.page.snapshot().ok())
        .map(|(host, snap)| (host.rows)(FieldRows { layout: snap.layout, other: None }))
        .unwrap_or_default();
    let focused = live.page.focused_identity();
    let snap = live.page.snapshot().ok()?;
    let (prior, room) = (snap.revision, press.and(host).and_then(|host| (host.room)(snap.layout)));
    let input = if let Typed::Drop { point, flags, .. } = input {
        let offset = live.page.drop_field(point, flags, &rules, system, surface, &mut live.metrics, |layout, other| {
            let host = host?;
            match other {
                None => (host.spot)(layout, point, false).map(|hit| hit.index),
                Some(_) => (host.rows)(FieldRows { layout, other }).caret_at(point),
            }
        }).ok()?;
        Typed::Drop { point, offset, flags }
    } else {
        input
    };
    let mut outcome = live
        .page
        .edit_input(input, &rules, &rows, system, surface, &mut live.metrics, report)
        .ok()?;
    if live.metrics.missing {
        return None;
    }
    if let Some(press @ Press { point, clicks, extends }) = press.filter(|_| outcome.handled && live.page.entry_frame().is_none() && live.page.code_caret(None).is_none()) {
        let single = clicks <= 1;
        live.page.press_field(room, focused, true, surface.now);
        if let Some(hit) = host.and_then(|host| (host.spot)(live.page.snapshot().ok()?.layout, point, !single)) {
            let moving = selected && focused == live.page.focused_identity()
                && live.page.typing().is_some_and(|field| field.hold_selection(press, hit.index, &rows));
            if !moving {
                let input = Typed::hit(hit, clicks, extends);
                live.page.continue_edit(input, &rules, &rows, system, surface, &mut live.metrics, report).ok()?;
            }
        }
    }
    live.surface = surface;
    let mut w = frame::Writer(b"LPU1".to_vec());
    track_editor(live);
    if report {
        live.page.perform_entry_reports(&outcome, surface, &mut live.metrics).ok()?;
        outcome.reports.clear();
        if matches!(outcome.stored, Some((Keeper::Slot(_), _))) || live.page.typing().is_some_and(|field| field.secure()) {
            outcome.stored = None;
        }
    }
    let mut flags = outcome.handled as u8;
    flags |= if outcome.copied.is_some() { 2 } else { 0 };
    flags |= match &outcome.stored {
        Some((Keeper::Slot(_), _)) => 4,
        Some((Keeper::Name(_), _)) => 128,
        None => 0,
    };
    flags |= if outcome.left { 8 } else { 0 };
    flags |= if outcome.returned { 16 } else { 0 };
    flags |= if !outcome.reports.is_empty() { 32 } else { 0 };
    flags |= if outcome.refused { 64 } else { 0 };
    w.byte(flags)?;
    if let Some(copied) = &outcome.copied {
        w.count(copied.len())?;
        w.put(copied.as_bytes())?;
    }
    if let Some((keeper, typed)) = &outcome.stored {
        match keeper {
            Keeper::Slot(slot) => w.count(*slot as usize)?,
            Keeper::Name(name) => {
                w.count(name.len())?;
                w.put(name.as_bytes())?;
            }
        }
        w.count(typed.len())?;
        w.put(typed.as_bytes())?;
    }
    if !outcome.reports.is_empty() {
        w.count(outcome.reports.len())?;
        let instances = live.page.snapshot().ok()?.session.instances();
        for (at, report) in outcome.reports {
            use loom_runtime::layout::tree::Kind;
            let place = instances.iter().take(at).filter(|item| matches!(Kind::from_code(item.kind), Some(Kind::TimePicker | Kind::KeyEntry | Kind::CodeField))).count();
            w.count(place)?;
            w.byte(match &report {
                Report::Submit(_) => 1,
                Report::Entry(Action::Focus(_)) => 2,
                Report::Code(..) => 3,
                Report::Remove => 4,
                _ => 0,
            })?;
            match report {
                Report::Time(time) => time.with_record(|value| library::input(&mut w, value))?,
                Report::Submit(text) => library::input(&mut w, Input::Text(&text))?,
                Report::Remove => library::input(&mut w, Input::Null)?,
                Report::Code(code, kind) => library::input(&mut w, Input::Record(&[("code", Input::Text(&code)), ("kind", Input::Text(kind))]))?,
                Report::Entry(action) => action.with_record(|value| library::input(&mut w, value)).unwrap_or_else(|| w.byte(0))?,
            }
        }
    }
    if report {
        let end = w.0.len();
        let session = live.page.snapshot().ok()?.session;
        if before != session.revision() || !session.effects().is_empty() {
            w = frame::Writer(super::state::outcome(session, before, w)?);
        }
        w.count(end)?;
        return Some(w.0);
    }
    w.count(0)?;
    if prior != live.page.revision().ok()? {
        live.page.ensure_display().ok()?;
        w.put(&frame::encode(live.page.snapshot().ok()?)?)?;
    }
    Some(w.0)
}

pub(super) fn select_to(live: &mut super::LivePage, point: Point, surface: Surface) -> Option<()> {
    let host = TYPING.get()?;
    let hit = live
        .page
        .drag_field(point, surface.now, host.room, host.spot)?;
    type_into(live, Typed::hit(hit, 1, true), surface).map(|_| ())
}

fn follow_press(live: &mut super::LivePage, event: &Control<'_>, surface: Surface, modifiers: u32) -> Option<Vec<u8>> {
    match *event {
        Control::ClickPress { point, .. } => {
            live.pressed_search = live.page.search_clear_press(point, surface.grid.factor).ok().flatten();
        }
        Control::MovePress { point, .. } if live.pressed_search.is_none() => {
            if !live.page.typing().is_some_and(|field| field.lift_text(point)) {
                select_to(live, point, surface);
            }
        }
        Control::Release { point, cancelled, .. } if live.pressed_search.is_some() => {
            let identity = live.pressed_search.take()?;
            if cancelled { return None; }
            let (_instance, clear) = live.page.search_clear_release(identity, point, surface.grid.factor).ok()??;
            if clear {
                if live.page.focused_identity() != Some(identity) {
                    let place = live.page.search_field_place(identity).ok()??;
                    type_into(live, Typed::Focus(Some(place), None), surface)?;
                    if live.page.focused_identity() != Some(identity) { return None; }
                }
                let end = live.page.field_edit()?.length();
                return type_into(live, Typed::Replace { range: [0, end], text: "", marked: None }, surface);
            }
            return type_into(live, Typed::Focus(None, None), surface);
        }
        Control::Release { point, .. } if live.page.typing().is_some_and(|field| field.holds_text()) => {
            let flags = ((modifiers & 4) << 17) | ((modifiers & 16) << 16);
            return type_into(live, Typed::Drop { point, offset: None, flags }, surface);
        }
        Control::CancelPress => {
            live.pressed_search = None;
            if let Some(typing) = live.page.typing() {
                typing.release_press();
            }
        }
        Control::Release { .. } => {
            if let Some(typing) = live.page.typing() {
                typing.release_press();
            }
        }
        _ => {}
    }
    None
}

pub(super) fn slide(scroll: Input<'_>, distance: Input<'_>) -> Option<Option<(u32, f64)>> {
    Some(match scroll {
        Input::Null => None,
        _ => Some((integer(scroll)?, scalar(distance)?)),
    })
}

pub(super) fn press_handler(event: Control<'_>) -> Option<Control<'static>> {
    match event {
        Control::ClickPress { point, .. } => Some(Control::PressHandlerBegin { point, replacing: true }),
        Control::DoubleTap { point, clicks } if clicks >= 2 => Some(Control::PressHandlerEnd { point: Some(point) }),
        Control::Release { point, .. } => Some(Control::PressHandlerEnd { point: Some(point) }),
        Control::CancelPress => Some(Control::PressHandlerEnd { point: None }),
        _ => None,
    }
}

pub(super) fn second_click(page: &loom_runtime::page::Page<'_>, row: &[Input<'_>]) -> Option<Control<'static>> {
    match *row {
        [Input::Int(1), x, y, _, Input::Bool(false), Input::Int(2)] if page.lifted_row_hole().is_none() && !page.holds_body() => {
            Some(Control::DoubleTap { point: point(x, y)?, clicks: 2 })
        }
        _ => None,
    }
}

pub(super) fn control(v: Input<'_>) -> Option<Control<'_>> {
    Some(match list(v)? {
        &[Input::Int(0), x, y, clicks] | &[Input::Int(0), x, y, clicks, Input::Bool(_)] => Control::ClickPress {
            point: point(x, y)?,
            clicks: integer(clicks)?,
        },
        &[Input::Int(1), x, y, local, Input::Bool(cancelled)] | &[Input::Int(1), x, y, local, Input::Bool(cancelled), Input::Int(_)] => Control::Release {
            point: point(x, y)?,
            window_local: optional_point(local)?,
            cancelled,
        },
        &[Input::Int(2), x, y, leave, Input::Bool(content_changed)] => Control::Hover {
            point: point(x, y)?,
            leave_local: optional_point(leave)?,
            content_changed,
        },
        &[Input::Int(2)] => Control::LeaveLook,
        &[Input::Int(2), Input::Null, x, y] => Control::LeaveHover(point(x, y)?),
        &[Input::Int(2), Input::Null] => Control::HoverAction { point: None, slide: None },
        &[Input::Int(2), x, y, scroll, distance] => Control::HoverAction { point: Some(point(x, y)?), slide: slide(scroll, distance)? },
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
        &[Input::Int(4), Input::Text(key)] | &[Input::Int(4), Input::Text(key), Input::Bool(_)] if key.len() <= 128 => Control::Key(key),
        &[Input::Int(5), Input::Bool(forward)] => Control::Traverse { forward },
        &[Input::Int(19)] => Control::RevealFocus,
        &[Input::Int(6), x, y, threshold] => Control::MovePress {
            point: point(x, y)?,
            threshold: scalar(threshold)?.max(0.),
        },
        &[Input::Int(7)] | &[Input::Int(7), Input::Bool(_)] => Control::CancelPress,
        &[Input::Int(9), Input::Bool(rolls)] => Control::WheelRules { rolls, embedded: false },
        &[Input::Int(9), Input::Bool(rolls), Input::Bool(embedded)] => Control::WheelRules { rolls, embedded },
        &[Input::Int(10)] => Control::WheelFrame,
        &[Input::Int(23), Input::Bool(bounces)] => Control::HostBounces(bounces),
        &[Input::Int(25), x, y, delta, Input::Bool(vertical)] => Control::StretchEdge { point: point(x, y)?, delta: scalar(delta)?, vertical },
        &[Input::Int(24), Input::Bool(rests)] => Control::HostRests(rests),
        &[Input::Int(22), x, y] => Control::LiftSpeed { velocity: point(x, y)? },
        &[Input::Int(14)] => Control::DropSwipe,
        &[Input::Int(13), Input::Bool(late), Input::Bool(trailing), Input::Bool(leading)] => Control::SwipeRules { late, refused: [trailing, leading] },
        &[Input::Int(11)] => Control::Leave,
        &[Input::Int(12), x, y] => Control::CheckHold {
            point: point(x, y)?,
            window_hit: true,
            shown: true,
        },
        &[Input::Int(15), x, y] => Control::ContextMenu {
            point: point(x, y)?,
            segments: None,
        },
        &[Input::Int(16), x, y, Input::Bool(rotate), phase, amount] => Control::Pinch {
            kind: if rotate { Pinch::Rotate } else { Pinch::Magnify },
            point: point(x, y)?,
            phase: Phase::from_flags(integer(phase)?),
            amount: scalar(amount)?,
        },
        &[Input::Int(17), x, y] => Control::DragBegin { point: point(x, y)? },
        &[Input::Int(18), x, y, threshold, modifiers] => Control::DragMove {
            point: point(x, y)?,
            threshold: scalar(threshold)?,
            modifiers: integer(modifiers)?,
        },
        &[Input::Int(21), x, y, threshold, modifiers] => Control::DragEnd {
            point: point(x, y)?,
            threshold: scalar(threshold)?,
            modifiers: integer(modifiers)?,
        },
        &[Input::Int(8), x, y, clicks] => Control::DoubleTap {
            point: point(x, y)?,
            clicks: integer(clicks)?,
        },
        _ => return None,
    })
}

fn sign(v: Input<'_>) -> Option<(&str, Sign)> {
    Some(match list(v)? {
        &[Input::Int(0), Input::Text(name), start] => (name, Sign::Pulse { start: scalar(start)? }),
        &[Input::Int(1), Input::Text(name), Input::Bool(whole)] => (name, Sign::Shake { whole, start: None }),
        &[Input::Int(1), Input::Text(name), Input::Bool(whole), start] => (name, Sign::Shake { whole, start: Some(scalar(start)?) }),
        &[Input::Int(2), Input::Text(name), start] => (name, Sign::Light { start: scalar(start)? }),
        &[Input::Int(3), Input::Text(name)] => (name, Sign::Dark),
        _ => return None,
    })
}

pub(crate) fn point_out(id: u64, data: Option<&[u8]>) -> super::LoomBridgeAnswer {
    let asked = (|| {
        let handle = find::<PageHandle>(id)?;
        let mut guard = handle.try_lock().ok()?;
        let live = guard.as_mut()?;
        packet(data?, |root| {
            let rows = list(root)?;
            if rows.is_empty() || rows.len() > 32 {
                return None;
            }
            let signs = rows.iter().map(|&row| sign(row)).collect::<Option<Vec<_>>>()?;
            signs.into_iter().try_for_each(|(name, sign)| live.page.point_out(name, sign)).ok()
        })
    })();
    super::LoomBridgeAnswer::empty(if asked.is_some() { crate::DONE } else { crate::REFUSED })
}

pub(super) fn focus_key(live: &mut super::LivePage, identity: i64, key: &str, repeats: bool) -> Option<()> {
    let at = super::queries::instance(&live.page, identity)?;
    if key.len() > 128 { return None }
    if !live.page.focus_takes_key(at, key)? { return Some(()) }
    live.page.ring(Some(loom_runtime::identity::InstanceId(identity as u64))).ok()?;
    let time = live.surface.now;
    let keys = [TimedInput { time, event: Control::RepeatsKey }, TimedInput { time, event: Control::Key(key) }, TimedInput { time, event: Control::Focus(None) }];
    live.page.step_inputs(&[], &keys[usize::from(!repeats)..], live.surface, &mut live.metrics, |_, _, _| Tap::default()).ok()?;
    Some(())
}

pub(crate) fn dispatch(id: u64, data: Option<&[u8]>) -> super::LoomBridgeAnswer {
    if let Some(command) = data.and_then(|bytes| bytes.strip_prefix(b"LPS1")) {
        return super::state::request(id, command);
    }
    super::reply(id, |guard, reason| {
        packet(data?, |root| {
            let [settings, measurements, context, inputs, replies @ ..] = list(root)? else {
                return None;
            };
            let (wx, wy, mods, report) = match *list(*context)? {
                [wx, wy, mods] => (wx, wy, mods, false),
                [wx, wy, mods, Input::Bool(true)] => (wx, wy, mods, true),
                [wx, wy, mods, Input::Bool(true), handle] => {
                    if !owns_edit(id, guard.as_mut()?, handle) {
                        *reason = super::Reason::Stale;
                        return None;
                    }
                    (wx, wy, mods, true)
                }
                _ => return None,
            };
            let window = point(wx, wy)?;
            let modifiers = integer(mods)?;
            let surface = surface(*settings)?;
            let pause = super::loop_pause(*settings)?;
            let rows = list(*inputs)?;
            if rows.is_empty() || rows.len() > 32 {
                return None;
            }
            if let Some([Input::Int(17), question @ ..]) = list(rows[0]) {
                if rows.len() != 1 { return None }
                return field(guard.as_mut()?, question);
            }
            if let Some(input) = typed(rows[0]) {
                if rows.len() != 1 {
                    return None;
                }
                let updates = Measurements::new(*measurements)?;
                let live = guard.as_mut()?;
                let reset = surface.resources != live.surface.resources;
                let total = live.metrics.size_with(&updates, reset)?;
                live.library.replace(library::Replies::read(replies)?)?;
                live.page.set_loop_pause(pause);
                live.metrics.install(updates, reset, total);
                let answer = typed_reply(live, input, surface, report);
                live.drag_revision = None;
                if answer.is_none() {
                    *guard = None;
                }
                return answer;
            }
            let mut events = Vec::with_capacity(rows.len() + 2);
            let mut missed = Vec::new();
            let mut press = None;
            let mut topmost = false;
            if let [Input::List(row @ [Input::Int(0), .., Input::List([Input::Bool(keep), Input::List(ids), policy @ ..])])] = rows {
                topmost = match policy { [] => false, [Input::Bool(enabled)] => *enabled, _ => return None };
                press = Some(Input::List(row.split_last()?.1));
                for &id in *ids {
                    let Input::Int(id) = id else { return None };
                    missed.push(id as u64);
                }
                missed.sort_unstable();
                events.push(TimedInput { time: surface.now, event: Control::HostPress { missed: &missed, keeps_focus: *keep } });
            }
            for &row in rows {
                let row = press.unwrap_or(row);
                if let Some(&[Input::Int(26), target]) = list(row) {
                    if rows.len() != 1 { return None }
                    let page = &mut guard.as_mut()?.page;
                    let next = match target {
                        Input::Null => None,
                        _ => {
                            let id = super::row_ways::rows(page, &[target])?.pop()??;
                            Some(super::queries::instance(page, id.0 as i64)?)
                        }
                    };
                    events.push(TimedInput { time: surface.now, event: Control::Focus(next) });
                    if next.is_some() { events.push(TimedInput { time: surface.now, event: Control::RevealFocus }); }
                    continue;
                }
                if let Some(&[Input::Int(19), way]) = list(row) {
                    if rows.len() != 1 {
                        return None;
                    }
                    let page = &mut guard.as_mut()?.page;
                    let id = super::row_ways::rows(page, &[way])?.pop()??;
                    let at = super::queries::instance(page, id.0 as i64)?;
                    for (instance, distance) in page.tab_reveal(at).ok()? {
                        events.push(TimedInput { time: surface.now, event: Control::ScrollBy { instance, distance } });
                    }
                    continue;
                }
                let event = control(row)?;
                if let Some(&[Input::Int(7), Input::Bool(false)]) = list(row) {
                    events.push(TimedInput { time: surface.now, event: Control::ForgetScrub });
                }
                if let Some(event) = press_handler(event) {
                    events.push(TimedInput { time: surface.now, event });
                }
                if let Some(event) = second_click(&guard.as_ref()?.page, list(row)?) {
                    events.push(TimedInput { time: surface.now, event });
                }
                if matches!(event, Control::ClickPress { .. } | Control::Key(_)) && modifiers & SHIFT != 0 {
                    events.push(TimedInput { time: surface.now, event: Control::HoldShift });
                }
                if let Some(&[Input::Int(0), .., Input::Bool(jumps)]) = list(row) {
                    events.push(TimedInput { time: surface.now, event: if jumps { Control::HoldShift } else { Control::KeepPage } });
                }
                if let Some(&[Input::Int(4), _, Input::Bool(true)]) = list(row) {
                    events.push(TimedInput { time: surface.now, event: Control::RepeatsKey });
                }
                events.push(TimedInput { time: surface.now, event });
                if rows.len() == 1 && let Control::MovePress { point, .. } = event && !guard.as_ref()?.page.is_reordering() {
                    let event = Control::Hover { point, leave_local: None, content_changed: false };
                    events.push(TimedInput { time: surface.now, event });
                }
            }
            let updates = Measurements::new(*measurements)?;
            let live = guard.as_mut()?;
            let prior = live.page.revision().ok()?;
            let before = live.page.snapshot().ok()?.session.revision();
            let reset = surface.resources != live.surface.resources;
            let total = live.metrics.size_with(&updates, reset)?;
            live.library.replace(library::Replies::read(replies)?)?;
            live.page.set_loop_pause(pause);
            live.metrics.install(updates, reset, total);
            if events.iter().any(|input| matches!(input.event, Control::Traverse { .. })) {
                live.page.set_typing_system(SYSTEM);
            }
            let mut moved = None;
            for input in &events {
                if let Some(edit) = follow_press(live, &input.event, surface, modifiers) {
                    moved = Some(edit);
                }
            }
            let mut looks = Vec::new();
            let mut consumed = false;
            let mut changed = false;
            live.page.set_keeps_hovered(true);
            live.page.set_looks_again(true);
            live.page.keep_measured_changes(!report);
            let mut retry = false;
            let revision = loop {
                let tap = |_, local: Option<Point>, _| Tap { local: local.unwrap_or_default(), window, modifiers };
                let result = if retry {
                    live.page.retry_hover(events[0], surface, &mut live.metrics, tap)
                } else {
                    live.page.step_inputs(&[], &events, surface, &mut live.metrics, tap)
                };
                let Ok((snap, changes)) = result else {
                    *guard = None;
                    return None;
                };
                if live.metrics.missing {
                    *guard = None;
                    return None;
                }
                live.surface = surface;
                consumed |= changes.contains(&Change::Consumed);
                changed |= prior != snap.revision || !snap.session.effects().is_empty();
                if changed {
                    super::selection::check(&mut live.selection, &snap, &live.metrics);
                }
                if live.metrics.hosted.is_some() {
                    let by_key = events.iter().any(|input| matches!(input.event, Control::Key(_)));
                    live.activation = changes.iter().rev().find_map(|change| {
                        let (Change::Activate { instance, .. } | Change::Pick { instance, .. }) = *change else { return None };
                        let target = snap.session.instances().get(instance as usize)?;
                        Some((target.identity.0, target.node.0))
                    });
                    live.key_calls = changes.iter().filter(|_| by_key).filter_map(|change| super::swipes::key_call(snap.session, change)).collect();
                    live.swipe_calls.extend(changes.iter().filter_map(|change| super::swipes::call(snap.session, change)));
                }
                looks.extend(changes.iter().filter_map(|change| match *change {
                    Change::Focus(i) => Some((0, i)),
                    Change::PressLook(i) => Some((1, i)),
                    Change::HoverColor(i) => Some((2, i)),
                    Change::HoverContent(i) => Some((3, i)),
                    _ => None,
                }));
                if retry || !changes.contains(&Change::SearchHoverAgain)
                    || !matches!(events.as_slice(), [TimedInput { event: Control::Hover { content_changed: true, .. }, .. }])
                {
                    break snap.revision;
                }
                retry = true;
            };
            live.page.keep_measured_changes(false);
            if topmost {
                live.page.check_press_target(false, true);
            }
            let mut w = frame::Writer(Vec::with_capacity(10 + 5 * looks.len()));
            w.put(b"LPU1")?;
            w.byte(consumed as u8)?;
            let looks_changed = looks.iter().any(|(tag, _)| *tag == 0);
            w.count(looks.len())?;
            for (tag, instance) in looks {
                w.byte(tag)?;
                w.u32(instance.unwrap_or(u32::MAX))?;
            }
            if let Some(answer) = moved {
                live.drag_revision = None;
                w.byte(2)?;
                w.put(&answer[4..])?;
            } else if live.drag_revision != Some(revision) || live.page.typing().is_none_or(|field| field.active_drag().is_none()) {
                let offer = live.page.offered_drag();
                if live.drag_revision.is_some() != offer.is_some() {
                    w.byte(3)?;
                    w.string(offer.map_or("", |drag| drag.text()))?;
                }
                live.drag_revision = offer.map(|_| revision);
            }
            live.select_text(&events, modifiers, &mut w)?;
            if changed && live.metrics.hosted.is_some() {
                w.byte(1)?;
            } else if changed {
                live.page.ensure_display().ok()?;
                w.put(&frame::encode(live.page.snapshot().ok()?)?)?;
            }
            if looks_changed { track_editor(live); }
            if report {
                let end = w.0.len();
                if changed {
                    w = frame::Writer(super::state::outcome(live.page.snapshot().ok()?.session, before, w)?);
                }
                w.count(end)?;
            }
            Some(w.0)
        })
    })
}

fn field_speech(snapshot: &loom_runtime::page::Snapshot<'_, '_>, node: &loom_runtime::access::AccessNode) -> Option<loom_runtime::controls::field_speech::FieldSpeech> {
    use loom_runtime::controls::field_speech::FieldSpeech;
    let field = loom_runtime::access::spoken_field(snapshot.session, snapshot.layout, node).ok()??;
    let identity = snapshot.session.instances().get(node.instance as usize)?.identity;
    TYPING.get().and_then(|host| (host.speech)(snapshot.layout, identity, &field))
        .or_else(|| FieldSpeech::unseen(&field.edit, field.is_edited))
}

pub(super) fn write_speech(w: &mut frame::Writer, snapshot: &loom_runtime::page::Snapshot<'_, '_>, node: &loom_runtime::access::AccessNode) -> Option<()> {
    let speech = field_speech(snapshot, node)?;
    let start = w.0.len();
    w.u32(0)?;
    crate::text_tools::write_field_runs(&mut w.0, &speech.runs)?;
    let length = u32::try_from(w.0.len().checked_sub(start + 4)?).ok()?;
    w.0[start..start + 4].copy_from_slice(&length.to_le_bytes());
    w.byte(u8::from(speech.selection.is_some()))?;
    if let Some(selected) = speech.selection {
        for position in [selected.anchor, selected.caret] {
            w.count(position.run)?;
            w.count(position.character)?;
        }
        w.count(speech.lines.len())?;
        for line in speech.lines {
            w.byte(u8::from(line.is_some()))?;
            if let Some(line) = line {
                let f = line.frame;
                w.floats(&[f.x, f.y, f.width, f.height])?;
                w.count(line.characters.len())?;
                for character in line.characters { w.floats(&[character.x, character.width])?; }
            }
        }
    }
    Some(())
}

fn edit_spoken(live: &mut super::LivePage, identity: loom_runtime::identity::InstanceId, part: u32, change: Option<&str>, selection: Option<[usize; 2]>) -> Option<()> {
    let surface = live.surface;
    if live.page.field_edit().is_some_and(|edit| edit.marked().is_some()) {
        if selection.is_some() { return None; }
        if live.page.focused_identity() != Some(identity) || change.is_some() {
            typed_reply(live, Typed::Unmark, surface, true)?;
        }
    }
    if !live.page.focus_spoken(identity, part, surface, &mut live.metrics).ok()? { return None; }
    track_editor(live);
    if live.page.entry_frame().is_some() {
        if let Some(text) = change {
            let at = live.page.snapshot().ok()?.layout.mounted_instance(identity)?;
            let outcome = loom_runtime::controls::typing::Outcome {
                reports: vec![(at as usize, Report::Entry(Action::Text("set", text)))],
                ..Default::default()
            };
            live.page.perform_entry_reports(&outcome, surface, &mut live.metrics).ok()?;
        }
        return Some(());
    }
    if part != 0 { return Some(()) }
    if live.page.field_edit().is_none() { typed_reply(live, Typed::Unmark, surface, true)?; }
    if live.page.focused_identity() != Some(identity) { return None; }
    if let Some(text) = change {
        let snapshot = live.page.snapshot().ok()?;
        let at = snapshot.layout.mounted_instance(identity)?;
        let line;
        let text = if snapshot.session.instances().get(at as usize)?.kind == loom_runtime::layout::tree::Kind::SearchField as u8 {
            line = loom_runtime::controls::text_drag::flattened(text);
            line.as_ref()
        } else { text };
        let end = live.page.field_edit()?.length();
        typed_reply(live, Typed::Replace { range: [0, end], text, marked: None }, surface, true)?;
    } else if let Some(range) = selection {
        typed_reply(live, Typed::Select(range), surface, true)?;
    }
    Some(())
}

fn act_spoken(live: &mut super::LivePage, part: u32, mode: u32, args: &[Input<'_>], series: &mut Option<SpokenSeries>) -> Option<()> {
    use loom_runtime::{access::{Allowed, Role, ToldRole}, identity::InstanceId, layout::tree::Kind, page::AccessAction as Act};
    let &[Input::Int(id), Input::Bool(sensitive), request, ref rest @ ..] = args else { return None };
    let identity = InstanceId(id as u64);
    let at = live.page.snapshot().ok()?.layout.mounted_instance(identity)?;
    let asker = live.metrics.hosted.as_ref().map(|host| host.asker);
    let host = super::Spoken(sensitive, asker.as_ref());
    let mut offered = None;
    let (nodes, row, action, now) = if mode == 15 || mode == 16 {
        if !rest.is_empty() || mode == 15 && part != 0 { return None; }
        let nodes = live.page.spoken_nodes(&host).ok()?;
        let row = nodes.iter().position(|node| node.instance == at && node.role != Role::ScrollBar)?;
        let snapshot = live.page.snapshot().ok()?;
        let action = if mode == 15 {
            let commands = super::command_list(&snapshot, at, true)?;
            let action = commands.get(integer::<usize>(request)?)?.2;
            offered = Some(commands);
            action
        } else {
            let node = &nodes[row];
            let kind = Kind::from_code(snapshot.session.instances().get(at as usize)?.kind)?;
            let inline = kind == Kind::Text && part > 0 && node.link.is_none() && matches!(node.role, Role::Group | Role::StaticText | Role::Button);
            let allowed = Allowed::for_item(snapshot.session, at, node.focused, inline || node.link.is_some()).ok()?;
            match integer::<u32>(request)? {
                0 if inline && allowed.has(Allowed::PRESS) => Act::Link(part - 1),
                0 if kind == Kind::Segments && allowed.has(Allowed::PRESS) => Act::Segment(part),
                0 if part == 0 && allowed.has(Allowed::PRESS) => Act::Press,
                2 if part == 0 && allowed.has(Allowed::ADJUST) => Act::Increment,
                3 if part == 0 && allowed.has(Allowed::ADJUST) => Act::Decrement,
                _ => return None,
            }
        };
        (nodes, row, action, live.surface.now)
    } else {
        let &[value, given, x, y, width, height, now] = rest else { return None };
        let (swipe, text) = match given {
            Input::Text(text) => (None, text),
            Input::List(&[Input::Text(id), Input::Text(text)]) => (Some(id), text),
            _ => return None,
        };
        let area = Frame { x: scalar(x)?, y: scalar(y)?, width: scalar(width)?, height: scalar(height)? };
        let (mut nodes, rows) = live.page.told_nodes(&host, area, &mut live.metrics, Some(at)).ok()??;
        let mut candidates = rows.iter().filter(|item| item.part == part && item.media.is_none());
        let item = candidates.next()?;
        if candidates.next().is_some() { return None; }
        let snapshot = live.page.snapshot().ok()?;
        let kind = Kind::from_code(snapshot.session.instances().get(at as usize)?.kind)?;
        let token = kind == Kind::TokenField && item.role == ToldRole::Button;
        let row = nodes.iter().position(|n| (n.role == Role::ScrollBar) == item.scroll.is_some() && (n.role == Role::Tokens) == token)?;
        let allowed = |right| item.is_enabled && item.allowed.has(right);
        let segment = kind == Kind::Segments && item.role == ToldRole::RadioButton;
        let requested = integer::<u32>(request)?;
        if let Some(hit) = &item.text_action {
            let phase = match requested {
                0 if allowed(Allowed::PRESS) => Some("tap"),
                1 if allowed(Allowed::MENU) => Some("menu"),
                6 => None,
                _ => return None,
            };
            if let Some(phase) = phase {
                return live.page.perform_text_action(hit, phase, &mut live.metrics).ok()?.then_some(());
            }
        }
        let action = match requested {
            0 if item.allowed.has(Allowed::PRESS) => {
                if segment { Act::Segment(part) }
                else if token { Act::Token(rows.iter().filter(|r| r.role == ToldRole::Button).position(|r| r.part == part)?.try_into().ok()?) }
                else if kind == Kind::SearchField { return edit_spoken(live, identity, part, None, None) }
                else { Act::Press }
            }
            1 if allowed(Allowed::MENU) => Act::Menu(segment.then_some(part as usize)),
            direction @ (2 | 3) if allowed(Allowed::ADJUST) => {
                if kind == Kind::TimePicker { Act::StepField(part.checked_sub(1)?, direction == 2) }
                else if direction == 2 { Act::Increment } else { Act::Decrement }
            }
            4 if allowed(Allowed::FOCUS) => return edit_spoken(live, identity, part, None, None),
            5 if allowed(Allowed::EDIT) => match (kind, item.role) {
                (_, ToldRole::ScrollBar) => Act::ScrollTo(scalar(value)?),
                (Kind::TimePicker, _) => Act::SetField(part.checked_sub(1)?, scalar(value)?),
                (Kind::Slider | Kind::StepSlider, _) => Act::SetSlider(scalar(value)?),
                _ if !item.secret => return edit_spoken(live, identity, part, Some(text), None),
                _ => return None,
            },
            6 if item.allowed.has(Allowed::REVEAL) => {
                let linked = part > 0 && !loom_runtime::access::text_links(snapshot.session, snapshot.layout, &nodes[row]).ok()?.is_empty();
                Act::Reveal(if linked { Some(part - 1) } else { segment.then_some(part) })
            }
            7 => {
                let n = scalar(value)?;
                if n < 0. || n.fract() != 0. || item.actions.get(n as usize).is_none_or(|(name, id)| name != text || id.as_deref() != swipe) { return None }
                let commands = super::command_list(&snapshot, at, false)?;
                let action = commands.get(n as usize)?.2;
                offered = Some(commands);
                action
            }
            8 if allowed(Allowed::FOCUS) && !item.secret => {
                let speech = field_speech(&snapshot, &nodes[row])?;
                let mut parts = text.split_whitespace();
                let mut position = || speech.runs.offset(loom_text_tools::Position {
                    run: parts.next()?.parse().ok()?,
                    character: parts.next()?.parse().ok()?,
                }).map(|(offset, _)| offset);
                let range = [position()?, position()?];
                if parts.next().is_some() { return None }
                return edit_spoken(live, identity, part, None, Some(range));
            }
            _ => return None,
        };
        if item.link.is_some() { nodes[row].link.clone_from(&item.link); }
        (nodes, row, action, scalar(now)?)
    };
    live.page.act_on_told(nodes, row, action, now, &mut live.metrics).ok()?.then_some(())?;
    let after = live.page.snapshot().ok()?;
    if matches!(action, Act::MoveBack | Act::MoveForward)
        || after.layout.mounted_instance(identity) != Some(at)
        || offered.is_some_and(|commands| super::command_list(&after, at, mode == 15).as_ref() != Some(&commands))
    {
        *series = None;
    }
    Some(())
}

#[derive(Clone, Copy, PartialEq)]
enum SpokenSeries {
    Adjust(i64, u32),
    Menu,
    Named(i64, u32),
    Commands(i64),
}

impl SpokenSeries {
    fn requested(mode: u32, part: u32, args: &[Input<'_>]) -> Option<Self> {
        match (mode, args) {
            (14, [Input::Int(id), _, Input::Int(2 | 3), ..]) => Some(Self::Adjust(*id, part)),
            (14, [_, _, Input::Int(1), ..]) => Some(Self::Menu),
            (14, [Input::Int(id), _, Input::Int(7), ..]) => Some(Self::Named(*id, part)),
            (15, [Input::Int(id), ..]) => Some(Self::Commands(*id)),
            _ => None,
        }
    }
}

pub(super) struct SpokenStep {
    read: u64,
    reached: u64,
    series: SpokenSeries,
    sensitive: bool,
}

pub(crate) fn accessibility_action(
    id: u64,
    revision: u64,
    row: u32,
    action: u32,
    data: Option<&[u8]>,
) -> super::LoomBridgeAnswer {
    use loom_runtime::page::AccessAction;
    super::reply(id, |guard, reason| {
        let live = guard.as_mut()?;
        let current = live.page.revision().ok()?;
        if current != revision && !matches!(action, 14 | 15) {
            *reason = super::Reason::Stale;
            return None;
        }
        if matches!(action, 14..=16) {
            let before = live.page.snapshot().ok()?.session.revision();
            let (series, sensitive) = packet(data?, |root| {
                let args = list(root)?;
                let [_, Input::Bool(sensitive), ..] = args else { return None };
                let mut series = SpokenSeries::requested(action, row, args);
                let only_moved = action == 14 && live.told == Some((revision, before, *sensitive));
                if revision != current && !only_moved && !live.spoken_step.as_ref().is_some_and(|step| {
                    step.read == revision && step.reached == current && Some(step.series) == series && step.sensitive == *sensitive
                }) {
                    *reason = super::Reason::Stale;
                    return None;
                }
                act_spoken(live, row, action, args, &mut series)?;
                Some((series, *sensitive))
            })?;
            if live.metrics.missing { return None; }
            track_editor(live);
            let unanswered = live.page.take_unhandled_link();
            let snap = live.page.snapshot().ok()?;
            super::selection::check(&mut live.selection, &snap, &live.metrics);
            let mut out = frame::Writer(super::state::outcome(snap.session, before, frame::Writer(Vec::new()))?);
            if action == 14 { out.string(unanswered.as_deref().unwrap_or_default())?; }
            live.spoken_step = series.filter(|s| match s {
                SpokenSeries::Menu => (0..snap.session.state().len()).all(|i| {
                    snap.session.slot_revision(loom_runtime::model::SlotId(i as u32)).is_some_and(|rev| rev <= before)
                }),
                _ => true,
            }).map(|series| SpokenStep { read: revision, reached: snap.revision, series, sensitive });
            return Some(out.0);
        }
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
            (3..=7, &[index]) => {
                let action = match (action, integer(index)?) {
                    (3, index) => AccessAction::Named(index),
                    (4, place) => AccessAction::Swipe(place),
                    (5, 0) => AccessAction::MoveBack,
                    (5, 1) => AccessAction::MoveForward,
                    (6, index) => AccessAction::Link(index),
                    (7, index) => AccessAction::Segment(index),
                    _ => return None,
                };
                Some((action, Tap::default()))
            }
            (8, &[percent]) => Some((AccessAction::ScrollTo(scalar(percent)?), Tap::default())),
            (9, &[field, up]) => {
                let is_up = match integer(up)? {
                    0 => false,
                    1 => true,
                    _ => return None,
                };
                Some((AccessAction::StepField(integer(field)?, is_up), Tap::default()))
            }
            (10, &[field, value]) => Some((AccessAction::SetField(integer(field)?, scalar(value)?), Tap::default())),
            (11, &[index]) => Some((AccessAction::Token(integer(index)?), Tap::default())),
            (12, &[]) => Some((AccessAction::Reveal(None), Tap::default())),
            (12, &[index]) => Some((AccessAction::Reveal(Some(integer(index)?)), Tap::default())),
            (13, &[index]) => Some((AccessAction::Chart(integer(index)?), Tap::default())),
            _ => None,
        })?;
        match live
            .page
            .accessibility_action(revision, row, action, tap, &mut live.metrics)
        {
            Ok(true) if !live.metrics.missing => {
                if live.page.take_unhandled_link().is_some() {
                    return None;
                }
                live.page.ensure_display().ok()?;
                let snap = live.page.snapshot().ok()?;
                super::selection::check(&mut live.selection, &snap, &live.metrics);
                frame::encode(snap)
            }
            Ok(false) => None,
            _ => {
                *guard = None;
                None
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_runtime::model::Frame;
    use crate::page::{Output, accessibility, motion_tests::{test_document, test_page}, perform};
    use loom_runtime::access::Role;

    fn written(values: &[Input<'_>]) -> Vec<u8> {
        let mut bytes = vec![6];
        bytes.extend((values.len() as u32).to_le_bytes());
        for value in values {
            match *value {
                Input::Null => bytes.push(0),
                Input::Bool(yes) => bytes.push(1 + u8::from(yes)),
                Input::Int(n) => bytes.extend([&[3][..], &n.to_le_bytes()].concat()),
                Input::Double(n) => bytes.extend([&[4][..], &n.to_le_bytes()].concat()),
                Input::Text(text) => bytes.extend([&[5][..], &(text.len() as u32).to_le_bytes(), text.as_bytes()].concat()),
                Input::List(values) => bytes.extend(written(values)),
                Input::Record(_) | Input::Rows(_) => unreachable!(),
            }
        }
        bytes
    }

    #[test]
    fn hosted_scroll_offsets_after_a_lift_match_swift() {
        use Input::{Bool, Double, Int, List, Null, Text};

        let mut lines = include_str!("../../../runtime/tests/fixtures/scroll-edge.txt").lines();
        let code = lines.next().unwrap();
        let document: Vec<_> = (0..code.len()).step_by(2).map(|i| u8::from_str_radix(&code[i..i + 2], 16).unwrap()).collect();
        let mut counts = [(0, 0); 2];
        for line in lines {
            let [rtl, steps, expected] = line.split('|').collect::<Vec<_>>()[..] else { panic!("{line}") };
            // These Swift scripts end the pull explicitly. A held edge without a lift
            // times out after 2 seconds on Linux, but after 250 ms on the Mac.
            let last = steps.rsplit(';').map(|s| s.split_whitespace().next().unwrap())
                .find(|kind| matches!(*kind, "lift" | "end" | "pull" | "turn" | "cancel"));
            if !matches!(last, Some("lift" | "end")) {
                continue;
            }
            let rtl: bool = rtl.parse().unwrap();
            let expected = match expected.split_once(" or on Linux and Windows ") {
                Some((_, desktop)) if cfg!(any(target_os = "linux", target_os = "windows")) => desktop,
                Some((mac, _)) => mac,
                None => expected,
            };
            let count = &mut counts[usize::from(rtl)];
            count.0 += 1;
            let flags = if rtl { 2 } else { 0 };
            let id = crate::page::host::tests::hosted_surface(&document, 0, flags);
            let surface = |now| [Int(400), Int(300), Double(now), Int(1), Int(1), Int(flags), Null, Int(0)];
            let advance = |now, events: &[Input<'_>]| {
                let packet = [List(&surface(now)), List(&[]), List(events), List(&[])];
                let data = [b"LPI1", &written(&packet)[..]].concat();
                assert_eq!(crate::page::step(id, Some(&data), Output::Advance).state, crate::DONE);
            };
            let mut now = 1.;
            assert_eq!(steps.split(';').count(), expected.split(';').count(), "{line}");
            for (i, (action, offsets)) in steps.split(';').zip(expected.split(';')).enumerate() {
                count.1 += 1;
                now += 0.016;
                advance(now, &[]);
                let words: Vec<_> = action.split_whitespace().collect();
                let n = |j: usize| words[j].parse::<f64>().unwrap();
                match words[0] {
                    "wait" => {
                        now += n(1);
                        advance(now, &[]);
                    }
                    "grow" => advance(now, &[List(&[Int(1), Text("grow"), List(&[Int(words[1].parse().unwrap())])])]),
                    kind => {
                        let (x, y) = if kind == "lift" { (0., 0.) } else {
                            let col = n(1) % 4.;
                            let x = if rtl { 3. - col } else { col };
                            (x * 100. + n(2), (n(1) / 4.).floor() * 150. + n(3))
                        };
                        let (dx, dy, phase, momentum) = match kind {
                            "pull" => (n(4), n(5), 4, 0),
                            "end" => (n(4), n(5), 8, 0),
                            "lift" => (0., 0., 8, 0),
                            "glide" => (n(4), n(5), 0, 4),
                            "notch" => (0., n(4), 0, 0),
                            _ => panic!("{action}"),
                        };
                        let wheel = [
                            Int(3), Double(x), Double(y), Double(dx), Double(dy), Int(phase),
                            Int(momentum), Bool(kind != "notch"), Int(0), Bool(true),
                        ];
                        hosted_input(id, &surface(now), x, y, &[List(&wheel)]).unwrap();
                    }
                }
                // scroll-edge.loom has two horizontal strips after the first three vertical lists.
                let scrolls = wheel_scrolls(id);
                assert_eq!(scrolls.len(), 9);
                let mut expected = offsets.split_whitespace();
                for (j, [x, y, ..]) in scrolls.into_iter().enumerate() {
                    let actual = if matches!(j, 3 | 4) { x } else { y };
                    let value: f64 = expected.next().unwrap().parse().unwrap();
                    assert!((actual - value).abs() < 1e-6, "rtl {rtl}, {steps}, step {i}, scroll {j}: {actual} vs {value}");
                }
                assert!(expected.next().is_none());
            }
            assert!(crate::free(id));
        }
        assert_eq!(counts, [(47, 523); 2]);
    }

    #[test]
    fn hosted_wheel_lifts_over_titles_match_swift() {
        let code = include_str!("../../../runtime/tests/fixtures/title-wheel.txt").trim();
        let cases = include_str!("../../../runtime/tests/fixtures/title-lift.txt").lines();
        assert_eq!(replay_wheels(code, cases, WheelTrace::Titles), [(8, 52, 0); 2]);
    }

    #[test]
    fn hosted_swipe_lifts_and_cancellations_match_swift() {
        let mut cases = include_str!("../../../runtime/tests/fixtures/swipe-lift.txt").lines();
        let code = cases.next().unwrap();
        assert_eq!(replay_wheels(code, cases, WheelTrace::Swipes), [(10, 41, 0); 2]);
    }

    #[test]
    fn hosted_wheel_glides_match_swift() {
        let mut cases = include_str!("../../../runtime/tests/fixtures/wheel-glide.txt").lines();
        let code = cases.next().unwrap();
        assert_eq!(replay_wheels(code, cases, WheelTrace::Glides), [(28, 243, 87); 2]);
    }

    struct JumpFrame {
        first: (usize, f64),
        second: Option<(usize, f64)>,
        touch: Option<bool>,
        momentum: Option<bool>,
    }

    enum JumpControl {
        WithoutFlick,
        WithoutJump,
    }

    fn replay_jump(recording: &str, control: JumpControl) -> (usize, Vec<JumpFrame>, Vec<JumpFrame>) {
        use crate::page::{host, open_hosted, request_scroll, step};
        use Input::{Bool, Double, Int, List, Null, Text};
        use loom_compiler::{Record, Value, json::parse};
        use loom_runtime::controls::paging::Fling;

        extern "C" fn no_text(_: u64, _: u32, _: u64, _: usize) {}

        fn at(event: &Record) -> f64 {
            event.get("at").unwrap().as_double().unwrap()
        }

        fn play(page: &Record, events: &[&Record], frames: usize, lists: usize) -> Vec<JumpFrame> {
            let [width, height] = ["width", "height"].map(|side| page.get(side).unwrap().as_double().unwrap());
            let source = page.get("loom").unwrap().as_list().unwrap();
            let document =
                test_document(&source.iter().map(|line| line.as_str().unwrap()).collect::<Vec<_>>().join("\n"));
            let heights = page.get("heights").unwrap().as_list().unwrap();
            let rows: Vec<_> = (0..page.get("rows").unwrap().as_int().unwrap())
                .map(|id| {
                    let height = heights[id as usize % heights.len()].as_int().unwrap();
                    [("id", Int(id)), ("height", Int(height)), ("color", Text("#000000"))]
                })
                .collect();
            let items: Vec<_> = rows.iter().map(|row| Input::Record(row)).collect();
            let surface = |now| [Double(width), Double(height), Double(now), Int(1), Int(1), Int(0), Null, Int(0)];
            let start = 1000.;
            let slots = [List(&[Int(0), List(&items)])];
            let mut opening = frame::Writer(b"LPI1".to_vec());
            let config = [List(&surface(start)), List(&[]), List(&slots), Input::Record(&[]), Null];
            library::input(&mut opening, List(&config)).unwrap();

            let page = open_hosted(Some(&document), 2, Some(&opening.0), host::Asker::new(0, no_text));
            assert_eq!(page.state, crate::DONE);
            let id = page.id;
            let (x, y) = (width / 2., height / 2.);
            let advance = |now| {
                let fields = [List(&surface(now)), List(&[]), List(&[]), List(&[])];
                let packet = [b"LPI1", &written(&fields)[..]].concat();
                assert_eq!(step(id, Some(&packet), Output::Advance).state, crate::DONE);
            };
            let send = |now, x, y, events: &[Input<'_>]| {
                let reply = hosted_input(id, &surface(now), x, y, events).unwrap();
                let consumed = reply.strip_prefix(b"LPU1").unwrap()[0] != 0;
                let mut changes = &reply[5..];
                let looks = count(&mut changes);
                (consumed, changes.len() > 5 * looks)
            };
            let bounces = List(&[Int(23), Bool(true)]);
            let rests = List(&[Int(24), Bool(false)]);
            let wheel = |now, dy, phase, momentum, speed| {
                let rules = List(&[Int(9), Bool(true), Bool(false)]);
                let velocity = List(&[Int(22), Int(0), Double(speed)]);
                let (px, py, dy) = (Double(x), Double(y), Double(dy));
                let (phase, momentum) = (Int(phase), Int(momentum));
                let turn = List(&[Int(3), px, py, Int(0), dy, phase, momentum, Bool(true), Int(0), Bool(false)]);
                if speed == 0. {
                    send(now, x, y, &[rules, rests, bounces, turn])
                } else {
                    send(now, x, y, &[rules, rests, bounces, velocity, turn])
                }
            };
            let mut fling = Fling::default();
            let mut wheel_frame = false;
            let mut positions = Vec::new();
            let mut pending = events;
            for frame in 0..=frames {
                let time = frame as f64 / 60.;
                let mut touch = None;
                while let Some((&event, rest)) = pending.split_first() {
                    if at(event) >= time - 0.001 {
                        break;
                    }
                    pending = rest;
                    let now = start + at(event);
                    let text = |key| event.get(key).and_then(Value::as_str);
                    match (text("kind").unwrap(), text("phase")) {
                        ("jump", _) => {
                            let target = text("target").unwrap();
                            let request = match text("edge") {
                                Some(edge) => crate::scroll::request(target, 0, edge, 0., false),
                                None => crate::scroll::request(target, 4, "", 1., false),
                            };
                            assert!(request_scroll(id, request.unwrap(), None, true).unwrap().taken);
                            advance(now);
                        }
                        ("touch", Some("ended")) => {
                            wheel_frame = true;
                            let before = wheel_scrolls(id);
                            let (consumed, moved) = wheel(now, 0., 8, 0, -fling.velocity(now).y);
                            touch = Some(consumed);
                            let after = wheel_scrolls(id);
                            assert_eq!(before.len(), lists);
                            let turned = moved && before.iter().zip(&after).any(|(a, b)| a[..2] != b[..2]);
                            let pulled = wheel_scroll_pulled(after, lists);
                            if consumed || turned || pulled {
                                fling.stop();
                            } else {
                                fling.start(now, 1.);
                            }
                        }
                        ("touch", Some("began" | "changed")) => {
                            wheel_frame = true;
                            let dy = -event.get("by").unwrap().as_double().unwrap();
                            fling.track(Point { x: 0., y: dy }, now);
                            touch = Some(wheel(now, dy, 0, 0, 0.).0);
                        }
                        other => panic!("{other:?}"),
                    }
                }
                let now = start + time;
                let mut momentum = None;
                if let Some(delta) = fling.step(now).filter(|delta| delta.y != 0.) {
                    wheel_frame = true;
                    let consumed = wheel(now, delta.y, 0, 4, 0.).0;
                    momentum = Some(consumed);
                    if !consumed {
                        fling.stop();
                    }
                }
                advance(now);
                if wheel_frame {
                    wheel_frame = send(now, 0., 0., &[bounces, rests, List(&[Int(10)])]).0;
                }
                let position = crate::with_page_snapshot(id, |s| {
                    let root = s.layout.root();
                    let at = |scroll| {
                        let (_, row, place) = s.layout.row_in_view(scroll).unwrap();
                        (row, place)
                    };
                    let (first, second) = if lists == 1 {
                        (at(root), None)
                    } else {
                        let [left, right] = s.layout.layout.tree.children(root) else { panic!() };
                        (at(*left), Some(at(*right)))
                    };
                    JumpFrame { first, second, touch, momentum }
                });
                positions.push(position.unwrap());
            }
            assert!(pending.is_empty());
            assert_eq!(positions.len(), frames + 1);
            assert!(crate::free(id));
            positions
        }

        let tape = parse(recording).unwrap();
        let tape = tape.as_record().unwrap();
        let page = tape.get("page").unwrap().as_record().unwrap();
        let frames = tape.get("frames").unwrap().as_int().unwrap() as usize;
        let mut events: Vec<_> =
            tape.get("events").unwrap().as_list().unwrap().iter().map(|event| event.as_record().unwrap()).collect();
        let is_jump = |event: &&Record| event.get("kind").unwrap().as_str() == Some("jump");
        let jump = events.iter().position(is_jump).unwrap();
        let landed = (at(events[jump]) * 60.).round() as usize + 1;
        let lists = match control {
            JumpControl::WithoutFlick => 1,
            JumpControl::WithoutJump => 2,
        };
        let moving = play(page, &events, frames, lists);
        let control = match control {
            JumpControl::WithoutFlick => &events[jump..],
            JumpControl::WithoutJump => {
                events.retain(|event| !is_jump(event));
                &events[..]
            }
        };
        (landed, moving, play(page, control, frames, lists))
    }

    #[test]
    fn a_jump_ends_the_movement_of_its_list_as_in_swift() {
        for recording in [
            include_str!("../../../../Tests/Fixtures/events/scroll-jump.json"),
            include_str!("../../../../Tests/Fixtures/events/scroll-jump-to-a-message.json"),
            include_str!("../../../../Tests/Fixtures/events/scroll-jump-from-a-bounce.json"),
        ] {
            let (landed, moving, resting) = replay_jump(recording, JumpControl::WithoutFlick);
            assert_ne!(moving[landed - 2].first, moving[landed - 1].first, "{recording}");
            for frame in landed..moving.len() {
                assert_eq!(moving[frame].first, resting[frame].first, "{recording}, frame {frame}");
            }
            assert_ne!(moving[landed].first, moving.last().unwrap().first, "{recording}");
        }
    }

    #[test]
    fn a_jump_in_another_list_leaves_a_glide_alone_as_in_swift() {
        let recording = include_str!("../../../../Tests/Fixtures/events/scroll-jump-in-another-list.json");
        let (landed, moving, without) = replay_jump(recording, JumpControl::WithoutJump);
        assert_eq!(moving[landed].second, Some((150, 0.)));
        assert_eq!(without[landed].second, Some((0, 0.)));
        assert_eq!(without[landed].momentum, Some(true));
        assert_ne!(without[landed - 1].first, without[landed].first);
        for frame in 0..moving.len() {
            let (a, b) = (&moving[frame], &without[frame]);
            assert_eq!((a.first, a.touch, a.momentum), (b.first, b.touch, b.momentum), "frame {frame}");
        }
    }

    #[test]
    fn hosted_wheel_rolls_in_pixels_at_the_current_page_density() {
        use Input::{Bool, Double, Int, List, Null};

        let document = test_document("ScrollView { Rect().frame(width: 200, height: 1000) }.frame(width: 200, height: 200)");
        let id = crate::page::host::tests::hosted_surface(&document, 0, 0);
        let send = |now, events: &[Input<'_>]| {
            let surface = [Int(200), Int(200), Double(now), Int(1), Double(1.5), Int(0), Null, Int(0)];
            hosted_input(id, &surface, 100., 50., events).unwrap();
            crate::with_page_snapshot(id, |s| s.layout.layout.offset(s.layout.root()).y).unwrap() * 1.5
        };
        let wheel = [Int(3), Int(100), Int(50), Int(0), Int(-3), Int(0), Int(0), Bool(false), Int(0), Bool(false)];
        send(0., &[List(&[Int(9), Bool(true), Bool(false)]), List(&wheel)]);
        for (step, pixels) in [(1., 15.), (2., 23.), (47., 180.)] {
            let offset = send(step / 144., &[List(&[Int(10)])]);
            assert!((offset - pixels).abs() < 1e-6, "{step} {offset}");
        }
        assert!(crate::free(id));
    }

    #[test]
    fn hosted_wheel_takes_the_lift_of_an_invisible_pull_only_while_the_host_bounces() {
        use Input::{Bool, Double, Int, List, Null};

        let document = test_document(r#"ScrollView { Rect().frame(width: 200, height: 1000) }.id("list").frame(width: 200, height: 200)"#);
        for (flags, rests) in [(0, false), (0, true), (2, false), (2, true)] {
            let id = crate::page::host::tests::hosted_surface(&document, 0, flags);
            let send = |now, x, y, events: &[Input<'_>]| {
                let surface = [Int(200), Int(200), Double(now), Int(1), Int(1), Int(flags), Null, Int(0)];
                let reply = hosted_input(id, &surface, x, y, events).unwrap();
                let consumed = reply.strip_prefix(b"LPU1").unwrap()[0];
                let offset = crate::with_page_snapshot(id, |s| s.layout.layout.offset(s.layout.root()).y).unwrap();
                (consumed, offset)
            };
            let rest_policy = [Int(24), Bool(rests)];
            let wheel = |now, bounces, dy, phase| {
                let rules = [Int(9), Bool(false), Bool(false)];
                let wheel = [Int(3), Double(100.), Double(50.), Double(0.), Double(dy), Int(phase), Int(0), Bool(true), Int(0), Bool(false)];
                send(now, 100., 50., &[List(&rules), List(&rest_policy), List(&[Int(23), Bool(bounces)]), List(&wheel)])
            };
            let frame = |now, bounces| send(now, 0., 0., &[List(&[Int(23), Bool(bounces)]), List(&rest_policy), List(&[Int(10)])]);

            assert_eq!(wheel(0.01, true, 9., 0).1, 0.);
            assert_eq!(frame(0.02, true), (1, 0.));
            assert_eq!(wheel(0.02, true, 0., 8), (1, 0.));
            assert_eq!(wheel(0.03, false, 9., 0), (0, 0.));
            assert_eq!(frame(0.04, false), (0, 0.));
            assert_eq!(wheel(0.04, false, 0., 8), (0, 0.));
            assert_eq!(wheel(0.05, true, 60., 0).1, -4.);
            assert_eq!(frame(0.06, false), (0, 0.));
            assert_eq!(wheel(0.06, true, 0., 8), (0, 0.));
            assert!(crate::free(id));
        }
    }

    fn wheel_scrolls(id: u64) -> Vec<[f64; 6]> {
        let answer = crate::page::motion(id);
        assert_eq!(answer.state, crate::DONE);
        let bytes = find::<Vec<u8>>(answer.id).unwrap();
        assert!(crate::free(answer.id));
        let mut data = &bytes[9..];
        let mut scrolls = Vec::new();
        while !data.is_empty() {
            let instance = count(&mut data);
            let _node = count(&mut data);
            if instance == u32::MAX as usize {
                assert!(!scrolls.is_empty());
                data = &data[12..];
                continue;
            }
            scrolls.push(std::array::from_fn(|_| f64::from_le_bytes(data.split_off(..8).unwrap().try_into().unwrap())));
        }
        scrolls
    }

    fn wheel_scroll_pulled(scrolls: Vec<[f64; 6]>, expected: usize) -> bool {
        assert_eq!(scrolls.len(), expected);
        let beyond = |offset: f64, content: f64, size: f64| offset < 0. || offset > (content - size).max(0.);
        scrolls.into_iter().any(|[x, y, width, height, frame_width, frame_height]| {
            beyond(x, width, frame_width) || beyond(y, height, frame_height)
        })
    }

    enum WheelTrace { Titles, Swipes, Glides }

    fn replay_wheels(code: &str, cases: std::str::Lines<'_>, trace: WheelTrace) -> [(usize, usize, usize); 2] {
        use Input::{Bool, Double, Int, List, Null, Text};
        use loom_runtime::layout::tree::Kind;

        let document: Vec<_> = (0..code.len()).step_by(2).map(|i| u8::from_str_radix(&code[i..i + 2], 16).unwrap()).collect();
        let mut counts = [(0, 0, 0); 2];
        let mut lifts = [(0, 0, 0); 2];
        for line in cases {
            let [rtl, steps, expected] = line.split('|').collect::<Vec<_>>()[..] else { panic!("{line}") };
            let rtl = rtl.parse::<bool>().unwrap();
            let count = &mut counts[usize::from(rtl)];
            count.0 += 1;
            assert_eq!(steps.split(';').count(), expected.split(';').count(), "{line}");
            let mut flags = if rtl { 2 } else { 0 };
            let id = crate::page::host::tests::hosted_surface(&document, 0, flags);
            let packet = |now, flags, context: &[Input<'_>], controls: &[Input<'_>]| {
                let surface = [Int(180), Int(300), Double(now), Int(1), Int(1), Int(flags), Null, Int(0)];
                [b"LPI1", &written(&[List(&surface), List(&[]), List(context), List(controls)])[..]].concat()
            };
            let advance = |now, flags, events: &[Input<'_>]| {
                let frame = crate::page::step(id, Some(&packet(now, flags, events, &[])), Output::Advance);
                assert_eq!(frame.state, crate::DONE, "{line}");
            };
            let mut now = 1.;
            let mut glide_owner = false;
            for (i, (action, expected)) in steps.split(';').zip(expected.split(';')).enumerate() {
                count.1 += 1;
                now += 0.016;
                advance(now, flags, &[]);
                let wheel = |y, dx: f64, dy, phase, momentum, precise| {
                    let (x, y) = (Int(90), Double(y));
                    let dx = Double(if rtl { -dx } else { dx });
                    let input = [Int(3), x, y, dx, Double(dy), Int(phase), Int(momentum), Bool(precise), Int(0), Bool(true)];
                    let data = packet(now, flags, &[x, y, Int(0)], &[List(&input)]);
                    let answer = dispatch(id, Some(&data));
                    assert_eq!(answer.state, crate::DONE, "{line}, step {i}");
                    let bytes = find::<Vec<u8>>(answer.id).unwrap();
                    assert!(crate::free(answer.id));
                    bytes
                };
                let mut consumed = None;
                let mut pulled = None;
                match action.split_whitespace().collect::<Vec<_>>().as_slice() {
                    ["turn", y, dx, dy] => {
                        wheel(y.parse().unwrap(), dx.parse().unwrap(), dy.parse().unwrap(), 0, 0, true);
                        glide_owner = true;
                    }
                    ["lift"] => {
                        let y = if matches!(trace, WheelTrace::Titles) { 15. } else { 0. };
                        wheel(y, 0., 0., 8, 0, true);
                        if matches!(trace, WheelTrace::Glides) {
                            pulled = Some(wheel_scroll_pulled(wheel_scrolls(id), 4));
                        }
                    }
                    ["cancel"] => {
                        wheel(0., 0., 0., 16, 0, true);
                        glide_owner = false;
                    }
                    ["glide", y, dx, dy] => {
                        let reply = wheel(y.parse().unwrap(), dx.parse().unwrap(), dy.parse().unwrap(), 0, 4, true);
                        consumed = Some(reply.strip_prefix(b"LPU1").unwrap()[0]);
                    }
                    ["notch", y, dy] => {
                        wheel(y.parse().unwrap(), 0., dy.parse().unwrap(), 0, 0, false);
                        glide_owner = true;
                    }
                    ["calm"] => flags |= 4,
                    [name @ ("top" | "grow" | "gone")] => advance(now, flags, &[List(&[Int(1), Text(name), List(&[])])]),
                    ["wait", seconds] => {
                        now += seconds.parse::<f64>().unwrap();
                        advance(now, flags, &[]);
                    }
                    _ => panic!("{action}"),
                }
                if matches!(trace, WheelTrace::Glides) {
                    advance(now, flags, &[]);
                }
                let expected = if matches!(trace, WheelTrace::Glides) && (action == "lift" || consumed.is_some()) {
                    let (offsets, marker) = expected.rsplit_once(' ').unwrap();
                    assert!(matches!(marker, "+" | "-"), "{line}");
                    if let Some(byte) = consumed {
                        assert_eq!(byte, u8::from(marker == "+"), "consumed: rtl {rtl}, {steps}, step {i} ({action})");
                        count.2 += 1;
                        if byte == 0 { glide_owner = false; }
                    } else {
                        let pulled = pulled.unwrap();
                        let still = glide_owner && flags & 4 != 0;
                        if still { glide_owner = false; }
                        assert_eq!(pulled || still, marker == "+", "lift: rtl {rtl}, {steps}, step {i}");
                        let totals = &mut lifts[usize::from(rtl)];
                        totals.0 += 1;
                        totals.1 += usize::from(pulled);
                        totals.2 += usize::from(still);
                    }
                    offsets
                } else {
                    expected
                };
                let actual = crate::with_page_snapshot(id, |s| {
                    let tree = &s.layout.layout.tree;
                    let node = |kind| tree.nodes.iter().position(|n| n.kind == kind).unwrap() as u32;
                    let offset = s.display.drawing().unwrap().segment_offset(s.layout, node(Kind::Segments));
                    match trace {
                        WheelTrace::Titles => format!("{:?} {offset:?}", tree.offset(node(Kind::Scroll)).y),
                        WheelTrace::Swipes => {
                            let log = s.session.values().text(s.session.state()[0]).unwrap();
                            format!("{offset:?} {log}")
                        }
                        WheelTrace::Glides => {
                            let mut offsets = Vec::new();
                            for e in (0..s.session.instances().len()).filter_map(|i| s.layout.element(i)) {
                                match tree.n(e).kind {
                                    Kind::Scroll => offsets.push(format!("{:?}", tree.offset(e).y)),
                                    Kind::HScroll => offsets.push(format!("{:?}", tree.offset(e).x)),
                                    _ => {}
                                }
                            }
                            offsets.push(format!("{offset:?}"));
                            offsets.join(" ")
                        }
                    }
                }).unwrap();
                assert_eq!(actual, expected, "rtl {rtl}, {steps}, step {i} ({action})");
            }
            assert!(crate::free(id));
        }
        if matches!(trace, WheelTrace::Glides) {
            assert_eq!(lifts, [(30, 2, 1); 2]);
        }
        counts
    }

    #[test]
    fn hosted_row_swipes_match_the_swift_recording() {
        use crate::page::{host, open_hosted, queries::query, step};
        use Input::{Bool, Double, Int, List, Null, Record, Text};

        const RECORDING: &str = include_str!("../../../runtime/tests/fixtures/row-swipes.txt");

        fn encoded(fields: &[Input<'_>]) -> Vec<u8> {
            let mut w = frame::Writer(b"LPI1".to_vec());
            library::input(&mut w, List(fields)).unwrap();
            w.0
        }

        extern "C" fn measure(_: u64, kind: u32, request: u64, _: usize) {
            if kind != host::TEXT { return; }
            let question = find::<Vec<u8>>(request).unwrap();
            for title in RECORDING.lines().nth(1).unwrap().split(';') {
                let mut fields = title.rsplitn(3, ' ');
                let height = fields.next().unwrap();
                let width = fields.next().unwrap();
                let text = match fields.next().unwrap() { "" => " ", text => text };
                let mut key = frame::Writer(Vec::new());
                library::input(&mut key, Text(text)).unwrap();
                if question.windows(key.0.len()).any(|part| part == key.0) {
                    let size = encoded(&[Double(width.parse().unwrap()), Double(height.parse().unwrap())]);
                    host::answer(request, Some(&size));
                    return;
                }
            }
        }

        fn swipes(id: u64, calls: &mut String) -> Option<Vec<(u64, u32, f64)>> {
            let answer = query(id, &[Text("swipes")])?;
            let data = [b"LPI1\x06", &answer[..]].concat();
            packet(&data, |value| {
                let List([List(rows), List(_), List(sent)]) = value else { return None };
                for call in *sent {
                    calls.push(match call {
                        List([Int(_), Int(_), List([Text("began" | "changed" | "ended"), Double(_), Double(_), Double(_)])]) => 'm',
                        List([Int(_), Int(_), Int(-1 | 1)]) => 's',
                        _ => return None,
                    });
                }
                rows.iter().map(|row| {
                    let List([Int(identity), Int(node), Bool(_), Bool(_), Double(direction), Double(_), Int(handle), ..]) = row else {
                        return None;
                    };
                    let motion = find::<std::sync::Mutex<loom_motion::SwipeMotion>>(*handle as u64)?;
                    assert!(crate::free(*handle as u64));
                    let motion = motion.lock().unwrap();
                    let scale = motion.parameters().display_scale;
                    let offset = direction * (motion.body().value * scale).round() / scale;
                    Some((*identity as u64, (*node).try_into().ok()?, offset))
                }).collect()
            })
        }

        let hex = RECORDING.lines().next().unwrap();
        let document: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let mut counts = [(0, 0); 3];
        for case in RECORDING.split("\ncase ").skip(1) {
            let (name, steps) = case.split_once('\n').unwrap();
            let [_, rtl, calm] = name.split_whitespace().collect::<Vec<_>>()[..] else { panic!("{name}") };
            let flags = 2 * i64::from(rtl.parse::<bool>().unwrap()) + 4 * i64::from(calm.parse::<bool>().unwrap());
            let count = &mut counts[flags as usize / 2];
            count.0 += 1;
            let surface = |now| [Int(400), Int(420), Double(now), Int(1), Int(1), Int(flags), Null, Int(0)];
            let mut now = 1.;
            let opening = encoded(&[List(&surface(now)), List(&[]), List(&[]), Record(&[]), Null, Bool(false), Text("rawInputs")]);
            let opened = open_hosted(Some(&document), 2, Some(&opening), host::Asker::new(0, measure));
            assert_eq!(opened.state, crate::DONE, "{name}");
            let id = opened.id;
            let mut calls = String::new();
            for line in steps.lines() {
                let [action, log, places] = line.split(" | ").collect::<Vec<_>>()[..] else { panic!("{line}") };
                let words: Vec<_> = action.split_whitespace().collect();
                let number = |i: usize| words[i].parse::<f64>().unwrap();
                now += if words[0] == "wait" { number(1) } else { 0.016 };
                let events: &[Input<'_>] = match words[0] {
                    "work" => &[List(&[Int(1), Text("work"), List(&[Bool(words[1].parse().unwrap())])])],
                    "wheel" | "wait" => &[],
                    _ => panic!("{line}"),
                };
                let data = encoded(&[List(&surface(now)), List(&[]), List(events), List(&[])]);
                assert_eq!(step(id, Some(&data), Output::Advance).state, crate::DONE, "{name}: {line}");
                if words[0] == "wheel" {
                    let phase = match words[4] { "began" => 1, "changed" => 4, "ended" => 8, _ => panic!("{line}") };
                    let (x, y) = (Int(200), Double(number(1) * 70. + 35.));
                    let wheel = [Int(3), x, y, Double(number(2)), Double(number(3)), Int(phase), Int(0), Bool(true), Int(0), Bool(true)];
                    let data = encoded(&[List(&surface(now)), List(&[]), List(&[x, y, Int(0)]), List(&[List(&wheel)])]);
                    let revision = crate::with_page_snapshot(id, |s| s.revision).unwrap();
                    let answer = dispatch(id, Some(&data));
                    assert_eq!(answer.state, crate::DONE, "{name}: {line}");
                    let bytes = find::<Vec<u8>>(answer.id).unwrap();
                    let reply = bytes.strip_prefix(b"LPU1").unwrap();
                    assert!(matches!(reply, [0 | 1, 0, 0, 0, 0] | [0 | 1, 0, 0, 0, 0, 1]), "{name}: {line}: {reply:?}");
                    let changed = crate::with_page_snapshot(id, |s| s.revision != revision).unwrap();
                    assert_eq!(reply.len() == 6, changed, "{name}: {line}");
                    assert!(crate::free(answer.id));
                }
                let mut rows = swipes(id, &mut calls).unwrap_or_else(|| panic!("{name}: {line}: invalid swipe reply"));
                assert_eq!(calls, log.chars().filter(|c| matches!(c, 'm' | 's')).collect::<String>(), "{name}: {line}");
                let offsets: Vec<_> = crate::with_page_snapshot(id, |s| {
                    let actual = s.session.values().text(s.session.state()[0]).unwrap().replace(' ', ",");
                    assert_eq!(actual, log, "{name}: {line}");
                    s.session.instances().iter().filter_map(|row| {
                        let properties = row.properties.slice(s.session.properties()).unwrap();
                        if !properties.iter().any(|p| p.key == 137) { return None; }
                        let swipe = rows.iter().position(|&(identity, node, _)| identity == row.identity.0 && node == row.node.0);
                        Some(swipe.map_or(0., |i| rows.swap_remove(i).2))
                    }).collect()
                }).unwrap();
                assert!(rows.is_empty(), "{name}: {line}: unmatched rows {rows:?}");
                let expected: Vec<_> = places.split_whitespace().map(|n| n.parse::<f64>().unwrap()).collect();
                assert_eq!(offsets, expected, "{name}: {line}");
                count.1 += 1;
            }
            assert!(crate::free(id));
        }
        assert_eq!(counts, [(16, 231); 3]);
    }

    #[test]
    fn wheel_packets_move_and_close_a_revealed_row_as_recorded_in_swift() {
        use Input::{Bool, Double, Int, List, Null, Text};
        let recording = include_str!("../../../runtime/tests/fixtures/row-wheels.txt").replace("\r\n", "\n");
        let (hex, rest) = recording.split_once('\n').unwrap();
        let document: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let (titles, cases) = rest.split_once("\ncase ").unwrap();
        let packet = |now, metrics: &[Input<'_>], context: &[Input<'_>], controls: &[Input<'_>]| {
            let surface = [Int(400), Int(120), Double(now), Int(1), Int(1), Int(0), Null, Int(0)];
            [b"LPI1", &written(&[List(&surface), List(metrics), List(context), List(controls)])[..]].concat()
        };
        for case in cases.split("\ncase ") {
            let (name, steps) = case.split_once('\n').unwrap();
            let page = crate::page::open(Some(&document), 2, Some(&packet(0., &[], &[], &[])));
            assert_eq!(page.state, crate::DONE, "{name}");
            let id = page.id;
            let handle = find::<PageHandle>(id).unwrap();
            let row = handle.lock().unwrap().as_ref().unwrap().page.named_instance("row").unwrap();
            let sizes: Vec<_> = titles.split(';').map(|title| {
                let mut fields = title.rsplitn(3, ' ');
                let height = fields.next().unwrap().parse().unwrap();
                let width = fields.next().unwrap().parse().unwrap();
                let text = match fields.next().unwrap() { "" => " ", title => title };
                [Int(0), Int(row.into()), Text(text), Int(1), Int(400), Double(width), Double(height), Bool(true)]
            }).collect();
            let metrics: Vec<_> = sizes.iter().map(|size| List(size)).collect();
            let (mut now, mut phase, mut x, mut y) = (0., 1, 0., 0.);
            for step in steps.lines() {
                let [action, log, place] = step.split(" | ").collect::<Vec<_>>()[..] else { panic!("{step}") };
                let mut words = action.split_whitespace();
                let kind = words.next().unwrap();
                let mut number = || words.next().unwrap().parse::<f64>().unwrap();
                now += if kind == "wait" { number() } else { 0.016 };
                if kind != "wait" {
                    if kind != "lift" {
                        (x, y) = (number(), number());
                    }
                    let (x, y) = (Double(x), Double(y));
                    let wheel = |dx, dy, flags, precise| {
                        [Int(3), x, y, Double(dx), Double(dy), Int(flags), Int(0), Bool(precise), Int(0), Bool(true)]
                    };
                    let send = |events: &[Input<'_>]| {
                        let data = packet(now, &metrics, &[x, y, Int(0)], events);
                        let answer = dispatch(id, Some(&data));
                        assert_eq!(answer.state, crate::DONE, "{name}: {step}");
                        let bytes = find::<Vec<u8>>(answer.id).unwrap();
                        let reply = bytes.strip_prefix(b"LPU1").unwrap();
                        let changes = u32::from_le_bytes(reply[1..5].try_into().unwrap());
                        assert!(reply[0] <= 1 && reply[5..].len() / 5 >= changes as usize, "{name}: {step}");
                        assert!(crate::free(answer.id));
                    };
                    match kind {
                        "wheel" => send(&[List(&wheel(number(), number(), std::mem::replace(&mut phase, 4), true))]),
                        "lift" => {
                            phase = 1;
                            send(&[List(&wheel(0., 0., 8, true))]);
                        }
                        "notch" => send(&[List(&wheel(number() / 40., number() / 40., 0, false))]),
                        "click" => send(&[List(&[Int(0), x, y, Int(1)]), List(&[Int(1), x, y, Null, Bool(false)])]),
                        _ => panic!("{step}"),
                    }
                }
                if place == "-" { continue; }
                let frame = crate::page::step(id, Some(&packet(now, &[], &[], &[])), Output::Advance);
                assert_eq!(frame.state, crate::DONE, "{name}: {step}");
                let guard = handle.lock().unwrap();
                let page = &guard.as_ref().unwrap().page;
                let session = page.snapshot().unwrap().session;
                let actual = session.values().text(session.state()[0]).unwrap();
                assert_eq!(actual, log, "{name}: {step}");
                let offset = match page.swiped_rows().as_slice() {
                    [] => 0.,
                    [swipe] => {
                        let scale = swipe.motion.parameters().display_scale;
                        swipe.direction * (swipe.motion.body().value * scale).round() / scale
                    }
                    _ => panic!("{name}: {step}"),
                };
                assert_eq!(offset, place.parse::<f64>().unwrap(), "{name}: {step}");
            }
            assert!(crate::free(id));
        }
    }

    #[test]
    fn focus_input_can_carry_a_click_point() {
        for clicks in [1, 2] {
            for extends in [false, true] {
                let point = [Input::Int(16), Input::Int(2), Input::Double(12.), Input::Double(8.)];
                let input = [&point[..], &[Input::Int(clicks), Input::Bool(extends)]].concat();
                let press = Press { point: Point { x: 12., y: 8. }, clicks, extends };
                assert!(matches!(typed(Input::List(&input)), Some(Typed::Focus(Some(2), Some(found))) if found == press));
            }
        }
    }

    #[test]
    fn search_clear_respects_the_control_under_the_pointer() {
        use Input::{Bool, Int, List, Null};
        for (cover, expected) in [
            ("", ""),
            (r##"Rect().fill("#808080").frame(width: 200, height: 30).onTap { emit("tap") }.aboveNatives()"##, "cat"),
            (r##"Rect().fill("#808080").frame(width: 200, height: 30).onTap { emit("tap") }.aboveNatives().hitThrough(true)"##, ""),
            (r##"Rect().fill("#808080").frame(width: 200, height: 30).onTap { emit("tap") }"##, ""),
        ] {
            let id = open(&format!(r#"
                state query = "cat"
                ZStack {{
                    SearchField("Search", text: $query).frame(width: 200, height: 30)
                    {cover}
                }}"#));
            let surface = [Int(200), Int(100), Int(0), Int(1), Int(1), Int(8), Null, Int(1)];
            let (x, y) = (Int(183), Int(50));
            for event in [&[Int(0), x, y, Int(1)][..], &[Int(1), x, y, Null, Bool(false)]] {
                hosted_input(id, &surface, 183., 50., &[List(event)]).unwrap();
            }
            crate::with_page_snapshot(id, |s| {
                assert_eq!(s.session.values().text(s.session.state()[0]).unwrap(), expected, "{cover}");
            }).unwrap();
            assert!(crate::free(id));
        }
    }

    #[test]
    fn search_clear_click_empties_focused_query_then_ends_search() {
        let id = open(r#"state query = "cat" SearchField("Search", text: $query).frame(width: 300, height: 30)"#);
        type_field(id, Typed::Focus(Some(0), None));
        let point = Point { x: 183., y: 50. };
        for click in 0..2 {
            let handle = find::<PageHandle>(id).unwrap();
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            let surface = live.surface;
            follow_press(live, &Control::ClickPress { point, clicks: 1 }, surface, 0);
            follow_press(live, &Control::Release { point, window_local: None, cancelled: false }, surface, 0);
            drop(guard);
            crate::with_page_snapshot(id, |s| {
                assert_eq!(s.session.values().text(s.session.state()[0]).unwrap(), "");
                assert_eq!(s.layout.focused_field().is_some(), click == 0, "click {click}");
            }).unwrap();
        }
        assert!(crate::free(id));
    }

    #[test]
    fn search_clear_click_empties_unfocused_query_then_ends_search() {
        let id = open(r#"state query = "cat" SearchField("Search", text: $query).frame(width: 300, height: 30)"#);
        let point = Point { x: 183., y: 50. };
        for click in 0..2 {
            let handle = find::<PageHandle>(id).unwrap();
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            let surface = live.surface;
            follow_press(live, &Control::ClickPress { point, clicks: 1 }, surface, 0);
            follow_press(live, &Control::Release { point, window_local: None, cancelled: false }, surface, 0);
            drop(guard);
            crate::with_page_snapshot(id, |s| {
                assert_eq!(s.session.values().text(s.session.state()[0]).unwrap(), "");
                assert_eq!(s.layout.focused_field().is_some(), click == 0, "click {click}");
            }).unwrap();
        }
        assert!(crate::free(id));
    }

    #[test]
    fn cancelled_search_clear_press_does_not_consume_next_release() {
        let id = open(r#"state query = "cat" SearchField("Search", text: $query).frame(width: 300, height: 30)"#);
        let point = Point { x: 183., y: 50. };
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        let surface = live.surface;
        follow_press(live, &Control::ClickPress { point, clicks: 1 }, surface, 0);
        follow_press(live, &Control::CancelPress, surface, 0);
        follow_press(live, &Control::Release { point, window_local: None, cancelled: false }, surface, 0);
        drop(guard);
        crate::with_page_snapshot(id, |s| {
            assert_eq!(s.session.values().text(s.session.state()[0]).unwrap(), "cat");
        }).unwrap();
        assert!(crate::free(id));
    }

    fn open(source: &str) -> u64 {
        let id = test_page(source);
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        let mut surface = live.surface;
        surface.viewport = loom_runtime::layout::box_model::Size { width: 200., height: 100. };
        surface.accessibility = true;
        surface.reduces_motion = true;
        perform(live, surface, &[], &[], Output::Advance).unwrap();
        id
    }

    fn type_field(id: u64, input: Typed<'_>) -> u8 {
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        type_into(live, input, live.surface).unwrap()[4]
    }

    #[test]
    fn a_typed_field_reports_each_change_of_responder_once() {
        let id = open(r#"
            state log = ""
            state note = ""
            VStack {
                TextField("A", text: $note).onFocus { if focused && responder && animated { log += "A"; emit("focus", focused) } else { log += "a" } }
                TextField("B", text: $note).onFocus { if focused { log += "B" } else { log += "b" } }
            }
        "#);
        {
            let handle = find::<PageHandle>(id).unwrap();
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            let mut surface = live.surface;
            surface.renders_frames = true;
            perform(live, surface, &[], &[], Output::Advance).unwrap();
        }
        let steps = [(Some(0), "A"), (Some(0), "A"), (Some(1), "AaB"), (None, "AaBb")];
        for (index, (field, expected)) in steps.into_iter().enumerate() {
            type_field(id, Typed::Focus(field, None));
            if index == 0 {
                let handle = find::<PageHandle>(id).unwrap();
                let mut guard = handle.lock().unwrap();
                let live = guard.as_mut().unwrap();
                let at = Typed::hit(Caret { index: 0, upstream: false }, 1, false);
                let rules = Segmented { clusters: character_ends, words: |_| vec![] };
                live.page.continue_edit(at, &rules, &Rows::default(), System::Linux, live.surface, &mut live.metrics, true).unwrap();
                assert_eq!(live.page.snapshot().unwrap().session.effects().len(), 1);
            }
            crate::with_page_snapshot(id, |s| {
                assert_eq!(s.session.values().text(s.session.state()[0]).unwrap(), expected);
            }).unwrap();
        }
        assert!(crate::free(id));
    }

    #[test]
    fn tab_from_a_key_entry_selects_the_first_text_field() {
        use Input::{Bool, Int, List};
        let id = open(
            r#"
            state name = "Ada"
            VStack { KeyEntry(text: "123", selection: [0, 0]).frame(height: 30).onChange {} TextField("Name", text: $name) }
        "#,
        );
        type_field(id, Typed::Focus(Some(0), None));
        {
            let surface = [200, 100, 0, 1, 1, 4, 1, 1].map(Int);
            let mut packet = b"LPI1".to_vec();
            packet.extend(written(&[
                List(&surface),
                List(&[]),
                List(&[Int(0); 3]),
                List(&[List(&[Int(5), Bool(true)]), List(&[Int(19)])]),
            ]));
            let answer = dispatch(id, Some(&packet));
            assert_eq!(answer.state, crate::DONE);
            assert!(crate::free(answer.id));
            crate::with_page_snapshot(id, |s| {
                assert_eq!(s.layout.focused_field().unwrap().1.edit.selection(), 0..3);
            })
            .unwrap();
            type_field(id, Typed::Unmark);
        }
        type_field(id, Typed::Text("B"));
        crate::with_page_snapshot(id, |s| {
            assert_eq!(s.session.values().text(s.session.state()[0]).unwrap(), "B");
        })
        .unwrap();
        assert!(crate::free(id));
    }

    #[test]
    fn a_focus_handler_can_add_and_remove_views() {
        use Input::{Bool, Int, List, Null, Text};

        install_field_host();
        let search = r#"SearchField("Find", text: $find).id("find").frame(width: 200, height: 40)
            .onFocus { searching = focused; log = "\(log)\(focused) \(responder), " }"#;
        let view = "Rect().frame(width: 200, height: 20)";
        let surface = [Int(320), Int(240), Int(0), Int(1), Int(1), Int(8), Null, Int(1)];
        for (body, [closed, open]) in [
            (format!("if !searching {{ {view} }}\n{search}"), [20., 0.]),
            (format!("if searching {{ {view} }}\n{search}"), [0., 20.]),
            (format!("{search}\nif !searching {{ {view} }}"), [0., 0.]),
            (format!("{search}\nif searching {{ {view} }}"), [0., 0.]),
        ] {
            for focus in [&[Int(5), Bool(true)][..], &[Int(16), Text("find"), Int(0)]] {
                let id = test_page(&format!(r#"
                    state log = ""
                    state find = ""
                    state searching = false
                    VStack(spacing: 0) {{
                        {body}
                        Spacer()
                    }}.frame(width: 320, height: 240)
                "#));
                let check = |event: &[Input<'_>], place: f64, log: &str, find: &str| {
                    let answer = hosted_input(id, &surface, 0., 0., &[List(event)]).unwrap_or_else(|| panic!("{body} {event:?}"));
                    crate::with_page_snapshot(id, |s| {
                        let text = |at: usize| s.session.values().text(s.session.state()[at]).unwrap();
                        let at = s.layout.unique_instance(s.session, "find", None).unwrap()[0].unwrap();
                        let top = s.layout.shifted_frame(s.layout.element(at as usize).unwrap()).y;
                        assert_eq!((top, &*text(0), &*text(1)), (place, log, find), "{body} {event:?}");
                    }).unwrap();
                    answer[4] & 1
                };
                check(&[Int(10)], closed, "", "");
                let taken = check(focus, open, "true true, ", "");
                assert!(matches!(focus[0], Int(5)) || taken == 1, "{body}");
                assert_eq!(check(&[Int(12), Text("X")], open, "true true, ", "X"), 1, "{body}");
                assert!(crate::free(id));
            }
        }
    }

    #[test]
    fn a_focus_handler_can_shut_its_own_field() {
        use Input::{Bool, Int, List, Null};

        install_field_host();
        let id = test_page(r#"
            state log = ""
            state shut = false
            state name = ""
            TextField("Name", text: $name).disabled(shut).frame(width: 200, height: 40)
                .onFocus { shut = focused; log = "\(log)\(focused) \(responder), " }
        "#);
        let surface = [Int(320), Int(240), Int(0), Int(1), Int(1), Int(8), Null, Int(1)];
        for told in ["true true, false false, ", "true true, false false, true true, false false, "] {
            for event in [&[Int(5), Bool(true)][..], &[Int(10)]] {
                hosted_input(id, &surface, 0., 0., &[List(event)]).unwrap();
                let log = crate::with_page_snapshot(id, |s| s.session.values().text(s.session.state()[0]).unwrap().to_owned()).unwrap();
                assert_eq!(log, told);
            }
            assert!(find::<PageHandle>(id).unwrap().lock().unwrap().as_mut().unwrap().page.focused_identity().is_none());
        }
        assert!(crate::free(id));
    }

    #[test]
    fn tab_selects_the_whole_text_of_every_kind_of_field() {
        use Input::{Bool, Int, List, Null, Text};

        install_field_host();
        for inactive in [0, 64] {
            let id = test_page(r#"
                state line = "Hello big world"
                state secret = "hunter"
                state link = "durov"
                state robot = "echo"
                state find = "cats"
                state people = "ann"
                VStack(spacing: 0) {
                    TextField("Line", text: $line).frame(width: 200, height: 30)
                    TextField("Secret", text: $secret).secure().frame(width: 200, height: 30)
                    TextField("Link", text: $link).prefix("t.me/").frame(width: 200, height: 30)
                    TextField("Robot", text: $robot).suffix("bot").frame(width: 200, height: 30)
                    SearchField("Find", text: $find).frame(width: 200, height: 30)
                    TokenField("People", text: $people, tokens: []).frame(width: 200, height: 30)
                }
            "#);
            let surface = [Int(320), Int(240), Int(0), Int(1), Int(1), Int(8 | inactive), Null, Int(1)];
            let tab = |forward: bool, at: usize, length: usize, letter: &str| {
                let mut selected = Vec::new();
                for events in [&[List(&[Int(5), Bool(forward)]), List(&[Int(19)])][..], &[List(&[Int(15)])], &[List(&[Int(12), Text(letter)])]] {
                    hosted_input(id, &surface, 0., 0., events).unwrap();
                    selected.push(crate::with_page_snapshot(id, |s| s.layout.focused_field().unwrap().1.edit.selection()).unwrap());
                }
                assert_eq!(selected, [0..length, 0..length, 1..1], "field {at}, flags {inactive}");
                crate::with_page_snapshot(id, |s| {
                    assert_eq!(s.session.values().text(s.session.state()[at]).unwrap(), letter, "field {at}, flags {inactive}");
                }).unwrap();
            };
            for (at, length) in [15, 6, 5, 4, 4, 3].into_iter().enumerate() {
                tab(true, at, length, "X");
            }
            for at in (0..5).rev() {
                tab(false, at, 1, "Y");
            }
            assert!(crate::free(id));
        }
    }

    #[test]
    fn tab_selects_the_next_text_after_the_app_rewrote_the_typed_one() {
        use Input::{Bool, Int, List, Text};

        install_field_host();
        let id = test_page(r#"
            state phone = ""
            state name = "Ada"
            VStack(spacing: 0) {
                TextField("Phone", text: $phone).frame(width: 200, height: 30).onChange { phone = "+\(newValue)" }
                TextField("Name", text: $name).frame(width: 200, height: 30)
            }
        "#);
        for event in [&[Int(5), Bool(true)][..], &[Int(15)], &[Int(12), Text("1")], &[Int(5), Bool(true)]] {
            field_list_input(id, 0., 0., &[List(event)]).unwrap();
        }
        crate::with_page_snapshot(id, |s| {
            assert_eq!(s.session.values().text(s.session.state()[0]).unwrap(), "+1");
            assert_eq!(s.layout.focused_field().unwrap().1.edit.selection(), 0..3);
        }).unwrap();
        assert!(crate::free(id));
    }

    fn token_field(people: usize, query: &str, more: &str) -> u64 {
        install_field_host();
        let people: Vec<_> = (1..=people).map(|id| format!(r#"["id": {id}, "title": "P{id}"]"#)).collect();
        hosted(&format!(r#"
            state log = ""
            state query = "{query}"
            state people = [{}]
            VStack(spacing: 0) {{
                TokenField("Find", text: $query, tokens: people).id("find").frame(width: 180, height: 60)
                    .onRemove {{ log += "remove " + (id == nil ? "nil" : str(id)) + ", "; people = filter(people, p => p.id != id) }}
                    .onChange {{ log += "change " + newValue + ", " }}{more}
                TextField("Name").id("name").frame(width: 180, height: 30)
            }}
        "#, people.join(", ")))
    }

    fn send_to_field(id: u64, event: &[Input<'_>]) -> u8 {
        field_list_input(id, 0., 0., &[Input::List(event)]).unwrap()[4]
    }

    fn press_in_field(id: u64, name: &str, flags: u32) -> u8 {
        send_to_field(id, &[Input::Int(11), Input::Text(name), Input::Null, Input::Int(flags.into())])
    }

    fn field_state(id: u64) -> (String, String, Option<(std::ops::Range<usize>, Option<i64>)>) {
        crate::with_page_snapshot(id, |s| {
            let text = |at: usize| s.session.values().text(s.session.state()[at]).unwrap().to_owned();
            let field = s.layout.focused_field().map(|(at, field)| (field.edit.selection(), s.layout.chosen_token(at).map(|token| token.id)));
            (text(0), text(1), field)
        }).unwrap()
    }

    #[test]
    fn a_token_field_takes_the_focus_that_the_page_or_the_app_asks_for() {
        use Input::{Int, Text};

        let id = token_field(1, "ab", "");
        let find = crate::with_page_snapshot(id, |s| {
            let kind = loom_runtime::layout::tree::Kind::TokenField as u8;
            s.session.instances().iter().find(|node| node.kind == kind).unwrap().identity.0
        }).unwrap();
        for target in [Text("find"), Int(find as i64), Text("")] {
            assert_eq!(send_to_field(id, &[Int(16), Text("name"), Int(0)]), 1);
            assert_eq!(send_to_field(id, &[Int(16), target, Int(0)]), 1, "{target:?}");
            assert_eq!(field_state(id).2, Some((2..2, None)), "{target:?}");
        }
        assert_eq!(send_to_field(id, &[Int(12), Text("c")]) & 1, 1);
        assert_eq!(field_state(id), ("change abc, ".into(), "abc".into(), Some((3..3, None))));
        assert!(crate::free(id));
    }

    #[test]
    fn keys_choose_and_remove_the_tokens_of_a_field_as_in_swift() {
        use Input::{Bool, Int, Text};
        use loom_runtime::controls::keyboard::COMMAND;

        type Step<'a> = (&'a str, u32, &'a str, &'a str, std::ops::Range<usize>, Option<i64>);
        let empty: &[Step<'_>] = &[
            ("backspace", 0, "", "", 0..0, Some(3)),
            ("backspace", 0, "remove 3, ", "", 0..0, None),
            ("left", 0, "", "", 0..0, Some(2)),
            ("left", 0, "", "", 0..0, Some(1)),
            ("left", 0, "", "", 0..0, Some(1)),
            ("backspace", 0, "remove 1, ", "", 0..0, Some(2)),
            ("right", 0, "", "", 0..0, None),
            ("left", 0, "", "", 0..0, Some(2)),
            ("home", 0, "", "", 0..0, None),
            ("left", 0, "", "", 0..0, Some(2)),
            ("left", SHIFT, "", "", 0..0, None),
            ("backspace", COMMAND, "", "", 0..0, None),
            ("backspace", SHIFT, "", "", 0..0, Some(2)),
            ("x", 0, "change x, ", "x", 1..1, None),
            ("backspace", 0, "change , ", "", 0..0, None),
        ];
        let filled: &[Step<'_>] = &[
            ("backspace", 0, "change , ", "", 0..0, None),
            ("a", 0, "change a, ", "a", 1..1, None),
            ("b", 0, "change ab, ", "ab", 2..2, None),
            ("left", 0, "", "ab", 1..1, None),
            ("home", 0, "", "ab", 0..0, None),
            ("left", 0, "", "ab", 0..0, Some(3)),
            ("left", 0, "", "ab", 0..0, Some(2)),
            ("backspace", 0, "remove 2, ", "ab", 0..0, Some(3)),
            ("right", 0, "", "ab", 2..2, None),
            ("c", 0, "change abc, ", "abc", 3..3, None),
            ("home", 0, "", "abc", 0..0, None),
            ("backspace", 0, "", "abc", 0..0, Some(3)),
            ("d", 0, "change dabc, ", "dabc", 1..1, None),
        ];
        for (query, steps) in [("", empty), ("abc", filled)] {
            let id = token_field(3, query, "");
            send_to_field(id, &[Int(5), Bool(true)]);
            assert_eq!(field_state(id).2, Some((0..query.len(), None)));
            let mut seen = 0;
            for (at, &(key, flags, told, text, ref selection, chosen)) in steps.iter().enumerate() {
                if key.len() == 1 {
                    send_to_field(id, &[Int(12), Text(key)]);
                } else {
                    press_in_field(id, key, flags);
                }
                let (log, query, field) = field_state(id);
                let news = &log[std::mem::replace(&mut seen, log.len())..];
                assert_eq!((news, query.as_str(), field), (told, text, Some((selection.clone(), chosen))), "step {at}, {key}");
            }
            assert!(crate::free(id));
        }
    }

    #[test]
    fn a_token_field_without_tokens_asks_to_remove_what_stands_before_it() {
        use Input::{Int, Text};
        use loom_runtime::controls::keyboard::COMMAND;

        for (more, told) in [("", "remove nil, "), (".busy(true)", "")] {
            let id = token_field(0, "", more);
            send_to_field(id, &[Int(5), Input::Bool(true)]);
            press_in_field(id, "backspace", COMMAND);
            assert_eq!(field_state(id).0, "");
            press_in_field(id, "backspace", 0);
            assert_eq!(field_state(id).0, told);
            assert!(crate::free(id));
        }
        let id = token_field(0, "", "");
        send_to_field(id, &[Int(5), Input::Bool(true)]);
        send_to_field(id, &[Int(12), Text("a")]);
        press_in_field(id, "backspace", 0);
        assert_eq!(field_state(id).0, "change a, change , ");
        assert!(crate::free(id));
    }

    #[test]
    fn return_stays_in_a_token_field_with_a_tap_as_in_swift() {
        for (more, answer) in [("", 17), (r#".onTap { log += "tap, " }"#, 1)] {
            let id = token_field(2, "", more);
            send_to_field(id, &[Input::Int(5), Input::Bool(true)]);
            press_in_field(id, "left", 0);
            assert_eq!([0, SHIFT].map(|flags| press_in_field(id, "enter", flags)), [answer; 2], "{more}");
            assert_eq!(field_state(id), (String::new(), String::new(), Some((0..0, Some(2)))));
            assert!(crate::free(id));
        }
    }

    #[test]
    fn a_search_opened_by_tab_closes_on_escape_as_in_swift() {
        use Input::{Bool, Int, List, Null, Text};

        install_field_host();
        let id = test_page(r#"
            state log = ""
            state find = "find"
            state name = "second"
            VStack(spacing: 0) {
                SearchField("Find", text: $find).id("find").frame(width: 200, height: 40)
                    .onChange { log = "\(log)find \(newValue), " }
                    .onFocus { log = "\(log)\(focused) \(responder) \(animated), " }
                TextField("Name", text: $name).frame(width: 200, height: 40)
            }
        "#);
        let surface = [Int(320), Int(240), Int(0), Int(1), Int(1), Int(8), Null, Int(1)];
        let mut seen = 0;
        let mut told = |event: &[Input<'_>]| {
            hosted_input(id, &surface, 0., 0., &[List(event)]).unwrap();
            if matches!(event, [Int(5), _]) {
                hosted_input(id, &surface, 0., 0., &[List(&[Int(15)])]).unwrap();
            }
            let log = crate::with_page_snapshot(id, |s| s.session.values().text(s.session.state()[0]).unwrap().to_owned()).unwrap();
            log[std::mem::replace(&mut seen, log.len())..].to_owned()
        };
        let escape = [Int(11), Text("escape"), Null, Int(0)];
        let tab = |forward| [Int(5), Bool(forward)];
        assert_eq!(told(&tab(true)), "true true true, ");
        assert_eq!(told(&[Int(12), Text("X")]), "find X, ");
        assert_eq!(told(&escape), "find , false false true, ");
        assert!(find::<PageHandle>(id).unwrap().lock().unwrap().as_mut().unwrap().page.focused_identity().is_none());
        assert_eq!(told(&escape), "");
        assert_eq!(told(&tab(true)), "true true true, ");
        assert_eq!(told(&[Int(12), Text("cats")]), "find cats, ");
        assert_eq!(told(&tab(true)), "true false true, ");
        assert_eq!(told(&tab(false)), "true true true, ");
        assert_eq!(told(&[Int(12), Text("dogs")]), "find dogs, ");
        assert!(crate::free(id));
    }

    struct TypedSearch {
        id: u64,
        now: f64,
        seen: usize,
    }

    impl TypedSearch {
        fn open(text: &str, taps: &str) -> Self {
            install_field_host();
            let id = hosted(&format!(r#"
                state log = ""
                state find = ""
                state name = ""
                VStack(spacing: 0) {{
                    SearchField("Search"{text}).id("find").frame(width: 180, height: 30)
                        .onChange {{ log = "\(log)[\(newValue)]" }}{taps}
                    TextField("Name", text: $name).id("name").frame(width: 180, height: 30)
                }}
            "#));
            Self { id, now: 2., seen: 0 }
        }

        fn state(&self, at: usize) -> String {
            crate::with_page_snapshot(self.id, |s| s.session.values().text(s.session.state()[at]).unwrap().to_owned()).unwrap()
        }

        fn draw(&mut self) -> [Input<'static>; 8] {
            use Input::{Double, Int, List, Null, Text};
            self.now += 0.1;
            let surface = [Int(200), Int(160), Double(self.now), Int(1), Int(1), Int(8), Null, Int(1)];
            requested(self.id, &[Text("render"), List(&surface), List(&[])]);
            surface
        }

        fn send(&mut self, event: &[Input<'_>]) -> (u8, String) {
            let surface = self.draw();
            let answer = hosted_input(self.id, &surface, 0., 0., &[Input::List(event)]).unwrap()[4];
            self.draw();
            let log = self.state(0);
            (answer, log[std::mem::replace(&mut self.seen, log.len())..].to_owned())
        }

        fn told(&mut self, event: &[Input<'_>]) -> String {
            self.send(event).1
        }

        fn typed(&mut self, text: &str) -> String {
            text.chars().map(|c| self.told(&[Input::Int(12), Input::Text(c.encode_utf8(&mut [0; 4]))])).collect()
        }

        fn field(&self) -> Option<(String, usize, usize)> {
            crate::with_page_snapshot(self.id, |s| {
                let (_, field) = s.layout.focused_field()?;
                Some((field.edit.text().to_owned(), field.edit.anchor(), field.edit.caret()))
            }).unwrap()
        }
    }

    impl Drop for TypedSearch {
        fn drop(&mut self) {
            crate::free(self.id);
        }
    }

    fn shown(text: &str, anchor: usize, caret: usize) -> Option<(String, usize, usize)> {
        Some((text.to_owned(), anchor, caret))
    }

    #[test]
    fn a_search_tells_the_page_its_query_as_in_the_swift_recording() {
        use Input::{Int, Null, Text};

        let mut page = TypedSearch::open(", text: $find", "");
        page.told(&[Int(16), Text("find"), Int(0)]);
        assert_eq!((page.typed(" "), page.field()), (String::new(), shown("", 0, 0)));
        assert_eq!((page.typed("one"), page.field()), ("[o][on][one]".into(), shown("one", 3, 3)));
        assert_eq!((page.typed(" "), page.field()), (String::new(), shown("one ", 4, 4)));
        assert_eq!(page.state(1), "one");
        assert_eq!((page.typed("two"), page.field()), ("[one t][one tw][one two]".into(), shown("one two", 7, 7)));
        page.told(&[Int(18), Int(4), Int(4)]);
        assert_eq!(page.told(&[Int(11), Int(51), Null, Int(0)]), "[onetwo]");
        assert_eq!(page.field(), shown("onetwo", 3, 3));
        assert_eq!((page.told(&[Int(13), Text("\n")]), page.field()), (String::new(), shown("onetwo", 3, 3)));
        assert_eq!((page.told(&[Int(13), Text("a\nb")]), page.field()), ("[onea btwo]".into(), shown("onea btwo", 6, 6)));
        assert_eq!(page.told(&[Int(11), Int(36), Null, Int(0)]), "");
        assert_eq!((page.told(&[Int(11), Text("escape"), Null, Int(0)]), page.field()), ("[]".into(), None));
        assert_eq!(page.state(1), "");
    }

    #[test]
    fn a_search_left_with_a_space_keeps_it_as_in_the_swift_recording() {
        use Input::{Bool, Int, List, Text};

        for by_tab in [false, true] {
            let mut page = TypedSearch::open(", text: $find", "");
            let find = [Int(16), Text("find"), Int(0)];
            page.told(&find);
            assert_eq!((page.typed("one "), page.field()), ("[o][on][one]".into(), shown("one ", 4, 4)));
            page.told(&if by_tab { vec![Int(5), Bool(true)] } else { vec![Int(16), Text("name"), Int(0)] });
            assert_eq!(page.field(), shown("", 0, 0));
            assert_eq!(page.state(1), "one");
            if by_tab {
                assert_eq!(page.told(&[Int(5), Bool(false)]), "");
                assert_eq!(page.field(), shown("one ", 0, 4));
                continue;
            }
            assert_eq!((page.told(&find), page.field()), (String::new(), shown("one ", 4, 4)));
            assert_eq!((page.typed("x"), page.field()), ("[one x]".into(), shown("one x", 5, 5)));
            requested(page.id, &[Text("send"), Int(2), List(&[Int(0), Int(1), Text("")])]);
            page.draw();
            assert_eq!(page.field(), shown("", 0, 0));
            assert_eq!((page.typed("y"), page.field()), ("[y]".into(), shown("y", 1, 1)));
        }
    }

    #[test]
    fn a_search_left_open_follows_the_text_the_page_sets() {
        use Input::{Int, List, Text};

        let mut page = TypedSearch::open(", text: $find", "");
        let find = [Int(16), Text("find"), Int(0)];
        page.told(&find);
        page.typed("one ");
        page.told(&[Int(16), Text("name"), Int(0)]);
        requested(page.id, &[Text("send"), Int(2), List(&[Int(0), Int(1), Text("two")])]);
        page.draw();
        assert_eq!((page.told(&find), page.field()), (String::new(), shown("two", 3, 3)));
    }

    #[test]
    fn a_search_without_a_slot_keeps_its_space_and_an_untouched_one_tells_nothing() {
        use Input::{Int, List, Text};

        let find = [Int(16), Text("find"), Int(0)];
        let mut page = TypedSearch::open("", "");
        page.told(&find);
        assert_eq!(page.typed("one "), "[o][on][one]");
        page.told(&[Int(16), Text("name"), Int(0)]);
        assert_eq!((page.told(&find), page.field()), (String::new(), shown("one ", 4, 4)));

        let mut page = TypedSearch::open(", text: $find", "");
        requested(page.id, &[Text("send"), Int(2), List(&[Int(0), Int(1), Text(" one")])]);
        assert_eq!((page.told(&find), page.field()), (String::new(), shown(" one", 4, 4)));
        assert_eq!((page.typed("s"), page.field()), ("[ones]".into(), shown(" ones", 5, 5)));
    }

    #[test]
    fn return_in_a_search_calls_its_action_as_in_swift() {
        use Input::{Int, Null, Text};

        let enter = [Int(11), Int(36), Null, Int(0)];
        for (taps, answer, expected) in [
            (r#".onTap { log = "\(log)tap[\(find)]" }"#, 1, "tap[one]"),
            (r#".onTap { log = "\(log)tap[\(find)]" }.busy(true)"#, 1, ""),
            ("", 17, ""),
        ] {
            let mut page = TypedSearch::open(", text: $find", taps);
            page.told(&[Int(16), Text("find"), Int(0)]);
            page.typed("one ");
            assert_eq!(page.send(&enter), (answer, expected.to_owned()), "{taps}");
            assert_eq!(page.field(), shown("one ", 4, 4));
        }
    }

    #[test]
    fn hosted_field_limits_paste_at_a_character_boundary() {
        let id = open(r#"state name = ""
            TextField("Name", text: $name).limit(2)"#);
        type_field(id, Typed::Focus(Some(0), None));
        type_field(id, Typed::Text("e"));
        type_field(id, Typed::Paste("\u{301}👩‍👧z"));
        crate::with_page_snapshot(id, |s| {
            let edit = &s.layout.active_field(0).unwrap().edit;
            assert_eq!(edit.text(), "e\u{301}👩‍👧");
            assert_eq!(edit.caret(), 7);
        }).unwrap();
        assert!(crate::free(id));
    }

    #[test]
    fn hosted_field_filters_typing_and_paste_before_counting() {
        let id = open(r#"state digits = ""
            TextField("Digits", text: $digits).allow("[0-9]").limit(3)"#);
        type_field(id, Typed::Focus(Some(0), None));
        type_field(id, Typed::Text("a"));
        type_field(id, Typed::Text("1"));
        type_field(id, Typed::Paste("b2"));
        type_field(id, Typed::Paste("٢34"));
        crate::with_page_snapshot(id, |s| {
            assert_eq!(s.layout.active_field(0).unwrap().edit.text(), "123");
        }).unwrap();
        assert!(crate::free(id));
    }

    #[test]
    fn hosted_field_masks_each_character_and_never_exports_the_selection() {
        use loom_runtime::controls::keyboard::COMMAND;
        let id = open(r#"state pin = ""
            TextField("Password", text: $pin).secure()"#);
        assert_eq!(type_field(id, Typed::Focus(Some(0), None)), 1);
        type_field(id, Typed::Marked { text: "x", start: 1, end: 1 });
        crate::with_page_snapshot(id, |s| {
            let edit = &s.layout.active_field(0).unwrap().edit;
            assert!(edit.text().is_empty() && !edit.multiline);
        }).unwrap();
        assert_eq!(type_field(id, Typed::Text("e\u{301}👩‍👧")), 5);
        type_field(id, Typed::Caret { offset: 1, clicks: 1 });
        crate::with_page_snapshot(id, |s| {
            assert_eq!(s.layout.active_field(0).unwrap().edit.caret(), 1);
        }).unwrap();
        type_field(id, Typed::Key { code: 119, letter: None, flags: 0 });
        crate::with_page_snapshot(id, |s| {
            assert_eq!(s.layout.active_field(0).unwrap().edit.caret(), 2);
        }).unwrap();
        for (code, letter) in [(0, "a"), (8, "c"), (7, "x")] {
            assert_eq!(type_field(id, Typed::Key { code, letter: Some(letter), flags: COMMAND }), 1);
        }
        crate::with_page_snapshot(id, |s| {
            let edit = &s.layout.active_field(0).unwrap().edit;
            assert!(edit.text() == "••" && edit.selection() == (0..2));
            assert!(s.access.iter().any(|node| node.label == "Password" && node.value.is_none()));
        }).unwrap();
        assert!(crate::free(id));
    }

    #[test]
    fn spoken_swipes_keep_their_ids_until_the_offer_changes() {
        use Input::{Bool, Int, List, Text};
        for mode in [14, 15] {
            let id = hosted(r#"state read = "one"
                Rect().frame(width: 100, height: 50).onTap { }.accessibility("Chat")
                    .reveal(leading: [["id": read, "title": "Read"]]) { emit("swipe", action); read = "all" }"#);
            let (revision, identity) = crate::with_page_snapshot(id, |s| (s.revision, s.session.instances()[0].identity.0 as i64)).unwrap();
            let press = |revision, key| {
                let offer = [Text(key), Text("Read")];
                let data = if mode == 14 {
                    written(&[Int(identity), Bool(false), Int(7), Int(0), List(&offer), Int(0), Int(0), Int(200), Int(100), Int(0)])
                } else {
                    written(&[Int(identity), Bool(false), Int(0)])
                };
                accessibility_action(id, revision, 0, mode, Some(&[b"LPI1", data.as_slice()].concat()))
            };
            let delivered = |answer: super::super::LoomBridgeAnswer, key: &[u8]| {
                assert_eq!(answer.state, crate::DONE);
                let bytes = find::<Vec<u8>>(answer.id).unwrap();
                assert_eq!(bytes.windows(5).filter(|v| *v == b"swipe").count(), 1);
                assert!(bytes.windows(key.len()).any(|v| v == key));
                assert!(crate::free(answer.id));
            };
            delivered(press(revision, "one"), b"one");
            assert_eq!(press(revision, "one").reason, super::super::Reason::Stale as u32);
            let fresh = crate::with_page_snapshot(id, |s| s.revision).unwrap();
            delivered(press(fresh, "all"), b"all");
            assert!(crate::free(id));
        }
    }

    #[test]
    fn spoken_steps_continue_only_on_the_original_control() {
        use Input::{Bool, Int, Null, Text};
        let id = hosted(r#"state one = 0
            state two = 0
            VStack(spacing: 0) {
                Slider(value: $one, min: 0, max: 5, step: 1).accessibilityLabel("Level")
                Slider(value: $two, min: 0, max: 5, step: 1).accessibilityLabel("Level")
            }"#);
        let rows = told(id, false).unwrap();
        assert_eq!(rows.len(), 2);
        let read = || crate::with_page_snapshot(id, |s| s.revision).unwrap();
        let first = read();
        let adjust = |revision, index: usize, part, sensitive, direction| {
            let identity = rows[index][0].strip_prefix("Int(").unwrap().strip_suffix(')').unwrap().parse().unwrap();
            let data = written(&[Int(identity), Bool(sensitive), Int(direction), Null, Text(""), Int(0), Int(0), Int(200), Int(100), Int(0)]);
            let answer = accessibility_action(id, revision, part, 14, Some(&[b"LPI1", data.as_slice()].concat()));
            if answer.state == crate::DONE {
                assert!(crate::free(answer.id));
                true
            } else {
                assert_eq!(answer.reason, super::super::Reason::Stale as u32);
                false
            }
        };
        assert!(adjust(first, 0, 0, false, 2));
        assert_ne!(first, read());
        assert!(!adjust(first, 1, 0, false, 2));
        assert!(!adjust(first, 0, 1, false, 2));
        assert!(!adjust(first, 0, 0, true, 2));
        assert!(!adjust(first, 0, 0, false, 0));
        assert!(adjust(first, 0, 0, false, 2));
        assert!(adjust(first, 0, 0, false, 3));
        assert!(adjust(read(), 1, 0, false, 2));
        assert!(!adjust(first, 0, 0, false, 2));
        let rows = told(id, false).unwrap();
        assert_eq!(rows[0][11], rows[1][11]);
        assert!(crate::free(id));
    }

    #[test]
    fn a_reader_presses_a_page_that_only_moved_since_it_was_told() {
        use Input::{Bool, Int, Null, Text};
        let id = crate::page::host::tests::hosted_surface(&test_document(r#"state count = 0
            VStack(spacing: 0) {
                Rect().fill(.red).frame(width: 20, height: 20).keyframes(x: [0, 40], duration: 1, repeat: true)
                Rect().frame(width: 100, height: 20).accessibility("Add", role: "button").onTap { count = count + 1 }
                Text("\(count)")
            }"#), 1, 4096);
        let later = |seconds: f64| {
            let time = [&b"LPI0"[..], &seconds.to_le_bytes()].concat();
            assert_eq!(crate::page::step(id, Some(&time), Output::Advance).state, crate::DONE);
        };
        let read = || {
            let rows = told(id, false).unwrap();
            let add = rows.iter().find(|row| row[12] == format!("{:?}", Text("Add"))).unwrap();
            let revision = crate::with_page_snapshot(id, |s| s.revision).unwrap();
            (revision, add[0].strip_prefix("Int(").unwrap().strip_suffix(')').unwrap().parse::<i64>().unwrap())
        };
        let press = |(revision, identity), seconds, sensitive| {
            let data = written(&[Int(identity), Bool(sensitive), Int(0), Null, Text(""), Int(0), Int(0), Int(200), Int(100), Input::Double(seconds)]);
            let answer = accessibility_action(id, revision, 0, 14, Some(&[b"LPI1", data.as_slice()].concat()));
            if answer.state == crate::DONE { assert!(crate::free(answer.id)); }
            answer.reason
        };
        let stale = super::super::Reason::Stale as u32;
        later(0.05);
        let older = read();
        later(0.1);
        let first = read();
        later(0.2);
        later(0.3);
        assert_eq!(press(older, 0.3, false), stale);
        assert_eq!(press(first, 0.3, true), stale);
        assert_ne!(first.0, crate::with_page_snapshot(id, |s| s.revision).unwrap());
        assert_eq!(press(first, 0.3, false), 0);
        assert_eq!(press(first, 0.3, false), stale);
        assert!(told(id, false).unwrap().iter().any(|row| row[12] == format!("{:?}", Text("1"))));
        later(0.4);
        assert_eq!(press(first, 0.4, false), super::super::Reason::Stale as u32);
        let second = read();
        later(0.5);
        assert_eq!(press(second, 0.5, false), 0);
        assert_eq!(press(first, 0.5, false), super::super::Reason::Stale as u32);
        assert!(crate::free(id));
    }

    #[test]
    fn spoken_edits_check_the_revision_part_and_sensitivity_before_delivery() {
        use Input::{Bool, Int, Null, Text};
        install_field_host();
        let id = open(r#"state draft = "a😀b"
            VStack {
                TextField("Message", text: $draft).frame(width: 120, height: 28).onChange { emit("edited") }
                KeyEntry(text: "hidden value", selection: [0, 0]).accessibility(role: "sensitive")
            }"#);
        let tree = |sensitive| {
            let reply = super::super::accessibility_in(id, sensitive, Frame { x: 0., y: 0., width: 200., height: 100. });
            let bytes = find::<Vec<u8>>(reply.id).unwrap();
            assert!(crate::free(reply.id));
            bytes
        };
        let visible = tree(false);
        assert!(!visible.windows(12).any(|v| v == b"hidden value"));
        assert!(tree(true).windows(12).any(|v| v == b"hidden value"));
        let revision = u64::from_le_bytes(visible[..8].try_into().unwrap());
        let packet_end = |tree: &[u8]| 12 + u32::from_le_bytes(tree[8..12].try_into().unwrap()) as usize;
        let (identity, part) = packet(&visible[12..packet_end(&visible)], |root| {
            let field = list(*list(root)?.first()?)?;
            Some((integer::<i64>(field[0])?, integer::<u32>(field[1])?))
        }).unwrap();
        let change = |revision, part| {
            let data = written(&[Int(identity), Bool(false), Int(5), Null, Text("new"), Int(0), Int(0), Int(200), Int(100), Int(0)]);
            accessibility_action(id, revision, part, 14, Some(&[b"LPI1", data.as_slice()].concat()))
        };
        assert_eq!(change(revision, part + 1).state, crate::REFUSED);
        let edited = change(revision, part);
        let bytes = find::<Vec<u8>>(edited.id).unwrap();
        assert_eq!(bytes.windows(6).filter(|v| *v == b"edited").count(), 1);
        assert!(crate::free(edited.id));
        assert_eq!(change(revision, part).reason, super::super::Reason::Stale.refused().reason);
        let after = tree(false);
        assert!(after.len() > packet_end(&after));
        let focused = packet(&after[12..packet_end(&after)], |root| {
            let field = list(*list(root)?.first()?)?;
            Some(matches!(field[13], Text("new")) && matches!(field.get(16), Some(Bool(true))))
        });
        assert_eq!(focused, Some(true));
        assert!(crate::free(id));
    }

    #[test]
    fn paste_target_follows_the_live_text_or_search_field() {
        use Input::{Int, List, Text};
        use super::super::queries::query;
        install_field_host();
        for (source, expected) in [
            (r#"VStack { TextField("Task") }.id("task.1")"#, Some(("task.1", false))),
            (r#"SearchField("Find").id("search")"#, Some(("search", false))),
            (r#"TextField("Name").secretField("name").id("secret")"#, Some(("secret", true))),
            (r#"TextField("Word").secure().id("word")"#, Some(("word", true))),
            (r#"TextField("No name")"#, None),
            (r#"state pin = ""
                CodeField(count: 4, code: $pin).id("pin")"#, None),
        ] {
            let id = open(source);
            asked(id, &[Int(16), Int(0)]);
            let data = query(id, &[Text("editing")]).unwrap();
            let [lease, field] = [0, 12].map(|start| i64::from_le_bytes(data[start..start + 8].try_into().unwrap()));
            let target = |lease| query(id, &[Text("editing"), List(&[Int(id as i64), Int(field), Int(lease)]), Text("paste")]);
            assert_eq!(target(lease - 1), None);
            let bytes = target(lease).unwrap();
            if let Some((name, secret)) = expected {
                let mut rest = bytes.as_slice();
                assert_eq!(text(&mut rest), name, "{source}");
                assert_eq!(rest, [u8::from(secret)], "{source}");
            } else {
                assert!(bytes.is_empty(), "{source}");
            }
            assert!(crate::free(id));
        }
    }

    #[test]
    fn clearing_a_field_preedit_before_the_commit_keeps_the_selected_emoji() {
        use Input::{Int, Text};
        install_field_host();
        let id = open(r#"state draft = "a😀b"
            TextField(text: $draft).frame(width: 120, height: 28).onChange { emit("change") }"#);
        let changes = |event: &[Input<'_>]| asked(id, event).windows(6).filter(|item| *item == b"change").count();
        let read = || super::super::queries::query(id, &[Text("editing")]).unwrap();
        asked(id, &[Int(16), Int(0)]);
        asked(id, &[Int(18), Int(1), Int(3)]);
        let selected = read();
        for draft in ["ㅎ", "하", "한", ""] {
            let end = Int(draft.encode_utf16().count() as i64);
            assert_eq!(changes(&[Int(14), Text(draft), end, end]), 1, "{draft:?}");
        }
        assert_eq!(read(), selected);
        assert_eq!(changes(&[Int(12), Text("한")]), 1);
        crate::with_page_snapshot(id, |s| assert_eq!(s.session.values().text(s.session.state()[0]).unwrap(), "a한b")).unwrap();
        for draft in ["ㄱ", "그", "글", ""] {
            let end = Int(draft.encode_utf16().count() as i64);
            assert_eq!(changes(&[Int(14), Text(draft), end, end]), 1, "{draft:?}");
        }
        assert_eq!(changes(&[Int(12), Text("글")]), 1);
        crate::with_page_snapshot(id, |s| assert_eq!(s.session.values().text(s.session.state()[0]).unwrap(), "a한글b")).unwrap();
        let reply = read();
        let undo = reply.len() - 36;
        assert_eq!(&reply[undo..undo + 4], &1u32.to_le_bytes());
        assert!(crate::free(id));
    }

    #[test]
    fn escape_restores_the_text_and_selection_replaced_by_preedit() {
        use Input::{Int, Null, Text};
        install_field_host();
        let id = open(
            r#"state draft = "a😀b"
            TextField(text: $draft).frame(width: 120, height: 28)"#,
        );
        let read = || super::super::queries::query(id, &[Text("editing")]).unwrap();
        asked(id, &[Int(16), Int(0)]);
        asked(id, &[Int(18), Int(3), Int(1)]);
        let selected = read();
        asked(id, &[Int(14), Text("한"), Int(1), Int(1)]);
        assert_ne!(read(), selected);
        asked(id, &[Int(11), Text("escape"), Null, Int(0)]);
        crate::with_page_snapshot(id, |s| {
            assert_eq!(
                s.session.values().text(s.session.state()[0]).unwrap(),
                "a😀b"
            );
        })
        .unwrap();
        assert_eq!(read(), selected);
        assert!(crate::free(id));
    }

    #[test]
    fn edits_belong_to_the_field_and_composition_that_requested_them() {
        use Input::{Bool, Int, List, Text};
        install_field_host();
        let id = open(r#"state draft = "a😀b"
            VStack {
                for i in range(2) key i {
                    TextField("Message", text: $draft).frame(width: 120, height: 28).id("same").onChange { emit("change") }
                }
            }"#);
        let read = || super::super::queries::query(id, &[Text("editing")]).unwrap();
        let handle = || {
            let data = read();
            [0, 12].map(|start| i64::from_le_bytes(data[start..start + 8].try_into().unwrap()))
        };
        let edit = |[lease, field]: [i64; 2], event: &[Input<'_>], width| {
            let surface = [width, 100, 0, 1, 1, 0, 1, 1].map(Int);
            let context = [Int(0), Int(0), Int(0), Bool(true), List(&[Int(id as i64), Int(field), Int(lease)])];
            let packet = written(&[List(&surface), List(&[]), List(&context), List(&[List(event)])]);
            dispatch(id, Some(&[b"LPI1", &packet[..]].concat()))
        };
        let focus = |at| { asked(id, &[Int(16), Int(at)]); };
        focus(0);
        let first = handle();
        let lookup = |what| {
            let handle = [Int(id as i64), Int(first[1]), Int(first[0])];
            super::super::queries::query(id, &[Text("editing"), List(&handle), Text(what)])
        };
        assert_eq!(lookup("owner").unwrap(), first[1].to_le_bytes());
        assert_eq!(lookup("bounds").unwrap()[16..], [120f64, 28.].map(f64::to_le_bytes).concat());
        let sent = edit(first, &[Int(14), Text("中"), Int(1), Int(3), Int(1), Int(1)], 200);
        assert_eq!(sent.state, crate::DONE);
        assert!(crate::free(sent.id));
        for (text, units) in [("にほん", 3), ("한국", 2)] {
            let sent = edit(first, &[Int(14), Text(text), Int(units), Int(units)], 260);
            assert_eq!(sent.state, crate::DONE);
            assert!(crate::free(sent.id));
            let draft = read();
            assert_eq!(&draft[24..24 + text.len() + 2], format!("a{text}b").as_bytes());
            let cursor = 30 + text.len();
            assert_eq!(draft[cursor..cursor + 16], [1 + units as u32, 1 + units as u32, 1, 1 + units as u32].map(u32::to_le_bytes).concat());
        }
        let composition = read();
        for tail in [vec![Int(1)], vec![Int(1), Int(1), Int(1)]] {
            let mut invalid = vec![Int(14), Text("late"), Int(1), Int(3)];
            invalid.extend(tail);
            assert_eq!(edit(first, &invalid, 260).state, crate::REFUSED);
            assert_eq!(read(), composition);
        }
        let locked = find::<PageHandle>(id).unwrap();
        let guard = locked.lock().unwrap();
        assert_eq!(edit(first, &[Int(15)], 200).reason, super::super::Reason::Busy.refused().reason);
        drop(guard);
        assert_eq!(read(), composition);
        let sent = edit(first, &[Int(12), Text("文")], 260);
        assert_eq!(sent.state, crate::DONE);
        let reply = find::<Vec<u8>>(sent.id).unwrap();
        assert_eq!(reply.windows(6).filter(|item| *item == b"change").count(), 1);
        assert_eq!(reply[4] & 4, 0);
        assert!(crate::free(sent.id));
        focus(1);
        assert_ne!(first, handle());
        assert!(lookup("owner").is_none() && lookup("bounds").is_none());
        assert_eq!(edit(first, &[Int(12), Text("stale")], 260).reason, super::super::Reason::Stale.refused().reason);
        focus(0);
        assert_ne!(first, handle());
        assert_ne!(edit(first, &[Int(12), Text("late")], 260).state, crate::DONE);
        crate::with_page_snapshot(id, |s| assert_eq!(s.session.values().text(s.session.state()[0]).unwrap(), "a文b")).unwrap();
        assert!(crate::free(id));
    }

    fn return_in_field(id: u64) -> Vec<u8> {
        use Input::{Bool, Int, List, Null, Text};
        let data = super::super::queries::query(id, &[Text("editing")]).unwrap();
        let [lease, field] = [0, 12].map(|start| i64::from_le_bytes(data[start..start + 8].try_into().unwrap()));
        let surface = [200, 100, 0, 1, 1, 0, 1, 1].map(Int);
        let context = [Int(0), Int(0), Int(0), Bool(true), List(&[Int(id as i64), Int(field), Int(lease)])];
        let event = [Int(11), Text("enter"), Null, Int(0)];
        let packet = written(&[List(&surface), List(&[]), List(&context), List(&[List(&event)])]);
        let answer = dispatch(id, Some(&[b"LPI1", &packet[..]].concat()));
        assert_eq!(answer.state, crate::DONE);
        let bytes = find::<Vec<u8>>(answer.id).unwrap().to_vec();
        assert!(crate::free(answer.id));
        bytes
    }

    #[test]
    fn return_submits_the_focused_text_once_after_committing_the_ime() {
        use Input::{Int, Text};
        install_field_host();
        let id = hosted(r#"
            state note = "a"
            state sent = ""
            VStack(spacing: 0) {
                TextField("First").frame(height: 40).onTap { sent = "wrong" }
                TextField("Second", text: $note).limit(2).frame(height: 40)
                    .onChange { sent = sent + "(" + note + ")" }
                    .onTap { sent = sent + "[" + note + "]"; emit("submitted") }
            }
        "#);
        let sent = || crate::with_page_snapshot(id, |s| s.session.values().text(s.session.state()[1]).unwrap().to_string()).unwrap();
        let check = |expected: &str, selection: [usize; 2], marked: [usize; 2]| {
            let response = super::super::queries::query(id, &[Text("editing")]).unwrap();
            let mut rest = &response[20..];
            assert_eq!(text(&mut rest), expected);
            let [secure, anchor, caret, from, to] = [(); 5].map(|_| count(&mut rest));
            assert_eq!((secure, [anchor, caret], [from, to]), (0, selection, marked));
        };
        let enter = || {
            let reply = return_in_field(id);
            assert_eq!(reply[4], 1, "no second slot write, submit report or window return");
            let mut rest = &reply[5 + 4 + 8..];
            for _ in 0..count(&mut rest) { let _slot = count(&mut rest); }
            assert_eq!(count(&mut rest), 1);
            assert_eq!(rest.split_off_first(), Some(&131), "direct emit");
            assert_eq!(text(&mut rest), "submitted");
            assert_eq!(count(&mut rest), 0);
            assert_eq!(count(&mut rest), 5);
            assert!(rest.is_empty());
        };
        let none = [u32::MAX as usize; 2];
        type_field(id, Typed::Focus(Some(1), None));
        type_field(id, Typed::Select([1, 1]));
        let mark = type_field(id, Typed::Marked { text: "界!", start: 2, end: 2 });
        assert_eq!(mark & (4 | 16 | 32), 0);
        check("a界!", [3, 3], [1, 3]);
        assert_eq!(sent(), "");
        enter();
        check("a界", [2, 2], none);
        assert_eq!(sent(), "(a界)[a界]");
        type_field(id, Typed::Select([2, 1]));
        enter();
        check("a界", [2, 1], none);
        assert_eq!(sent(), "(a界)[a界][a界]");

        let surface = [200, 100, 0, 1, 1, 0, 1, 1].map(Int);
        let updates = [Input::List(&[Int(0), Int(0), Text("")])];
        let packet = [Input::List(&surface), Input::List(&[]), Input::List(&updates), Input::List(&[])];
        let bytes = [b"LPI1", &written(&packet)[..]].concat();
        assert_eq!(crate::page::step(id, Some(&bytes), Output::Advance).state, crate::DONE);
        check("", [0, 0], none);
        type_field(id, Typed::Text("b"));
        check("b", [1, 1], none);
        assert_eq!(sent(), "(a界)[a界][a界](b)");
        assert!(crate::free(id));
    }

    #[test]
    fn a_rewritten_binding_reports_the_next_insertion_point_before_the_next_key() {
        use Input::Int;
        install_field_host();
        let id = hosted(r#"
            state note = " ab12cd "
            TextField("Hex", text: $note).frame(height: 40).onTap { note = "AB12CD" }
        "#);
        type_field(id, Typed::Focus(Some(0), None));
        type_field(id, Typed::Select([3, 3]));
        assert_eq!(return_in_field(id)[4], 1);
        let check = |expected: &str, caret| {
            let response = asked(id, &[Int(17)]);
            let mut rest = &response[12..];
            assert_eq!(text(&mut rest), expected);
            assert_eq!([(); 3].map(|_| count(&mut rest)), [0, caret, caret]);
            crate::with_page_snapshot(id, |s| {
                assert_eq!(s.layout.active_field(0).unwrap().edit.caret(), caret);
            }).unwrap();
        };
        check("AB12CD", 2);
        type_field(id, Typed::Text("f"));
        check("ABf12CD", 3);
        assert!(crate::free(id));
    }

    #[test]
    fn return_submits_the_original_field_when_the_commit_removes_it() {
        use Input::Text;
        install_field_host();
        let id = hosted(r#"
            state note = ""
            state sent = ""
            VStack(spacing: 0) {
                if note == "" {
                    TextField("First", text: $note).limit(1).frame(height: 40).onTap { sent = note }
                }
                TextField("Next").frame(height: 40).onTap { sent = "wrong" }
            }
        "#);
        type_field(id, Typed::Focus(Some(0), None));
        type_field(id, Typed::Marked { text: "猫x", start: 2, end: 2 });
        assert_eq!(return_in_field(id)[4] & (16 | 32), 0);
        crate::with_page_snapshot(id, |s| {
            assert_eq!(s.session.values().text(s.session.state()[1]).unwrap(), "猫");
        }).unwrap();
        assert!(super::super::queries::query(id, &[Text("editing")]).unwrap().is_empty());
        assert!(crate::free(id));
    }

    #[test]
    fn a_busy_host_blocks_only_the_submission_and_not_the_edit() {
        use Input::{Int, Null, Text};
        install_field_host();
        let host_busy = 1 << 31;
        let id = hosted(r#"
            state note = ""
            state sent = ""
            TextField("Note", text: $note).lineLimit(4).frame(height: 80)
                .onTap { sent = sent + "[" + note + "]" }
        "#);
        let state = |index: usize| crate::with_page_snapshot(id, |s| s.session.values().text(s.session.state()[index]).unwrap().to_string()).unwrap();
        type_field(id, Typed::Focus(Some(0), None));
        type_field(id, Typed::Marked { text: "界", start: 1, end: 1 });
        let press = |flags| asked(id, &[Int(11), Text("enter"), Null, Int(flags)])[4];
        assert_eq!(press(host_busy) & (1 | 16 | 32), 1);
        assert_eq!(state(0), "界");
        assert_eq!(state(1), "");
        assert_eq!(press(host_busy | 1 << 17) & (1 | 16 | 32), 1);
        assert_eq!(state(0), "界\n");
        assert_eq!(state(1), "");
        assert_eq!(press(0) & (1 | 16 | 32), 1);
        assert_eq!(state(1), "[界\n]");
        assert!(crate::free(id));
        let id = hosted(r#"TextField("Plain").frame(height: 80)"#);
        type_field(id, Typed::Focus(Some(0), None));
        assert_eq!(asked(id, &[Int(11), Text("enter"), Null, Int(host_busy)])[4], 1 | 16);
        assert!(crate::free(id));
    }

    #[test]
    fn a_newline_and_a_busy_or_masked_field_do_not_report_a_submit() {
        use Input::{Int, Null};
        install_field_host();
        for (options, flags, expected) in [
            (".lineLimit(4)", 1 << 17, ""),
            (".lineLimit(4)", 1 << 19, ""),
            (".lineLimit(4)", 0, "note"),
            (".lineLimit(4)", (1 << 20) | (1 << 17), "note"),
            (".busy(true)", 0, ""),
            (".secure(true)", 0, ""),
        ] {
            let source = format!(r#"
                state note = "note"
                state sent = ""
                TextField("Input", text: $note).frame(height: 80){options}.onTap {{ sent = note }}
            "#);
            let id = hosted(&source);
            type_field(id, Typed::Focus(Some(0), None));
            type_field(id, Typed::Select([4, 4]));
            let press = asked(id, &[Int(11), Int(36), Null, Int(flags)]);
            let returned = if options == ".secure(true)" { 16 } else { 0 };
            assert_eq!(press[4] & (16 | 32), returned, "{options}");
            if options == ".secure(true)" {
                let reply = return_in_field(id);
                assert_eq!(reply[4] & (4 | 16 | 32 | 128), 16);
                assert!(!reply.windows(4).any(|s| s == b"note"));
            }
            crate::with_page_snapshot(id, |s| {
                let note = s.session.values().text(s.session.state()[0]).unwrap();
                assert_eq!(note, if flags != 0 && expected.is_empty() { "note\n" } else { "note" }, "{options}");
                assert_eq!(s.session.values().text(s.session.state()[1]).unwrap(), expected, "{options}");
            }).unwrap();
            assert!(crate::free(id));
        }
        for (options, returned) in [("", 16), (".lineLimit(4)", 0)] {
            let id = hosted(&format!(r#"TextField("Plain").frame(height: 80){options}"#));
            type_field(id, Typed::Focus(Some(0), None));
            assert_eq!(return_in_field(id)[4], 1 | returned, "{options}");
            assert!(crate::free(id));
        }
    }

    #[test]
    fn hosted_edits_return_the_slot_change_without_the_secret() {
        use Input::{Bool, Int, List, Text};
        install_field_host();
        let id = open(r#"state pin = ""
            TextField("PIN", text: $pin).secure()"#);
        asked(id, &[Int(16), Int(0)]);
        let surface = [200, 100, 0, 1, 1, 0, 1, 1].map(Int);
        let send = written(&[List(&surface), List(&[]), List(&[Int(0), Int(0), Int(0), Bool(true)]), List(&[List(&[Int(12), Text("918273")])])]);
        let answer = dispatch(id, Some(&[b"LPI1", &send[..]].concat()));
        assert_eq!(answer.state, crate::DONE);
        let edit = find::<Vec<u8>>(answer.id).unwrap();
        let read = super::super::queries::query(id, &[Text("editing")]).unwrap();
        assert!(!read.is_empty());
        for data in [edit.as_slice(), read.as_slice()] {
            assert!(!data.windows(6).any(|part| part == b"918273"));
        }
        assert_eq!(edit[4], 1);
        crate::with_page_snapshot(id, |s| assert_eq!(s.session.values().text(s.session.state()[0]).unwrap(), "918273")).unwrap();
        assert!(crate::free(answer.id));
        assert!(crate::free(id));
    }

    #[test]
    fn hosted_field_limits_a_word_replaced_by_an_input_method() {
        let id = open(r#"state digits = "48"
            TextField("Digits", text: $digits).allow("[0-9]").limit(3)"#);
        type_field(id, Typed::Focus(Some(0), None));
        assert_eq!(type_field(id, Typed::Replace { range: [0, 2], text: "a1b234", marked: None }), 1);
        type_field(id, Typed::Replace { range: [0, 2], text: "1234", marked: None });
        crate::with_page_snapshot(id, |s| {
            assert_eq!(s.layout.active_field(0).unwrap().edit.text(), "123");
        }).unwrap();
        assert!(crate::free(id));
    }

    #[test]
    fn hosted_field_follows_security_changes_before_the_next_key() {
        install_field_host();
        let id = open(r#"state pin = ""
            TextField("Password", text: $pin).secure(pin != "")"#);
        type_field(id, Typed::Focus(Some(0), None));
        type_field(id, Typed::Text("x"));
        let handle = find::<PageHandle>(id).unwrap();
        {
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            assert!(field(live, &[]).unwrap()[12..20] == [0, 0, 0, 0, 1, 0, 0, 0]);
            assert!(live.page.typing().unwrap().synced.text.is_empty());
            assert!(live.page.field_edit().unwrap().text() == "•");
        }
        type_field(id, Typed::Key { code: 51, letter: None, flags: 0 });
        {
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            assert_eq!(field(live, &[]).unwrap()[12..20], [0; 8]);
        }
        assert!(crate::free(id));
    }

    fn update_first_slot(id: u64, value: Input<'_>) {
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        let event = loom_runtime::session::Event::Set(loom_runtime::model::SlotId(0), value);
        perform(live, live.surface, &[event], &[], Output::Advance).unwrap();
    }

    #[test]
    fn hosted_field_cannot_undo_a_password_deletion_after_revealing_the_field() {
        use loom_runtime::controls::keyboard::COMMAND;
        install_field_host();
        let id = open(r#"state hidden = true
            state pin = ""
            TextField("Password", text: $pin).secure(hidden)"#);
        type_field(id, Typed::Focus(Some(0), None));
        type_field(id, Typed::Text("abc"));
        type_field(id, Typed::Select([0, 3]));
        type_field(id, Typed::Key { code: 51, letter: None, flags: 0 });
        update_first_slot(id, Input::Bool(false));
        type_field(id, Typed::Key { code: 6, letter: Some("z"), flags: COMMAND });
        let handle = find::<PageHandle>(id).unwrap();
        {
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            assert!(field(live, &[]).unwrap()[12..20] == [0; 8]);
        }
        assert!(crate::free(id));
    }

    #[test]
    fn hosted_field_types_after_the_dots_of_an_external_password() {
        let id = open(r#"state pin = ""
            TextField("Password", text: $pin).secure(pin != "")"#);
        type_field(id, Typed::Focus(Some(0), None));
        update_first_slot(id, Input::Text("a😀"));
        crate::with_page_snapshot(id, |s| {
            assert_eq!(s.layout.active_field(0).unwrap().edit.selection(), 2..2);
        }).unwrap();
        type_field(id, Typed::Text("x"));
        crate::with_page_snapshot(id, |s| {
            assert!(s.session.values().text(s.session.state()[0]).unwrap() == "a😀x");
        }).unwrap();
        assert!(crate::free(id));
    }

    fn password() -> u64 {
        install_field_host();
        let id = open(r#"state pin = ""
            TextField("Password", text: $pin).secure()"#);
        assert_eq!(type_field(id, Typed::Focus(Some(0), None)), 1);
        assert_eq!(type_field(id, Typed::Text("e\u{301}👩‍👧z")), 5);
        id
    }

    #[test]
    fn hosted_field_keeps_passwords_out_of_composition_and_window_text() {
        let id = password();
        type_field(id, Typed::Replace { range: [0, 1], text: "x", marked: Some([0, 1]) });
        let handle = find::<PageHandle>(id).unwrap();
        {
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            let typing = live.page.typing().unwrap();
            assert!(typing.editor.edit.marked().is_none() && !typing.editor.edit.multiline);
            assert!(typing.synced.text.is_empty());
            assert!(live.page.field_edit().unwrap().text() == "•••");
            let reply = field(live, &[]).unwrap();
            assert!(reply[12..20] == [0, 0, 0, 0, 1, 0, 0, 0]);
            assert!(reply[20..28] == [3, 0, 0, 0, 3, 0, 0, 0]);
        }
        assert!(crate::free(id));
    }

    #[test]
    fn hosted_field_edits_passwords_by_the_positions_of_the_dots() {
        let id = password();
        let selection = || crate::with_page_snapshot(id, |s| {
            let edit = &s.layout.active_field(0).unwrap().edit;
            (edit.anchor(), edit.caret())
        }).unwrap();
        type_field(id, Typed::Select([2, 1]));
        assert_eq!(selection(), (2, 1));
        type_field(id, Typed::Caret { offset: 1, clicks: 1 });
        assert_eq!(selection(), (1, 1));
        type_field(id, Typed::Reach(2));
        assert_eq!(selection(), (1, 2));
        type_field(id, Typed::Replace { range: [1, 2], text: "a", marked: None });
        assert_eq!(selection(), (2, 2));
        let handle = find::<PageHandle>(id).unwrap();
        {
            let mut guard = handle.lock().unwrap();
            let typing = guard.as_mut().unwrap().page.typing().unwrap();
            let expected = "e\u{301}az";
            assert!(typing.editor.edit.text() == expected);
            assert!(typing.synced.text.is_empty());
        }
        assert!(crate::free(id));
    }

    #[test]
    fn hosted_field_drag_and_selection_paste_do_not_export_passwords() {
        use loom_runtime::controls::keyboard::COMMAND;
        let id = password();
        let press = Press { point: Point { x: 10., y: 20. }, clicks: 1, extends: false };
        type_field(id, Typed::Focus(Some(0), Some(press)));
        {
            let handle = find::<PageHandle>(id).unwrap();
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            select_to(live, Point { x: 130., y: 20. }, live.surface).unwrap();
            let edit = live.page.field_edit().unwrap();
            assert!(edit.selection() == (1..3) && edit.selected() == "••");
            let reply = field(live, &[]).unwrap();
            assert!(reply[12..20] == [0, 0, 0, 0, 1, 0, 0, 0]);
        }
        for (code, letter) in [(8, "c"), (7, "x")] {
            assert_eq!(type_field(id, Typed::Key { code, letter: Some(letter), flags: COMMAND }), 1);
        }
        assert_eq!(type_field(id, Typed::Paste("v")), 5);
        crate::with_page_snapshot(id, |s| {
            assert!(s.layout.active_field(0).unwrap().edit.text() == "••");
        }).unwrap();
        assert!(crate::free(id));
    }

    fn told_of_field(id: u64) -> Vec<u8> {
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        field(guard.as_mut().unwrap(), &[]).unwrap()[12..].to_vec()
    }

    fn held_text(id: u64) -> String {
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        guard.as_mut().unwrap().page.typing().unwrap().editor.edit.text().to_owned()
    }

    #[test]
    fn a_private_field_shown_in_clear_gives_its_text_to_no_other_program() {
        use loom_runtime::controls::keyboard::COMMAND;
        install_field_host();
        for shown in ["", ".secure(false)"] {
            let id = open(&format!("TextField(\"Word\"){shown}.secretField(\"word\")"));
            let command = |code, letter| type_field(id, Typed::Key { code, letter: Some(letter), flags: COMMAND });
            assert_eq!(type_field(id, Typed::Focus(Some(0), None)), 1);
            assert_eq!(type_field(id, Typed::Text("river")), 1);
            assert_eq!(told_of_field(id)[..16], [0, 0, 0, 0, 1, 0, 0, 0, 5, 0, 0, 0, 5, 0, 0, 0], "{shown}");
            assert_eq!([command(0, "a"), command(8, "c"), command(7, "x")], [1; 3], "{shown}");
            assert_eq!(told_of_field(id)[..16], [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0], "{shown}");
            type_field(id, Typed::Marked { text: "sea", start: 3, end: 3 });
            type_field(id, Typed::Replace { range: [0, 5], text: "sea", marked: Some([3, 3]) });
            assert_eq!((held_text(id).as_str(), &told_of_field(id)[16..24]), ("river", &[255; 8][..]), "{shown}");
            assert_eq!((type_field(id, Typed::Text("bed")), held_text(id).as_str()), (1, "bed"), "{shown}");
            assert!(crate::free(id));
        }
    }

    #[test]
    fn a_field_that_turns_private_while_it_is_typed_in_stops_giving_its_text() {
        use loom_runtime::controls::keyboard::COMMAND;
        install_field_host();
        let id = open(r#"state name = ""
            TextField("Word").secretField(name)"#);
        let copy = || type_field(id, Typed::Key { code: 8, letter: Some("c"), flags: COMMAND });
        type_field(id, Typed::Focus(Some(0), None));
        type_field(id, Typed::Text("river"));
        type_field(id, Typed::Select([0, 5]));
        assert_eq!((copy(), &told_of_field(id)[..13]), (3, &b"\x05\0\0\0river\0\0\0\0"[..]));
        update_first_slot(id, Input::Text("word"));
        assert_eq!((told_of_field(id)[..8].to_vec(), copy(), held_text(id).as_str()), (vec![0, 0, 0, 0, 1, 0, 0, 0], 1, "river"));
        assert!(crate::free(id));
    }

    #[test]
    fn a_private_field_tells_its_document_the_length_and_a_masked_one_the_text() {
        use loom_runtime::controls::keyboard::COMMAND;
        install_field_host();
        let told = |field: &str| {
            let id = open(&format!("state told = \"\"\n{field}"));
            type_field(id, Typed::Focus(Some(0), None));
            let inputs = [
                Typed::Text("river"),
                Typed::Text("🔑"),
                Typed::Key { code: 51, letter: None, flags: 0 },
                Typed::Key { code: 0, letter: Some("a"), flags: COMMAND },
                Typed::Text("x"),
                Typed::Paste("sea"),
            ];
            let told = inputs.map(|input| {
                type_field(id, input);
                crate::with_page_snapshot(id, |s| s.session.values().text(s.session.state()[0]).unwrap().to_string()).unwrap()
            });
            assert!(crate::free(id));
            told
        };
        let private = r#".secretField("word").onChange { told = "\(newValue.kind) \(newValue.length)" }"#;
        for shown in ["", ".secure(false)", ".secure()"] {
            assert_eq!(told(&format!("TextField(\"Word\"){shown}{private}")), ["type 5", "type 7", "delete 5", "delete 5", "delete 1", "type 4"], "{shown}");
        }
        assert_eq!(told(r#"TextField("Word").secure().onChange { told = newValue }"#), ["river", "river🔑", "river", "river", "x", "xsea"]);
    }

    fn act(id: u64, action: u32, values: &[f64]) -> bool {
        let mut packet = b"LPI1\x06".to_vec();
        packet.extend((values.len() as u32).to_le_bytes());
        for value in values {
            packet.push(4);
            packet.extend(value.to_le_bytes());
        }
        send(id, action, &packet)
    }

    fn act_on(id: u64, action: u32, field: i64, value: Input<'_>) -> bool {
        let mut packet = b"LPI1\x06\x02\0\0\0\x03".to_vec();
        packet.extend(field.to_le_bytes());
        match value {
            Input::Int(n) => {
                packet.push(3);
                packet.extend(n.to_le_bytes());
            }
            Input::Double(n) => {
                packet.push(4);
                packet.extend(n.to_le_bytes());
            }
            _ => unreachable!(),
        }
        send(id, action, &packet)
    }

    fn act_on_one(id: u64, index: i64) -> bool {
        send(id, 11, &one(index))
    }

    fn one(index: i64) -> Vec<u8> {
        [&b"LPI1\x06\x01\0\0\0\x03"[..], &index.to_le_bytes()].concat()
    }

    fn send(id: u64, action: u32, packet: &[u8]) -> bool {
        send_to(id, 0, action, packet)
    }

    fn send_to(id: u64, row: u32, action: u32, packet: &[u8]) -> bool {
        let revision = crate::with_page_snapshot(id, |s| s.revision).unwrap();
        let answer = accessibility_action(id, revision, row, action, Some(packet));
        if answer.state == crate::REFUSED {
            return false;
        }
        assert_eq!(answer.state, crate::DONE);
        assert!(find::<Vec<u8>>(answer.id).unwrap().starts_with(b"LPF1"));
        crate::free(answer.id)
    }

    #[test]
    fn scroll_bar_packets_report_page_size_and_accept_a_percentage() {
        let id = open("ScrollView(.horizontal) { Rect().frame(width: 600, height: 50) }.frame(width: 200, height: 100)");
        let check = |percent| {
            let answer = accessibility(id);
            let bytes = find::<Vec<u8>>(answer.id).unwrap();
            assert!(bytes.starts_with(b"LPX1"));
            assert_eq!(bytes[36], 16);
            let mut end = 44f64.to_le_bytes().to_vec();
            end.push(1);
            assert!(bytes.ends_with(&end), "{:?}", &bytes[bytes.len() - end.len()..]);
            assert!(crate::free(answer.id));
            let rows = told(id, false).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0][11], format!("{:?}", Input::List(&[Input::Double(percent), Input::Double(0.), Input::Double(100.)])));
            assert_eq!(rows[0][16..], ["44", "Bool(true)"]);
            crate::with_page_snapshot(id, |s| {
                assert_eq!(s.access.len(), 1);
                let position = s.access[0].scroll_bar(s.layout).unwrap();
                assert_eq!((position.viewport, position.furthest), (200., 400.));
                assert_eq!(s.access[0].number, Some(percent));
            }).unwrap();
        };
        check(0.);
        assert!(act(id, 1, &[0.; 4]));
        check(44.);
        assert!(act(id, 2, &[0.; 4]));
        check(0.);
        assert!(act(id, 8, &[25.5]));
        check(26.);
        for bad in [&[][..], &[1., 2.], &[f64::NAN], &[f64::INFINITY]] {
            assert!(!act(id, 8, bad));
        }
        check(26.);
        assert!(crate::free(id));
    }

    fn hosted(source: &str) -> u64 {
        let hex: String = test_document(source).iter().map(|b| format!("{b:02x}")).collect();
        crate::page::host::tests::hosted(&hex, 1)
    }

    fn told(id: u64, reads_sensitive: bool) -> Option<Vec<Vec<String>>> {
        let area = Frame { x: 0., y: 0., width: 200., height: 100. };
        let answer = crate::page::told(id, reads_sensitive, area);
        if answer.state != crate::DONE {
            return None;
        }
        let bytes = find::<Vec<u8>>(answer.id).unwrap();
        crate::free(answer.id);
        packet(&bytes, |root| {
            let field = |value: &Input<'_>| match value {
                Input::Double(n) => format!("{}", (n * 100.).round() / 100.),
                other => format!("{other:?}"),
            };
            list(root)?.iter().map(|&row| Some(list(row)?.iter().map(field).collect())).collect()
        })
    }

    #[test]
    fn told_controls_keep_their_fields_and_their_neighbor() {
        let id = hosted(r#"VStack(spacing: 0) {
            TimePicker(time: ["hours": 9, "minutes": 5, "seconds": 7]).accessibilityLabel("Alarm").frame(width: 120, height: 30)
            CodeField(count: 3).accessibilityLabel("Entry").frame(width: 180, height: 36)
            Text("Next")
        }"#);
        let rows = told(id, false).unwrap();
        assert!(crate::free(id));
        let labels = ["Alarm", "Hours", "Minutes", "Seconds", "Entry", "Digit 1 of 3", "Digit 2 of 3", "Digit 3 of 3", "Next"];
        assert_eq!(rows.len(), labels.len());
        for (index, (row, label)) in rows.iter().zip(labels).enumerate() {
            assert_eq!(row[12], format!("{:?}", Input::Text(label)));
            if index < 8 {
                assert_eq!(row[0], rows[index / 4 * 4][0]);
                assert_eq!(row[1], format!("{:?}", Input::Int((index % 4) as i64)));
            }
        }
        for (row, value) in rows.iter().zip(["09:05:07", "9", "5", "7"]) {
            assert_eq!(row[13], format!("{:?}", Input::Text(value)));
        }
    }

    #[test]
    fn equivalent_control_labels_get_their_headings_and_keep_their_spelling() {
        for (second, first_label, second_label) in [
            ("Cafe\u{301}", "First, Café", "Second, Cafe\u{301}"),
            ("Café", "First, Café", "Second, Café"),
            ("Cafe", "Café", "Cafe"),
        ] {
            let id = hosted(&format!(r#"VStack(spacing: 0) {{
                Text("First")
                Toggle(true).accessibility("Café")
                Text("Second")
                Toggle(true).accessibility("{second}")
            }}"#));
            let rows = told(id, false).unwrap();
            let spoken = {
                let handle = find::<PageHandle>(id).unwrap();
                let mut guard = handle.lock().unwrap();
                let live = guard.as_mut().unwrap();
                live.page.spoken_nodes(&live.metrics).unwrap()
            };
            assert!(crate::free(id));
            for (index, label) in [(1, first_label), (3, second_label)] {
                assert_eq!(rows[index][12], format!("{:?}", Input::Text(label)));
                assert_eq!(spoken[index].label, label);
            }
        }
    }

    #[test]
    fn spoken_markdown_uses_the_rendered_text_to_skip_blank_rows() {
        let id = hosted(
            r#"VStack {
                Text("Top **story**").markdown()
                Text("   ").markdown().accessibilityLabel("Blank")
                Text("Next **post**").markdown().accessibilityLabel("Preview")
                Text(" ").markdown().accessibilityRole("staticText").accessibilityLabel("Named")
            }"#,
        );
        let rows = told(id, false).unwrap();
        assert!(crate::free(id));
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0][12], format!("{:?}", Input::Text("Top story")));
        assert_eq!(rows[1][12], format!("{:?}", Input::Text("Preview")));
        assert_eq!(rows[2][12], format!("{:?}", Input::Text("Named")));
    }

    #[test]
    fn links_inside_texts_are_told_with_the_page_and_the_pressed_one_is_followed() {
        use Input::{Bool, Double, Int, Null, Text};

        let id = crate::page::host::tests::hosted_document(&test_document(r#"
            state opened = ""
            ZStack(alignment: .topLeading) {
                VStack(spacing: 0) {
                    Text("Before")
                    Text("[One](first) or [two](second)").markdown().onLink { opened = "text \(url)" }
                    Text(spans: [["text": "One or two", "host": "message", "gen": 1]]).onLink { opened = "message \(url)" }
                    Text("[One](closed) or [two](locked)").markdown()
                    Text("After")
                }
            }.fillWidth().fillHeight()"#), 16);
        let rows = told(id, false).unwrap();
        let spoken: Vec<_> = rows.iter().map(|row| [1, 2, 7, 8, 12].map(|at| row[at].as_str())).collect();
        let text = |y, label| ["Int(0)", "Int(4)", "0", y, label];
        let link = |part, x, y, label| [part, "Int(5)", x, y, label];
        let [one, two] = [r#"Text("One")"#, r#"Text("two")"#];
        let both = |y| vec![text(y, r#"Text("One or two")"#), link("Int(1)", "0", y, one), link("Int(2)", "24", y, two)];
        assert_eq!(spoken, [vec![text("0", r#"Text("Before")"#)], both("16"), both("32"), both("48"), vec![text("64", r#"Text("After")"#)]].concat());

        let press = |row: &[String]| {
            let number = |at: usize| row[at].strip_prefix("Int(").unwrap().strip_suffix(')').unwrap().parse::<i64>().unwrap();
            let revision = crate::with_page_snapshot(id, |s| s.revision).unwrap();
            let data = written(&[Int(number(0)), Bool(false), Int(0), Null, Text(""), Int(0), Int(0), Int(200), Int(100), Double(1.)]);
            let answer = accessibility_action(id, revision, number(1) as u32, 14, Some(&[b"LPI1", data.as_slice()].concat()));
            assert_eq!(answer.state, crate::DONE);
            let bytes = find::<Vec<u8>>(answer.id).unwrap();
            assert!(crate::free(answer.id));
            let opened = crate::with_page_snapshot(id, |s| s.session.values().text(s.session.state()[0]).unwrap().to_owned()).unwrap();
            (opened, [&b"closed"[..], b"locked"].into_iter().find(|target| bytes.ends_with(target)))
        };
        let pressed: Vec<_> = rows.iter().filter(|row| row[2] == "Int(5)").map(|row| press(row)).collect();
        let answered = |target: &str| (target.to_owned(), None);
        assert_eq!(pressed[..4], ["text first", "text second", "message first", "message second"].map(answered));
        assert_eq!(pressed[4..], [&b"closed"[..], b"locked"].map(|target| ("message second".to_owned(), Some(target))));
        let identity = rows[1][0].strip_prefix("Int(").unwrap().strip_suffix(')').unwrap().parse().unwrap();
        let data = written(&[Int(identity), Bool(false), Int(0)]);
        let revision = crate::with_page_snapshot(id, |s| s.revision).unwrap();
        let native = |part| accessibility_action(id, revision, part, 16, Some(&[b"LPI1", data.as_slice()].concat()));
        assert_eq!(native(3).state, crate::REFUSED);
        let answer = native(2);
        assert_eq!(answer.state, crate::DONE);
        assert!(crate::free(answer.id));
        assert_eq!(native(1).state, crate::REFUSED);
        assert_eq!(crate::with_page_snapshot(id, |s| s.session.values().text(s.session.state()[0]).unwrap().to_owned()).unwrap(), "text second");
        assert!(crate::free(id));
    }

    #[test]
    fn told_rows_keep_the_destination_of_a_single_link() {
        let id = hosted(r#"VStack {
            Text("Plain")
            Text("[Terms](https://example.com/terms)").markdown()
        }"#);
        let rows = told(id, false).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].len(), 16);
        assert_eq!(rows[1].len(), 17);
        assert_eq!(rows[1][16], format!("{:?}", Input::Text("https://example.com/terms")));
        assert!(crate::free(id));
    }

    #[test]
    fn told_rows_hold_the_drawn_frames_and_follow_what_the_reader_does() {
        let frame = |row: &[String]| row[7..11].join(" ");
        let id = open("ZStack { Toggle(true).onChange { }.padding(5).rotation(30) }.rotation(30)");
        assert_eq!(frame(&told(id, false).unwrap()[0]), "78.61 24.95 42.78 50.11");
        assert!(crate::free(id));

        let titles = "VStack { Segments(titles: [\"Alpha One\", \"Beta Two\", \"Gamma Three\", \"Delta Four\"], selected: 0).frame(width: 140, height: 34) }";
        let id = hosted(titles);
        let before = told(id, false).unwrap();
        let identity = crate::with_page_snapshot(id, |s| s.session.instances().last().unwrap().identity.0).unwrap();
        assert_eq!(before.len(), 4, "{before:?}");
        assert_eq!(crate::page::follow_told(id, identity, Some(3), None), Some(true));
        assert_ne!(frame(&told(id, false).unwrap()[3]), frame(&before[3]));
        assert_eq!(crate::page::follow_told(id, identity, Some(4), None), Some(false));
        assert_eq!(crate::page::follow_told(id, identity, None, Some(0)), Some(false));
        assert_eq!(crate::page::follow_told(id, u64::MAX, Some(3), None), Some(false));
        assert!(crate::free(id));
        assert_eq!(told(id, false), None);
    }

    #[test]
    fn what_a_reader_opens_or_presses_gets_the_middle_of_its_view() {
        use Input::{Bool, Double, Int, Null, Text};
        let id = hosted(r#"
            state at = []
            VStack(spacing: 0, alignment: .leading) {
                VStack(spacing: 0) {
                    Text("Song").frame(height: 20)
                    Segments(titles: ["A", "B"], selected: 0).frame(width: 180, height: 20)
                }.frame(width: 200, height: 40).onMenu { at = [segment, x, y, rootX, rootY] }
                Segments(titles: ["C", "D"], selected: 0).frame(width: 200, height: 20).onMenu { at = [segment, x, y, rootX, rootY] }
                Rect().frame(width: 200, height: 20).accessibility("Photo", role: "button").onTap { at = [x, y, rootX, rootY] }
                Text(join(at, " "))
                Spacer()
            }.fillWidth()
        "#);
        for (label, action, expected) in [
            ("Song", 1, "-1 100 20 100 20"),
            ("B", 1, "1 143.5 30 143.5 30"),
            ("C", 1, "0 51.5 10 51.5 50"),
            ("Photo", 0, "100 10 100 70"),
        ] {
            let revision = crate::with_page_snapshot(id, |s| s.revision).unwrap();
            let before = told(id, false).unwrap();
            let row = before.iter().find(|row| row[12] == format!("{:?}", Text(label))).unwrap();
            let number = |cell: &String| cell[4..cell.len() - 1].parse::<i64>().unwrap();
            let data = written(&[Int(number(&row[0])), Bool(false), Int(action), Null, Text(""), Int(0), Int(0), Int(200), Int(100), Double(0.)]);
            let answer = accessibility_action(id, revision, number(&row[1]) as u32, 14, Some(&[b"LPI1", data.as_slice()].concat()));
            assert_eq!(answer.state, crate::DONE, "{label}");
            assert!(crate::free(answer.id));
            assert_eq!(told(id, false).unwrap().last().unwrap()[12], format!("{:?}", Text(expected)), "{label}");
        }
        assert!(crate::free(id));
    }

    #[test]
    fn only_a_trusted_page_can_report_the_whole_partly_visible_frame() {
        for modifier in [".accessibilityUnclippedFrame()", ".accessibility(unclippedFrame: true)"] {
            let document = test_document(&format!(r#"ZStack(alignment: .topLeading) {{
                Rect().frame(width: 120, height: 40).offset(y: 80).accessibility("Half"){modifier}
            }}"#));
            let heights = [0, 2].map(|trust| {
                let id = crate::page::open(Some(&document), trust, Some(&crate::page::motion_tests::packet(None, None))).id;
                let rows = told(id, false).unwrap();
                assert!(crate::free(id));
                rows[0][10].clone()
            });
            assert_eq!(heights, ["20", "40"], "{modifier}");
        }
    }

    #[test]
    fn hosted_access_preserves_media_order_clipping_and_busy_ancestors() {
        let id = hosted(r#"ZStack(alignment: .topLeading) {
            Text("Start").frame(height: 20)
            VStack { Media("screen:child").frame(width: 120, height: 40) }.frame(width: 120, height: 40).offset(y: 80).busy(true)
            Media("screen:hidden").accessibility(role: "none")
            Media("screen:secret").accessibility(role: "sensitive")
            Media("picture").accessibility("Caption")
        }"#);
        let rows = told(id, false).unwrap();
        assert!(crate::free(id));
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0][12], format!("{:?}", Input::Text("Start")));
        assert_eq!(rows[1].len(), 6);
        assert_eq!(rows[1][0], format!("{:?}", Input::Text("screen:child")));
        assert_eq!(rows[1][1], format!("{:?}", Input::Bool(true)));
        assert_eq!(rows[1][2..], ["0", "80", "120", "20"]);
        assert_eq!(rows[2][12], format!("{:?}", Input::Text("Caption")));
    }

    #[test]
    fn a_reader_press_of_a_page_without_trust_does_not_join_its_views() {
        let document = test_document("VStack { VStack { Rect().accessibility(\"Night\") Toggle(true) }.onAccessibilityPress { } }");
        let rows = [0, 2].map(|trust| {
            let id = crate::page::open(Some(&document), trust, Some(&crate::page::motion_tests::packet(None, None))).id;
            let rows = told(id, false).unwrap().len();
            assert!(crate::free(id));
            rows
        });
        assert_eq!(rows, [2, 1]);
    }

    #[test]
    fn hidden_and_sensitive_roles_control_which_toggles_are_read() {
        let shown = [("Toggle(true).accessibility(role: \"sensitive\")", 0, 1), ("Toggle(true)", 1, 1), ("Toggle(true).accessibility(role: \"none\")", 0, 0)];
        for (source, plain, sensitive) in shown {
            let id = open(source);
            assert_eq!([false, true].map(|reads| told(id, reads).unwrap().len()), [plain, sensitive], "{source}");
            assert!(crate::free(id));
        }
    }

    #[test]
    fn a_text_handler_without_action_ranges_leaves_the_label_readable() {
        for (source, scrolls) in [
            (r#"Text("Action").onTextAction { }.fillWidth().fillHeight()"#, false),
            (r#"ScrollView { Text("Action").onTextAction { }.frame(height: 1000) }.fillWidth().fillHeight()"#, true),
        ] {
            let id = hosted(source);
            let rows = told(id, false).unwrap();
            assert!(crate::free(id));
            assert_eq!(rows.len(), if scrolls { 2 } else { 1 }, "{source}");
            if scrolls {
                assert_eq!(rows[0][1..3], ["Int(4294967295)", "Int(20)"]);
            }
            let label = rows.last().unwrap();
            assert_eq!(label[1..3], ["Int(0)", "Int(4)"], "{source}");
            assert_eq!(label[3], format!("Int({})", loom_runtime::access::Allowed::REVEAL.0), "{source}");
            assert_eq!(label[12], r#"Text("Action")"#, "{source}");
        }
    }

    #[test]
    fn hosted_fields_tell_their_name_with_and_without_a_scroll_bar() {
        for (source, scrolls) in [
            ("state name = \"\"\nTextField(\"Name\", text: $name)", false),
            ("state name = \"\"\nScrollView { TextField(\"Name\", text: $name).frame(height: 1000) }.fillWidth().fillHeight()", true),
        ] {
            let id = hosted(source);
            let rows = told(id, false).unwrap();
            assert!(crate::free(id));
            assert_eq!(rows.len(), if scrolls { 2 } else { 1 }, "{source}");
            if scrolls {
                assert_eq!(rows[0][1..3], ["Int(4294967295)", "Int(20)"]);
                assert_eq!(rows[0][16..], ["87.69", "Bool(false)"]);
            }
            let field = rows.last().unwrap();
            assert_eq!(field[1..3], ["Int(0)", "Int(10)"], "{source}");
            assert_eq!(field[7..11], ["0", "0", if scrolls { "40" } else { "200" }, "100"], "{source}");
            assert_eq!(field[12..15], [r#"Text("Name")"#, r#"Text("")"#, r#"Text("")"#], "{source}");
        }
    }

    #[test]
    fn a_named_action_still_finds_the_button_beside_its_scroll_bar() {
        let id = hosted(r#"state rows = ["One", "Two"]
            VStack(spacing: 0) {
                for row in rows key row {
                    ScrollView { Rect().frame(width: 100, height: 600) }.frame(width: 100, height: 50)
                        .onTap { emit("open", row) }.accessibilityLabel(row)
                }.onMove { rows = ["Two", "One"] }
            }"#);
        let rows = told(id, false).unwrap();
        let bar = rows.iter().find(|row| row[2] == "Int(20)").unwrap_or_else(|| panic!("{rows:?}"));
        assert!(rows.iter().any(|row| row[0] == bar[0] && row[1] != bar[1]), "{rows:?}");
        let identity = bar[0].strip_prefix("Int(").unwrap().strip_suffix(')').unwrap().parse::<i64>().unwrap() as u64;
        assert_eq!(crate::page::follow_told(id, identity, None, Some(0)), Some(true));
        assert!(crate::free(id));
    }

    #[test]
    fn a_hosted_scroll_area_has_its_own_reader_part_and_page_step() {
        let id = hosted("ScrollView { Rect().frame(width: 200, height: 1000) }.fillWidth().fillHeight()");
        let rows = told(id, false).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0][1..3], ["Int(4294967295)", "Int(20)"]);
        assert_eq!(rows[0][16..], ["87.69", "Bool(false)"]);
        let identity = crate::with_page_snapshot(id, |s| s.session.instances()[0].identity.0 as i64).unwrap();
        assert_eq!(rows[0][0], format!("Int({identity})"));
        let turn = |target| crate::page::queries::query(id, &[Input::Text("turnScrollBar"), Input::Int(identity), target, Input::Double(10.)]);
        assert!(turn(Input::Text("increment")).is_some());
        assert_eq!(crate::with_page_snapshot(id, |s| s.seconds), Some(10.));
        assert!(turn(Input::Double(50.)).is_some());
        assert!(turn(Input::Double(f64::NAN)).is_none());
        assert!(crate::page::queries::query(id, &[Input::Text("turnScrollBar"), Input::Int(-1), Input::Text("decrement"), Input::Double(11.)]).is_none());
        assert!(crate::free(id));

        let id = hosted("ScrollView { Rect().frame(width: 200, height: 1000) }.fillWidth().fillHeight().disabled(true)");
        let identity = crate::with_page_snapshot(id, |s| s.session.instances()[0].identity.0 as i64).unwrap();
        assert!(crate::page::queries::query(id, &[Input::Text("turnScrollBar"), Input::Int(identity), Input::Text("increment"), Input::Double(11.)]).is_none());
        assert!(crate::free(id));
    }

    #[test]
    fn hosted_presses_on_layers_and_fields_match_the_swift_recordings() {
        let document = include_str!("../../../runtime/tests/fixtures/press-layers.txt");
        let recording = include_str!("../../../runtime/tests/fixtures/press-layers-swift.txt");
        replay_presses(document, recording, 72);
    }

    #[test]
    fn hosted_drags_across_controls_match_the_swift_recordings() {
        let document = include_str!("../../../runtime/tests/fixtures/press-held.txt");
        let recording = include_str!("../../../runtime/tests/fixtures/press-held-swift.txt");
        replay_presses(document, recording, 54);
    }

    #[test]
    fn hosted_single_presses_in_and_beside_fields_match_the_swift_recordings() {
        let document = include_str!("../../../runtime/tests/fixtures/press-fields.txt");
        let recording = include_str!("../../../runtime/tests/fixtures/press-fields-swift.txt");
        let singles = recording
            .split("\n# ")
            .filter(|case| !case.contains("\nwait "))
            .map(|case| case.split("\nagain ").next().unwrap())
            .collect::<Vec<_>>()
            .join("\n# ");
        replay_presses(document, &singles, 53);
    }

    #[test]
    fn hosted_presses_across_the_scroll_bar_match_the_swift_recordings() {
        let document = include_str!("../../../runtime/tests/fixtures/press-bars.txt");
        let recording = include_str!("../../../runtime/tests/fixtures/press-bars-swift.txt");
        replay_presses(document, recording, 32);
    }

    #[test]
    fn scrolling_moves_hover_but_keeps_the_press_and_hold_on_the_original_row() {
        let document = include_str!("../../../runtime/tests/fixtures/presses.txt");
        let recording = include_str!("../../../runtime/tests/fixtures/presses-swift.txt");
        let wheels: String = recording
            .split("# ")
            .filter(|case| case.contains("\nwheel "))
            .map(|case| format!("# {case}"))
            .collect();
        replay_presses(document, &wheels, 13);
    }

    #[test]
    fn cancelling_or_replacing_a_row_press_ends_its_handler_once() {
        let document = include_str!("../../../runtime/tests/fixtures/press-fields.txt");
        let events = "# cancel and replace
press 200 10 | press(true,200,10) | text | -
cancel 0 0 | press(false,200,10) | - | -
cancel 0 0 | | - | -
press 200 10 | press(true,200,10) | text | -
press 210 10 | press(false,200,10) press(true,210,10) | text | -
up 210 10 | press(false,210,10) tap(210,10) | - | -";
        replay_presses(document, events, 6);
    }

    fn replay_presses(document: &str, recording: &str, expected_steps: usize) {
        use Input::{Bool, Double, Int, List, Null};

        let mut steps = 0;
        for case in recording.strip_prefix("# ").unwrap().split("\n# ") {
            let (name, events) = case.split_once('\n').unwrap();
            let id = crate::page::host::tests::hosted(document.trim(), 0);
            let mut logged = 0;
            let mut looks = [None; 2];
            let mut now = 0.;
            let mut pointer = None;
            for line in events.lines() {
                let (event, expected) = line.split_once(" |").unwrap();
                let (kind, point) = event.split_once(' ').unwrap();
                let mut numbers = point.split(' ').map(|s| s.parse::<f64>().unwrap());
                if kind == "wait" {
                    now += numbers.next().unwrap();
                } else {
                    pointer = Some((Double(numbers.next().unwrap()), Double(numbers.next().unwrap())));
                }
                let (x, y) = pointer.unwrap();
                let surface = [Int(300), Int(300), Double(now), Int(1), Int(1), Int(0), Null, Int(1)];
                let mut send = |inputs: &[Input<'_>]| {
                    let packet = [List(&surface), List(&[]), List(&[x, y, Int(0)]), List(inputs)];
                    let answer = dispatch(id, Some(&[b"LPI1", &written(&packet)[..]].concat()));
                    assert_eq!(answer.state, crate::DONE, "{name}: {event}");
                    let bytes = find::<Vec<u8>>(answer.id).unwrap();
                    let mut data = &bytes.strip_prefix(b"LPU1").unwrap()[1..];
                    for _ in 0..count(&mut data) {
                        let tag = *data.split_off_first().unwrap();
                        let at = count(&mut data);
                        if matches!(tag, 1 | 2) {
                            looks[tag as usize - 1] = (at != u32::MAX as usize).then_some(at);
                        }
                    }
                    assert!(crate::free(answer.id));
                    !data.is_empty()
                };
                let hover = [List(&[Int(2), x, y, Null, Bool(kind == "wheel")])];
                if kind == "down" {
                    send(&hover);
                }
                let inputs: &[Input<'_>] = match kind {
                    "move" => &hover,
                    "down" | "press" => &[List(&[Int(0), x, y, Int(1)])],
                    "cancel" => &[List(&[Int(7)])],
                    "drag" => &[List(&[Int(6), x, y, Double(3.)])],
                    "up" => &[List(&[Int(1), x, y, Null, Bool(false)])],
                    "wait" => &[List(&[Int(12), x, y])],
                    "again" => {
                        let [to_x, to_y] = [(); 2].map(|_| Double(numbers.next().unwrap()));
                        let clicks = Int(numbers.next().unwrap() as i64);
                        send(&hover);
                        send(&[List(&[Int(0), x, y, clicks])]);
                        send(&[List(&[Int(6), to_x, to_y, Double(3.)])]);
                        &[List(&[Int(1), to_x, to_y, Null, Bool(false), clicks])]
                    }
                    "wheel" => {
                        let dy = Double(numbers.next().unwrap());
                        let wheel = [Int(3), x, y, Int(0), dy, Int(0), Int(0), Bool(true), Int(0), Bool(false)];
                        assert!(send(&[List(&[Int(9), Bool(false)]), List(&wheel)]), "{name}: {event}");
                        &hover
                    }
                    _ => panic!("{line}"),
                };
                assert!(numbers.next().is_none());
                send(inputs);

                let actual = crate::with_page_snapshot(id, |s| {
                    let [pressed, hovered] = looks.map(|at| {
                        let Some(at) = at else { return "-".to_owned() };
                        s.layout.id(s.session, s.layout.element(at).unwrap())
                    });
                    let log = s.session.values().text(s.session.state()[0]).unwrap();
                    let added = &log[logged..];
                    logged = log.len();
                    format!("{added} | {pressed} | {}", if pressed == hovered { "-" } else { &hovered })
                }).unwrap();
                assert_eq!(actual, expected, "{name}: {event}");
                steps += 1;
            }
            assert!(crate::free(id));
        }
        assert_eq!(steps, expected_steps);
    }

    #[test]
    fn hosted_double_clicks_match_the_swift_recordings() {
        let presses = include_str!("../../../runtime/tests/fixtures/presses.txt");
        let press_recording = include_str!("../../../runtime/tests/fixtures/presses-swift.txt");
        let fields = include_str!("../../../runtime/tests/fixtures/press-fields.txt");
        let field_recording = include_str!("../../../runtime/tests/fixtures/press-fields-swift.txt");
        for (document, recording, steps) in [(presses, press_recording, 41), (fields, field_recording, 56)] {
            let doubles: String = recording
                .split("# ")
                .filter(|case| case.contains("\nagain "))
                .map(|case| format!("# {case}"))
                .collect();
            replay_presses(document, &doubles, steps);
        }
    }

    #[test]
    fn qa_second_click_release_order_matches_swift_recording() {
        use Input::{Bool, Double, Int, List, Null};

        let presses = include_str!("../../../runtime/tests/fixtures/presses.txt");
        let press_recording = include_str!("../../../runtime/tests/fixtures/presses-swift.txt");
        let fields = include_str!("../../../runtime/tests/fixtures/press-fields.txt");
        let field_recording = include_str!("../../../runtime/tests/fixtures/press-fields-swift.txt");
        let mut failures = Vec::new();
        for (document, recording, case, a, b) in [
            (presses, press_recording, "a row with a button in it: two clicks on the button", 150., 140.),
            (presses, press_recording, "a row with a button in it: two clicks on the row", 30., 140.),
            (fields, field_recording, "a disabled text field in a row: two clicks", 20., 150.),
        ] {
            let fixture = recording.strip_prefix("# ").unwrap().split("\n# ")
                .find(|group| group.lines().next()==Some(case)).unwrap();
            let expected = fixture.lines().find(|line| line.starts_with("again ")).unwrap()
                .split_once(" | ").unwrap().1.split_once(" | ").unwrap().0.to_owned();
            let id = crate::page::host::tests::hosted(document.trim(), 0);
            let surface = [Int(300), Int(300), Int(0), Int(1), Int(1), Int(0), Null, Int(1)];
            let (x,y) = (Double(a),Double(b));
            let send = |events: &[Input<'_>]| {
                let packet = [List(&surface), List(&[]), List(&[x,y,Int(0)]), List(events)];
                let reply=dispatch(id,Some(&[b"LPI1",&written(&packet)[..]].concat()));
                assert_eq!(reply.state,crate::DONE,"{case}");
                assert!(crate::free(reply.id));
            };
            let log = || crate::with_page_snapshot(id, |s| {
                s.session.values().text(s.session.state()[0]).unwrap().to_owned()
            }).unwrap();
            send(&[List(&[Int(2), x, y, Null, Bool(false)])]);
            send(&[List(&[Int(0),x,y,Int(1)])]);
            send(&[List(&[Int(1),x,y,Null,Bool(false)])]);
            let pre=log();
            assert!(pre.contains("press(true")&&pre.contains("press(false"),"{case}: {pre}");
            send(&[List(&[Int(0),x,y,Int(2)])]);
            send(&[List(&[Int(6),x,y,Double(3.)])]);
            send(&[List(&[Int(8),x,y,Int(2)]),List(&[Int(1),x,y,Null,Bool(false)])]);
            let after=log();
            let actual=after.strip_prefix(&pre).unwrap().strip_prefix(" ").unwrap();
            println!("{case}: expected {expected:?}; actual {actual:?}");
            assert!(crate::free(id));
            if actual != expected { failures.push((case, actual.to_owned(), expected)); }
        }
        assert!(failures.is_empty(), "{failures:?}");
    }

    #[test]
    fn hosted_switch_inputs_match_the_swift_recordings() {
        use Input::{Bool, Double, Int, List, Null};

        let document = include_str!("../../../runtime/tests/fixtures/switches.txt").trim();
        let recording = include_str!("../../../runtime/tests/fixtures/switches-swift.txt");
        let surface = [300, 320, 0, 1, 1, 4, 1, 1].map(Int);
        let mut count = 0;
        for case in recording.strip_prefix("# ").unwrap().split("\n# ") {
            let (name, steps) = case.split_once('\n').unwrap();
            let id = crate::page::host::tests::hosted(document, 0);
            for line in steps.lines() {
                let (step, expected) = line.split_once(" |").unwrap();
                let (kind, point) = step.split_once(' ').unwrap();
                let (x, y) = point.split_once(' ').unwrap();
                let (x, y) = (Double(x.parse().unwrap()), Double(y.parse().unwrap()));
                let event: &[Input<'_>] = match kind {
                    "down" => &[Int(0), x, y, Int(1)],
                    "drag" => &[Int(6), x, y, Double(3.)],
                    "up" => &[Int(1), x, y, Null, Bool(false)],
                    _ => panic!("{name}: {step}"),
                };
                let mut packet = b"LPI1".to_vec();
                packet.extend(written(&[List(&surface), List(&[]), List(&[x, y, Int(0)]), List(&[List(event)])]));
                let answer = dispatch(id, Some(&packet));
                assert_eq!(answer.state, crate::DONE, "{name}: {step}");
                assert!(crate::free(answer.id));

                let log = crate::with_page_snapshot(id, |s| {
                    let at = (0..s.session.instances().len())
                        .find(|&i| s.layout.element(i).is_some_and(|e| s.layout.id(s.session, e) == "log"))
                        .unwrap();
                    s.layout.content(s.session, at as u32).unwrap().0
                })
                .unwrap();
                assert_eq!(log, expected, "{name}: {step}");
                count += 1;
            }
            assert!(crate::free(id));
        }
        assert_eq!(count, 59);
    }

    #[test]
    fn a_row_held_past_the_edge_goes_on_scrolling_its_list() {
        use Input::{Bool, Double, Int, List, Null, Text};
        use loom_runtime::layout::tree::Kind;
        install_field_host();
        let release = [Int(1), Double(20.), Double(20.), Null, Bool(false)];
        let endings: [&[Input<'_>]; 3] = [&[Int(4), Text("escape"), Bool(false)], &[Int(7)], &release];
        for (scroll, stack, vertical) in [("ScrollView", "VStack", true), ("ScrollView(.horizontal)", "HStack", false)] {
            for ending in endings {
                let id = hosted(&format!(r#"state log = ""
                {scroll} {{ {stack}(spacing: 0) {{
                    for n in range(20) key n {{ Rect().frame(width: 40, height: 40) }}.onMove {{ log = "\(from)>\(to)" }}
                }} }}.frame(width: 160, height: 160)"#));
                let now = std::cell::Cell::new(2.);
                let draw = |seconds: f64| {
                    now.set(now.get() + seconds);
                    let surface = [Int(160), Int(160), Double(now.get()), Int(1), Int(1), Int(0), Null, Int(1)];
                    requested(id, &[Text("render"), List(&surface), List(&[])]);
                    surface
                };
                let hear = |event: &[Input<'_>]| hosted_input(id, &draw(0.01), 0., 0., &[List(event)]).unwrap();
                let point = |main: f64| if vertical { [Double(20.), Double(main)] } else { [Double(main), Double(20.)] };
                let drag = |main| {
                    let [x, y] = point(main);
                    hear(&[Int(6), x, y, Double(3.)])
                };
                let state = || {
                    let handle = find::<PageHandle>(id).unwrap();
                    let guard = handle.lock().unwrap();
                    let page = &guard.as_ref().unwrap().page;
                    let snapshot = page.snapshot().unwrap();
                    let scrolls = [Kind::Scroll as u8, Kind::HScroll as u8];
                    let list = snapshot.session.instances().iter().find(|item| scrolls.contains(&item.kind)).unwrap();
                    let offset = page.scroll_offsets(list.identity).unwrap().0;
                    let due = page.motion_schedule().1;
                    (if vertical { offset.y } else { offset.x }, page.lifted_row_hole(), due <= now.get() + 0.0501)
                };
                let is_reordered = || crate::with_page_snapshot(id, |s| s.session.instances().iter().any(|item| s.session.display_order(item.identity).is_some())).unwrap();
                let rest = |times: usize| {
                    (0..times).for_each(|_| { draw(0.051); });
                    state()
                };
                let [x, y] = point(20.);
                hear(&[Int(0), x, y, Int(1)]);
                drag(60.);
                drag(170.);
                assert_eq!(state(), (10., Some(4), true), "{stack}");
                draw(0.02);
                assert_eq!(state().0, 10., "a frame before its time");
                assert_eq!(rest(1), (20., Some(4), true));
                assert_eq!(rest(5), (70., Some(6), true));
                drag(300.);
                assert_eq!(state().0, 210.);
                assert_eq!(rest(2).0, 258., "24 points at most");
                drag(100.);
                assert_eq!(rest(60), (258., Some(8), false), "back in the list");
                drag(-5.);
                assert_eq!(rest(1).0, 248.);
                drag(170.);
                assert_eq!(rest(1).1, Some(10));
                assert!(is_reordered());
                hear(ending);
                assert_eq!(rest(60), (268., None, false));
                let drops = ending.len() == release.len();
                assert_eq!((is_reordered(), &*slot(id, 0)), (drops, if drops { "0>10" } else { "" }));
                hear(&[Int(0), x, y, Int(1)]);
                drag(60.);
                drag(5_000.);
                assert_eq!(rest(60), (640., Some(19), false), "the end of the list");
                assert!(crate::free(id));
            }
        }
    }

    #[test]
    fn a_dragged_row_and_a_cleared_token_field_are_reported_apart() {
        use Input::{Int, Text};
        let id = open(r#"state added = false
        state query = "bob"
        VStack(spacing: 0) {
            for n in [0, 1] key n { Rect().frame(width: 200, height: 30) }.onMove {}
            TokenField("", text: $query, tokens: added ? [["id": 1, "title": "Ann"]] : []).frame(width: 150, height: 40)
        }"#);
        let flags = || {
            let answer = crate::page::motion(id);
            let byte = find::<Vec<u8>>(answer.id).unwrap()[0];
            assert!(crate::free(answer.id));
            byte & 0b110_0000
        };
        asked(id, &[Int(0), Int(100), Int(15), Int(1)]);
        asked(id, &[Int(6), Int(100), Int(45), Int(3)]);
        assert_eq!(flags(), 32);
        asked(id, &[Int(7)]);
        assert_eq!(flags(), 0);
        let cleared = || crate::page::queries::query(id, &[Text("cleared")]).unwrap();
        assert_eq!(cleared(), 0u32.to_le_bytes());
        {
            let handle = find::<PageHandle>(id).unwrap();
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            let size = loom_runtime::layout::box_model::Size { width: 10., height: 16. };
            let answers = (0..8).map(|instance| ((instance, 1, 150f64.to_bits()), loom_runtime::layout::engine::TextAnswer { size, reusable: true }));
            live.metrics.texts.insert("Ann".into(), answers.collect());
            let added = loom_runtime::session::Event::Set(loom_runtime::model::SlotId(0), Input::Bool(true));
            perform(live, live.surface, &[added], &[], Output::Advance).unwrap();
        }
        assert_eq!(flags(), 64);
        assert_eq!(cleared()[..4], 1u32.to_le_bytes());
        assert_eq!(flags(), 0);
        assert!(crate::free(id));
    }

    #[test]
    fn a_held_move_over_a_row_keeps_its_drop_position() {
        use Input::{Int, Text};
        let id = open(r#"VStack(spacing: 0) {
            for n in [0, 1, 2] key n { Rect().frame(width: 200, height: 30) }.onMove {}
        }"#);
        let read = |key| crate::page::queries::query(id, &[Text(key)]).unwrap();
        asked(id, &[Int(0), Int(100), Int(15), Int(1)]);
        assert_eq!(read("reordering"), [1]);
        asked(id, &[Int(6), Int(100), Int(75), Int(3)]);
        assert_eq!(read("reordering"), [1]);
        assert_eq!(read("rowHole"), 2u32.to_le_bytes());
        asked(id, &[Int(7)]);
        assert_eq!(read("reordering"), [0]);
        assert!(read("rowHole").is_empty());
        assert!(crate::free(id));
    }

    #[test]
    fn tapping_a_switch_in_a_tappable_row_keeps_the_chosen_side() {
        use Input::{Bool, Int, Null};
        use loom_runtime::display::Step;
        let id = open(
            r#"
            state taps = 0
            ZStack { Toggle(false).frame(width: 44, height: 24) }.onTap { taps = taps + 1 }
        "#,
        );
        let knob = || {
            crate::with_page_snapshot(id, |s| {
                let drawing = s.display.drawing().unwrap();
                drawing
                    .commands
                    .iter()
                    .find_map(|cmd| match cmd.step {
                        Step::Shadow { shell, .. } => Some(shell.frame.x),
                        _ => None,
                    })
                    .unwrap()
            })
            .unwrap()
        };
        let start = knob();
        for n in 1..=2 {
            for event in [
                &[Int(0), Int(100), Int(50), Int(1)][..],
                &[Int(1), Int(100), Int(50), Null, Bool(false)],
            ] {
                let surface = [200, 100, 0, 1, 1, 12, 1, 1].map(Int);
                let mut packet = b"LPI1".to_vec();
                packet.extend(written(&[
                    Input::List(&surface),
                    Input::List(&[]),
                    Input::List(&[Int(100), Int(50), Int(0)]),
                    Input::List(&[Input::List(event)]),
                ]));
                let answer = dispatch(id, Some(&packet));
                assert_eq!(answer.state, crate::DONE);
                assert!(crate::free(answer.id));
            }
            crate::with_page_snapshot(id, |s| {
                assert_eq!(
                    s.session.values().text(s.session.state()[0]).unwrap(),
                    n.to_string()
                );
                assert_eq!(s.access.iter().map(|row| row.on).collect::<Vec<_>>(), [Some(n == 1)]);
            })
            .unwrap();
            assert_eq!(knob() - start, if n == 1 { 14. } else { 0. });
        }
        assert!(crate::free(id));
    }

    #[test]
    fn a_press_with_shift_on_the_track_of_a_scroll_bar_jumps() {
        let press = |modifiers: u32| {
            let id = open("ScrollView { Rect().frame(width: 200, height: 1000) }.fillWidth().fillHeight()");
            let mut packet = b"LPI1\x06\x04\0\0\0".to_vec();
            let list = |values: &[i64]| {
                let mut bytes = vec![6];
                bytes.extend((values.len() as u32).to_le_bytes());
                bytes.extend(values.iter().flat_map(|value| [&[3][..], &value.to_le_bytes()].concat()));
                bytes
            };
            packet.extend(list(&[200, 100, 0, 1, 1, 0, 1, 1]));
            packet.extend(list(&[]));
            packet.extend(list(&[195, 50, modifiers.into()]));
            packet.extend(b"\x06\x01\0\0\0");
            packet.extend(list(&[0, 195, 50, 1]));
            let answer = dispatch(id, Some(&packet));
            assert_eq!(answer.state, crate::DONE);
            assert!(crate::free(answer.id));
            let offset = crate::with_page_snapshot(id, |s| s.layout.layout.offset(s.layout.root()).y).unwrap();
            assert!(crate::free(id));
            offset
        };
        assert_eq!(press(0), 76.);
        assert_eq!(press(SHIFT), 450.);
    }

    fn install_field_host() {
        use loom_runtime::controls::field_geometry::Placement;
        const AREA: Frame = Frame { x: 10., y: 10., width: 100., height: 28. };
        fn single_line_rows(input: FieldRows<'_>) -> Rows {
            use loom_runtime::controls::typing::Row;
            let Some((_, field)) = input.layout.focused_field() else { return Rows::default() };
            if input.other.is_some() || field.edit.multiline {
                return Rows::default();
            }
            let row = Row { units: 0..field.edit.length(), ..Default::default() };
            Rows { rows: vec![row], ..Default::default() }
        }
        set_typing_host(TypingHost {
            clusters: character_ends,
            words: |_| vec![],
            rows: single_line_rows,
            speech: |_, _, _| None,
            spot: |_, point, _| {
                Some(Caret {
                    index: (point.x / 10.) as usize,
                    upstream: false,
                })
            },
            room: |layout| {
                let view = layout.focused_field()?.1.hold.view.unwrap_or_default();
                let placement = Placement { area: AREA, clip: AREA, left: 10., top: 16., hang: 0., text_width: 158., overflow: 0. };
                Some(FieldRoom { view, asked: Some(view), placement })
            },
        });
    }

    fn press_word(id: u64) {
        use loom_runtime::controls::{caret_places::{CaretPlaces, Letter}, typing::Row};
        type_field(id, Typed::Focus(Some(0), None));
        type_field(id, Typed::Select([0, 5]));
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        let area = Frame { x: 0., y: 0., width: 200., height: 50. };
        let letters = [Letter { start: 0, end: 5, leading: 0., trailing: 50., rtl: false }];
        let row = Row { units: 0..5, y: 0., height: 50., right_to_left: false, places: CaretPlaces::new(&letters, false, false) };
        let press = Press { point: Point { x: 10., y: 25. }, clicks: 1, extends: false };
        let field = live.page.typing().unwrap();
        assert!(field.hold_selection(press, 1, &Rows { rows: vec![row], area }));
    }

    #[test]
    fn an_outgoing_word_is_offered_once_and_withdrawn_on_cancellation() {
        use Input::{Int, List};
        let id = open(r#"
            state hidden = false
            state word = "alpha beta"
            TextField("Word", text: $word).secure(hidden).frame(width: 200, height: 50)
        "#);
        press_word(id);
        let send = |events: &[Input<'_>]| {
            let surface = [200, 100, 1, 1, 1, 0, 1, 1].map(Int);
            let packet = [List(&surface), List(&[]), List(&[Int(0); 3]), List(events)];
            let answer = dispatch(id, Some(&[b"LPI1", &written(&packet)[..]].concat()));
            assert_eq!(answer.state, crate::DONE);
            let bytes = find::<Vec<u8>>(answer.id).unwrap();
            let mut data = &bytes.strip_prefix(b"LPU1").unwrap()[1..];
            let looks = count(&mut data);
            data = &data[5 * looks..];
            assert!(crate::free(answer.id));
            data.strip_prefix(&[3]).map(|mut offer| text(&mut offer))
        };
        let check_field = |active| {
            let handle = find::<PageHandle>(id).unwrap();
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            let reply = field(live, &[Input::Text("drag")]).unwrap();
            assert_eq!(reply[4], u8::from(active));
            assert_eq!(&reply[5..], &field(live, &[]).unwrap()[4..]);
        };
        install_field_host();
        let moved = |x| [Int(6), Int(x), Int(25), Int(3)];
        assert_eq!(send(&[List(&moved(12))]), None);
        assert_eq!(send(&[List(&moved(13))]).as_deref(), Some("alpha"));
        check_field(true);
        assert_eq!(send(&[List(&moved(15))]), None);
        assert_eq!(send(&[List(&[Int(7)])]).as_deref(), Some(""));
        check_field(false);
        press_word(id);
        assert_eq!(send(&[List(&moved(20)), List(&[Int(7)])]), None);
        press_word(id);
        assert_eq!(send(&[List(&moved(20))]).as_deref(), Some("alpha"));
        update_first_slot(id, Input::Bool(true));
        assert_eq!(send(&[List(&moved(21))]).as_deref(), Some(""));
        assert_eq!(send(&[List(&moved(22))]), None);
        assert!(crate::free(id));
    }

    #[test]
    fn a_replaced_selection_cannot_land_in_another_field() {
        let id = open(r#"
            state first = "alpha beta"
            state second = ""
            VStack(spacing: 0) {
                TextField("First", text: $first).frame(width: 200, height: 50)
                TextField("Second", text: $second).frame(width: 200, height: 50)
            }
        "#);
        press_word(id);
        let point = Point { x: 10., y: 75. };
        {
            let handle = find::<PageHandle>(id).unwrap();
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            assert!(live.page.typing().unwrap().lift_text(point));
        }
        update_first_slot(id, Input::Text("another line"));
        type_field(id, Typed::Drop { point, offset: None, flags: 0 });
        crate::with_page_snapshot(id, |s| {
            let values = s.session.values();
            assert_eq!(values.text(s.session.state()[0]).unwrap(), "another line");
            assert_eq!(values.text(s.session.state()[1]).unwrap(), "");
        }).unwrap();
        assert!(crate::free(id));
    }

    #[test]
    fn dragging_a_word_to_another_field_copies_it_and_transfers_focus() {
        use loom_runtime::controls::keyboard::COMMAND;
        let id = open(r#"
            state first = "alpha beta"
            state second = ""
            VStack(spacing: 0) {
                TextField("First", text: $first).frame(width: 200, height: 50)
                TextField("Second", text: $second).limit(3).frame(width: 200, height: 50)
            }
        "#);
        press_word(id);
        {
            let handle = find::<PageHandle>(id).unwrap();
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            let field = live.page.typing().unwrap();
            let point = Point { x: 10., y: 75. };
            assert!(field.lift_text(point));
            let release = Control::Release { point, window_local: None, cancelled: true };
            follow_press(live, &release, live.surface, 0).unwrap();
        }
        let check = |text: &str| {
            crate::with_page_snapshot(id, |s| {
                let values = s.session.values();
                assert_eq!(values.text(s.session.state()[0]).unwrap(), "alpha beta");
                assert_eq!(values.text(s.session.state()[1]).unwrap(), text);
                let edit = &s.layout.focused_field().unwrap().1.edit;
                assert_eq!(edit.text(), text);
                assert_eq!(edit.selection(), 0..text.len());
            }).unwrap();
        };
        check("alp");
        type_field(id, Typed::Key { code: 6, letter: Some("z"), flags: COMMAND });
        check("");
        assert!(crate::free(id));
    }

    #[test]
    fn a_press_a_drag_and_shift_select_the_text_of_a_field() {
        install_field_host();
        let id = open("state name = \"0123456789 12345678901234567890\"\nTextField(\"Name\", text: $name).frame(width: 100)");
        let settings = |now| {
            let [width, height, one, zero] = [200, 100, 1, 0].map(Input::Int);
            [width, height, Input::Double(now), one, one, zero, one, one]
        };
        let selection = || {
            crate::with_page_snapshot(id, |s| {
                let edit = &s.layout.focused_field().unwrap().1.edit;
                (edit.anchor(), edit.caret())
            })
            .unwrap()
        };
        let send = |now, event: &[Input<'_>]| {
            let packet = [Input::List(&settings(now)), Input::List(&[]), Input::List(&[Input::Int(0); 3]), Input::List(&[Input::List(event)])];
            let answer = dispatch(id, Some(&[b"LPI1", &written(&packet)[..]].concat()));
            assert_eq!(answer.state, crate::DONE);
            assert!(crate::free(answer.id));
            selection()
        };
        let wait = |now| {
            let packet = [Input::List(&settings(now)), Input::List(&[]), Input::List(&[]), Input::List(&[])];
            let answer = crate::page::step(id, Some(&[b"LPI1", &written(&packet)[..]].concat()), Output::Advance);
            assert_eq!(answer.state, crate::DONE);
            selection()
        };
        let due = || find::<PageHandle>(id).unwrap().lock().unwrap().as_ref().unwrap().page.motion_schedule().1;
        let press = |x, clicks, shift| [Input::Int(16), Input::Int(0), Input::Double(x), Input::Double(20.), Input::Int(clicks), Input::Bool(shift)];
        let pull = |x| [Input::Int(6), Input::Double(x), Input::Double(20.), Input::Double(3.)];
        let release = [Input::Int(1), Input::Double(0.), Input::Double(0.), Input::Null, Input::Bool(false)];

        assert_eq!(send(1., &press(50., 1, false)), (5, 5));
        assert_eq!(send(1.1, &pull(80.)), (5, 8));
        assert!(due() > 1.15 + 1e-9);
        assert_eq!(send(1.2, &pull(130.)), (5, 13));
        assert!((due() - 1.25).abs() < 1e-9);
        assert_eq!(wait(1.24), (5, 13));
        assert_eq!(wait(1.25), (5, 13));
        assert_eq!(wait(1.3), (5, 13));
        assert_eq!(send(1.31, &release), (5, 13));
        assert_eq!(send(1.32, &pull(20.)), (5, 13));
        assert_eq!(send(2., &press(30., 1, true)), (5, 3));
        assert_eq!(send(2.1, &pull(90.)), (5, 9));
        assert_eq!(send(2.2, &release), (5, 9));
        assert_eq!(send(3., &press(30., 2, false)), (0, 10));
        assert_eq!(send(3.1, &pull(90.)), (0, 10));
        assert_eq!(send(3.12, &pull(110.)), (0, 31));
        assert_eq!(send(3.15, &pull(90.)), (0, 10));
        assert_eq!(send(3.2, &release), (0, 10));
        assert_eq!(send(3.3, &pull(110.)), (0, 10));
        assert_eq!(send(4., &press(30., 3, false)), (0, 31));
        assert_eq!(send(4.1, &pull(50.)), (0, 31));
        assert_eq!(send(4.2, &release), (0, 31));
        assert_eq!(send(5., &press(30., 4, true)), (0, 31));
        assert!(crate::free(id));
    }

    #[test]
    fn replacing_a_pressed_branch_does_not_transfer_the_release() {
        use Input::{Bool, Int, Null};
        use loom_runtime::{model::SlotId, session::Event};
        let id = open(r#"state live = true
            if live { Rect().frame(width: 100, height: 50).onTap { emit("chosen") } }
            else { Rect().frame(width: 100, height: 50).onTap { emit("other") } }"#);
        let press = [Int(0), Int(100), Int(50), Int(1)];
        let release = [Int(1), Int(100), Int(50), Null, Bool(false)];
        asked(id, &press);
        {
            let handle = find::<PageHandle>(id).unwrap();
            let mut page = handle.lock().unwrap();
            let live = page.as_mut().unwrap();
            live.page.with_session(|s| s.step(&[Event::Set(SlotId(0), Bool(false))])).unwrap();
            perform(live, live.surface, &[], &[], Output::Advance).unwrap();
        }
        asked(id, &release);
        crate::with_page_snapshot(id, |s| assert!(s.session.effects().is_empty())).unwrap();
        asked(id, &press);
        asked(id, &release);
        crate::with_page_snapshot(id, |s| assert_eq!(s.session.effects().len(), 1)).unwrap();
        assert!(crate::free(id));
    }

    #[test]
    fn a_menu_pick_can_only_anchor_its_own_occurrence_during_release() {
        use Input::{Bool, Int, Null, Text};
        let id = open(r#"VStack(spacing: 0) {
            Rect().frame(width: 200, height: 50).onTap { emit("pick", 0) }.id("first")
            Rect().frame(width: 200, height: 50).onTap { emit("pick", 1) }.id("second")
        }"#);
        let revision = crate::with_page_snapshot(id, |s| s.revision).unwrap();
        assert!(super::super::page_presented(id, revision));
        let anchor = |name, action| super::super::queries::query(id, &[Text("popoverAnchor"), Text(name), Null, Int(0), action]);
        assert!(anchor("first", Null).is_some());
        asked(id, &[Int(0), Int(100), Int(75), Int(1)]);
        asked(id, &[Int(1), Int(100), Int(75), Null, Bool(false)]);
        assert!(anchor("second", Bool(true)).is_some());
        assert!(anchor("first", Bool(true)).is_none());
        asked(id, &[Int(7)]);
        assert!(anchor("second", Bool(true)).is_none());
        assert!(crate::free(id));
    }

    #[test]
    fn sticker_popover_uses_the_pressed_occurrence_among_repeated_names() {
        use Input::{Bool, Int, Null, Text};
        let id = open(r#"VStack(spacing: 0) {
            for row in [0, 1] key row {
                ZStack {
                    Rect().frame(width: 12, height: 12).id("sticker")
                }.frame(width: 200, height: 50).id("sticker").onTap { emit("pick", row) }
            }
        }"#);
        let revision = crate::with_page_snapshot(id, |s| s.revision).unwrap();
        assert!(super::super::page_presented(id, revision));
        let anchor = |scope| super::super::queries::query(id, &[Text("popoverAnchor"), Text("sticker"), Null, Int(0), scope]);
        assert!(anchor(Null).is_none());
        asked(id, &[Int(0), Int(10), Int(75), Int(1)]);
        asked(id, &[Int(1), Int(10), Int(75), Null, Bool(false)]);
        let held = anchor(Bool(true)).expect("the pressed sticker owns the popover");
        assert_eq!(anchor(Text("opening")).as_ref(), Some(&held));
        assert_eq!(f64::from_le_bytes(held[24..32].try_into().unwrap()), 50.);
        asked(id, &[Int(7)]);
        assert!(anchor(Text("opening")).is_none());
        assert!(crate::free(id));
    }

    #[test]
    fn a_readers_press_opens_a_menu_at_the_pressed_button_as_a_click_does() {
        use Input::{Bool, Double, Int, Null, Text};
        for press in [".onTap", ".onAccessibilityPress"] {
            let id = hosted(&format!(r#"state open = false
                VStack(spacing: 0) {{
                    Rect().frame(width: 200, height: 50).accessibility("Compose", role: "button"){press} {{ open = true; emit("menu") }}.id("compose")
                    Rect().frame(width: 200, height: 50).id("other")
                }}"#));
            let revision = crate::with_page_snapshot(id, |s| s.revision).unwrap();
            assert!(super::super::page_presented(id, revision));
            let anchor = |name, scope| super::super::queries::query(id, &[Text("popoverAnchor"), Text(name), Null, Int(0), scope]);
            let shown = anchor("compose", Null).unwrap();
            let rows = told(id, false).unwrap();
            let identity = rows[0][0].strip_prefix("Int(").unwrap().strip_suffix(')').unwrap().parse().unwrap();
            let data = written(&[Int(identity), Bool(false), Int(0), Null, Text(""), Int(0), Int(0), Int(200), Int(100), Double(0.)]);
            let answer = accessibility_action(id, revision, 0, 14, Some(&[b"LPI1", data.as_slice()].concat()));
            assert_eq!(answer.state, crate::DONE);
            let bytes = find::<Vec<u8>>(answer.id).unwrap();
            assert!(bytes.windows(9).any(|w| w == b"\x83\x04\0\0\0menu"), "{press}");
            assert!(crate::free(answer.id));
            assert_ne!(crate::with_page_snapshot(id, |s| s.revision).unwrap(), revision);
            assert!(anchor("compose", Null).is_none());
            assert_eq!(anchor("compose", Text("opening")).unwrap(), shown);
            assert!(anchor("other", Bool(true)).is_none());
            assert!(crate::free(id));
        }
    }

    #[test]
    fn a_menu_pick_anchors_the_named_row_around_the_pressed_button() {
        use Input::{Bool, Int, Null, Text};
        let id = open(r#"VStack(spacing: 0) {
            for i in range(0, 2) key i {
                if i >= 0 {
                    VStack(spacing: 0) { Rect().frame(width: 190, height: 40).onTap { emit("pick", i) } }.padding(5).id("menu." + str(i))
                }
            }
        }"#);
        let revision = crate::with_page_snapshot(id, |s| s.revision).unwrap();
        assert!(super::super::page_presented(id, revision));
        let anchor = |name, action| super::super::queries::query(id, &[Text("popoverAnchor"), Text(name), Null, Int(0), action]);
        let row = anchor("menu.1", Null).unwrap();
        asked(id, &[Int(0), Int(100), Int(75), Int(1)]);
        asked(id, &[Int(1), Int(100), Int(75), Null, Bool(false)]);
        assert!(anchor("menu.1", Bool(true)).unwrap().ends_with(&row[row.len() - 32..]));
        assert!(anchor("menu.0", Bool(true)).is_none());
        assert!(crate::free(id));
    }

    #[test]
    fn busy_release_does_not_replay_the_press() {
        use Input::{Bool, Int, List, Null};
        let id = open(r#"Rect().frame(width: 200, height: 100).onTap { emit("tap") }"#);
        let handle = find::<PageHandle>(id).unwrap();
        asked(id, &[Int(0), Int(30), Int(20), Int(1)]);
        let release = [Int(1), Int(30), Int(20), Null, Bool(false)];
        {
            let _guard = handle.lock().unwrap();
            let surface = [200, 100, 0, 1, 1, 0, 1, 1].map(Int);
            let data = written(&[List(&surface), List(&[]), List(&[Int(0); 3]), List(&[List(&release)])]);
            let answer = dispatch(id, Some(&[b"LPI1", &data[..]].concat()));
            assert_eq!(answer.reason, super::super::Reason::Busy as u32);
        }
        asked(id, &release);
        crate::with_page_snapshot(id, |s| assert_eq!(s.session.effects().len(), 1)).unwrap();
        asked(id, &release);
        crate::with_page_snapshot(id, |s| assert!(s.session.effects().is_empty())).unwrap();
        assert!(crate::free(id));
    }

    #[test]
    fn selectable_text_keeps_the_press_from_its_parent() {
        use Input::{Bool, Int, Null};
        for (target, expected) in [("", 0), (r#".onTap { emit("text") }"#, 1)] {
            let doc = test_document(&format!(r#"HStack {{ Text("Read").selectable(){target} }}
                .frame(width: 200, height: 100).tapOnPress().onTap {{ emit("row") }}"#));
            let id = super::super::host::tests::hosted_document(&doc, 1);
            asked(id, &[Int(0), Int(100), Int(50), Int(1)]);
            crate::with_page_snapshot(id, |s| assert!(s.session.effects().is_empty())).unwrap();
            asked(id, &[Int(1), Int(100), Int(50), Null, Bool(false)]);
            crate::with_page_snapshot(id, |s| assert_eq!(s.session.effects().len(), expected)).unwrap();
            assert!(crate::free(id));
        }
    }

    #[test]
    fn direct_input_is_scoped_to_the_activation() {
        use Input::{Bool, Int, Null, Text};
        let id = open(r#"
            Rect().frame(width: 200, height: 100)
                .onHover { emit("hover") }
                .onTap { emit("tap") }
        "#);
        let check = |event: &[Input<'_>], expected: Option<(&str, u8)>| {
            asked(id, event);
            crate::with_page_snapshot(id, |snap| {
                let mut w = frame::Writer(Vec::new());
                frame::effects(&mut w, snap.session, true).unwrap();
                let mut bytes = w.0.as_slice();
                assert_eq!(count(&mut bytes), usize::from(expected.is_some()), "{event:?}");
                if let Some((name, tag)) = expected {
                    assert_eq!(bytes.split_off_first(), Some(&tag), "{event:?}");
                    assert_eq!(text(&mut bytes), name);
                    assert_eq!(count(&mut bytes), 0);
                }
                assert!(bytes.is_empty());
            }).unwrap();
        };
        check(&[Int(2), Int(10), Int(10), Null, Bool(false)], Some(("hover", 3)));
        check(&[Int(0), Int(10), Int(10), Int(1)], None);
        check(&[Int(1), Int(10), Int(10), Null, Bool(false)], Some(("tap", 131)));
        check(&[Int(5), Bool(true)], None);
        for key in ["return", "space"] {
            check(&[Int(4), Text(key), Bool(false)], Some(("tap", 131)));
            check(&[Int(4), Text(key), Bool(true)], Some(("tap", 3)));
        }
        assert!(crate::free(id));
    }

    #[test]
    fn a_second_click_is_direct_input_unless_its_press_was_cancelled() {
        use Input::{Bool, Int, Null};
        let id = open(r#"Rect().frame(width: 200, height: 100).onTap { emit("tap") }.onDoubleTap { emit("double") }"#);
        for (cancelled, clicks, expected) in [(false, 2, &["double", "tap"][..]), (false, 3, &["tap"]), (true, 2, &[])] {
            asked(id, &[Int(0), Int(10), Int(10), Int(clicks)]);
            asked(id, &[Int(1), Int(10), Int(10), Null, Bool(cancelled), Int(clicks)]);
            crate::with_page_snapshot(id, |snap| {
                let mut w = frame::Writer(Vec::new());
                frame::effects(&mut w, snap.session, true).unwrap();
                let mut bytes = w.0.as_slice();
                assert_eq!(count(&mut bytes), expected.len(), "{cancelled} {clicks}");
                for name in expected {
                    assert_eq!(bytes.split_off_first(), Some(&131), "{name}");
                    assert_eq!(text(&mut bytes), *name);
                    assert_eq!(count(&mut bytes), 0);
                }
            }).unwrap();
        }
        assert!(crate::free(id));
    }

    #[test]
    fn a_held_body_takes_the_second_click() {
        use Input::{Bool, Double, Int, Null, Text};
        let id = open(r#"state log = ""
        Physics(gravity: [0, 0]) { Rect().frame(width: 40, height: 40).body(drag: true) }
            .frame(width: 200, height: 100).onDoubleTap { log = log + "double" }"#);
        for (held, expected) in [(true, ""), (false, "double")] {
            let body = |phase| crate::page::queries::query(id, &[Text("physicsPointer"), Int(phase), Double(10.), Double(10.)]);
            asked(id, &[Int(0), Int(10), Int(10), Int(2)]);
            assert!(!held || body(4).is_some());
            asked(id, &[Int(1), Int(10), Int(10), Null, Bool(false), Int(2)]);
            assert_eq!(body(6).is_some(), held);
            crate::with_page_snapshot(id, |s| assert_eq!(s.session.values().text(s.session.state()[0]).unwrap(), expected)).unwrap();
        }
        assert!(crate::free(id));
    }

    #[test]
    fn focused_key_requires_a_live_enabled_occurrence() {
        use Input::{Bool, Int, Null, Text};
        let id = open(r#"
            state seen = ""
            VStack {
                for i in range(2) key i {
                    Rect().frame(width: 80, height: 30).disabled(i == 0).id("same").onTap { seen = seen + "x" }
                }
            }
        "#);
        let next = super::super::queries::query(id, &[Text("tabStop"), Bool(true), Null]).unwrap();
        let identity = i64::from_le_bytes(next[12..20].try_into().unwrap());
        let key = |target, name, repeats| {
            let bytes = written(&[Text("focusKey"), Int(target), Text(name), Bool(repeats)]);
            dispatch(id, Some(&[b"LPS1LPI1", &bytes[..]].concat())).state
        };
        assert_ne!(key(identity ^ 1, "return", false), crate::DONE);
        assert_eq!(key(identity, "up", false), crate::DONE);
        assert_eq!(key(identity, "return", false), crate::DONE);
        assert_eq!(key(identity, "return", true), crate::DONE);
        crate::with_page_snapshot(id, |snap| {
            assert_eq!(snap.session.values().text(snap.session.state()[0]).unwrap(), "xx");
        }).unwrap();
        assert!(crate::free(id));
    }

    #[test]
    fn keyboard_taps_report_the_center_of_the_focused_view() {
        let id = open(
            r#"
            state point = []
            ZStack { Rect().frame(width: 80, height: 30).offset(x: 12, y: -7).onTap { point = [x, y, rootX, rootY, modifiers] } }
        "#,
        );
        for event in [
            [Input::Int(5), Input::Bool(true)],
            [Input::Int(4), Input::Text("space")],
        ] {
            let surface = [200, 100, 0, 1, 1, 4, 1, 1].map(Input::Int);
            let mut packet = b"LPI1\x06\x04\0\0\0".to_vec();
            packet.extend(written(&surface));
            packet.extend(written(&[]));
            packet.extend(written(&[
                Input::Int(9),
                Input::Int(6),
                Input::Int(SHIFT.into()),
            ]));
            packet.extend(b"\x06\x01\0\0\0");
            packet.extend(written(&event));
            let answer = dispatch(id, Some(&packet));
            assert_eq!(answer.state, crate::DONE);
            assert!(crate::free(answer.id));
        }
        crate::with_page_snapshot(id, |s| {
            assert_eq!(
                s.session.values().text(s.session.state()[0]).unwrap(),
                "[40, 15, 112, 43, []]"
            );
        })
        .unwrap();
        assert!(crate::free(id));
    }

    fn count(data: &mut &[u8]) -> usize {
        u32::from_le_bytes(*data.split_off(..4).unwrap().first_chunk().unwrap()) as usize
    }

    fn text(data: &mut &[u8]) -> String {
        let length = count(data);
        String::from_utf8(data.split_off(..length).unwrap().to_vec()).unwrap()
    }

    fn value(data: &mut &[u8]) -> String {
        match data.split_off_first().unwrap() {
            0 => "none".to_owned(),
            kind @ (1 | 2) => (*kind == 2).to_string(),
            3 => i64::from_le_bytes(*data.split_off(..8).unwrap().first_chunk().unwrap()).to_string(),
            4 => f64::from_le_bytes(*data.split_off(..8).unwrap().first_chunk().unwrap()).to_string(),
            5 => text(data),
            7 => (0..count(data)).map(|_| [text(data), value(data)].join("=")).collect::<Vec<_>>().join(" "),
            other => panic!("{other}"),
        }
    }

    fn asked(id: u64, event: &[Input<'_>]) -> Vec<u8> {
        let surface = [200, 100, 0, 1, 1, 0, 1, 1].map(Input::Int);
        let packet = [Input::List(&surface), Input::List(&[]), Input::List(&[Input::Int(0); 3]), Input::List(&[Input::List(event)])];
        let answer = dispatch(id, Some(&[b"LPI1", &written(&packet)[..]].concat()));
        assert_eq!(answer.state, crate::DONE, "{event:?}");
        let data = find::<Vec<u8>>(answer.id).unwrap().to_vec();
        assert!(crate::free(answer.id));
        data
    }

    fn told_things(data: &[u8]) -> String {
        let (flags, mut rest) = (data[4], &data[5..]);
        let mut told = Vec::new();
        if flags & 2 != 0 {
            told.push(format!("copied {}", text(&mut rest)));
        }
        if flags & 32 != 0 {
            for _ in 0..count(&mut rest) {
                let (place, kind) = (count(&mut rest), *rest.split_off_first().unwrap());
                told.push(format!("{place} {kind} {}", value(&mut rest)));
            }
        }
        told.join(", ")
    }

    #[test]
    fn hosted_typing_and_paste_undo_in_the_same_groups_as_swift() {
        replay_typing(
            include_str!("../../../../Tests/Fixtures/events/typing-undo.json"),
            include_str!("../../../../Tests/Fixtures/events/typing-undo.txt"),
            &[18, 11],
        );
    }

    #[test]
    fn hosted_word_keys_follow_the_swift_selection_and_undo_history() {
        replay_typing(
            include_str!("../../../../Tests/Fixtures/events/typing-words.json"),
            include_str!("../../../../Tests/Fixtures/events/typing-words.txt"),
            &[11, 10, 6, 6],
        );
    }

    fn replay_typing(fixture: &str, recording: &str, expected: &[usize]) {
        use Input::{Int, Null, Text};
        use loom_compiler::json::parse;
        use loom_runtime::controls::keyboard::{COMMAND, CONTROL};

        install_field_host();
        let fixture = parse(fixture).unwrap();
        let page = fixture.as_record().unwrap().get("page").unwrap().as_record().unwrap();
        let lines = page.get("loom").unwrap().as_list().unwrap();
        let source = lines.iter().map(|v| v.as_str().unwrap()).collect::<Vec<_>>().join("\n");
        let document = test_document(&source);
        let mut counts = Vec::new();
        for sequence in recording.split("== ").skip(1) {
            let id = crate::page::host::tests::hosted_surface(&document, 0, 0);
            let mut steps = 0;
            let mut identity = None;
            let mut word = String::new();
            let mut selection = [0, 0];
            let mut undo = 0;
            for block in sequence.split("\n> ").skip(1) {
                let mut lines = block.trim_end().lines();
                let step = lines.next().unwrap();
                let value = parse(step).unwrap();
                let event = value.as_record().unwrap();
                let string = |key| event.get(key).unwrap().as_str().unwrap();
                match string("kind") {
                    "open" => continue,
                    "set" => {
                        assert_eq!(string("state"), "name");
                        update_first_slot(id, Text(string("to")));
                        continue;
                    }
                    "focus" => {
                        asked(id, &[Int(16), Text(string("id")), Int(0)]);
                        asked(id, &[Int(19)]);
                    }
                    "type" => {
                        for letter in loom_strings::characters(string("text")) {
                            asked(id, &[Int(12), Text(letter)]);
                        }
                    }
                    "paste" => {
                        asked(id, &[Int(13), Text(string("text"))]);
                    }
                    "key" => {
                        let key = string("key");
                        let mut flags = 0;
                        if let Some(modifiers) = event.get("modifiers") {
                            for held in modifiers.as_list().unwrap() {
                                flags |= match held.as_str().unwrap() {
                                    "ctrl" => COMMAND | CONTROL,
                                    "shift" => SHIFT,
                                    _ => panic!("{step}"),
                                };
                            }
                        }
                        let letter = if loom_strings::character_length(key) == 1 { Text(key) } else { Null };
                        asked(id, &[Int(11), Text(key), letter, Int(flags.into())]);
                    }
                    _ => panic!("{step}"),
                }
                for line in lines {
                    if let Some(s) = line.strip_prefix("  text ") {
                        word = parse(s).unwrap().as_str().unwrap().to_owned();
                    } else if let Some(s) = line.strip_prefix("  selection ") {
                        let (a, b) = s.split_once(' ').unwrap();
                        selection = [a.parse().unwrap(), b.parse().unwrap()];
                    } else if let Some(s) = line.strip_prefix("  undo ") {
                        undo = s.parse().unwrap();
                    }
                }
                let field = asked(id, &[Int(17)]);
                let reply = field.strip_prefix(b"LPU1").unwrap();
                let (found, mut data) = reply.split_at(8);
                assert_eq!(identity.get_or_insert_with(|| found.to_vec()), found, "{step}");
                let shown = text(&mut data);
                let [_, anchor, caret, _, _, depth] = [(); 6].map(|_| count(&mut data));
                assert_eq!((&shown, [anchor, caret], depth), (&word, selection, undo), "{step}");
                steps += 1;
            }
            assert!(crate::free(id));
            counts.push(steps);
        }
        assert_eq!(counts, expected);
    }

    #[test]
    fn backspace_can_refill_a_masked_field_without_exposing_its_text() {
        let id = open(r#"state pin = ""
            TextField("Password", text: $pin).secure().onRemove { pin = "R" }"#);
        type_field(id, Typed::Focus(Some(0), None));
        let answer = asked(id, &[Input::Int(11), Input::Text("backspace"), Input::Null, Input::Int(0)]);
        assert_eq!(told_things(&answer), "0 4 none");
        type_field(id, Typed::Text("z"));
        crate::with_page_snapshot(id, |s| {
            assert_eq!(s.session.values().text(s.session.state()[0]).unwrap(), "Rz");
            assert_eq!(s.layout.active_field(0).unwrap().edit.text(), "••");
        }).unwrap();
        assert!(crate::free(id));
    }

    #[test]
    fn only_backspace_in_an_empty_field_calls_its_remove_action() {
        use Input::{Int, Null, Text};
        let id = open(r#"
            state note = "x"
            VStack(spacing: 0) {
                TextField("First").frame(height: 40).onRemove { note = "wrong" }
                TextField("Second", text: $note).frame(height: 40).onRemove { if id == nil { note = "removed" } }
            }
        "#);
        let key = |name| told_things(&asked(id, &[Int(11), Text(name), Null, Int(0)]));
        let current = || {
            let handle = find::<PageHandle>(id).unwrap();
            let live = handle.lock().unwrap();
            live.as_ref().unwrap().page.field_edit().unwrap().text().to_owned()
        };
        type_field(id, Typed::Focus(Some(1), None));
        type_field(id, Typed::Select([0, 0]));
        assert_eq!(key("backspace"), "");
        assert_eq!(current(), "x");
        type_field(id, Typed::Select([1, 1]));
        assert_eq!(key("backspace"), "");
        assert_eq!(current(), "");
        assert_eq!(key("delete"), "");
        assert_eq!(key("backspace"), "0 4 none");
        assert_eq!(current(), "removed");
        type_field(id, Typed::Text("!"));
        assert_eq!(current(), "removed!");
        assert!(crate::free(id));
    }

    #[test]
    fn the_window_reads_the_swift_selection_and_clipboard_during_composition() {
        replay_composition(include_str!("../../../runtime/tests/fixtures/composition-clipboard.txt"), 25);
    }

    #[test]
    fn the_window_reads_the_caret_after_up_and_down_during_composition() {
        replay_composition(include_str!("../../../runtime/tests/fixtures/composition-arrows.txt"), 18);
    }

    fn replay_composition(recording: &str, expected_steps: usize) {
        use Input::{Int, Text};
        use loom_runtime::controls::keyboard::{COMMAND, CONTROL};

        install_field_host();
        let mut steps = 0;
        for sequence in recording.replace("\r\n", "\n").trim().split("\n\n") {
            let id = open("state word = \"\"\nTextField(\"Word\", text: $word)");
            assert_eq!(asked(id, &[Int(16), Int(0)])[4] & 1, 1);
            let initial = asked(id, &[Int(17)]);
            let key = |name, flags: u32| asked(id, &[Int(11), Text(name), Text(name), Int(flags.into())]);
            let command = COMMAND | CONTROL;
            for line in sequence.lines() {
                let (step, expected) = line.split_once(" | ").unwrap();
                let reply = match step.split_whitespace().collect::<Vec<_>>().as_slice() {
                    ["mark", word, start, end] => asked(id, &[Int(14), Text(word), Int(start.parse().unwrap()), Int(end.parse().unwrap())]),
                    ["type", word] => asked(id, &[Int(12), Text(word)]),
                    ["unmark"] => asked(id, &[Int(15)]),
                    ["up" | "down"] => asked(id, &[Int(11), Text(step), Input::Null, Int(0)]),
                    ["copy"] => key("c", command),
                    ["cut"] => key("x", command),
                    ["undo"] => key("z", command),
                    ["redo"] => key("z", command | SHIFT),
                    _ => panic!("{step}"),
                };
                let mut payload = reply.strip_prefix(b"LPU1").unwrap();
                let flags = *payload.split_off_first().unwrap();
                assert_eq!(flags & 1, 1, "{step}");
                let copied = if flags & 2 != 0 { text(&mut payload) } else { "-".into() };

                let field = asked(id, &[Int(17)]);
                assert_eq!(&field[..12], &initial[..12], "field identity after {step}");
                let mut data = &field[12..];
                let word = text(&mut data);
                let word = if word.is_empty() { "-" } else { word.as_str() };
                let [secret, anchor, caret, from, to, undo] = [(); 6].map(|_| count(&mut data));
                assert_eq!(secret, 0);
                let caret_frame = data;
                assert_eq!(caret_frame.len(), 32);
                let marked = if [from, to] == [u32::MAX as usize; 2] { "-".into() } else { format!("{from}..{to}") };
                let (expected, _) = expected.rsplit_once(" | ").unwrap();
                assert_eq!(format!("{copied} | {word} | {anchor}..{caret} | {marked} | {undo}"), expected, "{step}");
                steps += 1;
            }
            assert!(crate::free(id));
        }
        assert_eq!(steps, expected_steps);
    }

    #[test]
    fn a_text_without_a_binding_goes_to_the_host_and_comes_back() {
        use loom_runtime::layout::tree::Kind;
        let id = open(
            "state on = true
            state bound = \"\"
            VStack(spacing: 0, alignment: .leading) {
                TextField(\"Name\").frame(width: 100, height: 20).id(\"name\")
                TextField(\"Bound\", text: $bound).frame(width: 100, height: 20).id(\"bound\")
                TextField(\"Nameless\").frame(width: 100, height: 20)
                SearchField(\"Find\").frame(width: 100, height: 20)
                if on { SearchField(\"Late\").frame(width: 100, height: 20).id(\"late\") }
                TextField(\"Word\").secretField(\"word\").frame(width: 100, height: 20).id(\"secret\")
            }",
        );
        let surface = [200, 120, 0, 1, 1, 0, 1, 1].map(Input::Int);
        let send = |event: &[Input<'_>]| {
            let packet = [Input::List(&surface), Input::List(&[]), Input::List(&[Input::Int(0); 3]), Input::List(&[Input::List(event)])];
            let answer = dispatch(id, Some(&[b"LPI1", &written(&packet)[..]].concat()));
            assert_eq!(answer.state, crate::DONE, "{event:?}");
            let data = find::<Vec<u8>>(answer.id).unwrap().to_vec();
            assert!(crate::free(answer.id));
            let mut rest = &data[5..];
            match data[4] & (4 | 128) {
                0 => None,
                4 => Some((count(&mut rest).to_string(), text(&mut rest))),
                _ => Some((text(&mut rest), text(&mut rest))),
            }
        };
        let type_at = |y, letters| {
            send(&[Input::Int(16), Input::Null, Input::Double(30.), Input::Double(y), Input::Int(1), Input::Bool(false)]);
            send(&[Input::Int(12), Input::Text(letters)])
        };
        let shown = || {
            crate::with_page_snapshot(id, |s| {
                let fields = s.session.instances().iter().enumerate().filter(|(_, item)| [Kind::TextField, Kind::SearchField].map(|kind| kind as u8).contains(&item.kind));
                fields.map(|(at, _)| s.layout.content(s.session, at as u32).unwrap().0).collect::<Vec<_>>()
            })
            .unwrap()
        };
        let give = |drafts: &[Input<'_>]| assert!(crate::page::queries::query(id, &[Input::Text("drafts"), Input::List(drafts)]).is_some());
        let pair = |name, text| [Input::Text(name), Input::Text(text)];

        assert_eq!(type_at(10., "Ann"), Some(("name".into(), "Ann".into())));
        assert_eq!(type_at(30., "Bob"), Some(("1".into(), "Bob".into())));
        assert_eq!(type_at(50., "Eve"), None);
        assert_eq!(shown(), ["Ann", "Bob", "Eve", "", "", ""]);

        let way = crate::with_page_snapshot(id, |s| {
            let items = s.session.instances();
            let search = items.iter().find(|item| item.kind == Kind::SearchField as u8).unwrap();
            let root = &items[search.parent.unwrap() as usize];
            [root, search].iter().flat_map(|item| [Input::Int(item.node.0.into()), Input::Int(0), Input::Null]).collect::<Vec<_>>()
        })
        .unwrap();
        let found = [Input::List(&way), Input::Text("found")];
        give(&[Input::List(&pair("name", "Annie")), Input::List(&pair("late", "tea")), Input::List(&pair("bound", "no")), Input::List(&pair("secret", "no")), Input::List(&found)]);
        assert_eq!(shown(), ["Annie", "Bob", "Eve", "found", "tea", ""]);
        give(&[Input::List(&pair("name", ""))]);
        assert_eq!(shown(), ["", "Bob", "Eve", "", "tea", ""]);
        assert!(crate::free(id));
    }

    #[test]
    fn a_time_picker_keeps_its_first_digit_when_a_view_comes_above_it() {
        let source = |handler| {
            format!(
                "state time = [\"hours\": 1, \"minutes\": 5]
                VStack(spacing: 0, alignment: .leading) {{
                    if time.hours > 1 {{ TimePicker(time: [\"hours\": 1, \"minutes\": 2]).frame(height: 30) }}
                    TimePicker(time: time).frame(height: 30){handler}
                }}"
            )
        };
        let surface = [200, 100, 0, 1, 1, 0, 1, 1].map(Input::Int);
        let through_session = hosted(&source(".onChange { time = newValue }"));
        for id in [open(&source(".onChange { time = newValue }")), hosted(&source(".onChange { }")), through_session] {
            let send = |event: &[Input<'_>]| {
                let packet = [Input::List(&surface), Input::List(&[]), Input::List(&[Input::Int(0); 3]), Input::List(&[Input::List(event)])];
                let answer = dispatch(id, Some(&[b"LPI1", &written(&packet)[..]].concat()));
                assert_eq!(answer.state, crate::DONE);
                let data = find::<Vec<u8>>(answer.id).unwrap().to_vec();
                assert!(crate::free(answer.id));
                data
            };
            let typed = |text| told_things(&send(&[Input::Int(12), Input::Text(text)]));
            send(&[Input::Int(16), Input::Int(0)]);
            assert_eq!(typed("2"), "0 0 hours=2 minutes=5 seconds=none");
            let mut packet = frame::Writer(b"LPI1\x06\x04\0\0\0".to_vec());
            let time = Input::Record(&[("hours", Input::Int(2)), ("minutes", Input::Int(5))]);
            let set = [Input::List(&[Input::Int(0), Input::Int(0), time])];
            let edits = if id == through_session {
                let handle = find::<PageHandle>(id).unwrap();
                let mut guard = handle.lock().unwrap();
                let page = &mut guard.as_mut().unwrap().page;
                let event = loom_runtime::session::Event::Set(loom_runtime::model::SlotId(0), time);
                page.with_session(|s| s.step(&[event])).unwrap();
                &[][..]
            } else {
                &set[..]
            };
            for part in [Input::List(&surface), Input::List(&[]), Input::List(edits), Input::List(&[])] {
                library::input(&mut packet, part).unwrap();
            }
            assert_eq!(crate::page::step(id, Some(&packet.0), Output::Advance).state, crate::DONE);
            assert_eq!(typed("3"), "1 0 hours=23 minutes=5 seconds=none");
            assert!(crate::free(id));
        }
    }

    #[test]
    fn a_key_entry_reports_its_text_separately_from_its_spoken_description() {
        let id = hosted(r#"VStack {
            KeyEntry(text: "Ann", selection: [0, 0]).accessibility("Name", value: "typed")
            KeyEntry(text: "Bob", selection: [0, 0]).accessibility("Name", value: "", help: "Type it")
            KeyEntry(text: "hidden", selection: [0, 0]).secure().accessibility("Code", value: "private")
            KeyEntry(text: "hidden", selection: [0, 0]).accessibility(role: "sensitive")
        }"#);
        let rows = told(id, false).unwrap();
        assert!(crate::free(id));
        assert_eq!(rows.len(), 3);
        for (row, (text, help)) in rows.iter().zip([("Ann", "typed"), ("Bob", "Type it"), ("", "")]) {
            assert_eq!(row[2], format!("{:?}", Input::Int(10)));
            assert_eq!(row[13], format!("{:?}", Input::Text(text)));
            assert_eq!(row[14], format!("{:?}", Input::Text(help)));
        }
    }

    #[test]
    fn a_key_entry_tells_its_document_what_was_done() {
        let id = open(
            "state on = true
            VStack(spacing: 0, alignment: .leading) {
                TextField(\"Name\").frame(width: 100, height: 20)
                KeyEntry(text: \"12.5\", selection: [1, 3]).frame(width: 100, height: 20).onChange { }
                KeyEntry(text: \"\", selection: [0, 0]).disabled(on).frame(width: 100, height: 20).onChange { }
            }",
        );
        let ask = |event: &[Input<'_>]| asked(id, event);
        let send = |event: &[Input<'_>]| told_things(&ask(event));
        let key = |code, letter, flags: u32| send(&[Input::Int(11), Input::Int(code), letter, Input::Int(flags.into())]);
        let press = |y, clicks| send(&[Input::Int(16), Input::Null, Input::Double(30.), Input::Double(y), Input::Int(clicks), Input::Bool(false)]);
        let drag = |x, shift| send(&[Input::Int(21), Input::Double(x), Input::Double(55.), Input::Bool(shift)]);
        let command = |name, shift| format!("0 0 kind=command name={name} shift={shift}");
        let focus = |place, on| format!("{place} 2 kind=focus focused={on}");
        let point = |kind, x, clicks, shift, was| format!("0 0 kind={kind} x={x} y=15 clicks={clicks} shift={shift} wasFocused={was}");

        assert_eq!(press(55., 1), [focus(0, true), point("click", 30, 1, false, false)].join(", "));
        assert_eq!(ask(&[Input::Int(17)])[12..], [0f64, 40., 100., 20.].map(f64::to_le_bytes).concat());
        assert_eq!(press(55., 2), point("click", 30, 2, false, true));
        assert_eq!(drag(80., true), point("drag", 80, 2, true, true));
        for (code, name) in [(51, "deleteBackward"), (117, "deleteForward"), (123, "left"), (124, "right"), (126, "home"), (125, "end"), (115, "home"), (119, "end")] {
            assert_eq!(key(code, Input::Null, 0), command(name, false));
        }
        for (code, name, shift) in [(51, "deleteToStart", false), (117, "deleteToEnd", false), (123, "home", true), (124, "end", true)] {
            assert_eq!(key(code, Input::Null, (1 << 20) | SHIFT), command(name, shift));
        }
        assert_eq!(key(0, Input::Text("a"), 1 << 20), command("selectAll", false));
        assert_eq!(key(8, Input::Text("c"), 1 << 20), "copied 2.");
        assert_eq!(key(7, Input::Text("x"), 1 << 20), format!("copied 2., {}", command("cut", false)));
        assert_eq!(key(6, Input::Text("z"), 1 << 20), "");
        assert_eq!(send(&[Input::Int(12), Input::Text("7")]), "0 0 kind=insert text=7");
        assert_eq!(send(&[Input::Int(12), Input::Text("")]), "");
        assert_eq!(send(&[Input::Int(13), Input::Text("40 000")]), "0 0 kind=paste text=40 000");
        assert_eq!(key(36, Input::Null, 0), "0 1 12.5");
        ask(&[Input::Int(5), Input::Bool(true)]);
        assert_eq!(send(&[Input::Int(15)]), focus(0, false));
        assert_eq!(send(&[Input::Int(12), Input::Text("7")]), "");
        assert_eq!(press(55., 1), [focus(0, true), point("click", 30, 1, false, false)].join(", "));
        assert_eq!(key(53, Input::Null, 0), focus(0, false));
        assert_eq!(press(65., 1), focus(1, true));
        assert_eq!(send(&[Input::Int(12), Input::Text("7")]), "");
        assert_eq!(press(25., 1), focus(1, false));
        assert!(crate::free(id));
    }

    fn field_list() -> u64 {
        install_field_host();
        test_page(r#"
            state items = map(range(0, 60), row => ["id": row])
            state short = false
            ScrollView {
                List {
                    for item in filter(items, item => !short || item.id != 2) key item.id {
                        HStack(spacing: 8) {
                            Rect().frame(width: 60)
                            TextField("Hint \(item.id)").id("f\(item.id)").frame(width: 120)
                            if item.id == 3 {
                                Rect().frame(width: 40, height: 20).takesFocus(false).onTap { emit("bold", item.id) }
                                Rect().frame(width: 40, height: 20).onTap { emit("send", item.id) }
                            }
                        }.frame(height: 40)
                    }
                }
            }.fillWidth().fillHeight()
        "#)
    }

    fn field_list_input(id: u64, x: f64, y: f64, events: &[Input<'_>]) -> Option<std::sync::Arc<Vec<u8>>> {
        use Input::{Int, Null};

        let surface = [Int(320), Int(240), Int(0), Int(1), Int(1), Int(8), Null, Int(1)];
        hosted_input(id, &surface, x, y, events)
    }

    fn hosted_input(id: u64, surface: &[Input<'_>], x: f64, y: f64, events: &[Input<'_>]) -> Option<std::sync::Arc<Vec<u8>>> {
        use Input::{Double, Int, List};

        let packet = [List(surface), List(&[]), List(&[Double(x), Double(y), Int(0)]), List(events)];
        let answer = dispatch(id, Some(&[b"LPI1", &written(&packet)[..]].concat()));
        if answer.state == crate::REFUSED {
            return None;
        }
        assert_eq!(answer.state, crate::DONE, "{events:?}");
        let data = find::<Vec<u8>>(answer.id).unwrap();
        assert!(crate::free(answer.id));
        Some(data)
    }

    fn click_row(id: u64, y: f64) {
        use Input::{Bool, Double, Int, List, Null};

        let (x, row_y) = (Double(180.), Double(y));
        field_list_input(id, 180., y, &[List(&[Int(0), x, row_y, Int(1)])]).unwrap();
        field_list_input(id, 0., 0., &[List(&[Int(16), Null, x, row_y, Int(1), Bool(false)])]).unwrap();
        field_list_input(id, 180., y, &[List(&[Int(1), x, row_y, Null, Bool(true)])]).unwrap();
    }

    fn type_in_row(id: u64, letters: &str) {
        use Input::{Int, List, Text};

        for letter in loom_strings::characters(letters) {
            assert_eq!(field_list_input(id, 0., 0., &[List(&[Int(12), Text(letter)])]).unwrap()[4] & 1, 1);
        }
    }

    fn check_row(id: u64, name: &str, word: &str, selection: std::ops::Range<usize>) {
        use Input::{Int, List};

        let field = field_list_input(id, 0., 0., &[List(&[Int(17)])]).unwrap();
        let mut data = field.strip_prefix(b"LPU1").unwrap();
        let identity = u64::from_le_bytes(*data.split_off(..8).unwrap().first_chunk().unwrap());
        crate::with_page_snapshot(id, |s| {
            let (at, active) = s.layout.focused_field().unwrap();
            assert_eq!(active.identity.0, identity, "{name}");
            let element = s.layout.element(at as usize).unwrap();
            assert_eq!(s.layout.id(s.session, element), name);
            let frame = s.layout.shifted_frame(element);
            assert!(frame.y >= 0. && frame.y + frame.height <= 240., "{name} {frame:?}");
        }).unwrap();
        assert_eq!(text(&mut data), word, "{name}");
        let [secret, anchor, caret] = [(); 3].map(|_| count(&mut data));
        assert_eq!(secret, 0);
        assert_eq!(anchor..caret, selection, "{name}");
    }

    #[test]
    fn clicks_after_scrolling_reach_the_same_fields_as_in_swift() {
        use Input::{Bool, Double, Int, List, Null};

        let id = field_list();
        let p = Double(100.);
        for (dy, y, name, word) in [(-410., 50., "f11", "ab"), (-1000., 110., "f38", "cd"), (1410., 60., "f1", "e")] {
            let wheel = [Int(3), p, p, Double(0.), Double(dy), Int(0), Int(0), Bool(true), Int(0), Bool(false)];
            let reply = field_list_input(id, 100., 100., &[List(&[Int(9), Bool(false), Bool(false)]), List(&wheel)]).unwrap();
            let mut changes = &reply[5..];
            let looks = count(&mut changes);
            assert!(changes.len() > 5 * looks, "the list did not move by {dy}");
            field_list_input(id, 100., 100., &[List(&[Int(2), p, p, Null, Bool(true)])]).unwrap();
            click_row(id, y);
            check_row(id, name, "", 0..0);
            type_in_row(id, word);
            let end = word.encode_utf16().count();
            check_row(id, name, word, end..end);
        }
        assert!(crate::free(id));
    }

    const FOLLOWED_OFFSET: &str = r#"
        state y = 0
        state taps = ""
        state name = ""
        ScrollView(offset: $y) {
            List(spacing: 0) { for i in range(60) key i { Rect().frame(width: 200, height: 40).onTap { taps += str(i) + " " } } }
        }.frame(width: 200, height: 160).onChange(of: round(y)) { emit("moved", newValue) }.onChange(of: name) { emit("named", oldValue, newValue) }
    "#;

    fn requested(id: u64, command: &[Input<'_>]) -> Vec<u8> {
        let answer = crate::page::step(id, Some(&[b"LPS1LPI1", &written(command)[..]].concat()), Output::Advance);
        assert_eq!(answer.state, crate::DONE, "{command:?}");
        let data = find::<Vec<u8>>(answer.id).unwrap().to_vec();
        assert!(crate::free(answer.id));
        data
    }

    fn slot(id: u64, at: i64) -> String {
        value(&mut &requested(id, &[Input::Text("read"), Input::Int(at)])[..])
    }

    fn says(reply: &[u8], word: &str) -> usize {
        reply.windows(word.len()).filter(|part| *part == word.as_bytes()).count()
    }

    fn small_surface(now: f64) -> [Input<'static>; 8] {
        use Input::{Double, Int, Null};
        [Int(200), Int(160), Double(now), Int(1), Int(1), Int(0), Null, Int(1)]
    }

    fn reported(id: u64, now: f64, events: &[Input<'_>]) -> Vec<u8> {
        use Input::{Bool, Int, List};
        let packet = [List(&small_surface(now)), List(&[]), List(&[Int(100), Int(80), Int(0), Bool(true)]), List(events)];
        let answer = dispatch(id, Some(&[b"LPI1", &written(&packet)[..]].concat()));
        assert_eq!(answer.state, crate::DONE, "{events:?}");
        let data = find::<Vec<u8>>(answer.id).unwrap().to_vec();
        assert!(crate::free(answer.id));
        data
    }

    #[test]
    fn a_shown_rectangle_stops_following_a_name_that_becomes_ambiguous() {
        use Input::{Bool, Double, Int, List, Null, Text};
        let id = hosted(r#"state doubled = false
            VStack(alignment: .leading, spacing: 0) {
                Rect().frame(width: 60, height: 40).id("tab").onTap { doubled = true }.onHover { emit("hover", hovering) }
                if doubled { Rect().frame(width: 20, height: 10).id("tab") }
                Spacer()
            }.fillWidth().fillHeight()"#);
        let rect = || crate::page::queries::query(id, &[Text("rect"), Text("tab"), Bool(false), Null, Double(0.)]);
        let present = || assert!(crate::page_presented(id, crate::with_page_snapshot(id, |s| s.revision).unwrap()));
        reported(id, 1., &[List(&[Int(2), Int(150), Int(20), Null, Bool(false)])]);
        present();
        assert!(rect().is_some());
        reported(id, 2., &[List(&[Int(0), Int(20), Int(20), Int(1)])]);
        reported(id, 2.1, &[List(&[Int(1), Int(20), Int(20), Null, Bool(false)])]);
        present();
        reported(id, 3., &[List(&[Int(2), Int(20), Int(20), Null, Bool(false)])]);
        assert!(rect().is_none());
        assert!(crate::free(id));
    }

    #[test]
    fn a_rect_stays_the_shown_one_until_the_next_frame_and_no_longer() {
        use Input::{Bool, Double, Int, List, Null, Text};
        let id = hosted(r#"state step = 0
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 0) {
                    Rect().frame(width: 60, height: 40).onHover { emit("hoverTab", hovering) }.onTap { step += 1 }
                    if step > 0 { Rect().frame(width: 20, height: 40) }
                }.id("tabs")
                if step == 0 { Rect().frame(width: 30, height: 10).id("badge").transition("opacity") }
                Rect().frame(width: 40, height: 10).id(step < 2 ? "name" : "old")
                Rect().frame(width: 50, height: 10).id(step < 2 ? "other" : "name")
                Rect().frame(width: 200, height: 40).hidden(step > 0).id("veil")
                Spacer()
            }.fillWidth().fillHeight()"#);
        let rect = |name, skips_hidden| crate::page::queries::query(id, &[Text("rect"), Text(name), Bool(skips_hidden), Null, Double(0.)])
            .map(|rect| [0, 8, 16].map(|at| f64::from_le_bytes(rect[at..at + 8].try_into().unwrap())));
        let all = || (["tabs", "badge", "name", "absent"].map(|name| rect(name, false)), rect("veil", true).is_some());
        let revision = || crate::with_page_snapshot(id, |s| s.revision).unwrap();
        let present = || assert!(crate::page_presented(id, revision()));
        let hover = |now, x| { reported(id, now, &[List(&[Int(2), Int(x), Int(20), Null, Bool(false)])]); };
        let tap = |now| {
            reported(id, now, &[List(&[Int(0), Int(20), Int(20), Int(1)])]);
            reported(id, now + 0.1, &[List(&[Int(1), Int(20), Int(20), Null, Bool(false)])]);
        };
        hover(1., 150);
        assert_eq!(all(), ([None; 4], false));
        present();
        let first = ([Some([0., 0., 60.]), Some([0., 40., 30.]), Some([0., 50., 40.]), None], true);
        assert_eq!(all(), first);
        let shown = revision();
        hover(2., 20);
        assert_ne!(revision(), shown);
        assert_eq!(all(), first);
        present();
        assert_eq!(all(), first);

        tap(3.);
        assert_eq!(all(), first);
        present();
        hover(4., 150);
        let second = ([Some([0., 0., 80.]), None, Some([0., 40., 40.]), None], false);
        assert_eq!(all(), second);
        present();
        assert_eq!(all(), second);

        tap(5.);
        assert_eq!(all(), second);
        present();
        hover(6., 150);
        assert_eq!(all().0[2], None);
        present();
        assert_eq!(all().0[2], Some([0., 50., 50.]));
        assert!(crate::free(id));
    }

    #[test]
    fn a_moved_offset_runs_its_change_handler_in_the_same_answer() {
        use Input::{Bool, Double, Int, List, Text};

        let id = hosted(FOLLOWED_OFFSET);
        let draw = |now: f64| requested(id, &[Text("render"), List(&small_surface(now)), List(&[])]);
        requested(id, &[Text("projectChanges"), List(&[])]);
        draw(0.);
        let wheel = |dy: f64, precise: bool| [Int(3), Int(100), Int(80), Int(0), Double(dy), Int(0), Int(0), Bool(precise), Int(0), Bool(false)];
        let reply = reported(id, 0.1, &[List(&[Int(9), Bool(false), Bool(false)]), List(&wheel(-40., true))]);
        assert_eq!((says(&reply, "moved"), slot(id, 0)), (1, "40".to_owned()));

        let mut now = 0.2;
        let mut y = slot(id, 0);
        let mut moved = std::collections::BTreeMap::new();
        let mut follow = |what: &str, reply: Vec<u8>| {
            let next = slot(id, 0);
            let rounds = |y: &str| y.parse::<f64>().unwrap().round();
            assert_eq!(says(&reply, "moved"), usize::from(rounds(&y) != rounds(&next)), "{what} from {y} to {next}");
            moved.insert(what.to_owned(), y != next || moved.contains_key(what) && moved[what]);
            y = next;
        };
        follow("roll", reported(id, now, &[List(&[Int(9), Bool(true), Bool(false)]), List(&wheel(-3., false))]));
        for _ in 0..30 {
            now += 1. / 60.;
            follow("roll", reported(id, now, &[List(&[Int(10)])]));
        }
        for key in ["pagedown", "end", "home"] {
            now += 1.;
            follow(key, reported(id, now, &[List(&[Int(4), Text(key), Bool(false)])]));
            for _ in 0..40 {
                now += 1. / 60.;
                follow(key, draw(now));
            }
        }
        for _ in 0..8 {
            now += 1.;
            follow("tab", reported(id, now, &[List(&[Int(5), Bool(true)]), List(&[Int(19)])]));
            for _ in 0..40 {
                now += 1. / 60.;
                follow("tab", draw(now));
            }
        }
        assert_eq!(moved.len(), 5);
        assert!(moved.values().all(|moved| *moved), "{moved:?}");
        let name = |name| requested(id, &[Text("send"), Double(now), List(&[Int(0), Int(2), Text(name)])]);
        assert_eq!(says(&name("a"), "named"), 0);
        assert_eq!(says(&name("b"), "named"), 0);
        assert_eq!(says(&requested(id, &[Text("projectChanges"), List(&[])]), "named"), 1);
        assert!(crate::free(id));
    }

    #[test]
    fn a_press_keeps_its_row_while_the_host_projects_and_places_older_rows() {
        use Input::{Bool, Double, Int, List, Null, Text};

        let id = hosted(FOLLOWED_OFFSET);
        requested(id, &[Text("projectChanges"), List(&[])]);
        requested(id, &[Text("render"), List(&small_surface(0.)), List(&[])]);
        let node = crate::with_page_snapshot(id, |s| {
            s.session.instances().iter().find(|item| s.session.lazy_rows(item.identity).is_some()).unwrap().node.0
        }).unwrap();
        let mut taps = String::new();
        for (step, (distance, row)) in [(-40., 1), (-1000., 26), (700., 9)].into_iter().enumerate() {
            let now = step as f64 + 1.;
            let wheel = [Int(3), Int(100), Int(80), Int(0), Double(distance), Int(0), Int(0), Bool(true), Int(0), Bool(false)];
            reported(id, now, &[List(&[Int(9), Bool(false), Bool(false)]), List(&wheel)]);
            for old in [&[][..], &[Int(0)], &[Int(0), Int(1), Int(2), Int(3)]] {
                let project = || requested(id, &[Text("projectChanges"), List(&[List(&[Int(node.into()), List(old)])])]);
                reported(id, now, &[List(&[Int(0), Int(20), Int(20), Int(1)])]);
                project();
                let options = [Bool(true), Bool(true), Bool(true), Int(250), Int(16384), Int(64), Bool(true), List(&[])];
                requested(id, &[Text("place"), List(&small_surface(now)), List(&options), List(&[]), List(&[]), Bool(true), Int(0), Null]);
                project();
                reported(id, now, &[List(&[Int(1), Int(20), Int(20), Null, Bool(false)])]);
                taps += &format!("{row} ");
                assert_eq!(slot(id, 1), taps, "{old:?}");
            }
        }
        assert!(crate::free(id));
    }

    #[test]
    fn a_wheel_turn_stays_when_the_host_places_with_the_offset_it_was_told_before_it() {
        use Input::{Bool, Double, Int, List, Null, Text};

        let id = hosted(FOLLOWED_OFFSET);
        requested(id, &[Text("projectChanges"), List(&[])]);
        requested(id, &[Text("render"), List(&small_surface(0.)), List(&[])]);
        let (node, list) = crate::with_page_snapshot(id, |s| {
            s.session.instances().iter().find(|item| item.kind == 12).map(|item| (i64::from(item.node.0), item.identity.0 as i64)).unwrap()
        }).unwrap();
        let place = |now: f64, y: f64| {
            let options = [Bool(true), Bool(true), Bool(true), Int(250), Int(16384), Int(64), Bool(true), List(&[])];
            let known = [Int(node), Int(list), Double(0.), Double(y), Int(0), Int(0), Double(0.), Double(f64::NAN), Bool(false), Bool(false)];
            requested(id, &[Text("place"), List(&small_surface(now)), List(&options), List(&[List(&known)]), List(&[]), Bool(true), Int(0), Null]);
            crate::with_page_snapshot(id, |s| {
                let at = s.session.instances().iter().position(|item| item.kind == 12).unwrap();
                s.layout.layout.tree.scroll(s.layout.element(at).unwrap()).unwrap().offset.y
            }).unwrap()
        };
        let told = |frames: &str| crate::page::queries::query(id, &[Text(frames)]).unwrap();
        let wheel = |now: f64| {
            let turn = [Int(3), Int(100), Int(80), Int(0), Double(-40.), Int(0), Int(0), Bool(true), Int(0), Bool(false)];
            reported(id, now, &[List(&[Int(9), Bool(false), Bool(false)]), List(&turn)]);
        };
        let mut seen = vec![];
        for (step, frames) in ["placedFrames", "hostFrames"].into_iter().enumerate() {
            let now = 10. * step as f64;
            place(now, 0.);
            told(frames);
            wheel(now + 1.);
            seen.extend([place(now + 2., 0.), place(now + 3., 0.)]);
            told(frames);
            seen.extend([place(now + 4., 0.), place(now + 5., 25.)]);
        }
        assert_eq!(seen, [40., 40., 0., 25., 40., 40., 0., 25.]);
        let at = crate::with_page_snapshot(id, |s| s.session.instances().iter().position(|item| item.kind == 12).unwrap()).unwrap();
        let settle = |now: f64, by: f64| {
            let shift = List(&[Int(at as i64), Double(by), Double(0.)]);
            requested(id, &[Text("render"), List(&small_surface(now)), List(&[shift])]);
            crate::with_page_snapshot(id, |s| s.layout.layout.tree.offset(s.layout.element(at).unwrap()).y).unwrap()
        };
        assert_eq!(settle(16., 25.), 25.);
        assert_eq!(settle(17., 55.), 55.);
        assert!(crate::free(id));
    }

    #[test]
    fn a_new_window_size_runs_its_change_handler_in_the_same_answer() {
        use Input::{Bool, Double, Int, List, Null, Text};

        let id = hosted(r#"
            meta widthState = "wide"
            state wide = 0
            Rect().fillWidth().frame(height: 20).onChange(of: wide > 300) { emit("grown", newValue) }
        "#);
        requested(id, &[Text("projectChanges"), List(&[])]);
        let draw = |width: f64| {
            let surface = [Double(width), Int(160), Int(0), Int(1), Int(1), Int(0), Null, Int(1)];
            says(&requested(id, &[Text("render"), List(&surface), List(&[])]), "grown")
        };
        draw(200.);
        assert_eq!([280., 320., 400., 240.].map(draw), [0, 1, 0, 1]);
        let mut wide = small_surface(1.);
        wide[0] = Int(340);
        let quiet = [List(&wide), List(&[]), List(&[Int(0), Int(0), Int(0)]), List(&[List(&[Int(9), Bool(false), Bool(false)])])];
        let answer = dispatch(id, Some(&[b"LPI1", &written(&quiet)[..]].concat()));
        assert!(answer.state == crate::DONE && crate::free(answer.id));
        let flush = || says(&requested(id, &[Text("projectChanges"), List(&[])]), "grown");
        assert_eq!([flush(), flush()], [1, 0]);
        assert!(crate::free(id));
    }

    #[test]
    fn a_change_measured_by_a_plain_advance_is_told_by_the_next_flush() {
        use Input::{Bool, Double, Int, List, Null, Text};

        let id = hosted(r#"
            state box = [:]
            VStack(spacing: 0) {
                Text(spans: [["host": "msg/1", "gen": 1, "text": "hi"]]).geometry($box).onChange(of: round(box.height)) { emit("grown", newValue) }
            }.frame(width: 200)
        "#);
        let flush = || says(&requested(id, &[Text("projectChanges"), List(&[])]), "grown");
        flush();
        let mut named = small_surface(0.).to_vec();
        named.extend([Null, Null, List(&[]), List(&[Int(0), Bool(false)]), Null, List(&[Text("msg/1")])]);
        requested(id, &[Text("render"), List(&named), List(&[])]);
        flush();
        crate::page::queries::query(id, &[Text("needsHostTexts")]).unwrap();
        let ready = [Text("msg/1"), Int(1), Int(0), Double(120.), Double(77.), Null, Int(1), List(&[])];
        crate::page::queries::query(id, &[Text("hostTextLayouts"), List(&[List(&ready)])]).unwrap();
        let tick = crate::page::step(id, Some(&[&b"LPI0"[..], &1f64.to_le_bytes()].concat()), Output::Advance);
        assert_eq!((tick.state, tick.length), (crate::DONE, 0));
        assert_eq!([flush(), flush()], [1, 0]);
        assert!(crate::free(id));
    }

    #[test]
    fn tab_in_a_list_returns_the_swift_field_and_selection_to_the_window() {
        use Input::{Bool, Int, List};

        let id = field_list();
        let tab = |forward| {
            field_list_input(id, 0., 0., &[List(&[Int(5), Bool(forward)]), List(&[Int(19)])]).unwrap();
            field_list_input(id, 0., 0., &[List(&[Int(15)])]).unwrap();
        };
        click_row(id, 20.);
        type_in_row(id, "a");
        check_row(id, "f0", "a", 1..1);
        tab(false);
        check_row(id, "f59", "", 0..0);
        type_in_row(id, "b");
        check_row(id, "f59", "b", 1..1);
        tab(true);
        check_row(id, "f0", "a", 0..1);
        type_in_row(id, "c");
        check_row(id, "f0", "c", 1..1);
        for name in ["f1", "f2", "f3", "", "", "f4", "f5", "f6"] {
            tab(true);
            if name.is_empty() {
                assert!(field_list_input(id, 0., 0., &[List(&[Int(17)])]).is_none());
            } else {
                check_row(id, name, "", 0..0);
            }
        }
        type_in_row(id, "d");
        check_row(id, "f6", "d", 1..1);
        assert!(crate::free(id));
    }

    #[test]
    fn host_focus_reveals_the_addressed_control_inside_the_insets() {
        reveals_focus_at(20, 58.);
    }

    #[test]
    fn host_focus_shows_the_start_of_a_control_taller_than_the_view() {
        reveals_focus_at(88, 120.);
        reveals_focus_at(150, 120.);
    }

    #[test]
    fn tab_reveal_keeps_a_tall_target_inside_both_scroll_views() {
        use Input::{Bool, Int, List, Null, Text};
        let id = open(r#"ScrollView { VStack(spacing: 0) {
            Rect().frame(height: 100)
            ScrollView { VStack(spacing: 0) {
                Rect().frame(height: 50)
                TextField("Tall").frame(width: 120, height: 200)
                TextField("Next").frame(width: 120, height: 180)
            } }.contentInsets(top: 10, bottom: 10).frame(height: 100).fillWidth()
            Rect().frame(height: 180)
        } }.contentInsets(top: 10, bottom: 10).fillWidth().fillHeight()"#);
        let tab = |forward, from| {
            crate::page::queries::query(id, &[Text("tabStop"), Bool(forward), from]).unwrap()
        };
        let tall = tab(true, Null);
        let last = tab(false, Null);
        assert_eq!(tall.len(), 44);
        let identity = |row: &[u8]| i64::from_le_bytes(row[12..20].try_into().unwrap());
        assert_ne!(identity(&tall), identity(&last));
        assert_eq!(tab(false, Int(identity(&last))), tall);
        assert_eq!(tab(true, Null), tall);

        let index = |at| u32::from_le_bytes(tall[at..at + 4].try_into().unwrap());
        let distance = |at| f64::from_le_bytes(tall[at..at + 8].try_into().unwrap());
        let (inner, outer) = (index(20), index(32));
        assert_eq!((distance(24), distance(36)), (50., 110.));
        let offsets = || crate::with_page_snapshot(id, |s| {
            assert_eq!(s.layout.root(), outer);
            (s.layout.layout.offset(inner).y, s.layout.layout.offset(outer).y)
        }).unwrap();
        assert_eq!(offsets(), (0., 0.));

        let way = crate::with_page_snapshot(id, |s| {
            let items = s.session.instances();
            let mut step = Some(index(8));
            let mut path = Vec::new();
            while let Some(i) = step {
                let item = &items[i as usize];
                path.push([Int(item.node.0 as i64), Int(0), Null]);
                step = item.parent;
            }
            path.into_iter().rev().flatten().collect::<Vec<_>>()
        }).unwrap();
        let surface = [200, 100, 0, 1, 1, 4, 1, 1].map(Int);
        let mut packet = b"LPI1".to_vec();
        packet.extend(written(&[List(&surface), List(&[]), List(&[Int(0); 3]), List(&[List(&[Int(19), List(&way)])])]));
        let answer = dispatch(id, Some(&packet));
        assert_eq!(answer.state, crate::DONE);
        assert!(crate::free(answer.id));
        assert_eq!(offsets(), (50., 110.));
        assert_eq!(tab(true, Null).len(), 20);
        assert!(crate::free(id));
    }

    fn reveals_focus_at(height: i64, expected: f64) {
        use Input::{Int, List, Null};
        let id = open(&format!(r#"ScrollView {{ VStack(spacing: 0) {{
            Rect().frame(height: 120)
            Rect().frame(height: {height}).focusable()
            Rect().frame(height: 180)
        }} }}.contentInsets(bottom: 10).fillWidth().fillHeight()"#));
        let way = crate::with_page_snapshot(id, |s| {
            let items = s.session.instances();
            let mut step = Some(3);
            let mut path = Vec::new();
            while let Some(i) = step {
                let item = &items[i as usize];
                path.push([Int(item.node.0 as i64), Int(0), Null]);
                step = item.parent;
            }
            path.into_iter().rev().flatten().collect::<Vec<_>>()
        }).unwrap();
        let send = |path: &[Input<'_>]| {
            let surface = [200, 100, 0, 1, 1, 4, 1, 1].map(Int);
            let mut packet = b"LPI1".to_vec();
            packet.extend(written(&[List(&surface), List(&[]), List(&[Int(0); 3]), List(&[List(&[Int(19), List(path)])])]));
            let answer = dispatch(id, Some(&packet));
            assert_eq!(answer.state, crate::DONE);
            assert!(crate::free(answer.id));
            crate::with_page_snapshot(id, |s| s.layout.layout.offset(s.layout.root()).y).unwrap()
        };
        assert_eq!(send(&way), expected);
        assert_eq!(send(&way), expected);
        assert!(crate::free(id));
    }

    #[test]
    fn the_app_finds_an_input_by_the_name_of_a_view_around_it() {
        let id = open(
            "state last = \"abc\"
            state one = \"1\"
            state two = \"12\"
            VStack(spacing: 0) {
                TextField(\"Off\").id(\"off\").disabled(true).frame(width: 200, height: 30)
                HStack { TextField(\"First\").frame(width: 200, height: 30) }.id(\"row\")
                TextField(\"Last\", text: $last).id(\"last\").frame(width: 200, height: 30)
                TimePicker(time: [\"hours\": 9, \"minutes\": 5]).id(\"time\").frame(width: 200, height: 30)
                CodeField(count: 3, code: $one).id(\"code\").frame(width: 200, height: 40)
                CodeField(count: 2, code: $two).id(\"full\").frame(width: 200, height: 40)
            }",
        );
        let focused = || find::<PageHandle>(id).unwrap().lock().unwrap().as_mut().unwrap().page.focused_identity();
        let find_input = |name, found| {
            let handled = asked(id, &[Input::Int(16), Input::Text(name), Input::Int(found)])[4] & 1 != 0;
            (handled, focused())
        };
        let selected = || {
            let live = find::<PageHandle>(id).unwrap();
            let mut live = live.lock().unwrap();
            live.as_mut().unwrap().page.field_edit().map(|edit| (edit.text().to_owned(), edit.selected().to_owned()))
        };
        assert_eq!(find_input("off", 0), (false, None));
        assert_eq!(find_input("gone", 1), (false, None));
        let (is_found, first) = find_input("", 0);
        assert!(is_found && first.is_some());
        assert_eq!(find_input("row", 0), (true, first));
        assert_eq!(find_input("gone", 0), (false, first));
        let last = find_input("last", 0).1;
        assert!(last != first && last.is_some());
        assert_eq!(selected(), Some(("abc".to_owned(), String::new())));
        assert_eq!(find_input("last", 1), (true, last));
        assert_eq!(selected(), Some(("abc".to_owned(), "abc".to_owned())));
        let time = find_input("time", 1).1;
        assert!(time != last && time.is_some());
        assert_eq!(find_input("full", 2), (false, time));
        assert_eq!(find_input("last", 2), (false, time));
        assert!(find_input("code", 2).0);
        let data = asked(id, &[Input::Int(17)]);
        assert_eq!((data.len(), data[44]), (48, 1));
        assert!(crate::free(id));
    }

    #[test]
    fn a_code_field_tells_its_document_every_digit() {
        let id = open(
            "state code = \"12\"
            state locked = false
            VStack(spacing: 0, alignment: .leading) {
                CodeField(count: 3, code: $code).disabled(locked).frame(width: 200, height: 40).onChange { if newValue.kind == \"paste\" { locked = true } }.onTap { }
            }",
        );
        let send = |event: &[Input<'_>]| {
            let data = asked(id, event);
            format!("{}{}", told_things(&data), if data[4] & 64 != 0 { " refused" } else { "" })
        };
        let key = |code, flags: u32| send(&[Input::Int(11), Input::Int(code), Input::Null, Input::Int(flags.into())]);
        let typed = |text| send(&[Input::Int(12), Input::Text(text)]);
        let press = |cell: i64| send(&[Input::Int(16), Input::Null, Input::Int(52 + 48 * cell), Input::Int(50), Input::Int(1), Input::Bool(false)]);
        let is_typing = || find::<PageHandle>(id).unwrap().lock().unwrap().as_mut().unwrap().page.focused_identity().is_some();
        let caret = || {
            is_typing().then(|| {
                let data = asked(id, &[Input::Int(17)]);
                assert_eq!(data.len(), 48);
                ((f64::from_le_bytes(*data[12..].first_chunk().unwrap()) - 32.) / 48., data[44])
            })
        };
        let told = |kind, code| format!("0 3 code={code} kind={kind}");

        assert_eq!((typed("1"), press(1), caret()), (String::new(), String::new(), Some((1., 1))));
        assert_eq!((key(51, 0), caret()), (told("delete", "1"), Some((0., 0))));
        assert_eq!((key(124, 0), key(124, 0), caret()), (String::new(), String::new(), Some((2., 1))));
        assert_eq!((typed("9"), caret()), (told("type", "19"), Some((1., 1))));
        assert_eq!((key(36, 0), typed("x"), caret()), (String::new(), " refused".to_owned(), Some((1., 1))));
        assert_eq!((typed("5"), caret()), (told("type", "159"), Some((2., 2))));
        assert_eq!((typed("4"), caret()), ([told("type", "154"), "0 1 154".to_owned()].join(", "), Some((2., 2))));
        assert_eq!((key(48, SHIFT), key(48, 0), caret()), (String::new(), String::new(), Some((2., 2))));
        assert_eq!((key(48, 0), caret()), ("0 1 154".to_owned(), Some((0., 0))));
        assert_eq!((key(0, 1 << 20), key(126, 0)), (String::new(), " refused".to_owned()));
        assert_eq!(send(&[Input::Int(13), Input::Text("1234")]), "");
        assert_eq!(send(&[Input::Int(13), Input::Text("code 7 0 8")]), [told("paste", "708"), "0 1 708".to_owned()].join(", "));
        assert_eq!((typed("1"), key(51, 0), key(126, 0), press(0), caret()), (String::new(), String::new(), String::new(), String::new(), Some((0., 0))));
        assert_eq!((asked(id, &[Input::Int(11), Input::Int(48), Input::Null, Input::Int(0)])[4], key(53, 0), caret()), (0, String::new(), None));
        assert!(crate::free(id));
    }

    #[test]
    fn a_code_field_follows_its_focus_when_on_change_inserts_a_sibling() {
        let enter = |start: &str, input: [Input<'_>; 2], trigger: &str| {
            let id = open(&format!(r#"
                state code = "{start}"
                state sent = ""
                state ready = false
                state other = ""
                VStack(spacing: 0) {{
                    if ready {{ CodeField(count: 3, code: $other).frame(width: 200, height: 40).onTap {{ sent = "other" }} }}
                    CodeField(count: 3, code: $code).frame(width: 200, height: 40).id("entry")
                        .onChange {{ if code == "{trigger}" {{ ready = true }} }}
                        .onTap {{ sent += code }}
                }}
            "#));
            type_field(id, Typed::Focus(Some(0), None));
            let focused = || {
                let handle = find::<PageHandle>(id).unwrap();
                let mut guard = handle.lock().unwrap();
                let page = &mut guard.as_mut().unwrap().page;
                let identity = page.focused_identity().unwrap();
                let snapshot = page.snapshot().unwrap();
                let at = snapshot.layout.unique_instance(snapshot.session, "entry", None).unwrap()[0].unwrap();
                assert_eq!(snapshot.session.instances()[at as usize].identity, identity);
                (at, identity)
            };
            let (at, identity) = focused();
            let data = asked(id, &input);
            assert_eq!(focused(), (at + 1, identity));
            let sent = crate::with_page_snapshot(id, |s| s.session.values().text(s.session.state()[1]).unwrap().to_string()).unwrap();
            assert!(crate::free(id));
            (told_things(&data), sent)
        };
        let actual = [
            enter("12", [Input::Int(12), Input::Text("3")], "123"),
            enter("", [Input::Int(13), Input::Text("123")], "123"),
            enter("", [Input::Int(12), Input::Text("123")], "1"),
        ];
        assert_eq!(actual, [
            "1 3 code=123 kind=type, 1 1 123",
            "1 3 code=123 kind=paste, 1 1 123",
            "1 3 code=1 kind=type, 1 3 code=12 kind=type, 1 3 code=123 kind=type, 1 1 123",
        ].map(|reports| (reports.to_string(), "123".to_string())));
    }

    #[test]
    fn a_code_field_checks_the_receiver_and_current_cells_after_on_change() {
        for (style, change, submitted) in [
            (".busy(ready)", "ready = true", ""),
            (".hidden(ready)", "ready = true", ""),
            ("", "ready = true; code = \"\"", ""),
            ("", "ready = true; code = \"7\"", ""),
            ("", "ready = true; code = \"987\"", "987"),
            (".disabled(ready)", "ready = true", "123"),
        ] {
            let id = open(&format!(r#"
                state code = ""
                state sent = ""
                state ready = false
                VStack(spacing: 0) {{
                    if ready {{ Rect().frame(height: 10) }}
                    CodeField(count: 3, code: $code).frame(width: 200, height: 40){style}
                        .onChange {{ {change} }}
                        .onTap {{ sent += code }}
                }}
            "#));
            type_field(id, Typed::Focus(Some(0), None));
            let data = asked(id, &[Input::Int(13), Input::Text("123")]);
            let reports = match submitted {
                "" => "0 3 code=123 kind=paste".to_string(),
                _ => format!("0 3 code=123 kind=paste, 0 1 {submitted}"),
            };
            assert_eq!(told_things(&data), reports, "{style} {change}");
            crate::with_page_snapshot(id, |s| assert_eq!(&*s.session.values().text(s.session.state()[1]).unwrap(), submitted)).unwrap();
            assert!(crate::free(id));
        }
    }

    #[test]
    fn a_code_field_does_not_send_reports_to_its_replacement() {
        let id = open(r#"
            state code = ""
            state sent = ""
            state replaced = false
            VStack {
                if replaced {
                    CodeField(count: 3, code: $code).onTap { sent = "replacement" }
                } else {
                    CodeField(count: 3, code: $code).onChange { replaced = true }.onTap { sent = "original" }
                }
            }
        "#);
        type_field(id, Typed::Focus(Some(0), None));
        let data = asked(id, &[Input::Int(13), Input::Text("123")]);
        assert_eq!(told_things(&data), "");
        crate::with_page_snapshot(id, |s| assert_eq!(&*s.session.values().text(s.session.state()[1]).unwrap(), "")).unwrap();
        assert!(crate::free(id));
    }

    #[test]
    fn a_moved_code_field_stops_taking_digits_when_disabled() {
        let id = open(r#"
            state code = ""
            state locked = false
            state sent = ""
            VStack {
                if locked { Rect().frame(height: 10) }
                CodeField(count: 3, code: $code).disabled(locked)
                    .onChange { locked = true }.onTap { sent += code }
            }
        "#);
        type_field(id, Typed::Focus(Some(0), None));
        let data = asked(id, &[Input::Int(12), Input::Text("123")]);
        assert_eq!(told_things(&data), "0 3 code=1 kind=type");
        crate::with_page_snapshot(id, |s| {
            assert_eq!(&*s.session.values().text(s.session.state()[0]).unwrap(), "1");
            assert_eq!(&*s.session.values().text(s.session.state()[2]).unwrap(), "");
        }).unwrap();
        assert!(crate::free(id));
    }

    #[test]
    fn a_final_digit_submits_when_on_change_disables_the_code_field() {
        let id = open(r#"
            state code = "12"
            state sent = ""
            state locked = false
            CodeField(count: 3, code: $code).disabled(locked)
                .onChange { locked = true }.onTap { sent += code }
        "#);
        type_field(id, Typed::Focus(Some(0), None));
        let data = asked(id, &[Input::Int(12), Input::Text("3")]);
        assert_eq!(told_things(&data), "0 3 code=123 kind=type, 0 1 123");
        crate::with_page_snapshot(id, |s| assert_eq!(&*s.session.values().text(s.session.state()[1]).unwrap(), "123")).unwrap();
        assert!(crate::free(id));
    }

    #[test]
    fn a_code_submit_does_not_reach_a_key_entry_inserted_by_on_tap() {
        for report in [true, false] {
            let id = open(r#"
                state code = ""
                state sent = ""
                state ready = false
                VStack {
                    if ready { Rect().frame(height: 10) }
                    if sent == "" {
                        CodeField(count: 3, code: $code).onChange { ready = true }.onTap { sent += code }
                    } else {
                        KeyEntry(text: "", selection: [0, 0]).onTap { sent += "wrong" }
                    }
                }
            "#);
            type_field(id, Typed::Focus(Some(0), None));
            let paste = [Input::Int(13), Input::Text("123")];
            let data = if report { reported(id, 1., &[Input::List(&paste)]) } else { asked(id, &paste) };
            crate::with_page_snapshot(id, |s| assert_eq!(&*s.session.values().text(s.session.state()[1]).unwrap(), "123")).unwrap();
            assert_eq!(told_things(&data), "");
            assert!(crate::free(id));
        }
    }

    #[test]
    fn pasting_a_code_uses_cells_updated_by_on_change() {
        for (change, expected_reports, expected_sent, expected_cell) in [
            ("code = \"\"", "0 3 code=708 kind=paste", "", 0),
            ("code = \"7\"", "0 3 code=708 kind=paste", "", 1),
            ("code = \"987\"", "0 3 code=708 kind=paste, 0 1 987", "[987]", 2),
        ] {
            let id = open(&format!(
                "state code = \"\"
                state sent = \"\"
                CodeField(count: 3, code: $code)
                    .frame(width: 200, height: 40)
                    .onChange {{ if newValue.kind == \"paste\" {{ {change} }} }}
                    .onTap {{ sent += \"[\" + code + \"]\" }}"
            ));
            type_field(id, Typed::Focus(Some(0), None));
            let data = asked(id, &[Input::Int(13), Input::Text("708")]);
            let sent = crate::with_page_snapshot(id, |s| s.session.values().text(s.session.state()[1]).unwrap().to_string()).unwrap();
            let cell = find::<PageHandle>(id).unwrap().lock().unwrap().as_mut().unwrap().page.code_caret(None).unwrap().0;
            assert_eq!(
                (told_things(&data), sent.as_str(), cell),
                (expected_reports.to_owned(), expected_sent, expected_cell),
                "{change}"
            );
            assert!(crate::free(id));
        }
    }

    #[test]
    fn a_busy_code_field_moves_on_tab_and_does_not_send_its_code_again() {
        for [field, around] in [[".busy(busy)", ""], ["", ".busy(busy)"]] {
            let id = open(&format!(
                "state sent = \"\"
                state code = \"\"
                state busy = false
                VStack {{ CodeField(count: 3, code: $code).frame(width: 200, height: 40).onTap {{ sent += \"[\" + code + \"]\"; busy = true }}{field} }}{around}",
            ));
            let after = |input| {
                type_field(id, input);
                let cell = find::<PageHandle>(id).unwrap().lock().unwrap().as_mut().unwrap().page.code_caret(None).unwrap().0;
                (crate::with_page_snapshot(id, |s| s.session.values().text(s.session.state()[0]).unwrap().to_string()).unwrap(), cell)
            };
            let tab = |flags| Typed::Key { code: 48, letter: None, flags };
            type_field(id, Typed::Focus(Some(0), None));
            let steps = [Typed::Text("123"), tab(0), tab(SHIFT), tab(0)].map(after);
            assert_eq!(steps.each_ref().map(|(sent, _)| sent.as_str()), ["[123]"; 4], "{field}{around}");
            assert_eq!(steps.map(|(_, cell)| cell), [2, 0, 2, 0]);
            assert!(crate::free(id));
        }
    }

    #[test]
    fn a_private_code_field_tells_its_document_the_length_and_sends_no_code() {
        let id = open(
            "state told = \"\"
            state sent = \"no\"
            CodeField(count: 2).secretField(\"code\").frame(width: 200, height: 40).onChange { told = \"\\(newValue.kind) \\(newValue.length)\"; if newValue.code != nil { sent = newValue.code } }.onTap { sent = \"yes\" }",
        );
        let told = |input| {
            type_field(id, input);
            crate::with_page_snapshot(id, |s| [0, 1].map(|slot| s.session.values().text(s.session.state()[slot]).unwrap().to_string()).join(", ")).unwrap()
        };
        type_field(id, Typed::Focus(Some(0), None));
        assert_eq!(told(Typed::Text("4")), "type 1, no");
        let delete = Typed::Key { code: 51, letter: None, flags: 0 };
        assert_eq!([delete; 2].map(&told), ["type 1, no", "delete 0, no"]);
        assert_eq!(told(Typed::Paste("71")), "paste 2, yes");
        assert!(crate::free(id));
    }

    #[test]
    fn scroll_keys_follow_the_pointer_and_its_departure_as_in_swift() {
        use Input::{Bool, Double, Int, List, Null, Text};
        use loom_compiler::json::parse;
        use loom_runtime::layout::tree::Kind;
        use std::collections::BTreeMap;

        let fixture = parse(include_str!("../../../../Tests/Fixtures/events/scroll-keys.json")).unwrap();
        let page = fixture.as_record().unwrap().get("page").unwrap().as_record().unwrap();
        let [width, height] = ["width", "height"].map(|side| Double(page.get(side).unwrap().as_double().unwrap()));
        let recording = include_str!("../../../../Tests/Fixtures/events/scroll-keys.txt");
        for (title, count) in [
            ("the list under the pointer takes the keys, also at its end", 16),
            ("without a pointer the middle of the window decides", 10),
        ] {
            let sequence = recording.split("== ").find(|s| s.lines().next() == Some(title)).unwrap();
            let mut expected = BTreeMap::new();
            let mut id = 0;
            let mut steps = 0;
            let (mut x, mut y) = (Int(0), Int(0));
            for block in sequence.split("\n> ").skip(1) {
                let mut lines = block.trim_end().lines();
                let step = lines.next().unwrap();
                let value = parse(step).unwrap();
                let event = value.as_record().unwrap();
                let number = |name| Double(event.get(name).unwrap().as_double().unwrap());
                let kind = event.get("kind").unwrap().as_str().unwrap();
                if kind == "open" {
                    assert_eq!(steps, 0);
                    let source = event.get("loom").unwrap().as_list().unwrap();
                    id = hosted(&source.iter().map(|line| line.as_str().unwrap()).collect::<Vec<_>>().join("\n"));
                }
                let surface = [width, height, number("at"), Int(1), Int(1), Int(0), Null, Int(0)];
                let packet = |context: &[Input<'_>], controls: &[Input<'_>]| {
                    [b"LPI1", &written(&[List(&surface), List(&[]), List(context), List(controls)])[..]].concat()
                };
                let advance = || {
                    let frame = crate::page::step(id, Some(&packet(&[], &[])), Output::Advance);
                    assert_eq!(frame.state, crate::DONE, "{step}");
                };
                advance();
                let input: &[Input<'_>] = match kind {
                    "open" | "wait" => &[],
                    "move" => {
                        (x, y) = (number("x"), number("y"));
                        &[Int(2), x, y, Null, Bool(false)]
                    }
                    "leave" => &[Int(11)],
                    "key" => &[Int(4), Text(event.get("key").unwrap().as_str().unwrap())],
                    _ => panic!("{step}"),
                };
                if !input.is_empty() {
                    let answer = dispatch(id, Some(&packet(&[x, y, Int(0)], &[List(input)])));
                    assert_eq!(answer.state, crate::DONE, "{step}");
                    assert!(crate::free(answer.id));
                    advance();
                }
                for change in lines {
                    let (name, offset) = change.trim().split_once(' ').unwrap();
                    expected.insert(name.to_owned(), offset.parse::<f64>().unwrap());
                }
                let actual = crate::with_page_snapshot(id, |s| {
                    let tree = &s.layout.layout.tree;
                    (0..s.session.instances().len()).filter_map(|i| s.layout.element(i))
                        .filter(|&e| tree.n(e).kind == Kind::Scroll)
                        .map(|e| (s.layout.id(s.session, e), tree.offset(e).y))
                        .collect::<BTreeMap<_, _>>()
                }).unwrap();
                assert_eq!(actual, expected, "{step}");
                steps += 1;
            }
            assert_eq!(steps, count, "{title}");
            assert!(crate::free(id));
        }
    }

    #[test]
    fn page_down_survives_the_tail_of_a_glide_but_not_a_new_scroll_or_press() {
        use Input::{Bool, Double, Int, List, Null, Text};

        let document = test_document(
            r#"ScrollView {
                VStack(spacing: 0) {
                    Rect().frame(width: 200, height: 40)
                    ScrollView { Rect().frame(width: 200, height: 200) }.frame(width: 200, height: 100)
                    Rect().frame(width: 200, height: 400)
                }
            }.frame(width: 200, height: 200)"#,
        );
        for (y, fresh, notch, tail) in [
            (20, [24., 6.], [24., 40.], [30., 76.]),
            (10, [30., 0.], [64., 0.], [200., 0.]),
        ] {
            let wheel = |dy, phase, momentum, precise| {
                [
                    Int(3),
                    Int(100),
                    Int(y),
                    Int(0),
                    Int(dy),
                    Int(phase),
                    Int(momentum),
                    Bool(precise),
                    Int(0),
                    Bool(false),
                ]
            };
            let play = |last: &[Input<'_>], frame| {
                let id = crate::page::host::tests::hosted_surface(&document, 0, 0);
                let surface = |now| {
                    [
                        Int(200),
                        Int(200),
                        Double(now),
                        Int(1),
                        Int(1),
                        Int(0),
                        Null,
                        Int(0),
                    ]
                };
                let advance = |now| {
                    let packet = [List(&surface(now)), List(&[]), List(&[]), List(&[])];
                    let data = [b"LPI1", &written(&packet)[..]].concat();
                    assert_eq!(
                        crate::page::step(id, Some(&data), Output::Advance).state,
                        crate::DONE
                    );
                };
                let send = |now, event: &[Input<'_>]| {
                    let reply =
                        hosted_input(id, &surface(now), 100., y as f64, &[List(event)]).unwrap();
                    reply.strip_prefix(b"LPU1").unwrap()[0] != 0
                };
                advance(0.);
                send(0., &[Int(2), Int(100), Int(y), Null, Bool(false)]);
                for (now, dy, phase, momentum) in [
                    (0., -9, 0, 0),
                    (0.01, -8, 0, 0),
                    (0.02, 0, 8, 0),
                    (0.04, -7, 0, 4),
                ] {
                    send(now, &wheel(dy, phase, momentum, true));
                    advance(now);
                }
                assert!(send(0.045, &[Int(4), Text("pagedown"), Bool(false)]));
                advance(0.045);
                if frame {
                    advance(0.05);
                }
                send(0.05, last);
                advance(1.55);
                let offsets = wheel_scrolls(id)
                    .into_iter()
                    .map(|row| row[1])
                    .collect::<Vec<_>>();
                assert!(crate::free(id));
                offsets
            };
            assert_eq!(play(&[Int(0), Int(100), Int(y), Int(1)], false), [24., 0.]);
            assert_eq!(play(&wheel(-6, 0, 0, true), false), fresh);
            assert_eq!(play(&wheel(-1, 0, 0, false), false), notch);
            for frame in [false, true] {
                assert_eq!(
                    play(&wheel(-6, 0, 4, true), frame),
                    tail,
                    "y={y}, frame={frame}"
                );
            }
        }
    }

    #[test]
    fn a_key_scrolls_the_page_with_its_shift_and_its_repeats() {
        let id = open("ScrollView { Rect().frame(width: 200, height: 1000) }.fillWidth().fillHeight()");
        let press = |key: &[Input<'_>], modifiers: u32, reduces: i64| {
            let surface = [200, 100, 0, 1, 1, reduces, 1, 1].map(Input::Int);
            let mut packet = b"LPI1\x06\x04\0\0\0".to_vec();
            packet.extend(written(&surface));
            packet.extend(written(&[]));
            packet.extend(written(&[Input::Int(0), Input::Int(0), Input::Int(modifiers.into())]));
            packet.extend(b"\x06\x01\0\0\0");
            packet.extend(written(&[&[Input::Int(4)], key].concat()));
            let answer = dispatch(id, Some(&packet));
            assert_eq!(answer.state, crate::DONE);
            let is_used = find::<Vec<u8>>(answer.id).unwrap()[4] == 1;
            assert!(crate::free(answer.id));
            (is_used, crate::with_page_snapshot(id, |s| s.layout.layout.offset(s.layout.root()).y).unwrap())
        };
        let space = Input::Text("space");
        let (held, reduces) = (Input::Bool(true), 4);
        assert_eq!(press(&[space, held], 0, 0), (true, 76.));
        assert_eq!(press(&[space, held], 0, 0), (true, 152.));
        assert_eq!(press(&[space, held], SHIFT, 0), (true, 76.));
        assert_eq!(press(&[space], 0, 0), (true, 76.));
        assert_eq!(press(&[space, Input::Bool(false)], 0, reduces), (true, 228.));
        assert_eq!(press(&[Input::Text("left")], 0, 0), (false, 228.));
        assert!(crate::free(id));
    }

    #[test]
    fn a_hosted_page_tells_its_app_what_a_key_does_to_the_focused_control() {
        use Input::{Bool, Int, List, Text};
        let read = |source: &str, tabs: usize, events: &[&[Input<'_>]]| {
            let id = hosted(source);
            for event in std::iter::repeat_n(&[Int(5), Bool(true)][..], tabs).chain(events.iter().copied()) {
                let packet = [&b"LPI1"[..], &written(&[
                    List(&[200, 100, 0, 1, 1, 4, 1, 1].map(Int)),
                    List(&[]),
                    List(&[Int(10), Int(10), Int(0)]),
                    List(&[List(event)]),
                ])].concat();
                let answer = dispatch(id, Some(&packet));
                assert_eq!(answer.state, crate::DONE);
                assert!(crate::free(answer.id));
            }
            let ask = || crate::page::queries::query(id, &[Text("keys")]).unwrap();
            let told = ask();
            assert_eq!(ask(), [0; 4]);
            let view = crate::with_page_snapshot(id, |s| {
                let view = &s.session.instances()[2];
                written(&[Int(view.identity.0 as i64), Int(view.node.0.into())])
            });
            assert!(crate::free(id));
            (told[..4] != [0; 4]).then(|| {
                assert_eq!(told[..9], [1, 0, 0, 0, 6, 3, 0, 0, 0]);
                assert_eq!(told[9..27], view.unwrap()[5..]);
                told[27..].to_vec()
            })
        };
        let value = |value: Input<'_>| Some(written(&[value])[5..].to_vec());
        let source = |view: &str| format!("state at = 1\nstate level = 0.5\nVStack {{ Rect().frame(width: 20, height: 20).onTap {{ at = 9 }} {view} }}");
        let key = |view: &str, name| read(&source(view), 2, &[&[Int(4), Text(name), Bool(false)]]);
        let steps = r#"StepSlider(value: at, steps: ["a", "b", "c", "d"]).onChange { at = newValue }.frame(width: 90, height: 30)"#;
        let titles = r#"Segments(titles: ["a", "b", "c"], selected: at).onChange { at = newValue }.frame(width: 90, height: 30)"#;
        let tap = "Rect().frame(width: 20, height: 20).onTap { at = 2 }";
        let slider = "Slider(value: $level).frame(width: 90, height: 20)";
        for (view, name, expected) in [
            (tap, "space", value(Input::Null)),
            (tap, "enter", value(Input::Null)),
            (tap, "right", None),
            (tap, "escape", None),
            (slider, "right", value(Bool(true))),
            (slider, "left", value(Bool(false))),
            (steps, "right", value(Bool(true))),
            (steps, "left", value(Bool(false))),
            (titles, "right", value(Int(2))),
            (titles, "left", value(Int(0))),
            (titles, "space", None),
        ] {
            assert_eq!(key(view, name), expected, "{name} {view}");
        }
        assert_eq!(key(&format!("{titles}.busy(true)"), "right"), None);
        assert_eq!(read(&source(tap), 0, &[&[Int(4), Text("space"), Bool(false)]]), None);
        assert_eq!(read(&source(tap), 2, &[&[Int(0), Int(10), Int(30), Int(1)], &[Int(1), Int(10), Int(30), Input::Null, Bool(false)]]), None);
    }

    #[test]
    fn a_typed_key_is_known_by_its_name() {
        use loom_runtime::controls::input_keys::code;
        let read = |name, letter: Input<'_>, flags| {
            match typed(Input::List(&[Input::Int(11), name, letter, Input::Int(flags)])) {
                Some(Typed::Key { code, letter, flags }) => (code, letter.map(str::to_owned), flags),
                _ => panic!("{name:?}"),
            }
        };
        for (name, flags) in [("left", 0), ("enter", 1 << 17), ("a", 1 << 18), ("z", 1 << 20), ("backspace", 1 << 19)] {
            let letter = if name.len() == 1 { Input::Text(name) } else { Input::Null };
            let numbered = read(Input::Int(code(name).unwrap().into()), letter, flags);
            assert_eq!(read(Input::Text(name), letter, flags), numbered);
            assert_eq!(numbered.2 as i64, flags);
        }
        assert_eq!(read(Input::Text("f13"), Input::Null, 0), (u16::MAX, None, 0));
        assert!(typed(Input::List(&[Input::Int(11), Input::Text("left"), Input::Int(0)])).is_none());
    }

    #[test]
    fn a_pointer_press_releases_keyboard_focus_unless_the_view_declines_it() {
        use Input::{Bool, Int, Null, Text};
        for (modifier, expected) in [("", "B"), (".takesFocus(false)", "BA")] {
            let id = open(&format!(
                r#"
                state taps = ""
                HStack(spacing: 0) {{
                    Rect().frame(width: 100, height: 100).onTap {{ taps = taps + "A" }}
                    Rect().frame(width: 100, height: 100).onTap {{ taps = taps + "B" }}{modifier}
                }}
            "#
            ));
            let send = |event: &[Input<'_>]| {
                let surface = [200, 100, 0, 1, 1, 4, 1, 1].map(Int);
                let mut packet = b"LPI1".to_vec();
                packet.extend(written(&[
                    Input::List(&surface),
                    Input::List(&[]),
                    Input::List(&[Int(150), Int(50), Int(0)]),
                    Input::List(&[Input::List(event)]),
                ]));
                let answer = dispatch(id, Some(&packet));
                assert_eq!(answer.state, crate::DONE);
                assert!(crate::free(answer.id));
            };
            send(&[Int(5), Bool(true)]);
            send(&[Int(0), Int(150), Int(50), Int(1)]);
            send(&[Int(1), Int(150), Int(50), Null, Bool(false)]);
            send(&[Int(4), Text("space")]);
            crate::with_page_snapshot(id, |s| {
                assert_eq!(
                    s.session.values().text(s.session.state()[0]).unwrap(),
                    expected
                );
            })
            .unwrap();
            assert!(crate::free(id));
        }
    }

    #[test]
    fn only_scrollable_views_without_an_explicit_role_add_a_bar() {
        let id = open(r#"
            state page = 0
            VStack {
                ScrollView { Rect().frame(height: 40) }.frame(height: 100)
                ScrollView { Rect().frame(height: 600) }.frame(height: 100).accessibility(role: "group")
                ScrollView { Rect().frame(height: 600) }.frame(height: 100).accessibility(role: "none")
                Pager(selection: $page) { Rect(); Rect() }.frame(width: 200, height: 100)
            }
        "#);
        crate::with_page_snapshot(id, |s| {
            assert_eq!(s.access.len(), 1);
            assert_eq!(s.access[0].role, Role::Group);
        }).unwrap();
        assert!(!act(id, 8, &[50.]));
        assert!(crate::free(id));

        let id = open(r#"
            ScrollView { Rect().frame(width: 100, height: 600).accessibility(role: "image") }
                .frame(width: 200, height: 100).accessibility("List", help: "Read").disabled(true)
        "#);
        crate::with_page_snapshot(id, |s| {
            let bar = &s.access[0];
            assert_eq!((bar.role, bar.label.as_str(), bar.help.as_str()), (Role::ScrollBar, "List", "Read"));
            assert!(!bar.enabled);
            assert_eq!(s.access[1].role, Role::Image);
        }).unwrap();
        assert!(!act(id, 1, &[0.; 4]));
        assert!(!act(id, 8, &[50.]));
        assert!(crate::free(id));
    }

    #[test]
    fn a_row_or_a_part_of_it_scrolls_into_sight() {
        let offscreen = Frame { x: 0., y: 500., width: 100., height: 40. };
        let revealed = Frame { y: 60., ..offscreen };
        let before = (Some(offscreen), None);
        let after = (Some(revealed), Some(revealed));
        for (index, accepted) in [(None, true), (Some(1), true), (Some(2), false), (Some(-1), false)] {
            let id = open("state code = \"\"\nScrollView { VStack(spacing: 0) { Rect().frame(width: 100, height: 500); CodeField(count: 2, code: $code).frame(width: 100, height: 40) } }.frame(width: 100, height: 100)");
            let frames = || {
                let handle = find::<PageHandle>(id).unwrap();
                let mut guard = handle.lock().unwrap();
                let page = &mut guard.as_mut().unwrap().page;
                let view = page.snapshot().unwrap();
                let instance = view.access[1].instance;
                let identity = view.session.instances()[instance as usize].identity;
                let window = Frame { x: 0., y: 0., width: 1000., height: 1000. };
                let mut frame = |clipped| page.spoken_frame(instance, identity, (u32::MAX, 0.), window, clipped).unwrap();
                (frame(false), frame(true))
            };
            assert_eq!(frames(), before);
            let packet = index.map_or(b"LPI1\x06\0\0\0\0".to_vec(), one);
            assert_eq!(send_to(id, 1, 12, &packet), accepted);
            assert_eq!(frames(), if accepted { after } else { before }, "{index:?}");
            assert!(!act(id, 12, &[1., 2.]));
            assert!(crate::free(id));
        }
    }

    #[test]
    fn the_steps_of_a_legend_come_before_its_named_actions() {
        let id = open("state shown = [\"a\", \"b\"]\nChartLegend(series: [[\"id\": \"a\", \"name\": \"Ann\"], [\"id\": \"b\", \"name\": \"Bob\"]], visible: $shown).accessibilityAction(\"Reset\") { shown = [\"a\", \"b\"] }");
        let shown = || crate::with_page_snapshot(id, |s| s.access[0].value.clone().unwrap()).unwrap();
        let answer = accessibility(id);
        let bytes = find::<Vec<u8>>(answer.id).unwrap();
        let mut list = 3u32.to_le_bytes().to_vec();
        for (action, index, name) in [(13, 0u32, "Ann"), (13, 1, "Bob"), (3, 0, "Reset")] {
            list.push(action);
            list.extend(index.to_le_bytes());
            list.extend((name.len() as u32).to_le_bytes());
            list.extend(name.as_bytes());
        }
        assert!(bytes.windows(list.len()).any(|part| part == list));
        assert!(crate::free(answer.id));
        assert!(send(id, 13, &one(1)));
        assert_eq!(shown(), "Ann");
        for bad in [0, 2, -1] {
            assert!(!send(id, 13, &one(bad)));
        }
        assert!(!act(id, 13, &[]));
        assert!(send(id, 3, &one(0)));
        assert_eq!(shown(), "Ann, Bob");
        assert!(crate::free(id));
    }

    #[test]
    fn the_cells_of_a_code_field_follow_its_segments() {
        let id = open("state code = \"5\"\nCodeField(count: 2, code: $code)");
        let answer = accessibility(id);
        let bytes = find::<Vec<u8>>(answer.id).unwrap();
        assert_eq!(bytes[36], Role::CodeField as u8);
        let mut end = [0u32, 0, 1 << 9 | 1 << 12, 2].map(u32::to_le_bytes).concat();
        for (name, digit, x) in [("Digit 1 of 2", "5", 56f64), ("Digit 2 of 2", "", 104.)] {
            for text in [name, digit] {
                end.extend((text.len() as u32).to_le_bytes());
                end.extend(text.as_bytes());
            }
            end.push(0);
            end.extend([x, 30., 40., 40.].map(f64::to_le_bytes).concat());
        }
        assert!(bytes.ends_with(&end), "{:?}", &bytes[36..]);
        assert!(crate::free(answer.id));
        assert!(!act(id, 0, &[0.; 4]));
        assert!(crate::free(id));
    }

    #[test]
    fn a_host_reads_what_its_page_says_by_itself() {
        let id = open("Rect().busy(true)");
        let told = |frame, time| {
            let answer = crate::page::speech(id, frame, time, false);
            let bytes = find::<Vec<u8>>(answer.id).unwrap().to_vec();
            assert!(crate::free(answer.id));
            bytes
        };
        let packet = |lines: &[(u32, &str)], next: Option<f64>| {
            let mut bytes = [b"LPA1".as_slice(), &(lines.len() as u32).to_le_bytes()].concat();
            for (part, text) in lines {
                bytes.extend(part.to_le_bytes());
                bytes.extend((text.len() as u32).to_le_bytes());
                bytes.extend(text.as_bytes());
            }
            bytes.push(u8::from(next.is_some()));
            bytes.extend(next.map_or(Vec::new(), |next| next.to_le_bytes().to_vec()));
            bytes
        };
        assert_eq!(told(1, 1.), packet(&[], Some(1.25)));
        assert_eq!(told(2, 1.25), packet(&[(u32::MAX, "Loading")], None));
        assert_eq!(crate::page::announce(id, "Отправлено"), Some(()));
        assert_eq!(told(3, 2.), packet(&[(u32::MAX, "Loading"), (u32::MAX - 1, "Отправлено")], Some(4.)));
        assert_eq!(told(4, 4.), packet(&[(u32::MAX, "Loading")], None));
        assert!(crate::free(id));
        assert_eq!(crate::page::announce(id, "Late"), None);
    }

    #[test]
    fn the_tokens_of_a_field_are_told_and_pressed() {
        let id = open("state shown = false\nstate q = \"\"\nif shown { TokenField(\"\", text: $q, tokens: [[\"id\": 1, \"title\": \"A\"], [\"id\": 1, \"title\": \"B\"]]).frame(width: 150, height: 40) }");
        {
            let handle = find::<PageHandle>(id).unwrap();
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            let size = loom_runtime::layout::box_model::Size { width: 10., height: 16. };
            for title in ["A", "B"] {
                let answers = (0..4).map(|instance| ((instance, 1, 150f64.to_bits()), loom_runtime::layout::engine::TextAnswer { size, reusable: true }));
                live.metrics.texts.insert(title.into(), answers.collect());
            }
            let shown = loom_runtime::session::Event::Set(loom_runtime::model::SlotId(0), Input::Bool(true));
            perform(live, live.surface, &[shown], &[], Output::Advance).unwrap();
            assert!(!live.metrics.missing);
        }
        let told = |chosen: Option<usize>| {
            let answer = accessibility(id);
            let bytes = find::<Vec<u8>>(answer.id).unwrap();
            assert_eq!(bytes[36], Role::Tokens as u8);
            let mut part = [1u32 << 5 | 1 << 12, 2].map(u32::to_le_bytes).concat();
            for (index, title) in [b'A', b'B'].into_iter().enumerate() {
                part.extend(1u32.to_le_bytes());
                part.extend([title, u8::from(chosen == Some(index))]);
            }
            assert_eq!(bytes.windows(part.len()).filter(|window| *window == part).count(), 1, "{:?}", &bytes[36..]);
            assert!(crate::free(answer.id));
        };
        told(None);
        assert!(act_on_one(id, 1));
        told(Some(1));
        for index in [2, -1] {
            assert!(!act_on_one(id, index));
        }
        assert!(!act(id, 0, &[0.; 4]));
        told(Some(1));
        assert!(crate::free(id));
    }

    #[test]
    fn disabled_hidden_and_read_only_time_pickers_reject_spoken_edits() {
        for (suffix, edits) in [
            (".disabled(true).onChange { t = newValue }", false),
            (".hidden(true).onChange { t = newValue }", false),
            ("", false),
            (".onChange { t = newValue }", true),
        ] {
            let id = open(&format!("state t = [\"hours\": 9, \"minutes\": 5]\nTimePicker(time: t){suffix}"));
            assert_eq!(act_on(id, 9, 0, Input::Int(1)), edits, "{suffix}");
            assert_eq!(act_on(id, 10, 1, Input::Double(35.)), edits, "{suffix}");
            let time = crate::with_page_snapshot(id, |s| {
                loom_runtime::controls::pickers::TimeValue::read(s.session.values(), s.session.state()[0]).unwrap()
            }).unwrap();
            assert_eq!((time.hours, time.minutes), if edits { (10, 35) } else { (9, 5) }, "{suffix}");
            assert!(crate::free(id));
        }
    }

    #[test]
    fn the_fields_of_a_time_picker_step_and_take_values() {
        let id = open("state t = [\"hours\": 23, \"minutes\": 5]\nTimePicker(time: t).onChange { t = newValue }");
        let told = |hours: f64, minutes: f64| {
            let answer = accessibility(id);
            let bytes = find::<Vec<u8>>(answer.id).unwrap();
            assert_eq!(bytes[36], Role::TimePicker as u8);
            let mut end = [0u32, 0, 1 << 7 | 1 << 9 | 1 << 11 | 1 << 12, 2].map(u32::to_le_bytes).concat();
            for (name, value, limit) in [("Hours", hours, 23f64), ("Minutes", minutes, 59.)] {
                end.extend((name.len() as u32).to_le_bytes());
                end.extend(name.as_bytes());
                end.extend([value, limit].map(f64::to_le_bytes).concat());
                end.push(0);
            }
            assert!(bytes.ends_with(&end), "{:?}", &bytes[36..]);
            assert!(crate::free(answer.id));
        };
        told(23., 5.);
        assert!(act_on(id, 9, 0, Input::Int(1)));
        told(0., 5.);
        assert!(act_on(id, 10, 1, Input::Double(80.)));
        told(0., 59.);
        for (field, up) in [(0, 2), (2, 1), (-1, 1)] {
            assert!(!act_on(id, 9, field, Input::Int(up)));
        }
        for (field, value) in [(1, 59.), (0, f64::NAN), (2, 1.)] {
            assert!(!act_on(id, 10, field, Input::Double(value)));
        }
        told(0., 59.);
        assert!(crate::free(id));
    }

    fn lit(id: u64) -> String {
        crate::with_page_snapshot(id, |s| {
            let Some(at) = s.layout.highlighted() else { return "-".to_owned() };
            s.layout.element(at as usize).map_or("gone".into(), |e| s.layout.id(s.session, e))
        }).unwrap()
    }

    fn rows(options: &str, log: &str) -> u64 {
        hosted(&format!(
            "state rows = [\"a\", \"b\", \"c\"]\nstate log = \"\"\nScrollView {{ VStack(alignment: .leading, spacing: 0) {{ for row in rows key row {{ Text(row).id(row).frame(width: 200, height: 30).hoverColor(\"accent\"){log} }} }}{options} }}.frame(width: 200, height: 160)"
        ))
    }

    fn drawn_at(id: u64, now: f64) -> [Input<'static>; 8] {
        let surface = [Input::Int(200), Input::Int(160), Input::Double(now), Input::Int(1), Input::Int(1), Input::Int(8), Input::Null, Input::Int(1)];
        requested(id, &[Input::Text("render"), Input::List(&surface), Input::List(&[])]);
        surface
    }

    fn send_at(id: u64, now: f64, y: f64, event: &[Input<'_>]) {
        let surface = drawn_at(id, now);
        hosted_input(id, &surface, 20., y, &[Input::List(event)]).unwrap();
    }

    fn move_to(id: u64, now: f64, y: f64) {
        send_at(id, now, y, &[Input::Int(2), Input::Double(20.), Input::Double(y), Input::Null, Input::Bool(false)]);
    }

    fn show(id: u64, rows: &[&str]) {
        let rows: Vec<_> = rows.iter().map(|&row| Input::Text(row)).collect();
        update_first_slot(id, Input::List(&rows));
    }

    #[test]
    fn a_resting_pointer_lights_the_row_that_comes_under_it() {
        for log in ["", ".onHover { log += str(hovering) + row + \",\" }"] {
            for (next, lights) in [(&["n", "a", "b", "c"][..], "a"), (&["b", "c"], "c"), (&["a", "c"], "c"), (&["n", "m", "k"], "m"), (&["a"], "-")] {
                let id = rows("", log);
                move_to(id, 1., 45.);
                assert_eq!(lit(id), "b");
                let heard = slot(id, 1);
                show(id, next);
                drawn_at(id, 2.);
                assert_eq!(lit(id), lights, "{next:?}");
                drawn_at(id, 3.);
                assert_eq!(lit(id), lights, "{next:?}");
                assert_eq!(slot(id, 1), heard);
                assert!(crate::free(id));
            }
        }
    }

    #[test]
    fn a_resting_pointer_follows_rows_that_slide() {
        let id = rows(".animation(.linear(duration: 0.4), value: rows)", "");
        move_to(id, 1., 45.);
        show(id, &["n", "a", "b", "c"]);
        for step in 0..=30 {
            drawn_at(id, 1.1 + f64::from(step) / 60.);
        }
        assert_eq!(lit(id), "a");
        assert!(crate::free(id));
    }

    #[test]
    fn a_pointer_that_left_or_holds_the_button_lights_no_new_row() {
        let id = rows("", "");
        move_to(id, 1., 45.);
        send_at(id, 2., 45., &[Input::Int(2)]);
        show(id, &["n", "a", "b", "c"]);
        drawn_at(id, 3.);
        assert_eq!(lit(id), "-");
        assert!(crate::free(id));

        for held in [vec![], vec![Input::Int(6), Input::Double(20.), Input::Double(15.), Input::Int(3)]] {
            let id = rows("", ".onTap {}");
            move_to(id, 1., 45.);
            send_at(id, 2., 45., &[Input::Int(0), Input::Double(20.), Input::Double(45.), Input::Int(1)]);
            if !held.is_empty() {
                send_at(id, 3., 15., &held);
            }
            show(id, &["a", "c"]);
            drawn_at(id, 4.);
            let kept = lit(id);
            assert_eq!(kept, if held.is_empty() { "-" } else { "a" });
            show(id, &["n", "a", "c"]);
            drawn_at(id, 5.);
            assert_eq!(lit(id), kept);
            send_at(id, 6., 15., &[Input::Int(1), Input::Double(20.), Input::Double(15.), Input::Null, Input::Bool(false)]);
            drawn_at(id, 7.);
            assert_eq!(lit(id), "n");
            show(id, &["a", "c"]);
            drawn_at(id, 8.);
            assert_eq!(lit(id), "a");
            assert!(crate::free(id));
        }
    }
}
