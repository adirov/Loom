use super::{Measurements, Size, frame::Writer, host};
use loom_runtime::{
    layout::{page::PageLayout, tree::Kind},
    session::Session,
};

pub(super) fn inspect(session: &Session<'_>, host: &mut Measurements, surface: &super::Surface, width: f64, out: &mut Writer) -> Option<()> {
    if !(width.is_finite() && width > 0.) {
        return None;
    }
    let mut layout = PageLayout::default();
    surface.apply_grid(&mut layout);
    layout.theme = session.theme(surface.dark);
    layout.fields = surface.fields;
    let proposal = Size { width, height: f64::INFINITY };
    let measured = layout.measure_root(session, host, proposal).ok()?;
    if !measured.width.is_finite() || !measured.height.is_finite() || measured.width <= 0. || measured.height <= 0. {
        return None;
    }
    let size = Size { width: width.min(measured.width.ceil()), height: measured.height.ceil() };
    layout.layout(session, host, size).ok()?;
    out.floats(&[size.width, size.height])?;
    let tree = &layout.layout.tree;
    let items = session.instances();
    let mut origins = Vec::with_capacity(items.len());
    let mut bytes = Vec::new();
    for (at, item) in items.iter().enumerate() {
        let (x, y) = match item.parent {
            Some(parent) => *origins.get(parent as usize)?,
            None => (0., 0.),
        };
        let element = layout.element(at)?;
        if !tree.is_live(element) || tree.is_lazy(element) {
            return None;
        }
        let node = tree.n(element);
        if node.kind.transparent() {
            origins.push((x, y));
            continue;
        }
        let f = node.frame;
        let origin = (x + f.x, y + f.y);
        origins.push(origin);
        let rect = [origin.0, origin.1, f.width, f.height];
        if !rect.iter().all(|n| n.is_finite()) {
            return None;
        }
        out.floats(&rect)?;
        let leaf = items.get(at + 1).is_none_or(|child| child.parent != Some(at as u32));
        out.byte(u8::from(leaf))?;
        let props = item.properties.slice(session.properties())?;
        if let Some(id) = props.iter().rev().find(|p| p.key == 48) {
            out.string(&session.values().text(id.value).ok()?)?;
        } else {
            out.string("")?;
        }
        bytes.clear();
        if node.kind == Kind::Text {
            host::append_element(session, at as u32, &mut bytes)?;
        }
        out.count(bytes.len())?;
        out.put(&bytes)?;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::super::{host, motion_tests::test_document, queries::query};
    use loom_runtime::session::Input;

    #[test]
    fn offscreen_frames_follow_transparent_parents_and_keep_text_and_leaf_ids() {
        let document = test_document(r#"state open = true
VStack(spacing: 3) {
    Rect().frame(width: 82, height: 9).id("top")
    if open {
        VStack(spacing: 0) {
            Text("Caption").id("caption")
        }.padding(top: 4).id("toggle")
    }
}.padding(top: 5)"#);
        let hex: String = document.iter().map(|b| format!("{b:02x}")).collect();
        let id = host::tests::hosted(&hex, 1);
        let read = |width| query(id, &[Input::Text("offscreen"), Input::Double(width)]);
        assert!(read(0.).is_none());
        assert!(read(f64::INFINITY).is_none());
        let before = query(id, &[Input::Text("frame"), Input::Text("caption")]).unwrap();
        let bytes = read(160.).unwrap();
        let float = |at| f64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        let count = |at| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        assert_eq!((float(0), float(8)), (82., 37.));
        let mut at = 16;
        for (name, top, leaf) in [("", 0., false), ("top", 5., true), ("toggle", 17., false), ("caption", 21., true)] {
            assert_eq!(float(at + 8), top);
            assert_eq!(bytes[at + 32], u8::from(leaf));
            let len = count(at + 33);
            at += 37;
            assert_eq!(&bytes[at..at + len], name.as_bytes());
            at += len;
            let text = count(at);
            at += 4;
            if name == "caption" {
                assert!(bytes[at..at + text].windows(7).any(|s| s == b"Caption"));
            } else {
                assert_eq!(text, 0);
            }
            at += text;
        }
        assert_eq!(at, bytes.len());
        assert_eq!(query(id, &[Input::Text("frame"), Input::Text("caption")]).unwrap(), before);
        assert!(crate::free(id));
    }
}
