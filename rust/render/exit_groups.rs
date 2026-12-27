use super::super::{
    Contours, Frame as Recorded, LoomPathPlace, Outline, PathStyleKey, Step, loom_path_begin, loom_path_trace, outline, path_key, replay,
};
use super::{
    Batch, Error, Frame, Input, Item, RuntimeFrame, Scene, Shape, runtime_batch, soft, stage,
};
use loom_render::{drawing, motion::element_transition::Pose};
use std::{ops::Range, rc::Rc};

pub(super) struct Lens {
    pub style: drawing::GlassStyle,
    pub tint: Option<drawing::Rgba>,
    pub frame: Frame,
    pub radius: f64,
    pub viewport: Frame,
    pub scale: f64,
    pub zoom: f64,
    pub active: bool,
    pub alpha: f64,
    pub path: Option<std::sync::Arc<str>>,
}

impl Lens {
    pub(super) fn program(&self, factor: f64) -> Option<Vec<u8>> {
        self.program_at(factor, 1., [0.; 2])
    }

    fn program_at(&self, factor: f64, scale: f64, by: [f64; 2]) -> Option<Vec<u8>> {
        let zoom = self.zoom * scale;
        let zoom = if (zoom - 1.).abs() < 1e-6 { 1. } else { zoom };
        if !zoom.is_finite() || zoom <= 1e-3 {
            return None;
        }
        let frame = Frame {
            x: (self.frame.x * self.zoom * scale + by[0]) / zoom,
            y: (self.frame.y * self.zoom * scale + by[1]) / zoom,
            width: self.frame.width,
            height: self.frame.height,
        };
        loom_render::scene_lens::program_with_path(
            self.style,
            self.tint,
            frame,
            self.radius,
            self.viewport,
            self.scale,
            zoom,
            self.active,
            self.alpha * factor,
            self.path.as_deref(),
        )
    }
}

#[derive(Clone, Copy)]
pub(super) struct Wave {
    pub id: u64,
    pub layer: usize,
    pub offset: [f64; 2],
    pub t: loom_render::geometry::Affine,
    pub key: u64,
}

impl Wave {
    fn outline(&self, scene: &drawing::Scene, path: u32) -> Option<Outline> {
        let trace = super::scene_batch::build_trace(scene.outline(path)?, self.offset)?;
        let t = self.t;
        loom_path_begin();
        let place = LoomPathPlace { a: t.a, b: t.b, c: t.c, d: t.d, tx: t.tx, ty: t.ty };
        loom_path_trace(trace.verbs.as_slice().into(), trace.points.as_slice().into(), place);
        stage(|s| outline(s, PathStyleKey::Fill(false)))
    }
}

pub(super) struct Arrival {
    pub motion: loom_render::motion::element_transition::Moving,
    pub record: Rc<Recorded>,
    pub alpha: f64,
}

impl Arrival {
    fn replay(&self, frame: &mut Recorded, time: f64, opacity: f64, scale: f64, by: [f64; 2]) -> Result<(), Error> {
        use crate::desktop::group::Group;
        let alpha = self.motion.pose(time).opacity * self.alpha * opacity;
        if alpha <= 0.001 {
            return Ok(());
        }
        let place = |v: f32, axis: usize| (f64::from(v) * scale + by[axis]) as f32;
        let items = &self.record.items;
        let grouped = matches!(items.last().map(|i| &i.shape), Some(Shape::Group(Group::Over(_), _)));
        for (i, item) in items.iter().enumerate() {
            let mut shape = copy_shape(&item.shape, &self.record, frame, 0, Default::default())?;
            if !grouped {
                adjust_opacity(&mut shape, &mut frame.stops, alpha);
            } else if i + 1 == items.len() && let Shape::Group(Group::Over(a), _) = &mut shape {
                *a = alpha as f32;
            }
            stretch(&mut shape, scale, place);
            frame.items.push(Item { shape, clip: stretched(&item.clip, scale, place), curve: item.curve });
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct Whole {
    pub items: Range<usize>,
    pub quad: super::Quad,
    pub opacity: f64,
    pub depth: usize,
    pub clip: Option<gpui::Bounds<gpui::Pixels>>,
}

impl Whole {
    fn placed(&self, scale: f64, [x, y]: [f64; 2]) -> super::Quad {
        let mut quad = self.quad;
        let frame = quad.shape.frame;
        quad.shape.frame = Frame {
            x: frame.x * scale + x,
            y: frame.y * scale + y,
            width: frame.width * scale,
            height: frame.height * scale,
        };
        quad.shape.radii = quad.shape.radii.map(|radius| radius * scale as f32);
        quad.border *= scale as f32;
        quad
    }
}

pub(super) struct Source {
    wholes: Vec<Whole>,
    waves: Vec<(usize, Wave)>,
    arrivals: Vec<(usize, Rc<Arrival>)>,
    scroll_snap: [f64; 2],
    lenses: Vec<(usize, Rc<Lens>)>,
    joined: Vec<Rc<Lens>>,
    alpha: f64,
    id: u64,
    stops: Vec<(Frame, f64)>,
    items: Range<usize>,
    drops: std::collections::BTreeMap<usize, super::scene_batch::Frost>,
    shadow_alphas: std::collections::BTreeMap<usize, f64>,
    scales: Vec<(Range<usize>, drawing::ExitScale)>,
    fades: Vec<(Range<usize>, drawing::ExitOpacity)>,
    colors: Vec<(Range<usize>, drawing::ExitColor)>,
    matched: Vec<(Range<usize>, u32)>,
    slides: Vec<(Range<usize>, Slide)>,
    saved: Option<Rc<Recorded>>,
    entered: Option<Pose>,
}

impl Source {
    fn place(&mut self, start: usize) {
        let delta = start as isize - self.items.start as isize;
        let shift = |at: usize| (at as isize + delta) as usize;
        let span = |span: &Range<usize>| shift(span.start)..shift(span.end);
        self.items = span(&self.items);
        for (scale, _) in &mut self.scales {
            *scale = span(scale);
        }
        for (fade, _) in &mut self.fades {
            *fade = span(fade);
        }
        for (color, _) in &mut self.colors {
            *color = span(color);
        }
        for (part, _) in &mut self.matched {
            *part = span(part);
        }
        for whole in &mut self.wholes {
            whole.items = span(&whole.items);
        }
        for (part, _) in &mut self.slides {
            *part = span(part);
        }
        for (at, _) in &mut self.lenses {
            *at = shift(*at);
        }
        for (at, _) in &mut self.waves {
            *at = shift(*at);
        }
    }

    fn join(&mut self, mut below: Source) {
        let (Some(first), Some(second)) = (&self.saved, &below.saved) else { return };
        let mut whole = Recorded::default();
        for (record, items) in [(first, &self.items), (second, &below.items)] {
            for item in &record.items[items.clone()] {
                let Ok(shape) = copy_shape(&item.shape, record, &mut whole, 0, Default::default()) else { return };
                whole.items.push(Item { clip: item.clip, shape, curve: item.curve });
            }
        }
        let count = self.items.len();
        self.place(0);
        below.place(count);
        self.items = 0..below.items.end;
        self.saved = Some(Rc::new(whole));
        self.wholes.extend(below.wholes);
        self.waves.extend(below.waves);
        self.lenses.extend(below.lenses);
        self.scales.extend(below.scales);
        self.fades.extend(below.fades);
        self.colors.extend(below.colors);
        self.matched.extend(below.matched);
        self.slides.extend(below.slides);
        self.arrivals.extend(below.arrivals.into_iter().map(|(at, child)| (at + count, child)));
        self.drops.extend(below.drops.into_iter().map(|(at, drop)| (at + count, drop)));
        self.shadow_alphas.extend(below.shadow_alphas.into_iter().map(|(at, alpha)| (at + count, alpha)));
    }

    fn fade(&self, local: usize, mut shape: &mut Shape, stops: &mut [(f32, gpui::Hsla)], factor: f64) {
        while let Shape::Masked(inner, _) = shape {
            shape = inner;
        }
        if let Shape::Shadow(_, _, shadow) = shape
            && let Some(alpha) = self.shadow_alphas.get(&local)
        {
            let byte = (alpha * factor * 255.).round() as u8;
            shadow.color.a = f32::from(byte) / 255.;
        } else {
            adjust_opacity(shape, stops, factor);
        }
    }
}

#[derive(Default)]
struct Slide {
    motion: std::sync::Arc<drawing::ExitSlides>,
    part: usize,
    since: f64,
    grows: bool,
}

#[derive(Default)]
pub(super) struct Groups {
    previous: Vec<(Source, Rc<Recorded>)>,
}

pub(super) fn walk(
    batch: &mut Batch<'_>,
    scene: &drawing::Scene,
    scope: Range<usize>,
    alpha: f64,
    mut draw: impl FnMut(&mut Batch<'_>, Range<usize>) -> Result<(), Error>,
) -> Result<(), Error> {
    let ghosts = batch.previous;
    if batch.hosted_depth != 0
        || (scene.exits.sources.is_empty()
            && ghosts.is_none_or(|_| scene.exits.samples.is_empty()))
    {
        return draw(batch, scope);
    }
    let sources = || scene.exits.sources.iter().filter(|source| source.scope == scope.start);
    let mut cuts = vec![scope.start, scope.end];
    for source in sources() {
        if source.start < scope.start || source.start >= source.end || source.end > scope.end {
            return Err(Error::Group);
        }
        cuts.extend([source.start, source.end]);
        let scales = source.scales.iter().map(|(range, _)| range);
        for range in source.fades.iter().map(|(range, _)| range).chain(scales) {
            if range.start < source.start || range.end > source.end || range.is_empty() {
                return Err(Error::Group);
            }
            cuts.extend([range.start, range.end]);
        }
        for (range, _) in &source.colors {
            if range.start < source.start || range.end > source.end || range.is_empty() {
                return Err(Error::Group);
            }
            cuts.extend([range.start, range.end]);
        }
        for (range, _) in &source.matched {
            if range.start < source.start || range.end > source.end || range.is_empty() {
                return Err(Error::Group);
            }
            cuts.extend([range.start, range.end]);
        }
    }
    if ghosts.is_some() {
        let places = scene.exits.samples.iter().filter(|sample| sample.scope == Some(scope.start));
        cuts.extend(places.filter_map(|sample| sample.before).filter(|at| scope.contains(at)));
    }
    cuts.sort_unstable();
    cuts.dedup();
    let base = batch.lenses.len();
    let keeps_wholes = batch.keeps_wholes;
    batch.keeps_wholes |= sources().next().is_some();
    let first_whole = batch.wholes.len();
    let mut boundaries = Vec::with_capacity(cuts.len());
    for (index, &cut) in cuts.iter().enumerate() {
        let before = stage(|s| s.frame.items.len());
        let after = if let Some(ghosts) = ghosts.filter(|_| !scene.exits.samples.is_empty()) {
            ghosts.draw(scene, batch, false, Some(cut), Some(alpha), |sample| sample.scope == Some(scope.start))?;
            stage(|s| s.frame.items.len())
        } else {
            before
        };
        boundaries.push(before..after);
        if let Some(&next) = cuts.get(index + 1) {
            draw(batch, cut..next)?;
        }
    }
    batch.keeps_wholes = keeps_wholes;
    let boundary = |cut: usize| cuts.binary_search(&cut).ok().and_then(|at| boundaries.get(at)).ok_or(Error::Group);
    let items = |range: &Range<usize>| Ok::<_, Error>(boundary(range.start)?.end..boundary(range.end)?.start);
    for source in sources() {
        let Range { start, end } = items(&(source.start..source.end))?;
        let joined: Vec<_> = batch.joined.iter().filter(|(at, _)| (source.start..source.end).contains(at)).map(|(_, lens)| lens.clone()).collect();
        let arrivals: Vec<_> = batch.arrivals.iter()
            .filter(|(at, slot, _)| (source.start..source.end).contains(at) && (start..=end).contains(slot))
            .map(|(_, slot, child)| (*slot - start, child.clone()))
            .collect();
        if end < start || end == start && joined.is_empty() && arrivals.is_empty() || source.is_unseen || batch.sources.iter().any(|kept| kept.id == source.id) {
            continue;
        }
        let mut scales = Vec::new();
        if batch.depth == 0 {
            for (range, track) in &source.scales {
                scales.push((items(range)?, track.clone()));
            }
        }
        let mut fades = Vec::with_capacity(source.fades.len());
        for (range, track) in &source.fades {
            fades.push((items(range)?, track.clone()));
        }
        let mut colors = Vec::with_capacity(source.colors.len());
        for (range, track) in &source.colors {
            colors.push((items(range)?, track.clone()));
        }
        let mut matched = Vec::with_capacity(source.matched.len());
        for (range, element) in &source.matched {
            matched.push((items(range)?, *element));
        }
        let slides = if source.slides.is_empty() { Vec::new() } else { slides(batch, 0, scene, source, start..end) };
        batch.sources.push(captured(batch, source.id, start..end, [base, first_whole], alpha, Marked { joined, arrivals, scales, fades, colors, matched, slides, entered: source.entered }));
    }
    for source in sources().filter(|source| source.is_unseen) {
        hold_unseen(batch, scene, source, alpha, &mut draw)?;
    }
    Ok(())
}

fn hold_unseen(
    batch: &mut Batch<'_>,
    scene: &drawing::Scene,
    source: &drawing::ExitSource,
    alpha: f64,
    draw: &mut impl FnMut(&mut Batch<'_>, Range<usize>) -> Result<(), Error>,
) -> Result<(), Error> {
    let marks = || stage(|s| (s.frame.items.len(), s.frame.stops.len()));
    let ((start, colors), held) = (marks(), batch.sources.len());
    let (lenses, joined, stops) = (batch.lenses.len(), batch.joined.len(), batch.stops.len());
    let (wholes, depth, clip) = (batch.wholes.len(), batch.depth, stage(|s| s.clips.last().copied()));
    let keeps_wholes = std::mem::replace(&mut batch.keeps_wholes, true);
    let (waves, arrivals, whole) = (batch.waves.len(), batch.arrivals.len(), source.start..source.end);
    let marked = batch.marks.found.len();
    draw(batch, source.start + 1..source.end)?;
    batch.keeps_wholes = keeps_wholes;
    let items = start..marks().0;
    let slides = slides(batch, marked, scene, source, items.clone());
    batch.marks.found.truncate(marked);
    batch.sources.push(Source {
        wholes: batch.wholes.split_off(wholes).into_iter().filter(|whole| whole.depth == depth && whole.clip == clip).collect(),
        waves: batch.waves.split_off(waves),
        arrivals: batch.arrivals.split_off(arrivals).into_iter().map(|(_, at, child)| (at - start, child)).collect(),
        scroll_snap: batch.scroll_snap,
        drops: batch.exit_drops.split_off(&start).into_iter().map(|(at, drop)| (at - start, drop)).collect(),
        shadow_alphas: batch.exit_shadows.split_off(&start).into_iter().map(|(at, alpha)| (at - start, alpha)).collect(),
        lenses: batch.lenses.split_off(lenses),
        joined: batch.joined.split_off(joined).into_iter().map(|(_, lens)| lens).collect(),
        alpha,
        id: source.id,
        stops: batch.stops.split_off(stops).into_iter().map(|(_, area, reach)| (area, reach)).collect(),
        scales: Vec::new(),
        fades: source.fades.iter().take(1).map(|(_, track)| (items.clone(), track.clone())).collect(),
        colors: source.colors.iter().filter(|(span, _)| *span == whole).map(|(_, track)| (items.clone(), track.clone())).collect(),
        matched: source.matched.iter().take(1).map(|&(_, element)| (items.clone(), element)).collect(),
        slides,
        items,
        saved: None,
        entered: None,
    });
    preserve(&mut batch.sources[held..]);
    let mut index = 0;
    batch.sources.retain(|source| {
        index += 1;
        index <= held || source.saved.is_some()
    });
    stage(|s| {
        s.frame.items.truncate(start);
        s.frame.stops.truncate(colors);
        s.layers.forget(start);
    });
    Ok(())
}

fn slides(
    batch: &Batch<'_>,
    from: usize,
    scene: &drawing::Scene,
    source: &drawing::ExitSource,
    items: Range<usize>,
) -> Vec<(Range<usize>, Slide)> {
    let motion = &scene.exits.slides;
    let spans = batch.marks.spans(from, &scene.commands, &(source.start..source.end));
    let found = spans.into_iter().filter_map(|(at, span)| {
        let part = motion.find(source.slides.clone(), at)?;
        let grows = !matches!(scene.commands[at].step, drawing::Step::Control { .. } | drawing::Step::Content(drawing::Op::Text { .. }));
        let span = span.start.max(items.start)..span.end.min(items.end);
        (!span.is_empty()).then(|| (span, Slide { motion: motion.clone(), part, since: scene.exits.time, grows }))
    });
    found.collect()
}

#[derive(Default)]
struct Marked {
    joined: Vec<Rc<Lens>>,
    arrivals: Vec<(usize, Rc<Arrival>)>,
    scales: Vec<(Range<usize>, drawing::ExitScale)>,
    fades: Vec<(Range<usize>, drawing::ExitOpacity)>,
    colors: Vec<(Range<usize>, drawing::ExitColor)>,
    matched: Vec<(Range<usize>, u32)>,
    slides: Vec<(Range<usize>, Slide)>,
    entered: Option<Pose>,
}

fn captured(batch: &Batch<'_>, id: u64, items: Range<usize>, [base, first_whole]: [usize; 2], alpha: f64, marked: Marked) -> Source {
    let Range { start, end } = items;
    let Marked { joined, arrivals, scales, fades, colors, matched, slides, entered } = marked;
    let is_drawn = |(at, wave): &&(usize, Wave)| {
        (start..end).contains(at) && stage(|s| s.frame.items.get(*at).and_then(|item| outline_key(&item.shape))) == Some(wave.key)
    };
    let clip = stage(|s| s.clips.last().copied());
    Source {
        wholes: batch.wholes[first_whole..].iter()
            .filter(|whole| whole.depth == batch.depth && whole.clip == clip && start <= whole.items.start && whole.items.end <= end)
            .cloned()
            .collect(),
        waves: batch.waves.iter().filter(is_drawn).copied().collect(),
        scroll_snap: batch.scroll_snap,
        lenses: batch.lenses[base..].iter().filter(|(at, _)| (start..end).contains(at)).cloned().collect(),
        joined,
        alpha,
        id,
        stops: batch.stops.iter().filter(|(at, ..)| (start..end).contains(at)).map(|&(_, area, reach)| (area, reach)).collect(),
        items: start..end,
        arrivals,
        drops: batch.exit_drops.range(start..end).map(|(&at, &drop)| (at - start, drop)).collect(),
        shadow_alphas: batch.exit_shadows.range(start..end).map(|(&at, &alpha)| (at - start, alpha)).collect(),
        scales,
        fades,
        colors,
        matched,
        slides,
        saved: None,
        entered,
    }
}

pub(super) fn keep_settled(
    batch: &mut Batch<'_>,
    scene: &drawing::Scene,
    commands: Range<usize>,
    alpha: f64,
    draw: impl FnOnce(&mut Batch<'_>) -> Result<(), Error>,
) -> Result<(), Error> {
    let leaving: Vec<_> = scene.exits.sources.iter().filter(|source| {
        source.start == commands.start && source.end == commands.end
            && source.scales.is_empty() && source.fades.is_empty() && source.colors.is_empty() && source.matched.is_empty()
    }).collect();
    if leaving.is_empty() {
        return Ok(());
    }
    let count = || stage(|s| s.frame.items.len());
    let (start, base, before) = (count(), batch.lenses.len(), batch.sources.len());
    let (waves, joined, swaps, stops) = (batch.waves.len(), batch.joined.len(), batch.swapped.len(), batch.stops.len());
    let (arrivals, marks) = (batch.arrivals.len(), batch.marks.found.len());
    let wholes = batch.wholes.len();
    let bending = batch.bending.take();
    let keeps_wholes = std::mem::replace(&mut batch.keeps_wholes, true);
    let drawn = draw(batch);
    batch.keeps_wholes = keeps_wholes;
    batch.bending = bending;
    drawn?;
    let end = count();
    if start < end {
        let nested: Vec<_> = batch.arrivals[arrivals..].iter().map(|(_, slot, child)| (*slot - start, child.clone())).collect();
        let marked = |source| Marked { arrivals: nested.clone(), slides: slides(batch, marks, scene, source, start..end), ..Marked::default() };
        let mut kept: Vec<_> = leaving.iter().map(|source| captured(batch, source.id, start..end, [base, wholes], alpha, marked(source))).collect();
        preserve(&mut kept);
        batch.sources.truncate(before);
        batch.sources.extend(kept.into_iter().filter(|kept| kept.saved.is_some()));
    }
    batch.lenses.truncate(base);
    batch.wholes.truncate(wholes);
    batch.waves.truncate(waves);
    batch.stops.truncate(stops);
    batch.arrivals.truncate(arrivals);
    batch.marks.found.truncate(marks);
    batch.joined.truncate(joined);
    batch.swapped.truncate(swaps);
    batch.exit_drops.split_off(&start);
    batch.exit_shadows.split_off(&start);
    super::swap_groups::rewind(start);
    Ok(())
}

pub(super) fn preserve(sources: &mut [Source]) {
    if !sources.iter().any(|source| source.saved.is_none()) {
        return;
    }
    let mut local = Recorded::default();
    let mut saved = Vec::new();
    stage(|s| {
        for (slot, source) in sources.iter().enumerate() {
            if source.saved.is_some() {
                continue;
            }
            let Some(items) = s.frame.items.get(source.items.clone()) else {
                continue;
            };
            let start = local.items.len();
            let stops = local.stops.len();
            let mut ok = true;
            for item in items {
                match copy_shape(&item.shape, &s.frame, &mut local, 0, Default::default()) {
                    Ok(shape) => local.items.push(Item {
                        clip: item.clip,
                        shape,
                        curve: item.curve,
                    }),
                    Err(_) => {
                        local.items.truncate(start);
                        local.stops.truncate(stops);
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                saved.push((slot, start..local.items.len()));
            }
        }
    });
    if saved.is_empty() {
        return;
    }
    let frame = Rc::new(local);
    for (slot, range) in saved {
        let source = &mut sources[slot];
        source.place(range.start);
        source.saved = Some(frame.clone());
    }
}

pub(super) fn join(sources: &mut Vec<Source>, first: usize, second: usize) {
    if first == second {
        return;
    }
    preserve(&mut sources[second..]);
    let below: Vec<_> = sources.drain(first..second).collect();
    for part in below.into_iter().filter(|part| part.saved.is_some()) {
        match sources[first..].iter_mut().find(|source| source.id == part.id) {
            Some(source) => source.join(part),
            None => sources.push(part),
        }
    }
}

pub(super) fn clipped(
    batch: &mut Batch<'_>,
    scene: &drawing::Scene,
    element: u32,
    body: Range<usize>,
    alpha: f64,
    draw: impl FnMut(&mut Batch<'_>, Range<usize>) -> Result<(), Error>,
) -> Result<(), Error> {
    if !scene.exits.samples.is_empty()
        && let Some(groups) = batch.previous.filter(|_| batch.hosted_depth == 0)
    {
        groups.draw(scene, batch, true, None, Some(alpha), |sample| sample.host == Some(element))?;
        walk(batch, scene, body, alpha, draw)?;
        groups.draw(scene, batch, false, None, Some(alpha), |sample| sample.host == Some(element))
    } else {
        walk(batch, scene, body, alpha, draw)
    }
}

impl Groups {
    pub(super) fn texts(&self) -> impl Iterator<Item = u32> {
        self.previous
            .iter()
            .filter_map(|(source, record)| record.items.get(source.items.clone()))
            .flatten()
            .filter_map(|item| super::text_handle(&item.shape))
    }

    pub(super) fn commit(&mut self, input: Input<'_>, next: &Scene, sources: Vec<Source>) {
        if let Input::Runtime(frame) = input
            && let Some(scene) = frame.display.drawing()
        {
            self.previous
                .retain(|(src, _)| scene.exits.samples.iter().any(|s| s.id == src.id));
            self.previous.extend(sources.into_iter().filter_map(|mut src| {
                let frame = src.saved.take().or_else(|| next.frame.clone())?;
                Some((src, frame))
            }));
        } else {
            self.previous.clear();
        }
    }

    pub(super) fn submit(
        &self,
        frame: RuntimeFrame<'_>,
        batch: &mut Batch<'_>,
        clip: Option<Frame>,
    ) -> Result<(), Error> {
        let Some(scene) = frame.display.drawing() else {
            return runtime_batch::submit(frame, batch, clip);
        };
        self.layered(scene, frame, batch, clip)
    }

    fn layered(
        &self,
        scene: &drawing::Scene,
        frame: RuntimeFrame<'_>,
        batch: &mut Batch<'_>,
        clip: Option<Frame>,
    ) -> Result<(), Error> {
        self.draw(scene, batch, true, None, None, |sample| sample.host.is_none())?;
        runtime_batch::submit(frame, batch, clip)?;
        self.draw(scene, batch, false, None, None, |sample| sample.host.is_none())?;
        runtime_batch::front(frame, scene, batch)
    }

    fn draw(
        &self,
        scene: &drawing::Scene,
        batch: &mut Batch<'_>,
        sinks: bool,
        before: Option<usize>,
        alpha: Option<f64>,
        belongs: impl Fn(&drawing::ExitSample) -> bool,
    ) -> Result<(), Error> {
        for sample in scene
            .exits
            .samples
            .iter()
            .filter(|s| s.sinks == sinks && s.before == before && belongs(s))
        {
            let posed = |source: &Source| source.entered.map_or(sample.pose, |drawn| sample.pose.since(drawn));
            if let Some(bending) = &mut batch.bending {
                let (rect, [across, down]) = (sample.frame, sample.anchor);
                let place = |area: Frame, pose: Pose| Frame {
                    x: area.x * pose.scale + pose.offset.x + (1. - pose.scale) * (rect.x + rect.width * across),
                    y: area.y * pose.scale + pose.offset.y + (1. - pose.scale) * (rect.y + rect.height * down),
                    width: area.width * pose.scale,
                    height: area.height * pose.scale,
                };
                let sources = || self.previous.iter().map(|(source, _)| source).filter(|source| source.id == sample.id);
                if sample.pose.blur_radius > 0. && bending.stop(place(rect, sample.pose), 3. * sample.pose.blur_radius)
                    || sources().flat_map(|source| source.stops.iter().map(|stop| (posed(source), stop)))
                        .any(|(pose, &(area, reach))| bending.stop(place(area, pose), reach * pose.scale))
                {
                    return Ok(());
                }
            }
            for (source, record) in self
                .previous
                .iter()
                .filter(|(source, _)| source.id == sample.id)
            {
                let pose = posed(source);
                let Some(items) = record.items.get(source.items.clone()) else {
                    continue;
                };
                let share = alpha.map_or(1., |alpha| alpha / source.alpha);
                let (boost, opacity) = ((pose.opacity * share).max(1.), (pose.opacity * share).min(1.));
                let geometry = sample.geometry.filter(|_| items.iter().all(|item| {
                    matches!(&item.shape, Shape::Image(image) if image.radii == Default::default() && covers(&item.clip, &item.shape))
                }));
                let rect = geometry.map_or(sample.frame, |geometry| geometry.frame);
                batch.spend(items.len())?;
                for (_, child) in &source.arrivals {
                    batch.spend(child.record.items.len())?;
                }
                if geometry.is_some()
                    && source.matched.is_empty()
                    && source.fades.is_empty()
                    && source.colors.is_empty()
                    && source.arrivals.is_empty()
                    && source.joined.is_empty()
                    && shadowed_image(batch, items, sample, opacity)
                {
                    continue;
                }
                let ([dx, dy], [across, down]) = (source.scroll_snap, sample.anchor);
                let x = pose.offset.x + (1. - pose.scale) * (rect.x + rect.width * across) + (batch.scroll_snap[0] - pose.scale * dx);
                let y = pose.offset.y + (1. - pose.scale) * (rect.y + rect.height * down) + (batch.scroll_snap[1] - pose.scale * dy);
                let blur = pose.blur_radius > 0.;
                let transformed = x != 0. || y != 0. || pose.scale != 1.;
                let lens = |index: usize| source.lenses.iter().find(|(at, _)| *at == index).map(|(_, lens)| lens);
                let frosted = items.iter().any(|i| matches!(i.shape, Shape::Backdrop(_)));
                let masks = mask_parts(items);
                let direct = pose.scale == 1. || frosted || items.iter().any(|i| matches!(i.shape, Shape::Blend(..)));
                let whole = |index: usize| source.wholes.iter().find(|whole| whole.items.contains(&index));
                let is_plain = geometry.is_none() && sample.zoom.is_none() && source.scales.is_empty() && source.colors.is_empty() && source.slides.is_empty();
                let reaches_corner = transformed && batch.depth != 0 && {
                    let scale = stage(|s| f64::from(s.scale));
                    let reaches = |rect: Frame| {
                        let moved = Frame {
                            x: rect.x * pose.scale + x,
                            y: rect.y * pose.scale + y,
                            width: rect.width * pose.scale,
                            height: rect.height * pose.scale,
                        };
                        let area = loom_render::geometry::Edges::frame(moved).device(scale, false);
                        batch.clips[..batch.depth].iter().any(|clip| clip.reaches(area))
                    };
                    reaches(rect) && !(is_plain && source.items.clone().zip(items).all(|(index, item)| match &item.shape {
                        Shape::Quad(bounds, ..) => whole(index).is_some() || !reaches(Frame {
                            x: f32::from(bounds.origin.x).into(),
                            y: f32::from(bounds.origin.y).into(),
                            width: f32::from(bounds.size.width).into(),
                            height: f32::from(bounds.size.height).into(),
                        }),
                        Shape::Text(..) => true,
                        _ => false,
                    }))
                };
                let scales = transformed
                    && !reaches_corner
                    && source.items.clone().zip(items).all(|(index, i)| match i.shape {
                    Shape::Quad(..) | Shape::Text(..) | Shape::Image(_) | Shape::Path(..) => true,
                    Shape::Glass(_) => lens(index).is_some(),
                    ref shape => direct && shifts(shape),
                });
                let transformed = transformed && !scales;
                if blur {
                    soft::loom_blur_begin();
                }
                let zoom = sample.zoom.filter(|(factor, _)| {
                    geometry.is_none() && *factor != 1.
                        && items.iter().all(|i| {
                            matches!(i.shape, Shape::Quad(..) | Shape::Text(..) | Shape::Image(_))
                        })
                });
                let moved: Vec<_> = source.waves.iter().filter_map(|(at, wave)| {
                    let now = scene.waves_leaving.iter().find(|now| now.id == wave.id)?;
                    let path = now.paths.get(wave.layer)?;
                    Some((*at, path.and_then(|path| wave.outline(scene, path))))
                }).collect();
                let cuts_anew = scales && is_plain && batch.depth != 0;
                let mut replay = |opacity: f64| {
                    let (scale, by) = if scales { (pose.scale, [x, y]) } else { (1., [0.; 2]) };
                    for lens in &source.joined {
                        let bytes = lens.program_at(opacity, scale, by).ok_or(Error::Effect)?;
                        crate::desktop::glass::loom_glass(bytes.as_slice().into());
                    }
                    let repositions = scales || geometry.is_some();
                    let seen = stage(|s| s.visible_clip(None)).filter(|_| repositions || batch.has_edge);
                    if repositions && seen.is_none() {
                        return Ok(());
                    }
                    let has_skipped = !scene.exits.skipped.is_empty()
                        && !source.matched.is_empty()
                        && scene.exits.skipped.iter().any(|&(id, _)| id == sample.id);
                    let mut child_scales = source.scales.iter().peekable();
                    let mut fades = source.fades.iter().peekable();
                    let mut slides = source.slides.iter().peekable();
                    let mut arrivals = source.arrivals.iter().peekable();
                    let mut remaining = 0..=items.len();
                    while let Some((drop, factor, clip, curve)) = stage(|s| {
                        for local in remaining.by_ref() {
                            while let Some((_, child)) = arrivals.next_if(|(at, _)| *at == local) {
                                child.replay(&mut s.frame, sample.time, opacity, scale, by)?;
                            }
                            let Some(item) = items.get(local) else { break };
                            let index = source.items.start + local;
                            if has_skipped
                                && source.matched.iter().any(|(span, element)| {
                                    span.contains(&index)
                                        && scene.exits.skipped.contains(&(sample.id, *element))
                                })
                            {
                                continue;
                            }
                            while fades.peek().is_some_and(|(span, _)| span.end <= index) {
                                fades.next();
                            }
                            let fade = fades
                                .peek()
                                .filter(|(span, _)| span.contains(&index))
                                .map_or(1., |(_, track)| f64::from(track.factor(sample.time)));
                            while slides.peek().is_some_and(|(span, _)| span.end <= index) {
                                slides.next();
                            }
                            let slid = slides
                                .peek()
                                .filter(|(span, _)| geometry.is_none() && span.contains(&index))
                                .map(|(_, slide)| slide.at(sample.time));
                            let masks_only = masks.iter().any(|part| part.contains(&local));
                            if cuts_anew && !masks_only && let Some(whole) = whole(index) {
                                if index == whole.items.start {
                                    batch.quad(s, whole.placed(scale, by), whole.opacity * fade * opacity)?;
                                }
                                continue;
                            }
                            if scale != 1. && matches!(item.shape, Shape::Backdrop(_))
                                && let Some(drop) = source.drops.get(&local)
                                && let Some(seen) = &seen
                                && s.fades_part_by_part()
                            {
                                let place = |v: f32, axis: usize| (f64::from(v) * scale + by[axis]) as f32;
                                let clip = stretched(&item.clip, scale, place).intersect(seen);
                                let factor = if masks_only { 1. } else { fade * opacity };
                                let mut drop = *drop;
                                if let Some(slid) = slid {
                                    slide_drop(&mut drop, slid);
                                }
                                return Ok(Some((drop, factor, clip, item.curve)));
                            }
                            let mut shape = copy_shape(&item.shape, record, &mut s.frame, 0, Default::default())?;
                            match moved.iter().find(|(at, _)| *at == index) {
                                Some((_, Some(outline))) => redraw(&mut shape, outline),
                                Some((_, None)) => continue,
                                None => {}
                            }
                            if !masks_only && let Some((_, track)) = source.colors.iter().find(|(span, _)| span.contains(&index)) {
                                recolor(&mut shape, |alpha| track.at(sample.time, alpha));
                            }
                            while child_scales.peek().is_some_and(|(span, _)| span.end <= index) {
                                child_scales.next();
                            }
                            if let Some((span, track)) = child_scales.peek()
                                && span.contains(&index)
                                && matches!(shape, Shape::Quad(..))
                                && let Some((factor, center)) = track.sample(sample.time)
                                && factor != 1.
                            {
                                rescale(&mut shape, factor, center);
                            }
                            if let Some(slid) = slid {
                                slide(&mut shape, slid);
                            }
                            if let Some((factor, center)) = zoom {
                                rescale(&mut shape, factor, center);
                            }
                            if let Some(geometry) = geometry
                                && let Shape::Image(image) = &mut shape
                            {
                                let placement = geometry.delta;
                                let place = |bounds: &mut gpui::Bounds<gpui::Pixels>| {
                                    bounds.origin.x = gpui::px((f64::from(f32::from(bounds.origin.x)) * placement.a + placement.tx) as f32);
                                    bounds.origin.y = gpui::px((f64::from(f32::from(bounds.origin.y)) * placement.d + placement.ty) as f32);
                                    bounds.size.width *= placement.a as f32;
                                    bounds.size.height *= placement.d as f32;
                                };
                                place(&mut image.bounds);
                                place(&mut image.image);
                            }
                            if let Shape::Glass(ref mut glass) = shape {
                                let factor = opacity * fade;
                                if factor != 1. || scales || slid.is_some() {
                                    let slid = slid.unwrap_or_default().by;
                                    let by = [by[0] + slid[0] * scale, by[1] + slid[1] * scale];
                                    let bytes = lens(index)
                                        .and_then(|lens| lens.program_at(factor, scale, by))
                                        .ok_or(Error::Effect)?;
                                    *glass = crate::desktop::glass::Glass::with_content(&bytes)
                                        .ok_or(Error::Effect)?;
                                }
                            } else {
                                let factor = fade * opacity;
                                if factor != 1. && !masks_only {
                                    source.fade(local, &mut shape, &mut s.frame.stops, factor);
                                }
                            }
                            let mut clip = item.clip;
                            if let Some(seen) = &seen && scales {
                                let place = |value: f32, axis: usize| (f64::from(value) * pose.scale + [x, y][axis]) as f32;
                                stretch(&mut shape, pose.scale, place);
                                if let Shape::Text(_, _, _, _, scale, zooms, ..) = &mut shape {
                                    *zooms = s.zooms(*scale);
                                }
                                clip = if geometry.is_some() || covers(&item.clip, &item.shape) { *seen } else { stretched(&clip, pose.scale, place).intersect(seen) };
                            } else if let Some(seen) = &seen {
                                clip = if geometry.is_some() { *seen } else { clip.intersect(seen) };
                            }
                            if let Shape::Path(outline, _) = &shape {
                                s.layers.record(s.keeps_steps(&outline.area), s.frame.items.len(), &outline.contours);
                            }
                            s.frame.items.push(Item {
                                clip,
                                shape,
                                curve: item.curve,
                            });
                        }
                        Ok::<_, Error>(None)
                    })? {
                        let (at, pending) = stage(|s| (s.frame.items.len(), std::mem::replace(&mut s.curve, curve)));
                        let drawn = drop.replay(scale, by, factor);
                        stage(|s| {
                            s.curve = pending;
                            if let Some(item) = s.frame.items.get_mut(at) {
                                item.clip = clip;
                            }
                        });
                        if !drawn {
                            return Err(Error::Effect);
                        }
                    }
                    Ok(())
                };
                if !transformed && !frosted && opacity != 1. && super::layer::loom_fade_begin() {
                    replay(1.)?;
                    if !super::layer::loom_fade_end(opacity as f32) {
                        replay(opacity)?;
                    }
                } else {
                    if transformed && !soft::loom_turn_begin() {
                        return Err(Error::Effect);
                    }
                    replay(if transformed { boost } else { boost * opacity })?;
                }
                let scale = pose.scale as f32;
                if transformed {
                    if batch.depth != 0 {
                        let scale = stage(|s| f64::from(s.scale));
                        for clip in &batch.clips[..batch.depth] {
                            let shape = clip.points(scale);
                            let [x, y, w, h] = super::placement(shape.frame);
                            let [a, b, c, d] = shape.radii;
                            soft::loom_turn_clip(x, y, w, h, a, b, c, d);
                        }
                    }
                    soft::loom_turn_end(scale, 0., 0., scale, x as f32, y as f32, opacity as f32);
                }
                if blur && !soft::loom_blur_end(pose.blur_radius as f32) {
                    return Err(Error::Effect);
                }
            }
        }
        Ok(())
    }
}

fn shadowed_image(batch: &Batch<'_>, items: &[Item], sample: &drawing::ExitSample, opacity: f64) -> bool {
    let [item] = items else { return false };
    let Shape::Image(image) = &item.shape else { return false };
    let Some(geometry) = sample.geometry else { return false };
    let Some(shadow) = geometry.shadow else { return false };
    let color = loom_render::runtime::packed(shadow.color, 1.);
    let [x, y] = batch.scroll_snap;
    let t = geometry.placed.then(drawing::Affine::moved(x, y));
    if color & 255 == 0 || sample.pose.scale != 1. || sample.pose.blur_radius != 0.
        || image.bounds != image.image || image.opacity != 1.
    {
        return false;
    }
    let paint = |[x, y, w, h]: [f32; 4], scale: f64, opacity: f64| {
        super::super::loom_shadow(
            x, y, w, h, 0., 0., 0., 0.,
            (shadow.offset[0] * scale) as f32,
            (shadow.offset[1] * scale) as f32,
            (shadow.radius * scale) as f32, 0., false,
            loom_render::runtime::packed(shadow.color, opacity),
        );
        let bounds = super::super::rect(x, y, w, h);
        let mut draw = crate::desktop::media::Draw::whole(bounds, image.data.clone());
        draw.opacity = opacity as f32;
        stage(|s| s.push(Some(bounds), Shape::Image(draw)));
    };
    if (t.a - t.d).abs() <= t.a * 1e-4 {
        let frame = t.bounds(shadow.frame);
        let frame = [frame.x + sample.pose.offset.x, frame.y + sample.pose.offset.y, frame.width, frame.height].map(|v| v as f32);
        let magnitude = (t.a * t.d).sqrt();
        if opacity != 1. && super::layer::loom_fade_begin() {
            paint(frame, magnitude, 1.);
            if super::layer::loom_fade_end(opacity as f32) {
                return true;
            }
        }
        paint(frame, magnitude, opacity);
        return true;
    }
    let detail = (t.a * t.d).sqrt().max(t.a.max(t.d).min(1.));
    let raster = ((detail * 16.).round() / 16.).max(1. / 16.);
    let frame = shadow.frame;
    if !soft::loom_turn_begin() {
        return false;
    }
    paint([frame.x, frame.y, frame.width, frame.height].map(|v| (v * raster) as f32), raster, 1.);
    let scale = stage(|s| f64::from(s.scale));
    for clip in &batch.clips[..batch.depth] {
        let shape = clip.points(scale);
        let [x, y, w, h] = super::placement(shape.frame);
        let [a, b, c, d] = shape.radii;
        soft::loom_turn_clip(x, y, w, h, a, b, c, d);
    }
    soft::loom_turn_end(
        (t.a / raster) as f32, 0., 0., (t.d / raster) as f32,
        (t.tx + sample.pose.offset.x) as f32,
        (t.ty + sample.pose.offset.y) as f32,
        opacity as f32,
    )
}

fn mask_parts(items: &[Item]) -> Vec<Range<usize>> {
    use crate::desktop::group::Group;
    let (mut open, mut parts) = (Vec::new(), Vec::new());
    for (at, item) in items.iter().enumerate() {
        let Shape::Group(group, _) = item.shape else { continue };
        if matches!(group, Group::Keep { .. }) {
            open.push(at);
        } else {
            let last = open.last().copied();
            open.truncate(open.len().saturating_sub(group.reads()));
            parts.extend(last.filter(|_| group == Group::Mask).map(|start| start..at));
        }
    }
    parts
}

impl Slide {
    fn at(&self, time: f64) -> drawing::Slid {
        let slid = self.motion.at(self.part, self.since, time);
        if self.grows { slid } else { drawing::Slid { by: slid.by, ..Default::default() } }
    }
}

fn slide(shape: &mut Shape, slid: drawing::Slid) {
    if !shifts(shape) {
        return;
    }
    stretch(shape, 1., |value, axis| (f64::from(value) + slid.by[axis]) as f32);
    let grow = |bounds: &mut gpui::Bounds<gpui::Pixels>, radii: &mut gpui::Corners<gpui::Pixels>| {
        let size = [bounds.size.width, bounds.size.height].map(|side| f64::from(f32::from(side)));
        let corners = [&mut radii.top_left, &mut radii.top_right, &mut radii.bottom_right, &mut radii.bottom_left];
        let ([width, height], grown) = grown(slid, size, corners.each_ref().map(|radius| f64::from(f32::from(**radius))));
        bounds.size = gpui::size(gpui::px(width as f32), gpui::px(height as f32));
        for (radius, grown) in corners.into_iter().zip(grown) {
            *radius = gpui::px(grown as f32);
        }
    };
    match shape {
        Shape::Quad(bounds, radii, ..) | Shape::Blend(_, bounds, radii, _) | Shape::Shadow(bounds, radii, _) => grow(bounds, radii),
        Shape::Image(image) => {
            if image.image == image.bounds {
                grow(&mut image.image, &mut image.radii.clone());
            }
            grow(&mut image.bounds, &mut image.radii);
        }
        _ => {}
    }
}

fn slide_drop(drop: &mut super::scene_batch::Frost, slid: drawing::Slid) {
    let own = &mut drop.own;
    let ([width, height], radii) = grown(slid, [own.frame.width, own.frame.height], own.radii.map(f64::from));
    own.frame = Frame { x: own.frame.x + slid.by[0], y: own.frame.y + slid.by[1], width, height };
    own.radii = radii.map(|radius| radius as _);
}

fn grown(slid: drawing::Slid, size: [f64; 2], radii: [f64; 4]) -> ([f64; 2], [f64; 4]) {
    let Some([before, after]) = slid.radii else {
        return (size, radii);
    };
    let grown = [0, 1].map(|axis| (size[axis] + slid.growth[axis]).max(0.));
    let [old, new] = [size, grown].map(|[width, height]| width.min(height) / 2.);
    let round = |at: usize| if (radii[at] - before[at].min(old)).abs() < 1e-3 { after[at].min(new).max(0.) } else { radii[at] };
    (grown, std::array::from_fn(round))
}

fn rescale(shape: &mut Shape, factor: f64, center: [f64; 2]) {
    stretch(shape, factor, |value, axis| {
        (center[axis] + (f64::from(value) - center[axis]) * factor) as f32
    });
}

pub(super) fn outline_key(shape: &Shape) -> Option<u64> {
    match shape {
        Shape::Path(outline, _) => Some(outline.key),
        Shape::Masked(inner, _) => outline_key(inner),
        _ => None,
    }
}

fn recolor(shape: &mut Shape, color: impl Fn(f64) -> loom_render::runtime::Rgba) {
    use super::super::Fill;
    match shape {
        Shape::Quad(_, _, Fill::Solid(old), ..) | Shape::Path(_, Fill::Solid(old)) => {
            *old = gpui::rgba(loom_render::runtime::packed(color(f64::from(old.a)), 1.)).into();
        }
        Shape::Masked(inner, _) => recolor(inner, color),
        _ => {}
    }
}

fn redraw(shape: &mut Shape, outline: &Outline) {
    match shape {
        Shape::Path(old, _) => *old = outline.clone(),
        Shape::Masked(inner, _) => redraw(inner, outline),
        _ => {}
    }
}

fn shifts(shape: &Shape) -> bool {
    match shape {
        Shape::Masked(inner, _) => shifts(inner),
        Shape::Quad(..) | Shape::Text(..) | Shape::Image(_) | Shape::Shadow(..) | Shape::Backdrop(_) | Shape::Blend(..) | Shape::Group(..) | Shape::Path(..) => true,
        _ => false,
    }
}

fn covers(clip: &gpui::Bounds<gpui::Pixels>, shape: &Shape) -> bool {
    match shape {
        Shape::Quad(bounds, ..) => clip.intersect(bounds) == *bounds,
        Shape::Image(image) => clip.intersect(&image.bounds) == image.bounds,
        _ => false,
    }
}

fn stretched(
    bounds: &gpui::Bounds<gpui::Pixels>,
    factor: f64,
    place: impl Fn(f32, usize) -> f32,
) -> gpui::Bounds<gpui::Pixels> {
    let mut bounds = *bounds;
    bounds.origin.x = gpui::px(place(bounds.origin.x.into(), 0));
    bounds.origin.y = gpui::px(place(bounds.origin.y.into(), 1));
    bounds.size.width *= factor as f32;
    bounds.size.height *= factor as f32;
    bounds
}

fn stretch(shape: &mut Shape, factor: f64, place: impl Fn(f32, usize) -> f32) {
    stretch_by(shape, factor, &place);
}

fn stretch_by(shape: &mut Shape, factor: f64, place: &dyn Fn(f32, usize) -> f32) {
    use gpui::{Bounds, Pixels};
    let scaled = |bounds: &mut Bounds<Pixels>| *bounds = stretched(bounds, factor, place);
    match shape {
        Shape::Quad(bounds, radii, _, edges, _) => {
            scaled(bounds);
            *radii *= factor as f32;
            *edges *= factor as f32;
        }
        Shape::Image(image) => {
            scaled(&mut image.bounds);
            scaled(&mut image.image);
            image.radii *= factor as f32;
        }
        Shape::Shadow(bounds, ..) | Shape::Group(_, bounds) => scaled(bounds),
        Shape::Blend(_, bounds, radii, _) => {
            scaled(bounds);
            *radii *= factor as f32;
        }
        Shape::Backdrop(drop) => drop.place(stretched(&drop.bounds, factor, place), factor as f32, 1.),
        Shape::Path(outline, _) => {
            let steps: Vec<_> = outline.contours.steps.iter().map(|step| placed_step(*step, place)).collect();
            let dash: Vec<_> = outline.contours.dash.iter().map(|dash| dash * factor as f32).collect();
            let style = match outline.contours.style {
                PathStyleKey::Stroke { width, cap, join, miter } => {
                    PathStyleKey::Stroke { width: (f32::from_bits(width) * factor as f32).to_bits(), cap, join, miter }
                }
                fill => fill,
            };
            scaled(&mut outline.bounds);
            scaled(&mut outline.area);
            outline.key = path_key(style, &dash, &steps);
            outline.contours = Contours::new(style, &steps, &dash);
        }
        Shape::Masked(inner, clips) => {
            stretch_by(inner, factor, place);
            *clips = clips.iter().map(|clip| stretched(clip, factor, place)).collect();
        }
        Shape::Text(_, _, x, baseline, scale, _, _, _) => {
            *x = place(*x, 0);
            *baseline = place(*baseline, 1);
            *scale = (f64::from(*scale) * factor) as f32;
        }
        _ => {}
    }
}

fn placed_step(step: Step, place: &dyn Fn(f32, usize) -> f32) -> Step {
    match step {
        Step::Move(x, y) => Step::Move(place(x, 0), place(y, 1)),
        Step::Line(x, y) => Step::Line(place(x, 0), place(y, 1)),
        Step::Cubic(points) => Step::Cubic(std::array::from_fn(|at| place(points[at], at % 2))),
        Step::Close => Step::Close,
    }
}

pub(super) fn adjust_opacity(
    shape: &mut Shape,
    stops: &mut [(f32, gpui::Hsla)],
    factor: f64,
) -> bool {
    use super::super::Fill;
    let adjust = |a: &mut f32| *a = (*a * factor as f32).clamp(0., 1.);
    let packed = |a: &mut f32| {
        let alpha = f64::from(*a * 255.) / 255.;
        *a = ((alpha * factor).clamp(0., 1.) * 255.).round() as f32 / 255.;
    };
    let adjust_fill = |fill: &mut Fill, stops: &mut [(f32, gpui::Hsla)]| match fill {
        Fill::Solid(color) => packed(&mut color.a),
        Fill::Gradient { start, len, .. } => {
            let range = *start as usize..(*start as usize).saturating_add(usize::from(*len));
            if let Some(slice) = stops.get_mut(range) {
                for (_, color) in slice {
                    packed(&mut color.a);
                }
            }
        }
    };
    match shape {
        Shape::Quad(_, _, fill, _, border) => {
            adjust_fill(fill, stops);
            packed(&mut border.a);
        }
        Shape::Path(_, fill) => adjust_fill(fill, stops),
        Shape::Shadow(_, _, shadow) => packed(&mut shadow.color.a),
        Shape::Text(_, _, _, _, _, _, opacity, _) => adjust(opacity),
        Shape::Image(draw) => adjust(&mut draw.opacity),
        Shape::Backdrop(drop) => drop.place(drop.bounds, 1., factor as f32),
        Shape::Masked(inner, _) => return adjust_opacity(inner, stops, factor),
        _ => return false,
    }
    true
}

pub(super) fn copy_shape(
    shape: &Shape,
    old: &Recorded,
    next: &mut Recorded,
    depth: usize,
    by: gpui::Point<gpui::Pixels>,
) -> Result<Shape, Error> {
    if depth > super::MAX_GROUP_DEPTH {
        return Err(Error::Limit);
    }
    let still = by == Default::default();
    let mut valid = true;
    let mut copy_stops = |start: u32, len: u16| {
        let at = next.stops.len();
        let range = start as usize..(start as usize).saturating_add(len as usize);
        if let Some(stops) = old.stops.get(range)
            && at <= (u32::MAX - u32::from(len)) as usize
        {
            next.stops.extend_from_slice(stops);
        } else {
            valid = false;
        }
        at as u32
    };
    let copied = match shape {
        Shape::Glass(glass) if still => Shape::Glass(glass.clone()),
        Shape::Turned(v) if still => Shape::Turned(v.clone()),
        Shape::Backdrop(v) if still => Shape::Backdrop(v.clone()),
        Shape::Specks(v) if still => Shape::Specks(v.clone()),
        Shape::Masked(value, clips) if still => Shape::Masked(
            Box::new(copy_shape(value, old, next, depth + 1, by)?),
            clips.clone(),
        ),
        Shape::Blend(blend, bounds, radii, fill) if still => {
            use super::Fill;
            let fill = match *fill {
                Fill::Gradient { angle, start, len } => Fill::Gradient {
                    angle,
                    start: copy_stops(start, len),
                    len,
                },
                solid => solid,
            };
            Shape::Blend(*blend, *bounds, *radii, fill)
        }
        Shape::Pattern(p) if still => Shape::Pattern(Box::new(super::super::Pattern {
            blend: p.blend,
            bounds: p.bounds,
            radii: p.radii,
            tile: p.tile,
            columns: p.columns,
            opacity: p.opacity,
            id: p.id,
            picture: p.picture.clone(),
        })),
        other => replay::moved(other, by, copy_stops).ok_or(Error::Effect)?,
    };
    valid.then_some(copied).ok_or(Error::Index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::group::Group;

    #[test]
    fn a_path_moves_and_grows_with_the_element_that_leaves() {
        use super::super::super::Outline;
        use gpui::{Bounds, point, px, size};
        let stroke = |width: f32| PathStyleKey::Stroke { width: width.to_bits(), cap: 0, join: 0, miter: 10_f32.to_bits() };
        let outline = |style, steps: &[Step], dash: &[f32], bounds| Outline {
            contours: Contours::new(style, steps, dash), bounds, area: bounds, key: path_key(style, dash, steps),
        };
        let steps = [Step::Move(10., 20.), Step::Cubic([10., 20., 30., 20., 30., 40.]), Step::Line(10., 40.), Step::Close];
        let bounds = Bounds { origin: point(px(10.), px(20.)), size: size(px(20.), px(20.)) };
        let ink = super::super::super::Fill::Solid(gpui::black());
        let mut shape = Shape::Path(outline(stroke(2.), &steps, &[4.], bounds), ink);
        assert!(shifts(&shape));
        stretch(&mut shape, 0.5, |value, axis| value * 0.5 + [3., -5.][axis]);
        let steps = [Step::Move(8., 5.), Step::Cubic([8., 5., 18., 5., 18., 15.]), Step::Line(8., 15.), Step::Close];
        let bounds = Bounds { origin: point(px(8.), px(5.)), size: size(px(10.), px(10.)) };
        let Shape::Path(moved, _) = shape else { panic!() };
        assert!(moved == outline(stroke(1.), &steps, &[2.], bounds));
        assert!(moved.contours.steps == steps);
        assert_eq!((moved.bounds, moved.area), (bounds, bounds));
    }

    #[test]
    fn only_the_stencil_of_a_mask_keeps_its_opacity() {
        let bounds = gpui::Bounds::default();
        let keep = Group::Keep { clears: true };
        let items = |groups: &[Option<Group>]| -> Vec<Item> {
            let quad = || Shape::Quad(bounds, Default::default(), super::super::super::Fill::Solid(Default::default()), Default::default(), Default::default());
            let shape = |group: &Option<Group>| group.map_or_else(quad, |group| Shape::Group(group, bounds));
            groups.iter().map(|group| Item { clip: bounds, shape: shape(group), curve: Default::default() }).collect()
        };
        assert!(mask_parts(&items(&[None, Some(keep), None, Some(Group::Over(0.5))])).is_empty());
        assert_eq!(mask_parts(&items(&[Some(keep), None, Some(keep), None, Some(Group::Mask), None])), [2..4]);
        let nested = [Some(keep), Some(keep), None, Some(Group::Over(1.)), Some(keep), None, Some(Group::Mask)];
        assert_eq!(mask_parts(&items(&nested)), [4..6]);
        assert!(mask_parts(&items(&[Some(Group::Mask)])).is_empty());
    }

    #[test]
    fn replay_rounds_packed_alpha_only_after_applying_the_exit_opacity() {
        use super::super::super::Fill;
        let replay = |alpha, opacity| {
            let mut quad = Shape::Quad(
                Default::default(),
                Default::default(),
                Fill::Solid(gpui::Hsla { a: alpha, ..gpui::white() }),
                Default::default(),
                Default::default(),
            );
            assert!(adjust_opacity(&mut quad, &mut [], opacity));
            let Shape::Quad(_, _, Fill::Solid(fill), ..) = quad else { panic!() };
            fill.a
        };
        let below_half = 0.49999999999999956;
        assert_eq!(replay(1., below_half), 127. / 255.);
        assert_eq!(replay(51. / 255., below_half), 25. / 255.);
        assert_eq!(replay(1., 0.5), 128. / 255.);
        assert_eq!(replay(22. / 255., 0.75), 16. / 255.);
    }

    #[test]
    fn adjust_opacity_scales_gradient_stops_for_quads_and_paths() {
        use super::super::super::Fill;
        let mut stops = vec![
            (0., gpui::Hsla { h: 0., s: 1., l: 0.5, a: 1. }),
            (1., gpui::Hsla { h: 0.5, s: 1., l: 0.5, a: 0.5 }),
        ];
        let mut quad = Shape::Quad(
            Default::default(),
            Default::default(),
            Fill::Gradient { angle: 0., start: 0, len: 2 },
            Default::default(),
            gpui::Hsla { h: 0., s: 0., l: 0., a: 0.8 },
        );
        assert!(adjust_opacity(&mut quad, &mut stops, 0.5));
        assert_eq!(stops[0].1.a, 128. / 255.);
        assert_eq!(stops[1].1.a, 64. / 255.);
        let Shape::Quad(_, _, _, _, border) = quad else { panic!() };
        assert_eq!(border.a, 102. / 255.);
    }

    #[test]
    fn recolor_changes_solid_fills_only() {
        use super::super::super::Fill;
        let blue = |alpha: f64| [0., 0., 1., alpha * 0.5];
        let shown = gpui::Hsla::from(gpui::rgba(0x0000ff80));
        let quad = |fill| Shape::Quad(Default::default(), Default::default(), fill, Default::default(), gpui::red());
        let mut plain = quad(Fill::Solid(gpui::red()));
        recolor(&mut plain, blue);
        assert!(matches!(plain, Shape::Quad(_, _, Fill::Solid(color), _, edge) if color == shown && edge == gpui::red()));
        let mut masked = Shape::Masked(Box::new(quad(Fill::Solid(gpui::red()))), Vec::new().into());
        recolor(&mut masked, blue);
        let Shape::Masked(inner, _) = masked else { panic!() };
        assert!(matches!(*inner, Shape::Quad(_, _, Fill::Solid(color), ..) if color == shown));
        let mut gradient = quad(Fill::Gradient { angle: 0., start: 0, len: 2 });
        recolor(&mut gradient, blue);
        assert!(matches!(gradient, Shape::Quad(_, _, Fill::Gradient { len: 2, .. }, ..)));
    }

    #[test]
    fn preserve_keeps_exit_items_when_stage_frame_is_mutated() {
        use super::super::super::{STAGE, begin, loom_quad, reset};
        use crate::desktop::media::tests::exclusive;
        let _guard = exclusive();
        reset();
        begin(super::super::rect(0., 0., 100., 100.), 1.);
        loom_quad(0., 0., 5., 5., 0., 0., 0., 0., 0xff0000ff, 0., 0);
        loom_quad(10., 10., 20., 20., 0., 0., 0., 0., 0xff0000ff, 0., 0);
        let t = loom_render::geometry::Affine::IDENTITY;
        let mut sources = vec![Source {
            wholes: Vec::new(),
            waves: vec![(1, Wave { id: 5, layer: 0, offset: [0.; 2], t, key: 9 })],
            scroll_snap: [0.; 2],
            lenses: Vec::new(),
            joined: Vec::new(),
            alpha: 1.,
            id: 7,
            stops: Vec::new(),
            items: 1..2,
            arrivals: Vec::new(),
            drops: Default::default(),
            shadow_alphas: Default::default(),
            scales: Vec::new(),
            fades: Vec::new(),
            colors: Vec::new(),
            matched: vec![(1..2, 42)],
            slides: vec![(1..2, Default::default())],
            saved: None,
            entered: None,
        }];
        preserve(&mut sources);
        STAGE.with_borrow_mut(|s| s.frame.items.clear());
        let saved = sources[0].saved.as_ref().unwrap();
        assert_eq!(sources[0].items, 0..1);
        assert_eq!(sources[0].matched, vec![(0..1, 42)]);
        assert_eq!(sources[0].waves[0].0, 0);
        assert_eq!(sources[0].slides[0].0, 0..1);
        assert_eq!(saved.items.len(), 1);
        reset();
    }

    #[test]
    fn the_focus_ring_is_drawn_after_the_content_that_leaves() {
        use super::super::super::{self as host, Fill};
        use super::super::{DisplayList, Stage, rect};
        use loom_render::drawing::{Command, ExitSample, Scene as DrawingScene, Shell, Step as SceneStep, Stroke};
        let frame = Frame { x: 0., y: 0., width: 24., height: 24. };
        let bounds = gpui::Bounds {
            origin: gpui::point(gpui::px(0.), gpui::px(0.)),
            size: gpui::size(gpui::px(24.), gpui::px(24.)),
        };
        let red = gpui::red();
        let quad = Shape::Quad(bounds, Default::default(), Fill::Solid(red), Default::default(), Default::default());
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 64., 64.), 1.);
        host::stage(|s| s.frame.items.push(Item { clip: bounds, curve: Default::default(), shape: quad }));
        let recorded = host::end().frame.clone().unwrap();
        let source = Source {
            wholes: Vec::new(),
            waves: Vec::new(),
            colors: Vec::new(),
            scroll_snap: [0.; 2],
            lenses: Vec::new(),
            arrivals: Vec::new(),
            drops: Default::default(),
            shadow_alphas: Default::default(),
            joined: Vec::new(),
            alpha: 1.,
            id: 42,
            stops: Vec::new(),
            items: 0..1,
            scales: Vec::new(),
            fades: Vec::new(),
            matched: Vec::new(),
            slides: Vec::new(),
            saved: None,
            entered: None,
        };
        let groups = Groups { previous: vec![(source, recorded)] };
        let mut scene = DrawingScene::default();
        scene.exits.samples.push(ExitSample {
            id: 42,
            scope: None,
            host: None,
            before: None,
            sinks: false,
            frame,
            anchor: [0.5; 2],
            pose: loom_render::motion::element_transition::Pose {
                offset: loom_render::motion::Point { x: 0., y: 0. },
                scale: 1.,
                opacity: 1.,
                blur_radius: 0.,
                blur_own: 0.,
            },
            zoom: None,
            geometry: None,
            time: 0.05,
        });
        let step = SceneStep::Border {
            shell: Shell { frame, radii: [6.; 4], smooth: false },
            stroke: Stroke {
                width: 2.,
                color: [0., 0., 1., 0.6],
                dash: Default::default(),
                phase: 0.,
                trim: None,
                cap: Default::default(),
                join: Default::default(),
            },
        };
        scene.commands.push(Command { element: 0, instance: 0, step });
        scene.front = 1;
        let display = loom_render::runtime::Display::default();
        let input = RuntimeFrame { display: &display, resources: &() };
        host::begin(rect(0., 0., 64., 64.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        super::super::scene_batch::page(&mut batch, input, &scene, loom_render::geometry::Affine::IDENTITY, 1.).unwrap();
        assert!(host::end().items().is_empty());
        host::begin(rect(0., 0., 64., 64.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        groups.layered(&scene, input, &mut batch, None).unwrap();
        let built = host::end();
        host::swap(&mut local);
        let leaves = |item: &Item| matches!(item.shape, Shape::Quad(_, _, Fill::Solid(ink), ..) if ink == red);
        let order: Vec<_> = built.items().iter().map(leaves).collect();
        assert_eq!(order, [true, false]);
    }

    #[test]
    fn a_leaving_backdrop_rounds_blur_only_after_scaling() {
        use super::super::super as host;
        use super::super::{BoxShape, DisplayList, Stage, rect, scene_batch::Frost};
        use crate::desktop::{
            backdrop::{LoomBackdrop, loom_backdrop},
            glass::{loom_glass_supported, set_window_effects},
            media::tests::exclusive,
        };
        let _guard = exclusive();
        let effects = loom_glass_supported();
        set_window_effects(true);
        let mut local = Stage::default();
        host::swap(&mut local);
        let viewport = rect(0., 0., 64., 64.);
        let frame = Frame { x: 0., y: 0., width: 40., height: 40. };
        let blur = 12.0_f64;
        let scale = 0.9_f64;
        let look = LoomBackdrop { blur: blur as f32, saturation: 1., opacity: 1., ..Default::default() };
        host::begin(viewport, 1.);
        assert!(loom_backdrop(0., 0., 40., 40., 0., 0., 0., 0., look, (&[][..]).into()));
        let recorded = host::end().frame.clone().unwrap();
        let own = BoxShape { frame, radii: [0.; 4], smooth: false };
        let source = Source {
            id: 42,
            stops: Vec::new(),
            items: 0..1,
            drops: [(0, Frost { own, look, blur, edge: 0. })].into(),
            wholes: Vec::new(),
            waves: Vec::new(),
            scroll_snap: [0.; 2],
            lenses: Vec::new(),
            joined: Vec::new(),
            alpha: 1.,
            arrivals: Vec::new(),
            shadow_alphas: Default::default(),
            scales: Vec::new(),
            fades: Vec::new(),
            colors: Vec::new(),
            matched: Vec::new(),
            slides: Vec::new(),
            saved: None,
            entered: None,
        };
        let groups = Groups { previous: vec![(source, recorded)] };
        let mut scene = drawing::Scene::default();
        scene.exits.samples.push(drawing::ExitSample {
            id: 42,
            scope: None,
            host: None,
            before: None,
            sinks: false,
            frame,
            anchor: [0.5; 2],
            pose: loom_render::motion::element_transition::Pose {
                offset: loom_render::motion::Point { x: 0., y: 0. },
                scale,
                opacity: 0.5,
                blur_radius: 0.,
                blur_own: 0.,
            },
            zoom: None,
            geometry: None,
            time: 0.05,
        });
        host::begin(viewport, 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        groups.draw(&scene, &mut batch, false, None, None, |_| true).unwrap();
        let direct = LoomBackdrop { blur: (blur * scale) as f32, opacity: 0.5, ..look };
        assert!(loom_backdrop(2., 2., 36., 36., 0., 0., 0., 0., direct, (&[][..]).into()));
        let built = host::end();
        host::swap(&mut local);
        set_window_effects(effects);
        let [replayed, expected] = built.items() else { panic!("expected two backdrops") };
        let (Shape::Backdrop(a), Shape::Backdrop(b)) = (&replayed.shape, &expected.shape) else { panic!("expected backdrops") };
        assert_eq!(a.bounds, b.bounds);
        assert!(a == b);
    }

    #[test]
    fn a_leaving_shape_follows_the_motion_of_its_element() {
        use gpui::{Bounds, Corners, point, px, size};
        let bounds = |x: f32, y: f32, width: f32, height: f32| Bounds { origin: point(px(x), px(y)), size: size(px(width), px(height)) };
        let quad = |bounds, radius: f32| {
            Shape::Quad(bounds, Corners::all(px(radius)), super::super::super::Fill::Solid(gpui::red()), Default::default(), Default::default())
        };
        let slid = drawing::Slid { by: [3., -2.], growth: [4., 6.], radii: Some([[20.; 4], [20.; 4]]) };
        for radius in [8., 4.] {
            let mut shape = quad(bounds(10., 20., 40., 20.), radius);
            slide(&mut shape, slid);
            let Shape::Quad(place, radii, ..) = shape else { panic!() };
            assert_eq!(place, bounds(13., 18., 44., 26.));
            assert_eq!(radii, Corners::all(px(radius)));
        }
        let mut capsule = quad(bounds(10., 20., 40., 20.), 10.);
        slide(&mut capsule, slid);
        assert!(matches!(capsule, Shape::Quad(_, radii, ..) if radii == Corners::all(px(13.))));
        let mut text = Shape::Text(7, 0, 5., 9., 1., false, 1., None);
        slide(&mut text, slid);
        assert!(matches!(text, Shape::Text(7, 0, x, y, ..) if (x, y) == (8., 7.)));
    }

    #[test]
    fn a_leaving_quad_follows_the_difference_of_two_snapped_scroll_offsets() {
        assert_eq!(replay_quad(2.375, 1.625, 1.), gpui::px(0.));
        assert_eq!(replay_quad(2.375, 1.625, 2.), gpui::px(1.));
    }

    #[test]
    fn a_leaving_image_and_its_rebuilt_shadow_follow_the_snapped_scroll_offset() {
        use super::super::super as host;
        use super::super::{DisplayList, Stage, rect};
        use loom_render::drawing::{Affine, ExitPlacementSample, ExitSample, ExitShadowSample};
        use loom_render::motion::{Point, element_transition::Pose};

        let frame = Frame { x: 0., y: 0., width: 24., height: 24. };
        let position = Affine::moved(20. - 1.625, 12. - 1.625);
        let sample = ExitSample {
            id: 1,
            scope: Some(0),
            host: None,
            before: None,
            sinks: false,
            frame: position.bounds(frame),
            anchor: [0.5; 2],
            pose: Pose { offset: Point { x: 0., y: 0. }, scale: 1., opacity: 1., blur_radius: 0., blur_own: 0. },
            zoom: None,
            geometry: Some(ExitPlacementSample {
                frame: position.bounds(frame),
                placed: position,
                delta: Affine::moved(0., 0.),
                shadow: Some(ExitShadowSample {
                    frame,
                    offset: [1., 2.],
                    radius: 3.,
                    color: [0., 0., 0., 1.],
                }),
            }),
            time: 0.05,
        };
        let bounds = rect(18., 10., 24., 24.);
        let data = std::sync::Arc::new(gpui::RenderImage::from_frames(std::iter::empty()));
        let item = Item {
            clip: bounds,
            curve: Default::default(),
            shape: Shape::Image(crate::desktop::media::Draw::whole(bounds, data)),
        };
        let mut local = Stage::default();
        host::swap(&mut local);
        for (scale, x, y) in [(1., 18., 10.), (2., 18.5, 10.5)] {
            host::begin(rect(0., 0., 64., 64.), scale as f32);
            let mut batch = Batch::new(DisplayList::default(), false);
            batch.scroll_snap = loom_render::clip::scroll_shift(
                loom_render::geometry::Affine::IDENTITY, [1.625; 2], scale,
            );
            assert!(shadowed_image(&batch, std::slice::from_ref(&item), &sample, sample.pose.opacity));
            let built = host::end();
            let [shadow, image] = built.items() else { panic!("expected shadow and image") };
            let Shape::Shadow(shadow, ..) = shadow.shape else { panic!("expected shadow") };
            let Shape::Image(image) = &image.shape else { panic!("expected image") };
            let expected = rect(x, y, 24., 24.);
            assert_eq!(shadow, expected);
            assert_eq!(image.bounds, expected);
        }
        host::swap(&mut local);
    }

    #[test]
    fn a_leaving_picture_that_its_row_places_is_not_moved_again() {
        let (mut motion, mut sample) = (None, None);
        super::super::tests::page_tests::leaving_row(10, false, |snapshot| {
            let exits = &snapshot.display.drawing().unwrap().exits;
            for source in &exits.sources {
                let part = source.slides.clone().find(|&part| exits.slides.at(part, 1., 1.5).by == [5., 0.]);
                motion = part.map(|part| (exits.slides.clone(), part)).or(motion.take());
            }
            sample = exits.samples.first().copied();
        });
        let ((motion, part), sample) = (motion.unwrap(), sample.unwrap());
        assert!(sample.geometry.is_some());
        let image = |bounds| {
            let data = std::sync::Arc::new(gpui::RenderImage::from_frames(std::iter::empty()));
            Shape::Image(crate::desktop::media::Draw::fitted(bounds, Default::default(), data))
        };
        let shown = replay(image, [[0.; 2]; 2], |source, shown| {
            source.id = sample.id;
            source.slides = vec![(0..1, Slide { motion, part, since: 1., grows: true })];
            *shown = sample;
        });
        let [Item { shape: Shape::Image(image), .. }] = &shown.items[..] else { panic!("expected only the picture") };
        assert_eq!(image.bounds.origin.x, gpui::px(5.));
    }

    fn replay_quad(old: f64, new: f64, scale: f64) -> gpui::Pixels {
        let shift = |x| loom_render::clip::scroll_shift(loom_render::geometry::Affine::IDENTITY, [x, 0.], scale);
        let quad = |bounds| Shape::Quad(bounds, Default::default(), super::super::super::Fill::Solid(gpui::black()), Default::default(), Default::default());
        let shown = replay(quad, [shift(old), shift(new)], |_, sample| sample.pose.offset.x = old - new);
        let [Item { shape: Shape::Quad(bounds, ..), .. }] = &shown.items[..] else { panic!("expected only the quad") };
        bounds.origin.x
    }

    fn replay(
        shape: impl FnOnce(gpui::Bounds<gpui::Pixels>) -> Shape,
        snaps: [[f64; 2]; 2],
        edit: impl FnOnce(&mut Source, &mut loom_render::drawing::ExitSample),
    ) -> Rc<Recorded> {
        use super::super::super as host;
        use super::super::{DisplayList, Stage, rect};
        use loom_render::drawing::{ExitSample, Scene as DrawingScene};
        let bounds = gpui::Bounds {
            origin: gpui::point(gpui::px(0.), gpui::px(0.)),
            size: gpui::size(gpui::px(24.), gpui::px(24.)),
        };
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 64., 64.), 1.);
        let shape = shape(bounds);
        host::stage(|s| {
            s.frame.items.push(Item { clip: bounds, curve: Default::default(), shape });
        });
        let recorded = host::end().frame.clone().unwrap();
        let pic_frame = Frame { x: 0., y: 0., width: 24., height: 24. };
        let mut source = Source {
            wholes: Vec::new(),
            waves: Vec::new(),
            scroll_snap: snaps[0],
            lenses: Vec::new(),
            joined: Vec::new(),
            alpha: 1.,
            id: 42,
            stops: Vec::new(),
            items: 0..1,
            drops: Default::default(),
            arrivals: Vec::new(),
            shadow_alphas: Default::default(),
            scales: Vec::new(),
            fades: Vec::new(),
            colors: Vec::new(),
            matched: Vec::new(),
            slides: Vec::new(),
            saved: None,
            entered: None,
        };
        let mut scene = DrawingScene::default();
        let mut sample = ExitSample {
            id: 42,
            scope: Some(0),
            host: None,
            before: None,
            sinks: false,
            frame: pic_frame,
            anchor: [0.5; 2],
            pose: loom_render::motion::element_transition::Pose {
                offset: loom_render::motion::Point { x: 0., y: 0. },
                scale: 1.,
                opacity: 0.5,
                blur_radius: 0.,
                blur_own: 0.,
            },
            zoom: None,
            geometry: None,
            time: 0.05,
        };
        edit(&mut source, &mut sample);
        let groups = Groups { previous: vec![(source, recorded)] };
        scene.exits.samples.push(sample);
        host::begin(rect(0., 0., 64., 64.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        batch.scroll_snap = snaps[1];
        groups.draw(&scene, &mut batch, false, None, None, |_| true).unwrap();
        let built = host::end();
        host::swap(&mut local);
        built.frame.clone().unwrap()
    }
}
