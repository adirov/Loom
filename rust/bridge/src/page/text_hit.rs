use super::{Measurements, TextPress, TextSpot, host, input::*, interaction::scalar};
use loom_runtime::{
    controls::{
        hover,
        text_actions::{TextActionHit, TextActionValue},
    },
    model::Frame,
    session::{Input, Session},
};

fn payload(value: Input<'_>) -> Option<TextActionValue> {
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
