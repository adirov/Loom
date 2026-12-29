#![forbid(unsafe_code)]
use loom_runtime::{
    binary::DecodeProfile,
    document::decode,
    model::{SlotId, Trust, Value},
    session::{Event, Input, ListOp, Session},
};

const FIXTURES: [&str; 5] = [
    "4c4f4f4d0600090004726f777301610162026964017801790163016401030203040001010602080005050506030208000507050803040004010100020200030402020003020202000303000403000100010200030001000103001000022701002801010200010000000102030000070000",
    "4c4f4f4d0600090004726f777301610162026964017801790163016401030203040001010602080005050506030208000507050803040004010100020200030402020003020202000303000403000100010200030001000103001000022701002801010200010d00000102030000070000",
    "4c4f4f4d0600070004726f7773026964057469746c65036f6e650374776f05746872656501020203000101060308000302050408000304050508000306050600030101000202000302020200030300030300010001020010000227010028010101000000000101020000070000",
    "4c4f4f4d060006000464617461056f7468657204726f7773026964057469746c65010202030001010800060006000004020100030302020003040202000305020100030200060300020001023001010010000227010028010101000300020001023001010010000227010328010101020d00000201030c00000104050000070000",
    "4c4f4f4d0400040004726f7773026964057469746c65000101060000030101000202000302020200030300030300010001020010000227010028010101000d000001010200000700",
];

fn fixture(index: usize) -> Vec<u8> {
    let seed = FIXTURES[index];
    (0..seed.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&seed[i..i + 2], 16).unwrap())
        .collect()
}

fn labels(page: &Session<'_>) -> Vec<String> {
    page.properties()
        .iter()
        .filter(|p| p.key == 0)
        .map(|p| page.values().text(p.value).unwrap())
        .collect()
}

fn patch(
    key: i64,
    fields: &'static [(&'static str, Input<'static>)],
    at: Option<usize>,
) -> ListOp<'static> {
    ListOp::Patch {
        key: Input::Int(key),
        fields,
        at,
    }
}

#[test]
fn patches_to_different_fields_follow_the_same_row_across_a_move() {
    for fixture_id in 0..2 {
        for moving in [false, true] {
            let data = fixture(fixture_id);
            let mut page =
                Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
            if let Some(list) = page
                .instances()
                .iter()
                .find(|i| page.lazy_rows(i.identity).is_some())
                .map(|i| i.identity)
            {
                page.step(&[Event::Rows(list, 0..2)]).unwrap();
            }
            let mut ops = vec![patch(1, &[("a", Input::Text("first"))], None)];
            if moving {
                ops.push(ListOp::Move {
                    key: Input::Int(1),
                    to: 1,
                    from: None,
                });
            }
            ops.push(patch(1, &[("b", Input::Text("second"))], None));
            assert!(page.apply_list_ops(SlotId(0), None, &ops).unwrap());
            assert_eq!(
                labels(&page),
                if moving {
                    ["c", "d", "first", "second"]
                } else {
                    ["first", "second", "c", "d"]
                }
            );
        }
    }
}

#[test]
fn host_updates_and_structural_operations_share_one_flush() {
    let data = fixture(2);
    let mut page =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let names: Vec<_> = (0..384).map(|i| format!("one {i}")).collect();
    let fields: Vec<_> = names.iter().map(|s| [("title", Input::Text(s))]).collect();
    let mut ops: Vec<_> = fields
        .iter()
        .map(|f| ListOp::Patch {
            key: Input::Int(1),
            fields: f,
            at: Some(0),
        })
        .collect();
    ops.extend([
        ListOp::Move {
            key: Input::Int(1),
            to: 2,
            from: Some(0),
        },
        ListOp::Remove {
            key: Input::Int(2),
            at: Some(0),
        },
        ListOp::Insert {
            at: 0,
            record: Input::Record(&[("id", Input::Int(4)), ("title", Input::Text("four"))]),
        },
        patch(1, &[("title", Input::Text("finished"))], Some(2)),
    ]);
    assert!(page.apply_list_ops(SlotId(0), None, &ops).unwrap());
    assert_eq!(labels(&page), ["four", "three", "finished"]);
}

#[test]
fn duplicate_keys_keep_hint_and_first_match_semantics() {
    let data = fixture(4);
    let mut page =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let rows = [
        Input::Record(&[("id", Input::Int(1)), ("title", Input::Text("first"))]),
        Input::Record(&[("id", Input::Int(1)), ("title", Input::Text("second"))]),
    ];
    page.step(&[Event::Set(SlotId(0), Input::List(&rows))])
        .unwrap();
    assert!(
        page.apply_list_ops(
            SlotId(0),
            None,
            &[
                patch(1, &[("title", Input::Text("hinted"))], Some(1)),
                patch(1, &[("title", Input::Text("first match"))], None),
            ]
        )
        .unwrap()
    );
    assert!(
        !page
            .apply_list_ops(
                SlotId(0),
                None,
                &[ListOp::Move {
                    key: Input::Int(1),
                    to: 1,
                    from: None
                }; 2]
            )
            .unwrap()
    );
    let list = page
        .instances()
        .iter()
        .find(|i| page.lazy_rows(i.identity).is_some())
        .unwrap()
        .identity;
    page.step(&[Event::Rows(list, 0..2)]).unwrap();
    assert_eq!(labels(&page), ["first match", "hinted"]);
}

#[test]
fn unhinted_ops_follow_full_set_and_keep_other_record_fields() {
    let data = fixture(3);
    let mut page =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let records: Vec<_> = (0..10_000)
        .map(|i| [("id", Input::Int(i)), ("title", Input::Text("before"))])
        .collect();
    let rows: Vec<_> = records.iter().map(|row| Input::Record(row)).collect();
    let other = [Input::Record(&[
        ("id", Input::Int(-1)),
        ("title", Input::Text("other")),
    ])];
    let state = Input::Record(&[("rows", Input::List(&rows)), ("other", Input::List(&other))]);
    let slot = SlotId(0);
    page.step(&[Event::Set(slot, state)]).unwrap();
    let field = Some("rows");
    let mut ops: Vec<_> = (9500..10000)
        .map(|i| patch(i, &[("title", Input::Text("after"))], None))
        .collect();
    ops.push(patch(9998, &[("id", Input::Int(10001))], None));
    ops.push(ListOp::Update {
        key: Input::Int(10001),
        record: Input::Record(&[("id", Input::Int(10001)), ("title", Input::Text("renamed"))]),
        at: None,
    });
    assert!(page.apply_list_ops(slot, field, &ops).unwrap());
    assert!(
        page.apply_list_ops(
            slot,
            field,
            &[
                patch(9500, &[("id", Input::Int(10000))], None),
                ListOp::Move {
                    key: Input::Int(10000),
                    to: 1,
                    from: Some(0)
                },
                ListOp::Remove {
                    key: Input::Int(9999),
                    at: None
                }
            ]
        )
        .unwrap()
    );
    assert!(
        !page
            .apply_list_ops(
                slot,
                field,
                &[
                    patch(10000, &[("title", Input::Text("temporary"))], None),
                    patch(10000, &[("title", Input::Text("after"))], None)
                ]
            )
            .unwrap()
    );
    let values = page.values();
    let Value::Record(id) = page.state()[0] else {
        panic!()
    };
    let (keys, items) = values.record(id).unwrap();
    assert_eq!(values.string(keys[0]).unwrap(), "other");
    assert_eq!(values.text(items[0]).unwrap(), "[{id: -1, title: other}]");
    let Value::List(range) = items[1] else {
        panic!()
    };
    let mut expected: Vec<_> = (0..9999).collect();
    expected.remove(9500);
    expected.insert(1, 10000);
    expected[9998] = 10001;
    let actual = values.list(range).unwrap();
    assert_eq!(actual.len(), expected.len());
    for (&row, i) in actual.iter().zip(expected) {
        let title = match i {
            10001 => "renamed",
            9500.. => "after",
            _ => "before",
        };
        assert_eq!(
            values.text(row).unwrap(),
            format!("{{id: {i}, title: {title}}}")
        );
    }
    let list = page
        .instances()
        .iter()
        .find(|i| page.lazy_rows(i.identity).is_some())
        .unwrap()
        .identity;
    assert_eq!(page.lazy_rows(list).unwrap().0, 9999);
    page.step(&[Event::Rows(list, 1..2)]).unwrap();
    assert_eq!(labels(&page), ["after"]);
}

#[test]
fn list_edits_roll_back_on_invalid_input_and_ignore_unbound_sources() {
    use loom_runtime::values::Error;
    let data = fixture(2);
    let mut page =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let slot = SlotId(0);
    let long = "x".repeat((1 << 20) + 1);
    let ops = [
        ListOp::Remove {
            key: Input::Int(1),
            at: Some(0),
        },
        ListOp::Insert {
            at: -1,
            record: Input::Text(&long),
        },
    ];
    assert_eq!(
        page.apply_list_ops(slot, None, &ops),
        Err(Error::Limit("input string"))
    );
    page.step(&[Event::ListOps {
        slot,
        field: None,
        generation: Some(1),
        ops: &ops,
    }])
    .unwrap();
    assert_eq!(page.revision(), 1);
    assert_eq!(labels(&page), ["one", "two", "three"]);
}

#[test]
fn a_splice_replaces_rows_by_position_and_refuses_what_does_not_fit() {
    fn row(id: i64, title: &str) -> [(&'static str, Input<'_>); 2] {
        [("id", Input::Int(id)), ("title", Input::Text(title))]
    }
    let data = fixture(2);
    let mut page =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let rows = [row(1, "a"), row(1, "b"), row(3, "c")];
    let rows: Vec<_> = rows.iter().map(|r| Input::Record(r)).collect();
    page.step(&[Event::Set(SlotId(0), Input::List(&rows))]).unwrap();
    let mut splice = |at, count, titles: &[&str]| {
        let rows: Vec<_> = titles.iter().map(|title| row(7, title)).collect();
        let records: Vec<_> = rows.iter().map(|r| Input::Record(r)).collect();
        let ops = [ListOp::Splice { at, count, records: &records }];
        page.apply_list_ops(SlotId(0), None, &ops).ok().map(|_| labels(&page))
    };
    assert_eq!(splice(1, 1, &["x"]).unwrap(), ["a", "x", "c"]);
    assert_eq!(splice(0, 0, &["y", "z"]).unwrap(), ["y", "z", "a", "x", "c"]);
    assert_eq!(splice(1, 3, &[]).unwrap(), ["y", "c"]);
    assert_eq!(splice(2, 0, &["end"]).unwrap(), ["y", "c", "end"]);
    assert!(splice(3, 1, &[]).is_none());
    assert!(splice(usize::MAX, 2, &[]).is_none());
}

#[test]
fn inserts_at_the_front_keep_input_order_before_the_next_operation() {
    let data = fixture(2);
    let mut page =
        Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let ops = [
        ListOp::Insert {
            at: 0,
            record: Input::Record(&[("id", Input::Int(4)), ("title", Input::Text("four"))]),
        },
        ListOp::Insert {
            at: 1,
            record: Input::Record(&[("id", Input::Int(5)), ("title", Input::Text("five"))]),
        },
        ListOp::Remove {
            key: Input::Int(2),
            at: Some(3),
        },
    ];
    page.apply_list_ops(SlotId(0), None, &ops).unwrap();
    assert_eq!(labels(&page), ["four", "five", "one", "three"]);
}

#[test]
fn inserting_after_compaction_keeps_the_last_displayed_list() {
    let data = fixture(1);
    let text = "x".repeat(1 << 20);
    let fields: Vec<_> = (1..=33)
        .map(|i| [("id", Input::Int(i)), ("a", Input::Text(&text))])
        .collect();
    let rows: Vec<_> = fields.iter().map(|r| Input::Record(r)).collect();
    let mut page = Session::open_with_state(
        decode(&data, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[(SlotId(0), Input::List(&rows))],
    ).unwrap();
    let id = page.instances().iter().find(|i| page.lazy_rows(i.identity).is_some()).unwrap().identity;
    assert_eq!(page.row_edit(id).unwrap(), None);
    page.step(&[
        Event::Refresh,
        Event::ListOps {
            slot: SlotId(0),
            field: None,
            generation: None,
            ops: &[ListOp::Insert { at: 0, record: Input::Record(&[("id", Input::Int(0))]) }],
        },
    ]).unwrap();
    let edit = page.row_edit(id).unwrap().unwrap();
    assert_eq!((edit.start, edit.old_end, edit.new_end), (0, 0, 1));
}

#[test]
fn hinted_replacements_keep_their_positions_when_a_later_hint_misses() {
    let data = fixture(2);
    let slot = SlotId(0);
    let records: Vec<_> = (0..8)
        .map(|i| [("id", Input::Int(i)), ("title", Input::Text("old"))])
        .collect();
    let rows: Vec<_> = records.iter().map(|row| Input::Record(row)).collect();
    let mut page = Session::open_with_state(
        decode(&data, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[(slot, Input::List(&rows))],
    )
    .unwrap();
    let update = ListOp::Update {
        key: Input::Int(5),
        at: Some(5),
        record: Input::Record(&[("id", Input::Int(5)), ("title", Input::Text("new"))]),
    };
    let apply = |page: &mut Session<'_>, ops: &[ListOp<'_>]| {
        page.step_at(
            1.0,
            vec![
                Event::Animate(loom_motion::Curve::named("linear", 0.25, 0.0)),
                Event::ListOps {
                    slot,
                    field: None,
                    generation: None,
                    ops,
                },
            ],
            false,
            false,
            true,
        )
    };
    let positions = apply(
        &mut page,
        &[
            update,
            patch(3, &[("title", Input::Text("three"))], Some(3)),
            patch(5, &[("title", Input::Text("five"))], Some(5)),
        ],
    )
    .unwrap();
    assert_eq!(positions, [5, 3, 5]);
    assert_eq!(page.animation_ms(), 250);
    assert_eq!(
        labels(&page),
        ["old", "old", "old", "three", "old", "five", "old", "old"]
    );

    let positions = apply(
        &mut page,
        &[
            patch(3, &[("id", Input::Int(13))], Some(3)),
            patch(7, &[("title", Input::Text("seven"))], Some(3)),
            patch(13, &[("title", Input::Text("third"))], Some(4)),
        ],
    )
    .unwrap();
    assert!(positions.is_empty());
    assert_eq!(
        labels(&page),
        ["old", "old", "old", "third", "old", "five", "old", "seven"]
    );

    let revision = page.revision();
    let long = "x".repeat((1 << 20) + 1);
    let fields = [("title", Input::Text(&long))];
    let invalid = ListOp::Patch {
        key: Input::Int(5),
        fields: &fields,
        at: Some(5),
    };
    assert_eq!(
        apply(
            &mut page,
            &[
                patch(4, &[("title", Input::Text("temporary"))], Some(4)),
                invalid
            ]
        ),
        Err(loom_runtime::values::Error::Limit("input string"))
    );
    assert_eq!(page.revision(), revision);
    assert_eq!(
        labels(&page),
        ["old", "old", "old", "third", "old", "five", "old", "seven"]
    );
}

#[test]
fn unchanged_hinted_patch_uses_whole_list_equality() {
    let data = fixture(2);
    let slot = SlotId(0);
    let row = Input::Record(&[("id", Input::Int(1)), ("title", Input::Text("old"))]);
    for index in [0, 2] {
        for (outside, changed) in [(Input::Int(4), false), (Input::Double(f64::NAN), true)] {
            let mut rows = [Input::Int(0), row, Input::Int(2)];
            rows[index] = outside;
            let mut page = Session::open_with_state(
                decode(&data, DecodeProfile::Bundled).unwrap(),
                Trust::App,
                &[(slot, Input::List(&rows))],
            )
            .unwrap();
            assert_eq!(
                page.apply_list_ops(slot, None, &[patch(1, &[], Some(1))])
                    .unwrap(),
                changed
            );
        }
    }
}
