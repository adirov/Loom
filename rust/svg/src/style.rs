use std::rc::Rc;

use crate::attributes::{Attributes, Name};
use crate::build::Builder;
use crate::color::color;
use crate::markers::Markers;
use crate::text;
use crate::transform::LENGTH_UNITS;
use crate::vector::Paint as VectorPaint;

#[derive(Clone)]
pub(crate) enum Paint {
    None,
    Color(u32),
    Current,
    Url(Rc<str>, VectorPaint),
    Context(VectorPaint),
}

impl Paint {
    pub fn painted(&self, color: Option<u32>) -> Self {
        let current = color.map_or(VectorPaint::Current, VectorPaint::Color);
        match self {
            Self::Current => Self::Context(current),
            Self::Url(id, VectorPaint::Current) => Self::Url(id.clone(), current),
            _ => self.clone(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Style {
    pub fill: Paint,
    pub fill_opacity: f32,
    pub even_odd: bool,
    pub stroke: Paint,
    pub stroke_opacity: f32,
    pub stroke_width: f32,
    pub cap: u8,
    pub join: u8,
    pub miter: f32,
    pub stroke_first: bool,
    pub marker_index: usize,
    pub markers: Markers,
    pub dash: Rc<[f32]>,
    pub dash_offset: f32,
    pub color: Option<u32>,
    pub visible: bool,
    pub clip_even_odd: bool,
    pub font_size: f64,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            fill: Paint::Color(0x0000_00ff),
            fill_opacity: 1.0,
            even_odd: false,
            stroke: Paint::None,
            stroke_opacity: 1.0,
            stroke_width: 1.0,
            cap: 0,
            join: 0,
            miter: 4.0,
            stroke_first: false,
            marker_index: 2,
            markers: Markers::default(),
            dash: Rc::new([]),
            dash_offset: 0.0,
            color: None,
            visible: true,
            clip_even_odd: false,
            font_size: 16.0,
        }
    }
}

pub(crate) fn keyword(raw: &str) -> String {
    text::lowercased(text::trimmed(raw))
}

pub(crate) fn is_inherit(raw: &str) -> bool {
    raw.len() >= 7 && !raw.starts_with('#') && text::trimmed(raw).eq_ignore_ascii_case("inherit")
}

pub(crate) fn absolute_length(raw: &str, font_size: f64, root_font_size: f64) -> Option<f64> {
    if let Some(number) = text::plain_number(raw) {
        return Some(number);
    }
    let v = text::lowercased(text::trimmed(raw));
    if text::ends_with(&v, "%") {
        return None;
    }
    for (unit, scale) in LENGTH_UNITS {
        if !text::ends_with(&v, unit) {
            continue;
        }
        let n = text::finite(&v[..v.len() - unit.len()])?;
        return Some(match unit {
            "em" => n * font_size,
            "ex" => n * font_size * 0.5,
            "rem" => n * root_font_size,
            _ => n * scale,
        });
    }
    text::finite(&v)
}

pub(crate) fn resolve_font_size(raw: &str, parent: f64, root: f64) -> Option<f64> {
    let v = keyword(raw);
    if v == "inherit" {
        return Some(parent);
    }
    if text::ends_with(&v, "%") {
        let n = text::finite(text::trimmed(&v[..v.len() - 1])).filter(|&n| n >= 0.0)?;
        return Some(n / 100.0 * parent);
    }
    absolute_length(&v, parent, root).filter(|&size| size >= 0.0)
}

pub(crate) fn fraction(raw: &str) -> Option<f32> {
    let clamp = |v: f64| crate::geometry::max(0.0, crate::geometry::min(1.0, v)) as f32;
    if let Some(number) = text::plain_number(raw) {
        return Some(clamp(number));
    }
    let decimal = |s: &str| {
        if s.contains(['x', 'X']) {
            return None;
        }
        s.parse::<f64>().ok().filter(|n| n.is_finite())
    };
    let v = text::trimmed(raw);
    if text::ends_with(v, "%") {
        return decimal(&v[..v.len() - 1]).map(|n| clamp(n / 100.0));
    }
    decimal(v).map(clamp)
}

fn has_empty_comma_component(raw: &str) -> bool {
    let mut comma = false;
    let mut value = false;
    for (_, character) in text::clusters(raw) {
        if character == "," {
            if !value {
                return true;
            }
            (value, comma) = (false, true);
        } else if !matches!(character, " " | "\t" | "\n" | "\r" | "\u{c}") {
            value = true;
        }
    }
    comma && !value
}

fn fill_rule(raw: &str) -> Option<bool> {
    match keyword(raw).as_str() {
        "nonzero" | "initial" => Some(false),
        "evenodd" => Some(true),
        _ => None,
    }
}

impl<'a> Builder<'a> {
    pub fn inherit(&mut self, parent: &Style, p: &Attributes, root: bool) -> Style {
        let mut s = parent.clone();
        let saved = self.font_size;
        if let Some(size) = p.get(Name::FontSize).and_then(|v| {
            resolve_font_size(
                v,
                parent.font_size,
                if root { 16.0 } else { self.root_font_size },
            )
        }) {
            s.font_size = size;
        }
        self.font_size = s.font_size;
        if let Some(color) = p
            .get(Name::Color)
            .filter(|v| !is_inherit(v))
            .and_then(|v| color(v, parent.color))
        {
            s.color = Some(color);
        }
        if let Some(raw) = p.get(Name::Fill) {
            if keyword(raw) == "initial" {
                s.fill = Style::default().fill;
            } else if !is_inherit(raw)
                && let Some(fill) = self.paint(raw, s.color)
            {
                s.fill = fill;
            }
        }
        if let Some(f) = p.get(Name::FillOpacity).and_then(fraction) {
            s.fill_opacity = f;
        }
        if let Some(rule) = p.get(Name::FillRule).and_then(fill_rule) {
            s.even_odd = rule;
        }
        if let Some(rule) = p.get(Name::ClipRule).and_then(fill_rule) {
            s.clip_even_odd = rule;
        }
        if let Some(raw) = p.get(Name::Stroke) {
            if keyword(raw) == "initial" {
                s.stroke = Style::default().stroke;
            } else if !is_inherit(raw)
                && let Some(stroke) = self.paint(raw, s.color)
            {
                s.stroke = stroke;
            }
        }
        if let Some(f) = p.get(Name::StrokeOpacity).and_then(fraction) {
            s.stroke_opacity = f;
        }
        if let Some(f) = p.get(Name::StrokeWidth).and_then(|v| self.length(v, 2)) {
            if f >= 0.0 {
                s.stroke_width = f as f32;
            } else {
                self.warn("a negative stroke-width is ignored");
            }
        }
        if let Some(v) = p.get(Name::PaintOrder).filter(|v| !is_inherit(v)) {
            let lower = text::lowercased(v);
            let order = text::words(&lower);
            if order == ["normal"] {
                (s.stroke_first, s.marker_index) = (false, 2);
            } else if !order.is_empty()
                && order.len() <= 3
                && order
                    .iter()
                    .enumerate()
                    .all(|(i, o)| !order[..i].contains(o))
                && order
                    .iter()
                    .all(|o| matches!(*o, "fill" | "stroke" | "markers"))
            {
                s.stroke_first =
                    order.iter().find(|o| matches!(**o, "fill" | "stroke")) == Some(&"stroke");
                s.marker_index = order.iter().position(|o| *o == "markers").unwrap_or(2);
            }
        }
        if let Some(v) = p.get(Name::StrokeLinecap) {
            match keyword(v).as_str() {
                "butt" | "initial" => s.cap = 0,
                "round" => s.cap = 1,
                "square" => s.cap = 2,
                _ => {}
            }
        }
        if let Some(v) = p.get(Name::StrokeLinejoin) {
            match keyword(v).as_str() {
                "miter" | "miter-clip" | "arcs" | "initial" => s.join = 0,
                "round" => s.join = 1,
                "bevel" => s.join = 2,
                _ => {}
            }
        }
        if let Some(f) = p
            .get(Name::StrokeMiterlimit)
            .and_then(|v| text::double(text::trimmed(v)))
            && (1.0..1e4).contains(&f)
        {
            s.miter = f as f32;
        }
        if let Some(v) = p.get(Name::StrokeDasharray).filter(|v| !is_inherit(v)) {
            self.dashes(v, &mut s);
        }
        if let Some(f) = p
            .get(Name::StrokeDashoffset)
            .and_then(|v| self.length(v, 2))
        {
            s.dash_offset = f as f32;
        }
        if let Some(v) = p.get(Name::Visibility) {
            match keyword(v).as_str() {
                "visible" | "initial" => s.visible = true,
                "hidden" | "collapse" => s.visible = false,
                _ => {}
            }
        }
        let shorthand = p.get(Name::Marker);
        for (name, slot) in [
            (Name::MarkerStart, &mut s.markers.start),
            (Name::MarkerMid, &mut s.markers.mid),
            (Name::MarkerEnd, &mut s.markers.end),
        ] {
            if let Some(value) = p.get(name).or(shorthand).filter(|v| !is_inherit(v)) {
                *slot = self.reference(Some(value), "marker");
            }
        }
        self.font_size = saved;
        s
    }

    fn dashes(&mut self, v: &str, s: &mut Style) {
        if keyword(v) == "none" {
            s.dash = Rc::new([]);
            return;
        }
        let mut parsed: Vec<f32> = Vec::new();
        let mut valid = !has_empty_comma_component(v);
        let mut nonzero = false;
        for token in text::split(v, |c| matches!(c, "," | " " | "\t" | "\n" | "\r" | "\r\n")) {
            let Some(length) = self.length(token, 2).filter(|&l| l >= 0.0) else {
                valid = false;
                break;
            };
            nonzero |= length != 0.0;
            parsed.push(length as f32);
        }
        if parsed.is_empty() || !valid {
            return;
        }
        if !nonzero {
            s.dash = Rc::new([]);
            return;
        }
        if parsed.len() % 2 == 1 {
            parsed.extend_from_within(..);
        }
        let most = self.limits.max_dash;
        if parsed.len() > most {
            self.warn(format!("stroke-dasharray longer than {most} is cut"));
            parsed.truncate(most - most % 2);
        }
        s.dash = parsed.into();
    }

    pub fn inherited_style(&mut self, e: usize) -> Style {
        let parent = self.tree[e].parent;
        let inherited = match parent {
            Some(parent) => self.inherited_style(parent),
            None => Style::default(),
        };
        let p = self.props(e);
        self.inherit(&inherited, &p, parent.is_none())
    }

    pub fn paint(&mut self, raw: &str, current: Option<u32>) -> Option<Paint> {
        let v = text::trimmed(raw);
        if v.starts_with('#')
            && let Some(color) = color(v, current)
        {
            return Some(Paint::Color(color));
        }
        let lower = text::lowercased(v);
        if let Some(context) = &self.context_paints
            && (lower == "context-fill" || lower == "context-stroke")
        {
            let paint = if lower == "context-fill" {
                context.0.clone()
            } else {
                context.1.clone()
            };
            return Some(match paint {
                Paint::Context(VectorPaint::Gradient(_)) => {
                    self.warn("gradient context paint on markers is ignored");
                    Paint::None
                }
                Paint::Url(id, fallback) => {
                    let server = self.ids.get(id.as_ref()).is_some_and(|&t| {
                        let name = self.tree[t].name.as_ref();
                        name == "pattern" || text::ends_with(name, "Gradient")
                    });
                    if server {
                        self.warn("a gradient or pattern as context paint is ignored");
                        Paint::None
                    } else {
                        Paint::Context(fallback)
                    }
                }
                paint => paint,
            });
        }
        if matches!(lower.as_str(), "none" | "context-fill" | "context-stroke") {
            return Some(Paint::None);
        }
        if lower == "currentcolor" {
            return Some(Paint::Current);
        }
        let unknown = || format!("unknown paint {}", text::prefix(v, 32));
        if text::starts_with(&lower, "url(") {
            let start = text::offset(v, 4);
            let bytes = v.as_bytes();
            let mut at = start;
            let mut quote = 0u8;
            let mut close = None;
            while at < bytes.len() {
                let b = bytes[at];
                if quote != 0 {
                    if b == b'\\' && at + 1 < bytes.len() {
                        at += 2;
                        continue;
                    }
                    if b == quote {
                        quote = 0;
                    }
                } else if b == b'"' || b == b'\'' {
                    quote = b;
                } else if b == b')' {
                    close = Some(at);
                    break;
                }
                at += 1;
            }
            let Some(close) = close else {
                return Some(Paint::None);
            };
            let mut reference = text::trimmed(v.get(text::offset(v, 4)..close).unwrap_or(""));
            if let Some((_, quote @ ("\"" | "'"))) = text::clusters(reference).next() {
                if text::count(reference) < 2 || !text::ends_with(reference, quote) {
                    return None;
                }
                reference = text::drop_ends(reference);
            }
            let spare = text::trimmed(&v[close + 1..]);
            let spare_lower = text::lowercased(spare);
            let fallback = if spare_lower == "currentcolor" {
                VectorPaint::Current
            } else {
                color(spare, current).map_or(VectorPaint::None, VectorPaint::Color)
            };
            if fallback.is_none() && !spare.is_empty() && spare_lower != "none" {
                self.warn(unknown());
                return None;
            }
            if !text::starts_with(reference, "#") {
                self.warn("external references are ignored");
                return Some(match fallback {
                    VectorPaint::Color(color) => Paint::Color(color),
                    VectorPaint::Current => Paint::Current,
                    _ => Paint::None,
                });
            }
            return Some(Paint::Url(text::drop_first(reference, 1).into(), fallback));
        }
        if text::starts_with(&lower, "var(") {
            self.warn("CSS variables are not supported");
            return Some(Paint::None);
        }
        if let Some(color) = color(v, current) {
            return Some(Paint::Color(color));
        }
        self.warn(unknown());
        None
    }

    pub fn length(&self, raw: &str, axis: usize) -> Option<f64> {
        if let Some(number) = text::plain_number(raw) {
            return Some(number);
        }
        let v = text::trimmed(raw);
        if text::ends_with(v, "%") {
            let n = text::finite(&v[..v.len() - 1])?;
            let (w, h) = self.viewport;
            let base = match axis {
                0 => w,
                1 => h,
                _ => ((w * w + h * h) / 2.0).sqrt(),
            };
            return Some(n / 100.0 * base);
        }
        absolute_length(v, self.font_size, self.root_font_size)
    }
}
