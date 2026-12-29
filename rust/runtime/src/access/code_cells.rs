use super::allowed::{Allowed, control};
use super::{AccessNode, Role};
use crate::controls::code_entry::{CodeCells as Places, CodeEntry};
use crate::display::DecimalCharacters;
use crate::format::fill;
use crate::layout::page::PageLayout;
use crate::model::Frame;
use crate::session::Session;
use crate::values::Result;

#[derive(Clone, Debug, PartialEq)]
pub struct CodeCell {
    pub label: String,
    pub value: Option<u8>,
    pub is_focused: bool,
    pub frame: Frame,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CodeCells {
    pub allowed: Allowed,
    pub items: Vec<CodeCell>,
}

pub(super) fn entry(session: &Session<'_>, page: &PageLayout, instance: u32, e: u32) -> Result<CodeEntry> {
    let (text, caret) = match page.active_code(instance) {
        Some((text, caret)) => (text.to_owned(), Some(caret)),
        None => (page.content(session, instance)?.0, None),
    };
    let identity = session.instances()[instance as usize].identity;
    let typed = page.codes.iter().find(|code| code.identity == identity);
    let mut entry = typed.map(|code| code.entry.clone()).unwrap_or_default();
    let _ = entry.resize(i32::from(page.layout.tree.style(e).columns.max(1)));
    let _ = entry.show(&DecimalCharacters, &text);
    entry.focused = caret.map(|offset| entry.cell(offset));
    Ok(entry)
}

pub fn code_cells(session: &Session<'_>, page: &PageLayout, node: &AccessNode) -> Result<CodeCells> {
    if node.role != Role::CodeField {
        return Ok(CodeCells::default());
    }
    let entry = entry(session, page, node.instance, node.element)?;
    let (key, fallback) = ("VoiceOver.Common.DigitOf", "Digit %d of %d");
    let translation = session.translated_text(key);
    let format = translation.as_deref().filter(|&name| name != key).unwrap_or(fallback);
    let size = page.layout.tree.n(node.element).frame;
    let count = page.layout.tree.style(node.element).columns.max(1);
    let places = Places::new(Frame { x: 0., y: 0., ..size }, count);
    let cells = entry.cells().iter().zip(places.frames()).enumerate();
    let items = cells.map(|(index, (&value, frame))| CodeCell {
        label: fill(format, &[(index + 1).to_string(), count.to_string()]).unwrap_or_else(|| format.to_owned()),
        value,
        is_focused: entry.focused == Some(index),
        frame,
    });
    Ok(CodeCells {
        allowed: control(session, node)?.only(&[Allowed::FOCUS, Allowed::REVEAL]),
        items: items.collect(),
    })
}
