#![forbid(unsafe_code)]
use loom_runtime::{
    binary::{DecodeProfile, read_state_table},
    document::decode,
};

const DEPTHS: [(DecodeProfile, usize); 2] = [(DecodeProfile::Standard, 64), (DecodeProfile::Bundled, 128)];

fn number(mut value: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    while value > 127 {
        bytes.push(value as u8 | 128);
        value >>= 7;
    }
    bytes.push(value as u8);
    bytes
}

fn told(value: &[u8], profile: DecodeProfile) -> Result<(), String> {
    let bytes = [b"LOOM\x06\0\x01\x01a\x01\x01\0\0\x01\0", value, &[0]].concat();
    read_state_table(&bytes, profile).map(|_| ()).map_err(|e| e.message)
}

#[test]
fn a_record_inside_lists_counts_as_one_level_in_both_profiles() {
    let too_deep = Err("value too deep".to_string());
    for (profile, depth) in DEPTHS {
        for record in [&[7, 1, 0][..], &[8, 0]] {
            let nest = |lists: usize| [&[6, 1].repeat(lists), record, &[0]].concat();
            assert_eq!(told(&nest(depth - 2), profile), Ok(()), "{profile:?} {record:?}");
            assert_eq!(told(&nest(depth - 1), profile), too_deep, "{profile:?} {record:?}");
        }
        assert_eq!(told(&[&[6, 1].repeat(depth - 1)[..], &[0]].concat(), profile), Ok(()));
        assert_eq!(told(&[&[6, 1].repeat(depth)[..], &[0]].concat(), profile), too_deep);
    }
}

#[test]
fn fields_of_a_record_inside_a_list_are_paid_from_the_same_budget() {
    let record = [&[7][..], &number(100_000), &[0; 200_000]].concat();
    let page = |last: usize| [&[6, 11], &record.repeat(10)[..], &[6], &number(last), &vec![0; last]].concat();
    let left = (1 << 20) - 1_000_012;
    assert_eq!(told(&page(left), DecodeProfile::Standard), Ok(()));
    assert_eq!(told(&page(left + 1), DecodeProfile::Standard), Err("too many constant values".to_string()));
}

fn whole(version: u8, slots: &[u8], expressions: &[u8], properties: &[u8]) -> Vec<u8> {
    let shapes = if version < 6 { &[][..] } else { &[0] };
    let tail = &[0, 0, 0, 0, 7, 0, 0][..if version < 5 { 6 } else { 7 }];
    [b"LOOM", &[version, 0, 1, 1, b'a'][..], shapes, &[0], slots, &[0], expressions, &[0, 1, 0, 0], properties, tail].concat()
}

fn refused(bytes: &[u8]) -> Option<(String, usize)> {
    decode(bytes, DecodeProfile::Standard).err().map(|e| (e.message, e.offset))
}

#[test]
fn a_property_key_above_255_needs_version_nine() {
    let page = |version| whole(version, &[0], &[0], &[1, 5, 4, 0]);
    let offset = page(8).len() - 8;
    assert_eq!(refused(&page(8)), Some(("bad prop tag".to_string(), offset)));
    assert_eq!(refused(&page(9)), None);
}

#[test]
fn a_constant_without_budget_is_refused_before_its_tag() {
    let list = |count: usize| [&[6][..], &number(count), &vec![0; count]].concat();
    let slots = |spare: usize| [&[1, 0, 6, 11], &list(100_000).repeat(10)[..], &list((1 << 20) - 1_000_012 - spare)].concat();
    let start = 11 + slots(0).len();
    let too_many = |offset| Some(("too many constant values".to_string(), offset));
    let push = |spare| whole(4, &slots(spare), &[1, 1, 0, 0], &[0]);
    assert_eq!(refused(&push(2)), None);
    assert_eq!(refused(&push(0)), too_many(start + 3));
    let property = |spare| whole(4, &slots(spare), &[0], &[1, 7, 0, 0]);
    assert_eq!(refused(&property(2)), None);
    assert_eq!(refused(&property(0)), too_many(start + 1 + 4 + 3));
}
