use std::{env, fs, io, path::Path};

const FONTS: (&str, &str) = (
    "    #[cfg(target_os = \"macos\")]\n    let fonts: &[&'static [u8]] = &[];",
    "    #[cfg(any(target_os = \"macos\", target_os = \"android\"))]\n    let fonts: &[&'static [u8]] = &[];",
);
const LOAD_FONTS: (&str, &str) = (
    "#[cfg(any(target_os = \"linux\", target_os = \"windows\"))]\npub fn load_fonts",
    "#[cfg(any(target_os = \"linux\", target_os = \"windows\", target_os = \"android\"))]\npub fn load_fonts",
);

const TEST_WAY: (&str, &str) = ("any(test, target_os = \"macos\")", "any(test, target_os = \"macos\", target_os = \"android\")");
const SCREEN_READER: &str = "\n#[cfg(target_os = \"android\")]\nmod system {\n    pub fn start() {}\n}\n";

fn patch(path: &Path, changes: &[(&str, &str)]) -> io::Result<()> {
    let mut text = fs::read_to_string(path)?;
    for (old, new) in changes {
        assert_eq!(text.matches(old).count(), 1, "{} changed: {old}", path.display());
        text = text.replace(old, new);
    }
    fs::write(path, text)
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
        return Ok(());
    }
    if from.extension().is_some_and(|kind| kind == "rs") {
        let rust = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../../rust").canonicalize()?;
        let rust = format!("\"{}/", rust.display());
        return fs::write(to, fs::read_to_string(from)?.replace("\"../../../../../../rust/", &rust).replace("\"../../../../rust/", &rust));
    }
    fs::write(to, fs::read(from)?)
}

fn main() -> io::Result<()> {
    let gpui = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../gpui/src").canonicalize()?;
    println!("cargo:rerun-if-changed={}", gpui.display());
    println!("cargo:rerun-if-changed=build.rs");
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("shared");
    if out.exists() {
        fs::remove_dir_all(&out)?;
    }
    fs::create_dir_all(&out)?;
    for part in ["budget.rs", "gradient.rs", "glass", "desktop"] {
        copy(&gpui.join(part), &out.join(part))?;
    }
    patch(&out.join("desktop/window.rs"), &[FONTS, LOAD_FONTS])?;
    let stay = out.join("desktop/stay.rs");
    let text = fs::read_to_string(&stay)?;
    assert!(text.contains(TEST_WAY.0), "{} changed", stay.display());
    fs::write(&stay, text.replace(TEST_WAY.0, TEST_WAY.1))?;
    let reader = out.join("desktop/screen_reader.rs");
    fs::write(&reader, fs::read_to_string(&reader)? + SCREEN_READER)?;
    println!("cargo:rustc-cdylib-link-arg=-Wl,-soname,libloomhost.so");
    for name in ["pthread_key_create", "pthread_key_delete", "pthread_getspecific", "pthread_setspecific"] {
        println!("cargo:rustc-cdylib-link-arg=-Wl,--wrap={name}");
    }
    let module = |name: &str, path: &str| format!("#[path = {:?}]\nmod {name};\n", out.join(path).display().to_string());
    let modules = module("budget", "budget.rs") + &module("gradient", "gradient.rs") + &module("glass", "glass/mod.rs") + &module("desktop", "desktop/mod.rs");
    fs::write(out.join("modules.rs"), modules)
}
