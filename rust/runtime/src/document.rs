mod property_lists;
mod shared;
pub(crate) use shared::{cached, shared};
use crate::binary::{Constants, DecodeError, DecodeProfile, Reader, Result, StateSlot};
use crate::model::*;
pub use loom_vectors::vector::{
    Clip as VectorClip, Gradient as VectorGradient, Limits as VectorLimits, Node as VectorNode,
    Paint as VectorPaint, Picture,
};

#[derive(Debug)]
pub enum Instruction {
    Push(Value),
    Slot(SlotId),
    Local(u8),
    Field(StringId),
    Index,
    Unary(u8),
    Binary(u8),
    Jump(u32),
    JumpIfFalse(u32),
    Call(u8, u8),
    Concat(u32),
    List(u32),
    Record(TableRange),
    Host(u32, u8),
    Apply(ExprId, u8),
    Each(u8, ExprId, u8),
    Frame(u8),
    Store(u8),
    ShortCircuit(u8, u32),
}

#[derive(Debug)]
pub struct HostCall {
    pub function: u32,
    pub arguments: TableRange,
}

#[derive(Clone, Copy, Debug)]
pub struct Continuation {
    pub timeout: Option<ExprId>,
    pub result_local: Option<u8>,
    pub resume: Option<ActionId>,
    pub error_local: Option<u8>,
    pub on_error: Option<ActionId>,
}

#[derive(Clone, Copy, Debug)]
pub enum TimerTarget {
    Discard,
    Bind,
    Local(u8),
    State(SlotId),
}

#[derive(Debug)]
pub enum ActionOp {
    Set(SlotId, ExprId),
    Append(SlotId, ExprId),
    Remove(SlotId, ExprId),
    Toggle(SlotId),
    Emit(StringId, TableRange),
    SetField(SlotId, ExprId, StringId, ExprId),
    Animate(u32, TableRange),
    If(ExprId, TableRange, TableRange),
    Host(HostCall),
    Bind(ExprId),
    SetLocal(u8, ExprId),
    SetIndex(SlotId, ExprId, ExprId),
    Timer(u8, ExprId, Option<ExprId>, TimerTarget, TableRange),
    CancelTimer(ExprId),
    AwaitHost(HostCall, Continuation),
    Jump(ActionId),
    AwaitGroup(bool, TableRange, Continuation),
}

#[derive(Debug)]
pub struct Action {
    pub ops: TableRange,
    pub exclusive: bool,
}

#[derive(Debug)]
pub struct Handler {
    pub name: StringId,
    pub parameters: u8,
    pub action: ActionId,
}

#[derive(Debug)]
pub struct Source {
    pub slot: SlotId,
    pub call: HostCall,
}

#[derive(Debug)]
pub(crate) struct DocumentFacts {
    pub(crate) heard: crate::display::PhysicsHeard,
    pub(crate) has_appearance: bool,
    pub(crate) has_token_fields: bool,
    pub(crate) loads_more: bool,
    pub(crate) skip_field_labels: bool,
    pub(crate) reads_media: bool,
    pub(crate) doc_has_targets: bool,
    pub(crate) matches_views: bool,
    pub(crate) animates: bool,
    pub(crate) has_reveal: bool,
    pub(crate) has_swipe: bool,
    pub(crate) has_wheel_handler: bool,
    pub(crate) has_pinch: bool,
    pub(crate) has_swallows_scroll: bool,
    pub(crate) has_blocks_paging: bool,
    pub(crate) holds_hidden_pages: bool,
    pub(crate) has_segments: bool,
    pub(crate) has_sinking_exits: bool,
    pub(crate) blend_paths: std::sync::Arc<[bool]>,
}

#[derive(Debug, Default)]
pub struct Program {
    pub expressions: Vec<TableRange>,
    pub instructions: Vec<Instruction>,
    pub literal_keys: Vec<StringId>,
    pub actions: Vec<Action>,
    pub operations: Vec<ActionOp>,
    pub arguments: Vec<ExprId>,
    pub branches: Vec<HostCall>,
    pub(crate) expr_plans: std::sync::OnceLock<Vec<crate::vm::ExprPlan>>,
    pub(crate) facts: std::sync::OnceLock<DocumentFacts>,
    pub(crate) row_reads: std::sync::OnceLock<crate::session::patched_reads::RowFieldReads>,
}

impl Program {
    #[inline]
    pub(crate) fn expr_plan(&self, expr: ExprId) -> Option<crate::vm::ExprPlan> {
        let plans = self.expr_plans.get_or_init(|| {
            self.expressions
                .iter()
                .map(|range| {
                    range
                        .slice(&self.instructions)
                        .map_or(crate::vm::ExprPlan::General, crate::vm::ExprPlan::classify)
                })
                .collect()
        });
        plans.get(expr.0 as usize).copied()
    }
}

#[derive(Debug)]
pub struct Document<'a> {
    pub title: StringId,
    pub slots: Vec<StateSlot>,
    pub functions: Vec<StringId>,
    pub constants: Constants<'a>,
    pub program: Program,
    pub tree: NodeTable,
    pub root: NodeId,
    pub handlers: Vec<Handler>,
    pub sources: Vec<Source>,
    pub meta: Option<Value>,
}

impl Document<'_> {
    pub(crate) fn row_reads(&self) -> &crate::session::patched_reads::RowFieldReads {
        self.program
            .row_reads
            .get_or_init(|| crate::session::patched_reads::RowFieldReads::build(self))
    }

    pub(crate) fn facts(&self) -> &DocumentFacts {
        self.program.facts.get_or_init(|| {
            use crate::layout::tree::Kind;
            let mut has_appearance = false;
            let mut loads_more = false;
            let mut doc_has_targets = false;
            let mut matches_views = false;
            let mut has_reveal = false;
            let mut has_swipe = false;
            let mut has_wheel_handler = false;
            let mut has_pinch = false;
            let mut has_swallows_scroll = false;
            let mut has_blocks_paging = false;
            let mut has_pager = false;
            let mut has_roll = false;
            for p in &self.tree.properties {
                match p.key {
                    267 | 268 => has_appearance = true,
                    173 => has_roll = true,
                    192 => has_pager = true,
                    217 => loads_more = true,
                    73 => matches_views = true,
                    138 => has_reveal = true,
                    157 => has_swipe = true,
                    228 | 229 => doc_has_targets = true,
                    232 | 233 => has_pinch = true,
                    235 => has_wheel_handler = true,
                    243 => has_swallows_scroll = true,
                    242 => has_blocks_paging = true,
                    _ => {}
                }
            }
            let mut skip_field_labels = true;
            let mut has_token_fields = false;
            let mut has_segments = false;
            for node in &self.tree.nodes {
                match Kind::from_code(node.kind) {
                    Some(Kind::TextField | Kind::SearchField) => skip_field_labels = false,
                    Some(Kind::TokenField) => {
                        skip_field_labels = false;
                        has_token_fields = true;
                    }
                    Some(Kind::Segments) => has_segments = true,
                    _ => {}
                }
            }
            let reads_media = self
                .functions
                .iter()
                .any(|&id| self.constants.string(id) == Some("time.media"))
                || self.constants.has_string("since")
                || has_roll;
            let animates = self
                .program
                .operations
                .iter()
                .any(|op| matches!(op, ActionOp::Animate(..)));
            let blend_paths = crate::display::Effects::blend_paths(&self.tree).into();
            DocumentFacts {
                heard: crate::display::PhysicsHeard::of(self),
                has_appearance,
                has_token_fields,
                loads_more,
                skip_field_labels,
                reads_media,
                doc_has_targets,
                matches_views,
                animates,
                has_reveal,
                has_swipe,
                has_wheel_handler,
                has_pinch,
                has_swallows_scroll,
                has_blocks_paging,
                holds_hidden_pages: has_pager && !doc_has_targets,
                has_segments,
                has_sinking_exits: self.constants.any_string(|string| string.contains("+below")),
                blend_paths,
            }
        })
    }

    pub fn into_owned(self) -> Document<'static> {
        Document {
            constants: self.constants.into_owned(),
            title: self.title,
            slots: self.slots,
            functions: self.functions,
            program: self.program,
            tree: self.tree,
            root: self.root,
            handlers: self.handlers,
            sources: self.sources,
            meta: self.meta,
        }
    }
}

#[derive(Default)]
struct Counts {
    slots: u32,
    functions: u32,
    expressions: u32,
    actions: u32,
}

impl Reader<'_> {
    fn charge(&mut self, count: u32) -> Result<()> {
        self.instructions_left = self
            .instructions_left
            .checked_sub(count as usize)
            .ok_or_else(|| self.error("too many instructions"))?;
        Ok(())
    }

    fn instruction(&mut self, p: &mut Program, c: &Counts) -> Result<Instruction> {
        use Instruction::*;
        Ok(match self.byte()? {
            0 => Push(self.value(0)?),
            1 => Slot(SlotId(self.index(c.slots)?)),
            2 => Local(self.uint(255)? as u8),
            3 => Field(self.string_id()?),
            4 => Index,
            5 => {
                let op = self.byte()?;
                if op > 1 {
                    return Err(self.error("bad unary"));
                }
                Unary(op)
            }
            6 => {
                let op = self.byte()?;
                if op > 13 {
                    return Err(self.error("bad binary"));
                }
                Binary(op)
            }
            7 => Jump(self.uint(4096)?),
            8 => JumpIfFalse(self.uint(4096)?),
            9 => {
                let op = self.byte()?;
                if op > 112 || self.version < 7 && op >= 41 || self.version < 8 && op >= 62 {
                    return Err(self.error("bad builtin"));
                }
                Call(op, self.byte()?)
            }
            10 => Concat(self.uint(4096)?),
            11 => List(self.uint(4096)?),
            12 => {
                let start = p.literal_keys.len() as u32;
                let count = self.uint(256)?;
                for _ in 0..count {
                    p.literal_keys.push(self.string_id()?);
                }
                Record(TableRange { start, count })
            }
            13 => {
                let f = self.index(c.functions)?;
                let n = self.byte()?;
                if n > 16 {
                    return Err(self.error("too many arguments"));
                }
                Host(f, n)
            }
            14 => {
                let f = ExprId(self.index(c.expressions)?);
                let n = self.byte()?;
                if n > 64 {
                    return Err(self.error("too many arguments"));
                }
                Apply(f, n)
            }
            15 => {
                let op = self.byte()?;
                if op > 12 || self.version < 7 && op == 12 {
                    return Err(self.error("bad each op"));
                }
                Each(op, ExprId(self.index(c.expressions)?), self.byte()?)
            }
            16 if self.version >= 8 => {
                let n = self.byte()?;
                if n > 64 {
                    return Err(self.error("frame too large"));
                }
                Frame(n)
            }
            17 if self.version >= 8 => {
                let n = self.byte()?;
                if n >= 64 {
                    return Err(self.error("bad store"));
                }
                Store(n)
            }
            18 if self.version >= 10 => {
                let op = self.byte()?;
                if !(11..=13).contains(&op) {
                    return Err(self.error("bad short circuit"));
                }
                ShortCircuit(op, self.uint(4096)?)
            }
            _ => return Err(self.error("bad instr")),
        })
    }

    fn args(&mut self, p: &mut Program, c: &Counts, max: u32) -> Result<TableRange> {
        let start = p.arguments.len() as u32;
        let count = self.uint(max)?;
        for _ in 0..count {
            p.arguments.push(ExprId(self.index(c.expressions)?));
        }
        Ok(TableRange { start, count })
    }

    fn host(&mut self, p: &mut Program, c: &Counts) -> Result<HostCall> {
        Ok(HostCall {
            function: self.index(c.functions)?,
            arguments: self.args(p, c, 16)?,
        })
    }

    fn continuation(&mut self, c: &Counts) -> Result<Continuation> {
        Ok(Continuation {
            timeout: self.uint(c.expressions)?.checked_sub(1).map(ExprId),
            result_local: self.uint(255)?.checked_sub(1).map(|i| i as u8),
            resume: self.uint(c.actions)?.checked_sub(1).map(ActionId),
            error_local: self.uint(255)?.checked_sub(1).map(|i| i as u8),
            on_error: self.uint(c.actions)?.checked_sub(1).map(ActionId),
        })
    }

    fn expr(&mut self, c: &Counts) -> Result<ExprId> {
        self.index(c.expressions).map(ExprId)
    }
    fn slot(&mut self, c: &Counts) -> Result<SlotId> {
        self.index(c.slots).map(SlotId)
    }

    fn ops(&mut self, p: &mut Program, c: &Counts, depth: u8) -> Result<TableRange> {
        use ActionOp::*;
        if depth >= 16 {
            return Err(self.error("actions too deep"));
        }
        let count = self.uint(1024)?;
        self.charge(count)?;
        let mut ops = Vec::new();
        for _ in 0..count {
            ops.push(match self.byte()? {
                0 => Set(self.slot(c)?, self.expr(c)?),
                1 => Append(self.slot(c)?, self.expr(c)?),
                2 => Remove(self.slot(c)?, self.expr(c)?),
                3 => Toggle(self.slot(c)?),
                4 => Emit(self.string_id()?, self.args(p, c, 64)?),
                5 => SetField(
                    self.slot(c)?,
                    self.expr(c)?,
                    self.string_id()?,
                    self.expr(c)?,
                ),
                6 => Animate(self.uint(60_000)?, self.ops(p, c, depth + 1)?),
                7 => If(
                    self.expr(c)?,
                    self.ops(p, c, depth + 1)?,
                    self.ops(p, c, depth + 1)?,
                ),
                8 => Host(self.host(p, c)?),
                9 => Bind(self.expr(c)?),
                10 => SetLocal(self.uint(255)? as u8, self.expr(c)?),
                11 => SetIndex(self.slot(c)?, self.expr(c)?, self.expr(c)?),
                12 if self.version >= 7 => {
                    let kind = self.byte()?;
                    if kind > 3 {
                        return Err(self.error("bad timer kind"));
                    }
                    let delay = self.expr(c)?;
                    let key = self.uint(c.expressions)?.checked_sub(1).map(ExprId);
                    if key.is_some() != (kind >= 2) {
                        return Err(self.error("bad timer key"));
                    }
                    let target = match self.byte()? {
                        0 => TimerTarget::Discard,
                        1 => TimerTarget::Bind,
                        2 => TimerTarget::Local(self.uint(255)? as u8),
                        3 => TimerTarget::State(self.slot(c)?),
                        _ => return Err(self.error("bad timer target")),
                    };
                    Timer(kind, delay, key, target, self.ops(p, c, depth + 1)?)
                }
                13 if self.version >= 7 => CancelTimer(self.expr(c)?),
                14 if self.version >= 7 => AwaitHost(self.host(p, c)?, self.continuation(c)?),
                15 if self.version >= 7 => Jump(ActionId(self.index(c.actions)?)),
                16 if self.version >= 8 => {
                    let mode = self.byte()?;
                    let count = self.uint(8)?;
                    if mode > 1 || count < 2 {
                        return Err(self.error("bad await group"));
                    }
                    let start = p.branches.len() as u32;
                    for _ in 0..count {
                        let call = self.host(p, c)?;
                        p.branches.push(call);
                    }
                    AwaitGroup(
                        mode == 1,
                        TableRange { start, count },
                        self.continuation(c)?,
                    )
                }
                _ => return Err(self.error("bad action op")),
            });
        }
        let start = p.operations.len() as u32;
        p.operations.extend(ops);
        Ok(TableRange { start, count })
    }

    fn program(&mut self, c: &mut Counts) -> Result<Program> {
        let mut p = Program::default();
        c.expressions = self.uint(200_000)?;
        for _ in 0..c.expressions {
            let count = self.uint(4096)?;
            self.charge(count)?;
            let start = p.instructions.len() as u32;
            let mut invalid = false;
            for pc in 0..count {
                let op = self.instruction(&mut p, c)?;
                if let Instruction::Jump(t)
                | Instruction::JumpIfFalse(t)
                | Instruction::ShortCircuit(_, t) = op
                {
                    invalid |= t <= pc || t > count;
                }
                p.instructions.push(op);
            }
            if invalid {
                return Err(self.error("bad jump target"));
            }
            p.expressions.push(TableRange { start, count });
        }
        c.actions = self.uint(200_000)?;
        for _ in 0..c.actions {
            let ops = self.ops(&mut p, c, 0)?;
            p.actions.push(Action {
                ops,
                exclusive: false,
            });
        }
        Ok(p)
    }

    fn properties(&mut self, c: &Counts, count: u32, out: &mut Vec<Property>) -> Result<()> {
        for _ in 0..count {
            let low = self.byte()?;
            let tag = self.byte()?;
            if tag >= 4 && self.version < 9 {
                return Err(self.error("bad prop tag"));
            }
            let key = (u16::from(tag >> 2) << 8) | u16::from(low);
            if key > 293 || matches!(key, 190 | 191 | 214) {
                return Err(self.error("bad prop key"));
            }
            let value = match tag & 3 {
                0 => PropertyValue::Constant(self.value(0)?),
                1 => PropertyValue::Expression(self.expr(c)?),
                2 => PropertyValue::Binding(self.slot(c)?),
                _ => PropertyValue::Action(ActionId(self.index(c.actions)?)),
            };
            out.push(Property { key, value });
        }
        Ok(())
    }

    fn nodes(&mut self, c: &Counts) -> Result<(NodeTable, NodeId)> {
        let node_count = self.uint(200_000)?;
        let nodes = (node_count as usize).min((self.input.len() - self.position) / 4);
        let mut pool = property_lists::PropertyLists::new(nodes);
        let mut tree = NodeTable {
            nodes: Vec::with_capacity(nodes),
            ..Default::default()
        };
        for _ in 0..node_count {
            let kind = self.byte()?;
            if kind > 48 || matches!(kind, 40 | 46) {
                return Err(self.error("bad node kind"));
            }
            let locals = self.byte()?;
            let properties = pool.read(self, c, &mut tree.properties)?;
            let children = TableRange {
                start: tree.children.len() as u32,
                count: self.uint(node_count)?,
            };
            for _ in 0..children.count {
                tree.children.push(NodeId(self.index(node_count)?));
            }
            tree.nodes.push(Node {
                kind,
                locals,
                properties,
                children,
            });
        }
        Ok((tree, NodeId(self.index(node_count.max(1))?)))
    }
}

fn validate_tree(tree: &NodeTable, root: NodeId, limit: usize) -> Result<()> {
    let mut seen = vec![false; tree.nodes.len()];
    let mut stack = vec![(root, 0)];
    seen[root.0 as usize] = true;
    while let Some((node, depth)) = stack.pop() {
        let range = tree.nodes[node.0 as usize].children;
        for child in &tree.children[range.start as usize..(range.start + range.count) as usize] {
            let i = child.0 as usize;
            if seen[i] {
                return Err(DecodeError {
                    offset: i,
                    message: "node graph is not a tree".into(),
                });
            }
            if depth >= limit {
                return Err(DecodeError {
                    offset: i,
                    message: "tree too deep".into(),
                });
            }
            seen[i] = true;
            if tree.nodes[i].children.count != 0 {
                stack.push((*child, depth + 1));
            }
        }
    }
    Ok(())
}

impl<'a> Document<'a> {
    pub fn vectors(&self) -> &[Picture<'a>] {
        &self.constants.vectors
    }
}

pub fn decode(bytes: &[u8], profile: DecodeProfile) -> Result<Document<'_>> {
    decode_with_vector_limits(bytes, profile, VectorLimits::APP)
}

pub fn decode_with_vector_limits(
    bytes: &[u8],
    profile: DecodeProfile,
    limits: VectorLimits,
) -> Result<Document<'_>> {
    let mut r = Reader::new(bytes, profile)?;
    let (title, slots, functions) = r.read_state()?;
    let mut c = Counts {
        slots: slots.len() as u32,
        functions: functions.len() as u32,
        ..Counts::default()
    };
    let mut program = r.program(&mut c)?;
    let (tree, root) = r.nodes(&c)?;
    let mut handlers = Vec::new();
    if r.version >= 3 {
        let count = r.uint(256)?;
        for _ in 0..count {
            handlers.push(Handler {
                name: r.name(64, false)?,
                parameters: r.uint(16)? as u8,
                action: ActionId(r.index(c.actions)?),
            });
        }
    }
    let mut sources = Vec::new();
    let mut meta = None;
    if r.version >= 4 {
        let count = r.uint(64)?;
        for _ in 0..count {
            sources.push(Source {
                slot: r.slot(&c)?,
                call: r.host(&mut program, &c)?,
            });
        }
        let value = r.value(0)?;
        let Value::Record(id) = value else {
            return Err(r.error("bad meta"));
        };
        if r.constants
            .record(id)
            .is_none_or(|(keys, _)| keys.len() > 64)
        {
            return Err(r.error("too much meta"));
        }
        meta = Some(value);
    }
    if r.version >= 5 {
        let count = r.uint(4096)?;
        let mut nodes = limits.max_nodes;
        let mut points = limits.max_points;
        for _ in 0..count {
            let picture =
                Picture::read(r.input, &mut r.position, &limits).map_err(|e| DecodeError {
                    offset: e.offset,
                    message: e.message.into_owned(),
                })?;
            nodes = nodes
                .checked_sub(picture.nodes.len())
                .and_then(|n| n.checked_sub(picture.clip_nodes.len()))
                .ok_or_else(|| r.error("vectors over limit"))?;
            points = points
                .checked_sub(picture.point_count())
                .ok_or_else(|| r.error("vectors over limit"))?;
            r.constants.vectors.push(picture);
        }
    }
    if r.version >= 7 && r.position < bytes.len() {
        let count = r.uint(c.actions)?;
        for _ in 0..count {
            program.actions[r.index(c.actions)? as usize].exclusive = true;
        }
    }
    if tree.nodes.is_empty() {
        return Err(r.error("no nodes"));
    }
    if r.position != bytes.len() {
        return Err(r.error("trailing bytes"));
    }
    validate_tree(&tree, root, profile.depth())?;
    Ok(Document {
        title,
        slots,
        functions,
        constants: r.constants,
        program,
        tree,
        root,
        handlers,
        sources,
        meta,
    })
}
