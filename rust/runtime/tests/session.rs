#![forbid(unsafe_code)]
use loom_runtime::{
    binary::DecodeProfile,
    document::decode,
    model::{SlotId, Trust, Value},
    session::{Event, Input, Session},
    values::Error,
};

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn opens_on_swift_bytecode_and_updates_text_after_tap() {
    let data = bytes(
        "4c4f4f4d04000300017804646f6e650001010500000201010001000502010100000101030002000100230300000000000700",
    );
    let mut session =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    assert_eq!(session.instances().len(), 1);
    assert_eq!(
        session
            .values()
            .text(session.properties()[0].value)
            .unwrap(),
        ""
    );
    session
        .step(&[Event::Activate {
            instance: 0,
            property: 35,
        }])
        .unwrap();
    assert_eq!(session.values().text(session.state()[0]).unwrap(), "done");
    assert_eq!(
        session
            .values()
            .text(session.properties()[0].value)
            .unwrap(),
        "done"
    );
    let pointer = session.instances().as_ptr();
    let rev = session.revision();
    session.step(&[]).unwrap();
    assert_eq!(session.revision(), rev);
    assert_eq!(session.instances().as_ptr(), pointer);
    assert_eq!(
        session.step(&[
            Event::Set(SlotId(0), Input::Text("other")),
            Event::Set(SlotId(2), Input::Null)
        ]),
        Err(Error::InvalidReference)
    );
    assert_eq!(session.values().text(session.state()[0]).unwrap(), "done");
    assert_eq!(session.revision(), rev);
}

#[test]
fn branch_and_integer_formatting_follow_slot_updates() {
    let data = bytes(
        "4c4f4f4d0a000200017800000101030200010801000003000609120b0701000003060607090101000103000100010000000000070000",
    );
    let mut session =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    for (i, expected) in [
        (0, "false"),
        (1, "true"),
        (2, "true"),
        (3, "false"),
        (i64::MAX, "false"),
    ] {
        session
            .step(&[Event::Set(SlotId(0), Input::Int(i))])
            .unwrap();
        assert_eq!(
            session
                .values()
                .text(session.properties()[0].value)
                .unwrap(),
            expected
        );
    }
    for (d, text) in [
        (999_999_500_000_000.0, "999999500000000"),
        (1_000_000_500_000_000.0, "1000000500000000"),
        (-1_500_000_500_000_000.0, "-1500000500000000"),
        (12_000_000_500_000_000.0, "12000000500000000"),
        (9_007_199_254_740_992.0, "9007199254740992"),
        (1e18, "1000000000000000000"),
        (1e19, "1e+19"),
        (-1e19, "-1e+19"),
        (1.5, "1.5"),
        (40.0, "40"),
    ] {
        assert_eq!(session.values().text(Value::Double(d)).unwrap(), text);
    }
}

#[test]
fn imports_nested_state_before_open_and_keeps_it_across_turns() {
    let data = bytes(
        "4c4f4f4d0600040001780161016201020203000101080003020200010301000302090101000103000100010000000000070000",
    );
    let mut session = Session::open_with_state(
        decode(&data, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[(
            SlotId(0),
            Input::Record(&[
                ("new", Input::List(&[Input::Int(2)])),
                ("a", Input::Text("abc")),
            ]),
        )],
    )
    .unwrap();
    assert_eq!(
        session
            .values()
            .text(session.properties()[0].value)
            .unwrap(),
        "abc"
    );
    session.step(&[Event::Handler("unused", &[])]).unwrap();
    assert_eq!(
        session.values().text(session.state()[0]).unwrap(),
        "{a: abc, new: [2]}"
    );
}

#[test]
fn reordered_rows_keep_each_duplicate_in_order_and_reinsertions_get_new_ids() {
    let data = bytes(
        "4c4f4f4d0400040004726f77730161016200010106030502050305020002010100010200000303000100010100100002270100280101010000000001010200000700",
    );
    let mut session =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let rows = |s: &Session<'_>| {
        s.instances()
            .iter()
            .filter(|i| i.row_key.is_some())
            .map(|i| i.identity)
            .collect::<Vec<_>>()
    };
    let before = rows(&session);
    session
        .step(&[Event::Set(
            SlotId(0),
            Input::List(&[Input::Text("b"), Input::Text("a"), Input::Text("a")]),
        )])
        .unwrap();
    assert_eq!(rows(&session), [before[1], before[0], before[2]]);
    session
        .step(&[Event::Set(SlotId(0), Input::List(&[]))])
        .unwrap();
    session
        .step(&[Event::Set(SlotId(0), Input::List(&[Input::Text("a")]))])
        .unwrap();
    assert!(!before.contains(&rows(&session)[0]));
}

#[test]
fn changing_a_scalar_slot_keeps_instances_and_ignores_an_equal_write() {
    let data = bytes("4c4f4f4d040002000178000101030d00010201000901010001030001000100000000000700");
    let mut session =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    assert!(session.changed().is_none());
    let storage = session.instances().as_ptr();
    let values = session.properties().as_ptr();
    session
        .step(&[Event::Set(SlotId(0), Input::Int(27))])
        .unwrap();
    assert_eq!(session.changed(), Some([0_u32].as_slice()));
    assert_eq!(session.instances().as_ptr(), storage);
    assert_eq!(session.properties().as_ptr(), values);
    assert_eq!(
        session
            .values()
            .text(session.properties()[0].value)
            .unwrap(),
        "27"
    );
    let rev = session.revision();
    session
        .step(&[Event::Set(SlotId(0), Input::Int(27))])
        .unwrap();
    assert_eq!(session.revision(), rev);
}

#[test]
fn host_replies_match_arguments_and_source_generations_drop_old_results() {
    use loom_runtime::{
        document::{HostCall, Source},
        host::{Binding, Effect, Kind, Reply},
        model::{ExprId, TableRange},
    };
    let data = bytes(
        "4c4f4f4d0400030001730c746578742e6d65617375726500010105000102010301000d00010901010001030001000100000000000700",
    );
    let bind = Binding {
        name: "text.measure",
        kind: Kind::Pure,
        access: Trust::App,
        min_arguments: 1,
        max_arguments: 1,
        replies: &[
            Reply {
                arguments: &[Input::Text("")],
                value: Input::Int(0),
            },
            Reply {
                arguments: &[Input::Text("ab")],
                value: Input::Int(16),
            },
        ],
    };
    let mut s = Session::open_with_host(
        decode(&data, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[],
        &[bind],
    )
    .unwrap();
    s.step(&[Event::Set(SlotId(0), Input::Text("ab"))]).unwrap();
    assert_eq!(s.values().text(s.properties()[0].value).unwrap(), "16");
    assert_eq!(
        s.step(&[Event::Set(SlotId(0), Input::Text("abc"))]),
        Err(Error::MissingReply(0))
    );
    assert_eq!(s.values().text(s.state()[0]).unwrap(), "ab");
    let mut doc = decode(&data, DecodeProfile::Bundled).unwrap();
    doc.program.instructions.truncate(1);
    doc.program.expressions[0].count = 1;
    doc.program.arguments.push(ExprId(0));
    doc.sources.push(Source {
        slot: SlotId(0),
        call: HostCall {
            function: 0,
            arguments: TableRange { start: 0, count: 1 },
        },
    });
    let mut session = Session::open_with_host(
        doc,
        Trust::App,
        &[],
        &[Binding {
            kind: Kind::Source,
            ..bind
        }],
    )
    .unwrap();
    assert!(matches!(
        session.effects(),
        [Effect::Subscribe { generation: 1, .. }]
    ));
    session
        .step(&[Event::Source {
            slot: SlotId(0),
            generation: 1,
            value: Input::Text("new"),
        }])
        .unwrap();
    assert!(matches!(
        session.effects(),
        [Effect::Subscribe { generation: 2, .. }]
    ));
    session
        .step(&[Event::Source {
            slot: SlotId(0),
            generation: 1,
            value: Input::Text("old"),
        }])
        .unwrap();
    assert!(session.effects().is_empty());
    assert_eq!(session.values().text(session.state()[0]).unwrap(), "new");
}

#[test]
fn ordinary_action_operations_mutate_lists_records_and_locals() {
    let data = bytes(
        "4c4f4f4d0700080005746f74616c04726f7773046974656d016e07656e61626c6564047365656e02676f01010400040103000206020302030403080003000501000f02010009010101000300010003040302000003060600010200030100000302060001000312010100010000010003140200030205010102010101010201020304010103010d09010a00020a00030000040000050101060201010b010107050208040403030c000900010100000a0d0b0406030c0d0e0103000100010000000107000000070000",
    );
    let mut page =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    page.step(&[Event::Handler("go", &[])]).unwrap();
    let state = page
        .state()
        .iter()
        .map(|&v| page.values().text(v).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(state, ["6", "[6, 9]", "{n: 5}", "true"]);
    let [loom_runtime::host::Effect::Emit { name, args, .. }] = page.effects() else {
        panic!()
    };
    assert_eq!(page.values().string(*name).unwrap(), "seen");
    assert_eq!(args[1..], [Value::Int(5), Value::Bool(true)]);
    page.step(&[Event::Clock(20.0)]).unwrap();
    assert_eq!(page.state()[0], Value::Int(6));
}

#[test]
fn lazy_ranges_only_build_requested_rows_and_keep_overlapping_ids() {
    let data = bytes(
        "4c4f4f4d0400020005636f756e7400010103c09a0c000301010001020002020009010100030300010001020010000227010028010101000d000001010200000700",
    );
    let mut page =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    assert_eq!(page.instances().len(), 2);
    let list = page.instances()[1].identity;
    assert_eq!(page.lazy_rows(list), Some((100_000, 0..0)));
    page.with_row_keys(list, 99_998..100_000, |_, keys| {
        assert_eq!(keys, &[Value::Int(99_998), Value::Int(99_999)])
    })
    .unwrap();
    assert_eq!(page.instances().len(), 2);
    page.step(&[Event::Rows(list, 99_997..99_999)]).unwrap();
    assert_eq!(page.instances().len(), 6);
    let storage = page.instances().as_ptr();
    let revision = page.revision();
    for n in 0..1_000 {
        page.step(&[Event::Clock(n as f64 / 120.0)]).unwrap();
        page.step(&[Event::Rows(list, 99_997..99_999)]).unwrap();
    }
    assert_eq!(page.instances().as_ptr(), storage);
    assert_eq!(page.revision(), revision);
    assert_eq!(
        page.step(&[Event::Clock(1.0)]),
        Err(Error::InvalidReference)
    );
    let retained = page.instances()[4].identity;
    assert_eq!(page.instances()[4].row_index, Some(99_998));
    page.step(&[Event::Rows(list, 99_998..100_000)]).unwrap();
    assert_eq!(page.instances()[2].identity, retained);
    assert_eq!(page.instances()[4].row_key, Some(Value::Int(99_999)));
    assert_eq!(
        page.step(&[Event::Rows(list, 99_999..100_001)]),
        Err(Error::InvalidReference)
    );
    assert_eq!(page.lazy_rows(list), Some((100_000, 99_998..100_000)));
    page.step(&[Event::Set(SlotId(0), Input::Int(2))]).unwrap();
    assert_eq!(page.lazy_rows(list), Some((2, 2..2)));
    assert_eq!(page.instances().len(), 2);
    page.step(&[Event::Rows(list, 0..2)]).unwrap();
    page.step(&[Event::Rows(list, 0..0)]).unwrap();
    assert_eq!(page.instances().len(), 2);
}

#[test]
fn record_loop_builds_key_value_pairs_in_swift_field_order() {
    let data = bytes(
        "4c4f4f4d06000500057461626c6501610162036b6579010202030001010800030203040002010100020200030400030300010001010010000227010028010101000000000101020000070000",
    );
    let page = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let keys = page
        .instances()
        .iter()
        .filter_map(|i| i.row_key)
        .map(|k| page.values().text(k).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(keys, ["a", "b"]);
}

#[test]
fn standard_pure_functions_obey_arity_and_explicit_host_overrides() {
    use loom_runtime::host::{Binding, Kind, Reply};
    let data = bytes(
        "4c4f4f4d0400060005636f756e740c666f726d61742e62797465730f666f726d61742e6475726174696f6e0b746578742e646967697473046132623300010103801803020304030201000d00010201000d0101020005050d02010004030001000100000300010001010003000100010200000000030001020300000700",
    );
    let document = || decode(&data, DecodeProfile::Bundled).unwrap();
    let mut p = Session::open(document(), Trust::App).unwrap();
    let strings = |s: &Session<'_>| {
        s.properties()
            .iter()
            .map(|p| s.values().text(p.value).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(strings(&p), ["1.5 KB", "25:36", "23"]);
    p.step(&[Event::Set(SlotId(0), Input::Int(65))]).unwrap();
    assert_eq!(strings(&p), ["65 B", "1:05", "23"]);
    let host = Binding {
        name: "format.bytes",
        kind: Kind::Pure,
        access: Trust::App,
        min_arguments: 1,
        max_arguments: 1,
        replies: &[Reply {
            arguments: &[Input::Int(1536)],
            value: Input::Text("custom"),
        }],
    };
    let p = Session::open_with_host(document(), Trust::App, &[], &[host]).unwrap();
    assert_eq!(strings(&p)[0], "custom");
    assert!(matches!(
        Session::open_with_host(
            document(),
            Trust::App,
            &[],
            &[Binding {
                kind: Kind::Action,
                ..host
            }]
        ),
        Err(Error::AccessDenied)
    ));
    assert!(matches!(
        Session::open_with_host(
            document(),
            Trust::App,
            &[],
            &[Binding {
                min_arguments: 2,
                max_arguments: 2,
                ..host
            }]
        ),
        Err(Error::InvalidReference)
    ));
}

#[test]
fn text_right_to_left_evaluates_natively_and_respects_host_override() {
    use loom_runtime::host::{Binding, Kind, Reply};
    let data = bytes(
        "4c4f4f4d04000300056c6162656c10746578742e7269676874546f4c65667400010105000102010201000d00010001030001000100000000000700",
    );
    let document = || decode(&data, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(document(), Trust::App).unwrap();
    assert_eq!(session.properties()[0].value, Value::Bool(false));
    session
        .step(&[Event::Set(SlotId(0), Input::Text("\u{05E2}\u{05D5}\u{05D3}"))])
        .unwrap();
    assert_eq!(session.properties()[0].value, Value::Bool(true));
    session
        .step(&[Event::Set(SlotId(0), Input::Text("more"))])
        .unwrap();
    assert_eq!(session.properties()[0].value, Value::Bool(false));
    session
        .step(&[Event::Set(SlotId(0), Input::Text("\u{200F}more"))])
        .unwrap();
    assert_eq!(session.properties()[0].value, Value::Bool(true));
    session
        .step(&[Event::Set(SlotId(0), Input::Int(123))])
        .unwrap();
    assert_eq!(session.properties()[0].value, Value::Bool(false));
    let host = Binding {
        name: "text.rightToLeft",
        kind: Kind::Pure,
        access: Trust::App,
        min_arguments: 1,
        max_arguments: 1,
        replies: &[Reply {
            arguments: &[Input::Text("override")],
            value: Input::Bool(true),
        }],
    };
    let overridden = Session::open_with_host(
        document(),
        Trust::App,
        &[(SlotId(0), Input::Text("override"))],
        &[host],
    )
    .unwrap();
    assert_eq!(overridden.properties()[0].value, Value::Bool(true));
    assert!(matches!(
        Session::open_with_host(
            document(),
            Trust::App,
            &[],
            &[Binding {
                min_arguments: 2,
                max_arguments: 2,
                ..host
            }]
        ),
        Err(Error::InvalidReference)
    ));
}

#[test]
fn text_glyph_count_evaluates_natively_and_respects_host_override() {
    use loom_runtime::host::{Binding, Kind, Reply};
    let data = bytes(
        "4c4f4f4d04000300056c6162656c0f746578742e676c797068436f756e7400010105000102010201000d00010001030001000100000000000700",
    );
    let document = || decode(&data, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(document(), Trust::App).unwrap();
    assert_eq!(session.properties()[0].value, Value::Int(0));
    session
        .step(&[Event::Set(SlotId(0), Input::Text("\u{1F44D}\u{1F3FB}"))])
        .unwrap();
    assert_eq!(session.properties()[0].value, Value::Int(1));
    session
        .step(&[Event::Set(
            SlotId(0),
            Input::Text("\u{1F9D1}\u{1F3FB}\u{200D}\u{1F91D}\u{1F3FB}\u{200D}\u{1F9D1}\u{1F3FB}"),
        )])
        .unwrap();
    assert!(matches!(session.properties()[0].value, Value::Int(n) if n >= 2));
    session
        .step(&[Event::Set(SlotId(0), Input::Text("Hi \u{1F44B}\u{1F3FD} e\u{0301}"))])
        .unwrap();
    assert_eq!(session.properties()[0].value, Value::Int(6));
    let long = "a".repeat(4097);
    session
        .step(&[Event::Set(SlotId(0), Input::Text(&long))])
        .unwrap();
    assert_eq!(session.properties()[0].value, Value::Null);
    session
        .step(&[Event::Set(SlotId(0), Input::Int(123))])
        .unwrap();
    assert_eq!(session.properties()[0].value, Value::Int(3));
    let host = Binding {
        name: "text.glyphCount",
        kind: Kind::Pure,
        access: Trust::App,
        min_arguments: 1,
        max_arguments: 1,
        replies: &[Reply {
            arguments: &[Input::Text("override")],
            value: Input::Int(99),
        }],
    };
    let overridden = Session::open_with_host(
        document(),
        Trust::App,
        &[(SlotId(0), Input::Text("override"))],
        &[host],
    )
    .unwrap();
    assert_eq!(overridden.properties()[0].value, Value::Int(99));
    assert!(matches!(
        Session::open_with_host(
            document(),
            Trust::App,
            &[],
            &[Binding {
                min_arguments: 2,
                max_arguments: 2,
                ..host
            }]
        ),
        Err(Error::InvalidReference)
    ));
}

#[test]
fn control_arguments_follow_row_scope_and_share_a_turn_with_binding_writes() {
    let data = bytes(
        "4c4f4f4d0400050007656e61626c6564047365656e036f6e650374776f0002010102060000050102000101000502000201020201000b0401000312040200020102020b030201000102020903000104040800021e01012403000003000200010023030100100002270006020503050428010002000100000001020300000700",
    );
    let mut p = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let target = |p: &Session<'_>, key| {
        p.instances()
            .iter()
            .rposition(|i| {
                i.properties
                    .slice(p.properties())
                    .unwrap()
                    .iter()
                    .any(|v| v.key == key)
            })
            .unwrap() as u32
    };
    let toggle = target(&p, 36);
    p.step(&[
        Event::Set(SlotId(0), Input::Bool(true)),
        Event::ActivateWith {
            instance: toggle,
            property: 36,
            arguments: &[Input::Bool(true)],
        },
    ])
    .unwrap();
    assert_eq!(
        p.values().text(p.state()[1]).unwrap(),
        "[two, 1, true, true]"
    );
    p.step(&[Event::ActivateWith {
        instance: target(&p, 35),
        property: 35,
        arguments: &[Input::Int(33), Input::Int(42)],
    }])
    .unwrap();
    assert_eq!(p.values().text(p.state()[1]).unwrap(), "[two, 1, 9]");
    let revision = p.revision();
    assert_eq!(
        p.step(&[
            Event::Set(SlotId(0), Input::Bool(false)),
            Event::ActivateWith {
                instance: toggle,
                property: 36,
                arguments: &[Input::Null; 254]
            }
        ]),
        Err(Error::Limit("action locals"))
    );
    assert_eq!(p.revision(), revision);
    assert_eq!(p.state()[0], Value::Bool(true));
}

#[test]
fn pinned_and_measured_rows_survive_outside_the_visible_range_in_logical_order() {
    let data = bytes(
        "4c4f4f4d0400020005636f756e7400010103c09a0c000301010001020002020009010100030300010001020010000227010028010101000d000001010200000700",
    );
    let mut p = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let id = p.instances()[1].identity;
    let indices = |s: &Session<'_>| {
        s.instances()
            .iter()
            .filter_map(|i| i.row_index)
            .collect::<Vec<_>>()
    };
    p.step(&[Event::RowsWith(id, 40..42, &[99_999, 41, 39, 0, 39])])
        .unwrap();
    assert_eq!(p.retained_rows(id), Some([0, 39, 99_999].as_slice()));
    assert_eq!(indices(&p), [0, 39, 40, 41, 99_999]);
    let header = p.instances()[4].identity;
    let rev = p.revision();
    p.step(&[Event::RowsWith(id, 40..42, &[0, 39, 99_999])])
        .unwrap();
    assert_eq!(p.revision(), rev);
    assert_eq!(
        p.step(&[Event::RowsWith(id, 0..0, &[100_000])]),
        Err(Error::InvalidReference)
    );
    assert_eq!(p.revision(), rev);
    p.step(&[Event::Set(SlotId(0), Input::Int(41))]).unwrap();
    assert_eq!(indices(&p), [0, 39, 40]);
    p.step(&[Event::Rows(id, 39..41)]).unwrap();
    assert_eq!(indices(&p), [39, 40]);
    assert_eq!(p.instances()[2].identity, header);
    assert_eq!(p.retained_rows(id), Some([].as_slice()));
    let child = p.instances()[5].identity;
    p.step(&[Event::RowsWith(id, 38..41, &[0])]).unwrap();
    assert_eq!(p.reused_instances(), &[7..8, 9..10]);
    p.step(&[Event::RowsWith(id, 39..41, &[0])]).unwrap();
    assert_eq!(indices(&p), [0, 39, 40]);
    assert_eq!(p.reused_instances(), &[3..4, 5..6, 7..8]);
    assert_eq!(p.instances()[7].identity, child);
}

#[test]
fn tail_calls_have_an_independent_depth_budget_and_overflow_yields_null() {
    let data = bytes(
        "4c4f4f4d04000200016e000101035a00020a02000003000608080600030e070a020000030206010e00010301000e00010901010001030001000101000000000700",
    );
    let mut s = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    for (n, result) in [(45, "7"), (96, "7"), (97, ""), (i64::MAX, ""), (1, "7")] {
        s.step(&[Event::Set(SlotId(0), Input::Int(n))]).unwrap();
        assert_eq!(s.values().text(s.properties()[0].value).unwrap(), result);
    }
}

#[test]
fn height_dependencies_follow_helper_calls_but_ignore_label_updates() {
    let data = bytes(
        "4c4f4f4d0900050004726f7773056578747261046e6f7465016100000301060303020304030602031403050400040101000102000302000101060001010200030300020001030b01020010000327010028010122050201000d00000101020000070000",
    );
    let mut p = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let id = p.instances()[1].identity;
    assert_eq!(p.row_facts_revision(id).unwrap(), 1);
    assert_eq!(p.row_facts(id).unwrap().heights, [11., 12., 13.]);
    p.step(&[Event::Rows(id, 1..3)]).unwrap();
    p.step(&[Event::Set(SlotId(2), Input::Text("new"))])
        .unwrap();
    assert_eq!(p.slot_revision(SlotId(2)), Some(p.revision()));
    assert_eq!(p.row_facts_revision(id).unwrap(), 1);
    p.step(&[Event::Set(SlotId(1), Input::Int(20))]).unwrap();
    assert_eq!(p.row_facts_revision(id).unwrap(), p.revision());
    assert_eq!(p.row_facts(id).unwrap().heights, [21., 22., 23.]);
    p.step(&[Event::Set(SlotId(0), Input::List(&[Input::Int(9)]))])
        .unwrap();
    assert_eq!(p.row_facts_revision(id).unwrap(), p.revision());
    assert_eq!(p.row_facts(id).unwrap().heights, [29.]);
}

#[test]
fn localization_prefers_matching_plural_form_with_other_as_fallback() {
    use loom_runtime::environment::Environment;
    let data = bytes(
        "4c4f4f4d07000300016e0670656f706c650000010103020001030005020100093d02000103000100010000000000070000",
    );
    let env = Environment::new(
        &[("people_one", "%d person"), ("people_other", "%d people")],
        &[],
    )
    .unwrap();
    let mut s = Session::open_with_environment(
        decode(&data, DecodeProfile::Standard).unwrap(),
        Trust::App,
        &[],
        &[],
        env,
    )
    .unwrap();
    for (n, expected) in [(1, "1 person"), (-1, "-1 person"), (12, "12 people")] {
        s.step(&[Event::Set(SlotId(0), Input::Int(n))]).unwrap();
        assert_eq!(s.values().text(s.properties()[0].value).unwrap(), expected);
    }
    s.refresh_environment(Environment::new(&[("people_other", "%d visitors")], &[]).unwrap())
        .unwrap();
    s.step(&[Event::Set(SlotId(0), Input::Int(1))]).unwrap();
    assert_eq!(
        s.values().text(s.properties()[0].value).unwrap(),
        "1 visitors"
    );
}

#[test]
fn environment_batches_independent_calls_and_discards_failed_refreshes() {
    use loom_runtime::environment::{Answer, Environment, Fact};
    let data = bytes(
        "4c4f4f4d04000400036b65790141054c6162656c0001010502000105000503090d010100090d0106000001030001000100000000000700",
    );
    let env = Environment::new(&[("Label", "Name "), ("A", "Ada"), ("B", "Bob")], &[]).unwrap();
    let mut s = Session::open_with_environment(
        decode(&data, DecodeProfile::Standard).unwrap(),
        Trust::App,
        &[],
        &[],
        env,
    )
    .unwrap();
    let text = |s: &Session<'_>| s.values().text(s.properties()[0].value).unwrap();
    assert_eq!(text(&s), "Name Ada");
    let bad = Fact {
        opcode: 13,
        arguments: &[Input::Text("A")],
        answer: Answer::Value(Input::List(&[Input::Text("bad")])),
    };
    let invalid = Fact {
        answer: Answer::Emoji(&[1]),
        ..bad
    };
    let revision = s.revision();
    for malformed in [bad, invalid] {
        let result =
            s.refresh_environment(Environment::new(&[("Label", "wrong")], &[malformed]).unwrap());
        assert_eq!(result, Err(Error::InvalidReference));
    }
    assert_eq!(s.revision(), revision);
    assert_eq!(text(&s), "Name Ada");
    s.step(&[Event::Set(SlotId(0), Input::Text("B"))]).unwrap();
    assert_eq!(text(&s), "Name Bob");
    let fact = Fact {
        opcode: 13,
        arguments: &[Input::Text("B")],
        answer: Answer::Value(Input::Text("Robert")),
    };
    s.refresh_environment(
        Environment::new(&[("Label", "Hello "), ("B", "fallback")], &[fact]).unwrap(),
    )
    .unwrap();
    assert_eq!(text(&s), "Hello Robert");
}

#[test]
fn moving_a_window_keeps_dynamic_item_storage_and_failed_builds_rollback() {
    let data = bytes(
        "4c4f4f4d0400020005636f756e7400010103c09a0c000301010001020002020009010100030300010001020010000227010028010101000d000001010200000700",
    );
    let rows: Vec<_> = (0..100_000).map(Input::Int).collect();
    let mut s = Session::open_with_state(
        decode(&data, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[(SlotId(0), Input::List(&rows))],
    )
    .unwrap();
    let id = s.instances()[1].identity;
    let items = |s: &Session<'_>| {
        let Value::List(range) = s.state()[0] else {
            panic!()
        };
        s.values().list(range).unwrap().as_ptr()
    };
    let storage = items(&s);
    for i in 0..100 {
        s.step(&[Event::Rows(id, i..i + 32)]).unwrap();
        assert_eq!(storage, items(&s));
    }
    let revision = s.revision();
    assert_eq!(
        s.step(&[Event::Rows(id, 0..100_000)]),
        Err(Error::Limit("element count"))
    );
    assert_eq!(s.revision(), revision);
    assert_eq!(s.lazy_rows(id), Some((100_000, 99..131)));
    assert_eq!(items(&s), storage);
    s.step(&[Event::Rows(id, 500..502)]).unwrap();
    assert_eq!(s.instances()[2].row_key, Some(Value::Int(500)));
}

#[test]
fn changing_text_inside_rows_keeps_row_scope_and_replaces_dynamic_dependencies() {
    let data = bytes(
        "4c4f4f4d04000a0006737566666978012108737769746368657209616c7465726e617465013f066f6666736574016101620163000401050203020405050603020002030201010306000702000101080501000706010206000003030001000101001000022700060305070508050928010001000d000001010200000700",
    );
    let mut page =
        Session::open(decode(&data, DecodeProfile::Standard).unwrap(), Trust::App).unwrap();
    let id = page.instances()[1].identity;
    page.step(&[Event::Rows(id, 1..3)]).unwrap();
    let instances = page.instances().as_ptr();
    let texts = |s: &Session<'_>| {
        s.properties()
            .iter()
            .filter(|p| p.key == 0)
            .map(|p| s.values().text(p.value).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(texts(&page), ["b!", "c!"]);
    page.step(&[Event::Set(SlotId(0), Input::Text("."))])
        .unwrap();
    assert_eq!(page.changed(), Some([3, 5].as_slice()));
    assert_eq!(texts(&page), ["b.", "c."]);
    page.step(&[Event::Set(SlotId(1), Input::Bool(false))])
        .unwrap();
    assert_eq!(texts(&page), ["b?", "c?"]);
    page.step(&[Event::Set(SlotId(0), Input::Text("unused"))])
        .unwrap();
    assert_eq!(page.changed(), Some([].as_slice()));
    page.step(&[Event::Set(SlotId(2), Input::Text("x"))])
        .unwrap();
    assert_eq!(texts(&page), ["bx", "cx"]);
    assert_eq!(page.instances().as_ptr(), instances);
    let rows = |page: &Session<'_>| {
        [2, 4].map(|i| {
            let row = &page.instances()[i];
            (row.identity, row.row_key)
        })
    };
    let prior = rows(&page);
    page.step(&[Event::Set(SlotId(3), Input::Int(2))]).unwrap();
    assert!(page.changed().is_none());
    assert_eq!(rows(&page), prior);
    assert_eq!(page.lazy_rows(id), Some((3, 0..2)));
}

#[test]
fn string_fields_and_subscripts_use_checked_grapheme_boundaries() {
    use loom_runtime::environment::{Answer, Environment, Fact};
    let data = bytes(
        "4c4f4f4d0400080004776f7264044c6f6f6d0169057570706572056c6f77657205636f756e74012d00020105020303020004020100030402010003050301000306090101050100010104000507060d00050300010001000003000100010100030001000102000300010001030000000004000102030400000700",
    );
    let mut p = Session::open(decode(&data, DecodeProfile::Standard).unwrap(), Trust::App).unwrap();
    let strings = |p: &Session<'_>| {
        p.properties()
            .iter()
            .map(|v| p.values().text(v.value).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(strings(&p), ["LOOM", "loom", "4", "o"]);
    p.step(&[Event::Set(SlotId(0), Input::Text("a\r\nb"))])
        .unwrap();
    assert_eq!(strings(&p), ["A\r\nB", "a\r\nb", "3", "\r\n"]);
    for i in [-1, 3, i64::MAX] {
        p.step(&[Event::Set(SlotId(1), Input::Int(i))]).unwrap();
        assert_eq!(strings(&p)[3], "-");
    }
    let word = "xe\u{301}";
    let facts = Answer::Graphemes(&[(1, 0, false), (4, 1, false)], &[]);
    let env = Environment::new(
        &[],
        &[
            Fact {
                opcode: 0,
                arguments: &[Input::Text("xe\u{301}")],
                answer: facts,
            },
            Fact {
                opcode: 31,
                arguments: &[Input::Text("xe\u{301}"), Input::Int(1), Input::Int(2)],
                answer: facts,
            },
        ],
    )
    .unwrap();
    p.refresh_environment(env).unwrap();
    p.step(&[
        Event::Set(SlotId(0), Input::Text(word)),
        Event::Set(SlotId(1), Input::Int(1)),
    ])
    .unwrap();
    assert_eq!(strings(&p), ["XE\u{301}", "xe\u{301}", "2", "e\u{301}"]);
}

#[test]
fn swift_literal_limits_count_repeated_subtrees_and_record_depth() {
    let data = bytes(
        "4c4f4f4d040006000174046974656d04746573740467726f7704777261700001010302000203010001000b020201000c01020201000000010000010103000100000503000002040000050001000700",
    );
    for (handler, limit) in [("grow", 19), ("wrap", 32)] {
        for steps in [limit, limit + 1] {
            let mut page =
                Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
            let turns: Vec<_> = (0..steps).map(|_| Event::Handler(handler, &[])).collect();
            page.step(&turns).unwrap();
            assert_eq!(
                page.state()[0] == Value::Null,
                steps > limit,
                "{handler} {steps}"
            );
        }
    }
}

#[test]
fn standard_calendar_facts_respect_bound_overrides_refresh_and_utc() {
    use loom_runtime::{
        environment::{Environment, LibraryFact},
        host::{Binding, Kind, Reply},
    };
    let data = bytes(
        "4c4f4f4d04000900057374616d7004776f72640248690d74696d652e747a4f66667365740d74696d652e64617953746172740e74696d652e64617465506172747311746578742e776974686f7574456d6f6a69047965617200020103000205030404050607040201000d0001040003a01f0003020003020d010304010000020d020203080201010d030100050300010001000003000100010100030001000102000300010001030000000004000102030400000700",
    );
    let offset = LibraryFact {
        name: "time.tzOffset",
        arguments: &[Input::Int(0)],
        facts: &[Input::Int(3600)],
    };
    let start = LibraryFact {
        name: "time.dayStart",
        arguments: &[Input::Int(2000), Input::Int(1), Input::Int(1)],
        facts: &[Input::Int(3600), Input::Int(3600)],
    };
    let env = Environment::default()
        .with_library_facts(&[offset, start])
        .unwrap();
    let mut page = Session::open_with_environment(
        decode(&data, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[],
        &[],
        env,
    )
    .unwrap();
    let props = |page: &Session<'_>| {
        page.properties()
            .iter()
            .map(|p| page.values().text(p.value).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(props(&page), ["3600", "946681200", "1970", "Hi"]);
    let invalid = LibraryFact {
        facts: &[Input::Int(86401)],
        ..offset
    };
    assert_eq!(
        page.refresh_environment(
            Environment::default()
                .with_library_facts(&[invalid, start])
                .unwrap()
        ),
        Err(Error::InvalidReference)
    );
    assert_eq!(props(&page)[0], "3600");
    let bindings = [Binding {
        name: "time.tzOffset",
        kind: Kind::Pure,
        access: Trust::App,
        min_arguments: 0,
        max_arguments: 1,
        replies: &[Reply {
            arguments: &[Input::Int(0)],
            value: Input::Int(-1),
        }],
    }];
    let bound = Session::open_with_environment(
        decode(&data, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[],
        &bindings,
        Environment::default()
            .with_library_facts(&[invalid, start])
            .unwrap(),
    )
    .unwrap();
    assert_eq!(props(&bound)[0], "-1");
}

#[test]
fn in_process_pure_host_only_sees_authorized_unmatched_calls() {
    use loom_runtime::{
        environment::Environment,
        host::{Binding, Kind, PureHost, Reply},
        model::ExprId,
        session::OpenError,
        values::{Result, Values},
    };
    use std::sync::Mutex;
    struct Calls(Mutex<Vec<String>>);
    impl PureHost for Calls {
        fn reply(
            &self,
            name: &str,
            values: Values<'_>,
            args: &[Value],
        ) -> Result<Option<Input<'_>>> {
            let arg = values.text(args[0])?;
            self.0.lock().unwrap().push(format!("{name}({arg})"));
            Ok(Some(Input::Null))
        }
    }
    let calls = Calls(Mutex::default());
    let data = bytes(
        "4c4f4f4d0400060005636f756e740c666f726d61742e62797465730f666f726d61742e6475726174696f6e0b746578742e646967697473046132623300010103801803020304030201000d00010201000d0101020005050d02010004030001000100000300010001010003000100010200000000030001020300000700",
    );
    let env = || Environment::default().with_pure_host(&calls);
    let mut binding = Binding {
        name: "format.bytes",
        kind: Kind::Pure,
        access: Trust::App,
        min_arguments: 1,
        max_arguments: 1,
        replies: &[Reply {
            arguments: &[Input::Int(1536)],
            value: Input::Text("exact"),
        }],
    };
    assert!(matches!(
        Session::open_restricted_with_environment(&data, Trust::Untrusted, &[], &[binding], env()),
        Err(OpenError::Runtime(Error::AccessDenied))
    ));
    binding.access = Trust::Untrusted;
    let mut page =
        Session::open_restricted_with_environment(&data, Trust::Untrusted, &[], &[binding], env())
            .unwrap();
    assert!(calls.0.lock().unwrap().is_empty());
    assert_eq!(
        page.evaluate(ExprId(0), &[], |v, x| v.text(x)).unwrap(),
        "exact"
    );
    page.step(&[Event::Set(SlotId(0), Input::Int(12))]).unwrap();
    assert_eq!(page.properties()[0].value, Value::Null);
    assert_eq!(*calls.0.lock().unwrap(), ["format.bytes(12)"]);
    let revision = page.revision();
    assert_eq!(
        page.evaluate(ExprId(1), &[], |v, x| v.text(x)).unwrap(),
        "0:12"
    );
    assert_eq!(
        page.evaluate(ExprId(u32::MAX), &[], |_, _| Ok(())),
        Err(Error::InvalidReference)
    );
    assert_eq!(page.revision(), revision);
    assert_eq!(page.state()[0], Value::Int(12));
}

#[test]
fn supplied_unicode_keys_preserve_first_spelling_and_last_value_after_transfer() {
    use loom_runtime::environment::Environment;
    let data = bytes(
        "4c4f4f4d040006000174046974656d04746573740467726f7704777261700001010302000203010001000b020201000c01020201000000010000010103000100000503000002040000050001000700",
    );
    let fields = [
        ("é", Input::Int(1)),
        ("e\u{301}", Input::Int(2)),
        ("z", Input::Int(3)),
    ];
    let env = Environment::default()
        .with_canonical_forms(&[("é", "é"), ("e\u{301}", "é")])
        .unwrap();
    let mut page = Session::open_with_environment(
        decode(&data, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[(SlotId(0), Input::Record(&fields))],
        &[],
        env,
    )
    .unwrap();
    let state = |s: &Session<'_>| s.values().text(s.state()[0]).unwrap();
    assert_eq!(state(&page), "{z: 3, é: 2}");
    page.step(&[Event::Handler("wrap", &[])]).unwrap();
    assert_eq!(state(&page), "{item: {z: 3, é: 2}}");
    page.refresh_environment(Environment::default()).unwrap();
    assert_eq!(state(&page), "{item: {z: 3, é: 2}}");
}

#[test]
fn scrolling_rebases_local_values_and_slot_subscriptions_in_both_directions() {
    let data = bytes(
        "4c4f4f4d04000a0006737566666978012108737769746368657209616c7465726e617465013f066f6666736574016101620163000401050203020405050603020002030201010306000702000101080501000706010206000003030001000101001000022700060305070508050928010001000d000001010200000700",
    );
    let mut page =
        Session::open(decode(&data, DecodeProfile::Standard).unwrap(), Trust::App).unwrap();
    let id = page.instances()[1].identity;
    let labels = |s: &Session<'_>| {
        s.properties()
            .iter()
            .filter(|p| p.key == 0)
            .map(|p| s.values().text(p.value).unwrap())
            .collect::<Vec<_>>()
    };
    let mut layout = loom_runtime::layout::page::PageLayout::default();
    page.step(&[Event::Rows(id, 0..2)]).unwrap();
    layout.sync(&page).unwrap();
    assert_eq!(labels(&page), ["a!", "b!"]);
    let kept = page.instances()[5].identity;
    page.step(&[Event::Rows(id, 1..3)]).unwrap();
    assert_eq!(page.reused_instances(), &[3..4]);
    assert_eq!(kept, page.instances()[3].identity);
    page.step(&[Event::Set(SlotId(0), Input::Text("!"))]).unwrap();
    assert!(page.rearranged().is_some());
    layout.sync(&page).unwrap();
    let rows = [2, 4].map(|i| layout.element(i).unwrap());
    page.step(&[Event::Set(SlotId(0), Input::Text("x"))])
        .unwrap();
    assert_eq!(page.changed(), Some([3, 5].as_slice()));
    assert!(page.reused_instances().is_empty());
    layout.sync(&page).unwrap();
    assert_eq!([2, 4].map(|i| layout.element(i).unwrap()), rows);
    assert!(page.rearranged().is_none());
    assert_eq!(labels(&page), ["bx", "cx"]);
    page.step(&[Event::Rows(id, 0..2)]).unwrap();
    assert_eq!(page.reused_instances(), &[5..6]);
    assert_eq!(kept, page.instances()[5].identity);
    page.step(&[Event::Set(SlotId(1), Input::Bool(false))])
        .unwrap();
    assert_eq!(labels(&page), ["a?", "b?"]);
    page.step(&[Event::RowsWith(id, 2..3, &[1])]).unwrap();
    assert_eq!(page.reused_instances(), &[3..4]);
    page.step(&[Event::Set(SlotId(2), Input::Text("y"))])
        .unwrap();
    assert_eq!(labels(&page), ["by", "cy"]);

    page.step(&[Event::Rows(id, 0..2)]).unwrap();
    layout.sync(&page).unwrap();
    let rows = [2, 4].map(|i| layout.element(i).unwrap());
    page.step(&[Event::Set(SlotId(0), Input::Text("unused"))])
        .unwrap();
    assert_eq!(page.changed(), Some([].as_slice()));
    assert!(page.rearranged().is_none());
    layout.sync(&page).unwrap();
    assert_eq!([2, 4].map(|i| layout.element(i).unwrap()), rows);
}

#[test]
fn sort_and_group_use_the_same_canonical_batch_but_keep_source_spelling() {
    use loom_runtime::environment::Environment;
    let data = bytes(
        "4c4f4f4d07000300056974656d730161000001010601050200030102000201000f0c00000201000f03000000030300010001010003000100010200000000020001020000070000",
    );
    let items = [Input::Text("e\u{301}"), Input::Text("z"), Input::Text("é")];
    let env = Environment::default()
        .with_canonical_forms(&[("é", "é"), ("e\u{301}", "é")])
        .unwrap();
    let page = Session::open_with_environment(
        decode(&data, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[(SlotId(0), Input::List(&items))],
        &[],
        env,
    )
    .unwrap();
    let props: Vec<_> = page
        .properties()
        .iter()
        .map(|p| page.values().text(p.value).unwrap())
        .collect();
    assert_eq!(
        props,
        ["{z: [z], e\u{301}: [e\u{301}, é]}", "[z, e\u{301}, é]"]
    );
}

#[test]
fn library_measurement_batch_rounds_only_measure_width_and_rejects_bad_facts() {
    use loom_runtime::environment::{Environment, LibraryFact};
    let data = bytes(
        "4c4f4f4d04000600056c6162656c036162630c746578742e6d65617375726509746578742e73697a6510746578742e64726177696e6753697a650001010502030304050305010000031a0003c8010003040d00040201000d01010201000d02010004030001000100000300010001010003000100010200000000030001020300000700",
    );
    let fact = LibraryFact {
        name: "text.measure",
        arguments: &[
            Input::Text("abc"),
            Input::Int(13),
            Input::Int(100),
            Input::Int(2),
        ],
        facts: &[Input::Double(12.25), Input::Double(14.5), Input::Int(1)],
    };
    let size = LibraryFact {
        name: "text.size",
        arguments: &[Input::Text("abc")],
        ..fact
    };
    let draw = LibraryFact {
        name: "text.drawingSize",
        facts: &[Input::Double(11.5), Input::Int(13)],
        ..size
    };
    let env = Environment::default()
        .with_library_facts(&[fact, size, draw])
        .unwrap();
    let mut page = Session::open_with_environment(
        decode(&data, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[],
        &[],
        env,
    )
    .unwrap();
    let props: Vec<_> = page
        .properties()
        .iter()
        .map(|p| page.values().text(p.value).unwrap())
        .collect();
    assert_eq!(props, ["[13, 14.5, 1]", "[12.25, 14.5, 1]", "[11.5, 13]"]);
    let invalid = LibraryFact {
        facts: &[Input::Double(f64::NAN), Input::Double(14.5), Input::Int(1)],
        ..fact
    };
    assert_eq!(
        page.refresh_environment(
            Environment::default()
                .with_library_facts(&[invalid, size, draw])
                .unwrap()
        ),
        Err(Error::InvalidReference)
    );
}

#[test]
fn geometry_only_rebuilds_when_the_condition_changes_truth() {
    let data = bytes(
        "4c4f4f4d0600050001670a66726f6d426f74746f6d0474657874046261636b010102000201080003000305040003030100030209010101010104010003020003900306090005030001000100000300010001010013000001010f00012601020102000000020003040000070000",
    );
    let mut session =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let update = |s: &mut Session<'_>, offset: i64| {
        s.step(&[Event::Set(
            SlotId(0),
            Input::Record(&[("fromBottom", Input::Int(offset))]),
        )])
        .unwrap()
    };
    let size = session.instances().len();
    let old = session.instances().as_ptr();
    update(&mut session, 200);
    assert_eq!(session.instances().as_ptr(), old);
    assert_eq!(session.changed(), Some([1].as_slice()));
    update(&mut session, 201);
    assert!(session.changed().is_none());
    assert_eq!(session.instances().len(), size + 1);
    update(&mut session, 240);
    assert_eq!(session.changed(), Some([1].as_slice()));
    update(&mut session, 0);
    assert_eq!(session.instances().len(), size);
}

#[test]
fn large_initial_state_does_not_trigger_compaction_on_each_geometry_report() {
    let data = bytes(
        "4c4f4f4d0600050001670a66726f6d426f74746f6d0474657874046261636b010102000201080003000305040003030100030209010101010104010003020003900306090005030001000100000300010001010013000001010f00012601020102000000020003040000070000",
    );
    let chunk = "a".repeat(1 << 20);
    let items = [Input::Text(&chunk); 9];
    let mut page = Session::open_with_state(
        decode(&data, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[(SlotId(1), Input::List(&items))],
    )
    .unwrap();
    let slots = page.state().as_ptr();
    for n in 1..100 {
        page.step(&[Event::Set(
            SlotId(0),
            Input::Record(&[("fromBottom", Input::Int(n))]),
        )])
        .unwrap();
        assert_eq!(page.state().as_ptr(), slots);
        assert_eq!(page.changed(), Some([1].as_slice()));
    }
}

#[test]
fn emit_counts_only_nested_handlers_then_forwards_at_the_swift_boundary() {
    use loom_runtime::host::Effect;
    let data = bytes(
        "4c4f4f4d04000300016e05616761696e000101030000030201000901010301000003020600030100000318060701020000010702010402000001030001000100000001020000000700",
    );
    let mut page =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    page.step(&[Event::Handler("again", &[])]).unwrap();
    assert_eq!(page.state()[0], Value::Int(9));
    let [Effect::Emit { name, args, .. }] = page.effects() else {
        panic!()
    };
    assert!(args.is_empty());
    assert_eq!(page.values().string(*name).unwrap(), "again");
    page.step(&[Event::Handler("again", &[])]).unwrap();
    assert!(page.effects().is_empty());
    assert_eq!(page.state()[0], Value::Int(12));
}

#[test]
fn updated_local_reaches_row_expressions_and_taps_and_rebuilds_at_branch_flip() {
    let data = bytes(
        "4c4f4f4d0400040008706f736974696f6e0474617073044d6f7265000201030002030000060301000003040602020200090101010201040200020106000901010302000201060003020000031406090101000104080300010001010003000200010323030000100102270003042801020101030001000005030013000001030f000126010501041c00012701000300020500000001060700000700",
    );
    let mut page =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let labels = |s: &Session<'_>| {
        s.properties()
            .iter()
            .filter(|p| p.key == 0)
            .map(|p| s.values().text(p.value).unwrap())
            .collect::<Vec<_>>()
    };
    let ptr = page.instances().as_ptr();
    for n in [2, 4] {
        page.step(&[Event::Set(SlotId(0), Input::Int(n))]).unwrap();
        assert_eq!(page.instances().as_ptr(), ptr);
        assert_eq!(
            labels(&page),
            [n * 2, n * 2, n * 2 + 1].map(|v| v.to_string())
        );
    }
    let tap = page
        .instances()
        .iter()
        .rposition(|i| {
            i.properties
                .slice(page.properties())
                .unwrap()
                .iter()
                .any(|p| p.key == 35)
        })
        .unwrap();
    page.step(&[Event::Activate {
        instance: tap as u32,
        property: 35,
    }])
    .unwrap();
    assert_eq!(page.state()[1], Value::Int(9));
    page.step(&[Event::Set(SlotId(0), Input::Int(6))]).unwrap();
    assert!(page.changed().is_none());
    assert_eq!(labels(&page), ["12", "12", "13", "More"]);
}

#[test]
fn host_receives_only_unanswered_reads_in_expression_order() {
    use loom_runtime::{
        environment::{Answer, Environment, Fact, FactHost, Query},
        values::{Result, Values},
    };
    struct Host(&'static [&'static str], &'static [&'static str]);
    impl FactHost for Host {
        fn resolve(&self, values: Values<'_>, queries: &[Query<'_>]) -> Result<Vec<Answer<'_>>> {
            assert_eq!(queries.len(), self.0.len());
            for (query, &key) in queries.iter().zip(self.0) {
                assert_eq!(query.opcode, 13);
                assert_eq!(values.text(query.arguments[0])?, key);
            }
            Ok(self
                .1
                .iter()
                .map(|s| Answer::Value(Input::Text(s)))
                .collect())
        }
    }
    let data = bytes(
        "4c4f4f4d04000400036b65790141054c6162656c0001010502000105000503090d010100090d0106000001030001000100000000000700",
    );
    let host = Host(&["Label", "A"], &["Name ", "Ada"]);
    let partial = Host(&["Label"], &["User "]);
    let broken = Host(&["Label", "A"], &["Name "]);
    let mut s = Session::open_with_environment(
        decode(&data, DecodeProfile::Standard).unwrap(),
        Trust::App,
        &[],
        &[],
        Environment::default().with_fact_host(&[13], &host),
    )
    .unwrap();
    let text = |s: &Session<'_>| s.values().text(s.properties()[0].value).unwrap();
    assert_eq!(text(&s), "Name Ada");
    let fact = Fact {
        opcode: 13,
        arguments: &[Input::Text("A")],
        answer: Answer::Value(Input::Text("Alice")),
    };
    s.refresh_environment(
        Environment::new(&[], &[fact])
            .unwrap()
            .with_fact_host(&[13], &partial),
    )
    .unwrap();
    assert_eq!(text(&s), "User Alice");
    assert_eq!(
        s.refresh_environment(Environment::default().with_fact_host(&[13], &broken)),
        Err(Error::InvalidReference)
    );
    assert_eq!(text(&s), "User Alice");
}

#[test]
fn full_app_turns_share_unchanged_lists_and_recover_after_rollback_and_compaction() {
    let data = bytes(
        "4c4f4f4d0600050001670a66726f6d426f74746f6d0474657874046261636b010102000201080003000305040003030100030209010101010104010003020003900306090005030001000100000300010001010013000001010f00012601020102000000020003040000070000",
    );
    let messages = vec![Input::Int(7); 100_000];
    let mut page = Session::open_with_state(
        decode(&data, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[(SlotId(1), Input::List(&messages))],
    )
    .unwrap();
    fn rows<'a>(page: &'a Session<'_>) -> &'a [Value] {
        let Value::List(r) = page.state()[1] else {
            panic!()
        };
        page.values().list(r).unwrap()
    }
    let start = rows(&page).as_ptr();
    page.step(&[Event::Clock(0.), Event::Set(SlotId(0), Input::Int(3))])
        .unwrap();
    assert_eq!(rows(&page).as_ptr(), start);
    let chunk = "y".repeat(1 << 20);
    for _ in 0..8 {
        assert_eq!(
            page.step(&[
                Event::Set(SlotId(0), Input::Text(&chunk)),
                Event::Set(SlotId(2), Input::Null),
            ]),
            Err(Error::InvalidReference)
        );
        assert_eq!(page.state()[0], Value::Int(3));
    }
    page.step(&[Event::Clock(1.), Event::Set(SlotId(0), Input::Int(4))])
        .unwrap();
    assert_eq!(rows(&page).as_ptr(), start);
    for i in 2..8 {
        let chunk = i.to_string().repeat(1 << 20);
        page.step(&[
            Event::Clock(i as f64),
            Event::Set(SlotId(0), Input::Text(&chunk)),
        ])
        .unwrap();
    }
    assert_ne!(rows(&page).as_ptr(), start);
    assert_eq!(rows(&page).len(), messages.len());
    assert!(rows(&page).iter().all(|v| *v == Value::Int(7)));
}

#[test]
fn changed_source_deliveries_name_the_slot_once_and_ignore_stale_generations() {
    use loom_runtime::{
        document::{Action, ActionOp, Handler, HostCall, Instruction, Source},
        host::{Binding, Effect, Kind},
        model::{ActionId, ExprId, StringId, TableRange},
    };
    let data = bytes(
        "4c4f4f4d0400040001730c746578742e6d656173757265066368616e676500010105000102010301000d00010901010001030001000100000000000700",
    );
    let mut doc = decode(&data, DecodeProfile::Bundled).unwrap();
    let one = TableRange { start: 0, count: 1 };
    doc.program.instructions = vec![Instruction::Slot(SlotId(0)), Instruction::Local(0)];
    doc.program.expressions = vec![one, TableRange { start: 1, count: 1 }];
    doc.program.arguments = vec![ExprId(1)];
    doc.program
        .operations
        .push(ActionOp::Emit(StringId(1), one));
    doc.program.actions.push(Action {
        ops: one,
        exclusive: false,
    });
    doc.handlers.push(Handler {
        name: StringId(3),
        parameters: 1,
        action: ActionId(0),
    });
    doc.sources.push(Source {
        slot: SlotId(0),
        call: HostCall {
            function: 0,
            arguments: TableRange::default(),
        },
    });
    let mut session = Session::open_with_host(
        doc,
        Trust::App,
        &[],
        &[Binding {
            name: "text.measure",
            kind: Kind::Source,
            access: Trust::App,
            min_arguments: 0,
            max_arguments: 0,
            replies: &[],
        }],
    )
    .unwrap();
    let send = |generation, value| Event::Source {
        slot: SlotId(0),
        generation,
        value: Input::Text(value),
    };
    session
        .step(&[send(1, "one"), send(1, "one"), send(0, "two")])
        .unwrap();
    let [Effect::Emit { args, .. }] = session.effects() else {
        panic!()
    };
    assert_eq!(session.values().text(args[0]).unwrap(), "s");
    assert_eq!(session.values().text(session.state()[0]).unwrap(), "one");
    session
        .step(&[Event::Set(SlotId(0), Input::Text("direct"))])
        .unwrap();
    assert!(session.effects().is_empty());
}

#[test]
fn immediate_source_answers_feed_later_subscriptions_and_restart_earlier_ones() {
    use loom_runtime::{
        document::{HostCall, Source},
        host::{Binding, Effect, Kind, Reply},
        model::{ExprId, TableRange},
    };
    let data = bytes(
        "4c4f4f4d0400030001730c746578742e6d65617375726500010105000102010301000d00010901010001030001000100000000000700",
    );
    for forward in [true, false] {
        let mut doc = decode(&data, DecodeProfile::Bundled).unwrap();
        doc.program.instructions.truncate(1);
        doc.program.expressions[0].count = 1;
        doc.program.arguments.push(ExprId(0));
        doc.slots.push(doc.slots[0]);
        doc.sources = vec![
            Source {
                slot: SlotId(0),
                call: HostCall {
                    function: 0,
                    arguments: TableRange::default(),
                },
            },
            Source {
                slot: SlotId(1),
                call: HostCall {
                    function: 0,
                    arguments: TableRange { start: 0, count: 1 },
                },
            },
        ];
        if !forward {
            doc.sources.reverse();
        }
        let mut page = Session::open_with_environment(
            doc,
            Trust::App,
            &[],
            &[Binding {
                name: "text.measure",
                kind: Kind::Source,
                access: Trust::App,
                min_arguments: 0,
                max_arguments: 1,
                replies: &[
                    Reply {
                        arguments: &[],
                        value: Input::Text("active"),
                    },
                    Reply {
                        arguments: &[Input::Text("active")],
                        value: Input::Int(8),
                    },
                    Reply {
                        arguments: &[Input::Text("idle")],
                        value: Input::Int(9),
                    },
                ],
            }],
            loom_runtime::environment::Environment::default().with_synchronous_sources(),
        )
        .unwrap();
        assert_eq!(page.state()[1], Value::Int(8));
        assert_eq!(page.effects().len(), if forward { 2 } else { 3 });
        page.step(&[Event::Set(SlotId(0), Input::Text("idle"))])
            .unwrap();
        assert_eq!(page.state()[1], Value::Int(9));
        assert!(
            matches!(page.effects(), [Effect::Subscribe { slot: SlotId(1), generation, .. }] if *generation == if forward {2} else {3})
        );
    }
}

#[test]
fn independent_source_publications_patch_only_their_readers() {
    use loom_runtime::{
        document::{HostCall, Source},
        host::{Binding, Effect, Kind},
        model::TableRange,
    };
    let data = bytes(
        "4c4f4f4d0400030001730c746578742e6d65617375726500010105000102010301000d00010901010001030001000100000000000700",
    );
    let mut doc = decode(&data, DecodeProfile::Bundled).unwrap();
    doc.program.instructions.truncate(1);
    doc.program.expressions[0].count = 1;
    doc.sources.push(Source {
        slot: SlotId(0),
        call: HostCall {
            function: 0,
            arguments: TableRange::default(),
        },
    });
    let mut session = Session::open_with_host(
        doc,
        Trust::App,
        &[],
        &[Binding {
            name: "text.measure",
            kind: Kind::Source,
            access: Trust::App,
            min_arguments: 0,
            max_arguments: 0,
            replies: &[],
        }],
    )
    .unwrap();
    assert!(matches!(
        session.effects(),
        [Effect::Subscribe { generation: 1, .. }]
    ));
    let slots = session.state().as_ptr();
    for n in 1..100 {
        session
            .step(&[Event::Source {
                slot: SlotId(0),
                generation: 1,
                value: Input::Int(n),
            }])
            .unwrap();
        assert_eq!(session.state().as_ptr(), slots);
        assert!(session.effects().is_empty());
        assert_eq!(session.changed(), Some([0].as_slice()));
        assert_eq!(
            session
                .values()
                .text(session.properties()[0].value)
                .unwrap(),
            n.to_string()
        );
    }
    let revision = session.revision();
    session
        .step(&[Event::Source {
            slot: SlotId(0),
            generation: 1,
            value: Input::Int(99),
        }])
        .unwrap();
    assert_eq!(session.revision(), revision);
    session
        .step(&[Event::Set(SlotId(0), Input::Text("local"))])
        .unwrap();
    assert_eq!(session.state().as_ptr(), slots);
}

#[test]
fn full_handlers_report_changed_properties_only_on_an_unchanged_tree() {
    let data = bytes(
        "4c4f4f4d04000900016e07666c697070656406737461626c65056f746865720764656661756c74047469636b04666c69700473616d65000201030002010005010101020100090101030100000302060002010105000101000301000002010001030100000408030001000005030003000100000504001300000101030001000005050013000001030f000126010002020403000100010100000000030005060703060000070001080002000700",
    );
    let mut page =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let identities = |s: &Session<'_>| s.instances().iter().map(|i| i.identity).collect::<Vec<_>>();
    let tree = identities(&page);
    let last = tree.len() as u32 - 1;
    for n in 1..=5 {
        page.step(&[Event::Handler("tick", &[])]).unwrap();
        assert_eq!(identities(&page), tree);
        assert_eq!(page.changed(), Some([last].as_slice()));
        assert_eq!(
            page.values()
                .text(page.properties().last().unwrap().value)
                .unwrap(),
            n.to_string()
        );
    }
    page.step(&[Event::Handler("same", &[])]).unwrap();
    assert_eq!(page.changed(), Some([].as_slice()));
    page.step(&[Event::Handler("flip", &[])]).unwrap();
    assert_eq!(page.instances().len(), tree.len());
    assert_ne!(identities(&page), tree);
    assert_eq!(page.changed(), None);
    page.step(&[Event::Handler("tick", &[])]).unwrap();
    assert_eq!(page.changed(), Some([last].as_slice()));
    page.step(&[Event::Refresh]).unwrap();
    assert_eq!(page.changed(), None);
}

#[test]
fn simple_assignments_reuse_instances_and_recompute_only_subscribers() {
    let data = bytes(
        "4c4f4f4d04000900016e04666c6167056669786564046177617903616464077265706c61636504666c697004626f746800020103000202000602010009010101010103010002000600010200020101050003010000030206000401000002010000030100010402000005000104070300010000050300030001000100001300000101030001000005040013000001030f00012601010202040000000200050604050100060101070002080003000700",
    );
    let mut page =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let tree = page.instances().as_ptr();
    let last = page.instances().len() as u32 - 1;
    for n in 1..=150 {
        page.step(&[Event::Handler("add", &[Input::Int(3)])])
            .unwrap();
        assert_eq!(page.instances().as_ptr(), tree);
        assert_eq!(page.state()[0], Value::Int(n * 3));
        assert_eq!(page.changed(), Some([last].as_slice()));
        assert_eq!(
            page.values()
                .text(page.properties().last().unwrap().value)
                .unwrap(),
            (n * 3).to_string()
        );
    }
    let before = page.revision();
    let huge = "x".repeat(1 + loom_runtime::values::STRING_BYTES);
    assert_eq!(
        page.step(&[Event::Handler("replace", &[Input::Text(&huge)])]),
        Err(Error::Limit("input string"))
    );
    assert_eq!(page.revision(), before);
    assert_eq!(page.state()[0], Value::Int(450));
    page.step(&[Event::Handler("flip", &[])]).unwrap();
    assert_eq!(page.changed(), None);
    assert_eq!(page.state()[1], Value::Bool(false));
    page.step(&[Event::Handler("replace", &[])]).unwrap();
    assert_eq!(page.state()[0], Value::Null);
    assert_eq!(page.changed(), Some([].as_slice()));
    page.step(&[Event::Handler("replace", &[Input::Int(9), Input::Int(10)])])
        .unwrap();
    page.step(&[Event::Handler("both", &[])]).unwrap();
    assert_eq!(page.state(), [Value::Int(10), Value::Bool(true)]);
    assert_eq!(page.changed(), None);
    assert_eq!(
        page.values()
            .text(page.properties().last().unwrap().value)
            .unwrap(),
        "10"
    );
}

#[test]
fn jump_loops_keep_local_values_and_stop_at_the_action_step_limit() {
    let data = bytes(
        "4c4f4f4d080005000467726964036f75740277390373756d00000201060c03000302030403060308030a030c030e0310031203140316020300000b0201010901010100030003020300030206000302010003020600030204000318060401020104020302020900010607030202020304030200090f01096f01030201020406000502040003040604000302060508040a01010a02080a03010f0201000105010706040a04070a01030b0004050f03010f01020a03020f02040a01010a02080a03010f0601000105010706030a0407070a010a0109000f07010f05020a03020f060103000100010000000203010004010400070000",
    );
    let mut page =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    page.step(&[Event::Handler("sum", &[Input::Int(1024)])])
        .unwrap();
    assert_eq!(page.state()[1], Value::Int(512 * 512));
    page.step(&[Event::Handler("w9", &[Input::Int(1200)])])
        .unwrap();
    assert_eq!(page.state()[1], Value::Int(1200));
    let Value::List(grid) = page.state()[0] else {
        panic!()
    };
    assert_eq!(
        page.values().list(grid).unwrap(),
        (1189..=1200).map(Value::Int).collect::<Vec<_>>()
    );
    let revision = page.revision();
    assert_eq!(
        page.step(&[Event::Handler("w9", &[Input::Int(30000)])]),
        Err(Error::Limit("action instruction limit"))
    );
    assert_eq!(page.revision(), revision);
    assert_eq!(page.state()[1], Value::Int(1200));
    page.step(&[Event::Handler("sum", &[Input::Int(6)])])
        .unwrap();
    assert_eq!(page.state()[1], Value::Int(9));
}
