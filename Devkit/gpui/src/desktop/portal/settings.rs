use safer_ffi::prelude::*;
use std::collections::HashMap;
use zbus::{message::Message, zvariant::Value};

pub const INTERFACE: &str = "org.freedesktop.portal.Settings";
pub const NAMESPACE: &str = "org.freedesktop.appearance";
pub const GNOME: &str = "org.gnome.desktop.interface";
const PRIMARY_PASTE: &str = "gtk-enable-primary-paste";
const COLOR_SCHEME: &str = "color-scheme";
const ACCENT: &str = "accent-color";
const REDUCED_MOTION: &str = "reduced-motion";
const CONTRAST: &str = "contrast";
const BODY_LIMIT: usize = 64 << 10;

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomPortalAppearance {
    red: f64,
    green: f64,
    blue: f64,
    color_scheme: u32,
    has_accent: bool,
    reduced_motion: bool,
    high_contrast: bool,
}

fn number(value: &Value<'_>) -> Option<u32> {
    match value {
        Value::U32(number) => Some(*number),
        _ => None,
    }
}

fn accent(value: &Value<'_>) -> Option<[f64; 3]> {
    let Value::Structure(color) = value else { return None };
    let [Value::F64(red), Value::F64(green), Value::F64(blue)] = color.fields() else { return None };
    let color = [*red, *green, *blue];
    color.iter().all(|part| (0. ..=1.).contains(part)).then_some(color)
}

pub fn read(message: &Message) -> Option<LoomPortalAppearance> {
    let body = message.body();
    if body.data().len() > BODY_LIMIT {
        return None;
    }
    let namespaces: HashMap<&str, HashMap<&str, Value>> = body.deserialize().ok()?;
    let value = |key| namespaces.get(NAMESPACE).and_then(|values| values.get(key));
    let accent = value(ACCENT).and_then(accent);
    let [red, green, blue] = accent.unwrap_or_default();
    Some(LoomPortalAppearance {
        red,
        green,
        blue,
        color_scheme: value(COLOR_SCHEME).and_then(number).filter(|scheme| *scheme <= 2).unwrap_or(0),
        has_accent: accent.is_some(),
        reduced_motion: value(REDUCED_MOTION).and_then(number) == Some(1),
        high_contrast: value(CONTRAST).and_then(number) == Some(1),
    })
}

pub fn primary_paste(message: &Message) -> bool {
    let body = message.body();
    if body.data().len() > BODY_LIMIT {
        return true;
    }
    let namespaces = body.deserialize::<HashMap<&str, HashMap<&str, Value>>>().ok();
    namespaces.as_ref().and_then(|all| all.get(GNOME)?.get(PRIMARY_PASTE)) != Some(&Value::Bool(false))
}

pub fn changed(message: &Message) -> bool {
    let body = message.body();
    body.data().len() <= BODY_LIMIT
        && body
            .deserialize::<(&str, &str, Value)>()
            .is_ok_and(|(namespace, key, _)| match namespace {
                NAMESPACE => [COLOR_SCHEME, ACCENT, REDUCED_MOTION, CONTRAST].contains(&key),
                GNOME => key == PRIMARY_PASTE,
                _ => false,
            })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::DynamicType;

    fn message<B: serde::Serialize + DynamicType>(body: &B) -> Message {
        Message::signal("/org/freedesktop/portal/desktop", INTERFACE, "SettingChanged").unwrap().build(body).unwrap()
    }

    fn settings<const N: usize>(values: [(&str, Value<'_>); N]) -> Option<LoomPortalAppearance> {
        read(&message(&HashMap::from([(NAMESPACE, HashMap::from(values))])))
    }

    fn change(namespace: &str, key: &str) -> bool {
        changed(&message(&(namespace, key, Value::from(1u32))))
    }

    #[test]
    fn settings_are_read_together() {
        let values = [
            ("color-scheme", Value::from(1u32)),
            ("accent-color", Value::from((0.25, 0.5, 1.))),
            ("reduced-motion", Value::from(1u32)),
            ("contrast", Value::from(1u32)),
        ];
        let expected = LoomPortalAppearance { red: 0.25, green: 0.5, blue: 1., color_scheme: 1, has_accent: true, reduced_motion: true, high_contrast: true };
        assert_eq!(settings(values), Some(expected));
    }

    #[test]
    fn missing_settings_have_no_preference() {
        assert_eq!(settings([]), Some(LoomPortalAppearance::default()));
        assert_eq!(read(&message(&HashMap::<&str, HashMap<&str, Value>>::new())), Some(LoomPortalAppearance::default()));
        let other = HashMap::from([("org.gnome.desktop.interface", HashMap::from([("color-scheme", Value::from(1u32))]))]);
        assert_eq!(read(&message(&other)), Some(LoomPortalAppearance::default()));
    }

    #[test]
    fn unknown_values_have_no_preference() {
        let scheme = |value: Value<'_>| settings([("color-scheme", value)]).unwrap().color_scheme;
        assert_eq!(scheme(Value::from(2u32)), 2);
        assert_eq!(scheme(Value::from(3u32)), 0);
        assert_eq!(scheme(Value::from("dark")), 0);
        assert_eq!(scheme(Value::from(1i32)), 0);
        let motion = |value: Value<'_>| settings([("reduced-motion", value)]).unwrap().reduced_motion;
        assert!(!motion(Value::from(0u32)));
        assert!(!motion(Value::from(2u32)));
        assert!(!motion(Value::from(true)));
        let contrast = |value: Value<'_>| settings([("contrast", value)]).unwrap().high_contrast;
        assert!(contrast(Value::from(1u32)));
        assert!(!contrast(Value::from(0u32)));
        assert!(!contrast(Value::from(2u32)));
        assert!(!contrast(Value::from(true)));
    }

    #[test]
    fn an_invalid_accent_is_unset_and_keeps_the_other_settings() {
        let dark = LoomPortalAppearance { color_scheme: 1, ..LoomPortalAppearance::default() };
        let accents = [
            Value::from((-0.01, 0., 0.)),
            Value::from((0., 1.01, 0.)),
            Value::from((0., 0., f64::NAN)),
            Value::from((f64::INFINITY, 0., 0.)),
            Value::from((0., 0.)),
            Value::from((0., 0., 0., 1.)),
            Value::from((0u32, 0u32, 0u32)),
            Value::from("#3584e4"),
        ];
        for accent in accents {
            assert_eq!(settings([("color-scheme", Value::from(1u32)), ("accent-color", accent)]), Some(dark));
        }
        let black = LoomPortalAppearance { has_accent: true, ..LoomPortalAppearance::default() };
        assert_eq!(settings([("accent-color", Value::from((0., 0., 0.)))]), Some(black));
    }

    #[test]
    fn malformed_replies_are_dropped() {
        assert_eq!(read(&message(&1u32)), None);
        assert_eq!(read(&message(&HashMap::from([(NAMESPACE, "dark")]))), None);
        assert_eq!(settings([("color-scheme", Value::from(1u32)), ("other", Value::from("a".repeat(BODY_LIMIT)))]), None);
    }

    #[test]
    fn primary_paste_is_off_only_when_the_desktop_says_so() {
        let paste = |value: Value<'_>| primary_paste(&message(&HashMap::from([(GNOME, HashMap::from([(PRIMARY_PASTE, value)]))])));
        assert!(!paste(Value::from(false)));
        assert!(paste(Value::from(true)));
        assert!(paste(Value::from(0u32)));
        assert!(primary_paste(&message(&HashMap::<&str, HashMap<&str, Value>>::new())));
        assert!(changed(&message(&(GNOME, PRIMARY_PASTE, Value::from(false)))));
    }

    #[test]
    fn only_used_settings_report_a_change() {
        for key in ["color-scheme", "accent-color", "reduced-motion", "contrast"] {
            assert!(change(NAMESPACE, key));
            assert!(!change("org.gnome.desktop.interface", key));
        }
        assert!(!change(NAMESPACE, "text-size"));
        assert!(!changed(&message(&(NAMESPACE, "color-scheme"))));
        assert!(!changed(&message(&(NAMESPACE, "color-scheme", Value::from("a".repeat(BODY_LIMIT))))));
    }
}
