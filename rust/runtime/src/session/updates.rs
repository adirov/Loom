use super::*;
use crate::dependencies::Reads;
use crate::document::Instruction;

pub(super) enum Write<'a> {
    Direct(Input<'a>),
    Edit {
        slot: SlotId,
        head: usize,
        tail: usize,
        items: &'a [Input<'a>],
    },
    Handler {
        expression: ExprId,
        arguments: &'a [Input<'a>],
        parameters: u8,
    },
}

pub(super) struct Update {
    values: Vec<(usize, Value)>,
    reads: Vec<(usize, Reads)>,
    local: Option<locals::Update>,
}

impl Update {
    pub(super) fn is_empty(&self) -> bool {
        self.values.is_empty() && self.reads.is_empty() && self.local.is_none()
    }
}

impl Event<'_> {
    pub(super) fn keeps_tree(&self) -> bool {
        !matches!(
            self,
            Self::Rows(..) | Self::RowsWith(..) | Self::Move { .. } | Self::Reorder { .. } | Self::Refresh
        )
    }
}

impl FrameState {
    pub(super) fn trade_values(&mut self, other: &mut Self) {
        std::mem::swap(&mut self.arena, &mut other.arena);
        std::mem::swap(&mut self.slots, &mut other.slots);
        std::mem::swap(&mut self.list_nodes, &mut other.list_nodes);
        std::mem::swap(&mut self.reads, &mut other.reads);
        std::mem::swap(&mut self.stack, &mut other.stack);
    }

    pub(super) fn trade_outcome(&mut self, other: &mut Self) {
        std::mem::swap(&mut self.animation_ms, &mut other.animation_ms);
        std::mem::swap(&mut self.asked_curve, &mut other.asked_curve);
        std::mem::swap(&mut self.effects, &mut other.effects);
        std::mem::swap(&mut self.edit_positions, &mut other.edit_positions);
        std::mem::swap(&mut self.hovered, &mut other.hovered);
        std::mem::swap(&mut self.moved, &mut other.moved);
        std::mem::swap(&mut self.pending, &mut other.pending);
        std::mem::swap(&mut self.timers, &mut other.timers);
        std::mem::swap(&mut self.subscriptions, &mut other.subscriptions);
    }

    pub(super) fn apply(&mut self, update: Update, constants: &crate::binary::Constants<'_>) {
        self.reused.clear();
        self.kept.clear();
        self.rearranged = None;
        self.altered = None;
        self.paint_only = update.local.is_none();
        let changed = self.changed.get_or_insert_with(Vec::new);
        changed.clear();
        if let Some(local) = update.local {
            local.apply(
                &mut self.local_plan,
                &mut self.locals,
                &mut self.properties,
                changed,
            );
        }
        let values = Values {
            constants,
            arena: &self.arena,
        };
        let mut remaining = crate::values::STRING_BYTES;
        for (id, value) in update.values {
            let consumer = self.dependencies.consumer(id);
            let old = &mut self.properties[consumer.property];
            let new = EvaluatedProperty { value, ..*old };
            if old.key != 38 && !changes::same_property(values, &new, old, &mut remaining) {
                self.paint_only &= !crate::layout::page::resizes(self.instances[consumer.instance as usize].kind, old.key)
                    || old.key == 125 && crate::builtins::spans::highlight::paint_only(values, old.value, value).unwrap_or(false);
                changed.push(consumer.instance);
            }
            *old = new;
        }
        for (id, reads) in update.reads {
            self.dependencies.replace(id, reads);
        }
        changed.sort_unstable();
        changed.dedup();
        let mut last = None;
        for &id in changed.iter() {
            let mut item = &self.instances[id as usize];
            while let Some(parent) = item.parent {
                if item.row_index.is_some() {
                    if last != Some(item.identity) {
                        self.row_updates = self.row_updates.wrapping_add(1);
                        last = Some(item.identity);
                    }
                    break;
                }
                item = &self.instances[parent as usize];
            }
        }
    }
}

impl Turn<'_, '_> {
    pub(super) fn update_written(&mut self, tree: &FrameState) -> Option<Update> {
        let mut written = self.state.written.clone();
        written.sort_unstable_by_key(|slot| slot.0);
        written.dedup();
        if written.iter().any(|&slot| tree.dependencies.rebuilds(slot)) {
            return None;
        }
        let mark = self.state.arena.mark();
        let recorded = crate::journal::count();
        let mut budget = std::mem::replace(&mut self.budget, Budget::for_trust(self.trust));
        self.budget.swap_calls(&mut budget);
        let update = self.update(tree, &written, &|slot| tree.slots.get(slot.0 as usize).copied()).ok().flatten();
        if update.is_none() {
            crate::journal::keep(recorded);
            self.state.arena.rewind(mark);
            self.budget.swap_calls(&mut budget);
            self.budget = budget;
        }
        update
    }

    pub(super) fn update(
        &mut self,
        tree: &FrameState,
        written: &[SlotId],
        before: parts::Before<'_>,
    ) -> Result<Option<Update>> {
        if written.iter().any(|&slot| tree.dependencies.rebuilds(slot)) {
            return Ok(None);
        }
        let mut ids = tree.dependencies.affected_by(written);
        if let Some(changes) = parts::Changes::new(written, before, &self.state.slots) {
            ids.to_mut().retain(|&id| changes.reaches_target(self.values(), &self.doc.program, tree, tree.dependencies.consumer(id)));
        }
        let mut update = Update {
            values: Vec::with_capacity(ids.len()),
            reads: Vec::new(),
            local: None,
        };
        let condition = |id: &&usize| tree.properties[tree.dependencies.consumer(**id).property].key == 38;
        let others = ids.iter().filter(|id| !condition(id));
        for &id in ids.iter().filter(condition).chain(others) {
            let consumer = tree.dependencies.consumer(id);
            let instance = &tree.instances[consumer.instance as usize];
            if instance.kind == 28 && matches!(tree.properties[consumer.property].value, Value::Record(_)) {
                return Ok(None);
            }
            self.state.reads.clear();
            let value = match consumer.source {
                PropertyValue::Expression(expr) => {
                    let scope = instance
                        .locals
                        .slice(&tree.locals)
                        .ok_or(Error::InvalidReference)?;
                    self.eval(expr, scope)?
                }
                PropertyValue::Binding(slot) => {
                    self.state.reads.push(slot);
                    self.state.slots[slot.0 as usize]
                }
                _ => return Err(Error::InvalidReference),
            };
            let prior = tree.properties[consumer.property];
            if prior.key == 38 && self.values().truth(value)? != self.values().truth(prior.value)? {
                return Ok(None);
            }
            if let Some(reads) = consumer.updated_reads(&mut self.state.reads) {
                update.reads.push((id, reads));
            }
            update.values.push((id, value));
            if instance.kind == 28 && value != prior.value {
                if update.local.is_some() {
                    return Ok(None);
                }
                update.local = locals::Plan::stage(self, tree, consumer.instance, value)?;
                if update.local.is_none() {
                    return Ok(None);
                }
            }
        }
        Ok(Some(update))
    }
}

impl Session<'_> {
    pub(super) fn simple_handler<'a>(
        &self,
        name: &str,
        arguments: &'a [Input<'a>],
    ) -> Option<(SlotId, Write<'a>)> {
        if !self.frame.watches.is_empty() || !self.frame.subscriptions.is_empty() {
            return None;
        }
        let doc = &self.document;
        let handler = doc
            .handlers
            .iter()
            .find(|h| doc.constants.string(h.name) == Some(name))?;
        let program = &doc.program;
        let action = program.actions.get(handler.action.0 as usize)?;
        if action.exclusive {
            return None;
        }
        let [ActionOp::Set(slot, expression)] = action.ops.slice(&program.operations)? else {
            return None;
        };
        let code = program
            .expressions
            .get(expression.0 as usize)?
            .slice(&program.instructions)?;
        if code.len() > 64
            || code.iter().any(|op| {
                matches!(
                    op,
                    Instruction::Host(..)
                        | Instruction::Call(..)
                        | Instruction::Apply(..)
                        | Instruction::Each(..)
                        | Instruction::Field(..)
                        | Instruction::Index
                )
            })
        {
            return None;
        }
        Some((
            *slot,
            Write::Handler {
                expression: *expression,
                arguments,
                parameters: handler.parameters,
            },
        ))
    }
}

impl Write<'_> {
    pub(super) fn value(&self, turn: &mut Turn<'_, '_>) -> Result<Value> {
        match *self {
            Self::Direct(input) => input.value(&turn.doc.constants, &mut turn.state.arena),
            Self::Edit { slot, head, tail, items } => turn.edited(slot, head, tail, items),
            Self::Handler {
                expression,
                arguments,
                parameters,
            } => {
                let mut locals = Vec::with_capacity(parameters as usize);
                for argument in arguments.iter().take(parameters as usize) {
                    locals.push(argument.value(&turn.doc.constants, &mut turn.state.arena)?);
                }
                locals.resize(parameters as usize, Value::Null);
                turn.budget.charge(1)?;
                turn.state.reads.clear();
                turn.eval(expression, &locals)
            }
        }
    }
}

#[cfg(test)]
#[test]
fn a_refused_update_leaves_the_results_of_the_step() {
    let hex = include_str!("../../tests/fixtures/value-changes.txt").trim();
    let digits = (0..hex.len()).step_by(2);
    let bytes: Vec<_> = digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let document = crate::document::decode(&bytes, crate::binary::DecodeProfile::Bundled).unwrap();
    let mut page = Session::open(document, Trust::App).unwrap();
    for (value, mode) in [(9, 5), (1, 9), (3, 5), (2, 9)] {
        let rewinds = page.frame.arena.rewinds;
        page.step(&[Event::Handler("turns", &[Input::Int(value), Input::Int(mode)])]).unwrap();
        assert_eq!(page.frame.arena.rewinds, rewinds, "mode {mode}");
    }
}
