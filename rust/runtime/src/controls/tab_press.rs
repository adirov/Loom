use super::{
    batch::{Change, Input, Scene, TimedInput},
    gesture::takes_press_first,
    hit::HitWalk,
    tab_session::Event,
};
use crate::layout::page::PageLayout;

pub(super) fn route(
    page: &mut PageLayout,
    scene: &Scene<'_>,
    walk: &mut HitWalk,
    input: &TimedInput<'_>,
    changes: &mut Vec<Change>,
) -> bool {
    let (make, point): (fn(super::Point) -> Event, _) = match input.event {
        Input::Press { point } | Input::ClickPress { point, .. } => (Event::Press, point),
        Input::MovePress { point, .. } if page.tabs.is_held() => (Event::Drag, point),
        Input::Release {
            point,
            cancelled: false,
            ..
        } if page.tabs.is_held() => (Event::Release, point),
        Input::Release { point, .. } if page.tabs.is_held() => (|_| Event::Cancel(true), point),
        Input::CancelPress if page.tabs.is_held() => {
            (|_| Event::Cancel(true), super::Point::default())
        }
        Input::DoubleTap { .. } => return page.tabs.is_held(),
        _ => return false,
    };
    let Some(group) = page.tabs.element().and_then(|e| page.instance(e)) else {
        return false;
    };
    let local = walk.local_point(&scene.tree, scene.root, group, point);
    let event = make(local.unwrap_or(point));
    if matches!(event, Event::Press(_)) {
        if !local.is_some_and(|point| page.tabs.hits(point)) {
            return false;
        }
        let first = walk.first(&scene.tree, scene.root, point, |hit| {
            let e = page.element(hit.instance as usize);
            e.is_some_and(|e| takes_press_first(page.layout.tree.n(e).kind))
        });
        let control = first.and_then(|hit| scene.targets.get(hit.instance as usize));
        if control.is_some_and(|target| !target.control.busy) {
            return false;
        }
    }
    page.tabs.send(event, input.time);
    changes.push(Change::Consumed);
    true
}
