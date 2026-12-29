use std::{fs, path::Path, process::Command};

fn shown(folder: &Path, page: &str, test: &str, settings: &[(&str, &str)]) -> String {
    let path = folder.join("page.loom");
    fs::write(&path, page).unwrap();
    fs::write(path.with_extension("test.loom"), test).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_loom-tools"));
    for name in ["LOOM_LOCALE", "LOOM_CLOCK_LOCALE", "LOOM_TIMEZONE", "TZFILE", "TZ"] {
        command.env_remove(name);
    }
    let output = command
        .arg("test")
        .arg(&path)
        .envs(settings.iter().copied())
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap()
}

fn folder(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("loom-{name}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    folder
}

const PAGE: &str = r#"import format
import time
VStack {
    Text(formatNumber(1234567.5, 2)).id("number")
    Text(formatDate(1710498030, "dateTime")).id("date")
    Text(formatDate(1710498030, "d MMM yyyy HH:mm", "en", "GMT+5")).id("zoned")
    Text(str(dateParts(1710498030).hour)).id("hour")
    Text(dateFormat(["seconds": 1710498030], "GMT+3")).id("fixed")
    Text(str(symbolAvailable("star")) + formatNumber(5)).id("mixed")
    Text(format.number(7654321)).id("library")
    Text(format.dateTime(1710498030)).id("clock")
    Text(str(time.tzOffset(1710498030))).id("offset")
    Text(str(time.dayStart(2024, 3, 15))).id("day")
}
"#;

#[test]
fn numbers_and_dates_follow_the_named_language_and_zones() {
    let folder = folder("formats");
    let test = |date: &str, clock: &str| {
        format!(
            r#"test "document" {{
    expect(element("number").text == "1,234,567.5")
    expect(element("date").text == "{date}")
    expect(element("zoned").text == "Mar 15, 2024 at 15:20")
    expect(element("hour").text == "13")
    expect(element("fixed").text == "2024-03-15T13:20:30+03:00")
    expect(element("mixed").text == "false5")
}}
test "library" {{
    expect(element("library").text == "7,654,321")
    expect(element("clock").text == "{clock}")
    expect(element("offset").text == "-7200")
    expect(element("day").text == "1710468000")
}}
test "expression" {{
    expect(formatNumber(1234.5, 1) == "1,234.5")
    expect(formatDate(1710498030, "HH:mm") == "13:20")
}}
test "old calendar" {{
    expect(formatDate(-62016235200, "dMMMM", "en_US", "UTC") == "October 15")
    expect(dateParts(-12219292801, "UTC").day == 4)
    expect(dateParts(-12219292800, "UTC").day == 15)
    expect(dateParts(-12219292800, "UTC").dayOfYear == 278)
}}
"#
        )
    };
    for (document, clock, date, time) in [
        (
            "en_US",
            "en_GB",
            "Mar 15, 2024 at 1:20\u{202f}PM",
            "15 Mar 2024 at 08:20",
        ),
        (
            "en-GB",
            "en_US",
            "15 Mar 2024 at 13:20",
            "Mar 15, 2024 at 8:20\u{202f}AM",
        ),
    ] {
        let settings = [
            ("LOOM_LOCALE", document),
            ("LOOM_CLOCK_LOCALE", clock),
            ("LOOM_TIMEZONE", "GMT+3"),
            ("TZ", "GMT-2"),
        ];
        let output = shown(&folder, PAGE, &test(date, time), &settings);
        assert_eq!(output.trim(), "4 passed, 0 failed");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn library_dates_follow_a_non_english_clock_locale() {
    let folder = folder("library-non-english");
    let page = r#"import format
VStack {
    Text(format.time(1710498030)).id("time")
    Text(format.dateTime(1710498030)).id("date")
}
"#;
    let test = r#"test "library" {
    expect(element("time").text == "10:20")
    expect(element("date").text == "15.03.2024, 10:20")
}
"#;
    let output = shown(
        &folder,
        page,
        test,
        &[("LOOM_CLOCK_LOCALE", "de_DE"), ("TZ", "UTC")],
    );
    fs::remove_dir_all(folder).unwrap();
    assert_eq!(output.trim(), "1 passed, 0 failed");
}

#[cfg(windows)]
#[test]
fn a_page_shows_the_time_of_the_computer() {
    let directory = loom_tools::windows_system_directory().unwrap();
    assert!(directory.is_absolute());
    let answer = Command::new(directory.join("reg.exe"))
        .args([
            "query",
            r"HKLM\SYSTEM\CurrentControlSet\Control\TimeZoneInformation",
        ])
        .args(["/v", "ActiveTimeBias"])
        .output()
        .unwrap();
    assert!(answer.status.success());
    let answer = String::from_utf8_lossy(&answer.stdout);
    let (_, minutes) = answer.trim().rsplit_once("0x").unwrap();
    let behind = i64::from(u32::from_str_radix(minutes, 16).unwrap() as i32);
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() as i64;
    let minute = (now / 60 - behind).rem_euclid(1_440);
    let shown_time = format!("{:02}:{:02}", minute / 60, minute % 60);

    let folder = folder("computer");
    let page = format!(
        "import format\nVStack {{ Text(format.time({now})).id(\"library\"); Text(formatDate({now}, \"HH:mm\")).id(\"builtin\") }}\n"
    );
    let test = format!(
        r#"test "computer" {{
    expect(element("library").text == "{shown_time}")
    expect(element("builtin").text == "{shown_time}")
}}
"#
    );
    let output = shown(&folder, &page, &test, &[("LOOM_CLOCK_LOCALE", "en_GB")]);
    fs::remove_dir_all(folder).unwrap();
    assert_eq!(output.trim(), "1 passed, 0 failed");
}

#[test]
fn languages_countries_scripts_and_currencies_have_their_english_names() {
    let folder = folder("names");
    let page = r#"import format
VStack {
    Text(format.languageName("de") + ", " + format.regionName("lc")).id("system")
    Text(format.regionName("LC", "en_GB") + ", " + format.scriptName("Cyrl", "en")).id("named")
    Text(str(format.regionName("XX1") == nil)).id("unknown")
}
"#;
    let test = r#"test "names" {
    expect(element("system").text == "German, St. Lucia")
    expect(element("named").text == "St Lucia, Cyrillic")
    expect(element("unknown").text == "true")
    expect(currencyName("rub") == "Russian Ruble" && currencyName("RUB", "en_GB") == "Russian Rouble")
    expect(currencyName("ton") == "TON" && currencyName("US") == nil)
}
"#;
    let output = shown(&folder, page, test, &[("LOOM_LOCALE", "en_US")]);
    assert_eq!(output.trim(), "1 passed, 0 failed");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn date_templates_follow_the_requested_script_region_and_clock() {
    let dir = folder("date-regions");
    let test = r#"test "calendar" {
    expect(datePattern("yMd", "en") == "M/d/y")
    expect(datePattern("yMd", "en_CA") == "y-MM-dd")
    expect(datePattern("yMd", "zh-hans") == "y/M/d")
    expect(datePattern("yMd", "zh-hans-raw") == "M/d/y")
    expect(formatDatePattern(0, datePattern("dMMMMyyyy", "zh-hans"), "zh-hans-raw", "UTC", "current") == "1970年1月1日")
    expect(formatDatePattern(0, "e", "zh-hans-raw", "UTC", "current") == "4")
    expect(formatDate(1699963200, "medium", "fr", "UTC") == "14 nov. 2023")
}
test "clock" {
    expect(datePattern("Hm", "ko_KR") == "HH:mm")
    expect(datePattern("Hms", "ko_KR") == "H시 m분 s초")
    expect(datePattern("HHmmss", "ko_KR") == "HH:mm:ss")
    expect(datePattern("jj", "ko_KR") == "aaaa h시")
    expect(datePattern("jjm", "ko_KR") == "a h:mm")
    expect(shortTime(9, 5, "zh_CN") == "09:05")
    expect(shortTime(13, 5, "ko_KR") == "오후 1:05")
    expect(shortTime(13, 5, "en_CA") == "1:05 PM")
}"#;
    let output = shown(&dir, "Text(\"date\")", test, &[]);
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(output.trim(), "2 passed, 0 failed");
}

#[test]
fn file_sizes_and_relative_dates_follow_named_locales() {
    let folder = folder("locale-file-relative");
    for (locale, bytes, size, one_byte, past, future, one_past) in [
        ("ru_RU", "1500", "1,5 кБ", "1 байт", "2 часа назад", "через 2 часа", "1 час назад"),
        ("de_DE", "2500000", "2,5 MB", "1\u{a0}Byte", "vor 2 Stunden", "in 2 Stunden", "vor 1 Stunde"),
        ("fr_FR", "1500000", "1,5\u{202f}Mo", "1\u{a0}octet", "il y a 2 heures", "dans 2 heures", "il y a 1 heure"),
        ("ja_JP", "1500", "1.5 kB", "1バイト", "2 時間前", "2 時間後", "1 時間前"),
    ] {
        let page = format!(
            r#"import format
VStack {{
    Text(formatFileSize({bytes})).id("size")
    Text(formatFileSize(1)).id("oneByte")
    Text(relativeDate(1699992800, 1700000000)).id("past")
    Text(relativeDate(1700007200, 1700000000)).id("future")
    Text(relativeDate(1699996400, 1700000000)).id("onePast")
}}
"#
        );
        let test = format!(
            r#"test "locale" {{
    expect(element("size").text == "{size}")
    expect(element("oneByte").text == "{one_byte}")
    expect(element("past").text == "{past}")
    expect(element("future").text == "{future}")
    expect(element("onePast").text == "{one_past}")
}}
"#
        );
        let output = shown(&folder, &page, &test, &[("LOOM_LOCALE", locale)]);
        assert_eq!(output.trim(), "1 passed, 0 failed", "{locale}: {output}");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn file_sizes_and_relative_dates_refuse_an_unknown_locale() {
    let folder = folder("locale-file-relative-refused");
    let page = r#"import format
VStack {
    Text(formatFileSize(1500)).id("size")
    Text(relativeDate(1699992800, 1700000000)).id("relative")
}
"#;
    let test = r#"test "locale" {
    expect(element("size").text == "1.5 kB")
    expect(element("relative").text == "2 hours ago")
}
"#;
    let output = shown(&folder, page, test, &[("LOOM_LOCALE", "de_CH")]);
    assert!(output.starts_with("0 passed, 1 failed"), "{output}");
    assert!(output.contains("Unsupported(\"locale formatter\")"), "{output}");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_clock_of_the_library_follows_the_language_of_the_system() {
    let folder = folder("language-clock");
    let page = r#"import format
Text(format.time(1710498030)).id("time")
Text(format.dateTime(1710498030)).id("date")
"#;
    for (system, date) in [
        ("de_DE.UTF-8", "15.03.2024, 10:20"),
        ("ru_RU.UTF-8", "15 марта 2024\u{202f}г., 10:20"),
    ] {
        let test = format!(
            r#"test "clock" {{
    expect(element("time").text == "10:20")
    expect(element("date").text == "{date}")
}}
"#
        );
        let output = shown(&folder, page, &test, &[("LC_ALL", system), ("TZ", "UTC")]);
        assert_eq!(output.trim(), "1 passed, 0 failed");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_language_without_rules_is_refused_and_a_script_still_answers() {
    let folder = folder("refused-formats");
    let settings = [("LOOM_LOCALE", "de_CH"), ("LOOM_TIMEZONE", "UTC")];
    let page = "Text(formatNumber(1234.5)).id(\"number\")\n";
    let test = "test \"number\" { expect(element(\"number\").text == \"1.234,5\") }\n";
    let output = shown(&folder, page, test, &settings);
    assert!(output.starts_with("0 passed, 1 failed"), "{output}");
    assert!(
        output.contains("Unsupported(\"locale formatter\")"),
        "{output}"
    );
    fs::write(
        folder.join("page.mock.json"),
        r#"{"libraries":{"format.number":"scripted"}}"#,
    )
    .unwrap();
    let page = "import format\nText(format.number(5)).id(\"number\")\n";
    let test = "test \"number\" { expect(element(\"number\").text == \"scripted\") }\n";
    let output = shown(&folder, page, test, &settings);
    assert_eq!(output.trim(), "1 passed, 0 failed");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn compact_numbers_and_percents_follow_non_english_locales() {
    let folder = folder("locale-numbers");
    let page = r#"import format
VStack {
    Text(formatCompactNumber(1234)).id("compact")
    Text(formatPercent(0.5)).id("percent")
    Text(formatCompactNumber(1234, "fr")).id("explicitCompact")
    Text(formatPercent(0.5, 0, "fr")).id("explicitPercent")
}
"#;
    for (locale, compact, percent) in [
        ("ru_RU", "1,2K", "50\u{a0}%"),
        ("fr_FR", "1,2K", "50\u{a0}%"),
        ("hu_HU", "1,2K", "50%"),
        ("ja_JP", "1.2K", "50%"),
        ("ko_KR", "1.2K", "50%"),
        ("zh_CN", "1.2K", "50%"),
    ] {
        let explicit_percent = "50\u{a0}%";
        let test = format!(
            r#"test "numbers" {{
    expect(element("compact").text == "{compact}")
    expect(element("percent").text == "{percent}")
    expect(element("explicitCompact").text == "1,2K")
    expect(element("explicitPercent").text == "{explicit_percent}")
}}
"#
        );
        let output = shown(&folder, page, &test, &[("LOOM_LOCALE", locale)]);
        assert_eq!(output.trim(), "1 passed, 0 failed", "{locale}: {output}");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn durations_follow_non_english_locales() {
    let folder = folder("locale-durations");
    let page = r#"import format
VStack {
    Text(formatDuration(65, "full")).id("full")
    Text(formatDuration(3690)).id("short")
}
"#;
    for (locale, full, short) in [
        ("ru_RU", "1 минута 5 секунд", "1 ч 2 мин"),
        ("de_DE", "1 Minute, 5 Sekunden", "1 Std., 2 Min."),
        ("fr_FR", "1 minute et 5\u{a0}secondes", "1\u{202f}h et 2\u{202f}min"),
        ("ja_JP", "1 分 5 秒", "1 時間 2 分"),
        ("es_ES", "1 minuto y 5 segundos", "1 h y 2 min"),
    ] {
        let test = format!(
            r#"test "duration" {{
    expect(element("full").text == "{full}")
    expect(element("short").text == "{short}")
}}
"#
        );
        let output = shown(&folder, page, &test, &[("LOOM_LOCALE", locale)]);
        assert_eq!(output.trim(), "1 passed, 0 failed", "{locale}: {output}");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn colors_have_the_roots_of_their_lightness_and_hue() {
    let folder = folder("roots");
    let page = r#"state color = [1, 0.5, 0.25]
state other = nil
func lch(color) = oklch(color)
func near(a, b) = abs(a - b) < 0.0001
Text(str(lch(color)[0])).id("light")
"#;
    let test = r#"test "color" {
    expect(near(lch(color)[0], 0.7341) && near(lch(color)[1], 0.1731) && near(lch(color)[2], 0.7841))
    expect(element("light").text == str(lch(color)[0]))
    set(color: [1, 1, 1])
    expect(near(lch(color)[0], 1) && near(lch(color)[1], 0))
    set(color: [0, 0, 0])
    expect(lch(color)[0] == 0 && lch(color)[1] == 0)
}
test "no color" {
    expect(lch(other) == nil && lch("red") == nil && lch([1, 2]) == nil && lch([1, 2, "a"]) == nil)
}
"#;
    let output = shown(&folder, page, test, &[("LC_ALL", "C")]);
    fs::remove_dir_all(folder).unwrap();
    assert!(output.contains("2 passed, 0 failed"), "{output}");
}
