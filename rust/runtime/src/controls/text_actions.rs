use super::Point;
use crate::{
    identity::InstanceId,
    model::{ActionId, Frame},
    session::Input,
};

pub const ON_TEXT_ACTION: u16 = 263;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum TextActionValue {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Double(f64),
    String(String),
    List(Vec<TextActionValue>),
    Record(Vec<(String, TextActionValue)>),
}

impl TextActionValue {
    pub fn with_input<R>(&self, f: impl FnOnce(Input<'_>) -> R) -> R {
        let mut out = None;
        let mut call = Some(f);
        let mut sink = |input: Input<'_>| {
            if let Some(f) = call.take() {
                out = Some(f(input));
            }
        };
        with_input_dyn(self, 0, &mut sink);
        out.expect("text action input callback invoked")
    }
}

fn with_input_dyn(value: &TextActionValue, depth: usize, f: &mut dyn FnMut(Input<'_>)) {
    if depth > crate::values::VALUE_DEPTH {
        f(Input::Null);
        return;
    }
    match value {
        TextActionValue::Null => f(Input::Null),
        TextActionValue::Bool(v) => f(Input::Bool(*v)),
        TextActionValue::Int(v) => f(Input::Int(*v)),
        TextActionValue::Double(v) => f(Input::Double(*v)),
        TextActionValue::String(s) => f(Input::Text(s.as_str())),
        TextActionValue::List(items) => {
            with_list_dyn(items, depth + 1, Vec::with_capacity(items.len()), f);
        }
        TextActionValue::Record(fields) => {
            with_record_dyn(fields, depth + 1, Vec::with_capacity(fields.len()), f);
        }
    }
}

fn with_list_dyn<'a>(
    items: &'a [TextActionValue],
    depth: usize,
    acc: Vec<Input<'a>>,
    f: &mut dyn FnMut(Input<'_>),
) {
    let Some((first, rest)) = items.split_first() else {
        f(Input::List(&acc));
        return;
    };
    let mut acc = Some(acc);
    with_input_dyn(first, depth, &mut |input| {
        if let Some(mut next) = acc.take() {
            next.push(input);
            with_list_dyn(rest, depth, next, f);
        }
    });
}

fn with_record_dyn<'a>(
    fields: &'a [(String, TextActionValue)],
    depth: usize,
    acc: Vec<(&'a str, Input<'a>)>,
    f: &mut dyn FnMut(Input<'_>),
) {
    let Some(((key, val), rest)) = fields.split_first() else {
        f(Input::Record(&acc));
        return;
    };
    let mut acc = Some(acc);
    with_input_dyn(val, depth, &mut |input| {
        if let Some(mut next) = acc.take() {
            next.push((key.as_str(), input));
            with_record_dyn(rest, depth, next, f);
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextActionHandler {
    pub owner: InstanceId,
    pub owner_instance: u32,
    pub action: ActionId,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextActionTarget {
    pub target: InstanceId,
    pub instance: u32,
    pub local: Point,
    pub owner: InstanceId,
    pub owner_instance: u32,
    pub action: ActionId,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextActionHit {
    pub target: InstanceId,
    pub index: usize,
    pub id: String,
    pub payload: TextActionValue,
    pub cursor: String,
    pub frame: Frame,
}

impl TextActionHit {
    pub fn new(target: InstanceId, index: usize, id: impl Into<String>) -> Self {
        Self {
            target,
            index,
            id: id.into(),
            payload: TextActionValue::Null,
            cursor: String::new(),
            frame: Frame::default(),
        }
    }

    pub fn with_payload(mut self, payload: TextActionValue) -> Self {
        self.payload = payload;
        self
    }

    pub fn with_cursor(mut self, cursor: impl Into<String>) -> Self {
        self.cursor = cursor.into();
        self
    }

    pub fn with_frame(mut self, frame: Frame) -> Self {
        self.frame = frame;
        self
    }

    pub fn is_same(&self, other: Option<&Self>) -> bool {
        other.is_some_and(|o| o.target == self.target && o.index == self.index && o.id == self.id)
    }

    pub fn cursor_name(&self) -> &str {
        super::hover::text_action(Some(self.cursor.as_str())).unwrap_or(super::hover::HAND)
    }

    pub fn cursor_kind(&self) -> u32 {
        super::hover::cursor_kind(self.cursor_name())
    }

    pub fn arguments(&self, phase: &str) -> [TextActionValue; 7] {
        arguments(phase, &self.id, self.payload.clone(), self.frame)
    }
}

pub fn first_hit<T, F, G>(
    items: &[T],
    mut is_area: F,
    mut hit_frame: G,
) -> Option<(usize, Frame)>
where
    F: FnMut(&T) -> bool,
    G: FnMut(usize, &T) -> Option<Frame>,
{
    for want_area in [true, false] {
        for (index, item) in items.iter().enumerate() {
            if is_area(item) == want_area
                && let Some(frame) = hit_frame(index, item)
            {
                return Some((index, frame));
            }
        }
    }
    None
}

pub fn arguments(
    phase: &str,
    id: &str,
    payload: TextActionValue,
    frame: Frame,
) -> [TextActionValue; 7] {
    [
        TextActionValue::String(phase.to_owned()),
        TextActionValue::String(id.to_owned()),
        payload,
        TextActionValue::Double(frame.x),
        TextActionValue::Double(frame.y),
        TextActionValue::Double(frame.width),
        TextActionValue::Double(frame.height),
    ]
}

pub fn spoiler_reveal_arguments(frame: Frame) -> [TextActionValue; 7] {
    arguments("reveal", "spoiler", TextActionValue::Null, frame)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoverTransition<Hit> {
    pub exit: Option<Hit>,
    pub enter: Option<Hit>,
}

pub fn hover_transition<Hit>(
    old: Option<Hit>,
    now: Option<Hit>,
    is_same: impl FnOnce(&Hit, Option<&Hit>) -> bool,
) -> Option<HoverTransition<Hit>> {
    if let Some(prev) = old.as_ref()
        && is_same(prev, now.as_ref())
    {
        return None;
    }
    if old.is_none() && now.is_none() {
        return None;
    }
    Some(HoverTransition {
        exit: old,
        enter: now,
    })
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct TextActionHover {
    current: Option<TextActionHit>,
}

impl TextActionHover {
    pub fn current(&self) -> Option<&TextActionHit> {
        self.current.as_ref()
    }

    pub fn clear(&mut self) -> Option<TextActionHit> {
        self.current.take()
    }

    pub fn update(&mut self, next: Option<TextActionHit>) -> Option<HoverTransition<TextActionHit>> {
        if let Some(prev) = self.current.as_ref()
            && prev.is_same(next.as_ref())
        {
            return None;
        }
        let old = self.current.take();
        if old.is_none() && next.is_none() {
            return None;
        }
        self.current = next.clone();
        Some(HoverTransition {
            exit: old,
            enter: next,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Frame {
        Frame {
            x,
            y,
            width,
            height,
        }
    }

    fn contains(frame: Frame, x: f64, y: f64) -> bool {
        x >= frame.x && x < frame.x + frame.width && y >= frame.y && y < frame.y + frame.height
    }

    #[test]
    fn hit_identity_and_cursor_resolution_match_swift() {
        let leaf = InstanceId(10);
        let other = InstanceId(20);
        let hit = TextActionHit::new(leaf, 1, "open")
            .with_cursor("crosshair")
            .with_frame(rect(1., 2., 3., 4.));

        assert!(hit.is_same(Some(&TextActionHit::new(leaf, 1, "open"))));
        for changed in [
            Some(TextActionHit::new(leaf, 2, "open")),
            Some(TextActionHit::new(leaf, 1, "copy")),
            Some(TextActionHit::new(other, 1, "open")),
            None,
        ] {
            assert!(!hit.is_same(changed.as_ref()));
        }

        assert_eq!(hit.cursor_name(), "crosshair");
        assert_eq!(hit.cursor_kind(), 7);
        let fallback = TextActionHit::new(leaf, 0, "default");
        assert_eq!(fallback.cursor_name(), "pointingHand");
        assert_eq!(fallback.cursor_kind(), 1);
        let unknown = TextActionHit::new(leaf, 0, "bad").with_cursor("telepathy");
        assert_eq!(unknown.cursor_name(), "pointingHand");
        assert_eq!(unknown.cursor_kind(), 1);
    }

    #[test]
    fn first_hit_prefers_areas_over_ranges() {
        struct Item {
            is_area: bool,
            frame: Frame,
        }
        let items = [
            Item {
                is_area: false,
                frame: rect(0., 0., 100., 20.),
            },
            Item {
                is_area: true,
                frame: rect(10., 0., 20., 20.),
            },
            Item {
                is_area: true,
                frame: rect(15., 0., 20., 20.),
            },
        ];

        let area_hit = first_hit(
            &items,
            |item| item.is_area,
            |_, item| contains(item.frame, 18., 10.).then_some(item.frame),
        );
        assert_eq!(area_hit, Some((1, rect(10., 0., 20., 20.))));

        let range_hit = first_hit(
            &items,
            |item| item.is_area,
            |_, item| contains(item.frame, 50., 10.).then_some(item.frame),
        );
        assert_eq!(range_hit, Some((0, rect(0., 0., 100., 20.))));

        let miss = first_hit(
            &items,
            |item| item.is_area,
            |_, item| contains(item.frame, 200., 10.).then_some(item.frame),
        );
        assert_eq!(miss, None);
    }

    #[test]
    fn arguments_and_spoiler_reveal_match_swift() {
        let frame = rect(4., 8., 20., 12.);
        assert_eq!(
            arguments("tap", "mention", TextActionValue::Int(42), frame),
            [
                TextActionValue::String("tap".into()),
                TextActionValue::String("mention".into()),
                TextActionValue::Int(42),
                TextActionValue::Double(4.),
                TextActionValue::Double(8.),
                TextActionValue::Double(20.),
                TextActionValue::Double(12.),
            ]
        );
        assert_eq!(
            spoiler_reveal_arguments(frame),
            [
                TextActionValue::String("reveal".into()),
                TextActionValue::String("spoiler".into()),
                TextActionValue::Null,
                TextActionValue::Double(4.),
                TextActionValue::Double(8.),
                TextActionValue::Double(20.),
                TextActionValue::Double(12.),
            ]
        );
    }

    #[test]
    fn hover_transition_and_tracker_exit_before_enter() {
        assert_eq!(
            hover_transition(None::<i32>, None, |a, b| b == Some(a)),
            None
        );
        assert_eq!(
            hover_transition(Some(2), Some(2), |a, b| b == Some(a)),
            None
        );
        assert_eq!(
            hover_transition(None, Some(1), |a, b| b == Some(a)),
            Some(HoverTransition {
                exit: None,
                enter: Some(1)
            })
        );
        assert_eq!(
            hover_transition(Some(1), Some(2), |a, b| b == Some(a)),
            Some(HoverTransition {
                exit: Some(1),
                enter: Some(2)
            })
        );
        assert_eq!(
            hover_transition(Some(2), None, |a, b| b == Some(a)),
            Some(HoverTransition {
                exit: Some(2),
                enter: None
            })
        );

        let target = InstanceId(7);
        let a1 = TextActionHit::new(target, 0, "mention").with_frame(rect(0., 0., 10., 10.));
        let a2 = TextActionHit::new(target, 0, "mention").with_frame(rect(2., 2., 10., 10.));
        let b = TextActionHit::new(target, 1, "copy").with_frame(rect(20., 0., 10., 10.));

        let mut hover = TextActionHover::default();
        assert_eq!(hover.update(None), None);
        assert_eq!(
            hover.update(Some(a1.clone())),
            Some(HoverTransition {
                exit: None,
                enter: Some(a1.clone())
            })
        );
        assert_eq!(hover.update(Some(a2)), None);
        assert_eq!(hover.current(), Some(&a1));
        assert_eq!(
            hover.update(Some(b.clone())),
            Some(HoverTransition {
                exit: Some(a1),
                enter: Some(b.clone())
            })
        );
        assert_eq!(hover.current(), Some(&b));
        assert_eq!(
            hover.update(None),
            Some(HoverTransition {
                exit: Some(b),
                enter: None
            })
        );
        assert_eq!(hover.current(), None);
        assert_eq!(hover.update(None), None);
    }

    #[test]
    fn value_with_input_converts_nested_lists_and_records() {
        let value = TextActionValue::Record(vec![
            ("peer".into(), TextActionValue::Int(42)),
            (
                "tags".into(),
                TextActionValue::List(vec![
                    TextActionValue::String("vip".into()),
                    TextActionValue::Bool(true),
                    TextActionValue::Null,
                ]),
            ),
            (
                "meta".into(),
                TextActionValue::Record(vec![("score".into(), TextActionValue::Double(1.5))]),
            ),
        ]);

        value.with_input(|input| {
            let Input::Record(fields) = input else {
                panic!("expected record");
            };
            assert_eq!(fields.len(), 3);
            assert!(matches!(fields[0], ("peer", Input::Int(42))));
            match fields[1] {
                ("tags", Input::List(items)) => {
                    assert_eq!(items.len(), 3);
                    assert!(matches!(items[0], Input::Text("vip")));
                    assert!(matches!(items[1], Input::Bool(true)));
                    assert!(matches!(items[2], Input::Null));
                }
                _ => panic!("expected tags list"),
            }
            match fields[2] {
                ("meta", Input::Record(inner)) => {
                    assert_eq!(inner.len(), 1);
                    assert!(matches!(inner[0], ("score", Input::Double(v)) if v == 1.5));
                }
                _ => panic!("expected meta record"),
            }
        });
    }
}
