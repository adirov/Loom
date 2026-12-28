use std::{fs, path::Path, process::Command};

fn shown(folder: &Path, page: &str, test: &str, settings: &[(&str, &str)]) -> String {
    let path = folder.join("page.loom");
    fs::write(&path, page).unwrap();
    fs::write(path.with_extension("test.loom"), test).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_loom-tools"));
    for name in ["LOOM_LOCALE", "LOOM_CLOCK_LOCALE", "LOOM_TIMEZONE", "TZ"] {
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
