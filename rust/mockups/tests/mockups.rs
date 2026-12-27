use loom_compiler::{Record, Value};
use loom_mockups::{IMAGE_PREFIX, Mockup, MockupFolder, Presentation, changed_names, image_handled, image_path, is_valid_name};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("mockups")).unwrap();
    dir
}

fn record(pairs: &[(&str, Value)]) -> Record {
    let mut meta = Record::empty();
    for (key, value) in pairs {
        meta.set(key, value.clone());
    }
    meta
}

#[test]
fn valid_names_follow_the_swift_rules() {
    assert!(is_valid_name("chat-list_2.v1"));
    assert!(is_valid_name("漢字"));
    assert!(is_valid_name("e\u{301}"));
    assert!(!is_valid_name(""));
    assert!(!is_valid_name(".hidden"));
    // A dot followed by a combining mark is one character in Swift, so the name is not hidden there.
    assert!(is_valid_name(".\u{301}a"));
    assert!(!is_valid_name("a b"));
    assert!(!is_valid_name("a/b"));
    assert!(!is_valid_name("\u{2028}"));
    assert!(is_valid_name(&"a".repeat(128)));
    assert!(!is_valid_name(&"a".repeat(129)));
}

#[test]
fn presentation_flag_wins_then_meta() {
    let modal = record(&[("presentation", Value::String("Modal".into()))]);
    let push = record(&[("presentation", Value::String("push".into()))]);
    assert_eq!(Presentation::resolve(Some("MODAL"), &push), Presentation::Modal);
    assert_eq!(Presentation::resolve(Some("push"), &modal), Presentation::Modal);
    assert_eq!(Presentation::resolve(Some("page"), &modal), Presentation::Page);
    assert_eq!(Presentation::resolve(None, &modal), Presentation::Modal);
    assert_eq!(Presentation::resolve(None, &push), Presentation::Page);
    assert_eq!(Presentation::resolve(None, &Record::empty()), Presentation::Page);
    assert_eq!(Presentation::Modal.screen_presentation(), "modal");
    assert_eq!(Presentation::Page.screen_presentation(), "push");
    assert_eq!(Presentation::Page.raw_value(), "page");
}

#[test]
fn changed_names_names_the_mockup_or_all_of_them() {
    let at = |s: u64| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(s));
    let old: HashMap<String, _> = [("a.loom", at(1)), ("b.loom", at(1)), ("b.json", at(1))].into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    let mut new = old.clone();
    new.insert("b.json".into(), at(2));
    assert_eq!(changed_names(&old, &new), ["b".to_string()].into_iter().collect());
    let mut new = old.clone();
    new.insert("image.png".into(), at(2));
    assert_eq!(changed_names(&old, &new), ["a".to_string(), "b".to_string()].into_iter().collect());
    assert!(changed_names(&old, &old).is_empty());
}

#[test]
fn list_and_mockup_follow_the_folder() {
    let root = scratch("list");
    let folder = MockupFolder::checkout(&root);
    let dir = folder.directory().to_path_buf();
    fs::write(dir.join("zeta.loom"), "Text(\"z\")").unwrap();
    fs::write(dir.join("Alpha.loom"), "Text(\"a\")").unwrap();
    fs::write(dir.join("Alpha.json"), "{\"name\": \"x\"}").unwrap();
    fs::write(dir.join(".hidden.loom"), "").unwrap();
    fs::write(dir.join("bad name.loom"), "").unwrap();
    fs::write(dir.join("loose.json"), "{}").unwrap();
    let names: Vec<String> = folder.list().into_iter().map(|m| m.name).collect();
    assert_eq!(names, ["Alpha", "zeta"]);
    assert_eq!(folder.mockup("Alpha"), Some(Mockup { name: "Alpha".into(), source: dir.join("Alpha.loom"), data: Some(dir.join("Alpha.json")) }));
    assert_eq!(folder.mockup("zeta").unwrap().data, None);
    assert_eq!(folder.mockup("missing"), None);
    assert_eq!(folder.mockup(".hidden"), None);
    let state = folder.state("Alpha").unwrap();
    assert_eq!(state.get("name"), Some(&Value::String("x".into())));
    assert!(folder.state("zeta").unwrap().get("name").is_none());
    assert!(folder.state("missing").is_err());
    fs::write(dir.join("Broken.loom"), "").unwrap();
    fs::write(dir.join("Broken.json"), "[1]").unwrap();
    assert_eq!(folder.state("Broken").unwrap_err().to_string(), "Broken.json must be a JSON object.");
}

#[test]
fn image_names_are_owned_by_the_mockup_prefix() {
    let root = scratch("images");
    let folder = MockupFolder::checkout(&root);
    fs::write(folder.directory().join("pic.png"), [0u8]).unwrap();
    assert_eq!(IMAGE_PREFIX, "mockup:");
    assert_eq!(image_path(&folder, "mockup:pic.png"), Some(folder.directory().join("pic.png")));
    assert_eq!(image_path(&folder, "mockup:missing.png"), None);
    assert_eq!(image_path(&folder, "mockup:../pic.png"), None);
    assert_eq!(image_path(&folder, "pic.png"), None);
    assert!(image_handled("mockup:anything", None));
    assert!(!image_handled("photo", None));
    let fallback: &dyn Fn(&str) -> bool = &|name: &str| name == "photo";
    assert!(image_handled("photo", Some(fallback)));
}

#[test]
fn watch_reports_a_changed_mockup_and_stops_on_drop() {
    use std::sync::mpsc::channel;
    let root = scratch("watch");
    let folder = MockupFolder::checkout(&root);
    fs::write(folder.directory().join("Alpha.loom"), "a").unwrap();
    let (sender, receiver) = channel();
    let watch = folder.watch(Duration::from_millis(20), move |names| {
        let _ = sender.send(names);
    });
    std::thread::sleep(Duration::from_millis(60));
    fs::write(folder.directory().join("Alpha.json"), "{}").unwrap();
    let names = receiver.recv_timeout(Duration::from_secs(5)).expect("a change");
    assert_eq!(names, ["Alpha".to_string()].into_iter().collect());
    drop(watch);
}
