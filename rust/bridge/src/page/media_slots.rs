use super::{frame::Writer, host};
use loom_runtime::{layout::tree::Kind, model::Value, page::Page, session::Session};

pub(super) fn is_slot(session: &Session<'_>, at: usize) -> bool {
    let instances = session.instances();
    let Some(item) = instances.get(at) else { return false };
    if item.kind != Kind::Media as u8 { return false }
    let values = session.values();
    let name = |key| item.properties.slice(session.properties())?.iter().rev()
        .find(|p| p.key == key).and_then(|p| match p.value { Value::String(id) => values.string(id).ok(), _ => None });
    let Some(key) = name(29).filter(|key| !key.is_empty()) else { return false };
    let stays = name(48) == Some(key);
    let mut next = Some(at);
    while let Some(i) = next {
        let Some(parent) = instances.get(i) else { return false };
        if matches!(Kind::from_code(parent.kind), Some(Kind::Scroll | Kind::HScroll | Kind::Fits)) { return false }
        let Some(props) = parent.properties.slice(session.properties()) else { return false };
        if props.iter().any(|p| match p.key {
            22 | 46 | 146 | 147 => !matches!(p.value, Value::Int(1) | Value::Double(1.0)),
            41 | 42 | 58 | 97 | 192 | 201 | 237 | 259 => values.truth(p.value).unwrap_or(true),
            47 | 77 => !matches!(p.value, Value::Int(0) | Value::Double(0.0)),
            72 | 78 | 79 | 84 => p.value != Value::Null,
            73 | 81 | 116 if !stays && i != at => p.value != Value::Null,
            51 if !stays && i != at => matches!(p.value, Value::String(id) if values.string(id).map_or(true, |t| t.contains('|'))),
            _ => false,
        }) { return false }
        next = parent.parent.map(|n| n as usize);
    }
    true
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
    let order = if instances.iter().filter(|i| matches!(Kind::from_code(i.kind), Some(Kind::Media | Kind::TextField))).take(2).count() > 1 {
        page.snapshot().ok()?.layout.platform_paint_order()
    } else {
        instances.iter().enumerate().filter(|(_, i)| matches!(Kind::from_code(i.kind), Some(Kind::Media | Kind::TextField))).map(|(i, _)| i as u32).collect()
    };
    w.count(order.len())?;
    for at in order {
        let at = at as usize;
        let item = page.snapshot().ok()?.session.instances().get(at)?;
        w.byte(item.kind)?; w.put(&item.identity.0.to_le_bytes())?;
        if item.kind != Kind::Media as u8 { continue }
        let frame = page.control_frame(at as u32).ok()?;
        let session = page.snapshot().ok()?.session;
        let item = &session.instances()[at];
        if !is_slot(session, at) { return None }
        w.u32(item.node.0)?;
        w.put(&pin(session, at).to_le_bytes())?;
        w.floats(&[frame.x, frame.y, frame.width, frame.height])?;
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
