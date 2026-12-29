use super::keyboard::{COMMAND, CONTROL, OPTION, SHIFT};

#[derive(Debug)]
pub struct MenuEntry<'a> {
    pub searchable: &'a str,
    pub equivalent: &'a str,
    pub enabled: bool,
    pub separator: bool,
    pub inert: bool,
    pub submenu: bool,
}

impl MenuEntry<'_> {
    fn selectable(&self) -> bool {
        !self.separator && !self.inert
    }
}

pub fn step(
    entries: &[MenuEntry<'_>],
    selected: Option<usize>,
    forward: bool,
    wrap: bool,
) -> Option<usize> {
    let mut current = selected;
    for _ in entries {
        let next = match (current, forward) {
            (None, true) => Some(0),
            (None, false) => entries.len().checked_sub(1),
            (Some(at), true) => at.checked_add(1),
            (Some(at), false) => at.checked_sub(1),
        };
        current = if let Some(i) = next.filter(|i| *i < entries.len()) {
            Some(i)
        } else if wrap {
            if forward {
                Some(0)
            } else {
                entries.len().checked_sub(1)
            }
        } else {
            return selected;
        };
        let entry = &entries[current?];
        if entry.selectable() && (!wrap || entry.enabled) {
            return current;
        }
    }
    None
}

pub fn equivalent(entries: &[MenuEntry<'_>], key: &str) -> Option<usize> {
    entries
        .iter()
        .rposition(|e| e.selectable() && e.enabled && e.equivalent == key)
}

fn return_selection(
    entries: &[MenuEntry<'_>],
    selected: Option<usize>,
    flags: u32,
    repeat: bool,
) -> Option<usize> {
    let mut prefix = String::new();
    for (flag, glyph) in [(CONTROL, '⌃'), (OPTION, '⌥'), (SHIFT, '⇧'), (COMMAND, '⌘')] {
        if flags & flag != 0 {
            prefix.push(glyph);
        }
    }
    if let Some(row) = entries.iter().position(|e| {
        e.enabled
            && e.selectable()
            && !e.submenu
            && matches!(e.equivalent.strip_prefix(&prefix), Some("↩" | "⌤"))
    }) {
        return (!repeat).then_some(row);
    }
    selected.filter(|&i| {
        prefix.is_empty() && entries.get(i).is_some_and(|e| e.selectable() && e.enabled)
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum MenuAction<'a> {
    Pass,
    Consume,
    Close,
    Back(usize),
    Activate(usize),
    Shortcut(&'a str),
    Search(Option<usize>),
    Select(Option<usize>),
}

#[derive(Default, Debug)]
pub struct MenuKey<'a> {
    pub name: &'a str,
    pub characters: &'a str,
    pub flags: u32,
    pub repeat: bool,
    pub return_flags: Option<u32>,
    pub shortcut: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuTextUnavailable;

pub trait MenuText {
    fn typed<'a>(&self, characters: &'a str) -> Result<&'a str, MenuTextUnavailable>;
    fn find(
        &self,
        entries: &[MenuEntry<'_>],
        query: &str,
        enabled_only: bool,
    ) -> Result<Option<usize>, MenuTextUnavailable>;
}

pub struct AsciiMenuText;
impl MenuText for AsciiMenuText {
    fn typed<'a>(&self, characters: &'a str) -> Result<&'a str, MenuTextUnavailable> {
        if !characters.is_ascii() {
            return Err(MenuTextUnavailable);
        }
        Ok(characters.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
    }
    fn find(
        &self,
        entries: &[MenuEntry<'_>],
        query: &str,
        enabled_only: bool,
    ) -> Result<Option<usize>, MenuTextUnavailable> {
        if !query.is_ascii() {
            return Err(MenuTextUnavailable);
        }
        for (i, e) in entries.iter().enumerate() {
            if !e.selectable() || enabled_only && !e.enabled {
                continue;
            }
            if !e.searchable.is_ascii() {
                return Err(MenuTextUnavailable);
            }
            if e.searchable
                .as_bytes()
                .get(..query.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(query.as_bytes()))
            {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }
}
#[derive(Clone, PartialEq)]
pub struct MenuKeyboard {
    submenus: bool,
    query: String,
    typed_at: f64,
}

impl MenuKeyboard {
    pub fn new(submenus: bool) -> Self {
        Self {
            submenus,
            query: String::new(),
            typed_at: f64::NEG_INFINITY,
        }
    }

    pub fn type_text(
        &mut self,
        rules: &impl MenuText,
        text: &str,
        clock: f64,
        entries: &[MenuEntry<'_>],
        selected: Option<usize>,
    ) -> Result<MenuAction<'static>, MenuTextUnavailable> {
        let old_query = (clock - self.typed_at >= 0.3 && !self.query.is_empty())
            .then(|| std::mem::take(&mut self.query));
        let result = self.press(
            rules,
            MenuKey {
                name: if text == " " { "space" } else { "" },
                characters: text,
                ..Default::default()
            },
            entries,
            selected,
            None,
            None,
            false,
        );
        let result = match result {
            Ok(value) => value,
            Err(error) => {
                if let Some(old) = old_query {
                    self.query = old;
                }
                return Err(error);
            }
        };
        if matches!(result, MenuAction::Search(_)) {
            self.typed_at = clock;
        }
        Ok(match result {
            MenuAction::Search(i) => MenuAction::Search(i),
            MenuAction::Consume => MenuAction::Consume,
            _ => MenuAction::Pass,
        })
    }

    pub fn press<'a>(
        &mut self,
        rules: &impl MenuText,
        key: MenuKey<'a>,
        entries: &[MenuEntry<'_>],
        selected: Option<usize>,
        hovered: Option<usize>,
        parent: Option<usize>,
        rtl: bool,
    ) -> Result<MenuAction<'a>, MenuTextUnavailable> {
        if self.submenus {
            if key.name == "escape" || key.name == if rtl { "right" } else { "left" } {
                if let Some(row) = parent {
                    self.query.clear();
                    return Ok(MenuAction::Back(row));
                }
            } else if key.name == "left" || key.name == "right" {
                let Some(row) = selected
                    .or(hovered)
                    .filter(|&i| entries.get(i).is_some_and(|e| e.submenu && e.enabled && e.selectable()))
                else {
                    return Ok(MenuAction::Consume);
                };
                self.query.clear();
                return Ok(MenuAction::Activate(row));
            }
        }
        if key.name == "escape" {
            return Ok(MenuAction::Close);
        }
        if key.name == "return" {
            let Some(row) = key.return_flags.and_then(|f| return_selection(entries, selected, f, key.repeat)) else {
                return Ok(MenuAction::Consume);
            };
            if self.submenus && entries[row].submenu {
                self.query.clear();
            }
            return Ok(MenuAction::Activate(row));
        }
        if let Some(shortcut) = key.shortcut {
            return Ok(MenuAction::Shortcut(shortcut));
        }
        if key.flags & COMMAND == 0 {
            let typed = if key.name == "space" && !self.query.is_empty() {
                " "
            } else {
                rules.typed(key.characters)?
            };
            if !typed.is_empty() {
                let old_len = self.query.len();
                self.query.push_str(typed);
                match rules.find(entries, &self.query, self.submenus) {
                    Ok(i) => return Ok(MenuAction::Search(i)),
                    Err(error) => {
                        self.query.truncate(old_len);
                        return Err(error);
                    }
                }
            }
        }
        Ok(match key.name {
            "space" if key.flags & COMMAND == 0 => MenuAction::Consume,
            "up" | "down" => MenuAction::Select(step(
                entries,
                selected.or(hovered.filter(|_| self.submenus)),
                key.name == "down",
                self.submenus,
            )),
            _ => MenuAction::Pass,
        })
    }
}

pub fn can_present_popover(
    parent: bool,
    descendant: bool,
    has_superview: bool,
    anchor: bool,
    width: f64,
    height: f64,
) -> bool {
    parent
        && !descendant
        && !has_superview
        && anchor
        && width.is_finite()
        && height.is_finite()
        && width > 0.
        && height > 0.
}

pub fn shown(closed: bool, excluded: bool) -> bool {
    !closed && !excluded
}

pub fn is_shown<'a>(
    presenters: impl IntoIterator<Item = Option<(bool, Option<&'a str>)>>,
    excluded: &[&str],
) -> bool {
    presenters
        .into_iter()
        .flatten()
        .any(|(closed, name)| shown(closed, name.is_some_and(|n| excluded.contains(&n))))
}

pub fn visible_bounds(
    better_inside: bool,
    full_screen: bool,
    owner: impl FnOnce() -> crate::model::Frame,
    screen: impl FnOnce() -> crate::model::Frame,
) -> crate::model::Frame {
    if better_inside || full_screen {
        owner()
    } else {
        screen()
    }
}

pub const TITLE_LIMIT: usize = 30;

pub fn title<'a>(
    text: &'a str,
    remove_tail: bool,
    characters: &impl super::characters::Characters,
) -> Result<std::borrow::Cow<'a, str>, super::field::FieldError> {
    use std::borrow::Cow;
    if remove_tail && text.len() > TITLE_LIMIT {
        let mut clusters = super::characters::Clusters::new(characters, text)?;
        let end = clusters
            .by_ref()
            .take(TITLE_LIMIT)
            .map(|(s, _)| s.len())
            .sum::<usize>();
        if end < text.len() {
            return Ok(Cow::Owned(format!("{}…", &text[..end])));
        }
    }
    Ok(Cow::Borrowed(text))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Equivalent {
    None,
    CmdS,
    CmdC,
    CmdE,
    CmdR,
}
impl Equivalent {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "",
            Self::CmdS => "⌘S",
            Self::CmdC => "⌘C",
            Self::CmdE => "⌘E",
            Self::CmdR => "⌘R",
        }
    }
}

#[cfg(test)]
mod visibility_tests {
    use super::*;
    use crate::{
        controls::{characters::Characters, field::Grapheme},
        model::Frame,
    };
    use std::borrow::Cow;
    struct Latin;
    impl Characters for Latin {
        fn non_ascii(&self, s: &str) -> Option<Cow<'_, [Grapheme]>> {
            Some(Cow::Owned(
                s.chars()
                    .map(|c| Grapheme {
                        bytes: c.len_utf8(),
                        ..Default::default()
                    })
                    .collect(),
            ))
        }
    }
    #[test]
    fn menu_visibility_and_labels() {
        let items = [None, Some((true, None)), Some((false, Some("edit")))];
        assert!(!is_shown(items, &["edit"]));
        assert!(is_shown(items, &[]));
        assert_eq!(
            visible_bounds(false, true, Frame::default, || panic!()),
            Frame::default()
        );
        let name = "é".repeat(30);
        let long = format!("{name}!");
        assert_eq!(title(&long, true, &Latin).unwrap(), format!("{name}…"));
        assert_eq!(title(&long, false, &Latin).unwrap(), long);
        assert_ne!((&name, true), (&name, false));
        assert_eq!(Equivalent::CmdC.label(), "⌘C");
    }

    fn item(searchable: &str, submenu: bool) -> MenuEntry<'_> {
        MenuEntry { searchable, equivalent: "", enabled: true, separator: false, inert: false, submenu }
    }

    #[test]
    fn opening_a_submenu_starts_a_fresh_search_before_the_parent_prefix_expires() {
        let parent = [item("Info", false), item("Mute", true)];
        let child = [item("For 1 Hour", false), item("Sound", true)];
        for (rtl, name) in [(false, "right"), (true, "left"), (false, "return"), (true, "return")] {
            let mut kb = MenuKeyboard::new(true);
            let MenuAction::Search(Some(row)) = kb.type_text(&AsciiMenuText, "M", 1., &parent, None).unwrap() else { panic!() };
            assert_eq!(row, 1);
            let key = MenuKey { name, return_flags: (name == "return").then_some(0), ..Default::default() };
            assert_eq!(kb.press(&AsciiMenuText, key, &parent, Some(row), None, None, rtl).unwrap(), MenuAction::Activate(row));
            // A missed search leaves the first action selected for the next Return.
            let MenuAction::Search(sound) = kb.type_text(&AsciiMenuText, "S", 1.1, &child, Some(0)).unwrap() else { panic!() };
            assert_eq!(sound, Some(1), "{name}, rtl={rtl}");
            let enter = MenuKey { name: "return", return_flags: Some(0), ..Default::default() };
            assert_eq!(kb.press(&AsciiMenuText, enter, &child, sound, None, Some(row), rtl).unwrap(), MenuAction::Activate(1));
        }
    }

    #[test]
    fn return_keeps_the_prefix_when_it_does_not_enter_a_submenu() {
        for (submenus, submenu, flags, equivalent, expected) in [
            (true, true, None, "", MenuAction::Consume),
            (true, true, Some(COMMAND), "", MenuAction::Consume),
            (true, false, Some(0), "", MenuAction::Activate(0)),
            (true, true, Some(0), "↩", MenuAction::Activate(2)),
            (false, true, Some(0), "", MenuAction::Activate(0)),
        ] {
            let mut kb = MenuKeyboard::new(submenus);
            let rows = [item("Mute", submenu), item("More", false), MenuEntry { equivalent, ..item("Open", false) }];
            assert_eq!(kb.type_text(&AsciiMenuText, "M", 1., &rows, None).unwrap(), MenuAction::Search(Some(0)));
            let key = MenuKey { name: "return", return_flags: flags, ..Default::default() };
            assert_eq!(kb.press(&AsciiMenuText, key, &rows, Some(0), None, None, false).unwrap(), expected);
            assert_eq!(kb.type_text(&AsciiMenuText, "O", 1.1, &rows, Some(0)).unwrap(), MenuAction::Search(Some(1)));
        }
    }

    #[test]
    fn arrow_key_does_not_activate_disabled_or_unselectable_submenu() {
        let mut kb = MenuKeyboard::new(true);
        let disabled = [MenuEntry {
            searchable: "More",
            equivalent: "",
            enabled: false,
            separator: false,
            inert: false,
            submenu: true,
        }];
        let inert = [MenuEntry {
            enabled: true,
            inert: true,
            ..disabled[0]
        }];
        let enabled = [MenuEntry {
            enabled: true,
            ..disabled[0]
        }];
        let key = |name| MenuKey { name, ..Default::default() };
        assert_eq!(kb.press(&AsciiMenuText, key("right"), &disabled, None, Some(0), None, false).unwrap(), MenuAction::Consume);
        assert_eq!(kb.press(&AsciiMenuText, key("left"), &disabled, None, Some(0), None, true).unwrap(), MenuAction::Consume);
        assert_eq!(kb.press(&AsciiMenuText, key("right"), &inert, None, Some(0), None, false).unwrap(), MenuAction::Consume);
        assert_eq!(kb.press(&AsciiMenuText, key("right"), &enabled, None, Some(0), None, false).unwrap(), MenuAction::Activate(0));
    }

}
