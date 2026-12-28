#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum UnaryOp {
    Not,
    Neg,
}

macro_rules! builtins {
    ($($case:ident = $name:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum Builtin {
            $($case),*
        }

        impl Builtin {
            fn canonical(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$case),)*
                    _ => None,
                }
            }

            pub const ALL: &[Builtin] = &[$(Builtin::$case),*];

            pub fn name(self) -> &'static str {
                match self {
                    $(Builtin::$case => $name),*
                }
            }
        }
    };
}

builtins! {
    Count = "count",
    Str = "str",
    Upper = "upper",
    Lower = "lower",
    Min = "min",
    Max = "max",
    Abs = "abs",
    Round = "round",
    Floor = "floor",
    Ceil = "ceil",
    Fixed = "fixed",
    Contains = "contains",
    Join = "join",
    L10n = "l10n",
    Plural = "plural",
    Range = "range",
    First = "first",
    Last = "last",
    Sum = "sum",
    Sort = "sort",
    Reverse = "reverse",
    Slice = "slice",
    FilterEq = "filterEq",
    Keys = "keys",
    Trim = "trim",
    IsEmpty = "isEmpty",
    Hex = "hex",
    Compact = "compact",
    Utf16 = "utf16",
    Color = "color",
    Hsl = "hsl",
    Substring = "substring",
    PadStart = "padStart",
    PadEnd = "padEnd",
    Sin = "sin",
    Cos = "cos",
    Tan = "tan",
    Atan2 = "atan2",
    Pow = "pow",
    Sqrt = "sqrt",
    Random = "random",
    Unique = "unique",
    Zip = "zip",
    Chunk = "chunk",
    Split = "split",
    Replace = "replace",
    StartsWith = "startsWith",
    EndsWith = "endsWith",
    Format = "format",
    Clamp = "clamp",
    RegexMatches = "regexMatches",
    Sha256 = "sha256",
    Uuid = "uuid",
    Base64 = "base64",
    Base64Decode = "base64Decode",
    FormatNumber = "formatNumber",
    FormatCurrency = "formatCurrency",
    FormatDate = "formatDate",
    RelativeDate = "relativeDate",
    FormatFileSize = "formatFileSize",
    FormatDuration = "formatDuration",
    L10nPlural = "l10nPlural",
    JsonParse = "jsonParse",
    JsonEncode = "jsonEncode",
    JsonDecode = "jsonDecode",
    DateParse = "dateParse",
    DateFormat = "dateFormat",
    DateDayRange = "dateDayRange",
    MergeRecord = "mergeRecord",
    RegexExtract = "regexExtract",
    RegexFindAll = "regexFindAll",
    ParseInt = "parseInt",
    ParseDouble = "parseDouble",
    RemoveAt = "removeAt",
    IndexOf = "indexOf",
    Oklch = "oklch",
    OklchToRGB = "oklchToRGB",
    Log = "log",
    Darker = "darker",
    Lighter = "lighter",
    Mix = "mix",
    DateParts = "dateParts",
    ShortTime = "shortTime",
    Uses12HourClock = "uses12HourClock",
    DatePattern = "datePattern",
    FormatPercent = "formatPercent",
    CurrencyName = "currencyName",
    FormatUnits = "formatUnits",
    MixColors = "mixColors",
    BitAnd = "bitAnd",
    BitOr = "bitOr",
    BitXor = "bitXor",
    ShiftLeft = "shiftLeft",
    ShiftRight = "shiftRight",
    WrapMul = "wrapMul",
    Hash32 = "hash32",
    SplitWhitespace = "splitWhitespace",
    Codepoints = "codepoints",
    FromCodepoints = "fromCodepoints",
    EmojiStripSkinTone = "emojiStripSkinTone",
    EmojiWithSkinTone = "emojiWithSkinTone",
    EmojiNormalize = "emojiNormalize",
    FormatCompactNumber = "formatCompactNumber",
    FormatDatePattern = "formatDatePattern",
    TextRuns = "textRuns",
    Capitalize = "capitalize",
    SymbolAvailable = "symbolAvailable",
    ImageSize = "imageSize",
    PercentEncode = "percentEncode",
    PlaceDisc = "placeDisc",
    Luma = "luma",
    Entries = "entries",
    KeyLabel = "keyLabel",
    PxFloor = "#pxFloor",
    PxRound = "#pxRound",
    PxCeil = "#pxCeil",
    PxCount = "#pxCount",
    MoveAt = "#moveAt",
}

impl Builtin {
    pub fn named(name: &str) -> Option<Builtin> {
        let alias = match name {
            "entries" => return None,
            "$entries" => Builtin::Entries,
            "$mergeRecord" => Builtin::MergeRecord,
            "$removeAt" => Builtin::RemoveAt,
            "len" => Builtin::Count,
            "string" => Builtin::Str,
            "tr" => Builtin::L10n,
            "sorted" => Builtin::Sort,
            "reversed" => Builtin::Reverse,
            "where" => Builtin::FilterEq,
            "length" => Builtin::Utf16,
            "colour" => Builtin::Color,
            "hsla" => Builtin::Hsl,
            "substr" => Builtin::Substring,
            _ => return Self::canonical(name),
        };
        Some(alias)
    }

    pub fn waits_for_page(self, arguments: u8) -> bool {
        let zoned = arguments > 1 && matches!(self, Self::DateFormat | Self::DateDayRange);
        zoned || self.needs_environment()
    }

    pub fn needs_environment(self) -> bool {
        use Builtin::*;
        matches!(
            self,
            L10n | L10nPlural
                | FormatNumber
                | FormatCurrency
                | FormatDate
                | RelativeDate
                | FormatFileSize
                | FormatDuration
                | DateParts
                | ShortTime
                | Uses12HourClock
                | DatePattern
                | FormatPercent
                | CurrencyName
                | FormatUnits
                | FormatCompactNumber
                | FormatDatePattern
                | TextRuns
                | SymbolAvailable
                | ImageSize
                | PlaceDisc
                | KeyLabel
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum EachOp {
    Map,
    Filter,
    Sum,
    SortBy,
    Any,
    All,
    Count,
    Find,
    FindIndex,
    MinBy,
    MaxBy,
    Reduce,
    GroupBy,
}

impl EachOp {
    pub fn named(name: &str) -> Option<EachOp> {
        Some(match name {
            "map" => EachOp::Map,
            "filter" => EachOp::Filter,
            "sum" => EachOp::Sum,
            "sortBy" => EachOp::SortBy,
            "any" => EachOp::Any,
            "all" => EachOp::All,
            "count" | "len" => EachOp::Count,
            "first" | "find" => EachOp::Find,
            "findIndex" => EachOp::FindIndex,
            "minBy" => EachOp::MinBy,
            "maxBy" => EachOp::MaxBy,
            "reduce" => EachOp::Reduce,
            "groupBy" => EachOp::GroupBy,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            EachOp::Map => "map",
            EachOp::Filter => "filter",
            EachOp::Sum => "sum",
            EachOp::SortBy => "sortBy",
            EachOp::Any => "any",
            EachOp::All => "all",
            EachOp::Count => "count",
            EachOp::Find => "find",
            EachOp::FindIndex => "findIndex",
            EachOp::MinBy => "minBy",
            EachOp::MaxBy => "maxBy",
            EachOp::Reduce => "reduce",
            EachOp::GroupBy => "groupBy",
        }
    }

    pub fn frame(self) -> usize {
        if self == EachOp::Reduce { 3 } else { 2 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TimerKind {
    After,
    Every,
    Debounce,
    Throttle,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_aliases() {
        assert_eq!(Builtin::ALL.len(), 118);
        assert_eq!(Builtin::named("#pxFloor"), Some(Builtin::PxFloor));
        assert_eq!(Builtin::named("#moveAt"), Some(Builtin::MoveAt));
        assert_eq!(Builtin::named("len"), Some(Builtin::Count));
        assert_eq!(Builtin::named("indexOf"), Some(Builtin::IndexOf));
        assert_eq!(Builtin::named("map"), None);
        assert_eq!(EachOp::named("find"), Some(EachOp::Find));
        assert!(Builtin::ALL.iter().enumerate().all(|(i, b)| *b as usize == i));
    }
}

impl Builtin {
    pub(crate) fn wire_id(self) -> Option<u8> {
        if self as u8 >= Self::PxFloor as u8 {
            return None;
        }
        Some(self as u8)
    }

    pub fn check_count(self, name: &str, count: usize) -> Result<(), String> {
        let check = |ok: bool, message: &str| if ok { Ok(()) } else { Err(message.to_owned()) };
        use Builtin::*;
        match self {
            JsonParse | JsonEncode | DateParse | ParseInt | ParseDouble => {
                check(count == 1, &format!("{name} takes one argument"))?
            }
            DateFormat | DateDayRange => {
                check((1..=2).contains(&count), &format!("{name} takes a date and an optional time zone"))?
            }
            RegexExtract => check((2..=3).contains(&count), "regexExtract takes string, pattern and optional group")?,
            RegexFindAll => check(
                (2..=4).contains(&count),
                "regexFindAll takes string, pattern, optional limit and optional group",
            )?,
            MergeRecord => check((1..=16).contains(&count), "mergeRecord takes 1…16 records")?,
            IndexOf => check(
                (2..=3).contains(&count),
                "indexOf takes a text or a list, the part to find and an optional start index",
            )?,
            RemoveAt => check(count == 2, "removeAt takes a list and an index")?,
            Oklch => check(count == 1, "oklch takes an sRGB colour [r, g, b]")?,
            Luma => check(count == 1, "luma takes one colour: \"#rrggbb\" or [r, g, b]")?,
            OklchToRGB => check(
                (1..=3).contains(&count),
                "oklchToRGB takes an OKLCH colour [l, c, h], optional steps and an optional chroma factor",
            )?,
            Log => check((1..=2).contains(&count), "log takes a positive number and an optional base")?,
            Darker | Lighter => {
                check((1..=2).contains(&count), &format!("{name} takes a colour and an optional amount 0…1"))?
            }
            Mix => check((2..=3).contains(&count), "mix takes two colours and an optional amount 0…1 of the second")?,
            MixColors => check(
                count == 3 || count == 4,
                "mixColors takes two colours, a fraction from 0 to 1 and an optional space \"hsb\"",
            )?,
            TextRuns => check(
                (2..=3).contains(&count),
                "textRuns takes a string, a list of marks with UTF-16 offset and length, and an optional base span record",
            )?,
            BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | WrapMul | Hash32 => {
                check(count == 2, &format!("{name} takes two integers"))?
            }
            SplitWhitespace | Codepoints | FromCodepoints | EmojiStripSkinTone | EmojiNormalize | KeyLabel => {
                check(count == 1, &format!("{name} takes one argument"))?
            }
            EmojiWithSkinTone => check(count == 2, "emojiWithSkinTone takes an emoji and a skin tone modifier")?,
            DateParts => check((1..=2).contains(&count), "dateParts takes Unix seconds and an optional time zone")?,
            ShortTime => check((2..=3).contains(&count), "shortTime takes an hour, a minute and an optional locale")?,
            Uses12HourClock => check((0..=1).contains(&count), "uses12HourClock takes an optional locale")?,
            DatePattern => check((1..=2).contains(&count), "datePattern takes a date template and an optional locale")?,
            FormatDatePattern => check(
                (2..=5).contains(&count),
                "formatDatePattern takes Unix seconds, a date pattern, an optional locale, an optional time zone and an optional calendar (\"locale\" or \"current\")",
            )?,
            FormatPercent => check(
                (1..=3).contains(&count),
                "formatPercent takes a fraction, an optional maximum of fraction digits and an optional locale",
            )?,
            FormatCompactNumber => {
                check((1..=2).contains(&count), "formatCompactNumber takes an integer and an optional locale")?
            }
            CurrencyName => {
                check((1..=2).contains(&count), "currencyName takes a currency code and an optional locale")?
            }
            FormatUnits => check(
                (2..=6).contains(&count),
                "formatUnits takes an integer, its decimals, optional maximum and minimum fraction digits and optional decimal and grouping separators",
            )?,
            FormatDate => check(
                (1..=4).contains(&count),
                "formatDate takes Unix seconds, a style or date template, an optional locale and an optional time zone",
            )?,
            PercentEncode => check(
                (1..=2).contains(&count),
                "percentEncode takes a text and an optional set: \"path\", \"segment\", \"query\", \"fragment\", \"host\" or \"unreserved\"",
            )?,
            PlaceDisc => check(
                count == 1,
                "placeDisc takes one record: size, step, margin, rects, discs, mode and the fields of the mode",
            )?,
            Capitalize => check(count == 1, "capitalize takes one string")?,
            SymbolAvailable => check(count == 1, "symbolAvailable takes one SF Symbol name")?,
            ImageSize => check(count == 1, "imageSize takes one image name")?,
            Count | Str | Upper | Lower | Trim | IsEmpty | Utf16 | Keys | First | Last | Reverse | Unique | Abs
            | Round | Floor | Ceil | Hex | Compact | Sin | Cos | Tan | Sqrt | Sha256 | Uuid | Base64 | Base64Decode
            | FormatFileSize => check(count == 1, &format!("{name} takes one argument"))?,
            Contains | StartsWith | EndsWith | Split | RegexMatches | Zip | Chunk | Atan2 | Pow => {
                check(count == 2, &format!("{name} takes two arguments"))?
            }
            FormatCurrency => check((1..=2).contains(&count), "formatCurrency takes an amount and a currency code")?,
            RelativeDate => {
                check((1..=2).contains(&count), "relativeDate takes Unix seconds and reference Unix seconds")?
            }
            Clamp | Replace | FilterEq => check(count == 3, &format!("{name} takes three arguments"))?,
            Join | Sum | Sort | Range | Random | Fixed | FormatNumber | FormatDuration => {
                check((1..=2).contains(&count), &format!("{name} takes one or two arguments"))?
            }
            Slice | Substring | PadStart | PadEnd => {
                check((2..=3).contains(&count), &format!("{name} takes two or three arguments"))?
            }
            Hsl => check(
                (3..=4).contains(&count),
                &format!("{name} takes a hue, a saturation, a lightness and an optional alpha"),
            )?,
            MoveAt => check(count == 3, "move takes from: and to:")?,
            _ => {}
        }
        Ok(())
    }
}
