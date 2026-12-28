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
    glass_rim: Option<f64>,
    tree: &mut Tree,
    reserve: &mut impl FnMut(u64, u32) -> Option<(Place, u64)>,
) -> Option<(Vec<u64>, usize)> {
    let glass = glass_rim.is_some();
    let mut children = tree.take_children();
    let mut add = |tree: &mut Tree, node: Node| {
        let (place, id) = reserve(identity, node.style.kind)?;
        tree.add(id, node, place);
        Some(id)
    };
    let mut trace = Trace::default();
    let node = |kind| {
        let mut node = Node { identity, instance, ..Default::default() };
        node.style.kind = kind;
        node.style.rect(frame);
        node
    };
    for (index, crest) in sample.crests.iter().enumerate() {
        if glass {
            trace.begin([0., 0.]);
            trace.line(frame.width, 0.);
            trace.line(frame.width, sample.rest);
            trace.line(frame.width - sample.edge, sample.rest);
            trace.edge(crest, 0.);
            trace.line(0., sample.rest);
        } else if !trace.crest(sample, index, crest, frame.width, 1.) {
            continue;
        }
        for (path, alpha) in trace.shadows.drain(..) {
            let mut shadow = node(20);
            shadow.path = path;
            shadow.style.flags = 4;
            shadow.style.color[3] = alpha;
            children.push(add(tree, shadow)?);
        }
        let path = trace.close();
        let top = glass && index + 1 == sample.crests.len();
        if glass && index == 0 {
            let mut backdrop = node(8);
            backdrop.style.flags = 256;
            backdrop.style.args[0] = 1.;
            let under = add(tree, backdrop)?;
            let mut clip = node(21);
            clip.style.flags = 4;
            clip.style.color = [1.; 4];
            clip.path = path.clone();
            clip.children = tree.take_children();
            clip.children.push(under);
            children.push(add(tree, clip)?);

            let (pad, drop) = (18., 2.);
            trace.begin([-pad, -pad]);
            trace.line(frame.width + pad, -pad);
            trace.line(frame.width + pad, sample.rest + drop);
            trace.line(frame.width - sample.edge, sample.rest + drop);
            trace.edge(crest, drop);
            trace.line(-pad, sample.rest + drop);
            let mut shadow = node(20);
            shadow.path = trace.close();
            shadow.style.flags = 4;
            shadow.style.color[3] = 0.07;
            let mut blur = node(8);
            blur.style.args[0] = 6.;
            blur.children = tree.take_children();
            blur.children.push(add(tree, shadow)?);
            children.push(add(tree, blur)?);
        }
        if top {
            let mut base = node(20);
            base.path = path.clone();
            base.style.flags = 4;
            base.style.color = [1., 1., 1., 0.3];
            children.push(add(tree, base)?);
        }
        let alpha = if glass && !top { crest.opacity * 0.5 } else { crest.opacity };
        let mut paint = node(15);
        paint.style.args[..4].copy_from_slice(&[0., 0.5, 2., 0.5]);
        paint.stops = tree.take_stops();
        for (at, [r, g, b, _]) in [0., 1.].into_iter().zip(sample.colors) {
            paint.stops.push([at, r, g, b, alpha]);
        }
        let ink = add(tree, paint)?;
        let mut mask = node(21);
        mask.path = path;
        mask.style.flags = 4;
        mask.style.color = [1.; 4];
        mask.children = tree.take_children();
        mask.children.push(ink);
        let id = add(tree, mask)?;
        if top {
            let mut tint = node(27);
            tint.name = "multiplyBlendMode".into();
            tint.children = tree.take_children();
            tint.children.push(id);
            children.push(add(tree, tint)?);
        } else {
            children.push(id);
        }
    }
    if let Some(alpha) = glass_rim {
        for crest in &sample.crests {
            trace.begin([frame.width - sample.edge, sample.rest]);
            trace.edge(crest, 0.);
        }
        let mut rim = node(20);
        rim.path = PathRows::Owned(std::mem::take(&mut trace.path));
        rim.style.flags = 8;
        rim.style.radii = [1., 1., 1., alpha];
        rim.style.args[..3].copy_from_slice(&[1., 0., 1.]);
        children.push(add(tree, rim)?);
    }
    let count = children.len();
    if glass {
        let mut bar = node(20);
        let radius = frame.width.min(sample.rest) / 2.;
        bar.path = PathRows::Owned(vec![[8., 0., 0., frame.width, sample.rest, radius, radius]]);
        bar.style.flags = 4;
        bar.style.color = [1.; 4];
        children.push(add(tree, bar)?);
        let mut overflow = node(15);
        overflow.style.rect(Frame { y: frame.y + sample.rest, height: (frame.height - sample.rest).max(0.), ..frame });
        overflow.style.args[..4].copy_from_slice(&[0., 0.5, 1., 0.5]);
        let edge = (sample.edge / frame.width.max(1.)).clamp(0., 0.5);
        overflow.stops = tree.take_stops();
        for (at, a) in [(edge / 2., 0.), (edge, 1.), (1. - edge, 1.), (1. - edge / 2., 0.)] {
            overflow.stops.push([at, a, a, a, a]);
        }
        children.push(add(tree, overflow)?);
    }
    Some((children, count))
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

#[test]
fn a_direct_wave_on_glass_matches_the_translucent_crests_and_multiply_pass() {
    use loom_runtime::display::glass_wave::Crest;
    let mut tree = Tree::default();
    let mut next = 0;
    let mut place = |identity, kind| {
        next += 1;
        Some((((identity, kind, next as u32), None), next))
    };
    let sample = Sample {
        rest: 32.,
        edge: 16.,
        crests: [0.35, 0.55, 1.].map(|opacity| Crest { opacity, ..Default::default() }).into(),
        ..Default::default()
    };
    let frame = Frame { width: 200., height: 80., ..Default::default() };
    let (children, count) = layers(&sample, frame, 9, 0, Some(0.135), &mut tree, &mut place).unwrap();
    let nodes = || tree.nodes.iter().map(|(_, n)| n);
    let alphas = nodes().filter(|n| n.style.kind == 15 && n.stops.len() == 2).map(|n| n.stops[0][4]).collect::<Vec<_>>();
    assert_eq!(alphas, [0.175, 0.275, 1.]);
    let node = |at| &tree.nodes.iter().find(|(id, _)| *id == children[at]).unwrap().1;
    assert_eq!(count + 2, children.len());
    let top = node(count - 2);
    let rim = node(count - 1).path.as_slice();
    assert_eq!(rim.iter().filter(|v| v[0] == f64::from(MOVE)).count(), 3);
    assert_eq!(node(count - 1).style.radii[3], 0.135);
    assert!(nodes().any(|n| n.style.kind == 8 && n.style.flags & 256 != 0));
    assert_eq!(node(children.len() - 2).path.as_slice()[0], [8., 0., 0., 200., 32., 16., 16.]);
    let fade = &node(count + 1).stops;
    assert_eq!(fade.iter().map(|p| (p[0], p[4])).collect::<Vec<_>>(), [(0.04, 0.), (0.08, 1.), (0.92, 1.), (0.96, 0.)]);
    assert_eq!(top.name, "multiplyBlendMode");
    assert_eq!(top.children.len(), 1);
    assert!(nodes().any(|n| n.style.kind == 20 && n.style.color == [1., 1., 1., 0.3]));
}
