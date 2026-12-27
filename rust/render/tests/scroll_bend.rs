use loom_render::{Frame, clip::RoundedRect, geometry::Affine, list::BoxShape, scroll_bend::ScrollBend};

const VIEW: BoxShape = BoxShape { frame: Frame { x: 10., y: 20., width: 160., height: 72. }, radii: [0.; 4], smooth: false };

fn bend(t: Affine, shape: BoxShape, clips: &[RoundedRect]) -> Option<ScrollBend> {
    ScrollBend::new(t, shape, clips, 2.)
}

#[test]
fn only_the_last_points_of_the_view_bend() {
    let bend = bend(Affine::IDENTITY, VIEW, &[]).unwrap();
    assert_eq!(bend.head, Frame { height: 51., ..VIEW.frame });
    assert_eq!(bend.edge, Frame { y: 71., height: 21., ..VIEW.frame });
    assert!(bend.source.y == 71. && bend.source.height > 21.);
    assert_eq!(bend.geometry[..6], [0., 0., 0., 0., 0., 1.]);
    assert!(bend.meets(Frame { y: 91., ..VIEW.frame }));
    assert!(!bend.meets(Frame { y: 92., ..VIEW.frame }));
}

#[test]
fn a_small_or_turned_view_stays_flat() {
    for (width, height) in [(160., 20.), (20., 72.)] {
        assert!(bend(Affine::IDENTITY, BoxShape { frame: Frame { width, height, ..VIEW.frame }, ..VIEW }, &[]).is_none());
    }
    assert!(bend(Affine { b: 0.1, c: -0.1, ..Affine::IDENTITY }, VIEW, &[]).is_none());
}

#[test]
fn the_larger_corner_of_the_view_and_its_parents_cuts_the_edge() {
    let round = |radius: f32| BoxShape { radii: [radius; 4], ..VIEW };
    let outer = RoundedRect::pixels(round(16.), 2.);
    for (own, clips, radius) in [(16., &[][..], 16.), (0., &[outer][..], 16.), (24., &[outer][..], 24.)] {
        assert_eq!(bend(Affine::IDENTITY, round(own), clips).unwrap().geometry[..4], [radius; 4]);
    }
    let small = BoxShape { frame: Frame { height: 60., ..VIEW.frame }, ..round(16.) };
    assert!(bend(Affine::IDENTITY, VIEW, &[RoundedRect::pixels(small, 2.)]).is_none());
}
