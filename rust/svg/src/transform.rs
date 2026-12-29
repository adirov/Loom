use std::f64::consts::PI;

use crate::attributes::{Attributes, Name};
use crate::build::Builder;
use crate::geometry::{Rect, Transform};
use crate::numbers::{self, Scanner};
use crate::text;

pub(crate) const LENGTH_UNITS: [(&str, f64); 10] = [
    ("px", 1.0),
    ("pt", 4.0 / 3.0),
    ("pc", 16.0),
    ("q", 96.0 / 101.6),
    ("mm", 96.0 / 25.4),
    ("cm", 96.0 / 2.54),
    ("in", 96.0),
    ("rem", 16.0),
    ("em", 16.0),
    ("ex", 8.0),
];

pub(crate) const ANGLE_UNITS: [(&str, f64); 4] = [
    ("deg", 1.0),
    ("grad", 0.9),
    ("rad", 180.0 / PI),
    ("turn", 360.0),
];

fn length_unit(scanner: &mut Scanner, font_size: f64, root_font_size: f64) -> f64 {
    let length_units = [
        ("px", 1.0),
        ("pt", 4.0 / 3.0),
        ("pc", 16.0),
        ("q", 96.0 / 101.6),
        ("mm", 96.0 / 25.4),
        ("cm", 96.0 / 2.54),
        ("in", 96.0),
        ("rem", root_font_size),
        ("em", font_size),
        ("ex", font_size * 0.5),
    ];
    scanner.unit(&length_units)
}

pub(crate) fn parse(raw: &str) -> Option<Transform> {
    parse_with_font(raw, 16.0, 16.0)
}

pub(crate) fn parse_with_font(raw: &str, font_size: f64, root_font_size: f64) -> Option<Transform> {
    let mut scanner = Scanner::new(raw);
    let mut result = Transform::IDENTITY;
    scanner.skip_space();
    while !scanner.at_end() {
        let start = scanner.at;
        while scanner.current().is_some_and(|b| b.is_ascii_alphabetic()) {
            scanner.at += 1;
        }
        let name = &scanner.bytes[start..scanner.at];
        if name.is_empty() {
            return None;
        }
        scanner.skip_space();
        if !scanner.consume(b'(') {
            return None;
        }
        let unitless = matches!(name, b"scale" | b"scaleX" | b"scaleY" | b"matrix");
        let mut v = [0.0; 6];
        let mut count = 0;
        scanner.skip_space();
        if !scanner.consume(b')') {
            loop {
                let value = scanner.number_here()?;
                let value = if unitless {
                    value
                } else if matches!(name, b"skewX" | b"skewY") || (name == b"rotate" && count == 0) {
                    value * scanner.unit(&ANGLE_UNITS)
                } else {
                    value * length_unit(&mut scanner, font_size, root_font_size)
                };
                if count < v.len() {
                    v[count] = value;
                }
                count += 1;
                scanner.skip_space();
                if scanner.consume(b')') {
                    break;
                }
                if scanner.consume(b',') {
                    scanner.skip_space();
                }
            }
        }
        let t = match (name, count) {
            (b"matrix", 6) => Transform::new(v[0], v[1], v[2], v[3], v[4], v[5]),
            (b"translate", 1 | 2) => Transform::translation(v[0], v[1]),
            (b"scale", 1 | 2) => Transform::scale(v[0], if count > 1 { v[1] } else { v[0] }),
            (b"translateX", 1) => Transform::translation(v[0], 0.0),
            (b"translateY", 1) => Transform::translation(0.0, v[0]),
            (b"scaleX", 1) => Transform::scale(v[0], 1.0),
            (b"scaleY", 1) => Transform::scale(1.0, v[0]),
            (b"rotate", 1 | 3) => {
                let turn = Transform::rotation(v[0] * PI / 180.0);
                if count == 3 {
                    Transform::translation(-v[1], -v[2])
                        .then(turn)
                        .then(Transform::translation(v[1], v[2]))
                } else {
                    turn
                }
            }
            (b"skewX", 1) => Transform::new(1.0, 0.0, (v[0] * PI / 180.0).tan(), 1.0, 0.0, 0.0),
            (b"skewY", 1) => Transform::new(1.0, (v[0] * PI / 180.0).tan(), 0.0, 1.0, 0.0, 0.0),
            _ => return None,
        };
        result = t.then(result);
        scanner.skip_space();
        if scanner.consume(b',') {
            scanner.skip_space();
            if scanner.at_end() {
                return None;
            }
        }
    }
    Some(result)
}

pub(crate) fn fit(view_box: Rect, size: (f64, f64), align: u8, slice: bool) -> Transform {
    let (mut sx, mut sy) = (size.0 / view_box.width(), size.1 / view_box.height());
    let (mut tx, mut ty) = (0.0, 0.0);
    if align != 0 {
        let k = if slice {
            crate::geometry::max(sx, sy)
        } else {
            crate::geometry::min(sx, sy)
        };
        (sx, sy) = (k, k);
        tx = (size.0 - view_box.width() * k) * f64::from((i32::from(align) - 1) % 3) / 2.0;
        ty = (size.1 - view_box.height() * k) * f64::from((i32::from(align) - 1) / 3) / 2.0;
    }
    Transform::new(
        sx,
        0.0,
        0.0,
        sy,
        tx - view_box.min_x() * sx,
        ty - view_box.min_y() * sy,
    )
}

pub(crate) fn aspect(raw: Option<&str>) -> (u8, bool) {
    let Some(raw) = raw else { return (5, false) };
    let mut tokens = raw
        .as_bytes()
        .split(|&b| numbers::is_space(b))
        .filter(|t| !t.is_empty() && *t != b"defer");
    let Some(a) = tokens.next().and_then(|t| std::str::from_utf8(t).ok()) else {
        return (5, false);
    };
    let slice = tokens.next() == Some(b"slice");
    if a == "none" {
        return (0, false);
    }
    if text::count(a) != 8 {
        return (5, slice);
    }
    let x = match text::prefix(a, 4) {
        "xMin" => 0,
        "xMid" => 1,
        "xMax" => 2,
        _ => return (5, slice),
    };
    let y = match text::drop_first(a, 4) {
        "YMin" => 0,
        "YMid" => 1,
        "YMax" => 2,
        _ => return (5, slice),
    };
    (1 + x + 3 * y, slice)
}

impl<'a> Builder<'a> {
    pub fn transform(&mut self, p: &Attributes<'a>) -> Transform {
        let t = p
            .get(Name::Transform)
            .and_then(|raw| parse_with_font(raw, self.font_size, self.root_font_size))
            .unwrap_or(Transform::IDENTITY);
        self.around_origin(t, p)
    }

    pub fn around_origin(&mut self, t: Transform, p: &Attributes<'a>) -> Transform {
        if t.is_identity() {
            return t;
        }
        let Some(origin) = p
            .get(Name::TransformOrigin)
            .and_then(|raw| self.transform_origin(raw))
        else {
            return t;
        };
        if let Some(value) = p
            .get(Name::TransformBox)
            .map(|v| text::lowercased(text::trimmed(v)))
            && value != "view-box"
        {
            self.warn(format!(
                "transform-origin is ignored with transform-box {}",
                text::prefix(&value, 32)
            ));
            return t;
        }
        Transform::translation(-origin.0, -origin.1)
            .then(t)
            .then(Transform::translation(origin.0, origin.1))
    }

    pub fn root_transform(&mut self, p: &Attributes<'a>) -> Transform {
        if p.get(Name::Transform).is_none() {
            return Transform::IDENTITY;
        }
        let mut centered = p.clone();
        if p.get(Name::TransformOrigin).is_none() {
            centered.set(Name::TransformOrigin, "center");
        }
        let size = (f64::from(self.c.width), f64::from(self.c.height));
        let b = self.c.view_box.map(f64::from);
        let inner = self.viewport;
        self.viewport = size;
        let fit = fit(
            Rect::new(b[0], b[1], b[2], b[3]),
            size,
            self.c.align,
            self.c.slice,
        );
        let result = fit.then(self.transform(&centered)).then(fit.inverted());
        self.viewport = inner;
        result
    }

    fn transform_origin(&self, raw: &str) -> Option<(f64, f64)> {
        let lower = text::lowercased(raw);
        let words = text::words(&lower);
        let mut parts = match words.len() {
            1 => [words[0], "center"],
            2 | 3 => [words[0], words[1]],
            _ => return None,
        };
        if ["top", "bottom"].contains(&parts[0]) || ["left", "right"].contains(&parts[1]) {
            parts.swap(0, 1);
        }
        let position = |part: &str, axis: usize, low: &str, high: &str| {
            let part = if part == low {
                "0%"
            } else if part == "center" {
                "50%"
            } else if part == high {
                "100%"
            } else {
                part
            };
            self.length(part, axis)
        };
        let x = position(parts[0], 0, "left", "right")?;
        let y = position(parts[1], 1, "top", "bottom")?;
        Some((x, y))
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn scale_rejects_length_units() {
        assert!(parse("scale(2px)").is_none());
        assert!(parse("scaleX(2px)").is_none());
        assert!(parse("scaleY(2px)").is_none());
        assert!(parse("matrix(1px, 0, 0, 1, 0, 0)").is_none());
        assert!(parse("scale(2)").is_some());
    }

    #[test]
    fn translation_uses_element_font_size() {
        let svg = "<svg viewBox='0 0 100 100'><rect width='5' height='5' style='font-size:30px;transform:translate(1em)'/></svg>";
        let v = crate::compile(svg, &crate::Limits::APP).unwrap().vector;
        assert_eq!(v.transforms[4], 30.0);
    }

    #[test]
    fn rotate_rejects_length_unit() {
        assert!(parse("rotate(90px)").is_none());
        assert!(parse("rotate(90deg)").is_some());
    }

    #[test]
    fn skew_and_translation_reject_mismatched_units() {
        assert!(parse("skewX(10px)").is_none());
        assert!(parse("skewY(2em)").is_none());
        assert!(parse("translate(10deg)").is_none());
        assert!(parse("translateX(1rad)").is_none());
        assert!(parse("translateY(1turn)").is_none());
        assert!(parse("rotate(90, 10deg, 20rad)").is_none());
        assert!(parse("skewX(20deg)").is_some());
        assert!(parse("translate(1em)").is_some());
    }
}
