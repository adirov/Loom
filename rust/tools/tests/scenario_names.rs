#![forbid(unsafe_code)]

use loom_tools::scenario::Scenarios;

#[test]
fn json_scenarios_match_equivalent_names_in_both_directions() {
    let mocks = Scenarios::json(
        br#"{"scenarios":{
            "Caf\u00e9":{"width":320},
            "Re\u0301sume\u0301":{"width":640},
            "\u212aite":{"width":480}
        }}"#,
    )
    .unwrap();
    assert_eq!(mocks.resolve("Cafe\u{301}").unwrap().width, Some(320.));
    assert_eq!(mocks.resolve("Résumé").unwrap().width, Some(640.));
    assert_eq!(mocks.resolve("Kite").unwrap().width, Some(480.));
}

#[test]
fn loom_scenarios_keep_the_declared_spelling_and_distinguish_case_and_accents() {
    let mocks = Scenarios::loom("scenario \"Cafe\u{301}\" { width(320) }").unwrap();
    assert_eq!(mocks.resolve("Café").unwrap().width, Some(320.));
    for name in ["café", "Cafe"] {
        assert_eq!(
            mocks.resolve(name).unwrap_err(),
            format!("unknown scenario {name}. Available: default, Cafe\u{301}")
        );
    }
}
