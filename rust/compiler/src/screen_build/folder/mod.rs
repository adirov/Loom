mod cache;
mod files;

use super::{CompiledScreen, ScreenHeader, cache_inputs};
use crate::command::driver::{Profile, source_identifier};
use cache::CacheRecord;
pub use cache::prelude_inputs;
use std::{collections::HashMap, fs, io, path::Path};

#[derive(Default, Debug)]
pub struct FolderResult {
    pub compiled: Vec<String>,
    pub sources: usize,
    pub screens: Vec<ScreenHeader>,
    pub errors: Vec<String>,
}

fn names(source: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(source)? {
        let name = entry?.file_name().into_string().map_err(|_| io::Error::other("invalid file name"))?;
        if !name.starts_with('.') && !name.ends_with(".loomb") {
            names.push(name);
        }
    }
    names.sort_by(|a, b| loom_strings::order(a, b));
    Ok(names)
}

fn cached(
    record_file: &Path,
    source: &Path,
    binary: &Path,
    output: &Path,
    prelude: &HashMap<String, super::Input>,
) -> Option<Option<ScreenHeader>> {
    let record = CacheRecord::decode(record_file)?;
    if !record.matches(&source_identifier(&source.canonicalize().ok()?), prelude) {
        return None;
    }
    if !record.module {
        use std::io::Read;
        let file = crate::command::driver::open(binary).ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() || metadata.len() > 16 << 20 {
            return None;
        }
        let mut data = Vec::with_capacity(metadata.len() as usize);
        file.take((16 << 20) + 1).read_to_end(&mut data).ok()?;
        if data.len() > 16 << 20 {
            return None;
        }
        files::write(output, &data).ok()?;
    }
    Some(record.header)
}

fn save(
    compiled: CompiledScreen,
    record_file: &Path,
    binary: &Path,
    output: &Path,
    prelude: &HashMap<String, super::Input>,
) -> io::Result<Option<ScreenHeader>> {
    let mut inputs = cache_inputs(compiled.inputs);
    if !prelude.is_empty() {
        for name in std::iter::once("").chain(compiled.families.iter().map(String::as_str)) {
            if let Some(input) = prelude.get(&format!("prelude:{name}")) {
                inputs.push(input.clone());
            }
        }
    }
    let module = compiled.binary.is_none();
    if let Some(bytes) = compiled.binary {
        files::write(binary, &bytes)?;
        files::write(output, &bytes)?;
    } else {
        files::remove(binary)?;
    }
    let record = CacheRecord { inputs, module, header: compiled.header };
    files::write(record_file, &record.encode())?;
    Ok(record.header)
}

fn prepare(source: &Path, output: &Path, cache: &Path, identity: &str, names: &[String]) -> io::Result<()> {
    let identity_file = cache.join("identity");
    if fs::read_to_string(&identity_file).as_deref().ok() != Some(identity) {
        files::remove(cache)?;
    }
    files::remove(output)?;
    files::settled(|| fs::create_dir_all(output))?;
    files::settled(|| fs::create_dir_all(cache))?;
    files::write(&identity_file, identity.as_bytes())?;
    for name in names {
        files::copy(&source.join(name), &output.join(name))?;
    }
    Ok(())
}

impl Profile {
    pub fn build_folder(
        &self,
        source: &Path,
        output: &Path,
        cache: &Path,
        identity: &str,
        validate: impl Fn(&[u8]) -> Result<(), String>,
    ) -> FolderResult {
        let (identity, prelude) = prelude_inputs(identity, self.prelude.as_ref());
        build_with(source, output, cache, &identity, &prelude, |file| self.compile_screen(file, &validate))
    }
}

pub fn build_with(
    source: &Path,
    output: &Path,
    cache: &Path,
    identity: &str,
    prelude: &HashMap<String, super::Input>,
    mut compile: impl FnMut(&Path) -> Result<CompiledScreen, String>,
) -> FolderResult {
    let mut result = FolderResult::default();
    let report = |path: &Path, e: io::Error| format!("{}: error: {e}", path.display());
    let build = || -> Result<_, String> {
        for target in [output, cache] {
            if files::overlaps(source, target).map_err(|e| report(source, e))? {
                return Err(format!(
                    "{}: error: build output and cache paths must not overlap the source folder",
                    target.display()
                ));
            }
        }
        let names = names(source).map_err(|e| report(source, e))?;
        let locks = files::locks(output, cache).map_err(|e| report(output, e))?;
        prepare(source, output, cache, identity, &names).map_err(|e| report(output, e))?;
        Ok((names, locks))
    };
    let (names, _locks) = match build() {
        Ok(prepared) => prepared,
        Err(error) => {
            result.errors.push(error);
            return result;
        }
    };
    for name in names {
        let Some(id) = name.strip_suffix(".loom") else { continue };
        if id.ends_with(".test") || id.ends_with(".mock") {
            continue;
        }
        result.sources += 1;
        let file = source.join(&name);
        let record = cache.join(format!("{id}.inputs"));
        let binary = cache.join(format!("{id}.loomb"));
        let target = output.join(format!("{id}.loomb"));
        if let Some(header) = cached(&record, &file, &binary, &target, prelude) {
            result.screens.extend(header);
            continue;
        }
        let compiled = files::remove(&record)
            .map_err(|e| report(&record, e))
            .and_then(|_| compile(&file));
        match compiled {
            Ok(compiled) => {
                result.compiled.push(name);
                match save(compiled, &record, &binary, &target, prelude) {
                    Ok(header) => result.screens.extend(header),
                    Err(e) => result.errors.push(report(output, e)),
                }
            }
            Err(e) => result.errors.push(e),
        }
    }
    if let Err(e) = files::write(&output.join("screens.json"), &ScreenHeader::manifest(&result.screens)) {
        result.errors.push(report(output, e));
    }
    result
}
