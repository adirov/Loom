use std::rc::Rc;

use crate::{BinaryOp, Builtin, EachOp, UnaryOp, Value};

pub const CALL_DEPTH_LIMIT: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Instr {
    Push(Value),
    Slot(i32),
    Local(i32),
    Field(Rc<str>),
    Index,
    Unary(UnaryOp),
    Binary(BinaryOp),
    Jump(i32),
    JumpIfFalse(i32),
    ShortCircuit(BinaryOp, i32),
    Call(Builtin, u8),
    Concat(u16),
    MakeList(u16),
    MakeRecord(Rc<[Rc<str>]>),
    Host(i32, u8),
    Apply(i32, u8),
    Each(EachOp, i32, u8),
    Frame(u8),
    Store(u8),
    LocalField(i32, Rc<str>),
    LocalIndex(i32, i32),
    Lifted(i32, i32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SlotField {
    pub slot: usize,
    pub name: Rc<str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expr {
    pub code: Vec<Instr>,
    deps: Vec<usize>,
    whole: Vec<usize>,
    fields: Vec<SlotField>,
    uses_locals: bool,
    calls: bool,
    refinable: bool,
}

fn insert(set: &mut Vec<usize>, slot: usize) {
    if let Err(at) = set.binary_search(&slot) {
        set.insert(at, slot);
    }
}

fn union(set: &mut Vec<usize>, other: &[usize]) {
    for &slot in other {
        insert(set, slot);
    }
}

impl Expr {
    pub fn new(code: Vec<Instr>) -> Expr {
        let mut deps = Vec::new();
        let mut whole = Vec::new();
        let mut fields: Vec<SlotField> = Vec::new();
        let mut uses_locals = false;
        let mut calls = false;
        for (n, i) in code.iter().enumerate() {
            match i {
                Instr::Slot(s) => {
                    let slot = *s as usize;
                    insert(&mut deps, slot);
                    if let Some(Instr::Field(name)) = code.get(n + 1) {
                        let field = SlotField { slot, name: name.clone() };
                        if !fields.contains(&field) {
                            fields.push(field);
                        }
                    } else {
                        insert(&mut whole, slot);
                    }
                }
                Instr::Local(_) | Instr::LocalField(..) | Instr::LocalIndex(..) | Instr::Lifted(..) => {
                    uses_locals = true
                }
                Instr::Apply(..) | Instr::Each(..) => calls = true,
                _ => {}
            }
        }
        let refinable = calls && !whole.is_empty() && code.iter().any(|i| matches!(i, Instr::Apply(..)));
        Expr { code, deps, whole, fields, uses_locals, calls, refinable }
    }

    pub fn refinable(&self) -> bool {
        self.refinable
    }

    pub fn deps(&self) -> &[usize] {
        &self.deps
    }

    pub fn whole_deps(&self) -> &[usize] {
        &self.whole
    }

    pub fn field_deps(&self) -> &[SlotField] {
        &self.fields
    }

    pub fn uses_locals(&self) -> bool {
        self.uses_locals
    }

    pub fn reads_lifted(&self) -> bool {
        self.code.iter().any(|i| matches!(i, Instr::Lifted(..)))
    }

    pub fn reads(&self, local: usize) -> bool {
        let local = local as i32;
        self.calls
            || self.code.iter().any(|i| match i {
                Instr::Local(l) | Instr::LocalField(l, _) => *l == local,
                Instr::LocalIndex(a, b) => *a == local || *b == local,
                Instr::Lifted(index, _) => local <= *index,
                _ => false,
            })
    }

    pub fn lowest_local(&self) -> usize {
        let mut low = usize::MAX;
        for i in &self.code {
            if let Instr::Local(l) | Instr::LocalField(l, _) | Instr::LocalIndex(l, _) = i {
                low = low.min(*l as usize);
            }
            if let Instr::Lifted(..) = i {
                low = 0;
            }
        }
        low
    }

    pub fn callees(&self) -> Vec<(usize, Option<usize>)> {
        let mut out = Vec::new();
        for i in &self.code {
            match i {
                Instr::Apply(f, _) => out.push((*f as usize, None)),
                Instr::Each(_, f, base) => out.push((*f as usize, Some(*base as usize))),
                _ => {}
            }
        }
        out
    }

    pub fn link(exprs: &mut [Expr]) {
        Self::link_passes(exprs, CALL_DEPTH_LIMIT + 1)
    }

    pub fn link_for_execution(exprs: &mut [Expr]) {
        Self::link_passes(exprs, CALL_DEPTH_LIMIT + crate::vm::TAIL_DEPTH_LIMIT)
    }

    fn link_passes(exprs: &mut [Expr], passes: usize) {
        let callers: Vec<usize> = (0..exprs.len()).filter(|&i| exprs[i].calls).collect();
        if callers.is_empty() {
            return;
        }
        let count = exprs.len();
        let edges: Vec<Vec<(usize, Option<usize>)>> =
            callers.iter().map(|&i| exprs[i].callees().into_iter().filter(|(f, _)| *f < count).collect()).collect();
        let mut low: Vec<Option<usize>> = vec![None; count];
        let lowest =
            |exprs: &[Expr], low: &[Option<usize>], i: usize| low[i].unwrap_or_else(|| exprs[i].lowest_local());
        for _ in 0..passes {
            let mut changed = false;
            for (n, &i) in callers.iter().enumerate() {
                let mut deps = exprs[i].deps.clone();
                let mut whole = exprs[i].whole.clone();
                let mut fields = exprs[i].fields.clone();
                let mut refinable = exprs[i].refinable;
                let mut l = lowest(exprs, &low, i);
                for &(f, base) in &edges[n] {
                    refinable |= exprs[f].refinable;
                    union(&mut deps, &exprs[f].deps);
                    union(&mut whole, &exprs[f].whole);
                    for field in &exprs[f].fields {
                        if !fields.contains(field) {
                            fields.push(field.clone());
                        }
                    }
                    let callee = lowest(exprs, &low, f);
                    if let Some(base) = base
                        && callee < base
                    {
                        l = l.min(callee);
                    }
                }
                if refinable != exprs[i].refinable
                    || deps != exprs[i].deps
                    || whole != exprs[i].whole
                    || fields.len() != exprs[i].fields.len()
                    || l != lowest(exprs, &low, i)
                {
                    exprs[i].refinable = refinable;
                    exprs[i].deps = deps;
                    exprs[i].whole = whole;
                    exprs[i].fields = fields;
                    low[i] = Some(l);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for &i in &callers {
            if lowest(exprs, &low, i) != usize::MAX {
                exprs[i].uses_locals = true;
            }
        }
    }
}
