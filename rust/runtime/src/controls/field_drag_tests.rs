use super::*;
use crate::model::Frame;

const AREA: Frame = Frame { x: 10., y: 20., width: 100., height: 40. };

fn room(view: [f64; 2], asked: Option<[f64; 2]>) -> FieldRoom {
    let placement = Placement { area: AREA, clip: AREA, left: 10. - view[0], top: 20. - view[1], hang: 0., text_width: 160., overflow: 60. };
    FieldRoom { view, asked, placement }
}

fn pull(drag: &mut FieldDrag, room: FieldRoom, multiline: bool, [x, y]: [f64; 2], now: f64) -> [f64; 2] {
    let point = drag.pull(Some(room), multiline, Point { x, y }, now);
    [point.x, point.y]
}

#[test]
fn a_pointer_inside_the_field_scrolls_nothing_and_leaves_the_caret_in_sight() {
    for multiline in [false, true] {
        let mut drag = FieldDrag::default();
        drag.press(Some([30., 0.]), true, 1.);
        assert_eq!(drag.hold(), FieldHold { view: Some([30., 0.]), pressed: Some(1.) });
        assert_eq!(pull(&mut drag, room([30., 0.], Some([30., 0.])), multiline, [60., 30.], 1.5), [60., 30.]);
        assert_eq!((drag.hold(), drag.scrolls_at()), (FieldHold { view: None, pressed: Some(1.) }, None));
    }
}

#[test]
fn a_pointer_past_the_edge_scrolls_by_its_distance_but_never_more_than_24_points_or_the_text() {
    let mut drag = FieldDrag::default();
    drag.press(Some([0., 0.]), true, 1.);
    let mut painted = room([0., 0.], Some([0., 0.]));
    for (now, x, view, reached) in [(1., 117., 7., 117.), (1.05, 300., 31., 134.), (1.1, 300., 55., 134.), (1.15, 300., 62., 117.)] {
        assert_eq!(pull(&mut drag, painted, false, [x, 90.], now), [reached, 60.], "{now}");
        assert_eq!((drag.hold().view, drag.scrolls_at()), (Some([view, 0.]), Some(now + SCROLL_INTERVAL)), "{now}");
        painted = room([view, 0.], Some([view, 0.]));
    }
}

#[test]
fn moves_between_two_pictures_add_up_and_the_place_follows_what_is_painted() {
    let mut drag = FieldDrag::default();
    drag.press(Some([10., 0.]), true, 1.);
    let painted = room([10., 0.], Some([10., 0.]));
    assert_eq!(pull(&mut drag, painted, false, [200., 30.], 1.), [134., 30.]);
    assert_eq!(pull(&mut drag, painted, false, [200., 30.], 1.01), [158., 30.]);
    assert_eq!(drag.hold().view, Some([58., 0.]));
    let painted = room([58., 0.], Some([58., 0.]));
    assert_eq!(pull(&mut drag, painted, false, [-50., 30.], 1.02), [-14., 30.]);
    assert_eq!(drag.hold().view, Some([34., 0.]));
}

#[test]
fn several_lines_scroll_up_and_down_only() {
    let mut drag = FieldDrag::default();
    drag.press(Some([0., 0.]), true, 1.);
    assert_eq!(pull(&mut drag, room([0., 0.], Some([0., 0.])), true, [400., 75.], 1.), [400., 75.]);
    assert_eq!((drag.hold().view, drag.scrolls_at()), (Some([0., 15.]), Some(1. + SCROLL_INTERVAL)));
    assert_eq!(pull(&mut drag, room([0., 15.], Some([0., 15.])), true, [-9., 0.], 2.), [-9., 5.]);
    assert_eq!(pull(&mut drag, room([0., 0.], Some([0., 0.])), true, [-9., 0.], 3.), [-9., 20.]);
    assert_eq!((drag.hold().view, drag.scrolls_at()), (Some([0., 0.]), None));
}

#[test]
fn the_scrolling_goes_on_every_50_milliseconds_until_the_end_or_the_release() {
    let mut drag = FieldDrag::default();
    drag.press(Some([0., 0.]), true, 1.);
    let pointer = [300., 30.];
    pull(&mut drag, room([0., 0.], Some([0., 0.])), false, pointer, 1.);
    let mut now = 1.;
    for view in [48., 62.] {
        let shown = drag.hold().view.unwrap();
        assert!(drag.take_scroll(now + 0.049).is_none());
        now += SCROLL_INTERVAL;
        let point = drag.take_scroll(now).unwrap();
        assert_eq!([point.x, point.y], pointer);
        assert!(drag.take_scroll(now).is_none());
        pull(&mut drag, room(shown, Some(shown)), false, pointer, now);
        assert_eq!(drag.hold().view, Some([view, 0.]));
    }
    pull(&mut drag, room([62., 0.], Some([62., 0.])), false, pointer, now);
    assert_eq!((drag.hold().view, drag.scrolls_at()), (Some([62., 0.]), None));
    pull(&mut drag, room([62., 0.], Some([62., 0.])), false, [0., 30.], now);
    assert!(drag.scrolls_at().is_some() && drag.is_held());
    drag.release();
    assert_eq!((drag.scrolls_at(), drag.is_held(), drag.hold().view), (None, false, Some([52., 0.])));
    drag.show_caret();
    assert_eq!(drag.hold(), FieldHold::default());
}

#[test]
fn a_field_that_was_not_painted_yet_is_reached_without_scrolling() {
    let mut drag = FieldDrag::default();
    drag.press(None, true, 1.);
    let point = drag.pull(None, false, Point { x: 400., y: 30. }, 2.);
    assert_eq!((point.x, point.y, drag.scrolls_at(), drag.hold().view), (400., 30., None, None));
}
