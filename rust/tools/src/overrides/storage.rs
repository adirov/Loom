//! Port of `Sources/LoomUI/Portable/OverrideStorage.swift` (the history store) and of the folder side of
//! `LoomScreenResolver` that it leans on: signed override files and their records.
//!
//! The store takes the folder and the clock as arguments; nothing here reads the time or the
//! environment by itself.

use super::{
    decoders::{SOURCE_BYTES, file_name, is_valid_id, is_valid_screen_id},
    history::{self, COMPONENTS_ID, History, Move, Version},
    merge::{self, MergeResult},
    record::{
        self, Base, Date, MAX_REQUEST, OverrideRecord, State, Versioning, bounded, join_requests,
        sha256_hex, sha256_text,
    },
    signing::{self, OverrideError, Signature, Signer},
};
use std::{
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

type Result<T> = std::result::Result<T, OverrideError>;

pub const OUTDATED_PREFIX: &str = "outdated: ";

fn io(error: std::io::Error) -> OverrideError {
    OverrideError::new(error.to_string())
}

/// The override folder: `<id>.loom` files, `components.loom`, and beside each a `.sig` and a `.record`.
#[derive(Clone, Default)]
pub struct Folder {
    pub directory: Option<PathBuf>,
    pub signer: Option<Rc<Signer>>,
    pub require_signatures: bool,
    pub versioning: Option<Versioning>,
    pub locked: Option<Rc<dyn Fn(&str) -> bool>>,
    pub now: Option<Rc<dyn Fn() -> Date>>,
}

pub fn signature_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".sig");
    PathBuf::from(name)
}

impl Folder {
    pub fn new(
        directory: impl Into<PathBuf>,
        signer: Option<Rc<Signer>>,
        require_signatures: bool,
    ) -> Self {
        Self {
            directory: Some(directory.into()),
            signer,
            require_signatures,
            ..Self::default()
        }
    }

    fn clock(&self) -> Date {
        self.now.as_ref().map_or(0.0, |now| now())
    }

    pub fn is_locked(&self, id: &str) -> bool {
        self.locked.as_ref().is_some_and(|locked| locked(id))
    }

    /// The `.loom` file of a screen, if there is one.
    pub fn override_path(&self, id: &str) -> Option<PathBuf> {
        let directory = self.directory.as_ref()?;
        if !is_valid_screen_id(id) || self.is_locked(id) {
            return None;
        }
        ["loom", "loomb"]
            .iter()
            .map(|ext| directory.join(format!("{id}.{ext}")))
            .find(|path| path.exists())
    }

    pub fn components_path(&self) -> Option<PathBuf> {
        self.directory
            .as_ref()
            .map(|directory| directory.join("components.loom"))
    }

    pub fn record_path(&self, id: &str) -> PathBuf {
        self.directory
            .clone()
            .unwrap_or_else(|| PathBuf::from("/nonexistent"))
            .join(format!("{id}.loom.{}", record::FILE_EXTENSION))
    }

    pub fn signature_of(&self, path: &Path, data: &[u8]) -> Signature {
        let Ok(sidecar) = fs::read(signature_path(path)) else {
            return Signature::Unsigned;
        };
        let Some(signer) = &self.signer else {
            return Signature::NoKey;
        };
        signer.verify(&file_name_of(path), data, &sidecar)
    }

    pub fn signature_of_file(&self, path: &Path) -> Signature {
        match fs::read(path) {
            Ok(data) => self.signature_of(path, &data),
            Err(_) => Signature::Unsigned,
        }
    }

    /// Why a file may not be used, or nil.
    pub fn rejection(&self, path: &Path, data: &[u8]) -> Option<String> {
        if path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_lowercase)
            .as_deref()
            != Some("loom")
        {
            return Some("only .loom source files are accepted".into());
        }
        if !self.require_signatures {
            return None;
        }
        match self.signature_of(path, data) {
            Signature::Signed => None,
            Signature::Unsigned => Some("not signed".into()),
            Signature::Mismatch => Some("signature does not match".into()),
            Signature::NoKey => Some("no signing key".into()),
        }
    }

    pub fn read_source(&self, path: &Path) -> Result<Vec<u8>> {
        let expected =
            || OverrideError::new("expected a regular Loom source file of at most 1 MiB");
        let info = fs::metadata(path).map_err(|_| expected())?;
        if !info.is_file() || info.len() > SOURCE_BYTES as u64 {
            return Err(expected());
        }
        fs::read(path).map_err(io)
    }

    pub fn tracks_versions(&self) -> bool {
        self.versioning.is_some()
    }

    pub fn current_base(&self, id: &str) -> Option<Base> {
        self.versioning
            .as_ref()
            .map(|versioning| versioning.base(id))
    }

    fn write(&self, data: &[u8], path: &Path) -> Result<()> {
        let signature = self
            .signer
            .as_ref()
            .and_then(|signer| signer.signature(&file_name_of(path), data));
        if signature.is_none() && self.require_signatures {
            return Err(OverrideError::new("no signing key"));
        }
        write_atomically(path, data)?;
        let sidecar = signature_path(path);
        match signature {
            Some(signature) => write_atomically(&sidecar, &signing::encode(&signature))?,
            None => {
                let _ = fs::remove_file(&sidecar);
            }
        }
        Ok(())
    }

    fn remove(&self, path: &Path) {
        let _ = fs::remove_file(path);
        let _ = fs::remove_file(signature_path(path));
    }

    /// Writes a screen's override with its record (when versions are tracked); a request joins the earlier ones.
    pub fn write_override(
        &self,
        id: &str,
        source: &str,
        request: &str,
        base_source: Option<&str>,
        state: State,
    ) -> Result<()> {
        let Some(directory) = self.directory.as_ref().filter(|_| is_valid_screen_id(id)) else {
            return Err(OverrideError::new("bad screen id"));
        };
        if self.is_locked(id) {
            return Err(OverrideError::new(format!(
                "{id} is a locked screen and can't be changed"
            )));
        }
        fs::create_dir_all(directory).map_err(io)?;
        let data = source.as_bytes();
        let metadata = if self.tracks_versions() {
            Some(
                self.make_record(id, source, data, request, base_source, state)
                    .encoded()?,
            )
        } else {
            None
        };
        self.write(data, &directory.join(format!("{id}.loom")))?;
        self.remove(&directory.join(format!("{id}.loomb")));
        match metadata {
            Some(metadata) => self.write(&metadata, &self.record_path(id))?,
            None => self.remove(&self.record_path(id)),
        }
        Ok(())
    }

    fn make_record(
        &self,
        id: &str,
        source: &str,
        data: &[u8],
        request: &str,
        base_source: Option<&str>,
        state: State,
    ) -> OverrideRecord {
        let now = self.clock();
        let previous = self.record(id);
        let diff = base_source
            .and_then(|base| merge::unified_diff(base, source, &format!("{id}.loom"), 3))
            .unwrap_or_default();
        OverrideRecord::new(
            id,
            self.current_base(id),
            &base_source.map(sha256_text).unwrap_or_default(),
            &sha256_hex(data),
            &join_requests(
                previous.as_ref().map_or("", |p| p.request.as_str()),
                request,
            ),
            &diff,
            previous.as_ref().map_or(now, |p| p.created),
            now,
            state,
        )
    }

    /// The record of a screen's override, when it is there, signed if signatures are required, and the screen's own.
    pub fn record(&self, id: &str) -> Option<OverrideRecord> {
        if self.directory.is_none() || !is_valid_screen_id(id) {
            return None;
        }
        let path = self.record_path(id);
        let info = fs::metadata(&path)
            .ok()
            .filter(|info| info.is_file() && info.len() <= record::MAX_BYTES as u64)?;
        let _ = info;
        let data = fs::read(&path).ok()?;
        if self.require_signatures && self.signature_of(&path, &data) != Signature::Signed {
            return None;
        }
        OverrideRecord::from_data(&data)
            .ok()
            .filter(|found| found.id == id)
    }

    pub fn write_record(&self, record: &OverrideRecord) -> Result<()> {
        let Some(directory) = self
            .directory
            .as_ref()
            .filter(|_| is_valid_screen_id(&record.id))
        else {
            return Err(OverrideError::new("bad screen id"));
        };
        fs::create_dir_all(directory).map_err(io)?;
        self.write(&record.encoded()?, &self.record_path(&record.id))
    }

    pub fn remove_override(&self, id: &str) -> Result<()> {
        let Some(directory) = self.directory.as_ref().filter(|_| is_valid_screen_id(id)) else {
            return Err(OverrideError::new("bad screen id"));
        };
        for ext in ["loom", "loomb"] {
            self.remove(&directory.join(format!("{id}.{ext}")));
        }
        self.remove(&self.record_path(id));
        Ok(())
    }

    pub fn write_components(&self, source: &str) -> Result<()> {
        let (Some(directory), Some(path)) = (self.directory.as_ref(), self.components_path())
        else {
            return Err(OverrideError::new("no override folder"));
        };
        fs::create_dir_all(directory).map_err(io)?;
        self.write(source.as_bytes(), &path)
    }

    pub fn remove_components(&self) -> Result<()> {
        let Some(path) = self.components_path() else {
            return Err(OverrideError::new("no override folder"));
        };
        self.remove(&path);
        Ok(())
    }

    /// Why a shown copy no longer fits the running screen, or nil (`outdated: ...`).
    pub fn version_problem(&self, id: &str, data: &[u8]) -> Option<String> {
        let current = self.current_base(id)?;
        let outdated = |reason: String| Some(format!("{OUTDATED_PREFIX}{reason}"));
        let Some(record) = self.record(id) else {
            return outdated("the change has no version record, so its base is unknown".into());
        };
        if record.source != sha256_hex(data) {
            return outdated("the change record belongs to another copy of the screen".into());
        }
        if !record.state.is_active() {
            return outdated(format!(
                "the change is waiting to be redone ({})",
                record.state.raw_value()
            ));
        }
        let Some(base) = record.base else {
            return outdated("the change was made against an unknown base".into());
        };
        if !base.is_same_screen(&current) {
            return outdated(format!(
                "the change was made for {}; the screen is now {}",
                base.summary(),
                current.summary()
            ));
        }
        None
    }

    /// The source of the screen's override when it is signed, fits the screen and has its record.
    pub fn active_override_source(&self, id: &str) -> Option<String> {
        let path = self
            .override_path(id)
            .filter(|path| path.extension().is_some_and(|e| e == "loom"))?;
        let data = self.read_source(&path).ok()?;
        if self.rejection(&path, &data).is_some() || self.version_problem(id, &data).is_some() {
            return None;
        }
        String::from_utf8(data).ok()
    }
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn write_atomically(path: &Path, data: &[u8]) -> Result<()> {
    let temporary = path.with_file_name(format!(".{}.tmp", file_name_of(path)));
    fs::write(&temporary, data).map_err(io)?;
    fs::rename(&temporary, path).map_err(io)
}

/// The change histories of a folder's screens: load, save, install a change, undo, redo, go to.
pub struct HistoryStore {
    pub folder: Folder,
    pub now: Rc<dyn Fn() -> Date>,
}

impl HistoryStore {
    pub fn new(folder: Folder, now: impl Fn() -> Date + 'static) -> Self {
        Self {
            folder,
            now: Rc::new(now),
        }
    }

    pub fn path(&self, id: &str) -> Option<PathBuf> {
        let directory = self.folder.directory.as_ref()?;
        is_valid_id(id).then(|| directory.join(file_name(id)))
    }

    /// The stored history; nil when there is none, an error when the file can't be trusted.
    pub fn load(&self, id: &str) -> Result<Option<History>> {
        let path = self
            .path(id)
            .ok_or_else(|| OverrideError::new("bad screen id"))?;
        let Ok(info) = fs::metadata(&path) else {
            return Ok(None);
        };
        if !info.is_file() || info.len() > history::MAX_BYTES as u64 {
            return Err(OverrideError::new(format!(
                "the change history of {id} is not a regular file of at most {} bytes",
                history::MAX_BYTES
            )));
        }
        let data = fs::read(&path).map_err(io)?;
        match self.folder.signature_of(&path, &data) {
            Signature::Signed => {}
            Signature::Mismatch => {
                return Err(OverrideError::new(format!(
                    "the change history of {id} failed its signature check"
                )));
            }
            Signature::Unsigned | Signature::NoKey => {
                if self.folder.require_signatures {
                    return Err(OverrideError::new(format!(
                        "the change history of {id} is not signed"
                    )));
                }
            }
        }
        let found = History::from_data(&data)?;
        if found.id != id {
            return Err(OverrideError::new(
                "the change history belongs to another screen",
            ));
        }
        Ok(Some(found))
    }

    pub fn history(&self, id: &str) -> Result<History> {
        match self.load(id)? {
            Some(stored) => Ok(stored),
            None => Ok(self.seeded(id)),
        }
    }

    /// The history, or a fresh one when the stored one can't be used.
    pub fn prepare(&self, id: &str) -> History {
        self.history(id).unwrap_or_else(|_| self.seeded(id))
    }

    /// A new history; a screen that already has an override starts with it as version 1.
    pub fn seeded(&self, id: &str) -> History {
        let date = (self.now)();
        let mut found = History::new(id, date);
        let Some(source) = self.shown_source(id) else {
            return found;
        };
        let record = if id == COMPONENTS_ID {
            None
        } else {
            self.folder.record(id)
        };
        let version = Version::new(
            1,
            record.as_ref().map_or("", |r| r.request.as_str()),
            record.as_ref().map_or(date, |r| r.updated),
            "Earlier change",
            &source,
        )
        .with_base(
            record.as_ref().and_then(|r| r.base.clone()),
            record.as_ref().map_or("", |r| r.base_source.as_str()),
            record.as_ref().map_or("", |r| r.diff.as_str()),
        );
        found.versions = vec![version];
        found.current = 1;
        found.created = date.min(record.as_ref().map_or(date, |r| r.created));
        found
    }

    /// The source of what is shown for a screen (or the components), when it can be trusted.
    pub fn shown_source(&self, id: &str) -> Option<String> {
        let path = if id == COMPONENTS_ID {
            self.folder.components_path()
        } else {
            self.folder.override_path(id)
        }?;
        if path.extension().is_none_or(|e| e != "loom") {
            return None;
        }
        let data = self.folder.read_source(&path).ok()?;
        if self.folder.rejection(&path, &data).is_some() {
            return None;
        }
        String::from_utf8(data).ok()
    }

    pub fn save(&self, history: &History) -> Result<()> {
        let (Some(directory), Some(path)) =
            (self.folder.directory.as_ref(), self.path(&history.id))
        else {
            return Err(OverrideError::new("no override folder"));
        };
        let data = history.encoded()?;
        let signature = self
            .folder
            .signer
            .as_ref()
            .and_then(|signer| signer.signature(&file_name_of(&path), &data));
        if signature.is_none() && self.folder.require_signatures {
            return Err(OverrideError::new("no signing key"));
        }
        fs::create_dir_all(directory).map_err(io)?;
        write_atomically(&path, &data)?;
        let sidecar = signature_path(&path);
        match signature {
            Some(signature) => write_atomically(&sidecar, &signing::encode(&signature))?,
            None => {
                let _ = fs::remove_file(&sidecar);
            }
        }
        Ok(())
    }

    /// Adds the installed `source` as the next version of `prior` and saves it.
    pub fn installed(
        &self,
        prior: &History,
        source: &str,
        request: &str,
        summary: &str,
        base_source: Option<&str>,
    ) -> Result<History> {
        let mut found = prior.clone();
        let is_screen = found.id != COMPONENTS_ID;
        let base = if is_screen {
            self.folder.current_base(&found.id)
        } else {
            None
        };
        let diff = if is_screen {
            base_source
                .and_then(|old| merge::unified_diff(old, source, &format!("{}.loom", found.id), 3))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let hash = if is_screen {
            base_source.map(sha256_text).unwrap_or_default()
        } else {
            String::new()
        };
        found.append(request, summary, source, (self.now)(), base, &hash, &diff);
        self.save(&found)?;
        Ok(found)
    }

    /// Moves a screen to version `number`: writes (or removes) what is shown, then records where it stands.
    /// `validate` returns a reason when the candidate source no longer fits the screen.
    pub fn restore(
        &self,
        id: &str,
        number: i64,
        base_source: Option<&str>,
        validate: impl Fn(&str) -> Option<String>,
    ) -> Result<History> {
        let mut found = self.history(id)?;
        if number == 0 {
            self.remove_shown(id)?;
        }
        if number == found.current {
            return Ok(found);
        }
        if number != 0 {
            let version = found
                .version(number)
                .ok_or_else(|| OverrideError::new(format!("{id} has no version {number}")))?
                .clone();
            let candidate = self.rebased(&version, id, base_source)?;
            if let Some(problem) = validate(&candidate) {
                return Err(OverrideError::new(format!(
                    "version {number} of {id} no longer fits the screen: {problem}"
                )));
            }
            if id == COMPONENTS_ID {
                self.folder.write_components(&candidate)?;
            } else {
                self.folder
                    .write_override(id, &candidate, "", base_source, State::Current)?;
                if self.folder.tracks_versions()
                    && let Some(mut record) = self.folder.record(id)
                {
                    record.request = bounded(&found.requests(number), MAX_REQUEST);
                    self.folder.write_record(&record)?;
                }
            }
        }
        found.current = number;
        self.save(&found)?;
        Ok(found)
    }

    pub fn remove_shown(&self, id: &str) -> Result<()> {
        if id == COMPONENTS_ID {
            self.folder.remove_components()
        } else {
            self.folder.remove_override(id)
        }
    }

    /// A version's source moved onto the screen as it is now: as it was, or merged with the update.
    pub fn rebased(
        &self,
        version: &Version,
        id: &str,
        base_source: Option<&str>,
    ) -> Result<String> {
        let (Some(current), Some(base)) = (
            self.folder.current_base(id).filter(|_| id != COMPONENTS_ID),
            version.base.as_ref(),
        ) else {
            return Ok(version.source.clone());
        };
        if base.is_same_screen(&current) {
            return Ok(version.source.clone());
        }
        let Some(new_base) = base_source else {
            return Err(OverrideError::new(format!(
                "the current source of {id} isn't available, so version {} can't be moved onto it",
                version.version
            )));
        };
        if version.base_source == sha256_text(new_base) {
            return Ok(version.source.clone());
        }
        let old_base = (!version.base_source.is_empty())
            .then(|| merge::reverse(&version.diff, &version.source))
            .flatten()
            .filter(|old| sha256_text(old) == version.base_source);
        let Some(old_base) = old_base else {
            return Err(OverrideError::new(format!(
                "version {} of {id} was made for an earlier screen whose source is unknown",
                version.version
            )));
        };
        match merge::merge(&old_base, &version.source, new_base) {
            MergeResult::Merged(merged) => Ok(merged),
            MergeResult::Conflict(count) => Err(OverrideError::new(format!(
                "version {} of {id} conflicts with {} of the updated screen",
                version.version,
                if count == 1 {
                    "1 part".to_owned()
                } else {
                    format!("{count} parts")
                }
            ))),
            MergeResult::TooDifferent => Err(OverrideError::new(format!(
                "the updated {id} is too different to move version {} onto it",
                version.version
            ))),
        }
    }

    /// Undo, redo or goto: the version a move lands on, restored.
    pub fn step(
        &self,
        id: &str,
        step: Move,
        base_source: Option<&str>,
        validate: impl Fn(&str) -> Option<String>,
    ) -> Result<History> {
        let target = self.history(id)?.target(step)?;
        self.restore(id, target, base_source, validate)
    }
}
