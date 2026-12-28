use super::{
    Fields, Row, Scenarios, Screen, Value, bounds, contains, everything,
    font::Font,
    kind_of, name_of, played, prepared,
    report::{Finding, insets},
    scrolls,
};
use crate::{
    arguments::Arguments,
    protocol::{encode, object},
    runner::Fonts,
};
use loom_compiler::{NodeKind, PropKey};
use loom_runtime::model::Frame;

pub fn all(screen: &Screen, rows: &[Row]) -> Vec<Finding> {
    let mut issues = insets(rows);
    issues.extend(validate(screen, rows, bounds(screen)));
    issues
}

pub(super) fn channels(color: loom_runtime::display::Rgba) -> [u32; 4] {
    color.map(|c| (c.clamp(0., 1.) * 255.).round() as u32)
}
fn composite(ink: [u32; 4], paper: [u32; 3]) -> [u32; 3] {
    [0, 1, 2].map(|i| (ink[i] * ink[3] + paper[i] * (255 - ink[3]) + 127) / 255)
}
fn luminance(rgb: [u32; 3]) -> f64 {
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
    let (size, bold) = readable(screen, index).map_or((0., false), |_| {
        let font = Font::of(screen, index);
        (font.size, font.is_bold())
    });
    let minimum = if size >= 24. || size >= 18.67 && bold {
        3.
    } else {
        4.5
    };
    (ratio < minimum).then(|| format!("{ratio:.2} below {minimum:.1}"))
}
pub(super) fn readable(screen: &Screen, index: usize) -> Option<String> {
    let secret = screen.flag(index, PropKey::Secure)
        || [PropKey::SecretText, PropKey::SecretField]
            .iter()
            .any(|&key| !super::string(screen, index, key).is_empty());
    (!secret)
        .then(|| screen.text(index))
        .filter(|s| !s.is_empty())
}
pub(super) struct Measured {
    pub full: f64,
    pub available: f64,
    pub limit: usize,
    pub truncated: bool,
}
pub(super) fn measured(screen: &Screen, index: usize) -> Option<Measured> {
    let limit = screen
        .property(index, PropKey::LineLimit)
        .and_then(|v| v.as_double())
        .filter(|n| *n >= 1.)
        .unwrap_or_default() as usize;
    let text = readable(screen, index)?;
    let page = &screen.viewport.page;
    let element = page.element(index)?;
    let available =
        (page.layout.tree.n(element).frame.width - page.insets(element).horizontal()).max(0.);
    let lines = |width| screen.viewport.lines(&screen.runtime, index, &text, width);
    let (full, _) = lines(1e6)?;
    let (_, lines) = lines(available.max(1.))?;
    Some(Measured {
        full,
        available,
        limit,
        truncated: limit > 0 && (lines > limit || limit == 1 && full > available + 0.5),
    })
}
fn truncation(screen: &Screen, index: usize) -> Option<String> {
    let text = measured(screen, index).filter(|text| text.truncated)?;
    Some(format!("{:?} pt in {:?} pt", text.full, text.available))
}

pub fn validate(screen: &Screen, rows: &[Row], safe: Frame) -> Vec<Finding> {
    let mut issues = vec![];
    let mut flag = |i: usize, rule, detail| {
        issues.push(Finding {
            rule,
            detail,
            element: rows[i].name().to_owned(),
            source: rows[i].fields.string("source").map(str::to_owned),
        })
    };
    let visible = |i: usize| rows[i].is("visible");
    let kind = |i: usize| kind_of(screen, rows[i].index);
    let is = |i: usize, wanted| kind(i) == Some(wanted);
    let frame = |i: usize| {
        let f = rows[i].fields.field("frame").as_list().unwrap_or_default();
        [0, 1, 2, 3].map(|k| f.get(k).and_then(Value::as_double).unwrap_or_default())
    };
    let empty = |i: usize| frame(i)[2] <= 0. || frame(i)[3] <= 0.;
    let mut inputs = (0..rows.len()).filter(|&i| is(i, NodeKind::TextField) && visible(i));
    if let Some(i) = inputs.next()
        && inputs.next().is_none()
        && frame(i)[2] > safe.width * 0.7
        && !(0..rows.len()).any(|n| !is(n, NodeKind::TextField) && rows[n].is("tappable"))
    {
        let [x, _, width, _] = frame(i);
        let left = x - safe.x;
        let right = safe.x + safe.width - (x + width);
        if (left - right).abs() > 1. {
            flag(
                i,
                "fieldInsets",
                format!("Single field has {left:?} pt left and {right:?} pt right"),
            )
        }
    }
    let mut stack: Vec<usize> = vec![];
    let mut scrolled = vec![false; rows.len()];
    let mut children = vec![vec![]; rows.len()];
    let page = &screen.viewport.page;
    let canvas = if page.theme.dark { [0; 3] } else { [255; 3] };
    let mut backgrounds = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        stack.truncate(row.fields.integer("depth").unwrap_or(0).max(0) as usize);
        if let Some(&parent) = stack.last() {
            children[parent].push(i);
            scrolled[i] = scrolled[parent] || scrolls(screen, rows[parent].index)
        }
        let mut background = stack.last().map_or(canvas, |&parent| backgrounds[parent]);
        if let Some(element) = page.element(row.index) {
            let ink = page.paint(element).background;
            if !ink.is_none() {
                background = composite(channels(page.theme.color(ink, "text")), background)
            }
        }
        backgrounds.push(background);
        stack.push(i)
    }
    for (i, row) in rows.iter().enumerate() {
        let fields = &row.fields;
        if !visible(i) && !row.is("offscreen") {
            continue;
        }
        let [x, y, w, h] = frame(i);
        let place = Frame {
            x,
            y,
            width: w,
            height: h,
        };
        let clips = fields.field("clippedBy").as_list();
        if (clips.is_none() || !scrolled[i]) && !contains(safe, place) {
            flag(
                i,
                "overflow",
                format!(
                    "Outside safe area ({:?}, {:?}, {:?}, {:?})",
                    safe.x, safe.y, safe.width, safe.height
                ),
            )
        }
        if let Some(clips) = clips {
            let unnamed = |name: &str| {
                screen.ancestors(row.index).any(|i| {
                    scrolls(screen, i)
                        && super::string(screen, i, PropKey::Id).is_empty()
                        && name_of(screen, i) == name
                })
            };
            let names = clips
                .iter()
                .filter_map(Value::as_str)
                .filter(|name| *name != "viewport" && !unnamed(name))
                .collect::<Vec<_>>();
            if !names.is_empty() {
                flag(i, "clipping", names.join(", "))
            }
        }
        if !visible(i) || empty(i) {
            continue;
        }
        if is(i, NodeKind::Text)
            && let Some(detail) = truncation(screen, row.index)
        {
            flag(i, "truncation", detail)
        }
        if is(i, NodeKind::Text)
            && let Some(detail) = contrast(screen, row.index, backgrounds[i])
        {
            flag(i, "contrast", detail)
        }
        if row.is("tappable") && !fields.contains("disabled") && w.min(h) < 24. {
            flag(i, "target", format!("{w:?} × {h:?} pt"))
        }
        if let Some(gap) = screen
            .property(row.index, PropKey::Spacing)
            .and_then(|v| v.as_double())
            && ![0., 4., 6., 8., 10., 12., 14., 16., 20., 30.].contains(&gap)
        {
            flag(i, "spacing", format!("{gap:?} pt"))
        }
        if !matches!(kind(i), Some(NodeKind::Vstack | NodeKind::Hstack)) {
            continue;
        }
        let leading = is(i, NodeKind::Vstack)
            && super::string(screen, row.index, PropKey::Align) == "leading";
        let mut prior = None;
        for &next in &children[i] {
            let [x, y, w, h] = frame(next);
            if !visible(next) || empty(next) || is(next, NodeKind::Spacer) {
                continue;
            }
            if let Some(prev) = prior {
                let [a, b, c, d] = frame(prev);
                if a < x + w && x < a + c && b < y + h && y < b + d {
                    flag(next, "overlap", format!("Intersects {}", rows[prev].name()))
                }
                if leading && (a - x).abs() > 1. {
                    flag(
                        next,
                        "alignment",
                        format!("Left edge {x:?} vs {a:?} of {}", rows[prev].name()),
                    )
                }
            }
            prior = Some(next);
        }
    }
    if rows.last().is_some_and(|r| r.is("more")) {
        flag(
            rows.len() - 1,
            "incomplete",
            "Inspection limit reached".into(),
        )
    }
    issues
}

pub fn command(args: &[String], fonts: Fonts) -> Result<String, String> {
    let options = [
        "--repo",
        "--inset",
        "--scenario",
        "--width",
        "--profile",
        "--prelude",
        "--library",
    ];
    let parsed = Arguments::parse("validate", args, &options, &[])?;
    let configured = parsed.runtime_environment()?.measured_with(fonts);
    parsed.require("validate", 1..=1)?;
    let file = crate::files::screen(configured.root.as_deref(), parsed.words[0])
        .ok_or_else(|| format!("screen or path not found: {}", parsed.words[0]))?;
    let number = |name: &str| {
        let value = parsed.values.get(name).map(|v| v.parse::<f64>());
        value
            .transpose()
            .map_err(|_| format!("{name} takes a number"))
    };
    let width = number("--width")?;
    let inset = number("--inset")?.unwrap_or(0.);
    let case = parsed
        .values
        .get("--scenario")
        .copied()
        .unwrap_or("default");
    let page = prepared(&file, &configured.env)?;
    let mut scenario = Scenarios::load(&file)?.resolve(case)?.clone();
    if !(1.0..=4096.).contains(&width.unwrap_or(1.)) || !(0.0..=1024.).contains(&inset) {
        return Err("Invalid width or inset".into());
    }
    scenario.width = width.or(scenario.width);
    let mut findings = vec![];
    for theme in ["light", "dark"] {
        scenario.theme = Some(theme.into());
        let issues = played(&page, &scenario, |screen| {
            let rows = everything(screen, false)?;
            Ok(validate(screen, &rows, inner(bounds(screen), inset)))
        })?;
        findings.extend(issues.iter().map(|issue| {
            let mut value = issue.value();
            if let Value::Record(fields) = &mut value {
                fields.set("theme", Value::string(theme))
            }
            value
        }));
    }
    let findings = Value::list(findings);
    Ok(encode(&if parsed.json {
        object([("findings", findings), ("ok", Value::Bool(true))])
    } else {
        findings
    }))
}
fn inner(area: Frame, inset: f64) -> Frame {
    let (width, height) = (area.width - inset * 2., area.height - inset * 2.);
    if width < 0. || height < 0. {
        return Frame {
            x: f64::INFINITY,
            y: f64::INFINITY,
            ..Default::default()
        };
    }
    Frame {
        x: area.x + inset,
        y: area.y + inset,
        width,
        height,
    }
}
