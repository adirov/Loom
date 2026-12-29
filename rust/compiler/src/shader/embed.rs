use crate::{Document, Value};
use std::fmt::Write;

fn source(doc: &Document, file: &str) -> Option<String> {
    let entries = doc.meta.get("shaders")?.as_record()?;
    let mut blocks = entries
        .iter()
        .filter_map(|(name, value)| {
            let fields = value.as_record()?;
            let source = fields.get("source")?.as_str()?;
            fields.get("kind")?.as_str()?;
            let line = fields.get("line").and_then(Value::as_int).unwrap_or(1);
            Some((name, line, source))
        })
        .collect::<Vec<_>>();
    if blocks.is_empty() {
        return None;
    }
    blocks.sort_unstable_by_key(|b| b.0);
    metal_source(file, blocks.into_iter().map(|(_, line, s)| (line, s)))
}

pub fn metal_source<'a>(file: &str, blocks: impl Iterator<Item = (i64, &'a str)>) -> Option<String> {
    let mut text = include_str!("header.metal").to_owned();
    for (line, s) in blocks {
        writeln!(text, "#line {line} \"{file}\"\n{s}").ok()?;
    }
    Some(text)
}

pub fn embed_library(doc: &mut Document, file: &str) -> Result<(), String> {
    if let Some(text) = source(doc, file) {
        let bytes = build(&text, file)?;
        doc.meta.set("shaderLibrary", Value::String(crate::standard::base64_encode(&bytes).into()));
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn build(_: &str, _: &str) -> Result<Vec<u8>, String> {
    Err("Embedding Metal shaders requires the macOS Metal toolchain".into())
}

#[cfg(any(target_os = "macos", test))]
fn first_error(log: &str, file: &str) -> Option<String> {
    let (line, column, message) = diagnostic(log, file)?;
    Some(format!("{line}:{column}: Metal: {message}"))
}

pub fn diagnostic<'a>(log: &'a str, file: &str) -> Option<(i64, i64, &'a str)> {
    for (start, _) in log.match_indices(file) {
        let Some(at) = log[start + file.len()..].strip_prefix(':') else { continue };
        let Some((line, rest)) = at.split_once(':') else { continue };
        let Some((column, message)) = rest.split_once(": error: ") else { continue };
        if [line, column].iter().all(|text| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())) {
            let line = line.parse::<i64>().unwrap_or(0);
            let column = column.parse::<i64>().unwrap_or(0);
            return Some((line, column, message.split('\n').next().unwrap_or_default()));
        }
    }
    None
}

#[cfg(target_os = "macos")]
pub fn build(text: &str, file: &str) -> Result<Vec<u8>, String> {
    use std::{
        fs,
        os::unix::fs::DirBuilderExt,
        path::Path,
        process::Command,
        sync::atomic::{AtomicU64, Ordering},
    };
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let request = NEXT.fetch_add(1, Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("loomc-{}-{request}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&folder).map_err(|e| e.to_string())?;
    let run = |args: &[&str], input: &Path, output: &Path| {
        let result = Command::new("/usr/bin/xcrun")
            .args(["-sdk", "macosx"])
            .args(args)
            .arg(input)
            .arg("-o")
            .arg(output)
            .output()
            .map_err(|e| e.to_string())?;
        if !result.status.success() {
            return Err(String::from_utf8_lossy(&result.stderr).trim().to_owned());
        }
        Ok(())
    };
    let result = (|| {
        let metal = folder.join("shaders.metal");
        let air = folder.join("shaders.air");
        let lib = folder.join("shaders.metallib");
        fs::write(&metal, text).map_err(|e| e.to_string())?;
        run(&["metal", "-ffast-math", "-c"], &metal, &air).map_err(|log| first_error(&log, file).unwrap_or(log))?;
        run(&["metallib"], &air, &lib)?;
        fs::read(lib).map_err(|e| e.to_string())
    })();
    let _ = fs::remove_dir_all(&folder);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metal_diagnostic_uses_document_location() {
        let log = "test.loom:1:3: warning: foo\ntest.loom:4:8: error: invalid type\nother.loom:9:0: error: second";
        assert_eq!(first_error(log, "test.loom").as_deref(), Some("4:8: Metal: invalid type"));
        assert_eq!(first_error(log, "file.loom"), None);
    }
}
