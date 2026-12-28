use super::{frame::Writer, host};
use loom_runtime::{layout::tree::Kind, model::Value, page::{Page, Snapshot}, session::Session};

#[derive(Default)]
struct Ancestry {
    moves: bool,
    raised: bool,
    opacity: f64,
    scrolls: Vec<u32>,
    clips: Vec<Clip>,
}

struct Clip {
    depth: u32,
    kind: u8,
    owner: u32,
    corners: Value,
    path: Value,
    radius: f64,
}

fn text<'a>(session: &'a Session<'_>, at: usize, key: u16) -> Option<&'a str> {
    session.instances().get(at)?.properties.slice(session.properties())?.iter().rev()
        .find(|p| p.key == key).and_then(|p| match p.value { Value::String(id) => session.values().string(id).ok(), _ => None })
}

pub(super) fn is_layer(session: &Session<'_>, at: usize) -> bool {
    session.instances().get(at).is_some_and(|item| item.kind == Kind::Media as u8)
        && text(session, at, 29).is_some_and(|source| source.starts_with("layer:"))
}

pub(super) fn is_slot(page: &Snapshot<'_, '_>, at: usize) -> bool { ancestry(page, at).is_some() }

fn ancestry(page: &Snapshot<'_, '_>, at: usize) -> Option<Ancestry> {
    let session = page.session;
    let instances = session.instances();
    if instances.get(at)?.kind != Kind::Media as u8 { return None }
    let values = session.values();
    let stays = text(session, at, 29).is_some_and(|key| !key.is_empty() && text(session, at, 48) == Some(key));
    let mut found = Ancestry { opacity: 1., ..Default::default() };
    let mut next = Some(at);
    while let Some(i) = next {
        let parent = instances.get(i)?;
        let props = parent.properties.slice(session.properties())?;
        let (mut clips, mut corners, mut path, mut radius) = (false, Value::Null, Value::Null, 0.);
        for p in props {
            let number = || values.double(p.value);
            match p.key {
                22 => found.opacity *= page.layout.element(i).and_then(|e| page.layout.moving_opacity(e)).or_else(number)?,
                19 => radius = number().unwrap_or(0.),
                109 => corners = p.value,
                42 => clips = values.truth(p.value).ok()?,
                201 => found.raised |= values.truth(p.value).unwrap_or(true),
                41 | 58 | 97 | 237 | 259 if values.truth(p.value).unwrap_or(true) => return None,
                79 => {
                    path = values.lookup(p.value, "path").unwrap_or(Value::Null);
                    let is_drawn = |field| values.lookup(p.value, field).is_ok_and(|v| v != Value::Null);
                    if path != Value::Null && ["stroke", "outline"].into_iter().any(is_drawn) { return None }
                }
                78 if p.value != Value::Null => return None,
                46 | 146 | 147 => found.moves |= number() != Some(1.),
                47 | 77 => found.moves |= number() != Some(0.),
                host::KEYFRAMES_KEY => found.moves |= match p.value {
                    Value::Null => false,
                    Value::Record(id) => values.record(id).ok()?.1.iter().any(|sample| match sample {
                        Value::List(range) => range.count != 0,
                        Value::Record(_) | Value::Spans(_) => true,
                        _ => false,
                    }),
                    _ => true,
                },
                84 => found.moves |= p.value != Value::Null,
                81 | 116 if !stays && i != at => found.moves |= p.value != Value::Null && number() != Some(1.),
                73 if !stays && i != at && p.value != Value::Null => return None,
                51 if !stays && i != at && matches!(p.value, Value::String(id) if values.string(id).map_or(true, |t| t.contains('|'))) => return None,
                _ => {}
            }
        }
        let kind = Kind::from_code(parent.kind);
        if kind == Some(Kind::Fits) { return None }
        if clips && i != at { found.clips.push(Clip { depth: found.scrolls.len() as u32, kind: 0, owner: i as u32, corners, path, radius }) }
        if let Some(scroll @ (Kind::Scroll | Kind::HScroll)) = kind {
            found.scrolls.push(i as u32);
            found.clips.push(Clip { depth: found.scrolls.len() as u32, kind: 1 + u8::from(scroll == Kind::Scroll), owner: i as u32, corners: Value::Null, path: Value::Null, radius: 0. });
        }
        next = parent.parent.map(|n| n as usize);
    }
    Some(found)
}

fn pin(session: &Session<'_>, at: usize) -> u64 {
    let instances = session.instances();
    let mut next = Some(at);
    while let Some(instance) = next.and_then(|i| instances.get(i)) {
        let held = instance.properties.slice(session.properties()).and_then(|props| props.iter().rev().find(|p| p.key == 292 && p.action.is_none()));
        if held.is_some_and(|p| p.value != Value::Null) { return instance.identity.0 }
        next = instance.parent.map(|n| n as usize);
    }
    0
}

pub(super) fn write(page: &mut Page<'_>, w: &mut Writer) -> Option<()> {
    let session = page.snapshot().ok()?.session;
    let instances = session.instances();
    let mut order = if instances.iter().filter(|i| matches!(Kind::from_code(i.kind), Some(Kind::Media | Kind::TextField))).take(2).count() > 1 {
        page.snapshot().ok()?.layout.platform_paint_order()
    } else {
        instances.iter().enumerate().filter(|(_, i)| matches!(Kind::from_code(i.kind), Some(Kind::Media | Kind::TextField))).map(|(i, _)| i as u32).collect()
    };
    order.retain(|&at| !is_layer(session, at as usize));
    let order: Vec<_> = order.into_iter().filter(|&at| !page.is_on_hidden_page(at)).collect();
    w.count(order.len())?;
    for at in order {
        let at = at as usize;
        let item = page.snapshot().ok()?.session.instances().get(at)?;
        w.byte(item.kind)?; w.put(&item.identity.0.to_le_bytes())?;
        if item.kind != Kind::Media as u8 { continue }
        let found = ancestry(&page.snapshot().ok()?, at)?;
        let frame = page.inspected_frame(at as u32).ok()?;
        let clips = found.clips.iter().map(|clip| page.inspected_frame(clip.owner)).collect::<Result<Vec<_>, _>>().ok()?;
        let session = page.snapshot().ok()?.session;
        let item = &session.instances()[at];
        w.u32(item.node.0)?;
        w.put(&pin(session, at).to_le_bytes())?;
        w.floats(&[frame.x, frame.y, frame.width, frame.height, found.opacity])?;
        w.byte(u8::from(found.moves) | u8::from(found.raised) << 1)?;
        w.count(found.scrolls.len())?;
        for scroll in found.scrolls { w.u32(scroll)?; }
        w.count(clips.len())?;
        for (clip, frame) in found.clips.iter().zip(clips) {
            w.byte(clip.kind)?; w.u32(clip.depth)?;
            w.floats(&[frame.x, frame.y, frame.width, frame.height, clip.radius])?;
            w.value(session.values(), clip.corners, 0)?;
            w.value(session.values(), clip.path, 0)?;
        }
        let locals = session.instance_locals(at as u32)?;
        w.count(locals.len())?;
        for &v in locals { w.value(session.values(), v, 0)?; }
        let mut style = Vec::new();
        host::append_element(session, at as u32, &mut style)?;
        w.count(style.len())?;
        w.put(&style)?;
    }
    Some(())
}

#[test]
fn an_editor_only_follows_keyframes_with_samples() {
    for (opacity, moving) in [("[]", false), ("[0, 1]", true)] {
        let id = super::motion_tests::test_page(&format!(r#"ZStack {{
            Media("editor").frame(width: 90, height: 28).id("editor")
        }}.keyframes(opacity: {opacity}, duration: 0.2, curve: "easeOut", restart: 0)"#));
        {
            let page = super::find::<super::PageHandle>(id).unwrap();
            let guard = page.lock().unwrap();
            let page = guard.as_ref().unwrap().page.snapshot().unwrap();
            let at = page.session.instances().iter().position(|item| item.kind == Kind::Media as u8).unwrap();
            assert_eq!(ancestry(&page, at).unwrap().moves, moving);
        }
        assert!(crate::free(id));
    }
}
