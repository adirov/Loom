use super::{Frame, Node};
use loom_runtime::display::Speck;

pub(super) const IMAGE: u32 = 45;
pub(super) const PIXEL_BUDGET: usize = 4 << 20;

pub(super) fn dust(
    node: &mut Node,
    frame: Frame,
    scale: f64,
    opacity: f64,
    specks: &[Speck],
    budget: &mut usize,
) -> bool {
    if specks.is_empty() || *budget == 0 || opacity <= 0. {
        return false;
    }
    let mut left = frame.x + frame.width;
    let mut top = frame.y + frame.height;
    let mut right = frame.x;
    let mut bottom = frame.y;
    for speck in specks {
        left = left.min(speck.x);
        top = top.min(speck.y);
        right = right.max(speck.x + speck.side);
        bottom = bottom.max(speck.y + speck.side);
    }
    let limit = (*budget as f64).sqrt().min(2048.).floor();
    let scale = scale.min(4.).min(limit / (right - left).max(bottom - top));
    if !scale.is_finite() || scale <= 0. {
        return false;
    }
    let extent = |length: f64| (length * scale).ceil().clamp(1., limit) as usize;
    let (w, h) = (extent(right - left), extent(bottom - top));
    if w == 0 || h == 0 || w * h > *budget {
        return false;
    }
    *budget -= w * h;
    let mut pixels = vec![0u8; w * h * 4];
    for speck in specks {
        let (x, y, side) = (
            (speck.x - left) * scale,
            (speck.y - top) * scale,
            speck.side * scale,
        );
        let overlap =
            |a: f64, i: usize| ((a + side).min(i as f64 + 1.) - a.max(i as f64)).clamp(0., 1.);
        for row in y as usize..((y + side).ceil() as usize).min(h) {
            let alpha = opacity * speck.alpha * overlap(y, row);
            for col in x as usize..((x + side).ceil() as usize).min(w) {
                let offset = (row * w + col) * 4;
                let old = pixels[offset] as f64;
                let next = (old + (255. - old) * alpha * overlap(x, col)).round() as u8;
                pixels[offset..offset + 4].fill(next);
            }
        }
    }
    node.style.kind = 32;
    node.style.rect(Frame {
        x: left,
        y: top,
        width: w as f64 / scale,
        height: h as f64 / scale,
    });
    node.style.args[..2].copy_from_slice(&[w as f64, h as f64]);
    node.rgba = Some(pixels.into());
    true
}

#[test]
fn dust_fits_the_remaining_frame_budget_and_blends_in_premultiplied_white() {
    let mut node = Node::default();
    let frame = Frame {
        x: 2.,
        y: 2.,
        width: 10.,
        height: 10.,
    };
    let s = Speck {
        x: 1.,
        y: 1.,
        side: 1.,
        alpha: 0.5,
    };
    let mut budget = 4;
    assert!(dust(&mut node, frame, 2., 1., &[s, s], &mut budget));
    assert_eq!(node.style.frame, [1., 1., 1., 1.]);
    assert_eq!(node.rgba.as_deref(), Some([192; 16].as_slice()));
    assert_eq!(budget, 0);
    assert!(!dust(&mut node, frame, 2., 1., &[s], &mut budget));
}

#[test]
fn a_mac_particle_page_draws_sparks_and_dust_without_swift_controls() {
    use crate::page::{Output, motion_tests::test_page, step};
    let id = test_page(
        r#"
VStack {
    Particles(image: "star", birthRate: 60, lifetime: 1).frame(width: 20, height: 20)
    Rect().frame(width: 50, height: 50).particles(style: "spoiler", stationary: true, revealed: false)
}
"#,
    );
    let mut packet = b"LPI0".to_vec();
    packet.extend(0.25f64.to_le_bytes());
    assert_eq!(step(id, Some(&packet), Output::Advance).state, crate::DONE);
    crate::with_page_snapshot(id, |snapshot| {
        let mut presenter = super::Presenter::default();
        let tree = presenter.collect(snapshot, 2., &mut None).unwrap();
        assert!(
            tree.nodes
                .iter()
                .any(|(_, n)| n.style.kind == IMAGE && n.name == "star")
        );
        assert!(
            tree.nodes
                .iter()
                .any(|(_, n)| n.style.kind == 32 && n.rgba.is_some())
        );
        assert!(!tree.nodes.iter().any(|(_, n)| n.style.kind == 13));
    })
    .unwrap();
    assert!(crate::free(id));
}

#[test]
fn a_looping_image_emitter_does_not_wake_the_mac_page() {
    use crate::page::{Output, motion, motion_tests, step};
    let source = r##"state shown = false
        if shown {
            Particles(image: "star", shape: "circle", mode: "surface", width: 0.7, height: 0.7,
                birthRate: 20, lifetime: 1.5, velocity: 10, velocityRange: 3, scale: 0.2, scaleRange: 0.16,
                direction: 0, emissionRange: 360, colors: ["#ffbe2700", "#ffbe27", "#ffbe27", "#ffbe2700"])
                .frame(width: 82, height: 36)
        }"##;
    let page = motion_tests::hosted(motion_tests::test_page(source));
    let packet = motion_tests::packet(Some(true), None);
    assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
    let answer = motion(page);
    let bytes = crate::find::<Vec<u8>>(answer.id).unwrap();
    assert_eq!(bytes[0] & 1, 0);
    assert_eq!(f64::from_le_bytes(bytes[1..9].try_into().unwrap()), f64::INFINITY);
    crate::with_page_snapshot(page, |snapshot| {
        let tree = super::Presenter::default().collect(snapshot, 2., &mut None).unwrap();
        assert_eq!(tree.nodes.iter().filter(|(_, n)| n.style.kind == 13).count(), 1);
        assert!(!tree.nodes.iter().any(|(_, n)| n.style.kind == IMAGE));
    })
    .unwrap();
    assert!(crate::free(answer.id) && crate::free(page));
}
