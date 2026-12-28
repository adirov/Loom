#![forbid(unsafe_code)]
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

type Names = BTreeSet<String>;

fn quoted(line: &str) -> Option<&str> {
    line.split('"').nth(1)
}

fn needs(manifest: &str) -> (String, Names) {
    let mut section = "";
    let mut name = String::new();
    let mut needs = Names::new();
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line;
        } else if section == "[package]" && line.starts_with("name = ") {
            name = quoted(line).unwrap().into();
        } else if section.ends_with("dependencies]") && !section.ends_with("dev-dependencies]")
            && let Some((key, value)) = line.split_once('=')
            && !value.contains("optional = true")
        {
            needs.insert(key.trim().trim_end_matches(".workspace").into());
        }
    }
    (name, needs)
}

fn locked(lock: &str) -> BTreeMap<String, Names> {
    let packages = lock.split("[[package]]").skip(1).filter(|package| !package.contains("\nsource = "));
    packages
        .map(|package| {
            let name = package.lines().find(|line| line.starts_with("name = ")).and_then(quoted).unwrap();
            let needs = package.lines().filter(|line| line.starts_with(" \"")).filter_map(quoted);
            (name.into(), needs.filter_map(|need| need.split(' ').next()).map(Into::into).collect())
        })
        .collect()
}

fn missing(lock: &str, crates: &BTreeMap<String, Names>) -> Vec<String> {
    let locked = locked(lock);
    let both = locked.iter().filter_map(|(name, known)| Some((name, known, crates.get(name)?)));
    both.flat_map(|(name, known, needs)| needs.difference(known).map(move |need| format!("{name} needs {need}"))).collect()
}

#[test]
fn every_lock_file_names_what_the_crates_of_this_folder_need() {
    let rust = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let manifests = fs::read_dir(rust).unwrap().filter_map(|entry| fs::read_to_string(entry.unwrap().path().join("Cargo.toml")).ok());
    let crates: BTreeMap<_, _> = manifests.map(|manifest| needs(&manifest)).collect();
    assert!(crates["loom-tools"].contains("loom-runtime") && crates["loom-render"].contains("loom-runtime"));
    for lock in ["Cargo.lock", "../Devkit/gpui/Cargo.lock", "../Devkit/android/Cargo.lock", "../Devkit/desktop/Tests/lifecycle/Cargo.lock"] {
        let Ok(text) = fs::read_to_string(rust.join(lock)) else { continue };
        let missing = missing(&text, &crates);
        assert!(missing.is_empty(), "{lock} is older than the crates, run `cargo metadata` beside it: {missing:?}");
    }
}

#[test]
fn a_crate_that_a_lock_file_does_not_name_is_found() {
    let manifest = "[package]\nname = \"tools\"\n\n[dependencies]\nfonts = { path = \"../fonts\" }\nserde = \"1\"\nextra = { path = \"../extra\", optional = true }\n\n[dev-dependencies]\nmotion = { path = \"../motion\" }\n";
    let crates = BTreeMap::from([needs(manifest)]);
    let lock = |needs: &str| format!("version = 4\n\n[[package]]\nname = \"tools\"\nversion = \"0.1.0\"\ndependencies = [\n{needs}]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.0\"\nsource = \"registry\"\n");
    assert!(missing(&lock(" \"fonts\",\n \"serde 1.0.0\",\n"), &crates).is_empty());
    assert_eq!(missing(&lock(" \"serde 1.0.0\",\n"), &crates), ["tools needs fonts"]);
}
