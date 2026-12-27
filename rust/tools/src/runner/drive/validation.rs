use super::{
    Fields, Row, Screen, Value,
    report::{Finding, insets},
};
use loom_compiler::{NodeKind, PropKey};

pub fn all(screen: &Screen, rows: &[Row]) -> Vec<Finding> {
    let mut issues = insets(rows);
    issues.extend(validate(screen, rows));
    issues
}

pub(in crate::runner) fn channels(color: loom_runtime::display::Rgba) -> [u32; 4] {
    color.map(|c| (c.clamp(0., 1.) * 255.).round() as u32)
}
pub(in crate::runner) fn composite(ink: [u32; 4], paper: [u32; 3]) -> [u32; 3] {
    [0, 1, 2].map(|i| (ink[i] * ink[3] + paper[i] * (255 - ink[3]) + 127) / 255)
}
pub(in crate::runner) fn luminance(rgb: [u32; 3]) -> f64 {
    rgb.into_iter()
        .zip([0.2126, 0.7152, 0.0722])
        .map(|(byte, weight)| {
            let c = byte as f64 / 255.;
            weight
                * if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
        })
        .sum()
}
fn contrast(screen: &Screen, index: usize, background: [u32; 3]) -> Option<String> {
    let page = &screen.viewport.page;
    let paint = page.paint(page.element(index)?);
    let ink = channels(page.theme.color(paint.foreground, "text"));
    let a = luminance(composite(ink, background));
    let b = luminance(background);
    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
    let size = screen
        .property(index, PropKey::FontSize)
        .and_then(|v| v.as_double())
        .unwrap_or(0.);
    let bold = size >= 18.67
        && super::string(screen, index, PropKey::FontWeight)
            .to_lowercase()
            .contains("bold");
    let minimum = if size >= 24. || bold { 3. } else { 4.5 };
    (ratio < minimum).then(|| format!("{ratio:.2} below {minimum:.1}"))
}

pub fn validate(screen: &Screen, rows: &[Row]) -> Vec<Finding> {
    let mut issues = vec![];
    let name = |i: usize| {
        rows[i]
            .fields
            .string("id")
            .or_else(|| rows[i].fields.string("path"))
            .unwrap_or_default()
    };
    let mut flag = |i: usize, rule, detail| {
        issues.push(Finding {
            rule,
            detail,
            element: name(i).to_owned(),
            source: rows[i].fields.string("source").map(str::to_owned),
        })
    };
    let size = screen.viewport.size;
    let visible = |i: usize| rows[i].fields.field("visible").is_truthy();
    let kind = |i: usize| rows[i].fields.string("kind").unwrap_or_default();
    let frame = |i: usize| {
        let f = rows[i].fields.field("frame").as_list().unwrap_or_default();
        [0, 1, 2, 3].map(|k| f.get(k).and_then(Value::as_double).unwrap_or_default())
    };
    let mut inputs = (0..rows.len()).filter(|&i| kind(i) == "textField" && visible(i));
    if let Some(i) = inputs.next()
        && inputs.next().is_none()
        && frame(i)[2] > size.width * 0.7
        && !(0..rows.len())
            .any(|n| kind(n) != "textField" && rows[n].fields.field("tappable").is_truthy())
    {
        let [left, _, width, _] = frame(i);
        let right = size.width - width - left;
        if (left - right).abs() > 1. {
            flag(
                i,
                "fieldInsets",
                format!("Single field has {left:?} pt left and {right:?} pt right"),
            )
        }
    }
    let mut stack: Vec<usize> = vec![];
    let mut children = vec![vec![]; rows.len()];
    let page = &screen.viewport.page;
    let canvas = if page.theme.dark { [0; 3] } else { [255; 3] };
    let mut backgrounds = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        stack.truncate(row.fields.integer("depth").unwrap_or(0).max(0) as usize);
        if let Some(&parent) = stack.last() {
            children[parent].push(i)
        }
        let mut background = stack.last().map_or(canvas, |&parent| backgrounds[parent]);
        if let Some(element) = page.element(row.index)
            && let Some(ink) = page.paint(element).background.shown()
        {
            background = composite(channels(page.theme.rgba(ink)), background);
        }
        backgrounds.push(background);
        stack.push(i)
    }
    for (i, row) in rows.iter().enumerate() {
        let fields = &row.fields;
        if !visible(i) && !fields.field("offscreen").is_truthy() {
            continue;
        }
        let [x, y, w, h] = frame(i);
        let clips = fields.field("clippedBy").as_list();
        if (x < 0. || y < 0. || x + w > size.width || y + h > size.height)
            && (clips.is_none()
                || !screen.ancestors(row.index).skip(1).any(|n| {
                    let k = screen.runtime.instances()[n].kind;
                    k == NodeKind::Scroll as u8 || k == NodeKind::List as u8
                }))
        {
            flag(
                i,
                "overflow",
                format!(
                    "Outside safe area (0.0, 0.0, {:?}, {:?})",
                    size.width, size.height
                ),
            )
        }
        if let Some(clips) = clips {
            let names = clips
                .iter()
                .filter_map(Value::as_str)
                .filter(|n| {
                    *n != "viewport" && !n.starts_with("scroll@") && !n.starts_with("list@")
                })
                .collect::<Vec<_>>();
            if !names.is_empty() {
                flag(i, "clipping", names.join(", "))
            }
        }
        if !visible(i) || w <= 0. || h <= 0. {
            continue;
        }
        if kind(i) == "text"
            && let Some(detail) = contrast(screen, row.index, backgrounds[i])
        {
            flag(i, "contrast", detail)
        }
        if fields.field("tappable").is_truthy() && !fields.contains("disabled") && w.min(h) < 24. {
            flag(i, "target", format!("{w:?} × {h:?} pt"))
        }
        if let Some(gap) = screen
            .property(row.index, PropKey::Spacing)
            .and_then(|v| v.as_double())
            && ![0., 4., 6., 8., 10., 12., 14., 16., 20., 30.].contains(&gap)
        {
            flag(i, "spacing", format!("{gap:?} pt"))
        }
        if !matches!(kind(i), "vstack" | "hstack") {
            continue;
        }
        let leading =
            kind(i) == "vstack" && super::string(screen, row.index, PropKey::Align) == "leading";
        let mut prior = None;
        for &next in &children[i] {
            let [x, y, w, h] = frame(next);
            if !visible(next) || w <= 0. || h <= 0. || kind(next) == "spacer" {
                continue;
            }
            if let Some(prev) = prior {
                let [a, b, c, d] = frame(prev);
                if a < x + w && x < a + c && b < y + h && y < b + d {
                    flag(next, "overlap", format!("Intersects {}", name(prev)))
                }
                if leading && (a - x).abs() > 1. {
                    flag(
                        next,
                        "alignment",
                        format!("Left edge {x:?} vs {a:?} of {}", name(prev)),
                    )
                }
            }
            prior = Some(next);
        }
    }
    issues
}
