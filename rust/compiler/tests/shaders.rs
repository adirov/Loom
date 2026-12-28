#![forbid(unsafe_code)]

use loom_compiler::shader::{Expr, Item, Location, Stmt, parse};

fn reject(source: &str, line: u32, column: u32, message: &str) {
    let failure = parse(source).unwrap_err();
    assert_eq!(failure.loc, Location { line, column });
    assert_eq!(failure.message, message);
}

#[test]
fn shader_syntax_preserves_precedence_and_locations() {
    let syntax =
        parse("constant uint mask = 0xFFFFu;\nLOOM_FILL(ring) {\n return a + b * c ? d.xyz : tex.sample(u, p);\n}")
            .unwrap();
    assert_eq!(syntax.items.len(), 2);
    assert!(matches!(syntax.expressions[0].kind, Expr::Int(65535, true)));
    let Item::Entry { kind: loom_shader_program::Kind::Fill, name: "ring", body, .. } = &syntax.items[1] else {
        panic!()
    };
    let Stmt::Return(Some(value)) = syntax.statements[body[0]].kind else { panic!() };
    let expression = &syntax.expressions[value];
    assert_eq!(expression.loc, Location { line: 3, column: 9 });
    let Expr::Ternary(condition, yes, no) = expression.kind else { panic!() };
    let Expr::Binary("+", _, product) = syntax.expressions[condition].kind else { panic!() };
    assert!(matches!(syntax.expressions[product].kind, Expr::Binary("*", _, _)));
    assert!(matches!(syntax.expressions[yes].kind, Expr::Member(_, "xyz")));
    assert!(matches!(&syntax.expressions[no].kind,Expr::Method(_,"sample",args) if args.len()==2));
}

#[test]
fn shader_helpers_and_control_flow() {
    let source = "static inline float scale(thread const float2 &a, int i){ return a[i]; }
LOOM_FILL(f) {
    float v[2] = { .5h, 3e-2f };
    for (int i=0;i<2;++i) { if(v[i]==0.) continue; else v[i]*=2; }
    return half4(v[0]);
}";
    let syntax = parse(source).unwrap();
    assert!(matches!(&syntax.items[0],Item::Function{params,..} if params.len()==2 && params[0].reference));
    assert!(syntax.statements.iter().any(|s| matches!(s.kind, Stmt::Loop { .. })));
    assert!(syntax.statements.iter().any(|s| matches!(s.kind, Stmt::Branch(..))));
}

#[test]
fn shader_lexical_limits_and_locations() {
    reject(&" ".repeat(262145), 1, 1, "a shader is at most 256 KB of source");
    assert!(parse(&" ".repeat(262144)).is_ok());
    reject(&";".repeat(65537), 1, 65538, "a shader has at most 65536 tokens");
    assert!(parse(&";".repeat(65536)).is_ok());
    reject(&"a".repeat(65), 1, 66, "identifiers are at most 64 characters");
    reject("/* ♥\nabc", 2, 4, "unterminated comment");
    reject("/* ♥ */\n  #include", 2, 3, "preprocessor lines (#include, #define, …) are not part of Loom shaders");
    for (source, message) in [
        ("0x", "expected hexadecimal digits"),
        ("0x100000000", "integer literal is out of range"),
        ("1.1e-", "expected exponent digits"),
        ("2.3ff", "unexpected suffix on number 2.3"),
        ("19abc", "unexpected suffix on an integer literal"),
        ("4294967296", "integer literal 4294967296 is out of range"),
        ("1e90", "float literal 1e90 is out of range"),
    ] {
        reject(&format!("  {source}"), 1, 3, message);
    }
}

#[test]
fn shader_parser_limits() {
    reject(
        "LOOM_FILL(f){while(true){}}",
        1,
        14,
        "while loops are not part of Loom shaders; use a for loop with a constant bound and break",
    );
    reject("void f(float *x) {}", 1, 14, "pointers are not part of Loom shaders");
    reject("LOOM_FILL(f){return 1}", 1, 22, "expected ; before }");
    for (source, message) in [
        (format!("LOOM_FILL(f){{return {}0;}}", "!".repeat(100)), "shader code is nested too deeply"),
        (format!("LOOM_FILL(f){{return a{};}}", ".x".repeat(17)), "too many member accesses in one expression"),
        (format!("LOOM_FILL(f){{return g({}0);}}", "1,".repeat(16)), "a call takes at most 16 arguments"),
        (format!("constant int x[257]={{{}0}};", "1,".repeat(256)), "an initializer has at most 256 values"),
        (format!("float f({}int a){{return 0;}}", "int b,".repeat(16)), "a function takes at most 16 parameters"),
    ] {
        assert_eq!(parse(&source).unwrap_err().message, message);
    }
}

#[test]
fn a_left_associative_chain_has_flat_storage() {
    let source = format!("LOOM_FILL(f){{return {}1;}}", "1+".repeat(30_000));
    let tree = parse(&source).unwrap();
    assert_eq!(tree.expressions.len(), 60_001);
}

#[test]
fn typed_programs_share_the_shader_wire_types() {
    use loom_shader_program::{Kind, Program, Stmt as Instruction};
    let source = r#"constant float weights[2] = {0.5,0.25};
float gain(float value, thread const LoomUniforms& u) { return value * (u.time + 1.0); }
LOOM_FILL(light) {
    float2 p = position / u.size;
    float a = 0.;
    for(int i=0; i<2; ++i) { a += weights[i]; }
    return float4(p, gain(a,u),1.);
}"#;
    let program = loom_compiler::shader::compile(source, "light").unwrap();
    assert_eq!(program.kind, Kind::Fill);
    assert_eq!(program.globals.len(), 1);
    assert_eq!(program.functions[0].parameters, 1);
    assert!(program.functions[1].body.iter().any(|s| matches!(s, Instruction::Loop { count: 2, .. })));
    let bytes = program.encode().unwrap();
    assert_eq!(Program::decode(&bytes).unwrap(), program);
    assert_eq!(Program::from_value(&program.value().unwrap()).unwrap(), program);
}

#[test]
fn shader_limits_and_readonly_values() {
    for (statement, message) in [
        ("for(int i=0;i<1025;i++){}", "a for loop runs at most 1024 times; this one runs 1025"),
        ("for(int i=0;i<1024;i++){for(int j=0;j<65;j++){}}", "nested for loops run at most 65536 times in all"),
        ("for(int i=0;i<4;i++) { i++; }", "the counter of a for loop is read-only"),
        ("float x[257];", "an array size is a constant from 1 to 256"),
        ("float2 x = 0.; x.xx = 1.;", "an assigned swizzle names each component once"),
        ("break;", "break and continue belong in a for loop"),
    ] {
        let source = format!("LOOM_FILL(f) {{\n {statement}\n return float4(1.);\n}}");
        let err = loom_compiler::shader::compile(&source, "f").unwrap_err();
        assert_eq!(err.message, message);
        assert_eq!(err.loc.line, 2);
    }
}

#[test]
fn bounded_shader_lowering_rejects_pathological_expressions() {
    for expression in
        [format!("{}1.", "1.+".repeat(20000)), format!("{}float4(1.){}", "loom_color(".repeat(35), ")".repeat(35))]
    {
        let source = format!("LOOM_FILL(f) {{ return {expression}; }}");
        assert!(loom_compiler::shader::compile(&source, "f").is_err());
    }
}

#[test]
fn shader_records_match_the_swift_document_writer() {
    use loom_compiler::{Options, Trust, compile, libraries::Libraries, shader};
    let libs = Libraries::standard();
    let options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &libs,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let mut doc = compile("Text(\"x\")", &options).unwrap().document;
    for (source, expected) in [
        (
            "LOOM_FILL(f) { return half4(M_PI_F * 2.0, M_1_PI_H, u.time, 1.0); }",
            "4c4f4f4d06000d0001780770726f6772616d01660167026776046b696e6401760162016c017001720466696c6c0301020503040506070408090a0b00000000000103000100000501000000000800080106010802060206040300030006000602030c0300060203060606031a0360060203000400000040fb211940060203000400000080305fd43f0602030c03060602030004000000000000f03f060103500300036006000600050c030200",
        ),
        (
            "LOOM_COLOR_EFFECT(f) { return color * loom_color(u.args[1]); }",
            "4c4f4f4d06000d0001780770726f6772616d01660167026776046b696e6401760162016c0170017205636f6c6f720301020503040506070408090a0b00000000000103000100000501000000000800080106010802060306040300030006000602030c030006040300030206000602030c0302060203060604031203040602030803020604031a03600604031203040603031e0602030e06020302030206030300030203040603031e0602030e060203020302060103060603031e0602030e060203020302060103060602035003600300036006000600050c030200",
        ),
        (
            "LOOM_FILL(f) { float x=0.; for(int i=0;i<4;i++){x+=u.args[i].x;} return float4(x); }",
            "4c4f4f4d06000d0001780770726f6772616d01660167026776046b696e6401760162016c017001720466696c6c0301020503040506070408090a0b00000000000103000100000501000000000800080106010802060406040300030006000602030c0300060403000302060006020300040000000000000000060603040304030003080302060106040300030206000604031203000602030803020603031e0602030e06020308030406010300060203060603031a0360060203080302060303500348034a0300036006000600050c030200",
        ),
    ] {
        let program = shader::compile(source, "f").unwrap();
        doc.meta.set("program", shader::program_value(&program).unwrap());
        let bytes = doc.encoded().unwrap();
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, expected, "{source}");
    }
}

#[test]
fn shader_layers_follow_reachable_nodes_and_portable_shaders_carry_both_forms() {
    use loom_compiler::{NodeKind, Options, PropKey, PropValue, Trust, Value, compile, libraries::Libraries};
    let libs = Libraries::standard();
    let options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &libs,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let source = r#"HStack {
  if false { VStack { Text("hidden") }.id("amount") }
  VStack { Text("1") }.id("amount")
  Media("diamond").snapshotSource(["amount"], padding: 2).frame(width: 40, height: 40)
}"#;
    let doc = compile(source, &options).unwrap().document;
    let layers = doc.meta.get("shaderTextureLayers").unwrap().as_list().unwrap();
    assert_eq!(layers.len(), 1);
    let node = &doc.nodes[layers[0].as_int().unwrap() as usize];
    assert_eq!(node.kind, NodeKind::Vstack);
    assert_eq!(node.prop(PropKey::Id), Some(&PropValue::Constant(Value::string("amount"))));
    let code = "LOOM_FILL(f) { return half4(1.0); }";
    let doc = compile(&format!("shader f \"\"\"\n{code}\n\"\"\"\nMetalView(\"f\")"), &options).unwrap().document;
    let shader = doc.meta.get("shaders").unwrap().as_record().unwrap().get("f").unwrap().as_record().unwrap();
    let program = loom_compiler::shader::compile(code, "f").unwrap();
    assert_eq!(shader.get("source").unwrap().as_str().unwrap(), program.metal_source("f").unwrap());
    assert_eq!(shader.get("program"), Some(&loom_compiler::shader::program_value(&program).unwrap()));
}

#[test]
fn a_matrix_made_of_one_number_or_none_has_all_its_numbers() {
    let compile = |line: &str| {
        let source = format!("LOOM_FILL(f) {{ {line} return half4(half3(m * float3(position, 1)), 1); }}");
        loom_compiler::shader::compile(&source, "f").unwrap()
    };
    let zero = compile("float3x3 m = float3x3(0, 0, 0, 0, 0, 0, 0, 0, 0);");
    assert_eq!(compile("float3x3 m;"), zero);
    assert_eq!(compile("float3x3 m = float3x3();"), zero);
    let unit = compile("float3x3 m = float3x3(1.0, 0, 0, 0, 1.0, 0, 0, 0, 1.0);");
    assert_eq!(compile("float3x3 m = float3x3(1);"), unit);
    let once = compile("float3x3 m = float3x3(sin(position.x));");
    assert_eq!(once.wgsl_source().unwrap().matches("sin(").count(), 1);
}

#[test]
fn a_statement_too_deep_for_the_reader_is_refused_at_its_line() {
    use loom_compiler::{Options, Trust, Value, compile, libraries::Libraries, shader};
    fn deepest(value: &Value) -> usize {
        if let Some(list) = value.as_list() {
            list.iter().map(|v| 1 + deepest(v)).max().unwrap_or(0)
        } else if let Some(record) = value.as_record() {
            record.iter().map(|(_, v)| 1 + deepest(v)).max().unwrap_or(0)
        } else {
            0
        }
    }
    let libs = Libraries::standard();
    let page = |code: &str, trust| {
        let options = Options {
            trust,
            prelude: None,
            libraries: &libs,
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        let source = format!("shader f \"\"\"\n{code}\n\"\"\"\nMetalView(\"f\")");
        compile(&source, &options).map(|made| deepest(&made.document.meta.get("shaders").unwrap().clone()) + 1)
    };
    let shader = |body: &str| format!("LOOM_FILL(f) {{\nfloat x = u.time;\nfloat v[2];\n{body}\nreturn half4(x);\n}}");
    let chain = |n: usize| {
        let branches = (0..n).map(|i| format!("if (x == {i}.0) {{ x = 2.0; }} else\n")).collect::<String>();
        (shader(&format!("{branches}{{ x = 3.0; }}")), 4 + n)
    };
    let sum = |n: usize| (shader(&format!("x = x{};", " + u.time".repeat(n))), 5);
    let target = |n: usize| (shader(&format!("v[int(x{})] = 1.0;", " + u.time".repeat(n))), 5);
    let test =
        |n: usize| (shader(&format!("for (int i = 0; float(i) < x{}; i++) {{ x = 1.0; }}", " + x".repeat(n))), 5);
    let inside = |n: usize| {
        let sum = " + x".repeat(n);
        (shader(&format!("for (int i = 0; i < 2; i++) {{\nif (x > 1.0) {{\nx = 1.0;\nx = x{sum};\n}}\n}}")), 8)
    };
    let families: [&dyn Fn(usize) -> (String, usize); 5] = [&chain, &sum, &target, &test, &inside];
    for family in families {
        let last = (1..128).take_while(|&n| page(&family(n).0, Trust::App).is_ok()).last().unwrap();
        assert!((126..=127).contains(&page(&family(last).0, Trust::App).unwrap()));
        let (code, line) = family(last + 1);
        let program = shader::compile(&code, "f").unwrap();
        assert!(deepest(&shader::program_value(&program).unwrap()) + 3 > 127);
        for trust in [Trust::App, Trust::Untrusted] {
            let failure = page(&code, trust).err().unwrap().to_string();
            assert!(failure.starts_with(&format!("{line}:")), "{line} {failure}");
            assert!(failure.ends_with("or move inner branches and loops into a function"), "{failure}");
        }
    }
    let custom = format!("{}\nfloat g() {{ return as_type<float>(1); }}", chain(100).0);
    assert!(page(&custom, Trust::App).is_ok());
}
