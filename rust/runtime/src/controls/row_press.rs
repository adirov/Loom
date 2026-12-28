use super::{
    Point,
    batch::{Change, Input, Scene, TimedInput},
    hit::HitWalk,
    swipe::{self, Effect, Press},
};
use crate::{layout::page::PageLayout, model::Frame, session::Session, values::Result};
use loom_motion::{SwipeLayout, SwipeMotion};

fn hit(layout: &SwipeLayout, motion: &SwipeMotion, point: Point) -> Option<usize> {
    let header = layout.header(motion);
    let strip = header.strip;
    let point = Point {
        x: point.x - strip.min_x(),
        y: point.y - strip.min_y(),
    };
    if !(0.0..strip.width()).contains(&point.x) || !(0.0..strip.height()).contains(&point.y) {
        return None;
    }
    swipe::button(layout.direction, layout.buttons.len(), point, |i| {
        let b = layout.button_frame(motion, i, header.distance);
        let f = b.slot;
        (
            Frame {
                x: f.min_x(),
                y: f.min_y(),
                width: f.width(),
                height: f.height(),
            },
            b.opacity,
            b.scale,
        )
    })
}

pub(super) fn route(
    page: &mut PageLayout,
    session: &Session<'_>,
    scene: &Scene<'_>,
    walk: &mut HitWalk,
    input: &TimedInput<'_>,
    reduces: bool,
    changes: &mut Vec<Change>,
) -> Result<(bool, bool)> {
    let (press, point) = match input.event {
        Input::Wheel { dx, dy, .. } => {
            let now = input.time;
            let closed = dy != 0. && dy.abs() >= dx.abs() && page.close_rows(now, reduces);
            return Ok((false, closed));
        }
        Input::Press { point } | Input::ClickPress { point, .. } => (Press::Down, Some(point)),
        Input::MovePress { point, .. } => (Press::Drag, Some(point)),
        Input::Release {
            point, cancelled, ..
        } => (Press::Up, (!cancelled).then_some(point)),
        Input::CancelPress => (Press::Up, None),
        _ => return Ok((false, false)),
    };
    let point = point.filter(|&p| press != Press::Down || scene.bar_at(walk, p).is_none());
    for i in (0..page.row_flights.len()).rev() {
        if !page.row_flights[i].is_active() {
            continue;
        }
        let element = page.row_flights[i].element();
        let Some(instance) = page.instance(element) else {
            continue;
        };
        let Some(target) = scene.targets.get(instance as usize) else {
            continue;
        };
        let size = page.row_flights[i].size();
        let (row, layout) = page.row_flights[i].controls();
        if !row.attached_to(target.identity) {
            continue;
        }
        if press != Press::Down && row.buttons.pressed.is_none() {
            continue;
        }
        let local = point.and_then(|p| walk.local_point(&scene.tree, scene.root, instance, p));
        let inside = local.is_some_and(|p| {
            (0.0..size.width).contains(&p.x) && (0.0..size.height).contains(&p.y)
        });
        let option = local.and_then(|p| hit(layout, &row.run.motion, p));
        let mut close = false;
        let mut deliver = None;
        let previous = row.highlighted;
        let handled = row
            .buttons
            .handle(press, option, inside, |effect| match effect {
                Effect::Highlight(index, on) => row.highlighted = on.then_some(index),
                Effect::Close => close = true,
                Effect::Deliver(index) => deliver = Some(index),
            });
        let now = input.time.max(row.run.time);
        let relit = previous != row.highlighted;
        if close {
            page.row_flights[i].close(now, reduces);
        }
        if let Some(index) = deliver
            && let Some(options) = scene.reveal_options(session, instance)?
            && let Some(choice) = page.row_flights[i].deliver(
                &options,
                session,
                index,
                target.control.busy,
                now,
                reduces,
            )?
        {
            changes.push(Change::RevealOption(choice));
        }
        if handled {
            changes.push(Change::Consumed);
        }
        return Ok((handled, close || deliver.is_some() || relit));
    }
    Ok((false, false))
}
