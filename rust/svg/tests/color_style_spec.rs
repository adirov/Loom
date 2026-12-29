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
fn kelvin_sign_does_not_match_ascii_color_name() {
    assert_eq!(rect("rect{fill:pin\u{212a}}", "").fill, Color(0x0000_00ff));
}

#[test]
fn rgb_rejects_hexadecimal_numeric_components() {
    assert_eq!(
        rect("rect{fill:rgb(0xff 0 0)}", "").fill,
        Color(0x0000_00ff)
    );
}

#[test]
fn length_rejects_whitespace_before_unit() {
    assert_eq!(
        rect("rect{stroke:red;stroke-width:3 px}", "").stroke_width,
        1.0
    );
}

#[test]
fn stroke_linecap_initial_resets_inherited_round() {
    assert_eq!(
        rect(
            "svg{stroke:red;stroke-linecap:round}rect{stroke-linecap:initial}",
            ""
        )
        .cap,
        0
    );
}

#[test]
fn stroke_linejoin_initial_resets_inherited_round() {
    assert_eq!(
        rect(
            "svg{stroke:red;stroke-linejoin:round}rect{stroke-linejoin:initial}",
            ""
        )
        .join,
        0
    );
}
