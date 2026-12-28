#![forbid(unsafe_code)]

use loom_compiler::libraries::Libraries;
use loom_compiler::{CompileError, Compiled, Options, compile};

fn compiled(source: &str) -> Result<Compiled, CompileError> {
    let libraries = Libraries::standard();
    compile(
        source,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &libraries,
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
}

#[test]
fn equivalent_spellings_declare_the_same_state() {
    let error = compiled("state é = 1\nstate e\u{301} = 2\nText(str(é))").err().unwrap();
    assert_eq!(error.message, "duplicate state e\u{301}");
    assert_eq!((error.line, error.column), (2, 7));
}

#[test]
fn fixture_duplicates_report_the_second_spelling() {
    for (keyword, source, column, message) in [
        ("test", "test \"Kite\" {}\ntest \"Kite\" {}", 6, "duplicate test Kite"),
        ("scenario", "scenario \"Café\" {}\nscenario \"Cafe\u{301}\" {}", 10, "duplicate scenario Cafe\u{301}"),
        ("test", "test \"a\" {\n    set(Kite: 1, Kite: 2)\n}", 24, "duplicate argument Kite"),
    ] {
        let error = loom_compiler::fixture::parse(source, keyword).unwrap_err();
        assert_eq!((error.line, error.column, error.message.as_str()), (2, column, message));
    }
    let source = "test \"Kite\" { set(Cafe: 1, Cafe\u{301}: 2) }\ntest \"kite\" {}";
    let blocks = loom_compiler::fixture::parse(source, "test").unwrap();
    assert_eq!(blocks[0].name, "Kite");
    assert_eq!(blocks[0].steps[0].arguments[1].0.as_deref(), Some("Cafe\u{301}"));
}

#[test]
fn state_types_follow_equivalent_names() {
    for (assignment, message) in [
        ("cafe\u{301} = \"bad\"", "expected int, got string"),
        ("value = cafe\u{301}", "expected string, got int"),
    ] {
        let page = format!("state café: int = 1\nstate value: string = \"\"\non go {{ {assignment} }}\nText(value)");
        let error = compiled(&page).err().unwrap();
        assert_eq!((error.line, error.column), (3, 9));
        assert_eq!(error.message, message);
    }
}

#[test]
fn a_block_in_a_color_is_an_error_at_its_modifier() {
    for (name, arguments) in [
        ("background", ".accent, opacity: {}"),
        ("color", ".text, alpha: {}"),
        ("tint", "light: {}, dark: .accent"),
        ("border", "light: .text, dark: {}, width: 1"),
    ] {
        let error = compiled(&format!("VStack {{\n    Rect().{name}({arguments})\n}}")).err().unwrap();
        assert!(error.message.starts_with(&format!("unknown action modifier .{name}")), "{}", error.message);
        assert_eq!((error.line, error.column), (2, 12));
    }
    assert!(compiled("VStack {\n    Rect().background(.accent, opacity: 0.5)\n}").is_ok());
}

#[test]
fn either_branch_can_be_nil_for_an_optional_type() {
    let page = |value: &str| {
        format!(
            "type Row {{ title: string, footer: string? }}\n\
             component Cell(row: Row) {{ Text(row.footer ?? row.title) }}\n\
             state on = true\n\
             VStack {{\n    let a: string? = {value}\n    Text(a ?? \"\")\n    Cell(row: [\"title\": \"a\", \"footer\": {value}])\n}}"
        )
    };
    for value in ["on ? \"x\" : nil", "on ? nil : \"x\"", "on ? nil : on ? \"x\" : nil", "on ? \"x\" : \"y\"", "nil"] {
        assert!(compiled(&page(value)).is_ok(), "{value}");
    }
    let error = compiled(&page("on ? 3 : nil")).err().unwrap();
    assert_eq!(error.message, "expected string, got int");
}

#[test]
fn reorderable_keys_do_not_enable_unsupported_mutations() {
    for (items, key) in [
        ("[1, 2]", ""),
        ("[[n: 1], [n: 2]]", ""),
        ("[]", ""),
        ("[1, 2]", " key x"),
        ("[[id: 1], [id: 2]]", ""),
        ("[[key: 1], [key: 2]]", ""),
        ("[[n: 1]]", " key x.n"),
    ] {
        let source = format!(
            "state xs = {items}\nVStack {{\n    for x in xs{key} {{ Text(\"a\") }}.onMove {{ xs.move(from: from, to: to) }}\n}}"
        );
        let error = compiled(&source).err().unwrap();
        assert_eq!(error.message, move_error("xs"));
        assert_eq!((error.line, error.column), (3, 47 + key.len() as u32));
        assert!(compiled(&source.replace("xs.move(from: from, to: to)", "emit(\"move\", from, to)")).is_ok());
    }
}

#[test]
fn a_hold_to_move_accepts_a_value_and_rejects_a_block() {
    let source = "state xs = [1]\nVStack {\n    for x in xs key x { Text(\"a\") }.onMove(hold: true) { }\n}";
    assert!(compiled(source).is_ok());
    let error = compiled(&source.replace("true", "{}")).err().unwrap();
    assert_eq!(error.message, ".onMove takes only hold: and exclusive:");
    assert_eq!((error.line, error.column), (3, 37));
}

fn move_error(target: &str) -> String {
    format!(
        "unknown mutation .move(): {target} takes = value, += value, -= value, *= value, .toggle(), .append(value) or .remove(at: index)"
    )
}

#[test]
fn move_is_not_a_state_mutation() {
    for change in ["xs.move(0, 1)", "xs.move(to: 1, from: 0)", "xs.move(from: 0)", "xs.move(from: 0, to: 1, by: 2)"] {
        let error = compiled(&format!("state xs = [1, 2]\non go() {{ {change} }}\nText(\"a\")")).err().unwrap();
        assert_eq!(error.message, move_error("xs"));
        assert_eq!((error.line, error.column), (2, 18));
    }
    let error = compiled("state xs = [[tags: [1, 2]]]\non go(i) { xs[i].tags.move(from: 0, to: 1) }\nText(\"a\")")
        .err()
        .unwrap();
    assert_eq!(error.message, move_error("xs[…].tags"));
    assert_eq!((error.line, error.column), (2, 27));
}

#[test]
fn lifted_is_known_only_in_the_rows_of_a_reorderable_loop() {
    let error =
        compiled("state xs = [1]\nVStack {\n    for x in xs key x { Text(lifted ? \"a\" : \"b\") }\n}").err().unwrap();
    assert!(error.message.contains("lifted"), "{}", error.message);
    let error = compiled(
        "state xs = [1]\nVStack {\n    for x in xs key x { Text(\"a\") }.onMove { }\n    Text(lifted ? \"a\" : \"b\")\n}",
    )
    .err()
    .unwrap();
    assert!(error.message.contains("lifted"), "{}", error.message);
    let page = "state xs = [1]\nstate ys = [[id: 1, zs: [1]]]\nVStack {\n    for y in ys {\n        \
                for z in y.zs key z { Text(lifted ? \"a\" : \"b\") }.onMove { }\n        Text(lifted ? \"c\" : \"d\")\n    \
                }.onMove { }\n}";
    assert!(compiled(page).is_ok());
    let shadowed = "state xs = [1]\nVStack {\n    for x in xs key x {\n        let lifted = 3\n        \
                    Text(\"\\(lifted + 1)\")\n    }.onMove { }\n}";
    assert!(compiled(shadowed).is_ok());
}

#[test]
fn modifier_failures_point_at_the_invalid_argument() {
    for (modifier, expected) in [
        ("crossfade(host: true)", "1:21: crossfade takes seconds and hosted:"),
        ("counter(mode: \"b\")", "1:11: counter() has one behaviour; it takes count:, kerned: and reversed:"),
        ("glassGroup(4, 5)", "1:11: glassGroup takes one value, spacing:"),
        ("aboveNatives(bad: true)", "1:24: aboveNatives takes a condition and inScroll:"),
    ] {
        let diagnostic = compiled(&format!("Text(\"a\").{modifier}")).err().unwrap();
        assert_eq!(diagnostic.to_string(), expected);
    }
}

#[test]
fn inline_loops_require_a_bounded_literal() {
    let message = "inline for repeats a list literal when compiling: write the list in place or pass it through component parameters and record fields, with at most 256 items; use for to repeat a list that is known only at run time";
    let source = "state rows = []\ninline for row in rows { Text(row) }";
    assert_eq!(compiled(source).err().unwrap().to_string(), format!("2:1: {message}"));
    let source = "inline for x in [] { Text(x) }.id(\"x\")";
    assert_eq!(compiled(source).err().unwrap().to_string(), "1:31: an inline for takes no modifiers");
    let page = |n| format!("inline for x in [{}] {{ Text(str(x)) }}", vec!["0"; n].join(","));
    assert!(compiled(&page(256)).is_ok());
    assert_eq!(compiled(&page(257)).err().unwrap().to_string(), format!("1:1: {message}"));
}

#[test]
fn host_growing_lists_make_expensive_loop_warning_opt_in() {
    let libraries = Libraries::standard();
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: true,
        pixels: false,
    };
    let page = "state items = []\non update(rows) { items = rows }\nVStack { for item in items { Text(str(item)) } }";
    let standalone = compile(page, &options).unwrap();
    assert!(standalone.warnings.iter().any(|w| w.message.contains("builds every row")));
    let prelude = loom_compiler::Prelude::parse("let growingLists = [\"items\"]").unwrap();
    let options = Options { prelude: Some(&prelude), ..options };
    let regular = compile(page, &options).unwrap();
    let checked = loom_compiler::compile_with_performance_checks(page, &options).unwrap();
    assert_eq!(regular.document.encoded().unwrap(), checked.document.encoded().unwrap());
    assert!(!regular.warnings.iter().any(|w| w.message.contains("builds every row")));
    assert!(checked.warnings.iter().any(|w| w.message.contains("builds every row")));
}

#[test]
fn emitter_limits_report_the_offending_argument() {
    for (arg, message) in [
        ("rate: 10001", "Emitter3D(rate:) is 0…10000"),
        ("fields: [1,2,3,4,5]", "Emitter3D takes at most 4 fields, got 5"),
        ("blend: .bad", "Emitter3D(blend:) is \"additive\" or \"alpha\""),
        (
            "sizeCurve: [0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16]",
            "Emitter3D(sizeCurve:) takes at most 16 [time, value] keys, got 17",
        ),
    ] {
        let source = format!("Scene3D(camera: [0, 0, 5]) {{ Emitter3D(image: \"x\", {arg}) }}");
        let error = compiled(&source).err().unwrap();
        assert_eq!((error.line, error.column), (1, 52));
        assert_eq!(error.message, message);
    }
}

#[test]
fn shader_calls_match_swift_diagnostics() {
    for (kind, body, view, expected) in [
        (
            "FILL",
            "return loom_color(u.args[0]);",
            "MetalView(\"draw\", 2)",
            "4:1: argument 1 of shader draw is a colour (loom_color(u.args[0])); got a number",
        ),
        (
            "FILL",
            "return u.args[1];",
            "Text(\"a\").shader(\"draw\")",
            "4:11: draw is a LOOM_FILL shader; use it with MetalView(\"draw\")",
        ),
        (
            "COLOR_EFFECT",
            "return color;",
            "Text(\"a\").layerEffect(\"draw\")",
            "4:11: .layerEffect needs a layer shader; draw is a color shader",
        ),
        ("FILL", "return u.args[0];", "MetalView(\"draw\", 2, 3)", "4:1: shader draw reads 1 argument but gets 2"),
        (
            "INSTANCE",
            "return u.args[0];",
            "MetalView(\"draw\", instances: 3, place: \"draw\")",
            "4:33: place: needs a LOOM_PLACE shader; draw is a instance shader",
        ),
        (
            "PLACE",
            "return u.args[1];",
            "MetalView(\"draw\")",
            "4:1: draw is a LOOM_PLACE shader; name it in place: of an instanced MetalView",
        ),
    ] {
        let source = format!("shader draw \"\"\"\nLOOM_{kind}(draw) {{ {body} }}\n\"\"\"\n{view}\n");
        assert_eq!(compiled(&source).err().unwrap().to_string(), expected);
    }
}

#[test]
fn document_errors_identify_the_unclosed_token() {
    for (source, expected) in [
        ("VStack {\n    HStack {\n Text(\"x\")\n}", "2:12: expected '}': this { is never closed"),
        ("VStack {\nstate a = 1\n}", "1:8: expected '}': this { is never closed"),
        (
            "VStack {\n    state a = 1\n}",
            "2:5: state belongs at the top level of the document, outside views, components and actions",
        ),
        ("Text(\"a\") }", "1:11: unexpected '}': every { is already closed"),
        ("VStack { /*", "1:10: unterminated comment"),
        ("Text(\"a\nText(\"b\")", "1:6: unterminated string"),
    ] {
        assert_eq!(compiled(source).err().unwrap().to_string(), expected);
    }
}

#[test]
fn warnings_keep_escape_and_trailing_comment_locations() {
    let libraries = Libraries::standard();
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: true,
        pixels: false,
    };
    let warnings = compile(r#"Text("\(str("x\q"))")"#, &options).unwrap().warnings;
    assert_eq!(warnings.len(), 1);
    assert_eq!(
        warnings[0].to_string(),
        r#"1:15: \q is not a string escape: the backslash is dropped and the text keeps "q". For a regular expression write \\q; for a character by its code use fromCodepoints([113])"#
    );
    let warnings = compile("Text(\"a\") /*", &options).unwrap().warnings;
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].strict);
    assert_eq!(warnings[0].to_string(), "1:11: this /* has no */, so the rest of the document is a comment");
}

#[test]
fn mixed_records_fail_at_the_first_incompatible_entry() {
    for (source, column) in [("state a = [1, 2: 3]", 16), ("state a = [k: 1, 2]", 19)] {
        let error = compiled(source).err().unwrap();
        assert_eq!(error.message, "record fields cannot mix with list items");
        assert_eq!((error.line, error.column), (1, column));
    }
    assert!(compiled("state a = true ? 1.2% : 2.5%\nText(str(a))").is_ok());
}

#[test]
fn only_declarations_can_be_skipped_as_viewless_modules() {
    let empty = compiled("").err().unwrap();
    assert!(empty.module_warnings.is_none());
    let module = compiled("func f() = 1").err().unwrap();
    assert_eq!(module.module_warnings.as_deref(), Some(&[][..]));
}

#[test]
fn argument_errors_and_keyword_subscripts_use_their_own_locations() {
    for (source, diagnostic) in
        [("Text(st: 1)", "1:6: unknown argument st"), (r#"Text("a").onTap { emit["a"}"#, "1:27: expected ']'")]
    {
        assert_eq!(compiled(source).err().unwrap().to_string(), diagnostic);
    }
}

#[test]
fn a_value_is_not_a_missing_library() {
    for (source, message) in [
        (
            "func f(a) = a.ext(1)\nText(f(2))",
            "unknown function ext on a: a value takes only functions of the standard library, as in a.upper()",
        ),
        ("func ext(x) = x\nstate n = 1\nText(n.ext())", "unknown function ext on n; write ext(n)"),
        ("Text(text.measure(1))", "add `import text` to use text.measure"),
    ] {
        assert_eq!(compiled(source).err().unwrap().message, message);
    }
}

fn theme_lints(source: &str) -> Vec<CompileError> {
    let libraries = Libraries::standard();
    let theme = loom_compiler::ThemeVocabulary {
        colors: ["accent", "background", "card", "secondary", "text", "clear"].map(String::from).into(),
        fonts: ["body", "title", "largeTitle"].map(String::from).into(),
    };
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: true,
        pixels: false,
    };
    loom_compiler::compile_with_theme(source, &options, &theme, false).unwrap().warnings
}

#[test]
fn unknown_colours_and_font_styles_are_strict() {
    let found = theme_lints(
        r#"state on = false
VStack {
    Text("a").color(.nonexistentToken).background(on ? .card : .bacground)
    Text("b").font(.hugeTitle)
    Text("c", color: .secondry)
}"#,
    );
    assert_eq!(found.iter().map(|w| w.line).collect::<Vec<_>>(), [3, 3, 4, 5]);
    assert!(found.iter().all(|w| w.strict));
    assert_eq!(
        found[0].message,
        "unknown colour token .nonexistentToken; the theme's colour tokens: accent, background, card, clear, secondary, text"
    );
    assert_eq!(found[1].message, "unknown colour token .bacground (did you mean .background?)");
    assert_eq!(
        found[2].message,
        "unknown font style .hugeTitle (did you mean .largeTitle?). For a size write .font(size: 15, weight: .semibold)"
    );
    assert_eq!(found[3].message, "unknown colour token .secondry (did you mean .secondary?)");
}

#[test]
fn declared_token_layers_extend_the_theme() {
    assert!(
        theme_lints(
            r#"meta tokens = ["listGray": "secondary", "highlight": "background@0.25"]
Text("Archive").color(.listGray).background(.highlight)"#
        )
        .is_empty()
    );
    assert!(
        theme_lints(
            r#"meta tokensState = "palette"
state palette = ["listGray": "secondary"]
Text("Archive").color(.listGray)"#
        )
        .is_empty()
    );
    assert_eq!(
        theme_lints(
            r#"meta tokens = ["listGray": "secondary"]
Text("Archive").color(.listGrey)"#
        )
        .len(),
        1
    );
}

#[test]
fn invalid_values_and_constants_have_different_severities() {
    for (modifier, diagnostic, strict) in [
        (
            ".padding(.horizontal)",
            "1:20: .padding needs a number, so .horizontal has no effect; write .padding(horizontal: 16)",
            true,
        ),
        (
            ".fontWeight(700)",
            r#"1:23: .fontWeight doesn't know the weight "700" and shows regular text (did you mean bold?)"#,
            false,
        ),
        (
            ".keyframes(curve: .spring)",
            r#"1:22: .keyframes doesn't know the curve "spring" and runs with "linear"; it knows linear, easeIn, easeOut, easeInOut, default"#,
            false,
        ),
    ] {
        let found = theme_lints(&format!(r#"Text("hi"){modifier}"#));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].to_string(), diagnostic);
        assert_eq!(found[0].strict, strict);
    }
}

#[test]
fn component_argument_errors_point_to_the_rejected_argument() {
    for (args, column, message) in [
        ("1, 2", 6, "too many arguments for A"),
        ("x: 1, x: 2", 9, "duplicate argument x"),
        ("other: 1", 3, "unknown parameter other for A"),
    ] {
        let source = format!("component A(x) {{ Text(str(x)) }}\nA({args})");
        let error = compiled(&source).err().unwrap();
        assert_eq!((error.line, error.column, error.message.as_str()), (2, column, message));
    }
}

#[test]
fn svg_resource_resolution_requires_app_trust_and_safe_paths() {
    use loom_compiler::{Trust, compile_with_resources, contract_with_resources};
    let libraries = Libraries::standard();
    let mut options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: true,
        pixels: false,
    };
    let drawings = r#"VStack { Svg("icons/logo.svg")
SVG("icons/logo.svg") }"#;
    let resolve = |path: &str| {
        assert_eq!(path, "icons/logo.svg");
        Some("<svg viewBox='0 0 4 4'><circle cx='2' cy='2' r='2'/></svg>".to_owned())
    };
    let document = compile_with_resources(drawings, &options, &resolve, None, false).unwrap().document;
    assert_eq!(document.vectors().len(), 1);
    assert!(contract_with_resources(drawings, &options, &resolve).is_ok());
    for bad in ["../outside.svg", "/root.svg", "x:y", "a..b", ""] {
        let source = format!("Svg(\"{bad}\")");
        let e = compile_with_resources(&source, &options, &resolve, None, false).err().unwrap();
        assert_eq!(e.message, format!("Svg file name {bad} must be relative, without .."));
    }
    for (trust, name) in [(Trust::User, "user"), (Trust::Untrusted, "untrusted")] {
        options.trust = trust;
        let e = compile_with_resources(drawings, &options, &|_| panic!("file callback for {name}"), None, false)
            .err()
            .unwrap();
        assert_eq!(e.message, format!("Svg requires inline data at {name} trust"));
        assert!(compile(r#"Svg("<svg width='1' height='1'/>")"#, &options).is_ok());
    }
}

#[test]
fn document_event_parameter_limits() {
    for (name, params, count, expected) in [
        ("liveScroll", "phase, y, id, t", 4, "phase, y, id, t"),
        ("windowInput", "a, b, c, d, e, f, g", 7, "kind, dx, dy, phase, precise, over, momentum"),
    ] {
        assert!(compiled(&format!("on {name}({params}) {{}}\nText(\"x\")")).is_ok());
        let source = format!("on {name}({params}, extra) {{}}\nText(\"x\")");
        assert_eq!(
            compiled(&source).err().unwrap().to_string(),
            format!("1:4: on {name} receives at most {count} arguments: {expected}")
        );
    }
}

#[test]
fn declared_enum_case_checked_inside_higher_order_function() {
    let source = "enum Tab { all, unread }\nfunc badge(tab: Tab, format: fn) = format(tab == .missing)\nText(badge(.all, x => str(x)))";
    assert_eq!(compiled(source).err().unwrap().to_string(), "2:50: unknown case missing on Tab");
}

#[test]
fn swift_scene_and_sound_arguments() {
    for (source, line, column, message) in [
        (
            "Scene3D { Mesh(geometry: [\"points\": [1]]) }",
            1,
            16,
            "Mesh(geometry:) takes colors, indices, normals, positions, not points",
        ),
        (
            "Scene3D(camera: .perspective()) { Model(\"a.glb\").mix(\"x\", blend: 1) }",
            1,
            59,
            "unknown .mix argument blend (additive, clip, joint, loop, sync, weight)",
        ),
        (
            "Scene3D(camera: .perspective()) { Model(\"a.glb\").mix(weight: 1) }",
            1,
            50,
            ".mix(\"clip\", weight:) needs a clip name",
        ),
        (
            "Scene3D(camera: .ortho(size: 4)) { Mesh(.cone) }",
            1,
            41,
            "Mesh shape is one of .box, .cylinder, .plane, .sphere",
        ),
        (
            "Scene3D(background: \"#000\") { Mesh(.box).materialColors([\"hood\": \"#111111\"]) }.frame(height: 100)",
            1,
            31,
            ".materialColors colours the glTF materials of a Model, not a Mesh",
        ),
        (
            "Scene3D(background: \"#000\") { Mesh(.box).sway(stiffness: 100) }.frame(height: 100)",
            1,
            42,
            ".sway(stiffness:) is 0.5…40",
        ),
        (
            "Scene3D(background: \"#000\") { Mesh(.box).sway(gust: 1) }.frame(height: 100)",
            1,
            42,
            ".sway takes amount:, damping:, kick:, push:, radius:, stiffness:, wind:",
        ),
        ("Text(\"x\").sound(loop: true)", 1, 11, ".sound(\"name\") needs a sound name"),
        (
            "Text(\"x\").sound(\"a\", bogus: 1)",
            1,
            22,
            "sound takes a name, then fade:, loop:, pan:, pitch:, playing:, range:, spatial:, trigger:, voices:, volume:",
        ),
        ("Text(\"x\").sound(\"a\", loop: true, loop: false)", 1, 34, "sound repeats loop"),
        ("Text(\"x\").sound(\"a\") { }", 1, 11, "sound takes values, not actions"),
        ("import audio\non key(code) { audio.nothing() }\nText(\"x\")", 2, 16, "unknown function audio.nothing"),
    ] {
        let error = compiled(source).err().unwrap();
        assert_eq!((error.line, error.column, error.message.as_str()), (line, column, message), "{source}");
    }
}

#[test]
fn swift_ascii_options() {
    for (source, line, column, message) in [
        ("Scene3D { Mesh(.box) }.ascii(aerialRange: [4])", 1, 24, ".ascii(aerialRange:) is [near, far] in world units"),
        ("Scene3D { Mesh(.box).ascii(.standard, exposure: 5) }", 1, 22, ".ascii(exposure:) on a 3D node is 0.25…2"),
        ("Scene3D { Mesh(.box).ascii(.standard, fill: 2) }", 1, 22, ".ascii(fill:) on a 3D node is 0…1"),
        (
            "Scene3D { Mesh(.box).ascii(.hero, detail: 5) }",
            1,
            22,
            ".ascii(detail:) on a 3D node is 1, 2, 3 or 4 (cells split 2, 3 or 4 ways)",
        ),
        ("Scene3D { Mesh(.box).ascii(.hero, tintMix: 2) }", 1, 22, ".ascii(tintMix:) on a 3D node is 0…1"),
    ] {
        let error = compiled(source).err().unwrap();
        assert_eq!((error.line, error.column, error.message.as_str()), (line, column, message), "{source}");
    }
}

#[test]
fn swift_ignored_argument_locations() {
    for (source, line, column, message) in [
        ("component Tag(entry: Entry) { Text(entry.name) }", 1, 11, "unknown type Entry"),
        (
            "Pager(reveal: \"x\") { Text(\"a\") }",
            1,
            7,
            "Pager takes selection: $page (or a value with .onChange) and its pages as children",
        ),
        (
            "state s = \"\"\nTextField(\"a\", text: $s).onTap { emit(\"at\", rootX) }",
            2,
            1,
            "the .onTap of a textField gets no pointer position (x, y, rootX, rootY); read the position on a view around it",
        ),
        (
            "Rect().reveal(sideways: []) { }",
            1,
            15,
            "reveal takes leading:, trailing:, trailingInset:, style:, surface:, surfaceRadius:, surfaceInset:, edge:, drag: and an action block",
        ),
        (
            "Rect().onSwipeDrag(style: \"x\") { }",
            1,
            20,
            "onSwipeDrag takes leading:, trailing:, edge: and an action block",
        ),
    ] {
        let error = compiled(source).err().unwrap();
        assert_eq!((error.line, error.column, error.message.as_str()), (line, column, message), "{source}");
    }
}

#[test]
fn scene_and_effect_spelling_suggestions_are_strict() {
    for (source, column, text) in [
        (
            "Scene3D(camer: .perspective(fov: 40)) { Mesh(.box) }",
            9,
            "Scene3D has no camer:, so this argument does nothing (did you mean camera:?)",
        ),
        (
            "Scene3D(camera: .perspective(fow: 40)) { Mesh(.box) }",
            9,
            "the camera .perspective has no fow:, so this argument does nothing (did you mean fov:?)",
        ),
        ("Rect().shadow(radus: 5)", 15, ".shadow has no radus:, so this argument does nothing (did you mean radius:?)"),
    ] {
        let found = theme_lints(source);
        assert_eq!(found.len(), 1, "{source}");
        assert_eq!((found[0].column, found[0].message.as_str(), found[0].strict), (column, text, true));
    }
}

#[test]
fn second_positional_value_warns_at_the_argument() {
    let warnings = theme_lints(r#"Text("a","b")"#);
    assert_eq!(warnings.len(), 1);
    let w = &warnings[0];
    assert_eq!((w.line, w.column, w.strict), (1, 10, true));
    assert_eq!(
        w.message,
        r#"Text takes one argument without a label, so this one replaces the one before it. Join the parts in one string: Text("\(name): \(value)")"#
    );
}

#[test]
fn unknown_labelled_modifiers_keep_their_arguments_and_warn() {
    let warnings = theme_lints("Rect().fram(width: 8, height: 8)");
    assert_eq!(warnings.len(), 1);
    assert_eq!((warnings[0].line, warnings[0].column), (1, 8));
    assert_eq!(
        warnings[0].message,
        "unknown modifier .fram (did you mean .frame?); its labels set properties of the view itself"
    );
}

#[test]
fn suggestions_and_property_lookup_exclude_compiler_fields() {
    for name in
        ["menuPoint", "tapPoint", "hoverPoint", "rowHeight", "changeOf", "onChangeOf", "greyTint", "secretFormat"]
    {
        assert!(loom_compiler::PropKey::named(name).is_none(), "{name}");
    }
    let warnings = theme_lints("Rect().me(width: 8)");
    assert_eq!(warnings[0].message, "unknown modifier .me; its labels set properties of the view itself");
}

#[test]
fn component_calls_and_scene_arguments_report_the_call_site() {
    for (source, line, column, message) in [
        ("Scene3D(sh@ows: false) { Panel3D(.texture, width: 2) { Rect() } }", 1, 26, "unknown view Panel3D"),
        ("component Panel() { slot body }\nVStack { Panel() }", 2, 10, "missing slot body for Panel"),
        (
            "Scene3D(camera: .ortho(size: 4)) { Light(.xambient) }",
            1,
            42,
            "Light is one of .ambient, .directional, .point",
        ),
        (
            "state text = \"\"\nVStack { SearchField(text: $text.ext) }",
            2,
            28,
            "expected a $binding: text: takes $slot, a whole state slot, or a component parameter that was given one; a field or a list item cannot be bound; keep the text in a slot of its own and copy it into the item in .onChange { … newValue … }",
        ),
    ] {
        let error = compiled(source).err().unwrap();
        assert_eq!((error.line, error.column, error.message.as_str()), (line, column, message));
    }
    assert!(compiled("Scene3D(camera: .ortho(size: 4)) { Model(asset: \"a\") }").is_ok());
}

#[test]
fn source_locations_and_suggestions_follow_swift_spelling() {
    let error = compiled("ScrollView(.horizon\n) { LazyHStack { for i in range(3) { Rect() } } }").err().unwrap();
    assert_eq!(
        (error.line, error.column, error.message.as_str()),
        (1, 12, "ScrollView axis must be .horizontal or .vertical")
    );
    let error = compiled("state note = \"Draf👋t\"\nText($no-e)").err().unwrap();
    assert_eq!((error.line, error.column), (2, 6));
    assert_eq!(
        error.message,
        "unknown state no: binding: takes $slot, a whole state slot, or a component parameter that was given one; a field or a list item cannot be bound; pass the value as a plain argument and change it in .onChange { … newValue … }"
    );
    let error = compiled("Text(\"a\").onLo\u{301}ress { emit(\"at\", rootX) }").err().unwrap();
    assert!(error.message.starts_with("unknown action modifier .onLo\u{301}ress; a block goes on"));
    let warnings = theme_lints("Rect().hover(width: 8)");
    assert_eq!(warnings.len(), 1);
    assert_eq!(
        warnings[0].message,
        "unknown modifier .hover (did you mean .hoverColor, .hoverImage, .hoverTint?); its labels set properties of the view itself"
    );
}

#[test]
fn logical_operators_pass_values_and_preserve_the_result_type() {
    for (source, message) in [
        ("func choose(a: string, b: string) -> int = a || b", "expected int, got string"),
        ("func choose(a: bool, b: bool) -> int = a && b", "expected int, got bool"),
    ] {
        let failure = compiled(&format!("{source}\nText(\"\")")).err().expect("expected compile diagnostic");
        assert_eq!((failure.line, failure.column, failure.message.as_str()), (1, 6, message));
    }
    for source in [
        "func choose(a: string?, b: string) -> string = a || b\nText(choose(nil, \"Ada\"))",
        "func ranked(options: record) -> [record] = sortBy(options, item => -item.value)\nText(\"\")",
        "func shown(tags: [string?]) -> string = str(tags)\nstate tags: [string] = [\"a\"]\nText(shown(tags))",
    ] {
        compiled(source).unwrap();
    }
}

#[test]
fn trailing_action_arguments_and_plain_event_names() {
    for action in ["emit(\"a\",)", "send(\"a\", 1,)", "items.append(\"c\",)", "items.remove(at: 0,)", "items.remove(at)"] {
        compiled(&format!("state items = [\"a\"]\nstate at = 0\nText(\"a\").onTap {{ {action} }}")).unwrap();
    }
    let invalid = compiled(r#"Text("").onTap { emit("event-\(1)") }"#).err().expect("expected compile diagnostic");
    assert!(invalid.message.starts_with("emit needs an event name as a string literal"));
    let title = compiled("state x = 1\ntitle \"X \\(x)\"\nText(\"\")").err().expect("expected compile diagnostic");
    assert_eq!((title.line, title.column, title.message.as_str()), (2, 7, r"title is plain text and cannot hold \(…)"));
}

#[test]
fn duplicate_declarations_point_at_the_repeated_name() {
    for (source, diagnostic) in [
        ("enum Tab {\n    all,\n    all\n}\nText(\"\")", "3:5: duplicate case all"),
        ("type Row {\n    id: int,\n    id: int\n}\nText(\"\")", "3:5: duplicate field id"),
        ("import kit from \"./a.loom\"\nimport kit\nText(\"\")", "2:8: duplicate import name kit"),
    ] {
        assert_eq!(compiled(source).err().unwrap().to_string(), diagnostic);
    }
}

#[test]
fn merged_literals_supply_all_required_fields_and_async_fallbacks_keep_their_type() {
    let merged = r#"type User { name: string, age: int }
state u: User = [...["name": "Ada"], "name": "Grace"]
Text("")"#;
    assert_eq!(compiled(merged).err().unwrap().to_string(), "2:7: missing field age on User");
    let fallback = r#"type Item { count: int }
state item: Item? = nil
state n: int = 0
func make(v: int) -> Item = ["count": v]
async func fresh() { return 1 }
Button("Go") { n = (item ?? make(await fresh())).missing }"#;
    assert_eq!(compiled(fallback).err().unwrap().to_string(), "6:50: unknown field missing on Item");
}

#[test]
fn absent_and_explicit_nil_field_indexes_have_distinct_bytecode() {
    use loom_compiler::{ActionOp, Instr, Value};
    let doc = compiled(r#"state rec = ["": ["on": false]]
on go() { rec.on = true; rec[nil].on = true }
Text("x")"#).unwrap().document;
    let indexes: Vec<_> = doc.actions.iter().flat_map(|a| &a.ops).filter_map(|op| match op {
        ActionOp::SetField { index, .. } => Some(doc.exprs[*index as usize].code.as_slice()),
        _ => None,
    }).collect();
    assert_eq!(indexes, [&[Instr::Push(Value::Null)][..], &[Instr::Push(Value::string(""))][..]]);
}

#[test]
fn a_let_shadowing_a_state_stays_immutable_in_a_handler() {
    let source = "state progress = 0\nRect().onSwipeDrag { let progress = 1\n progress = 2 }";
    assert_eq!(compiled(source).err().unwrap().to_string(), "3:2: progress is a let; declare it with var to change it");
}

#[test]
fn both_members_of_a_recursive_cycle_depend_on_runtime_state() {
    use loom_compiler::{Instr, PropKey, PropValue};
    let source = r#"state base = 7
func even(n) = n > 0 ? odd(n - 1) : base
func odd(n) = n > 0 ? even(n - 1) : 100
VStack {
    Text("\(even(1))")
    Text("\(odd(1))")
}"#;
    let document = compiled(source).unwrap().document;
    for (index, node) in document.nodes.iter().take(2).enumerate() {
        let Some(PropValue::Expr(text)) = node.prop(PropKey::Text) else { panic!("expected dynamic text") };
        assert!(document.exprs[*text as usize].code.contains(&Instr::Apply(index as i32, 1)));
    }
}

#[test]
fn inline_for_compiles_only_the_selected_action_branch() {
    let source = r#"state flag = false
state log = []
func note(text) { log.append(text) }
component Row(value, id) {
    Button("Go") {
        if value != nil {
            let before = value
            value = !value
            note("\(id) was \(before)")
        } else {
            note("\(id) has no value")
        }
        let last = "after \(id)"
        log.append(last)
    }.id(id)
}
VStack {
    inline for r in [["id": "a", "value": $flag], ["id": "b"]] { Row(value: r.value, id: r.id) }
}"#;
    let document = compiled(source).unwrap().document;
    assert_eq!((document.nodes.len(), document.exprs.len(), document.actions.len()), (5, 10, 4));
}

#[test]
fn a_record_spread_still_merges_when_a_function_shadows_the_builtin() {
    let source = r#"func mergeRecord(a, b) = 123
state total = mergeRecord(1, 2)
state merged = [...["a": 1], "b": 2]
Text(str(total))"#;
    let document = compiled(source).unwrap().document;
    assert_eq!(document.state[0].initial.as_int(), Some(123));
    let merged = document.state[1].initial.as_record().unwrap();
    assert_eq!(merged.get("a").and_then(loom_compiler::Value::as_int), Some(1));
    assert_eq!(merged.get("b").and_then(loom_compiler::Value::as_int), Some(2));
}

#[test]
fn missing_module_member_is_not_a_missing_host_import() {
    let libraries = Libraries::standard();
    let resolve = |_: &str, _: Option<&str>| {
        Ok(loom_compiler::ModuleSource { id: "parts".into(), text: "func title() = \"Title\"".into() })
    };
    let error = compile(
        "import part from \"./parts.loom\"\nText(part.subtitle())",
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &libraries,
            resolver: Some(&resolve),
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .err()
    .unwrap();
    assert_eq!((error.line, error.column), (2, 6));
    assert_eq!(error.message, "part.subtitle is not a function part exports: a module exports pure functions only, whose body is an expression or lets and ifs where every path returns");
}

#[test]
fn text_content_transitions_warn_on_buttons_and_containers() {
    let libraries = Libraries::standard();
    let lint = |source: &str| {
        compile(
            source,
            &Options {
                trust: loom_compiler::Trust::App,
                prelude: None,
                libraries: &libraries,
                resolver: None,
                source_id: None,
                lints: true,
                pixels: false,
            },
        )
        .unwrap()
        .warnings
    };
    for name in ["textMorph", "stream", "push", "pushUp", "pushDown", "pushNumeric"] {
        let button = lint(&format!("state n = 0\nButton(\"Count\") {{ n += 1 }}.contentTransition(\"{name}\")"));
        assert_eq!(
            button.iter().map(|w| w.message.as_str()).collect::<Vec<_>>(),
            vec![format!(
                ".contentTransition(\"{name}\") on Button(\"title\") does nothing: the title is a child Text and the modifier stays on the button. Write Button {{ Text(…).contentTransition(\"{name}\") }}.onTap {{ … }}"
            )],
            "button {name}"
        );
        let container = lint(&format!("VStack {{ Text(\"a\") }}.contentTransition(\"{name}\")"));
        assert_eq!(
            container.iter().map(|w| w.message.as_str()).collect::<Vec<_>>(),
            vec![format!(
                ".contentTransition(\"{name}\") animates the string of a Text; on VStack it only fades children that are swapped. Put it on the Text whose string changes"
            )],
            "container {name}"
        );
        let text = lint(&format!("Text(\"a\").contentTransition(\"{name}\")"));
        assert!(text.is_empty(), "text {name}: {text:?}");
    }
    assert!(lint("VStack { Text(\"a\") }.contentTransition(\"fade\")").is_empty());
}
