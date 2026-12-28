use super::{Frame, Map, Node, Place, Snapshot, Style, Tree};
use crate::page::{ControlResources, host::counter_text};
use loom_runtime::display::{Loop, LoopPart, RollTiming};
use loom_motion::{COUNTER_ROLL, ContentPose, CounterSegment, CurveKind, RollingDigit, is_nondecreasing};

const DIGIT: u32 = 512;
const DECREASING: u32 = 1024;

pub(super) fn transition(old: &Node, new: &Node) -> Option<Style> {
    if new.style.kind != 9 || old.style.kind != 9 || new.style.flags & old.style.flags & DIGIT == 0
        || old.name == new.name || new.identity != old.identity
    {
        return None;
    }
    let CurveKind::Bezier(color) = COUNTER_ROLL.kind else { return None };
    let direction = if new.style.flags & DECREASING != 0 { -1. } else { 1. };
    let pose = ContentPose::away(direction);
    Some(Style { color, args: [COUNTER_ROLL.duration, pose.offset, pose.scale, pose.opacity, 0., 0.], ..Style::default() })
}

struct Glyph {
    bytes: Vec<u8>,
    at: f64,
    phase: f64,
    advance: f64,
    digit: Option<RollingDigit>,
}

impl Glyph {
    fn transform(&self, height: f64, pose: ContentPose) -> [f64; 4] {
        let inset = 1. - pose.scale;
        [pose.opacity, pose.scale, (self.phase + self.advance / 2.) * inset, height * (pose.offset + inset / 2.)]
    }
}

pub(super) struct Run {
    look: u64,
    resource: u64,
    scale: f64,
    width: f64,
    height: f64,
    glyphs: Vec<Glyph>,
    segments: Vec<CounterSegment>,
    decreasing: bool,
    turns: Option<u32>,
    prepared: Option<(RollTiming, Vec<Loop>)>,
}

#[derive(Default)]
pub(super) struct Cache(Map<u32, Run>);

impl Cache {
    pub(super) fn retire_rolls(&mut self) {
        self.0.retain(|_, run| run.prepared.is_none());
    }

    pub(super) fn get(
        &mut self,
        page: &Snapshot<'_, '_>,
        labels: &mut ControlResources<'_>,
        instance: u32,
        text: &str,
        count: impl FnOnce() -> String,
        look: u64,
        scale: f64,
        turns: Option<u32>,
    ) -> Option<&mut Run> {
        if text.encode_utf16().take(129).count() > 128
            || turns.is_none() && (!text.is_ascii() || text.len() < 2)
        {
            return None;
        }
        if look != 0
            && self.0.get(&instance).is_some_and(|r| {
                r.look == look
                    && r.resource == page.resources
                    && r.scale == scale
                    && r.turns == turns
            })
        {
            return self.0.get_mut(&instance);
        }
        let mut digits = match turns {
            Some(turns) => RollingDigit::all(text, |_| false, turns)?,
            None => Vec::new(),
        }
        .into_iter()
        .peekable();
        let count = if turns.is_some() {
            text.to_owned()
        } else {
            count()
        };
        let whole = count == text;
        let breaks: Vec<_> = (1..text.len())
            .filter(|&i| !whole || text.as_bytes()[i - 1..=i].iter().any(u8::is_ascii_digit))
            .collect();
        let pieces = loom_motion::segments(text, &count, &breaks);
        if pieces.len() < 2 && turns.is_none() {
            return None;
        }
        let metrics = labels.line_carets(counter_text(page, instance, text, Some(0.))?)?;
        let [width, height, edges @ ..] = metrics.as_slice() else {
            return None;
        };
        if edges.len() != text.encode_utf16().count()
            || *height <= 0.
            || edges.windows(2).any(|w| w[0] > w[1])
        {
            return None;
        }
        let decreasing = turns.is_none() && self.0.get(&instance).is_some_and(|old| !is_nondecreasing(&old.segments, &pieces));
        let mut glyphs = Vec::with_capacity(pieces.len());
        let (mut from, mut byte) = (0, 0);
        for piece in &pieces {
            let edge = *edges.get(from)?;
            let at = (edge * scale).floor() / scale;
            let digit = digits.next_if(|d| d.byte == byte);
            byte += piece.text.len();
            from += piece.text.encode_utf16().count();
            let advance = edges.get(from).unwrap_or(width) - edge;
            let bytes = counter_text(page, instance, &piece.text, Some(edge - at))?;
            glyphs.push(Glyph {
                bytes,
                at,
                phase: edge - at,
                advance,
                digit,
            });
        }
        if self.0.len() >= 32 {
            self.0.clear();
        }
        self.0.insert(
            instance,
            Run {
                look,
                resource: page.resources,
                scale,
                width: *width,
                height: *height,
                glyphs,
                segments: pieces,
                decreasing,
                turns,
                prepared: None,
            },
        );
        self.0.get_mut(&instance)
    }
}

impl Run {
    pub(super) fn fits(&self, style: &Style) -> bool {
        self.width <= style.frame[2] + 0.5
    }

    pub(super) fn parts(
        &mut self,
        style: &Style,
        labels: &mut ControlResources<'_>,
        instance: u32,
        identity: u64,
        tree: &mut Tree,
        reserve: &mut impl FnMut(u64, u32) -> Option<(Place, u64)>,
        page: &Snapshot<'_, '_>,
        element: u32,
        progress: f64,
    ) -> Option<Vec<u64>> {
        let [x, y, w, h] = style.frame;
        let dx = match style.flags & 3 {
            1 => ((w - self.width) / 2.).round(),
            2 => w - self.width,
            _ => 0.,
        };
        let y = y + ((h - self.height) / 2.).round().max(0.);
        let mut children = tree.take_children();
        let animate = self.turns.is_none() && page.layout.counter_time().is_some();
        let reversed = animate && page.session.instances().get(instance as usize)?.properties.slice(page.session.properties())?
            .iter().rev().find(|p| p.key == 134 && p.action.is_none()).is_some_and(|p| page.session.values().truth(p.value) == Ok(true));
        let timing = if self.turns.is_some() && labels.native_rolls.is_some()
            && self.glyphs.iter().filter_map(|g| g.digit).map(|d| d.steps + 1).sum::<u32>() <= 256
        {
            page.layout.roll_timing(element)
        } else { None };
        if let Some(timing) = timing && self.prepared.as_ref().is_none_or(|(old, _)| *old != timing) {
            let mut layers = Vec::new();
            for g in &self.glyphs {
                if let Some(digit) = g.digit {
                    layers.extend(timing.layers(digit, |pose| g.transform(self.height, pose)));
                }
            }
            self.prepared = Some((timing, layers));
        }
        let mut layers = self.prepared.iter().flat_map(|(_, tracks)| tracks);
        for (g, segment) in self.glyphs.iter().zip(&self.segments) {
            let mut glyph = style.clone();
            glyph.flags = super::ANIMATED_TEXT | if animate && segment.numeric {
                DIGIT | if self.decreasing != reversed { DECREASING } else { 0 }
            } else { 0 };
            glyph.args[2] = 1.;
            glyph.args[4] = g.phase;
            glyph.args[5] = self.scale;
            glyph.rect(Frame {
                x: x + dx.max(0.) + g.at,
                y,
                width: g.advance.ceil() + 4.,
                height: self.height,
            });
            let mut variants = [None; 10];
            let mut label = |tree: &mut Tree, value: Option<u32>| -> Option<Node> {
                let mut name = tree.labels.pop().unwrap_or_default();
                if let Some(value) = value {
                    name.push(char::from_digit(value, 10)?);
                } else {
                    name.push_str(&segment.text);
                }
                let resource_instance = if let Some(id) = value.and_then(|v| variants[v as usize]) {
                    id
                } else if name == segment.text {
                    labels.keep_copy(&g.bytes)?
                } else {
                    labels.keep(counter_text(page, instance, &name, Some(g.phase))?)?
                };
                if let Some(v) = value { variants[v as usize] = Some(resource_instance); }
                Some(Node {
                    name,
                    instance,
                    identity,
                    look: self.look,
                    resource: self.resource,
                    resource_instance,
                    style: glyph.clone(),
                    ..Node::default()
                })
            };
            if let Some(digit) = g.digit {
                let mut add = |step, pose| -> Option<()> {
                    let part = label(tree, Some(step % 10));
                    let parts = tree.add_parts([part], reserve)?;
                    let (place, id) = reserve(identity, 6)?;
                    let [opacity, scale, tx, ty] = g.transform(self.height, pose);
                    let mut radii = [0.; 4];
                    let looped = if let Some(timing) = timing.filter(|_| digit.steps != 0) {
                        radii[2..].copy_from_slice(&[1., timing.start]);
                        Some(Box::new((layers.next()?.clone(), LoopPart::Turn)))
                    } else { None };
                    let style = Style {
                        kind: 6,
                        flags: 64,
                        color: [0., 0., 0., opacity],
                        radii,
                        frame: glyph.frame,
                        args: [scale, 0., 0., scale, tx, ty],
                        ..Style::default()
                    };
                    tree.add(
                        id,
                        Node {
                            identity,
                            instance,
                            style,
                            children: parts,
                            looped,
                            ..Node::default()
                        },
                        place,
                    );
                    children.push(id);
                    Some(())
                };
                if timing.is_some() {
                    for step in 0..=digit.steps {
                        add(step, ContentPose { opacity: f64::from(step == digit.steps), ..ContentPose::REST })?;
                    }
                } else {
                    for (value, pose) in digit.shown(progress) { add(value, pose)?; }
                }
            } else {
                let (place, id) = reserve(identity, glyph.kind)?;
                let part = label(tree, None)?;
                tree.add(id, part, place);
                children.push(id);
            }
        }
        if timing.is_some() { labels.native_rolls.as_mut()?.push(element); }
        Some(children)
    }
}

#[test]
fn a_native_download_counter_changes_digits_without_driving_the_page_clock() {
    use super::Presenter;
    use crate::page::{Output, host::tests::hosted_document, motion_tests, step};

    let document = motion_tests::test_document(r#"
        state high = false
        Text(high ? "8" : "2").font(size: 10).counter()
    "#);
    let page = motion_tests::hosted(hosted_document(&document, 1));
    let mut presenter = Presenter::default();
    let mut wakes = 0;
    for high in [false, true, false, true] {
        let packet = motion_tests::packet(Some(high), None);
        assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
        let tree = crate::page::with_display(page, |s, labels| {
            wakes += usize::from(s.moves_on);
            presenter.collect_frame(s, 2., &mut None, Some(labels))
        }).flatten().unwrap();
        let digit = tree.nodes.iter().map(|(_, n)| n).find(|n| n.style.kind == 9).unwrap();
        assert_eq!(digit.name, if high { "8" } else { "2" });
        assert_ne!(digit.resource_instance, 0);
    }
    assert!(crate::free(page));
    assert_eq!(wakes, 0);
}

#[test]
fn counter_glyphs_use_one_line_of_tabular_digits_without_replacing_the_control() {
    use super::Presenter;
    use crate::page::{host::tests::hosted_document, motion_tests::test_document};

    let page = hosted_document(
        &test_document(
            r#"VStack {
        Text("25").font(size: 16).counter(count: 25)
        Text("00:06").counter(reversed: true)
        Text("Ordinary")
    }"#,
        ),
        1,
    );
    let mut presenter = Presenter::default();
    let tree = crate::page::with_display(page, |s, labels| {
        presenter.collect_frame(s, 2., &mut None, Some(labels))
    })
    .flatten()
    .unwrap();
    let nodes: Vec<_> = tree
        .nodes
        .iter()
        .map(|(_, n)| n)
        .filter(|n| n.style.kind == 9)
        .collect();
    let [first, time, ordinary] = nodes[..] else {
        panic!()
    };
    assert_eq!(ordinary.resource_instance, 0);
    for (node, text) in [(first, "25"), (time, "00:06")] {
        assert_eq!(node.name, text);
        assert_ne!(node.resource_instance, 0);
        let bytes = |instance| {
            let mut buf = [0; 256];
            let row = crate::page::element_into(page, instance, &mut buf);
            assert_eq!(row.state, crate::DONE);
            buf[..row.length].to_vec()
        };
        let glyphs = bytes(node.resource_instance);
        assert!(glyphs.windows(6).any(|s| s == b"digits"));
        assert!(glyphs.windows(4).any(|s| s == [27, 0, 3, 1]));
        assert!(!glyphs.windows(2).any(|s| s == [131, 0]));
        assert!(bytes(node.instance).windows(2).any(|s| s == [131, 0]));
    }
    assert!(crate::free(page));
}

#[test]
fn only_changed_digits_roll_and_carries_keep_the_direction_of_the_whole_count() {
    use super::Presenter;
    use crate::page::{Output, host::tests::hosted_document, motion_tests, step};
    let document = motion_tests::test_document(r#"
        state high = false
        Text(high ? "1120" : "1119").counter()
    "#);
    let page = motion_tests::hosted(hosted_document(&document, 14));
    let mut presenter = Presenter::default();
    for (high, expected) in [(false, vec![]), (true, vec![0.6, 0.6]), (false, vec![-0.6, -0.6])] {
        let packet = motion_tests::packet(Some(high), None);
        assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
        let tree = crate::page::with_display(page, |s, labels| {
            presenter.collect_frame(s, 2., &mut None, Some(labels))
        }).flatten().unwrap();
        let rolls: Vec<_> = presenter.previous.nodes.iter().zip(&tree.nodes)
            .filter_map(|((_, old), (_, new))| transition(old, new).map(|roll| roll.args[1]))
            .collect();
        assert_eq!(rolls, expected);
        presenter.previous = tree;
    }
    assert!(crate::free(page));
}

#[test]
fn tabular_digits_preserve_each_subpixel_phase_and_the_trailing_edge() {
    use super::Presenter;
    use crate::page::{host::tests::hosted_document, motion_tests::test_document};
    let page = hosted_document(
        &test_document(r#"Text("100%").counter().textAlign(.trailing)"#),
        14,
    );
    let mut presenter = Presenter::default();
    let tree = crate::page::with_display(page, |s, labels| {
        presenter.collect_frame(s, 2., &mut None, Some(labels))
    })
    .flatten()
    .unwrap();
    let text: Vec<_> = tree
        .nodes
        .iter()
        .map(|(_, n)| n)
        .filter(|n| n.style.kind == 9)
        .collect();
    assert_eq!(
        text.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(),
        ["1", "0", "0", "%"]
    );
    assert_eq!(
        text.iter().map(|n| n.style.args[4]).collect::<Vec<_>>(),
        [0., 0.25, 0., 0.25]
    );
    assert_eq!(
        text.iter().map(|n| n.style.frame[0]).collect::<Vec<_>>(),
        [280., 288., 296.5, 304.5]
    );
    assert!(crate::free(page));
}

#[test]
fn reused_label_slots_replace_longer_rows_and_discard_missing_glyphs() {
    use crate::page::{
        element_into, host::tests::hosted_document, motion_tests::test_document, with_display,
    };
    let page = hosted_document(&test_document("Text(\"123\").counter()"), 14);
    let (first, last) = with_display(page, |_, labels| {
        labels.clear();
        (
            labels.keep(vec![1; 40]).unwrap(),
            labels.keep_copy(&[2; 20]).unwrap(),
        )
    })
    .unwrap();
    let slot = with_display(page, |_, labels| {
        labels.clear();
        labels.keep_copy(&[3, 4]).unwrap()
    })
    .unwrap();
    assert_eq!(slot, first);
    let mut buf = [0; 64];
    let answer = element_into(page, slot, &mut buf);
    assert_eq!(answer.state, crate::DONE);
    assert_eq!(&buf[..answer.length], [3, 4]);
    assert_eq!(element_into(page, last, &mut buf).state, crate::REFUSED);
    assert!(crate::free(page));
}

#[test]
fn counter_literals_share_a_label_and_digits_keep_their_own_carets() {
    use super::Presenter;
    use crate::page::{
        element_into, host::tests::hosted_document, motion_tests::test_document, with_display,
    };
    let page = hosted_document(&test_document(r#"Text("AB12").kerning(1.5).counter()"#), 14);
    let mut presenter = Presenter::default();
    let tree = with_display(page, |s, labels| {
        presenter.collect_frame(s, 2., &mut None, Some(labels))
    })
    .flatten()
    .unwrap();
    let parts = tree
        .nodes
        .iter()
        .map(|(_, n)| n)
        .filter(|n| n.style.kind == 9)
        .collect::<Vec<_>>();
    assert_eq!(
        parts.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(),
        ["AB", "1", "2"]
    );
    assert_eq!(parts[2].style.args[4], 0.25);
    for part in parts {
        let mut bytes = [0; 256];
        let row = element_into(page, part.resource_instance, &mut bytes);
        assert_eq!(row.state, crate::DONE);
        assert!(
            !bytes[..row.length]
                .windows(2)
                .any(|pair| pair == 271u16.to_le_bytes())
        );
    }
    assert!(crate::free(page));
}

#[test]
fn idle_roll_passes_only_the_static_ink_to_the_native_label() {
    use crate::page::{element_into, host::tests::hosted_document, motion_tests::test_document};
    let page = hosted_document(
        &test_document(r#"Text("—").roll(pending: false, at: 0, duration: 0, turns: 2)"#),
        14,
    );
    let tree = crate::page::with_display(page, |s, labels| {
        super::Presenter::default().collect_frame(s, 2., &mut None, Some(labels))
    })
    .flatten()
    .unwrap();
    let label = tree
        .nodes
        .iter()
        .map(|(_, n)| n)
        .find(|n| n.style.kind == 9)
        .unwrap();
    assert_eq!(label.name, "—");
    let mut buf = [0; 512];
    let row = element_into(page, label.instance, &mut buf);
    assert_eq!(row.state, crate::DONE);
    assert!(
        !buf[..row.length]
            .windows(2)
            .any(|s| s == 173u16.to_le_bytes())
    );
    assert!(crate::free(page));
}

#[test]
fn pending_roll_keeps_the_currency_and_running_digits_settle_to_one_label() {
    use crate::page::{
        Output, element_into, host::tests::hosted_document, motion_tests::test_document, step,
    };
    for pending in [true, false] {
        let page = hosted_document(
            &test_document(&format!(
                r#"Text("€123").roll(pending: {pending}, at: 1, duration: 1, turns: 2)"#
            )),
            14,
        );
        let mut presenter = super::Presenter::default();
        let mut frame = |t: f64| {
            let time = [b"LPI0".as_slice(), &t.to_le_bytes()].concat();
            assert_eq!(step(page, Some(&time), Output::Advance).state, crate::DONE);
            let tree = crate::page::with_display(page, |s, labels| {
                presenter.collect_frame(s, 2., &mut None, Some(labels))
            })
            .flatten()
            .unwrap();
            let mut names = Vec::new();
            for (_, n) in &tree.nodes {
                if n.style.kind != 9 {
                    continue;
                }
                if n.resource_instance != 0 {
                    let mut bytes = [0; 512];
                    let row = element_into(page, n.resource_instance, &mut bytes);
                    assert_eq!(row.state, crate::DONE);
                    assert!(
                        !bytes[..row.length]
                            .windows(2)
                            .any(|s| s == 173u16.to_le_bytes())
                    );
                }
                names.push(n.name.clone());
            }
            names
        };
        assert_eq!(frame(0.5), ["€", "0", "0", "0"]);
        let halfway = frame(1.5);
        if pending {
            assert_eq!(halfway, ["€", "0", "0", "0"]);
        } else {
            assert_eq!(halfway[0], "€");
            assert_eq!(halfway.len(), 7);
            assert_eq!(frame(2.1), ["€123"]);
        }
        assert!(crate::free(page));
    }
}

#[test]
fn roll_start_uses_media_time_even_without_a_time_function_in_the_document() {
    use crate::page::{host::tests::hosted_document, motion_tests::test_document};
    let document = test_document(r#"Text("5").roll(at: 1, duration: 0.5)"#);
    for (host, expects_frames) in [(1, true), (3, false)] {
        let page = hosted_document(&document, host);
        assert_eq!(
            crate::with_page_snapshot(page, |s| s.moves_on),
            Some(expects_frames)
        );
        assert!(crate::free(page));
    }
}
