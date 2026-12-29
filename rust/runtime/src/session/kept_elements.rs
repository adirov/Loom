use super::changes::identical;
use super::kept_rows::{Before, SIZES, SLOTS, Uses, is_strict};
use super::*;
use crate::dependencies::Consumer;
use crate::document::Instruction;
use crate::vm::IMAGE_SIZE;

pub(super) const LOCALS: u8 = 127;
pub(super) const UNSURE: u64 = 1 << 63;

#[derive(Clone, Copy, Default)]
pub(super) struct Own {
    pub slots: u64,
    pub locals: u128,
}

#[derive(Default)]
pub(super) struct Reads {
    slots: Vec<SlotId>,
    pub locals: u128,
    pub outside: bool,
    pub first: usize,
}

#[derive(Clone, Copy)]
pub(super) struct Needs {
    locals: u128,
    refused: bool,
}

#[derive(Default)]
pub(super) struct Elements {
    reads: Vec<Option<Box<Reads>>>,
    pub properties: Vec<Own>,
    written: Vec<SlotId>,
    uses: Option<Uses>,
    pub needs: Vec<Needs>,
}

pub(super) struct Former<'a> {
    before: Before<'a>,
    consumers: Option<&'a [Consumer]>,
    lets: usize,
    locals: Locals,
}

#[derive(Clone, Copy)]
pub(super) struct Locals {
    element: usize,
    compared: usize,
    same: u128,
}

impl Reads {
    fn of(doc: &Document<'_>, node: &Node, uses: &mut Uses, all: &mut Vec<Own>) -> Result<Self> {
        let mut reads = Self { first: all.len(), ..Self::default() };
        for property in node.properties.slice(&doc.tree.properties).ok_or(Error::InvalidReference)? {
            all.push(reads.add(doc, is_strict(node.kind, property.key), property.value, uses)?);
        }
        Ok(reads)
    }

    fn slot(&mut self, slot: SlotId) -> u64 {
        let known = self.slots.iter().position(|&known| known == slot);
        let at = known.unwrap_or_else(|| {
            self.slots.push(slot);
            self.slots.len() - 1
        });
        1 << at.min(63)
    }

    fn add(&mut self, doc: &Document<'_>, strict: bool, value: PropertyValue, uses: &mut Uses) -> Result<Own> {
        let mut own = Own::default();
        let mut code = Vec::new();
        let mut at = 0;
        let mut left = match value {
            PropertyValue::Expression(expression) => Some((expression, true)),
            PropertyValue::Binding(slot) if strict => {
                own.slots = self.slot(slot);
                None
            }
            _ => None,
        };
        while let Some((expression, inside)) = left {
            for op in Uses::code(doc, expression)? {
                let next = match *op {
                    Instruction::Apply(function, _) => {
                        let used = uses.function(doc, function)?;
                        if used & SIZES != 0 {
                            own.slots |= UNSURE;
                            self.outside = true;
                        }
                        (strict && used & SLOTS != 0).then_some((function, false))
                    }
                    Instruction::Each(_, body, _) => Some((body, inside)),
                    Instruction::Slot(slot) if strict => {
                        own.slots |= self.slot(slot);
                        None
                    }
                    Instruction::Local(at) if inside => {
                        own.locals |= 1 << at.min(LOCALS);
                        None
                    }
                    Instruction::Call(IMAGE_SIZE, _) => {
                        own.slots |= UNSURE;
                        self.outside = true;
                        None
                    }
                    _ => None,
                };
                code.extend(next.filter(|next| !code.contains(next)));
            }
            left = code.get(at).copied();
            at += 1;
        }
        self.locals |= own.locals;
        Ok(own)
    }
}

impl Elements {
    pub(super) fn reads(&mut self, doc: &Document<'_>, id: NodeId) -> Result<&Reads> {
        if self.reads.is_empty() {
            self.reads.resize_with(doc.tree.nodes.len(), || None);
        }
        let known = self.reads.get_mut(id.0 as usize).ok_or(Error::InvalidReference)?;
        if known.is_none() {
            let uses = self.uses.get_or_insert_with(|| Uses::new(usize::MAX));
            let node = doc.tree.node(id).ok_or(Error::InvalidReference)?;
            *known = Some(Box::new(Reads::of(doc, node, uses, &mut self.properties)?));
        }
        known.as_deref().ok_or(Error::InvalidReference)
    }

    pub(super) fn look(&mut self, doc: &Document<'_>, old: &FrameState, written: &[SlotId]) -> Option<()> {
        self.needs.clear();
        if !old.orders.is_empty() {
            return None;
        }
        self.written.clear();
        self.written.extend_from_slice(written);
        self.written.sort_unstable_by_key(|slot| slot.0);
        self.written.dedup();
        let none = Needs { locals: 0, refused: false };
        self.needs.resize(old.instances.len(), none);
        let lists = old.lists.values().map(|list| list.instance);
        for instance in lists.chain(old.watches.iter().map(|watch| watch.instance)) {
            self.needs[instance as usize].refused = true;
        }
        for &consumer in old.dependencies.affected_by(&self.written).iter() {
            self.needs[old.dependencies.consumer(consumer).instance as usize].refused = true;
        }
        for (at, instance) in old.instances.iter().enumerate().rev() {
            let node = doc.tree.node(instance.node)?;
            self.reads(doc, instance.node).ok()?;
            let reads = self.reads[instance.node.0 as usize].as_ref()?;
            let needs = &mut self.needs[at];
            needs.locals |= reads.locals;
            needs.refused |= reads.outside
                || matches!(instance.kind, 16 | 28) && u32::from(node.locals) < instance.locals.count
                || reads.slots.iter().any(|slot| self.written.contains(slot));
            let inner = *needs;
            if let Some(parent) = instance.parent {
                let outer = &mut self.needs[parent as usize];
                outer.locals |= inner.locals;
                outer.refused |= inner.refused;
            }
        }
        Some(())
    }
}

impl<'a> Turn<'a, '_> {
    pub(super) fn former(&self, node: &Node, scope: &[Value]) -> Option<Former<'a>> {
        let (before, element) = (self.before.filter(|old| !old.refreshing)?, self.ids.found()?);
        let old = before.frame;
        before.plans.elements.borrow().needs.get(element)?;
        let lets = if node.kind == 28 { node.locals.into() } else { usize::MAX };
        if scope.len() > lets.min(LOCALS.into()) || scope.len() != old.instances[element].locals.count as usize {
            return None;
        }
        let mut known = before.plans.locals.borrow_mut();
        let mut outer = old.instances[element].parent;
        while let Some(at) = outer {
            if let Some(found) = known.iter().rposition(|known| known.element == at as usize) {
                known.truncate(found + 1);
                break;
            }
            outer = old.instances[at as usize].parent;
        }
        if outer.is_none() {
            known.clear();
        }
        let (compared, same) = known.last().map_or((0, 0), |outer| (outer.compared, outer.same));
        let mut former = Former {
            before,
            consumers: None,
            lets,
            locals: Locals { element, compared, same },
        };
        self.compare_locals(&mut former, scope);
        Some(former)
    }

    fn compare_locals(&self, former: &mut Former<'a>, locals: &[Value]) {
        let old = former.before.frame;
        let instance = &old.instances[former.locals.element];
        let scope = instance.locals.slice(&old.locals).unwrap_or_default();
        let lets = instance.properties.slice(&old.properties).unwrap_or_default();
        for (at, &new) in locals.iter().enumerate().skip(former.locals.compared) {
            let old = match at.checked_sub(former.lets) {
                Some(at) => lets.get(at).map(|property| property.value),
                None => scope.get(at).copied(),
            };
            let mut remaining = crate::values::STRING_BYTES;
            if identical(self.values(), old.unwrap_or(Value::Null), new, &mut remaining) == Some(true) {
                former.locals.same |= 1 << at;
            }
        }
        former.locals.compared = former.locals.compared.max(locals.len());
    }

    pub(super) fn enter(&self, former: Option<Former<'a>>, locals: &[Value]) {
        if let Some(mut former) = former
            && locals.len() <= LOCALS.into()
        {
            self.compare_locals(&mut former, locals);
            former.before.plans.locals.borrow_mut().push(former.locals);
        }
    }

    pub(super) fn keep_element(&mut self, id: u32, former: &Former<'a>, scope: &[Value]) -> Result<bool> {
        let (old, from) = (former.before.frame, former.locals.element);
        let elements = former.before.plans.elements.borrow();
        let needs = elements.needs[from];
        let moved = ((1 << scope.len()) - 1) & !former.locals.same;
        if needs.refused || needs.locals & moved != 0 {
            return Ok(false);
        }
        let next = |left: &u128| Some(left & (left - 1)).filter(|&left| left != 0);
        let moved = std::iter::successors(Some(moved).filter(|&moved| moved != 0), next);
        let moved: Vec<_> = moved.map(|left| left.trailing_zeros() as usize).map(|at| (at, scope[at])).collect();
        let inside = |i: &&Instance| i.parent.is_some_and(|parent| parent as usize >= from);
        let to = from + 1 + old.instances[from + 1..].iter().take_while(inside).count();
        for instance in &old.instances[from..to] {
            let reads = elements.reads[instance.node.0 as usize].iter().flat_map(|reads| &reads.slots);
            for &slot in reads.filter(|&&slot| old.dependencies.rebuilds(slot)) {
                self.state.dependencies.require_rebuild(&[slot]);
            }
        }
        self.copy_row(old, from..to, id, &moved, Vec::new())?;
        self.ids.skip(from, to);
        Ok(true)
    }

    pub(super) fn keep_property(
        &mut self,
        former: &mut Former<'a>,
        at: usize,
        locals: &[Value],
    ) -> Option<Value> {
        let old = former.before.frame;
        let elements = former.before.plans.elements.borrow();
        let instance = &old.instances[former.locals.element];
        let reads = elements.reads[instance.node.0 as usize].as_ref()?;
        let own = elements.properties[reads.first + at];
        if own.slots & UNSURE != 0 || locals.len() > LOCALS.into() {
            return None;
        }
        let slots = reads.slots.iter().take(63).enumerate().filter(|(at, _)| own.slots >> at & 1 != 0);
        if slots.clone().any(|(_, slot)| elements.written.contains(slot)) {
            return None;
        }
        self.compare_locals(former, locals);
        if own.locals & ((1 << locals.len()) - 1) & !former.locals.same != 0 {
            return None;
        }
        let first = instance.properties.start as usize;
        let consumers = former
            .consumers
            .get_or_insert_with(|| old.dependencies.within(first..first + instance.properties.count as usize));
        let earlier = consumers.iter().take_while(|consumer| consumer.property < first + at).count();
        *consumers = &consumers[earlier..];
        match consumers.first().filter(|consumer| consumer.property == first + at) {
            Some(consumer) if consumer.reads_any(&elements.written) => return None,
            Some(consumer) => self.state.reads.extend_from_slice(consumer.slots()),
            None => {
                let slots = slots.map(|(_, &slot)| slot).filter(|&slot| old.dependencies.rebuilds(slot));
                self.state.reads.extend(slots);
            }
        }
        Some(old.properties[first + at].value)
    }
}
