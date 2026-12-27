use super::{Codegen, Result, Scope, views::declares_slot};
use crate::syntax::{ArgValue, Expr as Ast, Location, Modifier, View};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap, HashSet},
    rc::Rc,
};

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
struct Place(i32, u64);

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
struct Branch(Place, bool);

#[derive(Default)]
pub(super) struct Reads {
    params: RefCell<BTreeSet<String>>,
    ids: RefCell<BTreeSet<String>>,
    tracking_ids: Cell<bool>,
}

impl Reads {
    pub(super) fn note(&self, name: &str, parameter: bool) {
        if parameter {
            self.params.borrow_mut().insert(name.to_owned());
        }
        if self.tracking_ids.get() {
            self.ids.borrow_mut().insert(name.to_owned());
        }
    }
}

#[derive(Default)]
pub(super) struct Branches {
    pub(super) view_names: Cell<usize>,
    reads: HashMap<Branch, Option<Rc<Reads>>>,
    seen: HashSet<Place>,
    names: HashSet<(Branch, Vec<String>)>,
    active: Vec<Rc<Reads>>,
}

fn visit_children(e: &Ast, mut visit: impl FnMut(&Ast)) {
    match e {
        Ast::Literal(_) | Ast::Ident(..) | Ast::Binding(..) | Ast::EnumCase(_) => {}
        Ast::List(items) | Ast::Interpolation(items) | Ast::Call(_, items, _) => items.iter().for_each(visit),
        Ast::Record(fields) => fields.iter().for_each(|(_, v)| visit(v)),
        Ast::Await { args, timeout, .. } => {
            args.iter().for_each(&mut visit);
            if let Some(v) = timeout {
                visit(v);
            }
        }
        Ast::Lambda(_, v, _) | Ast::Field(v, _, _) | Ast::Unary(_, v) => visit(v),
        Ast::Binary(_, a, b) | Ast::Index(a, b) => {
            visit(a);
            visit(b);
        }
        Ast::Ternary(a, b, c) => {
            visit(a);
            visit(b);
            visit(c);
        }
    }
}

impl Branches {
    fn unchecked(&mut self, e: &Ast, scope: &Scope, budget: &mut usize) -> bool {
        if *budget == 0 {
            return true;
        }
        *budget -= 1;
        if let Ast::Ident(name, _) | Ast::Binding(name, _) = e
            && let Some((value, origin)) = scope.lookup_param(name)
        {
            return self.unchecked(&value, &origin, budget);
        }
        let loc = match e {
            Ast::Ident(_, l)
            | Ast::Binding(_, l)
            | Ast::Call(_, _, l)
            | Ast::Lambda(_, _, l)
            | Ast::Await { loc: l, .. } => Some(*l),
            Ast::Field(_, _, l) => *l,
            _ => None,
        };
        let mut found = loc.is_some_and(|l| self.seen.insert(Place(scope.module(), l.offset)));
        visit_children(e, |child| found |= self.unchecked(child, scope, budget));
        found
    }

    fn fixed_name(e: &Ast, scope: &Scope, budget: usize) -> Option<String> {
        if budget == 0 {
            return None;
        }
        match e {
            Ast::Literal(value) => Some(format!("value {value:?}")),
            Ast::EnumCase(name) => Some(format!("case {name}")),
            Ast::Ident(name, _) => match scope.lookup_param(name) {
                Some((arg, origin)) => Self::fixed_name(&arg, &origin, budget - 1),
                None => Some(format!("name {name}")),
            },
            Ast::Field(base, field, _) => {
                let name = Self::fixed_name(base, scope, budget - 1)?;
                name.starts_with("name ").then(|| format!("{name}.{field}"))
            }
            _ => None,
        }
    }

    fn names(&self, branch: Branch, scope: &Scope) -> Option<Vec<String>> {
        let names = self.reads.get(&branch)?.as_ref()?.ids.borrow();
        if names.is_empty() {
            return None;
        }
        names.iter().map(|name| Self::fixed_name(&Ast::Ident(name.clone(), Location::default()), scope, 1024)).collect()
    }

    fn note_names(&mut self, branch: Branch, scope: &Scope) {
        if let Some(names) = self.names(branch, scope) {
            self.names.insert((branch, names));
        }
    }

    fn follow(&self, e: &Ast, scope: &Scope, budget: &mut usize) {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        if let Ast::Ident(name, _) = e {
            let param = scope.lookup_param(name);
            if param.is_none() {
                scope.lookup_local(name);
            }
            if let Some((value, origin)) = scope.let_value(name) {
                self.follow(&value, &origin, budget);
            } else if let Some((value, origin)) = param {
                self.follow(&value, &origin, budget);
            }
        }
        visit_children(e, |child| self.follow(child, scope, budget));
    }

    fn note_name(&self, e: &Ast, scope: &Scope) {
        if self.active.is_empty() {
            return;
        }
        for reads in &self.active {
            reads.tracking_ids.set(true);
        }
        let mut budget = 1024;
        self.follow(e, scope, &mut budget);
        for reads in &self.active {
            reads.tracking_ids.set(false);
            if budget == 0 {
                reads.ids.borrow_mut().extend(reads.params.borrow().iter().cloned());
            }
        }
    }

    pub(super) fn note_modifier(&self, m: &Modifier, scope: &Scope) {
        if m.name == "accessibility" || m.name == "id" {
            for a in &m.args {
                if (m.name == "id" || a.label.as_deref() == Some("role"))
                    && let ArgValue::Expr(e) = &a.value
                {
                    self.view_names.set(self.view_names.get() + 1);
                    if !self.active.is_empty() { self.note_name(e, scope); }
                }
            }
        }
    }

    pub(super) fn copied(&self, comp: &crate::syntax::Component, scope: &Scope) {
        self.view_names.set(self.view_names.get() + comp.params.len());
        if !self.active.is_empty() {
            for (name, _) in &comp.params { self.note_name(&Ast::Ident(name.clone(), comp.loc),scope); }
        }
    }

    pub(super) fn tracking(&self) -> bool {
        !self.active.is_empty()
    }

    fn needs_check(&mut self, branch: Branch, body: &[View], scope: &Scope) -> bool {
        let Some(reads) = self.reads.get(&branch).cloned() else { return true };
        let mut needed = scope
            .slots_in_scope()
            .is_some_and(|slots| slots.unused.borrow().iter().any(|name| declares_slot(name, body)));
        let Some(reads) = reads else { return needed };
        if !needed && !reads.ids.borrow().is_empty() {
            for name in reads.ids.borrow().iter() {
                self.note_name(&Ast::Ident(name.clone(), Location::default()), scope);
            }
            needed = self.names(branch, scope).is_none_or(|names| !self.names.contains(&(branch, names)));
        }
        let mut budget = 1024;
        for name in reads.params.borrow().iter() {
            if let Some((value, origin)) = scope.lookup_param(name) {
                needed |= self.unchecked(&value, &origin, &mut budget);
            }
        }
        needed
    }
}

impl Scope {
    fn let_value(&self, name: &str) -> Option<(Ast, Scope)> {
        let name = &*loom_strings::canonical(name);
        if let Some(value) = self.0.let_values.borrow().get(name) {
            return Some((value.clone(), self.clone()));
        }
        if self.0.locals.borrow().contains_key(name) || self.0.params.borrow().contains_key(name) {
            return None;
        }
        self.0.parent.as_ref()?.let_value(name)
    }
}

impl Codegen<'_> {
    fn branch_views(&mut self, branch: Branch, body: &[View], scope: &Scope) -> Result<Vec<i32>> {
        if body.is_empty() || self.branches.reads.contains_key(&branch) {
            return self.views(body, scope);
        }
        let reads = Rc::new(Reads::default());
        self.branches.reads.insert(branch, None);
        self.branches.active.push(reads.clone());
        let mut inner = scope.child();
        if let Some(data) = Rc::get_mut(&mut inner.0) {
            data.reads = Some(reads);
        }
        let result = self.views(body, &inner);
        self.branches.reads.insert(branch, self.branches.active.pop());
        result
    }

    pub(super) fn folded_views(
        &mut self,
        loc: Location,
        is_else: bool,
        selected: &[View],
        hidden: &[View],
        scope: &Scope,
    ) -> Result<Vec<i32>> {
        let place = Place(scope.module(), loc.offset);
        let visible = Branch(place, is_else);
        let other = Branch(place, !is_else);
        let result = self.branch_views(visible, selected, scope)?;
        if !hidden.is_empty() && self.branches.needs_check(other, hidden, scope) {
            self.branch_views(other, hidden, scope)?;
            self.branches.note_names(other, scope);
        }
        self.branches.note_names(visible, scope);
        Ok(result)
    }
}
