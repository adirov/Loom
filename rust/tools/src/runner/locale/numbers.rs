use super::{English, russian_locale};

const SYMBOLS: [(&str, &str); 21] = [
    ("AUD", "A$"),
    ("BRL", "R$"),
    ("CAD", "CA$"),
    ("CNY", "CN¥"),
    ("EUR", "€"),
    ("GBP", "£"),
    ("HKD", "HK$"),
    ("ILS", "₪"),
    ("INR", "₹"),
    ("KRW", "₩"),
    ("MXN", "MX$"),
    ("NZD", "NZ$"),
    ("PHP", "₱"),
    ("TWD", "NT$"),
    ("VND", "₫"),
    ("XAF", "FCFA\u{a0}"),
    ("XCD", "EC$"),
    ("XCG", "Cg.\u{a0}"),
    ("XOF", "F\u{202f}CFA\u{a0}"),
    ("XPF", "CFPF\u{a0}"),
    ("XXX", "¤"),
];

fn currency_digits(code: &str) -> i32 {
    match code {
        "ADP" | "AFN" | "ALL" | "BIF" | "BYR" | "CLP" | "COP" | "DJF" | "ESP" | "GNF" | "IDR"
        | "IQD" | "IRR" | "ISK" | "ITL" | "JPY" | "KMF" | "KPW" | "KRW" | "LAK" | "LBP" | "LUF"
        | "MGA" | "MGF" | "MMK" | "MRO" | "PKR" | "PYG" | "RSD" | "RWF" | "SLL" | "SOS" | "STD"
        | "SYP" | "TMM" | "TRL" | "UGX" | "UYI" | "VND" | "VUV" | "XAF" | "XOF" | "XPF" | "YER"
        | "ZMK" | "ZWD" => 0,
        "BHD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND" => 3,
        "CLF" | "UYW" => 4,
        _ => 2,
    }
}

#[derive(Clone, Copy)]
pub(super) struct NumberSeparators {
    pub(super) decimal: &'static str,
    pub(super) grouping: &'static str,
    min_grouped_digits: i32,
    percent_suffix: &'static str,
}

impl NumberSeparators {
    const ENGLISH: Self = Self {
        decimal: ".",
        grouping: ",",
        min_grouped_digits: 4,
        percent_suffix: "%",
    };
    const DOT_GROUPING: Self = Self {
        decimal: ",",
        grouping: ".",
        min_grouped_digits: 4,
        percent_suffix: "%",
    };
    const DOT_GROUPING_FROM_FIVE: Self = Self {
        min_grouped_digits: 5,
        ..Self::DOT_GROUPING
    };
    const NONBREAKING_SPACE_GROUPING: Self = Self {
        decimal: ",",
        grouping: "\u{a0}",
        min_grouped_digits: 4,
        percent_suffix: "%",
    };
    const NARROW_NONBREAKING_SPACE_GROUPING: Self = Self {
        decimal: ",",
        grouping: "\u{202f}",
        min_grouped_digits: 4,
        percent_suffix: "%",
    };

    const fn with_percent_suffix(self, percent_suffix: &'static str) -> Self {
        Self {
            percent_suffix,
            ..self
        }
    }

    pub(super) fn named(name: &str) -> Option<Self> {
        let identifier = name
            .strip_suffix(".UTF-8")
            .or_else(|| name.strip_suffix(".utf8"))
            .unwrap_or(name);
        match identifier {
            "de" | "de_DE" | "de-DE" => Some(Self::DOT_GROUPING.with_percent_suffix("\u{a0}%")),
            "nl" | "nl_NL" | "nl-NL" | "pt" | "pt_BR" | "pt-BR" => Some(Self::DOT_GROUPING),
            "es" | "es_ES" | "es-ES" => {
                Some(Self::DOT_GROUPING_FROM_FIVE.with_percent_suffix("\u{a0}%"))
            }
            "it" | "it_IT" | "it-IT" => Some(Self::DOT_GROUPING_FROM_FIVE),
            "fr" | "fr_FR" | "fr-FR" | "fr_CA" | "fr-CA" => {
                Some(Self::NARROW_NONBREAKING_SPACE_GROUPING.with_percent_suffix("\u{a0}%"))
            }
            "hu" | "hu_HU" | "hu-HU" => Some(Self::NONBREAKING_SPACE_GROUPING),
            "ja" | "ja_JP" | "ja-JP" | "ko" | "ko_KR" | "ko-KR"
            | "zh" | "zh_CN" | "zh-CN" | "zh_Hans" | "zh-Hans" | "zh_Hans_CN"
            | "zh-Hans-CN" => Some(Self::ENGLISH),
            "uk" | "uk_UA" | "uk-UA" => Some(Self::NONBREAKING_SPACE_GROUPING),
            _ if russian_locale(name) => Some(Self::NONBREAKING_SPACE_GROUPING.with_percent_suffix("\u{a0}%")),
            _ => English::named(name).map(|_| Self::ENGLISH),
        }
    }

    pub(super) fn percent_suffix(self) -> &'static str {
        self.percent_suffix
    }
}

pub(super) struct Decimal {
    negative: bool,
    digits: Vec<u8>,
    point: i32,
}

impl From<i64> for Decimal {
    fn from(value: i64) -> Self {
        let digits = value.unsigned_abs().to_string().into_bytes();
        Self {
            negative: value < 0,
            point: digits.len() as i32,
            digits,
        }
    }
}

impl From<f64> for Decimal {
    fn from(value: f64) -> Self {
        let mut text = format!("{:e}", value.abs());
        loom_numbers::even_tie(value, &mut text);
        let (digits, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        Self {
            negative: value.is_sign_negative(),
            digits: digits.bytes().filter(u8::is_ascii_digit).collect(),
            point: exponent.parse::<i32>().unwrap_or(0) + 1,
        }
    }
}

impl Decimal {
    fn round(&mut self, places: i32) {
        let keep = self.point + places;
        if keep >= self.digits.len() as i32 {
            return;
        }
        if keep < 0 {
            self.digits.clear();
            return;
        }
        let keep = keep as usize;
        let dropped = self.digits.split_off(keep);
        let rest = dropped[1..].iter().any(|&d| d != b'0');
        let odd = self.digits.last().is_some_and(|d| d % 2 == 1);
        if dropped[0] < b'5' || dropped[0] == b'5' && !rest && !odd {
            return;
        }
        for digit in self.digits.iter_mut().rev() {
            if *digit < b'9' {
                *digit += 1;
                return;
            }
            *digit = b'0';
        }
        self.digits.insert(0, b'1');
        self.point += 1;
    }

    fn at(&self, index: i32) -> char {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.digits.get(index))
            .map_or('0', |&digit| char::from(digit))
    }

    pub(super) fn write(self, least: i32, most: i32, before: &str, after: &str) -> String {
        self.write_separated(least, most, before, after, NumberSeparators::ENGLISH)
    }

    pub(super) fn write_separated(
        mut self,
        least: i32,
        most: i32,
        before: &str,
        after: &str,
        separators: NumberSeparators,
    ) -> String {
        self.round(most);
        let first = self.digits.iter().take_while(|&&d| d == b'0').count() as i32;
        let whole = (self.point - first).max(1);
        let grouping = if whole >= separators.min_grouped_digits {
            separators.grouping
        } else {
            ""
        };
        let mut text = String::from(if self.negative { "-" } else { "" });
        text.push_str(before);
        for left in (0..whole).rev() {
            text.push(self.at(self.point - 1 - left));
            if left > 0 && left % 3 == 0 {
                text.push_str(grouping);
            }
        }
        let mut shown = most;
        while shown > least && self.at(self.point + shown - 1) == '0' {
            shown -= 1;
        }
        if shown > 0 {
            text.push_str(separators.decimal);
            text.extend((0..shown).map(|i| self.at(self.point + i)));
        }
        text.push_str(after);
        text
    }

    pub(super) fn currency(self, code: &str, english: English) -> String {
        let digits = currency_digits(code);
        let named = SYMBOLS.iter().find(|(name, _)| *name == code);
        let symbol = match (code, english) {
            ("USD", English::American) => "$".to_owned(),
            ("USD", _) => "US$".to_owned(),
            ("JPY", English::American) => "¥".to_owned(),
            ("JPY", _) => "JP¥".to_owned(),
            _ => named.map_or_else(
                || format!("{code}\u{a0}"),
                |(_, symbol)| (*symbol).to_owned(),
            ),
        };
        self.write(digits, digits, &symbol, "")
    }
}

pub(super) fn scaled(bytes: f64) -> (f64, usize) {
    let powers = [1.0, 1e3, 1e6, 1e9, 1e12, 1e15];
    let mut index = if bytes < 1.0 {
        0
    } else {
        (bytes.log10() / 3.0).min(5.0) as usize
    };
    if index < 5 && (bytes / powers[index] * 10.0).round_ties_even() >= 10_000.0 {
        index += 1;
    }
    (bytes / powers[index], index)
}

#[derive(Clone, Copy)]
pub(super) enum FileSize {
    English,
    Russian,
    German,
    French,
    CanadianFrench,
    Japanese,
    Hungarian,
    Korean,
    Chinese,
}

impl FileSize {
    pub(super) fn named(name: &str) -> Option<Self> {
        let identifier = name
            .strip_suffix(".UTF-8")
            .or_else(|| name.strip_suffix(".utf8"))
            .unwrap_or(name);
        match identifier {
            "ru" | "ru_RU" | "ru-RU" => Some(Self::Russian),
            "de" | "de_DE" | "de-DE" => Some(Self::German),
            "fr" | "fr_FR" | "fr-FR" => Some(Self::French),
            "fr_CA" | "fr-CA" => Some(Self::CanadianFrench),
            "ja" | "ja_JP" | "ja-JP" => Some(Self::Japanese),
            "hu" | "hu_HU" | "hu-HU" => Some(Self::Hungarian),
            "ko" | "ko_KR" | "ko-KR" => Some(Self::Korean),
            "zh" | "zh_CN" | "zh-CN" | "zh_Hans" | "zh-Hans" | "zh_Hans_CN"
            | "zh-Hans-CN" => Some(Self::Chinese),
            _ => English::named(identifier).map(|_| Self::English),
        }
    }

    fn separators(self) -> NumberSeparators {
        match self {
            Self::Russian | Self::Hungarian | Self::CanadianFrench => {
                NumberSeparators::NONBREAKING_SPACE_GROUPING
            }
            Self::German => NumberSeparators::DOT_GROUPING,
            Self::French => NumberSeparators::NARROW_NONBREAKING_SPACE_GROUPING,
            Self::English | Self::Japanese | Self::Korean | Self::Chinese => NumberSeparators::ENGLISH,
        }
    }

    fn unit(self, exponent: usize, count: f64) -> &'static str {
        if exponent == 0 {
            let tenths = (count * 10.0).round_ties_even() as u32;
            let whole = tenths / 10;
            return match self {
                Self::Russian if !tenths.is_multiple_of(10) => "байта",
                Self::Russian if (12..=14).contains(&(whole % 100)) => "байт",
                Self::Russian if (2..=4).contains(&(whole % 10)) => "байта",
                Self::Russian => "байт",
                Self::French | Self::CanadianFrench if whole < 2 => "octet",
                Self::French | Self::CanadianFrench => "octets",
                Self::German => "Byte",
                Self::Japanese => "バイト",
                Self::Hungarian => "bájt",
                Self::Korean => "바이트",
                Self::Chinese => "字节",
                Self::English if tenths == 10 => "byte",
                Self::English => "bytes",
            };
        }
        match self {
            Self::Russian => ["кБ", "МБ", "ГБ", "ТБ", "ПБ"][exponent.min(5) - 1],
            Self::French | Self::CanadianFrench => {
                ["ko", "Mo", "Go", "To", "Po"][exponent.min(5) - 1]
            }
            _ => ["kB", "MB", "GB", "TB", "PB"][exponent.min(5) - 1],
        }
    }
}

pub(super) fn file_size(count: f64, exponent: usize, locale: FileSize) -> String {
    let number = Decimal::from(count).write_separated(0, 1, "", "", locale.separators());
    let separator = match (locale, exponent) {
        (FileSize::French, 0) | (FileSize::CanadianFrench, _) => "\u{a0}",
        (FileSize::French, _) => "\u{202f}",
        (FileSize::German, 0) if number == "1" => "\u{a0}",
        (FileSize::German, 3) => "\u{a0}",
        (FileSize::Japanese | FileSize::Chinese, 0) | (FileSize::Korean, _) => "",
        _ => " ",
    };
    format!("{number}{separator}{}", locale.unit(exponent, count))
}

pub(super) fn plural(count: i64, unit: &str) -> String {
    let number = Decimal::from(count).write(0, 0, "", "");
    format!("{number} {unit}{}", if count == 1 { "" } else { "s" })
}

pub(super) fn short_duration(seconds: f64, locale: FullDuration) -> String {
    let total = seconds as i64;
    let mut rest = total;
    let mut smallest = 1;
    let mut shown = 0;
    for length in [86_400, 3_600, 60, 1] {
        if rest >= length && shown < 2 {
            smallest = length;
            shown += 1;
        }
        rest %= length;
    }
    let mut rest = (total + smallest / 2) / smallest * smallest;
    let mut parts = Vec::new();
    for (length, unit) in [
        (86_400, locale.short_day()),
        (3_600, locale.short_hour()),
        (60, locale.short_minute()),
        (1, locale.short_second()),
    ] {
        if rest >= length || length == 1 && parts.is_empty() {
            parts.push(Decimal::from(rest / length).write(0, 0, "", unit));
        }
        rest %= length;
    }
    locale.join_short(parts)
}

#[derive(Clone, Copy)]
pub(super) enum FullDuration {
    English,
    Russian,
    Spanish,
    German,
    French,
    Japanese,
    Korean,
    Chinese,
    Hungarian,
    Italian,
    Portuguese,
    Dutch,
    Ukrainian,
}

impl FullDuration {
    pub(super) fn named(name: &str) -> Option<Self> {
        let identifier = name
            .strip_suffix(".UTF-8")
            .or_else(|| name.strip_suffix(".utf8"))
            .unwrap_or(name);
        if NumberSeparators::named(identifier).is_none() && English::named(identifier).is_none() {
            return None;
        }
        let code = identifier.split(['_', '-']).next().unwrap_or(identifier);
        match code {
            "ru" => Some(Self::Russian),
            "es" => Some(Self::Spanish),
            "de" => Some(Self::German),
            "fr" => Some(Self::French),
            "ja" => Some(Self::Japanese),
            "ko" => Some(Self::Korean),
            "zh" => Some(Self::Chinese),
            "hu" => Some(Self::Hungarian),
            "it" => Some(Self::Italian),
            "pt" => Some(Self::Portuguese),
            "nl" => Some(Self::Dutch),
            "uk" => Some(Self::Ukrainian),
            _ => English::named(identifier).map(|_| Self::English),
        }
    }

    pub(super) fn write(self, seconds: i64) -> String {
        let mut rest = seconds;
        let mut parts = Vec::new();
        for (length, unit) in [(3_600, 0), (60, 1), (1, 2)] {
            if rest >= length || length == 1 && parts.is_empty() {
                let count = rest / length;
                parts.push(self.full_part(count, unit));
            }
            rest %= length;
        }
        self.join_full(parts)
    }

    fn full_part(self, count: i64, unit: usize) -> String {
        let number = Decimal::from(count).write(0, 0, "", "");
        match self {
            Self::English => plural(count, ["hour", "minute", "second"][unit]),
            Self::Russian => {
                let names = [
                    ["час", "часа", "часов"],
                    ["минута", "минуты", "минут"],
                    ["секунда", "секунды", "секунд"],
                ];
                let form = match (count % 100, count % 10) {
                    (11..=14, _) => 2,
                    (_, 1) => 0,
                    (_, 2..=4) => 1,
                    _ => 2,
                };
                let number = Decimal::from(count).write_separated(
                    0,
                    0,
                    "",
                    "",
                    NumberSeparators::NONBREAKING_SPACE_GROUPING,
                );
                format!("{number} {}", names[unit][form])
            }
            Self::Spanish => {
                let names = ["hora", "minuto", "segundo"];
                format!("{number} {}{}", names[unit], if count == 1 { "" } else { "s" })
            }
            Self::German => {
                let names = [
                    ["Stunde", "Stunden"],
                    ["Minute", "Minuten"],
                    ["Sekunde", "Sekunden"],
                ];
                format!("{number} {}", names[unit][usize::from(count != 1)])
            }
            Self::French => {
                let names = [
                    ["\u{a0}heure", "\u{a0}heures"],
                    [" minute", " minutes"],
                    ["\u{a0}seconde", "\u{a0}secondes"],
                ];
                format!("{number}{}", names[unit][usize::from(count != 1)])
            }
            Self::Japanese => format!("{number} {}", ["時間", "分", "秒"][unit]),
            Self::Korean => format!("{number}{}", ["시간", "분", "초"][unit]),
            Self::Chinese => format!("{number}{}", ["小时", "分钟", "秒钟"][unit]),
            Self::Hungarian => format!("{number} {}", ["óra", "perc", "másodperc"][unit]),
            Self::Italian => {
                let names = [
                    ["ora", "ore"],
                    ["minuto", "minuti"],
                    ["secondo", "secondi"],
                ];
                format!("{number} {}", names[unit][usize::from(count != 1)])
            }
            Self::Portuguese => {
                let names = ["hora", "minuto", "segundo"];
                format!("{number} {}{}", names[unit], if count == 1 { "" } else { "s" })
            }
            Self::Dutch => {
                let names = ["uur", "minuut", "seconde"];
                let plural = ["uur", "minuten", "seconden"];
                format!("{number} {}", if count == 1 { names[unit] } else { plural[unit] })
            }
            Self::Ukrainian => {
                let names = [
                    ["година", "години", "годин"],
                    ["хвилина", "хвилини", "хвилин"],
                    ["секунда", "секунди", "секунд"],
                ];
                let form = match (count % 100, count % 10) {
                    (11..=14, _) => 2,
                    (_, 1) => 0,
                    (_, 2..=4) => 1,
                    _ => 2,
                };
                let number = Decimal::from(count).write_separated(
                    0,
                    0,
                    "",
                    "",
                    NumberSeparators::NONBREAKING_SPACE_GROUPING,
                );
                format!("{number} {}", names[unit][form])
            }
        }
    }

    fn join_full(self, parts: Vec<String>) -> String {
        let conjunction = match self {
            Self::Spanish => Some(" y "),
            Self::German => Some(" und "),
            Self::French => Some(" et "),
            Self::Hungarian => Some(" és "),
            Self::Italian | Self::Portuguese => Some(" e "),
            Self::Dutch => Some(" en "),
            _ => None,
        };
        match self {
            Self::Russian if parts.len() == 2 => parts.join(" "),
            Self::German if parts.len() == 2 => parts.join(", "),
            Self::Japanese | Self::Korean => parts.join(" "),
            Self::Chinese => parts.concat(),
            Self::Ukrainian if parts.len() == 2 => parts.join(" і "),
            _ => match conjunction {
                Some(conjunction) if parts.len() == 2 => parts.join(conjunction),
                Some(conjunction) if parts.len() > 2 => {
                    format!("{}{}{}", parts[..parts.len() - 1].join(", "), conjunction, parts.last().unwrap())
                }
                _ => parts.join(", "),
            },
        }
    }

    fn short_day(self) -> &'static str {
        match self {
            Self::Russian => " д",
            Self::German => " Tg.",
            Self::French => "\u{202f}j",
            Self::Spanish => " d",
            Self::Japanese => " 日",
            Self::Korean => "일",
            Self::Chinese => "天",
            Self::Hungarian => " n",
            Self::English => "d",
            Self::Italian | Self::Portuguese => "d",
            Self::Dutch => " dag",
            Self::Ukrainian => " д",
        }
    }

    fn short_hour(self) -> &'static str {
        match self {
            Self::Russian => " ч",
            Self::German => " Std.",
            Self::French => "\u{202f}h",
            Self::Spanish => " h",
            Self::Japanese => " 時間",
            Self::Korean => "시간",
            Self::Chinese => "小时",
            Self::Hungarian => " ó",
            Self::English => "h",
            Self::Italian | Self::Portuguese => "h",
            Self::Dutch => " uur",
            Self::Ukrainian => " год",
        }
    }

    fn short_minute(self) -> &'static str {
        match self {
            Self::Russian => " мин",
            Self::German => " Min.",
            Self::French => "\u{202f}min",
            Self::Spanish => " min",
            Self::Japanese => " 分",
            Self::Korean => "분",
            Self::Chinese => "分钟",
            Self::Hungarian => " p",
            Self::English => "m",
            Self::Italian | Self::Portuguese => " min",
            Self::Dutch => " min",
            Self::Ukrainian => " хв",
        }
    }

    fn short_second(self) -> &'static str {
        match self {
            Self::Russian => " с",
            Self::German => " Sek.",
            Self::French => "\u{202f}s",
            Self::Spanish => " s",
            Self::Japanese => " 秒",
            Self::Korean => "초",
            Self::Chinese => "秒",
            Self::Hungarian => " mp",
            Self::English => "s",
            Self::Italian | Self::Portuguese => " s",
            Self::Dutch => " sec",
            Self::Ukrainian => " с",
        }
    }

    fn join_short(self, parts: Vec<String>) -> String {
        match self {
            Self::French => parts.join(" et "),
            Self::Spanish => parts.join(" y "),
            Self::German => parts.join(", "),
            Self::Hungarian => parts.join(" és "),
            Self::Italian | Self::Portuguese => parts.join(" e "),
            Self::Dutch => parts.join(", "),
            Self::Korean => parts.join(" "),
            Self::Chinese => parts.concat(),
            Self::Ukrainian => parts.join(" і "),
            _ => parts.join(" "),
        }
    }
}
