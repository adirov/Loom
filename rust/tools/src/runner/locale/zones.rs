use super::bundle;
use loom_runtime::values::{Error, Result};
use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, OnceLock},
};

#[derive(Clone, Debug)]
pub(super) enum Zone {
    Fixed(i64),
    Rules(Arc<Rules>),
}

#[derive(Debug)]
pub(super) struct Rules {
    changes: Vec<(i64, i64)>,
    first: i64,
    last: Option<(i64, Yearly)>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Yearly {
    pub(super) standard: i64,
    pub(super) summer: Option<(i64, Switch, Switch)>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Switch {
    pub(super) day: Day,
    pub(super) seconds: i64,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Day {
    Common(i64),
    Ordinal(i64),
    Date { month: i64, day: i64 },
    From { month: i64, day: i64, weekday: i64 },
    Until { month: i64, day: i64, weekday: i64 },
}

pub(super) fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month > 2 { year } else { year - 1 };
    let shifted = (month + 9) % 12;
    let era = year.div_euclid(400);
    let inside = year.rem_euclid(400);
    era * 146_097 + inside * 365 + inside / 4 - inside / 100 + (shifted * 153 + 2) / 5 + day
        - 719_469
}

pub(super) fn julian_days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month > 2 { year } else { year - 1 };
    let shifted = (month + 9) % 12;
    year * 365 + year.div_euclid(4) + (shifted * 153 + 2) / 5 + day - 719_471
}

pub(super) fn civil(day: i64) -> (i64, i64, i64) {
    let shifted = day + 719_468;
    let era = shifted.div_euclid(146_097);
    let inside = shifted.rem_euclid(146_097);
    let year = (inside - inside / 1_460 + inside / 36_524 - inside / 146_096) / 365;
    date(
        era * 400 + year,
        inside - (365 * year + year / 4 - year / 100),
    )
}

pub(super) fn julian(day: i64) -> (i64, i64, i64) {
    let shifted = day + 719_470;
    let year = (4 * shifted + 3).div_euclid(1_461);
    date(year, shifted - (1_461 * year).div_euclid(4))
}

fn date(year: i64, ordinal: i64) -> (i64, i64, i64) {
    let month = (5 * ordinal + 2) / 153;
    let date = ordinal - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + i64::from(month <= 2), month, date)
}

pub(super) fn length(year: i64, month: i64) -> i64 {
    match month {
        2 => days(year, 3, 1) - days(year, 2, 1),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl Switch {
    fn local(self, year: i64) -> i64 {
        let start = days(year, 1, 1);
        let day = match self.day {
            Day::Common(n) => {
                let leap = days(year, 3, 1) - start == 60;
                start + n - 1 + i64::from(leap && n > 59)
            }
            Day::Ordinal(n) => start + n,
            Day::Date { month, day } => days(year, month, day),
            Day::From {
                month,
                day,
                weekday,
            } => {
                let first = days(year, month, day);
                first + (weekday - first - 4).rem_euclid(7)
            }
            Day::Until {
                month,
                day,
                weekday,
            } => {
                let last = days(year, month, day.min(length(year, month)));
                last - (last + 4 - weekday).rem_euclid(7)
            }
        };
        day * 86_400 + self.seconds
    }
}

impl Yearly {
    fn offset(self, at: i64) -> i64 {
        let Some((summer, start, end)) = self.summer else {
            return self.standard;
        };
        let year = civil((at + self.standard).div_euclid(86_400)).0;
        let start = start.local(year) - self.standard;
        let end = end.local(year) - summer;
        let inside = if start < end {
            (start..end).contains(&at)
        } else {
            !(end..start).contains(&at)
        };
        if inside { summer } else { self.standard }
    }

    fn parse(text: &str) -> Option<Self> {
        let mut rest = text;
        name(&mut rest)?;
        let standard = -clock(&mut rest)?;
        if rest.is_empty() {
            return Some(Self {
                standard,
                summer: None,
            });
        }
        name(&mut rest)?;
        let summer = if rest.starts_with(',') {
            standard + 3_600
        } else {
            -clock(&mut rest)?
        };
        let mut rules = rest.strip_prefix(',')?.split(',');
        let start = switch(rules.next()?)?;
        let end = switch(rules.next()?)?;
        rules.next().is_none().then_some(Self {
            standard,
            summer: Some((summer, start, end)),
        })
    }
}

fn take<'a>(rest: &mut &'a str, wanted: impl Fn(char) -> bool) -> &'a str {
    let end = rest.find(|c| !wanted(c)).unwrap_or(rest.len());
    let (taken, left) = rest.split_at(end);
    *rest = left;
    taken
}

fn name(rest: &mut &str) -> Option<()> {
    if let Some(quoted) = rest.strip_prefix('<') {
        *rest = quoted.split_once('>')?.1;
        return Some(());
    }
    (take(rest, |c| c.is_ascii_alphabetic()).len() >= 3).then_some(())
}

fn clock(rest: &mut &str) -> Option<i64> {
    let sign = if let Some(left) = rest.strip_prefix('-') {
        *rest = left;
        -1
    } else {
        *rest = rest.strip_prefix('+').unwrap_or(rest);
        1
    };
    let text = take(rest, |c| c.is_ascii_digit() || c == ':');
    let mut total = 0;
    let mut scale = 3_600;
    for part in text.split(':') {
        total += part.parse::<i64>().ok()? * scale;
        scale /= 60;
    }
    Some(sign * total)
}

fn switch(text: &str) -> Option<Switch> {
    let (day, seconds) = match text.split_once('/') {
        Some((day, mut time)) => (day, clock(&mut time).filter(|_| time.is_empty())?),
        None => (text, 7_200),
    };
    let day = if let Some(rule) = day.strip_prefix('M') {
        let mut parts = rule.split('.').map(|part| part.parse::<i64>().ok());
        let month = parts.next()??;
        let week = parts.next()??;
        let weekday = parts.next()??;
        if !(1..=12).contains(&month) || !(1..=5).contains(&week) || !(0..=6).contains(&weekday) {
            return None;
        }
        match week {
            5 => Day::Until {
                month,
                day: 31,
                weekday,
            },
            _ => Day::From {
                month,
                day: week * 7 - 6,
                weekday,
            },
        }
    } else if let Some(n) = day.strip_prefix('J') {
        Day::Common(n.parse().ok()?)
    } else {
        Day::Ordinal(day.parse().ok()?)
    };
    Some(Switch { day, seconds })
}

fn big_endian(bytes: &[u8]) -> i64 {
    let start = if bytes.first().is_some_and(|&b| b >= 128) {
        -1
    } else {
        0
    };
    bytes.iter().fold(start, |n, &b| n << 8 | i64::from(b))
}

impl Rules {
    pub(super) fn new(changes: Vec<(i64, i64)>, first: i64, last: Option<(i64, Yearly)>) -> Self {
        let last = last.map(|(year, yearly)| (days(year, 1, 1) * 86_400, yearly));
        Self {
            changes,
            first,
            last,
        }
    }

    pub(super) fn read(file: &[u8]) -> Option<Self> {
        let counts = |at: usize| -> Option<[usize; 6]> {
            let header = file.get(at..at + 44)?;
            if &header[..4] != b"TZif" || header[4] < b'2' {
                return None;
            }
            Some(std::array::from_fn(|i| {
                big_endian(&header[20 + i * 4..24 + i * 4]) as usize
            }))
        };
        let [utc, standard, leaps, changes, types, letters] = counts(0)?;
        let second = 44 + changes * 5 + types * 6 + letters + leaps * 8 + standard + utc;
        let [utc, standard, leaps, changes, types, letters] = counts(second)?;
        let times = second + 44;
        let kinds = times + changes * 8;
        let offsets = kinds + changes;
        let end = offsets + types * 6 + letters + leaps * 12 + standard + utc;
        let offset = |kind: usize| -> Option<i64> {
            let at = offsets + kind * 6;
            (kind < types).then_some(big_endian(file.get(at..at + 4)?))
        };
        let changes = file
            .get(times..kinds)?
            .chunks_exact(8)
            .zip(file.get(kinds..offsets)?)
            .map(|(time, &kind)| Some((big_endian(time), offset(usize::from(kind))?)))
            .collect::<Option<Vec<_>>>()?;
        let footer = std::str::from_utf8(file.get(end..)?).ok()?.trim();
        Some(Self {
            changes,
            first: offset(0)?,
            last: if footer.is_empty() {
                None
            } else {
                Some((i64::MIN, Yearly::parse(footer)?))
            },
        })
    }

    #[cfg(any(windows, test))]
    fn standard(&self) -> i64 {
        let latest = self.changes.last().map_or(self.first, |change| change.1);
        self.last.map_or(latest, |(_, yearly)| yearly.standard)
    }

    pub(super) fn offset(&self, at: i64) -> i64 {
        let after = self.changes.partition_point(|&(time, _)| time <= at);
        match self.last {
            Some((start, yearly)) if after == self.changes.len() && at >= start => {
                yearly.offset(at)
            }
            _ if after == 0 => self.first,
            _ => self.changes[after - 1].1,
        }
    }
}

fn fixed(name: &str) -> Option<Option<i64>> {
    if matches!(name, "UTC" | "GMT" | "Etc/UTC" | "Etc/GMT") {
        return Some(Some(0));
    }
    let shift = name
        .strip_prefix("GMT")
        .or_else(|| name.strip_prefix("UTC"))?;
    let offset = shift.strip_prefix(['+', '-'])?;
    if !offset.bytes().all(|b| b.is_ascii_digit() || b == b':') {
        return Some(None);
    }
    let (hours, minutes) = match offset.split_once(':') {
        Some(parts) => parts,
        None if offset.len() == 4 => offset.split_at(2),
        None => (offset, "00"),
    };
    if !(1..=2).contains(&hours.len()) || minutes.len() != 2 {
        return Some(None);
    }
    let (Ok(hours), Ok(minutes)) = (hours.parse::<i64>(), minutes.parse::<i64>()) else {
        return Some(None);
    };
    let seconds = hours * 3_600 + minutes * 60;
    let sign = if shift.starts_with('-') { -1 } else { 1 };
    Some((minutes < 60 && seconds < 54_000).then_some(sign * seconds))
}

fn unlisted_posix_fixed_offset(setting: &str) -> bool {
    let mut offset = setting;
    setting != "GMT0"
        && name(&mut offset).is_some()
        && offset
            .parse::<i8>()
            .is_ok_and(|hours| (-24..=24).contains(&hours))
}

fn system_zone_name(name: &str) -> &str {
    match name {
        "ADT" | "AST" => "America/Halifax",
        "AKDT" | "AKST" => "America/Juneau",
        "ART" => "America/Argentina/Buenos_Aires",
        "BDT" => "Asia/Dhaka",
        "BRST" | "BRT" => "America/Sao_Paulo",
        "BST" => "Europe/London",
        "CAT" => "Africa/Harare",
        "CDT" | "CST" => "America/Chicago",
        "CEST" | "CET" => "Europe/Paris",
        "CLST" | "CLT" => "America/Santiago",
        "COT" => "America/Bogota",
        "EAT" => "Africa/Addis_Ababa",
        "EDT" | "EST" => "America/New_York",
        "EEST" | "EET" => "Europe/Athens",
        "GST" => "Asia/Dubai",
        "HKT" => "Asia/Hong_Kong",
        "HST" => "Pacific/Honolulu",
        "ICT" => "Asia/Bangkok",
        "IRST" => "Asia/Tehran",
        "IST" => "Asia/Kolkata",
        "JST" => "Asia/Tokyo",
        "KST" => "Asia/Seoul",
        "MDT" => "America/Denver",
        "MSD" | "MSK" => "Europe/Moscow",
        "MST" => "America/Phoenix",
        "NDT" | "NST" => "America/St_Johns",
        "NZDT" | "NZST" => "Pacific/Auckland",
        "PDT" | "PST" => "America/Los_Angeles",
        "PET" => "America/Lima",
        "PHT" => "Asia/Manila",
        "PKT" => "Asia/Karachi",
        "SGT" => "Asia/Singapore",
        "TRT" => "Europe/Istanbul",
        "WAT" => "Africa/Lagos",
        "WEST" | "WET" => "Europe/Lisbon",
        "WIT" => "Asia/Jakarta",
        _ => name,
    }
}

fn folder() -> PathBuf {
    env::var_os("TZDIR")
        .filter(|path| !path.is_empty())
        .map_or_else(|| "/usr/share/zoneinfo".into(), PathBuf::from)
}

#[cfg(windows)]
fn icu(file: &str) -> Option<PathBuf> {
    let directory = crate::windows_system_directory()?;
    Some(directory.parent()?.join("Globalization").join("ICU").join(file))
}

#[cfg(not(windows))]
fn computer() -> Option<Zone> {
    let rules = Rules::read(&fs::read("/etc/localtime").ok()?)?;
    Some(Zone::Rules(Arc::new(rules)))
}

#[cfg(windows)]
fn computer() -> Option<Zone> {
    use std::{os::windows::process::CommandExt, process::Command};

    let answer = Command::new(crate::windows_system_directory()?.join("tzutil.exe"))
        .creation_flags(0x0800_0000)
        .arg("/g")
        .output()
        .ok()?;
    if !answer.status.success() {
        return None;
    }
    let names = fs::read(icu("windowsZones.res")?).ok()?;
    set_in_windows(std::str::from_utf8(&answer.stdout).ok()?.trim(), |name| {
        Zone::named(&bundle::usual_name(&names, name)?).ok()?
    })
}

#[cfg(any(windows, test))]
fn set_in_windows(setting: &str, zone: impl Fn(&str) -> Option<Zone>) -> Option<Zone> {
    match setting.strip_suffix("_dstoff") {
        Some(name) => zone(name).map(|zone| match zone {
            Zone::Rules(rules) => Zone::Fixed(rules.standard()),
            fixed => fixed,
        }),
        None => zone(setting),
    }
}

fn find(name: &str, folder: &Path, windows: Option<PathBuf>) -> Result<Option<Zone>> {
    if let Some(offset) = fixed(name) {
        return Ok(offset.map(Zone::Fixed));
    }
    let listed = !name.starts_with('/')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-/_".contains(&b))
        && !name.starts_with("posix/")
        && !name.starts_with("right/")
        && !matches!(name, "posixrules" | "localtime");
    if !listed {
        return Ok(None);
    }
    if let Ok(file) = fs::read(folder.join(name)) {
        return Ok(Rules::read(&file).map(|rules| Zone::Rules(Arc::new(rules))));
    }
    let mut complete = folder.join("Etc").is_dir();
    if !complete
        && let Some(file) = windows.and_then(|path| fs::read(path).ok())
        && let Some(found) = bundle::read(&file, name)
    {
        if let Some(rules) = found {
            return Ok(Some(Zone::Rules(Arc::new(rules))));
        }
        complete = true;
    }
    if complete && name.contains('/') && !name.starts_with("SystemV/") {
        return Ok(None);
    }
    Err(Error::Unsupported("time zone without a file"))
}

impl Zone {
    pub(super) fn named(name: &str) -> Result<Option<Self>> {
        static KNOWN: OnceLock<Mutex<HashMap<String, Result<Option<Zone>>>>> = OnceLock::new();
        let mut known = KNOWN
            .get_or_init(Mutex::default)
            .lock()
            .map_err(|_| Error::InvalidReference)?;
        if let Some(zone) = known.get(name) {
            return zone.clone();
        }
        #[cfg(windows)]
        let file = icu("zoneinfo64.res");
        #[cfg(not(windows))]
        let file = None;
        let zone = find(name, &folder(), file);
        known.insert(name.to_owned(), zone.clone());
        zone
    }

    pub(super) fn chosen(variables: &[&str]) -> Result<Self> {
        for &variable in variables {
            if let Ok(name) = env::var(variable)
                && !name.is_empty()
            {
                let region = system_zone_name(&name);
                if variable == "TZ"
                    && region != name.as_str()
                    && let Ok(Some(zone)) = Self::named(region)
                {
                    return Ok(zone);
                }
                match Self::named(&name) {
                    Ok(Some(zone)) => return Ok(zone),
                    Ok(None) => {}
                    Err(Error::Unsupported(_))
                        if variable == "TZFILE"
                            || (variable == "TZ" && unlisted_posix_fixed_offset(&name)) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        static COMPUTER: LazyLock<Option<Zone>> = LazyLock::new(computer);
        Ok(COMPUTER.clone().unwrap_or(Self::Fixed(0)))
    }

    pub(super) fn offset(&self, at: i64) -> i64 {
        match self {
            Self::Fixed(offset) => *offset,
            Self::Rules(rules) => rules.offset(at),
        }
    }

    pub(super) fn instant(&self, local: i64) -> i64 {
        let before = self.offset(local - 86_400);
        let after = self.offset(local + 86_400);
        let early = local - before.max(after);
        let late = local - before.min(after);
        if early + self.offset(early) == local {
            early
        } else {
            late
        }
    }

    pub(super) fn day(&self, at: i64) -> (i64, i64) {
        let day = (at + self.offset(at)).div_euclid(86_400);
        (self.midnight(day), self.midnight(day + 1))
    }

    pub(super) fn midnight(&self, day: i64) -> i64 {
        let local = day * 86_400;
        let before = self.offset(local - 86_400);
        let after = self.offset(local + 86_400);
        let early = local - before.max(after);
        if early + self.offset(early) >= local {
            early
        } else {
            local - before.min(after)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(version: u8, wide: bool, changes: &[(i64, u8)], offsets: &[i32]) -> Vec<u8> {
        let mut out = b"TZif".to_vec();
        out.push(version);
        out.extend([0; 15]);
        for count in [0, 0, 0, changes.len(), offsets.len(), 4] {
            out.extend((count as u32).to_be_bytes());
        }
        for (time, _) in changes {
            if wide {
                out.extend(time.to_be_bytes());
            } else {
                out.extend((*time as i32).to_be_bytes());
            }
        }
        out.extend(changes.iter().map(|(_, kind)| kind));
        for offset in offsets {
            out.extend(offset.to_be_bytes());
            out.extend([0, 0]);
        }
        out.extend(b"ABC\0");
        out
    }

    #[test]
    fn a_zone_file_gives_its_changes_and_then_its_yearly_rule() {
        let mut file = block(b'2', false, &[(5, 1)], &[60, 120]);
        file.extend(block(
            b'2',
            true,
            &[(-100, 1), (1_000, 0)],
            &[-17_762, 7_200],
        ));
        file.extend(b"\nEST5EDT,M3.2.0,M11.1.0\n");
        let rules = Rules::read(&file).unwrap();
        for (at, offset) in [
            (-101, -17_762),
            (-100, 7_200),
            (999, 7_200),
            (1_000, -18_000),
            (1_710_053_999, -18_000),
            (1_710_054_000, -14_400),
            (1_730_613_599, -14_400),
            (1_730_613_600, -18_000),
        ] {
            assert_eq!(rules.offset(at), offset, "{at}");
        }
        assert!(Rules::read(&file[..file.len() / 2]).is_none());
        assert!(Rules::read(b"TZif").is_none());
    }

    #[test]
    fn yearly_rules_cross_the_new_year_and_count_days() {
        let sydney = Yearly::parse("AEST-10AEDT,M10.1.0,M4.1.0/3").unwrap();
        assert_eq!(sydney.offset(1_704_067_200), 39_600);
        assert_eq!(sydney.offset(1_719_792_000), 36_000);
        let quoted = Yearly::parse("<-02>2<-01>,M3.5.0/-1,M10.5.0/0").unwrap();
        assert_eq!(quoted.offset(1_719_792_000), -3_600);
        let counted = Yearly::parse("AAA0BBB,J60/0,300/0").unwrap();
        assert_eq!(counted.offset(1_709_251_199), 0);
        assert_eq!(counted.offset(1_709_251_200), 3_600);
        for text in [
            "",
            "A5",
            "EST5EDT",
            "EST5EDT,M3.2.0",
            "EST5EDT,M13.1.0,M11.1.0",
        ] {
            assert!(Yearly::parse(text).is_none(), "{text}");
        }
    }

    #[test]
    fn offset_names_follow_the_swift_formatters() {
        for (name, seconds) in [
            ("GMT", Some(0)),
            ("GMT+3", Some(10_800)),
            ("UTC-0330", Some(-12_600)),
            ("GMT+1459", Some(53_940)),
            ("GMT+05:30", Some(19_800)),
            ("UTC+5:30", Some(19_800)),
            ("GMT-09:30", Some(-34_200)),
            ("GMT-00:30", Some(-1_800)),
            ("GMT+14:59", Some(53_940)),
            ("GMT+15", None),
            ("GMT+15:00", None),
            ("GMT+0360", None),
            ("GMT+03:60", None),
            ("GMT+03:3", None),
            ("GMT+03:30:01", None),
            ("GMT+030", None),
            ("GMT+03/0", None),
        ] {
            assert_eq!(fixed(name), Some(seconds), "{name}");
        }
        assert_eq!(fixed("Asia/Tokyo"), None);
        assert_eq!(fixed("UTC0"), None);
        let empty = env::temp_dir().join(format!("loom-no-zones-{}", std::process::id()));
        assert!(matches!(
            find("Asia/Tokyo", &empty, None),
            Err(Error::Unsupported(_))
        ));
        assert!(matches!(find("/etc/passwd", &empty, None), Ok(None)));
        assert!(matches!(find("right/UTC", &empty, None), Ok(None)));
        #[cfg(windows)]
        {
            let zones = || icu("zoneinfo64.res");
            assert!(matches!(find("Asia/Tokyo", &empty, zones()), Ok(Some(_))));
            assert!(matches!(find("Asia/Nowhere", &empty, zones()), Ok(None)));
            assert!(matches!(
                find("Nowhere", &empty, zones()),
                Err(Error::Unsupported(_))
            ));
        }
    }

    #[test]
    fn system_zone_abbreviations_choose_the_same_regions_as_swift() {
        for (setting, zone) in [
            ("PST", "America/Los_Angeles"),
            ("PDT", "America/Los_Angeles"),
            ("EST", "America/New_York"),
            ("MST", "America/Phoenix"),
            ("MDT", "America/Denver"),
            ("MSK", "Europe/Moscow"),
            ("IST", "Asia/Kolkata"),
            ("Pacific/Marquesas", "Pacific/Marquesas"),
            ("UTC", "UTC"),
            ("GMT-09:30", "GMT-09:30"),
        ] {
            assert_eq!(system_zone_name(setting), zone);
        }
    }

    #[test]
    fn unlisted_posix_offsets_are_distinct_from_named_zones() {
        for setting in ["UTC0", "UTC00", "GMT02", "CET-1", "ABC+5", "ABC24"] {
            assert!(unlisted_posix_fixed_offset(setting), "{setting}");
        }
        for setting in ["GMT0", "EST5EDT", "Asia/Tokyo", "UTC", "ABC25", "AB0"] {
            assert!(!unlisted_posix_fixed_offset(setting), "{setting}");
        }
    }

    #[test]
    fn a_computer_without_summer_time_keeps_its_standard_time() {
        let yearly = Yearly::parse("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        let with_summer = Rules::new(vec![(0, 7_200)], 3_600, Some((1_970, yearly)));
        let without_rule = Rules::new(vec![(0, 7_200), (100, 10_800)], 3_600, None);
        let zones = [with_summer, without_rule].map(|rules| Zone::Rules(Arc::new(rules)));
        let zone = |name: &str| match name {
            "Summer Standard Time" => Some(zones[0].clone()),
            "Moved Standard Time" => Some(zones[1].clone()),
            "UTC" => Some(Zone::Fixed(0)),
            _ => None,
        };
        let july = 1_720_000_000;
        for (setting, offset) in [
            ("Summer Standard Time", Some(7_200)),
            ("Summer Standard Time_dstoff", Some(3_600)),
            ("Moved Standard Time_dstoff", Some(10_800)),
            ("UTC", Some(0)),
            ("UTC_dstoff", Some(0)),
            ("Other Standard Time", None),
            ("", None),
        ] {
            let found = set_in_windows(setting, zone).map(|zone| zone.offset(july));
            assert_eq!(found, offset, "{setting}");
        }
    }

    #[test]
    fn days_and_dates_agree_for_every_day_of_the_calendar() {
        let mut expected = (1583, 1, 1);
        for day in days(1583, 1, 1)..=days(9999, 12, 31) {
            assert_eq!(civil(day), expected);
            let (year, month, date) = expected;
            assert_eq!(days(year, month, date), day);
            let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let length = [
                31,
                28 + i64::from(leap),
                31,
                30,
                31,
                30,
                31,
                31,
                30,
                31,
                30,
                31,
            ];
            expected = if date < length[month as usize - 1] {
                (year, month, date + 1)
            } else if month < 12 {
                (year, month + 1, 1)
            } else {
                (year + 1, 1, 1)
            };
        }
    }
}
