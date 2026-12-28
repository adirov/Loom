use loom_charts::{CountUp, Error, PieItem};

const LATE: f64 = 1e17;

fn items(counts: &[(&str, i64)]) -> Vec<PieItem<()>> {
    counts.iter().map(|&(id, count)| PieItem { id: id.into(), count, look: () }).collect()
}

fn started() -> CountUp {
    let mut counting = CountUp::default();
    counting.begin(&items(&[("a", 10), ("b", 30)]), &[], 0.0).expect("begin");
    counting
}

#[test]
fn a_count_without_an_item_waits_and_ends_the_steps_at_once() {
    let mut counting = started();
    let before = counting.counts().clone();
    assert_eq!(counting.advance(&items(&[("c", 1)]), LATE), Ok(true));
    assert_eq!((counting.counts(), counting.steps()), (&before, 1 + 60 * LATE as i64));
    assert_eq!(counting.advance(&items(&[("c", 1)]), LATE), Ok(false));
}

#[test]
fn the_other_counts_still_reach_their_items() {
    let mut counting = started();
    let waiting = counting.counts()["b"];
    assert_eq!(counting.advance(&items(&[("a", 10)]), LATE), Ok(true));
    assert_eq!(counting.counts().iter().collect::<Vec<_>>(), [(&"b".to_string(), &waiting)]);
    let mut counting = started();
    assert_eq!(counting.advance(&items(&[("a", 10), ("b", 30)]), LATE), Ok(true));
    assert!(!counting.is_running() && counting.steps() < 300);
}

#[test]
fn a_count_that_leaves_the_numbers_is_an_error() {
    let mut counting = started();
    for step in 1..360 {
        let target = items(&[("a", step % 2 * 1_000_000), ("b", 30)]);
        assert_eq!(counting.advance(&target, (step as f64 + 0.5) / 60.0), Ok(true));
    }
    assert_eq!(counting.advance(&items(&[("a", 500)]), LATE), Err(Error::OutOfRange));
    let far = |a, b| items(&[("a", a), ("b", b)]);
    assert_eq!(CountUp::default().begin(&far(i64::MAX, 0), &far(-1, 0), 0.0), Err(Error::OutOfRange));
}

#[test]
fn a_new_pie_drops_old_counts_and_follows_the_first_duplicate() {
    let mut counting = started();
    let data = items(&[("x", 10), ("x", 50), ("y", 30)]);
    counting.begin(&data, &[], 0.).unwrap();
    assert_eq!(counting.counts().len(), 1);
    assert_eq!(counting.counts()["x"].value, 29);
    assert_eq!(counting.advance(&data, LATE), Ok(true));
    assert!(!counting.is_running());
}
