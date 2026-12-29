use super::{lines::Lines, screen::Screen};
use loom_runtime::{
    controls::{
        batch::Input as PageInput,
        caret::SyncedText,
        characters::Characters,
        clipboard::Permissions,
        editing::{Context, Editing, FieldActions, Step},
        field::{EditKind, FieldEditor, Grapheme, TextEdit},
        field_display::FieldUpdate,
        input_keys::{System, code, editor_command},
        keyboard::{COMMAND, CONTROL, OPTION, SHIFT},
        search,
        text_drag::{self, Landing},
    },
    identity::InstanceId,
    layout::{drafts, tree::Kind},
    model::SlotId,
    session::{Event, Input},
};
use std::{borrow::Cow, collections::BTreeMap, ops::Range};

const LINE_LIMIT: u16 = 27;
const TAP: u16 = 35;
const CHANGE: u16 = 36;
const SECURE: u16 = 63;
const LIMIT: u16 = 64;
const ALLOW: u16 = 161;
const REMOVE: u16 = 167;

const ZEROS: [char; 4] = ['0', '\u{660}', '\u{6f0}', '\u{966}'];

fn decimal(digit: char) -> Option<u8> {
    let zero = ZEROS.into_iter().rfind(|zero| *zero <= digit)?;
    u8::try_from(digit as u32 - zero as u32)
        .ok()
        .filter(|value| *value < 10)
}

pub struct Text;

impl Characters for Text {
    fn non_ascii(&self, text: &str) -> Option<Cow<'_, [Grapheme]>> {
        let characters = loom_strings::characters(text).map(|character| {
            let first = character.chars().next().unwrap();
            Grapheme {
                bytes: character.len(),
                letter: first.is_alphabetic(),
                number: first.is_numeric(),
                decimal: decimal(first),
                newline: matches!(first, '\n'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}'),
                whitespace: first.is_whitespace(),
            }
        });
        Some(characters.collect())
    }
}

struct Field {
    identity: InstanceId,
    instance: u32,
    editor: FieldEditor,
    synced: SyncedText,
    actions: FieldActions,
    binding: Option<SlotId>,
    search: bool,
}

struct Draft {
    identity: InstanceId,
    text: String,
    binding: search::Binding,
}

pub struct Keyboard {
    system: System,
    editing: Editing,
    focused: Option<InstanceId>,
    field: Option<Field>,
    drafts: Vec<Draft>,
    pub lines: Lines,
}

impl Field {
    fn open(screen: &Screen, instance: u32, draft: Option<String>) -> Self {
        let node = screen.instance(instance);
        let kind = Kind::from_code(node.kind);
        let action = |key| screen.property(instance, key).and_then(|p| p.action);
        let actions = FieldActions {
            plain: kind == Some(Kind::TextField),
            line_limit: screen.integer(instance, LINE_LIMIT).unwrap_or(1),
            secure: screen.truth(instance, SECURE),
            secret: false,
            tap: action(TAP),
            remove: action(REMOVE),
        };
        let binding = screen.binding(instance);
        let text = binding.map(|slot| screen.text(slot)).unwrap_or_default();
        let limit = screen.integer(instance, LIMIT).unwrap_or(0) as usize;
        let shown = draft.unwrap_or_else(|| text.clone());
        let mut editor = FieldEditor::new(&shown, actions.takes_lines(), limit, 1);
        editor.edit.allow = screen.string(instance, ALLOW).unwrap_or_default();
        Self {
            identity: node.identity,
            instance,
            editor,
            synced: SyncedText { text },
            actions,
            binding,
            search: kind == Some(Kind::SearchField),
        }
    }

    fn save(&mut self, screen: &mut Screen) {
        let Some(text) = self
            .synced
            .unsaved(&Text, &self.editor, self.search)
            .unwrap()
        else {
            return;
        };
        let arguments = [Input::Text(text)];
        let changed = screen.property(self.instance, CHANGE).filter(|p| p.action.is_some());
        let set = self.binding.map(|slot| Event::Set(slot, arguments[0]));
        let changed = changed.map(|_| Event::ActivateWith { instance: self.instance, property: CHANGE, arguments: &arguments });
        let events: Vec<_> = set.into_iter().chain(changed).collect();
        if !events.is_empty() {
            screen.step(&events);
        }
    }
}

pub fn flags(system: System, held: &[&str]) -> u32 {
    held.iter().fold(0, |flags, key| {
        flags
            | match *key {
                "shift" => SHIFT,
                "alt" => OPTION,
                "ctrl" if system == System::Mac => CONTROL,
                "ctrl" | "cmd" => COMMAND,
                key => panic!("a key that is held: {key}"),
            }
    })
}

impl Keyboard {
    pub fn new(system: System) -> Self {
        let mut editing = Editing::default();
        editing.windows = system == System::Windows;
        editing.mac = system == System::Mac;
        editing.field = true;
        Self {
            system,
            editing,
            focused: None,
            field: None,
            drafts: Vec::new(),
            lines: Lines::new("", &BTreeMap::new()),
        }
    }

    pub fn instance(&self) -> Option<u32> {
        self.field.as_ref().map(|field| field.instance)
    }

    pub fn edit(&self) -> Option<&TextEdit> {
        self.field.as_ref().map(|field| &field.editor.edit)
    }

    pub fn focused(&self) -> Option<(InstanceId, &TextEdit)> {
        self.field
            .as_ref()
            .map(|field| (field.identity, &field.editor.edit))
    }

    pub fn shown(&self, screen: &Screen, instance: u32) -> TextEdit {
        if let Some(field) = self
            .field
            .as_ref()
            .filter(|field| field.instance == instance)
        {
            return field.editor.edit.clone();
        }
        let identity = screen.instance(instance).identity;
        let draft = self.drafts.iter().find(|draft| draft.identity == identity);
        Field::open(screen, instance, draft.map(|draft| draft.text.clone()))
            .editor
            .edit
    }

    pub fn settle(&mut self, screen: &mut Screen) {
        if self.edit().is_some_and(|edit| edit.marked().is_some()) {
            self.unmark(screen);
        }
    }

    pub fn drop_text(
        &mut self,
        screen: &mut Screen,
        landing: Landing,
        text: &str,
        moved: Option<Range<usize>>,
    ) {
        let instance = screen.find(landing.field).unwrap();
        if self.instance() == Some(instance) {
            self.settle(screen);
        }
        let drop = |edit: &TextEdit| {
            text_drag::dropped(
                edit,
                &Text,
                text,
                landing.spot.offset,
                moved.clone(),
                screen.is_search(instance),
            )
            .unwrap()
        };
        if drop(&self.shown(screen, instance)).is_none() {
            return;
        }
        let is_search = screen.is_search(instance);
        if self.instance() != Some(instance) {
            self.focus(screen, Some(instance));
        }
        self.change(screen, |edit| {
            let dropped =
                text_drag::dropped(edit, &Text, text, landing.spot.offset, moved, is_search);
            if let Some(dropped) = dropped.unwrap() {
                *edit = dropped;
            }
        });
    }

    pub fn measure(&mut self, measured: &BTreeMap<String, String>) {
        self.lines = Lines::new(self.edit().map_or("", TextEdit::text), measured);
    }

    pub fn caret(&self) -> Option<(usize, usize)> {
        self.lines.shown(self.editing.caret(self.edit()?))
    }

    fn leave(&mut self, screen: &mut Screen, mut field: Field) {
        let Some(instance) = screen.find(field.identity) else {
            return;
        };
        field.instance = instance;
        let composed = field.editor.edit.marked().is_some();
        field.editor.edit.unmark(&Text).unwrap();
        if composed {
            field.save(screen);
        }
        let text = field.editor.edit.text().to_owned();
        let keeps = field.search && !field.actions.secure && !text.is_empty();
        if keeps {
            let binding = search::Binding {
                text: field.synced.text,
            };
            self.drafts.push(Draft {
                identity: field.identity,
                text,
                binding,
            });
        }
    }

    fn read_drafts(&mut self, screen: &mut Screen) {
        for mut draft in std::mem::take(&mut self.drafts) {
            let Some(instance) = screen.find(draft.identity) else {
                continue;
            };
            let text = screen
                .binding(instance)
                .map(|slot| screen.text(slot))
                .unwrap_or_default();
            let (replaces, closes) = draft.binding.received(&text, &draft.text, true, false);
            if replaces {
                draft.text = text;
            }
            if !closes {
                self.drafts.push(draft);
            }
        }
        let kept = self
            .drafts
            .iter()
            .map(|draft| (draft.identity, draft.text.as_str()));
        let active = self
            .field
            .as_ref()
            .filter(|field| field.search && !field.actions.secure)
            .map(|field| (field.identity, field.editor.edit.text()));
        let drafts = kept.chain(active).map(|(identity, text)| drafts::Draft {
            field: drafts::DraftField::Nameless(identity),
            text: text.to_owned(),
        });
        screen.page.take_drafts(drafts.collect());
    }

    pub fn focus(&mut self, screen: &mut Screen, instance: Option<u32>) {
        let identity = instance.map(|instance| screen.instance(instance).identity);
        if self.field.as_ref().map(|field| field.identity) != identity
            && let Some(field) = self.field.take()
        {
            self.leave(screen, field);
        }
        self.focused = identity;
        screen.input(PageInput::Focus(instance));
        self.follow(screen);
    }

    pub fn follow(&mut self, screen: &mut Screen) {
        let focused = self.focused.and_then(|identity| screen.find(identity));
        if focused.is_none() {
            self.focused = None;
        }
        let identity = self.focused;
        if self.field.as_ref().map(|field| field.identity) != identity {
            if let Some(field) = self.field.take() {
                self.leave(screen, field);
            }
            self.editing.reset_selection();
            if let Some(instance) = focused {
                let draft = self
                    .drafts
                    .iter()
                    .position(|draft| Some(draft.identity) == identity);
                let draft = draft.map(|at| self.drafts.remove(at).text);
                let field = Field::open(screen, instance, draft);
                self.editing.secure = field.actions.secure;
                self.field = Some(field);
            }
        }
        self.read_drafts(screen);
        if let (Some(field), Some(instance)) = (&mut self.field, focused) {
            field.instance = instance;
            if let Some(slot) = field.binding
                && field.editor.edit.marked().is_none()
                && field
                    .synced
                    .receive(&Text, &mut field.editor, &screen.text(slot))
                    .unwrap()
            {
                self.editing.reset_selection();
            }
            screen.input(PageInput::Field(FieldUpdate {
                identity: field.identity,
                edit: &field.editor.edit,
                key_window: true,
            }));
        }
    }

    fn change(&mut self, screen: &mut Screen, change: impl FnOnce(&mut TextEdit)) {
        if let Some(field) = &mut self.field {
            change(&mut field.editor.edit);
            field.save(screen);
            self.editing.reset_selection();
            self.follow(screen);
        }
    }

    pub fn insert(&mut self, screen: &mut Screen, text: &str, kind: EditKind) {
        let Some(field) = &self.field else { return };
        let (edit, search) = (&field.editor.edit, field.search);
        if search && !search::accepts(Some(text), edit.selection(), edit.text().is_empty()) {
            return;
        }
        let pasted = match kind {
            EditKind::Other => edit.paste_text(&Text, text).unwrap(),
            _ => text.to_owned(),
        };
        self.change(screen, |edit| {
            edit.replace(&Text, &pasted, kind).unwrap();
        });
    }

    pub fn mark(&mut self, screen: &mut Screen, text: &str, selected: Option<Range<usize>>) {
        if self
            .field
            .as_ref()
            .is_some_and(|field| field.actions.secure)
        {
            return;
        }
        self.change(screen, |edit| edit.mark(text, selected));
    }

    pub fn unmark(&mut self, screen: &mut Screen) {
        self.change(screen, |edit| edit.unmark(&Text).unwrap());
    }

    pub fn cancel(&mut self, screen: &mut Screen) {
        self.change(screen, TextEdit::cancel);
    }

    pub fn select(&mut self, screen: &mut Screen, anchor: usize, caret: usize) {
        self.change(screen, |edit| edit.select(anchor, caret));
    }

    pub fn key(&mut self, screen: &mut Screen, name: &str, held: &[&str]) {
        let Some(field) = &mut self.field else { return };
        let flags = flags(self.system, held);
        let edit = &mut field.editor.edit;
        if name == "escape" {
            if edit.marked().is_some() {
                return self.cancel(screen);
            }
            if field.search {
                self.change(screen, |edit| {
                    let all = 0..edit.length();
                    edit.replace_range(&Text, Some(all), "", EditKind::Other)
                        .unwrap();
                });
            }
            screen.input(PageInput::Key("escape"));
            if screen.text(screen.slot("$focusedField")).is_empty() {
                self.focused = None;
            }
            return self.follow(screen);
        }
        let Some(command) = editor_command(self.system, code(name).unwrap_or(0), Some(name), flags)
        else {
            return;
        };
        let instance = field.instance;
        let breaks = flags & (SHIFT | OPTION) != 0;
        let step = field
            .actions
            .step(command, breaks, || edit.text().is_empty());
        if step != Step::Pass && edit.marked().is_some() {
            edit.unmark(&Text).unwrap();
            field.save(screen);
        }
        let edit = &mut field.editor.edit;
        match step {
            Step::Pass => {
                let permissions = Permissions {
                    editable: true,
                    imports: true,
                    exports: true,
                };
                let context = Context {
                    rules: &Text,
                    geometry: &self.lines,
                    permissions,
                    session: 1,
                    revision: 1,
                };
                self.editing.perform(edit, &context, command).unwrap();
                field.save(screen);
            }
            Step::Newline => return self.insert(screen, "\n", EditKind::Typing),
            Step::Remove(_) => screen.activate(instance, REMOVE, &[Input::Null]),
            Step::Submit(_) => {
                let text = edit.text().to_owned();
                screen.activate(instance, TAP, &[Input::Text(&text)]);
            }
            Step::Handled | Step::SubmitSecret => (),
        }
        self.follow(screen);
    }
}
