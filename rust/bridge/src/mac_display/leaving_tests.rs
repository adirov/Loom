use super::{Node, Presenter, Style, UPPER_ROOT, last_layer, open, present};
use crate::page::{Output, motion_tests, step};
use std::{cell::RefCell, sync::Mutex};

thread_local! {
    static SENT: RefCell<Vec<(u32, u64)>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn count(_: usize, event: u32, id: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
    SENT.with_borrow_mut(|sent| sent.push((event, id)));
    true
}

struct Shown {
    page: u64,
    handle: u64,
    start: f64,
}

impl Shown {
    fn new(source: &str) -> Self {
        let page = motion_tests::hosted(motion_tests::test_page(source));
        let start = crate::with_page_snapshot(page, |s| s.seconds).unwrap();
        let shown = Self { page, handle: open().id, start };
        shown.at(1.);
        shown
    }

    fn at(&self, seconds: f64) {
        let time = [b"LPI0".as_slice(), &(self.start + seconds).to_le_bytes()].concat();
        assert_eq!(step(self.page, Some(&time), Output::Advance).state, crate::DONE);
        self.draw();
    }

    fn draw(&self) {
        SENT.with_borrow_mut(Vec::clear);
        assert!(present(self.handle, self.page, 2., 0, count).is_some());
    }

    fn set(&self, seconds: f64, shown: bool) {
        self.switch(0, seconds, shown);
    }

    fn switch(&self, state: u8, seconds: f64, on: bool) {
        const TIME: usize = 32;
        const STATE: usize = 111;
        let mut packet = motion_tests::packet(Some(on), None);
        packet[STATE] = state;
        packet[TIME] = 4;
        packet[TIME + 1..TIME + 9].copy_from_slice(&(self.start + seconds).to_le_bytes());
        assert_eq!(step(self.page, Some(&packet), Output::Advance).state, crate::DONE);
        self.draw();
    }

    fn tree<T>(&self, read: impl FnOnce(&dyn Fn(u64) -> Node, &[u64]) -> T) -> T {
        let state = crate::find::<Mutex<Presenter>>(self.handle).unwrap();
        let state = state.lock().unwrap();
        let nodes = &state.previous.nodes;
        let ids: Vec<_> = nodes.iter().map(|(id, _)| *id).collect();
        read(&|id| nodes.iter().find(|node| node.0 == id).unwrap().1.clone(), &ids)
    }

    fn colored(&self, red: f64) -> Vec<u64> {
        self.tree(|node, ids| ids.iter().copied().filter(|&id| node(id).style.color == [red, 0., 0., 1.]).collect())
    }

    fn holders(&self) -> Vec<(u64, Node)> {
        self.tree(|node, ids| ids.iter().map(|&id| (id, node(id))).filter(|(_, node)| node.style.kind == 6 && node.instance == u32::MAX && !node.is_leaving).collect())
    }

    fn path(&self, id: u64) -> Vec<u64> {
        self.tree(|node, ids| {
            let above = |id: &u64| ids.iter().copied().find(|&other| node(other).children.contains(id));
            std::iter::successors(Some(id), above).collect()
        })
    }

    fn moves_on(&self) -> bool {
        crate::with_page_snapshot(self.page, |s| s.moves_on).unwrap()
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        assert!(crate::free(self.handle) && crate::free(self.page));
    }
}

fn red(value: &str) -> String {
    format!(r##"Rect().fill("#{value}0000").frame(width: 40, height: 20)"##)
}

fn page(leaving: &str) -> Shown {
    Shown::new(&format!("meta structuralAnimation = 0\nstate shown = true\n{leaving}"))
}

#[test]
fn a_view_that_leaves_fades_with_its_own_layer_and_the_page_rests_after_it() {
    let shown = page(&format!(r#"ZStack {{ {} if shown {{ {}.transition("|fade/1/linear") }} {} }}"#, red("00"), red("ff"), red("33")));
    let layer = shown.colored(1.);
    assert_eq!((layer.len(), shown.holders().len(), shown.moves_on()), (1, 0, false));
    shown.set(1., false);
    for (seconds, opacity) in [(1.25, 0.75), (1.5, 0.5), (1.75, 0.25)] {
        shown.at(seconds);
        let [(holder, node)] = shown.holders().try_into().ok().unwrap();
        assert!((node.style.color[3] - opacity).abs() < 1e-6, "{seconds} {}", node.style.color[3]);
        assert_eq!((node.children.clone(), shown.colored(1.)), (layer.clone(), layer.clone()));
        assert!(SENT.with_borrow(|sent| sent.iter().all(|&(event, id)| matches!(event, 1 | 5) || id == holder)));
        let around = shown.path(holder)[1];
        let order = shown.tree(|node, _| node(around).children);
        let front = shown.colored(0.2)[0];
        assert!(order.iter().position(|&id| id == holder) < order.iter().position(|&id| id == front));
        assert!(shown.moves_on());
    }
    shown.at(2.1);
    shown.at(2.2);
    assert_eq!((shown.colored(1.).len(), shown.holders().len(), shown.moves_on()), (0, 0, false));
}

#[test]
fn a_view_that_leaves_shrinks_and_moves_about_its_own_middle() {
    let shown = page(&format!(r#"VStack {{ if shown {{ {}.transition("|shrink@0.5/1/linear") }} }}"#, red("ff")));
    shown.set(1., false);
    shown.at(1.5);
    let [(_, node)] = shown.holders().try_into().ok().unwrap();
    let layer = shown.colored(1.)[0];
    let frame = shown.tree(|node, _| node(layer).style.frame);
    let [a, b, c, d, x, y] = node.style.args;
    assert!((a - 0.75).abs() < 1e-6 && (d - 0.75).abs() < 1e-6 && b == 0. && c == 0., "{:?}", node.style.args);
    let middle = [frame[0] + frame[2] / 2., frame[1] + frame[3] / 2.];
    assert!((middle[0] * a + x - middle[0]).abs() < 1e-6 && (middle[1] * d + y - middle[1]).abs() < 1e-6);
}

#[test]
fn a_view_that_comes_back_replaces_its_leaving_copy() {
    let shown = page(&format!(r#"VStack {{ if shown {{ {}.transition("|fade/1/linear") }} }}"#, red("ff")));
    shown.set(1., false);
    shown.at(1.5);
    let leaving = shown.colored(1.);
    shown.set(1.5, true);
    shown.at(1.6);
    shown.at(3.);
    assert_eq!((shown.colored(1.).len(), shown.holders().len()), (1, 0));
    assert_ne!(shown.colored(1.), leaving);
    shown.set(3., false);
    shown.at(3.5);
    assert_eq!((shown.colored(1.).len(), shown.holders().len()), (1, 1));
}

#[test]
fn a_view_that_leaves_stays_inside_the_clip_of_its_parent() {
    let shown = page(&format!(r#"ZStack {{ if shown {{ {}.transition("|fade/1/linear") }} }}.frame(width: 60, height: 60).radius(9).clip()"#, red("ff")));
    let before = shown.path(shown.colored(1.)[0]);
    shown.set(1., false);
    shown.at(1.5);
    let [(holder, _)] = shown.holders().try_into().ok().unwrap();
    assert_eq!(shown.path(holder)[1..], before[1..], "{before:?}");
    assert!(before.len() > 2);
}

#[test]
fn a_view_that_leaves_stays_under_the_mask_of_its_parent() {
    let (other, mask) = (red("33"), format!("mask {{ {} }}", red("66")));
    for mask in [r#"mask("circle")"#, r#"mask("shimmer")"#, &mask] {
        for (before, after) in [("", ""), (&*other, ""), ("", &*other)] {
            let shown = page(&format!(r#"ZStack {{ {before} if shown {{ {}.transition("|fade/1/linear") }} {after} }}.frame(width: 60, height: 60).{mask}"#, red("ff")));
            let path = shown.path(shown.colored(1.)[0]);
            shown.set(1., false);
            shown.at(1.5);
            let [(holder, _)] = shown.holders().try_into().ok().unwrap();
            assert_eq!(shown.path(holder)[1..], path[1..], "{mask} {before} {after}");
            let around = shown.tree(|node, _| node(path[1]));
            if around.style.kind == 19 {
                let content = &around.children[..around.style.args[0] as usize];
                assert!(content.contains(&holder) && content.len() + 1 == around.children.len(), "{before} {after} {content:?}");
            }
        }
    }
}

#[test]
fn a_view_that_leaves_keeps_the_look_of_its_parent() {
    for look in [r##"shadow(color: "#0000ff", radius: 3, x: 0, y: 0, opacity: 1, path: false)"##, "alphaMorphology(radius: 3)", r#"rotation3D(60, axis: "Y", perspective: 400)"#, r#"blend("plusL")"#] {
        for other in ["", &red("33")] {
            let shown = page(&format!(r#"ZStack {{ {other} if shown {{ {}.transition("|fade/1/linear") }} }}.frame(width: 60, height: 60).{look}"#, red("ff")));
            let path = shown.path(shown.colored(1.)[0]);
            shown.set(1., false);
            shown.at(1.5);
            let [(holder, _)] = shown.holders().try_into().ok().unwrap();
            assert_eq!(shown.path(holder)[1..], path[1..], "{look} {other}");
            assert!(path.len() > 2, "{look} {other} {path:?}");
        }
    }
}

#[test]
fn a_view_that_leaves_above_the_native_views_stays_above_them() {
    let shown = page(&format!(r#"ZStack {{ {} if shown {{ ZStack {{ {} }}.aboveNatives().transition("|fade/1/linear") }} }}"#, red("33"), red("ff")));
    let root = |id| shown.path(id).last().copied();
    assert_eq!(root(shown.colored(1.)[0]), Some(UPPER_ROOT));
    shown.set(1., false);
    shown.at(1.5);
    assert_eq!(root(shown.colored(1.)[0]), Some(UPPER_ROOT));
    assert_eq!(shown.holders().len(), 1);
}

#[test]
fn the_opacity_of_a_rounded_parent_stays_in_its_own_plane() {
    for (corners, fill) in [(".cornerRadius(9)", ""), (".cornerRadius(9)", r##".background("#00ff00")"##), ("", "")] {
        for plane in ["aboveNatives", "belowNatives"] {
            for (from, to) in [(1., 0.2), (0.5, 0.2), (0., 1.)] {
                let source = format!(r#"ZStack {{ {} {}.{plane}() }}.frame(width: 60, height: 60){fill}{corners}.clip().opacity(shown ? {from} : {to}).animation(duration: 1, curve: "linear")"#, red("33"), red("ff"));
                let shown = page(&source);
                let opacity = |red: f64| {
                    let path = shown.path(*shown.colored(red).first()?);
                    let layers = shown.tree(|node, _| path.iter().map(|&id| node(id).style).collect::<Vec<_>>());
                    Some(layers.iter().map(|style| match style.kind {
                        4 if style.flags & 64 != 0 => style.args[5],
                        5 => style.args[0],
                        _ => 1.,
                    }).product::<f64>())
                };
                shown.set(1., false);
                for share in [0.25, 0.5, 0.75, 1.] {
                    shown.at(1. + share);
                    let expected = from + (to - from) * share;
                    assert!((opacity(0.2).unwrap() - expected).abs() < 1e-6, "{source} {share} {:?}", opacity(0.2));
                    assert_eq!(opacity(1.), Some(1.), "{source} {share}");
                    assert_ne!(shown.path(shown.colored(1.)[0]).last(), shown.path(shown.colored(0.2)[0]).last());
                }
            }
        }
    }
}

#[test]
fn a_parent_that_leaves_takes_a_child_that_was_leaving_with_it() {
    let source = r#"
        ZStack { if shown { ZStack { INNER OUTER }.transition("|fade/2/linear") } }
    "#;
    let source = source.replace("INNER", &red("33")).replace("OUTER", &red("ff"));
    let shown = page(&source);
    shown.set(1., false);
    shown.at(1.5);
    assert_eq!((shown.colored(0.2).len(), shown.colored(1.).len(), shown.holders().len()), (1, 1, 1));
}

#[test]
fn a_child_that_leaves_longer_than_its_parent_has_one_layer() {
    for exit in ["fade/3/linear", "shrink/3/linear", "slideLeft/3/linear"] {
        let child = format!(r#"if inner {{ {}.transition("|{exit}") }}"#, red("ff"));
        let source = format!(r#"state inner = true
            VStack {{ if shown {{ ZStack {{ {child} {} }}.transition("|fade/1/linear") }} {} }}"#, red("33"), red("66"));
        let shown = page(&source);
        shown.switch(1, 1., false);
        shown.at(1.2);
        assert_eq!((shown.colored(1.).len(), shown.holders().len()), (1, 1), "{exit}");
        let layer = shown.colored(1.)[0];
        let child_id = crate::with_page_snapshot(shown.page, |s| s.display.drawing().unwrap().exits.samples[0].id).unwrap();
        shown.set(1.5, false);
        for time in [1.6, 2., 2.4, 2.6, 3., 5.] {
            shown.at(time);
            shown.tree(|_, ids| assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), ids.len(), "{exit} at {time}"));
            let removed: Vec<_> = SENT.with_borrow(|sent| sent.iter().filter(|sent| sent.0 == 4).map(|sent| sent.1).collect());
            shown.tree(|_, ids| assert!(removed.iter().all(|id| !ids.contains(id)), "{exit} at {time}"));
            assert_eq!(shown.colored(0.2).len(), usize::from(time < 2.5), "{exit} at {time}");
            let leaving = crate::with_page_snapshot(shown.page, |s| {
                s.display.drawing().unwrap().exits.samples.iter().any(|sample| sample.id == child_id)
            }).unwrap();
            assert_eq!(shown.colored(1.), leaving.then_some(layer).into_iter().collect::<Vec<_>>(), "{exit} at {time}");
        }
        assert_eq!((shown.colored(1.).len(), shown.holders().len()), (0, 0), "{exit}");
    }
}

#[test]
fn a_view_that_leaves_while_it_enters_starts_from_the_opacity_it_shows() {
    let shown = page(&format!(r#"VStack {{ if shown {{ {}.transition("fade/1/linear|fade/1/linear") }} }}"#, red("ff")));
    let seen = |shown: &Shown| {
        let path = shown.path(shown.colored(1.)[0]);
        shown.tree(|node, _| path.iter().map(|&id| node(id).style).map(|style| match style.kind {
            5 => style.args[0],
            6 if style.flags & 64 != 0 => style.color[3],
            28 if style.flags & 64 != 0 => style.args[0],
            _ => 1.,
        }).product::<f64>())
    };
    shown.set(1., false);
    shown.at(3.);
    shown.set(3., true);
    shown.at(3.5);
    let entering = seen(&shown);
    shown.set(3.5, false);
    let start = seen(&shown);
    shown.at(3.75);
    let later = seen(&shown);
    assert!(entering > 0.3 && entering < 0.7, "{entering}");
    assert!((start - entering).abs() < 0.02 && later < start && later > 0., "{entering} {start} {later}");
}

#[test]
fn a_view_that_leaves_moves_with_the_layer_around_it_and_not_with_a_plain_stack() {
    let source = |look: &str| format!(r#"VStack(alignment: .leading) {{ if shown {{ {} }} HStack {{ if shown {{ {}.transition("|fade/1/linear") }} {} }}{look} }}"#, red("00"), red("ff"), red("33"));
    for (look, by) in [("", 0.), (r##".background("#00ff00")"##, -14.)] {
        let shown = page(&source(look));
        shown.set(1., false);
        shown.at(3.);
        shown.set(3., true);
        shown.at(3.1);
        shown.set(3.1, false);
        shown.at(3.5);
        let [(_, node)] = shown.holders().try_into().ok().unwrap();
        assert!((node.style.args[5] - by).abs() < 1., "{look} {:?}", node.style.args);
    }
}

#[test]
fn a_view_that_leaves_keeps_its_place_in_the_group_around_it() {
    let layer = |shown: &Shown| shown.tree(|node, ids| ids.iter().copied().find(|&id| node(id).style.color == [1., 0., 0., 1.]).unwrap());
    let place = |shown: &Shown| {
        let layer = layer(shown);
        let path = shown.path(layer);
        shown.tree(|node, _| {
            let [x, y, width, height] = node(layer).style.frame;
            let turns: Vec<_> = path.iter().map(|&id| node(id).style).filter(|style| style.kind == 6).collect();
            [[x, y], [x + width, y + height]].map(|corner| {
                turns.iter().fold(corner, |[x, y], style| {
                    let ([left, top, ..], [a, b, c, d, tx, ty]) = (style.frame, style.args);
                    let (x, y) = (x - left, y - top);
                    [x * a + y * c + tx + left, x * b + y * d + ty + top]
                })
            })
        })
    };
    let near = |a: [[f64; 2]; 2], b: [[f64; 2]; 2]| a.as_flattened().iter().zip(b.as_flattened()).all(|(a, b)| (a - b).abs() < 1.);
    for (look, value, after) in [("offset", "60", "60"), ("offset", "60", "0"), ("scale", "0.5", "0.5"), ("scale", "0.5", "1"), ("rotation", "90", "90"), ("scale", "1", "0.5")] {
        let source = |value: &str, after: &str| {
            let value = if look == "offset" { format!("x: shown ? {value} : {after}") } else { format!("shown ? {value} : {after}") };
            format!(r#"HStack {{ {} if shown {{ {}.transition("|fade/1/linear") }} }}.{look}({value})"#, red("33"), red("ff"))
        };
        let leaving = page(&source(value, after));
        let first = place(&leaving);
        leaving.set(1., false);
        leaving.at(1.5);
        assert_eq!(leaving.holders().len(), 1, "{look} {value} {after}");
        let still = page(&source(after, value));
        let expected = if value == after { first } else { place(&still) };
        let now = place(&leaving);
        assert!(near(now, expected), "{look} {value} {after}: {first:?} {expected:?} {now:?}");
    }
}

#[test]
fn a_row_that_leaves_stays_below_the_scroll_bar_and_a_view_over_the_list_above_it() {
    let rows = format!("{} ", red("33")).repeat(3);
    let leaving = format!(r#"if shown {{ {}.transition("|fade/1/linear") }}"#, red("ff"));
    let list = |row: &str, over: &str| page(&format!("ZStack {{ ScrollView {{ VStack(spacing: 0) {{ {rows} {row} }} }}.frame(width: 80, height: 100) {over} }}"));
    let seen = |shown: &Shown| {
        let scroll = crate::with_page_snapshot(shown.page, |s| {
            s.session.instances().iter().position(|i| i.kind == loom_runtime::layout::tree::Kind::Scroll as u8).unwrap() as u32
        });
        let frame = crate::page::scroll_frame(shown.page, scroll.unwrap(), Default::default()).unwrap();
        (last_layer(shown.handle, shown.page, scroll.unwrap()).unwrap(), [frame.x, frame.y, frame.width, frame.height])
    };
    for (row, over) in [(leaving.as_str(), ""), ("", leaving.as_str())] {
        let shown = list(row, over);
        let (first, frame) = seen(&shown);
        assert_eq!(frame[2..], [80., 100.]);
        shown.set(1., false);
        for seconds in [1.25, 1.75] {
            shown.at(seconds);
            let [(holder, _)] = shown.holders().try_into().ok().unwrap();
            let (now, place) = seen(&shown);
            assert_eq!(place, frame);
            let is_row = !row.is_empty();
            assert_eq!((now == holder, now == first), (is_row, !is_row), "{seconds}");
            let list = shown.path(now)[1];
            assert_eq!(shown.tree(|node, _| node(list).children.last().copied()), Some(now));
            assert_eq!(shown.path(holder).contains(&list), is_row);
        }
        shown.at(2.1);
        shown.at(2.2);
        let (after, place) = seen(&shown);
        assert_eq!((shown.holders().len(), place), (0, frame));
        assert!(!shown.path(after).is_empty());
    }
}

#[test]
fn a_view_that_leaves_stays_on_its_side_of_a_cut_out() {
    let cut = format!(r#"{}.blend("destinationOut")"#, red("33"));
    for (before, after) in [("", &*cut), (&*cut, "")] {
        for clip in ["", ".radius(9).clip()"] {
            let shown = page(&format!(r#"ZStack {{ {before} if shown {{ {}.transition("|fade/1/linear") }} {after} }}.frame(width: 60, height: 60){clip}"#, red("ff")));
            let path = shown.path(shown.colored(1.)[0]);
            let hole = shown.path(shown.colored(0.2)[0]);
            let is_below = |view: &[u64]| {
                let at = view.iter().position(|layer| hole.contains(layer)).unwrap();
                let over = hole.iter().position(|&layer| layer == view[at]).unwrap();
                shown.tree(|node, _| {
                    let children = node(view[at]).children;
                    let place = |layer| children.iter().position(|&child| child == layer).unwrap();
                    place(view[at - 1]) < place(hole[over - 1])
                })
            };
            assert_eq!(is_below(&path), before.is_empty());
            shown.set(1., false);
            shown.at(1.5);
            let [(holder, _)] = shown.holders().try_into().ok().unwrap();
            assert_eq!(is_below(&shown.path(holder)), before.is_empty(), "{before} {after} {clip}");
        }
    }
}

fn block(inner: &str, dress: &str, exit: &str) -> Shown {
    page(&format!(r#"ZStack {{ if shown {{ ZStack {{ {} {inner} }}.padding(10){dress}{exit} }} }}"#, red("33")))
}

fn holders_of(shown: &Shown, view: f64) -> Vec<u64> {
    let [view] = shown.colored(view).try_into().unwrap();
    let holders = shown.holders();
    shown.path(view).into_iter().filter(|id| holders.iter().any(|holder| holder.0 == *id)).collect()
}

const LIFTS: &str = r#".transition("|fade/2/linear+blur8+lift")"#;

#[test]
fn a_view_that_lifts_with_a_blur_leaves_by_itself_above_the_block_that_leaves() {
    let view = red("ff");
    for exit in ["|fade/1/linear", "|slideLeft/1/linear", "|shrink/1/linear"] {
        for dress in ["", ".clip()", ".cornerRadius(6)", ".opacity(0.5)"] {
            for inner in [format!("{view}{LIFTS}"), format!("ZStack {{ {view}{LIFTS} }}.clip()"), format!(r#"ZStack {{ {view}{LIFTS} }}.transition("|fade/3/linear")"#)] {
                let shown = block(&inner, dress, &format!(r#".transition("{exit}")"#));
                shown.set(1., false);
                shown.at(1.5);
                let ([own], [around]) = (holders_of(&shown, 1.).try_into().unwrap(), holders_of(&shown, 0.2).try_into().unwrap());
                let case = format!("{exit} {dress} {inner}");
                let holders = shown.holders();
                let at = |id| holders.iter().position(|holder| holder.0 == id).unwrap();
                assert!(holders.len() == 2 && at(around) < at(own), "{case}");
                assert!((holders[at(own)].1.style.color[3] - 0.75).abs() < 1e-6, "{case}");
                assert!(shown.tree(|node, _| node(own).children.iter().any(|&id| node(id).style.kind == 8)), "{case}");
                shown.at(2.5);
                assert_eq!((shown.colored(0.2).len(), shown.colored(1.).len()), (0, 1), "{case}");
                shown.at(3.5);
                assert_eq!((shown.colored(1.).len(), shown.holders().len()), (0, 0), "{case}");
            }
        }
    }
}

#[test]
fn a_view_that_cannot_lift_leaves_with_its_block() {
    let (view, fade) = (red("ff"), r#".transition("|fade/1/linear")"#);
    let sharp = format!(r#"{view}.transition("|fade/2/linear+lift")"#);
    let still = format!(r#"{view}.transition("|fade/2/linear+blur8")"#);
    for inner in [&sharp, &still] {
        let shown = block(inner, "", fade);
        shown.set(1., false);
        shown.at(1.5);
        assert_eq!((holders_of(&shown, 1.), shown.holders().len()), (holders_of(&shown, 0.2), 1), "{inner}");
    }
    for exit in ["", r#".transition("|none")"#] {
        let shown = block(&format!("{view}{LIFTS}"), "", exit);
        shown.set(1., false);
        shown.at(1.5);
        assert_eq!((shown.colored(1.).len(), shown.holders().len()), (0, 0), "{exit}");
    }
}

#[test]
fn a_view_that_lifts_out_of_a_block_takes_the_views_that_lift_inside_it() {
    let inner = format!("ZStack {{ {} {}{LIFTS} }}{LIFTS}", red("66"), red("ff"));
    let shown = block(&inner, "", r#".transition("|fade/1/linear")"#);
    shown.set(1., false);
    shown.at(1.5);
    assert_eq!((holders_of(&shown, 1.), shown.holders().len()), (holders_of(&shown, 0.4), 2));
    assert_ne!(holders_of(&shown, 1.), holders_of(&shown, 0.2));
}

#[test]
fn a_view_that_lifted_goes_on_like_its_block_when_the_block_comes_back() {
    let shown = block(&format!("{}{LIFTS}", red("ff")), ".clip()", r#".transition("|fade/1/linear")"#);
    let copies = |shown: &Shown| (shown.colored(0.2).len(), shown.colored(1.).len(), shown.holders().len());
    for start in [1., 4.] {
        shown.set(start, false);
        shown.at(start + 0.5);
        assert_eq!(copies(&shown), (1, 1, 2));
        shown.set(start + 0.5, true);
        shown.at(start + 0.6);
        assert_eq!(copies(&shown), (2, 2, 2));
        shown.at(start + 1.5);
        assert_eq!(copies(&shown), (1, 2, 1));
        shown.at(start + 2.5);
        assert_eq!(copies(&shown), (1, 1, 0));
    }
}
