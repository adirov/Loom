#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Button,
    CheckBox,
    RadioButton,
    Toggle,
    StaticText,
    Link,
    Image,
    Slider,
    LevelIndicator,
    ProgressIndicator,
    Group,
    Row,
    MenuItem,
    TabGroup,
    TextField,
    RadioGroup,
    ScrollBar,
    CodeField,
    TimePicker,
    Tokens,
}

impl Role {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "button" | "buttonWithChildren" => Role::Button,
            "checkBox" | "checkbox" => Role::CheckBox,
            "radioButton" | "radio" => Role::RadioButton,
            "switch" => Role::Toggle,
            "staticText" | "staticTextValue" | "text" | "sensitive" => Role::StaticText,
            "link" => Role::Link,
            "image" => Role::Image,
            "slider" => Role::Slider,
            "levelIndicator" => Role::LevelIndicator,
            "progressIndicator" => Role::ProgressIndicator,
            "group" | "groupWithChildren" | "menu" => Role::Group,
            "row" => Role::Row,
            "menuItem" => Role::MenuItem,
            "tabGroup" => Role::TabGroup,
            _ => return None,
        })
    }

    pub fn exposes_children(name: &str) -> bool {
        matches!(
            name,
            "groupWithChildren" | "buttonWithChildren" | "menu" | "tabGroup"
        )
    }

    pub fn holds_state(self) -> bool {
        matches!(self, Role::CheckBox | Role::RadioButton | Role::Toggle)
    }
}

use crate::layout::tree::Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    Role(Role),
    Text,
    Label,
    Silent,
}

impl Role {
    pub fn infer(
        kind: Kind,
        adjust: bool,
        tap: bool,
        press: bool,
        labelled: bool,
        checkmark: bool,
    ) -> Reading {
        if adjust && !tap && !press {
            return Reading::Role(Role::Slider);
        }
        Reading::Role(match kind {
            Kind::Text => return Reading::Text,
            Kind::Button => Role::Button,
            Kind::Toggle => Role::CheckBox,
            Kind::Slider | Kind::StepSlider | Kind::ChartPreview => Role::Slider,
            Kind::Progress => Role::ProgressIndicator,
            Kind::Image if checkmark => Role::CheckBox,
            Kind::Image if labelled => Role::Image,
            Kind::Image => return Reading::Silent,
            Kind::TextField | Kind::SearchField | Kind::TokenField | Kind::KeyEntry => Role::TextField,
            Kind::Segments => Role::RadioGroup,
            Kind::Chart => Role::Image,
            Kind::ChartLegend => Role::Group,
            _ if tap || press => Role::Button,
            _ if labelled => return Reading::Label,
            _ => return Reading::Silent,
        })
    }
    pub fn text(
        actions: bool,
        parent_press: bool,
        press: bool,
        links: bool,
        single: bool,
    ) -> Option<Self> {
        if actions {
            Some(Role::Group)
        } else if parent_press {
            None
        } else if press {
            Some(Role::Button)
        } else if !links {
            Some(Role::StaticText)
        } else if single {
            Some(Role::Link)
        } else {
            Some(Role::Group)
        }
    }
}
