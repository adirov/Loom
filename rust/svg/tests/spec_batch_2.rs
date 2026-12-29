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
fn fill_initial_resets_inherited_color() {
    assert_eq!(
        rect("svg{fill:red}rect{fill:initial}", "").fill,
        Color(0x0000_00ff)
    );
}

#[test]
fn stroke_initial_resets_inherited_color() {
    let svg = "<svg viewBox='0 0 10 10'><style>svg{stroke:red}rect{stroke:initial}</style><rect width='4' height='4'/></svg>";
    let compiled = compile(svg, &Limits::APP).unwrap();
    let node = compiled.vector.nodes.into_iter().find(|n| !n.group).unwrap();
    assert_eq!(node.stroke, loom_svg::vector::Paint::None);
    assert!(
        compiled.warnings.is_empty(),
        "unexpected warnings: {:?}",
        compiled.warnings
    );
}

#[test]
fn zero_width_space_is_part_of_property_name() {
    assert_eq!(
        rect("rect{fill\u{200b}:red}", "").fill,
        Color(0x0000_00ff)
    );
}

#[test]
fn attribute_selector_rejects_unescaped_colon() {
    assert_eq!(
        rect("[xml:lang]{fill:red}", "xml:lang='en'").fill,
        Color(0x0000_00ff)
    );
}

#[test]
fn only_screen_matches_screen() {
    assert_eq!(
        rect("@media only screen{rect{fill:red}}", "").fill,
        Color(0xff00_00ff)
    );
}
