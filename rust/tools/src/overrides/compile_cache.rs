//! Port of `Sources/LoomUI/Portable/OverrideCompileCache.swift`: compiled override screens kept by screen id,
//! until the source, the prelude, the trust, the libraries or anything a module import answers changes.
//!
//! The compiler is an argument: the cache is generic over the document it keeps. One compile per id runs at a
//! time; another caller for the same id waits and then finds the answer.

use loom_compiler::{ModuleSource, Trust};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    sync::{Condvar, Mutex, MutexGuard},
};

pub const MAXIMUM_ENTRIES: usize = 128;
pub const SOURCE_BYTES: usize = 1 << 20;
pub const STATE_BYTES: usize = 16 << 20;
pub const LARGEST_IMPORTS: usize = 4 * SOURCE_BYTES;

/// `LoomCompilation.Failure`: a compile error; a transient one is never kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    pub transient: bool,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub type Answer = Result<ModuleSource, String>;
pub type Modules<'a> = &'a dyn Fn(&str, Option<&str>) -> Answer;

#[derive(Clone)]
struct Import {
    path: String,
    importer: Option<String>,
    answer: Answer,
}

fn same_answer(a: &Answer, b: &Answer) -> bool {
    match (a, b) {
        (Ok(a), Ok(b)) => a.id == b.id && a.text == b.text,
        (Err(a), Err(b)) => a == b,
        _ => false,
    }
}

impl Import {
    fn new(path: &str, importer: Option<&str>, modules: Modules) -> Self {
        Self {
            path: path.to_owned(),
            importer: importer.map(str::to_owned),
            answer: modules(path, importer),
        }
    }

    fn size(&self) -> usize {
        self.answer.as_ref().map_or(0, |source| source.text.len())
    }

    fn repeats(&self, other: &Import) -> bool {
        self.path == other.path
            && self.importer == other.importer
            && same_answer(&self.answer, &other.answer)
    }
}

struct Entry<D> {
    source: Vec<u8>,
    source_id: Option<String>,
    size: usize,
    prelude: Option<String>,
    trust: Trust,
    refuses_sensitive: bool,
    libraries: BTreeMap<String, String>,
    imports: Option<Vec<Import>>,
    result: Result<D, Failure>,
}

fn has_answers(imports: &Option<Vec<Import>>, modules: Option<Modules>) -> bool {
    match (imports, modules) {
        (Some(imports), Some(modules)) => imports.iter().all(|import| {
            same_answer(
                &modules(&import.path, import.importer.as_deref()),
                &import.answer,
            )
        }),
        (imports, modules) => imports.is_none() && modules.is_none(),
    }
}

struct Inner<D> {
    busy: BTreeSet<String>,
    entries: BTreeMap<String, Entry<D>>,
    order: Vec<String>,
    source_bytes: usize,
    compile_count: usize,
}

pub struct CompileCache<D> {
    inner: Mutex<Inner<D>>,
    done: Condvar,
}

impl<D> Default for CompileCache<D> {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner {
                busy: BTreeSet::new(),
                entries: BTreeMap::new(),
                order: Vec::new(),
                source_bytes: 0,
                compile_count: 0,
            }),
            done: Condvar::new(),
        }
    }
}

/// What a compile depends on besides the source and the module answers.
#[derive(Clone, Debug)]
pub struct Inputs<'a> {
    pub source: &'a [u8],
    pub prelude: Option<&'a str>,
    pub trust: Trust,
    pub refuses_sensitive: bool,
    pub libraries: &'a BTreeMap<String, String>,
    pub source_id: Option<&'a str>,
}

impl<D: Clone> CompileCache<D> {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Inner<D>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn compiles(&self) -> usize {
        self.lock().compile_count
    }

    pub fn document(
        &self,
        id: &str,
        inputs: &Inputs,
        modules: Option<Modules>,
        compile: impl FnOnce(Option<Modules>) -> Result<D, Failure>,
    ) -> Result<D, Failure> {
        let mut inner = self.lock();
        while inner.busy.contains(id) {
            inner = self.done.wait(inner).unwrap_or_else(|e| e.into_inner());
        }
        inner.busy.insert(id.to_owned());
        let hit = inner
            .entries
            .get(id)
            .filter(|entry| {
                entry.trust == inputs.trust
                    && entry.refuses_sensitive == inputs.refuses_sensitive
                    && entry.prelude.as_deref() == inputs.prelude
                    && entry.source_id.as_deref() == inputs.source_id
                    && entry.source == inputs.source
                    && entry.libraries == *inputs.libraries
            })
            .map(|entry| (entry.imports.clone(), entry.result.clone()));
        drop(inner);
        let release = Release { cache: self, id };
        if let Some((imports, result)) = hit {
            if has_answers(&imports, modules) {
                drop(release);
                return result;
            }
        }
        let imports: RefCell<Vec<Import>> = RefCell::new(Vec::new());
        let result = match modules {
            Some(modules) => {
                let recording = |path: &str, importer: Option<&str>| -> Answer {
                    let next = Import::new(path, importer, modules);
                    let answer = next.answer.clone();
                    let mut seen = imports.borrow_mut();
                    if !seen.iter().any(|earlier| next.repeats(earlier)) {
                        seen.push(next);
                    }
                    answer
                };
                compile(Some(&recording))
            }
            None => compile(None),
        };
        let imports = imports.into_inner();
        let imported: usize = imports.iter().map(Import::size).sum();
        let size = inputs.source.len() + inputs.prelude.map_or(0, str::len) + imported;
        let mut inner = self.lock();
        inner.compile_count += 1;
        if let Some(previous) = inner.entries.remove(id) {
            inner.source_bytes -= previous.size;
            inner.order.retain(|earlier| earlier != id);
        }
        let transient = matches!(&result, Err(failure) if failure.transient);
        if !transient && imported <= LARGEST_IMPORTS && size <= STATE_BYTES {
            while inner.order.len() >= MAXIMUM_ENTRIES || inner.source_bytes + size > STATE_BYTES {
                let oldest = inner.order.remove(0);
                let removed = inner.entries.remove(&oldest).map_or(0, |entry| entry.size);
                inner.source_bytes -= removed;
            }
            inner.order.push(id.to_owned());
            inner.source_bytes += size;
            inner.entries.insert(
                id.to_owned(),
                Entry {
                    source: inputs.source.to_vec(),
                    source_id: inputs.source_id.map(str::to_owned),
                    size,
                    prelude: inputs.prelude.map(str::to_owned),
                    trust: inputs.trust,
                    refuses_sensitive: inputs.refuses_sensitive,
                    libraries: inputs.libraries.clone(),
                    imports: modules.map(|_| imports),
                    result: result.clone(),
                },
            );
        }
        drop(inner);
        drop(release);
        result
    }
}

/// Marks the id free again and wakes the callers waiting for it, however the compile ends.
struct Release<'a, D> {
    cache: &'a CompileCache<D>,
    id: &'a str,
}

impl<D> Drop for Release<'_, D> {
    fn drop(&mut self) {
        let mut inner = self.cache.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.busy.remove(self.id);
        self.cache.done.notify_all();
    }
}
