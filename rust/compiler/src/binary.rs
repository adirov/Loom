use crate::{ActionOp, AwaitSite, Builtin, Document, EachOp, Instr, Overlap, PropValue, Record, TimerTarget, Value};
use std::collections::HashMap;
use std::rc::Rc;

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Bytes {
    fn byte(&mut self, value: u8) {
        self.0.push(value);
    }

    fn uint(&mut self, mut value: usize) {
        while value >= 128 {
            self.byte(value as u8 | 128);
            value >>= 7;
        }
        self.byte(value as u8);
    }

    fn index(&mut self, value: i32) -> Result<()> {
        self.uint(value.try_into().map_err(|_| "negative index")?);
        Ok(())
    }

    fn optional(&mut self, value: i32) {
        self.uint(if value < 0 { 0 } else { value as usize + 1 });
    }

    fn indices(&mut self, values: &[i32]) -> Result<()> {
        self.uint(values.len());
        for &value in values {
            self.index(value)?;
        }
        Ok(())
    }

    fn site(&mut self, site: &AwaitSite) -> Result<()> {
        if site.waits {
            return Err("unsupported await policy");
        }
        for field in [site.timeout, site.result_local, site.resume, site.catch_local, site.on_error] {
            self.optional(field);
        }
        Ok(())
    }
}

#[derive(Default)]
struct Writer {
    body: Bytes,
    version: u8,
    strings: Vec<Rc<str>>,
    ids: HashMap<Rc<str>, usize>,
    shapes: Vec<Vec<usize>>,
    shape_ids: HashMap<Vec<usize>, usize>,
}

impl Writer {
    fn require(&mut self, version: u8) {
        self.version = self.version.max(version);
    }

    fn intern(&mut self, text: &Rc<str>) -> usize {
        *self.ids.entry(text.clone()).or_insert_with(|| {
            let id = self.strings.len();
            self.strings.push(text.clone());
            id
        })
    }

    fn string(&mut self, text: &Rc<str>) {
        let id = self.intern(text);
        self.body.uint(id);
    }

    fn record(&mut self, record: &Record) -> Result<()> {
        if record.is_empty() {
            self.body.byte(7);
            self.body.uint(0);
        } else {
            self.require(6);
            self.body.byte(8);
            let keys: Vec<_> = record.shape().keys().iter().map(|key| self.intern(key)).collect();
            let id = *self.shape_ids.entry(keys).or_insert_with_key(|keys| {
                self.shapes.push(keys.clone());
                self.shapes.len() - 1
            });
            self.body.uint(id);
            for value in record.values() {
                self.value(value)?;
            }
        }
        Ok(())
    }

    fn value(&mut self, value: &Value) -> Result<()> {
        match value {
            Value::Null => self.body.byte(0),
            Value::Bool(b) => self.body.byte(if *b { 2 } else { 1 }),
            Value::Int(i) => {
                self.body.byte(3);
                self.body.uint(((i << 1) ^ (i >> 63)) as usize);
            }
            Value::Double(d) => {
                self.body.byte(4);
                self.body.0.extend_from_slice(&d.to_le_bytes());
            }
            Value::String(text) => {
                self.body.byte(5);
                self.string(text);
            }
            Value::List(list) => {
                self.body.byte(6);
                self.body.uint(list.len());
                for value in list.iter() {
                    self.value(value)?;
                }
            }
            Value::Record(record) => self.record(record)?,
            Value::LongList(_) => return Err("runtime list in document"),
        }
        Ok(())
    }

    fn instr(&mut self, instr: &Instr) -> Result<()> {
        use Instr::*;
        match instr {
            Push(v) => {
                self.body.byte(0);
                self.value(v)?;
            }
            Slot(s) => {
                self.body.byte(1);
                self.body.index(*s)?;
            }
            Local(l) => {
                self.body.byte(2);
                self.body.index(*l)?;
            }
            Field(name) => {
                self.body.byte(3);
                self.string(name);
            }
            Index => self.body.byte(4),
            Unary(op) => {
                self.body.byte(5);
                self.body.byte(*op as u8);
            }
            Binary(op) => {
                self.body.byte(6);
                self.body.byte(*op as u8);
            }
            ShortCircuit(op, t) => {
                self.require(10);
                self.body.byte(18);
                self.body.byte(*op as u8);
                self.body.index(*t)?;
            }
            Jump(t) => {
                self.body.byte(7);
                self.body.index(*t)?;
            }
            JumpIfFalse(t) => {
                self.body.byte(8);
                self.body.index(*t)?;
            }
            Call(f, n) => {
                let id = f.wire_id().ok_or("unsupported builtin")?;
                if id >= Builtin::JsonParse as u8 {
                    self.require(8);
                } else if id >= Builtin::Unique as u8 {
                    self.require(7);
                }
                self.body.byte(9);
                self.body.byte(id);
                self.body.byte(*n);
            }
            Concat(n) => {
                self.body.byte(10);
                self.body.uint(*n as usize);
            }
            MakeList(n) => {
                self.body.byte(11);
                self.body.uint(*n as usize);
            }
            MakeRecord(keys) => {
                self.body.byte(12);
                self.body.uint(keys.len());
                for key in keys.iter() {
                    self.string(key);
                }
            }
            Host(i, n) | Apply(i, n) => {
                self.body.byte(if matches!(instr, Host(..)) { 13 } else { 14 });
                self.body.index(*i)?;
                self.body.byte(*n);
            }
            Each(op, f, base) => {
                if *op == EachOp::GroupBy {
                    self.require(7);
                }
                self.body.byte(15);
                self.body.byte(*op as u8);
                self.body.index(*f)?;
                self.body.byte(*base);
            }
            Frame(n) | Store(n) => {
                self.require(8);
                self.body.byte(if matches!(instr, Frame(_)) { 16 } else { 17 });
                self.body.byte(*n);
            }
            LocalField(..) | LocalIndex(..) | Lifted(..) => return Err("unsupported specialized instruction"),
        }
        Ok(())
    }

    fn actions(&mut self, actions: &[ActionOp]) -> Result<()> {
        use ActionOp::*;
        self.body.uint(actions.len());
        for op in actions {
            match op {
                Set { slot, expr } | Append { slot, expr } | Remove { slot, index: expr } => {
                    self.body.byte(match op {
                        Set { .. } => 0,
                        Append { .. } => 1,
                        _ => 2,
                    });
                    self.body.index(*slot)?;
                    self.body.index(*expr)?;
                }
                Toggle { slot } => {
                    self.body.byte(3);
                    self.body.index(*slot)?;
                }
                Emit { name, args } => {
                    self.body.byte(4);
                    self.string(name);
                    self.body.indices(args)?;
                }
                SetField { slot, index, field, expr } => {
                    self.body.byte(5);
                    self.body.index(*slot)?;
                    self.body.index(*index)?;
                    self.string(field);
                    self.body.index(*expr)?;
                }
                Animate { duration, curve: None, ops } => {
                    self.body.byte(6);
                    self.body.index(*duration)?;
                    self.actions(ops)?;
                }
                Animate { .. } => return Err("unsupported animation curve"),
                IfElse { cond, then, otherwise } => {
                    self.body.byte(7);
                    self.body.index(*cond)?;
                    self.actions(then)?;
                    self.actions(otherwise)?;
                }
                Host { function, args } => {
                    self.body.byte(8);
                    self.body.index(*function)?;
                    self.body.indices(args)?;
                }
                Bind { expr } => {
                    self.body.byte(9);
                    self.body.index(*expr)?;
                }
                SetLocal { index, expr } => {
                    self.body.byte(10);
                    self.body.index(*index)?;
                    self.body.index(*expr)?;
                }
                SetIndex { slot, index, expr } => {
                    self.body.byte(11);
                    self.body.index(*slot)?;
                    self.body.index(*index)?;
                    self.body.index(*expr)?;
                }
                Timer { kind, key, delay, target, ops } => {
                    self.require(7);
                    self.body.byte(12);
                    self.body.byte(*kind as u8);
                    self.body.index(*delay)?;
                    self.body.optional(key.unwrap_or(-1));
                    match target {
                        TimerTarget::Discard => self.body.byte(0),
                        TimerTarget::Bind => self.body.byte(1),
                        TimerTarget::Local(i) => {
                            self.body.byte(2);
                            self.body.index(*i)?;
                        }
                        TimerTarget::State(i) => {
                            self.body.byte(3);
                            self.body.index(*i)?;
                        }
                    }
                    self.actions(ops)?;
                }
                CancelTimer { expr } => {
                    self.require(7);
                    self.body.byte(13);
                    self.body.index(*expr)?;
                }
                AwaitHost { function, args, site } => {
                    self.require(7);
                    self.body.byte(14);
                    self.body.index(*function)?;
                    self.body.indices(args)?;
                    self.body.site(site)?;
                }
                Jump { action } => {
                    self.require(7);
                    self.body.byte(15);
                    self.body.index(*action)?;
                }
                AwaitGroup { race, branches, site } => {
                    self.require(8);
                    self.body.byte(16);
                    self.body.byte(*race as u8);
                    self.body.uint(branches.len());
                    for branch in branches {
                        self.body.index(branch.function)?;
                        self.body.indices(&branch.args)?;
                    }
                    self.body.site(site)?;
                }
            }
        }
        Ok(())
    }

    fn finish(self) -> Vec<u8> {
        let mut out = Bytes(b"LOOM".to_vec());
        out.byte(self.version);
        out.byte(0);
        out.uint(self.strings.len());
        for text in self.strings {
            out.uint(text.len());
            out.0.extend_from_slice(text.as_bytes());
        }
        if self.version >= 6 {
            out.uint(self.shapes.len());
            for shape in self.shapes {
                out.uint(shape.len());
                for id in shape {
                    out.uint(id);
                }
            }
        }
        out.0.extend(self.body.0);
        out.0
    }
}

impl Document {
    pub fn encoded(&self) -> Result<Vec<u8>> {
        if self.extra.is_some() {
            return Err("unsupported page extension");
        }
        let mut w = Writer { version: 4, ..Writer::default() };
        w.string(&self.title);
        w.body.uint(self.state.len());
        for slot in &self.state {
            w.string(&slot.name);
            w.value(&slot.initial)?;
        }
        w.body.uint(self.functions.len());
        for name in &self.functions {
            w.string(name);
        }
        w.body.uint(self.exprs.len());
        for expr in &self.exprs {
            w.body.uint(expr.code.len());
            for instr in &expr.code {
                w.instr(instr)?;
            }
        }
        let mut exclusive = Vec::new();
        w.body.uint(self.actions.len());
        for (i, action) in self.actions.iter().enumerate() {
            match action.overlap {
                Overlap::Together => {}
                Overlap::Exclusive => {
                    w.require(7);
                    exclusive.push(i);
                }
                Overlap::Latest => return Err("unsupported overlap policy"),
            }
            w.actions(&action.ops)?;
        }
        w.body.uint(self.nodes.len());
        for node in &self.nodes {
            let kind = node.kind as u8;
            if kind >= 200 {
                return Err("unsupported node kind");
            }
            w.body.byte(kind);
            w.body.byte(node.locals);
            w.body.uint(node.props.len());
            for prop in &node.props {
                let key = prop.key as u16;
                if key >= 1024 {
                    return Err("unsupported property");
                }
                if key > 255 {
                    w.require(9);
                }
                w.body.byte(key as u8);
                let high = ((key >> 8) as u8) << 2;
                match &prop.value {
                    PropValue::Constant(value) => {
                        w.body.byte(high);
                        w.value(value)?;
                    }
                    PropValue::Expr(i) => {
                        w.body.byte(high | 1);
                        w.body.index(*i)?;
                    }
                    PropValue::Binding(i) => {
                        w.body.byte(high | 2);
                        w.body.index(*i)?;
                    }
                    PropValue::Action(i) => {
                        w.body.byte(high | 3);
                        w.body.index(*i)?;
                    }
                }
            }
            w.body.indices(&node.children)?;
        }
        w.body.index(self.root)?;
        w.body.uint(self.handlers.len());
        for handler in &self.handlers {
            w.string(&handler.name);
            w.body.uint(handler.parameters);
            w.body.index(handler.action)?;
        }
        w.body.uint(self.sources.len());
        for source in &self.sources {
            w.body.index(source.slot)?;
            w.body.index(source.function)?;
            w.body.indices(&source.args)?;
        }
        w.record(&self.meta)?;
        if w.version >= 5 {
            w.body.uint(0);
        }
        if !exclusive.is_empty() {
            w.body.uint(exclusive.len());
            for index in exclusive {
                w.body.uint(index);
            }
        }
        Ok(w.finish())
    }
}
