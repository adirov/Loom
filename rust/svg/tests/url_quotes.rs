use loom_svg::{
    Limits, compile,
    vector::{Content, Paint},
};

fn compile_fill(fill: &str) -> (Paint, Content, Vec<String>) {
    let svg = format!(
        "<svg viewBox='0 0 10 10'><defs>\
         <linearGradient id='grad'><stop stop-color='#ff0000'/></linearGradient>\
         <linearGradient id='grad1'><stop stop-color='#00ff00'/></linearGradient>\
         <linearGradient id='grad1\"'><stop stop-color='#0000ff'/></linearGradient>\
         <linearGradient id=\"grad1'\"><stop stop-color='#ffff00'/></linearGradient>\
         </defs><rect width='4' height='4' stroke='#000000' fill={fill}/></svg>"
    );
    let compiled = compile(&svg, &Limits::APP).unwrap();
    let node = compiled
        .vector
        .nodes
        .iter()
        .find(|n| !n.group)
        .unwrap()
        .clone();
    (node.fill, compiled.vector, compiled.warnings)
}

fn resolved_color(vector: &Content, paint: Paint) -> Option<u32> {
    match paint {
        Paint::Color(color) => Some(color),
        Paint::Gradient(index) => Some(vector.gradients[index as usize].colors[0]),
        _ => None,
    }
}

#[test]
fn valid_quoted_url_resolves_exact_gradient() {
    for attr in [
        "'url(\"#grad1\")'",
        "\"url('#grad1')\"",
        "'url( \"#grad1\" )'",
    ] {
        let (fill, vector, warnings) = compile_fill(attr);
        assert_eq!(resolved_color(&vector, fill), Some(0x00ff_00ff), "{attr}");
        assert!(warnings.is_empty(), "{attr}: {warnings:?}");
    }
}

#[test]
fn unclosed_or_mismatched_url_quotes_do_not_resolve_gradient() {
    for attr in [
        "'url(\"#grad1)'",
        "\"url(&quot;#grad1')\"",
        "'url(&apos;#grad1\")'",
        "'url(&apos;#grad1\\\")'",
    ] {
        let (fill, vector, _) = compile_fill(attr);
        assert_ne!(resolved_color(&vector, fill), Some(0xff00_00ff), "{attr}");
        assert_ne!(resolved_color(&vector, fill), Some(0x00ff_00ff), "{attr}");
        assert_eq!(fill, Paint::None, "{attr}");
    }
}

#[test]
fn trailing_characters_after_closing_url_quote_are_rejected() {
    for attr in ["'url(\"#grad1\"1)'", "\"url('#grad1'1)\""] {
        let (fill, vector, warnings) = compile_fill(attr);
        assert_eq!(resolved_color(&vector, fill), Some(0x0000_00ff), "{attr}");
        assert!(warnings.is_empty(), "{attr}: {warnings:?}");
    }
}

#[test]
fn doubled_opening_url_quote_is_not_treated_as_external_reference() {
    let (fill, vector, warnings) = compile_fill("'url(\"\"#grad1) #ff0000'");
    assert_eq!(resolved_color(&vector, fill), Some(0x0000_00ff));
    assert!(warnings.is_empty(), "{warnings:?}");
}
