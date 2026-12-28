use super::{
    Point,
    field::TextEdit,
    menu::{MenuAction, MenuEntry, MenuKey, MenuKeyboard, MenuText, MenuTextUnavailable},
};
use crate::{layout::box_model::Size, model::Frame};
use loom_motion::menu_bubble::{self, Pose};
use std::ops::Range;

pub const WIDTH: f64 = 160.;
pub const WIDEST: f64 = 320.;
pub const ROW: f64 = 26.;
pub const LOWEST_ROW: f64 = 16.;
pub const INSET: f64 = 5.;
pub const SIDE: f64 = 10.;
pub const GAP: f64 = 9.;
pub const CORNER: f64 = 8.;
pub const MOST_GUESSES: usize = 8;
const DRAG: f64 = 4.;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditCommand {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
    CopyLink,
    Guess(String),
    NoGuesses,
    IgnoreSpelling,
    LearnSpelling,
}

impl EditCommand {
    pub const EDITING: [Self; 7] = [Self::Undo, Self::Redo, Self::Cut, Self::Copy, Self::Paste, Self::Delete, Self::SelectAll];

    pub fn opens_group(&self) -> bool {
        matches!(self, Self::Undo | Self::Cut | Self::SelectAll | Self::IgnoreSpelling)
    }

    pub fn works_on(&self, edit: &TextEdit, is_secret: bool) -> bool {
        let selected = edit.selection().len();
        match self {
            Self::Undo => edit.revertible(),
            Self::Redo => edit.can_redo(),
            Self::Cut | Self::Copy => selected > 0 && !is_secret,
            Self::Delete => selected > 0,
            Self::SelectAll => selected < edit.length(),
            Self::NoGuesses => false,
            Self::Paste | Self::CopyLink | Self::Guess(_) | Self::IgnoreSpelling | Self::LearnSpelling => true,
        }
    }

    pub fn title(&self, localized: impl Fn(&str) -> Option<String>) -> String {
        let (key, english) = match self {
            Self::Undo => ("VoiceOver.Common.Undo", "Undo"),
            Self::Redo => ("VoiceOver.Common.Redo", "Redo"),
            Self::Cut => ("uRl-iY-unG.title", "Cut"),
            Self::Copy => ("x3v-GG-iWU.title", "Copy"),
            Self::Paste => ("gVA-U4-sdL.title", "Paste"),
            Self::Delete => ("pa3-QI-u2k.title", "Delete"),
            Self::SelectAll => ("Ruw-6m-B2m.title", "Select All"),
            Self::CopyLink => ("Text.Context.Copy.Link", "Copy Link"),
            Self::Guess(word) => return word.clone(),
            Self::NoGuesses => return "No Guesses Found".into(),
            Self::IgnoreSpelling => return "Ignore Spelling".into(),
            Self::LearnSpelling => return "Learn Spelling".into(),
        };
        localized(key).filter(|text| text != key).unwrap_or_else(|| english.into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Correction {
    pub range: Range<usize>,
    pub word: String,
    pub guesses: Vec<String>,
}

impl Correction {
    pub fn guesses_in(window_height: f64) -> usize {
        let spelling = (EditCommand::EDITING.len() + 2) as f64 * ROW + GAP * 4. + INSET * 2.;
        (((window_height - spelling) / ROW) as usize).clamp(1, MOST_GUESSES)
    }

    pub fn commands(&self) -> Vec<EditCommand> {
        let guesses = self.guesses.iter().cloned().map(EditCommand::Guess);
        let nothing = self.guesses.is_empty().then_some(EditCommand::NoGuesses);
        let spelling = [EditCommand::IgnoreSpelling, EditCommand::LearnSpelling];
        guesses.chain(nothing).chain(spelling).chain(EditCommand::EDITING).collect()
    }
}

pub struct OfferedCommand {
    pub command: EditCommand,
    pub title: String,
    pub enabled: bool,
}

pub struct EditOffer {
    pub commands: Vec<OfferedCommand>,
    pub correction: Option<Correction>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EditRow {
    pub command: EditCommand,
    pub title: String,
    pub enabled: bool,
    pub frame: Frame,
}

#[derive(Clone, PartialEq)]
pub struct EditMenu {
    pub frame: Frame,
    pub anchor: Point,
    pub right_to_left: bool,
    pub rows: Vec<EditRow>,
    pub correction: Option<Correction>,
    pub selected: Option<usize>,
    keyboard: MenuKeyboard,
}

impl EditMenu {
    pub fn new(
        at: Point,
        EditOffer { commands, correction }: EditOffer,
        widest_title: f64,
        window: Size,
        right_to_left: bool,
    ) -> Self {
        let width = (widest_title.ceil() + INSET * 2. + SIDE * 2.).max(WIDTH).min(WIDEST).min(window.width);
        let gaps = commands.iter().skip(1).filter(|offered| offered.command.opens_group()).count() as f64 * GAP;
        let row = ((window.height - gaps - INSET * 2.) / commands.len() as f64).max(LOWEST_ROW).min(ROW);
        let mut bottom = INSET;
        let tops: Vec<_> = commands.iter().enumerate().map(|(index, offered)| {
            let top = bottom + if index > 0 && offered.command.opens_group() { GAP } else { 0. };
            bottom = top + row;
            top
        }).collect();
        let height = bottom + INSET;
        let before = at.x - width;
        let x = if right_to_left && before >= 0. { before } else { loom_motion::menu::fit(at.x, width, window.width, 0.) };
        let y = loom_motion::menu::fit(at.y, height, window.height, 0.);
        let rows = commands.into_iter().zip(tops).map(|(OfferedCommand { command, title, enabled }, top)| {
            let frame = Frame { x: x + INSET, y: y + top, width: width - INSET * 2., height: row };
            EditRow { command, title, enabled, frame }
        });
        Self {
            rows: rows.collect(),
            frame: Frame { x, y, width, height },
            anchor: Point { x: at.x.max(x).min(x + width), y: at.y.max(y).min(y + height) },
            right_to_left,
            correction,
            selected: None,
            keyboard: MenuKeyboard::new(true),
        }
    }

    pub fn is_ready(&self) -> bool {
        self.rows.iter().any(|row| row.enabled)
    }

    pub fn row_at(&self, point: Point) -> Option<usize> {
        self.rows.iter().position(|row| row.enabled && contains(row.frame, point))
    }

    pub fn separators(&self) -> impl Iterator<Item = Frame> + '_ {
        self.rows.iter().skip(1).filter(|row| row.command.opens_group()).map(|row| Frame {
            x: row.frame.x + 5.,
            y: row.frame.y - GAP / 2.,
            width: row.frame.width - 10.,
            height: 1.,
        })
    }

    pub fn press(&mut self, rules: &impl MenuText, key: &str) -> Result<MenuAction<'static>, MenuTextUnavailable> {
        if key == "space" {
            return Ok(MenuAction::Consume);
        }
        let key = MenuKey { name: key, return_flags: Some(0), ..Default::default() };
        let action = with_entries(&self.rows, |entries| self.keyboard.press(rules, key, entries, self.selected, None, None, false))?;
        Ok(match action {
            MenuAction::Pass => MenuAction::Pass,
            MenuAction::Consume => MenuAction::Consume,
            MenuAction::Close => MenuAction::Close,
            MenuAction::Back(row) => MenuAction::Back(row),
            MenuAction::Activate(row) => MenuAction::Activate(row),
            MenuAction::Shortcut(_) => MenuAction::Consume,
            MenuAction::Search(row) => MenuAction::Search(row),
            MenuAction::Select(row) => {
                self.selected = row;
                MenuAction::Select(row)
            }
        })
    }

    pub fn type_text(&mut self, rules: &impl MenuText, text: &str, time: f64) -> Result<(), MenuTextUnavailable> {
        let action = with_entries(&self.rows, |entries| self.keyboard.type_text(rules, text, time, entries, self.selected))?;
        if let MenuAction::Search(Some(row)) = action {
            self.selected = Some(row);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EditChoice {
    pub command: EditCommand,
    pub correction: Option<Correction>,
}

struct Shown {
    menu: EditMenu,
    pressed: Point,
    is_pressed_inside: bool,
    opened: Option<f64>,
    closed: Option<f64>,
    pose: Option<Pose>,
}

impl Shown {
    fn follow(&mut self, now: f64, still: bool) {
        let size = loom_motion::Size { width: self.menu.frame.width, height: self.menu.frame.height };
        self.pose = menu_bubble::pose(self.opened, self.closed, now, still, CORNER, size).filter(|_| self.menu.is_ready());
    }
}

#[derive(Clone, Copy)]
pub struct ShownEditMenu<'a> {
    pub menu: &'a EditMenu,
    pub pose: Pose,
}

#[derive(Default)]
pub struct EditMenus {
    open: Option<Shown>,
    closing: Option<Shown>,
}

impl EditMenus {
    pub fn show(&mut self, menu: EditMenu, pressed: Point) {
        self.open = Some(Shown { menu, pressed, is_pressed_inside: false, opened: None, closed: None, pose: None });
    }

    pub fn close(&mut self) {
        if let Some(open) = self.open.take() {
            self.closing = Some(open);
        }
    }

    pub fn open(&self) -> Option<&EditMenu> {
        self.open.as_ref().map(|shown| &shown.menu)
    }

    pub fn point_at(&mut self, point: Point) {
        if let Some(open) = &mut self.open {
            open.menu.selected = open.menu.row_at(point);
        }
    }

    pub fn press(&mut self, point: Point) {
        let Some(open) = &mut self.open else { return };
        open.pressed = point;
        if contains(open.menu.frame, point) {
            open.is_pressed_inside = true;
        } else {
            self.close();
        }
    }

    pub fn release(&mut self, point: Point) -> Option<EditChoice> {
        let open = self.open.as_ref()?;
        let is_drag = (point.x - open.pressed.x).hypot(point.y - open.pressed.y) > DRAG;
        let row = open.menu.row_at(point).filter(|_| open.is_pressed_inside || is_drag)?;
        self.choose(row)
    }

    pub fn key(&mut self, rules: &impl MenuText, key: &str) -> Result<Option<EditChoice>, MenuTextUnavailable> {
        let Some(open) = &mut self.open else { return Ok(None) };
        Ok(match open.menu.press(rules, key)? {
            MenuAction::Activate(row) => self.choose(row),
            MenuAction::Close => {
                self.close();
                None
            }
            _ => None,
        })
    }

    pub fn type_text(&mut self, rules: &impl MenuText, text: &str, time: f64) -> Result<(), MenuTextUnavailable> {
        self.open.as_mut().map_or(Ok(()), |open| open.menu.type_text(rules, text, time))
    }

    pub fn choose(&mut self, row: usize) -> Option<EditChoice> {
        let menu = &self.open.as_ref()?.menu;
        let choice = EditChoice { command: menu.rows.get(row)?.command.clone(), correction: menu.correction.clone() };
        self.close();
        Some(choice)
    }

    pub fn resize(&mut self, window: Size) {
        if self.open().is_some_and(|menu| menu.frame.x + menu.frame.width > window.width || menu.frame.y + menu.frame.height > window.height) {
            self.close();
        }
    }

    pub fn follow(&mut self, now: f64, still: bool) {
        if let Some(closing) = &mut self.closing {
            closing.closed.get_or_insert(now);
            closing.follow(now, still);
        }
        self.closing.take_if(|closing| closing.pose.is_none());
        if let Some(open) = &mut self.open {
            open.opened.get_or_insert(now);
            open.follow(now, still);
        }
    }

    pub fn moves(&self) -> bool {
        let is_new = self.closing.as_ref().is_some_and(|shown| shown.closed.is_none())
            || self.open.as_ref().is_some_and(|shown| shown.opened.is_none());
        is_new || self.shown().into_iter().flatten().any(|shown| shown.pose.moves)
    }

    pub fn shown(&self) -> [Option<ShownEditMenu<'_>>; 2] {
        [&self.closing, &self.open].map(|shown| {
            let shown = shown.as_ref()?;
            Some(ShownEditMenu { menu: &shown.menu, pose: shown.pose? })
        })
    }
}

fn contains(frame: Frame, point: Point) -> bool {
    let inside = |at: f64, start: f64, length: f64| start <= at && at < start + length;
    inside(point.x, frame.x, frame.width) && inside(point.y, frame.y, frame.height)
}

fn with_entries<R>(rows: &[EditRow], body: impl FnOnce(&[MenuEntry<'_>]) -> R) -> R {
    let entries: Vec<_> = rows
        .iter()
        .map(|row| MenuEntry { searchable: &row.title, equivalent: "", enabled: row.enabled, separator: false, inert: false, submenu: false })
        .collect();
    body(&entries)
}

#[cfg(test)]
mod tests {
    use super::{super::{characters::AsciiCharacters, field::EditKind, menu::AsciiMenuText}, *};

    const WINDOW: Size = Size { width: 420., height: 260. };

    fn menu(at: [f64; 2], commands: Vec<EditCommand>, off: &[EditCommand], window: Size, right_to_left: bool) -> EditMenu {
        let offered = |command: EditCommand| OfferedCommand { title: command.title(|_| None), enabled: !off.contains(&command), command };
        let offer = EditOffer { commands: commands.into_iter().map(offered).collect(), correction: None };
        EditMenu::new(Point { x: at[0], y: at[1] }, offer, 0., window, right_to_left)
    }

    #[test]
    fn the_menu_stays_whole_in_the_window_and_opens_from_the_pointer() {
        for (at, right_to_left, origin) in [
            ([20., 10.], false, [20., 10.]),
            ([400., 10.], false, [240., 10.]),
            ([400., 250.], false, [240., 40.]),
            ([400., 10.], true, [240., 10.]),
            ([20., 10.], true, [20., 10.]),
        ] {
            let menu = menu(at, EditCommand::EDITING.to_vec(), &[], WINDOW, right_to_left);
            assert_eq!([menu.frame.width, menu.frame.height], [160., 210.]);
            assert_eq!([menu.frame.x, menu.frame.y], origin, "{at:?} {right_to_left}");
            assert_eq!([menu.anchor.x, menu.anchor.y], [at[0], at[1]]);
            assert_eq!(menu.rows[0].frame, Frame { x: origin[0] + 5., y: origin[1] + 5., width: 150., height: 26. });
            assert_eq!(menu.rows.last().unwrap().frame.y + 26. + 5., menu.frame.y + menu.frame.height);
            assert_eq!(menu.separators().map(|line| line.y - origin[1]).collect::<Vec<_>>(), [61.5, 174.5]);
        }
    }

    #[test]
    fn rows_shrink_in_a_low_window_and_the_width_follows_the_longest_title() {
        let low = Size { width: 100., height: 150. };
        let menu = menu([0., 0.], EditCommand::EDITING.to_vec(), &[], low, false);
        assert_eq!(menu.frame.width, 100.);
        assert!((menu.frame.height - 150.).abs() < 1e-9);
        assert!((menu.rows[0].frame.height - 122. / 7.).abs() < 1e-12);
        let copy = || EditOffer { commands: vec![OfferedCommand { command: EditCommand::Copy, title: String::new(), enabled: true }], correction: None };
        let wide = |title| EditMenu::new(Point { x: 0., y: 0. }, copy(), title, WINDOW, false).frame.width;
        assert_eq!([80., 180.2, 900.].map(wide), [160., 211., 320.]);
    }

    #[test]
    fn a_correction_comes_first_and_only_what_works_can_be_chosen() {
        let mut correction = Correction { range: 6..11, word: "wrold".into(), guesses: vec!["world".into(), "wold".into()] };
        let mut shown = menu([0., 0.], correction.commands(), &[EditCommand::Undo, EditCommand::Redo], Size { width: 400., height: 600. }, false);
        let titles: Vec<_> = shown.rows.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, ["world", "wold", "Ignore Spelling", "Learn Spelling", "Undo", "Redo", "Cut", "Copy", "Paste", "Delete", "Select All"]);
        assert_eq!(shown.separators().count(), 4);
        let middle = |menu: &EditMenu, row: usize| Point { x: menu.frame.x + 80., y: menu.rows[row].frame.y + 13. };
        assert_eq!(shown.row_at(middle(&shown, 1)), Some(1));
        assert_eq!(shown.row_at(middle(&shown, 4)), None);
        let press = |menu: &mut EditMenu, key| menu.press(&AsciiMenuText, key).unwrap();
        for row in [0, 1, 2, 3, 6] {
            assert_eq!(press(&mut shown, "down"), MenuAction::Select(Some(row)));
        }
        assert_eq!(press(&mut shown, "return"), MenuAction::Activate(6));
        assert_eq!(press(&mut shown, "space"), MenuAction::Consume);
        assert_eq!(press(&mut shown, "escape"), MenuAction::Close);
        shown.type_text(&AsciiMenuText, "s", 0.).unwrap();
        assert_eq!(shown.selected, Some(10));
        correction.guesses.clear();
        assert_eq!(correction.commands()[..2], [EditCommand::NoGuesses, EditCommand::IgnoreSpelling]);
        assert_eq!([290., 340., 420., 900.].map(Correction::guesses_in), [1, 2, 5, 8]);
    }

    #[test]
    fn a_row_is_chosen_after_a_press_inside_or_a_drag_and_a_press_outside_only_closes() {
        let at = Point { x: 20., y: 10. };
        let middle = |row: f64| Point { x: 100., y: 10. + 5. + row * 26. + 13. };
        let opened = || {
            let mut menus = EditMenus::default();
            menus.show(menu([at.x, at.y], EditCommand::EDITING.to_vec(), &[EditCommand::Redo], WINDOW, false), at);
            menus
        };
        let chosen = |command| Some(EditChoice { command, correction: None });
        let mut menus = opened();
        assert_eq!(menus.release(at), None);
        assert!(menus.open().is_some());
        menus.point_at(middle(0.));
        assert_eq!(menus.open().unwrap().selected, Some(0));
        menus.point_at(middle(1.));
        assert_eq!(menus.open().unwrap().selected, None);
        assert_eq!(menus.release(middle(1.)), None);
        assert_eq!(menus.release(middle(0.)), chosen(EditCommand::Undo));
        assert!(menus.open().is_none());

        let middle_of_window = Point { x: 100., y: 100. };
        let mut covering = EditMenus::default();
        covering.show(menu([100., 100.], EditCommand::EDITING.to_vec(), &[], Size { width: 200., height: 230. }, false), middle_of_window);
        assert_eq!(covering.open().unwrap().row_at(middle_of_window), Some(2));
        assert_eq!(covering.release(middle_of_window), None);
        assert_eq!(covering.release(Point { x: 104., ..middle_of_window }), None);
        assert_eq!(covering.release(Point { x: 104.5, ..middle_of_window }), chosen(EditCommand::Cut));

        let near = Point { x: at.x + 6., y: at.y + 6. };
        let mut menus = opened();
        menus.press(near);
        assert_eq!(menus.release(near), chosen(EditCommand::Undo));
        let mut menus = opened();
        menus.press(Point { x: 10., y: 100. });
        assert!(menus.open().is_none() && menus.release(middle(0.)).is_none());

        let mut menus = opened();
        for key in ["down", "down", "return"] {
            let choice = menus.key(&AsciiMenuText, key).unwrap();
            assert_eq!(choice, if key == "return" { chosen(EditCommand::Cut) } else { None });
        }
        let mut menus = opened();
        menus.type_text(&AsciiMenuText, "p", 0.).unwrap();
        assert_eq!(menus.key(&AsciiMenuText, "return").unwrap(), chosen(EditCommand::Paste));
        let mut menus = opened();
        assert_eq!(menus.key(&AsciiMenuText, "escape").unwrap(), None);
        assert!(menus.open().is_none());
        let mut menus = opened();
        menus.resize(WINDOW);
        assert!(menus.open().is_some());
        menus.resize(Size { width: 170., ..WINDOW });
        assert!(menus.open().is_none());
    }

    #[test]
    fn a_menu_grows_from_its_click_and_a_closed_one_leaves() {
        let mut menus = EditMenus::default();
        let shown = |menus: &EditMenus| menus.shown().map(|shown| shown.map(|shown| (shown.pose.scale, shown.pose.opacity)));
        menus.show(menu([20., 10.], vec![EditCommand::Paste], &[EditCommand::Paste], WINDOW, false), Point { x: 20., y: 10. });
        menus.follow(1., false);
        assert_eq!(shown(&menus), [None, None]);
        menus.show(menu([20., 10.], vec![EditCommand::Paste], &[], WINDOW, false), Point { x: 20., y: 10. });
        assert!(menus.moves());
        menus.follow(2., false);
        let [None, Some((scale, opacity))] = shown(&menus) else { panic!() };
        assert!(scale < 1. && opacity < 1. && menus.moves());
        menus.follow(9., false);
        assert_eq!(shown(&menus), [None, Some((1., 1.))]);
        assert!(!menus.moves());
        menus.close();
        assert!(menus.moves());
        menus.follow(9., false);
        assert!(shown(&menus)[0].is_some() && shown(&menus)[1].is_none());
        menus.follow(12., false);
        assert_eq!(shown(&menus), [None, None]);
        assert!(!menus.moves());
    }

    #[test]
    fn a_command_works_only_when_it_has_something_to_do() {
        use EditCommand::*;
        let works = |edit: &TextEdit, is_secret| -> Vec<_> {
            EditCommand::EDITING.into_iter().filter(|command| command.works_on(edit, is_secret)).collect()
        };
        let mut edit = TextEdit::new("", 0, false);
        assert_eq!(works(&edit, false), [Paste]);
        edit.replace(&AsciiCharacters, "hello", EditKind::Typing).unwrap();
        assert_eq!(works(&edit, false), [Undo, Paste, SelectAll]);
        edit.select(1, 3);
        assert_eq!(works(&edit, false), [Undo, Cut, Copy, Paste, Delete, SelectAll]);
        assert_eq!(works(&edit, true), [Undo, Paste, Delete, SelectAll]);
        edit.select(0, 5);
        assert_eq!(works(&edit, false), [Undo, Cut, Copy, Paste, Delete]);
        edit.undo();
        assert_eq!(works(&edit, false), [Redo, Paste]);
        assert!(!NoGuesses.works_on(&edit, false) && Guess("world".into()).works_on(&edit, false));
    }

    #[test]
    fn titles_come_from_the_app_and_fall_back_to_english() {
        let words = |key: &str| Some(if key == "uRl-iY-unG.title" { "Ausschneiden".into() } else { key.into() });
        let titles = EditCommand::EDITING.map(|command| command.title(words));
        assert_eq!(titles, ["Undo", "Redo", "Ausschneiden", "Copy", "Paste", "Delete", "Select All"]);
    }
}
