use loom_svg::{Limits, compile, vector::Effect};

fn effect(sheet: &str, filter: &str, primitives: &str) -> Effect {
    let svg = format!(
        "<svg viewBox='0 0 100 100'><style>{sheet}</style>
         <filter id='f' {filter}>{primitives}</filter>
         <rect width='40' height='40' filter='url(#f)'/></svg>"
    );
    let compiled = compile(&svg, &Limits::APP).unwrap();
    assert!(compiled.warnings.is_empty(), "{:?}", compiled.warnings);
    compiled.vector.effects.into_iter().next().unwrap()
}

#[test]
fn last_inline_declaration_wins() {
    let shadow = effect(
        "",
        "",
        "<feDropShadow style='flood-color:red;flood-color:blue'/>",
    );
    assert_eq!(shadow.shadows[0].color, 0x0000_ffff);
}

#[test]
fn important_inline_values_survive_later_normal_values() {
    let shadow = effect(
        "",
        "",
        "<feDropShadow style='flood-color:blue!important;flood-color:red;
         flood-opacity:0.2!important;flood-opacity:0.8'/>",
    );
    assert_eq!(shadow.shadows[0].color, 0x0000_ff33);
}

#[test]
fn important_filter_color_overrides_inline_color_for_current_color() {
    let shadow = effect(
        "filter{color:green!important}",
        "style='color:red'",
        "<feDropShadow flood-color='currentColor'/>",
    );
    assert_eq!(shadow.shadows[0].color, 0x0080_00ff);
}

#[test]
fn blur_uses_important_inline_interpolation() {
    let blur = effect(
        "",
        "",
        "<feGaussianBlur stdDeviation='2' style='color-interpolation-filters:linearRGB;
         color-interpolation-filters:sRGB!important'/>",
    );
    assert!(!blur.linear);
}

#[test]
fn comments_around_inline_color_are_ignored() {
    let shadow = effect(
        "",
        "",
        "<feDropShadow style='/&#42; c &#42;/ flood-color: blue /&#42; c &#42;/'/>",
    );
    assert_eq!(shadow.shadows[0].color, 0x0000_ffff);
}

#[test]
fn quoted_semicolons_do_not_start_declarations() {
    let shadow = effect(
        "",
        "",
        r#"<feDropShadow flood-color='green' style="font-family:'x;flood-color:red;y'"/>"#,
    );
    assert_eq!(shadow.shadows[0].color, 0x0080_00ff);
}

#[test]
fn flood_cascades_color_and_opacity_independently() {
    let shadow = effect(
        "feFlood{flood-color:blue!important;flood-opacity:50%}",
        "",
        "<feFlood flood-opacity='1' style='flood-color:red' result='ink'/>
         <feComposite in='ink' in2='SourceGraphic' operator='in'/>
         <feOffset dx='5'/>",
    );
    assert_eq!(shadow.shadows[0].color, 0x0000_ff80);
}

#[test]
fn important_inline_color_beats_important_stylesheet_color() {
    let shadow = effect(
        "feDropShadow{flood-color:red!important}",
        "",
        "<feDropShadow style='FLOOD-COLOR:green!important;flood-color:blue !IMPORTANT'/>",
    );
    assert_eq!(shadow.shadows[0].color, 0x0000_ffff);
}

#[test]
fn blur_inherits_stylesheet_interpolation_from_filter() {
    let blur = effect(
        "filter{color-interpolation-filters:sRGB!important}",
        "style='color-interpolation-filters:linearRGB'",
        "<feGaussianBlur stdDeviation='2'/>",
    );
    assert!(!blur.linear);
}

#[test]
fn invalid_important_values_do_not_hide_valid_filter_styles() {
    let shadow = effect(
        "feDropShadow{flood-color:blue;flood-opacity:20%}",
        "",
        "<feDropShadow style='flood-color:bogus!important;flood-opacity:oops!important'/>",
    );
    assert_eq!(shadow.shadows[0].color, 0x0000_ff33);
}

#[test]
fn invalid_interpolation_does_not_hide_stylesheet_value() {
    let blur = effect(
        "feGaussianBlur{color-interpolation-filters:sRGB;color-interpolation-filters:bad}",
        "",
        "<feGaussianBlur stdDeviation='2' style='color-interpolation-filters:bad!important'/>",
    );
    assert!(!blur.linear);
}

#[test]
fn explicit_inherit_reads_filter_flood_properties() {
    let shadow = effect(
        "filter{flood-color:blue;flood-opacity:20%}",
        "",
        "<feDropShadow style='flood-color:inherit;flood-opacity:inherit'/>",
    );
    assert_eq!(shadow.shadows[0].color, 0x0000_ff33);
}
