use super::{Frame, Node, PathRows, Place, Tree};
use loom_runtime::display::glass_wave::{Sample, WavePath};
use loom_vectors::path::{CLOSE, CUBIC, LINE, MOVE};

#[derive(Default)]
struct Trace {
    path: Vec<[f64; 7]>,
    shadows: Vec<(PathRows, f64)>,
}

impl Trace {
    fn close(&mut self) -> PathRows {
        self.path.push([f64::from(CLOSE), 0., 0., 0., 0., 0., 0.]);
        PathRows::Owned(std::mem::take(&mut self.path))
    }
}

impl WavePath for Trace {
    fn begin(&mut self, [x, y]: [f64; 2]) {
        self.path.push([f64::from(MOVE), x, y, 0., 0., 0., 0.]);
    }

    fn line(&mut self, x: f64, y: f64) {
        self.path.push([f64::from(LINE), x, y, 0., 0., 0., 0.]);
    }

    fn cubic(&mut self, [ax, ay]: [f64; 2], [bx, by]: [f64; 2], [x, y]: [f64; 2]) {
        self.path.push([f64::from(CUBIC), ax, ay, bx, by, x, y]);
    }

    fn shadow_fill(&mut self, alpha: f64) {
        let shadow = self.close();
        self.shadows.push((shadow, alpha));
    }
}

pub(super) fn layers(
    sample: &Sample,
    frame: Frame,
    identity: u64,
    instance: u32,
    tree: &mut Tree,
    reserve: &mut impl FnMut(u64, u32) -> Option<(Place, u64)>,
) -> Option<Vec<u64>> {
    let mut children = tree.take_children();
    let mut trace = Trace::default();
    let node = |kind| {
        let mut node = Node { identity, instance, ..Default::default() };
        node.style.kind = kind;
        node.style.rect(frame);
        node
    };
    for (index, crest) in sample.crests.iter().enumerate() {
        if !trace.crest(sample, index, crest, frame.width, 1.) {
            continue;
        }
        for (path, alpha) in trace.shadows.drain(..) {
            let mut shadow = node(20);
            shadow.path = path;
            shadow.style.flags = 4;
            shadow.style.color[3] = alpha;
            let (place, id) = reserve(identity, shadow.style.kind)?;
            tree.add(id, shadow, place);
            children.push(id);
        }
        let mut paint = node(15);
        paint.style.args[..4].copy_from_slice(&[0., 0.5, 2., 0.5]);
        paint.stops = tree.take_stops();
        for (at, [r, g, b, _]) in [0., 1.].into_iter().zip(sample.colors) {
            paint.stops.push([at, r, g, b, crest.opacity]);
        }
        let (place, ink) = reserve(identity, paint.style.kind)?;
        tree.add(ink, paint, place);
        let mut mask = node(21);
        mask.path = trace.close();
        mask.style.flags = 4;
        mask.style.color = [1.; 4];
        mask.children = tree.take_children();
        mask.children.push(ink);
        let (place, id) = reserve(identity, mask.style.kind)?;
        tree.add(id, mask, place);
        children.push(id);
    }
    Some(children)
}

#[test]
fn a_direct_wave_uses_the_rust_sample_for_native_outlines_and_gradients() {
    use super::Presenter;
    use crate::page::{host::tests::hosted_document, motion_tests::test_document};

    let id = hosted_document(
        &test_document(r##"VStack {
            GlassWave(level: 0.5, max: 1.5, rest: 32, colors: ["#33c659", "#0078ff"], flat: false).frame(width: 200, height: 80)
        }"##),
        4,
    );
    let mut presenter = Presenter::default();
    presenter.direct_controls = true;
    let tree = crate::page::with_display(id, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
        .flatten()
        .unwrap();
    let nodes = || tree.nodes.iter().map(|(_, n)| n);
    assert!(!nodes().any(|n| n.style.kind == 13));
    assert_eq!(nodes().filter(|n| n.style.kind == 20).count(), 9);
    let mut count = 0;
    for mask in nodes().filter(|n| n.style.kind == 21) {
        count += 1;
        assert_eq!(mask.children.len(), 1);
        assert!(mask.path.as_slice().iter().any(|row| row[0] == f64::from(CUBIC)));
        let (_, paint) = tree.nodes.iter().find(|(id, _)| *id == mask.children[0]).unwrap();
        assert_eq!(paint.style.kind, 15);
        assert_eq!(paint.stops.len(), 2);
        assert!(paint.stops[0][4] > 0.);
        assert!(paint.stops[0][2] > paint.stops[0][3]);
        assert!(paint.stops[1][3] > paint.stops[1][2]);
    }
    assert!(count > 0);
    crate::free(id);
}
