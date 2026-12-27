#[path = "desktop_highlights.rs"]
mod desktop_highlights;
#[path = "desktop_measure.rs"]
mod desktop_measure;
pub use desktop_measure::DesktopMeasurer;
#[path = "desktop_quotes.rs"]
mod desktop_quotes;
#[path = "desktop_counter.rs"]
mod desktop_counter;
#[path = "desktop_letters.rs"]
mod desktop_letters;
#[path = "desktop_roll.rs"]
mod desktop_roll;
#[path = "desktop_morph.rs"]
mod desktop_morph;
#[path = "desktop_range.rs"]
mod desktop_range;
#[path = "desktop_rows.rs"]
mod desktop_rows;
#[path = "desktop_text.rs"]
mod desktop_text;
#[path = "desktop_text_cache.rs"]
mod desktop_text_cache;
#[path = "desktop_protection.rs"]
mod protection;
use crate::desktop::window::loom_host_active;
use super::{Error, Presenter, Revision, Scene, Surface, TableRange, resources};
use loom_render::{
    bindings::{HostedRevisions, PageResources, PageScene, Prepared},
    page_paint::PagePaint,
    page_text::TextRequest,
    runtime::{HostedPage, Snapshot, packed},
    text::Value,
};

#[path = "desktop_scenes.rs"]
mod desktop_scenes;
#[path = "desktop_tokens.rs"]
mod desktop_tokens;
#[path = "desktop_steps.rs"]
mod desktop_steps;

#[derive(Default)]
pub struct NativePage {
    scenes: desktop_scenes::DesktopScenes,
    reported: std::collections::HashSet<String>,
    paragraphs: resources::Paragraphs,
    empty_secret_host: bool,
    unprotected: Option<(u64, u64)>,
    guarded: bool,
    public: Option<loom_render::runtime::Display>,
    resources: PageResources,
    blocks: Vec<resources::ShapedText>,
    text_cache: desktop_text_cache::PreparedTextCache,
    palette: Option<(u64, loom_render::runtime::Theme)>,
    labels: desktop_morph::Labels,
    letters: desktop_letters::Letters,
    rolls: desktop_roll::Rolls,
    counters: desktop_counter::Counters,
    pictures: resources::NamedPictures,
    players: resources::MediaPlayers,
    slots: Vec<(u32, super::Picture)>,
    exits: loom_render::hosted_exit::Exits,
}

fn face<'a>(request: &TextRequest<'a>) -> Result<resources::Face<'a>, Error> {
    let font = request.font;
    let (size, weight) = font
        .style
        .and_then(desktop_text::style)
        .unwrap_or((13., 400.));
    let family = match font.design {
        Some("rounded") if cfg!(target_os = "macos") => ".AppleSystemUIFontRounded",
        Some("serif") if cfg!(target_os = "macos") => ".AppleSystemUIFontSerif",
        Some("serif") if cfg!(target_os = "windows") => "Georgia",
        Some("serif") => "DejaVu Serif",
        Some("monospaced") => desktop_text::monospaced(),
        _ if font.monospaced == Some(true) => desktop_text::monospaced(),
        _ => ".SystemUIFont",
    };
    let mut flags = desktop_text::feature_flags(request)?;
    for p in request.properties.iter().filter(|p| p.action.is_none()) {
        if matches!(p.key, 54 | 55) && request.values.truth(p.value).map_err(|_| Error::Index)? {
            flags |= if p.key == 54 { 4 } else { 2 };
        }
    }
    if font.digits || (font.monospaced != Some(true) && desktop_counter::is_on(request)?) {
        flags |= 8;
    }
    Ok(resources::Face {
        family,
        size: font.size.unwrap_or(f64::from(size)).clamp(1., 200.) as f32,
        weight: font
            .weight
            .map_or(weight, |w| desktop_text::weight(w).unwrap_or(400.)),
        flags,
        color: packed(request.color, 1.),
    })
}

impl NativePage {
    fn report_slot(reported: &mut std::collections::HashSet<String>, name: &str) {
        let message = format!("hosted slot {name}");
        if reported.insert(message.clone()) {
            eprintln!("missing {message}");
        }
    }

    fn prepare_slots(
        slots: &mut Vec<(u32, super::Picture)>,
        exits: &mut loom_render::hosted_exit::Exits,
        leaving: &mut Vec<(bool, super::Picture)>,
        leaving_before: &mut Vec<(u32, super::Picture)>,
        pictures: &mut resources::NamedPictures,
        players: &mut resources::MediaPlayers,
        snapshot: &Snapshot<'_, '_>,
        mut missing: impl FnMut(&str) -> Result<(), String>,
        bound: impl Fn(&str) -> bool,
    ) -> Result<(), String> {
        use loom_render::{geometry::Affine, placement::Placement, runtime::Size};
        slots.clear();
        leaving.clear();
        leaving_before.clear();
        pictures.begin_slots();
        let is_active = pictures.proof_appearance.is_some() || loom_host_active();
        players.begin(snapshot.seconds, is_active, snapshot.session.instances().iter().map(|i| i.identity.0));
        exits.begin(snapshot).map_err(|e| format!("hosted exits: {e:?}"))?;
        let paint = PagePaint::new(snapshot.session);
        let scale = snapshot.layout.layout.scale;
        let places = paint
            .presented_media_places(snapshot.layout, snapshot.display)
            .map_err(|e| format!("hosted slot: {e:?}"))?;
        let mut order: Vec<(u32, u64)> = Vec::new();
        if (!places.is_empty() || exits.has_active())
            && let Some(drawing) = snapshot.display.drawing()
        {
            let instances = snapshot.session.instances();
            let mut seen = std::collections::HashSet::new();
            for cmd in &drawing.commands {
                if let Some(inst) = instances.get(cmd.instance as usize)
                    && seen.insert(inst.identity.0)
                {
                    order.push((cmd.instance, inst.identity.0));
                }
            }
        }
        for media in places {
            let (layer, slot) = (media.layer, media.slot);
            let (frame, requested) = PagePaint::media_geometry(snapshot.layout, &layer)
                .map_err(|e| format!("hosted size: {e:?}"))?;
            if slot.source.is_empty()
                || bound(&slot.source)
                || frame.width == 0.
                || frame.height == 0.
            {
                continue;
            }
            let mode = if slot.mode.is_empty() {
                "fill"
            } else {
                &slot.mode
            };
            let style = snapshot.layout.paint(layer.element);
            let current = packed(snapshot.layout.theme.color(style.foreground, "text"), 1.);
            let index = layer.instance as usize;
            let followers: Vec<u64> = order
                .iter()
                .position(|&(inst, _)| inst == layer.instance)
                .map(|at| order[at + 1..].iter().take(512).map(|&(_, id)| id).collect())
                .unwrap_or_default();
            let element = snapshot.session.instances().get(index).map_or(0, |i| i.identity.0);
            let mut remember = |picture| {
                if let Some((departure, owner_parent)) = snapshot.layout.media_departure(index) {
                    let saved = loom_render::hosted_exit::MediaFrame {
                        element,
                        source: slot.source.to_string(),
                        mode: mode.to_string(),
                        current,
                        width: requested.width,
                        height: requested.height,
                        picture,
                        sinks: departure.sinks,
                        followers: followers.clone(),
                        owner_parent,
                    };
                    exits.remember(departure, saved).map_err(|e| format!("hosted exits: {e:?}"))?;
                }
                Ok::<_, String>(())
            };
            let image = pictures.slot(
                &slot.source,
                mode,
                requested.width,
                requested.height,
                scale,
                snapshot.seconds,
                current,
            );
            if image.id == 0 {
                remember(None)?;
                missing(&slot.source)?;
                continue;
            }
            let time = players.time(element, &slot.source, image.id);
            let placement = Placement::parse(mode).unwrap_or(Placement::Fit);
            let mut picture = None;
            let mut count = 0;
            let mut shape = paint
                .corners(snapshot.layout, &layer)
                .map_err(|e| format!("hosted corners: {e:?}"))?;
            let tinted = slot.source.split(':').skip(2).any(|flag| flag == "tint");
            let tint = style.tint.shown()
                .or_else(|| style.foreground.shown().filter(|_| tinted))
                .map(|ink| packed(snapshot.layout.theme.rgba(ink), 1.))
                .or_else(|| image.template.then_some(current))
                .or_else(|| image.has_tint.then_some(image.fallback_tint));
            placement
                .parts(
                    Size {
                        width: image.width,
                        height: image.height,
                    },
                    frame,
                    Affine::IDENTITY,
                    scale,
                    None,
                    |clip, rect| {
                        count += 1;
                        shape.frame = clip;
                        picture = Some(super::Picture {
                            handle: image.id,
                            time,
                            shape,
                            image: rect,
                            tint,
                            opacity: 1.,
                            grows: 0.,
                        });
                    },
                )
                .map_err(|e| format!("hosted placement: {e:?}"))?;
            if count != 1 {
                return Err(format!("hosted placement {}", slot.source));
            }
            if let Some(picture) = picture {
                let mut departing = picture;
                if media.transform != Affine::IDENTITY && media.transform.straight() {
                    departing = departing.transformed(media.transform);
                }
                departing.opacity *= media.opacity as f32;
                remember(Some(departing))?;
                slots.push((layer.instance, picture));
            }
        }
        exits.sample(|saved, picture| {
            let image = pictures.slot(
                &saved.source, &saved.mode, saved.width, saved.height, scale, snapshot.seconds, saved.current,
            );
            if image.id == 0 {
                return missing(&saved.source);
            }
            let Some(mut picture) = picture else { return Ok(()) };
            picture.handle = image.id;
            picture.time = players.time(saved.element, &saved.source, image.id);
            if !saved.sinks
                && let Some(&(before, _)) = order.iter().find(|&&(_, id)| saved.followers.contains(&id))
            {
                leaving_before.push((before, picture));
            } else {
                leaving.push((saved.sinks, picture));
            }
            Ok(())
        })?;
        slots.sort_unstable_by_key(|p| p.0);
        Ok(())
    }

    fn prepare(
        &mut self,
        snapshot: &Snapshot<'_, '_>,
        bound: impl Fn(&str) -> bool,
    ) -> Result<(), Error> {
        self.prepare_resources(snapshot, false)
            .map_err(|(_, error)| error)?;
        if self.public.is_some() {
            self.exits = Default::default();
        }
        let visible = protection::snapshot(snapshot, self.public.as_ref());
        Self::prepare_slots(&mut self.slots, &mut self.exits, &mut self.resources.departing_pictures, &mut self.resources.departing_before, &mut self.pictures, &mut self.players, &visible, |_| Ok(()), bound)
            .map_err(|_| Error::Resource)
    }

    pub fn proof_scene<'a>(
        &'a mut self,
        snapshot: &Snapshot<'a, '_>,
    ) -> Result<PageScene<'a>, String> {
        self.proof_scene_with_slots(snapshot, |name| Err(format!("hosted slot {name}")))
    }

    pub fn proof_scene_with_slots<'a>(
        &'a mut self,
        snapshot: &Snapshot<'a, '_>,
        missing: impl FnMut(&str) -> Result<(), String>,
    ) -> Result<PageScene<'a>, String> {
        self.prepare_resources(snapshot, true)
            .map_err(|(kind, error)| format!("{kind}: {error:?}"))?;
        if self.public.is_some() {
            return Err("protected capture".into());
        }
        Self::prepare_slots(&mut self.slots, &mut self.exits, &mut self.resources.departing_pictures, &mut self.resources.departing_before, &mut self.pictures, &mut self.players, snapshot, missing, |_| false)?;
        Ok(self.resources.scene(
            snapshot,
            Prepared {
                hosted_pictures: &self.slots,
                ..Default::default()
            },
        ).with_scene_generation(self.scenes.generation()))
    }

    fn prepare_resources(
        &mut self,
        snapshot: &Snapshot<'_, '_>,
        strict: bool,
    ) -> Result<(), (String, Error)> {
        if self.empty_secret_host != strict {
            *self = Self {
                empty_secret_host: strict,
                ..Self::default()
            };
        }
        self.pictures.proof_appearance = strict.then_some(snapshot.layout.theme.dark);
        if self.resources.text.revision() != Some(snapshot.into()) {
            let session_key = (snapshot.session_id, snapshot.session.revision());
            if self.unprotected == Some(session_key) {
                if !snapshot.display.is_complete() {
                    return Err(("capture protection".into(), Error::Limit));
                }
                self.public = None;
                self.guarded = false;
            } else {
                let protection = protection::inspect(snapshot, self.empty_secret_host)
                    .map_err(|e| ("capture protection".into(), e))?;
                self.unprotected = (protection.public.is_none() && !protection.watched).then_some(session_key);
                self.public = protection.public;
                self.guarded = protection.guarded;
            }
            if self.public.is_some() {
                if strict {
                    return Err(("protected capture".into(), Error::Resource));
                }
                if self.reported.insert("protected content".into()) {
                    eprintln!("omitted protected desktop content");
                }
            }
            let visible = protection::snapshot(snapshot, self.public.as_ref());
            let snapshot = &visible;
            self.pictures
                .prepare(&mut self.resources.images, snapshot)
                .map_err(|e| ("picture placement".into(), e))?;
            self.blocks.clear();
            let env = desktop_text_cache::Environment {
                session: snapshot.session_id,
                resources: snapshot.resources,
                scale: snapshot.layout.layout.scale.to_bits(),
                theme: snapshot.layout.theme.generation(),
                dark: snapshot.layout.theme.dark,
            };
            self.text_cache.begin(env);
            self.labels.begin(env);
            self.letters.begin();
            self.rolls.begin(snapshot.session_id);
            self.counters.begin(snapshot.session_id);
            desktop_steps::prepare(&mut self.resources.steps, &mut self.blocks, &mut self.paragraphs, snapshot).map_err(|e| ("step labels".into(), e))?;
            let theme_gen = snapshot.layout.theme.generation();
            if self.palette.as_ref().is_none_or(|(known, _)| *known != theme_gen) {
                self.palette = None;
            }
            let palette_slot = &mut self.palette;
            let mut resource = None;

            let mut caches = (&mut self.text_cache, &mut self.labels);
            let prepared = self.resources
                .text
                .prepare_layers_cached(
                    snapshot,
                    &mut caches,
                    |(text_cache, labels), layer, fast_key, output| {
                        if snapshot.layout.text_path(layer.element).is_some() || snapshot.layout.text_roll(layer.element).is_some() {
                            return Ok(false);
                        }
                        if text_cache.reuse_fast(fast_key, output)? {
                            return Ok(true);
                        }
                        labels.reuse_tick(
                            layer.frame,
                            fast_key,
                            snapshot.layout.text_morph(fast_key.element),
                            output,
                        )
                    },
                    |(text_cache, _), key, output| Ok(snapshot.layout.text_path(key.fast.element).is_none() && snapshot.layout.text_roll(key.fast.element).is_none() && text_cache.reuse(key, output)?),
                    |(text_cache, labels), layer, field_lines, mut request, cache_key, output| {
                    if snapshot.layout.layout.tree.n(layer.element).kind == loom_render::Kind::TokenField {
                        desktop_tokens::prepare(snapshot, layer, &mut request, output, &mut self.blocks, &mut self.paragraphs, |batch| self.pictures.prepare(batch, snapshot))?;
                    }
                    let search = loom_render::search_field::SearchField::read(snapshot, layer, &request)?;
                    let blocks_before = self.blocks.len();
                    let mut used_inline = false;
                    let (_, palette) = palette_slot
                        .get_or_insert_with(|| (theme_gen, snapshot.layout.theme.clone()));
                    let ranged = field_lines.is_none() && desktop_range::is_on(&request);
                    match desktop_rows::shape(
                        &mut self.paragraphs,
                        &mut self.blocks,
                        &request,
                        output,
                        palette,
                        field_lines,
                        search.as_ref(),
                        snapshot.layout.layout.scale,
                        |batch| {
                            used_inline = true;
                            self.pictures.prepare(batch, snapshot)
                        },
                        |kind, name| {
                            let message = format!(
                                "{kind} {}",
                                name.chars()
                                    .filter(|c| !c.is_control())
                                    .take(128)
                                    .collect::<String>()
                            );
                            if strict {
                                resource = Some(message);
                                return Err(Error::Resource);
                            }
                            if self.reported.len() < 4096 && self.reported.insert(message.clone()) {
                                eprintln!("missing {message}");
                            }
                            Ok(())
                        },
                    ) {
                        Ok((block, _)) if field_lines.is_none() && !used_inline && output.written_backgrounds().is_empty()
                            && output.written_spoilers().is_empty() && output.written_quotes().is_empty()
                            && snapshot.layout.text_path(layer.element).is_some() =>
                        {
                            if let Some((spec, travelled)) = snapshot.layout.text_path(layer.element) {
                                let size = snapshot.layout.layout.tree.nodes.get(layer.element as usize).ok_or(Error::Index)?.frame;
                                let frame = loom_render::Frame { width: size.width, height: size.height, ..layer.frame };
                                self.letters.prepare(&mut self.paragraphs, &request, desktop_letters::Path { spec, travelled, frame }, &block, output)?;
                            }
                            self.blocks.push(block);
                        }
                        Ok((block, spans)) if field_lines.is_none() && !ranged && snapshot.layout.text_roll(layer.element).is_some() => {
                            if let Some(roll) = snapshot.layout.text_roll(layer.element) {
                                self.rolls.prepare(&request, roll, &spans, &block, output)?;
                            }
                            self.blocks.push(block);
                        }
                        Ok((block, _)) if field_lines.is_none() && !ranged && desktop_morph::Labels::tracked(&request) => {
                            let fast_key = (!used_inline && search.is_none())
                                .then(|| cache_key.map(|k| &k.fast))
                                .flatten();
                            labels.prepare(
                                &mut self.paragraphs,
                                &request,
                                layer.frame,
                                snapshot.layout.layout.tree.nodes.get(layer.element as usize).ok_or(Error::Index)?.frame,
                                snapshot.layout.text_morph(layer.element),
                                block,
                                fast_key,
                                output,
                            )?;
                        }
                        Ok((block, _)) if field_lines.is_none() && !ranged && desktop_counter::Counters::tracked(&request)? => {
                            self.counters.prepare(
                                &mut self.paragraphs,
                                &request,
                                layer.frame,
                                snapshot.layout.layout.tree.nodes.get(layer.element as usize).ok_or(Error::Index)?.frame,
                                snapshot.layout.counter_time(),
                                block,
                                output,
                            )?;
                        }
                        Ok((mut block, _)) => {
                            if ranged && !used_inline {
                                desktop_range::cut(&request, &mut block, output)?;
                            }
                            if let Some(cache_key) = cache_key
                                && !used_inline
                                && search.is_none()
                                && output.written_pictures().is_empty()
                            {
                                let headers = self.blocks.split_off(blocks_before);
                                if let Some((block, headers)) = text_cache.store(cache_key, output, block, headers) {
                                    self.blocks.extend(headers);
                                    self.blocks.push(block);
                                }
                            } else {
                                self.blocks.push(block);
                            }
                        }
                        Err(Error::Resource) if !strict => {
                            if self.reported.insert("text rows".into()) {
                                eprintln!("missing text rows in desktop page");
                            }
                        }
                        Err(error) => return Err(error),
                    }
                    Ok(())
                });
            self.text_cache.finish();
            self.labels.finish();
            self.counters.finish();
            self.rolls.finish();
            prepared.map_err(|e| (resource.unwrap_or_else(|| "text rows".into()), e))?;
        }
        let mut panel_resource = None;
        self.scenes
            .prepare(
                strict,
                snapshot,
                &mut self.pictures,
                &mut self.resources.scene_pictures,
                &mut self.resources.effects,
                &mut panel_resource,
            )
            .map_err(|e| (panel_resource.unwrap_or_else(|| "3D scene picture".into()), e))?;
        if strict && let Some(name) = self.pictures.missing.first() {
            return Err((format!("picture {name}"), Error::Resource));
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct DesktopPage {
    root: NativePage,
    children: Vec<(String, u64, NativePage)>,
    empty: Vec<String>,
    empty_used: usize,
    active_children: u64,
    used: usize,
    revisions: HostedRevisions,
    presenter: Presenter,
    pending: Option<Scene>,
    last: Option<(Surface, Revision)>,
}

impl DesktopPage {
    pub(crate) fn begin(&mut self) {
        self.pending = None;
        self.used = 0;
        self.empty_used = 0;
    }
    pub(crate) fn child(&mut self, name: &str, handle: u64) -> bool {
        if name.is_empty()
            || name.len() > 4096
            || self.used + self.empty_used >= 64
            || self.empty[..self.empty_used]
                .iter()
                .any(|slot| slot == name)
            || self.children[..self.used]
                .iter()
                .any(|c| c.0 == name || c.1 == handle)
        {
            return false;
        }
        if handle == 0 {
            if self.empty_used == self.empty.len() {
                self.empty.push(name.to_owned());
                self.last = None;
            } else if self.empty[self.empty_used] != name {
                self.empty[self.empty_used] = name.to_owned();
                self.last = None;
            }
            self.empty_used += 1;
            return true;
        }
        if self.used == self.children.len() {
            self.last = None;
            self.children
                .push((name.to_owned(), handle, NativePage::default()));
        } else if self.children[self.used].0 != name || self.children[self.used].1 != handle {
            self.last = None;
            self.children[self.used] = (name.to_owned(), handle, NativePage::default());
        }
        self.used += 1;
        true
    }

    pub(crate) fn draw(&mut self, handle: u64, surface: Surface) -> Result<(), Error> {
        if self.empty.len() != self.empty_used {
            self.last = None;
            self.empty.truncate(self.empty_used);
        }
        if self.children.len() != self.used {
            self.last = None;
            self.children.truncate(self.used);
        }
        self.pending = None;
        loom_bridge::with_page_snapshot(handle, |snapshot| {
            let stamp = (surface, Revision::from(&snapshot));
            if self.last == Some(stamp)
                && !self.root.scenes.refining()
                && self.root.players.waits(loom_host_active())
                && self.children.iter().enumerate().all(|(i, (_, id, page))| {
                    self.active_children & (1 << i) == 0
                        || (!page.scenes.refining()
                            && page.players.waits(loom_host_active())
                            && loom_bridge::with_page_snapshot(*id, |s| {
                                page.resources.text.revision() == Some((&s).into())
                            }) == Some(true))
                })
            {
                self.pending = self.presenter.scene.clone();
                return Ok(());
            }
            self.last = None;
            self.root.prepare(&snapshot, |name| {
                self.empty.iter().any(|s| s == name)
                    || self.children.iter().any(|(slot, _, _)| slot == name)
            })?;
            let snapshot = protection::snapshot(&snapshot, self.root.public.as_ref());
            let paint = PagePaint::new(snapshot.session);
            let mut slots = Vec::new();
            let mut active = 0_u64;
            for entry in paint.presented_media(snapshot.layout, snapshot.display) {
                let (layer, slot) = entry?;
                if let Some(index) = self.children.iter().position(|c| c.0 == slot.source) {
                    slots.push((layer.instance, index));
                    active |= 1 << index;
                } else if layer.opacity > 0.
                    && !slot.source.is_empty()
                    && self
                        .root
                        .slots
                        .binary_search_by_key(&layer.instance, |p| p.0)
                        .is_err()
                    && !self.empty.iter().any(|s| s == slot.source.as_ref())
                {
                    NativePage::report_slot(&mut self.root.reported, &slot.source);
                }
            }
            slots.sort_unstable();
            borrow_children(&mut self.children, &self.empty, active, &[], &mut |pages| {
                let mut hosts = Vec::with_capacity(slots.len());
                let mut stamps = Vec::with_capacity(slots.len());
                for &(instance, index) in &slots {
                    let ordinal = (active & ((1_u64 << index) - 1)).count_ones() as usize;
                    let (frame, stamp) = pages[ordinal];
                    hosts.push(HostedPage {
                        instance,
                        page: frame,
                    });
                    stamps.push((instance, stamp));
                }
                let scene = self
                    .root
                    .resources
                    .scene(
                        &snapshot,
                        Prepared {
                            hosted: &hosts,
                            hosted_pictures: &self.root.slots,
                            ..Default::default()
                        },
                    )
                    .with_scene_generation(self.root.scenes.generation())
                    .track_children(&mut self.revisions, &stamps)?;
                self.presenter
                    .update(surface, scene.revision(), scene.frame())?;
                self.active_children = active;
                self.last = Some(stamp);
                self.pending = self.presenter.scene.clone();
                Ok(())
            })
        })
        .ok_or(Error::Resource)?
    }

    pub(crate) fn place(
        &mut self,
        handle: u64,
        surface: Surface,
        x: f32,
        y: f32,
        background: u32,
    ) -> Result<(), Error> {
        if !x.is_finite() || !y.is_finite() {
            return Err(Error::Geometry);
        }
        self.draw(handle, surface)?;
        let scene = self.take().ok_or(Error::Resource)?;
        let by = gpui::point(gpui::px(x), gpui::px(y));
        super::stage(|stage| {
            if !stage.is_painting || stage.blend.is_some() {
                return Err(Error::Effect);
            }
            let outer = *stage.clips.last().ok_or(Error::Geometry)?;
            let before = stage.frame.items.len();
            let stops = stage.frame.stops.len();
            let specks = scene.frame.as_ref().map_or(0, |f| f.specks);
            if before + scene.items().len() + usize::from(background & 255 != 0)
                > super::super::MAX_ITEMS
                || stage.frame.specks + specks > super::super::MAX_ITEMS
            {
                return Err(Error::Limit);
            }
            if background & 255 != 0 {
                let bounds = super::rect(x, y, surface.width, surface.height);
                stage.frame.items.push(super::Item {
                    clip: outer.intersect(&bounds),
                    shape: super::Shape::Quad(
                        bounds,
                        Default::default(),
                        super::Fill::Solid(super::rgba(background).into()),
                        Default::default(),
                        Default::default(),
                    ),
                    curve: gpui::CornerCurve::Circular,
                });
            }
            for item in scene.items() {
                let clip = (item.clip + by).intersect(&outer);
                let shape = match &item.shape {
                    super::Shape::Specks(items) => Some(super::Shape::Specks(
                        items
                            .iter()
                            .map(|s| super::LoomSpeck {
                                x: s.x + x,
                                y: s.y + y,
                                ..*s
                            })
                            .collect(),
                    )),
                    super::Shape::Group(..) => None,
                    shape => super::super::replay::moved(shape, by, |at, len| {
                        let next = stage.frame.stops.len() as u32;
                        stage.frame.stops.extend_from_slice(
                            &scene.stops()[at as usize..at as usize + len as usize],
                        );
                        next
                    }),
                };
                let Some(shape) = shape else {
                    stage.frame.items.truncate(before);
                    stage.frame.stops.truncate(stops);
                    return Err(Error::Effect);
                };
                stage.frame.items.push(super::Item {
                    clip,
                    shape,
                    curve: item.curve,
                });
            }
            stage.frame.specks += specks;
            stage.frame.page_text.push(self.presenter.blocks.clone());
            Ok(())
        })
    }

    pub(crate) fn plays(&self) -> bool {
        self.root.players.moves()
            || self.children.iter().enumerate().any(|(i, (_, _, page))| self.active_children & (1 << i) != 0 && page.players.moves())
    }

    pub(crate) fn is_guarded(&self) -> bool {
        self.root.guarded
            || self
                .children
                .iter()
                .enumerate()
                .any(|(i, (_, _, page))| self.active_children & (1 << i) != 0 && page.guarded)
    }

    pub(crate) fn take(&mut self) -> Option<Scene> {
        self.pending.take()
    }
}

type ChildFrame<'a> = (loom_render::runtime::RuntimeFrame<'a>, Revision);

fn borrow_children(
    children: &mut [(String, u64, NativePage)],
    empty: &[String],
    active: u64,
    previous: &[ChildFrame<'_>],
    draw: &mut dyn FnMut(&[ChildFrame<'_>]) -> Result<(), Error>,
) -> Result<(), Error> {
    let Some(((_, handle, page), rest)) = children.split_first_mut() else {
        return draw(previous);
    };
    if active & 1 == 0 {
        return borrow_children(rest, empty, active >> 1, previous, draw);
    }
    loom_bridge::with_page_snapshot(*handle, |snapshot| {
        page.prepare(&snapshot, |name| empty.iter().any(|s| s == name))?;
        let snapshot = protection::snapshot(&snapshot, page.public.as_ref());
        let paint = PagePaint::new(snapshot.session);
        for entry in paint.presented_media(snapshot.layout, snapshot.display) {
            let (layer, slot) = entry?;
            if !slot.source.is_empty()
                && page
                    .slots
                    .binary_search_by_key(&layer.instance, |p| p.0)
                    .is_err()
                && !empty.iter().any(|s| s == slot.source.as_ref())
            {
                NativePage::report_slot(&mut page.reported, &slot.source);
            }
        }
        let scene: PageScene<'_> = page.resources.scene(
            &snapshot,
            Prepared {
                hosted_pictures: &page.slots,
                ..Default::default()
            },
        ).with_scene_generation(page.scenes.generation());
        let mut frames = Vec::with_capacity(previous.len() + 1);
        frames.extend_from_slice(previous);
        frames.push((scene.frame(), scene.revision()));
        borrow_children(rest, empty, active >> 1, &frames, draw)
    })
    .ok_or(Error::Resource)?
}
