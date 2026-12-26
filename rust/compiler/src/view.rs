pub const SCALE_SLOT: &str = "#scale";
pub const DIRECTION_SLOT: &str = "env.rtl";
pub const LENGTH_SLOT: &str = "#px:";

pub fn is_role(name: &str) -> bool {
    matches!(
        name,
        "" | "button"
            | "menuItem"
            | "buttonWithChildren"
            | "checkBox"
            | "checkbox"
            | "switch"
            | "radioButton"
            | "radio"
            | "staticText"
            | "text"
            | "sensitive"
            | "staticTextValue"
            | "heading"
            | "link"
            | "image"
            | "slider"
            | "comboBox"
            | "popUpButton"
            | "levelIndicator"
            | "progressIndicator"
            | "group"
            | "groupWithChildren"
            | "tabGroup"
            | "none"
    )
}
