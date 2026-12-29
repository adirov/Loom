use loom_tools::{
    Record, Value, json,
    theme_export::{decode, export, exported, exported_image_names, hex, ordered_payloads},
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{cell::RefCell, fs, path::PathBuf, rc::Rc};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "loom-theme-export-{}-{nanos}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Fixture(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn parse(text: &str) -> Record {
    json::parse(text)
        .and_then(|v| v.as_record().cloned())
        .expect("valid JSON object")
}

#[test]
fn hex_round_trip_and_font_dark_metadata() {
    assert_eq!(hex(&[1.0, 0.0, 0.5]).as_deref(), Some("#ff0080ff"));
    assert_eq!(hex(&[0.2, 0.4, 0.6, 0.5]).as_deref(), Some("#33669980"));
    assert_eq!(hex(&[1.0, 0.0]), None);
    let payload = exported(
        &[("accent", "#33669980"), ("text", "#FF0080")],
        &[("body", 13.5, "medium")],
        true,
    );
    let raw = json::encode(&Value::Record(payload))
        .and_then(|text| json::parse(&text))
        .unwrap();
    let raw = raw.as_record().unwrap();
    let decoded = decode(raw).expect("decodes");
    assert_eq!(decoded.colors["accent"].0, 0x336699);
    assert_eq!(decoded.colors["accent"].1, 128.0 / 255.0);
    assert_eq!(decoded.colors["text"].0, 0xff0080);
    assert_eq!(decoded.colors["text"].1, 1.0);
    let fonts = decoded.fonts.as_ref().unwrap();
    assert_eq!(fonts["body"].0, 13.5);
    assert_eq!(fonts["body"].1, "medium");
    assert!(decoded.is_dark);
}

#[test]
fn malformed_entries_preserve_existing_skip_and_default_semantics() {
    assert!(decode(&parse(r#"{"fonts":{}}"#)).is_none());
    assert!(decode(&parse(r#"{"colors":{"bad":1}}"#)).is_none());
    let decoded = decode(&parse(
        r##"{"colors":{"valid":"#00112200","missingHash":"001122","badDigit":"#xx0022","short":"#123"},
             "fonts":{"good":[14,"regular"],"tiny":[0.5,"regular"],"huge":[900,"regular"],"wrongWeight":[14,2],"wrongSize":["14","regular"],"wrongCount":[13]}}"##,
    ))
    .expect("decodes");
    assert_eq!(decoded.colors.len(), 1);
    assert_eq!(decoded.colors["valid"].0, 0x001122);
    assert_eq!(decoded.colors["valid"].1, 0.0);
    let fonts = decoded.fonts.as_ref().unwrap();
    assert_eq!(fonts.len(), 3);
    assert_eq!(
        ["good", "tiny", "huge"].map(|name| fonts[name].0),
        [14., 0.5, 900.]
    );
    assert!(!decoded.is_dark);
    assert!(decode(&parse(r#"{"colors":{}}"#)).unwrap().fonts.is_none());
    assert_eq!(
        decode(&parse(r#"{"colors":{},"fonts":{}}"#))
            .unwrap()
            .fonts
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn order_fallback_and_duplicate_names() {
    let light = parse(r##"{"colors":{"text":"#000000"}}"##);
    let dark = parse(r##"{"colors":{"text":"#ffffff"}}"##);
    let fallback = parse(&format!(
        r#"{{"light":{},"dark":{},"junk":1}}"#,
        json::encode(&Value::Record(light.clone())).unwrap(),
        json::encode(&Value::Record(dark.clone())).unwrap(),
    ));
    let names: Vec<String> = ordered_payloads(&fallback)
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(names, ["dark", "light"]);

    let with_order = parse(&format!(
        r#"{{"light":{},"dark":{},"order":["light","missing","dark","light"]}}"#,
        json::encode(&Value::Record(light)).unwrap(),
        json::encode(&Value::Record(dark)).unwrap(),
    ));
    let ordered = ordered_payloads(&with_order);
    let names: Vec<&str> = ordered.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["light", "dark", "light"]);
    let last = ordered.last().unwrap().1;
    assert_eq!(
        last.get("colors")
            .and_then(|c| c.as_record())
            .and_then(|c| c.get("text"))
            .and_then(Value::as_str),
        Some("#000000")
    );
}

#[test]
fn export_writes_stable_json_and_skips_only_complete_unchanged_artifacts() {
    let fixture = Fixture::new();
    let directory = &fixture.0;
    let light = exported(&[("text", "#000000")], &[], false);
    let dark = exported(&[("text", "#ffffff")], &[], true);
    let themes = vec![("light".to_string(), light), ("dark".to_string(), dark)];
    let names: Vec<String> = vec!["z-icon".into(), "a-icon".into()];
    let requests = Rc::new(RefCell::new(Vec::<String>::new()));
    let image = {
        let requests = requests.clone();
        move |name: &str| -> Option<Vec<u8>> {
            requests.borrow_mut().push(name.to_string());
            Some(name.as_bytes().to_vec())
        }
    };
    export(&themes, directory, &names, Some(&image));
    assert_eq!(*requests.borrow(), names);
    let json_path = directory.join("themes.json");
    let expected = concat!(
        "{\n",
        "  \"dark\" : {\n",
        "    \"colors\" : {\n",
        "      \"text\" : \"#ffffff\"\n",
        "    },\n",
        "    \"fonts\" : {\n",
        "\n",
        "    },\n",
        "    \"isDark\" : true\n",
        "  },\n",
        "  \"light\" : {\n",
        "    \"colors\" : {\n",
        "      \"text\" : \"#000000\"\n",
        "    },\n",
        "    \"fonts\" : {\n",
        "\n",
        "    },\n",
        "    \"isDark\" : false\n",
        "  },\n",
        "  \"order\" : [\n",
        "    \"light\",\n",
        "    \"dark\"\n",
        "  ]\n",
        "}",
    );
    assert_eq!(fs::read_to_string(&json_path).unwrap(), expected);
    let images = directory.join("images");
    assert_eq!(fs::read(images.join("a-icon.png")).unwrap(), b"a-icon");
    fs::write(images.join("ignored.txt"), [1u8]).unwrap();
    assert_eq!(exported_image_names(directory), ["a-icon", "z-icon"]);

    requests.borrow_mut().clear();
    export(&themes, directory, &names, Some(&image));
    assert!(requests.borrow().is_empty());
    fs::remove_file(images.join("z-icon.png")).unwrap();
    export(&themes, directory, &names, Some(&image));
    assert_eq!(*requests.borrow(), names);
    requests.borrow_mut().clear();
    let reversed: Vec<(String, Record)> = themes.iter().rev().cloned().collect();
    export(&reversed, directory, &names, Some(&image));
    assert_eq!(*requests.borrow(), names);
    let changed = json::read(&fs::read(&json_path).unwrap(), 65_536, 24, false).unwrap();
    let order = changed
        .as_record()
        .unwrap()
        .get("order")
        .and_then(Value::as_list)
        .unwrap();
    let order: Vec<&str> = order.iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(order, ["dark", "light"]);
}

#[test]
fn missing_image_provider_still_writes_theme_json() {
    let fixture = Fixture::new();
    let directory = &fixture.0;
    let theme = exported(&[], &[], false);
    export(
        &[("empty".to_string(), theme)],
        directory,
        &["missing".to_string()],
        None,
    );
    assert!(directory.join("themes.json").exists());
    assert!(exported_image_names(directory).is_empty());
}

#[test]
fn export_preserves_neighbors_even_when_an_image_cannot_be_replaced() {
    let fixture = Fixture::new();
    let directory = &fixture.0;
    let images = directory.join("images");
    fs::create_dir_all(images.join("blocked.png")).unwrap();
    let neighbors = [
        directory.join("themes.json.tmp"),
        directory.join(format!(".loom-theme-{}-0", std::process::id())),
        images.join("icon.png.tmp"),
        images.join("blocked.png.tmp"),
    ];
    for path in &neighbors {
        fs::write(path, b"keep").unwrap();
    }

    let names = ["icon".into(), "blocked".into()];
    export(&[], directory, &names, Some(&|_| Some(b"image".to_vec())));
    for path in &neighbors {
        assert_eq!(fs::read(path).unwrap(), b"keep");
    }
    assert!(directory.join("themes.json").is_file());
    assert_eq!(fs::read(images.join("icon.png")).unwrap(), b"image");
    assert!(images.join("blocked.png").is_dir());
    assert_eq!(fs::read_dir(directory).unwrap().count(), 4);
    assert_eq!(fs::read_dir(images).unwrap().count(), 4);
}
