#![forbid(unsafe_code)]

use crate::{DONE, LoomBridgeAnswer, REFUSED_ANSWER, bytes, find, keep, with};
use loom_vectors::{
    effect_pixels::apply,
    geometry::{Rect, Transform},
    keyframe_mask::{Planar, mask_frames_with, pad_with},
    table::{self, Entry, MAX_ENTRIES, Scaling, TableIndex, is_valid_name, scaling_of_svg},
    text_path::{Cluster, TextPath},
    vector_effect::{VectorEffect, VectorEffectBudget, VectorShadow},
};

pub(crate) fn effect(source: &[u8], numbers: &[f64], output: &mut [u8]) -> bool {
    let Some(([width, height, a, b, c, d, blur, kind], shadows)) = numbers.split_first_chunk()
    else {
        return false;
    };
    let (shadows, rest) = shadows.as_chunks();
    let has = |kind: f64, flag| kind as u32 & flag != 0;
    let shadow = |&[dx, dy, blur, color, kind]: &[f64; 5]| VectorShadow {
        dx: dx as f32,
        dy: dy as f32,
        blur: blur as f32,
        color: color as u32,
        is_inner: has(kind, 1),
        is_solid: has(kind, 2),
        is_cut_out: has(kind, 4),
    };
    let effect = VectorEffect {
        blur: *blur as f32,
        is_linear: has(*kind, 1),
        draws_source: has(*kind, 2),
        shadows: shadows.iter().map(shadow).collect(),
    };
    let mut budget = VectorEffectBudget::new(VectorEffectBudget::WHOLE);
    let is_allowed = rest.is_empty()
        && effect.is_valid()
        && budget.spend(&effect, *width as i64, *height as i64, 0);
    let place = Transform {
        a: *a,
        b: *b,
        c: *c,
        d: *d,
        ..Transform::IDENTITY
    };
    let size = [*width as usize, *height as usize];
    is_allowed && apply(source, output, size, &effect, &place)
}

pub(crate) fn scaling(text: &[u8], output: &mut [u8]) -> bool {
    let scaling = str::from_utf8(text).ok().and_then(scaling_of_svg);
    if let Some(scaling) = scaling {
        output.fill(scaling as u8);
    }
    scaling.is_some()
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomVectorSample {
    point: [f64; 2],
    angle: f64,
    time: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomVectorPlan {
    pub(crate) carried: f64,
    pub(crate) duration: f64,
    pub(crate) state: u32,
}

pub(crate) fn plan(
    path: TextPath,
    clusters: &[Cluster],
    animate: bool,
    carried: f64,
    output: &mut [LoomVectorSample],
) -> Option<LoomVectorPlan> {
    let (places, steps) = output.split_at_mut_checked(clusters.len())?;
    let plan = path.plan(clusters, animate, carried);
    if steps.len() != plan.animation.as_ref().map_or(0, |a| a.steps.len()) {
        return None;
    }
    for (out, place) in places.iter_mut().zip(plan.places) {
        out.point = place.point;
        out.angle = place.angle;
    }
    let mut result = LoomVectorPlan {
        carried: plan.carried,
        ..Default::default()
    };
    if let Some(animation) = plan.animation {
        result.duration = animation.duration;
        for (out, time) in places.iter_mut().zip(animation.offsets) {
            out.time = time;
        }
        let count = (steps.len() - 1) as f64;
        for (i, (out, step)) in steps.iter_mut().zip(animation.steps).enumerate() {
            *out = LoomVectorSample {
                point: step.point,
                angle: step.angle,
                time: i as f64 / count,
            };
        }
    }
    Some(result)
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct LoomVectorPoint {
    pub(crate) x: f64,
    pub(crate) y: f64,
}

impl LoomVectorPoint {
    fn array(self) -> [f64; 2] {
        [self.x, self.y]
    }

    fn from_array(point: [f64; 2]) -> Self {
        Self {
            x: point[0],
            y: point[1],
        }
    }
}

pub(crate) fn mask_frames(
    rects: &[Rect],
    bounds: Rect,
    anchor: LoomVectorPoint,
    matrices: &[Planar],
    origin: LoomVectorPoint,
    output: &mut [LoomVectorPoint],
) -> bool {
    mask_frames_with(
        rects,
        &bounds,
        anchor.array(),
        matrices,
        origin.array(),
        output.len(),
        |place, point| output[place] = LoomVectorPoint::from_array(point),
    )
}

pub(crate) fn mask_polygon(
    rect: Rect,
    bounds: Rect,
    anchor: LoomVectorPoint,
    matrix: Planar,
    output: &mut [LoomVectorPoint],
) -> usize {
    let (points, count) = matrix.polygon_points(&rect, &bounds, anchor.array());
    if output.len() < count {
        return 0;
    }
    for (out, point) in output.iter_mut().zip(&points[..count]) {
        *out = LoomVectorPoint::from_array(*point);
    }
    count
}

pub(crate) fn pad_vertices(
    points: &[LoomVectorPoint],
    origin: LoomVectorPoint,
    output: &mut [LoomVectorPoint],
) -> bool {
    pad_with(
        output.len(),
        |place| points.get(place).map(|point| point.array()),
        origin.array(),
        |place, point| output[place] = LoomVectorPoint::from_array(point),
    );
    true
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LoomVectorTableEntry {
    pub(crate) index: u32,
    pub(crate) start: u32,
    pub(crate) length: u32,
    pub(crate) scaling: u8,
    pub(crate) found: bool,
}

fn table_error(message: String) -> LoomBridgeAnswer {
    let mut answer = bytes(|| Some(message.into_bytes()));
    if answer.state == DONE {
        answer.reason = 1;
    }
    answer
}

pub(crate) fn table_open(input: Option<&[u8]>) -> LoomBridgeAnswer {
    let Some(input) = input else {
        return REFUSED_ANSWER;
    };
    match TableIndex::open(input) {
        Ok(index) => keep(TableIndex::len, || Some(index)),
        Err(message) => table_error(message),
    }
}

pub(crate) fn table_names(id: u64, input: Option<&[u8]>) -> LoomBridgeAnswer {
    let Some(input) = input else {
        return REFUSED_ANSWER;
    };
    let Some(table) = find::<TableIndex>(id) else {
        return REFUSED_ANSWER;
    };
    let names = table.names(input);
    if names.is_empty() {
        return LoomBridgeAnswer {
            id: 0,
            length: 0,
            state: DONE,
            reason: 0,
        };
    }
    let mut out = Vec::with_capacity(names.iter().map(|name| 1 + name.len()).sum());
    for name in names {
        out.push(name.len() as u8);
        out.extend_from_slice(name.as_bytes());
    }
    bytes(|| Some(out))
}

pub(crate) fn table_lookup(
    id: u64,
    input: Option<&[u8]>,
    name: Option<&[u8]>,
) -> LoomVectorTableEntry {
    let Some((input, name)) = input.zip(name) else {
        return LoomVectorTableEntry::default();
    };
    with::<TableIndex, _>(id, |table| {
        let place = table.find_bytes(input, name)?;
        let (scaling, start, length) = table.entry_span(input, place)?;
        Some(LoomVectorTableEntry {
            index: place as u32,
            start,
            length,
            scaling,
            found: true,
        })
    })
    .flatten()
    .unwrap_or_default()
}

pub(crate) fn table_contains(id: u64, input: Option<&[u8]>, name: Option<&[u8]>) -> bool {
    input.zip(name).is_some_and(|(input, name)| {
        with::<TableIndex, _>(id, |table| table.find_bytes(input, name).is_some()) == Some(true)
    })
}

pub(crate) fn table_is_valid_name(name: Option<&[u8]>) -> bool {
    name.and_then(|bytes| std::str::from_utf8(bytes).ok())
        .is_some_and(is_valid_name)
}

pub(crate) fn table_encode(input: Option<&[u8]>) -> LoomBridgeAnswer {
    let Some(mut rest) = input else {
        return REFUSED_ANSWER;
    };
    let Some((count, tail)) = rest.split_first_chunk::<4>() else {
        return REFUSED_ANSWER;
    };
    rest = tail;
    let count = u32::from_le_bytes(*count) as usize;
    if count > MAX_ENTRIES {
        return table_error(format!("more than {MAX_ENTRIES} vectors"));
    }
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let Some((name_len, tail)) = rest.split_first_chunk::<4>() else {
            return REFUSED_ANSWER;
        };
        let Some((name_bytes, tail)) =
            tail.split_at_checked(u32::from_le_bytes(*name_len) as usize)
        else {
            return REFUSED_ANSWER;
        };
        let Ok(name) = std::str::from_utf8(name_bytes) else {
            return REFUSED_ANSWER;
        };
        let Some((&scaling_byte, tail)) = tail.split_first() else {
            return REFUSED_ANSWER;
        };
        let scaling = match scaling_byte {
            0 => Scaling::Vector,
            1 => Scaling::Raster,
            _ => return REFUSED_ANSWER,
        };
        let Some((body_len, tail)) = tail.split_first_chunk::<4>() else {
            return REFUSED_ANSWER;
        };
        let Some((picture, tail)) = tail.split_at_checked(u32::from_le_bytes(*body_len) as usize)
        else {
            return REFUSED_ANSWER;
        };
        entries.push(Entry {
            name,
            picture,
            scaling,
        });
        rest = tail;
    }
    if !rest.is_empty() {
        return REFUSED_ANSWER;
    }
    match table::encode(&entries) {
        Ok(encoded) => bytes(|| Some(encoded)),
        Err(message) => table_error(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_path_buffer_holds_the_letters_then_the_whole_turn() {
        let path = TextPath {
            rect: loom_vectors::geometry::Rect {
                x: 0.0,
                y: 0.0,
                width: 4.0,
                height: 4.0,
            },
            radius: 0.0,
            offset: 0.0,
            speed: 2.0,
            inset: 0.0,
            copies: 8,
        };
        let letters = [Cluster {
            distance: 0.0,
            copy: 7,
        }];
        let mut output = [LoomVectorSample::default(); 10];
        assert!(plan(path, &letters, true, 0.0, &mut output[..9]).is_none());
        let result = plan(path, &letters, true, 0.0, &mut output).unwrap();
        assert_eq!(result.duration, 8.0);
        assert_eq!((output[0].point[1], output[0].time), (2.0, 7.0));
        assert_eq!((output[1].time, output[9].time), (0.0, 1.0));
    }

    const PLAIN: [f64; 8] = [2.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, 2.0];
    const SOURCE: [u8; 8] = [10, 20, 30, 40, 0, 0, 0, 0];

    fn ask(numbers: &[f64]) -> Option<[u8; 8]> {
        let mut output = [0; 8];
        effect(&SOURCE, numbers, &mut output).then_some(output)
    }

    #[test]
    fn an_effect_reads_its_numbers() {
        assert_eq!(ask(&PLAIN), Some(SOURCE));
        let shadow = [1.0, 0.0, 0.0, f64::from(0xff00_00ff_u32), 2.0];
        let shown = [10, 20, 30, 40, 0, 0, 255, 255];
        assert_eq!(ask(&[&PLAIN[..], &shadow].concat()), Some(shown));
    }

    #[test]
    fn an_effect_that_swift_never_sends_is_refused() {
        let with = |place, number| {
            let mut numbers = PLAIN;
            numbers[place] = number;
            ask(&numbers)
        };
        for (place, number) in [
            (0, 0.0),
            (0, 3.0),
            (0, f64::NAN),
            (0, f64::INFINITY),
            (1, -1.0),
            (6, -1.0),
            (6, 1e5),
            (6, f64::NAN),
        ] {
            assert_eq!(with(place, number), None, "{place} {number}");
        }
        assert_eq!(ask(&PLAIN[..7]), None);
        assert_eq!(ask(&[&PLAIN[..], &[0.0; 4]].concat()), None);
        assert_eq!(ask(&[&PLAIN[..], &[0.0; 45]].concat()), None);
        assert!(ask(&[&PLAIN[..], &[0.0; 40]].concat()).is_some());
    }

    #[test]
    fn an_effect_on_too_many_pixels_is_refused() {
        let mut large = vec![0; 2048 * 1537 * 4];
        let source = large.clone();
        let mut numbers = PLAIN;
        numbers[..2].copy_from_slice(&[2048.0, 1537.0]);
        assert!(!effect(&source, &numbers, &mut large));
        numbers[1] = 1536.0;
        let length = 2048 * 1536 * 4;
        assert!(effect(&source[..length], &numbers, &mut large[..length]));
    }

    #[test]
    fn keyframe_mask_frames_batch_and_reject_bad_lengths() {
        use loom_vectors::keyframe_mask::MAX_VERTICES;
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 50.0,
        };
        let rects = [
            Rect {
                x: 10.0,
                y: 5.0,
                width: 40.0,
                height: 20.0,
            },
            Rect {
                x: 200.0,
                y: 200.0,
                width: 10.0,
                height: 10.0,
            },
        ];
        let anchor = LoomVectorPoint { x: 50.0, y: 25.0 };
        let origin = LoomVectorPoint { x: 0.0, y: 0.0 };
        let mut output = [LoomVectorPoint::default(); MAX_VERTICES * 2];
        assert!(!mask_frames(
            &rects,
            bounds,
            anchor,
            &[Planar::IDENTITY],
            origin,
            &mut output[..MAX_VERTICES]
        ));
        assert!(!mask_frames(
            &rects,
            bounds,
            anchor,
            &[],
            origin,
            &mut output
        ));
        assert!(mask_frames(
            &rects,
            bounds,
            anchor,
            &[Planar::IDENTITY],
            origin,
            &mut output
        ));
        assert_eq!(
            output[MAX_VERTICES..],
            [LoomVectorPoint::default(); MAX_VERTICES]
        );
        let mut poly = [LoomVectorPoint::default(); 19];
        assert_eq!(
            mask_polygon(rects[0], bounds, anchor, Planar::IDENTITY, &mut poly),
            4
        );
        assert_eq!(
            mask_polygon(rects[0], bounds, anchor, Planar::IDENTITY, &mut poly[..3]),
            0
        );
        let mut padded = [LoomVectorPoint::default(); MAX_VERTICES];
        assert!(pad_vertices(&poly[..4], origin, &mut padded));
        assert_eq!(output[..MAX_VERTICES], padded);
        let singular = Planar {
            m11: 0.0,
            ..Planar::IDENTITY
        };
        assert_eq!(
            mask_polygon(rects[0], bounds, anchor, singular, &mut poly),
            0
        );
        assert!(mask_frames(
            &rects,
            bounds,
            anchor,
            &[Planar::IDENTITY, singular],
            origin,
            &mut output
        ));
        assert_eq!(output[..MAX_VERTICES], padded);
        assert_eq!(
            output[MAX_VERTICES..],
            [LoomVectorPoint::default(); MAX_VERTICES]
        );
    }

    fn take_answer(answer: LoomBridgeAnswer) -> Vec<u8> {
        assert_eq!(answer.state, DONE);
        if answer.id == 0 {
            assert_eq!(answer.length, 0);
            return Vec::new();
        }
        let kept = find::<Vec<u8>>(answer.id).unwrap();
        let data = kept.as_slice().to_vec();
        assert_eq!(data.len(), answer.length);
        assert!(crate::free(answer.id));
        data
    }

    fn pack_encode_input(entries: &[(&str, u8, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for &(name, scaling, body) in entries {
            out.extend_from_slice(&(name.len() as u32).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.push(scaling);
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(body);
        }
        out
    }

    #[test]
    fn vector_table_bridge_round_trips_and_refuses_bad_inputs() {
        assert!(table_is_valid_name(Some(b"Icon_Check-1.a")));
        assert!(!table_is_valid_name(Some(b"")));
        assert!(!table_is_valid_name(Some(b"../a")));
        assert!(!table_is_valid_name(Some(&[0xff])));
        assert!(!table_is_valid_name(None));

        let body_a = [1u8, 2, 3, 4];
        let body_b = [5u8, 6, 7];
        let encoded_answer = table_encode(Some(&pack_encode_input(&[
            ("z.icon", 1, &body_b),
            ("K", 0, &body_a),
        ])));
        assert_eq!((encoded_answer.state, encoded_answer.reason), (DONE, 0));
        let encoded = take_answer(encoded_answer);

        let opened = table_open(Some(&encoded));
        assert_eq!((opened.state, opened.reason, opened.length), (DONE, 0, 2));

        let names_raw = take_answer(table_names(opened.id, Some(&encoded)));
        assert_eq!(names_raw, b"\x01K\x06z.icon");

        let hit_k = table_lookup(opened.id, Some(&encoded), Some(b"K"));
        assert!(hit_k.found);
        assert_eq!(hit_k.scaling, 0);
        assert_eq!(
            &encoded[hit_k.start as usize..hit_k.start as usize + hit_k.length as usize],
            &body_a
        );
        let hit_kelvin = table_lookup(opened.id, Some(&encoded), Some("\u{212a}".as_bytes()));
        assert_eq!(hit_kelvin, hit_k);

        let hit_z = table_lookup(opened.id, Some(&encoded), Some(b"z.icon"));
        assert!(hit_z.found);
        assert_eq!(hit_z.scaling, 1);
        assert_eq!(
            &encoded[hit_z.start as usize..hit_z.start as usize + hit_z.length as usize],
            &body_b
        );
        assert!(!table_lookup(opened.id, Some(&encoded), Some(b"missing")).found);
        for (name, is_there) in [
            ("K", true),
            ("\u{212a}", true),
            ("z.icon", true),
            ("missing", false),
            ("", false),
        ] {
            assert_eq!(
                table_contains(opened.id, Some(&encoded), Some(name.as_bytes())),
                is_there
            );
        }
        assert!(!table_contains(opened.id, None, Some(b"K")));
        assert!(!table_contains(opened.id, Some(&encoded), Some(&[0xff])));
        assert!(!table_lookup(opened.id, Some(&[]), Some(b"K")).found);
        assert!(!table_lookup(opened.id, Some(&encoded), Some(&[0xff])).found);

        std::thread::scope(|scope| {
            for _ in 0..4 {
                let id = opened.id;
                let data = &encoded;
                scope.spawn(move || {
                    for _ in 0..50 {
                        assert_eq!(table_lookup(id, Some(data), Some(b"K")), hit_k);
                        assert_eq!(table_lookup(id, Some(data), Some(b"z.icon")), hit_z);
                    }
                });
            }
        });

        assert!(crate::free(opened.id));
        assert!(!table_lookup(opened.id, Some(&encoded), Some(b"K")).found);
        assert!(!table_contains(opened.id, Some(&encoded), Some(b"K")));
        assert_eq!(table_names(opened.id, Some(&encoded)).state, crate::REFUSED);

        let empty_encoded = take_answer(table_encode(Some(&pack_encode_input(&[]))));
        let empty_open = table_open(Some(&empty_encoded));
        assert_eq!(
            (empty_open.state, empty_open.reason, empty_open.length),
            (DONE, 0, 0)
        );
        assert!(take_answer(table_names(empty_open.id, Some(&empty_encoded))).is_empty());
        assert!(crate::free(empty_open.id));

        let dup = table_encode(Some(&pack_encode_input(&[
            ("a", 0, &body_a),
            ("a", 0, &body_a),
        ])));
        assert_eq!((dup.state, dup.reason), (DONE, 1));
        assert_eq!(take_answer(dup), b"duplicate vector name a");

        let too_many = table_encode(Some(&(MAX_ENTRIES as u32 + 1).to_le_bytes()));
        assert_eq!((too_many.state, too_many.reason), (DONE, 1));
        assert_eq!(
            take_answer(too_many),
            format!("more than {MAX_ENTRIES} vectors").into_bytes()
        );

        let bad_open = table_open(Some(b"LVT0\0\0\0\0"));
        assert_eq!((bad_open.state, bad_open.reason), (DONE, 1));
        assert_eq!(take_answer(bad_open), b"not a vector table");

        assert_eq!(table_open(None).state, crate::REFUSED);
        assert_eq!(table_encode(None).state, crate::REFUSED);
        assert_eq!(table_encode(Some(&[1, 0, 0])).state, crate::REFUSED);
    }
}
