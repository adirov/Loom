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
}

impl NumberSeparators {
    const ENGLISH: Self = Self {
        decimal: ".",
        grouping: ",",
        min_grouped_digits: 4,
    };
    const DOT_GROUPING: Self = Self {
        decimal: ",",
        grouping: ".",
        min_grouped_digits: 4,
    };
    const DOT_GROUPING_FROM_FIVE: Self = Self {
        min_grouped_digits: 5,
        ..Self::DOT_GROUPING
    };
    const NONBREAKING_SPACE_GROUPING: Self = Self {
        decimal: ",",
        grouping: "\u{a0}",
        min_grouped_digits: 4,
    };

    pub(super) fn named(name: &str) -> Option<Self> {
        let identifier = name
            .strip_suffix(".UTF-8")
            .or_else(|| name.strip_suffix(".utf8"))
            .unwrap_or(name);
        match identifier {
            "de" | "de_DE" | "de-DE" | "nl" | "nl_NL" | "nl-NL" | "pt" | "pt_BR" | "pt-BR" => {
                Some(Self::DOT_GROUPING)
            }
            "es" | "es_ES" | "es-ES" | "it" | "it_IT" | "it-IT" => {
                Some(Self::DOT_GROUPING_FROM_FIVE)
            }
            "uk" | "uk_UA" | "uk-UA" => Some(Self::NONBREAKING_SPACE_GROUPING),
            _ if russian_locale(name) => Some(Self::NONBREAKING_SPACE_GROUPING),
            _ => English::named(name).map(|_| Self::ENGLISH),
        }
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

pub(super) fn file_size(count: f64, exponent: usize) -> String {
    let number = Decimal::from(count).write(0, 1, "", "");
    let unit = match exponent {
        0 if count.round() == 0.0 || count.round() > 1.0 => "bytes",
        0 => "byte",
        _ => ["kB", "MB", "GB", "TB", "PB"][exponent.min(5) - 1],
    };
    format!("{number} {unit}")
}

pub(super) fn plural(count: i64, unit: &str) -> String {
    let number = Decimal::from(count).write(0, 0, "", "");
    format!("{number} {unit}{}", if count == 1 { "" } else { "s" })
}

pub(super) fn short_duration(seconds: f64) -> String {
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
    for (length, unit) in [(86_400, "d"), (3_600, "h"), (60, "m"), (1, "s")] {
        if rest >= length || length == 1 && parts.is_empty() {
            parts.push(Decimal::from(rest / length).write(0, 0, "", unit));
        }
        rest %= length;
    }
    parts.join(" ")
}

#[derive(Clone, Copy)]
pub(super) enum FullDuration {
    English,
    Russian,
}

impl FullDuration {
    pub(super) fn named(name: &str) -> Option<Self> {
        if russian_locale(name) {
            Some(Self::Russian)
        } else {
            English::named(name).map(|_| Self::English)
        }
    }

    pub(super) fn write(self, seconds: i64) -> String {
        let mut rest = seconds;
        let mut parts = Vec::new();
        for (length, english, russian) in [
            (3_600, "hour", ["час", "часа", "часов"]),
            (60, "minute", ["минута", "минуты", "минут"]),
            (1, "second", ["секунда", "секунды", "секунд"]),
        ] {
            if rest >= length || length == 1 && parts.is_empty() {
                let count = rest / length;
                parts.push(match self {
                    Self::English => plural(count, english),
                    Self::Russian => {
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
                        format!("{number} {}", russian[form])
                    }
                });
            }
            rest %= length;
        }
        parts.join(match (self, parts.len()) {
            (Self::Russian, 2) => " ",
            _ => ", ",
        })
    }
}
