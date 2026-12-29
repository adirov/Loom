use super::{LoomBridgeAnswer, bytes, frame::Writer};
use loom_compiler::{NodeKind, PropKey};
use loom_runtime::{
    controls::{drops::DropKinds, named_anchor, page::elastic_edges},
    layout::{
        page::affects_layout,
        style::{Align, AlignCode, Input},
        tree::Kind,
    },
};

pub(crate) fn extent(text: &str, percent: bool) -> f64 {
    if percent { Input::Text(text).percent() } else { Input::Text(text).length() }
}

pub(crate) fn coordinate(value: f64, length: bool) -> f64 {
    if length { Input::Double(value).length() } else { Input::Double(value).finite() }
}

pub(crate) fn node(text: &str) -> u8 {
    NodeKind::named(text).map_or(u8::MAX, |kind| kind as u8)
}

pub(crate) fn property(text: &str) -> u16 {
    PropKey::named(text).map_or(u16::MAX, |key| key as u16)
}

pub(crate) fn aliases(_: u64, _: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        let mut writer = Writer(Vec::new());
        writer.count(PropKey::aliases().len())?;
        for &(name, key) in PropKey::aliases() {
            writer.string(name)?;
            writer.u32(key as u32)?;
        }
        Some(writer.0)
    })
}

pub(crate) fn property_flags(id: u16) -> u8 {
    let Some(&key) = PropKey::ALL.iter().find(|&&p| p as u16 == id) else {
        return 0;
    };
    u8::from(key.is_internal())
        | u8::from(key.is_slot_target()) << 1
        | u8::from(affects_layout(id)) << 2
}

pub(crate) fn kind_flags(id: u8) -> u16 {
    use Kind::*;
    let Some(kind) = Kind::from_code(id) else {
        return 0;
    };
    let insets = matches!(
        kind,
        Divider | Image | Spinner | Svg | Media | Segments | Toggle | Progress | ColorPicker
    );
    let rounds = !matches!(
        kind,
        Divider
            | Toggle
            | ColorPicker
            | Progress
            | Slider
            | StepSlider
            | RadialProgress
            | InfiniteProgress
            | VoiceBlob
            | PieChart
            | FireTimer
            | Chart
            | ChartPreview
            | ChartLegend
            | GlassWave
    );
    u16::from(kind.transparent())
        | u16::from(kind.is_input() && kind != TextField) << 1
        | u16::from(matches!(kind, Scroll | HScroll)) << 2
        | u16::from(kind.needs_layer(|| false)) << 3
        | u16::from(kind.needs_layer(|| true)) << 4
        | u16::from(insets) << 5
        | u16::from(rounds) << 6
        | u16::from(matches!(kind, Toggle | StepSlider)) << 7
        | u16::from(matches!(kind, TimePicker | CodeField | KeyEntry)) << 8
}

pub(crate) fn text_alignment(text: &str) -> u8 {
    Align::text(text) as u8 | u8::from(text == "natural") << 2
}

pub(crate) fn elastic(text: &str) -> u8 {
    let (top, bottom) = elastic_edges(text);
    u8::from(!top) << 1 | u8::from(!bottom)
}

pub(crate) fn drop_kinds(input: &[u8]) -> u8 {
    super::input::packet(input, |value| Some(DropKinds::parse(value).bits()))
        .unwrap_or(DropKinds::ALL.bits())
}

pub(crate) fn alignment(text: &str) -> u8 {
    AlignCode::new(Input::Text(text)).bits()
}

pub(crate) fn anchor(text: &str, rtl: bool) -> u8 {
    let p = named_anchor(text, rtl);
    (p.x * 2.) as u8 | ((p.y * 2.) as u8) << 2
}
