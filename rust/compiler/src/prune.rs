use crate::{ActionOp, Document, Expr, Instr, Node, NodeKind, Prop, PropKey, PropValue, Value};
use std::collections::BTreeSet;

struct Places {
    ids: Vec<i32>,
    pending: Vec<usize>,
    indexed: bool,
}

impl Places {
    fn new(count: usize) -> Self {
        Self { ids: vec![-1; count], pending: Vec::new(), indexed: false }
    }

    fn visit(&mut self, index: &mut i32) {
        if *index < 0 {
            return;
        }
        let id = &mut self.ids[*index as usize];
        if self.indexed {
            *index = *id;
        } else if *id == -1 {
            *id = 0;
            self.pending.push(*index as usize);
        }
    }

    fn retain<T>(&mut self, values: &mut Vec<T>) {
        let mut next = 0;
        let mut ids = self.ids.iter_mut();
        values.retain(|_| {
            let id = ids.next().unwrap();
            if *id < 0 {
                return false;
            }
            *id = next;
            next += 1;
            true
        });
        self.indexed = true;
    }
}

fn emits(op: &ActionOp) -> bool {
    match op {
        ActionOp::Emit { .. } => true,
        ActionOp::Animate { ops, .. } | ActionOp::Timer { ops, .. } => ops.iter().any(emits),
        ActionOp::IfElse { then, otherwise, .. } => then.iter().chain(otherwise).any(emits),
        _ => false,
    }
}

fn visit_ops(ops: &mut [ActionOp], exprs: &mut Places, actions: &mut Places) {
    use ActionOp::*;
    for op in ops {
        match op {
            Set { expr, .. }
            | Append { expr, .. }
            | Bind { expr }
            | CancelTimer { expr }
            | SetLocal { expr, .. }
            | Remove { index: expr, .. } => exprs.visit(expr),
            Toggle { .. } => {}
            Emit { args, .. } | Host { args, .. } => {
                for arg in args {
                    exprs.visit(arg);
                }
            }
            SetField { index, expr, .. } | SetIndex { index, expr, .. } => {
                exprs.visit(index);
                exprs.visit(expr);
            }
            Animate { ops, .. } => visit_ops(ops, exprs, actions),
            Timer { key, delay, ops, .. } => {
                if let Some(key) = key {
                    exprs.visit(key);
                }
                exprs.visit(delay);
                visit_ops(ops, exprs, actions);
            }
            IfElse { cond, then, otherwise } => {
                exprs.visit(cond);
                visit_ops(then, exprs, actions);
                visit_ops(otherwise, exprs, actions);
            }
            Jump { action } => actions.visit(action),
            AwaitHost { args, site, .. } => {
                for arg in args {
                    exprs.visit(arg);
                }
                exprs.visit(&mut site.timeout);
                actions.visit(&mut site.resume);
                actions.visit(&mut site.on_error);
            }
            AwaitGroup { branches, site, .. } => {
                for branch in branches {
                    for arg in &mut branch.args {
                        exprs.visit(arg);
                    }
                }
                exprs.visit(&mut site.timeout);
                actions.visit(&mut site.resume);
                actions.visit(&mut site.on_error);
            }
        }
    }
}

fn visit_expr(expr: &mut Expr, exprs: &mut Places) {
    for op in &mut expr.code {
        if let Instr::Each(_, id, _) | Instr::Apply(id, _) = op {
            exprs.visit(id);
        }
    }
}

impl Document {
    fn prune_nodes(&mut self) {
        let mut nodes = Places::new(self.nodes.len());
        nodes.visit(&mut self.root);
        while let Some(id) = nodes.pending.pop() {
            for child in &mut self.nodes[id].children {
                nodes.visit(child);
            }
        }
        if !nodes.ids.contains(&-1) {
            return;
        }
        let mut names = Vec::new();
        for key in [PropKey::Id, PropKey::AccessibilityRole] {
            let mut hidden = BTreeSet::new();
            let mut visible = BTreeSet::new();
            for (node, &id) in self.nodes.iter().zip(&nodes.ids) {
                if let Some(PropValue::Constant(Value::String(name))) = node.prop(key)
                    && !name.is_empty()
                {
                    if id < 0 {
                        hidden.insert(name.clone());
                    } else {
                        visible.insert(name.clone());
                    }
                }
            }
            for name in hidden.difference(&visible) {
                let prop = Prop::new(key, PropValue::Constant(Value::String(name.clone())));
                names.push(Node::new(NodeKind::Vstack, vec![prop], vec![]));
            }
        }
        nodes.retain(&mut self.nodes);
        nodes.visit(&mut self.root);
        for node in &mut self.nodes {
            for child in &mut node.children {
                nodes.visit(child);
            }
        }
        self.nodes.extend(names);
    }

    fn visit_roots(&mut self, exprs: &mut Places, actions: &mut Places) {
        for node in &mut self.nodes {
            for prop in &mut node.props {
                match &mut prop.value {
                    PropValue::Expr(id) => exprs.visit(id),
                    PropValue::Action(id) => actions.visit(id),
                    _ => {}
                }
            }
        }
        for source in &mut self.sources {
            for arg in &mut source.args {
                exprs.visit(arg);
            }
        }
        for handler in &mut self.handlers {
            actions.visit(&mut handler.action);
        }
    }

    pub(crate) fn prune(&mut self) {
        self.prune_nodes();
        let mut exprs = Places::new(self.exprs.len());
        let mut actions = Places::new(self.actions.len());
        self.visit_roots(&mut exprs, &mut actions);
        for (index, action) in self.actions.iter().enumerate() {
            if action.ops.iter().any(emits) {
                actions.visit(&mut (index as i32));
            }
        }
        while let Some(index) = actions.pending.pop() {
            visit_ops(&mut self.actions[index].ops, &mut exprs, &mut actions);
        }
        while let Some(index) = exprs.pending.pop() {
            visit_expr(&mut self.exprs[index], &mut exprs);
        }
        if !exprs.ids.contains(&-1) && !actions.ids.contains(&-1) {
            return;
        }
        exprs.retain(&mut self.exprs);
        actions.retain(&mut self.actions);
        self.visit_roots(&mut exprs, &mut actions);
        for action in &mut self.actions {
            visit_ops(&mut action.ops, &mut exprs, &mut actions);
        }
        for expr in &mut self.exprs {
            visit_expr(expr, &mut exprs);
        }
    }
}
