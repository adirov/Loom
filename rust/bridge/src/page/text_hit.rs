use super::{Measurements, TextPress, TextSpot, host, input::*, interaction::scalar};
use loom_runtime::{
    controls::{
        hover,
        text_actions::{TextActionHit, TextActionValue},
    },
    model::Frame,
    session::{Input, Session},
};

pub(super) fn payload(value: Input<'_>) -> Option<TextActionValue> {
    use TextActionValue as V;
    Some(match value {
        Input::Null => V::Null,
        Input::Bool(v) => V::Bool(v),
        Input::Int(v) => V::Int(v),
        Input::Double(v) => V::Double(v),
        Input::Text(v) => V::String(v.to_owned()),
        Input::List(v) => V::List(v.iter().copied().map(payload).collect::<Option<_>>()?),
        Input::Record(v) => V::Record(
            v.iter()
                .map(|&(k, v)| Some((k.to_owned(), payload(v)?)))
                .collect::<Option<_>>()?,
        ),
        Input::Rows(_) => return None,
    })
}

#[derive(Default)]
pub(super) struct TextHit {
    pub instance: u32,
    pub selectable: bool,
    pub press: Option<TextPress>,
}

impl TextHit {
    pub fn action(&self) -> Option<&TextActionHit> {
        match &self.press {
            Some(TextPress::Action(action)) => Some(action),
            _ => None,
        }
    }

    pub fn cursor(&self) -> Option<&str> {
        hover::over_text(
            self.press == Some(TextPress::Hidden),
            || self.action().map(|a| a.cursor.as_str()),
            || matches!(self.press, Some(TextPress::Link(_))),
            false,
            || self.selectable,
        )
    }
}

impl Measurements {
    pub(super) fn text_hit(&mut self, spot: &TextSpot, session: &Session<'_>) -> Option<TextHit> {
        let item = session.instances().get(spot.instance as usize)?;
        let selectable = item
            .properties
            .slice(session.properties())?
            .iter()
            .rev()
            .find(|p| p.key == 56 && p.action.is_none())
            .is_some_and(|p| session.values().truth(p.value).unwrap_or(false));
        let mut hit = TextHit {
            instance: spot.instance,
            selectable,
            press: None,
        };
        let host = self.hosted.as_mut()?;
        let area = spot.inner;
        host.reset_scratch();
        for v in [
            spot.point.x - area.x,
            spot.point.y - area.y,
            area.width,
            area.height,
        ] {
            host.scratch.extend_from_slice(&v.to_le_bytes());
        }
        host::append_text_measure(session, spot.instance, &mut host.scratch)?;
        let response = host
            .asker
            .ask_with(host::TEXT_HIT, &mut host.scratch, |reply| {
                packet(reply, |value| {
                    let &[Input::Bool(hidden), link, action] = list(value)? else {
                        return None;
                    };
                    hit.press = if hidden && spot.uncovered <= 0. {
                        hit.selectable = false;
                        Some(TextPress::Hidden)
                    } else if let Input::List(
                        &[
                            index,
                            Input::Text(id),
                            data,
                            Input::Text(cursor),
                            x,
                            y,
                            width,
                            height,
                        ],
                    ) = action
                    {
                        let action = TextActionHit::new(item.identity, integer(index)?, id)
                            .with_payload(payload(data)?)
                            .with_cursor(cursor)
                            .with_frame(Frame {
                                x: area.x + scalar(x)?,
                                y: area.y + scalar(y)?,
                                width: scalar(width)?,
                                height: scalar(height)?,
                            });
                        Some(TextPress::Action(Box::new(action)))
                    } else {
                        text(link).map(|target| TextPress::Link(target.to_owned()))
                    };
                    Some(())
                })
            });
        if response.is_none() && self.covered(spot, session) {
            hit.press = Some(TextPress::Hidden);
            hit.selectable = false;
        }
        Some(hit)
    }
}

impl super::LivePage {
    pub(super) fn pointer_target(
        &mut self,
        point: loom_runtime::controls::Point,
        press: bool,
        platform_ripples: bool,
    ) -> Option<(loom_runtime::controls::page::PointerRoute, Option<TextHit>)> {
        let platform_controls = !self
            .metrics
            .hosted
            .as_ref()
            .is_some_and(|host| host.raw_inputs);
        let mut hit = None;
        let route = self
            .page
            .pointer_route_with_platform(
                point,
                press,
                platform_controls,
                platform_ripples,
                |spot, session| {
                    hit = self.metrics.text_hit(spot, session);
                    hit.as_ref()
                        .is_some_and(|h| h.press.is_some() || h.selectable)
                },
            )
            .ok()?;
        if let Some(h) = &mut hit
            && let Some(action) = h.action()
            && self.page.text_action_handler(action.target).ok()?.is_none()
        {
            h.press = None;
        }
        Some((route, hit))
    }
}
