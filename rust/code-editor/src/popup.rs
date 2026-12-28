use crate::geometry::{Point, Rect, Size};
use crate::range::NsRange;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorPopupLayout {
    Completion,
    Documentation,
    Signature,
}

impl EditorPopupLayout {
    pub const DOCUMENTATION_WIDTH: f64 = 400.0;

    pub fn documentation_size(fitting_height: f64) -> Size {
        Size { width: Self::DOCUMENTATION_WIDTH, height: 340f64.min(fitting_height) }
    }

    pub fn signature_width(measured: f64) -> f64 {
        560f64.min(280f64.max(measured + 16.0 + 20.0))
    }

    pub fn signature_size(width: f64, fitting_height: f64) -> Size {
        Size { width, height: 30f64.max(92f64.min(fitting_height)) }
    }

    /// Where a panel of `size` goes next to `anchor`, inside the screen or, without one, the parent.
    pub fn frame(self, size: Size, anchor: Rect, screen: Option<Rect>, parent: Rect) -> Rect {
        let completion = self == Self::Completion;
        let inset = if completion { -16.0 } else { -12.0 };
        let bounds = screen.unwrap_or_else(|| parent.inset_by(inset, inset));
        let gap = match self {
            Self::Completion => 3.0,
            Self::Documentation => 6.0,
            Self::Signature => 4.0,
        };
        let x = anchor.min_x() - if completion { 24.0 } else { 0.0 };
        let above = anchor.max_y() + gap;
        let below = anchor.min_y() - size.height - gap;
        let use_above = if completion { below < bounds.min_y() } else { above + size.height <= bounds.max_y() };
        let origin = Point {
            x: bounds.min_x().max(x).min(bounds.max_x() - size.width),
            y: bounds.min_y().max((if use_above { above } else { below }).min(bounds.max_y() - size.height)),
        };
        Rect::new(origin.x, origin.y, size.width, size.height)
    }
}

/// The kinds of a completion item; the name of a kind is its badge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    View,
    Component,
    Modifier,
    Token,
    State,
    Keyword,
    Function,
    String,
    Value,
    Pure,
    Action,
    Source,
    Async,
    Library,
    Timer,
    Type,
    Field,
    EnumCase,
}

impl ItemKind {
    pub fn badge_text(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Component => "comp",
            Self::Modifier => "mod",
            Self::Token => "token",
            Self::State => "state",
            Self::Keyword => "key",
            Self::Function => "stdlib",
            Self::String => "str",
            Self::Value => "val",
            Self::Pure => "pure",
            Self::Action => "action",
            Self::Source => "source",
            Self::Async => "async",
            Self::Library => "lib",
            Self::Timer => "timer",
            Self::Type => "type",
            Self::Field => "field",
            Self::EnumCase => "enum",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    Public,
    User,
    App,
}

impl Access {
    pub fn name(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::User => "user",
            Self::App => "app",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParameterDoc {
    pub name: String,
    pub type_name: Option<String>,
    pub default_value: Option<String>,
    pub optional: bool,
    pub summary: Option<String>,
}

impl ParameterDoc {
    pub fn display_label(&self) -> String {
        let mut out = self.name.clone();
        if self.optional && self.default_value.is_none() {
            out.push('?');
        }
        if let Some(type_name) = self.type_name.as_deref().filter(|name| !name.is_empty()) {
            out.push_str(&format!(": {type_name}"));
        }
        if let Some(value) = self.default_value.as_deref().filter(|value| !value.is_empty()) {
            out.push_str(&format!(" = {value}"));
        }
        out
    }
}

/// The documentation of an entry of the library, as far as the editor reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocEntry {
    pub name: String,
    /// The name of its kind, as the library browser shows it.
    pub kind: String,
    pub parameters: Vec<ParameterDoc>,
    pub return_type: Option<String>,
    pub access: Option<Access>,
    pub permission: Option<String>,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionItem {
    pub label: String,
    pub detail: String,
    pub kind: ItemKind,
    pub summary: String,
    pub access: Option<Access>,
    pub permission: Option<String>,
    pub doc: Option<DocEntry>,
}

/// The rows of the completion list and the size it needs.
pub struct CompletionList {
    pub items: Vec<CompletionItem>,
    pub range: NsRange,
    pub partial: String,
    pub has_detail: bool,
}

impl CompletionList {
    pub const ROW_HEIGHT: f64 = 40.0;
    pub const LIST_WIDTH: f64 = 450.0;
    pub const WIDTH_WITH_DETAIL: f64 = Self::LIST_WIDTH + 1.0 + 360.0;

    pub fn new(items: Vec<CompletionItem>, range: NsRange, partial: &str) -> Self {
        let has_detail = items.iter().any(|item| item.doc.is_some());
        Self { items, range, partial: partial.to_string(), has_detail }
    }

    pub fn size(&self) -> Size {
        let height = self.items.len().min(7) as f64 * Self::ROW_HEIGHT + 8.0;
        Size {
            width: if self.has_detail { Self::WIDTH_WITH_DETAIL } else { Self::LIST_WIDTH },
            height: (if self.has_detail { 210.0_f64 } else { 46.0_f64 }).max(height),
        }
    }

    pub fn item(&self, index: i64) -> Option<&CompletionItem> {
        usize::try_from(index).ok().and_then(|index| self.items.get(index))
    }

    /// The row after moving by `delta` from `selected`, kept inside the list.
    pub fn row(&self, selected: i64, delta: i64) -> Option<usize> {
        if self.items.is_empty() {
            return None;
        }
        let last = self.items.len() as i64 - 1;
        let Some(index) = selected.checked_add(delta) else { return Some(if delta > 0 { last as usize } else { 0 }) };
        Some(index.clamp(0, last) as usize)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Title {
    Name(String),
    Completion { matched: String, remaining: String, suffix: String },
}

/// One row of the completion list or of the library browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorEntryRow {
    pub badge: String,
    pub title: Title,
    pub summary: String,
    pub access: Option<Access>,
    pub permission: Option<String>,
}

fn lowercased(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

fn has_canonical_prefix(text: &str, prefix: &str) -> bool {
    let mut parts = loom_strings::characters(text);
    loom_strings::characters(prefix).all(|expected| parts.next().is_some_and(|part| loom_strings::equal(part, expected)))
}

impl EditorEntryRow {
    pub fn trust_label(&self) -> Option<String> {
        if let Some(permission) = self.permission.as_deref().filter(|permission| !permission.is_empty()) {
            return Some(permission.to_string());
        }
        self.access.filter(|&access| access != Access::Public).map(|access| access.name().to_string())
    }

    pub fn for_entry(entry: &DocEntry) -> Self {
        Self {
            badge: entry.kind.clone(),
            title: Title::Name(entry.name.clone()),
            summary: entry.summary.clone(),
            access: entry.access,
            permission: entry.permission.clone(),
        }
    }

    pub fn for_item(item: &CompletionItem, partial: &str) -> Self {
        let name = &item.label;
        let split = if name.is_ascii() && partial.is_ascii() && !name.contains("\r\n") {
            if name.get(..partial.len()).is_some_and(|s| s.eq_ignore_ascii_case(partial)) { partial.len() } else { 0 }
        } else if has_canonical_prefix(&lowercased(name), &lowercased(partial)) {
            loom_strings::characters(name).take(loom_strings::characters(partial).count()).map(str::len).sum()
        } else {
            0
        };
        Self {
            badge: item.kind.badge_text().to_string(),
            title: Title::Completion {
                matched: name[..split].to_string(),
                remaining: name[split..].to_string(),
                suffix: suffix(item),
            },
            summary: if item.summary.is_empty() { item.detail.clone() } else { item.summary.clone() },
            access: item.access,
            permission: item.permission.clone(),
        }
    }
}

fn suffix(item: &CompletionItem) -> String {
    let Some(doc) = &item.doc else { return String::new() };
    let parameters = doc.parameters.iter().map(ParameterDoc::display_label).collect::<Vec<_>>().join(", ");
    match item.kind {
        ItemKind::Pure | ItemKind::Action | ItemKind::Source | ItemKind::Async | ItemKind::Component | ItemKind::Function | ItemKind::Timer => {
            match &doc.return_type {
                Some(result) if !doc.parameters.is_empty() || !result.is_empty() => format!("({parameters}) -> {result}"),
                _ => format!("({parameters})"),
            }
        }
        ItemKind::Modifier => if doc.parameters.is_empty() { String::new() } else { format!("({parameters})") },
        ItemKind::Field => match &doc.return_type {
            Some(result) if !result.is_empty() => format!(": {result}"),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

/// The text a signature popup shows under its parameters: the summary of the active parameter, or the whole.
pub fn popup_summary(parameters: &[ParameterDoc], active: i64, summary: &str) -> String {
    usize::try_from(active)
        .ok()
        .and_then(|active| parameters.get(active))
        .map_or_else(|| summary.to_string(), |parameter| parameter.summary.clone().unwrap_or_else(|| summary.to_string()))
}
