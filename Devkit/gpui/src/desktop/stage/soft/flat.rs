use super::{Canvas, FLAT_AREA_PER_FRAME, Group, Held, Layer, MAX_TURNED_SIDE, STILL_AREA, TURNING_AREA, bitmap, blended, edges, projected, rounded, seen};
use crate::desktop::{
    media,
    stage::{Fill, Item, Shape, Stage, Stop, layer::{drawn, is_on_grid, touches, whole_pixels}, part::Part, rect},
    turn::Placement,
};
use gpui::{Bounds, CornerCurve, Corners, Edges, Hsla, Pixels, RenderImage, px};
use std::{mem::replace, ops::Range, sync::Arc};
use tiny_skia::{FillRule, FilterQuality, Mask, Paint, PathBuilder, Pattern, Pixmap, Rect, SpreadMode, Transform};

const MAX_PIECES: usize = 64;

pub(super) type RoundedArea = (Bounds<Pixels>, [f32; 4]);

fn cut_mask(size: [u32; 2], clips: &[RoundedArea], view: Transform) -> Option<Mask> {
    let mut mask: Option<Mask> = None;
    for (clip, radii) in clips {
        let mut path = PathBuilder::new();
        rounded(&mut path, edges(clip), *radii);
        let path = path.finish()?;
        match &mut mask {
            Some(mask) => mask.intersect_path(&path, FillRule::Winding, true, view),
            None => mask.insert(Mask::new(size[0], size[1])?).fill_path(&path, FillRule::Winding, true, view),
        }
    }
    mask
}

fn output_size(place: &Bounds<Pixels>, resolution: f32) -> [u32; 2] {
    [place.size.width, place.size.height].map(|side| (f32::from(side) * resolution).round().max(1.) as u32)
}

fn sign_turn(key: &mut Vec<u32>, resolution: f32, [width, height]: [u32; 2], turn: Placement) {
    key.extend([u32::MAX - 2, resolution.to_bits(), width, height]);
    key.extend(turn.bits());
}

pub(super) fn picture(s: &mut Stage, group: &mut Group, place: Bounds<Pixels>, turn: Option<Placement>, clips: &[RoundedArea]) -> Option<Arc<RenderImage>> {
    let (scale, [left, top, ..]) = (s.scale, edges(&place));
    let [width, height] = output_size(&place, scale);
    let size = if turn.is_some() { group.size(scale) } else { [width, height] };
    let turned = if turn.is_some() { [width, height] } else { [0; 2] };
    let pixels = [size, turned].map(|[w, h]| w as usize * h as usize).iter().sum::<usize>() + s.layers.flat_pixels;
    if pixels > FLAT_AREA_PER_FRAME {
        return None;
    }
    s.layers.flat_pixels = pixels;
    if turn.is_none() {
        group.step_letters(scale);
    }
    let mut key = std::mem::take(&mut s.layers.scratch_key);
    group.write_key(&mut key, scale, 0., &s.layers.drawn);
    let content = key.len();
    for (clip, radii) in clips {
        let [l, t, r, b] = edges(clip);
        key.push(u32::MAX - 3);
        key.extend([l - left, t - top, r - left, b - top].map(f32::to_bits));
        key.extend(radii.map(f32::to_bits));
    }
    let (mut resolution, mut output) = (scale, [width, height]);
    if let Some(t) = turn {
        let [x, y, ..] = edges(&group.bounds);
        let (t, cut) = (t.on_grid(x, y, 1.).moved(-left, -top), key.len());
        sign_turn(&mut key, scale, output, t);
        if !s.is_single && !s.layers.held.contains_key(key.as_slice()) {
            let coarse = scale.min((TURNING_AREA / (f32::from(place.size.width) * f32::from(place.size.height))).sqrt());
            if coarse < scale && s.layers.turns[1] {
                let fine = key.split_off(cut);
                sign_turn(&mut key, coarse, output_size(&place, coarse), t);
                if s.layers.held.contains_key(key.as_slice()) {
                    key.truncate(cut);
                    key.extend(fine);
                } else {
                    (resolution, output) = (coarse, output_size(&place, coarse));
                    s.layers.is_moving = true;
                    s.replay.lose();
                }
            }
            s.layers.turns[0] = true;
        }
    }
    let [width, height] = output;
    if let Some(held) = s.layers.held.get_mut(key.as_slice()) {
        held.painted = true;
        let image = Arc::clone(&held.image);
        if turn.is_some() && let Some(canvas) = s.layers.canvases.get_mut(&key[..content]) {
            canvas.used = true;
        }
        s.layers.stay(&key);
        s.layers.put_scratch_key(key);
        return Some(image);
    }
    let known = turn.and_then(|_| s.layers.canvases.remove(&key[..content])).map(|canvas| canvas.map);
    let is_kept = turn.is_none() && clips.is_empty() && !s.is_single;
    let map = known.or_else(|| match is_kept {
        true => s.layers.draw_kept(group, &key, scale, size),
        false => group.draw_sized(size, scale, &s.layers.drawn, &mut s.layers.sources, &mut s.layers.glyphs, true),
    });
    let image = map.and_then(|mut map| {
        let view = Transform::from_row(resolution, 0., 0., resolution, -left * resolution, -top * resolution);
        let mask = if clips.is_empty() { None } else { Some(cut_mask([width, height], clips, view)?) };
        let Some(t) = turn else {
            if let Some(mask) = &mask {
                map.apply_mask(mask);
            }
            return bitmap(map.width(), map.height(), map.take());
        };
        let [x, y, ..] = edges(&group.bounds);
        let t = t.on_grid(x, y, scale);
        let turned = if t.is_flat() {
            let mut turned = Pixmap::new(width, height)?;
            let paint = Paint { shader: Pattern::new(map.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, 1., blended(t.flat)), anti_alias: true, ..Paint::default() };
            let path = PathBuilder::from_rect(Rect::from_xywh(0., 0., map.width() as f32, map.height() as f32)?).transform(t.flat)?;
            turned.fill_path(&path, &paint, FillRule::Winding, view, mask.as_ref());
            turned
        } else {
            let (mut turned, _) = projected(&t, map.as_ref(), &place, [left, top], [resolution; 2], [width, height])?;
            if let Some(mask) = &mask {
                turned.apply_mask(mask);
            }
            turned
        };
        let canvas = Canvas { map, resolution: scale, sigma: 0., used: true, marks: Vec::new(), is_patched: false };
        s.layers.canvases.insert(key[..content].to_vec(), canvas);
        bitmap(width, height, turned.take())
    });
    if let Some(image) = &image {
        s.layers.held.insert(key.clone(), Held { image: Arc::clone(image), painted: true });
    }
    s.layers.put_scratch_key(key);
    image
}

pub(super) fn is_drawable(area: &Bounds<Pixels>, scale: f32) -> bool {
    let [w, h] = [area.size.width, area.size.height].map(|side| f32::from(side) * scale);
    w.max(h) <= MAX_TURNED_SIDE && w * h <= STILL_AREA
}

pub(in crate::desktop::stage) fn flatten(s: &mut Stage, start: usize, turn: Option<Placement>, clips: &[RoundedArea], opacity: f32) -> bool {
    let Some(mut group) = s.frame.items.get(start..).and_then(|items| Group::gather(items, start, &s.frame.stops, &s.layers.drawn)) else { return false };
    let (scale, Some(&clip)) = (s.scale, s.clips.last()) else { return false };
    let whole = match turn {
        Some(t) => t.area(edges(&if t.is_flat() { group.bounds } else { whole_pixels(group.bounds, scale).dilate(px(1. / scale)) })).unwrap_or(clip),
        None => group.bounds,
    };
    let whole = whole_pixels(whole, scale);
    s.replay.cut(&whole, &clip);
    let place = whole.intersect(&whole_pixels(clip, scale));
    if !place.is_empty() {
        group.bounds = match turn {
            Some(t) => {
                let shown = if is_drawable(&group.bounds, scale) { Some(group.bounds) } else { seen(t.flat, &clip).filter(|_| t.is_flat()).map(|seen| group.bounds.intersect(&seen)) };
                let Some(shown) = shown.filter(|shown| !shown.is_empty() && is_drawable(shown, scale)) else { return false };
                whole_pixels(shown, scale).dilate(px(1. / scale))
            }
            None => place,
        };
        group.is_sharp = true;
        if !is_drawable(&place, scale) {
            return false;
        }
        let Some(data) = picture(s, &mut group, place, turn, clips) else { return false };
        s.frame.items.truncate(start);
        s.layers.forget(start);
        s.push(Some(place), Shape::Image(media::Draw { opacity, ..media::Draw::whole(place, data) }));
        return true;
    }
    s.frame.items.truncate(start);
    s.layers.forget(start);
    true
}

fn full_rows(mask: &Item, stops: &[Stop], scale: f32) -> Option<Bounds<Pixels>> {
    let Shape::Quad(bounds, radii, Fill::Gradient { angle, start, len }, border, _) = &mask.shape else { return None };
    let (sin, cos) = angle.to_radians().sin_cos();
    if sin.abs() > 1e-6 || *radii != Corners::default() || *border != Edges::default() || !is_on_grid(bounds, scale) {
        return None;
    }
    let [left, top, right, bottom] = edges(bounds);
    let row = |at: f32| (top + bottom - cos * (2. * at - 1.) * (bottom - top)) / 2.;
    let rows = stops.get(*start as usize..)?.get(..usize::from(*len))?.windows(2).filter(|pair| pair.iter().all(|(_, color)| color.a >= 1.));
    let (up, down) = rows.map(|pair| (row(pair[0].0).min(row(pair[1].0)), row(pair[0].0).max(row(pair[1].0)))).max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))?;
    let (up, down) = ((up * scale).ceil() / scale, (down * scale).floor() / scale);
    (up < down).then(|| rect(left, up, right - left, down - up).intersect(&mask.clip))
}

fn is_exact(item: &Item, scale: f32) -> bool {
    match &item.shape {
        Shape::Text(..) => true,
        Shape::Quad(_, radii, Fill::Solid(color), border, _) => color.a >= 1. && *radii == Corners::default() && *border == Edges::default(),
        Shape::Image(draw) => {
            let [width, height] = output_size(&draw.image, scale);
            let size = draw.data.size(0);
            draw.opacity >= 1. && draw.radii == Corners::default() && is_on_grid(&draw.image, scale) && [size.width.0, size.height.0] == [width as i32, height as i32]
        }
        _ => false,
    }
}

fn extent(item: &Item) -> Option<Bounds<Pixels>> {
    match &item.shape {
        Shape::Quad(bounds, ..) => Some(*bounds),
        Shape::Path(outline, _) => Some(outline.area),
        Shape::Image(draw) => Some(draw.bounds.intersect(&draw.image)),
        _ => None,
    }
}

pub(in crate::desktop::stage) fn split_fade(s: &mut Stage, start: usize) -> bool {
    let (scale, Some(&clip)) = (s.scale, s.clips.last()) else { return false };
    if !s.groups.is_empty() || !s.layering.fades.is_empty() || s.layers.is_open() {
        return false;
    }
    let Some([Item { shape: Shape::Group(_, whole), .. }, content @ .., _, mask, Item { shape: Shape::Group(Layer::Mask, _), .. }]) = s.frame.items.get(start..) else { return false };
    let Some(full) = full_rows(mask, &s.frame.stops, scale) else { return false };
    s.replay.cut(&whole_pixels(*whole, scale), &clip);
    let view = whole_pixels(whole.intersect(&clip), scale);
    let (mut pieces, mut tops): (Vec<(Bounds<Pixels>, Range<usize>)>, Vec<usize>) = Default::default();
    let (mut parts, mut played) = (s.parts.after(start).iter().rev().peekable(), Vec::new());
    for (at, item) in (start + 1..start + 1 + content.len()).zip(content).rev() {
        while let Some(part) = parts.next_if(|part| part.items.end > at) {
            let part = part.limited(&full, pieces.iter().map(|(piece, _)| *piece));
            if s.holds(&part, &s.frame.items[part.items.clone()]) {
                played.push(part);
            }
        }
        let Some(seen) = drawn(item).map(|area| whole_pixels(area, scale).intersect(&view)) else { return false };
        if seen.is_empty() {
            continue;
        }
        let (mut area, mut items) = (extent(item).map_or(seen, |area| whole_pixels(area, scale).intersect(&view)), at..at + 1);
        let is_turning = s.frame.cycles.binary_search_by_key(&at, |cycling| cycling.item).is_ok();
        let is_free = || (is_turning || is_exact(item, scale)) && seen.is_contained_within(&full) && !pieces.iter().any(|(piece, _)| piece.intersects(&seen));
        if played.last().is_some_and(|part: &Part| part.items.contains(&at)) || is_free() {
            tops.push(at);
            continue;
        }
        while let Some(at) = pieces.iter().position(|(piece, _)| piece.intersects(&area)) {
            let (piece, others) = pieces.swap_remove(at);
            (area, items) = (area.union(&piece), items.start.min(others.start)..items.end.max(others.end));
        }
        pieces.push((area, items));
        if pieces.len() > MAX_PIECES {
            return false;
        }
    }
    let blank = || Item { clip: Bounds::default(), shape: Shape::Quad(Bounds::default(), Corners::default(), Fill::Solid(Hsla::transparent_black()), Edges::default(), Hsla::transparent_black()), curve: CornerCurve::Circular };
    let tops: Vec<_> = tops.into_iter().rev().map(|top| (top, replace(&mut s.frame.items[top], blank()))).collect();
    let pictures: Option<Vec<_>> = pieces.into_iter().map(|(place, items)| {
        let items = if place.is_contained_within(&full) { items } else { start..s.frame.items.len() };
        let mut group = Group::gather_within(&place, &s.frame.items[items.clone()], items.start, &s.frame.stops, &s.layers.drawn).filter(|_| is_drawable(&place, scale))?;
        group.bounds = place;
        group.is_sharp = true;
        Some((place, picture(s, &mut group, place, None, &[])?))
    }).collect();
    let Some(pictures) = pictures else {
        tops.into_iter().for_each(|(top, item)| s.frame.items[top] = item);
        return false;
    };
    s.frame.items.truncate(start);
    s.layers.forget(start);
    for (place, data) in pictures {
        s.push(Some(place), Shape::Image(media::Draw::whole(place, data)));
    }
    let first = s.frame.items.len();
    for part in &mut played {
        let place = |at: usize| first + tops.partition_point(|(top, _)| *top < at);
        part.items = place(part.items.start)..place(part.items.end);
    }
    for cycling in s.frame.cycles.iter_mut().filter(|cycling| cycling.item >= start) {
        cycling.item = tops.binary_search_by_key(&cycling.item, |(top, _)| *top).map_or(usize::MAX, |at| first + at);
    }
    played.reverse();
    s.parts.keep(start, played);
    s.frame.items.extend(tops.into_iter().map(|(_, item)| item));
    true
}

pub(in crate::desktop::stage) fn cut_corners(s: &mut Stage, start: usize, clip: Bounds<Pixels>, radii: [f32; 4]) -> Option<Bounds<Pixels>> {
    let (scale, &outer) = (s.scale, s.clips.last()?);
    let [left, top, right, bottom] = edges(&clip);
    let up = ((top + radii[0].max(radii[1])) * scale).ceil() / scale;
    let down = ((bottom - radii[2].max(radii[3])) * scale).floor() / scale;
    let is_nested = s.frame.items[start..].iter().any(|item| matches!(item.shape, Shape::Group(..)));
    let bands = if is_nested || !is_on_grid(&clip, scale) || down <= up { vec![clip] } else { vec![rect(left, top, right - left, up - top), rect(left, down, right - left, bottom - down)] };
    let mut drawn = Vec::new();
    for band in &bands {
        let whole = whole_pixels(*band, scale);
        s.replay.cut(&whole, &outer);
        let place = whole.intersect(&whole_pixels(outer, scale));
        if place.is_empty() {
            continue;
        }
        if !is_drawable(&place, scale) {
            return None;
        }
        let mut group = Group::gather_within(&place, &s.frame.items[start..], start, &s.frame.stops, &s.layers.drawn)?;
        if group.parts.is_empty() {
            continue;
        }
        group.bounds = place;
        group.is_sharp = true;
        drawn.push((place, picture(s, &mut group, place, None, &[(clip, radii)])?));
    }
    if is_nested {
        s.frame.items.truncate(start);
        s.layers.forget(start);
    }
    let middle = if bands.len() == 1 { Bounds::default() } else { rect(left, up, right - left, down - up) };
    for item in &mut s.frame.items[start..] {
        if touches(item, &clip) {
            item.clip = item.clip.intersect(&middle);
        }
    }
    for (place, data) in drawn {
        s.push(Some(place), Shape::Image(media::Draw::whole(place, data)));
    }
    (!is_nested).then_some(middle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{
        glass::set_window_effects,
        media::tests::exclusive,
        stage::{
            STAGE, begin, layer::{loom_fade_begin, loom_fade_end, loom_round_begin, loom_round_end}, loom_clip_pop, loom_clip_push, loom_group_begin, loom_group_end, loom_group_next,
            loom_gradient, loom_gradient_stop, loom_path_again, loom_path_begin, loom_path_close, loom_path_cycle, loom_path_fill, loom_path_kept, loom_path_line, loom_path_move, loom_path_stroke, loom_quad, loom_shadow, part::{loom_part_begin, loom_part_end}, reset, soft::{loom_turn_begin, loom_turn_clip, loom_turn_depth, loom_turn_end},
        },
        window::staged_at,
    };

    const RED: u32 = 0xff0000ff;
    const BLUE: u32 = 0x0000ffff;

    fn start(scale: f32) {
        reset();
        begin(rect(0., 0., 200., 200.), scale);
        set_window_effects(false);
    }

    fn quad(x: f32, y: f32, w: f32, h: f32, color: u32) {
        loom_quad(x, y, w, h, 0., 0., 0., 0., color, 0., 0);
    }

    fn shape(points: &[(f32, f32)], color: u32) {
        loom_path_begin();
        loom_path_move(points[0].0, points[0].1);
        for (x, y) in &points[1..] {
            loom_path_line(*x, *y);
        }
        loom_path_close();
        loom_path_fill(color, false);
    }

    fn block(x: f32, y: f32, w: f32, h: f32, color: u32) {
        shape(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)], color);
    }

    fn pictures() -> Vec<media::Draw> {
        STAGE.with_borrow(|s| s.frame.items.iter().filter_map(|item| if let Shape::Image(draw) = &item.shape { Some(media::Draw { data: draw.data(), ..*draw }) } else { None }).collect())
    }

    fn count() -> usize {
        STAGE.with_borrow(|s| s.frame.items.len())
    }

    fn color(draw: &media::Draw, x: f32, y: f32) -> [u8; 4] {
        let (size, [left, top, right, bottom]) = (draw.data.size(0), edges(&draw.image));
        let [width, height] = [size.width.0, size.height.0];
        let column = ((x - left) / (right - left) * width as f32) as i32;
        let row = ((y - top) / (bottom - top) * height as f32) as i32;
        let [b, g, r, a] = draw.data.as_bytes(0).unwrap().as_chunks::<4>().0[(row * width + column) as usize];
        [r, g, b, a]
    }

    #[test]
    fn a_wheel_turns_by_itself_only_where_no_round_corner_cuts_it() {
        let _guard = exclusive();
        for (y, height, is_held) in [(4., 20., true), (4., 100., true), (40., 100., false)] {
            start(1.);
            loom_round_begin();
            block(-10., -10., 120., 120., BLUE);
            loom_path_begin();
            loom_path_move(20., y);
            loom_path_line(30., y + 10.);
            assert!(loom_path_cycle([RED; 2].as_slice().into(), staged_at(), 0.04));
            loom_path_stroke(RED, 3., 1, 1);
            loom_round_end(0., 0., 100., height, 10., 10., 10., 10., false);
            assert_eq!(STAGE.with_borrow_mut(|s| s.end_cycles()).is_some(), is_held, "{y} of {height}");
        }
    }

    #[test]
    fn a_mask_cuts_the_content_of_its_group() {
        let _guard = exclusive();
        for scale in [1., 1.5, 2.] {
            start(scale);
            quad(0., 0., 200., 200., 0xffffffff);
            assert!(loom_group_begin(10., 10., 80., 80., false));
            quad(0., 0., 200., 200., RED);
            loom_group_next();
            shape(&[(50., 20.), (80., 80.), (20., 80.)], 0x000000ff);
            assert!(loom_group_end(0, 1.));
            let [draw] = &pictures()[..] else { panic!() };
            assert_eq!(count(), 2);
            assert_eq!([color(draw, 50., 60.), color(draw, 14., 14.), color(draw, 24., 30.)], [[255, 0, 0, 255], [0; 4], [0; 4]]);
        }
    }

    #[test]
    fn a_shadowed_stroke_masks_both_the_line_and_its_glow() {
        use crate::desktop::stage::soft::{loom_shade_begin, loom_shade_end};

        let _guard = exclusive();
        start(1.5);
        assert!(loom_group_begin(0., 0., 80., 40., false));
        quad(0., 0., 80., 40., BLUE);
        loom_group_next();
        loom_shade_begin();
        loom_path_begin();
        loom_path_move(4., 20.);
        loom_path_line(76., 20.);
        loom_path_stroke(0x000000ff, 1.5, 0, 0);
        assert!(loom_shade_end(0., 0., 5., 0x000000ff));
        assert!(loom_group_end(0, 1.));
        let [draw] = &pictures()[..] else { panic!() };
        assert_eq!(color(draw, 40., 20.), [0, 0, 255, 255]);
        assert!((1..255).contains(&color(draw, 40., 24.)[3]));
        assert_eq!(color(draw, 40., 39.), [0; 4]);
    }

    fn fading(angle: f32, stops: &[(f32, u32)], paint: impl FnOnce()) {
        assert!(loom_group_begin(0., 0., 200., 200., false));
        paint();
        loom_group_next();
        loom_gradient(angle);
        stops.iter().for_each(|(at, color)| loom_gradient_stop(*at, *color));
        quad(0., 0., 200., 200., 0);
        assert!(loom_group_end(0, 1.));
    }

    const EDGES: [(f32, u32); 4] = [(0., 0), (0.2, 0xff), (0.8, 0xff), (1., 0)];

    #[test]
    fn a_caret_in_a_fading_box_leaves_its_pictures_alone() {
        let _guard = exclusive();
        for scale in [1., 1.25, 1.5, 2.] {
            start(scale);
            let frame = |shows: bool| {
                begin(rect(0., 0., 200., 200.), scale);
                fading(180., &EDGES, || {
                    loom_quad(20., 10., 100., 120., 8., 8., 8., 8., RED, 0., 0);
                    loom_quad(20., 140., 100., 50., 8., 8., 8., 8., RED, 0., 0);
                    if shows {
                        quad(60., 90., 1., 20., BLUE);
                    }
                });
                (pictures(), count())
            };
            let ((shown, all), (hidden, fewer)) = (frame(true), frame(false));
            assert_eq!((shown.len(), all, fewer), (2, 3, 2), "{scale}");
            assert!(shown.iter().zip(&hidden).all(|(a, b)| Arc::ptr_eq(&a.data, &b.data)), "{scale}");
        }
    }

    #[test]
    fn only_a_mask_that_fades_up_or_down_is_split() {
        let _guard = exclusive();
        for (angle, stops, is_split) in [
            (180., &EDGES[..], true),
            (0., &EDGES[1..], true),
            (90., &EDGES, false),
            (180., &[(0., 0), (0.5, 0xff), (1., 0)], false),
            (180., &[(0., 0x80), (1., 0x80)], false),
        ] {
            start(1.);
            fading(angle, stops, || quad(60., 90., 1., 20., BLUE));
            assert_eq!(pictures().is_empty(), is_split, "{angle} {stops:?}");
        }
        start(1.);
        assert!(loom_fade_begin());
        fading(180., &EDGES, || quad(60., 90., 1., 20., BLUE));
        assert_eq!(pictures().len(), 1);
        loom_fade_end(0.5);
    }

    #[test]
    fn a_part_plays_by_itself_in_the_full_rows_of_a_fading_box() {
        let _guard = exclusive();
        thread_local! { static AT: std::cell::Cell<f32> = const { std::cell::Cell::new(0.) }; }
        extern "C" fn mark(_: u32, _: f64) -> f64 {
            loom_quad(80., AT.get(), 20., 20., 10., 10., 10., 10., RED, 0., 0);
            0.
        }
        let shows = [(90., 90., 0, true), (90., 100., 0, true), (90., 145., 0, false), (90., 30., 0, false), (145., 90., 0, false), (90., 90., 0x0000ff80, false), (90., 130., 0x0000ff80, false)];
        for (first, then, over, plays) in shows {
            for scale in [1., 1.5] {
                start(scale);
                set_window_effects(false);
                begin(rect(0., 0., 200., 200.), scale);
                AT.set(first);
                loom_round_begin();
                quad(0., 0., 200., 200., BLUE);
                fading(180., &EDGES, || {
                    loom_quad(20., 10., 160., 180., 8., 8., 8., 8., RED, 0., 0);
                    loom_part_begin();
                    mark(0, 0.);
                    assert!(loom_part_end(0., mark) > 0);
                    if over > 0 {
                        quad(70., if then > first { 125. } else { 90. }, 40., 20., over);
                    }
                });
                loom_round_end(0., 0., 200., 200., 12., 12., 12., 12., false);
                AT.set(then);
                let scene = crate::desktop::stage::end();
                assert_eq!(scene.has_parts() && scene.step(crate::desktop::window::staged_at() + 1.).is_some(), plays, "{first} {then} {over:x} {scale}");
            }
        }
    }

    #[test]
    fn a_wheel_turns_by_itself_in_the_full_rows_of_a_fading_box() {
        let _guard = exclusive();
        for (y, over, turns) in [(90., 0, true), (30., 0, false), (90., 0x0000ff80, false)] {
            start(1.);
            set_window_effects(false);
            fading(180., &EDGES, || {
                quad(20., 10., 160., 180., BLUE);
                loom_path_begin();
                loom_path_move(80., y);
                loom_path_line(90., y + 10.);
                assert!(loom_path_cycle([RED; 2].as_slice().into(), staged_at(), 0.04));
                loom_path_stroke(RED, 3., 1, 1);
                quad(70., y, 40., 10., over);
            });
            assert_eq!(STAGE.with_borrow_mut(|s| s.end_cycles()).is_none(), turns, "{y} {over:x}");
        }
    }

    #[test]
    fn a_cut_leaves_a_hole_in_the_group_around_it() {
        let _guard = exclusive();
        start(1.);
        assert!(loom_group_begin(0., 0., 60., 60., true));
        quad(0., 0., 60., 60., BLUE);
        assert!(loom_group_begin(20., 20., 20., 20., true));
        block(20., 20., 20., 20., RED);
        assert!(loom_group_end(2, 1.));
        assert!(loom_group_end(1, 1.));
        let [draw] = &pictures()[..] else { panic!() };
        assert_eq!([color(draw, 10., 10.), color(draw, 30., 30.)], [[0, 0, 255, 255], [0; 4]]);
        assert!(loom_group_begin(20., 20., 20., 20., true));
        block(20., 20., 20., 20., RED);
        assert!(!loom_group_end(2, 1.));
        assert_eq!(count(), 1);
    }

    #[test]
    fn overlapping_content_fades_as_one_picture() {
        let _guard = exclusive();
        start(1.);
        let paint = || {
            quad(10., 10., 40., 40., RED);
            quad(20., 20., 40., 40., BLUE);
        };
        assert!(loom_fade_begin());
        paint();
        assert!(loom_fade_end(0.5));
        let [draw] = &pictures()[..] else { panic!() };
        assert_eq!((draw.opacity, color(draw, 30., 30.), color(draw, 12., 12.)), (0.5, [0, 0, 255, 255], [255, 0, 0, 255]));
        let kept = Arc::clone(&draw.data);
        STAGE.with_borrow_mut(|s| s.layers.sweep(drop));
        begin(rect(0., 0., 200., 200.), 1.);
        assert!(loom_fade_begin());
        paint();
        assert!(loom_fade_end(0.25));
        assert!(Arc::ptr_eq(&pictures()[0].data, &kept));
        assert!(loom_fade_begin());
        quad(100., 100., 10., 10., RED);
        assert!(!loom_fade_end(0.5));
        assert_eq!(count(), 1);
    }

    #[test]
    fn a_rounded_clip_draws_only_its_corner_rows_in_software() {
        let _guard = exclusive();
        start(1.);
        loom_clip_push(20., 20., 100., 90.);
        loom_round_begin();
        block(0., 0., 200., 200., RED);
        loom_round_end(20., 20., 100., 90., 20., 20., 20., 20., false);
        loom_clip_pop();
        let drawn = pictures();
        assert_eq!(drawn.iter().map(|draw| draw.bounds).collect::<Vec<_>>(), [rect(20., 20., 100., 20.), rect(20., 90., 100., 20.)]);
        assert_eq!([color(&drawn[0], 21., 21.), color(&drawn[0], 70., 21.), color(&drawn[1], 118., 108.)], [[0; 4], [255, 0, 0, 255], [0; 4]]);
        assert_eq!(STAGE.with_borrow(|s| s.frame.items[0].clip), rect(20., 40., 100., 50.));
        start(1.);
        loom_clip_push(20., 20., 30., 30.);
        loom_round_begin();
        block(0., 0., 200., 200., RED);
        loom_round_end(20., 20., 30., 30., 15., 15., 15., 15., false);
        let [draw] = &pictures()[..] else { panic!() };
        assert_eq!(draw.bounds, rect(20., 20., 30., 30.));
        assert!(STAGE.with_borrow(|s| s.frame.items[0].clip.is_empty()));
        assert_eq!([color(draw, 21., 21.), color(draw, 35., 35.)], [[0; 4], [255, 0, 0, 255]]);
    }

    #[test]
    fn a_turned_view_becomes_a_picture_of_its_turned_content() {
        let _guard = exclusive();
        start(2.);
        assert!(loom_turn_begin());
        loom_shadow(0., 0., 20., 10., 0., 0., 0., 0., 0., 0., 0., 0., false, RED);
        loom_shadow(20., 0., 20., 10., 0., 0., 0., 0., 0., 0., 0., 0., false, BLUE);
        assert!(loom_turn_end(0., 1., -1., 0., 100., 50., 0.5));
        let [draw] = &pictures()[..] else { panic!() };
        assert_eq!((count(), draw.opacity), (1, 0.5));
        assert_eq!([color(draw, 95., 60.), color(draw, 95., 80.)], [[255, 0, 0, 255], [0, 0, 255, 255]]);
    }

    #[test]
    fn a_view_with_depth_is_a_trapezoid_in_software() {
        let _guard = exclusive();
        for scale in [1., 2., 4.] {
            let draw = |depth: f32, rounds: f32| {
                start(scale);
                assert!(loom_turn_begin());
                loom_shadow(0., 0., 100., 50., 0., 0., 0., 0., 0., 0., 0., 0., false, RED);
                loom_shadow(0., 50., 100., 50., 0., 0., 0., 0., 0., 0., 0., 0., false, BLUE);
                if rounds > 0. {
                    loom_turn_clip(20., 20., 100., 100., rounds, 0., 0., 0.);
                }
                loom_turn_depth(0., depth, 1.);
                assert!(loom_turn_end(1., 0., 0., 1., 20., 20., 1.));
                let [draw] = &pictures()[..] else { panic!() };
                media::Draw { data: draw.data(), ..*draw }
            };
            let flat = draw(0., 0.);
            assert_eq!([color(&flat, 22., 118.), color(&flat, 118., 118.), color(&flat, 60., 72.)], [[0, 0, 255, 255]; 3]);
            let deep = draw(0.01, 0.);
            let [left, top, right, bottom] = edges(&deep.bounds);
            assert!([10. - left, 20. - top, right - 120., bottom - 60.].iter().all(|soft| (0.0..4.).contains(soft)), "{:?}", deep.bounds);
            let shown = [(22., 21.), (112., 21.), (60., 50.), (12., 58.), (58., 58.), (66., 58.), (110., 50.)].map(|(x, y)| color(&deep, x, y));
            assert_eq!(shown, [[255, 0, 0, 255], [255, 0, 0, 255], [0, 0, 255, 255], [0, 0, 255, 255], [0, 0, 255, 255], [0; 4], [0; 4]]);
            let round = draw(0.01, 20.);
            assert_eq!([color(&round, 22., 21.), color(&round, 60., 30.), color(&round, 12., 58.)], [[0; 4], [255, 0, 0, 255], [0; 4]]);
        }
        reset();
    }

    #[test]
    fn a_view_that_reaches_the_eye_is_drawn_in_software() {
        let _guard = exclusive();
        for (view, depth, [sx, tx], (x, y)) in [([0., 0., 100., 100.], 0.125, [0.984375, -0.125], (7.2, 0.5)), ([-1000., 0., 2000., 100.], 0.0009989, [2., 0.], (80., 40.))] {
            start(1.);
            assert!(loom_turn_begin());
            loom_shadow(view[0], view[1], view[2], view[3], 0., 0., 0., 0., 0., 0., 0., 0., false, RED);
            loom_turn_depth(depth, 0., 1.);
            assert!(loom_turn_end(sx, 0., 0., 1., tx, 0., 1.));
            let [draw] = &pictures()[..] else { panic!("{depth}") };
            assert!(color(draw, x, y)[0] > 0, "{depth}");
        }
        reset();
    }

    #[test]
    fn a_kept_picture_belongs_to_one_depth_and_one_resolution() {
        let _guard = exclusive();
        reset();
        let mut turned = |depth: f32, side: f32, moves: bool| {
            begin(rect(0., 0., side, side), 1.);
            set_window_effects(false);
            STAGE.with_borrow_mut(|s| s.layers.turns[1] = moves);
            assert!(loom_turn_begin());
            loom_shadow(0., 0., 600., 600., 0., 0., 0., 0., 0., 0., 0., 0., false, RED);
            loom_turn_depth(depth, 0., 1.);
            assert!(loom_turn_end(4., 0., 0., 4., 0., 0., 1.));
            Arc::clone(&pictures()[0].data)
        };
        let coarse = turned(1. / 8192., 2048., true);
        let fine = turned(1. / 8192., 1024., false);
        assert_eq!(coarse.size(0), fine.size(0));
        assert!(!Arc::ptr_eq(&coarse, &fine));
        assert!(Arc::ptr_eq(&fine, &turned(1. / 8192., 1024., false)));
        assert!(!Arc::ptr_eq(&fine, &turned(1. / 4096., 1024., false)));
        reset();
    }

    #[test]
    fn what_cannot_be_drawn_in_software_is_taken_back() {
        let _guard = exclusive();
        start(1.);
        let paint = || {
            loom_shadow(10., 10., 40., 40., 0., 0., 0., 0., 0., 0., 4., 0., true, RED);
            block(10., 10., 40., 40., BLUE);
        };
        assert!(loom_group_begin(0., 0., 60., 60., false));
        paint();
        loom_group_next();
        block(10., 10., 40., 40., RED);
        assert!(!loom_group_end(0, 1.));
        assert!(loom_fade_begin());
        paint();
        assert!(!loom_fade_end(0.5));
        assert!(loom_turn_begin());
        paint();
        assert!(!loom_turn_end(0., 1., -1., 0., 100., 50., 1.));
        assert_eq!(count(), 0);
        loom_round_begin();
        paint();
        loom_round_end(10., 10., 40., 40., 9., 9., 9., 9., false);
        assert_eq!((count(), pictures().len()), (2, 0));
    }

    #[test]
    fn the_pictures_of_a_frame_have_a_limit() {
        let _guard = exclusive();
        reset();
        let side = 2048.;
        for _ in 0..2 {
            begin(rect(0., 0., 2. * side, side), 1.);
            set_window_effects(false);
            let fades = |w: f32| {
                assert!(loom_fade_begin());
                quad(0., 0., w, side, RED);
                quad(0., 0., 20., 20., BLUE);
                loom_fade_end(0.5)
            };
            assert!(!fades(side + 1.));
            assert_eq!([(); 5].map(|()| fades(side)), [true, true, true, true, false]);
            assert_eq!((count(), pictures().len()), (4, 4));
            STAGE.with_borrow_mut(|s| s.layers.sweep(drop));
        }
        reset();
    }

    #[test]
    fn a_large_view_is_coarser_only_while_it_turns() {
        let _guard = exclusive();
        for (side, moves) in [(1500., true), (400., false)] {
            reset();
            let mut turned = |angle: f32| {
                begin(rect(0., 0., 1600., 1600.), 1.);
                set_window_effects(false);
                assert!(loom_turn_begin());
                loom_shadow(0., 0., side, side, 0., 0., 0., 0., 0., 0., 0., 0., false, RED);
                let (sin, cos) = angle.sin_cos();
                assert!(loom_turn_end(cos, sin, -sin, cos, 0., 0., 1.));
                let (width, asks) = (pictures()[0].data.size(0).width.0, STAGE.with_borrow_mut(|s| std::mem::take(&mut s.layers.is_moving)));
                STAGE.with_borrow_mut(|s| s.layers.sweep(drop));
                (width, asks)
            };
            let first = turned(0.);
            assert!(!first.1 && first.0 >= side as i32);
            for angle in [0.02, 0.04, 0.06] {
                let (width, asks) = turned(angle);
                assert_eq!((width <= 1100, asks), (true, moves));
            }
            let rest = turned(0.06);
            assert!(!rest.1 && rest.0 >= side as i32 - 4);
            assert_eq!(turned(0.06), rest);
        }
        reset();
    }

    #[test]
    fn a_kept_path_sends_its_steps_again_inside_a_group() {
        let _guard = exclusive();
        start(1.);
        let points: Vec<_> = (0..64).map(|i| (10. + i as f32, 10. + (i % 7) as f32 * 5.)).collect();
        shape(&points, RED);
        let kept = loom_path_kept();
        assert_ne!(kept, 0);
        assert!(loom_path_again(kept, RED));
        assert!(loom_fade_begin());
        assert!(!loom_path_again(kept, RED));
        shape(&points, RED);
        quad(0., 0., 20., 20., BLUE);
        assert!(loom_fade_end(0.5));
        assert_eq!(pictures().len(), 1);
        reset();
    }
}
