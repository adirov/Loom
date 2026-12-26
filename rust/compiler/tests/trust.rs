#![forbid(unsafe_code)]

use loom_compiler::{
    Options, Trust, compile,
    libraries::{Libraries, Library},
};

fn check(source: &str, trust: Trust) -> Result<(), String> {
    let mut libraries = Libraries::standard();
    libraries.declare(
        Library::from_json(
            r#"{"name":"custom","functions":[{"name":"open","access":"user"},{"name":"read","access":"app"}]}"#,
        )
        .unwrap(),
    );
    let options = Options {
        trust,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    compile(source, &options).map(|_| ()).map_err(|e| e.to_string())
}

#[test]
fn source_bytes_are_checked_before_lexing() {
    for trust in [Trust::Untrusted, Trust::User] {
        let source = "😀".repeat((1 << 18) + 1);
        assert_eq!(check(&source, trust).unwrap_err(), "1:1: source is larger than 1 MiB");
    }
}

#[test]
fn access_follows_the_manifest() {
    let user = "import custom\nText(custom.open())";
    let app = "import custom\nText(custom.read())";
    assert!(
        check(user, Trust::Untrusted)
            .unwrap_err()
            .ends_with("custom.open needs user access; this document is untrusted")
    );
    assert!(check(app, Trust::User).unwrap_err().ends_with("custom.read needs app access; this document is user"));
    assert!(check(user, Trust::User).is_ok());
    assert!(check(app, Trust::App).is_ok());
    assert!(Library::from_json(r#"{"name":"custom","functions":[{"name":"read","access":"admin"}]}"#).is_err());
}

#[test]
fn subscription_limit_for_external_documents() {
    let mut source = "import time\n".to_owned();
    for i in 0..32 {
        source += &format!("state t{i} = 0 from time.now()\n");
    }
    assert!(check(&format!("{source}Text(t0)"), Trust::Untrusted).is_ok());
    source += "state last = 0 from time.now()\nText(t0)";
    for trust in [Trust::Untrusted, Trust::User] {
        assert_eq!(check(&source, trust).unwrap_err(), "1:1: too many source subscriptions");
    }
    assert!(check(&source, Trust::App).is_ok());
}
