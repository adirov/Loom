use super::{Frame, Map, Node, Snapshot, Style};
use crate::page::{ControlResources, host::counter_text};

struct Glyph {
    name: String,
    bytes: Vec<u8>,
    at: f64,
    phase: f64,
    width: f64,
}

pub(super) struct Run {
    look: u64,
    resource: u64,
    scale: f64,
    width: f64,
    height: f64,
    glyphs: Vec<Glyph>,
}

#[derive(Default)]
pub(super) struct Cache(Map<u32, Run>);

impl Cache {
    pub(super) fn get(
        &mut self,
        page: &Snapshot<'_, '_>,
        labels: &mut ControlResources<'_>,
        instance: u32,
        text: &str,
        count: impl FnOnce() -> String,
        look: u64,
        scale: f64,
    ) -> Option<&Run> {
        if !text.is_ascii() || text.len() > 128 || text.len() < 2 {
            return None;
        }
        if look != 0
            && self
                .0
                .get(&instance)
                .is_some_and(|r| r.look == look && r.resource == page.resources && r.scale == scale)
        {
            return self.0.get(&instance);
        }
        let count = count();
        let whole = count == text;
        let breaks: Vec<_> = (1..text.len())
            .filter(|&i| !whole || text.as_bytes()[i - 1..=i].iter().any(u8::is_ascii_digit))
            .collect();
        let pieces = loom_motion::segments(text, &count, &breaks);
        if pieces.len() < 2 {
            return None;
        }
        let metrics = labels.line_carets(counter_text(page, instance, text, Some(0.))?)?;
        let [width, height, edges @ ..] = metrics.as_slice() else {
            return None;
        };
        if edges.len() != text.len() || *height <= 0. || edges.windows(2).any(|w| w[0] > w[1]) {
            return None;
        }
        let mut glyphs = Vec::with_capacity(pieces.len());
        let mut from = 0;
        for piece in pieces {
            let edge = *edges.get(from)?;
            let at = (edge * scale).floor() / scale;
            from += piece.text.len();
            let advance = edges.get(from).unwrap_or(width) - edge;
            let bytes = counter_text(page, instance, &piece.text, Some(edge - at))?;
            glyphs.push(Glyph {
                name: piece.text,
                bytes,
                at,
                phase: edge - at,
                width: advance.ceil() + 4.,
            });
        }
        if self.0.len() >= 32 {
            self.0.clear();
        }
        self.0.insert(
            instance,
            Run {
                look,
                resource: page.resources,
                scale,
                width: *width,
                height: *height,
                glyphs,
            },
        );
        self.0.get(&instance)
    }
}

impl Run {
    pub(super) fn fits(&self, style: &Style) -> bool {
        self.width <= style.frame[2] + 0.5
    }

    pub(super) fn parts(
        &self,
        style: &Style,
        labels: &mut ControlResources<'_>,
        instance: u32,
        identity: u64,
        names: &mut Vec<String>,
    ) -> impl Iterator<Item = Option<Node>> {
        let [x, y, w, h] = style.frame;
        let dx = match style.flags {
            1 => ((w - self.width) / 2.).round(),
            2 => w - self.width,
            _ => 0.,
        };
        let y = y + ((h - self.height) / 2.).round().max(0.);
        self.glyphs.iter().map(move |g| {
            let mut glyph = style.clone();
            glyph.flags = 0;
            glyph.args[2] = 1.;
            glyph.args[4] = g.phase;
            glyph.args[5] = self.scale;
            glyph.rect(Frame {
                x: x + dx.max(0.) + g.at,
                y,
                width: g.width,
                height: self.height,
            });
            let mut name = names.pop().unwrap_or_default();
            name.push_str(&g.name);
            Some(Node {
                name,
                instance,
                identity,
                look: self.look,
                resource: self.resource,
                resource_instance: labels.keep_copy(&g.bytes)?,
                style: glyph,
                ..Node::default()
            })
        })
    }
}

#[test]
fn a_native_download_counter_changes_digits_without_driving_the_page_clock() {
    use super::Presenter;
    use crate::page::{Output, host::tests::hosted_document, motion_tests, step};

    let document = motion_tests::test_document(r#"
        state high = false
        Text(high ? "8" : "2").font(size: 10).counter()
    "#);
    let page = motion_tests::hosted(hosted_document(&document, 1));
    let mut presenter = Presenter::default();
    let mut wakes = 0;
    for high in [false, true, false, true] {
        let packet = motion_tests::packet(Some(high), None);
        assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
        let tree = crate::page::with_display(page, |s, labels| {
            wakes += usize::from(s.moves_on);
            presenter.collect_frame(s, 2., &mut None, Some(labels))
        }).flatten().unwrap();
        let digit = tree.nodes.iter().map(|(_, n)| n).find(|n| n.style.kind == 9).unwrap();
        assert_eq!(digit.name, if high { "8" } else { "2" });
        assert_ne!(digit.resource_instance, 0);
    }
    assert!(crate::free(page));
    assert_eq!(wakes, 0);
}

#[test]
fn counter_glyphs_use_one_line_of_tabular_digits_without_replacing_the_control() {
    use super::Presenter;
    use crate::page::{host::tests::hosted_document, motion_tests::test_document};

    let page = hosted_document(
        &test_document(
            r#"VStack {
        Text("25").font(size: 16).counter(count: 25)
        Text("00:06").counter(reversed: true)
        Text("Ordinary")
    }"#,
        ),
        1,
    );
    let mut presenter = Presenter::default();
    let tree = crate::page::with_display(page, |s, labels| {
        presenter.collect_frame(s, 2., &mut None, Some(labels))
    })
    .flatten()
    .unwrap();
    let nodes: Vec<_> = tree
        .nodes
        .iter()
        .map(|(_, n)| n)
        .filter(|n| n.style.kind == 9)
        .collect();
    let [first, time, ordinary] = nodes[..] else {
        panic!()
    };
    assert_eq!(ordinary.resource_instance, 0);
    for (node, text) in [(first, "25"), (time, "00:06")] {
        assert_eq!(node.name, text);
        assert_ne!(node.resource_instance, 0);
        let bytes = |instance| {
            let mut buf = [0; 256];
            let row = crate::page::element_into(page, instance, &mut buf);
            assert_eq!(row.state, crate::DONE);
            buf[..row.length].to_vec()
        };
        let glyphs = bytes(node.resource_instance);
        assert!(glyphs.windows(6).any(|s| s == b"digits"));
        assert!(glyphs.windows(4).any(|s| s == [27, 0, 3, 1]));
        assert!(!glyphs.windows(2).any(|s| s == [131, 0]));
        assert!(bytes(node.instance).windows(2).any(|s| s == [131, 0]));
    }
    assert!(crate::free(page));
}

#[test]
fn tabular_digits_preserve_each_subpixel_phase_and_the_trailing_edge() {
    use super::Presenter;
    use crate::page::{host::tests::hosted_document, motion_tests::test_document};
    let page = hosted_document(
        &test_document(r#"Text("100%").counter().textAlign(.trailing)"#),
        14,
    );
    let mut presenter = Presenter::default();
    let tree = crate::page::with_display(page, |s, labels| {
        presenter.collect_frame(s, 2., &mut None, Some(labels))
    })
    .flatten()
    .unwrap();
    let text: Vec<_> = tree
        .nodes
        .iter()
        .map(|(_, n)| n)
        .filter(|n| n.style.kind == 9)
        .collect();
    assert_eq!(
        text.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(),
        ["1", "0", "0", "%"]
    );
    assert_eq!(
        text.iter().map(|n| n.style.args[4]).collect::<Vec<_>>(),
        [0., 0.25, 0., 0.25]
    );
    assert_eq!(
        text.iter().map(|n| n.style.frame[0]).collect::<Vec<_>>(),
        [280., 288., 296.5, 304.5]
    );
    assert!(crate::free(page));
}

#[test]
fn reused_label_slots_replace_longer_rows_and_discard_missing_glyphs() {
    use crate::page::{
        element_into, host::tests::hosted_document, motion_tests::test_document, with_display,
    };
    let page = hosted_document(&test_document("Text(\"123\").counter()"), 14);
    let (first, last) = with_display(page, |_, labels| {
        labels.clear();
        (
            labels.keep(vec![1; 40]).unwrap(),
            labels.keep_copy(&[2; 20]).unwrap(),
        )
    })
    .unwrap();
    let slot = with_display(page, |_, labels| {
        labels.clear();
        labels.keep_copy(&[3, 4]).unwrap()
    })
    .unwrap();
    assert_eq!(slot, first);
    let mut buf = [0; 64];
    let answer = element_into(page, slot, &mut buf);
    assert_eq!(answer.state, crate::DONE);
    assert_eq!(&buf[..answer.length], [3, 4]);
    assert_eq!(element_into(page, last, &mut buf).state, crate::REFUSED);
    assert!(crate::free(page));
}

#[test]
fn counter_literals_share_a_label_and_digits_keep_their_own_carets() {
    use super::Presenter;
    use crate::page::{
        element_into, host::tests::hosted_document, motion_tests::test_document, with_display,
    };
    let page = hosted_document(&test_document(r#"Text("AB12").kerning(1.5).counter()"#), 14);
    let mut presenter = Presenter::default();
    let tree = with_display(page, |s, labels| {
        presenter.collect_frame(s, 2., &mut None, Some(labels))
    })
    .flatten()
    .unwrap();
    let parts = tree
        .nodes
        .iter()
        .map(|(_, n)| n)
        .filter(|n| n.style.kind == 9)
        .collect::<Vec<_>>();
    assert_eq!(
        parts.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(),
        ["AB", "1", "2"]
    );
    assert_eq!(parts[2].style.args[4], 0.25);
    for part in parts {
        let mut bytes = [0; 256];
        let row = element_into(page, part.resource_instance, &mut bytes);
        assert_eq!(row.state, crate::DONE);
        assert!(
            !bytes[..row.length]
                .windows(2)
                .any(|pair| pair == 271u16.to_le_bytes())
        );
    }
    assert!(crate::free(page));
}
