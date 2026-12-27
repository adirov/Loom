use super::{Codegen, PRELUDE_BASE, Result, Scope};
use crate::{
    BinaryOp, Node, UnaryOp, Value,
    syntax::{Component, Expr, Location, LoomType},
};
use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    rc::Rc,
};

#[derive(Hash, Eq, PartialEq)]
enum Part {
    Literal(Value),
    Enum(String),
    Local(i32, bool),
    Name(String, i32, bool),
    LambdaParameter(usize),
    Typed(i32, LoomType),
    Binding(i32),
    Interpolation(Vec<i32>),
    List(Vec<i32>),
    Record(Vec<(String, i32)>),
    Unary(UnaryOp, i32),
    Binary(BinaryOp, i32, i32),
    Ternary(i32, i32, i32),
    Field(i32, String),
    Index(i32, i32),
    Call(String, i32, Vec<i32>),
    Lambda(usize, i32),
    Await(String, usize, Vec<i32>),
    Locals(Vec<(String, i32)>),
}

enum Reference {
    Param(Rc<Expr>, Scope, Scope),
    Local(i32),
}

impl Scope {
    fn reference(&self, name: &str) -> Option<Reference> {
        let name = &*loom_strings::canonical(name);
        if let Some(&local) = self.0.locals.borrow().get(name) {
            return Some(Reference::Local(local));
        }
        if let Some((expr, origin)) = self.0.params.borrow().get(name) {
            return Some(Reference::Param(expr.clone(), origin.clone(), self.clone()));
        }
        if let Some(parent) = &self.0.parent {
            let found = parent.reference(name);
            if let (Some(value), Some(reads)) = (&found, &self.0.reads) {
                reads.note(name, matches!(value, Reference::Param(..)));
            }
            found
        } else {
            self.0.caller.borrow().as_ref()?.lookup_local(name).map(Reference::Local)
        }
    }

    fn visible_locals(&self, values: &mut BTreeMap<String, i32>) {
        if let Some(parent) = self.0.parent.as_ref().or(self.0.caller.borrow().as_ref()) {
            parent.visible_locals(values);
        }
        for name in self.0.params.borrow().keys() {
            values.remove(name);
        }
        for (name, index) in self.0.locals.borrow().iter() {
            values.insert(name.clone(), *index);
        }
    }
}

#[derive(Hash, Eq, PartialEq)]
struct Use {
    place: (i32, u64),
    args: Vec<i32>,
    locals: i32,
    unrolled: bool,
}

struct Built {
    nodes: Range<usize>,
    calls: Range<usize>,
    sites: Range<usize>,
    timelines: Range<usize>,
    roots: Vec<i32>,
    expansions: usize,
    depth: usize,
    replacements: usize,
    site: Option<u64>,
    names: bool,
}

#[derive(Default)]
pub(super) struct Repeated {
    pub(super) calls: usize,
    pub(super) sites: Vec<i32>,
    parts: HashMap<Part, i32>,
    built: HashMap<Use, Option<Rc<Built>>>,
    largest: HashMap<(i32, u64), usize>,
    replaced: HashMap<i32, Vec<(usize, Node)>>,
    replacements: usize,
}

impl Repeated {
    fn intern(&mut self, part: Part) -> i32 {
        let next = self.parts.len() as i32;
        *self.parts.entry(part).or_insert(next)
    }

    fn name(&mut self, name: &str, loc: Location, scope: &Scope, lambda: &[String], budget: &mut i32) -> i32 {
        if let Some(index) = lambda.iter().rposition(|p| p == name) {
            return self.intern(Part::LambdaParameter(lambda.len() - index));
        }
        let prelude = loc.offset >= PRELUDE_BASE;
        match scope.reference(name) {
            Some(Reference::Param(expr, origin, owner)) => {
                if let Some(&known) = owner.0.value_numbers.borrow().get(name) {
                    return known;
                }
                let mut value = self.number(&expr, &origin, &[], budget);
                if let Some(ty) = owner.0.local_types.borrow().get(name) {
                    value = self.intern(Part::Typed(value, ty.clone()));
                }
                if *budget >= 0 {
                    owner.0.value_numbers.borrow_mut().insert(name.into(), value);
                }
                value
            }
            Some(Reference::Local(index)) => {
                let value = self.intern(Part::Local(index, prelude));
                scope.lookup_type(name).map_or(value, |ty| self.intern(Part::Typed(value, ty)))
            }
            None => self.intern(Part::Name(name.into(), scope.module(), prelude)),
        }
    }

    fn number(&mut self, expr: &Expr, scope: &Scope, lambda: &[String], budget: &mut i32) -> i32 {
        *budget -= 1;
        if *budget < 0 {
            return -1;
        }
        let mut item = |expr: &Expr| self.number(expr, scope, lambda, budget);
        let part = match expr {
            Expr::Literal(v) => Part::Literal(v.clone()),
            Expr::EnumCase(n) => Part::Enum(n.name.clone()),
            Expr::Ident(n, l) => return self.name(n, *l, scope, lambda, budget),
            Expr::Binding(n, l) => Part::Binding(self.name(n, *l, scope, lambda, budget)),
            Expr::Interpolation(v) => Part::Interpolation(v.iter().map(item).collect()),
            Expr::List(v) => Part::List(v.iter().map(item).collect()),
            Expr::Record(v) => Part::Record(v.iter().map(|(n, e)| (n.clone(), item(e))).collect()),
            Expr::Unary(op, v) => Part::Unary(*op, item(v)),
            Expr::Binary(op, a, b) => Part::Binary(*op, item(a), item(b)),
            Expr::Ternary(a, b, c) => Part::Ternary(item(a), item(b), item(c)),
            Expr::Field(v, n, _) => Part::Field(item(v), n.clone()),
            Expr::Index(a, b) => Part::Index(item(a), item(b)),
            Expr::Call(n, args, l) => {
                let mut parts = vec![self.name(n, *l, scope, lambda, budget)];
                parts.extend(args.iter().map(|e| self.number(e, scope, lambda, budget)));
                Part::Call(n.clone(), scope.module(), parts)
            }
            Expr::Lambda(names, body, _) => {
                let mut bound = lambda.to_vec();
                bound.extend_from_slice(names);
                Part::Lambda(names.len(), self.number(body, scope, &bound, budget))
            }
            Expr::Await { name, args, timeout, .. } => {
                Part::Await(name.clone(), args.len(), args.iter().chain(timeout.as_deref()).map(item).collect())
            }
        };
        self.intern(part)
    }

    fn key(&mut self, comp: &Component, scope: &Scope, unrolled: bool, work: &mut usize) -> Option<Use> {
        let mut budget = 1024;
        let mut args = Vec::with_capacity(comp.params.len() + 1);
        for (name, _) in &comp.params {
            let params = scope.0.params.borrow();
            let (e, origin) = params.get(loom_strings::canonical(name).as_ref())?;
            let value = self.number(e, origin, &[], &mut budget);
            if budget < 0 {
                *work = 1024;
                return None;
            }
            let typed =
                scope.0.local_types.borrow().get(name).map_or(value, |ty| self.intern(Part::Typed(value, ty.clone())));
            scope.0.value_numbers.borrow_mut().insert(name.clone(), typed);
            args.push(if comp.param_types.contains_key(name) { value } else { typed });
        }
        *work = (1024 - budget) as usize;
        if let Some(caller) = scope.0.caller.borrow().as_ref() {
            let mut visible = BTreeMap::new();
            caller.visible_locals(&mut visible);
            *work += visible.len();
            args.push(self.intern(Part::Locals(visible.into_iter().collect())));
        }
        Some(Use { place: (scope.module(), comp.loc.offset), args, locals: scope.local_count(), unrolled })
    }

    pub(super) fn replace(&mut self, index: i32, node: Node) {
        self.replaced.entry(index).or_default().push((self.replacements, node));
        self.replacements += 1;
    }

    fn original<'a>(&'a self, index: i32, built: &Built, nodes: &'a [Node]) -> &'a Node {
        if built.replacements < self.replacements
            && let Some((_, node)) = self
                .replaced
                .get(&index)
                .and_then(|versions| versions.iter().find(|(step, _)| *step >= built.replacements))
        {
            return node;
        }
        &nodes[index as usize]
    }
}

impl Codegen<'_> {
    fn unique_count(&self) -> usize {
        self.warnings.len()
            + self.dynamic_repeat_warnings.len()
            + self.unscrolled_lists.len()
            + self.generated_action_count
    }

    pub(super) fn component_views(&mut self, comp: &Component, scope: &Scope) -> Result<Vec<i32>> {
        if self.notes.is_some() {
            return self.views(&comp.body, scope);
        }
        let place = (scope.module(), comp.loc.offset);
        let large = self.repeated.largest.get(&place).is_none_or(|&size| size >= 4);
        let mut work = 0;
        let key = if large && !self.in_3d && scope.0.component_slots.borrow().is_none() {
            self.repeated.key(comp, scope, self.unrolling > 0, &mut work)
        } else {
            None
        };
        self.spend(work, None)?;
        let known = key.as_ref().and_then(|key| self.repeated.built.get(key)).cloned();
        if let Some(Some(built)) = &known
            && let Some(copy) = self.copy_component(built)?
        {
            if built.names {
                self.branches.copied(comp, scope);
            }
            return Ok(copy);
        }
        let start = self.nodes.len();
        let expanded = self.expansions;
        let unique = self.unique_count();
        let panels = self.panel_3d;
        let calls = self.repeated.calls;
        let sites = self.repeated.sites.len();
        let timelines = self.timelines.len();
        let names = self.branches.view_names.get();
        let roots = self.views(&comp.body, scope)?;
        let size = self.nodes.len() - start;
        let largest = self.repeated.largest.entry(place).or_default();
        *largest = (*largest).max(size);
        if let Some(key) = key
            && !matches!(known, Some(None))
        {
            let built = (unique == self.unique_count() && panels == self.panel_3d).then(|| {
                Rc::new(Built {
                    nodes: start..self.nodes.len(),
                    calls: calls..self.repeated.calls,
                    sites: sites..self.repeated.sites.len(),
                    timelines: timelines..self.timelines.len(),
                    roots: roots.clone(),
                    expansions: self.expansions - expanded,
                    depth: self.expansion_depth,
                    replacements: self.repeated.replacements,
                    site: self.view_sites.as_ref().and_then(|sites| sites.caller),
                    names: names != self.branches.view_names.get(),
                })
            });
            self.repeated.built.insert(key, built);
        }
        Ok(roots)
    }

    fn copy_component(&mut self, built: &Built) -> Result<Option<Vec<i32>>> {
        if built.depth < self.expansion_depth
            || self.expansions + built.expansions > 200_000
            || self.nodes.len() + built.nodes.len() > 200_000
        {
            return Ok(None);
        }
        let start = built.nodes.start as i32;
        let mut places = vec![-1; built.nodes.len()];
        let mut pending = built.roots.clone();
        while let Some(index) = pending.pop() {
            let offset = (index - start) as usize;
            let Some(place) = places.get_mut(offset) else { return Ok(None) };
            if *place != -1 {
                continue;
            }
            *place = 0;
            pending.extend_from_slice(&self.repeated.original(index, built, &self.nodes).children);
        }
        let mut next = self.nodes.len() as i32;
        for index in &mut places {
            if *index == 0 {
                *index = next;
                next += 1;
            }
        }
        self.spend(
            next as usize - self.nodes.len() + (places.len() >> 4) + built.calls.len() + built.sites.len(),
            None,
        )?;
        let delta = self.repeated.calls as i32 - built.calls.start as i32;
        let parent = self.view_sites.as_ref().and_then(|sites| sites.active_call);
        let moved = |id: Option<i32>| match id {
            Some(id) if id >= built.calls.start as i32 => Some(id + delta),
            _ => parent,
        };
        if let Some(sites) = &mut self.view_sites {
            for i in built.calls.clone() {
                let mut call = sites.symbols.calls[i].clone();
                call.parent = moved(call.parent);
                sites.symbols.calls.push(call);
            }
        }
        self.repeated.calls += built.calls.len();
        for i in built.timelines.clone() {
            let timeline = &self.timelines[i];
            let index = places[(timeline.node - start) as usize];
            if index >= 0 {
                let mut copy = timeline.clone();
                copy.node = index;
                self.timelines.push(copy);
            }
        }
        for i in built.sites.clone() {
            let old = self.repeated.sites[i];
            let index = places[(old - start) as usize];
            if index >= 0 {
                self.repeated.sites.push(index);
            }
        }
        for (offset, &index) in places.iter().enumerate() {
            if index < 0 {
                continue;
            }
            let old = start + offset as i32;
            let mut node = self.repeated.original(old, built, &self.nodes).clone();
            for child in &mut node.children {
                *child = places[(*child - start) as usize];
            }
            self.nodes.push(node);
            let Some(sites) = &mut self.view_sites else { continue };
            if let Some(call) = moved(sites.symbols.node_calls.get(&old).copied()) {
                sites.symbols.node_calls.insert(index, call);
            }
            if let Some(&offset) = sites.nodes.get(&old)
                && let Some(offset) = if Some(offset) == built.site { sites.caller } else { Some(offset) }
            {
                sites.nodes.insert(index, offset);
            }
            if let Some(site) = sites.symbols.node_sites.get(&old).cloned() {
                sites.symbols.node_sites.insert(index, site);
            }
        }
        self.expansions += built.expansions;
        Ok(Some(built.roots.iter().map(|i| places[(i - start) as usize]).collect()))
    }
}
