mod bundle;
mod dates;
mod library;
mod numbers;
mod zones;

use dates::Moment;
use loom_compiler::Builtin;
use loom_runtime::{
    environment::{Answer, FactHost, FormatBatch, Query, cube_root_inputs},
    model::Value,
    session::Input,
    values::{Error, Result, Values},
};
use numbers::Decimal;
use std::{
    env,
    sync::{Arc, OnceLock},
};
use zones::Zone;

const SYMBOL: u8 = Builtin::SymbolAvailable as u8;
const SIZE: u8 = Builtin::ImageSize as u8;
const NUMBER: u8 = Builtin::FormatNumber as u8;
const CURRENCY: u8 = Builtin::FormatCurrency as u8;
const DATE: u8 = Builtin::FormatDate as u8;
const RELATIVE: u8 = Builtin::RelativeDate as u8;
const FILE_SIZE: u8 = Builtin::FormatFileSize as u8;
const DURATION: u8 = Builtin::FormatDuration as u8;
const ISO: u8 = Builtin::DateFormat as u8;
const DAY: u8 = Builtin::DateDayRange as u8;
const PARTS: u8 = Builtin::DateParts as u8;
const SHORT_TIME: u8 = Builtin::ShortTime as u8;
const CLOCK: u8 = Builtin::Uses12HourClock as u8;
const TEMPLATE: u8 = Builtin::DatePattern as u8;
const PERCENT: u8 = Builtin::FormatPercent as u8;
const UNITS: u8 = Builtin::FormatUnits as u8;
const COMPACT: u8 = Builtin::FormatCompactNumber as u8;
const PATTERN: u8 = Builtin::FormatDatePattern as u8;
const OKLCH: u8 = Builtin::Oklch as u8;

#[derive(Clone, Copy, Debug, PartialEq)]
enum English {
    American,
    British,
    World,
}

fn refused<T>() -> Result<T> {
    Err(Error::Unsupported("locale formatter"))
}

fn field(values: Values<'_>, record: Value, name: &str) -> Result<Value> {
    let Value::Record(id) = record else {
        return Ok(Value::Null);
    };
    let (keys, items) = values.record(id)?;
    for (&key, &item) in keys.iter().zip(items) {
        if values.string(key)? == name {
            return Ok(item);
        }
    }
    Ok(Value::Null)
}

impl English {
    fn named(name: &str) -> Option<Self> {
        match name {
            "en" | "en_US" | "en-US" => Some(Self::American),
            "en_GB" | "en-GB" => Some(Self::British),
            "en_001" | "en-001" => Some(Self::World),
            _ => None,
        }
    }

    fn day_first(self) -> bool {
        self != Self::American
    }

    fn half_day(self) -> bool {
        self != Self::British
    }
}

fn chosen_locale<T>(own: &str, category: &str, named: impl FnOnce(&str) -> Option<T>) -> Option<T> {
    let read = |name| env::var(name).ok().filter(|value| !value.is_empty());
    if let Some(name) = read(own) {
        return named(&name);
    }
    let setting = ["LC_ALL", category, "LANG"].into_iter().find_map(read);
    let name = match setting.as_deref().and_then(|name| name.split('.').next()) {
        None | Some("C" | "POSIX") if cfg!(target_os = "linux") => "en_001",
        None | Some("C" | "POSIX") => "en_US",
        Some(name) => name,
    };
    named(name)
}

fn number_grouping(name: &str) -> Option<char> {
    match name {
        "ru" | "ru_RU" | "ru-RU" | "ru_RU.UTF-8" | "ru_RU.utf8" => Some('\u{a0}'),
        _ => English::named(name).map(|_| ','),
    }
}

pub(super) struct Formats {
    english: Option<English>,
    number_grouping: Option<char>,
    clock: Option<English>,
    zone: Result<Zone>,
    local: Result<Zone>,
}

impl Formats {
    pub(super) const OPCODES: [u8; 19] = [
        SYMBOL, SIZE, NUMBER, CURRENCY, DATE, RELATIVE, FILE_SIZE, DURATION, ISO, DAY, PARTS,
        SHORT_TIME, CLOCK, TEMPLATE, PERCENT, UNITS, COMPACT, PATTERN, OKLCH,
    ];

    pub(super) fn system() -> &'static Arc<Self> {
        static SYSTEM: OnceLock<Arc<Formats>> = OnceLock::new();
        SYSTEM.get_or_init(|| {
            Arc::new(Self {
                english: chosen_locale("LOOM_LOCALE", "LC_TIME", English::named),
                number_grouping: chosen_locale("LOOM_LOCALE", "LC_NUMERIC", number_grouping),
                clock: chosen_locale("LOOM_CLOCK_LOCALE", "LC_TIME", English::named),
                zone: Zone::chosen(&["LOOM_TIMEZONE", "TZ"]),
                local: Zone::chosen(&["TZ"]),
            })
        })
    }

    fn add(&self, batch: &mut FormatBatch, values: Values<'_>, query: &Query<'_>) -> Result<()> {
        let argument = |at: usize| query.arguments.get(at).copied().unwrap_or(Value::Null);
        let text = |at: usize| match argument(at) {
            Value::String(id) => values.string(id).map(Some),
            _ => Ok(None),
        };
        let english = |at: usize| {
            match text(at)? {
                Some(name) => English::named(name),
                None => self.english,
            }
            .map_or_else(refused, Ok)
        };
        let zone = |at: usize| match text(at)? {
            Some(name) => Zone::named(name),
            None => self.zone.clone().map(Some),
        };
        let double = |at: usize| values.double(argument(at)).ok_or(Error::InvalidReference);
        let decimal = |at: usize| match argument(at) {
            Value::Int(value) => Ok(Decimal::from(value)),
            _ => double(at).map(Decimal::from),
        };
        let places = |at: usize| values.integer(argument(at)).map(|n| n.clamp(0, 12) as i32);
        let dated = |zone: Option<Zone>, write: &dyn Fn(&Moment) -> Result<String>| {
            zone.map(|zone| write(&Moment::new(double(0)?, &zone)?))
                .transpose()
        };
        let made = match query.opcode {
            SYMBOL => return batch.push(&[Input::Bool(false)]),
            SIZE => None,
            OKLCH => match cube_root_inputs(values, argument(0)) {
                Ok([l, m, s]) => {
                    let roots = [l, m, s, l.cbrt(), m.cbrt(), s.cbrt()];
                    return batch.push(&roots.map(Input::Double));
                }
                Err(_) => None,
            },
            NUMBER => {
                english(usize::MAX)?;
                Some(decimal(0)?.write(0, places(1).unwrap_or(3), "", ""))
            }
            CURRENCY => {
                let code = text(1)?.ok_or(Error::InvalidReference)?;
                Some(decimal(0)?.currency(code, english(usize::MAX)?))
            }
            PERCENT => {
                english(2)?;
                let number = Decimal::from(double(0)? * 100.0);
                Some(number.write(0, places(1).unwrap_or(0), "", "%"))
            }
            UNITS => {
                english(usize::MAX)?;
                return batch.push(&[Input::Text("."), Input::Text(",")]);
            }
            COMPACT => {
                english(1)?;
                Some(".".to_owned())
            }
            FILE_SIZE => {
                english(usize::MAX)?;
                let (count, exponent) = numbers::scaled(double(0)?);
                return batch.push(&[
                    Input::Double(count),
                    Input::Int(exponent as i64),
                    Input::Text(&numbers::file_size(count, exponent)),
                ]);
            }
            DURATION => {
                english(usize::MAX)?;
                Some(if text(1)? == Some("full") {
                    numbers::full_duration(double(0)?)
                } else {
                    numbers::short_duration(double(0)?)
                })
            }
            DATE => {
                let english = english(2)?;
                let option = argument(1);
                let named = |value| match value {
                    Value::String(id) => values.string(id).map(Some),
                    _ => Ok(None),
                };
                let mut pattern = None;
                let mut style = named(option)?;
                if let Value::Record(_) = option {
                    pattern = named(field(values, option, "pattern")?)?;
                    style = named(field(values, option, "style")?)?;
                }
                let style = style.unwrap_or("medium");
                let pattern = match pattern {
                    Some(pattern) => pattern.to_owned(),
                    None => dates::style(style, english)
                        .map_or_else(|| dates::template(style, english), Ok)?,
                };
                dated(zone(3)?, &|moment| moment.pattern(&pattern, english))?
            }
            PATTERN => {
                let english = english(2)?;
                let pattern = text(1)?.ok_or(Error::InvalidReference)?;
                dated(zone(3)?, &|moment| moment.pattern(pattern, english))?
            }
            SHORT_TIME => {
                let english = english(2)?;
                let field = |at| values.integer(argument(at)).ok_or(Error::InvalidReference);
                let at = field(0)? * 3_600 + field(1)? * 60;
                let pattern = dates::style("time", english).unwrap_or_default();
                Some(Moment::new(at as f64, &Zone::Fixed(0))?.pattern(&pattern, english)?)
            }
            CLOCK => Some(dates::template("j", english(0)?)?),
            TEMPLATE => {
                let template = text(0)?.ok_or(Error::InvalidReference)?;
                Some(dates::template(template, english(1)?)?)
            }
            RELATIVE => {
                english(usize::MAX)?;
                Some(dates::relative(
                    double(0)?,
                    double(1)?,
                    &self.zone.clone()?,
                )?)
            }
            PARTS => match zone(1)? {
                Some(zone) => {
                    let offset = zone.offset(dates::whole(double(0)?));
                    return batch.push(&[Input::Int(offset)]);
                }
                None => None,
            },
            ISO | DAY => {
                let seconds = values
                    .double(field(values, argument(0), "seconds")?)
                    .ok_or(Error::InvalidReference)?;
                let zone = match text(1)? {
                    Some(name) => Zone::named(name)?,
                    None => Some(Zone::Fixed(0)),
                };
                match zone {
                    Some(zone) if query.opcode == ISO => {
                        Some(Moment::new(seconds, &zone)?.iso(seconds.fract() != 0.0))
                    }
                    Some(zone) => {
                        let at = dates::whole(seconds);
                        dates::checked(at + zone.offset(at) - 86_400)?;
                        let (start, end) = zone.day(at);
                        return batch
                            .push(&[Input::Double(start as f64), Input::Double(end as f64)]);
                    }
                    None => None,
                }
            }
            _ => return Err(Error::InvalidReference),
        };
        batch.push(&[made.as_deref().map_or(Input::Null, Input::Text)])
    }
}

impl FactHost for Formats {
    fn formats(&self, values: Values<'_>, queries: &[Query<'_>]) -> Result<Option<FormatBatch>> {
        let mut batch = FormatBatch::default();
        for query in queries {
            self.add(&mut batch, values, query)?;
        }
        Ok(Some(batch))
    }

    fn resolve(&self, _: Values<'_>, _: &[Query<'_>]) -> Result<Vec<Answer<'_>>> {
        Err(Error::InvalidReference)
    }
}

#[cfg(test)]
mod tests {
    use super::{Decimal, number_grouping};

    #[test]
    fn russian_integer_grouping_uses_a_nonbreaking_space() {
        for locale in ["ru", "ru_RU", "ru-RU", "ru_RU.UTF-8", "ru_RU.utf8"] {
            let grouping = number_grouping(locale).unwrap();
            assert_eq!(
                Decimal::from(99_999_i64).write_grouped(0, 0, "", "", grouping),
                "99\u{a0}999",
                "{locale}"
            );
        }

        let grouping = number_grouping("ru_RU").unwrap();
        assert_eq!(
            Decimal::from(-9_007_199_254_740_993_i64).write_grouped(0, 0, "", "", grouping),
            "-9\u{a0}007\u{a0}199\u{a0}254\u{a0}740\u{a0}993"
        );
    }
}
