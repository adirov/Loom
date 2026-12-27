use super::{
    Environment, Prepared, Screen, Test,
    drive::validation::{channels, composite, luminance},
    prepare,
    values::reason,
    viewport::measure,
};
use crate::{
    Value,
    budget::Budget,
    fixture,
    scenario::{Scenario, Scenarios},
};
use loom_compiler::{Compiled, NodeKind, PropKey};
use loom_runtime::controls::{Point, page::ControlPage};
use std::{collections::HashMap, fs, path::Path, time::Instant};

const ROWS: usize = 5000;
const FRAME_LIMIT_MS: f64 = 500.;
const GAPS: [f64; 10] = [0., 4., 6., 8., 10., 12., 14., 16., 20., 30.];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub rule: &'static str,
    pub element: String,
    pub detail: String,
    pub source: Option<String>,
}

struct Row {
    index: usize,
    id: Option<String>,
    path: String,
    kind: NodeKind,
    depth: usize,
    frame: [f64; 4],
    source: Option<String>,
    clips: Vec<String>,
    visible: bool,
    offscreen: bool,
    tappable: bool,
}

impl Row {
    fn name(&self) -> &str {
        self.id.as_deref().unwrap_or(&self.path)
    }
    fn is_empty(&self) -> bool {
        self.frame[2] <= 0. || self.frame[3] <= 0.
    }
    fn overlaps(&self, other: &Self) -> bool {
        let ([a, b, c, d], [x, y, w, h]) = (self.frame, other.frame);
        (a + c).min(x + w) > a.max(x) && (b + d).min(y + h) > b.max(y)
    }
}

pub struct Preview {
    pub issues: Vec<Issue>,
    shown: Vec<String>,
    milliseconds: f64,
    cut: bool,
}

impl Preview {
    pub fn shows(&self, name: &str) -> bool {
        self.shown.iter().any(|s| s == name)
    }
    pub fn compare(&self, prior: &Self) -> (bool, Vec<Issue>) {
        let mut known = HashMap::<_, usize>::new();
        for issue in &prior.issues {
            *known.entry((issue.rule, &issue.element)).or_default() += 1;
        }
        let mut found = vec![];
        for issue in &self.issues {
            match known.get_mut(&(issue.rule, &issue.element)) {
                Some(count) if *count > 0 => *count -= 1,
                _ => found.push(issue.clone()),
            }
        }
        let passed = found.is_empty() && self.milliseconds <= FRAME_LIMIT_MS && !self.cut;
        found.truncate(30);
        (passed, found)
    }
}

pub struct Page<'a> {
    prepared: Prepared<'a>,
}

impl<'a> Page<'a> {
    pub fn new(compiled: Compiled, file: &str, env: &'a Environment) -> Result<Self, String> {
        let mut sites = vec![None; compiled.document.nodes.len()];
        for (node, site) in compiled.symbols.into_iter().flat_map(|s| s.node_sites) {
            if let Some(place) = sites.get_mut(node as usize) {
                let file = site.file.as_deref().unwrap_or(file);
                *place = Some(Value::string(&format!(
                    "{file}:{}:{}",
                    site.line, site.column
                )));
            }
        }
        let functions = compiled.document_functions;
        let mut prepared = prepare(compiled.document, &env.libraries, env, functions)?;
        prepared.sites = sites;
        Ok(Self { prepared })
    }

    fn play<T>(
        &self,
        scenario: &Scenario,
        run: impl FnOnce(&mut Screen<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        scenario.validate(&self.prepared.compiled, self.prepared.registry)?;
        Screen::run_rows(&self.prepared, scenario, true, run)
    }

    pub fn preview(&self, scenario: &Scenario, dark: bool) -> Result<Preview, String> {
        let mut scenario = scenario.clone();
        scenario.theme = Some(if dark { "dark" } else { "light" }.into());
        let started = Instant::now();
        self.play(&scenario, |screen| {
            for action in &scenario.actions {
                screen.action(action)?
            }
            let milliseconds = started.elapsed().as_secs_f64() * 1000.;
            let (rows, cut) = rows(screen)?;
            let mut issues = validate(screen, &rows);
            if cut && let Some(last) = rows.last() {
                issues.push(issue(last, "incomplete", "Inspection limit reached".into()))
            }
            let shown = rows.iter().filter(|r| r.visible);
            Ok(Preview {
                issues,
                shown: shown.map(|r| r.name().to_owned()).collect(),
                milliseconds,
                cut,
            })
        })
    }

    pub fn test(&self, file: &Path) -> Result<(usize, Vec<String>), String> {
        let source = fs::read_to_string(file).map_err(|e| e.to_string())?;
        let blocks = fixture::parse(source.trim_start_matches('\u{feff}'), "test")
            .map_err(|e| e.to_string())?;
        if blocks.is_empty() {
            return Err("expected at least one test".into());
        }
        let scenarios = Scenarios::load(&file.with_extension("").with_extension("loom"))?;
        let mut failures = vec![];
        let count = blocks.len();
        for block in blocks {
            let mut test = Test {
                file: String::new(),
                name: block.name.clone(),
                scenario: None,
                line: block.line,
                error: None,
            };
            if let Err(error) = self.prepared.execute(block, &scenarios, &mut test) {
                failures.push(format!("{}: {error}", test.name))
            }
        }
        Ok((count, failures))
    }

    pub fn measure(&self, scenario: &Scenario, budget: &Budget) -> Result<Vec<String>, String> {
        self.play(scenario, |_| Ok(()))?;
        let mut samples = vec![];
        for _ in 0..3 {
            samples.push(self.sample(scenario)?)
        }
        let mut over = vec![];
        for (key, limit) in &budget.limits {
            let mut numbers = samples
                .iter()
                .flatten()
                .filter(|(name, _)| name == key)
                .map(|(_, value)| *value)
                .collect::<Vec<_>>();
            if numbers.is_empty() {
                over.push(format!("{key} unavailable"));
                continue;
            }
            numbers.sort_by(f64::total_cmp);
            let value = numbers[numbers.len() / 2];
            if value > *limit {
                over.push(format!("{key} {value:.3} > {limit:.3}"))
            }
        }
        Ok(over)
    }

    fn sample(&self, scenario: &Scenario) -> Result<Vec<(&'static str, f64)>, String> {
        let elapsed = |start: Instant| start.elapsed().as_secs_f64() * 1000.;
        let memory = resident_kilobytes();
        let start = Instant::now();
        let mut values = self.play(scenario, |screen| {
            let first = elapsed(start);
            let prepare = (screen.opened - start).as_secs_f64() * 1000.;
            for action in &scenario.actions {
                screen.action(action)?
            }
            let mut frames = vec![];
            if let Some(scroll) = first_scroll(screen) {
                for step in 0..12 {
                    let begin = Instant::now();
                    if screen
                        .viewport
                        .scroll(scroll, if step < 6 { 37. } else { -37. })
                    {
                        screen.layout()?;
                        screen.advance(0.)?
                    }
                    frames.push(elapsed(begin))
                }
            }
            let begin = Instant::now();
            if scenario.update.is_empty() {
                self.play(scenario, |_| Ok(()))?
            } else {
                screen.set(&scenario.update)?
            }
            frames.push(elapsed(begin));
            let mut values = vec![
                ("cpuMs", elapsed(start)),
                ("firstFrameMs", first),
                ("frameMs", frames.iter().copied().fold(0., f64::max)),
                (
                    "hitches",
                    frames.iter().filter(|ms| **ms > 1000. / 60.).count() as f64,
                ),
                ("prepareMs", prepare),
            ];
            if let Some((before, after)) = memory.zip(resident_kilobytes()) {
                values.push(("memoryMB", (after - before).max(0.) / 1024.))
            }
            Ok(values)
        })?;
        values.sort_by_key(|(key, _)| *key);
        Ok(values)
    }
}

fn resident_kilobytes() -> Option<f64> {
    if cfg!(target_os = "linux") {
        let status = fs::read_to_string("/proc/self/status").ok()?;
        let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:"))?;
        return line.split_whitespace().next()?.parse().ok();
    }
    let id = std::process::id();
    let mut command = std::process::Command::new(if cfg!(windows) { "tasklist" } else { "ps" });
    if cfg!(windows) {
        command.args(["/FI", &format!("PID eq {id}"), "/FO", "CSV", "/NH"]);
    } else {
        command.args(["-o", "rss=", "-p", &id.to_string()]);
    }
    let output = command.output().ok()?.stdout;
    let text = String::from_utf8_lossy(&output);
    let digits = text.trim().rsplit("\",\"").next()?;
    let digits = digits.chars().filter(char::is_ascii_digit);
    digits.collect::<String>().parse().ok()
}

fn first_scroll(screen: &Screen<'_>) -> Option<usize> {
    let tree = &screen.viewport.page.layout.tree;
    let kinds = screen.runtime.instances();
    (0..kinds.len()).find(|&i| {
        kinds[i].kind == NodeKind::Scroll as u8
            && screen.viewport.active(i)
            && screen
                .viewport
                .page
                .element(i)
                .is_some_and(|e| tree.max_offset(e) > 0.)
            && screen.viewport.bounds(i).1
            && !screen.ancestors(i).any(|n| screen.hidden(n))
    })
}

fn text(screen: &Screen<'_>, index: usize, key: PropKey) -> Option<String> {
    let value = screen.property(index, key)?;
    value.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

fn contains(outer: [f64; 4], inner: [f64; 4]) -> bool {
    outer[0] <= inner[0]
        && outer[1] <= inner[1]
        && outer[0] + outer[2] >= inner[0] + inner[2]
        && outer[1] + outer[3] >= inner[1] + inner[3]
}

fn meets(outer: [f64; 4], inner: [f64; 4]) -> bool {
    [0, 1].iter().all(|&i| {
        let (start, end) = (inner[i], inner[i] + inner[i + 2]);
        start < outer[i] + outer[i + 2] && (end > outer[i] || start == end && start == outer[i])
    })
}

fn intersection(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (x, y) = (a[0].max(b[0]), a[1].max(b[1]));
    let (right, bottom) = (
        (a[0] + a[2]).min(b[0] + b[2]),
        (a[1] + a[3]).min(b[1] + b[3]),
    );
    [x, y, (right - x).max(0.), (bottom - y).max(0.)]
}

fn rows(screen: &mut Screen<'_>) -> Result<(Vec<Row>, bool), String> {
    let mut drawn = ControlPage::default();
    drawn
        .sync(&screen.runtime, &mut screen.viewport.page)
        .map_err(reason)?;
    let nodes = screen.runtime.instances();
    let size = screen.viewport.size;
    let bounds = [0., 0., size.width, size.height];
    let kind = |i: usize| {
        NodeKind::ALL
            .iter()
            .copied()
            .find(|k| *k as u8 == nodes[i].kind)
    };
    let mut result: Vec<Row> = vec![];
    let mut tree = Vec::<(String, usize, usize, bool)>::with_capacity(nodes.len());
    for i in 0..nodes.len() {
        let (path, depth, hidden) = match screen.parent(i) {
            Some(parent) => {
                let (path, depth, child, hidden) = &mut tree[parent];
                let next = format!("{path}.{child}");
                *child += 1;
                (next, *depth, *hidden)
            }
            None => ("@0".into(), 0, false),
        };
        let Some(kind_here) = kind(i) else { break };
        let transparent = matches!(
            kind_here,
            NodeKind::Bind | NodeKind::Conditional | NodeKind::ForEach | NodeKind::Group
        );
        let hidden = hidden || screen.hidden(i);
        tree.push((path.clone(), depth + usize::from(!transparent), 0, hidden));
        if transparent || !screen.viewport.active(i) {
            continue;
        }
        if result.len() == ROWS {
            return Ok((result, true));
        }
        let place = |i: usize| {
            let f = drawn.drawn_frame(i as u32).unwrap_or_default();
            [f.x, f.y, f.width, f.height]
        };
        let frame = place(i);
        let mut seen = intersection(frame, bounds);
        let mut clips = vec![];
        if !contains(bounds, frame) {
            clips.push("viewport".into())
        }
        for parent in screen.ancestors(i).skip(1) {
            let Some(outer) = kind(parent) else { continue };
            if matches!(outer, NodeKind::Scroll | NodeKind::List)
                || screen.flag(parent, PropKey::Clip)
            {
                let clip = place(parent);
                if !contains(clip, frame) {
                    clips.push(
                        text(screen, parent, PropKey::Id).unwrap_or_else(|| {
                            format!("{}@{}", outer.name(), nodes[parent].node.0)
                        }),
                    )
                }
                seen = intersection(seen, clip);
            }
        }
        result.push(Row {
            index: i,
            id: text(screen, i, PropKey::Id),
            path,
            kind: kind_here,
            depth,
            frame: frame.map(|n| n.clamp(-1e6, 1e6).trunc()),
            source: screen.sites[nodes[i].node.0 as usize]
                .as_ref()
                .and_then(|v| Some(v.as_str()?.to_owned())),
            clips,
            visible: !hidden && seen[2] > 0. && seen[3] > 0.,
            offscreen: !meets(bounds, frame),
            tappable: drawn.answers(i as u32),
        });
    }
    Ok((result, false))
}

fn issue(row: &Row, rule: &'static str, detail: String) -> Issue {
    Issue {
        rule,
        element: row.name().to_owned(),
        detail,
        source: row.source.clone(),
    }
}

fn font(screen: &Screen<'_>, index: usize) -> (f64, bool) {
    let given = screen.property(index, PropKey::Font);
    let (size, weight) = match given.as_ref().and_then(Value::as_str).unwrap_or("body") {
        "largeTitle" => (26., "bold"),
        "title" => (20., "semibold"),
        "title2" => (17., "semibold"),
        "headline" => (15., "semibold"),
        "callout" | "subheadline" => (12., "regular"),
        "caption" => (11., "regular"),
        "footnote" => (10., "regular"),
        _ => (13., "regular"),
    };
    let size = screen
        .property(index, PropKey::FontSize)
        .and_then(|v| v.as_double())
        .or_else(|| given.as_ref().filter(|v| v.as_str().is_none())?.as_double())
        .filter(|n| n.is_finite())
        .unwrap_or(size);
    let weight = text(screen, index, PropKey::FontWeight).unwrap_or_else(|| weight.into());
    (size.clamp(1., 200.), weight.to_lowercase().contains("bold"))
}

fn truncation(screen: &Screen<'_>, index: usize) -> Option<String> {
    let limit = screen
        .property(index, PropKey::LineLimit)
        .and_then(|v| v.as_double())
        .filter(|n| *n > 0.)? as usize;
    if screen.flag(index, PropKey::Secure) || text(screen, index, PropKey::SecretText).is_some() {
        return None;
    }
    let spot = screen
        .viewport
        .page
        .text_spot(&screen.runtime, index as u32, Point::default())
        .ok()??;
    if spot.text.is_empty() {
        return None;
    }
    let (full, _) = measure(&spot.text, 1e6);
    let (_, lines) = measure(&spot.text, spot.inner.width.max(1.));
    (lines > limit || limit == 1 && full > spot.inner.width + 0.5)
        .then(|| format!("{full:?} pt in {:?} pt", spot.inner.width))
}

fn contrast(screen: &Screen<'_>, index: usize, background: [u32; 3]) -> Option<String> {
    let page = &screen.viewport.page;
    let ink = page.paint(page.element(index)?).foreground;
    let ink = composite(channels(page.theme.color(ink, "text")), background);
    let (a, b) = (luminance(ink), luminance(background));
    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
    let (size, bold) = font(screen, index);
    let minimum = if size >= 24. || size >= 18.67 && bold {
        3.
    } else {
        4.5
    };
    (ratio < minimum).then(|| format!("{ratio:.2} below {minimum:.1}"))
}

fn validate(screen: &Screen<'_>, rows: &[Row]) -> Vec<Issue> {
    let mut issues = vec![];
    let size = screen.viewport.size;
    let area = [0., 0., size.width, size.height];
    let page = &screen.viewport.page;
    let mut fields = rows
        .iter()
        .filter(|r| r.kind == NodeKind::TextField && r.visible);
    if let (Some(field), None) = (fields.next(), fields.next())
        && field.frame[2] > size.width * 0.7
        && !rows
            .iter()
            .any(|r| r.tappable && r.kind != NodeKind::TextField)
    {
        let left = field.frame[0];
        let right = size.width - (field.frame[0] + field.frame[2]);
        if (left - right).abs() > 1. {
            let detail = format!("Single field has {left:?} pt left and {right:?} pt right");
            issues.push(issue(field, "fieldInsets", detail))
        }
    }
    let mut stack: Vec<usize> = vec![];
    let mut parents = Vec::with_capacity(rows.len());
    let mut children = vec![vec![]; rows.len()];
    let mut grounds: Vec<[u32; 3]> = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        stack.truncate(row.depth);
        let parent = stack.last().copied();
        let mut ground = match parent {
            Some(p) => grounds[p],
            None if page.theme.dark => [0; 3],
            None => [255; 3],
        };
        if let Some(e) = page.element(row.index)
            && let Some(ink) = page.paint(e).background.shown()
        {
            ground = composite(channels(page.theme.rgba(ink)), ground)
        }
        grounds.push(ground);
        parents.push(parent);
        if let Some(p) = parent {
            children[p].push(i)
        }
        stack.push(i)
    }
    for (i, row) in rows.iter().enumerate() {
        let mut flag = |rule, detail| issues.push(issue(row, rule, detail));
        if !row.visible && !row.offscreen {
            continue;
        }
        let outside = format!(
            "Outside safe area (0.0, 0.0, {:?}, {:?})",
            size.width, size.height
        );
        let scrolls = std::iter::successors(parents[i], |p| parents[*p])
            .any(|p| matches!(rows[p].kind, NodeKind::Scroll | NodeKind::List));
        if !contains(area, row.frame) && (row.clips.is_empty() || !scrolls) {
            flag("overflow", outside)
        }
        let names = row
            .clips
            .iter()
            .filter(|n| *n != "viewport" && !n.starts_with("scroll@") && !n.starts_with("list@"))
            .cloned()
            .collect::<Vec<_>>();
        if !names.is_empty() {
            flag("clipping", names.join(", "))
        }
        if !row.visible || row.is_empty() {
            continue;
        }
        if row.kind == NodeKind::Text {
            if let Some(detail) = truncation(screen, row.index) {
                flag("truncation", detail)
            }
            if let Some(detail) = contrast(screen, row.index, grounds[i]) {
                flag("contrast", detail)
            }
        }
        let [_, _, w, h] = row.frame;
        if row.tappable && !screen.flag(row.index, PropKey::Disabled) && w.min(h) < 24. {
            flag("target", format!("{w:?} × {h:?} pt"))
        }
        if let Some(gap) = screen
            .property(row.index, PropKey::Spacing)
            .and_then(|v| v.as_double())
            && !GAPS.contains(&gap)
        {
            flag("spacing", format!("{gap:?} pt"))
        }
        if !matches!(row.kind, NodeKind::Vstack | NodeKind::Hstack) {
            continue;
        }
        let leading = row.kind == NodeKind::Vstack
            && text(screen, row.index, PropKey::Align).is_some_and(|a| a == "leading");
        let shown = children[i]
            .iter()
            .map(|c| &rows[*c])
            .filter(|r| r.visible && !r.is_empty() && r.kind != NodeKind::Spacer)
            .collect::<Vec<_>>();
        for pair in shown.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if a.overlaps(b) {
                issues.push(issue(b, "overlap", format!("Intersects {}", a.name())))
            }
            let (left, right) = (a.frame[0], b.frame[0]);
            if leading && (left - right).abs() > 1. {
                let detail = format!("Left edge {right:?} vs {left:?} of {}", a.name());
                issues.push(issue(b, "alignment", detail))
            }
        }
    }
    issues
}
