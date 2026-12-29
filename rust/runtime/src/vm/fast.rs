use crate::document::{Document, Instruction};
use crate::host::Hosts;
use crate::model::{SlotId, StringId, Value};
use crate::values::{Arena, Error, Result, Values};
use crate::vm::{Budget, numbers};

#[derive(Clone, Copy, Debug)]
pub(crate) enum ExprPlan {
    General,
    Const(Value),
    Slot(SlotId),
    Local(u8),
    LocalField(u8, StringId),
    LocalField2(u8, StringId, StringId),
    LocalFieldNot(u8, StringId),
    LocalCmpConst(u8, u8, Value),
    LocalFieldCmpConst(u8, StringId, u8, Value),
    LocalFieldTernaryConst {
        local: u8,
        field: StringId,
        yes: Value,
        no: Value,
    },
    LocalFieldAndField {
        local: u8,
        first: StringId,
        neg_first: bool,
        second: StringId,
    },
    LocalFieldCountGtZero(u8, StringId),
    LocalFieldIndexConst(u8, StringId, usize),
    LocalFieldTernary2 {
        local: u8,
        first: StringId,
        cmp: Value,
        yes1: Value,
        second: StringId,
        yes2: Value,
        no: Value,
    },
}

impl ExprPlan {
    pub(crate) fn classify(code: &[Instruction]) -> Self {
        use Instruction::*;
        match code {
            [Push(v)] => Self::Const(*v),
            [Slot(id)] => Self::Slot(*id),
            [Local(i)] => Self::Local(*i),
            [Local(i), Field(f)] => Self::LocalField(*i, *f),
            [Local(i), Field(f1), Field(f2)] => Self::LocalField2(*i, *f1, *f2),
            [Local(i), Field(f), Unary(0)] => Self::LocalFieldNot(*i, *f),
            [Local(i), Push(rhs), Binary(op)] if *op <= 10 => Self::LocalCmpConst(*i, *op, *rhs),
            [Local(i), Field(f), Push(rhs), Binary(op)] if (5..=10).contains(op) => {
                Self::LocalFieldCmpConst(*i, *f, *op, *rhs)
            }
            [Local(i), Field(f), JumpIfFalse(5), Push(yes), Jump(6), Push(no)] => {
                Self::LocalFieldTernaryConst {
                    local: *i,
                    field: *f,
                    yes: *yes,
                    no: *no,
                }
            }
            [Local(i), Field(f1), Unary(0), Local(j), Field(f2), Binary(11)] if i == j => {
                Self::LocalFieldAndField {
                    local: *i,
                    first: *f1,
                    neg_first: true,
                    second: *f2,
                }
            }
            [Local(i), Field(f1), Local(j), Field(f2), Binary(11)] if i == j => {
                Self::LocalFieldAndField {
                    local: *i,
                    first: *f1,
                    neg_first: false,
                    second: *f2,
                }
            }
            [Local(i), Field(f), Call(0, 1), Push(Value::Int(0)), Binary(9)] => {
                Self::LocalFieldCountGtZero(*i, *f)
            }
            [Local(i), Field(f), Push(Value::Int(idx)), Index] if *idx >= 0 => {
                Self::LocalFieldIndexConst(*i, *f, *idx as usize)
            }
            [
                Local(i),
                Field(f1),
                Push(cmp),
                Binary(5),
                JumpIfFalse(7),
                Push(yes1),
                Jump(13),
                Local(j),
                Field(f2),
                JumpIfFalse(12),
                Push(yes2),
                Jump(13),
                Push(no),
            ] if i == j => Self::LocalFieldTernary2 {
                local: *i,
                first: *f1,
                cmp: *cmp,
                yes1: *yes1,
                second: *f2,
                yes2: *yes2,
                no: *no,
            },
            _ => Self::General,
        }
    }
}

#[inline(always)]
fn truth_fast(v: Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(b),
        Value::Null => Some(false),
        Value::Int(n) => Some(n != 0),
        _ => None,
    }
}

#[inline(always)]
fn eq_fast(
    values: Values<'_>,
    a: Value,
    b: Value,
    extra: &mut usize,
) -> Result<Option<bool>> {
    match (a, b) {
        (Value::Null, Value::Null) => Ok(Some(true)),
        (Value::Null, _) | (_, Value::Null) => {
            *extra = value_cost_fast(values, a)? + value_cost_fast(values, b)?;
            Ok(Some(false))
        }
        (Value::Bool(x), Value::Bool(y)) => Ok(Some(x == y)),
        (Value::Int(x), Value::Int(y)) => Ok(Some(x == y)),
        (Value::Double(x), Value::Double(y)) => Ok(Some(x == y)),
        (Value::String(x), Value::String(y)) => {
            if x == y {
                let len = values.string(x)?.len();
                *extra = (len >> 5) + (len >> 5);
                return Ok(Some(true));
            }
            let xs = values.string(x)?;
            let ys = values.string(y)?;
            *extra = (xs.len() >> 5) + (ys.len() >> 5);
            if xs == ys {
                return Ok(Some(true));
            }
            if xs.is_empty() || ys.is_empty() || (xs.is_ascii() && ys.is_ascii()) {
                return Ok(Some(false));
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

#[inline(always)]
fn value_cost_fast(values: Values<'_>, v: Value) -> Result<usize> {
    Ok(match v {
        Value::List(items) => (items.count as usize) >> 4,
        Value::Record(id) => values.record(id)?.0.len() >> 4,
        Value::String(id) => values.string(id)?.len() >> 5,
        Value::Spans(id) => {
            let spans = values.spans(id)?;
            if spans.plain {
                usize::from(!values.string(spans.text)?.is_empty()) >> 4
            } else {
                spans.runs.len() >> 4
            }
        }
        _ => 0,
    })
}

#[inline(always)]
fn compare_fast(
    values: Values<'_>,
    op: u8,
    lhs: Value,
    rhs: Value,
    extra: &mut usize,
) -> Result<Option<Value>> {
    if let Some(value) = numbers(op, lhs, rhs) {
        return Ok(Some(value));
    }
    match op {
        5 | 6 => {
            let Some(eq) = eq_fast(values, lhs, rhs, extra)? else {
                return Ok(None);
            };
            Ok(Some(Value::Bool(if op == 5 { eq } else { !eq })))
        }
        _ => Ok(None),
    }
}

#[inline(always)]
fn charge<const IN_EXPR: bool>(budget: &mut Budget, n: usize) -> Result<()> {
    if IN_EXPR {
        budget.instruction(n)
    } else {
        budget.charge_fast(n)
    }
}

#[inline(always)]
pub(crate) fn try_eval<const IN_EXPR: bool>(
    doc: &Document<'_>,
    arena: &mut Arena,
    hosts: &Hosts<'_>,
    slots: &[Value],
    locals: &[Value],
    budget: &mut Budget,
    reads: &mut Vec<SlotId>,
    plan: ExprPlan,
) -> Result<Option<Value>> {
    match plan {
        ExprPlan::General => Ok(None),
        ExprPlan::Const(v) => {
            charge::<IN_EXPR>(budget, 1)?;
            Ok(Some(v))
        }
        ExprPlan::Slot(id) => {
            charge::<IN_EXPR>(budget, 1)?;
            reads.push(id);
            let value = *slots.get(id.0 as usize).ok_or(Error::InvalidReference)?;
            Ok(Some(value))
        }
        ExprPlan::Local(i) => {
            charge::<IN_EXPR>(budget, 1)?;
            Ok(Some(locals.get(i as usize).copied().unwrap_or(Value::Null)))
        }
        ExprPlan::LocalField(i, field) => {
            let Some(&Value::Record(rec_id)) = locals.get(i as usize) else {
                return Ok(None);
            };
            charge::<IN_EXPR>(budget, 2)?;
            let value = arena.lookup_record_field(&doc.constants, rec_id, field)?;
            Ok(Some(value))
        }
        ExprPlan::LocalField2(i, f1, f2) => {
            let Some(&Value::Record(r1)) = locals.get(i as usize) else {
                return Ok(None);
            };
            let v1 = arena.lookup_record_field(&doc.constants, r1, f1)?;
            let Value::Record(r2) = v1 else {
                return Ok(None);
            };
            charge::<IN_EXPR>(budget, 3)?;
            let value = arena.lookup_record_field(&doc.constants, r2, f2)?;
            Ok(Some(value))
        }
        ExprPlan::LocalFieldNot(i, field) => {
            let Some(&Value::Record(rec_id)) = locals.get(i as usize) else {
                return Ok(None);
            };
            let v = arena.lookup_record_field(&doc.constants, rec_id, field)?;
            let Some(truth) = truth_fast(v) else {
                return Ok(None);
            };
            charge::<IN_EXPR>(budget, 3)?;
            Ok(Some(Value::Bool(!truth)))
        }
        ExprPlan::LocalCmpConst(i, op, rhs) => {
            let lhs = locals.get(i as usize).copied().unwrap_or(Value::Null);
            let values = Values {
                constants: &doc.constants,
                arena,
            };
            let mut extra = 0;
            let Some(result) = compare_fast(values, op, lhs, rhs, &mut extra)? else {
                return Ok(None);
            };
            charge::<IN_EXPR>(budget, 3 + extra)?;
            Ok(Some(result))
        }
        ExprPlan::LocalFieldCmpConst(i, field, op, rhs) => {
            let Some(&Value::Record(rec_id)) = locals.get(i as usize) else {
                return Ok(None);
            };
            let lhs = arena.lookup_record_field(&doc.constants, rec_id, field)?;
            let values = Values {
                constants: &doc.constants,
                arena,
            };
            let mut extra = 0;
            let Some(result) = compare_fast(values, op, lhs, rhs, &mut extra)? else {
                return Ok(None);
            };
            charge::<IN_EXPR>(budget, 4 + extra)?;
            Ok(Some(result))
        }
        ExprPlan::LocalFieldTernaryConst {
            local,
            field,
            yes,
            no,
        } => {
            let Some(&Value::Record(rec_id)) = locals.get(local as usize) else {
                return Ok(None);
            };
            let v = arena.lookup_record_field(&doc.constants, rec_id, field)?;
            let Some(truth) = truth_fast(v) else {
                return Ok(None);
            };
            charge::<IN_EXPR>(budget, if truth { 5 } else { 4 })?;
            Ok(Some(if truth { yes } else { no }))
        }
        ExprPlan::LocalFieldAndField {
            local,
            first,
            neg_first,
            second,
        } => {
            let Some(&Value::Record(rec_id)) = locals.get(local as usize) else {
                return Ok(None);
            };
            let v1 = arena.lookup_record_field(&doc.constants, rec_id, first)?;
            let Some(t1) = truth_fast(v1) else {
                return Ok(None);
            };
            let v2 = arena.lookup_record_field(&doc.constants, rec_id, second)?;
            let a = if neg_first { Value::Bool(!t1) } else { v1 };
            let cond = if neg_first { !t1 } else { t1 };
            let steps = if neg_first { 6 } else { 5 };
            charge::<IN_EXPR>(budget, steps)?;
            Ok(Some(if !cond { a } else { v2 }))
        }
        ExprPlan::LocalFieldCountGtZero(i, field) => {
            if hosts.environment.as_ref().is_some_and(|env| env.handles(0)) {
                return Ok(None);
            }
            let Some(&Value::Record(rec_id)) = locals.get(i as usize) else {
                return Ok(None);
            };
            let v = arena.lookup_record_field(&doc.constants, rec_id, field)?;
            let Value::List(range) = v else {
                return Ok(None);
            };
            let values = Values {
                constants: &doc.constants,
                arena,
            };
            let items = values.list(range)?;
            charge::<IN_EXPR>(budget, 5)?;
            Ok(Some(Value::Bool(!items.is_empty())))
        }
        ExprPlan::LocalFieldIndexConst(i, field, idx) => {
            let Some(&Value::Record(rec_id)) = locals.get(i as usize) else {
                return Ok(None);
            };
            let v = arena.lookup_record_field(&doc.constants, rec_id, field)?;
            let Value::List(range) = v else {
                return Ok(None);
            };
            let values = Values {
                constants: &doc.constants,
                arena,
            };
            let items = values.list(range)?;
            charge::<IN_EXPR>(budget, 4)?;
            Ok(Some(items.get(idx).copied().unwrap_or(Value::Null)))
        }
        ExprPlan::LocalFieldTernary2 {
            local,
            first,
            cmp,
            yes1,
            second,
            yes2,
            no,
        } => {
            let Some(&Value::Record(rec_id)) = locals.get(local as usize) else {
                return Ok(None);
            };
            let lhs = arena.lookup_record_field(&doc.constants, rec_id, first)?;
            let values = Values {
                constants: &doc.constants,
                arena,
            };
            let mut extra = 0;
            let Some(eq) = eq_fast(values, lhs, cmp, &mut extra)? else {
                return Ok(None);
            };
            if eq {
                charge::<IN_EXPR>(budget, 7 + extra)?;
                return Ok(Some(yes1));
            }
            let v2 = arena.lookup_record_field(&doc.constants, rec_id, second)?;
            let Some(t2) = truth_fast(v2) else {
                return Ok(None);
            };
            charge::<IN_EXPR>(budget, (if t2 { 10 } else { 9 }) + extra)?;
            Ok(Some(if t2 { yes2 } else { no }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::Constants;
    use crate::document::Program;
    use crate::model::{ExprId, NodeId, NodeTable, TableRange, Trust};
    use crate::vm::Machine;

    fn add_expr(program: &mut Program, instrs: Vec<Instruction>) -> ExprId {
        let start = program.instructions.len() as u32;
        let count = instrs.len() as u32;
        program.instructions.extend(instrs);
        let id = ExprId(program.expressions.len() as u32);
        program.expressions.push(TableRange { start, count });
        id
    }

    fn make_doc(strings: &'static [&'static str], program: Program) -> Document<'static> {
        let constants = Constants::from_strings(strings.to_vec());
        Document {
            title: StringId(0),
            constants,
            slots: vec![],
            functions: vec![],
            program,
            tree: NodeTable::default(),
            root: NodeId(0),
            handlers: vec![],
            sources: vec![],
            meta: None,
        }
    }

    #[test]
    fn fast_plans_match_bytecode_and_budget() {
        use Instruction::*;
        let strings: &'static [&'static str] = &[
            "a", "b", "c", "kind", "out", "items", "sticker", "clear", "accent", "card", "empty",
            "", "nested", "x",
        ];
        let sid = |name: &str| {
            StringId(strings.iter().position(|&s| s == name).unwrap() as u32)
        };
        let mut program = Program::default();
        let e_const = add_expr(&mut program, vec![Push(Value::Int(42))]);
        let e_slot = add_expr(&mut program, vec![Slot(SlotId(0))]);
        let e_local = add_expr(&mut program, vec![Local(1)]);
        let e_field = add_expr(&mut program, vec![Local(0), Field(sid("a"))]);
        let e_field2 = add_expr(
            &mut program,
            vec![Local(0), Field(sid("nested")), Field(sid("x"))],
        );
        let e_not = add_expr(&mut program, vec![Local(0), Field(sid("out")), Unary(0)]);
        let e_cmp_local = add_expr(&mut program, vec![Local(1), Push(Value::Int(7)), Binary(5)]);
        let e_cmp_field_str = add_expr(
            &mut program,
            vec![
                Local(0),
                Field(sid("kind")),
                Push(Value::String(sid("sticker"))),
                Binary(5),
            ],
        );
        let e_cmp_field_null = add_expr(
            &mut program,
            vec![Local(0), Field(sid("b")), Push(Value::Null), Binary(6)],
        );
        let e_cmp_field_gt = add_expr(
            &mut program,
            vec![Local(0), Field(sid("a")), Push(Value::Int(5)), Binary(9)],
        );
        let e_ternary = add_expr(
            &mut program,
            vec![
                Local(0),
                Field(sid("out")),
                JumpIfFalse(5),
                Push(Value::String(sid("accent"))),
                Jump(6),
                Push(Value::String(sid("card"))),
            ],
        );
        let e_and_neg = add_expr(
            &mut program,
            vec![
                Local(0),
                Field(sid("out")),
                Unary(0),
                Local(0),
                Field(sid("c")),
                Binary(11),
            ],
        );
        let e_count_gt = add_expr(
            &mut program,
            vec![
                Local(0),
                Field(sid("items")),
                Call(0, 1),
                Push(Value::Int(0)),
                Binary(9),
            ],
        );
        let e_idx = add_expr(
            &mut program,
            vec![Local(0), Field(sid("items")), Push(Value::Int(1)), Index],
        );
        let e_ternary2 = add_expr(
            &mut program,
            vec![
                Local(0),
                Field(sid("kind")),
                Push(Value::String(sid("sticker"))),
                Binary(5),
                JumpIfFalse(7),
                Push(Value::String(sid("clear"))),
                Jump(13),
                Local(0),
                Field(sid("out")),
                JumpIfFalse(12),
                Push(Value::String(sid("accent"))),
                Jump(13),
                Push(Value::String(sid("card"))),
            ],
        );
        let doc = make_doc(&strings, program);
        let hosts = Hosts::resolve(&doc, &[]).unwrap();
        let mut arena = Arena::default();
        let nested = arena
            .record(&doc.constants, &[sid("x")], &[Value::Int(99)])
            .unwrap();
        let list = arena
            .list(&[Value::Int(10), Value::Int(20), Value::Int(30)])
            .unwrap();
        let rec = arena
            .record(
                &doc.constants,
                &[
                    sid("a"),
                    sid("b"),
                    sid("c"),
                    sid("items"),
                    sid("kind"),
                    sid("nested"),
                    sid("out"),
                ],
                &[
                    Value::Int(12),
                    Value::Null,
                    Value::Bool(true),
                    list,
                    Value::String(sid("sticker")),
                    nested,
                    Value::Bool(false),
                ],
            )
            .unwrap();
        let rec2 = arena
            .record(
                &doc.constants,
                &[sid("kind"), sid("out")],
                &[Value::String(sid("empty")), Value::Bool(true)],
            )
            .unwrap();
        let slots = [Value::Int(123)];
        let all = [
            e_const,
            e_slot,
            e_local,
            e_field,
            e_field2,
            e_not,
            e_cmp_local,
            e_cmp_field_str,
            e_cmp_field_null,
            e_cmp_field_gt,
            e_ternary,
            e_and_neg,
            e_count_gt,
            e_idx,
            e_ternary2,
        ];
        for expr in all {
            assert!(!matches!(doc.program.expr_plan(expr), Some(ExprPlan::General)));
            for &local0 in &[rec, rec2, Value::Null] {
                let locals = [local0, Value::Int(7)];
                let mut fast_budget = Budget::frame();
                let mut slow_budget = Budget::frame();
                let mut fast_reads = Vec::new();
                let mut slow_reads = Vec::new();
                let mut fast_stack = Vec::new();
                let mut slow_stack = Vec::new();
                let fast_val = Machine {
                    document: &doc,
                    arena: &mut arena,
                    trust: Trust::Untrusted,
                    hosts: &hosts,
                    slots: &slots,
                    budget: &mut fast_budget,
                    reads: &mut fast_reads,
                    stack: &mut fast_stack,
                }
                .eval(expr, &locals)
                .unwrap();
                let slow_val = Machine {
                    document: &doc,
                    arena: &mut arena,
                    trust: Trust::Untrusted,
                    hosts: &hosts,
                    slots: &slots,
                    budget: &mut slow_budget,
                    reads: &mut slow_reads,
                    stack: &mut slow_stack,
                }
                .eval_slow(expr, &locals)
                .unwrap();
                assert_eq!(fast_val, slow_val, "expr {expr:?}");
                assert_eq!(fast_reads, slow_reads, "reads {expr:?}");
                assert_eq!(fast_budget.left(), slow_budget.left(), "budget {expr:?}");
            }
        }
    }

    #[test]
    fn ternary_two_charges_long_string_comparison_on_true_branch() {
        use Instruction::*;
        let strings: &'static [&'static str] = &[
            "kind",
            "out",
            "a string long enough to charge comparison work beyond the base cost",
            "a different long string that takes work to compare against the first",
            "accent",
            "card",
        ];
        let sid = |name: &str| StringId(strings.iter().position(|&s| s == name).unwrap() as u32);
        let mut program = Program::default();
        let expression = add_expr(
            &mut program,
            vec![
                Local(0),
                Field(sid("kind")),
                Push(Value::String(sid("a string long enough to charge comparison work beyond the base cost"))),
                Binary(5),
                JumpIfFalse(7),
                Push(Value::String(sid("accent"))),
                Jump(13),
                Local(0),
                Field(sid("out")),
                JumpIfFalse(12),
                Push(Value::String(sid("accent"))),
                Jump(13),
                Push(Value::String(sid("card"))),
            ],
        );
        let doc = make_doc(&strings, program);
        assert!(matches!(doc.program.expr_plan(expression), Some(ExprPlan::LocalFieldTernary2 { .. })));
        let hosts = Hosts::resolve(&doc, &[]).unwrap();
        let mut arena = Arena::default();
        let record = arena
            .record(
                &doc.constants,
                &[sid("kind"), sid("out")],
                &[
                    Value::String(sid("a different long string that takes work to compare against the first")),
                    Value::Bool(true),
                ],
            )
            .unwrap();
        let locals = [record];
        let mut fast_budget = Budget::frame();
        let mut slow_budget = Budget::frame();
        let mut fast_reads = Vec::new();
        let mut slow_reads = Vec::new();
        let mut fast_stack = Vec::new();
        let mut slow_stack = Vec::new();
        let fast = Machine {
            document: &doc,
            arena: &mut arena,
            trust: Trust::Untrusted,
            hosts: &hosts,
            slots: &[],
            budget: &mut fast_budget,
            reads: &mut fast_reads,
            stack: &mut fast_stack,
        }
        .eval(expression, &locals)
        .unwrap();
        let slow = Machine {
            document: &doc,
            arena: &mut arena,
            trust: Trust::Untrusted,
            hosts: &hosts,
            slots: &[],
            budget: &mut slow_budget,
            reads: &mut slow_reads,
            stack: &mut slow_stack,
        }
        .eval_slow(expression, &locals)
        .unwrap();
        assert_eq!(fast, slow);
        assert_eq!(fast_budget.left(), slow_budget.left());
    }

    #[test]
    fn zero_copy_outer_and_in_place_each_match_semantics() {
        use Instruction::*;
        let strings: &'static [&'static str] = &["v"];
        let mut program = Program::default();
        let body_fast = add_expr(&mut program, vec![Local(1), Field(StringId(0))]);
        let body_expr = add_expr(
            &mut program,
            vec![Local(0), Local(1), Field(StringId(0)), Binary(0), Local(2), Binary(0)],
        );
        let body_frame = add_expr(
            &mut program,
            vec![Frame(4), Local(1), Field(StringId(0)), Store(3), Local(3)],
        );
        let map_fast = add_expr(&mut program, vec![Local(1), Each(0, body_fast, 1)]);
        let sum_expr = add_expr(&mut program, vec![Local(1), Each(2, body_expr, 1)]);
        let map_frame = add_expr(&mut program, vec![Local(1), Each(0, body_frame, 1)]);
        let outer_frame = add_expr(
            &mut program,
            vec![Frame(3), Local(0), Push(Value::Int(5)), Binary(0), Store(2), Local(2)],
        );
        let doc = make_doc(&strings, program);
        let hosts = Hosts::resolve(&doc, &[]).unwrap();
        let mut arena = Arena::default();
        let mut recs = Vec::new();
        for i in 1..=5 {
            recs.push(
                arena
                    .record(&doc.constants, &[StringId(0)], &[Value::Int(i * 10)])
                    .unwrap(),
            );
        }
        let list = arena.list(&recs).unwrap();
        let locals = [Value::Int(3), list];
        let mut run = |expr| {
            let mut budget = Budget::for_trust(Trust::App);
            let mut reads = Vec::new();
            let mut stack = Vec::new();
            Machine {
                document: &doc,
                arena: &mut arena,
                trust: Trust::App,
                hosts: &hosts,
                slots: &[],
                budget: &mut budget,
                reads: &mut reads,
                stack: &mut stack,
            }
            .eval(expr, &locals)
            .unwrap()
        };
        let mapped = run(map_fast);
        let Value::List(r) = mapped else { panic!() };
        assert_eq!(run(sum_expr), Value::Int(175));
        let framed = run(map_frame);
        let Value::List(r2) = framed else { panic!() };
        assert_eq!(run(outer_frame), Value::Int(8));
        let vals = Values {
            constants: &doc.constants,
            arena: &arena,
        };
        assert_eq!(
            vals.list(r).unwrap(),
            &[
                Value::Int(10),
                Value::Int(20),
                Value::Int(30),
                Value::Int(40),
                Value::Int(50)
            ]
        );
        assert_eq!(vals.list(r2).unwrap(), vals.list(r).unwrap());
    }
}
