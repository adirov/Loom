#![forbid(unsafe_code)]
#[path = "../examples/layout_replay.rs"]
mod layout_replay;

const SWIFT: &str = include_str!("fixtures/layout-replay.txt");

#[test]
fn random_trees_have_the_frames_and_the_work_of_swift() {
    let (scenarios, same, same_work) = layout_replay::replay(SWIFT.as_bytes());
    assert_eq!(scenarios, 110);
    assert_eq!(scenarios, SWIFT.lines().filter(|l| l.starts_with("scenario ")).count());
    assert_eq!((same, same_work), (scenarios, scenarios));
}
