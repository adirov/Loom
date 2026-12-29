use loom_runtime::{
    access::AccessHost,
    controls::{Point, batch::{Change, Input, TimedInput}},
    display::{Effect, HostWallpaper, PinBounds, PinScroll, Step},
    identity::InstanceId,
    layout::{box_model::Size, engine::TextAnswer, page::{TextHost, TextItem}},
    model::Trust,
    page::{LoopPause, Page, Surface},
};

struct Host;
impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size::default(), reusable: true }
    }
    fn image(&mut self, _: &str) -> Size { Size::default() }
}

fn surface() -> Surface {
    Surface { viewport: Size { width: 360., height: 360. }, ..Surface::default() }
}

fn photos(draws: bool) -> (Page<'static>, Vec<InstanceId>) {
    let data = super::motion_tests::test_document(r##"
        ZStack(alignment: .topLeading) {
            for i in range(5) key i {
                Rect().fill("#ef3030").frame(width: 36, height: 36).margin(leading: 12)
                    .onTap { emit("openAuthor", i) }.rowPin(id: str(i), from: i, line: 8, edge: .bottom)
            }
        }.fillWidth().fillHeight()
    "##);
    let page = *Page::prepare_hosted(&data, Trust::App, &[], None, &[], Default::default(), surface(),
        None, Vec::new(), (HostWallpaper::Plain, 0), false, draws, false, LoopPause::FollowWindow, &mut Host).unwrap();
    let session = page.snapshot().unwrap().session;
    let ids: Vec<_> = session.instances().iter().filter(|inst| inst.properties.slice(session.properties()).unwrap().iter().any(|p| p.key == 292)).map(|item| item.identity).collect();
    assert_eq!(ids.len(), 5);
    (page, ids)
}

fn place(page: &mut Page<'_>, ids: &[InstanceId], offset: f64, extra: f64, line: f64) -> Vec<InstanceId> {
    let items: Vec<_> = ids.iter().enumerate().map(|(i, &id)| {
        let start = 160. * i as f64 + extra;
        let bounds = PinBounds { start, end: start + 156., height: 36., line };
        let pin = bounds.placement(offset, 1., 360., std::iter::empty());
        (id, pin.shift, pin.span)
    }).collect();
    let previous = page.track_pins(&items, offset, 1.).unwrap();
    page.pin_scroll().unwrap().updates(previous.as_deref()).map(|(id, _, _)| id).collect()
}

fn clicked(page: &mut Page<'_>, y: f64) -> Option<InstanceId> {
    let point = Point { x: 24., y };
    let events = [Input::ClickPress { point, clicks: 1 }, Input::Release { point, window_local: None, cancelled: false }];
    let inputs = events.map(|event| TimedInput { time: 1., event });
    let (snapshot, changes) = page.step_inputs(&[], &inputs, surface(), &mut Host, |_, _, _| unreachable!()).unwrap();
    changes.iter().find_map(|change| match *change {
        Change::Activate { instance, .. } => Some(snapshot.session.instances()[instance as usize].identity),
        _ => None,
    })
}

#[test]
fn resting_photos_change_only_the_shared_transform_and_both_positions_accept_clicks() {
    for draws in [true, false] {
        let (mut page, ids) = photos(draws);
        place(&mut page, &ids, 48., 0., 316.);
        let mut last = Vec::new();
        for frame in 0..=60 {
            let y = 48. + frame as f64;
            assert!(page.slide_pins(y));
            page.step(&[], &[], surface(), &mut Host).unwrap();
            let pins = page.pin_scroll().unwrap();
            assert_eq!(pins.fixed.len(), 1);
            assert_eq!(pins.local[&ids[0]], 120.);
            let commands = &page.snapshot().unwrap().display.drawing().unwrap().commands;
            if frame > 0 {
                assert_eq!(last.len(), commands.len());
                let changes: Vec<_> = commands.iter().zip(&last).filter(|(a,b)| a != b).collect();
                assert_eq!(changes.len(), if draws { 2 } else { 0 }, "frame {frame} at {y}");
                assert!(changes.iter().all(|(c, _)| matches!(c.step, Step::Group { effect: Effect::Transform(_), .. })));
            }
            last = commands.clone();
        }
        assert_eq!(clicked(&mut page, 30.), Some(ids[0]));
        assert_eq!(clicked(&mut page, 90.), None);
        assert_eq!(clicked(&mut page, 334.), Some(ids[2]));
    }
}

#[test]
fn a_scrolled_parent_keeps_mounted_pins_beyond_the_local_viewport() {
    let (mut page, ids) = photos(true);
    place(&mut page, &ids, 5048., 5000., 316.);
    for offset in [5048., 5060., 5108.] {
        assert!(page.slide_pins(offset));
        page.step(&[], &[], surface(), &mut Host).unwrap();
        let scene = page.snapshot().unwrap().display.drawing().unwrap();
        let mut y = Vec::new();
        for (i, command) in scene.commands.iter().enumerate() {
            if matches!(command.step, Step::Fill { .. }) {
                let shifts = scene.commands[..i].iter().filter_map(|group| match group.step {
                    Step::Group { effect: Effect::Transform(t), end } if i < end as usize => Some(t.ty),
                    _ => None,
                });
                y.push(shifts.sum::<f64>());
            }
        }
        assert_eq!(y, [5120. - offset, 5280. - offset, 316., 5480. - offset, 5640. - offset]);
    }
}

#[test]
fn each_limit_changes_hands_once_and_geometry_updates_take_effect_immediately() {
    let (mut page, ids) = photos(false);
    for reverse in [false, true] {
        let mut last = None;
        let mut hands = Vec::new();
        for step in 0..=180 {
            let y = if reverse { 300 - step } else { 120 + step } as f64;
            let writes = if step == 0 || !page.slide_pins(y) { place(&mut page, &ids, y, 0., 316.) } else { Vec::new() };
            let pins = page.pin_scroll().unwrap();
            let held = pins.fixed.contains(&ids[3]);
            if let Some(was) = last {
                let was_at = if reverse { y + 1. } else { y - 1. };
                let expected: Vec<_> = ids.iter().enumerate().filter_map(|(i, &id)| {
                    let first = 160. * i as f64 - 316.;
                    let holds = |offset| first < offset && offset < first + 120.;
                    (holds(was_at) != holds(y)).then_some(id)
                }).collect();
                assert_eq!(writes, expected);
                if was != held { hands.push(held); }
            }
            last = Some(held);
            assert!(pins.fixed.len() <= 1);
            assert_eq!(pins.screen()[&ids[3]], 316_f64.clamp(480. - y, 600. - y));
        }
        assert_eq!(hands, [true, false]);
    }
    for (y, extra, line) in [(180., 0., 316.), (180., 40., 316.), (1180., 1040., 316.), (1180., 1040., 260.)] {
        place(&mut page, &ids, y, extra, line);
        let positions = page.pin_scroll().unwrap().screen();
        for (i, id) in ids.iter().enumerate() {
            let start = 160. * i as f64 + extra - y;
            assert_eq!(positions[id], line.clamp(start, start + 120.));
        }
    }
}

#[test]
fn coasting_past_stacked_headers_never_skips_a_limit_or_a_pixel_change() {
    let dates = [0., 500., 1000.].map(|start| PinBounds { start, end: start + 500., height: 20., line: 8. });
    let topic = PinBounds { start: 100., end: 1340., height: 20., line: 8. };
    for scale in [1., 1.5, 2.] {
        for direction in [-1., 1.] {
            let mut page: Option<PinScroll> = None;
            let mut active = None;
            let mut slides = 0;
            for step in 0..=1600 {
                let offset = 500. + direction * (step as f64 - 800.) / 8.;
                let pin = topic.placement(offset, scale, 300., dates.into_iter());
                let key = InstanceId(1);
                let state = (pin.held, pin.away, pin.leader, pin.span.content);
                if let Some(plan) = page.as_mut()
                    && plan.slide(offset)
                {
                    slides += 1;
                    assert_eq!(active, Some(state), "{offset}");
                    assert!((plan.screen()[&key] - pin.shift).abs() < 1e-7, "{offset}");
                } else {
                    active = Some(state);
                    page = PinScroll::plan(&[(key, pin.shift, pin.span)], offset, scale);
                    assert!(page.is_some());
                }
            }
            assert!(slides > 1100);
        }
    }
}
