use super::{
    English,
    languages::{LANGUAGES, Names},
    numbers::{Decimal, NumberSeparators},
    refused,
    zones::{self, Zone},
};
use loom_runtime::{
    session::Input,
    values::{Error, Result},
};

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const EPOCH: f64 = 978_307_200.0;
const FIRST: i64 = -12_212_553_600;
const OLDEST: i64 = -62_135_769_600;
const GREGORIAN: i64 = -141_427;

#[derive(Clone, Copy)]
pub(super) enum Language {
    English(English),
    Other(&'static Names),
}

#[derive(Clone, Copy)]
pub(super) enum RelativeLanguage {
    English,
    Russian,
    German,
    French,
    Japanese,
}

impl RelativeLanguage {
    pub(super) fn named(language: Language) -> Option<Self> {
        match language {
            Language::English(_) => Some(Self::English),
            Language::Other(names) => match names.code {
                "ru" => Some(Self::Russian),
                "de" => Some(Self::German),
                "fr" => Some(Self::French),
                "ja" => Some(Self::Japanese),
                _ => None,
            },
        }
    }
}

impl From<English> for Language {
    fn from(english: English) -> Self {
        Self::English(english)
    }
}

impl Language {
    pub(super) fn named(name: &str) -> Option<Self> {
        English::named(name)
            .map(Self::English)
            .or_else(|| Names::named(name).map(Self::Other))
    }

    pub(super) fn code(self) -> &'static str {
        match self {
            Self::English(_) => "en",
            Self::Other(names) => names.code,
        }
    }

    pub(super) fn style(self, name: &str) -> Option<String> {
        match self {
            Self::English(english) => style(name, english),
            Self::Other(names) => names.style(name),
        }
    }

    pub(super) fn template(self, text: &str) -> Result<String> {
        match self {
            Self::English(english) => template(text, english),
            Self::Other(names)
                if text.contains('Y') && matches!(names.code, "fr" | "ko" | "sv" | "zh" | "en") =>
            {
                refused()
            }
            Self::Other(names) => names.template(
                &Fields::read(text, names.prefers_half_day())?,
                text.contains('L'),
            ),
        }
    }

    pub(super) fn short_time(self, hour: i64, minute: i64) -> Result<String> {
        let seconds = hour * 3_600 + minute * 60;
        let pattern = self.style("time").unwrap_or_default();
        Moment::new(seconds as f64, &Zone::Fixed(0))?.pattern(&pattern, self)
    }
}

impl Names {
    fn named(name: &str) -> Option<&'static Self> {
        let name = name
            .strip_suffix(".UTF-8")
            .or_else(|| name.strip_suffix(".utf8"))
            .unwrap_or(name);
        let (code, region) = name.split_once(['_', '-']).unwrap_or((name, ""));
        let script = |tag| code == "zh" && region.eq_ignore_ascii_case(tag);
        let region = if script("Hans") || script("Hans_CN") || script("Hans-CN") {
            "CN"
        } else if script("Hans_raw") || script("Hans-raw") {
            "Hans-raw"
        } else {
            region
        };
        LANGUAGES.iter().find(|names| {
            names.code == code && (region == names.region || name == code && code != "en")
        })
    }

    fn prefers_half_day(&self) -> bool {
        matches!((self.code, self.region), ("ko", "KR") | ("en", "CA"))
    }

    fn style(&self, name: &str) -> Option<String> {
        let (date, time) = parts(name)?;
        let day = match date {
            "short" => self.short,
            "medium" => self.medium,
            "long" => self.dates[2],
            "full" => self.weekday_dates[2][1],
            _ => "",
        };
        let clock = if self.prefers_half_day() {
            self.half[1]
        } else {
            self.clock
        };
        let clock = match time {
            "m" => clock.to_owned(),
            "s" => clock.replace("mm", "mm:ss"),
            _ => String::new(),
        };
        let between = match (date, time) {
            ("", _) | (_, "") => "",
            ("long" | "full", _) => self.between[2],
            ("medium", _) => self.between[1],
            _ => self.between[0],
        };
        Some(format!("{day}{between}{clock}"))
    }

    fn date(&self, fields: &Fields, alone: bool) -> Result<String> {
        let month = match fields.month {
            0 => None,
            1 => Some(0),
            3 | 4 => Some(fields.month - 2),
            _ => return refused(),
        };
        let weekday = match fields.weekday {
            0 => None,
            3 | 4 => Some(fields.weekday - 3),
            _ => return refused(),
        };
        let base = match (weekday, fields.year > 0, month, fields.day > 0) {
            (None, false, None, false) => return Ok(String::new()),
            (None, false, Some(month), false) => self.months[month],
            _ if alone || fields.month == 1 && fields.day == 2 => return refused(),
            (Some(weekday), false, None, false) if self.code == "fr" => ["EEE", "EEEE"][weekday],
            (Some(weekday), false, None, false) => ["ccc", "cccc"][weekday],
            (None, true, None, false) => self.year,
            (None, false, None, true) => self.day,
            (None, true, Some(month), false) => self.year_months[month],
            (None, false, Some(month), true) => self.month_days[month],
            (None, true, Some(month), true) => self.dates[month],
            (Some(weekday), false, None, true) => self.weekday_day[weekday],
            (Some(weekday), false, Some(month), true) => self.weekday_month_days[month][weekday],
            (Some(weekday), true, Some(month), true) => self.weekday_dates[month][weekday],
            _ => return refused(),
        };
        let mut made = base.to_owned();
        for (letter, width) in [('y', fields.year), ('d', fields.day)] {
            if width > 1 {
                made = made.replacen(letter, &letter.to_string().repeat(width), 1);
            }
        }
        Ok(made)
    }

    fn template(&self, fields: &Fields, alone: bool) -> Result<String> {
        let date = self.date(fields, alone)?;
        let time = match (fields.hour > 0, fields.minute > 0, fields.second > 0) {
            _ if fields.marker > 0 => return refused(),
            (true, false, true) => return refused(),
            (true, false, false) if fields.half && fields.hour == 3 => {
                self.half[0].replace('a', "aaaa")
            }
            (true, false, false) if fields.half => self.half[0].to_owned(),
            (true, false, false) => self.hour.to_owned(),
            (true, true, true) if self.code == "ko" && !fields.half => {
                match (fields.hour, fields.minute, fields.second) {
                    (1, 1, _) | (1, _, 1) | (_, 1, 1) => "H시 m분 s초".to_owned(),
                    _ => "HH:mm:ss".to_owned(),
                }
            }
            (true, true, second) => {
                let clock = if fields.half {
                    self.half[1]
                } else {
                    self.clock
                };
                clock.replace("mm", if second { "mm:ss" } else { "mm" })
            }
            _ => fields.minutes().to_owned(),
        };
        let between = match (date.is_empty() || time.is_empty(), fields.month) {
            (true, _) => "",
            _ if fields.weekday > 0 && (fields.year, fields.month, fields.day) == (0, 0, 0) => {
                return refused();
            }
            (_, 4) => self.between[2],
            (_, 3) => self.between[1],
            _ => self.between[0],
        };
        Ok(format!("{date}{between}{time}"))
    }

    fn word(&self, letter: char, width: usize, moment: &Moment) -> Result<Option<&'static str>> {
        let words = if matches!(letter, 'L' | 'c') {
            &self.alone
        } else {
            &self.words
        };
        let month = |names: &'static str| names.split(' ').nth(moment.month as usize - 1);
        let weekday = |names: &'static str| names.split(' ').nth(moment.weekday as usize);
        Ok(match (letter, width) {
            ('G', 1..=3) => Some(self.era),
            ('M' | 'L', 3) => month(words.short_months),
            ('M' | 'L', 4) => month(words.months),
            ('E', 1..=3) | ('e' | 'c', 3) => weekday(words.short_days),
            ('E' | 'e' | 'c', 4) => weekday(words.days),
            ('a', 1..=4) if width < 4 || self.prefers_half_day() => {
                Some(self.markers[usize::from(moment.second >= 43_200)])
            }
            ('B', 1) if self.code == "zh" => Some(match moment.second / 3600 {
                0..=4 => "凌晨",
                5..=7 => "早上",
                8..=11 => "上午",
                12 => "中午",
                13..=18 => "下午",
                _ => "晚上",
            }),
            ('G' | 'a' | 'E', _) | ('M' | 'L' | 'e' | 'c' | 'Q' | 'q', 3..) => return refused(),
            _ => None,
        })
    }
}

pub(super) struct Moment {
    pub(super) days: i64,
    year: i64,
    month: i64,
    day: i64,
    ordinal: i64,
    weekday: i64,
    second: i64,
    millis: i64,
    offset: i64,
}

pub(super) fn whole(seconds: f64) -> i64 {
    ((seconds - EPOCH).floor() + EPOCH) as i64
}

pub(super) fn checked(local: i64) -> Result<i64> {
    since(local, FIRST)
}

fn since(local: i64, first: i64) -> Result<i64> {
    if local < first {
        return Err(Error::Unsupported("Foundation historical calendar"));
    }
    Ok(local)
}

fn date(day: i64) -> (i64, i64, i64) {
    if day < GREGORIAN {
        zones::julian(day)
    } else {
        zones::civil(day)
    }
}

pub(super) fn day(year: i64, month: i64, day: i64) -> Result<Option<i64>> {
    let named = (year, month, day);
    let at = if named < (1582, 10, 15) {
        zones::julian_days(year, month, day)
    } else {
        zones::days(year, month, day)
    };
    since(at * 86_400, OLDEST)?;
    Ok((date(at) == named).then_some(at))
}

impl Moment {
    pub(super) fn new(seconds: f64, zone: &Zone) -> Result<Self> {
        let millis = (seconds * 1000.0 + 0.5).floor() as i64;
        let at = millis.div_euclid(1000);
        let offset = zone.offset(at);
        let local = since(at + offset, OLDEST)?;
        let days = local.div_euclid(86_400);
        let (year, month, day) = date(days);
        let old = year - 1;
        let start = if year > 1582 {
            zones::days(year, 1, 1)
        } else {
            old * 365 + old / 4 - 719_164
        };
        Ok(Self {
            days,
            year,
            month,
            day,
            ordinal: days - start + 1,
            weekday: (days + 4).rem_euclid(7),
            second: local.rem_euclid(86_400),
            millis: millis.rem_euclid(1000),
            offset,
        })
    }

    pub(super) fn parts(&self) -> [(&'static str, Input<'static>); 8] {
        [
            ("year", self.year),
            ("month", self.month),
            ("day", self.day),
            ("hour", self.second / 3_600),
            ("minute", self.second / 60 % 60),
            ("second", self.second % 60),
            ("weekday", self.weekday + 1),
            ("tzOffset", self.offset),
        ]
        .map(|(name, number)| (name, Input::Int(number)))
    }

    fn shift(&self, width: usize) -> String {
        let seconds = self.offset.abs();
        let (hours, minutes, seconds) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
        let sign = if self.offset < 0 { '-' } else { '+' };
        let colon = if width % 2 == 1 { ":" } else { "" };
        let mut text = format!("{sign}{hours:02}");
        if width > 1 || minutes > 0 {
            text.push_str(&format!(
                "{}{minutes:02}",
                if width > 1 { colon } else { "" }
            ));
        }
        if width > 3 && seconds > 0 {
            text.push_str(&format!("{colon}{seconds:02}"));
        }
        text
    }

    fn field(&self, letter: char, width: usize, language: Language) -> Result<String> {
        let (english, first) = match language {
            Language::English(english) => (english, i64::from(english.day_first())),
            Language::Other(names) => {
                if let Some(word) = names.word(letter, width, self)? {
                    return Ok(word.to_owned());
                }
                (English::World, names.first_day)
            }
        };
        let hour = self.second / 3_600;
        let month = MONTHS[self.month as usize - 1];
        let weekday = DAYS[self.weekday as usize];
        let number = |n: i64| Ok(format!("{n:0width$}"));
        let text = match (letter, width) {
            ('G', 1..=3) => "AD",
            ('G', 4) => "Anno Domini",
            ('G', 5) => "A",
            ('y', 2) => return number(self.year % 100),
            ('y' | 'u', _) => return number(self.year),
            ('Q' | 'q', 1 | 2) => return number((self.month + 2) / 3),
            ('Q' | 'q', 3) => return Ok(format!("Q{}", (self.month + 2) / 3)),
            ('M' | 'L', 1 | 2) => return number(self.month),
            ('M' | 'L', 3) => &month[..3],
            ('M' | 'L', 4) => month,
            ('M' | 'L', 5) => &month[..1],
            ('d', _) => return number(self.day),
            ('D', _) => return number(self.ordinal),
            ('e' | 'c', 1 | 2) => return number((self.weekday + 7 - first) % 7 + 1),
            ('E', 1..=3) | ('e' | 'c', 3) => &weekday[..3],
            ('E' | 'e' | 'c', 4) => weekday,
            ('E' | 'e' | 'c', 5) => &weekday[..1],
            ('E' | 'e' | 'c', 6) => &weekday[..2],
            ('a', 1..=5) => match (width, english, hour < 12) {
                (5, _, true) => "a",
                (5, _, false) => "p",
                (_, English::British, true) => "am",
                (_, English::British, false) => "pm",
                (_, _, true) => "AM",
                (_, _, false) => "PM",
            },
            ('h', _) => return number((hour + 11) % 12 + 1),
            ('H', _) => return number(hour),
            ('K', _) => return number(hour % 12),
            ('k', _) => return number(if hour == 0 { 24 } else { hour }),
            ('m', _) => return number(self.second / 60 % 60),
            ('s', _) => return number(self.second % 60),
            ('S', _) => return Ok(format!("{:0<width$.width$}", format!("{:03}", self.millis))),
            ('X', 1..=5) | ('Z', 5) if self.offset == 0 => "Z",
            ('X' | 'x', 1..=5) => return Ok(self.shift(width)),
            ('Z', 1..=3) => return Ok(self.shift(4)),
            ('Z', 5) => return Ok(self.shift(5)),
            _ => return refused(),
        };
        Ok(text.to_owned())
    }

    pub(super) fn pattern(&self, pattern: &str, language: impl Into<Language>) -> Result<String> {
        let language = language.into();
        let mut made = String::new();
        let mut quoted = false;
        let mut rest = pattern.chars().peekable();
        while let Some(c) = rest.next() {
            if c == '\'' {
                if rest.next_if_eq(&'\'').is_some() {
                    made.push(c);
                } else {
                    quoted = !quoted;
                }
            } else if quoted || !c.is_ascii_alphabetic() {
                made.push(c);
            } else {
                let mut width = 1;
                while rest.next_if_eq(&c).is_some() {
                    width += 1;
                }
                made.push_str(&self.field(c, width, language)?);
            }
        }
        Ok(made)
    }

    pub(super) fn iso(&self, fraction: bool) -> String {
        let (hour, minute, second) = (self.second / 3_600, self.second / 60 % 60, self.second % 60);
        let mut made = format!(
            "{:04}-{:02}-{:02}T{hour:02}:{minute:02}:{second:02}",
            self.year, self.month, self.day
        );
        if fraction {
            made.push_str(&format!(".{:03}", self.millis));
        }
        if self.offset == 0 {
            made.push('Z');
        } else {
            made.push_str(&self.shift(5));
        }
        made
    }
}

fn parts(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "short" => ("short", ""),
        "medium" => ("medium", ""),
        "long" => ("long", ""),
        "full" => ("full", ""),
        "time" => ("", "m"),
        "dateTime" => ("medium", "m"),
        "shortDateTime" => ("short", "m"),
        "longDateTime" => ("long", "m"),
        "mediumDateTime" | "dateTimeSeconds" => ("medium", "s"),
        _ => return None,
    })
}

fn style(name: &str, english: English) -> Option<String> {
    let (date, time) = parts(name)?;
    let day = match (date, english.day_first()) {
        ("short", false) => "M/d/yy",
        ("medium", false) => "MMM d, y",
        ("long", false) => "MMMM d, y",
        ("full", false) => "EEEE, MMMM d, y",
        ("short", true) => "dd/MM/y",
        ("medium", true) => "d MMM y",
        ("long", true) => "d MMMM y",
        ("full", true) => "EEEE, d MMMM y",
        _ => "",
    };
    let clock = match (time, english.half_day()) {
        ("m", true) => "h:mm\u{202f}a",
        ("s", true) => "h:mm:ss\u{202f}a",
        ("m", false) => "HH:mm",
        ("s", false) => "HH:mm:ss",
        _ => "",
    };
    let between = match (date, time) {
        ("", _) | (_, "") => "",
        ("short", _) => ", ",
        _ => " 'at' ",
    };
    Some(format!("{day}{between}{clock}"))
}

#[derive(Default)]
struct Fields {
    year: usize,
    month: usize,
    day: usize,
    weekday: usize,
    hour: usize,
    half: bool,
    minute: usize,
    second: usize,
    marker: usize,
}

impl Fields {
    fn read(template: &str, half_day: bool) -> Result<Self> {
        let mut fields = Self::default();
        let mut rest = template.chars().peekable();
        while let Some(c) = rest.next() {
            if !c.is_ascii_alphabetic() {
                continue;
            }
            let mut width = 1;
            while rest.next_if_eq(&c).is_some() {
                width += 1;
            }
            let (slot, width) = match (c, width) {
                ('y' | 'Y', 1..=5) => (&mut fields.year, width),
                ('M' | 'L', 1..=5) => (&mut fields.month, width),
                ('d', 1 | 2) => (&mut fields.day, width),
                ('E', 1..=3) => (&mut fields.weekday, 3),
                ('E', 4..=6) => (&mut fields.weekday, width),
                ('h' | 'H' | 'j', 1 | 2) => {
                    fields.half = c == 'h' || c == 'j' && half_day;
                    (
                        &mut fields.hour,
                        if c == 'j' && width == 2 { 3 } else { width },
                    )
                }
                ('m', 1 | 2) => (&mut fields.minute, width),
                ('s', 1 | 2) => (&mut fields.second, width),
                ('a', 1) => (&mut fields.marker, 1),
                _ => return refused(),
            };
            if *slot != 0 {
                return refused();
            }
            *slot = width;
        }
        Ok(fields)
    }

    fn date(&self, english: English) -> Result<String> {
        let year = "y".repeat(self.year);
        let month = "M".repeat(self.month);
        let day = "d".repeat(self.day);
        let weekday = "E".repeat(self.weekday);
        let named = self.month > 2;
        let first = english.day_first();
        let body = match (self.year, self.month, self.day) {
            (0, 0, 0) => return Ok(weekday.replace('E', "c")),
            (0, 0, _) if self.weekday > 0 => return Ok(format!("{weekday} {day}")),
            (0, 0, _) => day,
            _ if self.day == 0 && self.weekday > 0 => return refused(),
            (_, 0, 0) => year,
            (_, 0, _) => return refused(),
            (0, _, 0) => month.replace('M', "L"),
            (_, _, 0) if named => format!("{month} {year}"),
            (_, _, 0) if first => format!("MM/{year}"),
            (_, _, 0) => format!("{month}/{year}"),
            (0, _, _) if named && first => format!("{day} {month}"),
            (0, _, _) if named => format!("{month} {day}"),
            _ if named && first => format!("{day} {month} {year}"),
            _ if named => format!("{month} {day}, {year}"),
            _ if first && self.weekday == 0 && self.month != self.day => return refused(),
            (0, _, _) if first => "dd/MM".to_owned(),
            (0, _, _) => format!("{month}/{day}"),
            _ if first => format!("dd/MM/{year}"),
            _ => format!("{month}/{day}/{year}"),
        };
        let comma = if english == English::British && self.year == 0 {
            " "
        } else {
            ", "
        };
        Ok(match self.weekday {
            0 => body,
            _ => format!("{weekday}{comma}{body}"),
        })
    }

    fn minutes(&self) -> &'static str {
        match (self.minute, self.second) {
            (0, 0) => "",
            (_, 0) => "m",
            (0, _) => "s",
            _ => "mm:ss",
        }
    }

    fn time(&self) -> Result<String> {
        let hour = if self.half { "h" } else { "HH" };
        let marker = if self.half { "\u{202f}a" } else { "" };
        Ok(match (self.hour, self.minute, self.second) {
            (0, 0, 0) => "a".repeat(self.marker),
            (0, ..) if self.marker > 0 => return refused(),
            (0, ..) => self.minutes().to_owned(),
            (3, 0, 0) if self.half => format!("{hour}\u{202f}aaaa"),
            (_, 0, 0) => format!("{hour}{marker}"),
            (_, 0, _) => return refused(),
            (_, _, 0) => format!("{hour}:mm{marker}"),
            _ => format!("{hour}:mm:ss{marker}"),
        })
    }
}

fn template(template: &str, english: English) -> Result<String> {
    let fields = Fields::read(template, english.half_day())?;
    let mut date = fields.date(english)?;
    let time = fields.time()?;
    let between = if date.is_empty() || time.is_empty() {
        ""
    } else if (fields.year, fields.month, fields.day) == (0, 0, 0)
        && fields.hour > 0
        && fields.minute > 0
    {
        date = date.replace('c', "E");
        " "
    } else if matches!(fields.month, 3 | 4) {
        " 'at' "
    } else {
        ", "
    };
    Ok(format!("{date}{between}{time}"))
}

pub(super) fn relative(
    seconds: f64,
    reference: f64,
    zone: &Zone,
    language: RelativeLanguage,
    separators: NumberSeparators,
) -> Result<String> {
    let (to, from) = (whole(seconds), whole(reference));
    let span = seconds - reference;
    let forward = span >= 0.0;
    let local = checked(from + zone.offset(from))?;
    let target = checked(to + zone.offset(to))?;
    let clock = local.rem_euclid(86_400);
    let start = local.div_euclid(86_400);
    let end = target.div_euclid(86_400);
    let (year, month, day) = zones::civil(start);
    let direction = if forward { 1 } else { -1 };
    let fraction = reference - from as f64;
    let reached = |day: i64| {
        let at = zone.instant(day * 86_400 + clock) as f64 + fraction;
        if forward {
            at <= seconds
        } else {
            at >= seconds
        }
    };
    let months = |count: i64| {
        let index = year * 12 + month - 1 + direction * count;
        let (year, month) = (index.div_euclid(12), index.rem_euclid(12) + 1);
        zones::days(year, month, day.min(zones::length(year, month)))
    };
    let (last_year, last_month, _) = zones::civil(end);
    let apart = ((last_year - year) * 12 + last_month - month).abs();
    let count = (apart.saturating_sub(1)..=apart)
        .rev()
        .find(|&count| count >= 0 && reached(months(count)))
        .unwrap_or(0);
    let apart = (end - start).abs();
    let days = (apart.saturating_sub(1)..=apart)
        .rev()
        .find(|&count| count >= 0 && reached(start + direction * count))
        .unwrap_or(0);
    let left = span.abs() as i64;
    let (count, unit) = [
        (count / 12, "year"),
        (count, "month"),
        (days / 7, "week"),
        (days, "day"),
        (left / 3_600, "hour"),
        (left / 60, "minute"),
    ]
    .into_iter()
    .find(|&(count, _)| count > 0)
    .unwrap_or((left, "second"));
    let number = Decimal::from(count).write_separated(0, 0, "", "", separators);
    let text = match language {
        RelativeLanguage::English => {
            let unit = match (unit, count == 1) {
                ("year", true) => "year",
                ("year", false) => "years",
                ("month", true) => "month",
                ("month", false) => "months",
                ("week", true) => "week",
                ("week", false) => "weeks",
                ("day", true) => "day",
                ("day", false) => "days",
                ("hour", true) => "hour",
                ("hour", false) => "hours",
                ("minute", true) => "minute",
                ("minute", false) => "minutes",
                ("second", true) => "second",
                ("second", false) => "seconds",
                _ => unreachable!(),
            };
            format!("{number} {unit}")
        }
        RelativeLanguage::Russian => {
            let form = |singular, few, many| {
                let last = count % 100;
                if (11..=14).contains(&last) {
                    many
                } else {
                    match count % 10 {
                        1 => singular,
                        2..=4 => few,
                        _ => many,
                    }
                }
            };
            let unit = match unit {
                "year" => form("год", "года", "лет"),
                "month" => form("месяц", "месяца", "месяцев"),
                "week" => form("неделю", "недели", "недель"),
                "day" => form("день", "дня", "дней"),
                "hour" => form("час", "часа", "часов"),
                "minute" => form("минуту", "минуты", "минут"),
                "second" => form("секунду", "секунды", "секунд"),
                _ => unreachable!(),
            };
            format!("{number} {unit}")
        }
        RelativeLanguage::German => {
            let unit = match unit {
                "year" => if count == 1 { "Jahr" } else { "Jahren" },
                "month" => if count == 1 { "Monat" } else { "Monaten" },
                "week" => if count == 1 { "Woche" } else { "Wochen" },
                "day" => if count == 1 { "Tag" } else { "Tagen" },
                "hour" => if count == 1 { "Stunde" } else { "Stunden" },
                "minute" => if count == 1 { "Minute" } else { "Minuten" },
                "second" => if count == 1 { "Sekunde" } else { "Sekunden" },
                _ => unreachable!(),
            };
            format!("{number} {unit}")
        }
        RelativeLanguage::French => {
            let unit = match unit {
                "year" => if count == 1 { "an" } else { "ans" },
                "month" => "mois",
                "week" => if count == 1 { "semaine" } else { "semaines" },
                "day" => if count == 1 { "jour" } else { "jours" },
                "hour" => if count == 1 { "heure" } else { "heures" },
                "minute" => if count == 1 { "minute" } else { "minutes" },
                "second" => if count <= 1 { "seconde" } else { "secondes" },
                _ => unreachable!(),
            };
            format!("{number} {unit}")
        }
        RelativeLanguage::Japanese => {
            let unit = match unit {
                "year" => "年",
                "month" => "か月",
                "week" => "週間",
                "day" => "日",
                "hour" => "時間",
                "minute" => "分",
                "second" => "秒",
                _ => unreachable!(),
            };
            format!("{number} {unit}")
        }
    };
    Ok(match language {
        RelativeLanguage::Russian if forward || count == 0 => format!("через {text}"),
        RelativeLanguage::Russian => format!("{text} назад"),
        RelativeLanguage::German if forward || count == 0 => format!("in {text}"),
        RelativeLanguage::German => format!("vor {text}"),
        RelativeLanguage::French if forward || count == 0 => format!("dans {text}"),
        RelativeLanguage::French => format!("il y a {text}"),
        RelativeLanguage::Japanese if forward || count == 0 => format!("{text}後"),
        RelativeLanguage::Japanese => format!("{text}前"),
        RelativeLanguage::English if forward || count == 0 => format!("in {text}"),
        RelativeLanguage::English => format!("{text} ago"),
    })
}

#[cfg(test)]
mod tests {
    use super::{Language, Moment, Zone};

    #[test]
    fn region_and_script_fallbacks_do_not_change_unrelated_locales() {
        for name in [
            "fr_CA",
            "zh-Hant",
            "zh-Hans-TW",
            "zh-hans-experimental",
            "sv_FI",
            "ko_KP",
            "en_AU",
            "en.UTF-8",
        ] {
            assert!(Language::named(name).is_none(), "{name}");
        }
        for name in ["fr", "zh_Hans_CN", "ko-KR", "sv_SE.utf8", "en-CA"] {
            assert!(
                Language::named(name).unwrap().template("YYYY").is_err(),
                "{name}"
            );
        }
    }

    #[test]
    fn chinese_periods_change_at_the_local_hour() {
        let language = Language::named("zh_CN").unwrap();
        for (hour, before, after) in [
            (0, "晚上", "凌晨"),
            (5, "凌晨", "早上"),
            (8, "早上", "上午"),
            (12, "上午", "中午"),
            (13, "中午", "下午"),
            (19, "下午", "晚上"),
        ] {
            for (second, expected) in [(hour * 3600 - 1, before), (hour * 3600, after)] {
                let moment = Moment::new(second as f64, &Zone::Fixed(0)).unwrap();
                assert_eq!(moment.pattern("B", language).unwrap(), expected);
            }
        }
    }

    #[test]
    fn dates_in_the_languages_of_telegram_are_those_of_foundation() {
        for line in include_str!("../../../proof/dates.txt")
            .lines()
            .chain(include_str!("../../../proof/dates-macos.txt").lines())
        {
            let mut parts = line.split('\t');
            let mut next = || parts.next().unwrap();
            let language = Language::named(next()).unwrap();
            let (seconds, asked, expected) = (next(), next(), next());
            let pattern = language
                .style(asked)
                .map_or_else(|| language.template(asked), Ok)
                .unwrap_or_else(|_| panic!("{line}"));
            let made = match seconds.parse() {
                Ok(seconds) => Moment::new(seconds, &Zone::Fixed(0))
                    .unwrap()
                    .pattern(&pattern, language)
                    .unwrap(),
                Err(_) => pattern,
            };
            assert_eq!(made, expected, "{line}");
        }
    }
}
