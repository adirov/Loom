#![forbid(unsafe_code)]

use loom_bridge::{LoomBridgeAnswer, bytes, find, keep};
use std::{ptr::null, sync::Mutex};

fn open(_: u64, input: &[u8]) -> LoomBridgeAnswer {
    keep(|_| 0, || Some(Mutex::new(input.to_vec())))
}

fn add(id: u64, input: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        let kept = find::<Mutex<Vec<u8>>>(id)?;
        let mut kept = kept.lock().ok()?;
        kept.extend(input);
        Some(kept.clone())
    })
}

fn turn(_: u64, input: &[u8], output: &mut [u8]) -> bool {
    assert!(input != [0], "a panic on purpose");
    output
        .iter_mut()
        .zip(input.iter().rev())
        .for_each(|(place, &byte)| *place = byte);
    input.len() == output.len()
}

loom_bridge::border! {
    answer app_open = open;
    answer app_add = add;
}

loom_bridge::border! {
    fill app_turn = turn;
}

#[test]
fn a_program_writes_into_a_buffer_of_the_caller() {
    let (input, mut output) = ([1, 2, 3], [7; 3]);
    let mut call = |input: *const u8, count, length| {
        let state = app_turn(0, input, count, output.as_mut_ptr(), length);
        (state, output)
    };
    assert_eq!(call(input.as_ptr(), 3, 3), (0, [3, 2, 1]));
    assert_eq!(call([0].as_ptr(), 1, 1), (2, [0, 2, 1]));
    assert_eq!(call(null(), 3, 3), (1, [0, 2, 1]));
    assert_eq!(call(input.as_ptr(), 2, 3), (1, [2, 1, 0]));
}

#[test]
fn a_program_keeps_an_object_and_changes_it() {
    let kept = app_open(0, [1].as_ptr(), 1);
    assert_eq!(kept.state, 0);
    let id = (1..100)
        .find(|&id| find::<Mutex<Vec<u8>>>(id).is_some())
        .unwrap();
    assert_eq!(app_add(id, [2, 3].as_ptr(), 2).state, 0);
    assert_eq!(
        *find::<Mutex<Vec<u8>>>(id).unwrap().lock().unwrap(),
        [1, 2, 3]
    );
    assert_eq!(app_add(0, [2, 3].as_ptr(), 2).state, 1);
    assert_eq!(app_add(id, null(), 2).state, 1);
}
