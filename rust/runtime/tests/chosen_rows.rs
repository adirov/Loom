#![forbid(unsafe_code)]
use loom_runtime::binary::DecodeProfile;
use loom_runtime::document::decode;
use loom_runtime::model::{SlotId, Trust, Value};
use loom_runtime::session::{Event, Input, ListOp, Session};

const PAGE: &str = "4c4f4f4d06000c0004726f7773026964046e616d65026f6e036f6e650374776f05746872656504666f75720663686f73656e023e200663686f6f73650103020304000201060408000302050501080003040506020800030605070108000308050801090302000801010002020003020c0200030201010605080a00050a020003030a02070c02000303010202020200030403020003020a01080200030201010605080700030207080004000000000000e03f01020001010001070903000100010300030001000005040013000001010f0001260104010203000200010516010600010000030003041c0201270102010510000227010028010101060d0000010708010b010000070000";

const COLUMN: &str = "4c4f4f4d09000e0004726f7773026964046e616d65026f6e036f6e650374776f05746872656504666f7572046f70656e0663686f73656e047365656e06746f67676c650663686f6f7365010302030400040106040800030205050108000304050602080003060507010800030805080109010a03020b0300000a0101010101000202000302020200030302020003040201030a0101010203010300030206000201010500010200030100030701000108010002090b030001000005090013000001000f0001260100010103000100010300030001000005040013000001040f00012601040105010000020306100002270101280102010703000300010514050615070000000000030208090a020c00010d010200070000";

const WATCHED: &str = "4c4f4f4d0900080001670166017801790468697473047475726e046d6f76650000050102020203030004030005030000060101010201040a010901000804010207090200080801030709010203010400030206000100010102000301000403020000040001040100020503030003000101140502150700001c000127010001000000000101020206000107010200070000";

fn open(bytes: &[u8]) -> Session<'_> {
    let mut page = Session::open(decode(bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let list = page.instances().iter().map(|i| i.identity).find(|&id| page.lazy_rows(id).is_some());
    if let Some(list) = list {
        page.step(&[Event::Rows(list, 0..4)]).unwrap();
    }
    page
}

fn bytes(page: &str) -> Vec<u8> {
    let digits = (0..page.len()).step_by(2);
    digits.map(|i| u8::from_str_radix(&page[i..i + 2], 16).unwrap()).collect()
}

fn elements(page: &Session<'_>) -> Vec<String> {
    let describe = |value| match value {
        Value::String(_) => page.values().text(value).unwrap().to_string(),
        Value::Record(_) | Value::List(_) => String::new(),
        value => format!("{value:?}"),
    };
    let elements = page.instances().iter().map(|i| {
        let values = i.properties.slice(page.properties()).unwrap().iter().map(|p| (p.key, describe(p.value)));
        format!("{:?} {:?} {:?} {:?}", i.identity, i.parent, i.row_index, values.collect::<Vec<_>>())
    });
    elements.collect()
}

fn changed_rows(page: &Session<'_>) -> Vec<u32> {
    let row = |&at: &u32| {
        let mut at = at as usize;
        while page.instances()[at].row_index.is_none() {
            at = page.instances()[at].parent.unwrap() as usize;
        }
        page.instances()[at].row_index.unwrap()
    };
    let mut rows: Vec<_> = page.changed().unwrap().iter().map(row).collect();
    rows.dedup();
    rows
}

#[test]
fn a_selection_that_reaches_a_component_changes_only_the_rows_that_show_it() {
    let bytes = bytes(PAGE);
    let mut page = open(&bytes);
    let before = page.instances().as_ptr();
    for (chosen, rows) in [(3, [0, 2].as_slice()), (9, &[2]), (9, &[])] {
        page.step(&[Event::Handler("choose", &[Input::Int(chosen)])]).unwrap();
        assert_eq!(changed_rows(&page), rows);
        assert_eq!(page.instances().as_ptr(), before);
    }
}

#[test]
fn rows_that_change_in_place_equal_a_fresh_build() {
    let row = |id, name, on| [("id", Input::Int(id)), ("name", Input::Text(name)), ("on", Input::Bool(on))];
    let (new, other) = (row(5, "five", true), row(3, "other", true));
    let patch = [("on", Input::Bool(true))];
    let ops = [
        ListOp::Patch { key: Input::Int(1), fields: &patch, at: None },
        ListOp::Insert { at: 1, record: Input::Record(&new) },
        ListOp::Move { key: Input::Int(5), to: 3, from: None },
        ListOp::Update { key: Input::Int(3), record: Input::Record(&other), at: None },
        ListOp::Remove { key: Input::Int(1), at: None },
    ];
    let bytes = bytes(PAGE);
    let (mut page, mut fresh) = (open(&bytes), open(&bytes));
    for (ops, chosen) in ops.chunks(1).zip([2, 5, 1, 3, 4]) {
        let args = [Input::Int(chosen)];
        let choose = Event::Handler("choose", &args);
        let edit = Event::ListOps { slot: SlotId(0), field: None, generation: None, ops };
        for events in [&[choose.clone()][..], &[edit.clone()], &[choose, edit], &[Event::Handler("choose", &[Input::Int(3)])]] {
            let (a, b) = (page.step(events), fresh.step(events));
            assert!(a.is_ok());
            assert_eq!(a, b);
            fresh.step(&[Event::Refresh]).unwrap();
            assert_eq!(elements(&page), elements(&fresh));
        }
    }
}

#[test]
fn a_changed_condition_and_list_keep_the_other_elements_until_a_watched_value_moves() {
    let new = [("id", Input::Int(5)), ("name", Input::Text("five")), ("on", Input::Bool(true))];
    let on = [("on", Input::Bool(true))];
    let ops = [
        ListOp::Insert { at: 1, record: Input::Record(&new) },
        ListOp::Patch { key: Input::Int(3), fields: &on, at: None },
        ListOp::Remove { key: Input::Int(2), at: None },
    ];
    let edit = |at: usize| Event::ListOps { slot: SlotId(0), field: None, generation: None, ops: &ops[at..=at] };
    let toggle = Event::Handler("toggle", &[]);
    let steps = [
        vec![toggle.clone()],
        vec![edit(0)],
        vec![toggle.clone(), edit(1)],
        vec![toggle.clone(), edit(2), Event::Handler("choose", &[Input::Int(3)])],
        vec![toggle],
    ];
    let bytes = bytes(COLUMN);
    let (mut page, mut fresh) = (open(&bytes), open(&bytes));
    for events in steps {
        let (a, b) = (page.step(&events), fresh.step(&events));
        assert!(a.is_ok());
        assert_eq!(a, b);
        fresh.step(&[Event::Refresh]).unwrap();
        assert_eq!(elements(&page), elements(&fresh));
    }
    assert_eq!(page.state()[3], Value::Int(1));
}

#[test]
fn a_watched_value_is_followed_after_its_local_and_its_state_change_together() {
    let bytes = bytes(WATCHED);
    let mut page = open(&bytes);
    page.step(&[Event::Handler("turn", &[])]).unwrap();
    assert_eq!(page.state()[4], Value::Int(0));
    page.step(&[Event::Handler("move", &[Input::Int(5)])]).unwrap();
    assert_eq!(page.state()[4], Value::Int(1));
}
