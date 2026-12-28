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
fn unknown_context_paint_is_ignored() {
    assert_eq!(
        rect("rect{stroke:red;fill:blue;fill:context-foo}", "").fill,
        Color(0x0000_ffff)
    );
}

#[test]
fn rgb_rejects_trailing_decimal_point() {
    assert_eq!(
        rect("rect{fill:rgb(255. 0 0)}", "").fill,
        Color(0x0000_00ff)
    );
}

#[test]
fn fill_opacity_rejects_hex_float() {
    assert_eq!(rect("rect{fill-opacity:0x1p-1}", "").fill_opacity, 1.0);
}
