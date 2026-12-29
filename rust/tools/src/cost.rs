use crate::docs::quote;
use loom_compiler::{Document, Instr, NodeKind, PropKey, PropValue, SourceSite};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub file: String,
    pub line: u32,
    pub column: u32,
}

impl Site {
    pub fn new(site: &SourceSite, file: &Path) -> Self {
        let path = site.file.as_deref().map_or(file, Path::new);
        let relative = file.parent().and_then(|dir| path.strip_prefix(dir).ok());
        Self {
            file: relative.unwrap_or(path).to_string_lossy().into_owned(),
            line: site.line,
            column: site.column,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contributor {
    pub site: Site,
    pub kind: &'static str,
    pub metric: &'static str,
    pub value: usize,
    pub row: usize,
    pub frame: usize,
    pub reason: &'static str,
}

impl Contributor {
    fn key(&self) -> (std::cmp::Reverse<usize>, &str, u32, u32, &str, &str) {
        (
            std::cmp::Reverse(self.value),
            &self.site.file,
            self.site.line,
            self.site.column,
            self.metric,
            self.kind,
        )
    }

    pub fn text(&self) -> String {
        let mut place = format!("{}:{}", self.site.file, self.site.line);
        if self.site.column > 0 {
            place.push_str(&format!(":{}", self.site.column))
        }
        format!(
            "{place} — {} {}={}; rowMultiplier={}; frameMultiplier={}; reason={}",
            self.kind, self.metric, self.value, self.row, self.frame, self.reason
        )
    }

    fn json(&self) -> String {
        format!(
            "{{\"column\":{},\"file\":{},\"frameMultiplier\":{},\"kind\":{},\"line\":{},\"metric\":{},\"reason\":{},\"rowMultiplier\":{},\"value\":{}}}",
            self.site.column,
            quote(&self.site.file),
            self.frame,
            quote(self.kind),
            self.site.line,
            quote(self.metric),
            quote(self.reason),
            self.row,
            self.value
        )
    }
}

#[derive(Default, Debug)]
pub struct Cost {
    pub views: usize,
    pub layers: usize,
    pub blurs: usize,
    pub row: usize,
    pub frame: usize,
    pub top: Vec<Contributor>,
}

impl Cost {
    pub fn text(&self, file: &str) -> String {
        format!(
            "Cost {file}: views={}, layers={}, blurs={}, workPerRow={}, workPerFrame={}",
            self.views, self.layers, self.blurs, self.row, self.frame
        )
    }

    pub fn json(&self, with_top: bool) -> String {
        let top = if with_top {
            format!(
                ",\"top\":[{}]",
                self.top
                    .iter()
                    .map(Contributor::json)
                    .collect::<Vec<_>>()
                    .join(",")
            )
        } else {
            String::new()
        };
        format!(
            "{{\"blurs\":{},\"layers\":{}{top},\"views\":{},\"workPerFrame\":{},\"workPerRow\":{}}}",
            self.blurs, self.layers, self.views, self.frame, self.row
        )
    }

    pub fn estimate(doc: &Document, site: impl Fn(usize) -> Option<Site>) -> Self {
        let mut cost = Self::default();
        let frames: Vec<_> = doc
            .exprs
            .iter()
            .map(|e| e.code.iter().any(|op| matches!(op, Instr::Frame(_))))
            .collect();
        let mut seen = vec![false; doc.nodes.len()];
        let mut pending = Vec::new();
        for root in std::iter::once(doc.root).chain((0..doc.nodes.len()).map(|n| n as i32)) {
            pending.push((root, 0usize, 0usize));
            while let Some((index, row, frame)) = pending.pop() {
                let Some(visited) = seen.get_mut(index as usize) else {
                    continue;
                };
                if std::mem::replace(visited, true) {
                    continue;
                }
                let node = &doc.nodes[index as usize];
                let row = row
                    + usize::from(matches!(
                        node.kind,
                        NodeKind::List | NodeKind::Grid | NodeKind::Hlist | NodeKind::ForEach
                    ));
                let mut effects = 0;
                let mut blurs = 0;
                let mut expressions = 0;
                let mut animated = node.kind.is_scroll()
                    || matches!(node.kind, NodeKind::FireTimer | NodeKind::InfiniteProgress);
                for prop in &node.props {
                    match prop.key {
                        PropKey::Shadow
                        | PropKey::ShadowStyle
                        | PropKey::Blur
                        | PropKey::Backdrop
                        | PropKey::Shader
                        | PropKey::GlassGroup
                        | PropKey::GlassWave => {
                            effects += 1;
                            blurs += 1;
                        }
                        PropKey::Opacity
                        | PropKey::Clip
                        | PropKey::Mask
                        | PropKey::MaskContent
                        | PropKey::Transform
                        | PropKey::Rotation3D
                        | PropKey::Blend
                        | PropKey::Gradient
                        | PropKey::Rasterize
                        | PropKey::ContentTransition
                        | PropKey::CornerRadius
                        | PropKey::BorderWidth
                        | PropKey::BorderColor => effects += 1,
                        PropKey::Animation
                        | PropKey::Keyframes
                        | PropKey::TimeOffset
                        | PropKey::BeginTime
                        | PropKey::Scrub
                        | PropKey::OnScroll
                        | PropKey::ColorAnimation
                        | PropKey::Physics
                        | PropKey::OnDrag
                        | PropKey::OnMove
                        | PropKey::OnMagnify
                        | PropKey::OnRotate => animated = true,
                        _ => {}
                    }
                    if let PropValue::Expr(id) | PropValue::Binding(id) | PropValue::Action(id) =
                        prop.value
                    {
                        expressions += 1;
                        animated |= frames.get(id as usize).copied().unwrap_or(false);
                    }
                }
                let materialized = !node.kind.is_transparent();
                let surface = matches!(
                    node.kind,
                    NodeKind::Image
                        | NodeKind::Media
                        | NodeKind::Svg
                        | NodeKind::Scene3D
                        | NodeKind::Particles
                        | NodeKind::Chart
                        | NodeKind::ChartPreview
                        | NodeKind::GlassWave
                );
                let layers = if materialized && (effects > 0 || surface) {
                    effects.max(1)
                } else {
                    0
                };
                let row_cost = row * (usize::from(materialized) + effects + expressions);
                let next_frame = frame + usize::from(animated);
                let frame_cost = if animated {
                    (expressions + effects + 1) * next_frame
                } else {
                    0
                };
                cost.views += usize::from(materialized);
                cost.layers += layers;
                cost.blurs += blurs;
                cost.row += row_cost;
                cost.frame += frame_cost;
                for (metric, value, frame, reason) in [
                    (
                        "layers",
                        layers,
                        frame,
                        if effects > 0 {
                            "renderer-affecting modifier"
                        } else {
                            "materialized renderer surface"
                        },
                    ),
                    (
                        "blurs",
                        blurs,
                        frame,
                        "blur, backdrop, glass, shadow, or shader work",
                    ),
                    ("workPerRow", row_cost, frame, "repeated row body work"),
                    (
                        "workPerFrame",
                        frame_cost,
                        next_frame,
                        "frame-driven or animated work",
                    ),
                ] {
                    if value == 0 || (cost.top.len() == 12 && value < cost.top[11].value) {
                        continue;
                    }
                    let item = Contributor {
                        site: site(index as usize).unwrap_or_else(|| Site {
                            file: doc.title.to_string(),
                            line: 0,
                            column: 0,
                        }),
                        kind: node.kind.name(),
                        metric,
                        value,
                        row: row.max(1),
                        frame: frame.max(1),
                        reason,
                    };
                    let pos = cost
                        .top
                        .partition_point(|before| before.key() <= item.key());
                    if pos < 12 {
                        cost.top.insert(pos, item);
                        cost.top.truncate(12);
                    }
                }
                pending.extend(
                    node.children
                        .iter()
                        .rev()
                        .map(|&child| (child, row, next_frame)),
                );
            }
        }
        cost
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_compiler::{Expr, Node, Prop, Record, Value};

    fn document(nodes: Vec<Node>) -> Document {
        Document {
            title: "".into(),
            state: vec![],
            exprs: vec![Expr::new(vec![Instr::Push(Value::Int(1))])],
            actions: vec![],
            nodes,
            root: 0,
            functions: vec![],
            handlers: vec![],
            sources: Box::default(),
            meta: Record::empty(),
            extra: None,
        }
    }

    fn text(props: Vec<Prop>) -> Node {
        Node::new(NodeKind::Text, props, vec![])
    }

    fn blur(value: i64) -> Prop {
        Prop::new(PropKey::Blur, PropValue::Constant(Value::Int(value)))
    }

    #[test]
    fn layers_effects_rows_and_frames() {
        let doc = document(vec![
            Node::new(NodeKind::Vstack, vec![], vec![1]),
            Node::new(NodeKind::List, vec![], vec![2]),
            text(vec![
                blur(2),
                Prop::new(PropKey::Animation, PropValue::Expr(0)),
            ]),
        ]);
        let cost = Cost::estimate(&doc, |_| None);
        assert_eq!(cost.views, 3);
        assert!(cost.layers >= 1);
        assert_eq!(cost.blurs, 1);
        assert!(cost.row > 0 && cost.frame > 0);
        assert!(!cost.top.is_empty());
        assert!(cost.top.iter().all(|c| c.value > 0));
        assert!(cost.top.iter().any(|c| c.row > 1) || cost.row > 0);
    }

    #[test]
    fn one_shot_events_are_not_frame_work() {
        for key in [
            PropKey::OnAppear,
            PropKey::OnDisappear,
            PropKey::OnChange,
            PropKey::OnPress,
        ] {
            let doc = document(vec![text(vec![Prop::new(key, PropValue::Action(0))])]);
            assert_eq!(Cost::estimate(&doc, |_| None).frame, 0, "{key:?}");
        }
    }

    #[test]
    fn opacity_does_not_contribute_a_zero_blur() {
        let prop = Prop::new(PropKey::Opacity, PropValue::Constant(Value::Double(0.5)));
        let cost = Cost::estimate(&document(vec![text(vec![prop])]), |_| None);
        assert_eq!(cost.blurs, 0);
        assert!(!cost.top.iter().any(|c| c.metric == "blurs"));
    }

    #[test]
    fn top_is_bounded_and_numerically_ordered() {
        let mut nodes = vec![Node::new(NodeKind::Vstack, vec![], (1..=30).collect())];
        nodes.extend((1..=30).map(|_| text(vec![blur(1)])));
        let cost = Cost::estimate(&document(nodes), |i| {
            Some(Site {
                file: "screen.loom".into(),
                line: i as u32,
                column: 1,
            })
        });
        assert_eq!(cost.top.len(), 12);
        assert!(cost.top.iter().map(|item| item.site.line).is_sorted());
        assert!(
            cost.top
                .windows(2)
                .all(|pair| pair[0].value >= pair[1].value)
        );
    }
}
