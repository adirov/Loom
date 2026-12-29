use crate::{
    layout::tree::Kind,
    model::Value,
    session::Input,
    values::{Result, Values},
};
use std::rc::{Rc, Weak};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report<'a> {
    pub kind: &'a str,
    pub length: usize,
}

impl<'a> Report<'a> {
    pub fn new(text: &str, kind: &'a str) -> Self {
        Self {
            kind,
            length: text.encode_utf16().count(),
        }
    }
    pub fn typed(before: &str, after: &str, is_deleting: bool) -> Self {
        let length = |text| loom_strings::characters(text).count();
        Self::new(after, if is_deleting || length(after) < length(before) { "delete" } else { "type" })
    }
    pub fn edit(code: Option<&str>, text: Option<&str>, kind: Option<&'a str>) -> Self {
        if let Some(code) = code {
            Self::new(code, kind.unwrap_or("type"))
        } else {
            Self::new(text.unwrap_or_default(), "type")
        }
    }
    pub fn fields(&self) -> [(&'static str, Input<'a>); 2] {
        [("kind", Input::Text(self.kind)), ("length", Input::Int(self.length as i64))]
    }
    pub fn with_record<T>(&self, send: impl FnOnce(Input<'_>) -> T) -> T {
        send(Input::Record(&self.fields()))
    }
}

pub fn report(values: Values<'_>, value: Value) -> Result<(Option<Value>, usize)> {
    let (mut field, mut code, mut kind) = (value, None, None);
    if let Value::Record(fields) = value {
        let (keys, items) = values.record(fields)?;
        field = Value::Null;
        for (&k, &v) in keys.iter().zip(items) {
            match values.string(k)? {
                "text" => field = v,
                "code" => code = Some(v),
                "kind" => kind = Some(v),
                _ => (),
            }
        }
    }
    let length = match code.unwrap_or(field) {
        Value::String(s) => values.string(s)?.encode_utf16().count(),
        Value::Null => 0,
        v => values.text(v)?.encode_utf16().count(),
    };
    Ok((code.and(kind), length))
}

pub trait Holder {
    fn with_text(&self, read: &mut dyn FnMut(&str));
    fn set(&self, text: &str);
    fn submit(&self);
    fn focus(&self) -> bool;
}

pub struct Field<H: Holder> {
    holder: Weak<H>,
}

impl<H: Holder> Default for Field<H> {
    fn default() -> Self {
        Self {
            holder: Weak::new(),
        }
    }
}
impl<H: Holder> Field<H> {
    pub fn attached(&self) -> bool {
        self.holder.strong_count() > 0
    }
    pub fn attached_to(&self, holder: &Rc<H>) -> bool {
        self.holder.ptr_eq(&Rc::downgrade(holder))
    }
    pub fn attach(&mut self, holder: &Rc<H>, on_attach: impl FnOnce()) {
        self.holder = Rc::downgrade(holder);
        on_attach()
    }
    pub fn detach(&mut self, holder: &Rc<H>) {
        if self.attached_to(holder) {
            self.holder = Weak::new()
        }
    }
    pub fn with_text(&self, mut read: impl FnMut(&str)) {
        if let Some(h) = self.holder.upgrade() {
            h.with_text(&mut read)
        } else {
            read("")
        }
    }
    pub fn set(&self, text: &str) {
        if let Some(h) = self.holder.upgrade() {
            h.set(text)
        }
    }
    pub fn clear(&self) {
        if let Some(h) = self.holder.upgrade() {
            let mut clear = false;
            h.with_text(&mut |s| clear = !s.is_empty());
            if clear {
                h.set("")
            }
        }
    }
    pub fn submit(&self) {
        if let Some(h) = self.holder.upgrade() {
            h.submit()
        }
    }
    pub fn focus(&self) -> bool {
        self.holder.upgrade().is_some_and(|h| h.focus())
    }
}

pub fn change<'a>(
    name: &str,
    store: impl FnOnce() -> bool,
    nodes: impl IntoIterator<Item = (u32, Kind, &'a str)>,
    mut invalidate: impl FnMut(u32),
) -> bool {
    if name.is_empty() || !store() {
        return false;
    }
    let mut shown = false;
    for (id, kind, slot) in nodes {
        if kind == Kind::Text && slot == name {
            invalidate(id);
            shown = true;
        }
    }
    shown
}
pub fn submit(
    text: &str,
    secret: bool,
    host: impl FnOnce(&str),
    mut action: impl FnMut(&[Input<'_>]),
) {
    if secret {
        host(text);
        action(&[])
    } else {
        action(&[Input::Text(text)])
    }
}

pub fn paste_argument(text: &str, secret: bool) -> &str {
    if secret { "" } else { text }
}

#[cfg(test)]
#[path = "secret_tests.rs"]
mod tests;
