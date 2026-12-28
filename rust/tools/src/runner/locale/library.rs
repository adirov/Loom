use super::{
    English, Formats,
    dates::{self, Moment},
    numbers::Decimal,
    zones::Zone,
};
use loom_runtime::{
    host::{LibraryCall, LibraryHost},
    model::Value,
    session::Input,
    values::{Error, Result},
};
use std::time::{SystemTime, UNIX_EPOCH};

fn clock() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64())
}

fn dated(seconds: f64, now: f64, zone: &Zone, english: English) -> Result<String> {
    let moment = Moment::new(seconds, zone)?;
    let time = moment.pattern(&dates::style("time", english).unwrap_or_default(), english)?;
    let name = match moment.days - Moment::new(now, zone)?.days {
        -1 => "Yesterday",
        0 => "Today",
        1 => "Tomorrow",
        _ => {
            let pattern = dates::style("dateTime", english).unwrap_or_default();
            return moment.pattern(&pattern, english);
        }
    };
    Ok(format!("{name} at {time}"))
}

impl LibraryHost for Formats {
    fn resolve(&self, name: &str, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()> {
        let values = call.values();
        let first = args.first().map(|&value| values.double(value));
        let seconds = || match first {
            None => Ok(clock()),
            Some(seconds) => seconds.ok_or(Error::InvalidReference),
        };
        let known = |english: Option<English>| english.map_or_else(super::refused, Ok);
        let text = match name {
            "format.number" => {
                let separators = self.system_numbers.map_or_else(super::refused, Ok)?;
                let number = match args {
                    [Value::Int(number)] => *number,
                    _ => seconds()?.round() as i64,
                };
                Decimal::from(number).write_separated(0, 0, "", "", separators)
            }
            "format.time" => {
                let english = known(self.clock)?;
                let pattern = dates::style("time", english).unwrap_or_default();
                Moment::new(seconds()?, &self.local.clone()?)?.pattern(&pattern, english)?
            }
            "format.dateTime" => dated(
                seconds()?,
                clock(),
                &self.local.clone()?,
                known(self.clock)?,
            )?,
            "time.tzOffset" => {
                let offset = self.local.clone()?.offset(dates::whole(seconds()?));
                return call.answer(Input::Int(offset));
            }
            "time.dateParts" => {
                let whole = dates::whole(seconds()?) as f64;
                let fields = Moment::new(whole, &self.local.clone()?)?.parts();
                return call.answer(Input::Record(&fields));
            }
            "time.dayStart" => {
                let part = |at: usize| args.get(at).and_then(|&value| values.integer(value));
                let (Some(year), Some(month), Some(day)) = (part(0), part(1), part(2)) else {
                    return Err(Error::InvalidReference);
                };
                let Some(day) = dates::day(year, month, day)? else {
                    return call.answer(Input::Null);
                };
                let start = self.local.clone()?.midnight(day);
                let shown = (start + self.local.clone()?.offset(start)).div_euclid(86_400);
                return call.answer(if shown == day {
                    Input::Int(start)
                } else {
                    Input::Null
                });
            }
            _ => return Ok(()),
        };
        call.answer(Input::Text(&text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_days_are_named_and_others_are_written() {
        let now = 1_710_498_030.0;
        for (days, english, expected) in [
            (0.0, English::American, "Today at 10:20\u{202f}AM"),
            (1.0, English::British, "Tomorrow at 10:20"),
            (-1.0, English::World, "Yesterday at 10:20\u{202f}AM"),
            (2.0, English::American, "Mar 17, 2024 at 10:20\u{202f}AM"),
            (-2.0, English::British, "13 Mar 2024 at 10:20"),
        ] {
            let shown = dated(now + days * 86_400.0, now, &Zone::Fixed(0), english).unwrap();
            assert_eq!(shown, expected);
        }
    }
}
