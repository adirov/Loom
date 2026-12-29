#[path = "desktop_highlights.rs"]
mod desktop_highlights;
#[path = "desktop_measure.rs"]
mod desktop_measure;
pub use desktop_measure::DesktopMeasurer;
#[path = "desktop_queries.rs"]
mod desktop_queries;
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
#[path = "desktop_edit_menu.rs"]
mod desktop_edit_menu;
#[path = "desktop_tooltip.rs"]
mod desktop_tooltip;
#[path = "desktop_protection.rs"]
mod protection;
use crate::desktop::window::loom_host_active;
use super::{Error, Presenter, Revision, Scene, Surface, TableRange, desktop_field, faded, resources};
use loom_render::{Frame, clip::RoundedRect, geometry::Edges,
    bindings::{HostedRevisions, PageResources, PageScene, Prepared},
    edit_menu::EditOffer,
    page_paint::PagePaint,
    page_text::{TextRequest, field_speech::FieldSpeech},
    planes::{self, Runs},
    runtime::{HostedPage, Op, Page, Point, Snapshot, packed},
};

#[path = "desktop_scenes.rs"]
mod desktop_scenes;
pub(crate) use desktop_scenes::plan_atlas;
#[path = "desktop_tokens.rs"]
mod desktop_tokens;
#[path = "desktop_steps.rs"]
mod desktop_steps;

use loom_render::recovery::{Change, Failures, Scope};
use crate::desktop::window::log_page_failure;

#[derive(Default)]
pub struct NativePage {
    presentation: Option<Presentation>,
    projections: Vec<Projection>,
    background: u32,
    media_only: bool,
    background_changes: u64,
    revisions: HostedRevisions,
    scenes: desktop_scenes::DesktopScenes,
    reported: Failures,
    paragraphs: resources::Paragraphs,
    media: Vec<desktop_text::InlineMedia>,
    media_changes: u64,
    empty_secret_host: bool,
    redacting: bool,
    shielded: bool,
    attached: std::collections::HashSet<u64>,
    coverage: protection::Coverage,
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
    tokens: desktop_tokens::Fields,
    counters: desktop_counter::Counters,
    tooltip: desktop_tooltip::Tooltip,
    edit_menus: desktop_edit_menu::EditMenus,
    pictures: resources::NamedPictures,
    players: resources::MediaPlayers,
    slots: Vec<(u32, super::Picture)>,
    slot_samplings: Vec<(u32, loom_render::sampling::Sampling)>,
    exits: loom_render::hosted_exit::Exits,
    prepared: Option<(u64, u64, desktop_text_cache::Environment)>,
}

fn face(request: &TextRequest<'_>) -> Result<resources::Face<'static>, Error> {
    let font = request.font;
    let weight = font.weight.map(|name| desktop_text::weight(name).unwrap_or(400.));
    let (size, weight) = match (font.size, weight) {
        (Some(size), Some(weight)) => (size, weight),
        (size, weight) => {
            let base = font.style.and_then(desktop_text::style)
                .or_else(|| desktop_text::style("body"))
                .unwrap_or((13., 400.));
            (size.unwrap_or(f64::from(base.0)), weight.unwrap_or(base.1))
        }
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
        family: desktop_text::family(desktop_text::design(&font), weight),
        size: size.clamp(1., 200.) as f32,
        weight,
        flags,
        color: packed(request.color, 1.),
    })
}

pub(super) fn family(weight: f32) -> &'static str {
    desktop_text::family(None, weight)
}

impl NativePage {
    fn set_attached(&mut self, ready: &std::collections::HashSet<u64>) -> bool {
        if self.attached == *ready { return false; }
        self.attached.clone_from(ready);
        self.pictures.attachments_changed();
        true
    }

    fn omit(reported: &mut Failures, snapshot: &Snapshot<'_, '_>, element: u32, reason: &'static str) {
        reported.note(snapshot.layout.identity(element).0, Scope::Item, reason, log_page_failure);
    }

    fn hide_child(reported: &mut Failures, snapshot: &Snapshot<'_, '_>, instance: u32, error: Error) {
        let id = snapshot.session.instances().get(instance as usize).map_or(0, |item| item.identity.0);
        reported.note(id, Scope::Group, super::failure_reason(error), log_page_failure);
    }

    fn prepare_slots(
        slots: &mut Vec<(u32, super::Picture)>,
        slot_samplings: &mut Vec<(u32, loom_render::sampling::Sampling)>,
        exits: &mut loom_render::hosted_exit::Exits,
        leaving: &mut Vec<super::Picture>,
        leaving_before: &mut Vec<(u32, super::Picture)>,
        pictures: &mut resources::NamedPictures,
        players: &mut resources::MediaPlayers,
        snapshot: &Snapshot<'_, '_>,
        mut missing: impl FnMut(&str) -> Result<(), String>,
        bound: impl Fn(&str, u64) -> bool,
    ) -> Result<(), String> {
        use loom_render::{geometry::Affine, placement::Placement, runtime::Size};
        slots.clear();
        slot_samplings.clear();
        leaving.clear();
        leaving_before.clear();
        pictures.begin_slots();
        exits.begin(snapshot).map_err(|e| format!("hosted exits: {e:?}"))?;
        let paint = PagePaint::new(snapshot.session);
        let scale = snapshot.layout.layout.scale;
        for saved in exits.playing() {
            let Some(picture) = &mut saved.picture else {
                missing(&saved.source)?;
                continue;
            };
            let image = pictures.slot(&saved.source, &saved.mode, saved.width, saved.height, scale, snapshot.seconds, saved.current);
            if image.id != 0 {
                picture.handle = image.id;
                picture.time = players.time(saved.element, 0, &saved.source, image.id, false);
            }
        }
        let places = paint
            .media_places(snapshot.layout, snapshot.display, true)
            .map_err(|e| format!("hosted slot: {e:?}"))?;
        let mut order: Vec<(u32, u64)> = Vec::new();
        if exits.has_active() {
            order.extend(loom_render::hosted_exit::painted(snapshot));
        }
        for media in places {
            let (layer, slot) = (media.layer, media.slot);
            let (frame, requested) = PagePaint::media_geometry(snapshot.layout, &layer)
                .map_err(|e| format!("hosted size: {e:?}"))?;
            if slot.source.is_empty()
                || snapshot.display.drawing().is_some_and(|s| !s.presents(snapshot.layout, layer.element))
                || bound(&slot.source, snapshot.layout.identity(layer.element).0)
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
            let element = snapshot.session.instances().get(index).map_or(0, |i| i.identity.0);
            let mut hidden = false;
            let mut remember = |picture| {
                if !slot.source.starts_with("frames:")
                    && let Some((departure, owner_parent)) = snapshot.layout.media_departure(index)
                {
                    let saved = loom_render::hosted_exit::MediaFrame {
                        element,
                        source: slot.source.to_string(),
                        mode: mode.to_string(),
                        current,
                        width: requested.width,
                        height: requested.height,
                        picture,
                        followers: Vec::new(),
                        owner_parent,
                    };
                    let animated = ["lottie:", "sticker:", "emoji:"].iter().any(|p| saved.source.starts_with(p));
                    if (animated || saved.picture.is_none())
                        && let Some(scene) = snapshot.display.drawing()
                        && let Some(at) = scene.commands.iter().position(|command| command.instance == layer.instance)
                    {
                        for source in &scene.exits.sources {
                            if source.id != element && (source.start..source.end).contains(&at) {
                                hidden |= exits.remember_source(source, &saved);
                                if source.id == departure.owner.0 && saved.picture.is_none() {
                                    return Ok(());
                                }
                            }
                        }
                    }
                    exits.remember(departure, saved).map_err(|e| format!("hosted exits: {e:?}"))?;
                    exits.remember_order(snapshot);
                }
                Ok::<_, String>(())
            };
            let emits = snapshot
                .session
                .instances()
                .get(index)
                .and_then(|item| item.properties.slice(snapshot.session.properties()))
                .is_some_and(|props| props.iter().any(|p| p.key == 36 && p.action.is_some()));
            let keyed = slot.source.starts_with("frames:");
            let image = if keyed {
                let pixels = |side: f64| (side * f64::from(scale)).round().max(1.) as u32;
                players.frame_picture(element, layer.instance, &slot.source, [pixels(requested.width), pixels(requested.height)], emits)
            } else {
                pictures.slot(&slot.source, mode, requested.width, requested.height, scale, snapshot.seconds, current)
            };
            use crate::desktop::media::named_pictures::PictureState;
            if image.state() != PictureState::Ready && image.placeholder().is_none() {
                remember(None)?;
                if !hidden && !media.held && !keyed {
                    missing(&slot.source)?;
                }
                continue;
            }
            let time = if keyed || media.held || image.id == 0 {
                0.
            } else {
                players.time(element, layer.instance, &slot.source, image.id, emits)
            };
            let placement = Placement::parse(mode).unwrap_or(Placement::Fit);
            let mut picture = None;
            let mut count = 0;
            let mut shape = paint
                .corners(snapshot.layout, &layer)
                .map_err(|e| format!("hosted corners: {e:?}"))?;
            let tinted = loom_render::motion::MediaSource::read(&slot.source)
                .is_some_and(|source| source.has("tint"));
            let tint = image.placeholder().or_else(|| style.tint.shown()
                .or_else(|| style.foreground.shown().filter(|_| tinted))
                .map(|ink| packed(snapshot.layout.theme.rgba(ink), 1.))
                .or_else(|| image.template.then_some(current))
                .or_else(|| image.has_tint.then_some(image.fallback_tint))
                .filter(|_| !image.is_inked()));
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
                let sampling = paint
                    .sampling(&layer)
                    .map_err(|e| format!("hosted sampling: {e:?}"))?;
                if sampling != loom_render::sampling::Sampling::Linear {
                    slot_samplings.push((layer.instance, sampling));
                }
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
            picture.time = players.time(saved.element, 0, &saved.source, image.id, false);
            if let Some(&(before, ..)) = order.iter().find(|&&(_, id)| saved.followers.contains(&id))
            {
                leaving_before.push((before, picture));
            } else {
                leaving.push(picture);
            }
            Ok(())
        })?;
        slots.sort_unstable_by_key(|p| p.0);
        slot_samplings.sort_unstable_by_key(|s| s.0);
        Ok(())
    }

    fn play_effects(players: &mut resources::MediaPlayers, drawn: &mut Vec<super::Picture>, snapshot: &Snapshot<'_, '_>) {
        let scale = f64::from(snapshot.layout.layout.scale);
        for effect in snapshot.effects {
            let pixels = |side: f64| (side * scale).round().clamp(1., 8192.) as u32;
            let (image, has_ended, has_failed) = players.effect_picture(effect.number, &effect.name, [pixels(effect.plan.frame.width), pixels(effect.plan.frame.height)]);
            if has_ended || has_failed {
                loom_bridge::effect_seen(effect.number, has_ended, has_failed);
            }
            let frame = effect.frame_at(snapshot.seconds);
            let picture = super::Picture { handle: image.id, time: 0., shape: super::BoxShape { frame, radii: [0.; 4], smooth: false }, image: frame, tint: None, opacity: 1., grows: 0. };
            if image.id != 0 && picture.valid() {
                drawn.push(picture);
            }
        }
    }

    fn play_reels(
        mounted: &[desktop_text::InlineMedia],
        players: &mut resources::MediaPlayers,
        text: &mut loom_render::page_text::PageText,
        snapshot: &Snapshot<'_, '_>,
    ) {
        let scale = snapshot.layout.layout.scale;
        if mounted.iter().all(|media| media.reels().1.is_empty()) {
            players.finish_frames();
            return;
        }
        let mut places = std::collections::HashMap::<u64, Vec<(loom_render::geometry::Affine, loom_render::Frame)>>::new();
        if let Some(drawing) = snapshot.display.drawing() {
            let window = loom_render::Frame { x: 0., y: 0., width: snapshot.viewport.width, height: snapshot.viewport.height };
            let painted = PagePaint::new(snapshot.session).visit_texts(snapshot.layout, drawing, |layer, transform, opacity| {
                if opacity > 0. {
                    places.entry(snapshot.layout.identity(layer.element).0).or_default().push((transform, window));
                }
            });
            if painted.is_err() {
                places.clear();
            }
        } else {
            for layer in snapshot.display.layers.iter().filter(|layer| layer.opacity > 0.) {
                places.entry(snapshot.layout.identity(layer.element).0).or_default().push((loom_render::geometry::Affine::IDENTITY, layer.clip));
            }
        }
        let mut counts = std::collections::HashMap::<u64, u64>::new();
        for media in mounted {
            let (identity, reels) = media.reels();
            for reel in reels {
                let count = counts.entry(identity).or_default();
                *count += 1;
                let visible = places.get(&identity).is_some_and(|places| places.iter().any(|&(transform, clip)| {
                    let [x, y] = <[f64; 2]>::from(transform.apply(reel.frame.x, reel.frame.y));
                    x < clip.x + clip.width && x + reel.frame.width > clip.x && y < clip.y + clip.height && y + reel.frame.height > clip.y
                }));
                let mut handle = 0;
                let mut tint = None;
                if visible {
                    let element = identity.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ *count;
                    let pixels = |side: f64| (side * f64::from(scale)).round().max(1.) as u32;
                    let image = players.frame_picture(element, 0, &reel.name, [pixels(reel.frame.width), pixels(reel.frame.height)], false);
                    handle = image.id;
                    let tinted = loom_render::motion::MediaSource::read(&reel.name).is_some_and(|source| source.has("tint"));
                    tint = (image.id != 0 && tinted && !image.is_inked()).then_some(reel.ink);
                }
                text.set_attachment(reel.at, handle, tint);
            }
        }
        players.finish_frames();
    }

    fn prepare(
        &mut self,
        snapshot: &Snapshot<'_, '_>,
        bound: impl Fn(&str) -> bool,
    ) -> Result<(), Error> {
        self.prepare_resources(snapshot, false)
            .map_err(|(_, error)| error)?;
        const PARTICLES: u16 = 82;
        if let Some(scene) = snapshot.display.drawing() {
            for &(element, key) in &scene.missing {
                if key == PARTICLES && !snapshot.layout.draws_particles(element) {
                    if scene.commands.iter().all(|command| command.element == element) { return Err(Error::Effect); }
                    Self::omit(&mut self.reported, snapshot, element, "unsupported particles");
                }
            }
        }
        if self.public.is_some() {
            self.exits = Default::default();
        }
        let visible = protection::snapshot(snapshot, self.public.as_ref());
        Self::prepare_slots(&mut self.slots, &mut self.slot_samplings, &mut self.exits, &mut self.resources.departing_pictures, &mut self.resources.departing_before, &mut self.pictures, &mut self.players, &visible, |_| Ok(()), |name, id| self.attached.contains(&id) || bound(name))
            .map_err(|_| Error::Resource)?;
        Self::play_effects(&mut self.players, &mut self.resources.departing_pictures, &visible);
        Self::play_reels(&self.media, &mut self.players, &mut self.resources.text, &visible);
        Ok(())
    }

    pub fn open_edit_menu(&mut self, page: &mut Page<'_>, click: Point, offer: EditOffer) -> Result<(), Error> {
        desktop_edit_menu::EditMenus::open(&mut self.paragraphs, page, click, offer)
    }

    pub fn field_speech(&self, snapshot: &Snapshot<'_, '_>, row: u32) -> Result<Option<FieldSpeech>, Error> {
        let Some(field) = snapshot.spoken_field(row).map_err(|_| Error::Index)? else { return Ok(None) };
        let (instance, display) = (snapshot.access[row as usize].instance, snapshot.display);
        let seen = display.layers.iter().position(|layer| layer.instance == instance).and_then(|index| {
            let glyphs = display.ops(index).iter().find(|op| matches!(op, Op::Text { .. }))?;
            let scene = self.resources.scene(snapshot, Prepared::default());
            desktop_field::speech(scene.frame().resources, &display.layers[index], *glyphs, &field)
        });
        Ok(seen.or_else(|| FieldSpeech::unseen(&field.edit, field.is_edited)))
    }

    pub fn proof_scene<'a>(
        &'a mut self,
        snapshot: &Snapshot<'a, '_>,
    ) -> Result<PageScene<'a>, String> {
        self.proof_scene_with_slots(snapshot, |name| Err(format!("hosted slot {name}")))
    }

    pub fn shot_scene<'a>(&'a mut self, snapshot: &Snapshot<'a, '_>) -> Result<PageScene<'a>, String> {
        self.pictures.stands_in.get_or_insert_default();
        self.proof_scene_with_slots(snapshot, |_| Ok(()))
    }

    pub fn proof_scene_with_slots<'a>(
        &'a mut self,
        snapshot: &Snapshot<'a, '_>,
        missing: impl FnMut(&str) -> Result<(), String>,
    ) -> Result<PageScene<'a>, String> {
        self.prepare_resources(snapshot, true)
            .map_err(|(kind, error)| format!("{kind}: {error:?}"))?;
        if self.public.is_some() || self.guarded {
            return Err("protected capture".into());
        }
        Self::prepare_slots(&mut self.slots, &mut self.slot_samplings, &mut self.exits, &mut self.resources.departing_pictures, &mut self.resources.departing_before, &mut self.pictures, &mut self.players, snapshot, missing, |_, _| false)?;
        Self::play_effects(&mut self.players, &mut self.resources.departing_pictures, snapshot);
        Self::play_reels(&self.media, &mut self.players, &mut self.resources.text, snapshot);
        self.prepare_overlays(snapshot).map_err(|error| format!("menus and tooltip: {error:?}"))?;
        Ok(self.resources.scene(
            snapshot,
            Prepared {
                grouped_media: self.exits.grouped(),
                hosted_pictures: &self.slots,
                hosted_samplings: &self.slot_samplings,
                segment_label: Some(super::scene_batch::segment_label),
                ..Default::default()
            },
        ).with_scene_generation(self.generation()))
    }

    fn prepare_overlays(&mut self, snapshot: &Snapshot<'_, '_>) -> Result<(), Error> {
        if self.redacting { return Ok(()); }
        let snapshot = &protection::snapshot(snapshot, self.public.as_ref());
        self.edit_menus.prepare(&mut self.resources.edit_menus, &mut self.paragraphs, snapshot)?;
        self.tooltip.prepare(&mut self.resources.tooltip, &mut self.paragraphs, snapshot)
    }

    pub(super) fn plays(&self) -> bool {
        self.players.moves() || self.scenes.refining() || self.pictures.is_fading()
    }

    #[cfg(test)]
    pub(super) fn take_media_event(&mut self) -> Option<(u32, loom_render::motion::MediaEvent)> {
        self.players.take_event()
    }

    fn generation(&self) -> u64 {
        self.scenes.generation()
            .wrapping_add(self.background_changes)
            .wrapping_add(self.tokens.generation)
            .wrapping_add(self.pictures.arrivals())
            .wrapping_add(self.media_changes)
            .wrapping_add(self.tooltip.generation())
            .wrapping_add(self.edit_menus.generation())
            .wrapping_add(self.players.generation())
    }

    #[cfg(test)]
    pub(super) fn forget_rows(&mut self) {
        self.prepared = None;
    }

    fn asks_again(&mut self) -> bool {
        let mut updated = false;
        for item in &self.media { updated |= item.changed(); }
        if updated {
            self.prepared = None;
            self.media_changes = self.media_changes.wrapping_add(1);
        }
        let arrived = self.pictures.has_arrived() || self.scenes.frames.needs_draw() || updated;
        if arrived {
            self.resources.images.forget();
            self.resources.text.forget();
        }
        arrived
    }

    fn asks_at(&mut self, revision: Revision) -> bool {
        if self.resources.text.revision() == Some(revision) {
            return self.asks_again();
        }
        self.pictures.forget_checks();
        false
    }

    fn prepare_resources(
        &mut self,
        snapshot: &Snapshot<'_, '_>,
        strict: bool,
    ) -> Result<(), (String, Error)> {
        let empty_secret_host = !self.redacting && (strict || snapshot.layout.fields.empty_secret_host);
        if self.empty_secret_host != empty_secret_host || self.pictures.proof_appearance.is_some() != strict {
            let stands_in = self.pictures.stands_in.take();
            *self = Self {
                empty_secret_host,
                redacting: self.redacting,
                shielded: self.shielded,
                presentation: self.presentation,
                projections: std::mem::take(&mut self.projections),
                media_only: self.media_only,
                background: self.background,
                background_changes: self.background_changes,
                scenes: self.scenes.restarted(),
                ..Self::default()
            };
            self.pictures.stands_in = stands_in;
        }
        self.reported.begin(snapshot);
        self.pictures.proof_appearance = strict.then_some(snapshot.layout.theme.dark);
        if strict { self.tokens.time = snapshot.seconds; }
        let changed = self.resources.text.revision() != Some(snapshot.into());
        if changed {
            let prepared_before = self.prepared.take().filter(|_| self.media.is_empty());
            self.media.clear();
            let session_key = (snapshot.session_id, snapshot.session.revision());
            let was_filtered = self.public.is_some() && self.resources.text.revision().is_some_and(|r| r.session == snapshot.session_id);
            if self.unprotected == Some(session_key) {
                if !snapshot.display.is_complete() {
                    return Err(("capture protection".into(), Error::Limit));
                }
                self.public = None;
                self.guarded = false;
            } else {
                let protection = protection::projection(snapshot, self.empty_secret_host, self.redacting || !self.shielded, &mut self.coverage, self.public.as_mut())
                    .map_err(|e| ("capture protection".into(), e))?;
                self.unprotected = (protection.public.is_none() && !protection.watched).then_some(session_key);
                self.public = protection.public;
                self.guarded = protection.guarded;
            }
            if strict && (self.guarded || self.public.is_some()) {
                return Err(("protected capture".into(), Error::Resource));
            }
            if self.public.is_some() && !was_filtered {
                self.reported.note(0, Scope::Group, "protected content", log_page_failure);
            }
            let visible = protection::snapshot(snapshot, self.public.as_ref());
            let snapshot = &visible;
            let env = desktop_text_cache::Environment {
                session: snapshot.session_id,
                resources: snapshot.resources,
                scale: snapshot.layout.layout.scale.to_bits(),
                theme: snapshot.layout.theme.generation(),
                dark: snapshot.layout.theme.dark,
            };
            let scene = snapshot.display.drawing().filter(|_| self.public.is_none());
            let kept = match (scene, prepared_before) {
                (Some(scene), Some((turn, revision, before))) if revision == snapshot.session.revision() && before == env => scene.kept_since(turn),
                _ => &[],
            };
            self.pictures
                .prepare_scrolled(&mut self.resources.images, snapshot, kept)
                .map_err(|e| ("picture placement".into(), e))?;
            self.blocks.clear();
            self.text_cache.begin(env);
            self.labels.begin(env);
            self.letters.begin();
            self.players.prepare(snapshot.session_id, &self.resources.images);
            self.rolls.begin(snapshot.session_id);
            self.tokens
                .begin(snapshot.session_id, &mut self.resources.token_fields);
            self.counters.begin(snapshot.session_id);
            desktop_steps::prepare(&mut self.resources.steps, &mut self.blocks, &mut self.paragraphs, &mut self.counters, &self.resources.images, snapshot).map_err(|e| ("step labels".into(), e))?;
            if strict {
                loom_render::step_fills::StepFills::prepare_segments(
                    &mut self.resources.steps,
                    snapshot,
                    &self.resources.images,
                    desktop_steps::lines(&mut self.blocks, &mut self.paragraphs),
                ).map_err(|e| ("segment labels".into(), e))?;
            }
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
                    kept,
                    &mut caches,
                    |(text_cache, labels), layer, text, output| {
                        let layout = &snapshot.layout;
                        Ok(layout.text_path(layer.element).is_none()
                            && layout.text_roll(layer.element).is_none()
                            && (text_cache.reuse_kept(text, layer.frame, output)?
                                || labels.reuse_kept(text, [layer.frame, layout.shifted_frame(layer.element)], layout.text_morph(layer.element), output)?))
                    },
                    |(text_cache, labels), layer, fast_key, output| {
                        if snapshot.layout.text_path(layer.element).is_some() || snapshot.layout.text_roll(layer.element).is_some() {
                            return Ok(false);
                        }
                        if text_cache.reuse_fast(fast_key, output)? {
                            return Ok(true);
                        }
                        labels.reuse_fast(fast_key, snapshot.layout.text_morph(fast_key.element), output)
                    },
                    |(text_cache, labels), key, output| {
                        let (layout, fast) = (&snapshot.layout, &key.fast);
                        Ok(layout.text_path(fast.element).is_none()
                            && layout.text_roll(fast.element).is_none()
                            && (text_cache.reuse(key, output)?
                                || labels.reuse_laid(fast, text_cache.laid(fast.identity.0), layout.text_morph(fast.element), output)?))
                    },
                    |(text_cache, labels), layer, field_lines, mut request, cache_key, output| {
                    if snapshot.layout.layout.tree.n(layer.element).kind == loom_render::Kind::TokenField {
                        desktop_tokens::prepare(
                            &mut self.tokens,
                            &mut self.resources.token_fields,
                            snapshot,
                            layer,
                            &mut request,
                            &mut self.blocks,
                            &mut self.paragraphs,
                            |batch| self.pictures.prepare(batch, snapshot),
                        )?;
                    }
                    let search = loom_render::search_field::SearchField::read(snapshot, layer, &request)?;
                    let blocks_before = self.blocks.len();
                    let mut used_inline = false;
                    let (_, palette) = palette_slot
                        .get_or_insert_with(|| (theme_gen, snapshot.layout.theme.clone()));
                    let ranged = field_lines.is_none() && desktop_range::is_on(&request);
                    if field_lines.is_none()
                        && let Some((name, generation)) =
                            loom_render::page_text::host_text::host_text_ref(request.properties, request.values)
                        && request.host_texts.is_some_and(|names| names.contains(name))
                    {
                        match request.host_text_layouts.and_then(|cache| cache.get(name, generation)) {
                            Some(loom_render::page_text::host_text::HostTextEntry::Plain) => {}
                            Some(loom_render::page_text::host_text::HostTextEntry::Ready(layout)) => {
                                if request.content_transition() == "textMorph"
                                    && desktop_morph::Labels::tracked(&request)
                                    && u64::try_from(generation).ok().and_then(|generation| desktop_text::host_emoji(name, generation)).is_none()
                                    && let Some(letters) = desktop_text::host_letters(layout, &request, output)?
                                {
                                    request.text = letters.text;
                                    let laid = cache_key.and_then(|key| Some((&key.fast, text_cache.laid(key.fast.identity.0)?)));
                                    let host = desktop_morph::Host { view: output.view(), lines: letters.lines, starts: letters.starts };
                                    let lasts = labels.prepare(
                                        &request,
                                        layer.frame,
                                        snapshot.layout.shifted_frame(layer.element),
                                        snapshot.layout.text_morph(layer.element),
                                        snapshot.layout.is_view_moving(layer.element),
                                        (letters.block, Vec::new()),
                                        &letters.spans,
                                        laid,
                                        Some(host),
                                        output,
                                    )?;
                                    if let Some(seconds) = lasts {
                                        snapshot.layout.text_morph_lasts(layer.element, seconds);
                                    }
                                    return Ok(());
                                }
                                let interleaved =
                                    desktop_text::shape_host_text(layout, &request, output, &mut self.blocks)?;
                                let emoji = desktop_rows::host_media(&request, output, &mut self.media, |batch| self.pictures.prepare(batch, snapshot))?;
                                if !interleaved && !emoji
                                    && let Some(cache_key) = cache_key
                                    && self.blocks.len() > blocks_before
                                {
                                    let mut produced = self.blocks.split_off(blocks_before);
                                    let first = produced.remove(0);
                                    if let Some((block, headers)) = text_cache.store(cache_key, output, first, produced) {
                                        self.blocks.extend(headers);
                                        self.blocks.push(block);
                                    }
                                }
                                return Ok(());
                            }
                            None | Some(loom_render::page_text::host_text::HostTextEntry::Complex) => {
                                if layer.opacity <= 0.001 {
                                    return Ok(());
                                }
                                if strict {
                                    resource = Some("span host".into());
                                    return Err(Error::Resource);
                                }
                                Self::omit(&mut self.reported, snapshot, layer.element, "missing span host");
                                return Ok(());
                            }
                        }
                    }
                    let before = self.media.len();
                    match desktop_rows::shape(
                        &mut self.paragraphs,
                        &mut self.blocks,
                        &request,
                        output,
                        palette,
                        field_lines,
                        search.as_ref(),
                        snapshot.layout.layout.scale,
                        &mut self.media,
                        |batch| {
                            used_inline = true;
                            self.pictures.prepare(batch, snapshot)
                        },
                        |kind, _| {
                            if strict {
                                resource = Some(format!("{kind} at element {}", layer.element));
                                return Err(Error::Resource);
                            }
                            Self::omit(&mut self.reported, snapshot, layer.element, "missing inline resource");
                            Ok(())
                        },
                    ) {
                        Ok((block, _)) if request.is_keyframed || before < self.media.len() => self.blocks.push(block),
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
                        Ok((block, spans)) if field_lines.is_none() && !ranged && desktop_morph::Labels::tracked(&request) => {
                            let laid = cache_key
                                .filter(|_| !used_inline && search.is_none())
                                .and_then(|key| Some((&key.fast, text_cache.laid(key.fast.identity.0)?)));
                            let lasts = labels.prepare(
                                &request,
                                layer.frame,
                                snapshot.layout.shifted_frame(layer.element),
                                snapshot.layout.text_morph(layer.element),
                                snapshot.layout.is_view_moving(layer.element),
                                (block, self.blocks.split_off(blocks_before)),
                                &spans,
                                laid,
                                None,
                                output,
                            )?;
                            if let Some(seconds) = lasts {
                                snapshot.layout.text_morph_lasts(layer.element, seconds);
                            }
                        }
                        Ok((block, spans)) if field_lines.is_none() && !ranged && desktop_counter::Counters::tracked(layer, &request, &spans)? => {
                            self.counters.prepare(
                                &mut self.paragraphs,
                                &request,
                                layer.frame,
                                snapshot.layout.shifted_frame(layer.element).x,
                                snapshot.layout.counter_time(),
                                snapshot.layout.is_view_moving(layer.element),
                                block,
                                &spans,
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
                            Self::omit(&mut self.reported, snapshot, layer.element, "missing text");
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
            self.prepared = scene.map(|scene| (scene.turn(), snapshot.session.revision(), env));
        }
        self.tokens
            .advance(&mut self.resources.token_fields, changed);
        let mut panel_resource = None;
        self.scenes
            .prepare(
                strict,
                snapshot,
                &mut self.pictures,
                &mut self.resources.scene_pictures,
                &mut self.resources.shader_text,
                &mut self.resources.effects,
                &mut panel_resource,
            )
            .map_err(|e| (panel_resource.unwrap_or_else(|| "3D scene picture".into()), e))?;
        if strict && let Some(name) = self.pictures.missing.first() {
            return Err((format!("picture {name}"), Error::Resource));
        }
        let is_active = snapshot
            .display
            .drawing()
            .and_then(|s| s.window_active())
            .unwrap_or_else(|| strict || loom_host_active());
        self.players.begin(self.tokens.time, is_active, snapshot.session.instances().iter().map(|i| i.identity.0));
        self.players.advance_images(&mut self.resources.images);
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Placing {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
    pub opacity: f64,
    pub is_flat: bool,
    pub background: u32,
}

impl Placing {
    fn is_valid(&self) -> bool {
        [self.x, self.y, self.zoom].iter().all(|v| v.is_finite()) && self.zoom > 0. && (0. ..=1.).contains(&self.opacity)
    }

    fn split(&self, surface: Surface, is_whole: bool) -> (super::Pose, Surface, Self) {
        let pose = super::Pose { alpha: self.opacity, flat: self.is_flat, ..Default::default() };
        if is_whole {
            return (pose, surface, *self);
        }
        let [x, y] = [self.x, self.y].map(|v| (v * surface.scale).floor() / surface.scale);
        let (dx, dy, zoom) = (self.x - x, self.y - y, f64::from(self.zoom));
        let t = loom_render::geometry::Affine { a: zoom, b: 0., c: 0., d: zoom, tx: dx.into(), ty: dy.into() };
        let shown = Surface { width: surface.width * self.zoom + dx, height: surface.height * self.zoom + dy, ..surface };
        (super::Pose { t, ..pose }, shown, Self { x, y, ..*self })
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Presentation {
    root: u64,
    origin: [f64; 2],
}

#[derive(Clone, PartialEq)]
struct Projection {
    name: String,
    root: u64,
    origin: [f64; 2],
    foreground: bool,
}

impl Presentation {
    fn element(self, snapshot: &Snapshot<'_, '_>) -> Option<u32> {
        let protection = protection::inspect(snapshot, false).ok()?;
        if protection.watched || protection.public.is_some() { return None; }
        let instance = snapshot.layout.mounted_instance(loom_render::runtime::InstanceId(self.root))?;
        snapshot.layout.element(instance as usize)
    }

    fn display(self, snapshot: &Snapshot<'_, '_>) -> Option<loom_render::runtime::Display> {
        let element = self.element(snapshot)?;
        let mut display = loom_render::runtime::Display::default();
        display.show_texture(snapshot.layout, element, snapshot.display.surface()?.1)?;
        Some(display)
    }
}

#[derive(Default)]
pub(crate) struct DesktopPage {
    blinks: std::collections::HashMap<String, loom_render::runtime::HostedBlink>,
    dust: std::collections::HashMap<String, loom_render::word_dust::HostedDust>,
    slot_changes: u64,
    dust_count: usize,
    root: NativePage,
    protected_history: bool,
    children: Vec<(String, u64, NativePage)>,
    empty: Vec<String>,
    empty_used: usize,
    active_children: u64,
    used: usize,
    revisions: HostedRevisions,
    pub(super) presenter: Presenter,
    pending: Option<Scene>,
    last: Option<(Surface, Revision)>,
    ready: Option<Revision>,
    runs: (Option<Revision>, Runs),
    others: Vec<(Presenter, Option<(Surface, Revision)>)>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Split {
    pub part: usize,
    pub holds: u32,
}

impl Split {
    fn holds(self, part: usize) -> bool {
        self.holds >> part & 1 != 0
    }

    fn hides(self) -> planes::Hidden {
        let content = usize::from(self.holds(1));
        (0..planes::Hidden::BITS as usize).fold(0, |hides, plane| {
            let part = match plane {
                planes::BELOW => 0,
                planes::CONTENT => content,
                _ if self.holds(plane) => plane,
                _ => content,
            };
            hides | planes::Hidden::from(part != self.part) << plane
        })
    }
}

#[derive(Default)]
pub(crate) struct DesktopPages {
    shielded: bool,
    failures: std::collections::HashMap<u64, (Option<Change>, Error, u32)>,
    rejected: Option<(u64, Revision)>,
    attempts: usize,
    placed: usize,
    asked: DesktopPage,
    words: usize,
    time: f64,
    attached: std::collections::HashSet<u64>,
    clips: Vec<RoundedRect>,
    split: Split,
    #[cfg(feature = "capture")]
    watched: (u64, std::rc::Weak<super::super::Frame>),
    pages: Vec<(u64, bool, DesktopPage)>,
    last: Option<usize>,
}

impl DesktopPages {
    pub(crate) fn confirm_shield(&mut self, shielded: bool) {
        if self.shielded != shielded {
            self.shielded = shielded;
            self.last = None;
            self.pages.retain(|(_, _, page)| {
                page.root.unprotected.is_some() && page.children.iter().all(|child| child.2.unprotected.is_some())
            });
        }
    }

    pub(crate) fn failed(&mut self, handle: u64, error: Error) {
        let stamp = loom_bridge::with_page_snapshot(handle, |s| (Revision::from(&s), Change::from(&s)));
        self.rejected = stamp.filter(|_| error == Error::Surface).map(|(stamp, _)| (handle, stamp));
        let change = stamp.map(|(_, change)| change);
        if let Some((last, reason, count)) = self.failures.get_mut(&handle)
            && *last == change && *reason == error {
            *count = count.saturating_add(1);
            return;
        }
        if self.failures.len() >= 64 { self.failures.retain(|id, _| loom_bridge::is_kept(*id)); }
        if self.failures.len() < 64 { self.failures.insert(handle, (change, error, 1)); }
        let revision = stamp.map_or(0, |(s, _)| s.display);
        let recovery = if self.rejected.is_some() { "retain matching public frame or omit" } else { "omit" };
        log_page_failure(&format!("{handle}@{revision}"), &format!("present surface: {}, {recovery}", super::failure_reason(error)));
    }

    fn begin_requests(&mut self) {
        for (_, _, child) in &mut self.asked.children[..self.asked.used] {
            child.attached.clear();
            child.presentation = None;
            child.projections.clear();
        }
        self.asked.begin();
        self.asked.blinks.clear();
        self.asked.dust.clear();
        self.words = 0;
        self.attached.clear();
    }

    pub(crate) fn can_play_image(&self, id: u32) -> bool {
        self.last().is_some_and(|page| !page.is_guarded() && page.root.public.is_none() && !page.presenter.grouped_images.contains(&id))
    }

    pub(crate) fn frame(&mut self) {
        self.attempts = 0;
        self.placed = 0;
        self.rejected = None;
        self.begin_requests();
        self.pages.retain_mut(|page| {
            page.2.pending = None;
            std::mem::take(&mut page.1)
        });
        self.last = None;
    }

    pub(crate) fn begin(&mut self) {
        self.begin_at(crate::desktop::window::staged_at());
    }

    pub(crate) fn begin_at(&mut self, time: f64) {
        self.time = time;
        self.begin_requests();
        self.clips.clear();
        self.split = Split::default();
    }

    pub(crate) fn split(&mut self, split: Split) {
        self.split = split;
    }

    pub(crate) fn clip(&mut self, clip: RoundedRect) -> bool {
        let fits = self.clips.len() < super::MAX_GROUP_DEPTH && clip.rect.positive();
        if fits {
            self.clips.push(clip);
        }
        fits
    }

    #[cfg(feature = "capture")]
    pub(crate) fn dust_count(&self, handle: u64) -> Option<usize> {
        let (_, _, page) = self.pages.iter().find(|(id, _, _)| *id == handle)?;
        if page.is_guarded() || page.root.public.is_some() { return None; }
        loom_bridge::with_page_snapshot(handle, |snapshot| {
            let protection = protection::inspect(&snapshot, true).ok()?;
            (!protection.guarded && protection.public.is_none() && page.root.resources.text.revision()? == (&snapshot).into()).then_some(page.dust_count)
        })?
    }

    pub(crate) fn blink(&mut self, name: &str, color: u32, first: f64, interval: f64) {
        let elapsed = self.time - first;
        if !name.is_empty() && name.len() <= 256 && self.asked.blinks.len() < 1024
            && interval > 0. && interval.is_finite() && (elapsed / interval).is_finite()
        {
            self.asked.blinks.insert(name.to_owned(), loom_render::runtime::HostedBlink { color, elapsed, interval });
        }
    }

    pub(crate) fn dust(&mut self, name: &str, size: [f64; 2], color: u32, time: f64, word: loom_render::word_dust::HostedWord) -> bool {
        if name.is_empty() || name.len() > 256 || self.words >= 16_384 || !time.is_finite()
            || !size.into_iter().all(|v| v.is_finite() && v > 0.)
            || !word.rect.into_iter().all(f64::is_finite) || !(word.births > 0. && word.births <= 6001.)
            || word.from.is_nan() || word.until.is_nan() || time - 1. >= word.until
        {
            return false;
        }
        self.words += 1;
        let layers = &mut self.asked.dust;
        if !layers.contains_key(name) {
            layers.insert(name.to_owned(), loom_render::word_dust::HostedDust { size, color, time, words: Vec::new() });
        }
        layers.get_mut(name).unwrap().words.push(word);
        true
    }

    pub(crate) fn child(&mut self, name: &str, handle: u64, background: u32, media_only: bool) -> bool {
        self.asked.child(name, handle, background, media_only)
    }

    pub(crate) fn presented_scene(&mut self, name: &str, handle: u64, root: u64, origin: [f64; 2], at: [f64; 2], foreground: bool) {
        let part = Presentation { root, origin };
        if handle == 0 || !origin.into_iter().all(f64::is_finite) { return; }
        let prior = self.asked.children[..self.asked.used].iter().position(|child| child.1 == handle);
        if loom_bridge::with_page_snapshot(handle, |s| part.element(&s)).flatten().is_none() { return; }
        if let Some(i) = prior {
            let (key, _, page) = &mut self.asked.children[i];
            if !page.media_only {
                let origin = [origin[0] - at[0], origin[1] - at[1]];
                if page.projections.len() < 29 && !name.is_empty() && name.len() <= 4096 && origin.into_iter().all(f64::is_finite) {
                    let index = page.projections.partition_point(|p| p.name.as_str() < name);
                    page.projections.insert(index, Projection { name: name.to_owned(), root, origin, foreground });
                }
                return;
            }
            if child_key(key, 0).1 != name { return; }
        }
        if foreground { return; }
        let index = match prior {
            Some(i) => i,
            None if self.asked.child(name, handle, 0, false) => self.asked.used - 1,
            None => return,
        };
        let child = &mut self.asked.children[index].2;
        child.presentation = Some(part);
        child.media_only = false;
    }

    pub(crate) fn ready(&mut self, occurrence: u64) {
        self.attached.insert(occurrence);
    }

    pub(crate) fn child_ready(&mut self, owner: u64, occurrence: u64) {
        if owner == 0 { return self.ready(occurrence); }
        if let Some((_, _, page)) = self.asked.children[..self.asked.used].iter_mut().find(|child| child.1 == owner) {
            page.attached.insert(occurrence);
        }
    }

    fn page(&mut self, handle: u64) -> Result<&mut DesktopPage, Error> {
        self.last = None;
        let index = match self.pages.iter().position(|p| p.0 == handle) {
            Some(index) => index,
            None => {
                if self.pages.len() >= 64 {
                    self.pages.retain(|page| loom_bridge::is_kept(page.0));
                    if self.pages.len() >= 64 { return Err(Error::Limit); }
                }
                self.pages.push((handle, false, DesktopPage::default()));
                self.pages.len() - 1
            }
        };
        self.last = Some(index);
        let (_, used, page) = &mut self.pages[index];
        *used = true;
        if self.split.part > 0 {
            return Ok(page);
        }
        page.begin();
        if page.dust != self.asked.dust || page.blinks != self.asked.blinks {
            std::mem::swap(&mut page.blinks, &mut self.asked.blinks);
            std::mem::swap(&mut page.dust, &mut self.asked.dust);
            page.invalidate_slots();
        }
        let asked = &self.asked;
        page.root.shielded = self.shielded;
        let mut changed = page.root.set_attached(&self.attached);
        for (name, handle, offered) in &asked.children[..asked.used] {
            if !page.child(name, *handle, offered.background, offered.media_only) { return Err(Error::Resource); }
            let child = &mut page.children[page.used - 1].2;
            if child.presentation != offered.presentation {
                *child = NativePage {
                    presentation: offered.presentation,
                    background: offered.background,
                    media_only: offered.media_only,
                    redacting: child.redacting,
                    ..NativePage::default()
                };
                changed = true;
            }
            if child.projections != offered.projections {
                child.projections.clone_from(&offered.projections);
                changed = true;
            }
            child.shielded = self.shielded;
            changed |= child.set_attached(&offered.attached);
        }
        for name in &asked.empty[..asked.empty_used] {
            if !page.child(name, 0, 0, false) { return Err(Error::Resource); }
        }
        if changed { page.invalidate_slots(); }
        page.root.tokens.time = self.time;
        page.root.pictures.time = self.time;
        for (_, _, child) in &mut page.children {
            child.tokens.time = self.time;
            child.pictures.time = self.time;
        }
        Ok(page)
    }

    pub(crate) fn draw(&mut self, handle: u64, surface: Surface) -> Result<(), Error> {
        self.attempts += 1;
        surface.validate()?;
        let page = self.page(handle)?;
        page.draw(handle, surface)?;
        if !page.is_guarded() && page.root.public.is_none()
            && let Some(host) = self.pages.iter().position(|(_, _, page)| {
                !page.is_guarded() && page.root.public.is_none() && page.children.iter().enumerate().any(|(i, child)| {
                    child.1 == handle && page.active_children & (1 << i) != 0 && child.2.public.is_none()
                })
            })
        {
            let source = self.last.ok_or(Error::Index)?;
            let exits = std::mem::take(&mut self.pages[source].2.presenter.exits);
            self.pages[host].2.presenter.exits.include(exits);
        }
        self.failures.remove(&handle);
        Ok(())
    }

    pub(crate) fn step_scene(&mut self, handle: u64, index: usize, time: f64) -> Option<(u32, f64)> {
        let page = &mut self.pages.iter_mut().find(|(id, seen, _)| *id == handle && *seen)?.2;
        if page.is_guarded() || page.root.public.is_some() { return None; }
        loom_bridge::with_page_snapshot(handle, |s| {
            if page.root.resources.text.revision()? != (&s).into() { return None; }
            let protection = protection::inspect(&s, true).ok()?;
            if protection.guarded || protection.public.is_some() { return None; }
            page.last = None;
            page.root.scenes.step(&s, index, time)
        })?
    }

    pub(crate) fn place(&mut self, handle: u64, surface: Surface, placing: Placing) -> Result<bool, Error> {
        self.attempts += 1;
        surface.validate()?;
        let clips = std::mem::take(&mut self.clips);
        let split = self.split;
        let time = self.time;
        let before = super::stage(|stage| stage.frame.items.len());
        let shown = self.page(handle).and_then(|page| {
            if split.part > 1 && !page.runs.1.has(split.part) {
                return Ok(false);
            }
            page.turn(split.part);
            let seen = page.place(handle, surface, placing, &clips, split);
            if matches!(seen, Ok(true)) {
                // A held page can be placed again without rebuilding its scene.
                for frames in &page.presenter.effect_frames { frames.presented(); }
            }
            page.turn(split.part);
            let seen = seen?;
            if seen && page.pending.is_none() {
                if !page.is_guarded() && page.root.public.is_none() && !page.root.scenes.frames.images().is_empty() {
                    loom_bridge::with_page_snapshot(handle, |snapshot| {
                        page.root.scenes.parts(&snapshot, |index, id, wait| {
                            super::stage(|stage| stage.put_scene(before, handle, index, id, time, wait));
                        });
                    });
                }
                page.presented(handle);
            }
            Ok(seen)
        });
        self.clips = clips;
        if shown.is_ok() { self.failures.remove(&handle); }
        if matches!(shown, Ok(true)) && self.attempts == 1 && before == 0 && self.clips.is_empty()
            && placing.x == 0. && placing.y == 0. && placing.zoom == 1. && placing.opacity == 1. {
            self.placed = super::stage(|stage| stage.frame.items.len());
        }
        shown
    }

    pub(crate) fn public_picture(&self, handle: u64, surface: Surface, placing: Placing) -> Result<bool, Error> {
        surface.validate()?;
        if !super::stage(|stage| stage.layers.is_in_panel()) { return Err(Error::Resource); }
        let (source, root, top) = self.pages.iter().find_map(|(id, _, page)| {
            if *id == handle { return Some((page, &page.root, true)); }
            page.children[..page.used].iter().enumerate().find_map(|(i, (_, id, native))| {
                (*id == handle && page.active_children & (1 << i) != 0).then_some((page, native, false))
            })
        }).ok_or(Error::Resource)?;
        let confirmed = |id, page: &NativePage| {
            loom_bridge::with_presented_page(id, |snapshot| {
                (page.resources.text.revision() == Some((&snapshot).into()))
                    .then(|| snapshot.display.drawing().is_some_and(|d| d.exits.is_leaving()))
            }).flatten()
        };
        if root.presentation.is_some() { return Err(Error::Resource); }
        let leaving = confirmed(handle, root).ok_or(Error::Resource)?;
        let mut picture = DesktopPage::default();
        picture.root.redacting = true;
        if leaving && top && !source.protected_history
            && source.children.is_empty() && !source.presenter.reads_below && source.presenter.hides == 0
            && source.last.is_some_and(|(size, _)| size.width == surface.width && size.height == surface.height && size.scale == surface.scale)
            && let Some(scene) = &source.presenter.scene
        {
            let bounds = super::rect(placing.x, placing.y, surface.width, surface.height);
            return picture.put(&scene.now(), bounds, placing);
        }
        let mut included = vec![handle];
        let mut slots = 0_u64;
        for (i, (name, id, _)) in source.children[..source.used].iter().enumerate().rev() {
            if source.active_children & (1 << i) == 0 || *id == handle { continue; }
            if !included.contains(&child_key(name, if top { handle } else { 0 }).0) { continue; }
            slots |= 1 << i;
            included.push(*id);
        }
        for (i, (name, id, child)) in source.children[..source.used].iter().enumerate() {
            if slots & (1 << i) == 0 { continue; }
            if confirmed(*id, child).is_none() || !picture.child(name, *id, child.background, child.media_only) { return Err(Error::Resource); }
            let preview = &mut picture.children[picture.used - 1].2;
            preview.redacting = true;
            preview.presentation = child.presentation;
            preview.projections.clone_from(&child.projections);
        }
        for name in &source.empty[..source.empty_used] {
            if let Some((id, _)) = name.strip_prefix('\u{1e}').and_then(|key| key.split_once(':')) {
                let owner = id.parse::<u64>().map_err(|_| Error::Resource)?;
                if owner == handle || !included.contains(&owner) { continue; }
            }
            if !picture.child(name, 0, 0, false) { return Err(Error::Resource); }
        }
        picture.place(handle, surface, placing, &[], Split::default())
    }

    pub(crate) fn wait(&self, handle: u64, time: f64) -> f64 {
        self.last().map_or(f64::INFINITY, |page| page.wait(handle, time))
    }

    pub(crate) fn kept_picture(&self, handle: u64, index: usize) -> Option<(usize, usize, [u32; 3])> {
        let (id, seen, page) = self.pages.get(self.last?)?;
        if !cfg!(feature = "capture") || !seen || *id != handle || page.is_guarded() || page.root.public.is_some() { return None; }
        loom_bridge::with_page_snapshot(handle, |snapshot| {
            let protected = protection::inspect(&snapshot, true).ok()?;
            if protected.guarded || protected.public.is_some() { return None; }
            Some(page.presenter.rows[0].kept(index))
        })?
    }

    fn last(&self) -> Option<&DesktopPage> {
        self.last.map(|index| &self.pages[index].2)
    }

    pub(crate) fn plays(&self) -> bool {
        self.last().is_some_and(DesktopPage::plays)
    }

    #[cfg(feature = "capture")]
    pub(crate) fn watch_swap(&mut self, handle: u64, remember: bool) -> Option<[bool; 4]> {
        let (_, _, page) = self.pages.iter().find(|(id, _, page)| *id == handle && !page.is_guarded())?;
        let shown = page.presenter.swaps.departing();
        if remember {
            self.watched = (handle, std::rc::Rc::downgrade(shown?.0));
        }
        let held = (self.watched.0 == handle).then(|| self.watched.1.upgrade()).flatten();
        let same = shown.zip(held.as_ref()).is_some_and(|((now, _), old)| std::rc::Rc::ptr_eq(now, old));
        Some([shown.is_some(), shown.is_some_and(|(_, drawn)| drawn), held.is_some(), same])
    }

    #[cfg(feature = "capture")]
    pub(crate) fn scene_frame(&self, handle: u64, index: usize, pixels: &mut [u8]) -> Option<[usize; 4]> {
        let (page, native) = self.pages.iter().find_map(|(id, _, page)| {
            if *id == handle { return Some((page, &page.root)); }
            page.children.iter().enumerate().find_map(|(i, (_, child, native))| {
                (*child == handle && page.active_children & (1 << i) != 0).then_some((page, native))
            })
        })?;
        if (!pixels.is_empty() && page.pending.is_some()) || page.is_guarded() || page.root.public.is_some() || native.public.is_some() {
            return None;
        }
        let frames = &native.scenes.frames;
        loom_bridge::with_page_snapshot(handle, |snapshot| {
            let protection = protection::inspect(&snapshot, true).ok()?;
            if protection.guarded || protection.public.is_some() || native.resources.text.revision()? != (&snapshot).into() {
                return None;
            }
            let mut count = 0;
            let mut size = [0, 0];
            for image in frames.images() {
                if snapshot.session.instances().get(image.instance as usize)?.kind != loom_render::Kind::Scene3D as u8 { continue; }
                if count == index {
                    size = [image.width, image.height];
                    if !pixels.is_empty() {
                        if pixels.len() != image.pixels.len() { return None; }
                        pixels.copy_from_slice(&image.pixels);
                    }
                }
                count += 1;
            }
            Some([count, frames.raster_bytes(), size[0], size[1]])
        })?
    }

    pub(crate) fn token(&self, handle: u64, index: usize) -> Option<(u32, loom_render::token_field::PresentedChip, f64)> {
        let page = &self.pages.iter().find(|p| p.0 == handle)?.2;
        let (instance, chip) = page.root.resources.token_fields.iter()
            .flat_map(|(instance, layer)| layer.presented().map(|chip| (*instance, chip)))
            .nth(index)?;
        Some((instance, chip, page.token_wake().unwrap_or(f64::INFINITY)))
    }

    pub(crate) fn take_media_event(&mut self, handle: u64) -> Option<(u32, loom_render::motion::MediaEvent)> {
        for (id, _, page) in &mut self.pages {
            if *id == handle && let Some(event) = page.root.players.take_event() {
                return Some(event);
            }
            for (_, child_id, child) in &mut page.children {
                if *child_id == handle && let Some(event) = child.players.take_event() {
                    return Some(event);
                }
            }
        }
        None
    }

    pub(crate) fn is_guarded(&self) -> bool {
        self.last().is_some_and(DesktopPage::is_guarded)
    }

    pub(crate) fn finish_frame(
        &mut self,
        stage: Scene,
        prior: impl FnOnce((u64, Revision)) -> Option<Scene>,
    ) -> (Scene, Option<(u64, Revision)>) {
        let accepted = self.last.and_then(|index| {
            let (handle, _, page) = self.pages.get(index)?;
            let stamp = page.ready?;
            (self.attempts == 1 && self.rejected.is_none() && page.root.unprotected.is_some()
                && !page.is_guarded() && page.dust.is_empty() && page.used == 0).then_some((*handle, stamp))
        });
        if let Some(scene) = self.take() {
            let key = accepted.filter(|_| scene.len() != 0);
            return (scene, key);
        }
        if self.attempts == 1 && stage.len() == 0 && let Some(key) = self.rejected.take()
            && let Some(scene) = prior(key) {
            return (scene, Some(key));
        }
        let stage_len = stage.len() as usize;
        (stage, accepted.filter(|_| self.placed > 0 && self.placed == stage_len))
    }

    pub(crate) fn take(&mut self) -> Option<Scene> {
        self.pages.iter_mut().find_map(|(handle, _, page)| {
            let scene = page.take()?;
            page.presented(*handle);
            Some(scene)
        })
    }
}

impl DesktopPage {
    fn invalidate_slots(&mut self) {
        self.slot_changes = self.slot_changes.wrapping_add(1);
        self.ready = None;
        self.last = None;
    }

    fn presented(&self, handle: u64) {
        let mark = |page: &NativePage, id| {
            if let Some(rev) = page.resources.text.revision() {
                loom_bridge::page_presented(id, rev.display);
            }
        };
        mark(&self.root, handle);
        for (index, (_, id, page)) in self.children.iter().enumerate() {
            if !page.media_only && self.active_children & (1 << index) != 0 { mark(page, *id); }
        }
    }

    pub(crate) fn begin(&mut self) {
        self.pending = None;
        self.used = 0;
        self.empty_used = 0;
    }
    pub(crate) fn child(&mut self, name: &str, handle: u64, background: u32, media_only: bool) -> bool {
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
            self.invalidate_slots();
            self.children[self.used] = (name.to_owned(), handle, NativePage::default());
        }
        let child = &mut self.children[self.used].2;
        if child.background != background || child.media_only != media_only {
            child.media_only = media_only;
            child.background = background;
            child.background_changes = child.background_changes.wrapping_add(1);
            self.last = None;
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
        for (_, child, page) in &mut self.children {
            let _child = crate::desktop::media::named_pictures::ChildImages::enter(*child);
            if page.asks_again() {
                self.last = None;
            }
        }
        self.pending = None;
        let never_key = crate::desktop::media::frame_pictures::is_never_key(handle);
        self.root.players.never_key = never_key;
        for (_, _, page) in &mut self.children {
            page.players.never_key = never_key;
        }
        for page in std::iter::once(handle).chain(self.children.iter().map(|child| child.1)) {
            loom_bridge::page_shown(page, crate::desktop::window::staged_at());
        }
        loom_bridge::with_painted_page(handle, |snapshot| {
            let stamp = (surface, Revision::from(&snapshot));
            if self.root.asks_at(stamp.1) {
                self.last = None;
            }
            let active = snapshot
                .display
                .drawing()
                .and_then(|s| s.window_active())
                .unwrap_or_else(|| loom_host_active());
            if self.last == Some(stamp)
                && self.root.tooltip.is_current(&snapshot)
                && self.root.edit_menus.is_current(&snapshot)
                && !self.root.scenes.refining()
                && !self.root.scenes.assets_changed()
                && !self.root.tokens.moving
                && self.root.players.waits(active)
                && self.children.iter().enumerate().all(|(i, (_, id, page))| {
                    self.active_children & (1 << i) == 0
                        || (!page.scenes.refining()
                            && !page.scenes.assets_changed()
                            && !page.tokens.moving
                            && !page.scenes.awaits()
                            && loom_bridge::with_page_snapshot(*id, |s| {
                                let child_active = s
                                    .display
                                    .drawing()
                                    .and_then(|d| d.window_active())
                                    .unwrap_or_else(|| loom_host_active());
                                page.resources.text.revision() == Some((&s).into())
                                    && page.players.waits(child_active)
                            }) == Some(true))
                })
            {
                self.pending = self.presenter.scene.as_ref().map(Scene::now);
                return Ok(());
            }
            self.last = None;
            let hides = self.presenter.hides;
            let keys: Vec<_> = self.children.iter().map(|(name, _, _)| child_key(name, handle)).collect();
            let mut split = [0_u32; 64];
            let mut raised = Vec::new();
            for name in self.empty.iter().filter_map(|key| key.strip_prefix('\u{1e}')) {
                let (id, rest) = name.split_once(':').ok_or(Error::Index)?;
                let (part, source) = rest.split_once(':').ok_or(Error::Index)?;
                let id: u64 = id.parse().map_err(|_| Error::Index)?;
                let part: usize = part.parse().map_err(|_| Error::Index)?;
                let index = self.children.iter().position(|c| c.1 == id).ok_or(Error::Index)?;
                if keys[index].0 != handle || self.children[index].2.media_only || !(1..32).contains(&part) || source.is_empty() {
                    return Err(Error::Index);
                }
                split[index] |= 1 << part;
                raised.push((source, index, part, [0.; 2]));
            }
            for (index, (_, _, page)) in self.children.iter().enumerate() {
                for (i, part) in page.projections.iter().enumerate() {
                    let slot = 31 - i;
                    if split[index] & (1 << slot) != 0 { return Err(Error::Limit); }
                    split[index] |= 1 << slot;
                    raised.push((&part.name, index, slot, part.origin));
                }
            }
            if hides >> planes::BELOW & 1 == 0 || self.ready != Some(stamp.1) {
                self.root.prepare(&snapshot, |name| {
                    self.empty.iter().any(|s| s == name)
                        || self.dust.contains_key(name) || self.blinks.contains_key(name) || keys.contains(&(handle, name))
                        || raised.iter().any(|slot| slot.0 == name)
                })?;
                self.protected_history |= self.root.unprotected.is_none() || self.used != 0;
                self.root.prepare_overlays(&snapshot)?;
                self.ready = Some(stamp.1);
                self.others.iter_mut().for_each(|other| other.1 = None);
            }
            let snapshot = protection::snapshot(&snapshot, self.root.public.as_ref());
            if hides != 0 && self.runs.0 != Some(stamp.1) {
                self.runs.1.read(snapshot.session, snapshot.display.drawing(), snapshot.layout.raised_in_scrolls());
                self.runs.0 = Some(stamp.1);
            }
            let paint = PagePaint::new(snapshot.session);
            let mut slots = Vec::new();
            let mut blinks = Vec::new();
            let mut dust = Vec::new();
            let mut active = 0_u64;
            for entry in paint.presented_media(snapshot.layout, snapshot.display) {
                let (layer, slot) = entry?;
                if self.root.attached.contains(&snapshot.layout.identity(layer.element).0) { continue; }
                if let Some(index) = keys.iter().position(|key| *key == (handle, slot.source.as_ref())) {
                    if !self.children[index].2.media_only { slots.push((layer.instance, index, 0, [0.; 2])); }
                    active |= 1 << index;
                } else if let Some(&(_, index, part, origin)) = raised.iter().find(|s| s.0 == slot.source.as_ref()) {
                    slots.push((layer.instance, index, part, origin));
                    active |= 1 << index;
                } else if let Some(&blink) = self.blinks.get(slot.source.as_ref()) {
                    blinks.push((layer.instance, blink));
                } else if let Some(layer_dust) = self.dust.get(slot.source.as_ref()) {
                    dust.push((layer.instance, layer_dust));
                } else if layer.opacity > 0.
                    && !slot.source.is_empty()
                    && self
                        .root
                        .slots
                        .binary_search_by_key(&layer.instance, |p| p.0)
                        .is_err()
                    && !self.empty.iter().any(|s| s == slot.source.as_ref())
                {
                    NativePage::omit(&mut self.root.reported, &snapshot, layer.element, "pending hosted slot");
                }
            }
            slots.sort_unstable_by_key(|s| s.0);
            blinks.sort_unstable_by_key(|p| p.0);
            dust.sort_unstable_by_key(|p| p.0);
            let generation = self.root.generation().wrapping_add(self.slot_changes);
            let mut needed = active;
            for (index, &(parent, _)) in keys.iter().enumerate().rev() {
                if parent != handle && self.children.iter().enumerate().skip(index + 1)
                    .any(|(i, child)| child.1 == parent && needed & (1 << i) != 0) {
                    needed |= 1 << index;
                }
            }
            drop(keys);
            let mut shown = active;
            borrow_children(&mut self.children, &self.empty, &split, needed, 0, &[], &mut |pages| {
                let mut hosts = Vec::with_capacity(slots.len());
                let mut parts = Vec::new();
                let mut stamps = Vec::with_capacity(slots.len());
                for &(instance, index, part, origin) in &slots {
                    let ordinal = (needed & ((1_u64 << index) - 1)).count_ones() as usize;
                    let (frame, stamp, mask) = match pages[ordinal].content {
                        Ok(content) => content,
                        Err(error) => {
                            shown &= !(1 << index);
                            NativePage::hide_child(&mut self.root.reported, &snapshot, instance, error);
                            continue;
                        }
                    };
                    if split[index] != 0 && let Some(mut visible) = pages[ordinal].runs.part(Split { part, holds: split[index] }.hides()) {
                        visible.origin = origin;
                        parts.push((instance, visible));
                    }
                    shown |= mask;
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
                            blinks: &blinks,
                            dust: &dust,
                            hosted_parts: &parts,
                            grouped_media: self.root.exits.grouped(),
                            hosted_pictures: &self.root.slots,
                            hosted_samplings: &self.root.slot_samplings,
                            ..Default::default()
                        },
                    )
                    .with_scene_generation(generation)
                    .track_children(&mut self.revisions, &stamps)?;
                self.presenter
                    .update_scene(surface, scene.revision(), scene.frame(), None, self.runs.1.part(hides))?;
                for item in &self.presenter.recovery.omitted {
                    if snapshot.layout.layout.tree.nodes.get(item.element as usize).is_some() {
                        let id = snapshot.layout.identity(item.element).0;
                        self.root.reported.note(id, item.scope, super::failure_reason(item.error), log_page_failure);
                    }
                }
                self.dust_count = dust.len();
                self.root.reported.finish();
                self.active_children = shown;
                self.last = (shown == needed && !self.presenter.awaits && !self.root.scenes.awaits()).then_some(stamp);
                self.pending = self.presenter.scene.clone();
                Ok(())
            })
        })
        .ok_or(Error::Resource)?
    }

    fn token_wake(&self) -> Option<f64> {
        (self.root.tokens.moving || self.children.iter().enumerate().any(|(i, (_, _, page))| {
            self.active_children & (1 << i) != 0 && page.tokens.moving
        })).then_some(1. / 60.)
    }

    pub(crate) fn place(
        &mut self,
        handle: u64,
        surface: Surface,
        placing: Placing,
        clips: &[RoundedRect],
        split: Split,
    ) -> Result<bool, Error> {
        if !placing.is_valid() {
            return Err(Error::Geometry);
        }
        if !super::stage(|stage| stage.is_painting || self.root.redacting && stage.layers.is_in_panel()) {
            return self.draw(handle, surface).map(|()| true);
        }
        let (pose, shown, by) = placing.split(surface, placing.zoom == 1. && clips.is_empty());
        let scale = f64::from(surface.scale);
        let shift = [by.x, by.y].map(|v| (v * surface.scale).round().into());
        let page = Edges::frame(Frame { x: 0., y: 0., width: shown.width.into(), height: shown.height.into() }).device(scale, false);
        let clips = clips.iter().map(|clip| clip.moved_back(shift)).filter(|clip| clip.reaches(page));
        let scene = self.compose(handle, shown, split.hides(), pose, clips.clone())?;
        for part in 1..=if split.part == 0 { split.holds.checked_ilog2().unwrap_or(0) as usize } else { 0 } {
            if !split.holds(part) || part > 1 && !self.runs.1.has(part) {
                self.others.iter_mut().skip(part - 1).take(1).for_each(|other| *other = Default::default());
            } else {
                self.turn(part);
                let composed = self.compose(handle, shown, Split { part, ..split }.hides(), pose, clips.clone());
                self.turn(part);
                composed?;
            }
        }
        if let Some(delay) = self.token_wake() {
            crate::desktop::window::loom_host_wake(delay);
        }
        let bounds = super::rect(placing.x, placing.y, surface.width * placing.zoom, surface.height * placing.zoom);
        if self.presenter.clips.is_empty() || by.background & 255 == 0 {
            return self.put(&scene, bounds, by);
        }
        let before = super::stage(|stage| (stage.is_painting && stage.blend.is_none()).then_some(stage.frame.items.len())).ok_or(Error::Effect)?;
        self.presenter.back(bounds, shift, by.background, by.opacity)?;
        let shown = self.put(&scene, bounds, Placing { background: 0, ..by });
        if shown.is_err() {
            super::stage(|stage| {
                stage.frame.items.truncate(before);
                stage.layers.forget(before);
            });
        }
        shown
    }

    fn turn(&mut self, part: usize) {
        if part > 0 {
            let count = self.others.len().max(part);
            self.others.resize_with(count, Default::default);
            let other = &mut self.others[part - 1];
            std::mem::swap(&mut self.presenter, &mut other.0);
            std::mem::swap(&mut self.last, &mut other.1);
        }
    }

    fn compose(&mut self, handle: u64, surface: Surface, hides: planes::Hidden, pose: super::Pose, clips: impl Iterator<Item = RoundedRect> + Clone) -> Result<Scene, Error> {
        let turns = std::mem::replace(&mut self.presenter.hides, hides) != hides;
        if turns {
            self.presenter.last = None;
        }
        if self.presenter.pose(pose, clips) || turns {
            self.last = None;
        }
        self.draw(handle, surface)?;
        let scene = self.take().ok_or(Error::Resource)?;
        if self.presenter.reads_below { Err(Error::Effect) } else { Ok(scene) }
    }

    pub(super) fn put(&self, scene: &Scene, bounds: gpui::Bounds<gpui::Pixels>, Placing { x, y, opacity, background, .. }: Placing) -> Result<bool, Error> {
        let background = super::faded(background, opacity);
        let by = gpui::point(gpui::px(x), gpui::px(y));
        let (zooms, is_seen, wait) = super::stage(|stage| {
            if !(stage.is_painting || self.root.redacting && stage.layers.is_in_panel()) || stage.blend.is_some() {
                return Err(Error::Effect);
            }
            let outer = *stage.clips.last().ok_or(Error::Geometry)?;
            let shown = outer.intersect(&bounds);
            let before = stage.frame.items.len();
            let stops = stage.frame.stops.len();
            let scales = stage.text_scales[0].len();
            let specks = scene.frame.as_ref().map_or(0, |f| f.specks);
            let mut zooms = false;
            if before + scene.items().len() + usize::from(background & 255 != 0)
                > super::super::MAX_ITEMS
                || stage.frame.specks + specks > super::super::MAX_ITEMS
            {
                return Err(Error::Limit);
            }
            if background & 255 != 0 {
                stage.frame.items.push(super::Item {
                    clip: shown,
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
            let mut arcs = scene.arcs().iter().peekable();
            for (at, item) in scene.items().iter().enumerate() {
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
                    super::Shape::Path(path, fill) => match arcs.next_if(|arc| arc.item == at) {
                        Some(arc) => stage.arc_or_clear(arc, path, by),
                        None => stage.placed_path(path, fill, by, scene.stops()),
                    },
                    shape => super::super::replay::set_down(shape, by, &outer, stage.scale, |at, len| {
                        let next = stage.frame.stops.len() as u32;
                        stage.frame.stops.extend_from_slice(
                            &scene.stops()[at as usize..at as usize + len as usize],
                        );
                        next
                    }),
                };
                let Some(mut shape) = shape else {
                    stage.frame.items.truncate(before);
                    stage.frame.stops.truncate(stops);
                    stage.layers.forget(before);
                    stage.text_scales[0].truncate(scales);
                    return Err(Error::Effect);
                };
                if let super::Shape::Text(_, _, _, _, scale, is_zooming, ..) = &mut shape {
                    *is_zooming = stage.zooms(*scale);
                    zooms |= *is_zooming;
                }
                stage.frame.items.push(super::Item {
                    clip,
                    shape,
                    curve: item.curve,
                });
            }
            stage.frame.specks += specks;
            stage.frame.page_text.push(self.presenter.blocks.clone());
            stage.put_arcs(scene, by);
            stage.put_blinks(scene, by, outer, opacity);
            Ok((zooms, !shown.is_empty(), stage.put_cycles(scene)))
        })?;
        if let Some(wait) = wait {
            crate::desktop::window::loom_host_wake(wait);
        }
        if zooms {
            super::super::loom_host_redraw();
        }
        Ok(is_seen)
    }

    pub(crate) fn plays(&self) -> bool {
        self.root.plays()
            || self.children.iter().enumerate().any(|(i, (_, _, page))| self.active_children & (1 << i) != 0 && page.plays())
    }

    pub(crate) fn wait(&self, handle: u64, time: f64) -> f64 {
        let children = self.children.iter().enumerate();
        let shown = children.filter(|(slot, _)| self.active_children & (1 << slot) != 0);
        let turns = self.presenter.turns && self.others.iter().all(|(other, _)| other.turns || other.hides == 0);
        std::iter::once(handle)
            .chain(shown.map(|(_, child)| child.1))
            .map(|page| loom_bridge::page_wait(page, time, turns).unwrap_or(0.))
            .fold(f64::INFINITY, f64::min)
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

fn child_key(key: &str, root: u64) -> (u64, &str) {
    key.strip_prefix('\u{1f}').and_then(|s| s.split_once(':'))
        .and_then(|(parent, name)| Some((parent.parse().ok()?, name))).unwrap_or((root, key))
}

#[derive(Clone, Copy)]
struct ChildFrame<'a> {
    runs: &'a Runs,
    key: (u64, &'a str),
    content: Result<(loom_render::runtime::RuntimeFrame<'a>, Revision, u64), Error>,
}

fn borrow_children(
    children: &mut [(String, u64, NativePage)],
    empty: &[String],
    split: &[u32; 64],
    active: u64,
    index: usize,
    previous: &[ChildFrame<'_>],
    draw: &mut dyn FnMut(&[ChildFrame<'_>]) -> Result<(), Error>,
) -> Result<(), Error> {
    let Some(((name, handle, page), rest)) = children.split_first_mut() else {
        return draw(previous);
    };
    if active & 1 == 0 {
        return borrow_children(rest, empty, split, active >> 1, index + 1, previous, draw);
    }
    let key = child_key(name, 0);
    let mut descend = |child: ChildFrame<'_>| {
        let mut frames = Vec::with_capacity(previous.len() + 1);
        frames.extend_from_slice(previous);
        frames.push(child);
        borrow_children(rest, empty, split, active >> 1, index + 1, &frames, draw)
    };
    let find = |source: &str| previous.iter().find(|c| c.key == (*handle, source));
    let prepared = loom_bridge::with_painted_page(*handle, |snapshot| {
        let display;
        let snapshot = if let Some(part) = page.presentation {
            display = part.display(&snapshot).ok_or(Error::Resource)?;
            Snapshot { display: &display, ..snapshot }
        } else { snapshot };
        {
            let _child = crate::desktop::media::named_pictures::ChildImages::enter(*handle);
            page.prepare(&snapshot, |source| find(source).is_some() || empty.iter().any(|s| s == source))?;
        }
        let snapshot = protection::snapshot(&snapshot, page.public.as_ref());
        let paint = PagePaint::new(snapshot.session);
        let mut slots = Vec::new();
        let mut mask = 1_u64 << index;
        for entry in paint.presented_media(snapshot.layout, snapshot.display) {
            let (layer, slot) = entry?;
            if page.attached.contains(&snapshot.layout.identity(layer.element).0) { continue; }
            if let Some(child) = find(&slot.source) {
                match child.content {
                    Ok((frame, stamp, children)) => {
                        mask |= children;
                        slots.push((layer.instance, frame, stamp));
                    }
                    Err(error) => NativePage::hide_child(&mut page.reported, &snapshot, layer.instance, error),
                }
            } else if !slot.source.is_empty()
                && page
                    .slots
                    .binary_search_by_key(&layer.instance, |p| p.0)
                    .is_err()
                && !empty.iter().any(|s| s == slot.source.as_ref())
            {
                NativePage::omit(&mut page.reported, &snapshot, layer.element, "pending hosted slot");
            }
        }
        slots.sort_unstable_by_key(|entry| entry.0);
        let hosts: Vec<_> = slots.iter().map(|&(instance, page, _)| HostedPage { instance, page }).collect();
        let stamps: Vec<_> = slots.iter().map(|&(instance, _, stamp)| (instance, stamp)).collect();
        let scene: PageScene<'_> = page.resources.scene(
            &snapshot,
            Prepared {
                background: page.background,
                presented_origin: page.presentation.map_or([0.; 2], |p| p.origin),
                hosted: &hosts,
                grouped_media: page.exits.grouped(),
                hosted_pictures: &page.slots,
                hosted_samplings: &page.slot_samplings,
                ..Default::default()
            },
        ).with_scene_generation(page.generation()).track_children(&mut page.revisions, &stamps)?;
        page.reported.finish();
        let mut runs = Runs::default();
        if split[index] != 0 {
            let projections: Vec<_> = page.projections.iter().enumerate().map(|(i, p)| (p.root, p.foreground, 31 - i)).collect();
            runs.read_presented(snapshot.session, snapshot.display.drawing(), snapshot.layout.raised_in_scrolls(), &projections);
        }
        Ok(descend(ChildFrame { key, runs: &runs, content: Ok((scene.frame(), scene.revision(), mask)) }))
    }).unwrap_or(Err(Error::Resource));
    match prepared {
        Ok(result) => result,
        Err(error) => descend(ChildFrame { key, runs: &Runs::default(), content: Err(error) }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::Shape;
    use crate::desktop::media::{named_pictures::{HostPicture, loom_host_page_image_source}, tests::exclusive};
    use loom_render::{
        list::Trust,
        runtime::{Page, PageSurface, Scroll, Size},
    };
    use safer_ffi::prelude::char_p;
    use std::cell::Cell;

    thread_local! {
        static READY: Cell<HostPicture> = Cell::default();
        static ASKED: Cell<usize> = const { Cell::new(0) };
    }

    extern "C" fn answer(_: char_p::Raw, _: char_p::Raw, _: f64, _: f64, _: f64, _: u32) -> HostPicture {
        ASKED.set(ASKED.get() + 1);
        READY.get()
    }

    #[test]
    fn closed_pages_release_capacity_between_window_frames() {
        let mut cache = DesktopPages::default();
        let handles = [(); 65].map(|_| loom_bridge::keep(|_| 0, || Some(())).id);
        for id in &handles[..64] {
            cache.page(*id).unwrap();
        }
        assert!(matches!(cache.page(handles[64]), Err(Error::Limit)));
        assert!(loom_bridge::loom_bridge_free(handles[0]));
        cache.page(handles[64]).unwrap();
        assert_eq!(cache.pages.len(), 64);
        for id in &handles[1..] {
            cache.page(*id).unwrap();
            assert!(loom_bridge::loom_bridge_free(*id));
        }
    }

    #[test]
    fn a_page_with_particles_that_rust_cannot_draw_is_refused() {
        for (hex, is_drawn) in [
            ("4c4f4f4d060002000962697274685261746501010100000000000119000152000800030a00000000070000", true),
            ("4c4f4f4d0600030005696d61676508666972652e736b7301010100000000000119000152000800050200000000070000", false),
        ] {
            let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
            let surface = PageSurface { viewport: Size { width: 40., height: 40. }, ..Default::default() };
            let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut DesktopMeasurer::new(1.)).unwrap();
            let prepared = NativePage::default().prepare(&page.snapshot().unwrap(), |_| false);
            assert!(if is_drawn { prepared.is_ok() } else { matches!(prepared, Err(Error::Effect)) }, "{hex}");
        }
    }

    #[test]
    fn unsupported_decoration_between_live_rows_keeps_their_scene_and_input() {
        use loom_render::runtime::{PageInput, Point, Tap, TimedInput};

        let _guard = exclusive();
        let data = bytes(concat!(
            "4c4f4f4d06000600046869747304626c756505696d61676508666972652e736b730372656401010300010103000002030100",
            "0003020600030100000314060002010000000100000106110004110005020a0003a0010b000350230300001100030a0003a0",
            "010b00035052000800050400110004110005050a0003a0010b000350230301000500010b0003a00600000001010003000400",
            "0102030c00000104050000070000",
        ));
        let mut rows = Rows::open(&data);
        rows.scroll(0.);
        assert_eq!(rows.native.reported.len(), 1);
        rows.scroll(0.);
        assert_eq!(rows.native.reported.len(), 1);
        assert!(rows.presenter.scene.as_ref().unwrap().items().len() >= 2);
        let mut time = 0.;
        for (instance, hits) in [(2, 1), (4, 11)] {
            let frame = rows.page.control_frame(instance).unwrap();
            let point = Point { x: frame.x + frame.width / 2., y: frame.y + frame.height / 2. };
            time += 1.;
            let click = [
                TimedInput { time, event: PageInput::ClickPress { point, clicks: 1 } },
                TimedInput { time: time + 0.1, event: PageInput::Release { point, window_local: None, cancelled: false } },
            ];
            let (snapshot, _) = rows.page.step_inputs(&[], &click, PageSurface { now: time + 0.1, ..window() }, &mut rows.host, |_, _, _| Tap::default()).unwrap();
            assert_eq!(snapshot.session.values().integer(snapshot.session.state()[0]), Some(hits));
        }
        use loom_render::runtime::WheelPhase;
        let viewport = Size { width: 100., height: 84. };
        let surface = PageSurface { viewport, now: time + 0.2, ..window() };
        rows.page.step(&[], &[], surface, &mut rows.host).unwrap();
        let top = rows.page.control_frame(2).unwrap();
        let point = Point { x: top.x + top.width / 2., y: top.y + top.height / 2. };
        let wheel = |phase, momentum| PageInput::Wheel { point, dx: 0., dy: -6., phase, momentum, precise: true, modifiers: 0, inverted: false };
        let mut positions = vec![top.y];
        for (i, event) in [
            wheel(WheelPhase::Changed, WheelPhase::None),
            wheel(WheelPhase::None, WheelPhase::Began),
            wheel(WheelPhase::None, WheelPhase::Changed),
        ].into_iter().enumerate() {
            let now = surface.now + (i + 1) as f64 / 60.;
            let (snapshot, _) = rows.page.step_inputs(&[], &[TimedInput { time: now, event }], PageSurface { now, ..surface }, &mut rows.host, |_, _, _| Tap::default()).unwrap();
            rows.native.prepare(&snapshot, |_| false).unwrap();
            let scene = rows.native.resources.scene(&snapshot, Prepared::default()).with_scene_generation(rows.native.generation());
            let screen = Surface { width: viewport.width as f32, height: viewport.height as f32, scale: 1., effects: false };
            rows.presenter.update(screen, scene.revision(), scene.frame()).unwrap();
            assert!(rows.presenter.scene.as_ref().unwrap().items().len() >= 2);
            assert_eq!(rows.native.reported.len(), 1);
            positions.push(rows.page.control_frame(2).unwrap().y);
        }
        assert!(positions.windows(2).all(|p| p[1] < p[0]), "{positions:?}");
        rows.now = time + 1.;
        rows.scroll(10.);
        let kept = rows.presenter.scene.as_ref().unwrap().items().len();
        assert!(kept >= 2);
        let invalid = Surface { width: 100., height: 200., scale: 0., effects: false };
        let rev = rows.presenter.last.unwrap().1;
        assert_eq!(rows.presenter.update(invalid, rev, super::super::DisplayList::default()), Err(Error::Surface));
        assert_eq!(rows.presenter.scene.as_ref().unwrap().items().len(), kept);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn an_unsupported_child_does_not_reject_the_parent_or_block_its_replacement() {
        use crate::desktop::window::tests::open_page;
        let _guard = exclusive();
        let parent = open_page("4c4f4f4d040004000723666630303030056368696c6407233030303066660000000000041100030a0003a0010b00033011000501001700031d0005020a0003a0010b000330001100030a0003a0010b000330110005030000000101000300030001020300000700", 1., false, false);
        let broken = open_page("4c4f4f4d0600030005696d61676508666972652e736b7301010100000000000119000152000800050200000000070000", 1., false, false);
        let working = open_page("4c4f4f4d0400020007233030666630300000000000011100030a0003a0010b00033011000501000000000700", 1., false, false);
        let mut pages = DesktopPages::default();
        let mut draw = |child| {
            pages.begin_at(0.);
            assert!(pages.child("child", child, 0, false));
            pages.draw(parent, Surface { width: 200., height: 100., scale: 1., effects: false }).unwrap();
            let items = pages.take().unwrap().items().len();
            let page = pages.last().unwrap();
            (items, page.active_children, page.root.reported.len(), page.root.reported.occurrences())
        };
        let first = draw(broken);
        assert!(first.0 >= 2);
        assert_eq!(first, (first.0, 0, 1, 1));
        assert_eq!(draw(broken), (first.0, 0, 1, 2));
        let restored = draw(working);
        assert!(restored.0 > first.0);
        assert_eq!(restored, (restored.0, 1, 0, 0));
        assert!(loom_bridge::loom_bridge_free(working));
        assert_eq!(draw(working), first);
        assert!(loom_bridge::loom_bridge_free(broken) && loom_bridge::loom_bridge_free(parent));
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_cut_arc_next_to_a_blink_still_needs_its_page() {
        use crate::desktop::window::tests::open_page;
        let _guard = exclusive();
        let handle = open_page(concat!(
            "4c4f4f4d04000300047469636b0a746f704c656164696e67000000000004200005760000770003080a0003500b000350",
            "2c000310000200040a0003500b000350130003282a000201001700041d0005010a0003080b0003182c0003a001000200",
            "01020005020201020300000700",
        ), 1., false, false);
        let time = 10.15_f64;
        let tick = [b"LPI0".as_slice(), &time.to_le_bytes()].concat();
        assert_eq!(loom_bridge::loom_page_advance(handle, tick.as_ptr(), tick.len()).state, 0);
        let mut pages = DesktopPages::default();
        pages.frame();
        pages.begin_at(time);
        pages.blink("tick", 0xff0000ff, 10., 0.5);
        pages.draw(handle, Surface { width: 200., height: 100., scale: 1., effects: false }).unwrap();
        let scene = pages.last().unwrap().presenter.scene.as_ref().unwrap();
        assert!(scene.has_parts() && scene.arcs().is_empty());
        assert!(pages.wait(handle, time).is_finite());
        assert!(loom_bridge::loom_bridge_free(handle));
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_running_effect_is_left_out_of_the_public_scene_of_a_protected_page() {
        use crate::desktop::window::tests::open_page;
        use loom_render::runtime::effects::{Options, Plan, Running};
        let _guard = exclusive();
        let handle = open_page("4c4f4f4d0400030007236666303030300723303066663030000000000004110003110005010a00033c0b00033c00020001a400020100110003110005020a00033c0b00033c000100000201020300000700", 1., false, false);
        let plan = Plan::play(loom_render::Frame { x: 0., y: 0., width: 60., height: 60. }, &Options::default(), false).unwrap();
        let running = [Running::new(1 << 63 | 9, "frames:fx:loop", plan, 0.)];
        loom_bridge::with_page_snapshot(handle, |s| {
            let own = Snapshot { effects: &running, ..s };
            assert_eq!(protection::snapshot(&own, None).effects.len(), 1);
            assert!(protection::snapshot(&own, Some(own.display)).effects.is_empty());
        }).unwrap();
        assert!(loom_bridge::loom_bridge_free(handle));
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_guarded_group_only_reaches_a_confirmed_surface() {
        use crate::desktop::window::tests::open_page;
        let _guard = exclusive();
        let handle = open_page("4c4f4f4d0400030007236666303030300723303066663030000000000004110003110005010a00033c0b00033c00020001a400020100110003110005020a00033c0b00033c000100000201020300000700", 1., false, false);
        let surface = Surface { width: 200., height: 100., scale: 1., effects: false };
        let mut pages = DesktopPages::default();
        for (step, covered) in [false, true, true, false, false, true, false].into_iter().enumerate() {
            if step == 2 {
                let config = crate::desktop::window::tests::page_config(2., 0, &[]);
                assert_eq!(loom_bridge::loom_page_advance(handle, config.as_ptr(), config.len()).state, 0);
                loom_bridge::with_page_snapshot(handle, |s| {
                    assert!(s.display.drawing().is_some() && s.display.layers.is_empty());
                }).unwrap();
            }
            pages.frame();
            pages.confirm_shield(covered);
            pages.draw(handle, surface).unwrap();
            assert!(pages.is_guarded());
            let (scene, source) = pages.finish_frame(Scene::default(), |_| None);
            assert!(source.is_none());
            let colors = scene.items().iter().filter_map(|item| match &item.shape {
                Shape::Quad(_, _, super::super::Fill::Solid(color), ..) => Some(*color),
                _ => None,
            }).collect::<Vec<_>>();
            assert!(colors.contains(&super::super::rgba(0x00ff00ff).into()), "{colors:?}");
            assert_eq!(colors.contains(&super::super::rgba(0xff0000ff).into()), covered, "{colors:?}");
        }
        assert!(loom_bridge::loom_bridge_free(handle));
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_group_reused_for_a_private_row_keeps_its_public_neighbor() {
        use crate::desktop::window::tests::{open_page, page_config};
        let _guard = exclusive();
        let handle = open_page("4c4f4f4d040004000468656c64072366663030303007233030666630300001010100010101000005110003110005020a00033c0b00033c00020001a401000100110003110005030a00033c0b00033c00020001160004000000000000e83f01020100000201030400000700", 1., false, false);
        let mut pages = DesktopPages::default();
        for held in [true, false, true, true, false] {
            let mut config = page_config(1., 0, &[]);
            config.truncate(config.len() - 10);
            config.extend([6, 1, 0, 0, 0, 6, 3, 0, 0, 0]);
            config.extend([3, 0, 0, 0, 0, 0, 0, 0, 0].repeat(2));
            config.extend([if held { 2 } else { 1 }, 6, 0, 0, 0, 0]);
            assert_eq!(loom_bridge::loom_page_advance(handle, config.as_ptr(), config.len()).state, 0);
            pages.frame();
            pages.draw(handle, Surface { width: 200., height: 100., scale: 1., effects: false }).unwrap();
            assert_eq!(pages.is_guarded(), held);
            let (scene, _) = pages.finish_frame(Scene::default(), |_| None);
            assert!(!scene.items().is_empty());
            let private = scene.items().iter().any(|item| matches!(&item.shape,
                Shape::Quad(_, _, super::super::Fill::Solid(color), ..) if *color == super::super::rgba(0xff0000ff).into()));
            assert_eq!(private, !held);
        }
        assert!(loom_bridge::loom_bridge_free(handle));
    }

    #[cfg(feature = "capture")]
    #[test]
    fn guarded_rows_keep_their_viewport_when_scrolling() {
        use crate::desktop::window::tests::{open_page, page_config};
        let _guard = exclusive();
        let handle = open_page(concat!(
            "4c4f4f4d04000200072366663030303000000002010200050200000308060400030006050005110003110005010a0003",
            "500b00030800020001a4010101001000022700063c03000302030403060308030a030c030e0310031203140316031803",
            "1a031c031e03200322032403260328032a032c032e03300332033403360338033a033c033e0340034203440346034803",
            "4a034c034e03500352035403560358035a035c035e03600362036403660368036a036c036e0370037203740376280100",
            "01010000010100030001020c000001030400000700",
        ), 1., false, false);
        let mut pages = DesktopPages::default();
        for covered in [false, true, false] {
            for distance in [20_i64, -20] {
                let mut config = page_config(1., 0, &[]);
                config.truncate(config.len() - 5);
                config.extend([6, 1, 0, 0, 0, 6, 2, 0, 0, 0]);
                for n in [0, distance] { config.push(3); config.extend(n.to_le_bytes()); }
                assert_eq!(loom_bridge::loom_page_advance(handle, config.as_ptr(), config.len()).state, 0);
                pages.frame();
                pages.confirm_shield(covered);
                pages.draw(handle, Surface { width: 200., height: 100., scale: 1., effects: false }).unwrap();
                assert!(pages.is_guarded());
                let (scene, _) = pages.finish_frame(Scene::default(), |_| None);
                let shown = scene.items().iter().filter(|item| matches!(&item.shape,
                    Shape::Quad(_, _, super::super::Fill::Solid(color), ..) if *color == super::super::rgba(0xff0000ff).into())).count();
                assert_eq!(shown, if covered { 25 } else if distance > 0 { 19 } else { 18 });
            }
        }
        assert!(loom_bridge::loom_bridge_free(handle));
    }

    #[cfg(feature = "capture")]
    #[test]
    fn only_a_rejected_surface_can_reuse_the_last_public_scene() {
        use crate::desktop::window::tests::open_page;
        let _guard = exclusive();
        let handle = open_page("4c4f4f4d0400020007233030666630300000000000011100030a0003a0010b00033011000501000000000700", 1., false, false);
        let surface = Surface { width: 200., height: 100., scale: 1., effects: false };
        let mut pages = DesktopPages::default();
        pages.frame();
        pages.draw(handle, surface).unwrap();
        let (original, source) = pages.finish_frame(Scene::default(), |_| None);
        assert!(original.len() > 0 && source.is_some());
        for _ in 0..2 {
            pages.frame();
            let error = pages.draw(handle, Surface { scale: 0., ..surface }).unwrap_err();
            assert_eq!(error, Error::Surface);
            pages.failed(handle, error);
            let (held, key) = pages.finish_frame(Scene::default(), |candidate| (Some(candidate) == source).then(|| original.clone()));
            assert!(held.looks_like(&original));
            assert_eq!(key, source);
        }
        assert_eq!(pages.failures[&handle].2, 2);
        pages.failed(0, Error::Resource);
        pages.failed(handle, Error::Surface);
        assert_eq!(pages.failures[&handle].2, 3);
        use crate::desktop::stage;
        let placing = Placing { x: 0., y: 0., zoom: 1., opacity: 1., is_flat: false, background: 0 };
        pages.frame();
        stage::begin(stage::rect(0., 0., 200., 100.), 1.);
        assert!(pages.place(handle, surface, placing).unwrap());
        let scene = stage::end();
        let (stage, source) = pages.finish_frame(scene, |_| None);
        assert!(stage.len() > 0 && source.is_some());
        pages.frame();
        let error = pages.place(handle, Surface { scale: 0., ..surface }, placing).unwrap_err();
        pages.failed(handle, error);
        let (held, _) = pages.finish_frame(Scene::default(), |key| (source == Some(key)).then(|| stage.clone()));
        assert!(held.looks_like(&stage));
        pages.frame();
        pages.draw(handle, surface).unwrap();
        assert!(!pages.failures.contains_key(&handle));
        pages.pages[pages.last.unwrap()].2.root.guarded = true;
        assert!(pages.finish_frame(Scene::default(), |_| unreachable!()).1.is_none());
        pages.frame();
        assert_eq!(pages.finish_frame(Scene::default(), |_| unreachable!()).0.len(), 0);
        assert!(loom_bridge::loom_bridge_free(handle));
        pages.frame();
        let error = pages.draw(handle, Surface { scale: 0., ..surface }).unwrap_err();
        pages.failed(handle, error);
        assert_eq!(pages.finish_frame(Scene::default(), |_| unreachable!()).0.len(), 0);
    }

    #[test]
    fn a_picture_that_comes_later_is_asked_for_again_and_drawn() {
        let _guard = exclusive();
        let hex = "4c4f4f4d040002000572697665720000000000020400031d0005010a0003500b000350000200020a0003500b00035001000100000700";
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let surface = PageSurface { viewport: Size { width: 40., height: 40. }, ..Default::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut DesktopMeasurer::new(1.)).unwrap();
        let snapshot = page.snapshot().unwrap();
        let (mut native, mut presenter) = (NativePage::default(), Presenter::default());
        let mut show = || {
            let again = native.asks_again();
            native.prepare(&snapshot, |_| false).unwrap();
            let scene = native.resources.scene(&snapshot, Prepared::default()).with_scene_generation(native.generation());
            let screen = Surface { width: 40., height: 40., scale: 1., effects: false };
            presenter.update(screen, scene.revision(), scene.frame()).unwrap();
            let items = presenter.scene.as_ref().unwrap().items();
            (again, items.iter().filter(|item| matches!(item.shape, Shape::Image(_))).count())
        };
        loom_host_page_image_source(Some(answer));
        let before = [show(), show()];
        let decoded = resources::DecodedPicture::rgba(2, 2, &[128; 16]).unwrap();
        READY.set(HostPicture { id: decoded.handle().unwrap(), width: 40., height: 40., ..Default::default() });
        let after = [show(), show()];
        loom_host_page_image_source(None);
        READY.take();
        assert_eq!(before, [(false, 0), (false, 0)]);
        assert_eq!(after, [(true, 1), (false, 1)]);
    }

    #[test]
    fn a_picture_that_comes_while_its_page_changes_is_drawn_in_that_frame() {
        let _guard = exclusive();
        let image = bytes("4c4f4f4d040002000572697665720000000000020400031d0005010a0003500b000350000200020a0003500b00035001000100000700");
        let media = [&b"LOOM\x04\0\x02\0\x16lottie:data:mock:still\0\0\0\0\0\x01"[..], &[loom_render::Kind::Media as u8, 0, 1, 29, 0, 5, 1, 0, 0, 0, 0, 7, 0]].concat();
        let decoded = resources::DecodedPicture::rgba(2, 2, &[128; 16]).unwrap();
        let picture = HostPicture { id: decoded.handle().unwrap(), width: 40., height: 40., ..Default::default() };
        let mut host = DesktopMeasurer::new(1.);
        let shown = [image, media].map(|document| {
            loom_host_page_image_source(Some(answer));
            let mut page = Page::open_bytes(&document, Trust::App, &[], &[], window(), &mut host).unwrap();
            let mut native = NativePage::default();
            let mut show = |snapshot: Snapshot<'_, '_>| {
                native.asks_at(Revision::from(&snapshot));
                native.prepare(&snapshot, |_| false).unwrap();
                (Revision::from(&snapshot), [native.pictures.missing.len(), native.slots.len()])
            };
            show(page.snapshot().unwrap());
            let before = show(page.snapshot().unwrap());
            READY.set(picture);
            let taller = PageSurface { viewport: Size { width: 100., height: 240. }, ..window() };
            let after = show(page.step(&[], &[], taller, &mut host).unwrap());
            loom_host_page_image_source(None);
            READY.take();
            assert_ne!(before.0, after.0);
            [before.1, after.1]
        });
        assert_eq!(shown, [[[1, 0], [0, 0]], [[0, 0], [0, 1]]]);
    }

    struct Rows<'a> {
        page: Page<'a>,
        host: DesktopMeasurer,
        native: NativePage,
        presenter: Presenter,
        now: f64,
    }

    struct Frame {
        asks_again: bool,
        asked: usize,
        kept: usize,
        pictures: std::collections::HashSet<gpui::ImageId>,
    }

    fn window() -> PageSurface {
        PageSurface { viewport: Size { width: 100., height: 200. }, ..Default::default() }
    }

    impl<'a> Rows<'a> {
        fn open(bytes: &'a [u8]) -> Self {
            let mut host = DesktopMeasurer::new(1.);
            let mut page = Page::open_bytes(bytes, Trust::App, &[], &[], window(), &mut host).unwrap();
            page.set_scene_only(true);
            Self { page, host, native: NativePage::default(), presenter: Presenter::default(), now: 0. }
        }

        fn scroll(&mut self, distance: f64) -> Frame {
            let instance = {
                let s = self.page.snapshot().unwrap();
                let scrolls = |&i: &usize| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll);
                (0..s.session.instances().len()).find(scrolls).unwrap() as u32
            };
            let snapshot = self.page.step(&[], &[Scroll { instance, distance }], PageSurface { now: self.now, ..window() }, &mut self.host).unwrap();
            ASKED.set(0);
            let asks_again = self.native.asks_again();
            let asked = ASKED.get();
            self.native.prepare(&snapshot, |_| false).unwrap();
            let scene = self.native.resources.scene(&snapshot, Prepared::default()).with_scene_generation(self.native.generation());
            let screen = Surface { width: 100., height: 200., scale: 1., effects: false };
            self.presenter.update(screen, scene.revision(), scene.frame()).unwrap();
            let items = self.presenter.scene.as_ref().unwrap().items();
            let pictures = items.iter().filter_map(|item| match &item.shape {
                Shape::Image(draw) => Some(draw.data.id),
                _ => None,
            }).collect();
            Frame { asks_again, asked, kept: snapshot.display.drawing().map_or(0, |scene| scene.kept_commands()), pictures }
        }
    }

    fn bytes(hex: &str) -> Vec<u8> {
        let hex = hex.trim();
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn hovering_one_button_damages_only_its_pixels() {
        use super::super::Damage;
        use loom_render::runtime::{PageEvent, PageInput, Point, SlotId, StateInput, Tap, TimedInput};

        let _guard = exclusive();
        let data = bytes(include_str!("../runtime/tests/fixtures/press-answers.txt"));
        let mut host = DesktopMeasurer::new(1.);
        let surface = PageSurface { viewport: Size { width: 100., height: 280. }, ..Default::default() };
        let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut host).unwrap();
        let mut native = NativePage::default();
        let mut presenter = Presenter::default();
        let screen = Surface { width: 100., height: 280., scale: 1., effects: false };
        let mut draw = |snapshot: Snapshot<'_, '_>| {
            native.prepare(&snapshot, |_| false).unwrap();
            let scene = native.resources.scene(&snapshot, Prepared::default()).with_scene_generation(native.generation());
            presenter.update(screen, scene.revision(), scene.frame()).unwrap()
        };
        let opened = draw(page.snapshot().unwrap());
        let taps = PageEvent::Set(SlotId(0), StateInput::Int(1));
        let unchanged = draw(page.step(&[taps], &[], surface, &mut host).unwrap());
        let event = PageInput::Hover { point: Point { x: 50., y: 60. }, leave_local: None, content_changed: false };
        let inputs = [TimedInput { time: 1., event }];
        let (snapshot, _) = page
            .step_inputs(&[], &inputs, PageSurface { now: 1., ..surface }, &mut host, |_, _, _| Tap::default())
            .unwrap();
        assert_eq!(
            [opened, unchanged, draw(snapshot)],
            [Damage::Full, Damage::None, Damage::Pixels { left: 0, top: 39, right: 100, bottom: 81 }]
        );
    }

    #[test]
    fn hovering_after_removing_a_shader_keeps_the_cached_program() {
        use super::super::Damage;
        use loom_render::runtime::{PageInput, Point, Tap, TimedInput};

        let _guard = exclusive();
        let data = bytes(concat!(
            "4c4f4f4d060017000573686f776e0723666630303030072330303030666604617267730576616c75650466616465077368616465",
            "727306636f6c6f7273046b696e64046c696e650770726f6772616d06736f75726365056c61796572016601670267760176016201",
            "6c017001729c014c4f4f4d5f4c415945525f454646454354286661646529207b0a20202020666c6f617432207630203d20666c6f",
            "6174322830293b0a202020207630203d20706f736974696f6e3b0a2020202072657475726e2068616c66342828666c6f61743428",
            "6c617965722e73616d706c652876302929202a20302e356629293b0a2020202072657475726e2068616c663428666c6f61743428",
            "3029293b0a7d0a0602040501070106060408090a0b0c050e0f100911041213141500010102000201000101010001010000000511",
            "0005110005020a0003c8010b0003507300050323030000110004110005020a0003c8010b00035087000800060005060013000001",
            "010f000126010101020000010100030002000304000008010802080303000600050d030408040601080506020604030003000600",
            "0602030c0300060203060604031203040603032203040602030803000602030004000000000000e03f0601035003000360060006",
            "00050d0302051600",
        ));
        let Rows { mut page, mut host, mut native, mut presenter, now: _ } = Rows::open(&data);
        let screen = Surface { width: 100., height: 200., scale: 1., effects: false };
        let mut draw = |snapshot: Snapshot<'_, '_>| {
            native.prepare(&snapshot, |_| false).unwrap();
            let scene = native.resources.scene(&snapshot, Prepared::default()).with_scene_generation(native.generation());
            let damage = presenter.update(screen, scene.revision(), scene.frame()).unwrap();
            (native.resources.effects.len(), native.scenes.generation(), damage)
        };
        assert_eq!(draw(page.snapshot().unwrap()), (1, 1, Damage::Full));
        let button = |page: &mut Page<'_>| {
            let frame = page.control_frame(1).unwrap();
            Point { x: frame.x + 50., y: frame.y + 20. }
        };
        let point = button(&mut page);
        let click = [
            TimedInput { time: 1., event: PageInput::ClickPress { point, clicks: 1 } },
            TimedInput { time: 1.1, event: PageInput::Release { point, window_local: None, cancelled: false } },
        ];
        let (removed, _) = page
            .step_inputs(&[], &click, PageSurface { now: 1.1, ..window() }, &mut host, |_, _, _| Tap::default())
            .unwrap();
        assert!(removed.display.drawing().unwrap().shaders.is_empty());
        draw(removed);
        let event = PageInput::Hover { point: button(&mut page), leave_local: None, content_changed: false };
        let (hovered, _) = page
            .step_inputs(&[], &[TimedInput { time: 2., event }], PageSurface { now: 2., ..window() }, &mut host, |_, _, _| Tap::default())
            .unwrap();
        let result = draw(hovered);
        assert!(matches!(result, (1, 1, Damage::Pixels { .. })), "{result:?}");
    }

    #[test]
    fn a_picture_that_comes_later_replaces_the_symbol_of_a_kept_row() {
        let _guard = exclusive();
        let bytes = bytes(include_str!("../runtime/tests/fixtures/kept-symbols.txt"));
        let mut rows = Rows::open(&bytes);
        loom_host_page_image_source(Some(answer));
        let symbols = [0., 2., 2., 2.].map(|distance| rows.scroll(distance));
        let decoded = resources::DecodedPicture::rgba(2, 2, &[128; 16]).unwrap();
        READY.set(HostPicture { id: decoded.handle().unwrap(), width: 16., height: 16., ..Default::default() });
        let pictures = [2., 2.].map(|distance| rows.scroll(distance));
        loom_host_page_image_source(None);
        READY.take();
        assert!(symbols[2..].iter().all(|frame| frame.kept > 0));
        assert_eq!(symbols.each_ref().map(|frame| (frame.asks_again, frame.asked, frame.pictures.len())), [(false, 0, 2), (false, 2, 2), (false, 2, 2), (false, 2, 2)]);
        assert_eq!(pictures.each_ref().map(|frame| (frame.asks_again, frame.pictures.len())), [(true, 1), (false, 1)]);
        assert!(pictures[0].pictures == pictures[1].pictures && pictures[0].pictures.is_disjoint(&symbols[3].pictures));
    }

    #[test]
    fn the_icon_of_an_open_row_stays_while_the_list_scrolls() {
        use loom_render::runtime::{PageInput, Point, TimedInput, WheelPhase as Phase};
        let _guard = exclusive();
        crate::desktop::text::tests::install_bundled();
        let bytes = bytes(include_str!("../runtime/tests/fixtures/open-row.txt"));
        let decoded = resources::DecodedPicture::rgba(2, 2, &[128; 16]).unwrap();
        READY.set(HostPicture { id: decoded.handle().unwrap(), width: 16., height: 16., ..Default::default() });
        loom_host_page_image_source(Some(answer));
        let mut rows = Rows::open(&bytes);
        let closed = [0., 2., 2.].map(|distance| rows.scroll(distance));
        let wheel = |rows: &mut Rows, phase, dx, dy| {
            rows.now += 0.016;
            let point = Point { x: 50., y: 100. };
            let event = PageInput::Wheel { point, dx, dy, phase, momentum: Phase::None, precise: true, modifiers: 0, inverted: true };
            rows.page.step_inputs(&[], &[TimedInput { time: rows.now, event }], PageSurface { now: rows.now, ..window() }, &mut rows.host, |_, _, _| Default::default()).unwrap();
        };
        for dx in [-20.; 3] {
            wheel(&mut rows, Phase::Changed, dx, 0.);
        }
        wheel(&mut rows, Phase::Ended, 0., 0.);
        rows.now += 1.;
        let open = [2., 2., 2.].map(|distance| rows.scroll(distance));
        wheel(&mut rows, Phase::Changed, 0., -20.);
        rows.now += 1.;
        let after = rows.scroll(2.);
        loom_host_page_image_source(None);
        READY.take();
        assert!(closed[2].kept > 0 && closed.iter().all(|frame| frame.pictures.is_empty()));
        assert_eq!(open.each_ref().map(|frame| frame.pictures.len()), [1; 3]);
        assert!(open.iter().all(|frame| frame.pictures == open[0].pictures) && after.pictures.is_empty());
    }

    #[test]
    fn the_host_is_asked_only_for_the_pictures_of_the_last_frame() {
        let _guard = exclusive();
        let bytes = bytes(include_str!("../runtime/tests/fixtures/kept-names.txt"));
        let mut rows = Rows::open(&bytes);
        loom_host_page_image_source(Some(answer));
        rows.scroll(0.);
        let frames: Vec<_> = (0..800).map(|_| rows.scroll(100.)).collect();
        loom_host_page_image_source(None);
        assert!(frames.iter().filter(|frame| frame.kept > 0).count() > 700);
        let asked = |frames: &[Frame]| frames.iter().map(|frame| frame.asked).max();
        let [first, last] = [&frames[..20], &frames[770..790]].map(asked);
        assert_eq!(first, last);
        assert!((1..=16).contains(&last.unwrap()), "{last:?} questions for a frame");
    }

    #[test]
    fn a_ready_child_slot_only_suppresses_the_picture_on_its_own_page() {
        let _guard = exclusive();
        let mut bytes = b"LOOM\x04\0\x02\0\x16lottie:data:mock:still\0\0\0\0\0\x01".to_vec();
        bytes.extend([loom_render::Kind::Media as u8, 0, 1, 29, 0, 5, 1, 0, 0, 0, 0, 7, 0]);
        let surface = PageSurface { viewport: Size { width: 64., height: 48. }, ..Default::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut DesktopMeasurer::new(1.)).unwrap();
        let snapshot = page.snapshot().unwrap();
        let (layer, _) = PagePaint::new(snapshot.session).presented_media(snapshot.layout, snapshot.display).next().unwrap().unwrap();
        let occurrence = snapshot.layout.identity(layer.element).0;
        let mut pages = DesktopPages::default();
        loom_host_page_image_source(Some(answer));
        let mut counts = Vec::new();
        for (child, mount) in [(12, Some(12)), (12, None), (13, Some(12)), (13, Some(13))] {
            pages.begin_at(0.);
            assert!(pages.child(if child == 12 { "first" } else { "second" }, child, 0, false));
            if let Some(owner) = mount { pages.child_ready(owner, occurrence); }
            let frame = pages.page(11).unwrap();
            ASKED.set(0);
            frame.root.prepare(&snapshot, |_| false).unwrap();
            let root_asks = ASKED.take();
            frame.children[0].2.prepare(&snapshot, |_| false).unwrap();
            counts.push((root_asks, ASKED.take()));
        }
        loom_host_page_image_source(None);
        assert_eq!(counts, [(1, 0), (1, 1), (1, 1), (1, 0)]);
    }

    #[test]
    fn one_attached_occurrence_keeps_the_other_picture_live() {
        let _guard = exclusive();
        let mut bytes = b"LOOM\x04\0\x02\0\x16lottie:data:mock:still\0\0\0\0\0\x03".to_vec();
        for _ in 0..2 {
            bytes.extend([loom_render::Kind::Media as u8, 0, 3, 29, 0, 5, 1, 10, 0, 3, 60, 11, 0, 3, 60, 0]);
        }
        bytes.extend([loom_render::Kind::ZStack as u8, 0, 0, 2, 0, 1, 2, 0, 0, 7, 0]);
        let surface = PageSurface { viewport: Size { width: 64., height: 48. }, ..Default::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut DesktopMeasurer::new(1.)).unwrap();
        let snapshot = page.snapshot().unwrap();
        let mut native = NativePage::default();
        loom_host_page_image_source(Some(answer));
        let slots: Vec<_> = PagePaint::new(snapshot.session).presented_media(snapshot.layout, snapshot.display)
            .map(|entry| snapshot.layout.identity(entry.unwrap().0.element).0).collect();
        assert_eq!(slots.len(), 2);
        assert_ne!(slots[0], slots[1]);
        ASKED.set(0);
        let mut counts = Vec::new();
        for ready in [&slots[..1], &slots[..], &slots[1..], &slots[..0]] {
            native.attached = ready.iter().copied().collect();
            native.pictures.attachments_changed();
            assert!(!native.asks_again());
            native.prepare(&snapshot, |_| false).unwrap();
            counts.push(ASKED.take());
        }
        loom_host_page_image_source(None);
        assert_eq!(counts, [1, 0, 1, 1]);
    }

    #[test]
    fn a_delayed_media_slot_is_resolved_once_per_pass_until_the_child_draws() {
        let _guard = exclusive();
        let mut bytes = b"LOOM\x04\0\x02\0\x16lottie:data:mock:still\0\0\0\0\0\x01".to_vec();
        bytes.extend([loom_render::Kind::Media as u8, 0, 1, 29, 0, 5, 1, 0, 0, 0, 0, 7, 0]);
        let surface = PageSurface { viewport: Size { width: 64., height: 48. }, ..Default::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut DesktopMeasurer::new(1.)).unwrap();
        let snapshot = page.snapshot().unwrap();
        let mut native = NativePage::default();
        loom_host_page_image_source(Some(answer));
        ASKED.set(0);
        native.prepare(&snapshot, |_| false).unwrap();
        assert_eq!(ASKED.take(), 1);
        assert!(!native.asks_again());
        native.prepare(&snapshot, |_| false).unwrap();
        let pending = ASKED.take();
        let (layer, _) = PagePaint::new(snapshot.session).presented_media(snapshot.layout, snapshot.display).next().unwrap().unwrap();
        native.attached.insert(snapshot.layout.identity(layer.element).0);
        native.prepare(&snapshot, |_| false).unwrap();
        assert!(!native.asks_again());
        let attached = ASKED.take();
        loom_host_page_image_source(None);
        assert_eq!((pending, attached), (1, 0));
    }

    #[test]
    fn a_delayed_media_slot_asks_again_when_its_picture_arrives() {
        let _guard = exclusive();
        let mut bytes = b"LOOM\x04\0\x02\0\x16lottie:data:mock:still\0\0\0\0\0\x01".to_vec();
        bytes.extend([loom_render::Kind::Media as u8, 0, 1, 29, 0, 5, 1, 0, 0, 0, 0, 7, 0]);
        let surface = PageSurface { viewport: Size { width: 64., height: 48. }, ..Default::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut DesktopMeasurer::new(1.)).unwrap();
        let snapshot = page.snapshot().unwrap();
        let mut native = NativePage::default();
        loom_host_page_image_source(Some(answer));
        native.prepare(&snapshot, |_| false).unwrap();
        let before = (native.asks_again(), native.slots.len());
        let decoded = resources::DecodedPicture::rgba(2, 2, &[128; 16]).unwrap();
        READY.set(HostPicture { id: decoded.handle().unwrap(), width: 64., height: 48., ..Default::default() });
        let again = native.asks_again();
        native.prepare(&snapshot, |_| false).unwrap();
        let after = (again, native.slots.len());
        loom_host_page_image_source(None);
        READY.take();
        assert_eq!(before, (false, 0));
        assert_eq!(after, (true, 1));
    }
}
