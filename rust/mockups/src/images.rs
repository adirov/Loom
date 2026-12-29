use super::folder::{MockupFolder, is_valid_name};
use std::path::PathBuf;

pub const IMAGE_PREFIX: &str = "mockup:";

/// The file of a `mockup:` image name inside the folder, when the name is valid and the file exists.
pub fn image_path(folder: &MockupFolder, name: &str) -> Option<PathBuf> {
    let file = name.strip_prefix(IMAGE_PREFIX)?;
    if !is_valid_name(file) {
        return None;
    }
    let path = folder.directory().join(file);
    path.exists().then_some(path)
}

/// Whether the source owns the image name: its own prefix, or what the fallback handles.
pub fn image_handled(name: &str, fallback: Option<&dyn Fn(&str) -> bool>) -> bool {
    name.starts_with(IMAGE_PREFIX) || fallback.is_some_and(|handles| handles(name))
}
