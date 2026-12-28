use super::*;

fn cuts(scale: f32, shape: &str) -> Vec<image::RgbaImage> {
    let mut capture = Capture::open(96., 72., scale).unwrap();
    let bounds = Frame {
        x: 18.5,
        y: 12.25,
        width: 59.,
        height: 44.,
    };
    let mut shots = Vec::new();
    for i in 0..9 {
        let mut f = Fixture::read(&format!(
            "quad 0 0 96 72 0 004488ff 0 00000000\nquad 5 8 41 50 9 ffbb55ff 0 00000000\nquad 18.5 12.25 59 44 14 {shape} 0 00000000",
        ));
        f.commands.pop();
        let mut group = |layer, children| {
            f.commands.push(Command::Group {
                layer: f.layers.len() as u32,
                children,
            });
            f.layers.push(layer);
        };
        if i >= 6 {
            group(
                Layer::RoundedClip(BoxShape {
                    frame: Frame {
                        x: 9.,
                        y: 5.,
                        width: 54.,
                        height: 56.,
                    },
                    radii: [20.; 4],
                    smooth: false,
                }),
                3,
            );
        }
        group(Layer::Opacity(if i >= 3 { 0.42 } else { 1. }), 2);
        group(
            Layer::blend(["sourceOut", "destinationOut", "copy"][i % 3], bounds).unwrap(),
            1,
        );
        f.commands.push(Command::Quad(2));
        let index = f.layers.len() as u32;
        f.layers.push(Layer::Composite(Frame {
            x: 0.,
            y: 0.,
            width: 96.,
            height: 72.,
        }));
        f.commands.insert(
            0,
            Command::Group {
                layer: index,
                children: f.commands.len() as u32,
            },
        );
        let rev = Revision {
            session: i as u64 + 1,
            display: 0,
            resources: 0,
        };
        shots.push(capture.render(rev, f.list()).unwrap().unwrap());
    }
    shots
}

#[test]
fn cut_and_copy_have_different_backdrop_rules() {
    let _guard = media::tests::exclusive();
    let shots = cuts(1., "1418f340");
    for (a, b) in [(1, 2), (1, 4), (2, 5), (4, 7), (5, 8)] {
        assert!(shots[a] != shots[b], "cut {a} and {b}");
    }
    assert!(shots[0] == shots[3]);
    for (index, pixel) in [
        (0, [0, 0, 0, 255]),
        (1, [191, 140, 64, 255]),
        (2, [148, 111, 109, 255]),
        (4, [228, 167, 76, 255]),
        (5, [173, 128, 83, 255]),
    ] {
        assert_eq!(shots[index].get_pixel(33, 30).0, pixel);
    }
}

#[test]
#[ignore = "requires Swift cutout captures"]
fn swift_cutouts_match_rust() {
    let _guard = media::tests::exclusive();
    let dir = PathBuf::from(std::env::var_os("LOOM_SWIFT_RENDER_SHOTS").unwrap());
    let mut differences = vec![];
    for scale in [1., 1.5, 2.] {
        for (index, candidate) in cuts(scale, "5511eeee").into_iter().enumerate() {
            let name = format!("cutout-{index}-{scale}.png");
            let expected = image::open(dir.join(&name)).unwrap().into_rgba8();
            assert_eq!(candidate.dimensions(), expected.dimensions());
            let count = candidate
                .pixels()
                .zip(expected.pixels())
                .filter(|(a, b)| a != b)
                .count();
            if count > 0 {
                differences.push((name, count))
            }
        }
    }
    assert!(differences.is_empty(), "{differences:?}");
}
