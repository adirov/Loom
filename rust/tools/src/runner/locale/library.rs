use super::{
    English, Formats,
    dates::{self, Language, Moment},
    names,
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

fn near_days(language: Language) -> [Option<&'static str>; 5] {
    let names = match language.code() {
        "de" => ["Vorgestern", "Gestern", "Heute", "Morgen", "Übermorgen"],
        "es" => ["Anteayer", "Ayer", "Hoy", "Mañana", "Pasado mañana"],
        "fr" => [
            "Avant-hier",
            "Hier",
            "Aujourd’hui",
            "Demain",
            "Après-demain",
        ],
        "hu" => ["Tegnapelőtt", "Tegnap", "Ma", "Holnap", "Holnapután"],
        "it" => ["L'altro ieri", "Ieri", "Oggi", "Domani", "Dopodomani"],
        "ja" => ["一昨日", "昨日", "今日", "明日", "明後日"],
        "ko" => ["그저께", "어제", "오늘", "내일", "모레"],
        "nl" => ["Eergisteren", "Gisteren", "Vandaag", "Morgen", "Overmorgen"],
        "pt" => ["Anteontem", "Ontem", "Hoje", "Amanhã", "Depois de amanhã"],
        "ru" => ["Позавчера", "Вчера", "Сегодня", "Завтра", "Послезавтра"],
        "sv" => ["I förrgår", "Igår", "Idag", "Imorgon", "I övermorgon"],
        "uk" => ["Позавчора", "Учора", "Сьогодні", "Завтра", "Післязавтра"],
        "zh" => ["前天", "昨天", "今天", "明天", "后天"],
        _ => {
            return [
                None,
                Some("Yesterday"),
                Some("Today"),
                Some("Tomorrow"),
                None,
            ];
        }
    };
    names.map(Some)
}

fn dated(seconds: f64, now: f64, zone: &Zone, language: Language) -> Result<String> {
    let moment = Moment::new(seconds, zone)?;
    let shown = |style| moment.pattern(&language.style(style).unwrap_or_default(), language);
    let text = shown("dateTime")?;
    let distance = moment.days - Moment::new(now, zone)?.days;
    let name = usize::try_from(distance + 2)
        .ok()
        .and_then(|at| near_days(language).get(at).copied().flatten());
    Ok(match name {
        Some(name) => text.replacen(&shown("medium")?, name, 1),
        None => text,
    })
}

impl LibraryHost for Formats {
    fn resolve(&self, name: &str, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()> {
        let values = call.values();
        let first = args.first().map(|&value| values.double(value));
        let seconds = || match first {
            None => Ok(clock()),
            Some(seconds) => seconds.ok_or(Error::InvalidReference),
        };
        let clock_language = || self.clock.map_or_else(super::refused, Ok);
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
                let language = clock_language()?;
                let pattern = language.style("time").unwrap_or_default();
                Moment::new(seconds()?, &self.local.clone()?)?.pattern(&pattern, language)?
            }
            "format.dateTime" => {
                dated(seconds()?, clock(), &self.local.clone()?, clock_language()?)?
            }
            "format.languageName" | "format.regionName" | "format.scriptName" => {
                let text = |at: usize| match args.get(at) {
                    Some(&Value::String(id)) => values.string(id).map(Some),
                    _ => Ok(None),
                };
                let kind = name.trim_start_matches("format.").trim_end_matches("Name");
                let code = text(0)?.ok_or(Error::InvalidReference)?;
                let Some(english) = text(1)?.map_or(self.english, English::named) else {
                    return Ok(());
                };
                let name = names::named(kind, code, english)?;
                return call.answer(name.map_or(Input::Null, Input::Text));
            }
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
            let shown = dated(now + days * 86_400.0, now, &Zone::Fixed(0), english.into()).unwrap();
            assert_eq!(shown, expected);
        }
    }

    #[test]
    fn library_clock_uses_supported_non_english_locales() {
        let german = Language::named("de_DE").unwrap();
        let russian = Language::named("ru_RU").unwrap();
        let now = 1_710_498_030.0;
        assert_eq!(
            dated(now, now, &Zone::Fixed(0), german).unwrap(),
            "Heute, 10:20"
        );
        assert_eq!(
            dated(now, now, &Zone::Fixed(0), russian).unwrap(),
            "Сегодня, 10:20"
        );
        assert_eq!(
            Moment::new(now, &Zone::Fixed(0))
                .unwrap()
                .pattern(&german.style("time").unwrap(), german)
                .unwrap(),
            "10:20"
        );
    }

    #[test]
    fn near_days_are_named_as_foundation_names_them() {
        let now = 1_710_498_030.0;
        let first = 1_710_460_800.0 + 34_200.0 - 2.0 * 86_400.0;
        for (name, expected) in [
            (
                "de_DE",
                [
                    "Vorgestern, 09:30",
                    "Gestern, 09:30",
                    "Heute, 09:30",
                    "Morgen, 09:30",
                    "Übermorgen, 09:30",
                    "18.03.2024, 09:30",
                ],
            ),
            (
                "es_ES",
                [
                    "Anteayer, 9:30",
                    "Ayer, 9:30",
                    "Hoy, 9:30",
                    "Mañana, 9:30",
                    "Pasado mañana, 9:30",
                    "18 mar 2024, 9:30",
                ],
            ),
            (
                "fr_FR",
                [
                    "Avant-hier à 09:30",
                    "Hier à 09:30",
                    "Aujourd’hui à 09:30",
                    "Demain à 09:30",
                    "Après-demain à 09:30",
                    "18 mars 2024 à 09:30",
                ],
            ),
            (
                "hu_HU",
                [
                    "Tegnapelőtt 9:30",
                    "Tegnap 9:30",
                    "Ma 9:30",
                    "Holnap 9:30",
                    "Holnapután 9:30",
                    "2024. márc. 18. 9:30",
                ],
            ),
            (
                "it_IT",
                [
                    "L'altro ieri, 09:30",
                    "Ieri, 09:30",
                    "Oggi, 09:30",
                    "Domani, 09:30",
                    "Dopodomani, 09:30",
                    "18 mar 2024, 09:30",
                ],
            ),
            (
                "ja_JP",
                [
                    "一昨日 9:30",
                    "昨日 9:30",
                    "今日 9:30",
                    "明日 9:30",
                    "明後日 9:30",
                    "2024/03/18 9:30",
                ],
            ),
            (
                "ko_KR",
                [
                    "그저께 오전 9:30",
                    "어제 오전 9:30",
                    "오늘 오전 9:30",
                    "내일 오전 9:30",
                    "모레 오전 9:30",
                    "2024. 3. 18. 오전 9:30",
                ],
            ),
            (
                "nl_NL",
                [
                    "Eergisteren, 09:30",
                    "Gisteren, 09:30",
                    "Vandaag, 09:30",
                    "Morgen, 09:30",
                    "Overmorgen, 09:30",
                    "18 mrt 2024, 09:30",
                ],
            ),
            (
                "pt_BR",
                [
                    "Anteontem, 09:30",
                    "Ontem, 09:30",
                    "Hoje, 09:30",
                    "Amanhã, 09:30",
                    "Depois de amanhã, 09:30",
                    "18 de mar. de 2024, 09:30",
                ],
            ),
            (
                "ru_RU",
                [
                    "Позавчера, 09:30",
                    "Вчера, 09:30",
                    "Сегодня, 09:30",
                    "Завтра, 09:30",
                    "Послезавтра, 09:30",
                    "18 марта 2024\u{202f}г., 09:30",
                ],
            ),
            (
                "sv_SE",
                [
                    "I förrgår 09:30",
                    "Igår 09:30",
                    "Idag 09:30",
                    "Imorgon 09:30",
                    "I övermorgon 09:30",
                    "18 mars 2024 09:30",
                ],
            ),
            (
                "uk_UA",
                [
                    "Позавчора, 09:30",
                    "Учора, 09:30",
                    "Сьогодні, 09:30",
                    "Завтра, 09:30",
                    "Післязавтра, 09:30",
                    "18 бер. 2024\u{202f}р., 09:30",
                ],
            ),
            (
                "zh_CN",
                [
                    "前天 09:30",
                    "昨天 09:30",
                    "今天 09:30",
                    "明天 09:30",
                    "后天 09:30",
                    "2024年3月18日 09:30",
                ],
            ),
            (
                "en_CA",
                [
                    "Mar 13, 2024 at 9:30\u{202f}AM",
                    "Yesterday at 9:30\u{202f}AM",
                    "Today at 9:30\u{202f}AM",
                    "Tomorrow at 9:30\u{202f}AM",
                    "Mar 17, 2024 at 9:30\u{202f}AM",
                    "Mar 18, 2024 at 9:30\u{202f}AM",
                ],
            ),
        ] {
            let language = Language::named(name).unwrap();
            for (day, expected) in expected.into_iter().enumerate() {
                let at = first + day as f64 * 86_400.0;
                assert_eq!(dated(at, now, &Zone::Fixed(0), language).unwrap(), expected);
            }
        }
    }
}
