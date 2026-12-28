use super::{Event, Input, LivePage, Session, Value, frame::Writer, list, number, text};
use crate::{flight, mac_display, scroll::ControlRect};
use loom_runtime::{
    layout::{
        style::flag,
        tree::{Kind, NIL},
    },
    page::Snapshot,
};
use std::collections::HashSet;

const FLIGHT_TARGET: u16 = 274;
const ON_FLIGHT: u16 = 275;

struct Target {
    identity: u64,
    handler: Option<u32>,
    frame: ControlRect,
    content: ControlRect,
    hold: f64,
}

fn matches(session: &Session<'_>, at: usize, name: Option<&str>) -> Option<(f64, ControlRect)> {
    let props = session.instances()[at].properties.slice(session.properties())?;
    let Value::Record(record) = props.iter().rev().find(|p| p.key == FLIGHT_TARGET)?.value else {
        return None;
    };
    let values = session.values();
    let (keys, fields) = values.record(record).ok()?;
    let field = |key| {
        fields
            .get(keys.iter().position(|&id| values.string(id).ok() == Some(key))?)
            .copied()
    };
    let Value::String(id) = field("id")? else { return None };
    let id = values.string(id).ok()?;
    if id.is_empty() || name.is_some_and(|name| id != name) {
        return None;
    }
    let hold = field("hold")
        .and_then(|v| values.double(v))
        .filter(|v| v.is_finite())
        .unwrap_or(0.5)
        .clamp(0., 5.);
    let mut inset = ControlRect::default();
    if let Some(Value::List(range)) = field("content")
        && let &[x, y, w, h] = values.list(range).ok()?
    {
        inset = flight::target(&[x, y, w, h].map(|v| values.double(v).unwrap_or(f64::NAN)));
    }
    Some((hold, inset))
}

pub(crate) fn origin(s: &Snapshot<'_, '_>, at: usize) -> Option<f64> {
    matches(s.session, at, None)?;
    Some(mac_display::frame_on_page(&s.layout.layout.tree, s.layout.element(at)?).y)
}

fn handler(session: &Session<'_>, mut at: u32) -> Option<u32> {
    loop {
        let item = session.instances().get(at as usize)?;
        let props = item.properties.slice(session.properties())?;
        if props.iter().any(|p| p.key == ON_FLIGHT && p.action.is_some()) {
            return Some(at);
        }
        at = item.parent?;
    }
}

fn at_bottom(s: &Snapshot<'_, '_>, element: u32) -> bool {
    let tree = &s.layout.layout.tree;
    tree.anchors_bottom(element)
        && tree
            .scroll(element)
            .is_some_and(|scroll| scroll.content.height - tree.n(element).frame.height - scroll.offset.y <= 0.5)
}

fn place(s: &Snapshot<'_, '_>, at: usize, known: Option<&HashSet<u64>>) -> Option<(ControlRect, bool)> {
    let tree = &s.layout.layout.tree;
    let element = s.layout.element(at)?;
    let frame: ControlRect = mac_display::frame_on_page(tree, element).into();
    let mut exposed = true;
    let mut ancestor = element;
    while ancestor != NIL {
        if !tree.is_live(ancestor) || tree.style(ancestor).has(flag::HIDDEN) {
            return None;
        }
        if ancestor != element
            && tree.n(ancestor).kind == Kind::Scroll
            && let Some(scroll) = tree.scroll(ancestor)
        {
            let mut viewport: ControlRect = mac_display::frame_on_page(tree, ancestor).into();
            viewport.y += scroll.inset_top;
            viewport.height -= scroll.inset_top + scroll.inset_bottom;
            exposed &= flight::accepts(frame, viewport);
            if tree.anchors_bottom(ancestor)
                && let Some(known) = known
                && let Some(owner) = s.layout.instance(ancestor)
                && known.contains(&s.session.instances()[owner as usize].identity.0)
            {
                exposed &= at_bottom(s, ancestor);
            }
        }
        ancestor = tree.n(ancestor).parent;
    }
    Some((frame, exposed))
}

pub(super) fn known(s: &Snapshot<'_, '_>, name: &str, out: &mut Writer) -> Option<()> {
    for (at, item) in s.session.instances().iter().enumerate() {
        if matches(s.session, at, Some(name)).is_some()
            || (item.kind == Kind::Scroll as u8 && s.layout.element(at).is_some_and(|element| at_bottom(s, element)))
        {
            out.u64(item.identity.0)?;
        }
    }
    Some(())
}

pub(super) fn route(s: &Snapshot<'_, '_>, identity: u64, out: &mut Writer) -> Option<()> {
    let items = s.session.instances();
    let at = items.iter().position(|item| item.identity.0 == identity)?;
    let (frame, _) = place(s, at, None)?;
    out.u32(items[at].node.0)?;
    out.u32(mac_display::name(items, at))?;
    out.floats(&[frame.x, frame.y, frame.width, frame.height])
}

fn rect(value: Input<'_>) -> Option<ControlRect> {
    let &[x, y, w, h] = list(value)? else { return None };
    let r = flight::target(&[number(x)?, number(y)?, number(w)?, number(h)?]);
    flight::visible(r).then_some(r)
}

fn local(r: ControlRect, frame: ControlRect) -> [(&'static str, Input<'static>); 4] {
    [
        ("x", Input::Double(r.x - frame.x)),
        ("y", Input::Double(r.y - frame.y)),
        ("w", Input::Double(r.width)),
        ("h", Input::Double(r.height)),
    ]
}

pub(super) fn deliver(live: &mut LivePage, args: &[Input<'_>], out: &mut Writer) -> Option<()> {
    let &[
        Input::Text(name),
        since,
        source,
        image,
        radius,
        ghost,
        Input::List(anchors),
        visible,
        Input::List(known),
    ] = args
    else {
        return None;
    };
    let (source, image, visible) = (rect(source)?, rect(image)?, rect(visible)?);
    let known = known
        .iter()
        .filter_map(|k| match k {
            Input::Int(n) => Some(*n as u64),
            _ => None,
        })
        .collect::<HashSet<_>>();
    let s = live.page.snapshot().ok()?;
    let mut spots = Vec::new();
    if !live.surface.reduces_motion {
        for (at, item) in s.session.instances().iter().enumerate() {
            let Some((hold, inset)) = matches(s.session, at, Some(name)) else {
                continue;
            };
            if known.contains(&item.identity.0) {
                continue;
            }
            let Some((frame, exposed)) = place(&s, at, Some(&known)) else {
                continue;
            };
            if !exposed || spots.len() == mac_display::MOST_ROUTES || !flight::accepts(frame, visible) {
                return out.count(0);
            }
            let content = flight::content(inset, frame);
            spots.push(Target {
                identity: item.identity.0,
                handler: handler(s.session, at as u32),
                frame,
                content,
                hold,
            });
        }
    }
    out.count(spots.len())?;
    let Some(bounds) = spots.iter().map(|t| t.content).reduce(|a, b| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        ControlRect {
            x,
            y,
            width: (a.x + a.width).max(b.x + b.width) - x,
            height: (a.y + a.height).max(b.y + b.height) - y,
        }
    }) else {
        return Some(());
    };
    let anchors = anchors
        .iter()
        .map(|&point| {
            let &[key, x, y] = list(point)? else { return None };
            Some((text(key)?, number(x)?, number(y)?))
        })
        .collect::<Option<Vec<_>>>()?;
    for (index, spot) in spots.iter().enumerate() {
        out.u64(spot.identity)?;
        out.floats(&[spot.hold])?;
        let Some(instance) = spot.handler else { continue };
        let frame = spot.frame;
        let points: Vec<_> = anchors
            .iter()
            .map(|&(_, x, y)| [("x", Input::Double(x - frame.x)), ("y", Input::Double(y - frame.y))])
            .collect();
        let keys: Vec<_> = anchors
            .iter()
            .zip(&points)
            .map(|(&(key, _, _), p)| (key, Input::Record(p)))
            .collect();
        let [x, y, w, h] = local(source, frame);
        let landing = Input::Record(&[
            x,
            y,
            w,
            h,
            ("since", since),
            ("r", radius),
            ("tw", Input::Double(frame.width)),
            ("th", Input::Double(frame.height)),
            ("anchors", Input::Record(&keys)),
            ("ghost", ghost),
            ("snapshot", Input::Record(&local(image, frame))),
            ("content", Input::Record(&local(spot.content, frame))),
            ("union", Input::Record(&local(bounds, frame))),
            ("count", Input::Int(spots.len() as i64)),
            ("index", Input::Int(index as i64)),
            ("id", Input::Text(name)),
        ]);
        live.page
            .with_session(|session| {
                let event = Event::ActivateWith {
                    instance,
                    property: ON_FLIGHT,
                    arguments: &[landing],
                };
                session.project(|session| session.step(&[event]))
            })
            .ok()?;
    }
    Some(())
}
