#![forbid(unsafe_code)]
use loom_runtime::access::{AccessHost, Role, Unattended};
use loom_runtime::binary::DecodeProfile;
use loom_runtime::controls::{actions::Tap, batch::{Input, TimedInput}};
use loom_runtime::document::decode;
use loom_runtime::host::Effect;
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::page::{PageLayout, TextHost, TextItem};
use loom_runtime::model::{SlotId, Trust, Value};
use loom_runtime::page::{AccessAction, Page, Surface};
use loom_runtime::session::{Event, Input as Given, Session};

const PAGE: &[u8] = include_bytes!("../../../Tests/Fixtures/format/format.v9.loomb");

struct Lines;

impl AccessHost for Lines {}

impl TextHost for Lines {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size {
                width: item.text.len() as f64 * 8.0,
                height: 16.0,
            },
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size { width: 16.0, height: 16.0 }
    }
}

struct Menus;

impl AccessHost for Menus {
    fn offers_text_actions(&self, _: u32) -> bool {
        true
    }
}

#[test]
fn a_page_is_read_in_order_and_a_button_speaks_its_content() {
    let document = decode(PAGE, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(document, Trust::App).unwrap();
    let mut page = PageLayout::default();
    let viewport = Size { width: 400.0, height: 700.0 };
    page.show(&mut session, &mut Lines, viewport).unwrap();
    let nodes = page.access(&session, &Unattended, None).unwrap();
    assert!(nodes.iter().any(|node| node.role == Role::StaticText));
    assert!(nodes.iter().any(|node| node.role == Role::Button && !node.label.is_empty()));
    for (at, node) in nodes.iter().enumerate() {
        assert!(node.parent.is_none_or(|parent| (parent as usize) < at));
        assert!(node.enabled);
    }
    let menus = page.access(&session, &Menus, None).unwrap();
    assert!(menus.iter().any(|node| node.role == Role::Group));
    assert_eq!(menus.len(), nodes.len());
}

#[test]
fn the_focused_or_spoken_element_marks_one_node() {
    let document = decode(PAGE, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(document, Trust::App).unwrap();
    let mut page = PageLayout::default();
    page.show(&mut session, &mut Lines, Size { width: 400.0, height: 700.0 }).unwrap();
    let mut nodes = page.access(&session, &Unattended, None).unwrap();
    assert!(nodes.iter().all(|node| !node.focused));
    let focused = |nodes: &[loom_runtime::access::AccessNode]| {
        nodes.iter().enumerate().filter(|(_, node)| node.focused).map(|(at, _)| at).collect::<Vec<_>>()
    };
    let button = nodes.iter().position(|node| node.role == Role::Button).unwrap();
    let instance = nodes[button].instance;
    page.mark_focus(&mut nodes, Some(instance), None);
    assert_eq!(focused(&nodes), [button]);
    let first = nodes.iter().position(|node| node.role != Role::StaticText).unwrap();
    page.mark_focus(&mut nodes, None, Some(0));
    assert_eq!(focused(&nodes), [first]);
    nodes[button].on = Some(true);
    page.mark_focus(&mut nodes, None, Some(0));
    assert_eq!(focused(&nodes), [button]);
    page.mark_focus(&mut nodes, Some(instance), Some(0));
    assert_eq!(focused(&nodes), [button]);
}

#[test]
fn roles_have_the_names_that_documents_use() {
    assert_eq!(Role::named("switch"), Some(Role::Toggle));
    assert_eq!(Role::named("checkbox"), Role::named("checkBox"));
    assert_eq!(Role::named("sensitive"), Some(Role::StaticText));
    assert_eq!(Role::named("none"), None);
    assert!(Role::exposes_children("tabGroup"));
    assert!(!Role::exposes_children("group"));
    assert_eq!(Role::named("menu"), Some(Role::Group));
    assert!(Role::exposes_children("menu"));
    assert!(Role::RadioButton.holds_state() && !Role::Slider.holds_state());
}

#[test]
fn a_text_label_follows_the_current_words_and_the_current_host() {
    use loom_runtime::model::SlotId;
    use loom_runtime::session::{Event, Input};

    let document = decode(PAGE, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(document, Trust::App).unwrap();
    let mut page = PageLayout::default();
    for (title, expected) in [("  First ›\u{200b}", "First ›"), ("\t第二行\n", "第二行")] {
        session.step(&[Event::Set(SlotId(1), Input::Text(title))]).unwrap();
        page.show(&mut session, &mut Lines, Size { width: 400., height: 700. }).unwrap();
        let plain = page.access(&session, &Unattended, None).unwrap();
        let menu = page.access(&session, &Menus, None).unwrap();
        let at = plain.iter().position(|node| node.label == expected).unwrap();
        assert_eq!(plain[at].role, Role::StaticText);
        assert_eq!(menu[at].role, Role::Group);
        assert_eq!(menu[at].label, expected);
        assert_eq!(plain, page.access(&session, &Unattended, None).unwrap());
    }
}

const ROW_WITH_CONTROLS: &str = "4c4f4f4d04001200026f6e06616363657074076465636c696e6504686f6c6403726f7704416e6e6106416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e64074465636c696e65044e6f746504486f6c640648696464656e046e6f6e65044c6173740001010200000501040200010403000104040000010405000c0300010000050600030002000005071b0003020007000a2303001900031a1a00050812000509040003180500030c1100050a130003105100040ad7a3703d0aef3fb500050b01010300020000050c23030100080001250200000900012100050d000300020000050e750302000300030000050f4500051023030300010002010003002303040700020304050607030002000005111b0003020007000a2303031900031a1a00050812000509040003180500030c1100050a130003105100040ad7a3703d0aef3fb500050b01090000010100030002080a0b00000700";
const TWO_ROWS_AND_ONE_INSIDE: &str = "4c4f4f4d04000a00026f6e04416e6e6106416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e6405426f726973044d75746500010102000001000a0300010000050200030002000005031b0003020007000a2303001900031a1a00050412000505040003180500030c11000506130003105100040ad7a3703d0aef3fb500050701010100020100030023030002000203000100000508000300010000050900080001250200000100020100030023030002050601000201000300230300020407000001010003000203080900000700";
const ROW_WITH_A_SILENT_FIELD: &str = "4c4f4f4d0400050003726f7704416e6e6106536561726368046e6f6e65000000000101040100040300010000050200090001210005030001000201000300450005040101010002010003002303000200020300000700";
const ROW_WITH_ALTERNATIVES: &str = "4c4f4f4d04000c000661636365707403726f7704416e6e6106416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e64074465636c696e65044d6f7265044c61737400000000030104010000010402000d0300010000050300030002000005041b0003020007000b2303001900031a1a00050512000506040003180500030c11000507130003105100040ad7a3703d0aef3fb50005080a000390030101030002000005091b0003020007000b2303011900031a1a00050512000506040003180500030c11000507130003105100040ad7a3703d0aef3fb50005080a0003c8010103010001010003000202040300020000050a1b0003020007000b2303011900031a1a00050512000506040003180500030c11000507130003105100040ad7a3703d0aef3fb50005080a00037801061b0000020507010002010003002303020200080300020000050b1b0003020007000a2303011900031a1a00050512000506040003180500030c11000507130003105100040ad7a3703d0aef3fb5000508010a0000010100030002090b0c00000700";
const ROW_WITH_PAGES: &str = "4c4f4f4d04000c0004706167650661636365707403726f7704416e6e6106416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e64074465636c696e65044c61737400010103000000030104020000010403000a0300010000050400030002000005051b0003020007000a2303001900031a1a00050612000507040003180500030c11000508130003105100040ad7a3703d0aef3fb500050901010300020000050a1b0003020007000a2303011900031a1a00050612000507040003180500030c11000508130003105100040ad7a3703d0aef3fb500050901031e0004c000022502000a000390030b000350020204010002010003002303020200050300020000050b1b0003020007000a2303011900031a1a00050612000507040003180500030c11000508130003105100040ad7a3703d0aef3fb50005090107000001010003000206080900000700";
const ROW_WITH_A_SENSITIVE_BUTTON: &str = "4c4f4f4d0400080004416e6e610350696e066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e640973656e736974697665000000000100040300010000050100030002000005021b0003020007000b2303001900031a1a00050312000504040003180500030c11000505130003105100040ad7a3703d0aef3fb5000506450005070101010002010003002303000200020300000700";
const ROWS_THAT_COME_AND_GO: &str = "4c4f4f4d04001400056669727374067365636f6e6406616363657074076465636c696e650463616c6c057772697465046d75746504416e6e6105426f72697306416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e64074465636c696e6505436c6172610443616c6c055772697465044d75746500020101020200020101000101010600010403000104040001040500010406000104070015030001000005080001000201000300230300010013000001010f0001260100010203000100000509000300020000050a1b0003020007000a2303011900031a1a00050b1200050c040003180500030c1100050d130003105100040ad7a3703d0aef3fb500050e01050300020000050f1b0003020007000a2303021900031a1a00050b1200050c040003180500030c1100050d130003105100040ad7a3703d0aef3fb500050e0107010002010003002303000304060813000001090f0001260101010a0300010000051000030002000005111b0003020007000a2303031900031a1a00050b1200050c040003180500030c1100050d130003105100040ad7a3703d0aef3fb500050e010d030002000005121b0003020007000a2303041900031a1a00050b1200050c040003180500030c1100050d130003105100040ad7a3703d0aef3fb500050e010f030002000005131b0003020007000a2303051900031a1a00050b1200050c040003180500030c1100050d130003105100040ad7a3703d0aef3fb500050e011101000201000300230300040c0e10120000010100030003030b131400000700";
const A_ROW_THAT_A_PRESS_ADDS: &str = "4c4f4f4d04000d0005666972737406616363657074076465636c696e6504416e6e6105426f72697306416363657074066d656469756d0a616363656e745465787406616363656e740c706f696e74696e6748616e64074465636c696e650341646400010101000201010001000204000104020001040300010000010d030001000005040001000201000300230300010013000001010f000126010001020300010000050500030002000005061b0003020007000a2303011900031a1a00050712000508040003180500030c11000509130003105100040ad7a3703d0aef3fb500050a01050300020000050b1b0003020007000a2303021900031a1a00050712000508040003180500030c11000509130003105100040ad7a3703d0aef3fb500050a010701000201000300230300030406080300020000050c1b0003020007000a2303031900031a1a00050712000508040003180500030c11000509130003105100040ad7a3703d0aef3fb500050a010a000001010003000303090b0c00000700";

fn compiled(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect()
}

fn tab(page: &mut Page<'_>) {
    let next = TimedInput { time: 0., event: Input::Traverse { forward: true } };
    page.step_inputs(&[], &[next], surface(), &mut Lines, |_, _, _| Tap::default()).unwrap();
}

fn surface() -> Surface {
    Surface { viewport: Size { width: 400., height: 700. }, accessibility: true, ..Surface::default() }
}

fn heard(page: &Page<'_>) -> (Vec<String>, Vec<usize>) {
    let nodes = page.snapshot().unwrap().access;
    let focused = nodes.iter().enumerate().filter(|(_, node)| node.focused).map(|(at, _)| at).collect();
    (nodes.iter().map(|node| node.label.clone()).collect(), focused)
}

fn pressed(page: &mut Page<'_>, row: u32) -> Vec<String> {
    let revision = page.snapshot().unwrap().revision;
    assert!(page.accessibility_action(revision, row, AccessAction::Press, Tap::default(), &mut Lines).unwrap());
    let session = page.snapshot().unwrap().session;
    session.effects().iter().map(|effect| match effect {
        Effect::Emit { name, .. } => session.values().string(*name).unwrap().to_owned(),
        _ => panic!("{effect:?}"),
    }).collect()
}

#[test]
fn a_row_with_controls_is_one_button_while_nothing_inside_it_has_the_focus() {
    let data = compiled(ROW_WITH_CONTROLS);
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut Lines).unwrap();
    let labels = ["Anna", "Last"].map(String::from).to_vec();
    assert_eq!(heard(&page), (labels.clone(), vec![]));
    tab(&mut page);
    assert_eq!(heard(&page), (labels.clone(), vec![0]));
    assert_eq!(pressed(&mut page, 0), ["row"]);
    for _ in 0..6 {
        tab(&mut page);
    }
    assert_eq!(heard(&page), (labels, vec![1]));
}

#[test]
fn a_focused_control_inside_a_tappable_row_is_heard_and_pressed() {
    let data = compiled(ROW_WITH_CONTROLS);
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut Lines).unwrap();
    tab(&mut page);
    let controls: [(&str, Role, Option<&[&str]>); 5] = [
        ("Accept", Role::Button, Some(&["accept"])),
        ("Decline", Role::Button, Some(&["decline"])),
        ("Anna", Role::CheckBox, Some(&[])),
        ("Note", Role::TextField, None),
        ("Hold", Role::StaticText, None),
    ];
    for (label, role, sent) in controls {
        tab(&mut page);
        assert_eq!(heard(&page), (["Anna", label, "Last"].map(String::from).to_vec(), vec![1]));
        let control = &page.snapshot().unwrap().access[1];
        assert_eq!((control.role, control.parent), (role, Some(0)));
        if let Some(sent) = sent {
            assert_eq!(pressed(&mut page, 1), sent);
        }
    }
    assert_eq!(page.snapshot().unwrap().session.state()[0], Value::Bool(false));
}

#[test]
fn a_focused_field_that_is_silent_for_a_screen_reader_stays_unnamed_inside_its_row() {
    let data = compiled(ROW_WITH_A_SILENT_FIELD);
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut Lines).unwrap();
    for _ in 0..2 {
        tab(&mut page);
        assert_eq!(heard(&page), (vec!["Anna".to_owned()], vec![0]));
    }
}

#[test]
fn a_focused_control_belongs_to_the_outer_row_that_holds_it() {
    let data = compiled(TWO_ROWS_AND_ONE_INSIDE);
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut Lines).unwrap();
    let steps: [(&[&str], usize, Option<u32>); 5] = [
        (&["Anna", "Boris"], 0, None),
        (&["Anna", "Accept", "Boris"], 1, Some(0)),
        (&["Anna", "Boris"], 1, None),
        (&["Anna", "Boris", "Mute"], 2, Some(1)),
        (&["Anna", "Boris", "Boris"], 2, Some(1)),
    ];
    for (labels, focused, parent) in steps {
        tab(&mut page);
        assert_eq!(heard(&page), (labels.iter().map(|label| label.to_string()).collect(), vec![focused]));
        assert_eq!(page.snapshot().unwrap().access[focused].parent, parent);
    }
}

fn sent_by_return(page: &mut Page<'_>, surface: Surface) -> usize {
    let key = TimedInput { time: 0., event: Input::Key("return") };
    page.step_inputs(&[], &[key], surface, &mut Lines, |_, _, _| Tap::default()).unwrap();
    page.snapshot().unwrap().session.effects().len()
}

#[test]
fn a_focused_control_of_an_alternative_that_no_longer_fits_leaves_the_row() {
    let data = compiled(ROW_WITH_ALTERNATIVES);
    let wide = |width| Surface { viewport: Size { width, height: 700. }, ..surface() };
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], wide(400.), &mut Lines).unwrap();
    tab(&mut page);
    tab(&mut page);
    assert_eq!(heard(&page), (["Anna", "Accept", "Last"].map(String::from).to_vec(), vec![1]));
    page.step(&[], &[], wide(200.), &mut Lines).unwrap();
    assert_eq!(heard(&page), (["Anna", "Last"].map(String::from).to_vec(), vec![]));
    assert_eq!(sent_by_return(&mut page, wide(200.)), 0);
    assert_eq!(pressed(&mut page, 0), ["row"]);
}

#[test]
fn a_focused_control_of_a_page_that_is_turned_away_leaves_the_row() {
    let data = compiled(ROW_WITH_PAGES);
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut Lines).unwrap();
    tab(&mut page);
    tab(&mut page);
    assert_eq!(heard(&page), (["Anna", "Accept", "Last"].map(String::from).to_vec(), vec![1]));
    let still = |now| Surface { now, reduces_motion: true, ..surface() };
    page.step(&[Event::Set(SlotId(0), Given::Int(1))], &[], still(1.), &mut Lines).unwrap();
    page.step(&[], &[], still(2.), &mut Lines).unwrap();
    assert_eq!(heard(&page), (["Anna", "Last"].map(String::from).to_vec(), vec![]));
    assert_eq!(sent_by_return(&mut page, still(3.)), 0);
    assert_eq!(pressed(&mut page, 0), ["row"]);
}

struct Reads;

impl AccessHost for Reads {
    fn reads_sensitive(&self) -> bool {
        true
    }
}

impl TextHost for Reads {
    fn text(&mut self, item: TextItem<'_>, width: f64) -> TextAnswer {
        Lines.text(item, width)
    }

    fn image(&mut self, name: &str) -> Size {
        Lines.image(name)
    }
}

fn heard_by(host: &mut (impl TextHost + AccessHost)) -> (Vec<String>, Vec<usize>) {
    let data = compiled(ROW_WITH_A_SENSITIVE_BUTTON);
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), host).unwrap();
    for _ in 0..2 {
        let next = TimedInput { time: 0., event: Input::Traverse { forward: true } };
        page.step_inputs(&[], &[next], surface(), host, |_, _, _| Tap::default()).unwrap();
    }
    heard(&page)
}

#[test]
fn a_focused_sensitive_control_is_named_only_for_a_host_that_reads_it() {
    assert_eq!(heard_by(&mut Lines), (vec!["Anna".to_owned()], vec![0]));
    assert_eq!(heard_by(&mut Reads), (["Anna", "Pin"].map(String::from).to_vec(), vec![1]));
}

fn heard_after(first: bool, tabs: usize, change: Event<'_>) -> (Vec<String>, Vec<usize>, Vec<String>) {
    let data = compiled(ROWS_THAT_COME_AND_GO);
    let mut page = Page::open_bytes(&data, Trust::App, &[(SlotId(0), Given::Bool(first))], &[], surface(), &mut Lines).unwrap();
    for _ in 0..tabs {
        tab(&mut page);
    }
    let (labels, focused) = heard(&page);
    assert_eq!(labels[focused[0]], "Decline");
    page.step(&[change], &[], surface(), &mut Lines).unwrap();
    let (labels, focused) = heard(&page);
    let sent = focused.first().map_or(vec![], |&row| pressed(&mut page, row as u32));
    (labels, focused, sent)
}

#[test]
fn a_focused_control_keeps_its_name_in_the_frame_a_row_appears_above_it() {
    let (labels, focused, sent) = heard_after(false, 3, Event::Set(SlotId(0), Given::Bool(true)));
    assert_eq!((labels, focused), (["Anna", "Boris", "Decline", "Clara"].map(String::from).to_vec(), vec![2]));
    assert_eq!(sent, ["decline"]);
}

#[test]
fn a_focused_control_keeps_its_name_in_the_frame_a_row_above_it_goes() {
    let (labels, focused, sent) = heard_after(true, 4, Event::Set(SlotId(0), Given::Bool(false)));
    assert_eq!((labels, focused), (["Boris", "Decline", "Clara"].map(String::from).to_vec(), vec![1]));
    assert_eq!(sent, ["decline"]);
}

#[test]
fn no_other_control_is_named_in_the_frame_the_focused_one_goes() {
    let (labels, focused, _) = heard_after(false, 3, Event::Set(SlotId(1), Given::Bool(false)));
    assert_eq!((labels, focused), (vec!["Clara".to_owned()], vec![]));
}

#[test]
fn a_focused_control_keeps_its_name_in_the_frame_a_press_adds_a_row_above_it() {
    let data = compiled(A_ROW_THAT_A_PRESS_ADDS);
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut Lines).unwrap();
    for _ in 0..3 {
        tab(&mut page);
    }
    assert_eq!(heard(&page), (["Boris", "Decline", "Add"].map(String::from).to_vec(), vec![1]));
    assert!(pressed(&mut page, 2).is_empty());
    assert_eq!(heard(&page), (["Anna", "Boris", "Decline", "Add"].map(String::from).to_vec(), vec![2]));
    assert_eq!(pressed(&mut page, 2), ["decline"]);
}

#[test]
fn a_scroll_view_without_a_role_reports_its_position() {
    let data = compiled(include_str!("fixtures/bound-scroll.txt").trim());
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut Lines).unwrap();
    let instance = page.named_instance("list").unwrap();
    let positions = |page: &Page<'_>| {
        let view = page.snapshot().unwrap();
        view.access.iter().filter(|n| n.instance == instance).map(|n| n.number).collect::<Vec<_>>()
    };
    assert_eq!(positions(&page), [Some(0.)]);
    page.step(&[Event::Handler("jump", &[])], &[], surface(), &mut Lines).unwrap();
    assert_eq!(positions(&page), [Some(30.)]);
}

fn scroll_action(page: &mut Page<'_>, row: u32, action: AccessAction) -> bool {
    let revision = page.snapshot().unwrap().revision;
    page.accessibility_action(revision, row, action, Tap::default(), &mut Lines).unwrap()
}

#[test]
fn scroll_bar_pages_start_at_the_destination_of_a_pending_glide() {
    let data = compiled(include_str!("fixtures/bound-scroll.txt").trim());
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut Lines).unwrap();
    let before = page.snapshot().unwrap().revision;
    assert!(scroll_action(&mut page, 0, AccessAction::Increment));
    assert!(page.snapshot().unwrap().moves_on);
    assert!(!page.accessibility_action(before, 0, AccessAction::Increment, Tap::default(), &mut Lines).unwrap());
    assert!(scroll_action(&mut page, 0, AccessAction::Increment));
    let end = Surface { now: 2., ..surface() };
    let view = page.step(&[], &[], end, &mut Lines).unwrap();
    assert_eq!(view.layout.layout.offset(view.access[0].element).y, 352.);
    assert_eq!(view.access[0].number, Some(88.));
    assert!(scroll_action(&mut page, 0, AccessAction::Decrement));
    let view = page.step(&[], &[], Surface { now: 4., ..end }, &mut Lines).unwrap();
    assert_eq!(view.layout.layout.offset(view.access[0].element).y, 176.);
}

#[test]
fn scroll_bars_use_the_viewport_and_its_axis_in_both_directions() {
    use loom_runtime::access::{Allowed, allowed};
    use loom_runtime::controls::Point;
    let data = compiled(include_str!("fixtures/scroll-bar.txt").lines().next().unwrap());
    let viewport = Size { width: 400., height: 450. };
    for right_to_left in [false, true] {
        let surface = Surface { viewport, right_to_left, reduces_motion: true, ..surface() };
        let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        let view = page.snapshot().unwrap();
        let bars: Vec<_> = view.access.iter().enumerate()
            .filter(|(_, n)| n.role == Role::ScrollBar)
            .map(|(i, _)| i as u32).collect();
        assert_eq!(bars.len(), 10);
        let bar = &view.access[0];
        let frame = view.display.layers.iter().find(|l| l.instance == bar.instance).unwrap().frame;
        assert_eq!((frame.x, frame.y, frame.width, frame.height), (if right_to_left { 300. } else { 0. }, 0., 100., 150.));
        assert_eq!(allowed(view.session, bar).unwrap(), Allowed(Allowed::REVEAL.0 | Allowed::ADJUST.0 | Allowed::EDIT.0));
        assert_eq!(view.access[1].role, Role::Button);
        assert_eq!(view.access[1].parent, bar.parent);
        let row = view.access[1].instance;
        let point = Point { x: frame.x + 50., y: 25. };
        assert_eq!(page.control_hit(point).unwrap().unwrap().instance, row);
        let position = |page: &Page<'_>, row: u32| {
            let view = page.snapshot().unwrap();
            view.access[row as usize].scroll_bar(view.layout).unwrap()
        };
        let strip = bars[4];
        assert!(!position(&page, 0).horizontal);
        assert_eq!(position(&page, 0).page_percent(), 42.);
        assert_eq!(position(&page, bars[5]).page_length, 86.);
        assert!(position(&page, strip).horizontal);
        assert_eq!(position(&page, strip).page_percent(), 76.);
        assert!(scroll_action(&mut page, strip, AccessAction::ScrollTo(25.5)));
        let start = if right_to_left { 74.5 } else { 25.5 };
        assert_eq!(position(&page, strip).value, start);
        assert!(scroll_action(&mut page, strip, AccessAction::Decrement));
        assert_eq!(position(&page, strip).value, if right_to_left { 100. } else { 0. });
        assert!(scroll_action(&mut page, strip, AccessAction::Increment));
        assert_eq!(position(&page, strip).value, if right_to_left { 0. } else { 76. });
        assert!(scroll_action(&mut page, strip, AccessAction::Increment));
        assert_eq!(position(&page, strip).value, if right_to_left { 24. } else { 100. });
        for (percent, expected) in [(1e300, 300.), (-10., 0.), (33.5, 100.5)] {
            assert!(scroll_action(&mut page, 0, AccessAction::ScrollTo(percent)));
            assert_eq!(position(&page, 0).value, expected);
        }
        for percent in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!scroll_action(&mut page, 0, AccessAction::ScrollTo(percent)));
        }
        assert!(!scroll_action(&mut page, 0, AccessAction::Press));
        assert!(!scroll_action(&mut page, 1, AccessAction::ScrollTo(50.)));
        assert_eq!(position(&page, 0).value, 100.5);
        let view = page.step(&[Event::Handler("work", &[Given::Bool(true)])], &[], surface, &mut Lines).unwrap();
        let busy = &view.access[bars[6] as usize];
        assert!(!busy.enabled);
        assert_eq!(allowed(view.session, busy).unwrap(), Allowed::default());
        assert!(!scroll_action(&mut page, bars[6], AccessAction::Increment));
    }
}
