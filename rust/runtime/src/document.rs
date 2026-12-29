pub mod property_lists;
mod shared;
pub(crate) use shared::{cached, shared};
use crate::binary::{Constants, Cursor, DecodeError, DecodeProfile, Reader, Result, StateSlot};
use crate::model::*;
pub use loom_vectors::vector::{
    Clip as VectorClip, Gradient as VectorGradient, Limits as VectorLimits, Node as VectorNode,
    Paint as VectorPaint, Picture,
};

pub fn instruction_version(tag: u8, operand: u8) -> u16 {
    match (tag, operand) {
        (9, 62..) | (16 | 17, _) => 8,
        (9, 41..) | (15, 12) => 7,
        (18, _) => 10,
        _ => 1,
    }
}

pub fn action_version(tag: u8) -> u16 {
    match tag {
        12..=15 => 7,
        16 => 8,
        _ => 1,
    }
}

pub fn valid_timer(kind: u8, keyed: bool) -> bool {
    (kind >= 2) == keyed
}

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

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BlendPath {
    pub blends: bool,
    pub holds_cut: bool,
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
    pub(crate) blend_paths: std::sync::Arc<[BlendPath]>,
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
    pub(crate) parts: std::sync::OnceLock<crate::session::parts::KnownParts>,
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
            let mut has_media_clock = false;
            for p in &self.tree.properties {
                match p.key {
                    267 | 268 => has_appearance = true,
                    170 | 173 => has_media_clock = true,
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
                || has_media_clock;
            let animates = self
                .program
                .operations
                .iter()
                .any(|op| matches!(op, ActionOp::Animate(..)));
            let blend_paths = crate::display::Effects::blend_paths(self).into();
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
                has_sinking_exits: self.constants.any_string(|string| string.as_bytes().contains(&b'+') && string.contains("+below")),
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

struct Jumps {
    from: u32,
    end: u32,
    are_invalid: bool,
}

impl Jumps {
    #[inline(always)]
    fn target(&mut self, at: &mut Cursor<'_>) -> Result<u32> {
        let target = at.uint(4096)?;
        self.are_invalid |= target <= self.from || target > self.end;
        Ok(target)
    }
}

impl Reader<'_> {
    fn charge(&mut self, count: u32) -> Result<()> {
        self.instructions_left = self
            .instructions_left
            .checked_sub(count as usize)
            .ok_or_else(|| self.error("too many instructions"))?;
        Ok(())
    }

    #[inline(always)]
    fn instruction(&mut self, at: &mut Cursor<'_>, keys: &mut Vec<StringId>, c: &Counts, jumps: &mut Jumps, slot: &mut Instruction) -> Result<()> {
        use Instruction::*;
        let strings = self.constants.string_count();
        match at.byte()? {
            0 => self.constant(at, |value| *slot = Push(value))?,
            1 => *slot = Slot(SlotId(at.index(c.slots)?)),
            2 => *slot = Local(at.uint(255)? as u8),
            3 => *slot = Field(at.string_id(strings)?),
            4 => *slot = Index,
            5 => {
                let op = at.byte()?;
                if op > 1 {
                    return Err(at.error("bad unary"));
                }
                *slot = Unary(op);
            }
            6 => {
                let op = at.byte()?;
                if op > 13 {
                    return Err(at.error("bad binary"));
                }
                *slot = Binary(op);
            }
            7 => *slot = Jump(jumps.target(at)?),
            8 => *slot = JumpIfFalse(jumps.target(at)?),
            9 => {
                let op = at.byte()?;
                if op > 112 || self.version < instruction_version(9, op) {
                    return Err(at.error("bad builtin"));
                }
                *slot = Call(op, at.byte()?);
            }
            10 => *slot = Concat(at.uint(4096)?),
            11 => *slot = List(at.uint(4096)?),
            12 => {
                let start = keys.len() as u32;
                let count = at.uint(256)?;
                for _ in 0..count {
                    keys.push(at.string_id(strings)?);
                }
                *slot = Record(TableRange { start, count });
            }
            13 => {
                let f = at.index(c.functions)?;
                let n = at.byte()?;
                if n > 16 {
                    return Err(at.error("too many arguments"));
                }
                *slot = Host(f, n);
            }
            14 => {
                let f = ExprId(at.index(c.expressions)?);
                let n = at.byte()?;
                if n > 64 {
                    return Err(at.error("too many arguments"));
                }
                *slot = Apply(f, n);
            }
            15 => {
                let op = at.byte()?;
                if op > 12 || self.version < instruction_version(15, op) {
                    return Err(at.error("bad each op"));
                }
                *slot = Each(op, ExprId(at.index(c.expressions)?), at.byte()?);
            }
            16 if self.version >= instruction_version(16, 0) => {
                let n = at.byte()?;
                if n > 64 {
                    return Err(at.error("frame too large"));
                }
                *slot = Frame(n);
            }
            17 if self.version >= instruction_version(17, 0) => {
                let n = at.byte()?;
                if n >= 64 {
                    return Err(at.error("bad store"));
                }
                *slot = Store(n);
            }
            18 if self.version >= instruction_version(18, 0) => {
                let op = at.byte()?;
                if !(11..=13).contains(&op) {
                    return Err(at.error("bad short circuit"));
                }
                *slot = ShortCircuit(op, jumps.target(at)?);
            }
            _ => return Err(at.error("bad instr")),
        }
        Ok(())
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

    #[inline(always)]
    fn expr(&mut self, c: &Counts) -> Result<ExprId> {
        self.index(c.expressions).map(ExprId)
    }
    #[inline(always)]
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
        let base = self.pending_ops.len();
        for _ in 0..count {
            let op = match self.byte()? {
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
                12 if self.version >= action_version(12) => {
                    let kind = self.byte()?;
                    if kind > 3 {
                        return Err(self.error("bad timer kind"));
                    }
                    let delay = self.expr(c)?;
                    let key = self.uint(c.expressions)?.checked_sub(1).map(ExprId);
                    if !valid_timer(kind, key.is_some()) {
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
                13 if self.version >= action_version(13) => CancelTimer(self.expr(c)?),
                14 if self.version >= action_version(14) => AwaitHost(self.host(p, c)?, self.continuation(c)?),
                15 if self.version >= action_version(15) => Jump(ActionId(self.index(c.actions)?)),
                16 if self.version >= action_version(16) => {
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
            };
            self.pending_ops.push(op);
        }
        let start = p.operations.len() as u32;
        p.operations.extend(self.pending_ops.drain(base..));
        Ok(TableRange { start, count })
    }

    #[inline(never)]
    fn expressions(&mut self, p: &mut Program, c: &Counts) -> Result<()> {
        for _ in 0..c.expressions {
            let count = self.uint(4096)?;
            self.charge(count)?;
            let start = p.instructions.len();
            let room = self.room(count);
            if p.instructions.capacity() - start < room {
                p.instructions.reserve_exact(room.max(start / 8));
            }
            p.instructions.resize_with(start + room, || Instruction::Index);
            let mut jumps = Jumps { from: 0, end: count, are_invalid: false };
            let mut at = self.cursor;
            for slot in &mut p.instructions[start..] {
                self.instruction(&mut at, &mut p.literal_keys, c, &mut jumps, slot)?;
                jumps.from += 1;
            }
            self.cursor = at;
            if jumps.from < count {
                return Err(self.error("unexpected end"));
            }
            if jumps.are_invalid {
                return Err(self.error("bad jump target"));
            }
            p.expressions.push(TableRange { start: start as u32, count });
        }
        Ok(())
    }

    fn program(&mut self, c: &mut Counts) -> Result<Program> {
        let mut p = Program::default();
        c.expressions = self.uint(200_000)?;
        p.expressions.reserve_exact(self.room(c.expressions));
        p.instructions.reserve_exact(self.room(c.expressions * 4).min(self.instructions_left));
        self.expressions(&mut p, c)?;
        c.actions = self.uint(200_000)?;
        p.actions.reserve_exact(self.room(c.actions));
        for _ in 0..c.actions {
            let ops = self.ops(&mut p, c, 0)?;
            p.actions.push(Action {
                ops,
                exclusive: false,
            });
        }
        Ok(p)
    }

    #[inline(always)]
    fn constant(&mut self, at: &mut Cursor<'_>, put: impl FnOnce(Value)) -> Result<()> {
        self.values_left = self
            .values_left
            .checked_sub(1)
            .ok_or_else(|| at.error("too many constant values"))?;
        let tag = at.byte()?;
        if tag <= 5 {
            return at.scalar(tag, self.constants.string_count(), put);
        }
        put(self.apart(at, |r| r.nested(tag, 1))?);
        Ok(())
    }

    #[inline(always)]
    fn properties(&mut self, c: &Counts, count: u32, out: &mut Vec<Property>) -> Result<()> {
        let mut at = self.cursor;
        let last_tag = if self.version < 9 { 3 } else { u8::MAX };
        for _ in 0..count {
            let low = at.byte()?;
            let tag = at.byte()?;
            if tag > last_tag {
                return Err(at.error("bad prop tag"));
            }
            let key = (u16::from(tag >> 2) << 8) | u16::from(low);
            if key > 293 || matches!(key, 190 | 191 | 214) {
                return Err(at.error("bad prop key"));
            }
            let mut put = |value| out.push(Property { key, value });
            let kind = tag & 3;
            if kind == 1 {
                put(PropertyValue::Expression(ExprId(at.index(c.expressions)?)));
            } else if kind == 0 {
                self.constant(&mut at, |value| put(PropertyValue::Constant(value)))?;
            } else if kind == 2 {
                put(PropertyValue::Binding(SlotId(at.index(c.slots)?)));
            } else {
                put(PropertyValue::Action(ActionId(at.index(c.actions)?)));
            }
        }
        self.position = at.position;
        Ok(())
    }

    #[inline(never)]
    fn nodes(&mut self, c: &Counts) -> Result<(NodeTable, NodeId, bool)> {
        let mut at = self.cursor;
        let node_count = at.uint(200_000)?;
        let nodes = (node_count as usize).min((at.input.len() - at.position) / 4);
        let mut pool = property_lists::PropertyLists::new(nodes);
        let mut tree = NodeTable {
            nodes: Vec::with_capacity(nodes),
            children: Vec::with_capacity(nodes),
            properties: Vec::new(),
        };
        let mut heights = Vec::with_capacity(nodes);
        let mut is_surely_tree = true;
        for _ in 0..node_count {
            let kind = at.byte()?;
            if kind > 48 || matches!(kind, 40 | 46) {
                return Err(at.error("bad node kind"));
            }
            let locals = at.byte()?;
            let properties = pool.read(self, &mut at, c, &mut tree.properties)?;
            let children = TableRange {
                start: tree.children.len() as u32,
                count: at.uint(node_count)?,
            };
            let mut height = 0;
            for _ in 0..children.count {
                let child = at.index(node_count)?;
                tree.children.push(NodeId(child));
                match heights.get_mut(child as usize) {
                    Some(below) if *below != TAKEN => height = height.max(std::mem::replace(below, TAKEN) + 1),
                    _ => is_surely_tree = false,
                }
            }
            heights.push(height.min(TAKEN - 1));
            tree.nodes.push(Node {
                kind,
                locals,
                properties,
                children,
            });
        }
        let root = NodeId(at.index(node_count.max(1))?);
        self.position = at.position;
        is_surely_tree &= heights.get(root.0 as usize).is_some_and(|height| usize::from(*height) <= self.profile.depth());
        Ok((tree, root, is_surely_tree))
    }
}

const TAKEN: u8 = u8::MAX;

pub enum TreeError {
    Repeated(usize),
    Depth(usize),
}

pub fn validate_links<I: ExactSizeIterator<Item = usize>>(
    count: usize,
    root: usize,
    limit: usize,
    children: impl Fn(usize) -> I,
) -> std::result::Result<(), TreeError> {
    if root >= count {
        return Err(TreeError::Repeated(root));
    }
    let mut seen = vec![false; count];
    let mut stack = vec![(root, 0)];
    seen[root] = true;
    while let Some((node, depth)) = stack.pop() {
        for i in children(node) {
            if i >= count || seen[i] {
                return Err(TreeError::Repeated(i));
            }
            if depth >= limit {
                return Err(TreeError::Depth(i));
            }
            seen[i] = true;
            if children(i).len() != 0 {
                stack.push((i, depth + 1));
            }
        }
    }
    Ok(())
}

fn validate_tree(tree: &NodeTable, root: NodeId, limit: usize) -> Result<()> {
    validate_links(tree.nodes.len(), root.0 as usize, limit, |i| {
        let range = tree.nodes[i].children;
        tree.children[range.start as usize..(range.start + range.count) as usize]
            .iter().map(|id| id.0 as usize)
    }).map_err(|error| match error {
        TreeError::Repeated(offset) => DecodeError { offset, message: "node graph is not a tree".into() },
        TreeError::Depth(offset) => DecodeError { offset, message: "tree too deep".into() },
    })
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
    let (tree, root, is_surely_tree) = r.nodes(&c)?;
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
    if !is_surely_tree {
        validate_tree(&tree, root, profile.depth())?;
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn program(code: &[u8]) -> Result<Program> {
        let bytes = [b"LOOM\x0a\0\0\0", code].concat();
        let mut r = Reader::new(&bytes, DecodeProfile::Standard)?;
        r.program(&mut Counts { slots: 1, ..Counts::default() })
    }

    #[test]
    fn jumps_go_forward_and_a_bad_target_is_told_after_the_whole_expression() {
        for jump in [&[7][..], &[8], &[18, 11]] {
            for target in 0..=4 {
                let code = [&[1, 3, 4], jump, &[target, 4, 0]].concat();
                let end = code.len() + 7;
                match program(&code) {
                    Ok(p) => {
                        assert!((2..=3).contains(&target));
                        let (Instruction::Jump(to) | Instruction::JumpIfFalse(to) | Instruction::ShortCircuit(11, to)) =
                            p.instructions[1]
                        else {
                            panic!()
                        };
                        assert_eq!((to, p.instructions.len()), (u32::from(target), 3));
                    }
                    Err(e) => {
                        assert!(!(2..=3).contains(&target));
                        assert_eq!((e.message.as_str(), e.offset), ("bad jump target", end));
                    }
                }
            }
        }
        let e = program(&[1, 2, 7, 0, 99]).unwrap_err();
        assert_eq!((e.message.as_str(), e.offset), ("bad instr", 13));
        let e = program(&[1, 2, 7, 0]).unwrap_err();
        assert_eq!((e.message.as_str(), e.offset), ("unexpected end", 12));
    }

    #[test]
    fn nested_actions_come_before_the_action_that_holds_them() {
        let p = program(&[1, 1, 4, 2, 3, 3, 0, 7, 0, 1, 3, 0, 2, 3, 0, 9, 0, 3, 0, 1, 3, 0]).unwrap();
        let ranges: Vec<_> = p.actions.iter().map(|action| (action.ops.start, action.ops.count)).collect();
        assert_eq!(ranges, [(3, 3), (6, 1)]);
        assert!(matches!(
            p.operations[..],
            [
                ActionOp::Toggle(_),
                ActionOp::Toggle(_),
                ActionOp::Bind(_),
                ActionOp::Toggle(_),
                ActionOp::If(_, TableRange { start: 0, count: 1 }, TableRange { start: 1, count: 2 }),
                ActionOp::Toggle(_),
                ActionOp::Toggle(_),
            ]
        ));
        let e = program(&[1, 1, 4, 1, 1, 7, 0, 1, 3, 0, 1, 99]).unwrap_err();
        assert_eq!((e.message.as_str(), e.offset), ("bad action op", 20));
    }

    #[test]
    fn only_what_the_root_reaches_must_be_a_tree_of_bounded_depth() {
        let told = |children: &[Vec<u8>], root: u8| {
            let mut bytes = b"LOOM\x01\0\x01\0\0\0\0\0".to_vec();
            bytes.push(children.len() as u8);
            for children in children {
                bytes.extend([0, 0, 0, children.len() as u8]);
                bytes.extend(children);
            }
            bytes.push(root);
            decode(&bytes, DecodeProfile::Standard).map(|_| ()).map_err(|e| (e.message, e.offset))
        };
        let shared = Err(("node graph is not a tree".to_string(), 0));
        assert_eq!(told(&[vec![], vec![], vec![0, 1]], 2), Ok(()));
        assert_eq!(told(&[vec![1], vec![]], 0), Ok(()));
        assert_eq!(told(&[vec![], vec![0]], 0), Ok(()));
        assert_eq!(told(&[vec![], vec![0], vec![0]], 1), Ok(()));
        assert_eq!(told(&[vec![], vec![0], vec![0, 1]], 2), shared);
        assert_eq!(told(&[vec![], vec![0, 0]], 1), shared);
        assert_eq!(told(&[vec![0]], 0), shared);
        let chain = |count: u8| (0..count).map(|i| i.checked_sub(1).into_iter().collect()).collect::<Vec<_>>();
        assert_eq!(told(&chain(65), 64), Ok(()));
        assert_eq!(told(&chain(66), 64), Ok(()));
        assert_eq!(told(&chain(66), 65), Err(("tree too deep".to_string(), 0)));
    }

    #[test]
    fn at_most_an_eighth_of_the_instruction_table_is_spare() {
        let expression = [&[20][..], &[4; 20]].concat();
        let p = program(&[&[0xac, 2], &expression.repeat(300)[..], &[0]].concat()).unwrap();
        assert_eq!((p.expressions.len(), p.instructions.len()), (300, 6000));
        assert!(p.instructions.capacity() <= 6000 + 6000 / 8, "{}", p.instructions.capacity());
    }

    #[test]
    fn large_counts_in_a_short_program_fail_where_the_bytes_end() {
        let e = program(&[0xc0, 0x9a, 0x0c, 0]).unwrap_err();
        assert_eq!((e.message.as_str(), e.offset), ("unexpected end", 12));
        let e = program(&[0, 0xc0, 0x9a, 0x0c, 0]).unwrap_err();
        assert_eq!((e.message.as_str(), e.offset), ("unexpected end", 13));
        let e = program(&[0xc1, 0x9a, 0x0c]).unwrap_err();
        assert_eq!((e.message.as_str(), e.offset), ("value 200001 over limit 200000", 11));
    }
}
