#![forbid(unsafe_code)]

use loom_render::{TableRange, inline::*};

fn mark(image: u32, start: u32, end: u32) -> Mark {
    Mark {
        image: Some(image),
        bytes: TableRange {
            start,
            count: end - start,
        },
        ..Default::default()
    }
}

#[test]
fn utf8_attachments_at_wraps_and_empty_lines() {
    let lines = [0..1, 1..5, 6..6, 7..12, 13..14];
    let marks = [
        Mark {
            image: None,
            ..mark(0, 0, 1)
        },
        mark(1, 1, 5),
        mark(2, 5, 7),
        mark(3, 7, 11),
        mark(4, 11, 14),
        mark(5, 14, 14),
        mark(6, 16, 18),
    ];
    let mut got = Vec::new();
    image_fragments(
        &marks,
        false,
        lines.len(),
        |i| lines[i].clone(),
        |f, _| {
            got.push((f.image, f.line, f.bytes, f.end));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(
        got,
        [(1, 1, 1..5, 5), (3, 3, 7..11, 12), (4, 3, 11..12, 12)]
    );
}

#[test]
fn spoiler_fades_once_and_concealed_lines_are_not_read() {
    let marks = [
        Mark {
            shown: 0.,
            ..mark(0, 0, 2)
        },
        Mark {
            shown: 0.375,
            ..mark(1, 2, 4)
        },
        mark(2, 4, 6),
    ];
    image_fragments(&marks[..1], false, 2, |_| panic!(), |_, _| panic!()).unwrap();
    let mut got = Vec::new();
    image_fragments(
        &marks,
        false,
        2,
        |i| [0..4, 4..6][i].clone(),
        |f, m| {
            got.push((f.image, m.shown));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(got, [(1, 0.375), (2, 1.)]);
    let mut concealed = Vec::new();
    image_fragments(
        &marks,
        true,
        2,
        |i| [0..4, 4..6][i].clone(),
        |f, _| {
            concealed.push(f.image);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(concealed, [0, 1, 2]);
}

#[test]
fn long_paragraph_reads_each_line_at_most_once() {
    let marks: Vec<_> = (0..256).map(|i| mark(i, i * 2, i * 2 + 2)).collect();
    let (mut probes, mut seen) = (0, 0);
    image_fragments(
        &marks,
        false,
        64,
        |i| {
            probes += 1;
            let start = i as u32 * 8;
            start..start + 8
        },
        |f, _| {
            assert_eq!(f.image, seen);
            assert_eq!(f.line as u32, seen / 4);
            assert_eq!(f.bytes, 2 * seen..2 * seen + 2);
            assert_eq!(f.end, 8 * f.line as u32 + 8);
            seen += 1;
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(seen, 256);
    assert!(probes <= 64);
}

#[test]
fn ordered_marks_match_a_full_scan_across_gaps() {
    let mut seed = 314159u64;
    let mut next = |n: u32| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as u32 % n
    };
    for _ in 0..512 {
        let mut offset = 0;
        let lines: Vec<_> = (0..next(15))
            .map(|_| {
                let start = offset + next(4);
                offset = start + next(10);
                start..offset
            })
            .collect();
        offset = 0;
        let marks: Vec<_> = (0..next(40))
            .map(|i| {
                let start = offset + next(3);
                offset = start + next(7);
                Mark {
                    image: (next(3) != 0).then_some(i),
                    ..mark(i, start, offset)
                }
            })
            .collect();
        let expected: Vec<_> = marks
            .iter()
            .filter_map(|m| {
                let image = m.image?;
                lines.iter().enumerate().find_map(|(line, r)| {
                    let bytes =
                        m.bytes.start.max(r.start)..(m.bytes.start + m.bytes.count).min(r.end);
                    (!bytes.is_empty()).then_some(Fragment {
                        image,
                        line,
                        bytes,
                        end: r.end,
                    })
                })
            })
            .collect();
        let mut probes = 0;
        let mut actual = Vec::new();
        image_fragments(
            &marks,
            false,
            lines.len(),
            |i| {
                probes += 1;
                lines[i].clone()
            },
            |f, _| {
                actual.push(f);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(actual, expected);
        assert!(probes <= lines.len());
    }
}

#[test]
fn inline_images_share_the_swift_frame_and_pixel_alignment() {
    let band = Band { origin: [0., 0.], ascent: 12.6, descent: 3.1 };
    let cell = band.placement(10.3, 29.6, true, None, 15.7);
    assert_eq!([cell.x, cell.y, cell.width, cell.height], [9., -15., 24., 20.]);
    let picture = cell.inline_picture(15.5, 11.);
    for (scale, x, y) in [(1., 13., -10.), (1.5, 38. / 3., -10.), (2., 13., -9.5)] {
        let placed = picture.on_pixels(scale);
        assert_eq!([placed.x, placed.y, placed.width, placed.height], [x, y, 15.5, 11.]);
    }
}

#[test]
fn inline_fragments_keep_the_baseline_and_floor_horizontal_offsets_separately() {
    let band = Band { origin: [-1.25, 30.75], ascent: 12.6, descent: 3.1 };
    let cell = band.placement(1.75, 20., true, None, 16.);
    assert_eq!([cell.x, cell.y, cell.width, cell.height], [-2., 15.75, 24., 20.]);
    for (height, expected) in [(None, 10.), (Some(7.), 7.)] {
        let p = band.placement(1.75, 20., false, height, 8.);
        assert_eq!(p.width, 18.25);
        assert_eq!(p.height, expected);
        assert_eq!(p.x, 0.875);
        assert_eq!(p.y, 26.75 - expected / 2.);
    }
}
