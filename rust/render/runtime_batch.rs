use super::super as host;
use super::{
    Batch, BoxShape, Command, DisplayList, Error, MAX_COMMANDS, Picture, Quad, layer, placement, stage,
};
use loom_render::clip::RoundedRect;
use loom_render::drawing::SwapPose;
use loom_render::geometry::Affine;
use loom_render::page_text::{QuoteBox, TextBackground, TextPart};
use loom_render::placement::Placement;
use loom_render::runtime::{DisplayLayer, Op, Pose, RuntimeFrame, Size, packed, rectangle, transform};
use loom_render::selection_shape::{self, Step};
use std::ops::Range;

#[path = "desktop_field.rs"]
pub(super) mod desktop_field;

#[path = "vector_clip.rs"]
mod vector_clip;

struct TextClip;

impl Drop for TextClip {
    fn drop(&mut self) {
        host::loom_clip_pop();
    }
}

pub(super) fn submit(
    frame: RuntimeFrame<'_>,
    batch: &mut Batch<'_>,
    solid_clip: Option<super::Frame>,
) -> Result<(), Error> {
    submit_page(frame, batch, solid_clip)?;
    for &picture in frame.resources.departing_pictures().iter().filter(|_| batch.draws_content()) {
        batch.departing(picture)?;
    }
    Ok(())
}

pub(super) fn front(frame: RuntimeFrame<'_>, scene: &loom_render::drawing::Scene, batch: &mut Batch<'_>) -> Result<(), Error> {
    super::scene_batch::front(batch, frame, scene, batch.pose.t, batch.pose.alpha)
}

fn submit_page(
    frame: RuntimeFrame<'_>,
    batch: &mut Batch<'_>,
    solid_clip: Option<super::Frame>,
) -> Result<(), Error> {
    if let Some(scene) = frame.display.drawing() {
        return super::scene_batch::page(batch, frame, scene, batch.pose.t, batch.pose.alpha);
    }
    let display = frame.display;
    if let Some(clip) = solid_clip {
        super::solids(
            Some(clip),
            display.ops.iter().map(|op| {
                let Op::Fill { frame, color, .. } = *op else {
                    unreachable!()
                };
                (frame, packed(color, 1.))
            }),
        );
        return Ok(());
    }
    layers(
        batch,
        frame,
        super::TableRange {
            start: 0,
            count: display.layers.len() as u32,
        },
        batch.pose.alpha,
        Some(batch.pose.t).filter(|t| *t != Affine::IDENTITY),
    )
}

#[path = "flight_groups.rs"]
mod flight_groups;

pub(super) fn layers(
    batch: &mut Batch<'_>,
    frame: RuntimeFrame<'_>,
    range: super::TableRange,
    parent_alpha: f64,
    parent: Option<Affine>,
) -> Result<(), Error> {
    flight_groups::paint(batch, frame, range, parent_alpha, parent)
}

fn plain_layers(
    batch: &mut Batch<'_>,
    frame: RuntimeFrame<'_>,
    range: super::TableRange,
    parent_alpha: f64,
    parent: Option<Affine>,
) -> Result<(), Error> {
    let display = frame.display;
    let layout = frame.resources.layout();
    let pose = |layer: &DisplayLayer| {
        layout.map_or_else(Pose::default, |l| {
            loom_render::runtime::layer_pose(l, layer)
        })
    };
    let layers = range.slice(&display.layers).ok_or(Error::Index)?;
    batch.spend(layers.len())?;
    let mut cursor = 0;
    while cursor < layers.len() {
        stage(|s| {
            while let Some(layer) = layers.get(cursor) {
                let i = range.start as usize + cursor;
                let ops = display.ops(i);
                let alpha = layer.opacity.clamp(0., 1.) * parent_alpha;
                if alpha > 0. && frame.has_hosted_content(layer.instance) {
                    break;
                }
                if !ops.is_empty() && alpha > 0. {
                    if parent.is_some()
                        || pose(layer) != Pose::default()
                        || (ops.len() > 1 && alpha < 1.)
                        || ops.iter().any(|op| matches!(op, Op::Stroke { .. }))
                            && frame.resources.border(layer)?.is_some()
                        || !ops
                            .iter()
                            .all(|op| matches!(op, Op::Fill { .. } | Op::Stroke { .. }))
                    {
                        break;
                    }
                    let [x, y, w, h] = placement(layer.clip);
                    let clip = host::rect(x, y, w, h);
                    let clip = s.clips.last().map_or(clip, |c| c.intersect(&clip));
                    s.clips.push(clip);
                    for &op in ops {
                        if let Some(q) = rectangle(op, alpha) {
                            batch.quad(s, q, 1.)?;
                        }
                    }
                    s.clips.pop();
                }
                cursor += 1;
            }
            Ok::<_, Error>(())
        })?;
        let i = range.start as usize + cursor;
        let Some(layer) = layers.get(cursor) else {
            break;
        };
        let ops = display.ops(i);
        let [x, y, w, h] = placement(parent.map_or(layer.clip, |t| t.bounds(layer.clip)));
        host::loom_clip_push(x, y, w, h);
        let alpha = layer.opacity.clamp(0., 1.) * parent_alpha;
        let pose = pose(layer);
        let start = stage(|s| s.frame.items.len());
        let render = |batch: &mut Batch<'_>, opacity| {
            if let Some(parent) = parent {
                let t = transform(layer.frame, pose)?.then(parent);
                return draw(batch, frame, layer, ops, opacity, Some(t));
            }
            if pose == Pose::default() {
                return draw(batch, frame, layer, ops, opacity, None);
            }
            let t = transform(layer.frame, pose)?;
            super::scene_batch::posed(batch, [layer.frame.x, layer.frame.y], t, opacity, |batch, t, opacity| {
                draw(batch, frame, layer, ops, opacity, Some(t))
            })
        };
        let group = alpha < 1.
            && (ops.len() > 1 || frame.has_hosted_content(layer.instance))
            && layer::loom_fade_begin();
        if group {
            render(batch, 1.)?;
        }
        if !group || !layer::loom_fade_end(alpha as f32) {
            render(batch, alpha)?;
        }
        if let Some(layout) = layout.filter(|layout| layout.morphs_text(layer.element)) {
            let (t, own) = (parent.unwrap_or(Affine::IDENTITY), layer.opacity.clamp(0., 1.));
            let text = super::swap_groups::ShownText { layout, element: layer.element, t, alpha: parent_alpha, own };
            text.keep(batch, start, |batch, strength| render(batch, alpha * strength))?;
        }
        host::loom_clip_pop();
        cursor += 1;
    }
    Ok(())
}

pub(super) fn attached(batch: &Batch<'_>, list: DisplayList<'_>, place: Affine) -> Option<Vec<Picture>> {
    let viewport = batch.viewport.filter(|_| !list.attached.is_empty())?;
    let mut pictures = list.pictures.to_vec();
    for &(at, area) in list.attached {
        let picture = pictures.get_mut(at)?;
        let frame = picture.shape.frame;
        let placed = Placement::Viewport(area).parts(Size::default(), frame, place, 1., Some(viewport), |_, image| picture.image = image);
        if placed.is_err() {
            picture.opacity = 0.;
        }
    }
    Some(pictures)
}

pub(super) fn draw(
    batch: &mut Batch<'_>,
    input: RuntimeFrame<'_>,
    layer: &DisplayLayer,
    ops: &[Op],
    opacity: f64,
    exact: Option<Affine>,
) -> Result<(), Error> {
    let resources = input.resources;
    let quad = |batch: &mut Batch<'_>, q: Quad| {
        if let Some(t) = exact {
            batch.exact_quad(q, t, 1.)
        } else {
            stage(|s| batch.quad(s, q, 1.))
        }
    };
    let blinking = |batch: &mut Batch<'_>, clock: loom_render::runtime::HostedBlink, q| {
        let separate = opacity == 1. && (batch.depth == 0 || !batch.keeps_wholes) && batch.blend.is_none() && exact.is_none_or(Affine::straight);
        let start = stage(|s| (separate && s.can_play()).then_some(s.frame.items.len()));
        let (shown, wait) = clock.sample(0.);
        if start.is_some() || shown { quad(batch, q)?; }
        if let Some(start) = start {
            stage(|s| s.put_blink(start, clock));
        } else {
            crate::desktop::window::ask(wait);
        }
        Ok(())
    };
    for &op in ops {
        if matches!(op, Op::Stroke { .. })
            && let Some(list) = resources.border(layer)?
        {
            drawing(batch, list, opacity, exact)?;
            continue;
        }
        if let Some(q) = rectangle(op, opacity) {
            quad(batch, q)?;
            continue;
        }
        match op {
            Op::Corners { frame, color } => {
                let (radii, smooth) = resources.corners(layer)?;
                if !radii.iter().all(|r| r.is_finite() && *r >= 0.) {
                    return Err(Error::Geometry);
                }
                let q = Quad {
                    shape: BoxShape {
                        frame,
                        radii,
                        smooth,
                    },
                    color: packed(color, opacity),
                    ..Default::default()
                };
                quad(batch, q)?;
            }
            Op::Picture { frame, radius } => {
                if let Some(list) = resources.placed_picture(layer)? {
                    let attached = attached(batch, list, exact.unwrap_or(Affine::IDENTITY));
                    let pictures = attached.as_deref().unwrap_or(list.pictures);
                    drawing(batch, DisplayList { pictures, ..list }, opacity, exact)?;
                    if let Some(cover) = resources.layout().and_then(|layout| layout.flight_cover(layer.element)) {
                        let crop = cover.crop;
                        let (width, height) = (frame.width / crop.width, frame.height / crop.height);
                        let mut picture = Picture {
                            handle: cover.picture, time: 0., tint: None, grows: 0., opacity: cover.opacity as f32,
                            shape: BoxShape { frame, radii: [radius.max(0.) as f32; 4], smooth: false },
                            image: super::Frame { x: frame.x - crop.x * width, y: frame.y - crop.y * height, width, height },
                        };
                        if let Some(t) = exact { picture = picture.transformed(t); }
                        DisplayList { commands: &[Command::Picture(0)], pictures: &[picture], ..Default::default() }.validate()?;
                        batch.picture(picture, opacity)?;
                    }
                    continue;
                }
                let mut image = resources.picture(layer, frame)?;
                image.shape.frame = frame;
                image.shape.radii = [radius.max(0.) as f32; 4];
                if let Some(t) = exact {
                    if !t.straight() {
                        return Err(Error::Effect);
                    }
                    image = image.transformed(t);
                }
                let list = DisplayList {
                    commands: &[Command::Picture(0)],
                    pictures: &[image],
                    ..Default::default()
                };
                list.validate()?;
                batch.picture(image, opacity)?;
            }
            Op::Text {
                frame,
                color,
                align,
            } => {
                let tokens = resources.token_field(layer.instance);
                let _field_clip = if let Some(tokens) = tokens {
                    let bounds = tokens.view.bounds;
                    let [x, y, w, h] = placement(exact.map_or(bounds, |t| t.bounds(bounds)));
                    host::loom_clip_push(x, y, w, h);
                    let clip = TextClip;
                    batch.tokens(tokens, exact, opacity)?;
                    Some(clip)
                } else {
                    None
                };
                let cached = resources.text_layer(layer).transpose()?;
                let text_clip = if let Some(entry) = cached {
                    entry.clip
                } else {
                    resources.text_clip(layer)?
                };
                let cut = |clip: super::Frame| {
                    let [x, y, w, h] = placement(exact.map_or(clip, |t| t.bounds(clip)));
                    host::loom_clip_push(x, y, w, h);
                    TextClip
                };
                let is_empty = |clip: &super::Frame| clip.width <= 0. || clip.height <= 0.;
                if text_clip.as_ref().is_some_and(is_empty) {
                    continue;
                }
                let words_clip = text_clip.map(cut);
                let quotes = if let Some(entry) = cached {
                    entry.quotes
                } else {
                    resources.text_quotes(layer)?
                };
                let boxed = |batch: &mut Batch<'_>, quotes: &[QuoteBox], opacity| quotes.iter().try_for_each(|quote| {
                    batch.spend(3)?;
                    let whole = quote.bar.color;
                    let backdrop = |batch: &mut Batch<'_>, frame, radii, ink| {
                        quad(batch, Quad {
                            shape: BoxShape { frame, radii, smooth: false },
                            color: packed(ink, opacity),
                            ..Default::default()
                        })
                    };
                    let frame = quote.frame;
                    backdrop(batch, frame, [3.; 4], quote.fill)?;
                    if let Some(ink) = quote.header {
                        let header = super::Frame { height: 22., ..frame };
                        backdrop(batch, header, [3., 3., 0., 0.], ink)?;
                    }
                    let bar = super::Frame { width: loom_render::quote_bar::WIDTH, ..frame };
                    if exact.is_some_and(|t| !t.straight()) {
                        backdrop(batch, bar, [3., 0., 0., 3.], whole)?;
                    } else {
                        let [x, y, w, h] = placement(exact.map_or(bar, |t| t.bounds(bar)));
                        host::loom_clip_push(x, y, w, h);
                        let result = backdrop(batch, frame, [3.; 4], whole);
                        host::loom_clip_pop();
                        result?;
                    }
                    quote.bar.stripes(bar, |ink, points| {
                        batch.spend(1)?;
                        host::loom_path_begin();
                        for (index, &[x, y]) in points.iter().enumerate() {
                            let (x, y) = exact.map_or((x, y), |t| t.apply(x, y));
                            if index == 0 {
                                host::loom_path_move(x as f32, y as f32);
                            } else {
                                host::loom_path_line(x as f32, y as f32);
                            }
                        }
                        host::loom_path_close();
                        host::loom_path_fill(packed(ink, opacity), false);
                        Ok(())
                    })
                });
                let change = resources.text_parts(layer)?;
                batch.spend(change.parts.len())?;
                if change.parts.is_empty() {
                    boxed(batch, quotes, opacity)?;
                }
                let (backgrounds, lines, images, emoji, icons, spoilers) = if let Some(entry) = cached {
                    (entry.backgrounds, entry.lines, entry.attachments, entry.emoji, entry.icons, entry.spoilers)
                } else {
                    (
                        resources.text_backgrounds(layer)?,
                        resources.text(layer, frame, color, align)?,
                        resources.attachments(layer)?,
                        resources.text_emoji(layer)?,
                        resources.text_icons(layer)?,
                        resources.text_spoilers(layer)?,
                    )
                };
                batch.spend(backgrounds.len())?;
                let turns = cached.map_or(&[][..], |entry| entry.turns);
                batch.spend(lines.len())?;
                let shift = resources.search_shift(layer)?;
                let clip = desktop_field::typed_area(resources, layer, frame, images, icons, shift);
                let field = resources.layout().and_then(|layout| {
                    desktop_field::paint(layout, layer, clip?, op, lines)
                });
                let (under, over) = field.as_ref().and_then(|(ops, _)| {
                    let index = ops.iter().position(|item| matches!(item, Op::Text { .. }))?;
                    Some((&ops[..index], &ops[index + 1..]))
                }).unwrap_or_default();
                let caret = field.as_ref().and_then(|(_, caret)| *caret);
                batch.spend(under.len() + over.len() + usize::from(caret.is_some()))?;
                let fills = |batch: &mut Batch<'_>, ops: &[Op]| {
                    ops.iter().try_for_each(|&op| {
                        quad(batch, rectangle(op, opacity).ok_or(Error::Geometry)?)
                    })
                };
                if let Some(clip) = clip {
                    let [x, y, width, height] = placement(exact.map_or(clip, |t| t.bounds(clip)));
                    host::loom_clip_push(x, y, width, height);
                }
                let marks = |batch: &mut Batch<'_>, backgrounds: &[TextBackground], covers_text, opacity| {
                    use loom_render::page_text::BlockPart;
                    const ARC: f64 = 0.5522847498;
                    let pt = |x: f64, y: f64| {
                        let (tx, ty) = exact.map_or((x, y), |t| t.apply(x, y));
                        (tx as f32, ty as f32)
                    };
                    let mut i = 0;
                    while i < backgrounds.len() {
                        let background = backgrounds[i];
                        i += 1;
                        if background.covers_text != covers_text {
                            continue;
                        }
                        if !background.valid() {
                            return Err(Error::Geometry);
                        }
                        let Some(part) = background.block else {
                            quad(batch, Quad {
                                shape: BoxShape {frame: background.frame, radii: [background.radius; 4], smooth: false},
                                color: super::faded(background.color, opacity), ..Default::default()
                            })?;
                            continue;
                        };
                        let group = part.group();
                        let color = super::faded(background.color, opacity);
                        let mut end = i;
                        while end < backgrounds.len() {
                            let next = backgrounds[end];
                            if next.covers_text != covers_text || next.color != background.color {
                                break;
                            }
                            if next.block.is_none_or(|part| part.group() != group) {
                                break;
                            }
                            if !next.valid() {
                                return Err(Error::Geometry);
                            }
                            end += 1;
                        }
                        if color & 255 != 0 {
                            host::loom_path_begin();
                            let mut first = i - 1;
                            for (at, item) in backgrounds.iter().enumerate().take(end).skip(i - 1) {
                                let f = item.frame;
                                match item.block {
                                    Some(BlockPart::Fillet { left, top, .. }) => {
                                        let (px, cx) = if left { (f.x + f.width, f.x) } else { (f.x, f.x + f.width) };
                                        let (py, cy) = if top { (f.y, f.y + f.height) } else { (f.y + f.height, f.y) };
                                        let mut bend = [
                                            (px, cy),
                                            (px, cy + (py - cy) * ARC),
                                            (cx + (px - cx) * ARC, py),
                                            (cx, py),
                                        ];
                                        if left != top {
                                            bend.reverse();
                                        }
                                        let (mx, my) = pt(px, py);
                                        let (l0, l1) = pt(bend[0].0, bend[0].1);
                                        let (c1x, c1y) = pt(bend[1].0, bend[1].1);
                                        let (c2x, c2y) = pt(bend[2].0, bend[2].1);
                                        let (ex, ey) = pt(bend[3].0, bend[3].1);
                                        host::loom_path_move(mx, my);
                                        host::loom_path_line(l0, l1);
                                        host::loom_path_cubic(c1x, c1y, c2x, c2y, ex, ey);
                                        host::loom_path_close();
                                    }
                                    Some(BlockPart::Rect { radii, .. }) => {
                                        let [tl, tr, br, bl] = radii.map(f64::from);
                                        let (x0, y0, x1, y1) = (f.x, f.y, f.x + f.width, f.y + f.height);
                                        let (mx, my) = pt(x0 + tl, y0);
                                        host::loom_path_move(mx, my);
                                        let (lx, ly) = pt(x1 - tr, y0);
                                        host::loom_path_line(lx, ly);
                                        if tr > 0. {
                                            let (a, b) = pt(x1 - tr * (1. - ARC), y0);
                                            let (c, d) = pt(x1, y0 + tr * (1. - ARC));
                                            let (e, g) = pt(x1, y0 + tr);
                                            host::loom_path_cubic(a, b, c, d, e, g);
                                        }
                                        let (lx, ly) = pt(x1, y1 - br);
                                        host::loom_path_line(lx, ly);
                                        if br > 0. {
                                            let (a, b) = pt(x1, y1 - br * (1. - ARC));
                                            let (c, d) = pt(x1 - br * (1. - ARC), y1);
                                            let (e, g) = pt(x1 - br, y1);
                                            host::loom_path_cubic(a, b, c, d, e, g);
                                        }
                                        let (lx, ly) = pt(x0 + bl, y1);
                                        host::loom_path_line(lx, ly);
                                        if bl > 0. {
                                            let (a, b) = pt(x0 + bl * (1. - ARC), y1);
                                            let (c, d) = pt(x0, y1 - bl * (1. - ARC));
                                            let (e, g) = pt(x0, y1 - bl);
                                            host::loom_path_cubic(a, b, c, d, e, g);
                                        }
                                        let (lx, ly) = pt(x0, y0 + tl);
                                        host::loom_path_line(lx, ly);
                                        if tl > 0. {
                                            let (a, b) = pt(x0, y0 + tl * (1. - ARC));
                                            let (c, d) = pt(x0 + tl * (1. - ARC), y0);
                                            let (e, g) = pt(x0 + tl, y0);
                                            host::loom_path_cubic(a, b, c, d, e, g);
                                        }
                                        host::loom_path_close();
                                    }
                                    Some(BlockPart::Corner { closes: true, .. }) => {
                                        selection_shape::contour(&backgrounds[first..=at], |step| match step {
                                            Step::Move([x, y]) => {
                                                let (x, y) = pt(x, y);
                                                host::loom_path_move(x, y);
                                            }
                                            Step::Line([x, y]) => {
                                                let (x, y) = pt(x, y);
                                                host::loom_path_line(x, y);
                                            }
                                            Step::Curve(a, b, to) => {
                                                let [a, b, to] = [a, b, to].map(|[x, y]| pt(x, y));
                                                host::loom_path_cubic(a.0, a.1, b.0, b.1, to.0, to.1);
                                            }
                                            Step::Close => host::loom_path_close(),
                                        });
                                        first = at + 1;
                                    }
                                    Some(BlockPart::Corner { .. }) | None => {}
                                }
                            }
                            host::loom_path_fill(color, false);
                        }
                        i = end;
                    }
                    Ok(())
                };
                let dust = |batch: &mut Batch<'_>, spoilers: &[super::Frame], opacity| {
                    super::desktop_dust::paint(batch, input.display, spoilers, exact.unwrap_or(Affine::IDENTITY), color, opacity)
                };
                let part = |batch: &mut Batch<'_>, part: &TextPart, opacity: f64| {
                    let backgrounds = part.backgrounds.slice(backgrounds).ok_or(Error::Index)?;
                    boxed(batch, part.quotes.slice(quotes).ok_or(Error::Index)?, opacity)?;
                    marks(batch, backgrounds, false, opacity)?;
                    batch.text_lines(part.lines.slice(lines).ok_or(Error::Index)?, exact, opacity)?;
                    marks(batch, backgrounds, true, opacity)?;
                    dust(batch, part.spoilers.slice(spoilers).ok_or(Error::Index)?, opacity * (1. - part.uncovered))
                };
                let clipped = |batch: &mut Batch<'_>, look: &TextPart, draw: &dyn Fn(&mut Batch<'_>) -> Result<(), Error>| {
                    if look.clip.as_ref().is_some_and(is_empty) {
                        return Ok(());
                    }
                    let _band = look.band.map(|band| {
                        let frame = exact.map_or(band, |t| t.bounds(band));
                        let scale = stage(|s| f64::from(s.scale));
                        let [x, y, w, h] = placement(if look.turned.is_some() {
                            let [left, right] = [frame.x, frame.x + frame.width].map(|side| (side * scale).round() / scale);
                            super::Frame { x: left, width: right - left, ..frame }
                        } else {
                            RoundedRect::pixels(BoxShape { frame, ..Default::default() }, scale).points(scale).frame
                        });
                        host::loom_clip_push(x, y, w, h);
                        TextClip
                    });
                    let _clip = look.clip.map(cut);
                    draw(batch)
                };
                let painted = fills(batch, under).and_then(|_| {
                    if let Some(progress) = change.dissolved {
                        let [old, new] = change.parts else { return Err(Error::Index) };
                        if batch.old_text_is_drawn {
                            return clipped(batch, new, &|batch| part(batch, new, opacity));
                        }
                        return super::swap_groups::dissolved(batch, progress, 1., |batch, leaving, strength| {
                            let (look, opacity) = (if leaving { old } else { new }, opacity * strength);
                            clipped(batch, look, &|batch| {
                                if !leaving {
                                    return part(batch, look, opacity);
                                }
                                let pose = SwapPose { offset: [0.; 2], opacity };
                                super::swap_groups::faded(batch, pose, |batch, _, opacity| part(batch, look, opacity))
                            })
                        });
                    }
                    if !change.parts.is_empty() {
                        let turns = !exact.is_none_or(Affine::straight);
                        return change.parts.iter().filter(|look| look.turned.is_none_or(|turned| turned == turns)).try_for_each(|look| {
                            clipped(batch, look, &|batch| part(batch, look, opacity * look.opacity))
                        });
                    }
                    marks(batch, backgrounds, false, opacity)?;
                    if turns.is_empty() {
                        batch.text_lines(lines, exact, opacity)?;
                    } else {
                        let outer = exact.unwrap_or(Affine::IDENTITY);
                        lines.iter().zip(turns).try_for_each(|(line, turned)| {
                            super::scene_batch::letter(batch, [frame.x, frame.y], *turned, outer, opacity, *line)
                        })?;
                    }
                    marks(batch, backgrounds, true, opacity)
                }).and_then(|_| fills(batch, over)).and_then(|_| {
                    let Some((op, phase)) = caret else { return Ok(()) };
                    let q = rectangle(op, opacity).ok_or(Error::Geometry)?;
                    blinking(batch, loom_render::runtime::HostedBlink { color: q.color, elapsed: phase, interval: 0.5 }, q)
                });
                if clip.is_some() {
                    host::loom_clip_pop();
                }
                painted?;
                if change.parts.is_empty() {
                    let uncovered = resources.layout().map_or(0., |layout| layout.uncovered(layer.element));
                    dust(batch, spoilers, opacity * (1. - uncovered))?;
                }
                batch.spend(images.len())?;
                let icon_clip = resources.layout().and_then(|layout| {
                    loom_render::page_text::icon_clip(layout, layer, images, icons)
                });
                let clipped = |at: usize| {
                    icon_clip.as_ref().filter(|(clipped, _)| clipped.contains(&at)).map(|&(_, bounds)| {
                        let [x, y, w, h] = placement(exact.map_or(bounds, |t| t.bounds(bounds)));
                        host::loom_clip_push(x, y, w, h);
                        TextClip
                    })
                };
                let first_emoji = images.len().checked_sub(emoji).ok_or(Error::Index)?;
                let pictures = |batch: &mut Batch<'_>, range: Range<usize>| {
                    range.into_iter().try_for_each(|at| {
                        let _clip = clipped(at);
                        let mut image = images[at];
                        if image.handle == 0 && image.tint.is_none() {
                            return Ok(());
                        }
                        if let Some(t) = exact {
                            if !t.straight() {
                                return Err(Error::Effect);
                            }
                            image = image.transformed(t);
                        }
                        if !image.valid() {
                            return Err(Error::Geometry);
                        }
                        batch.picture(image, opacity)
                    })
                };
                pictures(batch, 0..first_emoji)?;
                for (at, icon) in icons.iter().enumerate() {
                    let _clip = clipped(images.len() + at);
                    let outer = exact.unwrap_or(Affine::IDENTITY);
                    icon.draw(outer, |list| drawing(batch, list, opacity, None))?;
                }
                drop(words_clip);
                pictures(batch, first_emoji..images.len())?;
                let found = resources.layout().map_or(&[][..], |layout| layout.found_marks(layer.element));
                let _found_clip = text_clip.filter(|_| !found.is_empty()).map(cut);
                batch.spend(found.len())?;
                for &(mark, ink) in found {
                    let frame = super::Frame { x: frame.x + mark.x, y: frame.y + mark.y, ..mark };
                    quad(batch, Quad {
                        shape: BoxShape { frame, ..Default::default() },
                        color: packed(ink, opacity),
                        ..Default::default()
                    })?;
                }
            }
            Op::Vector {
                frame,
                picture,
                color,
                tint,
            } => {
                let _clip = vector_clip::push(frame, exact);
                if let Some((sources, trust)) = resources.vector_source(layer) {
                    let stroke = resources.layout().map(|layout| layout.vector_stroke(layer.element)).unwrap_or_default();
                    let Some(plan) = vector_clip::prepare(batch, sources, trust, op, stroke, opacity, exact)? else {
                        continue;
                    };
                    super::exit_groups::vector(batch, plan.list(), opacity, exact)?;
                } else {
                    let list = resources.vector(layer, frame, picture, color, tint)?;
                    super::exit_groups::vector(batch, list, opacity, exact)?;
                }
            }
            Op::Fill { .. } | Op::Stroke { .. } => unreachable!(),
        }
    }
    if let Some(blink) = resources.hosted_blink(layer.instance) {
        batch.spend(1)?;
        let shape = BoxShape { frame: layer.frame, ..Default::default() };
        return blinking(batch, blink, Quad { shape, color: super::faded(blink.color, opacity), ..Default::default() });
    }
    if let Some(dust) = resources.hosted_dust(layer.instance) {
        let count = dust.count()?;
        batch.spend(count)?;
        return batch.plain_quads(exact.unwrap_or(Affine::IDENTITY), opacity, count, |quads| {
            dust.draw(layer.frame, |frame, ink| quads.push(frame, ink))
        });
    }
    if input.hosted(layer.instance).is_none()
        && let Some(mut picture) = input.hosted_picture(layer.instance)
    {
        let sampling = resources.hosted_sampling(layer.instance);
        if sampling != loom_render::sampling::Sampling::Linear {
            let pixels = exact.map_or(1., Affine::magnitude) * stage(|s| f64::from(s.scale));
            picture.handle = host::media::runtime_samples::drawn(
                picture.handle,
                sampling,
                [picture.image.width * pixels, picture.image.height * pixels],
            );
        }
        if let Some(transform) = exact {
            if !transform.straight() {
                return Err(Error::Effect);
            }
            picture = picture.transformed(transform);
        }
        let mark = (batch.hosted_depth == 0 && input.display.drawing().is_some_and(|s| !s.exits.sources.is_empty()))
            .then(|| stage(|s| s.frame.items.len()));
        batch.picture(picture, opacity)?;
        if let Some(at) = mark && let Some(layout) = resources.layout()
            && let Some(hosted) = super::exit_groups::Hosted::drawn(layout.identity(layer.element).0, at) {
            batch.exit_media.insert(at, hosted);
        }
    }
    if let Some(page) = input.hosted(layer.instance) {
        if batch.hosted_depth >= super::MAX_GROUP_DEPTH {
            return Err(Error::Limit);
        }
        batch.spend(page.display.ops.len())?;
        loom_render::runtime::Input::Runtime(page).validate()?;
        let t = exact.unwrap_or(Affine::IDENTITY);
        let part = resources.hosted_part(layer.instance);
        let [x, y] = part.map_or_else(|| page.resources.presented_origin(), |part| part.origin);
        let origin = Affine {
            tx: layer.frame.x + x,
            ty: layer.frame.y + y,
            ..Affine::IDENTITY
        }
        .then(t);
        let raised = part.is_some_and(|slice| slice.hides(loom_render::planes::CONTENT));
        batch.host_path.push(layer.instance);
        if !raised && page.display.drawing().is_some_and(|scene| scene.airborne > 0) {
            batch.airborne.push((batch.host_path.clone(), origin));
        }
        let color = if part.is_some_and(|slice| slice.hides(loom_render::planes::BELOW)) { 0 } else { page.resources.background() };
        if color & 255 != 0 {
            batch.spend(1)?;
            let quad = Quad { shape: BoxShape { frame: layer.frame, ..Default::default() }, color, ..Default::default() };
            if let Some(t) = exact {
                batch.exact_quad(quad, t, opacity)?;
            } else {
                stage(|s| batch.quad(s, quad, opacity))?;
            }
        }
        let clips = !page.resources.layout().is_some_and(|layout| layout.overflows_viewport);
        if clips {
            let [x, y, w, h] = placement(t.bounds(layer.frame));
            host::loom_clip_push(x, y, w, h);
        }
        batch.hosted_depth += 1;
        let outer = std::mem::replace(&mut batch.exit_space, origin);
        let viewport = batch.viewport.take();
        let bending = batch.bending.take();
        let answer = if let Some(scene) = page.display.drawing() {
            super::scene_batch::page_part(batch, page, scene, origin, opacity, part)
                .and_then(|()| match batch.previous {
                    Some(groups) if !raised && !scene.exits.samples.is_empty() => groups.draw(scene, batch, None, Some(opacity), |sample| sample.host.is_none()),
                    _ => Ok(()),
                })
                .and_then(|()| if raised { Ok(()) } else { super::scene_batch::front(batch, page, scene, origin, opacity) })
        } else if raised {
            Ok(())
        } else {
            layers(
                batch,
                page,
                super::TableRange {
                    start: 0,
                    count: page.display.layers.len() as u32,
                },
                opacity,
                Some(origin),
            )
        };
        batch.bending = bending;
        batch.viewport = viewport;
        batch.exit_space = outer;
        batch.hosted_depth -= 1;
        batch.host_path.pop();
        if clips { host::loom_clip_pop(); }
        answer?;
    }
    Ok(())
}

pub(super) fn drawing(
    batch: &mut Batch<'_>,
    list: DisplayList<'_>,
    opacity: f64,
    exact: Option<Affine>,
) -> Result<(), Error> {
    if list.commands.len() > batch.remaining.min(MAX_COMMANDS) {
        return Err(Error::Limit);
    }
    if let [Command::Quad(0)] = list.commands
        && let Some(&q) = list.quads.first()
        && q.gradient.is_none()
    {
        if !q.shape.valid() || !q.border.is_finite() || q.border < 0. {
            return Err(Error::Geometry);
        }
        batch.spend(1)?;
        return if let Some(t) = exact {
            batch.exact_quad(q, t, opacity)
        } else {
            stage(|s| batch.quad(s, q, opacity))
        };
    }
    list.validate()?;
    let mut nested = Batch::new(list, batch.effects);
    nested.remaining = batch.remaining;
    nested.depth = batch.depth;
    nested.blend = batch.blend;
    nested.clips[..batch.depth].copy_from_slice(&batch.clips[..batch.depth]);
    if matches!(list.commands, [Command::Quad(0)]) {
        (nested.keeps_wholes, nested.opened) = (batch.keeps_wholes, batch.opened.clone());
    }
    if let Some(t) = exact {
        nested.exact(t, list.commands, opacity)?;
    } else {
        nested.draw(list.commands, opacity)?;
    }
    batch.remaining = nested.remaining;
    batch.grouped_images.get_mut().extend(nested.grouped_images.into_inner());
    batch.wholes.append(&mut nested.wholes);
    Ok(())
}
