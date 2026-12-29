use super::{Point, popover::clipped_anchor, swift_max, swift_min};
use crate::{
    model::{Frame, StringId, Value},
    values::{Result, Values},
};
use std::{collections::HashSet, ops::Range};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Left,
    Right,
    Backspace,
    Newline,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Keep,
    Select(Option<usize>),
    Edit,
    Remove(usize),
    RemoveAtStart,
}

pub fn step(
    key: Option<Key>,
    enabled: bool,
    text: Range<usize>,
    selected: Option<usize>,
    count: usize,
    removes_at_start: bool,
) -> (Action, bool) {
    use Action::*;
    use Key::*;
    if !enabled || key == Some(Newline) {
        return (Keep, true);
    }
    if !text.is_empty() {
        return (Select(None), false);
    }
    if text.start > 0 {
        return (Keep, false);
    }
    match (key, selected) {
        (Some(Left), Some(i)) => (Select(Some(i.saturating_sub(1))), true),
        (Some(Left | Backspace), None) if count > 0 => (Select(Some(count - 1)), true),
        (Some(Left), None) => (Keep, true),
        (Some(Right), Some(i)) => {
            let next = i.saturating_add(1);
            (
                if next == count {
                    Edit
                } else {
                    Select(Some(next))
                },
                true,
            )
        }
        (Some(Backspace), Some(i)) => (Remove(i), true),
        (Some(Backspace), None) if removes_at_start => (RemoveAtStart, true),
        _ => (Keep, false),
    }
}

pub fn after_removing(index: usize, count: usize) -> Action {
    if count == 0 || index == count {
        Action::Edit
    } else {
        Action::Select(Some(index.min(count - 1)))
    }
}

#[derive(Default)]
pub struct Caret {
    pub forward: bool,
}
impl Caret {
    pub fn moved(&mut self, previous: Option<Range<usize>>, selection: Range<usize>) {
        self.forward = previous.is_some_and(|p| p.start == selection.start);
    }
    pub fn character(&self, selection: Range<usize>, focused: bool, length: usize) -> Range<usize> {
        let caret = if !focused {
            0
        } else if self.forward {
            selection.end
        } else {
            selection.start
        };
        let location = caret.saturating_sub(1);
        location..location + length.min(1)
    }
    pub fn line_width(text: f64, width: f64, padding: f64) -> f64 {
        swift_max(width, text.ceil() + 2. * padding)
    }
    pub fn offset(character: Frame, padding: f64, from: f64, width: f64, line: f64) -> f64 {
        let left = character.x - padding;
        let right = left + (character.width + padding * 2.);
        swift_min(
            swift_max(0., swift_min(left, swift_max(from, right - width))),
            line - width,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Ink {
    Accent,
    AccentSelected,
    Failed,
    FailedSelected,
}
impl Ink {
    pub fn new(selected: bool, failed: bool) -> Self {
        match (selected, failed) {
            (false, false) => Self::Accent,
            (true, false) => Self::AccentSelected,
            (false, true) => Self::Failed,
            (true, true) => Self::FailedSelected,
        }
    }
    pub fn lighter(component: f64) -> f64 {
        swift_min(component + 0.1, 1.)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token<T = StringId> {
    pub id: i64,
    pub title: T,
}

pub fn read(
    values: Values<'_>,
    value: Value,
) -> Result<impl ExactSizeIterator<Item = Result<Token<Value>>> + '_> {
    let list = match value {
        Value::List(range) => values.list(range)?,
        _ => &[],
    };
    Ok(list.iter().enumerate().map(move |(index, &v)| {
        let mut id = index as i64;
        let Value::Record(record) = v else {
            return Ok(Token { id, title: v });
        };
        let mut title = None;
        let mut name = Value::Null;
        let (keys, items) = values.record(record)?;
        for (&k, &v) in keys.iter().zip(items) {
            match values.string(k)? {
                "id" => id = values.integer(v).unwrap_or(id),
                "title" => title = Some(v),
                "name" => name = v,
                _ => (),
            }
        }
        Ok(Token {
            id,
            title: title.unwrap_or(name),
        })
    }))
}

const SMALL_LIST: usize = 64;

enum IdIndex<'a> {
    Sorted(&'a [i64]),
    Set(&'a HashSet<i64>),
}

impl<'a> IdIndex<'a> {
    fn new(
        ids: impl ExactSizeIterator<Item = i64>,
        buffer: &'a mut [i64; SMALL_LIST],
        set: &'a mut HashSet<i64>,
    ) -> Self {
        if let Some(keys) = buffer.get_mut(..ids.len()) {
            for (key, id) in keys.iter_mut().zip(ids) {
                *key = id;
            }
            keys.sort_unstable();
            Self::Sorted(keys)
        } else {
            set.clear();
            set.extend(ids);
            Self::Set(set)
        }
    }

    fn contains(&self, id: i64) -> bool {
        match self {
            Self::Sorted(keys) => keys.binary_search(&id).is_ok(),
            Self::Set(keys) => keys.contains(&id),
        }
    }

    fn missing(&self, ids: impl Iterator<Item = i64>, out: &mut Vec<usize>) {
        out.extend(ids.enumerate().filter_map(|(i, id)| (!self.contains(id)).then_some(i)));
    }

    fn unique(&self, count: usize) -> bool {
        match self {
            Self::Sorted(keys) => keys.windows(2).all(|pair| pair[0] != pair[1]),
            Self::Set(keys) => keys.len() == count,
        }
    }
}

#[derive(Default)]
pub struct Difference {
    old: HashSet<i64>,
    new: HashSet<i64>,
    pub added: Vec<usize>,
    pub removed: Vec<usize>,
    pub rearranged: bool,
}
impl Difference {
    pub fn update<T: PartialEq>(&mut self, old: &[Token<T>], new: &[Token<T>]) {
        self.update_by(old, new, |t| t.id, new.starts_with(old));
    }

    pub fn update_ids(&mut self, old: &[i64], new: &[i64], same_prefix: bool) {
        self.update_by(old, new, |id| *id, same_prefix);
    }

    fn update_by<T>(&mut self, old: &[T], new: &[T], id: fn(&T) -> i64, same_prefix: bool) {
        self.added.clear();
        self.removed.clear();
        self.rearranged = false;
        if same_prefix && old.len() == new.len() {
            return;
        }
        let mut before = [0; SMALL_LIST];
        let mut after = [0; SMALL_LIST];
        let known = IdIndex::new(old.iter().map(id), &mut before, &mut self.old);
        let kept = IdIndex::new(new.iter().map(id), &mut after, &mut self.new);
        known.missing(new.iter().map(id), &mut self.added);
        kept.missing(old.iter().map(id), &mut self.removed);
        self.rearranged = !same_prefix
            && old.len() + self.added.len() == new.len()
            && known.unique(old.len())
            && kept.unique(new.len());
    }

    pub fn removed_ids(old: &[i64], new: &[i64]) -> Vec<usize> {
        if new.starts_with(old) {
            return Vec::new();
        }
        let mut buffer = [0; SMALL_LIST];
        let mut set = HashSet::new();
        let kept = IdIndex::new(new.iter().copied(), &mut buffer, &mut set);
        let mut removed = Vec::new();
        kept.missing(old.iter().copied(), &mut removed);
        removed
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum TextChange {
    None,
    Show,
    Report,
}

#[derive(Default)]
pub struct Field {
    tokens: Vec<Token>,
    failed: Vec<i64>,
    text: String,
    kept: HashSet<i64>,
    removed: Vec<Token>,
}
impl Field {
    pub fn typed(&mut self, text: &str) -> bool {
        if self.text == text {
            return false;
        }
        self.text.clear();
        self.text.push_str(text);
        true
    }
    pub fn text(&mut self, text: &str, shown: &str) -> TextChange {
        Self::text_change(self.typed(text), text == shown)
    }
    pub fn text_change(changed: bool, matches: bool) -> TextChange {
        if matches {
            TextChange::None
        } else if changed {
            TextChange::Show
        } else {
            TextChange::Report
        }
    }
    pub fn update(&mut self, tokens: &[Token]) -> bool {
        if self.tokens == tokens {
            return false;
        }
        self.tokens.clear();
        self.tokens.extend_from_slice(tokens);
        true
    }
    pub fn failed(&mut self, failed: &[i64]) -> bool {
        if self.failed == failed {
            return false;
        }
        self.failed.clear();
        self.failed.extend_from_slice(failed);
        true
    }
    pub fn removed(&mut self, leaving: &[Token]) -> &[Token] {
        self.removed.clear();
        if self.tokens != leaving {
            self.kept.clear();
            self.kept.extend(leaving.iter().map(|t| t.id));
            self.removed.extend(
                self.tokens
                    .iter()
                    .filter(|t| !self.kept.contains(&t.id))
                    .copied(),
            );
            self.update(leaving);
        }
        &self.removed
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hit {
    pub token: u64,
    pub clear: bool,
}
fn contains(rect: Frame, p: Point) -> bool {
    p.x >= rect.x && p.y >= rect.y && p.x < rect.x + rect.width && p.y < rect.y + rect.height
}
pub fn hit(
    point: Point,
    tokens: &[u64],
    frame: impl Fn(u64) -> Frame,
    clear: impl Fn(u64) -> Frame,
    local: bool,
    active: impl Fn(u64) -> bool,
) -> Option<Hit> {
    for &token in tokens.iter().rev() {
        let rect = frame(token);
        if contains(rect, point) && active(token) {
            let p = if local {
                Point {
                    x: point.x - rect.x,
                    y: point.y - rect.y,
                }
            } else {
                point
            };
            return Some(Hit {
                token,
                clear: contains(clear(token), p),
            });
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Click {
    Remove(u64),
    Select(u64),
}
#[derive(Default)]
pub struct Press {
    pressed: Option<Hit>,
}
impl Press {
    pub fn focuses(hit: bool, enabled: bool, placeholder: bool) -> bool {
        enabled && !hit && placeholder
    }
    pub fn press(&mut self, hit: Option<Hit>, enabled: bool, placeholder: bool) -> bool {
        if !enabled {
            return false;
        }
        self.pressed = hit;
        Self::focuses(hit.is_some(), enabled, placeholder)
    }
    pub fn cancel(&mut self) {
        self.pressed = None;
    }
    pub fn release(&mut self, enabled: bool, hit: impl FnOnce() -> Option<Hit>) -> Option<Click> {
        let pressed = self.pressed.take()?;
        if !enabled {
            return None;
        }
        let hit = hit()?;
        Self::click(pressed, hit)
    }
    pub fn click(pressed: Hit, hit: Hit) -> Option<Click> {
        if hit.token != pressed.token {
            return None;
        }
        Some(if pressed.clear && hit.clear {
            Click::Remove(hit.token)
        } else {
            Click::Select(hit.token)
        })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Scroll {
    pub offset: f64,
    pub content: f64,
    pub size: Point,
}
impl Scroll {
    pub fn new(size: Point) -> Self {
        Self {
            offset: 0.,
            content: 30.,
            size,
        }
    }
    pub fn limit(&self) -> f64 {
        swift_max(0., self.content - self.size.y)
    }
    pub fn overflows(&self) -> bool {
        self.content > self.size.y
    }
    pub fn bounds(&self) -> Frame {
        Frame {
            x: 0.,
            y: self.offset,
            width: self.size.x,
            height: self.size.y,
        }
    }
    pub fn knob(&self) -> Option<Frame> {
        if !self.overflows() {
            return None;
        }
        let track = self.size.y - 6.;
        let length = (track * self.size.y / self.content).round();
        let progress = self.offset / (self.content - self.size.y);
        Some(Frame {
            x: self.size.x - 9.,
            y: self.offset + 3. + ((track - length) * progress).round(),
            width: 6.,
            height: length,
        })
    }
    pub fn move_to(&mut self, y: f64) -> bool {
        let target = swift_min(swift_max(0., y), self.limit());
        if self.offset == target {
            return false;
        }
        self.offset = target;
        true
    }
    pub fn wheel_target(&self, delta: f64, precise: bool) -> f64 {
        self.offset - if precise { delta } else { delta * 10. }
    }
    pub fn host_rect(&self, rect: Frame, frame: Frame) -> Frame {
        Frame {
            x: rect.x + frame.x,
            y: rect.y + (frame.y - self.offset),
            ..rect
        }
    }
    pub fn visible_rect(&self, rect: Frame, frame: Frame) -> Option<Frame> {
        clipped_anchor(rect, self.bounds()).map(|r| self.host_rect(r, frame))
    }
}

pub fn failed_ids(values: Values<'_>, value: Value) -> Result<impl Iterator<Item = i64> + '_> {
    let list = match value {
        Value::List(range) => values.list(range)?,
        _ => &[],
    };
    Ok(list.iter().filter_map(move |&v| values.integer(v)))
}

#[cfg(test)]
#[path = "token_tests.rs"]
mod tests;

pub fn empty_input(width: f64, leading: f64, trailing: f64, top: f64, rtl: bool) -> Frame {
    let room = (width - leading - trailing).max(0.);
    let area = input(Point { x: 5., y: 4. }, room, top, rtl);
    Frame {
        x: leading + area.x,
        ..area
    }
}

#[test]
fn input_reserves_the_extra_gap_after_the_last_token() {
    let field = empty_input(190., 3., 7., 2., false);
    assert_eq!(
        field,
        Frame {
            x: 13.,
            y: 6.,
            width: 165.,
            height: 22.
        }
    );
    assert_eq!(empty_input(190., 3., 7., 2., true).x, 8.);
}

pub const CHROME: f64 = 34.;

pub struct Flow {
    pub origins: Vec<Point>,
    pub end: Point,
    pub height: f64,
}

pub fn advance(mut end: Point, item: f64, next: Option<f64>, width: f64) -> Point {
    end.x += item + 5.;
    let next = next.unwrap_or_else(|| 80f64.min(width / 3.));
    if width - (end.x + next + 5.) < 5. {
        end.x = 5.;
        end.y += 26.;
    }
    end
}

pub fn content_height(end: Point) -> f64 {
    (end.y + 26.).max(30.)
}

fn walk<T>(
    items: impl Iterator<Item = T>,
    width: f64,
    measure: bool,
    size: impl Fn(&T) -> f64,
    mut place: impl FnMut(T, Point),
) -> Point {
    let mut items = items.peekable();
    let mut end = Point { x: 5., y: 4. };
    while let Some(item) = items.next() {
        let w = size(&item);
        if !measure {
            place(item, end);
        }
        end = advance(end, w, items.peek().map(&size), width);
        if measure && content_height(end) >= 108. {
            break;
        }
    }
    end
}

pub fn flow(widths: &[f64], width: f64, measure: bool) -> Flow {
    let mut origins = Vec::with_capacity(if measure { 0 } else { widths.len() });
    let end = walk(widths.iter().copied(), width, measure, |w| *w, |_, at| origins.push(at));
    Flow { origins, end, height: content_height(end) }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Slot {
    pub width: f64,
    pub x: f64,
    pub y: f64,
}

pub fn place(slots: &mut [Slot], width: f64) -> Point {
    walk(slots.iter_mut(), width, false, |s| s.width, |s, p| {
        s.x = p.x;
        s.y = p.y;
    })
}

pub struct Chip {
    pub size: Point,
    pub title: Frame,
    pub clear: Frame,
}

pub fn chip(title: Point, clear: Point, rasterized: bool) -> Chip {
    let size = Point { x: title.x + CHROME, y: 22. };
    let clear_y = (size.y - clear.y) / 2.;
    Chip {
        size,
        title: Frame {
            x: 9.,
            y: ((size.y - title.y) / 2.).round() - if rasterized { 1. } else { 0. },
            width: title.x,
            height: title.y,
        },
        clear: Frame {
            x: size.x - 8. - clear.x,
            y: if rasterized { clear_y.round() } else { clear_y },
            width: clear.x,
            height: clear.y,
        },
    }
}

pub fn editor(end: Point, width: f64) -> (Frame, Point) {
    let y = end.y + 3.;
    (
        Frame { x: end.x, y, width: width - end.x - 5., height: 16. },
        Point { x: end.x + 6., y },
    )
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Motion {
    pub movement: u8,
    pub fades: bool,
    pub pops: bool,
}

impl Motion {
    pub fn new(fresh: bool, animated: bool, reduced: bool) -> Self {
        let fades = animated && fresh;
        let movement = if !animated || fresh { 0 } else if reduced { 1 } else { 2 };
        Self { movement, fades, pops: fades && !reduced }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Resize {
    pub height: f64,
    pub changed: bool,
    pub first: bool,
    pub animate: bool,
    pub notify: bool,
}

pub fn resize(content: f64, previous: Option<f64>, animated: bool) -> Resize {
    let height = swift_min(content, 108.);
    let first = previous.is_none();
    let changed = previous != Some(height);
    Resize {
        height, changed, first,
        animate: changed && animated && !first,
        notify: changed && !first,
    }
}

pub fn title(raw: &str) -> String {
    raw.split([
        '\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
    ])
    .filter(|row| !row.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

pub fn input(end: Point, width: f64, y: f64, rtl: bool) -> Frame {
    let size = (width - end.x - 10.).max(0.);
    Frame {
        x: if rtl {
            width - (end.x + 5. + size)
        } else {
            end.x + 5.
        },
        y: end.y + y,
        width: size,
        height: 22.,
    }
}

pub(crate) fn measure(
    session: &crate::session::Session<'_>,
    instance: u32,
    props: &[crate::session::EvaluatedProperty],
    width: f64,
    host: &mut impl crate::layout::page::TextHost,
) -> Option<crate::layout::box_model::Size> {
    use crate::layout::{box_model::Size, page::TextItem};
    let steps = props
        .iter()
        .rev()
        .find(|p| p.key == 65 && p.action.is_none())?
        .value;
    let values = session.values();
    let tokens = read(values, steps).ok()?;
    let mut widths = Vec::with_capacity(tokens.len());
    for item in tokens {
        let text = values.text(item.ok()?.title).ok()?;
        let item = TextItem {
            text: &text,
            line_limit: 1,
            instance,
        };
        let title = host.field_prompt(item, width, session, props)?.size.width;
        widths.push(title.min(width - 40.) + CHROME);
    }
    Some(Size {
        width,
        height: flow(&widths, width, true).height.min(108.),
    })
}

#[test]
fn flow_reserves_an_editor_and_wraps_at_the_next_chip() {
    let single = flow(&[50.], 150., false);
    assert_eq!(single.origins, [Point { x: 5., y: 4. }]);
    assert_eq!(single.height, 30.);
    assert_eq!(input(single.end, 150., 0., false).x, 65.);
    assert_eq!(input(single.end, 150., 0., true).x, 5.);
    let split = flow(&[84., 76.], 150., false);
    assert_eq!(split.origins[1], Point { x: 5., y: 30. });
    assert_eq!(split.height, 56.);
    assert_eq!(flow(&[100.; 10], 150., true).height, 108.);
    assert_eq!(title("\nA\r\nB\u{2028}"), "A B");
}
