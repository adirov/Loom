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

#[repr(C)]
pub(crate) struct Arguments {
    take: usize,
    pad: usize,
}

pub(crate) fn arguments(parameters: usize, supplied: usize) -> Arguments {
    Arguments { take: supplied.min(parameters), pad: parameters.saturating_sub(supplied) }
}

pub(crate) fn asynchronous(exclusive: bool, actions: u32) -> bool {
    exclusive || actions & ((1 << 14) | (1 << 15) | (1 << 16)) != 0
}

#[inline]
pub(crate) fn run(children: &[i32]) -> u16 {
    let Some(&first) = children.first() else { return 0; };
    if children.len() > 1 && first.checked_add(1) != Some(children[1]) {
        return 0;
    }
    let Ok(length) = u16::try_from(children.len()) else { return 0; };
    if first.checked_add(i32::from(length) - 1).is_none() {
        return 0;
    }
    let (runs, tail) = children.as_chunks::<8>();
    let mut next = first;
    for run in runs {
        let mut different = 0;
        for (offset, &item) in run.iter().enumerate() {
            different |= item ^ next.wrapping_add(offset as i32);
        }
        if different != 0 {
            return 0;
        }
        next = next.wrapping_add(8);
    }
    for (i, &item) in tail.iter().enumerate() {
        if item != next.wrapping_add(i as i32) {
            return 0;
        }
    }
    length
}

#[test]
fn action_markers_include_exclusive_and_continuation_operations() {
    assert!(asynchronous(true, 0));
    assert!(!asynchronous(false, 0));
    for op in 0..=16 {
        assert_eq!(asynchronous(false, 1 << op), op >= 14);
    }
}

#[test]
fn host_arguments_follow_the_declared_parameter_count() {
    for count in 0..=16 {
        for supplied in 0..=18 {
            let plan = arguments(count, supplied);
            assert_eq!(plan.take + plan.pad, count);
            assert_eq!(plan.pad > 0, supplied < count);
            assert_eq!(plan.take, supplied.min(count));
        }
    }
}

#[test]
fn child_ranges_must_fit_and_be_consecutive() {
    assert_eq!(run(&[]), 0);
    assert_eq!(run(&[7, 8, 9]), 3);
    assert_eq!(run(&[7, 9, 8]), 0);
    for n in 1..34 {
        let mut items = (-10..-10 + n).collect::<Vec<_>>();
        assert_eq!(run(&items), n as u16);
        for at in 0..n as usize {
            items[at] += 1;
            assert_eq!(run(&items), u16::from(n == 1));
            items[at] -= 1;
        }
    }
    assert_eq!(run(&[i32::MAX - 1, i32::MAX]), 2);
    assert_eq!(run(&[i32::MAX, i32::MIN]), 0);
    assert_eq!(run(&(0..65536).collect::<Vec<_>>()), 0);
}

#[repr(C)]
pub(crate) struct Uses {
    instructions: u32,
    actions: u32,
    builtin: u8,
    each: u8,
    high: u8,
}

pub(crate) fn version(requested: u16, uses: Uses, asynchronous: bool, shapes: bool, vectors: bool) -> u16 {
    use loom_runtime::document::instruction_version;
    let call = instruction_version(9, uses.builtin);
    let required = |version| match version {
        10 => uses.instructions & (1 << 18) != 0,
        9 => uses.high != 0,
        8 => call >= 8 || (uses.instructions & ((1 << 16) | (1 << 17))) != 0 || uses.actions & (1 << 16) != 0,
        7 => asynchronous || call >= 7 || instruction_version(15, uses.each) >= 7 || uses.actions & ((1 << 12) | (1 << 13)) != 0,
        6 => shapes,
        _ => true,
    };
    let mut v = requested;
    while !required(v) {
        v -= 1;
        if v == 5 && !vectors { return 4; }
    }
    v
}

#[test]
fn minimum_wire_version_respects_explicit_legacy_formats() {
    let blank = || Uses { instructions: 0, actions: 0, builtin: 0, each: 0, high: 0 };
    assert_eq!(version(10, blank(), false, false, false), 4);
    assert_eq!(version(5, blank(), false, false, false), 5);
    assert_eq!(version(10, blank(), false, false, true), 5);
    assert_eq!(version(10, blank(), false, true, false), 6);
    assert_eq!(version(10, blank(), true, false, false), 7);
    assert_eq!(version(10, Uses { each: 12, ..blank() }, false, false, false), 7);
    assert_eq!(version(10, Uses { builtin: 41, ..blank() }, false, false, false), 7);
    assert_eq!(version(10, Uses { builtin: 62, ..blank() }, false, false, false), 8);
    assert_eq!(version(10, Uses { actions: 1 << 16, ..blank() }, false, false, false), 8);
    assert_eq!(version(10, Uses { high: 1, ..blank() }, false, false, false), 9);
    assert_eq!(version(10, Uses { instructions: 1 << 18, ..blank() }, false, false, false), 10);
}

pub(crate) fn validate(input: &[i32], root: i32, limit: usize) -> i64 {
    use loom_runtime::document::{TreeError, validate_links};
    let Some(&size) = input.first() else { return 1; };
    let Some(edges) = input.get(..size as usize) else { return 1; };
    if edges.last().copied().map(|n| n as usize) != Some(input.len()) || !edges.is_sorted() {
        return 1;
    }
    match validate_links(edges.len() - 1, root as u32 as usize, limit, |i| {
        input[edges[i] as usize..edges[i + 1] as usize].iter().map(|&id| id as u32 as usize)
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

pub(crate) fn property_count() -> usize {
    PropKey::ALL.iter().map(|&p| p as usize + 1).max().unwrap_or_default()
}

pub(crate) fn matching(properties: &[u16], keys: &[u16], out: &mut [i32]) -> Option<usize> {
    let mut written = 0;
    let mut index = 0;
    let mut found = false;
    for &code in properties {
        if code == u16::MAX {
            if found {
                *out.get_mut(written)? = index;
                written += 1;
            }
            index = index.checked_add(1)?;
            found = false;
        } else {
            found |= keys.contains(&code);
        }
    }
    Some(written)
}

#[test]
fn matching_nodes_preserve_indices_and_skip_repeated_properties() {
    let fields = [u16::MAX, 1, 1, 2, u16::MAX, u16::MAX, 293, u16::MAX];
    let mut out = [0; 2];
    assert_eq!(matching(&fields, &[], &mut out), Some(0));
    assert_eq!(matching(&fields, &[1, 2, 293], &mut out), Some(2));
    assert_eq!(out, [1, 3]);
    assert_eq!(matching(&fields, &[2, 293], &mut out[..1]), None);
    assert!(property_count() > 293);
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

#[repr(C)]
pub(crate) struct Read {
    value: u64,
    offset: usize,
    failure: LoomBridgeAnswer,
}

pub(crate) const INVALID: Read = Read { value: 0, offset: 0, failure: crate::FAILED_ANSWER };

pub(crate) fn read(result: loom_runtime::binary::Result<(u64, usize)>) -> Read {
    match result {
        Ok((value, offset)) => Read { value, offset, failure: LoomBridgeAnswer::empty(crate::DONE) },
        Err(e) => Read { value: 0, offset: e.offset, failure: bytes(|| Some(e.message.into_bytes())) },
    }
}

pub(crate) fn fingerprint(data: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325;
    let (words, bytes) = data.as_chunks::<8>();
    for word in words {
        hash = (hash ^ u64::from_le_bytes(*word)).wrapping_mul(0x9e3779b97f4a7c15);
        hash ^= hash >> 32;
    }
    for &byte in bytes {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    hash
}

const ENTRY: usize = 4;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct PoolPlan {
    slots: usize,
    capacity: usize,
    words: usize,
}

pub(crate) fn pool_plan(nodes: usize, used: usize) -> PoolPlan {
    if nodes > u32::MAX as usize || used > u32::MAX as usize { return PoolPlan::default(); }
    let slots = (nodes * 2).max(16).next_power_of_two();
    let capacity = nodes.min(1024).max(used.saturating_mul(2)).max(1);
    PoolPlan {
        slots,
        capacity,
        words: 3 + slots + slots.min(2048) + capacity * ENTRY,
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Reuse {
    index: i32,
    remaining: u32,
    end: usize,
}

pub(crate) const MISS: Reuse = Reuse { index: -1, end: 0, remaining: 0 };

#[inline]
pub(crate) fn reuse(
    bytes: &[u8], state: &mut [u32], start: usize, end: usize, count: usize, budget: usize, node: usize,
) -> Option<Reuse> {
    let ([slots, used, wasted], storage) = state.split_first_chunk_mut::<3>()?;
    let slots = *slots as usize;
    let entries = *used as usize;
    if !slots.is_power_of_two() || slots < 16 || entries >= i32::MAX as usize {
        return None;
    }
    let (table, rest) = storage.split_at_mut_checked(slots)?;
    let (recent, words) = rest.split_at_mut_checked(slots.min(2048))?;
    let (items, _) = words.as_chunks_mut::<ENTRY>();
    let input = bytes.get(start..)?;
    use loom_runtime::document::property_lists::{bucket, locate, recall};
    let group = bucket(input, count, recent.len() / 2);
    let pair = recent.get_mut(2 * group..)?.first_chunk_mut::<2>()?;
    let known = items.get(..entries)?;
    if end == 0 {
        let mut missed = *wasted as usize;
        let hit = recall(bytes, start, budget, &mut missed, pair, |id| known.get(id as usize - 1).map(|&[start, len, cost, _]| [start, len, cost]));
        *wasted = missed as u32;
        let (id, length, cost) = hit?;
        return Some(Reuse { index: known[id as usize - 1][3] as i32, end: start + length, remaining: u32::try_from(budget - cost).ok()? });
    }
    if entries >= items.len() || start >= end { return None; }
    let data = bytes.get(start..end)?;
    let candidate = [start.try_into().ok()?, data.len().try_into().ok()?, budget.try_into().ok()?, node.try_into().ok()?];
    let next = u32::try_from(entries.checked_add(1)?).ok()?;
    let mut id = locate(table, data, next, |id| {
        let Some(&[offset, n, _, _]) = known.get(id as usize - 1) else { return &[]; };
        bytes.get(offset as usize..).and_then(|s| s.get(..n as usize)).unwrap_or_default()
    });
    if id == 0 {
        *items.get_mut(entries)? = candidate;
        *used = next;
        id = next;
    }
    *pair = [id, pair[0]];
    Some(Reuse { index: items[id as usize - 1][3] as i32, end, remaining: 0 })
}
