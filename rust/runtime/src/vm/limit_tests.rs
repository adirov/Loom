use super::*;
use crate::{
    document::{Instruction::*, Program},
    environment::{Answer, Environment, Fact},
    host::Hosts,
    model::{Node, NodeId, NodeTable, Property, PropertyValue, StringId, TableRange},
    session::{Input, Session},
};

const READ: Instruction = Slot(SlotId(0));

fn page(functions: Vec<Vec<Instruction>>) -> Document<'static> {
    let range = |start, count| TableRange { start, count };
    let mut instructions = vec![];
    let expressions = functions
        .into_iter()
        .map(|code| {
            let (start, count) = (instructions.len() as u32, code.len() as u32);
            instructions.extend(code);
            range(start, count)
        })
        .collect();
    Document {
        title: StringId(0),
        constants: crate::binary::Constants::from_strings(vec!["n"]),
        slots: vec![crate::binary::StateSlot {
            name: StringId(0),
            initial: Value::Int(7),
        }],
        functions: vec![],
        program: Program {
            instructions,
            expressions,
            ..Default::default()
        },
        tree: NodeTable {
            nodes: vec![Node {
                kind: 1,
                locals: 0,
                properties: range(0, 1),
                children: range(0, 0),
            }],
            children: vec![],
            properties: vec![Property {
                key: 200,
                value: PropertyValue::Expression(ExprId(0)),
            }],
        },
        root: NodeId(0),
        handlers: vec![],
        sources: vec![],
        meta: None,
    }
}

fn eval(doc: &Document<'_>, trust: Trust, budget: &mut Budget) -> (Result<Value>, usize) {
    let mut reads = vec![];
    let result = Machine {
        document: doc,
        arena: &mut Arena::default(),
        trust,
        hosts: &Hosts::resolve(doc, &[]).unwrap(),
        slots: &[Value::Int(7)],
        budget,
        reads: &mut reads,
        stack: &mut vec![],
    }
    .eval(ExprId(0), &[]);
    (result, reads.len())
}

fn steps(mut before: Vec<Instruction>, n: usize) -> Vec<Instruction> {
    let start = before.len() as u32;
    before.extend((1..n as u32).map(|i| Jump(start + i)));
    before.push(READ);
    before
}

fn open(doc: Document<'static>) -> Result<Value> {
    Session::open(doc, Trust::App).map(|session| session.properties()[0].value)
}

#[test]
fn extrema_skip_missing_keys_with_or_without_a_call_frame() {
    for (op, expected) in [(9, Value::Int(2)), (10, Value::Int(5))] {
        for framed in [false, true] {
            for (key, answer) in [(Local(0), expected), (Push(Value::Null), Value::Null)] {
                let mut body = if framed { vec![Frame(2)] } else { vec![] };
                body.push(key);
                let first = if matches!(answer, Value::Null) { Value::Int(1) } else { Value::Null };
                let input = vec![
                    Push(first),
                    Push(Value::Int(5)),
                    Push(Value::Int(2)),
                    List(3),
                    Each(op, ExprId(1), 0),
                ];
                let doc = page(vec![input, body]);
                let (result, _) = eval(&doc, Trust::Untrusted, &mut Budget::frame());
                assert_eq!(result, Ok(answer));
            }
        }
    }
}

#[test]
fn collection_comparisons_charge_one_operand_and_one_return_per_item() {
    let input = vec![Push(Value::Int(5)), Push(Value::Int(7)), List(2), Each(6, ExprId(1), 0)];
    let doc = page(vec![input, vec![Local(0), READ, Binary(5)]]);
    let mut budget = Budget::frame();
    let start = budget.left();
    assert_eq!(eval(&doc, Trust::Untrusted, &mut budget), (Ok(Value::Int(1)), 2));
    assert_eq!(start - budget.left(), 8);
}

#[test]
fn reduce_charges_the_growing_list_with_or_without_a_call_frame() {
    for framed in [false, true] {
        let input = vec![Push(Value::Int(600)), Call(15, 1), List(0), Each(11, ExprId(1), 0)];
        let mut body = if framed { vec![Frame(3)] } else { vec![] };
        body.extend([Local(0), Local(1), List(1), Binary(0)]);
        let doc = page(vec![input, body]);
        let mut budget = Budget::frame();
        let start = budget.left();
        assert_eq!(
            eval(&doc, Trust::Untrusted, &mut budget).0,
            Err(Error::Limit("instruction limit"))
        );
        assert!(start - budget.left() > Budget::expression_limit(Trust::Untrusted));
        let (value, _) = eval(&doc, Trust::App, &mut Budget::for_trust(Trust::App));
        assert!(matches!(value, Ok(Value::List(range)) if range.count == 600));
    }
}

#[test]
fn an_expression_may_run_its_last_instruction_and_not_one_more() {
    for (trust, limit, calls) in [(Trust::Untrusted, 100_000, 1), (Trust::App, 4_000_000, 39)] {
        let doc = |more: usize| {
            let work = (0..limit / (2 * calls + 2)).flat_map(|_| [Push(Value::Null), Store(0)]);
            let calls = (0..calls).flat_map(|_| [Apply(ExprId(1), 0), Store(0)]);
            page(vec![steps(calls.collect(), more), work.collect()])
        };
        let mut budget = Budget::for_trust(trust);
        assert_eq!(eval(&doc(1), trust, &mut budget), (Ok(Value::Int(7)), 1));
        let most = 1 + budget.expression;
        for (more, left) in [(most - 1, 1), (most, 0)] {
            let mut budget = Budget::for_trust(trust);
            assert_eq!(eval(&doc(more), trust, &mut budget), (Ok(Value::Int(7)), 1));
            assert_eq!(budget.expression, left);
        }
        let error = Error::Limit("instruction limit");
        let mut budget = Budget::for_trust(trust);
        assert_eq!(eval(&doc(most + 1), trust, &mut budget), (Err(error.clone()), 0));
        if trust == Trust::App {
            assert_eq!(open(doc(most)), Ok(Value::Int(7)));
            assert_eq!(open(doc(most + 1)), Err(error));
        }
    }
}

#[test]
fn an_expression_may_hold_257_values_and_not_work_on_with_them() {
    for trust in [Trust::Untrusted, Trust::App] {
        for count in [256, 257] {
            let doc = page(vec![(0..count).map(|_| READ).collect()]);
            let mut budget = Budget::for_trust(trust);
            assert_eq!(eval(&doc, trust, &mut budget), (Ok(Value::Int(7)), count));
            assert_eq!(open(doc), Ok(Value::Int(7)));
        }
        let doc = page(vec![(0..258).map(|_| READ).collect()]);
        let error = Error::Limit("stack limit");
        let mut budget = Budget::for_trust(trust);
        assert_eq!(eval(&doc, trust, &mut budget), (Err(error.clone()), 257));
        assert_eq!(open(doc), Err(error));
    }
}

fn nested(tails: usize, calls: usize, lists: usize) -> Document<'static> {
    let mut functions = vec![];
    for n in 0..tails + calls + lists {
        let next = ExprId(n as u32 + 1);
        functions.push(if n < tails {
            vec![Apply(next, 0)]
        } else if n < tails + calls {
            vec![Apply(next, 0), Jump(2)]
        } else {
            vec![Push(Value::Null), List(1), Each(0, next, 0)]
        });
    }
    functions.push(vec![READ]);
    page(functions)
}

#[test]
fn calls_stop_one_past_the_deepest_level_that_is_allowed() {
    for trust in [Trust::Untrusted, Trust::App] {
        for (tails, calls, lists, reached) in [
            (0, 31, 0, true),
            (0, 32, 0, true),
            (0, 33, 0, false),
            (0, 0, 31, true),
            (0, 0, 32, true),
            (0, 0, 33, false),
            (0, 16, 16, true),
            (0, 16, 17, false),
            (0, 17, 16, false),
            (95, 0, 0, true),
            (96, 0, 0, true),
            (97, 0, 0, false),
            (96, 32, 0, true),
            (97, 32, 0, false),
            (96, 33, 0, false),
            (96, 16, 16, true),
            (96, 16, 17, false),
        ] {
            let doc = nested(tails, calls, lists);
            let mut budget = Budget::for_trust(trust);
            let (value, reads) = eval(&doc, trust, &mut budget);
            assert_eq!(reads, usize::from(reached), "{tails} {calls} {lists}");
            if lists == 0 {
                let deepest = if reached { Value::Int(7) } else { Value::Null };
                assert_eq!(value, Ok(deepest), "{tails} {calls} {lists}");
                assert_eq!(open(doc), value, "{tails} {calls} {lists}");
            }
        }
    }
}

#[test]
fn a_call_is_counted_also_when_it_is_refused() {
    for (tails, calls, lists) in [(0, 32, 0), (0, 33, 0), (0, 0, 33), (96, 0, 0), (97, 0, 0), (3, 4, 5)] {
        let mut budget = Budget::for_trust(Trust::App);
        eval(&nested(tails, calls, lists), Trust::App, &mut budget).0.unwrap();
        assert_eq!(budget.calls.peak_depth, calls + lists);
        assert_eq!(budget.calls.peak_tail, tails);
    }
}

#[test]
fn work_and_time_end_at_the_same_instruction() {
    let whole = || Budget::frame();
    let late = || Budget {
        deadline: Some(Instant::now() - Duration::from_secs(1)),
        ..Budget::frame()
    };
    let little = || Budget {
        work: 1000,
        ..Budget::frame()
    };
    let action = || Budget {
        action_floor: Some(600),
        ..little()
    };
    let run = |mut budget: Budget, n: usize| {
        let before = budget.work;
        let (value, reads) = eval(&page(vec![steps(vec![], n)]), Trust::Untrusted, &mut budget);
        assert_eq!(reads, usize::from(value.is_ok()));
        (value.err(), before - budget.work)
    };
    for n in [255, 256, 257] {
        assert_eq!(run(whole(), n), (None, n));
    }
    let time = Some(Error::Limit("evaluation time"));
    assert_eq!(run(late(), 255), (None, 255));
    assert_eq!(run(late(), 256), (time.clone(), 256));
    assert_eq!(run(late(), 257), (time, 256));
    assert_eq!(run(little(), 999), (None, 999));
    assert_eq!(run(little(), 1000), (None, 1000));
    assert_eq!(run(little(), 1001), (Some(Error::Limit("frame work")), 1000));
    assert_eq!(run(action(), 399), (None, 399));
    assert_eq!(run(action(), 400), (None, 400));
    assert_eq!(run(action(), 401), (Some(Error::Limit("action work")), 401));
}

fn search(
    arena: &mut Arena,
    slots: &[Value],
    code: Vec<Instruction>,
    budget: &mut Budget,
    facts: &[Fact<'_>],
) -> (Result<Value>, Vec<SlotId>) {
    let doc = page(vec![code]);
    let mut hosts = Hosts::resolve(&doc, &[]).unwrap();
    if !facts.is_empty() {
        hosts.environment = Some(Box::new(Environment::new(&[], facts).unwrap()));
    }
    let mut reads = vec![];
    let value = Machine {
        document: &doc,
        arena,
        trust: Trust::App,
        hosts: &hosts,
        slots,
        budget,
        reads: &mut reads,
        stack: &mut vec![],
    }
    .eval(ExprId(0), &slots[1..]);
    (value, reads)
}

const STATIONS: &str = "The Station is near. The Station is near. The Station is near.";
const SEARCHES: [(&str, &str, i64, bool); 7] = [
    ("Meeting at the STATION", "station", 15, false),
    ("Meeting at the STATION", "tram", -1, false),
    ("МОСКВА, Рядом", "ряд", 8, false),
    ("Новый Чай", "чай", 6, false),
    (STATIONS, "r. the", 18, false),
    (STATIONS, "is near. the station is near. the", 12, false),
    ("Ein Café", "café", 4, true),
];

#[test]
fn a_search_in_lowered_text_needs_no_lowered_copy() {
    for (text, part, place, is_copied) in SEARCHES {
        let mut arena = Arena::default();
        let slots = [text, part].map(|text| arena.push_text(text).unwrap());
        for (call, answer) in [(11, Value::Bool(place >= 0)), (74, Value::Int(place))] {
            for (read, part) in [(2, Slot(SlotId(1))), (1, Local(0)), (1, Push(slots[1]))] {
                let used = arena.used_bytes();
                let code = vec![READ, Call(3, 1), part, Call(call, 2)];
                let (found, reads) = search(&mut arena, &slots, code, &mut Budget::frame(), &[]);
                assert_eq!(found, Ok(answer), "{text}");
                assert_eq!(reads, [SlotId(0), SlotId(1)][..read], "{text}");
                assert_eq!(arena.used_bytes() > used, is_copied, "{text}");
            }
        }
    }
}

#[test]
fn a_search_in_lowered_text_ends_at_the_same_instruction() {
    for (text, part, _, _) in SEARCHES {
        let mut arena = Arena::default();
        let slots = [text, part].map(|text| arena.push_text(text).unwrap());
        let (one, two) = (text.len() >> 5, part.len() >> 5);
        let steps = [1, 1, one, 1, 1, one + two];
        for work in 0..=steps.iter().sum() {
            let mut budget = Budget {
                work,
                ..Budget::frame()
            };
            let code = vec![READ, Call(3, 1), Slot(SlotId(1)), Call(11, 2)];
            let (found, reads) = search(&mut arena, &slots, code, &mut budget, &[]);
            let mut left = work;
            let mut done = 0;
            while done < steps.len() && steps[done] <= left {
                left -= steps[done];
                done += 1;
            }
            assert_eq!(found.is_ok(), done == steps.len(), "{text} {work}");
            assert_eq!(budget.work, left, "{text} {work}");
            assert_eq!(reads.len(), [0, 1, 1, 1, 2, 2, 2][done], "{text} {work}");
        }
    }
}

#[test]
fn a_search_that_the_host_may_answer_still_counts_as_a_call_to_it() {
    let mut arena = Arena::default();
    let slots = ["At the STATION", "station"].map(|text| arena.push_text(text).unwrap());
    let fact = Fact {
        opcode: 11,
        arguments: &[],
        answer: Answer::Value(Input::Null),
    };
    for (facts, asked) in [(&[][..], 0), (&[fact], 1)] {
        let mut budget = Budget::frame();
        let code = vec![READ, Call(3, 1), Slot(SlotId(1)), Call(11, 2)];
        let (found, _) = search(&mut arena, &slots, code, &mut budget, facts);
        assert_eq!(found, Ok(Value::Bool(true)));
        assert_eq!(budget.calls.external, asked);
    }
}

#[test]
fn a_search_counts_the_bytes_of_the_text_as_it_is() {
    let mut arena = Arena::default();
    let text = "İ".to_string() + &"a".repeat(29);
    let slots = [text.as_str(), "a"].map(|text| arena.push_text(text).unwrap());
    for (work, left, answer) in [
        (3, 0, Err(Error::Limit("frame work"))),
        (4, 0, Ok(Value::Bool(true))),
    ] {
        let mut budget = Budget {
            work,
            ..Budget::frame()
        };
        let code = vec![READ, Call(3, 1), Slot(SlotId(1)), Call(11, 2)];
        let (found, _) = search(&mut arena, &slots, code, &mut budget, &[]);
        assert_eq!((found, budget.work), (answer, left));
    }
}

#[test]
fn only_the_query_ends_the_searches_without_a_copy_for_the_rest_of_a_build() {
    let mut arena = Arena::default();
    let mut budget = Budget::frame();
    for (text, part, is_copied) in [
        ("Ⓜ\u{200d}👩", "👩", true),
        ("Ein Café", "ein", false),
        ("Ein Café", "é", true),
        ("Ein Café", "ein", true),
    ] {
        let slots = [text, part].map(|text| arena.push_text(text).unwrap());
        let used = arena.used_bytes();
        let code = vec![READ, Call(3, 1), Slot(SlotId(1)), Call(11, 2)];
        let (found, _) = search(&mut arena, &slots, code, &mut budget, &[]);
        assert_eq!(found, Ok(Value::Bool(true)), "{text} {part}");
        assert_eq!(arena.used_bytes() > used, is_copied, "{text} {part}");
    }
}

#[test]
fn interpolation_counts_result_bytes_on_the_same_vm_work_budget() {
    let sizes = [0, 31, 32, 33, 95, 96, 97, 127, 128, 129];
    for n in sizes {
        let source = "x".repeat(n);
        let mut doc = page(vec![vec![Push(Value::String(StringId(0))), Concat(1)]]);
        doc.constants = crate::binary::Constants::from_strings(vec![&source]);
        let mut plain = page(vec![vec![Push(Value::String(StringId(0))), Concat(1)]]);
        plain.constants = crate::binary::Constants::from_strings(vec![""]);
        let mut budget = Budget::frame();
        let mut empty = Budget::frame();
        let (value, _) = eval(&doc, Trust::Untrusted, &mut budget);
        let (control, _) = eval(&plain, Trust::Untrusted, &mut empty);
        assert!(matches!(value, Ok(Value::String(_))));
        assert!(matches!(control, Ok(Value::String(_))));
        assert_eq!(empty.left() - budget.left(), n >> 5);
        let required = Budget::frame().left() - budget.left();
        for work in [required - 1, required] {
            let mut bounded = Budget {
                work,
                ..Budget::frame()
            };
            let (answer, _) = eval(&doc, Trust::Untrusted, &mut bounded);
            if work == required {
                assert!(matches!(answer, Ok(Value::String(_))));
                assert_eq!(bounded.left(), 0);
            } else {
                assert_eq!(answer, Err(Error::Limit("frame work")));
            }
        }
    }
}
