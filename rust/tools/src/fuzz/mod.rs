
pub mod command;
pub mod driver;
mod corpora;
mod files;
mod grammar;
mod models;
mod rng;
mod samples;
mod vm;
#[cfg(test)]
mod tests;

pub use command::{handles, run};
pub use rng::Rng;

use loom_compiler::libraries::Libraries;
use loom_compiler::{Options, Trust, formatter};
use loom_runtime::binary::DecodeProfile;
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
            let valid = if corpus.is_empty() { Vec::new() } else { corpus[rng.below(corpus.len())].clone() };
            mutate(&valid, &mut rng)
        }
        Target::Compiler => {
            if is_multiple(iteration, 2) {
                return Some(token_soup(&mut rng).into_bytes());
            }
            let mut sources: Vec<&str> = samples::SAMPLES.to_vec();
            sources.push(samples::PLUGIN);
            let source = sources[rng.below(sources.len())];
            mutate(source.as_bytes(), &mut rng)
        }
        Target::Runtime => {
            if is_multiple(iteration, 10) {
                let sources = [samples::PLUGIN];
                return Some(sources[rng.below(sources.len())].as_bytes().to_vec());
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
            let _ = loom_runtime::document::decode(data, DecodeProfile::Standard);
        }
        Target::Compiler | Target::Runtime => {
            let source = String::from_utf8_lossy(data);
            if target == Target::Compiler {
                let _ = loom_compiler::Lexer::new(&source, 0, 1).tokens_and_errors();
                let _ = formatter::format(&source, "    ", 0);
                rng.below(source.encode_utf16().count() + 1);
            }
            let _prelude = target == Target::Runtime || rng.chance(25);
            if let Ok(compiled) = loom_compiler::compile(&source, &options(Trust::User))
                && let Ok(bytes) = compiled.document.encoded()
            {
                let _ = loom_runtime::document::decode(&bytes, DecodeProfile::Standard);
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
