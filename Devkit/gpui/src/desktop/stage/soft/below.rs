use super::{is_painted, Group, Held, Part, STILL_AREA, bitmap, edges, flat::{is_drawable, picture}};
use crate::desktop::{
    blend::{Blend, area, soft::{Mixed, Stencils}},
    image_cache::premultiplied,
    media,
    stage::{Item, Shape, Stage, hidden, layer::is_on_grid, settled},
};
use gpui::{Bounds, CornerCurve, Corners, Pixels, Point, RenderImage, px};
use std::sync::Arc;

const MOST_TEXELS: f32 = STILL_AREA / 4.;
const MOST_STRIPS: f32 = 8.;
const READ: u32 = u32::MAX - 4;
const STILL_FRAMES: u32 = 8;

pub(in crate::desktop) type Texels = Vec<[f32; 4]>;

pub(in crate::desktop) struct Place {
    pub size: [usize; 2],
    pub start: [f32; 2],
    pub texel: [f32; 2],
}

pub(in crate::desktop) trait Look {
    fn bounds(&self) -> Bounds<Pixels>;
    fn radii(&self) -> Corners<Pixels>;

    fn travels(&self) -> bool {
        false
    }

    fn opacity(&self) -> f32 {
        1.
    }

    fn step(&self, _: f32) -> Option<f32> {
        None
    }

    fn sign(&self, key: &mut Vec<u32>);
    fn change(&self, below: Texels, place: &Place) -> Texels;

    fn stamp(&self, _: &[[u8; 4]], _: &Place, _: &mut Stencils) -> Option<Vec<u8>> {
        None
    }
}

fn padded(texels: &[[f32; 4]], [width, height]: [usize; 2], pad: usize) -> Vec<u8> {
    let near = |at: usize, count: usize| at.saturating_sub(pad).min(count - 1);
    (0..height + 2 * pad)
        .flat_map(|y| {
            let row = &texels[near(y, height) * width..][..width];
            (0..width + 2 * pad).map(move |x| row[near(x, width)].map(|v| (v.clamp(0., 1.) * 255. + 0.5) as u8))
        })
        .collect::<Vec<_>>()
        .into_flattened()
}

fn texels(pixels: &[[u8; 4]]) -> Texels {
    pixels.iter().map(|pixel| pixel.map(|v| f32::from(v) / 255.)).collect()
}

pub(super) enum Fill {
    Waits(u32),
    Done { ground: Vec<u32>, ink: Vec<u8> },
}

fn fill(s: &mut Stage, key: &[u32], ground: &media::Ground<'_>, drawn: &Arc<RenderImage>) -> Option<Arc<RenderImage>> {
    let Fill::Waits(frames) = s.layers.fills.get_mut(&drawn.id)? else { return None };
    *frames += 1;
    if *frames != STILL_FRAMES {
        return None;
    }
    let (mut texels, [width, height]) = (ground.colors()?, ground.size());
    let ink = texels.as_chunks_mut::<4>().0.chunks_mut(8).zip(drawn.as_bytes(0)?.as_chunks::<4>().0.chunks(8)).map(|(texels, drawn)| {
        texels.iter_mut().zip(drawn).rev().fold(0, |ink, (texel, drawn)| {
            if drawn[3] > 0 {
                *texel = *drawn;
            }
            ink << 1 | drawn[3] >> 7
        })
    }).collect();
    let image = premultiplied(width, height, texels)?;
    media::know_opaque(&image);
    s.layers.fills.insert(image.id, Fill::Done { ground: ground.key(), ink });
    s.layers.held.insert(vec![READ, image.id.0 as u32], Held { image: Arc::clone(drawn), painted: true });
    s.layers.held.insert(key.to_vec(), Held { image: Arc::clone(&image), painted: true });
    Some(image)
}

fn without_ground(s: &mut Stage, data: &RenderImage) -> Option<Arc<RenderImage>> {
    let key = vec![READ, data.id.0 as u32];
    if let Some(held) = s.layers.held.get_mut(&key) {
        held.painted = true;
        return Some(Arc::clone(&held.image));
    }
    let Fill::Done { ink, .. } = s.layers.fills.get(&data.id)? else { return None };
    let mut texels = data.as_bytes(0)?.to_vec();
    for (texels, ink) in texels.as_chunks_mut::<4>().0.chunks_mut(8).zip(ink) {
        for (at, texel) in texels.iter_mut().enumerate().filter(|(at, _)| ink >> at & 1 == 0) {
            *texel = [0; 4];
        }
    }
    let size = data.size(0).map(|side| side.0 as u32);
    let image = premultiplied(size.width, size.height, texels)?;
    s.layers.held.insert(key, Held { image: Arc::clone(&image), painted: true });
    Some(image)
}

fn ground_in(area: Bounds<Pixels>, part: &Part, scale: f32) -> Option<media::Ground<'_>> {
    let Part::Picture(bounds, image, _, _, data) = part else { return None };
    media::Ground::new(area, data, settled(*bounds, scale), settled(*image, scale), scale)
}

fn read(s: &mut Stage, area: Bounds<Pixels>, step: f32, look: &impl Look) -> Option<Arc<RenderImage>> {
    let first = s.layering.fades.last().copied().unwrap_or(0);
    let items = s.frame.items.get(first..s.frame.items.len() - usize::from(casts_shadow(s, look)))?;
    let mut group = Group::collect(&area, items, first, &s.frame.stops, &s.layers.drawn, true, 0)?;
    s.layers.is_moving |= group.lacks_steps && !s.layers.read_areas[1].iter().any(|(_, read)| area.intersect(read) == area);
    (group.bounds, group.fit_pixels, group.is_sharp) = (area, true, step == 1.);
    group.leave_out_unseen(s.scale / step);
    if group.is_sharp {
        group.step_letters(s.scale);
    }
    if group.is_partial && look.step(s.scale).is_none() {
        return None;
    }
    let resolution = s.scale / step;
    let size = [area.size.width, area.size.height].map(|side| (f32::from(side) * resolution - 0.01).ceil().max(1.) as u32);
    let mut key = std::mem::take(&mut s.layers.scratch_key);
    let from = look.bounds().origin;
    let start = [f32::from(area.left() - from.x), f32::from(area.top() - from.y)];
    group.write_key(&mut key, resolution, 0., &s.layers.drawn);
    key.push(READ);
    key.extend(start.map(f32::to_bits));
    look.sign(&mut key);
    let ground = match group.parts.as_slice() {
        [(_, part)] if media::enlarges() && look.travels() && look.radii().max() == px(0.) && !group.lacks_steps && group.last_cover(s.scale).is_some() => ground_in(area, part, s.scale).filter(|ground| ground.size() == size),
        _ => None,
    };
    key.extend(ground.iter().flat_map(media::Ground::key));
    let image = if let Some(held) = s.layers.held.get_mut(key.as_slice()) {
        held.painted = true;
        let image = Arc::clone(&held.image);
        Some(ground.and_then(|ground| fill(s, &key, &ground, &image)).unwrap_or(image))
    } else {
        let mut waits = false;
        let map = group.draw_sized(size, resolution, &s.layers.drawn, &mut s.layers.sources, &mut s.layers.glyphs, step == 1.);
        let image = map.and_then(|map| {
            let (cells, pad) = (size.map(|side| side as usize), usize::from(step > 1.));
            let [width, height] = size.map(|side| side + 2 * pad as u32);
            let texel = [f32::from(area.size.width) / size[0] as f32, f32::from(area.size.height) / size[1] as f32];
            let (below, place) = (map.data().as_chunks::<4>().0, Place { size: cells, start, texel });
            let stamped = look.stamp(below, &place, &mut s.layers.stencils);
            waits = ground.is_some() && stamped.is_some();
            bitmap(width, height, stamped.unwrap_or_else(|| padded(&look.change(texels(below), &place), cells, pad)))
        });
        if let Some(image) = &image {
            if waits {
                s.layers.fills.insert(image.id, Fill::Waits(0));
            }
            s.layers.held.insert(key.clone(), Held { image: Arc::clone(image), painted: true });
        }
        image
    };
    s.layers.put_scratch_key(key);
    image
}

pub(super) struct Slid {
    key: Vec<u32>,
    origin: Point<Pixels>,
    covered: Bounds<Pixels>,
    pub(super) strips: Vec<(Bounds<Pixels>, Arc<RenderImage>)>,
    pub(super) painted: bool,
}

fn reaches(covered: Bounds<Pixels>, shown: Bounds<Pixels>) -> bool {
    let ([left, top, right, bottom], [l, t, r, b]) = (edges(&covered), edges(&shown));
    l >= left - 0.1 && t >= top - 0.1 && r <= right + 0.1 && b <= bottom + 0.1
}

fn own_key(s: &Stage, look: &impl Look) -> Option<(Vec<u32>, Option<Part>)> {
    let (bounds, shown) = (look.bounds(), look.bounds().intersect(&s.clips[0]));
    let first = s.layering.fades.last().copied().unwrap_or(0);
    let items = s.frame.items.get(first..s.frame.items.len() - usize::from(casts_shadow(s, look)))?;
    let mut group = Group::collect(&shown, items, first, &s.frame.stops, &s.layers.drawn, true, 0)?;
    let inner = shown.dilate(px(-0.01));
    group.bounds = inner;
    let cover = group.last_cover(s.scale)?;
    if group.is_partial || group.lacks_steps {
        return None;
    }
    group.parts.drain(..cover);
    group.areas.drain(..cover);
    group.parts.retain(|(_, part)| !part.is_clear());
    for (clip, _) in &mut group.parts {
        if clip.intersect(&inner) == inner {
            *clip = bounds;
        }
    }
    group.bounds = bounds;
    let mut key = Vec::new();
    group.write_key(&mut key, s.scale, 1., &s.layers.drawn);
    look.sign(&mut key);
    Some((key, group.parts.into_iter().next().map(|(_, part)| part)))
}

fn draw_slid(s: &mut Stage, look: &impl Look, (key, cover): &(Vec<u32>, Option<Part>), area: Bounds<Pixels>) -> bool {
    let (origin, scale) = (look.bounds().origin, s.scale);
    let Some(slid) = s.layers.slid.iter_mut().find(|slid| slid.key == *key) else { return false };
    let mut shown = look.bounds().intersect(&s.clips[0]);
    shown.origin -= origin;
    if slid.origin == origin || slid.strips.is_empty() || !reaches(slid.covered, shown) {
        return false;
    }
    slid.painted = true;
    let by = |now: Pixels, then: Pixels| px((f32::from(now - then) * scale).round() / scale);
    let by = gpui::point(by(origin.x, slid.origin.x), by(origin.y, slid.origin.y));
    let strips = slid.strips.clone();
    s.replay.lose();
    let end = if s.parts.is_open() { usize::MAX } else { s.frame.items.len() };
    s.layers.read_areas[0].push((end, area));
    for (mut image, mut data) in strips {
        s.layers.held.values_mut().filter(|held| held.image.id == data.id).for_each(|held| held.painted = true);
        image.origin += by;
        if let Some(Fill::Done { ground: kept, .. }) = s.layers.fills.get(&data.id) && cover.as_ref().and_then(|cover| ground_in(image, cover, scale)).is_none_or(|ground| ground.key() != *kept) {
            data = without_ground(s, &data).unwrap_or(data);
        }
        let bounds = image.intersect(&area);
        if !bounds.is_empty() {
            s.push(Some(bounds), Shape::Image(media::Draw { bounds, image, radii: Corners::default(), opacity: look.opacity(), data }));
        }
    }
    true
}

fn keep_slid(s: &mut Stage, look: &impl Look, key: Vec<u32>, strips: Vec<(Bounds<Pixels>, Arc<RenderImage>)>) {
    let origin = look.bounds().origin;
    let mut covered = look.bounds().intersect(&s.clips[0]);
    covered.origin -= origin;
    let on_grid = is_on_grid(&look.bounds(), s.scale);
    let kept = s.layers.slid.iter().position(|slid| slid.key == key);
    let is_still = kept.is_some_and(|at| s.layers.slid[at].origin == origin);
    let strips = if on_grid || is_still { strips } else { Vec::new() };
    let slid = Slid { key, origin, covered, strips, painted: true };
    match kept {
        None => s.layers.slid.push(slid),
        Some(at) if is_still || s.layers.slid[at].strips.is_empty() || !reaches(s.layers.slid[at].covered, covered) => s.layers.slid[at] = slid,
        Some(at) => s.layers.slid[at].painted = true,
    }
}

fn casts_shadow(s: &Stage, look: &impl Look) -> bool {
    s.frame.items.last().is_some_and(|item| matches!(&item.shape, Shape::Shadow(bounds, ..) if *bounds == look.bounds()))
}

fn cut_shadow(s: &mut Stage, look: &impl Look) {
    let Some(Item { clip, shape: Shape::Shadow(bounds, radii, shadow), curve }) = s.frame.items.pop() else { return };
    let strips = match hidden::inside(&bounds, &look.radii(), CornerCurve::Circular, &clip, s.scale) {
        Some(inside) => hidden::around(clip, inside).collect(),
        None => vec![clip],
    };
    s.frame.items.extend(strips.into_iter().map(|clip| Item { clip, shape: Shape::Shadow(bounds, radii, shadow.clone()), curve }));
}

fn strips(area: Bounds<Pixels>, count: usize, scale: f32) -> impl Iterator<Item = Bounds<Pixels>> {
    let [left, top, right, bottom] = edges(&area);
    let rows = ((bottom - top) * scale).round() as usize;
    let edge = move |index: usize| if index == count { bottom } else { top + (rows * index / count) as f32 / scale };
    (0..count).map(move |index| Bounds::from_corners(gpui::point(px(left), px(edge(index))), gpui::point(px(right), px(edge(index + 1)))))
}

pub(in crate::desktop::stage) fn paint_below(s: &mut Stage, look: &impl Look) -> bool {
    let bounds = look.bounds();
    if s.layers.is_open() {
        return false;
    }
    let Some(clip) = s.visible_clip(Some(bounds)) else { return true };
    let Some(area) = area(bounds, s.scale) else { return true };
    let area = area.map(|edge| px(edge.as_f32() / s.scale)).intersect(&s.clips[0]);
    if area.intersect(&clip).is_empty() {
        return true;
    }
    let pixels = f32::from(area.size.width) * f32::from(area.size.height) * s.scale * s.scale;
    let mut step = look.step(s.scale).unwrap_or(1.);
    while look.step(s.scale).is_some() && pixels / (step * step) > MOST_TEXELS {
        step *= 2.;
    }
    let count = (pixels / (step * step) / STILL_AREA).ceil().max(1.);
    let radii = look.radii();
    if count > MOST_STRIPS || count > 1. && radii.max() * count > area.size.height {
        return false;
    }
    let own = (look.travels() && radii.max() == px(0.)).then(|| own_key(s, look)).flatten();
    if own.as_ref().is_some_and(|own| draw_slid(s, look, own, area)) {
        return true;
    }
    s.replay.lose();
    let end = if s.parts.is_open() { usize::MAX } else { s.frame.items.len() };
    s.layers.read_areas[0].push((end, area));
    let first = s.layering.fades.last().copied().unwrap_or(0);
    let under = s.frame.items.get(first..s.frame.items.len() - usize::from(casts_shadow(s, look)));
    s.layers.reads_unpainted |= !under.is_some_and(|under| is_painted(under, &s.frame.stops, &area));
    let Some(pictures) = strips(area, count as usize, s.scale).map(|strip| Some((strip, read(s, strip, step, look)?))).collect::<Option<Vec<_>>>() else { return false };
    if look.opacity() < 1. && casts_shadow(s, look) {
        cut_shadow(s, look);
    }
    if let Some((key, _)) = own {
        keep_slid(s, look, key, pictures.clone());
    }
    for (strip, data) in pictures {
        let [left, top, right, bottom] = edges(&strip);
        let image = if step > 1. {
            let size = data.size(0);
            let [across, down] = [(right - left) / (size.width.0 - 2) as f32, (bottom - top) / (size.height.0 - 2) as f32];
            Bounds::from_corners(gpui::point(px(left - across), px(top - down)), gpui::point(px(right + across), px(bottom + down)))
        } else {
            strip
        };
        let mut corners = radii;
        if strip.top() > area.top() {
            (corners.top_left, corners.top_right) = (px(0.), px(0.));
        }
        if strip.bottom() < area.bottom() {
            (corners.bottom_left, corners.bottom_right) = (px(0.), px(0.));
        }
        s.push(Some(strip), Shape::Image(media::Draw { bounds: strip, image, radii: corners, opacity: look.opacity(), data }));
    }
    true
}

pub(in crate::desktop::stage) fn mix_below(s: &mut Stage, start: usize, bounds: Bounds<Pixels>, blend: Blend, opacity: f32) -> bool {
    let Some(mut group) = s.frame.items.get(start..).and_then(|items| Group::gather_within(&bounds, items, start, &s.frame.stops, &s.layers.drawn)) else { return false };
    if !is_drawable(&bounds, s.scale) {
        return false;
    }
    (group.bounds, group.is_sharp) = (bounds, is_on_grid(&bounds, s.scale));
    let Some(drawn) = picture(s, &mut group, bounds, None, &[]) else { return false };
    s.frame.items.truncate(start);
    s.layers.forget(start);
    s.layers.mix(start);
    paint_below(s, &Mixed { blend, bounds, opacity, drawn })
}

#[cfg(test)]
mod tests {
    use super::{super::sides, *};
    use crate::desktop::{
        backdrop::{LoomBackdrop, loom_backdrop},
        blend::Pattern,
        glass::set_window_effects,
        media::{enlarged::tests::{Random, Shown, want}, tests::exclusive},
        stage::{
            STAGE, begin, end, expect_single_frame, image, pattern,
            layer::{loom_fade_begin, loom_fade_end, loom_mix_end, loom_round_begin, loom_round_end},
            loom_blend, loom_clip_pop, loom_clip_push, loom_group_begin, loom_group_end, loom_group_next, loom_path_again, loom_path_begin, loom_path_close, loom_path_cycle, loom_path_fill, loom_path_kept, loom_path_line, loom_path_move, loom_path_name, loom_path_stroke, loom_quad, loom_shadow, rect,
            part::{loom_part_begin, loom_part_end},
            replay::{LoomStretch, loom_record_begin, loom_record_end, loom_replay, loom_replay_number},
            reset, soft::{loom_turn_begin, loom_turn_end},
        },
        window::staged_at,
    };
    use gpui::{EffectContents, EffectFormat, EffectImage, EffectTexture};
    use std::rc::Rc;

    fn start() {
        reset();
        set_window_effects(false);
        frame();
    }

    fn frame() {
        begin(rect(0., 0., 200., 200.), 1.);
    }

    fn quad(x: f32, y: f32, w: f32, h: f32, color: u32) {
        loom_quad(x, y, w, h, 0., 0., 0., 0., color, 0., 0);
    }

    fn triangle(x: f32) {
        loom_path_begin();
        corners(x);
    }

    fn corners(x: f32) {
        loom_path_move(x, 0.);
        loom_path_line(x + 90., 0.);
        loom_path_line(x, 90.);
        loom_path_close();
        loom_path_fill(0x00ff00ff, false);
    }

    fn drop(x: f32, y: f32, w: f32, h: f32) -> bool {
        let look = LoomBackdrop { blur: 8., saturation: 1., opacity: 1., ..LoomBackdrop::default() };
        loom_backdrop(x, y, w, h, 6., 6., 6., 6., look, [].as_slice().into())
    }

    fn last() -> media::Draw {
        STAGE.with_borrow(|s| match &s.frame.items.last().unwrap().shape {
            Shape::Image(draw) => media::Draw { data: draw.data(), ..*draw },
            _ => panic!("no picture"),
        })
    }

    fn at(draw: &media::Draw, x: f32, y: f32) -> [u8; 4] {
        let (size, [left, top, right, bottom]) = (draw.data.size(0), edges(&draw.image));
        let [column, row] = [(x - left) / (right - left) * size.width.0 as f32, (y - top) / (bottom - top) * size.height.0 as f32].map(|v| v as usize);
        let [b, g, r, a] = draw.data.as_bytes(0).unwrap().as_chunks::<4>().0[row * size.width.0 as usize + column];
        [r, g, b, a]
    }

    fn asks_again() -> bool {
        STAGE.with_borrow_mut(|s| s.layers.asks_again())
    }

    #[test]
    fn a_backdrop_is_one_small_picture_until_what_is_below_changes() {
        let _guard = exclusive();
        start();
        let paint = |color: u32, far: u32| {
            quad(0., 0., 200., 200., 0xffffffff);
            quad(20., 40., 40., 40., color);
            quad(20., 150., 40., 40., far);
            assert!(drop(20., 20., 100., 80.));
            last()
        };
        let first = paint(0xff0000ff, 0x123456ff);
        let size = first.data.size(0);
        assert_eq!([size.width.0, size.height.0], [27, 22]);
        assert_eq!(edges(&first.bounds), [20., 20., 120., 100.]);
        assert_eq!(edges(&first.image), [16., 16., 124., 104.]);
        assert!(at(&first, 35., 60.)[1] < 90 && at(&first, 110., 60.)[1] > 250);
        frame();
        assert!(Arc::ptr_eq(&first.data, &paint(0xff0000ff, 0x654321ff).data));
        frame();
        assert!(!Arc::ptr_eq(&first.data, &paint(0x0000ffff, 0x123456ff).data));
        frame();
        quad(0., 0., 200., 200., 0xffffffff);
        loom_shadow(20., 20., 100., 80., 6., 6., 6., 6., 0., 0., 20., 0., false, 0x000000ff);
        assert!(drop(20., 20., 100., 80.));
        assert_eq!(at(&last(), 25., 60.), [255; 4]);
    }

    #[test]
    fn a_pattern_is_kept_only_while_what_is_below_it_changes() {
        let _guard = exclusive();
        start();
        let pixels = (0..64_u8).flat_map(|i| [0, 0, 0, i * 4]).collect();
        let texture = EffectTexture { size: [8, 8], format: EffectFormat::Rgba8Unorm, mip_levels: 1 };
        let picture = Rc::new(EffectImage { texture, contents: EffectContents::Pixels(pixels) });
        let area = rect(0., 0., 200., 200.);
        let paint = |color: u32| {
            quad(0., 0., 200., 200., color);
            let picture = Rc::clone(&picture);
            assert!(pattern(Pattern { blend: Blend::new(8, false).unwrap(), bounds: area, radii: Corners::default(), tile: area, columns: 1, opacity: 1., id: 1, picture }));
            let pixel = at(&last(), 199., 199.);
            let kept = STAGE.with_borrow_mut(|s| {
                s.layers.sweep(|_| {});
                s.layers.stencils.len()
            });
            frame();
            (pixel, kept)
        };
        assert_eq!(paint(0x808080ff), ([0x41, 0x41, 0x41, 255], 1));
        assert_eq!(paint(0xff8000ff), ([255, 0x41, 0, 255], 1));
        assert_eq!(paint(0xff8000ff), ([255, 0x41, 0, 255], 0));
    }

    fn picture(alpha: u8) -> Arc<RenderImage> {
        let pixels = (0..64_u8).flat_map(|i| [i * 4, 255 - i, i * 2, if i == 9 { alpha } else { 255 }]).collect();
        bitmap(8, 8, pixels).unwrap()
    }

    fn show(area: [f32; 4], radius: f32, opacity: f32, data: &Arc<RenderImage>) {
        let [x, y, w, h] = area;
        let radii = Corners { top_left: px(radius), ..Corners::default() };
        image(media::Draw { radii, opacity, ..media::Draw::whole(rect(x, y, w, h), Arc::clone(data)) });
    }

    #[test]
    fn only_what_shows_below_is_read() {
        let _guard = exclusive();
        const AREA: [f32; 4] = [20., 20., 100., 80.];
        let (opaque, holed) = (picture(255), picture(254));
        let round = |[x, y, w, h]: [f32; 4], r: f32, color: u32, border: f32, edge: u32| loom_quad(x, y, w, h, r, 0., 0., 0., color, border, edge);
        let full = |color: u32| quad(0., 0., 200., 200., color);
        let is_kept = |paint: &dyn Fn(u32)| {
            let blend = || {
                loom_blend(1, false);
                round(AREA, 0., 0xd0e0f0ff, 0., 0);
            };
            let backdrop = || assert!(drop(20., 20., 100., 80.));
            [&blend as &dyn Fn(), &backdrop].map(|read| {
                start();
                let [first, second] = [0xff0000ff, 0x0000ffff].map(|color| {
                    paint(color);
                    read();
                    let data = last().data;
                    frame();
                    data
                });
                Arc::ptr_eq(&first, &second)
            })
        };
        let covers: [(&str, &dyn Fn()); 6] = [
            ("a rectangle", &|| full(0x808080ff)),
            ("a rectangle of the same size", &|| round(AREA, 0., 0x808080ff, 0., 0)),
            ("a picture", &|| show([0., 0., 200., 200.], 0., 1., &opaque)),
            ("a picture of the same size", &|| show(AREA, 0., 1., &opaque)),
            ("a rectangle below others", &|| {
                full(0x808080ff);
                round([30., 30., 40., 40.], 9., 0xff00ff80, 2., 0x00ff00ff);
            }),
            ("a clip of the same size", &|| {
                loom_clip_push(20., 20., 100., 80.);
                full(0x808080ff);
                loom_clip_pop();
            }),
        ];
        for (name, cover) in covers {
            let is_same = is_kept(&|color| {
                full(color);
                triangle(color as u8 as f32 / 100.);
                cover();
            });
            assert_eq!(is_same, [true; 2], "{name}");
        }
        let gaps: [(&str, &dyn Fn()); 11] = [
            ("nothing", &|| ()),
            ("less than a pixel short", &|| round([20.6, 20., 100., 80.], 0., 0x808080ff, 0., 0)),
            ("a round corner", &|| round(AREA, 6., 0x808080ff, 0., 0)),
            ("a rectangle that is not quite opaque", &|| full(0x808080fe)),
            ("a smaller clip", &|| {
                loom_clip_push(20., 20., 100., 79.);
                full(0x808080ff);
                loom_clip_pop();
            }),
            ("a picture with a hole", &|| show(AREA, 0., 1., &holed)),
            ("a faint picture", &|| show(AREA, 0., 0.99, &opaque)),
            ("a picture with a round corner", &|| show(AREA, 6., 1., &opaque)),
            ("a mixed rectangle", &|| {
                loom_blend(1, false);
                full(0x808080ff);
            }),
            ("a faint view", &|| {
                assert!(loom_fade_begin());
                full(0x808080ff);
                round([30., 30., 40., 40.], 0., 0x00ff00ff, 0., 0);
                assert!(loom_fade_end(0.5));
            }),
            ("a turned view", &|| {
                assert!(loom_turn_begin());
                show(AREA, 0., 1., &opaque);
                assert!(loom_turn_end(0.96, 0.28, -0.28, 0.96, 0., 0., 1.));
            }),
        ];
        for (name, gap) in gaps {
            let is_same = is_kept(&|color| {
                full(color);
                gap();
            });
            assert_eq!(is_same, [false; 2], "{name}");
        }
        let above: [(&str, &dyn Fn(u32)); 5] = [
            ("a clear rectangle", &|color| if color == 0xff0000ff { full(0xffffff00) }),
            ("a clear rectangle with a clear edge", &|color| if color == 0xff0000ff { round(AREA, 0., 0, 3., 0) }),
            ("the edge of a clear rectangle", &|color| round(AREA, 0., 0, 3., color)),
            ("the shadow of a clear rectangle", &|color| {
                loom_shadow(40., 40., 40., 40., 0., 0., 0., 0., 0., 0., 4., 0., false, color);
                round([40., 40., 40., 40.], 0., 0, 0., 0);
            }),
            ("a rectangle", &|color| round([40., 40., 40., 40.], 0., color, 0., 0)),
        ];
        for (index, (name, paint)) in above.into_iter().enumerate() {
            let is_same = is_kept(&|color| {
                full(0x808080ff);
                paint(color);
            });
            assert_eq!(is_same, [index < 2; 2], "{name}");
        }
        reset();
    }

    #[test]
    fn what_is_left_out_changes_no_pixel() {
        let _guard = exclusive();
        let pictures = [picture(255), picture(254)];
        let mut seed = 7_u32;
        let mut pick = |count: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % count
        };
        let mut left_out = 0;
        for round in 0..640 {
            start();
            let scale = [1., 1.25, 1.5, 2.][pick(4) as usize];
            begin(rect(0., 0., 200., 200.), scale);
            for _ in 0..2 + pick(7) {
                let is_wide = pick(2) == 0;
                let mut side = |start: f32| if is_wide { [start, 200. - 2. * start] } else { [pick(60) as f32 / 2., 90. + pick(40) as f32 / 2.] };
                let ([x, w], [y, h]) = (side(0.), side(0.));
                let is_clipped = pick(4) == 0;
                if is_clipped {
                    loom_clip_push(pick(40) as f32 / 2., pick(40) as f32 / 2., 90. + pick(90) as f32, 90. + pick(90) as f32);
                }
                let color = pick(256) << 24 | pick(256) << 16 | pick(256) << 8 | [0, 0x80, 0xff, 0xff][pick(4) as usize];
                let radius = [0., 0., 0., 7.][pick(4) as usize];
                match pick(6) {
                    0..3 => loom_quad(x, y, w, h, radius, 0., 0., radius, color, [0., 0., 2.][pick(3) as usize], color.rotate_left(16)),
                    3..5 => show([x, y, w, h], radius, [1., 1., 0.5][pick(3) as usize], &pictures[usize::from(pick(4) == 0)]),
                    _ => loom_shadow(x, y, w, h, radius, 0., 0., radius, 0., 3., 5., 0., false, color),
                }
                if is_clipped {
                    loom_clip_pop();
                }
            }
            let place = area(rect(10., 12.5, 100. + pick(80) as f32, 100. + pick(80) as f32), scale).unwrap().map(|edge| px(edge.as_f32() / scale));
            let step = [1., 1., 4.][pick(3) as usize];
            STAGE.with_borrow_mut(|s| {
                let mut group = Group::collect(&place, &s.frame.items, 0, &s.frame.stops, &s.layers.drawn, true, 0).unwrap();
                (group.bounds, group.fit_pixels, group.is_sharp) = (place, true, step == 1.);
                let size = [place.size.width, place.size.height].map(|side| (f32::from(side) * scale / step - 0.01).ceil() as u32);
                let [whole, less] = [false, true].map(|is_less| {
                    let count = group.parts.len();
                    if is_less {
                        group.leave_out_unseen(scale / step);
                        assert_eq!(group.parts.len(), group.areas.len());
                    }
                    left_out += count - group.parts.len();
                    group.draw_sized(size, scale / step, &s.layers.drawn, &mut s.layers.sources, &mut s.layers.glyphs, step == 1.).unwrap()
                });
                let apart = whole.data().chunks(4).zip(less.data().chunks(4)).filter(|(a, b)| a != b).count();
                assert_eq!(apart, 0, "round {round}");
            });
        }
        assert!(left_out > 600, "{left_out}");
        reset();
    }

    fn page(x: f32, width: f32, scale: f32, gradient: &Arc<RenderImage>) -> Vec<media::Draw> {
        page_on(media::Draw::whole(rect(x, 0., width, 200.), Arc::clone(gradient)), scale)
    }

    fn page_on(ground: media::Draw, scale: f32) -> Vec<media::Draw> {
        let [x, width] = [ground.bounds.origin.x, ground.bounds.size.width].map(f32::from);
        begin(rect(0., 0., 200., 200.), scale);
        quad(0., 0., 200., 200., 0x102030ff);
        image(ground);
        let texture = EffectTexture { size: [8, 8], format: EffectFormat::Rgba8Unorm, mip_levels: 1 };
        let pixels = (0..64_u8).flat_map(|i| [0, 0, 0, i * 4]).collect();
        let picture = Rc::new(EffectImage { texture, contents: EffectContents::Pixels(pixels) });
        let (bounds, tile) = (rect(x, 0., width, 200.), rect(x, 0., 16., 16.));
        assert!(pattern(Pattern { blend: Blend::new(8, false).unwrap(), bounds, radii: Corners::default(), tile, columns: 8, opacity: 1., id: 1, picture }));
        let drawn = STAGE.with_borrow_mut(|s| {
            let drawn = s.frame.items.iter().skip(2).filter_map(|item| match &item.shape {
                Shape::Image(draw) => Some(media::Draw { data: draw.data(), ..*draw }),
                _ => None,
            }).collect::<Vec<_>>();
            s.layers.sweep(|_| {});
            drawn
        });
        drawn
    }

    fn seen(draws: &[media::Draw]) -> Vec<[u8; 4]> {
        let mut pixels = Vec::new();
        for y in 0..200 {
            for x in 0..200 {
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                if let Some(draw) = draws.iter().find(|draw| draw.bounds.contains(&gpui::point(px(x), px(y)))) {
                    pixels.push(at(draw, x, y));
                }
            }
        }
        pixels
    }

    #[test]
    fn a_sliding_page_keeps_its_blended_wallpaper() {
        let _guard = exclusive();
        let (gradient, other) = (picture(255), picture(255));
        let slide = [60., 47., 31., 9., 0., -13., -37.];
        let anew = slide.map(|x| {
            start();
            seen(&page(x, 120., 1., &gradient))
        });
        start();
        let first = page(80., 120., 1., &gradient).remove(0).data;
        for (x, anew) in slide.into_iter().zip(anew) {
            let draws = page(x, 120., 1., &gradient);
            assert!(Arc::ptr_eq(&draws[0].data, &first), "at {x}");
            assert_eq!(seen(&draws), anew, "at {x}");
        }
        for x in [-33.3, -41.7, -0.1] {
            assert!(Arc::ptr_eq(&page(x, 120., 1., &gradient)[0].data, &first), "at {x}");
        }
        let between = page(20.3, 120., 1., &gradient).remove(0);
        assert!(Arc::ptr_eq(&between.data, &first));
        assert_eq!(edges(&between.image), [20., 0., 140., 200.]);
        for (name, x, width, scale, gradient) in [("size", 20., 110., 1., &gradient), ("scale", 20., 120., 2., &gradient), ("colors", 20., 120., 1., &other)] {
            let draws = page(x, width, scale, gradient);
            assert!(!Arc::ptr_eq(&draws[0].data, &first), "{name}");
        }
        reset();
    }

    #[test]
    fn a_still_pattern_on_an_enlarged_picture_becomes_opaque_and_changes_no_pixel() {
        let _guard = exclusive();
        let mut random = Random(17);
        for case in 0..48 {
            let scale = [1., 1.25, 1.5, 2.][case % 4];
            let (color, opacity) = ([0, 255][case / 4 % 2], [1., 0.5, 0.2][case % 3]);
            let gradient = { let sides = [(); 2].map(|()| 3 + random.below(20)); random.picture(sides[0], sides[1]) };
            let [x, y] = [(); 2].map(|()| random.between(-40., 0.));
            let place = rect(x, y, random.between(201., 240.) - x, random.between(201., 240.) - y);
            let pixels = (0..256).flat_map(|i| { let ink = if i % 3 == 0 { 0 } else { random.below(256) as u8 }; let color = if color == 0 { 0 } else { ink }; [color, color, color, ink] }).collect();
            let texture = EffectTexture { size: [16, 16], format: EffectFormat::Rgba8Unorm, mip_levels: 1 };
            let ink = Rc::new(EffectImage { texture, contents: EffectContents::Pixels(pixels) });
            let frames = [false, true].map(|fills| {
                let mut shown = Shown::new(scale, fills);
                start();
                (0..STILL_FRAMES + 3).map(|frame| {
                    begin(rect(0., 0., 200., 200.), scale);
                    image(media::Draw::whole(place, Arc::clone(&gradient)));
                    let (bounds, tile) = (rect(0., 0., 200., 200.), rect(0., 0., 64., 200.));
                    assert!(pattern(Pattern { blend: Blend::new([8, 1][case / 8 % 2], false).unwrap(), bounds, radii: Corners::default(), tile, columns: 4, opacity, id: case as u64, picture: Rc::clone(&ink) }));
                    let above = last();
                    assert_eq!(media::is_opaque(&above.data), fills && frame >= STILL_FRAMES, "case {case}");
                    shown.frame(vec![media::Draw::whole(place, Arc::clone(&gradient)), above])
                }).collect::<Vec<_>>()
            });
            assert!(frames[0] == frames[1], "case {case}: {place:?}, scale {scale}");
        }
        reset();
    }

    #[test]
    fn a_pattern_becomes_opaque_once_the_renderer_is_known() {
        let _guard = exclusive();
        let gradient = Random(3).picture(9, 11);
        start();
        for is_known in [false, true] {
            want(is_known);
            let opaque: Vec<_> = (0..=STILL_FRAMES).map(|_| media::is_opaque(&page(0., 120., 1., &gradient)[0].data)).collect();
            assert!(opaque.iter().enumerate().all(|(frame, opaque)| *opaque == (is_known && frame as u32 == STILL_FRAMES)), "{opaque:?}");
        }
        reset();
    }

    #[test]
    fn a_strip_shows_the_same_gradient_as_the_whole() {
        let _guard = exclusive();
        let mut random = Random(23);
        for scale in [1., 1.25, 1.5, 2.] {
            let gradient = random.picture(9, 11);
            Shown::new(scale, true);
            let place = rect(-7.3, -21.6, 230., 260.);
            let shown = |[top, bottom]: [f32; 2]| media::Ground::new(rect(0., top / scale, 200., (bottom - top) / scale), &gradient, place, place, scale)?.colors();
            let height = 200. * scale;
            assert!([[0., 77.], [77., height]].into_iter().flat_map(|part| shown(part).unwrap()).eq(shown([0., height]).unwrap()), "scale {scale}");
            assert!(shown([0., 240. * scale]).is_none());
        }
        reset();
    }

    #[test]
    fn a_pattern_shows_what_lies_below_it_now() {
        let _guard = exclusive();
        let mut random = Random(41);
        let grounds = [(); 2].map(|()| random.picture(9, 11));
        let steps = [(0, None, 200., 1.), (1, None, 200., 1.), (1, Some(0), 200., 1.), (1, None, 200., 1.), (1, None, 90., 1.), (1, None, 170., 1.), (0, None, 170., 1.), (0, None, 200., 0.3), (1, None, 200., 0.3)];
        for (scale, color) in [(1., 0), (1.25, 255), (1.5, 0), (2., 255)] {
            let pixels = (0..64_u8).flat_map(|i| { let ink = i / 2 * 8; let color = color.min(ink); [color, color, color, ink] }).collect();
            let texture = EffectTexture { size: [8, 8], format: EffectFormat::Rgba8Unorm, mip_levels: 1 };
            let ink = Rc::new(EffectImage { texture, contents: EffectContents::Pixels(pixels) });
            let [holed, filled] = [false, true].map(|fills| {
                let mut shown = Shown::new(scale, fills);
                start();
                steps.iter().flat_map(|step| (0..=STILL_FRAMES).map(move |frame| (*step, frame))).map(|((ground, veil, side, opacity), frame)| {
                    begin(rect(0., 0., 200., 200.), scale);
                    let (place, bounds) = (rect(-6.2, -9.4, side + 13., side + 17.), rect(0., 0., side, side));
                    let below = || {
                        let veil = veil.map(|at: usize| media::Draw { opacity: 0.5, ..media::Draw::whole(place, Arc::clone(&grounds[at])) });
                        std::iter::once(media::Draw::whole(place, Arc::clone(&grounds[ground]))).chain(veil)
                    };
                    below().for_each(|draw| { image(draw); });
                    assert!(pattern(Pattern { blend: Blend::new(8, false).unwrap(), bounds, radii: Corners::default(), tile: rect(0., 0., 16., 16.), columns: 13, opacity, id: 1, picture: Rc::clone(&ink) }));
                    let above = last();
                    let is_filled = fills && veil.is_none();
                    assert_eq!(media::is_opaque(&above.data), is_filled && frame == STILL_FRAMES, "scale {scale}");
                    let mut gone = Vec::new();
                    STAGE.with_borrow_mut(|s| s.layers.sweep(|image| gone.push(image.id)));
                    let kept = if is_filled && frame == STILL_FRAMES { (2, 2) } else { (1, usize::from(is_filled)) };
                    assert_eq!(STAGE.with_borrow(|s| (s.layers.held.len(), s.layers.fills.len())), kept);
                    assert!(!gone.contains(&above.data.id));
                    shown.frame(below().chain([above]).collect())
                }).collect::<Vec<_>>()
            });
            for (frame, (holed, filled)) in holed.iter().zip(&filled).enumerate() {
                assert!(holed == filled, "{:?}, scale {scale}", steps[frame / (STILL_FRAMES as usize + 1)]);
            }
        }
        reset();
    }

    #[test]
    fn a_sliding_page_shows_its_gradient_where_the_screen_would() {
        let _guard = exclusive();
        let mut random = Random(5);
        let gradient = random.picture(9, 11);
        let mut opaque = [0; 2];
        for scale in [1., 1.25, 1.5, 2.] {
            for (first, grows) in [(60., 0.), (0., 7.5), (-40., 7.3)] {
                let rests = |x: f32| (0..=STILL_FRAMES).map(move |_| x);
                let mut slide: Vec<_> = rests(first).collect();
                slide.extend((0..12).map(|_| random.between(-60., 60.)));
                slide.extend(rests(0.));
                slide.extend([-46.5, -15.5, -0.5, 0.5, 14.5, 58.5].map(|at| at / scale));
                slide.extend(rests(33.).chain([31.5, 2.]));
                let ground = |x: f32| media::Draw { image: rect(x - grows, -grows, 120. + 2. * grows, 200. + 2. * grows), ..media::Draw::whole(rect(x, 0., 120., 200.), Arc::clone(&gradient)) };
                let [holed, filled] = [false, true].map(|fills| {
                    let mut shown = Shown::new(scale, fills);
                    start();
                    slide.iter().map(|x| {
                        let mut draws = vec![ground(*x)];
                        draws.extend(page_on(ground(*x), scale));
                        let is_opaque = media::is_opaque(&draws[1].data);
                        assert!(fills || !is_opaque);
                        opaque[usize::from(is_opaque)] += usize::from(fills);
                        shown.frame(draws)
                    }).collect::<Vec<_>>()
                });
                for (x, (holed, filled)) in slide.iter().zip(holed.iter().zip(&filled)) {
                    assert!(holed == filled, "from {first} to {x}, scale {scale}");
                }
            }
        }
        assert!(opaque.iter().all(|frames| *frames > 40), "{opaque:?}");
        reset();
    }

    #[test]
    fn a_pattern_larger_than_one_picture_is_drawn_in_strips() {
        let _guard = exclusive();
        let texture = EffectTexture { size: [4, 4], format: EffectFormat::Rgba8Unorm, mip_levels: 1 };
        let picture = Rc::new(EffectImage { texture, contents: EffectContents::Pixels([0, 0, 0, 255].repeat(16)) });
        let paint = |width: f32, height: f32, radius: f32| {
            reset();
            set_window_effects(false);
            begin(rect(0., 0., width, height), 1.);
            quad(0., 0., width, height, 0x808080ff);
            quad(0., height - 10., width, 10., 0xff8000ff);
            let (area, picture) = (rect(0., 0., width, height), Rc::clone(&picture));
            let radii = Corners { top_left: px(radius), top_right: px(radius), bottom_right: px(radius), bottom_left: px(radius) };
            let is_drawn = pattern(Pattern { blend: Blend::new(8, false).unwrap(), bounds: area, radii, tile: area, columns: 1, opacity: 1., id: 1, picture });
            let strips = STAGE.with_borrow(|s| {
                s.frame.items.iter().filter_map(|item| match &item.shape {
                    Shape::Image(draw) => Some(media::Draw { data: draw.data(), ..*draw }),
                    _ => None,
                }).collect::<Vec<_>>()
            });
            (is_drawn, strips)
        };
        let (is_drawn, strips) = paint(3000., 1401., 20.);
        assert!(is_drawn);
        assert_eq!(strips.iter().map(|strip| edges(&strip.bounds)).collect::<Vec<_>>(), [[0., 0., 3000., 700.], [0., 700., 3000., 1401.]]);
        assert_eq!(strips.iter().map(|strip| sides(&strip.radii)).collect::<Vec<_>>(), [[20., 20., 0., 0.], [0., 0., 20., 20.]]);
        for (strip, y, color) in [(0, 0.5, [0x40; 3]), (0, 699.5, [0x40; 3]), (1, 700.5, [0x40; 3]), (1, 1400.5, [255, 0x40, 0])] {
            assert_eq!(at(&strips[strip], 2999.5, y), [color[0], color[1], color[2], 255], "row {y}");
        }
        assert_eq!(paint(2000., 2000., 0.).1.len(), 1);
        assert!(!paint(3000., 1401., 800.).0);
        assert!(!paint(8192., 4097., 0.).0);
        reset();
    }

    #[test]
    fn what_the_page_painted_itself_is_not_read_from_below_it() {
        let _guard = exclusive();
        let reads = |under: &dyn Fn()| {
            start();
            under();
            assert!(drop(10., 10., 60., 60.));
            STAGE.with_borrow(|s| s.layers.reads_below())
        };
        assert!(!reads(&|| quad(0., 0., 200., 200., 0xffffffff)));
        assert!(!reads(&|| {
            loom_group_begin(0., 0., 200., 200., false);
            quad(0., 0., 200., 200., 0xffffffff);
        }));
        assert!(reads(&|| {}), "nothing is painted");
        assert!(reads(&|| quad(0., 0., 200., 200., 0xffffff80)), "what is painted lets the views below show");
        assert!(reads(&|| quad(0., 0., 40., 200., 0xffffffff)), "a part is painted");
        assert!(reads(&|| {
            quad(0., 0., 200., 200., 0xffffffff);
            frame();
        }), "an earlier frame's paint is gone");
        reset();
    }

    #[test]
    fn a_path_below_appears_with_the_next_frame() {
        let _guard = exclusive();
        start();
        let mut greens = Vec::new();
        for _ in 0..3 {
            quad(0., 0., 200., 200., 0xffffffff);
            triangle(0.);
            triangle(110.);
            assert!(drop(0., 0., 60., 60.));
            greens.push((at(&last(), 10., 10.)[0], asks_again()));
            frame();
        }
        assert_eq!(greens[0], (255, true));
        assert!(greens[1].0 < 40 && !greens[1].1);
        assert_eq!(greens[1], greens[2]);
        assert_eq!(STAGE.with_borrow(|s| [rect(0., 0., 60., 60.), rect(110., 0., 90., 90.)].map(|area| s.layers.reads(&area))), [true, false]);
    }

    #[test]
    fn a_wheel_turns_by_itself_only_above_every_backdrop() {
        let _guard = exclusive();
        let wheel = || {
            loom_path_begin();
            loom_path_move(10., 10.);
            loom_path_line(30., 30.);
            assert!(loom_path_cycle([0xff0000ff; 2].as_slice().into(), staged_at(), 0.04));
            loom_path_stroke(0xff0000ff, 3., 1, 1);
        };
        let in_round = || {
            loom_round_begin();
            wheel();
            loom_round_end(-20., -20., 240., 240., 4., 4., 4., 4., false);
        };
        let in_fade = || {
            loom_fade_begin();
            wheel();
            loom_fade_end(0.5);
        };
        let views: [(&dyn Fn(), [bool; 3]); 3] = [(&wheel, [true, true, false]), (&in_round, [true, true, false]), (&in_fade, [true; 3])];
        for (view, (show, held)) in views.into_iter().enumerate() {
            for (place, is_held) in held.into_iter().enumerate() {
                start();
                for step in 0..3 {
                    if step > 0 {
                        assert!(drop(0., 0., 60., 60.));
                    }
                    if step == place {
                        show();
                    }
                }
                assert_eq!(STAGE.with_borrow_mut(|s| s.end_cycles()).is_some(), is_held, "view {view} at {place}");
            }
        }
        for (opacity, wakes) in [(0xff, false), (0x80, true)] {
            crate::desktop::window::forget();
            start();
            quad(0., 0., 200., 200., 0xffffffff);
            wheel();
            assert!(drop(0., 0., 60., 60.));
            quad(0., 0., 200., 200., 0x20304000 | opacity);
            crate::desktop::stage::end();
            assert_eq!(crate::desktop::window::wake_is_asked(), wakes, "cover opacity {opacity}");
        }
        crate::desktop::window::forget();
    }

    #[test]
    fn a_part_plays_by_itself_only_above_every_backdrop() {
        let _guard = exclusive();
        extern "C" fn square(_: u32, _: f64) -> f64 {
            quad(10., 10., 20., 20., 0xff0000ff);
            1.
        }
        let part = |show: &dyn Fn()| {
            loom_part_begin();
            show();
            assert!(loom_part_end(1., square) > 0);
        };
        let full = || quad(10., 10., 20., 20., 0xff0000ff);
        let reading = || {
            full();
            assert!(drop(0., 0., 60., 60.));
        };
        let shows: [(&dyn Fn(), [bool; 3]); 3] = [(&full, [false, false, true]), (&|| (), [false, false, true]), (&reading, [false; 3])];
        for (show, (draw, played)) in shows.into_iter().enumerate() {
            for (place, plays) in played.into_iter().enumerate() {
                start();
                for step in 0..3 {
                    if step > 0 {
                        assert!(drop(0., 0., 60., 60.));
                    }
                    if step == place {
                        part(draw);
                    }
                }
                let scene = end();
                let stepped = scene.has_parts() && scene.step(staged_at() + 2.).is_some();
                assert_eq!(stepped, plays, "show {show} at {place}");
            }
        }
    }

    #[test]
    fn a_path_of_a_row_stays_below_a_backdrop() {
        let _guard = exclusive();
        start();
        let (mut rows, mut number) = ([0., 110.].map(|x| (x, LoomStretch::default())), 0);
        for step in 0..4 {
            quad(0., 0., 200., 200., 0xffffffff);
            let copied = rows.each_mut().map(|(x, row)| {
                *row = loom_replay(number, row.start, row.end, 0., 0.);
                let is_copied = row.whole;
                if !is_copied {
                    loom_record_begin();
                    triangle(*x);
                    *row = loom_record_end();
                }
                is_copied
            });
            number = loom_replay_number();
            assert!(rows.iter().all(|(_, row)| row.whole));
            assert!(drop(0., 0., 60., 60.));
            assert_eq!(at(&last(), 10., 10.)[0] < 40, step > 0, "frame {step}");
            assert_eq!(copied, [false, step > 0]);
            end();
            frame();
        }
    }

    #[test]
    fn a_window_edge_and_a_clip_keep_the_place_of_the_blur() {
        let _guard = exclusive();
        start();
        quad(0., 0., 200., 200., 0xffffffff);
        quad(0., 0., 40., 200., 0x000000ff);
        assert!(drop(-60., 50., 160., 60.));
        assert_eq!(edges(&last().bounds), [0., 50., 100., 110.]);
        assert!(at(&last(), 4., 80.)[0] < 10 && at(&last(), 90., 80.)[0] > 245);
        loom_clip_push(0., 0., 50., 200.);
        assert!(drop(0., 50., 100., 60.));
        assert_eq!(edges(&last().bounds), [0., 50., 100., 110.]);
        loom_clip_pop();
        let count = STAGE.with_borrow(|s| s.frame.items.len());
        assert!(drop(300., 0., 40., 40.));
        assert_eq!(STAGE.with_borrow(|s| s.frame.items.len()), count);
    }

    #[test]
    fn a_blend_in_a_fading_view_reads_only_that_view() {
        let _guard = exclusive();
        start();
        quad(0., 0., 200., 200., 0x808080ff);
        assert!(loom_fade_begin());
        quad(0., 0., 40., 40., 0xffffffff);
        loom_blend(1, false);
        quad(20., 0., 40., 40., 0x204060ff);
        assert_eq!([at(&last(), 30., 20.), at(&last(), 50., 20.)], [[0x20, 0x40, 0x60, 255]; 2]);
        assert!(loom_fade_end(0.5));
        assert!(loom_fade_begin());
        loom_blend(1, false);
        quad(0., 100., 40., 40., 0x204060ff);
        assert!(loom_fade_end(0.5));
        assert!(loom_fade_begin());
        assert!(drop(0., 0., 60., 60.));
        assert!(!loom_fade_end(0.5));
    }

    #[test]
    fn mixed_views_nest_with_their_rounded_clips() {
        let _guard = exclusive();
        start();
        quad(0., 0., 200., 200., 0x0000ffff);
        assert!(loom_fade_begin());
        loom_clip_push(10., 10., 60., 40.);
        loom_round_begin();
        assert!(loom_fade_begin());
        quad(0., 0., 90., 60., 0xff0000ff);
        quad(20., 20., 30., 20., 0x00ff00ff);
        assert!(loom_mix_end(1, true, 1.));
        loom_round_end(10., 10., 60., 40., 10., 10., 10., 10., false);
        loom_clip_pop();
        assert!(loom_mix_end(1, true, 0.5));
        let mixed = last();
        assert_eq!(at(&mixed, 15., 30.), [0, 0, 188, 255]);
        assert_eq!(at(&mixed, 10.5, 10.5)[3], 0);
    }

    #[test]
    fn a_kept_path_is_read_without_sending_its_steps_again() {
        let _guard = exclusive();
        for single in [false, true] {
            start();
            if single {
                expect_single_frame();
            }
            let mut greens = Vec::new();
            for index in 0..3 {
                quad(0., 0., 200., 200., 0xffffffff);
                if index == 0 {
                    loom_path_begin();
                    loom_path_name(7);
                    corners(0.);
                    assert_eq!(loom_path_kept(), 7);
                } else {
                    assert!(loom_path_again(7, 0x00ff00ff));
                }
                assert!(drop(0., 0., 60., 60.));
                greens.push(at(&last(), 20., 20.)[0]);
                if !single {
                    let _ = end();
                    frame();
                }
            }
            assert_eq!([greens[0] < 30, greens[1] < 30, greens[2] < 30], [single, true, true], "{greens:?}");
        }
        reset();
    }

    #[test]
    fn a_blend_in_a_masked_view_reads_what_is_below_the_mask() {
        let _guard = exclusive();
        start();
        quad(0., 0., 200., 200., 0x808080ff);
        assert!(loom_group_begin(0., 0., 40., 40., false));
        loom_blend(1, false);
        quad(0., 0., 40., 40., 0xff0000ff);
        assert_eq!(at(&last(), 20., 20.), [0x80, 0, 0, 255]);
        loom_group_next();
        quad(0., 0., 20., 40., 0x000000ff);
        assert!(loom_group_end(0, 1.));
        assert_eq!([at(&last(), 10., 20.), at(&last(), 30., 20.)], [[0x80, 0, 0, 255], [0; 4]]);
    }

    #[test]
    fn a_half_clear_view_keeps_its_color_under_a_blend() {
        let _guard = exclusive();
        start();
        quad(0., 0., 200., 200., 0xffffffff);
        assert!(loom_fade_begin());
        quad(10., 10., 40., 40., 0x80400080);
        assert!(loom_mix_end(1, false, 1.));
        let mixed = at(&last(), 20., 20.);
        assert!(mixed.iter().zip([191, 159, 127, 255]).all(|(a, b)| a.abs_diff(b) <= 1), "{mixed:?}");
    }

    #[test]
    fn a_mixed_view_is_blended_as_one_picture() {
        let _guard = exclusive();
        start();
        quad(0., 0., 200., 200., 0x808080ff);
        assert!(loom_fade_begin());
        quad(10., 10., 40., 40., 0xff0000ff);
        quad(30., 10., 40., 40., 0x0000ffff);
        assert!(loom_mix_end(1, false, 1.));
        let mixed = last();
        assert_eq!([at(&mixed, 20., 20.), at(&mixed, 40., 20.)], [[0x80, 0, 0, 255], [0, 0, 0x80, 255]]);
        assert_eq!(STAGE.with_borrow(|s| s.frame.items.len()), 2);
        drop(0., 0., 4., 4.);
        let _ = end();
        assert!(!loom_path_again(1, 0));
    }
}
