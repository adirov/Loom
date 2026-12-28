use super::allowed::Allowed;
use super::AccessNode;
use crate::display::Scene;
use crate::layout::page::PageLayout;
use crate::model::Frame;
use crate::session::Session;
use crate::values::Result;

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub title: String,
    pub is_selected: bool,
    pub frame: Option<Frame>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Segments {
    pub allowed: Allowed,
    pub items: Vec<Segment>,
}

pub fn segments(session: &Session<'_>, page: &PageLayout, scene: Option<&Scene>, node: &AccessNode) -> Result<Segments> {
    Segments::for_item(session, page, scene, node.instance, node.focused, node.link.is_some())
}

impl Segments {
    pub fn for_item(session: &Session<'_>, page: &PageLayout, scene: Option<&Scene>, instance: u32, focused: bool, linked: bool) -> Result<Segments> {
        let Some(element) = page.element(instance as usize) else { return Ok(Segments::default()) };
        let Some((titles, _)) = page.segment_titles(element) else {
            return Ok(Segments::default());
        };
        let offset = scene.map_or(0., |scene| scene.segment_offset(page, element));
        let slots: Vec<_> = page.segment_layout(element).map(|layout| layout.slots(offset).collect()).unwrap_or_default();
        let requested = scene.and_then(|scene| scene.strip_state(page.identity(element)))
            .and_then(|strip| strip.choice.requested_id).filter(|_| titles.overlapping);
        let picked = requested.and_then(|id| titles.keys.iter().position(|&key| key == Some(id))).or_else(|| titles.picked());
        let items = titles.labels.iter().enumerate().map(|(index, title)| Segment {
            title: title.clone(),
            is_selected: picked == Some(index),
            frame: slots.get(index).copied(),
        });
        Ok(Segments {
            allowed: Allowed::for_item(session, instance, focused, linked)?.only(&[Allowed::PRESS, Allowed::MENU, Allowed::REVEAL]),
            items: items.collect(),
        })
    }
}
