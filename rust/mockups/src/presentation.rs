use loom_compiler::{Record, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    Modal,
    Page,
}

impl Presentation {
    pub const ALL: [Presentation; 2] = [Presentation::Modal, Presentation::Page];

    pub fn raw_value(self) -> &'static str {
        match self {
            Presentation::Modal => "modal",
            Presentation::Page => "page",
        }
    }

    /// The flag wins when it names a presentation; otherwise the `presentation` field of the meta record decides.
    pub fn resolve(flag: Option<&str>, meta: &Record) -> Presentation {
        if let Some(flag) = flag {
            let flag = flag.to_lowercase();
            if let Some(value) = Self::ALL.into_iter().find(|p| p.raw_value() == flag) {
                return value;
            }
        }
        match meta.get("presentation") {
            Some(Value::String(text)) if text.to_lowercase() == "modal" => Presentation::Modal,
            _ => Presentation::Page,
        }
    }

    pub fn screen_presentation(self) -> &'static str {
        match self {
            Presentation::Modal => "modal",
            Presentation::Page => "push",
        }
    }
}
