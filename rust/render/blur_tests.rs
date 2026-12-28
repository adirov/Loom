use super::*;

fn blurred(width: f32) -> Fixture {
    let mut f = Fixture::read(&format!("quad 0 0 {width} 30 0 ff3b30ff 0 00000000"));
    f.layers.push(Layer::blur(1., Trust::App));
    f.commands.insert(
        0,
        Command::Group {
            layer: 0,
            children: 1,
        },
    );
    f
}

fn revision(n: u64) -> Revision {
    Revision {
        session: n,
        display: 0,
        resources: 0,
    }
}

#[test]
fn a_blur_in_the_first_frame_of_a_checkpoint_is_drawn_by_the_cpu_at_every_scale() {
    let _guard = media::tests::exclusive();
    for scale in [1., 1.5, 2.] {
        let mut capture = Capture::open(80., 60., scale).unwrap();
        capture
            .render_checkpoint(
                &mut CaptureHistory::default(),
                revision(1),
                blurred(40.).list(),
            )
            .unwrap()
            .unwrap();
        assert_eq!(capture.blurs_on_the_graphics_card(), 0, "{scale}x");
    }
}

#[test]
fn a_blur_whose_content_moves_is_drawn_by_the_graphics_card() {
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(80., 60., 1.).unwrap();
    capture
        .render(revision(1), blurred(40.).list())
        .unwrap()
        .unwrap();
    capture
        .render(revision(2), blurred(43.).list())
        .unwrap()
        .unwrap();
    assert_eq!(capture.blurs_on_the_graphics_card(), 1);
}
