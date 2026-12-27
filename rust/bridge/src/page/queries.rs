use super::{PageHandle, find, frame::Writer, host, number};
use loom_runtime::{controls::Point, session::Input};

pub(super) fn query(id: u64, request: &[Input<'_>]) -> Option<Vec<u8>> {
    let handle = find::<PageHandle>(id)?;
    let mut guard = handle.try_lock().ok()?;
    let page = &mut guard.as_mut()?.page;
    let mut w = Writer(Vec::new());
    match *request {
        [Input::Text("control"), x, y] => {
            let point = Point { x: number(x)?, y: number(y)? };
            w.byte(page.control_hit(point).ok()?.is_some().into())?;
        }
        [Input::Text("tap"), x, y] => {
            let point = Point { x: number(x)?, y: number(y)? };
            let hit = page.control_hit(point).ok()??;
            let at = hit.instance;
            let frame = page.control_frame(at).ok()?;
            let session = page.snapshot().ok()?.session;
            let item = session.instances().get(at as usize)?;
            let locals = session.instance_locals(at)?;
            w.put(&item.identity.0.to_le_bytes())?;
            w.u32(item.node.0)?;
            w.floats(&[hit.point.x, hit.point.y, frame.x, frame.y, frame.width, frame.height])?;
            w.count(locals.len())?;
            for &value in locals {
                w.value(session.values(), value, 0)?;
            }
            host::append_element(session, at, &mut w.0)?;
        }
        [Input::Text("text"), x, y] => {
            let point = Point { x: number(x)?, y: number(y)? };
            let hit = page.text_hit(point).ok()??;
            let snapshot = page.snapshot().ok()?;
            let item = snapshot.session.instances().get(hit.instance as usize)?;
            w.u32(item.node.0)?;
            w.floats(&[hit.point.x, hit.point.y])?;
        }
        [Input::Text("read")] => {
            use loom_runtime::access::Role;
            for node in page.read_accessibility().ok()? {
                if node.parent.is_some() || node.number.is_some() || node.value.is_some() || node.on.is_some() {
                    return None;
                }
                let role = match node.role {
                    Role::Button => 1,
                    Role::StaticText => 2,
                    _ => return None,
                };
                let item = page.snapshot().ok()?.session.instances().get(node.instance as usize)?;
                w.put(&item.identity.0.to_le_bytes())?;
                w.byte(role)?;
                w.byte(node.enabled.into())?;
                w.string(&node.label)?;
                w.string(&node.help)?;
                let f = page.control_frame(node.instance).ok()?;
                w.floats(&[f.x, f.y, f.width, f.height])?;
            }
        }
        [Input::Text("rows"), Input::Int(instance), slide] => {
            let snapshot = page.snapshot().ok()?;
            let scroll = snapshot.layout.element(usize::try_from(instance).ok()?)?;
            let (node, range) = snapshot.layout.visible_rows(scroll, number(slide)?)?;
            w.u32(node)?;
            w.count(range.start)?;
            w.count(range.end)?;
        }
        [Input::Text("frame"), Input::Text(name)] => {
            let at = page.named_instance(name)?;
            let f = page.control_frame(at).ok()?;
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
        _ => return None,
    }
    Some(w.0)
}
