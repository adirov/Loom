//! Runs the steps of a script through the Rust module catalog and prints what it answers after each one, in the
//! format of `proof/reconcile.py`'s Swift driver. Usage: catalog_dump <script> <empty folder>

use loom_tools::overrides::module_catalog::{
    SourceCatalog, Validate, is_sensitive, local_imports, set_locked_screen,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
    sync::Arc,
};

fn hexs(text: &str) -> String {
    text.bytes().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let script = fs::read_to_string(&args[1]).unwrap();
    let root = PathBuf::from(&args[2]);
    fs::create_dir_all(&root).unwrap();
    let catalog = SourceCatalog::new();
    let mut ids: Vec<String> = Vec::new();
    for (number, line) in script.lines().enumerate() {
        let fields: Vec<&str> = line.split('\t').collect();
        println!("step {number} {}", fields[0]);
        match fields[0] {
            "put" => {
                let path = root.join(String::from_utf8(unhex(fields[1])).unwrap());
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, unhex(fields[2])).unwrap();
            }
            "del" => {
                let _ = fs::remove_file(root.join(String::from_utf8(unhex(fields[1])).unwrap()));
            }
            "update" => {
                let mut screens = BTreeMap::new();
                for pair in fields[1].split(';').filter(|p| !p.is_empty()) {
                    let (id, path) = pair.split_once('=').unwrap();
                    screens.insert(id.to_owned(), root.join(path));
                }
                let refused: BTreeSet<String> = fields[2]
                    .split(',')
                    .filter(|p| !p.is_empty())
                    .map(String::from)
                    .collect();
                let validate: Validate = Arc::new(move |path, _| {
                    let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
                    if refused.contains(&stem) {
                        Err("refused".into())
                    } else {
                        Ok(())
                    }
                });
                ids = screens.keys().cloned().collect();
                catalog.update(screens, Some(validate));
            }
            "locked" => {
                let prefix = fields[1].to_owned();
                set_locked_screen((prefix != "-").then(|| {
                    Arc::new(move |id: &str| id.starts_with(&prefix))
                        as Arc<dyn Fn(&str) -> bool + Send + Sync>
                }));
            }
            "text" => {
                let text = String::from_utf8(unhex(fields[1])).unwrap();
                println!("imports {}", local_imports(&text).join(","));
                println!("sensitive {}", is_sensitive(&text));
            }
            "query" => {}
            other => panic!("unknown step {other}"),
        }
        let modules = catalog.module_ids();
        println!("modules {} {}", modules.join(","), catalog.has_modules());
        let mut every: Vec<String> = ids.iter().chain(modules.iter()).cloned().collect();
        every.sort();
        every.dedup();
        for id in &every {
            let served = catalog
                .source_of(id)
                .map_or("nil".into(), |s| hexs(&s.text));
            println!("source {id} {served}");
            println!("direct {id} {}", catalog.direct_imports(id).join(","));
            println!(
                "closure {id} {}",
                catalog
                    .closure(id)
                    .into_iter()
                    .collect::<Vec<_>>()
                    .join(",")
            );
        }
        let importers = catalog.importers();
        for (module, screens) in &importers {
            println!("importers {module} {}", screens.join(","));
        }
        for id in &every {
            println!(
                "lock {id} {}",
                catalog.lock_reason(id).map_or("nil".into(), |r| hexs(&r))
            );
        }
        println!("generation {}", catalog.generation());
    }
}
