use super::{
    server::{Host, Server},
    stream,
};
use crate::{
    Value,
    arguments::{Arguments, OPTIONS},
    check::Environment,
    json,
    protocol::Fields,
    runner::strings,
};
use loom_compiler::libraries::{Libraries, Library};
use std::io;

pub struct Launch {
    arguments: Vec<String>,
    command: String,
    host: Value,
}

impl Launch {
    pub fn new(arguments: &[String]) -> Self {
        Self {
            arguments: arguments.to_vec(),
            command: "loomc".into(),
            host: Value::Null,
        }
    }

    pub fn read(bytes: &[u8]) -> Option<Self> {
        let value = json::read(bytes, usize::MAX, 48, false)?;
        Some(Self {
            arguments: value
                .field("arguments")
                .as_list()?
                .iter()
                .map(|v| v.as_str().map(str::to_owned))
                .collect::<Option<_>>()?,
            command: value.string("command")?.into(),
            host: value.field("host").clone(),
        })
    }

    pub fn run_command(mut self) -> u8 {
        if crate::fuzz::handles(&self.arguments) {
            if !self.arguments.iter().any(|s| s == "--repo")
                && let Some(root) = self.host.string("root")
            {
                self.arguments.extend(["--repo".into(), root.into()]);
            }
            return crate::fuzz::command::run_host(&self.arguments, self.host.string("corpus"), self.host.string("prelude"));
        }
        if self.arguments.first().is_none_or(|command| command != "lsp") {
            return 2;
        }
        self.arguments.remove(0);
        self.run()
    }

    pub fn run(&self) -> u8 {
        match self.server() {
            Ok(server) => stream::serve(io::stdin(), io::stdout().lock(), server).unwrap_or(1),
            Err(error) => {
                eprintln!("{error}");
                2
            }
        }
    }

    fn server(&self) -> Result<Server, String> {
        let named = |error: String| {
            error
                .replace(" for loomc ", &format!(" for {} ", self.command))
                .replace(
                    "for loomc lsp. Run loomc help.",
                    &format!("for {0} lsp. Run {0} help.", self.command),
                )
        };
        let parsed =
            Arguments::parse("lsp", &self.arguments, OPTIONS, &["--stdio"]).map_err(named)?;
        parsed.require("lsp", 0..=0).map_err(named)?;
        let (base, mut host) = self.base(parsed.values.contains_key("--profile"))?;
        let config = parsed.environment_from(base, |_, raw| host.manifests.push(raw.clone()))?;
        if let Some(profile) = config.profile {
            host.name = profile.name;
            host.module_paths = profile.module_paths;
            host.prelude_docs = profile.prelude_docs.unwrap_or_default();
        }
        if let Some((path, source)) = config.prelude {
            host.prelude = Some(source);
            host.prelude_path = path;
        }
        if let Some(root) = config
            .root
            .or_else(|| self.host.string("root").map(Into::into))
        {
            if let Some(path) = self.host.string("strings") {
                host.strings = strings::load(&root.join(path)).unwrap_or_default();
            } else if host.name == "Telegram" {
                host.strings = strings::telegram(&root);
            }
        }
        Ok(Server::new(config.env, host))
    }

    fn base(&self, has_profile: bool) -> Result<(Environment, Host), String> {
        let mut host = Host::default();
        let mut env = Environment::default();
        host.hints = self.host.field("completion").into();
        if let Some(modules) = self.host.field("modules").as_record() {
            env.modules = modules
                .iter()
                .filter_map(|(name, text)| Some((name.to_string(), text.as_str()?.into())))
                .collect()
        }
        if has_profile {
            return Ok((env, host));
        }
        if let Some(name) = self.host.string("name") {
            host.name = name.into()
        }
        if let Some(docs) = self.host.string("preludeDocs") {
            host.prelude_docs = docs.into()
        }
        if let Some(source) = self.host.string("prelude") {
            host.prelude = Some(source.into())
        }
        if let Some(libraries) = self.host.field("libraries").as_list() {
            env.libraries = Libraries::default();
            for raw in libraries {
                env.libraries
                    .declare(Library::from_json(&crate::protocol::encode(raw))?);
                host.manifests.push(raw.clone())
            }
        }
        Ok((env, host))
    }
}
