use loom_numbers::Number;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct StringId(pub u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct NodeId(pub u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct SlotId(pub u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ExprId(pub u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ActionId(pub u32);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TableRange {
    pub start: u32,
    pub count: u32,
}

impl TableRange {
    pub fn slice<T>(self, table: &[T]) -> Option<&[T]> {
        let start = self.start as usize;
        table.get(start..start.checked_add(self.count as usize)?)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u64)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Double(f64),
    String(StringId),
    List(TableRange),
    Record(u32),
    Spans(u32),
}

const _: () = assert!(size_of::<Value>() <= 16);
const _: () = assert!(size_of::<Option<Value>>() <= 16 && size_of::<PropertyValue>() <= 16);
const _: () = assert!(size_of::<crate::document::Instruction>() <= 16);

impl Value {
    pub(crate) fn scalar(self) -> Option<Number> {
        match self {
            Value::Null => Some(Number::Null),
            Value::Bool(b) => Some(Number::Bool(b)),
            Value::Int(i) => Some(Number::Int(i)),
            Value::Double(d) => Some(Number::Double(d)),
            _ => None,
        }
    }
}

impl From<Number> for Value {
    fn from(number: Number) -> Self {
        match number {
            Number::Null => Value::Null,
            Number::Bool(b) => Value::Bool(b),
            Number::Int(i) => Value::Int(i),
            Number::Double(d) => Value::Double(d),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PropertyValue {
    Constant(Value),
    Expression(ExprId),
    Binding(SlotId),
    Action(ActionId),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Property {
    pub key: u16,
    pub value: PropertyValue,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    pub kind: u8,
    pub locals: u8,
    pub properties: TableRange,
    pub children: TableRange,
}

#[derive(Default, Debug)]
pub struct NodeTable {
    pub nodes: Vec<Node>,
    pub children: Vec<NodeId>,
    pub properties: Vec<Property>,
}

impl NodeTable {
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.0 as usize)
    }

    pub fn holds(&self, root: NodeId, finds: impl Fn(u16) -> bool) -> bool {
        self.finds(root, |node| node.properties.slice(&self.properties).is_some_and(|all| all.iter().any(|p| finds(p.key))))
    }

    pub fn finds(&self, root: NodeId, wanted: impl Fn(&Node) -> bool) -> bool {
        let mut seen = vec![false; self.nodes.len()];
        let mut left = vec![root];
        while let Some(id) = left.pop() {
            let Some(node) = self.node(id) else { continue };
            if std::mem::replace(&mut seen[id.0 as usize], true) {
                continue;
            }
            if id != root && wanted(node) {
                return true;
            }
            left.extend(node.children.slice(&self.children).unwrap_or_default());
        }
        false
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Trust {
    Untrusted,
    User,
    App,
}
