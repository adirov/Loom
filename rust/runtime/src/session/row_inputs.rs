use super::*;
use crate::document::Instruction;
use std::collections::HashSet;

#[derive(Clone, Debug, Default)]
pub struct RowInputs {
    slots: Vec<SlotId>,
    asks_host: bool,
}

impl RowInputs {
    fn add(&mut self, slot: SlotId) {
        if !self.slots.contains(&slot) {
            self.slots.push(slot);
        }
    }
}

impl Session<'_> {
    pub fn slot_revision(&self, id: SlotId) -> Option<u64> {
        self.slot_revisions.get(id.0 as usize).copied()
    }

    pub fn row_facts_revision(&self, id: InstanceId) -> Result<u64> {
        self.newest(&self.row_inputs(id)?)
    }

    pub fn list_node(&self, id: InstanceId) -> Option<u32> {
        let list = self.frame.lists.get(&id)?;
        Some(self.frame.instances[list.instance as usize].node.0)
    }

    pub fn newest(&self, inputs: &RowInputs) -> Result<u64> {
        if inputs.asks_host {
            return Ok(self.revision());
        }
        inputs.slots.iter().try_fold(self.environment_revision, |newest, &slot| {
            let revision = self.slot_revision(slot).ok_or(Error::InvalidReference)?;
            Ok(newest.max(revision))
        })
    }

    pub fn row_inputs(&self, id: InstanceId) -> Result<RowInputs> {
        self.collect_row_inputs(id, false)
    }

    pub fn search_inputs(&self, id: InstanceId) -> Result<(u64, u64, Vec<SlotId>)> {
        let inputs = self.collect_row_inputs(id, true)?;
        let revision = self.newest(&inputs)?;
        let environment = if inputs.asks_host { revision } else { self.environment_revision };
        Ok((environment, revision, inputs.slots))
    }

    fn collect_row_inputs(&self, id: InstanceId, text: bool) -> Result<RowInputs> {
        let list = self.frame.lists.get(&id).ok_or(Error::InvalidReference)?;
        let mut inputs = RowInputs::default();
        let mut expressions = Vec::new();
        let mut bound: HashMap<usize, Vec<PropertyValue>> = HashMap::new();
        let mut ancestors = Some(list.instance);
        let mut nodes = Vec::new();
        let mut budget = Budget::for_trust(self.trust);
        while let Some(index) = ancestors {
            let i = &self.frame.instances[index as usize];
            ancestors = i.parent;
            if text || matches!(i.kind, 16 | 28) {
                nodes.push((i.node, index == list.instance));
            }
        }
        let read = |value, inputs: &mut RowInputs, expressions: &mut Vec<ExprId>| match value {
            PropertyValue::Binding(slot) => inputs.add(slot),
            PropertyValue::Expression(expr) => expressions.push(expr),
            _ => (),
        };
        while let Some((index, inside)) = nodes.pop() {
            let node = self
                .document
                .tree
                .node(index)
                .ok_or(Error::InvalidReference)?;
            let properties = node
                .properties
                .slice(&self.document.tree.properties)
                .ok_or(Error::InvalidReference)?;
            budget.charge(1 + properties.len())?;
            for (at, prop) in properties.iter().enumerate() {
                if text {
                    if !matches!(prop.key, 228 | 229) {
                        read(prop.value, &mut inputs, &mut expressions);
                    }
                } else if node.kind == 28 {
                    let local = node.locals as usize + at;
                    bound.entry(local).or_default().push(prop.value);
                } else if matches!(prop.key, 38 | 39 | 40 | 136 | 198 | 290) {
                    read(prop.value, &mut inputs, &mut expressions);
                }
            }
            let descend = if text { inside } else {
                index == self.frame.instances[list.instance as usize].node || matches!(node.kind, 15 | 19 | 28)
            };
            if descend {
                let children = node
                    .children
                    .slice(&self.document.tree.children)
                    .ok_or(Error::InvalidReference)?;
                nodes.extend(children.iter().map(|&child| (child, true)));
            }
        }
        let program = &self.document.program;
        let mut seen = HashSet::new();
        while let Some(expr) = expressions.pop() {
            if !seen.insert(expr) {
                continue;
            }
            let code = program
                .expressions
                .get(expr.0 as usize)
                .and_then(|range| range.slice(&program.instructions))
                .ok_or(Error::InvalidReference)?;
            budget.charge(1 + code.len())?;
            for op in code {
                match *op {
                    Instruction::Slot(slot) => inputs.add(slot),
                    Instruction::Local(local) => {
                        for value in bound.remove(&(local as usize)).unwrap_or_default() {
                            read(value, &mut inputs, &mut expressions);
                        }
                    }
                    Instruction::Apply(expr, _) | Instruction::Each(_, expr, _) => {
                        expressions.push(expr)
                    }
                    Instruction::Host(_, _) => inputs.asks_host = true,
                    _ => (),
                }
            }
        }
        Ok(inputs)
    }
}
