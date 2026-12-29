use super::*;

fn block(start: isize, length: isize, id: isize) -> Block {
    Block { start, length, id, padding: 4., trailing: 20., ..Default::default() }
}

#[test]
fn block_lookup_matches_for_many_or_unordered_blocks() {
    let ordered: Vec<_> = (0..50).map(|id| block(id * 10, 7, id)).collect();
    let shuffled: Vec<_> = ordered.iter().rev().copied().collect();
    let fast = Blocks::new(&ordered);
    let slow = Blocks::new(&shuffled);
    assert!(fast.ordered && !slow.ordered);
    for pos in 0..510 {
        assert_eq!(fast.at(pos).map(|i| ordered[i].id), slow.at(pos).map(|i| shuffled[i].id));
        let last = ordered.iter().rposition(|b| b.start.max(pos) < (b.start + b.length).min(pos + 4));
        assert_eq!(fast.behind(pos, pos + 4), last);
    }
    let items = [block(0, 20, 1), block(5, 5, 2)];
    let overlapping = Blocks::new(&items);
    assert_eq!(overlapping.at(6).map(|i| items[i].id), Some(1));
    assert_eq!(overlapping.behind(6, 8), Some(1));
}

fn options(quote: bool) -> Options {
    Options {
        length: 9,
        limit: isize::MAX,
        width: 100.,
        line_height: 14.,
        spacing: 2.,
        lift: 1.,
        quote,
        ..Default::default()
    }
}

fn headed() -> Block {
    Block { header: 20., header_width: 32., measured: true, ..block(0, 6, 1) }
}

#[test]
fn wrapped_header_merges_once_and_only_quotes_reset_the_break_inset() {
    let blocks = [headed()];
    for quote in [false, true] {
        let o = options(quote);
        let mut f = Flow::new(&o, &blocks);
        assert!(f.slot.opens);
        assert_eq!((f.slot.leading, f.slot.room, f.slot.baseline), (8., 72., 37.));
        f.advance(&o, &blocks, 3, 12.5, false);
        assert!(f.changed && !f.merged && !f.slot.opens);
        assert_eq!((f.backdrop.y, f.backdrop.height, f.width), (3., 42., 60.));
        assert_eq!((f.slot.start, f.slot.baseline), (3, 53.));
        f.advance(&o, &blocks, 3, 41.5, false);
        assert!(f.changed && f.merged);
        assert_eq!((f.backdrop.index, f.backdrop.start, f.backdrop.length), (0, 0, 3));
        assert_eq!((f.backdrop.y, f.backdrop.height, f.box_width), (3., 58., 70.));
        assert_eq!((f.slot.index, f.slot.leading, f.slot.baseline), (-1, 0., 75.));
        assert_eq!(f.slot.room, if quote { 100. } else { 72. });
        f.advance(&o, &blocks, 3, 22., false);
        if quote {
            f.advance(&o, &blocks, 0, 0., false);
        }
        assert!(f.done && !f.changed && !f.merged);
        assert_eq!((f.rows, f.width, f.height), (3, 70., 80.));
    }
}

#[test]
fn last_quote_fits_without_a_header_or_clips_with_its_backdrop() {
    let blocks = [headed()];
    let o = Options { limit: 1, ..options(true) };
    let mut f = Flow::new(&o, &blocks);
    assert!(f.slot.fit && f.slot.skip_break);
    assert_eq!(f.slot.baseline, 17.);
    f.advance(&o, &blocks, 1, 12.5, true);
    assert!(f.done && !f.changed);
    assert_eq!((f.backdrop.index, f.width, f.height), (-1, 41., 22.));

    let clipped = Options { clips: true, ..o };
    let mut f = Flow::new(&clipped, &blocks);
    assert!(!f.slot.fit && !f.slot.skip_break);
    assert_eq!(f.slot.baseline, 37.);
    f.advance(&clipped, &blocks, 3, 12.5, false);
    assert!(f.done && f.changed && f.truncated);
    assert_eq!((f.backdrop.index, f.width, f.height), (0, 60., 40.));
}

#[test]
fn paragraph_cutout_shifts_the_last_line_but_rtl_omits_its_extra_width() {
    let o = Options { limit: 1, has_cut: true, leading_cut: true, cut_width: 15., cut_height: 20., ..options(false) };
    for rtl in [false, true] {
        let mut f = Flow::new(&o, &[]);
        assert_eq!((f.slot.leading, f.slot.room, f.slot.extra), (15., 85., 15.));
        f.advance(&o, &[], 1, 34.5, rtl);
        assert!(f.done);
        assert_eq!((f.width, f.flush), if rtl { (35., 1.) } else { (50., 0.) });
    }
}

#[test]
fn a_line_starting_in_a_gap_and_reaching_a_header() {
    let blocks = [block(0, 3, 0), Block { start: 4, ..headed() }];
    for quote in [false, true] {
        let o = options(quote);
        let mut f = Flow::new(&o, &blocks);
        f.advance(&o, &blocks, 3, 30., false);
        assert_eq!(f.slot.index, -1);
        f.advance(&o, &blocks, 3, 30., false);
        assert_eq!(f.backdrop.index, 1);
        assert_eq!(f.backdrop.height, if quote { 42. } else { 22. });
    }
}
