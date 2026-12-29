use super::{LoomBridgeAnswer, bytes, frame::Writer};
use loom_compiler::{Builtin, PropKey};
use loom_runtime::layout::tree::Kind;
use loom_runtime::{
    binary::DecodeProfile,
    document::{Document, Instruction, decode},
    model::{ExprId, PropertyValue},
};
use std::collections::HashMap;

fn take<'a>(input: &mut &'a [i32]) -> Option<&'a [i32]> {
    let (&count, rest) = input.split_first()?;
    let (values, rest) = rest.split_at_checked(usize::try_from(count).ok()?)?;
    *input = rest;
    Some(values)
}

pub(crate) fn validate(mut input: &[i32], root: i32, limit: usize) -> i64 {
    use loom_runtime::document::{TreeError, validate_links};
    let mut edges = Vec::with_capacity(input.len() / 2);
    while !input.is_empty() {
        let Some(children) = take(&mut input) else { return 1 };
        edges.push(children);
    }
    match validate_links(edges.len(), root as u32 as usize, limit, |i| {
        edges[i].iter().map(|&id| id as u32 as usize)
    }) {
        Ok(()) => 0,
        Err(TreeError::Repeated(i)) => i as i64 + 1,
        Err(TreeError::Depth(i)) => -(i as i64 + 1),
    }
}

pub(crate) fn secrets(mut input: &[i32], flags: &mut [u8]) -> bool {
    flags.fill(0);
    while !input.is_empty() {
        let [code, count, rest @ ..] = input else { return false };
        let Some(kind) = u8::try_from(*code).ok().and_then(Kind::from_code) else { return false };
        let Some(length) = usize::try_from(*count).ok().and_then(|n| n.checked_mul(3)) else { return false };
        let Some((props, rest)) = rest.split_at_checked(length) else { return false };
        input = rest;
        if kind != Kind::TextField {
            continue;
        }
        let mut slot = None;
        let mut secure = false;
        for p in props.chunks_exact(3) {
            if p[0] == PropKey::Binding as i32 && p[1] == 1 {
                slot = usize::try_from(p[2]).ok();
            }
            if p[0] == PropKey::Secure as i32 {
                secure |= p[1] != 0 || p[2] != 0;
            }
        }
        if secure && let Some(flag) = slot.and_then(|i| flags.get_mut(i)) {
            *flag = 1;
        }
    }
    true
}

pub(crate) fn branches(input: &[i32], result: &mut [u8]) -> bool {
    let Some((&root, mut input)) = input.split_first() else { return false };
    let mut children = Vec::with_capacity(result.len());
    let mut parents = vec![Vec::new(); result.len()];
    let mut tips = Vec::new();
    let mut appearance = Vec::new();
    for i in 0..result.len() {
        let Some((&code, rest)) = input.split_first() else { return false };
        let Some(kind) = u8::try_from(code).ok().and_then(Kind::from_code) else { return false };
        input = rest;
        let Some(props) = take(&mut input) else { return false };
        let Some(edges) = take(&mut input) else { return false };
        children.push(edges);
        for &child in edges {
            if let Some(to) = parents.get_mut(child as usize) {
                to.push(i);
            }
        }
        let has = |key: PropKey| props.contains(&(key as i32));
        if has(PropKey::OnAppear) || has(PropKey::OnDisappear) {
            appearance.push(i);
        }
        if has(PropKey::Tooltip) {
            tips.push(i);
        }
        result[i] = match kind {
            Kind::Text | Kind::Image if has(PropKey::ContentTransition) || has(PropKey::Counter) || has(PropKey::Crossfade) => 4,
            Kind::Text | Kind::Image | Kind::Scroll | Kind::HScroll | Kind::List | Kind::HList => 0,
            _ if !kind.transparent() && has(PropKey::ContentTransition) => 8,
            _ => 0,
        }
    }
    while let Some(i) = appearance.pop() {
        for &parent in &parents[i] {
            if result[parent] & 2 == 0 {
                result[parent] |= 2;
                appearance.push(parent);
            }
        }
    }
    if !tips.is_empty() {
        let mut reachable = vec![false; result.len()];
        let mut stack = vec![root];
        while let Some(i) = stack.pop() {
            let Some(seen) = reachable.get_mut(i as usize) else { continue };
            if !std::mem::replace(seen, true) {
                stack.extend_from_slice(children[i as usize]);
            }
        }
        while let Some(i) = tips.pop() {
            if reachable[i] && result[i] & 1 == 0 {
                result[i] |= 1;
                tips.extend_from_slice(&parents[i]);
            }
        }
    }
    input.is_empty()
}

#[derive(PartialEq)]
enum Key<'a> {
    Path(Vec<&'a str>),
    Computed(ExprId, u8),
}

fn row_key<'a>(doc: &'a Document<'_>, key: PropertyValue, base: u8) -> Option<Key<'a>> {
    let PropertyValue::Expression(id) = key else {
        return None;
    };
    let program = &doc.program;
    let code = program
        .expressions
        .get(id.0 as usize)?
        .slice(&program.instructions)?;
    if let [Instruction::Local(at), tail @ ..] = code
        && *at == base
        && tail.iter().all(|op| matches!(op, Instruction::Field(_)))
    {
        let mut path = Vec::with_capacity(tail.len());
        for op in tail {
            let Instruction::Field(name) = op else {
                return None;
            };
            path.push(doc.constants.string(*name)?);
        }
        return Some(Key::Path(path));
    }
    let mut reads_row = false;
    for op in code {
        match *op {
            Instruction::Local(at) if at == base => reads_row = true,
            Instruction::Local(_)
            | Instruction::Slot(_)
            | Instruction::Host(..)
            | Instruction::Apply(..)
            | Instruction::Each(..) => return None,
            Instruction::Call(op, _) => {
                let builtin = *Builtin::ALL.get(op as usize)?;
                if builtin.needs_environment()
                    || matches!(builtin, Builtin::Plural | Builtin::Random)
                {
                    return None;
                }
            }
            _ => {}
        }
    }
    reads_row.then_some(Key::Computed(id, base))
}

pub(crate) fn lists(_: u64, source: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        let doc = decode(source, DecodeProfile::Bundled).ok()?;
        let mut order = Vec::new();
        let mut targets = HashMap::new();
        let mut stack = vec![(doc.root, false)];
        let mut seen = vec![[false; 2]; doc.tree.nodes.len()];
        while let Some((id, lazy)) = stack.pop() {
            let node = doc.tree.node(id)?;
            if std::mem::replace(&mut seen[id.0 as usize][usize::from(lazy)], true) {
                continue;
            }
            if node.kind == 16 {
                let props = node.properties.slice(&doc.tree.properties)?;
                let prop = |key| props.iter().find(|p| p.key == key).map(|p| p.value);
                if let Some(target) = prop(39).and_then(|items| doc.list_source(items)) {
                    let key = prop(40).and_then(|value| row_key(&doc, value, node.locals));
                    match targets.entry(target) {
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            order.push(target);
                            entry.insert((lazy, key));
                        }
                        std::collections::hash_map::Entry::Occupied(mut entry) => {
                            let (eligible, agreed) = entry.get_mut();
                            *eligible |= lazy;
                            if *agreed != key {
                                *agreed = None
                            }
                        }
                    }
                }
            }
            let children_lazy = match node.kind {
                13 | 33 => true,
                15 | 19 | 28 => lazy,
                _ => false,
            };
            for &child in node.children.slice(&doc.tree.children)?.iter().rev() {
                stack.push((child, children_lazy));
            }
        }
        let mut writer = Writer(Vec::new());
        let targets = order
            .into_iter()
            .filter_map(|target| {
                let (true, Some(key)) = targets.remove(&target)? else {
                    return None;
                };
                Some((target, key))
            })
            .collect::<Vec<_>>();
        writer.count(targets.len())?;
        for ((slot, field), key) in targets {
            writer.u32(slot.0)?;
            writer.byte(u8::from(field.is_some()))?;
            if let Some(field) = field {
                writer.string(field)?;
            }
            writer.byte(u8::from(matches!(key, Key::Path(_))))?;
            if let Key::Path(names) = key {
                writer.count(names.len())?;
                for name in names {
                    writer.string(name)?;
                }
            }
        }
        Some(writer.0)
    })
}

pub(crate) fn function_uses(_: u64, source: &[u8]) -> LoomBridgeAnswer {
    use loom_runtime::document::ActionOp;
    bytes(|| {
        let doc = decode(source, DecodeProfile::Bundled).ok()?;
        let program = &doc.program;
        let mut seen = vec![0u8; doc.functions.len()];
        let mut order = Vec::new();
        let mut visit = |id: u32, kind: u8| {
            let bits = seen.get_mut(id as usize)?;
            if *bits & (1 << kind) == 0 {
                *bits |= 1 << kind;
                order.push((id, kind));
            }
            Some(())
        };
        for instruction in &program.instructions {
            if let Instruction::Host(id, _) = instruction {
                visit(*id, 0)?;
            }
        }
        for source in &doc.sources {
            visit(source.call.function, 2)?;
        }
        let ops = |range: loom_runtime::model::TableRange| range.slice(&program.operations);
        let mut pending = Vec::new();
        for action in &program.actions {
            pending.extend(ops(action.ops)?.iter().rev());
            while let Some(op) = pending.pop() {
                match op {
                    ActionOp::Host(call) => visit(call.function, 1)?,
                    ActionOp::AwaitHost(call, _) => visit(call.function, 3)?,
                    ActionOp::AwaitGroup(_, branches, _) => {
                        for call in branches.slice(&program.branches)? {
                            visit(call.function, 3)?;
                        }
                    }
                    ActionOp::Animate(_, body) | ActionOp::Timer(_, _, _, _, body) => {
                        pending.extend(ops(*body)?.iter().rev());
                    }
                    ActionOp::If(_, yes, no) => {
                        pending.extend(ops(*no)?.iter().rev());
                        pending.extend(ops(*yes)?.iter().rev());
                    }
                    _ => {}
                }
            }
        }
        for (i, mask) in seen.into_iter().enumerate() {
            if mask == 0 {
                order.push((i as u32, u8::MAX));
            }
        }
        let mut writer = Writer(Vec::new());
        writer.count(order.len())?;
        for (id, kind) in order {
            writer.u32(id)?;
            writer.byte(kind)?;
        }
        Some(writer.0)
    })
}

#[test]
fn secure_bindings_include_dynamic_fields_and_skip_unbound_slots() {
    let field = Kind::TextField as i32;
    let text = Kind::Text as i32;
    let key = PropKey::Binding as i32;
    let secure = PropKey::Secure as i32;
    let input = [
        field, 3, key, 1, 0, secure, 0, 1, secure, 0, 0,
        field, 2, key, 1, 1, secure, 0, 0,
        text, 2, key, 1, 1, secure, 0, 1,
        field, 3, key, 1, 1, secure, 2, 0, key, 1, 2,
        field, 2, key, 1, -1, secure, 0, 1,
        field, 2, key, 1, 3, secure, 0, 1,
    ];
    let mut flags = [9; 3];
    assert!(secrets(&input, &mut flags));
    assert_eq!(flags, [1, 0, 1]);
    assert!(!secrets(&input[..input.len() - 1], &mut flags));
    assert!(!secrets(&[field, -1], &mut flags));
}
