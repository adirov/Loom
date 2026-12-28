#![forbid(unsafe_code)]
use loom_runtime::access::AccessHost;
use loom_runtime::controls::{Point, actions::Tap, batch::{Change, Input, TimedInput}};
use loom_runtime::display::Step;
use loom_runtime::environment::Environment;
use loom_runtime::host::Effect;
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::page::{TextHost, TextItem};
use loom_runtime::layout::tree::Kind;
use loom_runtime::model::{SlotId, Trust};
use loom_runtime::page::{AccessAction, Page, Scroll, Surface};
use loom_runtime::session::{Event, Input as Given};

const PAGER: &str = "4c4f4f4d04000c00047061676506616363657074076465636c696e65046c61737406416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e64074465636c696e65044c617374000101030000000301040200010403000104040008030002000005051b0003020007000a2303001900031a1a00050612000507040003180500030c11000508130003105100040ad7a3703d0aef3fb500050901000300020000050a1b0003020007000a2303011900031a1a00050612000507040003180500030c11000508130003105100040ad7a3703d0aef3fb500050901021e0004c000022502000a000390030b0003500201030300020000050b1b0003020007000a2303021900031a1a00050612000507040003180500030c11000508130003105100040ad7a3703d0aef3fb50005090105000001010003000204060700000700";
const FITS: &str = "4c4f4f4d04000a0006616363657074046c61737406416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e640553686f7274044c6173740000000002010401000104020008030002000005031b0003020007000b2303001900031a1a00050412000505040003180500030c11000506130003105100040ad7a3703d0aef3fb50005070a0003d804010001000101000300010103000100000508001b0000020203030002000005091b0003020007000a2303011900031a1a00050412000505040003180500030c11000506130003105100040ad7a3703d0aef3fb50005070105000001010003000204060700000700";
const HIDDEN: &str = "4c4f4f4d04000a0004676f6e6506616363657074046c61737406416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e64044c61737400010101000101010002010402000104030005030002000005041b0003020007000b2303001900031a1a00050512000506040003180500030c11000507130003105100040ad7a3703d0aef3fb50005082901000100030002000005091b0003020007000a2303011900031a1a00050512000506040003180500030c11000507130003105100040ad7a3703d0aef3fb50005080102000001010003000201030400000700";
const PARENT_HIDDEN: &str = "4c4f4f4d04000a0004676f6e6506616363657074046c61737406416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e64044c61737400010101000101010002010402000104030006030002000005041b0003020007000a2303001900031a1a00050512000506040003180500030c11000507130003105100040ad7a3703d0aef3fb50005080100010002010003002901000101030002000005091b0003020007000a2303011900031a1a00050512000506040003180500030c11000507130003105100040ad7a3703d0aef3fb50005080103000001010003000202040500000700";
const REMOVED: &str = "4c4f4f4d04000a0004676f6e6506616363657074046c61737406416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e64044c617374000101010001020100050002010402000104030007030002000005041b0003020007000a2303001900031a1a00050512000506040003180500030c11000507130003105100040ad7a3703d0aef3fb5000508010013000001010f00012601000102030002000005091b0003020007000a2303011900031a1a00050512000506040003180500030c11000507130003105100040ad7a3703d0aef3fb50005080104000001010003000203050600000700";
const OWN_PAGE: &str = "4c4f4f4d04000c00047061676506616363657074076465636c696e65046c61737406416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e64074465636c696e65044c61737400010103000001010003020302040200000000010403000104040008030002000005051b0003020007000a2303001900031a1a00050612000507040003180500030c11000508130003105100040ad7a3703d0aef3fb500050901000300020000050a1b0003020007000a2303011900031a1a00050612000507040003180500030c11000508130003105100040ad7a3703d0aef3fb500050901021e0004c000022502000a000390030b0003500201030300020000050b1b0003020007000a2303021900031a1a00050612000507040003180500030c11000508130003105100040ad7a3703d0aef3fb50005090105000001010003000204060700000700";
const FIELD: &str = "4c4f4f4d04000b0004676f6e65047465787404416e6e61046c617374044e616d65044c617374066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e640002010102050300010101000101040400040900032100050525020129010000030002000005061b0003020007000a2303001900031a1a00050712000508040003180500030c11000509130003105100040ad7a3703d0aef3fb500050a0101000001010003000200020300000700";
const PRESSED_BESIDE: &str = "4c4f4f4d04000b00047061676506616363657074076465636c696e6506416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e64074465636c696e65044e65787400010103000001010003020301040200010403000100000008030002000005041b0003020007000a2303001900031a1a00050512000506040003180500030c11000507130003105100040ad7a3703d0aef3fb50005080100030002000005091b0003020007000a2303011900031a1a00050512000506040003180500030c11000507130003105100040ad7a3703d0aef3fb500050801021e0004c000022502000a000390030b0003500201030300020000050a1b0003020007000a2303021900031a1a00050512000506040003180500030c11000507130003105100040ad7a3703d0aef3fb50005080105000001010003000204060700000700";
const INSIDE: &str = "4c4f4f4d04000e000470616765046865726506616363657074076465636c696e65046c61737406416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e64074465636c696e650553686f7274044c617374000201030202020001010101030104030001040400010405000f030002000005061b0003020007000a2303001900031a1a00050712000508040003180500030c11000509130003105100040ad7a3703d0aef3fb500050a01000300020000050b1b0003020007000b2303011900031a1a00050712000508040003180500030c11000509130003105100040ad7a3703d0aef3fb500050a0a0003c801010213000001030f000126010001040300010000050c001b000002050600000101000300010713000001080f000126010001091e0004c000022502000a000390030b00035002010a0300020000050d1b0003020007000a2303021900031a1a00050712000508040003180500030c11000509130003105100040ad7a3703d0aef3fb500050a010c00000101000300020b0d0e00000700";
const BESIDE_ROWS: &str = "4c4f4f4d04000c0004726f777304676f6e6504526f7720046c61737406616363657074044c617374066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e6406416363657074000201030002010004020100090f010102000300050302000a020101010201040400010405000a0300020001020b0003020010000227010028010101000d00010100030001010c00020a0003c8010b000390030102030002000005061b0003020007000c2303001900031a1a00050712000508040003180500030c11000509130003105100040ad7a3703d0aef3fb500050a0a0003c8010b00035001040300020000050b1b0003020007000b2303011900031a1a00050712000508040003180500030c11000509130003105100040ad7a3703d0aef3fb500050a2901030106010003010003000a0003c8010b000350010700000101000300030305080900000700";
const NAMED_FIELD: &str = "4c4f4f4d0900120004676f6e650461776179047465787404416e6e610d24666f63757365644669656c64046e616d65066e616d653a20046c617374066170706561720745646974696e67044e616d65044c617374066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e64034e6577000004010102010305040505000005030103000506060501010002010105000300050701030a020301000101060c0201040800010409000f0300010000050a0013000001000f00012601000101010003010003000a000390030b00032801020900062100050b250202300005062901010a000390030b0003500013000001040f00012601020105030001000103000300020000050c1b0003020007000c2303001900031a1a00050d1200050e040003180500030c1100050f130003105100040ad7a3703d0aef3fb50005100a000390030b0003500108030002000005110b070100130000010a0f0001260104010b010003010003000a000390030b000328010c0000010100030005030607090d0e0000070000";
const SCROLLED: &str = "4c4f4f4d0400090006616363657074046c61737406416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e64044c6173740000000002010401000104020008030002000005031b0003020007000c2303001900031a1a00050412000505040003180500030c11000506130003105100040ad7a3703d0aef3fb50005070a000390030b00035001001100020a000390030b0003a01f00000001010003000201020c00020a000390030b0003c8010103030002000005081b0003020007000a2303011900031a1a00050412000505040003180500030c11000506130003105100040ad7a3703d0aef3fb50005070105000001010003000204060700000700";
const EVERYTHING_MOVES: &str = "4c4f4f4d0900100004676f6e65066163636570740661707065617209646973617070656172047061676506416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e64034e65770466616465034f6c64034f6e650354776f0000010101000301010005010008040003900307050003640501000804000302070500030004010402000104030001040400010405000d030002000005061b0003020007000b2303001900031a1a00050712000508040003180500030c11000509130003105100040ad7a3703d0aef3fb500050a2901000100010003010003000a0003c8010b00035001010300030000050b0b07013300050c0013000001030300030000050d0c07023300050c0013000001050f0001260100020406110004110005090a01010b0003282b0004000000000000e03f000300010000050e000300010000050f001e0005c000021e01020a000390030b00035024030302090a00000101000300040207080b0c0000070000";

const DISABLED: &str = "4c4f4f4d04000800066c6f636b6564066163636570740473656e64046c617374064163636570740453656e64044c6173740001010100020100020101000301040200020403000000000104040004030005000005050a0003f0010b00033cfe000223030000030006000005060a0003f0010b00033cfe00022303013a010100030005000005070a0003f0010b00033cfe000223030200000000030001020300000700";
struct Lines;

impl AccessHost for Lines {}

impl TextHost for Lines {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size { width: item.text.len() as f64 * 8.0, height: 16.0 }, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size { width: 16.0, height: 16.0 }
    }
}

fn surface(width: f64) -> Surface {
    Surface { viewport: Size { width, height: 300. }, reduces_motion: true, accessibility: true, ..Surface::default() }
}

fn opened(hex: &str) -> Page<'static> {
    let data: Vec<u8> = (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect();
    Page::open_bytes(data.leak(), Trust::App, &[], &[], surface(400.), &mut Lines).unwrap()
}

fn sent(page: &Page<'_>) -> Vec<String> {
    let session = page.snapshot().unwrap().session;
    session.effects().iter().map(|effect| match effect {
        Effect::Emit { name, .. } => session.values().string(*name).unwrap().to_owned(),
        _ => panic!("{effect:?}"),
    }).collect()
}

fn input(page: &mut Page<'_>, event: Input<'static>, width: f64) -> Vec<String> {
    page.step_inputs(&[], &[TimedInput { time: 0., event }], surface(width), &mut Lines, |_, _, _| Tap::default()).unwrap();
    sent(page)
}

fn tab(page: &mut Page<'_>, width: f64) {
    input(page, Input::Traverse { forward: true }, width);
}

fn show(page: &mut Page<'_>, change: Option<Given<'static>>, width: f64) {
    let change: Vec<_> = change.into_iter().map(|given| Event::Set(SlotId(0), given)).collect();
    page.step(&change, &[], surface(width), &mut Lines).unwrap();
}

fn rings(page: &Page<'_>) -> usize {
    let shown = page.snapshot().unwrap();
    shown.display.drawing().map_or(0, |drawing| drawing.commands.iter().filter(|command| matches!(command.step, Step::Border { .. })).count())
}

struct Case {
    page: &'static str,
    leaves: (Option<Given<'static>>, f64),
    returns: (Option<Given<'static>>, f64),
    first: &'static str,
}

fn cases() -> [Case; 4] {
    [
        Case { page: PAGER, leaves: (Some(Given::Int(1)), 400.), returns: (Some(Given::Int(0)), 400.), first: "decline" },
        Case { page: FITS, leaves: (None, 200.), returns: (None, 400.), first: "last" },
        Case { page: HIDDEN, leaves: (Some(Given::Bool(true)), 400.), returns: (Some(Given::Bool(false)), 400.), first: "last" },
        Case { page: PARENT_HIDDEN, leaves: (Some(Given::Bool(true)), 400.), returns: (Some(Given::Bool(false)), 400.), first: "last" },
    ]
}

fn left(case: &Case) -> Page<'static> {
    let mut page = opened(case.page);
    tab(&mut page, 400.);
    assert_eq!(input(&mut page, Input::Key("space"), 400.), ["accept"]);
    assert_eq!(rings(&page), 1);
    show(&mut page, case.leaves.0, case.leaves.1);
    page
}

#[test]
fn keys_do_not_press_a_button_that_is_out_of_sight() {
    for case in cases() {
        for key in ["space", "return", "enter"] {
            let mut page = left(&case);
            assert_eq!(input(&mut page, Input::Key(key), case.leaves.1), [""; 0], "{key} {}", case.first);
        }
    }
}

#[test]
fn a_button_that_comes_back_does_not_have_the_focus() {
    for case in cases() {
        let mut page = left(&case);
        show(&mut page, case.returns.0, case.returns.1);
        assert_eq!(rings(&page), 0);
        for key in ["space", "return", "enter"] {
            assert_eq!(input(&mut page, Input::Key(key), case.returns.1), [""; 0], "{key} {}", case.first);
        }
    }
}

#[test]
fn the_frame_in_which_a_button_leaves_has_no_focus() {
    for case in cases() {
        let page = left(&case);
        assert_eq!(rings(&page), 0);
        assert!(!page.snapshot().unwrap().access.iter().any(|node| node.focused));
    }
}

#[test]
fn tab_goes_to_the_first_control_after_the_focus_has_left() {
    for case in cases() {
        let mut page = left(&case);
        tab(&mut page, case.leaves.1);
        assert_eq!(input(&mut page, Input::Key("space"), case.leaves.1), [case.first]);
    }
}

#[test]
fn a_removed_button_is_not_pressed_and_leaves_no_ring() {
    let mut page = opened(REMOVED);
    tab(&mut page, 400.);
    assert_eq!(input(&mut page, Input::Key("space"), 400.), ["accept"]);
    show(&mut page, Some(Given::Bool(true)), 400.);
    assert_eq!(rings(&page), 0);
    assert!(!page.snapshot().unwrap().access.iter().any(|node| node.focused));
    assert_eq!(input(&mut page, Input::Key("space"), 400.), [""; 0]);
}

#[test]
fn a_key_that_repeats_presses_a_button_that_turns_its_own_page_once() {
    let mut page = opened(OWN_PAGE);
    tab(&mut page, 400.);
    let space = [TimedInput { time: 0., event: Input::Key("space") }];
    let (_, changes) = page.step_inputs(&[], &space, surface(400.), &mut Lines, |_, _, _| Tap::default()).unwrap();
    assert!(matches!(changes, [Change::Activate { .. }, Change::Focus(None)]));
    assert_eq!(sent(&page), ["accept"]);
    assert_eq!(rings(&page), 0);
    show(&mut page, Some(Given::Int(0)), 400.);
    assert_eq!(input(&mut page, Input::Key("space"), 400.), [""; 0]);
}

#[test]
fn a_field_that_is_hidden_and_shown_again_is_not_edited() {
    let mut page = opened(FIELD);
    tab(&mut page, 400.);
    let edited = |page: &Page<'_>| {
        let shown = page.snapshot().unwrap();
        (0..shown.session.instances().len()).any(|at| shown.layout.active_field(at as u32).is_some())
    };
    assert!(edited(&page));
    show(&mut page, Some(Given::Bool(true)), 400.);
    assert!(!edited(&page));
    show(&mut page, Some(Given::Bool(false)), 400.);
    assert!(!edited(&page));
}

#[test]
fn a_press_through_the_accessibility_tree_can_take_the_focus_away() {
    let mut page = opened(PRESSED_BESIDE);
    tab(&mut page, 400.);
    let (row, revision) = {
        let shown = page.snapshot().unwrap();
        (shown.access.iter().position(|node| node.label == "Next").unwrap(), shown.revision)
    };
    assert!(page.accessibility_action(revision, row as u32, AccessAction::Press, Tap::default(), &mut Lines).unwrap());
    assert_eq!(rings(&page), 0);
    show(&mut page, Some(Given::Int(0)), 400.);
    assert_eq!(input(&mut page, Input::Key("space"), 400.), [""; 0]);
}

#[test]
fn a_new_environment_can_take_the_focus_away() {
    let mut page = opened(FITS);
    tab(&mut page, 400.);
    page.refresh_environment(Environment::default(), surface(200.), &mut Lines).unwrap();
    assert_eq!(rings(&page), 0);
    page.refresh_environment(Environment::default(), surface(400.), &mut Lines).unwrap();
    assert_eq!(input(&mut page, Input::Key("space"), 400.), [""; 0]);
}

#[test]
fn a_button_that_stays_in_sight_keeps_the_focus() {
    let mut page = opened(INSIDE);
    tab(&mut page, 400.);
    for width in [300., 400.] {
        show(&mut page, None, width);
        assert_eq!(rings(&page), 1);
        assert_eq!(input(&mut page, Input::Key("space"), width), ["decline"]);
    }
    tab(&mut page, 400.);
    show(&mut page, Some(Given::Int(0)), 400.);
    assert_eq!(input(&mut page, Input::Key("space"), 400.), ["last"]);
}

#[test]
fn a_held_button_stays_held_when_the_focus_leaves() {
    let mut page = opened(BESIDE_ROWS);
    tab(&mut page, 400.);
    tab(&mut page, 400.);
    let point = Point { x: 200., y: 230. };
    input(&mut page, Input::Press { point }, 400.);
    let change = [Event::Set(SlotId(0), Given::Int(2000)), Event::Set(SlotId(1), Given::Bool(true))];
    page.step(&change, &[], surface(400.), &mut Lines).unwrap();
    assert_eq!(rings(&page), 0);
    assert_eq!(input(&mut page, Input::Release { point, window_local: None, cancelled: false }, 400.), ["last"]);
}

fn focused_field(page: &Page<'_>) -> String {
    let nodes = page.snapshot().unwrap().access;
    nodes.iter().find_map(|node| node.label.strip_prefix("name:")).unwrap().trim().to_owned()
}

#[test]
fn a_field_that_leaves_is_no_longer_the_focused_field() {
    for slot in [0, 1] {
        let mut page = opened(NAMED_FIELD);
        tab(&mut page, 400.);
        assert_eq!(focused_field(&page), "name");
        for (value, events) in [(true, &["appear"][..]), (false, &[])] {
            page.step(&[Event::Set(SlotId(slot), Given::Bool(value))], &[], surface(400.), &mut Lines).unwrap();
            assert_eq!((focused_field(&page), sent(&page)), (String::new(), events.iter().map(|name| name.to_string()).collect()), "{slot}");
        }
    }
}

#[test]
fn a_held_button_stays_held_when_the_name_of_the_field_goes() {
    let mut page = opened(NAMED_FIELD);
    tab(&mut page, 400.);
    let point = Point { x: 200., y: 170. };
    input(&mut page, Input::Press { point }, 400.);
    assert_eq!(focused_field(&page), "name");
    show(&mut page, Some(Given::Bool(true)), 400.);
    assert_eq!(focused_field(&page), "");
    assert_eq!(input(&mut page, Input::Release { point, window_local: None, cancelled: false }, 400.), ["last"]);
}

#[test]
fn a_button_that_is_scrolled_away_keeps_the_focus() {
    let mut page = opened(SCROLLED);
    tab(&mut page, 400.);
    let list = |page: &Page<'_>| {
        let layout = page.snapshot().unwrap().layout;
        let scroll = (0..).map_while(|at| layout.element(at)).find(|&e| layout.layout.tree.n(e).kind == Kind::Scroll).unwrap();
        (layout.instance(scroll).unwrap(), layout.layout.tree.offset(scroll).y)
    };
    page.step(&[], &[Scroll { instance: list(&page).0, distance: 500. }], surface(400.), &mut Lines).unwrap();
    assert_eq!(list(&page).1, 500.);
    assert_eq!(input(&mut page, Input::Key("space"), 400.), ["accept"]);
}

#[test]
fn the_ring_goes_around_the_control_that_the_host_names() {
    let mut page = opened(SCROLLED);
    tab(&mut page, 400.);
    let button = page.focused_identity();
    for (named, shown) in [(None, 0), (button, 1), (None, 0)] {
        assert!(page.ring(named).unwrap());
        page.step(&[], &[], surface(400.), &mut Lines).unwrap();
        assert_eq!(rings(&page), shown);
        assert!(!page.ring(named).unwrap());
    }
    assert!(page.ring(Some(loom_runtime::identity::InstanceId(u64::MAX))).is_err());
}

#[test]
fn the_ring_of_the_host_leaves_a_field_of_the_page_alone() {
    let mut page = opened(NAMED_FIELD);
    tab(&mut page, 400.);
    assert!(!page.ring(None).unwrap());
    page.step(&[], &[], surface(400.), &mut Lines).unwrap();
    assert_eq!(focused_field(&page), "name");
}

#[test]
fn the_frame_in_which_the_focus_leaves_runs_everything_once() {
    let surface = |now| Surface { now, reduces_motion: false, ..surface(400.) };
    let [mut focused, mut plain] = [(); 2].map(|_| opened(EVERYTHING_MOVES));
    tab(&mut focused, 400.);
    assert_eq!([rings(&focused), rings(&plain)], [1, 0]);
    let mut runs = vec![];
    for at in 0..12 {
        let change = [Event::Set(SlotId(0), Given::Bool(true))];
        let change = if at == 1 { &change[..] } else { &[] };
        let frames = [&mut focused, &mut plain].map(|page| {
            page.step(change, &[], surface(f64::from(at) * 0.05), &mut Lines).unwrap();
            let shown = page.snapshot().unwrap();
            let turns: Vec<_> = shown.pager_turns.iter().map(|turn| (turn.pager, turn.offset)).collect();
            (sent(page), turns, shown.moves_on, shown.display.drawing().map(|drawing| drawing.commands.clone()))
        });
        if at > 0 {
            assert_eq!(frames[0], frames[1], "{at}");
        }
        runs.extend(frames[0].0.clone());
    }
    assert_eq!(runs, ["disappear", "appear"]);
}

#[test]
fn tab_goes_on_from_a_control_that_became_disabled() {
    for (forward, next) in [(true, "last"), (false, "accept")] {
        let mut page = opened(DISABLED);
        show(&mut page, None, 400.);
        tab(&mut page, 400.);
        tab(&mut page, 400.);
        assert_eq!(input(&mut page, Input::Key("space"), 400.), ["send"]);
        show(&mut page, None, 400.);
        input(&mut page, Input::Traverse { forward }, 400.);
        assert_eq!(input(&mut page, Input::Key("space"), 400.), [next], "forward {forward}");
    }
}
