use crate::Value;
use std::rc::Rc;

pub trait Host {
    fn lifted(&self, _: u32, _: &[Value]) -> bool {
        false
    }
    fn call(&mut self, _: u32, _: &[Value]) -> Value {
        Value::Null
    }
    fn string(&mut self, _: &str, _: &[Value]) -> Option<Rc<str>> {
        None
    }
}

pub struct NoHost;
impl Host for NoHost {}
