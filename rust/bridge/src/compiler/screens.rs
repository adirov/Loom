use loom_compiler::{
    ModuleSource, Prelude, Record, Value,
    command::driver::Profile,
    json,
    screen_build::{self, Input},
    service,
};
use std::path::Path;

type Ask<'a> = &'a dyn Fn(u32, Vec<u8>) -> Option<Vec<u8>>;

fn strings(list: &[String]) -> Value {
    Value::list(list.iter().map(|name| name.as_str().into()).collect())
}

fn encode<const N: usize>(fields: [(&str, Value); N]) -> Option<Vec<u8>> {
    let pairs = fields.map(|(name, value)| (name.into(), value));
    let mut reply = json::encode(&Value::Record(Record::from_pairs(pairs)))?.into_bytes();
    reply.push(b'\n');
    Some(reply)
}

fn read(bytes: &[u8]) -> Option<Value> {
    json::read(bytes, 1_000_000, 48, true)
}

fn prepare(ask: Ask<'_>, ready: Option<Prelude>) -> Result<Profile, String> {
    let reply = ask(3, Vec::new()).ok_or("missing screen profile")?;
    let data = read(&reply).ok_or("invalid screen profile")?;
    let config = data.as_record().ok_or("invalid screen profile")?;
    if let Some(error) = config.get("error").and_then(Value::as_str) {
        return Err(error.to_string());
    }
    let libraries = service::libraries(config.get("libraries")).map_err(|e| e.to_string())?;
    let host = config
        .get("host")
        .and_then(Value::as_record)
        .ok_or("missing host modules")?
        .iter()
        .filter_map(|(name, text)| {
            Some(ModuleSource {
                id: name.to_string(),
                text: text.as_str()?.into(),
            })
        });
    let prelude = match ready {
        Some(prelude) => prelude,
        None => Prelude::parse(
            config
                .get("prelude")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )
        .map_err(|e| e.to_string())?,
    };
    Ok(Profile::with_modules(libraries, prelude, host))
}

fn run(data: &[u8], ask: Ask<'_>) -> Result<Option<Vec<u8>>, String> {
    let value = read(data).ok_or("invalid build inputs")?;
    let config = value.as_record().ok_or("missing build inputs")?;
    let text = |name| config.get(name).and_then(Value::as_str);
    let path = |name| {
        text(name)
            .filter(|s| !s.is_empty())
            .map(Path::new)
            .ok_or("missing build path")
    };
    let validate = |bytes: &[u8]| {
        let answer = ask(3, bytes.to_owned()).ok_or("no validation result")?;
        if answer.is_empty() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&answer).into_owned())
        }
    };
    if let Some(file) = text("file") {
        let profile = prepare(ask, None)?;
        let screen = profile.compile_screen(Path::new(file), validate)?;
        let mut response = encode([
            (
                "inputs",
                Value::list(screen.inputs.iter().map(Input::value).collect()),
            ),
            ("families", strings(&screen.families)),
            (
                "header",
                screen.header.as_ref().map_or(Value::Null, |h| h.value()),
            ),
        ])
        .ok_or("invalid build metadata")?;
        if let Some(bytes) = screen.binary {
            response.extend(bytes)
        }
        return Ok(Some(response));
    }
    let mut prelude = text("prelude")
        .map(Prelude::parse)
        .transpose()
        .map_err(|e| e.to_string())?;
    let identity = text("identity").ok_or("missing build identity")?;
    let (key, sections) = prelude.as_ref().map_or_else(
        || (identity.to_owned(), Default::default()),
        |p| screen_build::prelude_inputs(identity, Some(p)),
    );
    let mut prepared = None;
    let result = screen_build::build_with(
        path("source")?,
        path("output")?,
        path("cache")?,
        &key,
        &sections,
        |file| {
            let profile = prepared
                .get_or_insert_with(|| prepare(ask, prelude.take()))
                .as_ref()
                .map_err(Clone::clone)?;
            profile.compile_screen(file, validate)
        },
    );
    Ok(encode([
        ("compiled", strings(&result.compiled)),
        ("sources", (result.sources as i64).into()),
        (
            "screens",
            Value::list(result.screens.iter().map(|s| s.value()).collect()),
        ),
        ("errors", strings(&result.errors)),
    ]))
}

pub(crate) fn build(data: &[u8], ask: Ask<'_>) -> Option<Vec<u8>> {
    run(data, ask).unwrap_or_else(|error| encode([("error", error.as_str().into())]))
}

pub(crate) fn inputs(mode: u64, data: &[u8]) -> crate::LoomBridgeAnswer {
    crate::bytes(|| {
        if mode == 0 {
            return Some(screen_build::digest(str::from_utf8(data).ok()?).into_bytes());
        }
        let inputs = read(data)?
            .as_list()?
            .iter()
            .map(Input::decode)
            .collect::<Option<_>>()?;
        let value = Value::list(
            screen_build::cache_inputs(inputs)
                .iter()
                .map(Input::value)
                .collect(),
        );
        Some(json::encode(&value)?.into_bytes())
    })
}
