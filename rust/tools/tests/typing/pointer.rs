use super::{
    keyboard::{Keyboard, Text},
    lines::Lines,
    recording::{Event, number, quoted},
    screen::Screen,
};
use loom_runtime::{
    controls::{
        Point,
        caret_places::{CaretPlaces, Letter},
        field::TextEdit,
        field_display::FieldGeometry,
        field_geometry::{FieldBytes, FieldLayout, Line, ShapedField},
        field_style::FieldMode,
        field_viewport::FieldViewport,
        hover::CursorName,
        keyboard::SHIFT,
        text_drag::{Landing, TextDrag},
    },
    identity::InstanceId,
    layout::{box_model::Size, style::Align, tree::Kind},
    model::Frame,
};
use loom_tools::Value;
use std::ops::{Range, RangeInclusive};

const LETTER: f64 = 8.;
const HEIGHT: f64 = 16.;
const DESCENT: f64 = 4.;

struct Shape<'a> {
    edit: &'a TextEdit,
    lines: Vec<(Vec<Letter>, bool)>,
    two_way: bool,
}

impl Shape<'_> {
    fn letters(&self, line: usize) -> &[Letter] {
        &self.lines[line].0
    }
}

impl ShapedField for Shape<'_> {
    fn glyph_x(&self, line: usize, byte: usize) -> f64 {
        let unit = self.edit.utf16_for_byte(byte);
        let letters = self.letters(line);
        let found = letters
            .iter()
            .find(|letter| letter.start == unit)
            .map(|letter| letter.leading);
        found
            .or_else(|| letters.last().map(|letter| letter.trailing))
            .unwrap_or(0.)
    }

    fn byte_at(&self, line: usize, x: f64) -> usize {
        let letters = self.letters(line);
        let x = x.clamp(0., letters.len() as f64 * LETTER);
        let edges = letters.iter().flat_map(|letter| {
            [
                (letter.start, letter.leading, letter),
                (letter.end, letter.trailing, letter),
            ]
        });
        let middle = |letter: &Letter| (letter.leading + letter.trailing) / 2.;
        let near = edges.min_by(|a, b| {
            let far = |(_, edge, letter): &(usize, f64, &Letter)| {
                ((edge - x).abs(), (middle(letter) - x).abs())
            };
            far(a).partial_cmp(&far(b)).unwrap()
        });
        near.map_or(0, |(unit, ..)| self.edit.byte(unit))
    }

    fn caret_places(&self, line: usize) -> Option<CaretPlaces> {
        let (letters, rtl) = &self.lines[line];
        (self.two_way && !letters.is_empty()).then(|| CaretPlaces::new(letters, *rtl, false))
    }

    fn is_right_to_left(&self, line: usize) -> bool {
        self.lines[line].1
    }

    fn extents(&self, line: usize, bytes: Range<usize>, mut emit: impl FnMut(RangeInclusive<f64>)) {
        for letter in self
            .letters(line)
            .iter()
            .filter(|letter| bytes.contains(&self.edit.byte(letter.start)))
        {
            emit(letter.leading.min(letter.trailing)..=letter.leading.max(letter.trailing));
        }
    }
}

struct Field {
    id: String,
    instance: u32,
    identity: InstanceId,
    edit: TextEdit,
    viewport: FieldViewport,
}

impl Field {
    fn look<T>(
        &mut self,
        screen: &Screen,
        lines: &Lines,
        look: impl FnOnce(&mut FieldLayout<'_, Shape<'_>>, FieldMode, &mut FieldViewport) -> T,
    ) -> T {
        let size = screen.frame(self.instance);
        let area = Frame {
            x: 0.,
            y: 0.,
            ..size
        };
        let scaled = |letter: &Letter| Letter {
            leading: letter.leading * LETTER,
            trailing: letter.trailing * LETTER,
            ..*letter
        };
        let shape = Shape {
            edit: &self.edit,
            lines: lines
                .rows()
                .map(|(_, letters, rtl)| (letters.iter().map(scaled).collect(), rtl))
                .collect(),
            two_way: lines.is_two_way(),
        };
        let rows: Vec<_> = lines
            .rows()
            .enumerate()
            .map(|(row, (units, ..))| Line {
                start: self.edit.byte(units.start),
                end: self.edit.byte(units.end),
                lead: 0.,
                baseline: (row as f64 + 1.) * HEIGHT - DESCENT,
            })
            .collect();
        let widths = shape
            .lines
            .iter()
            .map(|(letters, _)| letters.len() as f64 * LETTER);
        let size = Size {
            width: widths.fold(0., f64::max),
            height: rows.len() as f64 * HEIGHT,
        };
        let multiline = self.edit.multiline;
        let mode = FieldMode {
            kind: Kind::TextField,
            multiline,
            hint: false,
            mirrored: false,
            wraps: multiline,
            align: Align::Start,
        };
        let end = if multiline { 0. } else { size.width };
        let mut layout = FieldLayout {
            edit: &self.edit,
            bytes: FieldBytes::Plain { prefix: 0 },
            shape: &shape,
            lines: &rows,
            placement: mode.place(
                area,
                size,
                end,
                self.viewport.scroll,
                self.viewport.shift,
                0.,
            ),
            ascent: HEIGHT - DESCENT,
            descent: DESCENT,
            hint_at_end: false,
            wraps: multiline,
            spot: None,
        };
        look(&mut layout, mode, &mut self.viewport)
    }
}

#[derive(Default)]
pub struct Pointer {
    drag: Option<TextDrag>,
    is_selecting: bool,
    at_edge: bool,
    modifiers: u32,
    fields: Vec<Field>,
    offered: String,
}

impl Pointer {
    fn open(&mut self, screen: &Screen, keyboard: &Keyboard, instance: u32) -> (Field, Lines) {
        let identity = screen.instance(instance).identity;
        let edit = keyboard.shown(screen, instance);
        let is_focused = keyboard.instance() == Some(instance);
        let known = self
            .fields
            .iter()
            .position(|field| field.identity == identity)
            .map(|at| self.fields.remove(at));
        let kept = known.filter(|field| is_focused || field.edit.text() == edit.text());
        let lines = if is_focused {
            keyboard.lines.clone()
        } else {
            Lines::unwrapped(edit.text())
        };
        let viewport = kept.map(|field| field.viewport).unwrap_or_default();
        (
            Field {
                id: screen.id(instance).unwrap_or_default(),
                instance,
                identity,
                edit,
                viewport,
            },
            lines,
        )
    }

    pub fn point(&mut self, screen: &Screen, keyboard: &Keyboard, event: &Event) -> Point {
        let along = |name| event.number(name).unwrap_or(0.);
        let Some(instance) = event.text("id").map(|id| screen.named(id).unwrap()) else {
            return Point {
                x: along("x"),
                y: along("y"),
            };
        };
        let (frame, inside) = (screen.frame(instance), along("inside"));
        let (middle, center) = (frame.x + frame.width / 2., frame.y + frame.height / 2.);
        match event.text("edge") {
            Some("left") => Point {
                x: frame.x + inside,
                y: center,
            },
            Some("right") => Point {
                x: frame.x + frame.width - inside,
                y: center,
            },
            Some("top") => Point {
                x: middle,
                y: frame.y + inside,
            },
            Some("bottom") => Point {
                x: middle,
                y: frame.y + frame.height - inside,
            },
            _ => {
                let (mut field, lines) = self.open(screen, keyboard, instance);
                let caret = field.look(screen, &lines, |layout, _, _| {
                    layout.caret(along("offset") as usize, None)
                });
                self.fields.push(field);
                Point {
                    x: frame.x + caret.x + along("dx"),
                    y: frame.y + caret.y + caret.height / 2.,
                }
            }
        }
    }

    fn aim(
        &mut self,
        screen: &mut Screen,
        keyboard: &Keyboard,
        drag: &mut TextDrag,
        point: Point,
        scrolls: bool,
    ) {
        drag.leave(point, self.modifiers);
        if let Some(hit) = screen.page.text_drop_at(point).unwrap() {
            let (mut field, lines) = self.open(screen, keyboard, hit.instance);
            let is_focused = keyboard.instance() == Some(hit.instance);
            let scrolls = scrolls && (is_focused || !screen.is_search(hit.instance));
            let spot = field.look(screen, &lines, |layout, _, viewport| {
                if scrolls {
                    drag.scroll(layout, viewport, hit.point, screen.surface.now);
                }
                layout.spot_at(&Text, hit.point).unwrap()
            });
            drag.aim(Landing {
                field: field.identity,
                spot,
            });
            self.fields.push(field);
        }
        let target = drag.landing().map(|landing| landing.field);
        self.fields.retain(|field| {
            Some(field.identity) == target || Some(field.instance) == keyboard.instance()
        });
    }

    pub fn down(
        &mut self,
        screen: &mut Screen,
        keyboard: &mut Keyboard,
        point: Point,
        modifiers: u32,
    ) {
        self.is_selecting = false;
        let Some(hit) = screen.page.text_drop_at(point).unwrap() else {
            return;
        };
        if keyboard.instance() != Some(hit.instance) {
            keyboard.focus(screen, Some(hit.instance));
        }
        keyboard.settle(screen);
        let (mut field, lines) = self.open(screen, keyboard, hit.instance);
        let source = field.identity;
        let (spot, drag) = field.look(screen, &lines, |layout, _, _| {
            let drag = TextDrag::begin(source, layout, &Text, hit.point, point, 1, modifiers);
            (layout.spot_at(&Text, hit.point).unwrap(), drag.unwrap())
        });
        self.drag = drag;
        if self.drag.is_none() {
            let anchor = if modifiers & SHIFT == 0 {
                spot.offset
            } else {
                field.edit.anchor()
            };
            keyboard.select(screen, anchor, spot.offset);
            self.is_selecting = true;
        }
        self.fields.push(field);
    }

    pub fn moved(
        &mut self,
        screen: &mut Screen,
        keyboard: &mut Keyboard,
        point: Point,
        modifiers: u32,
    ) {
        self.modifiers = modifiers;
        if let Some(mut drag) = self.drag.take() {
            if drag.lift(point) {
                self.aim(screen, keyboard, &mut drag, point, true);
            }
            self.drag = Some(drag);
        } else if let Some(instance) = keyboard.instance().filter(|_| self.is_selecting) {
            let frame = screen.frame(instance);
            let local = Point {
                x: point.x - frame.x,
                y: point.y - frame.y,
            };
            let (mut field, lines) = self.open(screen, keyboard, instance);
            let spot = field.look(screen, &lines, |layout, _, _| {
                layout.spot_at(&Text, local).unwrap()
            });
            keyboard.select(screen, field.edit.anchor(), spot.offset);
            self.fields.push(field);
        }
    }

    pub fn up(
        &mut self,
        screen: &mut Screen,
        keyboard: &mut Keyboard,
        point: Point,
        modifiers: u32,
    ) {
        self.is_selecting = false;
        self.modifiers = modifiers;
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        if !drag.is_active() {
            let offset = drag.pressed().offset;
            return keyboard.select(screen, offset, offset);
        }
        self.aim(screen, keyboard, &mut drag, point, false);
        if let Some(landing) = drag
            .landing()
            .filter(|_| drag.is_current(keyboard.focused()))
        {
            keyboard.drop_text(screen, landing, drag.text(), drag.moved());
        }
    }

    pub fn cancel(&mut self) {
        self.drag = None;
    }

    pub fn frame(&mut self, screen: &mut Screen, keyboard: &Keyboard) {
        let now = screen.surface.now;
        if let Some(mut drag) = self
            .drag
            .take_if(|drag| drag.scrolls_at().is_some_and(|at| at <= now))
        {
            let point = drag.pointer();
            self.aim(screen, keyboard, &mut drag, point, true);
            self.drag = Some(drag);
        }
    }

    pub fn follow(&mut self, screen: &mut Screen, keyboard: &Keyboard, event: &Event) {
        if event.kind != "wait" {
            self.at_edge = event.text("edge").is_some();
        }
        self.drag
            .take_if(|drag| !drag.is_current(keyboard.focused()));
        if let Some(instance) = keyboard.instance() {
            let known = self
                .fields
                .iter()
                .find(|field| field.instance == instance)
                .map(|field| field.edit.clone());
            let (mut field, lines) = self.open(screen, keyboard, instance);
            if known.as_ref() != Some(&field.edit) {
                let height = lines.rows().count() as f64 * HEIGHT;
                field.look(screen, &lines, |layout, mode, viewport| {
                    viewport.reveal(layout, mode, height, false, true)
                });
            }
            self.fields.push(field);
        }
        let offered = self
            .drag
            .as_ref()
            .filter(|drag| drag.is_active())
            .map_or("", TextDrag::text);
        if self.offered != offered {
            self.offered = offered.to_owned();
            screen
                .calls
                .push(("offer".to_owned(), vec![Value::String(offered.into())]));
        }
    }

    pub fn state(&self) -> Vec<(String, String)> {
        let mut values = Vec::new();
        let mut add = |key: &str, value: String| values.push((key.to_owned(), value));
        let Some(drag) = &self.drag else {
            return values;
        };
        if !drag.is_active() {
            add("drag", "held".into());
            return values;
        }
        add("drag", quoted(drag.label()));
        let cursor = match drag.cursor() {
            CursorName::Arrow => "arrow",
            CursorName::DragCopy => "copy",
            CursorName::OperationNotAllowed => "no",
            cursor => cursor.as_str(),
        };
        add("drag.cursor", cursor.into());
        let Some((landing, field)) = drag.landing().and_then(|landing| {
            let field = self
                .fields
                .iter()
                .find(|field| field.identity == landing.field)?;
            Some((landing, field))
        }) else {
            return values;
        };
        let id = &field.id;
        add(
            "drag.over",
            if self.at_edge {
                id.clone()
            } else {
                format!("{id} {}", landing.spot.offset)
            },
        );
        let scrolled = field.viewport.scroll + field.viewport.shift;
        if scrolled != 0. {
            add("drag.scroll", number(scrolled));
        }
        values
    }
}
