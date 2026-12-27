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
}
