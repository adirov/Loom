use loom_svg::{
    Limits, compile,
    vector::{Node, Paint::Color},
};

fn rect(css: &str, attrs: &str) -> Node {
    let svg = format!(
        "<svg viewBox='0 0 10 10'><style>{css}</style><rect width='4' height='4' {attrs}/></svg>"
    );
    compile(&svg, &Limits::APP)
        .unwrap()
        .vector
        .nodes
        .into_iter()
        .find(|n| !n.group)
        .unwrap()
}

#[test]
fn invalid_linejoin_preserves_previous_declaration() {
    let node = rect(
        "rect{stroke:red;stroke-linejoin:round;stroke-linejoin:oops}",
        "",
    );
    assert_eq!(node.join, 1);
}

#[test]
fn invalid_inline_linejoin_preserves_previous_declaration() {
    let node = rect(
        "",
        "style='stroke:red;stroke-linejoin:round;stroke-linejoin:bogus'",
    );
    assert_eq!(node.join, 1);
}

#[test]
fn invalid_important_linejoin_does_not_shadow_stylesheet() {
    let node = rect(
        "rect{stroke:red;stroke-linejoin:round!important}",
        "style='stroke-linejoin:bogus!important'",
    );
    assert_eq!(node.join, 1);
}

#[test]
fn quoted_url_allows_closing_parenthesis() {
    assert_eq!(
        rect("rect{fill:url('#a)b') red}", "").fill,
        Color(0xff00_00ff)
    );
}
