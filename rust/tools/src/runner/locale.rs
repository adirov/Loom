mod bundle;
mod dates;
mod languages;
mod library;
mod names;
mod numbers;
mod zones;

use dates::{Language, Moment, RelativeLanguage};
use loom_compiler::Builtin;
use loom_runtime::{
    environment::{Answer, FactHost, FormatBatch, Query, cube_root_inputs},
    model::Value,
    session::Input,
    values::{Error, Result, Values},
};
use numbers::{Decimal, FileSize, FullDuration, NumberSeparators};
use std::{
    env,
    sync::{Arc, LazyLock, OnceLock},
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
const CURRENCY_NAME: u8 = Builtin::CurrencyName as u8;
const MAX_DURATION_SECONDS: f64 = 253_402_300_799.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum English {
    American,
    British,
    World,
}

fn refused<T>() -> Result<T> {
    Err(Error::Unsupported("locale formatter"))
}

fn russian_locale(name: &str) -> bool {
    matches!(
        name,
        "ru" | "ru_RU" | "ru-RU" | "ru_RU.UTF-8" | "ru_RU.utf8"
    )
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

fn chosen_locale<T>(own: &str, category: &str, named: impl FnOnce(&str) -> T) -> T {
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

pub(super) struct Formats {
    english: Option<English>,
    document_numbers: Option<NumberSeparators>,
    system_numbers: Option<NumberSeparators>,
    language: Option<Language>,
    full_duration: Option<FullDuration>,
    file_size: Option<FileSize>,
    clock: Option<Language>,
    zone: LazyLock<Result<Zone>>,
    local: LazyLock<Result<Zone>>,
}

impl Formats {
    pub(super) const OPCODES: [u8; 20] = [
        SYMBOL, SIZE, NUMBER, CURRENCY, DATE, RELATIVE, FILE_SIZE, DURATION, ISO, DAY, PARTS,
        SHORT_TIME, CLOCK, TEMPLATE, PERCENT, UNITS, COMPACT, PATTERN, OKLCH, CURRENCY_NAME,
    ];

    pub(super) fn system() -> &'static Arc<Self> {
        static SYSTEM: OnceLock<Arc<Formats>> = OnceLock::new();
        SYSTEM.get_or_init(|| {
            let (english, document_numbers, language, full_duration, file_size) =
                chosen_locale("LOOM_LOCALE", "LC_TIME", |name| {
                    (
                        English::named(name),
                        NumberSeparators::named(name),
                        Language::named(name),
                        FullDuration::named(name),
                        FileSize::named(name),
                    )
                });
            Arc::new(Self {
                english,
                document_numbers,
                system_numbers: chosen_locale("LOOM_LOCALE", "LC_NUMERIC", NumberSeparators::named),
                language,
                full_duration,
                file_size,
                clock: chosen_locale("LOOM_CLOCK_LOCALE", "LC_TIME", Language::named),
                zone: LazyLock::new(|| Zone::chosen(&["LOOM_TIMEZONE", "TZFILE", "TZ"])),
                local: LazyLock::new(|| Zone::chosen(&["TZFILE", "TZ"])),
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
        let language = |at: usize| {
            match text(at)? {
                Some(name) => Language::named(name),
                None => self.language,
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
        let locale_numbers = |at: usize| match text(at)? {
            Some(name) => NumberSeparators::named(name),
            None => self.document_numbers,
        }
        .map_or_else(refused, Ok);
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
                let separators = self.document_numbers.map_or_else(refused, Ok)?;
                Some(decimal(0)?.write_separated(0, places(1).unwrap_or(3), "", "", separators))
            }
            CURRENCY => {
                let code = text(1)?.ok_or(Error::InvalidReference)?;
                Some(decimal(0)?.currency(code, english(usize::MAX)?))
            }
            PERCENT => {
                let separators = locale_numbers(2)?;
                let number = Decimal::from(double(0)? * 100.0);
                Some(number.write_separated(
                    0,
                    places(1).unwrap_or(0),
                    "",
                    separators.percent_suffix(),
                    separators,
                ))
            }
            UNITS => {
                let separators = self.document_numbers.map_or_else(refused, Ok)?;
                return batch.push(&[
                    Input::Text(separators.decimal),
                    Input::Text(separators.grouping),
                ]);
            }
            COMPACT => {
                Some(locale_numbers(1)?.decimal.to_owned())
            }
            CURRENCY_NAME => {
                let code = text(0)?.ok_or(Error::InvalidReference)?;
                let name = names::named("currency", code, english(1)?)?;
                return batch.push(&[name.map_or(Input::Null, Input::Text), Input::Null]);
            }
            FILE_SIZE => {
                let (count, exponent) = numbers::scaled(double(0)?);
                let locale = self.file_size.map_or_else(refused, Ok)?;
                return batch.push(&[
                    Input::Double(count),
                    Input::Int(exponent as i64),
                    Input::Text(&numbers::file_size(count, exponent, locale)),
                ]);
            }
            DURATION => {
                let locale = self.full_duration.map_or_else(refused, Ok)?;
                let seconds = double(0)?;
                if !(0.0..=MAX_DURATION_SECONDS).contains(&seconds) {
                    return batch.push(&[Input::Null]);
                }
                Some(if text(1)? == Some("full") {
                    locale.write(seconds as i64)
                } else {
                    numbers::short_duration(seconds, locale)
                })
            }
            DATE => {
                let language = language(2)?;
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
                    None => language
                        .style(style)
                        .map_or_else(|| language.template(style), Ok)?,
                };
                dated(zone(3)?, &|moment| moment.pattern(&pattern, language))?
            }
            PATTERN => {
                let language = language(2)?;
                let pattern = text(1)?.ok_or(Error::InvalidReference)?;
                dated(zone(3)?, &|moment| moment.pattern(pattern, language))?
            }
            SHORT_TIME => {
                let field = |at, limit| {
                    values
                        .integer(argument(at))
                        .filter(|n| (0..limit).contains(n))
                };
                let (Some(hour), Some(minute)) = (field(0, 24), field(1, 60)) else {
                    return batch.push(&[Input::Null]);
                };
                Some(language(2)?.short_time(hour, minute)?)
            }
            CLOCK => Some(language(0)?.template("j")?),
            TEMPLATE => {
                let template = text(0)?.ok_or(Error::InvalidReference)?;
                Some(language(1)?.template(template)?)
            }
            RELATIVE => {
                let language = RelativeLanguage::named(self.language.map_or_else(refused, Ok)?)
                    .map_or_else(refused, Ok)?;
                Some(dates::relative(
                    double(0)?,
                    double(1)?,
                    &self.zone.clone()?,
                    language,
                    self.document_numbers.map_or_else(refused, Ok)?,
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
    use super::{Decimal, FileSize, FullDuration, Language, NumberSeparators};
    use crate::runner::locale::{dates, dates::RelativeLanguage, zones::Zone};

    #[test]
    fn russian_integer_grouping_uses_a_nonbreaking_space() {
        for locale in ["ru", "ru_RU", "ru-RU", "ru_RU.UTF-8", "ru_RU.utf8"] {
            let separators = NumberSeparators::named(locale).unwrap();
            assert_eq!(
                Decimal::from(99_999_i64).write_separated(0, 0, "", "", separators),
                "99\u{a0}999",
                "{locale}"
            );
        }

        let separators = NumberSeparators::named("ru_RU").unwrap();
        assert_eq!(
            Decimal::from(-9_007_199_254_740_993_i64).write_separated(0, 0, "", "", separators),
            "-9\u{a0}007\u{a0}199\u{a0}254\u{a0}740\u{a0}993"
        );
    }

    #[test]
    fn document_number_separators_match_swift() {
        let separators = NumberSeparators::named("ru_RU").unwrap();
        assert_eq!((separators.decimal, separators.grouping), (",", "\u{a0}"));
        assert_eq!(
            Decimal::from(1_234_567.5).write_separated(0, 3, "", "", separators),
            "1\u{a0}234\u{a0}567,5"
        );
        assert_eq!(
            Decimal::from(1_234_567.5).write(0, 3, "", ""),
            "1,234,567.5"
        );
    }

    #[test]
    fn number_locales_match_foundation_separators() {
        for (locale, decimal, grouping, suffix) in [
            ("de_DE", ",", ".", "\u{a0}%"),
            ("es_ES", ",", ".", "\u{a0}%"),
            ("fr_FR", ",", "\u{202f}", "\u{a0}%"),
            ("hu_HU", ",", "\u{a0}", "%"),
            ("ja_JP", ".", ",", "%"),
            ("ko_KR", ".", ",", "%"),
            ("ru_RU", ",", "\u{a0}", "\u{a0}%"),
            ("uk_UA", ",", "\u{a0}", "%"),
            ("zh_CN", ".", ",", "%"),
        ] {
            let separators = NumberSeparators::named(locale).expect(locale);
            assert_eq!((separators.decimal, separators.grouping), (decimal, grouping), "{locale}");
            assert_eq!(separators.percent_suffix(), suffix, "{locale}");
        }
    }

    #[test]
    fn german_number_separators_match_swift() {
        for locale in ["de", "de_DE", "de-DE", "de_DE.UTF-8", "de_DE.utf8"] {
            let separators = NumberSeparators::named(locale).expect(locale);
            assert_eq!((separators.decimal, separators.grouping), (",", "."));
            assert_eq!(
                Decimal::from(99_999_i64).write_separated(0, 0, "", "", separators),
                "99.999",
                "{locale}"
            );
            assert_eq!(
                Decimal::from(1_234_567.5).write_separated(0, 3, "", "", separators),
                "1.234.567,5",
                "{locale}"
            );
        }
        assert!(NumberSeparators::named("de_CH").is_none());
    }

    #[test]
    fn decimal_grouping_honors_the_selected_locale() {
        for (locale, grouping, grouped_thousand) in [
            ("es_ES", ".", "1000"),
            ("it_IT", ".", "1000"),
            ("nl_NL", ".", "1.000"),
            ("pt_BR", ".", "1.000"),
            ("uk_UA", "\u{a0}", "1\u{a0}000"),
        ] {
            let (language, region) = locale.split_once('_').expect(locale);
            for name in [
                language.to_owned(),
                locale.to_owned(),
                format!("{language}-{region}"),
                format!("{locale}.UTF-8"),
                format!("{locale}.utf8"),
            ] {
                let separators = NumberSeparators::named(&name).expect(&name);
                assert_eq!((separators.decimal, separators.grouping), (",", grouping));
                assert_eq!(
                    Decimal::from(1_000_i64).write_separated(0, 0, "", "", separators),
                    grouped_thousand,
                    "{name}"
                );
                assert_eq!(
                    Decimal::from(-1_000.025).write_separated(0, 3, "", "", separators),
                    format!("-{grouped_thousand},025"),
                    "{name}"
                );
                assert_eq!(
                    Decimal::from(9_999.9999).write_separated(0, 3, "", "", separators),
                    format!("10{grouping}000"),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn short_time_uses_padded_twenty_four_hour_labels_in_russian() {
        let russian = Language::named("ru_RU").unwrap();
        for (hour, minute, expected) in [
            (0, 0, "00:00"),
            (9, 5, "09:05"),
            (12, 0, "12:00"),
            (23, 59, "23:59"),
        ] {
            assert_eq!(russian.short_time(hour, minute).unwrap(), expected);
        }
        let english = Language::named("en_US").unwrap();
        assert_eq!(english.short_time(9, 5).unwrap(), "9:05\u{202f}AM");
    }

    #[test]
    fn full_duration_matches_russian_word_forms_and_separators() {
        let russian = FullDuration::named("ru_RU").unwrap();
        for (seconds, expected) in [
            (0, "0 секунд"),
            (12, "12 секунд"),
            (21, "21 секунда"),
            (22, "22 секунды"),
            (61, "1 минута 1 секунда"),
            (3_661, "1 час, 1 минута, 1 секунда"),
            (3_600_001, "1\u{a0}000 часов 1 секунда"),
        ] {
            assert_eq!(russian.write(seconds), expected);
        }
        assert_eq!(
            FullDuration::named("en_US").unwrap().write(61),
            "1 minute, 1 second"
        );
    }

    #[test]
    fn durations_follow_the_locale_for_full_and_short_styles() {
        for (locale, full, short) in [
            ("de_DE", "1 Minute, 5 Sekunden", "1 Min., 5 Sek."),
            ("es_ES", "1 minuto y 5 segundos", "1 min y 5 s"),
            ("fr_FR", "1 minute et 5\u{a0}secondes", "1\u{202f}min et 5\u{202f}s"),
            ("ja_JP", "1 分 5 秒", "1 分 5 秒"),
            ("ko_KR", "1분 5초", "1분 5초"),
            ("it_IT", "1 minuto e 5 secondi", "1 min e 5 s"),
            ("pt_BR", "1 minuto e 5 segundos", "1 min e 5 s"),
            ("nl_NL", "1 minuut en 5 seconden", "1 min, 5 sec"),
            ("uk_UA", "1 хвилина і 5 секунд", "1 хв і 5 с"),
        ] {
            let duration = FullDuration::named(locale).unwrap();
            assert_eq!(duration.write(65), full, "{locale}");
            assert_eq!(super::numbers::short_duration(65.0, duration), short, "{locale}");
        }
        let russian = FullDuration::named("ru_RU").unwrap();
        assert_eq!(super::numbers::short_duration(3_690.0, russian), "1 ч 2 мин");
    }

    #[test]
    fn file_sizes_match_foundation_units_and_plural_forms() {
        for (locale, count, exponent, expected) in [
            ("ru_RU", 1.5, 1, "1,5 кБ"),
            ("ru_RU", 2.0, 0, "2 байта"),
            ("de_DE", 2.5, 2, "2,5 MB"),
            ("de_DE", 2.0, 0, "2 Byte"),
            ("de_DE", 1.0, 0, "1\u{a0}Byte"),
            ("de_DE", 1.5, 3, "1,5\u{a0}GB"),
            ("fr_FR", 1.5, 2, "1,5\u{202f}Mo"),
            ("fr_CA", 1.5, 2, "1,5\u{a0}Mo"),
            ("fr_FR", 1.6, 0, "1,6\u{a0}octet"),
            ("ru_RU", 1.2, 0, "1,2 байта"),
            ("ru_RU", 12.0, 0, "12 байт"),
            ("ru_RU", 22.0, 0, "22 байта"),
            ("en_US", 1.2, 0, "1.2 bytes"),
            ("ko_KR", 1.0, 0, "1바이트"),
            ("ko_KR", 1.5, 1, "1.5kB"),
            ("zh_CN", 1.0, 0, "1字节"),
            ("fr_FR", 0.0, 0, "0\u{a0}octet"),
            ("ja_JP", 1.5, 1, "1.5 kB"),
            ("ja_JP", 1.0, 0, "1バイト"),
            ("hu_HU", 1.0, 0, "1 bájt"),
        ] {
            let locale = FileSize::named(locale).unwrap();
            assert_eq!(super::numbers::file_size(count, exponent, locale), expected);
        }
    }

    #[test]
    fn relative_dates_match_swift_direction_and_case() {
        let zone = Zone::Fixed(0);
        let russian = NumberSeparators::named("ru_RU").unwrap();
        for (seconds, reference, expected) in [
            (1_700_000_060., 1_700_000_000., "через 1 минуту"),
            (1_699_999_940., 1_700_000_000., "1 минуту назад"),
            (1_700_000_001., 1_700_000_000., "через 1 секунду"),
            (1_699_999_999., 1_700_000_000., "1 секунду назад"),
            (1_700_000_021., 1_700_000_000., "через 21 секунду"),
            (1_699_998_740., 1_700_000_000., "21 минуту назад"),
            (1_700_000_011., 1_700_000_000., "через 11 секунд"),
            (1_700_604_800., 1_700_000_000., "через 1 неделю"),
            (1_699_395_200., 1_700_000_000., "1 неделю назад"),
        ] {
            assert_eq!(
                dates::relative(seconds, reference, &zone, RelativeLanguage::Russian, russian)
                    .unwrap(),
                expected
            );
        }
        assert_eq!(
            dates::relative(
                1_700_000_000.,
                1_700_000_000.,
                &zone,
                RelativeLanguage::French,
                NumberSeparators::named("fr_FR").unwrap(),
            )
            .unwrap(),
            "dans 0 seconde"
        );
        assert_eq!(
            dates::relative(
                1_700_007_200.,
                1_700_000_000.,
                &zone,
                RelativeLanguage::Japanese,
                NumberSeparators::named("ja_JP").unwrap(),
            )
            .unwrap(),
            "2 時間後"
        );
    }
}
