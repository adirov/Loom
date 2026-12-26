use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use crate::{BinaryOp, ColorRef, Instr, Node, NodeKind, Prop, PropKey, PropValue, Value};

use super::exprs::location_of;
use super::{
    Codegen, CompileError, ComponentSlots, MAX_LOCALS, PRELUDE_BASE, Result, Scope, SlotBinding, error, refuse,
};
use crate::features::Kind;
use crate::syntax::{Arg, ArgValue, Component, Expr as Ast, Location, LoomType, Modifier, Stmt, TypeShape, View};

const IDENTITY_FIELDS: [&str; 2] = ["id", "key"];
const SCALAR_ELEMENT_TYPES: [&str; 6] = ["string", "int", "double", "number", "bool", "date"];
const MENU_POINT_NAMES: [&str; 5] = ["x", "y", "rootX", "rootY", "modifiers"];
const OPAQUE_SCREENS: [&str; 2] = ["Screen", "FillScreen"];
const MAX_SPANS: usize = 256;
const SCENE_VIEWS: [&str; 8] = ["Mesh", "Light", "Voxels", "Terrain", "Model", "GlyphGrass", "NavGrid", "Particles3D"];

#[derive(Clone, PartialEq)]
pub(super) enum LoopIdentity {
    Field(String),
    Position,
    Records,
    Dynamic,
    Reorderable,
    Value,
}

pub(super) fn dedupe(props: Vec<Prop>) -> Vec<Prop> {
    let mut seen = HashSet::new();
    let mut out: Vec<Prop> =
        props.into_iter().rev().filter(|p| p.key == PropKey::AppModifier || seen.insert(p.key)).collect();
    out.reverse();
    out
}

pub(super) fn is_binding(e: &Ast, scope: &Scope) -> bool {
    match e {
        Ast::Binding(..) => true,
        Ast::Ident(name, _) => scope.lookup_param(name).is_some_and(|(ast, s)| is_binding(&ast, &s)),
        _ => false,
    }
}

fn part_of_state(e: &Ast) -> Option<&str> {
    match e {
        Ast::Index(base, _) | Ast::Field(base, _, _) => match &**base {
            Ast::Binding(state, _) => Some(state),
            inner => part_of_state(inner),
        },
        _ => None,
    }
}

pub(super) fn binding_advice(kind: Option<NodeKind>, label: &str) -> String {
    let rule = format!(
        "{label}: takes $slot, a whole state slot, or a component parameter that was given one; a field or a list item cannot be bound"
    );
    let tail = match kind {
        Some(NodeKind::Toggle) => "; pass the value and change it in an action: Toggle(value: item.on).onTap { … }",
        Some(NodeKind::CheckBox) => "; pass the value and change it in an action: CheckBox(value: item.on).onTap { … }",
        Some(NodeKind::RadioButton) => {
            "; pass the value and change it in an action: RadioButton(value: item.on).onTap { … }"
        }
        Some(NodeKind::Slider) => {
            "; pass the value and change it in an action: Slider(item.level).onChange { … newValue … }"
        }
        Some(NodeKind::TextField | NodeKind::SearchField | NodeKind::TokenField | NodeKind::CodeField) => {
            "; keep the text in a slot of its own and copy it into the item in .onChange { … newValue … }"
        }
        Some(NodeKind::Segments) => {
            "; pass the value and change it in an action: Segments(titles: …, selected: item.mode).onChange { … newValue … }"
        }
        _ => "; pass the value as a plain argument and change it in .onChange { … newValue … }",
    };
    rule + tail
}

fn slots_for(children: &[View], scope: &Scope, loc: Location) -> Result<ComponentSlots> {
    let mut bindings: HashMap<String, SlotBinding> = HashMap::new();
    let mut content = Vec::new();
    for child in children {
        let View::Slot(name, arguments, Some(body), l) = child else {
            content.push(child.clone());
            continue;
        };
        let mut parameters: Vec<String> = Vec::new();
        for argument in arguments {
            let Ast::Ident(parameter, _) = argument else {
                return Err(error("slot parameters must be names", Some(*l)));
            };
            if parameters.contains(parameter) {
                return Err(error(format!("duplicate slot parameter {parameter}"), Some(*l)));
            }
            parameters.push(parameter.clone());
        }
        if bindings.contains_key(name) {
            return Err(error(format!("duplicate slot {name}"), Some(*l)));
        }
        bindings.insert(name.clone(), SlotBinding { parameters, body: body.clone() });
    }
    let unused: BTreeSet<String> = bindings.keys().cloned().collect();
    if !content.is_empty() {
        if bindings.contains_key("content") {
            return Err(error("use either trailing content or an explicit content slot", Some(loc)));
        }
        bindings.insert("content".into(), SlotBinding { parameters: vec![], body: content });
    }
    Ok(ComponentSlots { scope: scope.clone(), bindings, unused: unused.into() })
}

fn has_static_repeat_bound(items: &Ast) -> bool {
    match items {
        Ast::List(_) | Ast::Record(_) => true,
        Ast::Call(name, args, _) => match (name.as_str(), args.len()) {
            ("slice", 3) => {
                matches!((&args[1], &args[2]), (Ast::Literal(Value::Int(_)), Ast::Literal(Value::Int(_))))
                    || has_static_repeat_bound(&args[0])
            }
            ("filter" | "sortBy" | "map", 2) => has_static_repeat_bound(&args[0]),
            _ => false,
        },
        Ast::Ternary(_, yes, no) => has_static_repeat_bound(yes) && has_static_repeat_bound(no),
        _ => false,
    }
}

fn axis_of(
    args: &mut Vec<Arg>,
    vertical: NodeKind,
    horizontal: NodeKind,
    what: &str,
    loc: Location,
) -> Result<NodeKind> {
    let mut kind = vertical;
    let mut kept = Vec::new();
    for a in args.drain(..) {
        let labelled = a.label.as_deref() == Some("axis");
        let axis = match (&a.value, a.label.is_none() || labelled) {
            (ArgValue::Expr(Ast::EnumCase(v)), true) => v.clone(),
            (ArgValue::Expr(Ast::Literal(Value::String(v))), true) if labelled => v.to_string(),
            (ArgValue::Expr(_), true) if labelled => {
                return Err(error(format!("{what} axis must be .horizontal or .vertical"), Some(loc)));
            }
            _ => {
                kept.push(a);
                continue;
            }
        };
        kind = match axis.as_str() {
            "horizontal" => horizontal,
            "vertical" => vertical,
            _ => return Err(error(format!("{what} axis must be .horizontal or .vertical"), Some(loc))),
        };
    }
    *args = kept;
    Ok(kind)
}

fn collect_free_expr(names: &[&str], e: &Ast, bound: &HashSet<String>, found: &mut BTreeSet<String>) {
    match e {
        Ast::Ident(name, _) => {
            if names.contains(&name.as_str()) && !bound.contains(name) {
                found.insert(name.clone());
            }
        }
        Ast::Literal(_) | Ast::Binding(..) | Ast::EnumCase(_) => {}
        Ast::Interpolation(items) | Ast::List(items) => {
            items.iter().for_each(|i| collect_free_expr(names, i, bound, found))
        }
        Ast::Record(fields) => fields.iter().for_each(|f| collect_free_expr(names, &f.1, bound, found)),
        Ast::Unary(_, a) | Ast::Field(a, _, _) => collect_free_expr(names, a, bound, found),
        Ast::Binary(_, a, b) | Ast::Index(a, b) => {
            collect_free_expr(names, a, bound, found);
            collect_free_expr(names, b, bound, found);
        }
        Ast::Ternary(a, b, c) => {
            collect_free_expr(names, a, bound, found);
            collect_free_expr(names, b, bound, found);
            collect_free_expr(names, c, bound, found);
        }
        Ast::Call(_, args, _) => args.iter().for_each(|a| collect_free_expr(names, a, bound, found)),
        Ast::Lambda(params, body, _) => {
            let mut inner = bound.clone();
            inner.extend(params.iter().cloned());
            collect_free_expr(names, body, &inner, found);
        }
        Ast::Await { args, timeout, .. } => {
            args.iter().for_each(|a| collect_free_expr(names, a, bound, found));
            if let Some(t) = timeout {
                collect_free_expr(names, t, bound, found);
            }
        }
    }
}

fn collect_free(names: &[&str], stmts: &[Stmt], bound: &HashSet<String>, found: &mut BTreeSet<String>) {
    let mut bound = bound.clone();
    for s in stmts {
        match s {
            Stmt::Assign(_, e, _) | Stmt::Compound(_, _, e, _) | Stmt::Append(_, e, _) | Stmt::Remove(_, e, _) => {
                collect_free_expr(names, e, &bound, found);
            }
            Stmt::SetField(_, a, _, b, _) | Stmt::SetIndex(_, a, b, _) => {
                collect_free_expr(names, a, &bound, found);
                collect_free_expr(names, b, &bound, found);
            }
            Stmt::Emit(_, args, _) | Stmt::Host(_, args, _) | Stmt::CallAction { args, .. } => {
                args.iter().for_each(|a| collect_free_expr(names, a, &bound, found));
            }
            Stmt::Await { args, timeout, .. } => {
                args.iter().for_each(|a| collect_free_expr(names, a, &bound, found));
                if let Some(t) = timeout {
                    collect_free_expr(names, t, &bound, found);
                }
            }
            Stmt::Animate(_, body) => collect_free(names, body, &bound, found),
            Stmt::Timer { key, delay, body, .. } => {
                if let Some(k) = key {
                    collect_free_expr(names, k, &bound, found);
                }
                collect_free_expr(names, delay, &bound, found);
                collect_free(names, body, &bound, found);
            }
            Stmt::IfElse(c, a, b) => {
                collect_free_expr(names, c, &bound, found);
                collect_free(names, a, &bound, found);
                collect_free(names, b, &bound, found);
            }
            Stmt::Local { name, value, .. } => {
                collect_free_expr(names, value, &bound, found);
                bound.insert(name.clone());
            }
            Stmt::ForEach { item, index, items, body, .. } => {
                collect_free_expr(names, items, &bound, found);
                let mut inner = bound.clone();
                inner.insert(item.clone());
                if let Some(i) = index {
                    inner.insert(i.clone());
                }
                collect_free(names, body, &inner, found);
            }
            Stmt::TryCatch { body, error, catch_body, .. } => {
                collect_free(names, body, &bound, found);
                let mut inner = bound.clone();
                if let Some(e) = error {
                    inner.insert(e.clone());
                }
                collect_free(names, catch_body, &inner, found);
            }
            Stmt::Return(e, _) => {
                if let Some(e) = e {
                    collect_free_expr(names, e, &bound, found);
                }
            }
            Stmt::Toggle(..) | Stmt::CancelTimer(..) => {}
        }
    }
}

impl Codegen<'_> {
    pub(super) fn views(&mut self, list: &[View], scope: &Scope) -> Result<Vec<i32>> {
        self.spend(list.len(), None)?;
        let mut out = Vec::new();
        let mut i = 0;
        while i < list.len() {
            if !matches!(list[i], View::Local(..)) {
                out.extend(self.view(&list[i], scope)?);
                i += 1;
                continue;
            }
            let inner = scope.child();
            let mut props: Vec<Prop> = Vec::new();
            while i < list.len() && props.len() < 64 {
                let View::Local(name, e, l, declared) = &list[i] else { break };
                if let Some(declared) = declared {
                    self.validate_type(declared, Some(*l), &BTreeSet::new())?;
                    self.require_type(e, declared, &inner, Some(*l), 0)?;
                }
                if let Some((expression, closure_scope)) = self.closure(e, &inner) {
                    if !props.is_empty() {
                        break;
                    }
                    if scope.depth() >= 128 {
                        return Err(error("too many closure bindings", Some(*l)));
                    }
                    let binding = inner.child();
                    binding.set_param(name, expression, closure_scope);
                    out.extend(self.views(&list[i + 1..], &binding)?);
                    return Ok(out);
                }
                let inferred = match declared {
                    Some(t) => Some(t.clone()),
                    None if self.checks_types() => Some(self.type_of(e, &inner, 0)),
                    None => None,
                };
                if let Some(c) = self.constant(e, &inner)? {
                    inner.bind_constant(name, c, &self.constant_scope);
                } else {
                    if inner.local_count() >= MAX_LOCALS {
                        return Err(error(format!("more than {MAX_LOCALS} locals in scope"), Some(*l)));
                    }
                    let reference = self.expr_ref(e, &inner)?;
                    props.push(Prop::new(PropKey::Items, PropValue::Expr(reference)));
                    inner.bind_local(name, false);
                }
                inner.set_type(name, inferred);
                i += 1;
            }
            let rest = self.views(&list[i..], &inner)?;
            if props.is_empty() {
                out.extend(rest);
            } else if !rest.is_empty() {
                let mut node = Node::new(NodeKind::Bind, props, rest);
                node.locals = scope.local_count().clamp(0, 255) as u8;
                out.push(self.add(node));
            }
            return Ok(out);
        }
        Ok(out)
    }

    pub(super) fn modifier_target_locals(&self, index: i32, caller_locals: i32) -> i32 {
        let mut node = &self.nodes[index as usize];
        if node.kind != NodeKind::Bind {
            return caller_locals;
        }
        while node.children.len() == 1 && self.nodes[node.children[0] as usize].kind == NodeKind::Bind {
            node = &self.nodes[node.children[0] as usize];
        }
        i32::from(node.locals) + node.props.len() as i32
    }

    pub(super) fn modifier_target(&mut self, index: i32) -> i32 {
        let node = &self.nodes[index as usize];
        if node.kind != NodeKind::Bind {
            return index;
        }
        if node.children.len() == 1 {
            return self.modifier_target(node.children[0]);
        }
        let children = node.children.clone();
        let stack = self.add(Node::new(NodeKind::Vstack, vec![], children));
        self.nodes[index as usize].children = vec![stack];
        stack
    }

    fn view(&mut self, v: &View, scope: &Scope) -> Result<Vec<i32>> {
        match v {
            View::Local(..) => Ok(vec![]),
            View::Content => self.expand_slot("content", &[], Some(&[]), scope, None),
            View::Slot(name, arguments, fallback, loc) => {
                self.expand_slot(name, arguments, fallback.as_deref(), scope, Some(*loc))
            }
            View::Conditional(cond, then, otherwise) => {
                let then_children = self.views(then, scope)?;
                let mut children = vec![self.add(Node::new(NodeKind::Group, vec![], then_children))];
                if let Some(o) = otherwise {
                    let else_children = self.views(o, scope)?;
                    children.push(self.add(Node::new(NodeKind::Group, vec![], else_children)));
                }
                if let Some(c) = self.constant(cond, scope)? {
                    let pick = if c.is_truthy() { children.first() } else { children.get(1) };
                    return Ok(pick.map(|&p| self.nodes[p as usize].children.clone()).unwrap_or_default());
                }
                let condition = self.prop_value(cond, scope)?;
                Ok(vec![self.add(Node::new(
                    NodeKind::Conditional,
                    vec![Prop::new(PropKey::Condition, condition)],
                    children,
                ))])
            }
            View::ForEach { item, index, items, key, body, modifiers, loc } => {
                self.for_each(item, index.as_deref(), items, key.as_ref(), body, modifiers, *loc, scope)
            }
            View::Call { name, args, children, trailing_action, modifiers, loc } => {
                self.call_view(name, args, children.as_deref(), trailing_action.as_deref(), modifiers, *loc, scope)
            }
        }
    }

    fn for_each(
        &mut self,
        item: &str,
        index: Option<&str>,
        items: &Ast,
        key: Option<&Ast>,
        body: &[View],
        modifiers: &[Modifier],
        loc: Location,
        scope: &Scope,
    ) -> Result<Vec<i32>> {
        let inner = scope.child();
        let base = scope.local_count();
        inner.set_local(item, base);
        if self.checks_types() || self.infers_types() {
            inner.set_type(item, self.type_of(items, scope, 0).element().cloned());
        }
        if self.infers_types()
            && let Some(index) = index
        {
            inner.set_type(index, Some(LoomType::Named("int".into())));
        }
        inner.set_local(index.unwrap_or("@index"), base + 1);
        inner.set_local_count(base + 2);
        let reorderable = modifiers.iter().any(|m| m.name == "onMove");
        let first_expr = self.exprs.len();
        let lifted = -2 - self.lifted_loops;
        if reorderable {
            self.lifted_loops += 1;
            inner.set_lifted(base + 1, lifted);
            inner.set_type("lifted", Some(LoomType::Named("bool".into())));
        }
        let mut props = vec![Prop::new(PropKey::Items, self.prop_value(items, scope)?)];
        let identity = if key.is_none() { Some(self.loop_identity(items, scope, reorderable)) } else { None };
        if reorderable && identity.as_ref().is_some_and(|i| !matches!(i, LoopIdentity::Field(_))) {
            return Err(error(
                format!(
                    "a for loop with .onMove needs a key that follows its item: for {item} in … key {item}.id, or items with an id or key field"
                ),
                Some(loc),
            ));
        }
        let row_key = match key {
            Some(k) => Some(k.clone()),
            None => identity.as_ref().map(|i| default_loop_key(i, item, index.unwrap_or("@index"), loc)),
        };
        if let Some(k) = row_key {
            props.push(Prop::new(PropKey::Key, self.prop_value(&k, &inner)?));
        }
        for m in modifiers {
            let last = m.args.last();
            let (true, Some(Arg { value: ArgValue::Action(stmts), .. })) = (m.name == "onMove", last) else {
                return Err(error("a for loop takes only .onMove { … }", Some(m.loc)));
            };
            let mut exclusive = false;
            for a in &m.args[..m.args.len() - 1] {
                if a.label.as_deref() == Some("exclusive")
                    && let ArgValue::Expr(e) = &a.value
                    && let Some(Value::Bool(b)) = self.constant(e, scope)?
                {
                    exclusive = b;
                    continue;
                }
                let (Some("hold"), ArgValue::Expr(e)) = (a.label.as_deref(), &a.value) else {
                    return Err(error(".onMove takes only hold: and exclusive:", Some(m.loc)));
                };
                refuse(Kind::Modifier, "hold", Some(m.loc))?;
                props.push(Prop::new(PropKey::Hold, self.prop_value(e, scope)?));
            }
            let action_scope = self.action_scope(PropKey::OnMove, scope);
            let action = self.action(stmts, &action_scope, exclusive)?;
            props.push(Prop::new(PropKey::OnMove, PropValue::Action(action)));
        }
        let children = self.views(body, &inner)?;
        let mut node = Node::new(NodeKind::ForEach, props, children.clone());
        node.locals = base.clamp(0, 255) as u8;
        let is_dynamic = matches!(node.props[0].value, PropValue::Expr(_));
        let index_node = self.add(node);
        if reorderable {
            for e in &mut self.exprs[first_expr..] {
                for i in &mut e.code {
                    if *i == Instr::Lifted(base + 1, lifted) {
                        *i = Instr::Lifted(base + 1, index_node);
                    }
                }
            }
        }
        if self.lints {
            let imported = self.imported_file(scope);
            if loc.offset < PRELUDE_BASE || imported.is_some() {
                if is_dynamic && !has_static_repeat_bound(items) {
                    let collection = if let Ast::Ident(name, _) = items { name.as_str() } else { "items" };
                    let mut warning = error(
                        format!(
                            "This for loop builds every row at once and its collection has no compile-time bound. Use a List in a ScrollView (or HList, LazyGrid) for long data, or bound it with slice({collection}, 0, 50) using the largest count the design allows, not the length of your mock data"
                        ),
                        Some(loc),
                    );
                    warning.file = imported.clone();
                    self.dynamic_repeat_warnings.insert(index_node, warning);
                    if let Ast::Ident(name, _) = items {
                        let file = self.file.clone();
                        let constant_list = file.constant_names.contains(name)
                            && scope.lookup_local(name).is_none()
                            && scope.lookup_param(name).is_none()
                            && matches!(file.state.iter().find(|s| s.0 == *name).map(|s| &s.1), Some(Ast::List(_)))
                            && file.sources.iter().all(|s| s.slot != *name);
                        if let (true, Some(&slot)) = (constant_list, self.slots.get(name)) {
                            self.constant_repeat_slots.insert(index_node, slot);
                        }
                    }
                }
                if let Some(identity) = &identity
                    && let Some(mut warning) = self.positional_record_warning(identity, item, base, &children, loc)
                {
                    warning.file = imported;
                    self.append_loop_key_warning(warning);
                }
            }
        }
        Ok(vec![index_node])
    }

    fn call_view(
        &mut self,
        name: &str,
        args: &[Arg],
        children: Option<&[View]>,
        trailing: Option<&[Stmt]>,
        modifiers: &[Modifier],
        loc: Location,
        scope: &Scope,
    ) -> Result<Vec<i32>> {
        self.spend(1, Some(loc))?;
        let linked = self.symbol(name, scope.module());
        let from_prelude = scope.module() != 0 && !self.file.components.contains_key(&linked);
        let component = if from_prelude {
            self.modules.as_ref().and_then(|m| m.prelude.get(name).cloned())
        } else {
            self.file.components.get(&linked).cloned()
        };
        if let Some(component) = component {
            if OPAQUE_SCREENS.contains(&name)
                && (from_prelude || self.prelude_components.contains(&linked))
                && self.clear_background()
            {
                return Err(error(
                    format!(
                        "{name} paints .background over the whole view, so a document with meta background = \"clear\" hides what is under it. Use a bare ZStack or VStack with .fillWidth().fillHeight()"
                    ),
                    Some(loc),
                ));
            }
            let module = self.origin(&linked);
            return self.expand(&component, args, children, modifiers, scope, loc, module);
        }
        if self.in_3d || SCENE_VIEWS.contains(&name) {
            refuse(Kind::View, name, Some(loc))?;
            if let Some(out) = self.node_3d(name, args, children, trailing, modifiers, scope, loc)? {
                return Ok(out);
            }
        }
        match name {
            "Tilemap" => refuse(Kind::Language, "tilemap", Some(loc))?,
            "Sprite" => refuse(Kind::Language, "spritesheet", Some(loc))?,
            _ => refuse(Kind::View, name, Some(loc))?,
        }
        let Some(mut kind) = NodeKind::named(name) else {
            return Err(error(format!("unknown view {name}"), Some(loc)));
        };
        let mut args = args.to_vec();
        if kind == NodeKind::List {
            kind = axis_of(&mut args, NodeKind::List, NodeKind::Hlist, "List", loc)?;
        }
        if name == "LazyGrid" || name == "LazyVGrid" {
            if let Some(first) = args.iter().position(|a| a.label.is_none())
                && matches!(args[first].value, ArgValue::Expr(_))
            {
                args[first].label = Some("columns".into());
            }
            let has_columns = args.iter().any(|a| matches!(a.label.as_deref(), Some("columns" | "minCellWidth")));
            if kind != NodeKind::List || !has_columns {
                return Err(error(format!("{name} needs columns: or minCellWidth:"), Some(loc)));
            }
        }
        if kind == NodeKind::Scroll {
            kind = axis_of(&mut args, NodeKind::Scroll, NodeKind::Hscroll, "ScrollView", loc)?;
            if kind == NodeKind::Scroll && args.iter().any(|a| a.label.as_deref() == Some("reveal")) {
                return Err(error("reveal: needs ScrollView(.horizontal)", Some(loc)));
            }
        }
        let mut modifiers = modifiers.to_vec();
        for m in &modifiers {
            refuse(Kind::Modifier, &m.name, Some(m.loc))?;
            refuse(Kind::Modifier, &format!("{name}.{}", m.name), Some(m.loc))?;
        }
        if kind == NodeKind::Scene3D
            && let Some(at) = modifiers.iter().position(|m| m.name == "hoverPaused")
        {
            let m = modifiers.remove(at);
            if m.args.len() > 1
                || m.args.first().is_some_and(|a| a.label.is_some())
                || args.iter().any(|a| a.label.as_deref() == Some("hoverPaused"))
            {
                return Err(error("Scene3D takes one .hoverPaused(bool)", Some(m.loc)));
            }
            let value = match m.args.first().map(|a| &a.value) {
                Some(ArgValue::Expr(e)) => e.clone(),
                _ => Ast::Literal(Value::Bool(true)),
            };
            args.push(Arg { label: Some("hoverPaused".into()), value: ArgValue::Expr(value) });
        }
        let mut props: Vec<Prop> = Vec::new();
        let mut child_indices: Vec<i32> = Vec::new();
        let mut plain = args.clone();
        if name == "Pager" {
            props.push(Prop::new(PropKey::Pager, PropValue::Constant(Value::Bool(true))));
            plain.clear();
            for a in &args {
                let (Some("selection"), ArgValue::Expr(e)) = (a.label.as_deref(), &a.value) else {
                    return Err(error(
                        "Pager takes selection: $page (or a value with .onChange) and its pages as children",
                        Some(loc),
                    ));
                };
                if is_binding(e, scope) {
                    props.push(Prop::new(PropKey::Binding, self.binding_slot(e, loc, Some(scope), None)?));
                } else {
                    props.push(Prop::new(PropKey::Value, self.prop_value(e, scope)?));
                }
            }
        }
        let scene = kind == NodeKind::Scene3D && self.is_scene_3d(&args);
        if scene {
            props.push(self.scene_3d_props(&args, scope, loc)?);
            plain.clear();
        } else if kind == NodeKind::Scene3D {
            let mut fields = Vec::new();
            plain.clear();
            for a in &args {
                match &a.value {
                    ArgValue::Expr(e) => {
                        fields.push((a.label.clone().unwrap_or_else(|| "perspective".into()), e.clone()))
                    }
                    ArgValue::Action(_) => plain.push(a.clone()),
                }
            }
            if !fields.is_empty() {
                props.push(Prop::new(PropKey::Transform, self.prop_value(&Ast::Record(fields), scope)?));
            }
        }
        let mut button_exclusive = false;
        if kind == NodeKind::Button
            && let Some(idx) = plain.iter().position(|a| a.label.as_deref() == Some("exclusive"))
        {
            let value = match &plain[idx].value {
                ArgValue::Expr(e) => self.constant(e, scope)?,
                ArgValue::Action(_) => None,
            };
            let Some(Value::Bool(b)) = value else {
                return Err(error("exclusive: must be a constant Bool", Some(loc)));
            };
            button_exclusive = b;
            plain.remove(idx);
        }
        for a in &plain {
            self.positional(kind, a, &mut props, &mut child_indices, scope, loc, button_exclusive)?;
        }
        if let Some(t) = trailing {
            let action = self.action(t, scope, button_exclusive)?;
            props.push(Prop::new(PropKey::OnTap, PropValue::Action(action)));
        }
        if let Some(c) = children {
            if kind == NodeKind::Text {
                let spans = self.spans(c)?;
                props.push(Prop::new(PropKey::Spans, self.prop_value(&spans, scope)?));
            } else {
                let (was, had_panels) = (self.in_3d, self.panel_3d);
                self.in_3d = scene;
                self.panel_3d = false;
                let result = self.views(c, scope);
                let panels = self.panel_3d;
                self.in_3d = was;
                self.panel_3d = had_panels || panels;
                child_indices.extend(result?);
                if scene && panels {
                    props.push(Prop::new(PropKey::Panel3d, PropValue::Constant(Value::Bool(true))));
                }
            }
        }
        let split = modifiers.iter().position(|m| m.views.is_some()).unwrap_or(modifiers.len());
        self.lint_frame_padding(&modifiers[..split]);
        let titled = kind == NodeKind::Button && plain.iter().any(|a| a.label.is_none());
        if titled {
            for m in titled_button_style(&modifiers[..split], loc) {
                self.modifier(&m, &mut props, scope)?;
            }
            self.lint_titled_button_ink(&modifiers[..split], loc, scope);
        }
        for m in &modifiers[..split] {
            self.modifier(m, &mut props, scope)?;
        }
        self.lint_text_transition(&modifiers[..split], kind, name, titled, scope);
        check_tap_point(kind, &props, loc)?;
        check_secret_field(kind, &props, loc)?;
        check_secret_text(kind, &props, loc)?;
        check_flips(kind, &props, loc)?;
        check_scroll_insets(kind, &props, loc)?;
        let mut index = self.add(Node::new(kind, dedupe(props), child_indices));
        if split < modifiers.len() {
            index = self.masked(index, &modifiers[split..], scope)?;
        }
        Ok(vec![index])
    }

    fn clear_background(&self) -> bool {
        self.file
            .meta
            .iter()
            .any(|m| m.key == "background" && matches!(&m.value, Ast::Literal(Value::String(v)) if &**v == "clear"))
    }

    fn spans(&mut self, children: &[View]) -> Result<Ast> {
        let mut items = Vec::new();
        for child in children {
            let View::Call { name, args, children: None, trailing_action: None, modifiers, loc } = child else {
                return Err(error("Text { … } takes only Span(\"…\") children", None));
            };
            if name != "Span" {
                return Err(error("Text { … } takes only Span(\"…\") children", None));
            }
            let text = match (args.len(), args.first().map(|a| &a.value)) {
                (1, Some(ArgValue::Expr(text))) => text.clone(),
                _ => return Err(error("Span takes one text argument", Some(*loc))),
            };
            let mut fields: Vec<(String, Ast)> = vec![("text".into(), text)];
            let truthy = || Ast::Literal(Value::Bool(true));
            for raw in modifiers {
                let m = color_modifier(raw)?.unwrap_or_else(|| raw.clone());
                let name = if m.name == "fill" { "background" } else { m.name.as_str() };
                refuse(Kind::Modifier, &format!("Span.{name}"), Some(m.loc))?;
                let mut values: Vec<(Option<String>, Ast)> = Vec::new();
                for a in &m.args {
                    let ArgValue::Expr(e) = &a.value else {
                        return Err(error("Span modifiers take values", Some(m.loc)));
                    };
                    values.push((a.label.clone(), e.clone()));
                }
                let value = values.first().map(|v| v.1.clone());
                let needs = |what: &str| error(format!(".{} needs {what}", m.name), Some(m.loc));
                let mut push = |k: &str, v: Ast| fields.push((k.to_owned(), v));
                match m.name.as_str() {
                    "bold" => push("weight", Ast::Literal(Value::string("bold"))),
                    "italic" => push("italic", value.unwrap_or_else(truthy)),
                    "monospaced" | "mono" => push("mono", value.unwrap_or_else(truthy)),
                    "rounded" => push("rounded", value.unwrap_or_else(truthy)),
                    "code" => {
                        push("code", truthy());
                        push("mono", truthy());
                        push("background", Ast::Literal(Value::string(&code_fill())));
                    }
                    "fontWeight" | "weight" => push("weight", value.ok_or_else(|| needs("a weight"))?),
                    "fontSize" | "size" => push("size", value.ok_or_else(|| needs("a size"))?),
                    "font" => {
                        for (label, v) in values {
                            match label.as_deref() {
                                Some("size") => push("size", v),
                                Some("weight") => push("weight", v),
                                _ => return Err(error("Span .font takes size: and weight:", Some(m.loc))),
                            }
                        }
                    }
                    "color" | "foreground" => push("color", value.ok_or_else(|| needs("a colour"))?),
                    "background" | "fill" => {
                        push("background", value.ok_or_else(|| needs("a colour"))?);
                        if let Some(pad) = values.iter().find(|v| v.0.as_deref() == Some("padding")) {
                            push("backgroundPadding", pad.1.clone());
                        }
                    }
                    "badge" => {
                        let Some(v) = value else { return Err(error(".badge needs a colour", Some(m.loc))) };
                        push("background", v);
                        push("badge", truthy());
                    }
                    "strikethrough" => push("strike", value.unwrap_or_else(truthy)),
                    "underline" => push("underline", value.unwrap_or_else(truthy)),
                    "spoiler" => push("spoiler", value.unwrap_or_else(truthy)),
                    "emoji" => {
                        push("emoji", value.ok_or_else(|| error(".emoji needs a custom emoji id", Some(m.loc)))?)
                    }
                    "image" => push("image", value.ok_or_else(|| error(".image needs an image name", Some(m.loc)))?),
                    "link" => push("link", value.ok_or_else(|| error(".link needs a target", Some(m.loc)))?),
                    _ => return Err(error(format!("Span has no modifier .{}", m.name), Some(m.loc))),
                }
            }
            let mut seen = HashSet::new();
            let mut kept: Vec<(String, Ast)> = fields.into_iter().rev().filter(|f| seen.insert(f.0.clone())).collect();
            kept.reverse();
            items.push(Ast::Record(kept));
        }
        if items.len() > MAX_SPANS {
            return Err(error(format!("a Text with more than {MAX_SPANS} spans"), None));
        }
        Ok(Ast::List(items))
    }

    fn expand(
        &mut self,
        comp: &Component,
        args: &[Arg],
        children: Option<&[View]>,
        modifiers: &[Modifier],
        scope: &Scope,
        loc: Location,
        module: i32,
    ) -> Result<Vec<i32>> {
        if self.expansion_depth >= 32 {
            return Err(error(format!("component {} expands too deeply", comp.name), Some(loc)));
        }
        self.expansion("component", &comp.name, Some(loc))?;
        self.spend(comp.params.len() + args.len(), Some(loc))?;
        self.expansion_depth += 1;
        let result = self.expand_inner(comp, args, children, modifiers, scope, loc, module);
        self.expansion_depth -= 1;
        result
    }

    fn expand_inner(
        &mut self,
        comp: &Component,
        args: &[Arg],
        children: Option<&[View]>,
        modifiers: &[Modifier],
        scope: &Scope,
        loc: Location,
        module: i32,
    ) -> Result<Vec<i32>> {
        let inner = Scope::component(module);
        inner.set_local_count(scope.local_count());
        let mut positional_index = 0;
        let positional: Vec<&Arg> = args.iter().filter(|a| a.label.is_none()).collect();
        let mut labels = HashSet::new();
        for label in args.iter().filter_map(|a| a.label.as_ref()) {
            if !comp.params.iter().any(|p| p.0 == *label) {
                return Err(error(format!("unknown parameter {label} for {}", comp.name), Some(loc)));
            }
            if !labels.insert(label.clone()) {
                return Err(error(format!("duplicate argument {label}"), Some(loc)));
            }
        }
        for (pname, default) in &comp.params {
            let mut value: Option<Ast> = None;
            if let Some(a) = args.iter().find(|a| a.label.as_deref() == Some(pname)) {
                let ArgValue::Expr(e) = &a.value else {
                    return Err(error(format!("parameter {pname} needs a value"), Some(loc)));
                };
                value = Some(e.clone());
            } else if let Some(Arg { value: ArgValue::Expr(e), .. }) = positional.get(positional_index) {
                value = Some(e.clone());
                positional_index += 1;
            }
            if let Some(v) = &value {
                if let Some(ty) = comp.param_types.get(pname) {
                    self.require_type(v, ty, scope, Some(loc), 0)?;
                }
                inner.set_param(pname, v.clone(), scope.clone());
            } else if let Some(d) = default {
                let defaults = Scope::root(module);
                defaults.set_params(inner.params());
                defaults.set_local_types(inner.local_types());
                if let Some(ty) = comp.param_types.get(pname) {
                    self.require_type(d, ty, &defaults, Some(loc), 0)?;
                }
                inner.set_param(pname, d.clone(), defaults);
            } else {
                return Err(error(format!("missing argument {pname} for {}", comp.name), Some(loc)));
            }
            let ty = match comp.param_types.get(pname) {
                Some(t) => Some(t.clone()),
                None if self.checks_types() => value.as_ref().map(|v| self.type_of(v, scope, 0)),
                None => None,
            };
            inner.set_type(pname, ty);
        }
        if module == 0 {
            inner.set_caller(scope.clone());
        }
        if positional_index != positional.len() {
            return Err(error(format!("too many arguments for {}", comp.name), Some(loc)));
        }
        if let Some(children) = children {
            inner.set_slots(Some(Rc::new(slots_for(children, scope, loc)?)));
        }
        let user = self.notes.as_mut().map(|n| {
            let user = n.user;
            if loc.offset < PRELUDE_BASE {
                n.user = Some(loc);
            }
            user
        });
        let mut out = self.views(&comp.body, &inner)?;
        if let (Some(notes), Some(user)) = (&mut self.notes, user) {
            notes.user = user;
        }
        if let Some(slots) = inner.slots_in_scope()
            && let Some(name) = slots.unused.borrow().iter().next()
        {
            return Err(error(format!("unknown slot {name} for {}", comp.name), Some(loc)));
        }
        if !modifiers.is_empty() {
            for m in modifiers {
                refuse(Kind::Modifier, &m.name, Some(m.loc))?;
            }
            if out.len() != 1 {
                out = vec![self.add(Node::new(NodeKind::Vstack, vec![], out))];
            }
            let split = modifiers.iter().position(|m| m.views.is_some()).unwrap_or(modifiers.len());
            let target_locals = self.modifier_target_locals(out[0], scope.local_count());
            let target = self.modifier_target(out[0]);
            let mut node = self.nodes[target as usize].clone();
            self.lint_frame_padding(&modifiers[..split]);
            let mut added: Vec<(String, Vec<Prop>)> = Vec::new();
            let modifier_scope = if target_locals > scope.local_count() { scope.child() } else { scope.clone() };
            if !modifier_scope.same(scope) {
                modifier_scope.set_local_count(target_locals);
            }
            for m in &modifiers[..split] {
                let before = node.props.len();
                self.modifier(m, &mut node.props, &modifier_scope)?;
                if node.kind.is_transparent() {
                    added.push((m.name.clone(), node.props[before..].to_vec()));
                }
            }
            if !added.is_empty() {
                self.lint_transparent_modifiers(&added, &node.props, &comp.name, node.kind, scope, loc);
            }
            check_tap_point(node.kind, &node.props, loc)?;
            check_secret_field(node.kind, &node.props, loc)?;
            check_secret_text(node.kind, &node.props, loc)?;
            check_flips(node.kind, &node.props, loc)?;
            check_scroll_insets(node.kind, &node.props, loc)?;
            node.props = dedupe(node.props);
            self.nodes[target as usize] = node;
            if split < modifiers.len() {
                out = vec![self.masked(out[0], &modifiers[split..], scope)?];
            }
        }
        Ok(out)
    }

    fn masked(&mut self, index: i32, modifiers: &[Modifier], scope: &Scope) -> Result<i32> {
        let Some(first) = modifiers.first() else { return Ok(index) };
        let Some(views) = &first.views else { return Ok(index) };
        let content = self.views(views, scope)?;
        let mask = self.add(Node::new(
            NodeKind::Zstack,
            vec![Prop::new(PropKey::MaskContent, PropValue::Constant(Value::Bool(true)))],
            content,
        ));
        let rest = &modifiers[1..];
        let split = rest.iter().position(|m| m.views.is_some()).unwrap_or(rest.len());
        let mut props = vec![Prop::new(PropKey::Mask, PropValue::Constant(Value::string("content")))];
        for m in &rest[..split] {
            self.modifier(m, &mut props, scope)?;
        }
        let wrapper = self.add(Node::new(NodeKind::Zstack, dedupe(props), vec![index, mask]));
        if split < rest.len() { self.masked(wrapper, &rest[split..], scope) } else { Ok(wrapper) }
    }

    fn positional(
        &mut self,
        kind: NodeKind,
        arg: &Arg,
        props: &mut Vec<Prop>,
        children: &mut Vec<i32>,
        scope: &Scope,
        loc: Location,
        exclusive: bool,
    ) -> Result<()> {
        let e = match &arg.value {
            ArgValue::Action(stmts) => {
                let Some(key) = argument_action_key(arg.label.as_deref()) else {
                    return Err(error(unknown_action_argument(arg.label.as_deref().unwrap_or("")), Some(loc)));
                };
                return self.action_prop(key, stmts, scope, exclusive, props);
            }
            ArgValue::Expr(e) => e,
        };
        use NodeKind as K;
        if let Some(label) = arg.label.as_deref() {
            let mut put = |this: &mut Self, key: PropKey| -> Result<()> {
                let value = this.prop_value(e, scope)?;
                props.push(Prop::new(key, value));
                Ok(())
            };
            match (kind, label) {
                (K::TextField, "text")
                | (K::SearchField, "text")
                | (K::TokenField, "text")
                | (K::Slider, "value")
                | (K::Toggle | K::CheckBox | K::RadioButton, "isOn")
                | (K::CodeField, "code")
                | (_, "binding") => {
                    let value = self.binding_slot(e, loc, Some(scope), Some(binding_advice(Some(kind), label)))?;
                    props.push(Prop::new(PropKey::Binding, value));
                }
                (K::Vstack | K::Hstack | K::Zstack, "alignment") => put(self, PropKey::Align)?,
                (K::Hscroll, "reveal") => put(self, PropKey::Text)?,
                (K::Scroll | K::Hscroll, "offset") => {
                    let value =
                        self.slot_target(e, "offset: takes a state binding: ScrollView(offset: $y)", loc, scope)?;
                    props.push(Prop::new(PropKey::ScrollBinding, value));
                }
                (K::Hscroll, "wheel") => {
                    refuse(Kind::Modifier, "ScrollView.wheel", Some(loc))?;
                    if !matches!(e, Ast::Literal(Value::String(s)) if &**s == "horizontal") {
                        return Err(error("wheel: must be \"horizontal\"", Some(loc)));
                    }
                    props.push(Prop::new(PropKey::StripWheel, PropValue::Constant(Value::Bool(true))));
                }
                (K::CheckBox, "mixed") => put(self, PropKey::Markers)?,
                (K::FireTimer, "deadline") => put(self, PropKey::Value)?,
                (K::FireTimer, "timeout") => put(self, PropKey::MaxValue)?,
                (K::FireTimer, "colors") => put(self, PropKey::Steps)?,
                (K::FireTimer, "disc") => put(self, PropKey::Inset)?,
                (K::ColorPicker, "color") => put(self, PropKey::Markers)?,
                (K::TimePicker, "time") => put(self, PropKey::Markers)?,
                (K::FireTimer, "paused") => put(self, PropKey::Hold)?,
                (K::FireTimer, "sparksWhilePaused") => put(self, PropKey::Markers)?,
                (K::CodeField, "count") => put(self, PropKey::Columns)?,
                (K::TokenField, "tokens") => put(self, PropKey::Steps)?,
                (K::TokenField, "failed") => put(self, PropKey::Markers)?,
                (K::Waveform, "from") => put(self, PropKey::MinValue)?,
                (K::Waveform, "to") => put(self, PropKey::MaxValue)?,
                (K::Waveform, "outside") => put(self, PropKey::OffTint)?,
                (K::Waveform, "played") => put(self, PropKey::Tint)?,
                _ => {
                    let Some(key) = PropKey::named(label) else {
                        return Err(error(format!("unknown argument {label}"), Some(loc)));
                    };
                    let value = self.prop_value(e, scope)?;
                    self.lint_theme(key, &value, e, scope, loc);
                    props.push(Prop::new(key, value));
                }
            }
            return Ok(());
        }
        if matches!(e, Ast::Binding(..)) {
            let value = self.binding_slot(e, loc, Some(scope), None)?;
            props.push(Prop::new(PropKey::Binding, value));
            return Ok(());
        }
        let key = match kind {
            K::Text => PropKey::Text,
            K::Image | K::Media | K::Particles => PropKey::Image,
            K::TextField | K::SearchField | K::TokenField => PropKey::Placeholder,
            K::Progress | K::Slider | K::StepSlider => PropKey::Value,
            K::Grid => PropKey::Columns,
            K::RadialProgress => PropKey::Text,
            K::InfiniteProgress => PropKey::Progress,
            K::VoiceBlob => PropKey::Value,
            K::Waveform => PropKey::Peaks,
            K::PieChart => PropKey::Steps,
            K::Rect => PropKey::PathData,
            K::Vstack | K::Hstack | K::Zstack | K::List | K::Hlist | K::Wrap => PropKey::Spacing,
            K::Button | K::Toggle => {
                let mut label_props = vec![Prop::new(PropKey::Text, self.prop_value(e, scope)?)];
                if kind == K::Button {
                    label_props.push(Prop::new(PropKey::LineLimit, PropValue::Constant(Value::Int(1))));
                }
                children.push(self.add(Node::new(K::Text, label_props, vec![])));
                return Ok(());
            }
            _ => return Err(error(format!("{} takes no positional arguments", kind.name()), Some(loc))),
        };
        let value = self.prop_value(e, scope)?;
        props.push(Prop::new(key, value));
        Ok(())
    }

    pub(super) fn binding_slot(
        &mut self,
        e: &Ast,
        loc: Location,
        scope: Option<&Scope>,
        advice: Option<String>,
    ) -> Result<PropValue> {
        if let (Ast::Ident(name, _) | Ast::Binding(name, _), Some(scope)) = (e, scope)
            && let Some((ast, s)) = scope.lookup_param(name)
        {
            return self.binding_slot(&ast, loc, Some(&s), advice);
        }
        let rule = advice.unwrap_or_else(|| binding_advice(None, "binding"));
        if let Some(state) = part_of_state(e) {
            return Err(error(
                format!("a control binds a whole state, not a part of {state}"),
                location_of(e).or(Some(loc)),
            ));
        }
        let Ast::Binding(name, l) = e else {
            return Err(error(format!("expected a $binding: {rule}"), location_of(e).or(Some(loc))));
        };
        let Some(&slot) = self.slots.get(name) else {
            return Err(error(format!("unknown state {name}: {rule}"), Some(*l)));
        };
        Ok(PropValue::Binding(slot))
    }

    pub(super) fn slot_target(&mut self, e: &Ast, message: &str, loc: Location, scope: &Scope) -> Result<PropValue> {
        if is_binding(e, scope)
            && let PropValue::Binding(slot) = self.binding_slot(e, loc, Some(scope), None)?
        {
            return Ok(PropValue::Constant(Value::Int(i64::from(slot))));
        }
        Err(error(message, Some(loc)))
    }

    fn expand_slot(
        &mut self,
        name: &str,
        arguments: &[Ast],
        fallback: Option<&[View]>,
        scope: &Scope,
        loc: Option<Location>,
    ) -> Result<Vec<i32>> {
        if loc.is_some() && !scope.in_component() {
            return Err(error(format!("slot {name} must be inside a component"), loc));
        }
        let slots = scope.slots_in_scope();
        let Some((slots, (parameters, body))) = slots.and_then(|s| {
            let binding = s.bindings.get(name).map(|b| (b.parameters.clone(), b.body.clone()));
            binding.map(|b| (s, b))
        }) else {
            let Some(fallback) = fallback else { return Err(error(format!("missing slot {name}"), loc)) };
            return self.views(fallback, scope);
        };
        self.expansion("slot", name, loc)?;
        slots.unused.borrow_mut().remove(name);
        if parameters.len() != arguments.len() {
            return Err(error(format!("slot {name} takes {} parameters", arguments.len()), loc));
        }
        if arguments.is_empty() && slots.scope.local_count() == scope.local_count() {
            return self.views(&body, &slots.scope);
        }
        let inner = slots.scope.child();
        inner.set_local_count(scope.local_count());
        for (parameter, argument) in parameters.iter().zip(arguments) {
            inner.set_param(parameter, argument.clone(), scope.clone());
        }
        self.views(&body, &inner)
    }

    fn bound_type(&self, props: &[Prop]) -> Option<LoomType> {
        let bound = props.iter().find_map(|p| match (p.key, &p.value) {
            (PropKey::Binding, PropValue::Binding(slot)) => Some(*slot),
            _ => None,
        })?;
        let (name, _, loc) = self.file.state.get(bound as usize)?;
        Some(self.type_of(&Ast::Ident(name.clone(), *loc), &Scope::root(0), 0))
    }

    pub(super) fn action_prop(
        &mut self,
        key: PropKey,
        stmts: &[Stmt],
        scope: &Scope,
        exclusive: bool,
        props: &mut Vec<Prop>,
    ) -> Result<()> {
        let free = if key == PropKey::OnMenu || key == PropKey::OnTap {
            self.free_menu_point_names(stmts, scope)?
        } else {
            BTreeSet::new()
        };
        if free.is_empty() {
            let action_scope = self.action_scope(key, scope);
            if key == PropKey::OnChange && self.notes.is_some() {
                action_scope.set_type("newValue", self.bound_type(props));
            }
            let action = self.action(stmts, &action_scope, exclusive)?;
            props.push(Prop::new(key, PropValue::Action(action)));
            return Ok(());
        }
        let inner = scope.child();
        for (i, name) in MENU_POINT_NAMES.iter().enumerate() {
            if free.contains(*name) {
                inner.set_local(name, scope.local_count() + i as i32);
            }
        }
        if self.notes.is_some() {
            for name in MENU_POINT_NAMES.iter().filter(|name| free.contains(**name)) {
                let ty = if *name == "modifiers" {
                    super::modifiers::modifiers_type()
                } else {
                    LoomType::Named("double".into())
                };
                inner.set_type(name, Some(ty));
            }
        }
        inner.set_local_count(scope.local_count() + MENU_POINT_NAMES.len() as i32);
        let action = self.action(stmts, &inner, exclusive)?;
        props.push(Prop::new(key, PropValue::Action(action)));
        let point = if key == PropKey::OnMenu { PropKey::MenuPoint } else { PropKey::TapPoint };
        props.push(Prop::new(point, PropValue::Constant(Value::Bool(true))));
        Ok(())
    }

    fn free_menu_point_names(&mut self, stmts: &[Stmt], scope: &Scope) -> Result<BTreeSet<String>> {
        let mut found = BTreeSet::new();
        collect_free(&MENU_POINT_NAMES, stmts, &HashSet::new(), &mut found);
        let mut free = BTreeSet::new();
        for name in found {
            if scope.lookup_local(&name).is_some() || scope.lookup_param(&name).is_some() {
                continue;
            }
            if scope.module() == 0 && self.slots.contains_key(&name) {
                continue;
            }
            let mut scratch = Vec::new();
            if self.emit_module_constant(&name, scope, &mut scratch).unwrap_or(false) {
                continue;
            }
            free.insert(name);
        }
        Ok(free)
    }

    fn loop_identity(&self, items: &Ast, scope: &Scope, reorderable: bool) -> LoopIdentity {
        let identity = self.loop_identity_of(items, scope);
        if !reorderable {
            return identity;
        }
        let identity = match (identity, items) {
            (LoopIdentity::Dynamic, Ast::Ident(name, _))
                if scope.lookup_local(name).is_none() && scope.lookup_param(name).is_none() =>
            {
                match self.file.state.iter().find(|s| s.0 == *name).map(|s| &s.1) {
                    Some(Ast::List(elements)) if !elements.is_empty() => literal_identity(elements),
                    _ => LoopIdentity::Dynamic,
                }
            }
            (identity, _) => identity,
        };
        match identity {
            LoopIdentity::Field(_) => identity,
            LoopIdentity::Dynamic | LoopIdentity::Reorderable => LoopIdentity::Reorderable,
            LoopIdentity::Position | LoopIdentity::Records | LoopIdentity::Value => LoopIdentity::Value,
        }
    }

    fn loop_identity_of(&self, items: &Ast, scope: &Scope) -> LoopIdentity {
        match items {
            Ast::List(elements) if !elements.is_empty() => return literal_identity(elements),
            Ast::Call(name, _, _) if name == "range" => return LoopIdentity::Position,
            _ => {}
        }
        let ty = self.type_of(items, scope, 0);
        let Some(LoomType::Named(name)) = ty.element().map(|e| e.unwrapped()) else { return LoopIdentity::Dynamic };
        if let Some(declaration) = self.file.types.get(name) {
            let TypeShape::Record(fields) = &declaration.shape else { return LoopIdentity::Position };
            return IDENTITY_FIELDS
                .iter()
                .find(|f| fields.contains_key(**f))
                .map_or(LoopIdentity::Records, |f| LoopIdentity::Field((*f).into()));
        }
        if SCALAR_ELEMENT_TYPES.contains(&name.as_str()) { LoopIdentity::Position } else { LoopIdentity::Dynamic }
    }

    fn positional_record_warning(
        &self,
        identity: &LoopIdentity,
        item: &str,
        local: i32,
        children: &[i32],
        loc: Location,
    ) -> Option<CompileError> {
        match identity {
            LoopIdentity::Field(_) | LoopIdentity::Position | LoopIdentity::Reorderable | LoopIdentity::Value => {
                return None;
            }
            LoopIdentity::Records => {}
            LoopIdentity::Dynamic => {
                let reads = self.fields_read(local, children);
                if reads.is_empty() || IDENTITY_FIELDS.iter().any(|f| reads.contains(*f)) {
                    return None;
                }
            }
        }
        if !self.moves_or_animates(children) {
            return None;
        }
        let mut warning = error(
            format!(
                "for {item} in …: records without an id field are keyed by position, and these rows move or animate. Add `key {item}.<field>` with a field that stays the same while the row's values change, or `for {item}, i in … key i` to keep keying by position."
            ),
            Some(loc),
        );
        warning.strict = true;
        Some(warning)
    }

    fn append_loop_key_warning(&mut self, warning: CompileError) {
        let duplicate = self
            .warnings
            .iter()
            .any(|w| w.strict && w.line == warning.line && w.column == warning.column && w.file == warning.file);
        if !duplicate {
            self.warnings.push(warning);
        }
    }

    fn subtree_nodes(&self, roots: &[i32]) -> Vec<&Node> {
        let mut out = Vec::new();
        let mut pending = roots.to_vec();
        let mut seen = HashSet::new();
        while let Some(index) = pending.pop() {
            if index < 0 || index as usize >= self.nodes.len() || !seen.insert(index) {
                continue;
            }
            let node = &self.nodes[index as usize];
            out.push(node);
            pending.extend(&node.children);
        }
        out
    }

    fn fields_read(&self, local: i32, roots: &[i32]) -> HashSet<String> {
        let mut fields = HashSet::new();
        for node in self.subtree_nodes(roots) {
            for prop in &node.props {
                let PropValue::Expr(x) = prop.value else { continue };
                let Some(expr) = self.exprs.get(x as usize) else { continue };
                let code = &expr.code;
                for (i, instruction) in code.iter().enumerate() {
                    match instruction {
                        Instr::LocalField(l, name) if *l == local => {
                            fields.insert(name.to_string());
                        }
                        Instr::Local(l) if *l == local => {
                            if let Some(Instr::Field(name)) = code.get(i + 1) {
                                fields.insert(name.to_string());
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        fields
    }

    fn moves_or_animates(&self, roots: &[i32]) -> bool {
        use PropKey::*;
        self.subtree_nodes(roots).iter().any(|node| {
            node.props.iter().any(|prop| {
                if !matches!(prop.key, OffsetX | OffsetY | Animation | Transition | Keyframes | MatchedGeometry) {
                    return false;
                }
                match &prop.value {
                    PropValue::Constant(v) => {
                        *v != crate::Value::Null && *v != crate::Value::Int(0) && *v != crate::Value::Double(0.0)
                    }
                    _ => true,
                }
            })
        })
    }
}

fn code_fill() -> String {
    ColorRef::Alpha(Box::new(ColorRef::Token("secondary".into())), 0.12).string()
}

fn literal_identity(elements: &[Ast]) -> LoopIdentity {
    let mut common: Option<HashSet<String>> = None;
    let mut records = 0;
    for element in elements {
        match element {
            Ast::Record(pairs) => {
                records += 1;
                let names: HashSet<String> = pairs.iter().map(|p| p.0.clone()).collect();
                common = Some(match common {
                    Some(c) => c.intersection(&names).cloned().collect(),
                    None => names,
                });
            }
            Ast::Literal(_) | Ast::Interpolation(_) => {}
            _ => return LoopIdentity::Dynamic,
        }
    }
    if records == 0 {
        return LoopIdentity::Position;
    }
    let (true, Some(common)) = (records == elements.len(), common) else { return LoopIdentity::Dynamic };
    IDENTITY_FIELDS
        .iter()
        .find(|f| common.contains(**f))
        .map_or(LoopIdentity::Records, |f| LoopIdentity::Field((*f).into()))
}

fn default_loop_key(identity: &LoopIdentity, item: &str, index: &str, loc: Location) -> Ast {
    let element = || Ast::Ident(item.into(), loc);
    let position = || Ast::Ident(index.into(), loc);
    let field = |name: &str| Ast::Field(Box::new(element()), name.into(), Some(loc));
    let coalesce = |a: Ast, b: Ast| Ast::Binary(BinaryOp::Coalesce, Box::new(a), Box::new(b));
    match identity {
        LoopIdentity::Field(name) => field(name),
        LoopIdentity::Position | LoopIdentity::Records => position(),
        LoopIdentity::Dynamic => coalesce(field("id"), coalesce(field("key"), position())),
        LoopIdentity::Reorderable => coalesce(field("id"), coalesce(field("key"), element())),
        LoopIdentity::Value => element(),
    }
}

fn check_tap_point(kind: NodeKind, props: &[Prop], loc: Location) -> Result<()> {
    use NodeKind::*;
    if matches!(kind, TextField | SearchField | CodeField | TokenField | Segments)
        && props.iter().any(|p| p.key == PropKey::TapPoint)
    {
        return Err(error(
            format!(
                "the .onTap of a {} gets no pointer position or keys (x, y, rootX, rootY, modifiers); read them on a view around it",
                kind.name()
            ),
            Some(loc),
        ));
    }
    Ok(())
}

fn check_secret_field(kind: NodeKind, props: &[Prop], loc: Location) -> Result<()> {
    if !props.iter().any(|p| p.key == PropKey::SecretField) {
        return Ok(());
    }
    if kind != NodeKind::TextField && kind != NodeKind::CodeField {
        return Err(error(
            format!(".secretField belongs on a TextField or a CodeField, not on a {}", kind.name()),
            Some(loc),
        ));
    }
    if props.iter().any(|p| p.key == PropKey::Binding) {
        return Err(error(
            format!(".secretField keeps the text out of state: leave out text: / code: on this {}", kind.name()),
            Some(loc),
        ));
    }
    Ok(())
}

fn check_flips(kind: NodeKind, props: &[Prop], loc: Location) -> Result<()> {
    if !props.iter().any(|p| p.key == PropKey::FlipsForRightToLeft) {
        return Ok(());
    }
    if matches!(kind, NodeKind::Text | NodeKind::TextField | NodeKind::SearchField) {
        return Err(error(
            format!(".flipsForRightToLeft mirrors icons, and a {} has glyphs, which never mirror", kind.name()),
            Some(loc),
        ));
    }
    Ok(())
}

fn check_secret_text(kind: NodeKind, props: &[Prop], loc: Location) -> Result<()> {
    if !props.iter().any(|p| p.key == PropKey::SecretText) {
        return Ok(());
    }
    if kind != NodeKind::Text {
        return Err(error(format!(".secretText belongs on a Text, not on a {}", kind.name()), Some(loc)));
    }
    for key in [PropKey::Selectable, PropKey::Markdown, PropKey::Spans] {
        if props.iter().any(|p| p.key == key) {
            return Err(error(
                format!(".secretText draws the host's plain text: leave out .{} on this Text", key.name()),
                Some(loc),
            ));
        }
    }
    Ok(())
}

fn check_scroll_insets(kind: NodeKind, props: &[Prop], loc: Location) -> Result<()> {
    for key in [PropKey::ContentInsets, PropKey::ScrollerInsets] {
        if props.iter().any(|p| p.key == key) && kind != NodeKind::Scroll {
            return Err(error(
                format!(".{} belongs on a vertical ScrollView, not on a {}", key.name(), kind.name()),
                Some(loc),
            ));
        }
    }
    Ok(())
}

pub(super) use super::modifiers::{argument_action_key, color_modifier, titled_button_style, unknown_action_argument};
