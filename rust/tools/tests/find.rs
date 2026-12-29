#![forbid(unsafe_code)]
mod support;

use loom_tools::{json, protocol::Fields};
use std::{fs, process::Command};

#[test]
fn localized_find_reads_bom_and_plain_screens_in_one_search() {
    let root = support::Folder::new();
    let loom = root.join("packages/Sample/Sources/Sample/Loom");
    let profile = root.join("profile");
    let strings = root.join("Telegram-Mac/en.lproj");
    for folder in [&loom, &profile, &strings] {
        fs::create_dir_all(folder).unwrap();
    }
    fs::write(profile.join("profile.json"), r#"{"name":"Telegram","libraries":[]}"#).unwrap();
    fs::write(strings.join("Localizable.strings"), r#""Sample.Title" = "Shared heading";"#).unwrap();
    let source = "import sample\nText(l10n(\"Sample.Title\"))\n";
    fs::write(loom.join("plain.loom"), source).unwrap();
    fs::write(loom.join("bom.loom"), format!("\u{feff}{source}")).unwrap();
    fs::write(loom.join("invalid.loom"), [255]).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_loom-tools"))
            .args(["find", "--repo", root.to_str().unwrap(), "--profile", profile.to_str().unwrap(), "--json", "Shared heading"])
            .output()
            .unwrap()
    };
    let output = run();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    let data = json::parse(&String::from_utf8(output.stdout).unwrap()).unwrap();
    let matches = data.field("matches").as_list().unwrap();
    assert_eq!(matches.len(), 1);
    let screens = matches[0].field("screens").as_list().unwrap();
    assert_eq!(screens.iter().filter_map(|screen| screen.string("id")).collect::<Vec<_>>(), ["bom", "plain"]);
    for screen in screens {
        assert_eq!(screen.field("imports").as_list().unwrap()[0].as_str(), Some("sample"));
    }
    fs::write(loom.join("bom.loom"), format!("\u{feff}\u{feff}{source}")).unwrap();
    let double = run();
    assert!(!double.status.success());
}
