use crate::{
    Frame, TableRange,
    list::{BoxShape, DisplayList, Error, Picture, TextLine},
    runtime::{Align, Bindings, Display, DisplayLayer, PageLayout, Rgba},
};
use loom_runtime::display::ThumbGlass;

#[derive(Clone, Copy, Debug, Default)]
pub enum Content {
    #[default]
    Empty,
    Text(TableRange),
    Picture(u32),
    PlacedPicture(u32),
    Vector {
        picture: u32,
        drawing: u32,
    },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Instance {
    pub corners: Option<u32>,
    pub border: Option<u32>,
    pub content: Content,
    pub attachments: TableRange,
}

#[derive(Clone, Debug)]
pub struct SceneEffect {
    pub name: std::sync::Arc<str>,
    pub program: u32,
    pub words: std::sync::Arc<[u32]>,
    pub reaches: bool,
}

pub type SegmentLabel =
    fn(&str, f32, f32, [f32; 2], bool, bool) -> Option<(f32, Option<crate::scene_lens::Coverage>)>;

#[derive(Default)]
pub struct Prepared<'a> {
    pub background: u32,
    pub presented_origin: [f64; 2],
    pub blinks: &'a [(u32, crate::runtime::HostedBlink)],
    pub dust: &'a [(u32, &'a crate::word_dust::HostedDust)],
    pub segment_label: Option<SegmentLabel>,
    pub token_fields: &'a [(u32, crate::token_field::Layer)],
    pub steps: &'a [(u32, crate::step_fills::StepFills)],
    pub tooltip: Option<&'a crate::tooltip::TooltipDrawing>,
    pub edit_menus: &'a [crate::edit_menu::EditMenuDrawing],
    pub scene_pictures: &'a [(u32,u32)],
    pub shader_text: &'a [(u32, Vec<TextLine>)],
    pub effects: &'a [SceneEffect],
    pub vector_trust: Option<crate::list::Trust>,
    pub image_rows: Option<(&'a crate::page_images::PageImages, crate::list::Revision)>,
    pub text_rows: Option<(&'a crate::page_text::PageText, crate::list::Revision)>,
    pub text_display: Option<&'a Display>,
    pub grouped_media: &'a [(u64, crate::hosted_exit::MediaFrame)],
    pub departing_pictures: &'a [Picture],
    pub departing_before: &'a [(u32, Picture)],
    pub hosted_pictures: &'a [(u32, Picture)],
    pub hosted_samplings: &'a [(u32, crate::sampling::Sampling)],
    pub hosted: &'a [crate::runtime::HostedPage<'a>],
    pub hosted_parts: &'a [(u32, crate::planes::Part<'a>)],
    pub layout: Option<&'a PageLayout>,
    pub page: Option<crate::page_paint::PagePaint<'a>>,
    pub instances: &'a [Instance],
    pub corners: &'a [BoxShape],
    pub lines: &'a [TextLine],
    pub pictures: &'a [Picture],
    pub drawings: &'a [DisplayList<'a>],
}

impl Prepared<'_> {
    fn instance(&self, layer: &DisplayLayer) -> Result<Instance, Error> {
        self.instances
            .get(layer.instance as usize)
            .copied()
            .ok_or(Error::Index)
    }
}

impl Bindings for Prepared<'_> {
    fn background(&self) -> u32 { self.background }
    fn presented_origin(&self) -> [f64; 2] { self.presented_origin }
    fn blinks(&self) -> &[(u32, crate::runtime::HostedBlink)] { self.blinks }
    fn dust_layers(&self) -> &[(u32, &crate::word_dust::HostedDust)] { self.dust }

    fn token_field(&self, instance: u32) -> Option<&crate::token_field::Layer> {
        self.token_fields
            .iter()
            .find(|entry| entry.0 == instance)
            .map(|entry| &entry.1)
    }

    fn keeps(&self, commands: std::ops::Range<u32>) -> bool {
        self.text_rows.is_some_and(|(rows, _)| rows.keeps(&commands)) && self.image_rows.is_some_and(|(rows, _)| rows.keeps(&commands))
    }

    fn particle_art(&self, art: u32) -> Option<&crate::page_images::ImageAsset> {
        self.image_rows?.0.arts.get(art as usize)?.as_ref()
    }
    fn pattern_image(&self, pattern: u32) -> Option<&crate::page_images::ImageAsset> {
        self.image_rows?.0.patterns.get(pattern as usize)?.as_ref()
    }
    fn row_icon(&self, label: u32) -> Option<&crate::page_images::ImageAsset> {
        self.image_rows?.0.row_icons.get(&label)
    }
    fn mask_image(&self, operand: u32) -> Option<&crate::page_images::ImageAsset> {
        self.image_rows?.0.masks.get(&operand)
    }
    fn segment_icon(&self, element: u32, index: usize) -> Option<&crate::page_images::ImageAsset> {
        self.image_rows?.0.segment_icons.get(&(element, index))
    }

    fn segment_label(
        &self,
        text: &str,
        font: f32,
        scale: f32,
        point: [f32; 2],
        light: bool,
        read: bool,
    ) -> Option<(f32, Option<crate::scene_lens::Coverage>)> {
        self.segment_label?(text, font, scale, point, light, read)
    }

    fn previous_chart(&self, instance: u32) -> Option<(DisplayList<'_>, f64)> {
        let (previous, progress) = self.steps.iter().find(|p| p.0 == instance)?.1.previous.as_ref()?;
        Some((previous.list(), *progress))
    }

    fn step_fills(&self, instance: u32) -> Option<DisplayList<'_>> {
        self.steps.iter().find(|p| p.0 == instance).map(|p| p.1.list())
    }

    fn raises_thumbs(&self) -> bool {
        self.steps.iter().any(|p| p.1.glass.is_some())
    }

    fn raised_thumb(&self, instance: u32) -> Option<(ThumbGlass, DisplayList<'_>)> {
        self.steps.iter().find(|p| p.0 == instance)?.1.raised_thumb()
    }

    fn edit_menus(&self) -> &[crate::edit_menu::EditMenuDrawing] {
        self.edit_menus
    }

    fn tooltip(&self) -> Option<DisplayList<'_>> {
        self.tooltip.map(|tip| tip.list())
    }

    fn scene_picture(&self, instance: u32) -> Option<u32> {
        self.scene_pictures.iter().find(|p|p.0 == instance).map(|p|p.1)
    }

    fn shader_text(&self, instance: u32) -> Option<&[TextLine]> {
        self.shader_text.iter().find(|p| p.0 == instance).map(|p| p.1.as_slice())
    }

    fn effect(&self, name: &str) -> Option<&SceneEffect> {
        self.effects.iter().find(|effect| &*effect.name == name)
    }

    fn grouped_media(&self) -> &[(u64, crate::hosted_exit::MediaFrame)] {
        self.grouped_media
    }

    fn departing_pictures(&self) -> &[Picture] {
        self.departing_pictures
    }

    fn departing_before(&self) -> &[(u32, Picture)] {
        self.departing_before
    }

    fn hosted_pictures(&self) -> &[(u32, Picture)] {
        self.hosted_pictures
    }

    fn hosted_sampling(&self, instance: u32) -> crate::sampling::Sampling {
        self.hosted_samplings
            .binary_search_by_key(&instance, |s| s.0)
            .ok()
            .map_or(crate::sampling::Sampling::Linear, |i| self.hosted_samplings[i].1)
    }

    fn hosted_part(&self, instance: u32) -> Option<crate::planes::Part<'_>> {
        let index = self.hosted_parts.binary_search_by_key(&instance, |s| s.0).ok()?;
        Some(self.hosted_parts[index].1)
    }

    fn hosted_pages(&self) -> &[crate::runtime::HostedPage<'_>] {
        self.hosted
    }
    fn media_source(&self, layer: &DisplayLayer) -> Option<String> {
        self.page
            .as_ref()?
            .media_slot(layer)
            .ok()?
            .filter(|slot| !slot.source.is_empty())
            .map(|slot| slot.source.into_owned())
    }
    fn layout(&self) -> Option<&PageLayout> {
        self.layout
    }

    fn border(&self, layer: &DisplayLayer) -> Result<Option<DisplayList<'_>>, Error> {
        let Some(index) = self
            .instances
            .get(layer.instance as usize)
            .and_then(|i| i.border)
        else {
            return Ok(None);
        };
        self.drawings
            .get(index as usize)
            .copied()
            .map(Some)
            .ok_or(Error::Index)
    }

    fn corners(&self, layer: &DisplayLayer) -> Result<([f32; 4], bool), Error> {
        let index = self
            .instances
            .get(layer.instance as usize)
            .and_then(|i| i.corners);
        if index.is_none()
            && let (Some(layout), Some(page)) = (self.layout, self.page.as_ref())
        {
            let shape = page.corners(layout, layer)?;
            return Ok((shape.radii, shape.smooth));
        }
        let index = self.instance(layer)?.corners.ok_or(Error::Resource)?;
        let shape = self.corners.get(index as usize).ok_or(Error::Index)?;
        Ok((shape.radii, shape.smooth))
    }

    fn text_layer(
        &self,
        layer: &DisplayLayer,
    ) -> Option<Result<crate::page_text::TextLayer<'_>, Error>> {
        let (rows, expected) = self.text_rows?;
        if rows.revision() != Some(expected) {
            return Some(Err(Error::Resource));
        }
        Some(rows.layer(layer))
    }

    fn text(
        &self,
        layer: &DisplayLayer,
        _: Frame,
        _: Rgba,
        _: Align,
    ) -> Result<&[TextLine], Error> {
        if let Some((rows, expected)) = self.text_rows {
            if rows.revision() != Some(expected) {
                return Err(Error::Resource);
            }
            return rows.lines(layer);
        }
        let Content::Text(range) = self.instance(layer)?.content else {
            return Err(Error::Resource);
        };
        range.slice(self.lines).ok_or(Error::Index)
    }

    fn letters(&self, instance: u32, copy: u8) -> Result<crate::page_text::ShownLetters<'_>, Error> {
        let (rows, expected) = self.text_rows.ok_or(Error::Resource)?;
        if rows.revision() != Some(expected) { return Err(Error::Resource); }
        rows.letters(instance, copy)
    }

    fn text_clip(&self, layer: &DisplayLayer) -> Result<Option<crate::Frame>, Error> {
        let Some((rows, expected)) = self.text_rows else { return Ok(None) };
        if rows.revision() != Some(expected) { return Err(Error::Resource); }
        rows.clip(layer)
    }
    fn text_emoji(&self, layer: &DisplayLayer) -> Result<usize, Error> {
        let Some((rows, expected)) = self.text_rows else { return Ok(0) };
        if rows.revision() != Some(expected) { return Err(Error::Resource); }
        rows.emoji(layer)
    }
    fn text_backgrounds(&self, layer: &DisplayLayer) -> Result<&[crate::page_text::TextBackground], Error> {
        let Some((rows, expected)) = self.text_rows else { return Ok(&[]) };
        if rows.revision() != Some(expected) { return Err(Error::Resource); }
        rows.backgrounds(layer)
    }
    fn text_spoilers(&self, layer: &DisplayLayer) -> Result<&[crate::Frame], Error> {
        let Some((rows, expected)) = self.text_rows else { return Ok(&[]) };
        if rows.revision() != Some(expected) { return Err(Error::Resource); }
        rows.spoilers(layer)
    }
    fn text_display(&self) -> Option<&Display> {
        self.text_display
    }
    fn text_quotes(&self, layer: &DisplayLayer) -> Result<&[crate::page_text::QuoteBox], Error> {
        let Some((rows, expected)) = self.text_rows else { return Ok(&[]) };
        if rows.revision() != Some(expected) { return Err(Error::Resource); }
        rows.quotes(layer)
    }
    fn search_shift(&self, layer: &DisplayLayer) -> Result<f64, Error> {
        let Some((rows, expected)) = self.text_rows else { return Ok(0.) };
        if rows.revision() != Some(expected) { return Err(Error::Resource); }
        rows.shift(layer)
    }
    fn text_parts(&self, layer: &DisplayLayer) -> Result<crate::page_text::TextParts<'_>, Error> {
        let Some((rows, expected)) = self.text_rows else { return Ok(Default::default()) };
        if rows.revision() != Some(expected) { return Err(Error::Resource); }
        rows.parts(layer)
    }
    fn text_icons(&self, layer: &DisplayLayer) -> Result<&[crate::search_icon::IconMark], Error> {
        let Some((rows, expected)) = self.text_rows else { return Ok(&[]) };
        if rows.revision() != Some(expected) { return Err(Error::Resource); }
        rows.icons(layer)
    }
    fn reveal_bands(&self, instance: u32) -> Result<Option<&[crate::Frame]>, Error> {
        let Some((rows, expected)) = self.text_rows else { return Ok(None) };
        if rows.revision() != Some(expected) { return Err(Error::Resource); }
        rows.reveal_bands(instance)
    }
    fn attachments(&self, layer: &DisplayLayer) -> Result<&[Picture], Error> {
        if let Some((rows, expected)) = self.text_rows {
            if rows.revision() != Some(expected) {
                return Err(Error::Resource);
            }
            return rows.attachments(layer);
        }
        self.instance(layer)?
            .attachments
            .slice(self.pictures)
            .ok_or(Error::Index)
    }

    fn blurs_itself(&self, picture: u32) -> bool {
        self.image_rows.is_none_or(|(rows, _)| !rows.grouped.contains(&picture))
    }

    fn cuts_blur(&self, instance: u32) -> bool {
        self.image_rows.is_none_or(|(rows, _)| !rows.uncut.contains(&instance))
    }

    fn placed_picture(&self, layer: &DisplayLayer) -> Result<Option<DisplayList<'_>>, Error> {
        if let Some((rows, expected)) = self.image_rows {
            return rows.drawing(layer, expected).map(Some);
        }
        let Content::PlacedPicture(index) = self.instance(layer)?.content else {
            return Ok(None);
        };
        self.drawings
            .get(index as usize)
            .copied()
            .map(Some)
            .ok_or(Error::Index)
    }

    fn picture(&self, layer: &DisplayLayer, _: Frame) -> Result<Picture, Error> {
        let Content::Picture(index) = self.instance(layer)?.content else {
            return Err(Error::Resource);
        };
        self.pictures
            .get(index as usize)
            .copied()
            .ok_or(Error::Index)
    }

    fn vector_source(
        &self,
        layer: &DisplayLayer,
    ) -> Option<(&[crate::vector::VectorPicture<'_>], crate::list::Trust)> {
        if matches!(
            self.instances
                .get(layer.instance as usize)
                .map(|item| item.content),
            Some(Content::Vector { .. })
        ) {
            return None;
        }
        Some((
            self.page.as_ref()?.vectors,
            self.vector_trust.unwrap_or(crate::list::Trust::Untrusted),
        ))
    }
    fn vector(
        &self,
        layer: &DisplayLayer,
        _: Frame,
        id: u32,
        _: Rgba,
        _: Option<Rgba>,
    ) -> Result<DisplayList<'_>, Error> {
        let Content::Vector { picture, drawing } = self.instance(layer)?.content else {
            return Err(Error::Resource);
        };
        if picture != id {
            return Err(Error::Resource);
        }
        self.drawings
            .get(drawing as usize)
            .copied()
            .ok_or(Error::Index)
    }
}

#[derive(Default)]
pub struct PageResources {
    pub token_fields: Vec<(u32, crate::token_field::Layer)>,
    pub steps: Vec<(u32, crate::step_fills::StepFills)>,
    pub tooltip: Option<crate::tooltip::TooltipDrawing>,
    pub edit_menus: Vec<crate::edit_menu::EditMenuDrawing>,
    pub departing_pictures: Vec<Picture>,
    pub departing_before: Vec<(u32, Picture)>,
    pub scene_pictures: Vec<(u32,u32)>,
    pub shader_text: Vec<(u32, Vec<TextLine>)>,
    pub effects: Vec<SceneEffect>,
    pub text: crate::page_text::PageText,
    pub images: crate::page_images::PageImages,
}

impl PageResources {
    pub fn scene<'a>(
        &'a self,
        snapshot: &loom_runtime::page::Snapshot<'a, '_>,
        mut prepared: Prepared<'a>,
    ) -> PageScene<'a> {
        let revision = snapshot.into();
        prepared.steps = &self.steps;
        prepared.token_fields = &self.token_fields;
        prepared.tooltip = self.tooltip.as_ref();
        prepared.edit_menus = &self.edit_menus;
        prepared.departing_pictures = &self.departing_pictures;
        prepared.departing_before = &self.departing_before;
        prepared.scene_pictures = &self.scene_pictures;
        prepared.shader_text = &self.shader_text;
        prepared.effects = &self.effects;
        prepared.text_rows = Some((&self.text, revision));
        prepared.image_rows = Some((&self.images, revision));
        PageScene::new(snapshot, prepared)
    }
}

#[derive(Default)]
pub struct HostedRevisions {
    parent: Option<(u64, u64)>,
    children: Vec<(u32, crate::list::Revision)>,
    generation: u64,
}

impl HostedRevisions {
    pub fn apply(
        &mut self,
        root: crate::list::Revision,
        children: &[(u32, crate::list::Revision)],
    ) -> Result<crate::list::Revision, Error> {
        if children.len() > crate::list::MAX_COMMANDS {
            return Err(Error::Limit);
        }
        if children.windows(2).any(|p| p[0].0 >= p[1].0) {
            return Err(Error::Index);
        }
        let parent = (root.session, root.resources);
        if self.parent != Some(parent) || self.children != children {
            self.generation = self.generation.checked_add(1).ok_or(Error::Limit)?;
            self.parent = Some(parent);
            self.children.clear();
            self.children.extend_from_slice(children);
        }
        Ok(crate::list::Revision {
            resources: self.generation,
            ..root
        })
    }
}

pub struct PageScene<'a> {
    display: &'a crate::runtime::Display,
    revision: crate::list::Revision,
    bindings: Prepared<'a>,
}

impl<'a> PageScene<'a> {
    pub fn new(
        snapshot: &loom_runtime::page::Snapshot<'a, '_>,
        mut bindings: Prepared<'a>,
    ) -> Self {
        if let Some((_, expected)) = &mut bindings.text_rows {
            *expected = snapshot.into();
        }
        if let Some((_, expected)) = &mut bindings.image_rows {
            *expected = snapshot.into();
        }
        bindings.vector_trust = Some(snapshot.session.trust());
        bindings.layout = Some(snapshot.layout);
        bindings.text_display = Some(snapshot.display);
        bindings.page = Some(crate::page_paint::PagePaint::new(snapshot.session));
        Self {
            display: snapshot.display,
            revision: snapshot.into(),
            bindings,
        }
    }
    pub fn track_children(
        mut self,
        clock: &mut HostedRevisions,
        children: &[(u32, crate::list::Revision)],
    ) -> Result<Self, Error> {
        if self.bindings.hosted.len() != children.len()
            || !self
                .bindings
                .hosted
                .iter()
                .zip(children)
                .all(|(host, rev)| host.instance == rev.0)
        {
            return Err(Error::Index);
        }
        self.revision = clock.apply(self.revision, children)?;
        Ok(self)
    }
    pub fn with_scene_generation(mut self, generation: u64) -> Self {
        self.revision.resources = self.revision.resources.wrapping_add(generation);
        self
    }
    pub fn frame(&self) -> crate::runtime::RuntimeFrame<'_> {
        crate::runtime::RuntimeFrame {
            display: self.display,
            resources: &self.bindings,
        }
    }
    pub fn revision(&self) -> crate::list::Revision {
        self.revision
    }
}

impl From<&loom_runtime::page::Snapshot<'_, '_>> for crate::list::Revision {
    fn from(s: &loom_runtime::page::Snapshot<'_, '_>) -> Self {
        Self {
            session: s.session_id,
            display: s.revision,
            resources: s.resources,
        }
    }
}
