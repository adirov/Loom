use crate::Value;

pub mod cursor;

#[path = "../../tools/src/lsp/entries.rs"]
pub mod entries;
#[path = "../../tools/src/lsp/physics.rs"]
pub mod physics;
#[path = "../../tools/src/lsp/symbols.rs"]
pub mod symbols;
#[path = "../../tools/src/lsp/units.rs"]
pub mod units;

pub trait Fields {
    fn field(&self, name: &str) -> &Value;
    fn string(&self, name: &str) -> Option<&str>;
    fn integer(&self, name: &str) -> Option<i64>;
    fn contains(&self, name: &str) -> bool;
}

impl Fields for Value {
    fn field(&self, name: &str) -> &Value {
        self.as_record()
            .and_then(|r| r.get(name))
            .unwrap_or(&Value::Null)
    }
    fn string(&self, name: &str) -> Option<&str> {
        self.field(name).as_str()
    }
    fn integer(&self, name: &str) -> Option<i64> {
        match self.field(name) {
            Value::Int(n) => Some(*n),
            Value::Double(n)
                if n.is_finite()
                    && n.fract() == 0.
                    && *n >= i64::MIN as f64
                    && *n < -(i64::MIN as f64) =>
            {
                Some(*n as i64)
            }
            _ => None,
        }
    }
    fn contains(&self, name: &str) -> bool {
        self.as_record().is_some_and(|r| r.get(name).is_some())
    }
}
