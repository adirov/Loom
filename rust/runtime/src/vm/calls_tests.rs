use super::{calls::TEXT_BYTES, *};
use crate::{
    binary::StateSlot,
    document::{Instruction::*, Program},
    host::Hosts,
    model::{Node, NodeId, NodeTable, Property, PropertyValue, StringId, TableRange},
    session::{Event, Input, Session},
};

fn page() -> Document<'static> {
    let range = |start, count| TableRange { start, count };
    let mut instructions = vec![
        Apply(ExprId(1), 0),
        Push(Value::Int(0)),
        Binary(0),
        Apply(ExprId(2), 0),
        Push(Value::Int(0)),
        Binary(0),
        Slot(SlotId(0)),
    ];
    instructions.extend((0..128).map(|_| Unary(1)));
    Document {
        title: StringId(0),
        constants: crate::binary::Constants::from_strings(vec!["n"]),
        slots: vec![StateSlot {
            name: StringId(0),
            initial: Value::Int(7),
        }],
        functions: vec![],
        program: Program {
            instructions,
            expressions: vec![range(0, 3), range(3, 3), range(6, 129)],
            ..Default::default()
        },
        tree: NodeTable {
            nodes: vec![Node {
                kind: 1,
                locals: 0,
                properties: range(0, 2),
                children: range(0, 0),
            }],
            children: vec![],
            properties: [200, 201]
                .map(|key| Property {
                    key,
                    value: PropertyValue::Expression(ExprId(0)),
                })
                .to_vec(),
        },
        root: NodeId(0),
        handlers: vec![],
        sources: vec![],
        meta: None,
    }
}

#[test]
fn both_properties_follow_the_slot_read_by_a_nested_call() {
    let mut session = Session::open(page(), Trust::App).unwrap();
    for n in [8, 9] {
        session
            .step(&[Event::Set(SlotId(0), Input::Int(n))])
            .unwrap();
        assert_eq!(
            session
                .properties()
                .iter()
                .map(|p| p.value)
                .collect::<Vec<_>>(),
            [Value::Int(n); 2]
        );
    }
}

#[test]
fn repeated_calls_still_spend_the_work_and_arena_space_of_the_first_call() {
    let mut doc = page();
    doc.program.instructions.push(List(1));
    doc.program.expressions[2].count += 1;
    let mut budget = Budget::for_trust(Trust::App);
    let hosts = Hosts::resolve(&doc, &[]).unwrap();
    let mut m = Machine {
        document: &doc,
        arena: &mut Arena::default(),
        trust: Trust::App,
        hosts: &hosts,
        slots: &[Value::Int(7)],
        budget: &mut budget,
        reads: &mut vec![],
        stack: &mut vec![],
    };
    let mark = m.arena.mark();
    m.budget.expression = 260;
    let first = m.apply(ExprId(2), 0, 1).unwrap();
    assert_eq!(m.budget.expression, 130);
    assert_eq!(m.apply(ExprId(2), 0, 1).unwrap(), first);
    assert_eq!(m.budget.expression, 0);
    m.budget.expression = 129;
    assert_eq!(
        m.apply(ExprId(2), 0, 1),
        Err(Error::Limit("instruction limit"))
    );
    assert_eq!(m.arena.used_bytes(), 2 * size_of::<Value>());
    m.arena.rewind(mark);
    m.arena.list(&[Value::Int(11)]).unwrap();
    m.budget.expression = 130;
    let Value::List(items) = m.apply(ExprId(2), 0, 1).unwrap() else {
        panic!()
    };
    assert_eq!(m.values().list(items).unwrap(), [Value::Int(7)]);
    m.arena
        .charge(m.arena.limit() - m.arena.used_bytes() - size_of::<Value>() + 1)
        .unwrap();
    m.budget.expression = 130;
    assert_eq!(
        m.apply(ExprId(2), 0, 1),
        Err(Error::Limit("value arena"))
    );
}

#[test]
fn a_shallower_result_cannot_bypass_the_call_limit() {
    let doc = page();
    let hosts = Hosts::resolve(&doc, &[]).unwrap();
    let mut m = Machine {
        document: &doc,
        arena: &mut Arena::default(),
        trust: Trust::App,
        hosts: &hosts,
        slots: &[Value::Int(7)],
        budget: &mut Budget::for_trust(Trust::App),
        reads: &mut vec![],
        stack: &mut vec![],
    };
    m.budget.expression = 1000;
    assert_eq!(m.apply(ExprId(1), 0, CALL_DEPTH - 1), Ok(Value::Int(7)));
    m.reads.clear();
    assert_ne!(m.apply(ExprId(1), 0, CALL_DEPTH).unwrap(), Value::Int(7));
    assert!(m.reads.is_empty());
    assert_eq!(m.apply(ExprId(1), 0, 1), Ok(Value::Int(7)));
    assert_eq!(m.apply(ExprId(1), 0, CALL_DEPTH - 1), Ok(Value::Int(7)));
    assert_ne!(m.apply(ExprId(1), 0, CALL_DEPTH).unwrap(), Value::Int(7));
}

#[test]
fn a_translation_from_the_host_runs_for_each_property() {
    use crate::environment::{Answer, Environment, FactHost, Query};
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Host(AtomicUsize);
    impl FactHost for Host {
        fn resolve(&self, _: Values<'_>, _: &[Query<'_>]) -> Result<Vec<Answer<'_>>> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(vec![Answer::Value(Input::Text("7"))])
        }
    }

    let mut doc = page();
    doc.program.instructions[6] = Push(Value::String(StringId(0)));
    doc.program.instructions.insert(7, Call(13, 1));
    doc.program.expressions[2].count += 1;
    let host = Host(AtomicUsize::new(0));
    let env = Environment::default().with_fact_host(&[13], &host);
    Session::open_with_environment(doc, Trust::App, &[], &[], env).unwrap();
    assert_eq!(host.0.load(Ordering::Relaxed), 2);
}

#[test]
fn multi_argument_and_record_calls_cache_and_distinguish_arguments() {
    let range = |start, count| TableRange { start, count };
    let mut instructions = vec![Local(0), Local(1), Binary(0)];
    for _ in 0..20 {
        instructions.push(Push(Value::Int(0)));
        instructions.push(Binary(0));
    }
    instructions.push(Record(range(0, 1)));
    let doc = Document {
        title: StringId(0),
        constants: crate::binary::Constants::from_strings(vec!["sum"]),
        slots: vec![],
        functions: vec![],
        program: Program {
            instructions,
            expressions: vec![range(0, 44)],
            literal_keys: vec![StringId(0)],
            ..Default::default()
        },
        tree: NodeTable::default(),
        root: NodeId(0),
        handlers: vec![],
        sources: vec![],
        meta: None,
    };
    let hosts = Hosts::resolve(&doc, &[]).unwrap();
    let mut budget = Budget::for_trust(Trust::App);
    let mut arena = Arena::default();
    let mut reads = Vec::new();
    let mut stack = Vec::new();
    let mut m = Machine {
        document: &doc,
        arena: &mut arena,
        trust: Trust::App,
        hosts: &hosts,
        slots: &[],
        budget: &mut budget,
        reads: &mut reads,
        stack: &mut stack,
    };
    let mut call = |a: f64, b: f64, depth: usize| {
        m.budget.expression = 1000;
        m.stack.clear();
        m.stack.push(Value::Double(a));
        m.stack.push(Value::Double(b));
        m.apply(ExprId(0), 0, depth).unwrap()
    };
    let first = call(1.5, 2.5, 1);
    let second = call(1.5, 2.5, 4);
    assert_eq!(first, second);
    let third = call(2.0, 2.5, 4);
    assert_ne!(first, third);
    let Value::Record(id) = third else { panic!() };
    assert_eq!(
        m.values().lookup(Value::Record(id), "sum").unwrap(),
        Value::Double(4.5)
    );
}

fn costly(mut end: Vec<Instruction>) -> Document<'static> {
    let mut doc = page();
    doc.program.instructions.append(&mut end);
    let start = doc.program.expressions[2].start;
    let count = doc.program.instructions.len() as u32 - start;
    doc.program.expressions[2].count = count;
    doc.program.expressions.push(TableRange { start, count: 1 });
    doc
}

fn run<T>(doc: &Document<'_>, hosts: &Hosts<'_>, work: impl FnOnce(&mut Machine<'_, '_>) -> T) -> T {
    let mut budget = Budget::for_trust(Trust::App);
    budget.expression = 1 << 20;
    work(&mut Machine {
        document: doc,
        arena: &mut Arena::default(),
        trust: Trust::App,
        hosts,
        slots: &[Value::Int(7)],
        budget: &mut budget,
        reads: &mut vec![],
        stack: &mut vec![],
    })
}

fn list(m: &Machine<'_, '_>, value: Value) -> Vec<Value> {
    let Value::List(range) = value else { panic!() };
    m.values().list(range).unwrap().to_vec()
}

#[test]
fn a_result_outlives_the_properties_of_one_build() {
    let doc = costly(vec![List(1)]);
    run(&doc, &Hosts::resolve(&doc, &[]).unwrap(), |m| {
        let mark = m.arena.mark();
        m.arena.begin_build();
        let first = m.apply(ExprId(2), 0, 1).unwrap();
        for n in 11..14 {
            m.arena.rewind(mark);
            assert_eq!(m.arena.used_bytes(), 0);
            let other = m.arena.list(&[Value::Int(n)]).unwrap();
            assert_eq!(m.apply(ExprId(2), 0, 1).unwrap(), first);
            assert_eq!(list(m, first), [Value::Int(7)]);
            assert_eq!(list(m, other), [Value::Int(n)]);
        }
        m.arena.rewind(mark);
        m.arena.end_build();
        assert_eq!(m.arena.used_bytes(), size_of::<Value>());
        assert_ne!(m.apply(ExprId(2), 0, 1).unwrap(), first);
        m.arena.rewind(mark);
        assert_eq!(m.arena.used_bytes(), 0);
    });
}

#[test]
fn a_build_that_already_keeps_a_lot_keeps_no_more() {
    let doc = costly(vec![List(1)]);
    run(&doc, &Hosts::resolve(&doc, &[]).unwrap(), |m| {
        let mark = m.arena.mark();
        m.arena.begin_build();
        m.arena.charge(1 << 20).unwrap();
        for (n, kept) in [(1, true), (2, false), (1, true), (3, false)] {
            m.stack.push(Value::Int(n));
            let result = m.apply(ExprId(2), 0, 1).unwrap();
            m.arena.rewind(mark);
            let other = m.arena.list(&[Value::Int(n)]).unwrap();
            assert_eq!(other != result, kept, "{n}");
            let again = m.apply(ExprId(2), 0, 1).unwrap();
            assert_eq!(list(m, again), [Value::Int(7)]);
            m.stack.clear();
            m.arena.rewind(mark);
        }
    });
}

#[test]
fn arguments_made_in_the_same_place_are_told_apart() {
    let made = [vec![Local(0), List(2)], vec![Local(0), Push(Value::String(StringId(0))), Binary(5)]];
    for end in made {
        let doc = costly(end);
        run(&doc, &Hosts::resolve(&doc, &[]).unwrap(), |m| {
            let mark = m.arena.mark();
            m.arena.begin_build();
            for text in ["n", "m", "n"] {
                let argument = m.arena.push_text(text).unwrap();
                m.stack.push(argument);
                let result = m.apply(ExprId(2), 0, 1).unwrap();
                m.stack.clear();
                match result {
                    Value::Bool(same) => assert_eq!(same, text == "n"),
                    made => {
                        let Value::String(id) = list(m, made)[1] else { panic!() };
                        assert_eq!(m.values().string(id).unwrap(), text);
                    }
                }
                m.arena.rewind(mark);
            }
        });
    }
}

#[test]
fn a_result_cut_short_by_the_call_limit_is_not_kept() {
    for call in [vec![Apply(ExprId(3), 0), List(1)], vec![List(1), Each(0, ExprId(3), 0)]] {
        let doc = costly(call);
        run(&doc, &Hosts::resolve(&doc, &[]).unwrap(), |m| {
            m.arena.begin_build();
            let mut results = [CALL_DEPTH, CALL_DEPTH - 1, 1, CALL_DEPTH].map(|depth| {
                let result = m.apply(ExprId(2), 0, depth).unwrap();
                m.stack.clear();
                result
            });
            for result in &mut results {
                if let Value::List(range) = *result {
                    *result = m.values().list(range).unwrap()[0];
                }
            }
            assert_eq!(results, [Value::Null, Value::Int(7), Value::Int(7), Value::Null]);
        });
    }
}

#[test]
fn a_library_function_is_asked_once_in_a_build_and_again_after_it() {
    use crate::{
        environment::Environment,
        host::{Binding, Kind, PureHost},
    };
    use std::sync::atomic::{AtomicI64, Ordering};
    struct Clock(AtomicI64);
    impl PureHost for Clock {
        fn reply(&self, _: &str, _: Values<'_>, _: &[Value]) -> Result<Option<Input<'_>>> {
            Ok(Some(Input::Int(self.0.fetch_add(1, Ordering::Relaxed))))
        }
    }

    let mut doc = costly(vec![Host(0, 0)]);
    doc.functions = vec![StringId(0)];
    let start = doc.program.instructions.len() as u32;
    doc.program.instructions.extend([Apply(ExprId(2), 0), Push(Value::Int(0)), Binary(0)]);
    doc.program.expressions.push(TableRange { start, count: 3 });
    let binding = Binding {
        name: "n",
        kind: Kind::Pure,
        access: Trust::App,
        min_arguments: 0,
        max_arguments: 0,
        replies: &[],
    };
    let clock = Clock(AtomicI64::new(0));
    let mut hosts = Hosts::resolve(&doc, &[binding]).unwrap();
    hosts.environment = Some(Box::new(Environment::default().with_pure_host(&clock)));
    run(&doc, &hosts, |m| {
        let mut asks = |m: &mut Machine<'_, '_>| {
            [2, 2, 4, 4].map(|f| {
                m.stack.clear();
                m.apply(ExprId(f), 0, 1).unwrap()
            })
        };
        for build in 0..2 {
            m.arena.begin_build();
            assert_eq!(asks(m), [Value::Int(5 * build); 4]);
            m.arena.end_build();
            assert_eq!(asks(m), [1, 2, 3, 4].map(|n| Value::Int(5 * build + n)));
        }
    });
}

#[test]
fn a_handler_asks_the_library_again_after_a_build_that_panicked() {
    use crate::{
        document::{Action, ActionOp, Handler},
        environment::Environment,
        host::{Binding, Kind, PureHost},
        model::ActionId,
    };
    use std::sync::atomic::{AtomicI64, Ordering};
    struct Clock(AtomicI64);
    impl PureHost for Clock {
        fn reply(&self, _: &str, _: Values<'_>, _: &[Value]) -> Result<Option<Input<'_>>> {
            let time = self.0.fetch_add(1, Ordering::Relaxed);
            if time < 0 {
                std::panic::resume_unwind(Box::new(()));
            }
            Ok(Some(Input::Int(time)))
        }
    }

    let mut doc = costly(vec![Host(0, 0)]);
    doc.functions = vec![StringId(0)];
    doc.slots.extend([1, 2].map(|_| StateSlot { name: StringId(0), initial: Value::Null }));
    doc.tree.properties.iter_mut().for_each(|property| property.key = 276);
    doc.program.operations = [1, 2].map(|slot| ActionOp::Set(SlotId(slot), ExprId(1))).into();
    doc.program.actions = vec![Action { ops: TableRange { start: 0, count: 2 }, exclusive: false }];
    doc.handlers = vec![Handler { name: StringId(0), parameters: 0, action: ActionId(0) }];
    let binding = Binding {
        name: "n",
        kind: Kind::Pure,
        access: Trust::App,
        min_arguments: 0,
        max_arguments: 0,
        replies: &[],
    };
    let clock = Clock(AtomicI64::new(0));
    let env = Environment::default().with_pure_host(&clock);
    let mut page = Session::open_with_environment(doc, Trust::App, &[], &[binding], env).unwrap();
    clock.0.store(-1, Ordering::Relaxed);
    page.step(&[Event::Set(SlotId(0), Input::Int(8))]).unwrap_err();
    clock.0.store(5, Ordering::Relaxed);
    page.step(&[Event::Handler("n", &[])]).unwrap();
    assert_eq!(page.state()[1..], [Value::Int(5), Value::Int(6)]);
}

const STR: Instruction = Call(1, 1);

fn path(work: usize, mut end: Vec<Instruction>) -> Document<'static> {
    let mut doc = page();
    let start = doc.program.instructions.len() as u32;
    doc.program.instructions.push(Local(0));
    doc.program.instructions.extend((0..work).map(|_| Unary(1)));
    doc.program.instructions.append(&mut end);
    let middle = doc.program.instructions.len() as u32;
    doc.program.instructions.extend([Local(0), Apply(ExprId(3), 1), Push(Value::Int(5)), Apply(ExprId(3), 1)]);
    let range = |start, end| TableRange { start, count: end - start };
    doc.program.expressions.extend([
        range(start, middle),
        range(middle, middle + 2),
        range(middle + 2, middle + 4),
    ]);
    doc
}

fn text(m: &mut Machine<'_, '_>, arg: Value) -> String {
    let Value::String(id) = m.eval_slow(ExprId(4), &[arg]).unwrap() else { panic!() };
    m.values().string(id).unwrap().into()
}

fn mark_kept(calls: &mut Calls) -> usize {
    calls.texts.kept.values_mut().for_each(|kept| kept.text = "!".into());
    calls.texts.kept.len()
}

#[test]
fn the_text_of_a_costly_function_of_numbers_outlives_the_build() {
    let doc = path(8_192, vec![STR]);
    run(&doc, &Hosts::resolve(&doc, &[]).unwrap(), |m| {
        let mark = m.arena.mark();
        let mut spent = vec![];
        for (kept, shown) in [(0, "7"), (1, "7"), (1, "!")] {
            m.arena.begin_build();
            assert_eq!(text(m, Value::Int(7)), shown);
            assert!(m.stack.is_empty() && m.reads.is_empty());
            spent.push((4_000_000 - m.budget.expression, m.arena.used_bytes()));
            m.arena.rewind(mark);
            m.arena.end_build();
            m.arena.rewind(mark);
            m.budget.calls.clear();
            assert_eq!(mark_kept(&mut m.budget.calls), kept);
        }
        assert_eq!(spent, [spent[0]; 3]);
        assert_eq!(text(m, Value::Double(7.0)), "7");
        assert_eq!(text(m, Value::Int(8)), "8");
        for short in [1, 2] {
            m.budget.expression = spent[0].0 - short;
            m.stack.clear();
            let call = m.budget.calls.texts.find(ExprId(4)).unwrap();
            assert_eq!(m.costly_call(call, &[Value::Int(7)]), Err(Error::Limit("instruction limit")));
        }
    });
}

#[test]
fn a_costly_text_takes_the_steps_of_a_call_without_the_memory() {
    let framed = || {
        let mut doc = path(8_192, vec![Local(1), Concat(2)]);
        let start = doc.program.expressions[3].start as usize;
        for (i, instruction) in [Frame(2), Push(Value::Int(1)), Store(1), Local(0)].into_iter().enumerate() {
            doc.program.instructions[start + i] = instruction;
        }
        doc
    };
    for doc in [path(8_192, vec![STR]), framed()] {
        run(&doc, &Hosts::resolve(&doc, &[]).unwrap(), |m| {
            let mut steps = |known: bool| {
                if !known {
                    m.budget.calls = Default::default();
                }
                text(m, Value::Int(7));
                4_000_000 - m.budget.expression
            };
            let plain = steps(false);
            assert_eq!([steps(true), steps(true)], [plain; 2]);
            assert_eq!(mark_kept(&mut m.budget.calls), 1);
            let call = m.budget.calls.texts.find(ExprId(4)).unwrap();
            for (arg, steps, enough) in [(7, plain, true), (7, plain - 1, false), (9, plain, true), (9, plain - 1, false)] {
                m.budget.expression = steps;
                m.stack.clear();
                assert_eq!(m.costly_call(call, &[Value::Int(arg)]).is_ok(), enough, "{arg} {steps}");
            }
        });
    }
}

#[test]
fn a_costly_function_is_looked_for_once() {
    let mut doc = path(8_192, vec![STR]);
    doc.program.expressions.truncate(4);
    let start = doc.program.instructions.len() as u32;
    doc.program.instructions.extend([Local(0), JumpIfFalse(4), Push(Value::Null), Jump(6), Push(Value::Int(7)), Apply(ExprId(3), 1)]);
    doc.program.expressions.push(TableRange { start, count: 6 });
    run(&doc, &Hosts::resolve(&doc, &[]).unwrap(), |m| {
        for _ in 0..3 {
            assert_eq!(text(m, Value::Bool(false)), "7");
        }
        assert_eq!(m.budget.calls.texts.searched, [ExprId(3)]);
    });
}

#[test]
fn a_costly_text_that_was_translated_is_not_kept() {
    use crate::environment::Environment;
    let translated = || vec![Push(Value::String(StringId(0))), Call(13, 1)];
    let mut nested = path(8_192, vec![Apply(ExprId(6), 0), Concat(1)]);
    let start = nested.program.instructions.len() as u32;
    nested.program.instructions.push(Push(Value::Int(0)));
    nested.program.instructions.extend((0..200).map(|_| Unary(1)));
    nested.program.instructions.push(JumpIfFalse(202));
    nested.program.instructions.extend(translated());
    nested.program.expressions.push(TableRange { start, count: 204 });
    for doc in [path(8_192, translated()), nested] {
        let mut hosts = Hosts::resolve(&doc, &[]).unwrap();
        hosts.environment = Some(Box::new(Environment::new(&[("n", "word")], &[]).unwrap()));
        run(&doc, &hosts, |m| {
            for _ in 0..3 {
                assert_eq!(text(m, Value::Int(7)), "word");
            }
            assert_eq!(mark_kept(&mut m.budget.calls), 0);
        });
    }
}

#[test]
fn a_refused_environment_leaves_no_kept_text() {
    use crate::{
        environment::Environment,
        host::{Binding, Kind, PureHost},
    };
    struct Library(bool);
    impl PureHost for Library {
        fn reply(&self, _: &str, _: Values<'_>, _: &[Value]) -> Result<Option<Input<'_>>> {
            if self.0 { Ok(Some(Input::Int(1))) } else { Err(Error::Limit("value arena")) }
        }
    }
    let mut doc = path(8_192, vec![STR]);
    doc.functions = vec![StringId(0)];
    let start = doc.program.instructions.len() as u32;
    doc.program.instructions.push(Host(0, 0));
    doc.program.expressions.push(TableRange { start, count: 1 });
    doc.tree.nodes[0].properties.count = 3;
    doc.tree.properties = [(200, 5), (201, 5), (202, 6)]
        .map(|(key, expr)| Property { key, value: PropertyValue::Expression(ExprId(expr)) })
        .to_vec();
    let binding = Binding {
        name: "n",
        kind: Kind::Pure,
        access: Trust::App,
        min_arguments: 0,
        max_arguments: 0,
        replies: &[],
    };
    let env = |library| Environment::default().with_pure_host(library);
    let mut page = Session::open_with_environment(doc, Trust::App, &[], &[binding], env(&Library(true))).unwrap();
    assert_eq!(mark_kept(page.calls()), 1);
    page.refresh_environment(env(&Library(false))).unwrap_err();
    assert_eq!(mark_kept(page.calls()), 0);
}

#[test]
fn a_text_that_is_cheap_or_reads_more_than_numbers_is_not_kept() {
    for (doc, arg) in [
        (path(4_096, vec![STR]), Value::Int(7)),
        (path(8_192, vec![STR]), Value::String(StringId(0))),
        (path(8_192, vec![Slot(SlotId(0)), Binary(0), STR]), Value::Int(7)),
        (path(8_192, vec![List(1)]), Value::Int(7)),
    ] {
        run(&doc, &Hosts::resolve(&doc, &[]).unwrap(), |m| {
            for _ in 0..3 {
                m.eval_slow(ExprId(4), &[arg]).unwrap();
            }
            assert_eq!(mark_kept(&mut m.budget.calls), 0);
        });
    }
}

#[test]
fn a_costly_text_in_one_branch_of_a_condition_leaves_the_other_alone() {
    let mut doc = path(8_192, vec![STR]);
    let mut add = |code: Vec<Instruction>| {
        let count = code.len() as u32;
        let start = doc.program.instructions.len() as u32;
        doc.program.instructions.extend(code);
        doc.program.expressions.push(TableRange { start, count });
    };
    add(vec![Local(0), JumpIfFalse(4), Push(Value::Null), Jump(6), Push(Value::Int(7)), Apply(ExprId(3), 1)]);
    add(vec![Local(0), JumpIfFalse(4), Push(Value::Int(8)), Jump(5), Push(Value::Int(7)), Apply(ExprId(3), 1)]);
    run(&doc, &Hosts::resolve(&doc, &[]).unwrap(), |m| {
        for _ in 0..3 {
            for (expr, no, yes) in [(6, Some("7"), None), (7, Some("7"), Some("8"))] {
                for (arg, shown) in [(false, no), (true, yes)] {
                    let value = m.eval_slow(ExprId(expr), &[Value::Bool(arg)]).unwrap();
                    let text = match value {
                        Value::String(id) => Some(m.values().string(id).unwrap()),
                        _ => None,
                    };
                    assert_eq!(text, shown, "{expr} {arg}");
                }
            }
        }
        assert_eq!(m.budget.calls.texts.kept.len(), 2);
    });
}

#[test]
fn kept_texts_have_a_limit() {
    let doc = path(8_192, vec![STR]);
    run(&doc, &Hosts::resolve(&doc, &[]).unwrap(), |m| {
        let mark = m.arena.mark();
        let mut most = 0;
        for n in 0..1_100 {
            assert_eq!(text(m, Value::Int(n)), n.to_string());
            m.arena.rewind(mark);
            let texts = &m.budget.calls.texts;
            assert!(texts.bytes <= TEXT_BYTES);
            assert_eq!(texts.bytes, texts.kept.values().map(|kept| kept.text.len() + 256).sum::<usize>());
            assert!(texts.kept.len() == n as usize || most > 900);
            most = most.max(texts.kept.len());
        }
    });
}

#[test]
fn a_page_shows_a_kept_text_until_its_environment_changes() {
    let mut doc = path(8_192, vec![STR]);
    doc.tree.properties[1].value = PropertyValue::Expression(ExprId(5));
    let mut page = Session::open(doc, Trust::App).unwrap();
    let shown = |page: &Session<'_>| {
        let Some(Value::String(id)) = page.properties().iter().find(|p| p.key == 201).map(|p| p.value) else {
            panic!()
        };
        page.values().string(id).unwrap().to_owned()
    };
    for kept in [0, 1] {
        assert_eq!(shown(&page), "5");
        assert_eq!(mark_kept(page.calls()), kept);
        page.step(&[Event::Refresh]).unwrap();
    }
    assert_eq!(shown(&page), "!");
    page.refresh_environment(Default::default()).unwrap();
    assert_eq!(shown(&page), "5");
}

#[test]
fn rows_that_come_into_view_again_show_the_kept_texts() {
    const PAGE: &str = "4c4f4f4d04000400054d302030200120014c00000004070005010200090f010f000101000502090c0206000b0005030201090101060000050206000201000304060209010106000102010402000003880e06000e000100030300020001030b00033c001000022700062803000302030403060308030a030c030e03100312031403160318031a031c031e03200322032403260328032a032c032e03300332033403360338033a033c033e03400342034403460348034a034c034e28010201000d00010100030001010200000700";
    let digits = (0..PAGE.len()).step_by(2);
    let bytes: Vec<_> = digits.map(|i| u8::from_str_radix(&PAGE[i..i + 2], 16).unwrap()).collect();
    let mut page = Session::open(crate::document::decode(&bytes, crate::binary::DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let list = page.instances().iter().map(|i| i.identity).find(|&id| page.lazy_rows(id).is_some()).unwrap();
    let mut shown = |rows: std::ops::Range<u32>| {
        page.step(&[Event::Rows(list, rows)]).unwrap();
        let count = page.properties().iter().filter(|p| match p.value {
            Value::String(id) => page.values().string(id).unwrap() == "!",
            _ => false,
        });
        (count.count(), mark_kept(page.calls()))
    };
    assert_eq!(shown(0..4), (0, 3));
    assert_eq!(shown(10..14), (0, 7));
    assert_eq!(shown(0..4), (3, 8));
    assert_eq!(shown(10..14), (4, 8));
}
