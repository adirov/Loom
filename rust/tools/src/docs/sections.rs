use super::{page, topics};
pub use loom_compiler::documentation::{clip, names, section, sections};
use loom_compiler::documentation::lookup::{self, Miss};

pub fn grep(query: &str, libraries: &str) -> Option<String> {
    grep_with(query, libraries, std::iter::empty())
}
pub fn grep_with<'a>(
    query: &str,
    libraries: &'a str,
    extra: impl Iterator<Item = (&'a str, &'a str)>,
) -> Option<String> {
    let topics = topics();
    let search: Vec<_> = topics
        .iter()
        .filter_map(|&id| page(id).map(|text| (id, text)))
        .chain([("libraries", libraries)])
        .chain(extra)
        .collect();
    lookup::grep(query, &topics, &search, 4000, 40, Miss::Explain)
}
