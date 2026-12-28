use crate::{
    Value,
    arguments::Arguments,
    files,
    protocol::{encode, object},
    runner::strings,
};
use loom_compiler::{Lexer, TokenKind};
use loom_strings::{canonical, order};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
};

struct Quoted {
    tails: Vec<String>,
    indices: [Vec<usize>; 256],
    empty: Vec<usize>,
}
impl Quoted {
    fn new(inputs: impl Iterator<Item = String>) -> Self {
        let tails: Vec<_> = inputs.map(|s| canonical(&s).into_owned()).collect();
        let mut indices: [Vec<usize>; 256] = std::array::from_fn(|_| vec![]);
        let mut empty = vec![];
        for (i, s) in tails.iter().enumerate() {
            if let Some(&b) = s.as_bytes().first() {
                indices[b as usize].push(i)
            } else {
                empty.push(i)
            }
        }
        Self {
            tails,
            indices,
            empty,
        }
    }
    fn found(&self, source: &str) -> Vec<bool> {
        let mut hits = vec![false; self.tails.len()];
        let normalized = if source.is_ascii() {
            std::borrow::Cow::Borrowed(source)
        } else {
            canonical(source)
        };
        for (i, _) in normalized.match_indices('"') {
            let tail = &normalized[i + 1..];
            for &k in &self.empty {
                hits[k] = true
            }
            if let Some(&first) = tail.as_bytes().first() {
                for &k in &self.indices[first as usize] {
                    if !hits[k] && tail.starts_with(&self.tails[k]) {
                        hits[k] = true
                    }
                }
            }
        }
        hits
    }
}

pub(crate) fn matching<'a>(
    query: &str,
    table: &'a HashMap<String, String>,
    limit: usize,
) -> Vec<(&'a str, &'a str)> {
    let compact = canonical(&query.to_lowercase()).into_owned();
    let words: Vec<_> = compact
        .split([' ', '.'])
        .filter(|s| !s.is_empty())
        .collect();
    if words.is_empty() || limit == 0 {
        return vec![];
    }
    let mut strong = 0;
    let mut matches = vec![];
    'entry: for (name, text) in table {
        let lower = name.to_lowercase();
        let key = canonical(&lower);
        let prefix = key.starts_with(&compact);
        let mut value = None;
        for &word in &words {
            if !key.contains(word) {
                if strong >= limit && !prefix {
                    continue 'entry;
                }
                let body =
                    value.get_or_insert_with(|| canonical(&text.to_lowercase()).into_owned());
                if !body.contains(word) {
                    continue 'entry;
                }
            }
        }
        let rank = if prefix {
            0
        } else if value.is_none() {
            1
        } else {
            2
        };
        if rank < 2 {
            strong += 1
        }
        matches.push((
            rank,
            canonical(name).chars().count(),
            name.as_str(),
            text.as_str(),
        ))
    }
    let by_rank = |a: &(usize, usize, &str, &str), b: &(usize, usize, &str, &str)| {
        (a.0, a.1).cmp(&(b.0, b.1)).then_with(|| order(a.2, b.2))
    };
    if matches.len() > limit {
        matches.select_nth_unstable_by(limit, by_rank);
        matches.truncate(limit)
    }
    matches.sort_unstable_by(by_rank);
    matches.into_iter().map(|(_, _, k, v)| (k, v)).collect()
}
fn plural(source: &str, base: &str) -> bool {
    source.match_indices("l10nPlural").any(|(offset, name)| {
        if source[..offset]
            .chars()
            .next_back()
            .is_some_and(|c| c == '_' || c.is_alphanumeric())
        {
            return false;
        }
        source[offset + name.len()..]
            .trim_start()
            .strip_prefix('(')
            .and_then(|s| s.trim_start().strip_prefix('"'))
            .and_then(|s| s.strip_prefix(base))
            .is_some_and(|s| s.starts_with('"'))
    })
}
struct Screen {
    id: String,
    file: String,
    keys: Vec<usize>,
    imports: Vec<String>,
    hosts: Vec<String>,
    libraries: Vec<String>,
}
fn relative(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .unwrap_or(file)
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}
fn swift(root: &Path) -> Vec<PathBuf> {
    let mut result = vec![];
    let mut pending = vec![root.to_owned()];
    while let Some(folder) = pending.pop() {
        let Ok(files) = fs::read_dir(folder) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            let Ok(kind) = file.file_type() else { continue };
            if file.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if kind.is_dir()
                && !matches!(
                    file.file_name().to_str(),
                    Some("submodules" | "third-party" | "node_modules")
                )
            {
                pending.push(path)
            } else if kind.is_file() && path.extension().is_some_and(|s| s == "swift") {
                result.push(path)
            }
        }
    }
    result.sort_unstable();
    result
}
fn scan(root: &Path, paths: Vec<PathBuf>, screens: &mut [Screen], indices: &[usize]) {
    let ids = Quoted::new(indices.iter().map(|&i| format!("{}\"", screens[i].id)));
    let modules = indices
        .iter()
        .flat_map(|&i| screens[i].imports.iter().cloned())
        .collect::<BTreeSet<_>>();
    let libraries = Quoted::new(modules.iter().map(|k| format!("{k}.")));
    for file in paths {
        let Ok(source) = fs::read_to_string(&file) else {
            continue;
        };
        let can_implement = !modules.is_empty()
            && (file.to_string_lossy().ends_with("LoomLibrary.swift")
                || source.contains(".implement"));
        let implemented = if can_implement {
            modules
                .iter()
                .zip(libraries.found(&source))
                .filter_map(|(k, found)| found.then_some(k))
                .collect::<BTreeSet<_>>()
        } else {
            BTreeSet::new()
        };
        for (&i, host) in indices.iter().zip(ids.found(&source)) {
            let s = &mut screens[i];
            if host {
                s.hosts.push(relative(root, &file))
            }
            if s.imports.iter().any(|lib| implemented.contains(lib)) {
                s.libraries.push(relative(root, &file))
            }
        }
    }
}
fn list(s: &[String]) -> Value {
    Value::list(s.iter().map(|s| Value::string(s)).collect())
}
pub fn find(
    root: &Path,
    query: &str,
    table: &HashMap<String, String>,
    host_paths: &[&str],
    json: bool,
) -> Result<(String, bool), String> {
    let found = matching(query, table, 15);
    let ok = !found.is_empty();
    let mut screens = vec![];
    if ok {
        let plurals = found
            .iter()
            .enumerate()
            .filter_map(|(i, (key, _))| {
                key.strip_suffix("_one")
                    .or_else(|| key.strip_suffix("_other"))
                    .map(|base| (i, base))
            })
            .collect::<Vec<_>>();
        let quoted = Quoted::new(
            found
                .iter()
                .map(|(k, _)| *k)
                .chain(plurals.iter().map(|(_, base)| *base))
                .map(|k| format!("{k}\"")),
        );
        let mut packages = BTreeMap::<PathBuf, Vec<usize>>::new();
        for (id, file) in files::screens(root, true) {
            let Ok(source) = fs::read_to_string(&file) else {
                continue;
            };
            let hits = quoted.found(&source);
            let mut keys = (0..found.len()).filter(|&i| hits[i]).collect::<Vec<_>>();
            for (&(i, base), &hit) in plurals.iter().zip(&hits[found.len()..]) {
                if hit && !hits[i] && plural(&source, base) {
                    keys.push(i)
                }
            }
            if keys.is_empty() {
                continue;
            }
            let tokens = Lexer::new(&source, 0, 1)
                .tokens()
                .map_err(|e| e.to_string())?;
            let imports = tokens
                .windows(2)
                .filter_map(|pair| match (&pair[0].kind, &pair[1].kind) {
                    (TokenKind::Ident(s), TokenKind::Ident(lib)) if s == "import" => {
                        Some(lib.to_string())
                    }
                    _ => None,
                })
                .collect();
            if let Some(pkg) = file.ancestors().nth(3) {
                packages
                    .entry(pkg.to_owned())
                    .or_default()
                    .push(screens.len())
            }
            screens.push(Screen {
                id,
                file: relative(root, &file),
                keys,
                imports,
                hosts: vec![],
                libraries: vec![],
            });
        }
        for (package, indices) in packages {
            scan(root, swift(&package), &mut screens, &indices)
        }
        if !screens.is_empty() {
            let indices = (0..screens.len()).collect::<Vec<_>>();
            scan(
                root,
                host_paths
                    .iter()
                    .flat_map(|path| swift(&root.join(path)))
                    .collect(),
                &mut screens,
                &indices,
            );
        }
    }
    let mut lines = vec![];
    let mut matches = vec![];
    for (i, (key, text)) in found.into_iter().enumerate() {
        let linked = screens.iter().filter(|s| s.keys.contains(&i));
        if json {
            let rows = linked
                .map(|s| {
                    object([
                        ("id", Value::string(&s.id)),
                        ("file", Value::string(&s.file)),
                        ("hosts", list(&s.hosts)),
                        ("libraries", list(&s.libraries)),
                        ("imports", list(&s.imports)),
                    ])
                })
                .collect();
            matches.push(object([
                ("key", Value::string(key)),
                ("text", Value::string(text)),
                ("screens", Value::list(rows)),
            ]))
        } else {
            lines.push(format!("{key} — {text}"));
            for s in linked {
                lines.push(format!("  {}", s.file));
                lines.extend(
                    s.hosts
                        .iter()
                        .chain(&s.libraries)
                        .map(|path| format!("    {path}")),
                )
            }
        }
    }
    let text = if json {
        encode(&object([
            ("matches", Value::list(matches)),
            ("ok", Value::Bool(ok)),
        ]))
    } else if ok {
        lines.join("\n")
    } else {
        "No localization matches".into()
    };
    Ok((text, ok))
}

pub fn command(args: &[String]) -> Result<(String, bool), String> {
    let parsed = Arguments::parse("find", args, &["--repo", "--profile"], &[])?;
    let config = parsed.environment()?.discover_repository()?;
    let root = config
        .root
        .as_deref()
        .filter(|_| !parsed.words.is_empty())
        .ok_or("loomc find requires visible text and a repository")?;
    let query = parsed.words.join(" ");
    if config
        .profile
        .as_ref()
        .is_some_and(|p| p.name == "Telegram")
    {
        find(
            root,
            &query,
            &strings::telegram(root),
            &["Telegram-Mac/packages-integration"],
            parsed.json,
        )
    } else {
        find(root, &query, &HashMap::new(), &[], parsed.json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{json, protocol::Fields};
    #[test]
    fn quoted_prefixes_match_full_search() {
        let names = [
            "a\"", "ab\"", "K\"", "a.b\"", "lib.", "a;", "é\"", "\"", "", "ba",
        ];
        let pieces = [
            "\"",
            "\"",
            "a",
            "b",
            "K",
            "K",
            ".",
            "lib",
            ";",
            ";",
            "`",
            "é",
            "é",
            "́",
            "‍",
            "️",
            "؀",
            "Ж",
            "👩‍👧",
            "\r\n",
            "\n",
            "\0",
        ];
        let ascii = pieces
            .iter()
            .copied()
            .filter(|s| s.is_ascii())
            .collect::<Vec<_>>();
        let search = Quoted::new(names.iter().map(|s| s.to_string()));
        let mut state = 1747u64;
        let mut next = |limit: usize| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((state >> 33) % (limit as u64)) as usize
        };
        let mut total = 0;
        for round in 0..20000 {
            let kinds = if round % 2 == 0 {
                &ascii[..]
            } else {
                &pieces[..]
            };
            let source = (0..next(12))
                .map(|_| kinds[next(kinds.len())])
                .collect::<String>();
            let expected = names.map(|s| canonical(&source).contains(&format!("\"{s}")));
            assert_eq!(search.found(&source), expected, "{source:?}");
            total += expected.iter().filter(|v| **v).count()
        }
        assert!(total > 5000)
    }
    #[test]
    fn rank_length_key_and_unicode_matches() {
        let table = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|&(k, v)| (k.into(), v.into()))
                .collect::<HashMap<_, _>>()
        };
        let items = [
            ("CHAT", "root"),
            ("chat.a", "first"),
            ("chat.b", "second"),
            ("zchat", "inside"),
            ("a", "Chat"),
            ("b", "CHAT"),
            ("x", "none"),
        ];
        let strings = table(&items);
        for limit in [0, 1, 2, 3, 4, 5, 6, 7, usize::MAX] {
            assert_eq!(matching("cHaT", &strings, limit), items[..limit.min(6)])
        }
        assert!(matching(" ... ", &strings, 15).is_empty());
        let items = [
            ("É.chat", "first"),
            ("x.chat.é", "second"),
            ("a", "é chat"),
            ("é", "Chat"),
            ("chat", "missing"),
        ];
        let strings = table(&items);
        assert_eq!(matching("é.CHAT", &strings, 4), items[..4]);
        assert_eq!(matching("É.Chat", &strings, 2), items[..2])
    }
    #[test]
    fn find_links_hosts_libraries_and_plural_keys() {
        let root = std::env::temp_dir().join(format!("loom-find-{}", std::process::id()));
        let pkg = root.join("packages/Sample/Sources/Sample");
        let loom = pkg.join("Loom");
        let app = root.join("App");
        fs::create_dir_all(&loom).unwrap();
        fs::create_dir_all(&app).unwrap();
        for name in ["alpha", "beta", "gamma", "delta"] {
            fs::write(
                loom.join(format!("{name}.loom")),
                "import sample\nText(l10n(\"Sample.Title\"))\n",
            )
            .unwrap()
        }
        fs::write(
            pkg.join("Local.swift"),
            r#"let id = "alpha"; bridge.implement("sample.load")"#,
        )
        .unwrap();
        fs::write(
            app.join("A.swift"),
            r#"let ids = ["alpha", "beta", "gamma", "delta"]"#,
        )
        .unwrap();
        fs::write(
            app.join("NonASCII.swift"),
            r#"let label = "Привет"; let id = "beta""#,
        )
        .unwrap();
        fs::write(
            app.join("SampleLoomLibrary.swift"),
            r#"let fn = "sample.load""#,
        )
        .unwrap();
        fs::write(app.join("Unreadable.swift"), [255]).unwrap();
        let strings = HashMap::from([
            ("Sample.Title".into(), "Shared heading".into()),
            ("Chat.Members_one".into(), "%d member".into()),
            ("Chat.Members_other".into(), "%d members".into()),
        ]);
        let lookup = |query, json| find(&root, query, &strings, &["App"], json).unwrap();
        let (text, ok) = lookup("Shared heading", true);
        assert!(ok);
        let data = json::parse(&text).unwrap();
        let matches = data.field("matches").as_list().unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].string("key"), Some("Sample.Title"));
        let pages = matches[0].field("screens").as_list().unwrap();
        assert_eq!(
            pages
                .iter()
                .filter_map(|p| p.string("id"))
                .collect::<Vec<_>>(),
            ["alpha", "beta", "delta", "gamma"]
        );
        assert_eq!(
            pages[0].string("file"),
            Some("packages/Sample/Sources/Sample/Loom/alpha.loom")
        );
        let read = |i: usize, k: &str| {
            pages[i]
                .field(k)
                .as_list()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            read(0, "hosts"),
            ["packages/Sample/Sources/Sample/Local.swift", "App/A.swift"]
        );
        assert_eq!(
            read(0, "libraries"),
            [
                "packages/Sample/Sources/Sample/Local.swift",
                "App/SampleLoomLibrary.swift"
            ]
        );
        assert_eq!(read(0, "imports"), ["sample"]);
        assert_eq!(read(1, "hosts"), ["App/A.swift", "App/NonASCII.swift"]);
        let plain = lookup("Shared heading", false);
        assert!(
            plain.1
                && plain.0.contains("Sample.Title — Shared heading")
                && plain
                    .0
                    .contains("  packages/Sample/Sources/Sample/Loom/alpha.loom")
        );
        assert_eq!(
            lookup("Unmatched title", false),
            ("No localization matches".into(), false)
        );
        assert!(
            command(&["Shared heading".into()])
                .unwrap_err()
                .contains("requires visible text and a repository")
        );
        for (name, source) in [
            ("plural", r#"Text(l10nPlural("Chat.Members", 3))"#),
            (
                "spaced",
                r#"Text("\(l10nPlural( "Chat.Members", 3)) online")"#,
            ),
            ("full", r#"Text(l10nPlural("Chat.Members_other", 3))"#),
            ("title", r#"Text(l10n("Chat.Members"))"#),
            ("longer", r#"Text(l10nPlural("Chat.MembersOnline", 3))"#),
        ] {
            fs::write(loom.join(format!("{name}.loom")), source).unwrap()
        }
        let data = json::parse(&lookup("member", true).0).unwrap();
        let matches = data.field("matches").as_list().unwrap();
        assert_eq!(matches.len(), 2);
        for (i, expected) in ["plural,spaced", "full,plural,spaced"].iter().enumerate() {
            assert_eq!(
                matches[i]
                    .field("screens")
                    .as_list()
                    .unwrap()
                    .iter()
                    .filter_map(|p| p.string("id"))
                    .collect::<Vec<_>>()
                    .join(","),
                *expected
            )
        }
        fs::remove_dir_all(root).unwrap()
    }
}
