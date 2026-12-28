
pub mod command;
pub mod driver;
mod corpora;
mod files;
mod grammar;
mod models;
mod page;
mod rng;
mod samples;
mod vm;
#[cfg(test)]
mod tests;

pub use command::{handles, run};
pub use rng::Rng;

use loom_compiler::libraries::Libraries;
use loom_compiler::{Options, Trust, formatter};
use loom_runtime::model::Trust as PageTrust;
use std::sync::{LazyLock, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Decoder,
    Compiler,
    Vm,
    Runtime,
    Json,
    Regex,
    Date,
    ModelPayload,
    AudioPayload,
    Gltf,
    Shader,
    Spelling,
    Zstandard,
    SoundFile,
    Aseprite,
}

impl Target {
    pub const ALL: [Target; 15] = [
        Target::Decoder,
        Target::Compiler,
        Target::Vm,
        Target::Runtime,
        Target::Json,
        Target::Regex,
        Target::Date,
        Target::ModelPayload,
        Target::AudioPayload,
        Target::Gltf,
        Target::Shader,
        Target::Spelling,
        Target::Zstandard,
        Target::SoundFile,
        Target::Aseprite,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Target::Decoder => "decoder",
            Target::Compiler => "compiler",
            Target::Vm => "vm",
            Target::Runtime => "runtime",
            Target::Json => "json",
            Target::Regex => "regex",
            Target::Date => "date",
            Target::ModelPayload => "modelPayload",
            Target::AudioPayload => "audioPayload",
            Target::Gltf => "gltf",
            Target::Shader => "shader",
            Target::Spelling => "spelling",
            Target::Zstandard => "zstandard",
            Target::SoundFile => "soundFile",
            Target::Aseprite => "aseprite",
        }
    }

    pub fn named(name: &str) -> Option<Target> {
        Target::ALL.into_iter().find(|target| target.name() == name)
    }

    pub fn list(names: &str) -> Option<Vec<Target>> {
        let parts: Vec<&str> = names.split(',').filter(|part| !part.is_empty()).collect();
        let targets: Vec<Target> = parts.iter().filter_map(|part| Target::named(part)).collect();
        if targets.is_empty() || targets.len() != parts.len() { None } else { Some(targets) }
    }

    pub fn ported(self) -> bool {
        matches!(
            self,
            Target::Decoder
                | Target::Compiler
                | Target::Vm
                | Target::Runtime
                | Target::Json
                | Target::Regex
                | Target::Date
                | Target::AudioPayload
                | Target::Shader
                | Target::Spelling
                | Target::Zstandard
                | Target::SoundFile
                | Target::Aseprite
                | Target::ModelPayload
                | Target::Gltf
        )
    }

    pub fn extension(self) -> &'static str {
        match self {
            Target::Decoder => "loomb",
            Target::Compiler | Target::Runtime => "loom",
            Target::Vm | Target::Json | Target::Regex | Target::Date => "txt",
            Target::ModelPayload => "lmp",
            Target::AudioPayload => "tga",
            Target::Gltf => "glb",
            Target::Shader => "metal",
            Target::Spelling => "aff",
            Target::Zstandard => "zst",
            Target::SoundFile => "sound",
            Target::Aseprite => "ase",
        }
    }
}

const TOKENS: [&str; 73] = ["VStack", "HStack", "ZStack", "List", "ScrollView", "Grid", "Text", "Button", "Toggle", "Slider", "Image", "Spacer", "for", "in", "key", "if", "else", "on", "state", "component", "import", "format", "x", "y", "items", "=", "{", "}", "(", ")", "[", "]", ",", ":", ".", "$", "\"s\"", "\"\\(x)\"", "\"\\(", "1", "2.5", "-", "+", "*", "/", "%", "&&", "||", "!", "?", "??", "==", "<", "padding", "frame", "color", "emit", "content", "withAnimation", "append", "remove", "toggle", "range", "sort", "join", "l10n", "\n", " ", ";", "//", "/*", "*/", "#"];

pub(crate) fn strings() -> &'static [String] {
    static STRINGS: LazyLock<Vec<String>> = LazyLock::new(|| {
        let mut strings: Vec<String> = [
            "",
            "a",
            "Hello, World",
            "#ff0000",
            "#12345678",
            "**b** [l](x)",
            "%@ %1$@ {0}",
            "\u{1F600}\u{200D}",
        ]
        .map(String::from)
        .to_vec();
        strings.push("w".repeat(300));
        strings.extend(["checkmark", "../etc/passwd", "k", "p", "\n\t"].map(String::from));
        strings
    });
    &STRINGS
}

fn mutate(valid: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut bytes = valid.to_vec();
    if bytes.is_empty() {
        return bytes;
    }
    for _ in 0..1 + rng.below(8) {
        match rng.below(6) {
            0 => {
                let at = rng.below(bytes.len());
                bytes[at] = rng.below(256) as u8;
            }
            1 => {
                let at = rng.below(bytes.len());
                bytes[at] ^= 1 << rng.below(8);
            }
            2 => {
                if bytes.len() > 8 {
                    let from = 1 + rng.below(bytes.len() - 1);
                    bytes.truncate(from);
                }
            }
            3 => {
                let byte = rng.below(256) as u8;
                let at = rng.below(bytes.len());
                bytes.insert(at, byte);
            }
            4 => {
                let at = rng.below(bytes.len());
                let n = (bytes.len() - at).min(1 + rng.below(16));
                let slice = bytes[at..at + n].to_vec();
                let to = rng.below(bytes.len());
                bytes.splice(to..to, slice);
            }
            _ => {
                let at = rng.below(bytes.len());
                bytes[at] = rng.pick(&[0x00, 0x7f, 0x80, 0xff, 0xfe]);
            }
        }
    }
    bytes
}

fn token_soup(rng: &mut Rng) -> String {
    let count = 1 + rng.below(60);
    token_soup_from(rng, &TOKENS, count)
}

fn token_soup_from(rng: &mut Rng, tokens: &[&str], count: usize) -> String {
    let mut source = String::new();
    for _ in 0..count {
        source += rng.pick(tokens);
        if rng.chance(70) {
            source += " ";
        }
    }
    source
}

fn libraries() -> &'static Libraries {
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    LIBRARIES.get_or_init(Libraries::standard)
}

fn options(trust: Trust) -> Options<'static> {
    Options { trust, prelude: None, libraries: libraries(), resolver: None, source_id: None, lints: true, pixels: false }
}

#[derive(Default)]
struct HostCorpus {
    documents: Vec<Vec<u8>>,
    regressions: Vec<String>,
    prelude: Option<loom_compiler::Prelude>,
}

thread_local! {
    static HOST: std::cell::RefCell<HostCorpus> = Default::default();
}

impl HostCorpus {
    fn load(targets: &[Target], root: Option<&str>, directory: Option<&str>, prelude: Option<&str>) -> Self {
        let mut host = Self::default();
        let sources = targets.contains(&Target::Compiler) || targets.contains(&Target::Runtime);
        if !sources && !targets.contains(&Target::Decoder) {
            return host;
        }
        host.prelude = prelude.and_then(|text| loom_compiler::Prelude::parse(text).ok());
        let Some(root) = root.map(std::path::Path::new) else { return host };
        let read = |path: std::path::PathBuf| String::from_utf8(crate::files::bytes(&path, 1 << 20, true).ok()?).ok();
        if sources && let Some(directory) = directory && let Ok(entries) = std::fs::read_dir(root.join(directory)) {
            let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|s| s == "loom")).collect();
            paths.sort();
            host.regressions = paths.into_iter().filter_map(read).collect();
        }
        if targets.contains(&Target::Decoder) {
            let mut paths: Vec<_> = crate::files::screens(root, true).into_values().collect();
            paths.sort();
            let config = Options { prelude: host.prelude.as_ref(), ..options(Trust::App) };
            host.documents = paths.into_iter().filter_map(read)
                .filter_map(|source| loom_compiler::compile(&source, &config).ok())
                .filter_map(|compiled| compiled.document.encoded().ok())
                .collect();
        }
        host
    }
}

fn corpus() -> &'static [Vec<u8>] {
    static CORPUS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    CORPUS.get_or_init(|| {
        samples::SAMPLES
            .iter()
            .filter_map(|source| loom_compiler::compile(source, &options(Trust::App)).ok())
            .filter_map(|compiled| compiled.document.encoded().ok())
            .collect()
    })
}

fn is_multiple(iteration: i64, of: i64) -> bool {
    iteration % of == 0
}

pub fn input(target: Target, seed: u64, iteration: i64) -> Option<Vec<u8>> {
    let mut rng = Rng::new(seed, iteration);
    Some(match target {
        Target::Decoder => {
            let corpus = corpus();
            HOST.with_borrow(|host| {
                let count = corpus.len() + host.documents.len();
                let valid = (count > 0).then(|| corpus.iter().chain(&host.documents).nth(rng.below(count))).flatten();
                mutate(valid.map_or(&[], Vec::as_slice), &mut rng)
            })
        }
        Target::Compiler => {
            if is_multiple(iteration, 2) {
                return Some(token_soup(&mut rng).into_bytes());
            }
            HOST.with_borrow(|host| {
                let index = rng.below(samples::SAMPLES.len() + 1 + host.regressions.len());
                let source = samples::SAMPLES.iter().copied().chain([samples::PLUGIN])
                    .chain(host.regressions.iter().map(String::as_str)).nth(index).unwrap();
                mutate(source.as_bytes(), &mut rng)
            })
        }
        Target::Runtime => {
            if is_multiple(iteration, 10) {
                return HOST.with_borrow(|host| {
                    let index = rng.below(1 + host.regressions.len());
                    let source = if index == 0 { samples::PLUGIN } else { &host.regressions[index - 1] };
                    Some(source.as_bytes().to_vec())
                });
            }
            let mut grammar = grammar::Grammar::new(rng);
            let program = grammar.program().into_bytes();
            if is_multiple(iteration, 3) { mutate(&program, &mut rng) } else { program }
        }
        Target::Json | Target::Regex | Target::Date => {
            let json = [
                "null".to_string(),
                "[1,-2.1,3e4, false]".to_string(),
                r#"{"a":{"b":["\uD83D\uDE00",null]}}"#.to_string(),
                format!("{}0{}", "[".repeat(25), "]".repeat(25)),
            ];
            let regex = ["^\\d+$", "(a+)+b", "[é-☀]", "(a|)*$", "[^0-9]"].map(String::from);
            let date = ["2026-11-24T12:34:56Z", "2024-02-29T20:00:00+05:30", "2025-02-29T00:00:00Z", "9999-12-31T23:59:59-01:00"]
                .map(String::from);
            let examples: &[String] = match target {
                Target::Json => &json,
                Target::Regex => &regex,
                _ => &date,
            };
            let input = examples[rng.below(examples.len())].clone().into_bytes();
            if is_multiple(iteration, 6) { input } else { mutate(&input, &mut rng) }
        }
        Target::Vm => format!("vm seed {seed} iteration {iteration}\n").into_bytes(),
        Target::AudioPayload => files::audio_input(&mut rng, iteration),
        Target::Shader => files::shader_input(&mut rng, iteration),
        Target::Spelling => files::spelling_input(&mut rng),
        Target::Zstandard => files::zstandard_input(&mut rng),
        Target::SoundFile => files::sound_input(&mut rng, iteration),
        Target::Aseprite => files::aseprite_input(&mut rng),
        Target::ModelPayload => models::model_input(&mut rng),
        Target::Gltf => models::gltf_input(&mut rng),
    })
}

pub fn run_case(target: Target, seed: u64, iteration: i64) {
    let Some(data) = input(target, seed, iteration) else { return };
    let mut rng = if target == Target::Vm {
        Rng::new(seed, iteration)
    } else {
        Rng::new(seed.wrapping_add(0x5851_F42D_4C95_7F2D), iteration)
    };
    execute(target, &data, &mut rng);
}

fn execute(target: Target, data: &[u8], rng: &mut Rng) {
    match target {
        Target::Decoder => {
            page::exercise(data, PageTrust::Untrusted, rng);
        }
        Target::Compiler | Target::Runtime => {
            let source = String::from_utf8_lossy(data);
            if target == Target::Compiler {
                let _ = loom_compiler::Lexer::new(&source, 0, 1).tokens_and_errors();
                let _ = formatter::format(&source, "    ", 0);
                rng.below(source.encode_utf16().count() + 1);
            }
            let with_prelude = target == Target::Runtime || rng.chance(25);
            let result = HOST.with_borrow(|host| {
                let prelude = if with_prelude { host.prelude.as_ref() } else { None };
                loom_compiler::compile(&source, &Options { prelude, ..options(Trust::User) })
            });
            if let Ok(compiled) = result
                && let Ok(bytes) = compiled.document.encoded()
            {
                page::exercise(&bytes, PageTrust::User, rng);
            }
        }
        Target::Json => {
            if let Some(value) = crate::json::parse(&String::from_utf8_lossy(data))
                && let Some(encoded) = crate::json::encode(&value)
            {
                let _ = crate::json::parse(&encoded);
            }
        }
        Target::Regex => {
            let pattern = String::from_utf8_lossy(data);
            let strings = strings();
            let head = &strings[rng.below(strings.len())];
            let text = format!("{head}{}", "a".repeat(rng.below(256)));
            let _ = loom_regex::matches(&text, &pattern);
        }
        Target::Date => {
            let _ = crate::date::parse(&String::from_utf8_lossy(data));
        }
        Target::Vm => vm::execute(rng),
        Target::AudioPayload => files::execute_audio(data),
        Target::Shader => files::execute_shader(data),
        Target::Spelling => files::execute_spelling(data, rng),
        Target::Zstandard => files::execute_zstandard(data),
        Target::SoundFile => files::execute_sound(data),
        Target::Aseprite => files::execute_aseprite(data),
        Target::ModelPayload => models::execute_model(data),
        Target::Gltf => models::execute_gltf(data),
    }
}
