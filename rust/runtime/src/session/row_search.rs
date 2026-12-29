use super::*;
use crate::{document::Instruction, hashing::WordHasher};
use std::{collections::HashSet, hash::BuildHasherDefault};

const ID: u16 = 48;
const CONDITION: u16 = 38;
pub(super) const ITEMS: u16 = 39;
const TEMPLATE_DEPTH: usize = 128;

impl Turn<'_, '_> {
    pub(super) fn projected_items(
        &mut self, node: Node, displayed: Input<'_>, locals: &[Input<'_>],
    ) -> Result<(Value, u32, Vec<Value>)> {
        if node.kind != 16 || locals.len() > node.locals as usize { return Err(Error::InvalidReference); }
        let mut left = crate::values::STATE_BYTES;
        let mut import = |x: &Input<'_>| x.import(&self.doc.constants, &mut self.state.arena, &mut left, 1);
        let mut scope = locals.iter().map(&mut import).collect::<Result<Vec<_>>>()?;
        scope.resize(node.locals as usize, Value::Null);
        let value = match displayed {
            Input::Null => self.resolved(property(self.doc, &node, ITEMS).ok_or(Error::InvalidReference)?, &scope)?,
            Input::List(_) | Input::Rows(_) => import(&displayed)?,
            _ => return Err(Error::InvalidReference),
        };
        let (items, count) = self.items(value)?;
        Ok((items, count, scope))
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Prefix {
    expr: ExprId,
    end: usize,
    parts: usize,
    join: bool,
}

impl Prefix {
    fn before(doc: &Document<'_>, expr: ExprId, local: u8) -> Option<Self> {
        use Instruction::*;
        let (last, code) = kept_rows::Uses::code(doc, expr).ok()?.split_last()?;
        let count = match *last {
            Binary(0) => 2,
            Concat(n) if n > 1 => n as usize,
            _ => return None,
        };
        let mut available = true;
        let mut parts = Vec::new();
        for (i, op) in code.iter().enumerate() {
            available &= matches!(op, Push(_) | Slot(_) | Field(_) | Binary(_) | Concat(_) | Call(1, _))
                || matches!(op, Local(read) if *read < local);
            let pop = match *op {
                Push(_) | Slot(_) | Local(_) => 0,
                Field(_) | Unary(_) => 1,
                Binary(_) | Index => 2,
                Concat(n) | List(n) => n as usize,
                Call(_, n) | Host(_, n) | Apply(_, n) => n as usize,
                _ => return None,
            };
            parts.truncate(parts.len().checked_sub(pop)?);
            parts.push(available.then_some(i + 1));
        }
        if parts.len() != count { return None; }
        parts.pop();
        let n = parts.iter().take(4).take_while(|p| p.is_some()).count();
        let end = parts.get(n.checked_sub(1)?)?.as_ref()?;
        Some(Self { expr, end: *end, parts: n, join: matches!(last, Concat(_)) })
    }

    fn possible(&self, turn: &mut Turn<'_, '_>, scope: &[Value], id: &str) -> Result<bool> {
        let mut stack = [Value::Null; 4];
        if turn.eval_prefix(self.expr, scope, self.end, &mut stack)? != self.parts {
            return Ok(true);
        }
        let matches = |text: &str| id.bytes().zip(text.bytes())
            .find(|&(a, b)| a != b || !a.is_ascii())
            .is_none_or(|(a, b)| !a.is_ascii() || !b.is_ascii());
        if self.join {
            let text = crate::builtins::join(turn.values(), &stack[..self.parts], "")?;
            Ok(text.as_deref().is_none_or(matches))
        } else if let Value::String(key) = stack[0] {
            Ok(matches(turn.values().string(key)?))
        } else {
            Ok(true)
        }
    }
}

struct Search<'t> {
    base: u8,
    bind: bool,
    evaluations: std::cell::Cell<u32>,
    ids: Vec<Option<ExprId>>,
    starts: HashMap<u32, Vec<Prefix>>,
    skipped: HashSet<u32>,
    id: &'t str,
    carriers: HashSet<u32, BuildHasherDefault<WordHasher>>,
    lets: HashMap<usize, Vec<PropertyValue>>,
    needed: HashSet<usize>,
    expressions: Vec<ExprId>,
}

fn property(doc: &Document<'_>, node: &Node, key: u16) -> Option<PropertyValue> {
    let props = node.properties.slice(&doc.tree.properties)?;
    props.iter().rev().find(|p| p.key == key).map(|p| p.value)
}

impl Search<'_> {
    fn is(&self, values: Values<'_>, value: Value) -> Result<bool> {
        if let Value::String(id) = value {
            return Ok(values.canonical(values.string(id)?)? == self.id);
        }
        Ok(values.canonical(&values.text(value)?)? == self.id)
    }

    fn resolved(&self, turn: &mut Turn<'_, '_>, prop: PropertyValue, scope: &[Value]) -> Result<Value> {
        if matches!(prop, PropertyValue::Expression(_)) {
            self.evaluations.set(self.evaluations.get() + 1);
        }
        turn.resolved(prop, scope)
    }

    fn possible(&self, turn: &mut Turn<'_, '_>, prefix: Prefix, scope: &[Value]) -> Result<bool> {
        self.evaluations.set(self.evaluations.get() + 1);
        prefix.possible(turn, scope, self.id)
    }

    fn collect(&mut self, turn: &mut Turn<'_, '_>, id: NodeId, depth: usize,
               scope: &[Value], aliases: &[Option<ExprId>]) -> Result<bool> {
        if depth > TEMPLATE_DEPTH {
            return Err(Error::Limit("element depth"));
        }
        turn.budget.charge(1)?;
        let doc = turn.doc;
        let node = doc.tree.node(id).ok_or(Error::InvalidReference)?;
        let children = node.children.slice(&doc.tree.children).ok_or(Error::InvalidReference)?;
        let origin = |expr, bindings: &[Option<ExprId>]| -> Result<ExprId> {
            Ok(match kept_rows::Uses::code(doc, expr)? {
                [Instruction::Local(i)] => bindings.get(*i as usize).copied().flatten().unwrap_or(expr),
                _ => expr,
            })
        };
        let mut bound;
        let aliases = if node.kind == 28 && turn.trust == Trust::App {
            bound = aliases.to_vec();
            bound.resize(node.locals as usize, None);
            for prop in node.properties.slice(&doc.tree.properties).ok_or(Error::InvalidReference)? {
                bound.push(match prop.value {
                    PropertyValue::Expression(x) => Some(origin(x, &bound)?),
                    _ => None,
                });
            }
            &bound[..]
        } else { aliases };
        let first = self.ids.len();
        let mut carries = false;
        for &child in children {
            carries |= self.collect(turn, child, depth + 1, scope, aliases)?;
        }
        let read = match node.kind {
            15 => property(doc, node, CONDITION).filter(|_| carries),
            16 => {
                let mut starts = Vec::new();
                for &expr in &self.ids[first..] {
                    let start = expr.and_then(|x| Prefix::before(doc, x, node.locals));
                    if start.is_none() || start == expr.and_then(|x| Prefix::before(doc, x, self.base)) {
                        starts.clear();
                        break;
                    }
                    if let Some(start) = start && starts.last() != Some(&start) { starts.push(start); }
                }
                if !starts.is_empty() { self.starts.insert(id.0, starts); }
                property(doc, node, ITEMS).filter(|_| carries)
            }
            28 => {
                let props = node.properties.slice(&doc.tree.properties);
                let props = props.ok_or(Error::InvalidReference)?;
                for (at, prop) in props.iter().enumerate().filter(|_| carries) {
                    self.lets.entry(node.locals as usize + at).or_default().push(prop.value);
                }
                None
            }
            _ => match property(doc, node, ID) {
                Some(PropertyValue::Constant(value)) => {
                    if self.is(turn.values(), value)? {
                        self.ids.push(None);
                        carries = true;
                    }
                    None
                }
                Some(value @ PropertyValue::Expression(expr)) => {
                    if turn.trust == Trust::App {
                        let x = origin(expr, aliases)?;
                        turn.budget.charge(kept_rows::Uses::code(doc, x)?.len())?;
                        if let Some(prefix) = Prefix::before(doc, x, self.base)
                            && !self.possible(turn, prefix, scope)?
                        {
                            self.skipped.insert(id.0);
                            if carries { self.carriers.insert(id.0); }
                            return Ok(carries);
                        }
                        self.ids.push(Some(x));
                    }
                    carries = true;
                    Some(value)
                }
                _ => None,
            },
        };
        if let Some(PropertyValue::Expression(expr)) = read {
            self.expressions.push(expr);
        }
        if carries {
            self.carriers.insert(id.0);
        }
        Ok(carries)
    }

    fn find_needed(&mut self, turn: &mut Turn<'_, '_>) -> Result<()> {
        let program = &turn.doc.program;
        let mut seen = HashSet::new();
        while let Some(expr) = self.expressions.pop() {
            if !seen.insert(expr) {
                continue;
            }
            let range = program.expressions.get(expr.0 as usize);
            let code = range.and_then(|r| r.slice(&program.instructions));
            let code = code.ok_or(Error::InvalidReference)?;
            turn.budget.charge(1 + code.len())?;
            for op in code {
                match *op {
                    Instruction::Local(local) if self.needed.insert(local as usize) => {
                        let lets = self.lets.get(&(local as usize)).into_iter().flatten();
                        self.expressions.extend(lets.filter_map(|value| match value {
                            PropertyValue::Expression(expr) => Some(*expr),
                            _ => None,
                        }));
                    }
                    Instruction::Apply(expr, _) | Instruction::Each(_, expr, _) => {
                        self.expressions.push(expr)
                    }
                    _ => (),
                }
            }
        }
        Ok(())
    }

    fn carries(
        &self,
        turn: &mut Turn<'_, '_>,
        id: NodeId,
        scope: &mut Vec<Value>,
    ) -> Result<bool> {
        turn.budget.charge(1)?;
        if !self.carriers.contains(&id.0) {
            return Ok(false);
        }
        turn.state.reads.clear();
        let doc = turn.doc;
        let node = *doc.tree.node(id).ok_or(Error::InvalidReference)?;
        let children = node.children.slice(&doc.tree.children).ok_or(Error::InvalidReference)?;
        match node.kind {
            15 => {
                let condition = property(doc, &node, CONDITION).ok_or(Error::InvalidReference)?;
                let value = self.resolved(turn, condition, scope)?;
                let branch = usize::from(!turn.values().truth(value)?);
                match children.get(branch) {
                    Some(&child) => self.carries(turn, child, scope),
                    None => Ok(false),
                }
            }
            16 => {
                let items = property(doc, &node, ITEMS).ok_or(Error::InvalidReference)?;
                let base = node.locals as usize;
                let outer = scope.get(base..).unwrap_or_default().to_vec();
                let length = scope.len();
                scope.resize(base, Value::Null);
                let items = self.resolved(turn, items, scope)?;
                let (items, count) = turn.items(items)?;
                if let Some(starts) = self.starts.get(&id.0).filter(|s| s.len() < count as usize) {
                    let mut possible = false;
                    for &prefix in starts {
                        if self.possible(turn, prefix, scope)? { possible = true; break; }
                    }
                    if !possible {
                        scope.resize(base.min(length), Value::Null);
                        scope.extend(outer);
                        return Ok(false);
                    }
                }
                for index in 0..count {
                    turn.place(node, items, index, scope)?;
                    if self.any(turn, children, scope)? {
                        return Ok(true);
                    }
                }
                scope.resize(base.min(length), Value::Null);
                scope.extend(outer);
                Ok(false)
            }
            28 => {
                let base = node.locals as usize;
                let outer = scope.get(base..).unwrap_or_default().to_vec();
                let length = scope.len();
                scope.resize(base, Value::Null);
                let props = node.properties.slice(&doc.tree.properties);
                for prop in props.ok_or(Error::InvalidReference)? {
                    let value = if self.bind && self.needed.contains(&scope.len()) {
                        self.resolved(turn, prop.value, scope)?
                    } else {
                        Value::Null
                    };
                    scope.push(value);
                }
                if self.any(turn, children, scope)? {
                    return Ok(true);
                }
                scope.resize(base.min(length), Value::Null);
                scope.extend(outer);
                Ok(false)
            }
            _ => {
                let id = match property(doc, &node, ID) {
                    Some(prop) if !self.skipped.contains(&id.0) => Some(self.resolved(turn, prop, scope)?),
                    _ => None,
                };
                match id {
                    Some(value) if self.is(turn.values(), value)? => Ok(true),
                    _ => self.any(turn, children, scope),
                }
            }
        }
    }

    fn any(
        &self,
        turn: &mut Turn<'_, '_>,
        children: &[NodeId],
        scope: &mut Vec<Value>,
    ) -> Result<bool> {
        for &child in children {
            if self.carries(turn, child, scope)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl Session<'_> {
    pub fn may_have_element(&self, id: &str, pending: bool) -> Result<bool> {
        let values = self.values();
        let name = values.canonical(id)?;
        if pending {
            for prop in self.document.tree.properties.iter().filter(|p| p.key == ID) {
                match prop.value {
                    PropertyValue::Constant(Value::String(key)) if values.key(key)? != name => (),
                    _ => return Ok(true),
                }
            }
            return Ok(false);
        }
        if self.has_built_element(id)? {
            return Ok(true);
        }
        for list in self.frame.lists.values() {
            if list.window.range.len() + list.window.retained.len() < list.count as usize {
                let instance = &self.frame.instances[list.instance as usize];
                if self.document.tree.holds(instance.node, |key| key == ID) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub fn has_built_element(&self, id: &str) -> Result<bool> {
        let values = self.values();
        let name = values.canonical(id)?;
        for prop in self.properties().iter().filter(|p| p.key == ID) {
            if match prop.value {
                Value::String(key) => values.key(key)? == name,
                value => values.canonical(&values.text(value)?)? == name,
            } {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn row_with_id(&mut self, list: InstanceId, id: &str) -> Result<Option<u32>> {
        let found = self.frame.lists.get(&list).ok_or(Error::InvalidReference)?;
        let (count, items) = (found.count, found.items);
        let built = found.window.clone();
        let instance = &self.frame.instances[found.instance as usize];
        let doc = &self.document;
        let node = *doc.tree.node(instance.node).ok_or(Error::InvalidReference)?;
        let scope = instance
            .locals
            .slice(&self.frame.locals)
            .ok_or(Error::InvalidReference)?
            .to_vec();
        let mut retained = built.retained.iter().copied().peekable();
        self.search_rows(node, id, |_| Ok((items, count, scope)), true, |i| {
            retained.next_if_eq(&i).is_some() || built.range.contains(&i)
        }).map(|r| r.0)
    }

    pub fn projected_row_with_id(
        &mut self, source: u32, id: &str, displayed: Input<'_>, locals: &[Input<'_>], built: &[u32], bind: bool,
    ) -> Result<(Option<u32>, u32)> {
        let node = *self.document.tree.node(NodeId(source)).ok_or(Error::InvalidReference)?;
        let built: HashSet<_> = built.iter().copied().collect();
        self.search_rows(node, id, |turn| {
            turn.projected_items(node, displayed, locals)
        }, bind, |i| built.contains(&i))
    }

    fn search_rows(&mut self, node: Node, id: &str,
        rows: impl FnOnce(&mut Turn<'_, '_>) -> Result<(Value, u32, Vec<Value>)>,
        bind: bool, mut built: impl FnMut(u32) -> bool,
    ) -> Result<(Option<u32>, u32)> {
        let id = self.values().canonical(id)?.into_owned();
        let mark = self.frame.arena.mark();
        let result = self.with_turn(|turn| {
            let (items, count, mut scope) = rows(turn)?;
            let children = node.children.slice(&turn.doc.tree.children).ok_or(Error::InvalidReference)?;
            let mut search = Search {
                id: &id, base: node.locals, bind,
                evaluations: std::cell::Cell::new(0),
                starts: HashMap::new(), ids: Vec::new(), skipped: HashSet::new(),
                carriers: HashSet::default(),
                lets: HashMap::new(),
                needed: HashSet::new(),
                expressions: Vec::new(),
            };
            let mut carries = false;
            for &child in children {
                carries |= search.collect(turn, child, 0, &scope, &[])?;
            }
            if carries {
                search.find_needed(turn)?;
                for index in 0..count {
                    if built(index) { continue; }
                    let row_mark = turn.state.arena.mark();
                    turn.place(node, items, index, &mut scope)?;
                    if search.any(turn, children, &mut scope)? {
                        return Ok((Some(index), search.evaluations.get()));
                    }
                    turn.state.arena.rewind(row_mark);
                }
            }
            Ok((None, search.evaluations.get()))
        });
        self.frame.arena.rewind(mark);
        result
    }
}

impl<'a> Session<'a> {
    pub fn with_search_row<T>(
        &mut self,
        id: InstanceId,
        row: u32,
        read: impl FnOnce(&Self) -> Result<T>,
    ) -> Result<T> {
        self.project_search_row(id, row, None, 2048, read)
    }

    pub fn project_search_row<T>(
        &mut self,
        id: InstanceId,
        row: u32,
        environment: Option<Environment<'a>>,
        limit: usize,
        read: impl FnOnce(&Self) -> Result<T>,
    ) -> Result<T> {
        let list = self.frame.lists.get(&id).ok_or(Error::InvalidReference)?;
        if self.trust != Trust::App || row >= list.count {
            return Err(Error::InvalidReference);
        }
        let source = &self.frame.instances[list.instance as usize];
        let index = source.node;
        let node = *self.document.tree.node(index).ok_or(Error::InvalidReference)?;
        if self.hosts.leased_lists.contains(&index.0) {
            return Err(Error::Unsupported("leased list"));
        }
        let items = list.items;
        let mut scope = source.locals.slice(&self.frame.locals).ok_or(Error::InvalidReference)?.to_vec();
        scope.truncate(node.locals as usize);
        let mut isolated = match environment {
            Some(env) => self.hosts.for_search(&self.document, env)?,
            None => Hosts::resolve(&self.document, &[])?,
        };
        isolated.element_limit = limit.min(2048);
        if self.frame.search_state != Some(self.revision) {
            restricted::StateUsage::admit(self.values(), &self.frame.slots)?;
            self.frame.search_state = Some(self.revision);
        }
        let hosts = std::mem::replace(&mut self.hosts, isolated);
        let trust = std::mem::replace(&mut self.trust, Trust::User);
        let mut frame = std::mem::take(&mut self.frame);
        self.frame.search_row = true;
        std::mem::swap(&mut frame.arena, &mut self.frame.arena);
        std::mem::swap(&mut frame.slots, &mut self.frame.slots);
        let mark = self.frame.arena.mark();
        let result = self.project(|projection| {
            projection.with_turn(|turn| {
                let root = turn.add(index, 0, None, &scope, None)?;
                turn.add_rows(root, node, items, &mut scope, 0, std::iter::once(row))?;
                Ok(())
            })?;
            read(projection)
        });
        self.frame.arena.rewind(mark);
        frame.arena = std::mem::take(&mut self.frame.arena);
        frame.slots = std::mem::take(&mut self.frame.slots);
        self.frame = frame;
        self.trust = trust;
        self.hosts = hosts;
        result
    }
}

impl Session<'_> {
    pub fn lazy_index(&mut self, node: u32, key: Input<'_>, hint: Option<u32>) -> Result<Option<u32>> {
        if self.trust != Trust::App { return Err(Error::AccessDenied); }
        let mut lists = self.frame.lists.keys().copied().filter(|&id| self.list_node(id) == Some(node));
        let Some(id) = lists.next() else { return Ok(None); };
        if lists.next().is_some() { return Ok(None); }
        self.lazy_index_in(id, key, hint)
    }

    pub fn lazy_index_in(&mut self, id: InstanceId, key: Input<'_>, hint: Option<u32>) -> Result<Option<u32>> {
        if self.trust != Trust::App { return Err(Error::AccessDenied); }
        let mut storage = Arena::default();
        let key = key.value(&self.document.constants, &mut storage)?;
        self.held_row_index(id, key, &storage, hint)
    }

    pub fn mounted_rows(&self, key: Input<'_>, mut visit: impl FnMut(u32, u32) -> bool) -> Result<()> {
        if self.trust != Trust::App { return Err(Error::AccessDenied); }
        let mut storage = Arena::default();
        let key = key.value(&self.document.constants, &mut storage)?;
        let requested = Values { constants: &self.document.constants, arena: &storage };
        for (at, item) in self.instances().iter().enumerate() {
            if let (Some(parent), Some(value), Some(_)) = (item.parent, item.row_key, item.row_index)
                && row_edit::same(self.values(), value, requested, key, 0) == Some(true)
                && !visit(parent, at as u32)
            {
                break;
            }
        }
        Ok(())
    }

    pub(crate) fn held_row_index(&mut self, id: InstanceId, key: Value, storage: &Arena, hint: Option<u32>) -> Result<Option<u32>> {
        let list = self.frame.lists.get(&id).ok_or(Error::InvalidReference)?;
        let (items, count) = (list.items, list.count);
        let source = &self.frame.instances[list.instance as usize];
        let requested = Values { constants: &self.document.constants, arena: storage };
        for item in &self.instances()[list.instance as usize + 1..] {
            if item.parent.is_none_or(|p| p < list.instance) { break; }
            if item.parent == Some(list.instance) && item.row_key.is_some_and(|v| row_edit::same(self.values(), v, requested, key, 0) == Some(true)) {
                return Ok(item.row_index);
            }
        }
        let node = *self.document.tree.node(source.node).ok_or(Error::InvalidReference)?;
        let mut scope = source.locals.slice(&self.frame.locals).ok_or(Error::InvalidReference)?.to_vec();
        let mark = self.frame.arena.mark();
        let result = self.with_turn(|turn| {
            let requested = Values { constants: &turn.doc.constants, arena: storage };
            for i in hint.filter(|&i| i < count).into_iter().chain((0..count).filter(|i| Some(*i) != hint)) {
                turn.budget.charge(1)?;
                turn.state.reads.clear();
                let value = turn.row(node, items, i, &mut scope)?;
                if row_edit::same(turn.values(), value, requested, key, 0) == Some(true) {
                    return Ok(Some(i));
                }
            }
            Ok(None)
        });
        self.frame.arena.rewind(mark);
        result
    }
}
