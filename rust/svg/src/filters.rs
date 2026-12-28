use std::collections::HashMap;
use std::rc::Rc;

use crate::attributes::{Attributes, Name};
use crate::build::Builder;
use crate::color::color;
use crate::geometry::{Rect, Transform, max, min};
use crate::gradients::box_fraction;
use crate::style::{Style, fraction};
use crate::vector::{Effect, MAX_SHADOWS, Node, Shadow};
use crate::walk::{Filtered, Task, Visit};
use crate::{Error, WORK_LIMIT, error, numbers, text};

#[derive(Clone)]
pub(crate) struct Filter {
    effect: Effect,
    chain: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    CutOut,
    Inner,
}

#[derive(Clone, Copy)]
struct Shade {
    kind: Kind,
    solid: bool,
    dx: f64,
    dy: f64,
    blur: f64,
    color: u32,
    shows_source: bool,
}

impl Default for Shade {
    fn default() -> Self {
        Self {
            kind: Kind::Plain,
            solid: false,
            dx: 0.0,
            dy: 0.0,
            blur: 0.0,
            color: 0x0000_00ff,
            shows_source: false,
        }
    }
}

impl Shade {
    fn is_base(&self) -> bool {
        self.kind == Kind::Plain
            && self.dx == 0.0
            && self.dy == 0.0
            && self.blur == 0.0
            && self.color & 0xff == 0xff
    }

    fn shadow(&self) -> Shadow {
        Shadow {
            dx: self.dx as f32,
            dy: self.dy as f32,
            blur: self.blur as f32,
            color: self.color,
            inner: self.kind == Kind::Inner,
            solid: self.solid,
            cut_out: self.kind == Kind::CutOut,
        }
    }
}

#[derive(Clone)]
enum Image {
    Flood(u32),
    Shade(Shade),
    Picture(Vec<Option<Shade>>, f64),
}

impl Image {
    fn source() -> Self {
        Self::Picture(vec![None], 0.0)
    }

    fn is_empty(&self) -> bool {
        match self {
            Self::Flood(color) => color & 0xff == 0,
            Self::Shade(shade) => shade.color & 0xff == 0,
            Self::Picture(layers, _) => layers.is_empty(),
        }
    }

    fn shape(&self) -> Option<Shade> {
        match self {
            Self::Shade(shade) => Some(*shade),
            Self::Picture(layers, blur) if matches!(layers.as_slice(), [None]) && *blur == 0.0 => {
                Some(Shade {
                    shows_source: true,
                    ..Shade::default()
                })
            }
            _ => None,
        }
    }

    fn layers(&self) -> Option<Vec<Option<Shade>>> {
        match self {
            Self::Shade(shade) => Some(vec![Some(*shade)]),
            Self::Picture(layers, blur) => (*blur == 0.0).then(|| layers.clone()),
            Self::Flood(color) => (color & 0xff == 0).then(Vec::new),
        }
    }

    fn over(self, below: Self) -> Option<Self> {
        if below.is_empty() {
            return Some(self);
        }
        if self.is_empty() {
            return Some(below);
        }
        let (top, mut bottom) = (self.layers()?, below.layers()?);
        if top.len() + bottom.len() > MAX_SHADOWS + 1 {
            return None;
        }
        bottom.extend(top);
        Some(Self::Picture(bottom, 0.0))
    }

    fn effect(&self) -> Option<Effect> {
        let mut out = Effect::default();
        let layers = match self {
            Self::Picture(layers, blur) => {
                out.blur = *blur as f32;
                layers.clone()
            }
            _ => self.layers()?,
        };
        let place = layers.iter().position(Option::is_none);
        if layers.iter().filter(|l| l.is_none()).count() > 1 || layers.len() > MAX_SHADOWS + 1 {
            return None;
        }
        for (index, layer) in layers.iter().enumerate() {
            let Some(layer) = layer else { continue };
            if layer.shows_source {
                return None;
            }
            let above = place.is_some_and(|p| index > p);
            let inner = layer.kind == Kind::Inner;
            if !(above == inner || (place.is_none() && !inner)) {
                return None;
            }
            out.shadows.push(layer.shadow());
        }
        out.draws_source = place.is_some();
        Some(out)
    }
}

pub(crate) fn linear_interpolation(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "srgb" => Some(false),
        "linearrgb" | "auto" | "initial" => Some(true),
        _ => None,
    }
}

fn attribute<'e>(attrs: &'e Attributes, name: &str) -> Option<&'e str> {
    attrs.named(name).map(text::trimmed_lines)
}

struct Reader<'e, 'a> {
    builder: &'e mut Builder<'a>,
    filter: Rc<Attributes<'a>>,
    results: HashMap<String, Image>,
    last: Image,
    blurs_in_linear: bool,
}

impl Reader<'_, '_> {
    fn input(&self, attrs: &Attributes, name: &str) -> Image {
        match attribute(attrs, name) {
            None => self.last.clone(),
            Some("SourceGraphic") => Image::source(),
            Some("SourceAlpha") => Image::Shade(Shade::default()),
            Some("BackgroundImage" | "BackgroundAlpha") => Image::Flood(0),
            Some(reference) => self.results.get(reference).unwrap_or(&self.last).clone(),
        }
    }

    fn is_linear(&self, step: &Attributes) -> bool {
        [step, &self.filter]
            .into_iter()
            .find_map(|attrs| {
                linear_interpolation(attribute(attrs, "color-interpolation-filters")?)
            })
            .unwrap_or(true)
    }

    fn current_color(&self, step: &Attributes) -> Option<u32> {
        for attrs in [step, &self.filter] {
            let Some(raw) = attribute(attrs, "color") else {
                continue;
            };
            if !raw.eq_ignore_ascii_case("currentcolor") && !raw.eq_ignore_ascii_case("inherit") {
                return color(raw, None);
            }
        }
        None
    }

    fn flood(&self, step: &Attributes) -> Option<u32> {
        let property = |name| {
            let raw = attribute(step, name)?;
            let value = if raw.eq_ignore_ascii_case("inherit") {
                attribute(&self.filter, name)?
            } else {
                raw
            };
            (!value.eq_ignore_ascii_case("initial")).then_some(value)
        };
        let found = color(
            property("flood-color").unwrap_or("black"),
            self.current_color(step),
        )?;
        let opacity = fraction(property("flood-opacity").unwrap_or("1")).unwrap_or(1.0);
        Some(found & 0xffff_ff00 | ((found & 0xff) as f32 * opacity).round() as u32)
    }

    fn deviation(step: &Attributes) -> Option<f64> {
        let values = numbers::list(attribute(step, "stdDeviation").unwrap_or("0"));
        let &first = values.first()?;
        (first >= 0.0
            && first.is_finite()
            && (first - values.get(1).copied().unwrap_or(first)).abs() <= first * 0.01)
            .then_some(first)
    }

    fn read(&mut self, filter: usize) -> Option<Image> {
        for index in 0..self.builder.tree[filter].children.len() {
            let node = self.builder.tree[filter].children[index];
            if !text::starts_with(&self.builder.tree[node].name, "fe") {
                continue;
            }
            if ["x", "y", "width", "height"]
                .iter()
                .any(|name| self.builder.tree[node].attrs.named(name).is_some())
            {
                return None;
            }
            let step = self.builder.filter_props(node);
            let image = self.image(node, &step)?;
            self.last = image.clone();
            if let Some(name) = attribute(&step, "result") {
                self.results.insert(name.to_string(), image);
            }
        }
        Some(self.last.clone())
    }

    fn image(&mut self, node: usize, step: &Attributes) -> Option<Image> {
        match self.builder.tree[node].name.as_ref() {
            "feFlood" => self.flood(step).map(Image::Flood),
            "feOffset" => {
                let (dx, dy) = (Self::number(step, "dx", 0.0), Self::number(step, "dy", 0.0));
                if dx == 0.0 && dy == 0.0 {
                    return Some(self.input(step, "in"));
                }
                let mut shade = self
                    .input(step, "in")
                    .shape()
                    .filter(|s| s.kind == Kind::Plain)?;
                (shade.dx, shade.dy) = (shade.dx + dx, shade.dy + dy);
                Some(Image::Shade(shade))
            }
            "feGaussianBlur" => {
                let deviation = Self::deviation(step)?;
                let image = self.input(step, "in");
                if deviation == 0.0 || image.is_empty() {
                    return Some(image);
                }
                match image {
                    Image::Shade(mut shade) => {
                        if shade.kind != Kind::Plain {
                            return None;
                        }
                        shade.blur = shade.blur.hypot(deviation);
                        Some(Image::Shade(shade))
                    }
                    Image::Picture(layers, blur) => {
                        self.blurs_in_linear = self.is_linear(step);
                        Some(Image::Picture(layers, blur.hypot(deviation)))
                    }
                    Image::Flood(_) => None,
                }
            }
            "feColorMatrix" => self.recolored(step),
            "feComposite" => self.composite(step),
            "feBlend" => {
                let normal = attribute(step, "mode")
                    .map(text::lowercased)
                    .is_none_or(|m| m == "normal");
                if !normal && !self.input(step, "in2").is_empty() {
                    return None;
                }
                self.input(step, "in").over(self.input(step, "in2"))
            }
            "feMerge" => {
                let mut out = Image::Flood(0);
                for index in 0..self.builder.tree[node].children.len() {
                    let child = self.builder.tree[node].children[index];
                    if self.builder.tree[child].name == "feMergeNode" {
                        let props = self.builder.filter_props(child);
                        out = self.input(&props, "in").over(out)?;
                    }
                }
                Some(out)
            }
            "feDropShadow" => {
                let found = self.flood(step)?;
                let deviation = Self::deviation(step)?;
                let mut shade = self.input(step, "in").shape().filter(Shade::is_base)?;
                (shade.dx, shade.dy) =
                    (Self::number(step, "dx", 2.0), Self::number(step, "dy", 2.0));
                shade.blur = if attribute(step, "stdDeviation").is_none() {
                    2.0
                } else {
                    deviation
                };
                (shade.color, shade.shows_source) = (found, false);
                self.input(step, "in").over(Image::Shade(shade))
            }
            _ => None,
        }
    }

    fn number(step: &Attributes, name: &str, fallback: f64) -> f64 {
        attribute(step, name)
            .and_then(text::double)
            .filter(|v| v.is_finite() && v.abs() < 1e5)
            .unwrap_or(fallback)
    }

    fn recolored(&self, step: &Attributes) -> Option<Image> {
        let values = numbers::list(attribute(step, "values").unwrap_or(""));
        let source = self.input(step, "in");
        if source.is_empty() {
            return Some(Image::Flood(0));
        }
        if attribute(step, "type").is_some_and(|t| t != "matrix") || values.len() != 20 {
            return None;
        }
        let mut shade = source.shape()?;
        let black = matches!(source, Image::Shade(_)) && shade.color & 0xffff_ff00 == 0;
        let rows = [0, 5, 10]
            .iter()
            .all(|&row| (0..3).all(|i| black || values[row + i] == 0.0) && values[row + 3] == 0.0);
        if !(rows
            && (15..18).all(|i| black || values[i] == 0.0)
            && values[19] == 0.0
            && values[18] >= 0.0)
        {
            return None;
        }
        let linear = self.is_linear(step);
        let channel = |index: usize| {
            let value = min(1.0, max(0.0, values[index])) as f32;
            if !linear {
                return value;
            }
            let power = 1.055 * value.powf(1.0 / 2.4);
            if value <= 0.003_130_8 {
                value * 12.92
            } else {
                power - 0.055
            }
        };
        let shades = [channel(4), channel(9), channel(14)];
        let mut strength = (shade.color & 0xff) as f32 / 255.0 * values[18] as f32;
        if strength > 1.001 {
            if !(strength >= 10.0 && shade.is_base()) {
                return None;
            }
            (shade.solid, strength) = (true, 1.0);
        }
        let byte = |v: f32| (v * 255.0).round() as u32;
        shade.shows_source = false;
        shade.color = byte(shades[0]) << 24
            | byte(shades[1]) << 16
            | byte(shades[2]) << 8
            | byte(min(1.0, strength));
        Some(Image::Shade(shade))
    }

    fn composite(&self, step: &Attributes) -> Option<Image> {
        let (top, below) = (self.input(step, "in"), self.input(step, "in2"));
        let factor = |name| Self::number(step, name, 0.0);
        match attribute(step, "operator")
            .map(text::lowercased)
            .as_deref()
            .unwrap_or("over")
        {
            "over" => top.over(below),
            "in" => {
                if let (Image::Flood(flood), Some(mut shade)) = (&top, below.shape()) {
                    let alpha = ((shade.color & 0xff) as f32 * (flood & 0xff) as f32 / 255.0)
                        .round() as u32;
                    (shade.color, shade.shows_source) = (flood & 0xffff_ff00 | alpha, false);
                    return Some(Image::Shade(shade));
                }
                (top.is_empty() || below.is_empty()).then_some(Image::Flood(0))
            }
            "out" => {
                let (mut first, second) = (top.shape()?, below.shape()?);
                if second.is_base() && first.kind == Kind::Plain && !first.is_base() {
                    (first.kind, first.solid) = (Kind::CutOut, first.solid || second.solid);
                    return Some(Image::Shade(first));
                }
                (first.is_base() && second.kind == Kind::Plain).then(|| inner(second, first))
            }
            "arithmetic" => {
                if !(factor("k1") == 0.0
                    && factor("k2") == -1.0
                    && factor("k3") == 1.0
                    && factor("k4") == 0.0)
                {
                    return None;
                }
                let (first, second) = (top.shape()?, below.shape()?);
                (first.kind == Kind::Plain && second.is_base()).then(|| inner(first, second))
            }
            _ => None,
        }
    }
}

fn inner(moved: Shade, base: Shade) -> Image {
    Image::Shade(Shade {
        kind: Kind::Inner,
        solid: base.solid,
        color: base.color,
        shows_source: moved.shows_source || base.shows_source,
        ..moved
    })
}

fn closing(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut at = open;
    for (length, cluster) in text::clusters(&text[open..]) {
        if cluster == "(" {
            depth += 1;
        }
        if cluster == ")" {
            depth -= 1;
        }
        if depth == 0 {
            return Some(at);
        }
        at += length;
    }
    None
}

impl<'a> Builder<'a> {
    fn filters(&mut self, raw: &str, current: Option<u32>) -> Option<Vec<Filter>> {
        let value = text::trimmed_lines(raw);
        if value.is_empty() || value.eq_ignore_ascii_case("none") {
            return Some(Vec::new());
        }
        let mut out = Vec::new();
        let mut rest = value;
        while let Some(open) = text::find_char(rest, '(') {
            let Some(close) = closing(rest, open) else {
                break;
            };
            let lower = text::lowercased(&rest[..open]);
            let name = text::trimmed_lines(&lower);
            let body = &rest[open + 1..close];
            let filter = if name == "url" {
                self.referenced_filter(&format!("url({body})"))
            } else {
                self.function(name, body, current)
            };
            out.push(filter?);
            rest = &rest[close + 1..];
        }
        text::trimmed_lines(rest).is_empty().then_some(out)
    }

    fn function(&self, name: &str, body: &str, current: Option<u32>) -> Option<Filter> {
        let mut effect = Effect::default();
        match name {
            "blur" => {
                let blur = if text::trimmed(body).is_empty() {
                    0.0
                } else {
                    self.length(body, 2)?
                };
                if blur.is_nan() || blur < 0.0 || text::contains_char(body, '%') {
                    return None;
                }
                effect.blur = blur as f32;
            }
            "drop-shadow" => {
                let mut lengths = Vec::new();
                let mut ink = None;
                let mut rest = text::trimmed(body);
                while !rest.is_empty() {
                    let mut depth = 0i64;
                    let mut end = 0;
                    for (length, cluster) in text::clusters(rest) {
                        depth += i64::from(cluster == "(") - i64::from(cluster == ")");
                        if depth == 0 && text::is_space_character(cluster) {
                            break;
                        }
                        end += length;
                    }
                    let part = &rest[..end];
                    match self
                        .length(part, 2)
                        .filter(|_| !text::contains_char(part, '%'))
                    {
                        Some(value) => lengths.push(value),
                        None => {
                            if ink.is_some() {
                                return None;
                            }
                            ink = Some(color(part, current)?);
                        }
                    }
                    let mut skipped = end;
                    for (length, cluster) in text::clusters(&rest[end..]) {
                        if !text::is_space_character(cluster) {
                            break;
                        }
                        skipped += length;
                    }
                    rest = &rest[skipped..];
                }
                if !((2..=3).contains(&lengths.len()) && (lengths.len() == 2 || lengths[2] >= 0.0))
                {
                    return None;
                }
                let color = ink.or(current).unwrap_or(0x0000_00ff);
                let blur = lengths.get(2).map_or(0.0, |&v| v as f32);
                effect.shadows = vec![Shadow {
                    dx: lengths[0] as f32,
                    dy: lengths[1] as f32,
                    blur,
                    color,
                    ..Shadow::default()
                }];
            }
            _ => return None,
        }
        Some(Filter {
            effect,
            chain: Vec::new(),
        })
    }

    fn referenced_filter(&mut self, raw: &str) -> Option<Filter> {
        let target = self.reference(Some(raw), "filter")?;
        if let Some(known) = self.read_filters.get(&target) {
            return known.clone();
        }
        let filter = self.read_filter(target);
        self.read_filters.insert(target, filter.clone());
        filter
    }

    fn filter_chain(&self, target: usize) -> Vec<usize> {
        let mut chain = vec![target];
        while chain.len() < 16 {
            let Some(&last) = chain.last() else { break };
            let attrs = &self.tree[last].attrs;
            let next = attrs
                .get(Name::Href)
                .or_else(|| attrs.get(Name::XlinkHref))
                .and_then(|href| self.ids.get(text::drop_first(href, 1)).copied());
            let Some(next) = next.filter(|&n| self.tree[n].name == "filter" && !chain.contains(&n))
            else {
                break;
            };
            chain.push(next);
        }
        chain
    }

    fn chained(&self, chain: &[usize], name: &str) -> Option<&str> {
        chain.iter().find_map(|&e| self.tree[e].attrs.named(name))
    }

    fn filter_props(&mut self, node: usize) -> Rc<Attributes<'a>> {
        let attrs = &self.tree[node].attrs;
        if attrs.get(Name::Style).is_none_or(str::is_empty) {
            attrs.clone()
        } else {
            self.props(node)
        }
    }

    fn read_filter(&mut self, target: usize) -> Option<Filter> {
        let chain = self.filter_chain(target);
        if self.chained(&chain, "primitiveUnits") == Some("objectBoundingBox") {
            return None;
        }
        let Some(&steps) = chain.iter().find(|&&e| !self.tree[e].children.is_empty()) else {
            return Some(Filter {
                effect: Effect {
                    draws_source: false,
                    ..Effect::default()
                },
                chain,
            });
        };
        let mut reader = Reader {
            filter: self.filter_props(steps),
            builder: self,
            results: HashMap::new(),
            last: Image::source(),
            blurs_in_linear: false,
        };
        let image = reader.read(steps)?;
        let mut effect = image.effect()?;
        effect.linear = reader.blurs_in_linear;
        Some(Filter { effect, chain })
    }

    pub fn usable_filters(&mut self, raw: &str, current: Option<u32>) -> Option<Vec<Filter>> {
        if text::trimmed_lines(raw).eq_ignore_ascii_case("none") {
            return None;
        }
        let Some(filters) = self.filters(raw, current) else {
            self.warn("filters other than blur and shadows are ignored");
            return None;
        };
        if filters.is_empty() {
            return None;
        }
        if !self.expands_paints {
            self.warn("filters need more than the limits allow and are ignored");
            return None;
        }
        self.has_expanded_paints = true;
        Some(filters)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_filtered(
        &mut self,
        e: usize,
        filters: Vec<Filter>,
        root: bool,
        style: &Style,
        place: Transform,
        opacity: f32,
        clips: &[i32],
    ) -> Result<(), Error> {
        let used: Vec<i32> = clips.iter().copied().filter(|&c| c >= 0).collect();
        let mut groups = Vec::new();
        let opened = self.open_filter_groups(&used, place, opacity, &mut groups);
        let start = self.c.nodes.len();
        self.work.push(Task::Filtered(Box::new(Filtered {
            filters,
            groups,
            start,
            place,
        })));
        opened?;
        self.filtered = Some(e);
        self.work.push(Task::Visit(Box::new(Visit {
            e,
            root,
            parent: Rc::new(style.clone()),
            pending: Transform::IDENTITY,
            extra: Transform::IDENTITY,
        })));
        Ok(())
    }

    fn open_filter_groups(
        &mut self,
        used: &[i32],
        place: Transform,
        opacity: f32,
        groups: &mut Vec<usize>,
    ) -> Result<(), Error> {
        for index in 0..used.len().max(1) {
            self.spend()?;
            let mut group = Node::group();
            if index == 0 {
                group.transform = self.add_transform(place);
                group.opacity = opacity;
            }
            if let Some(&clip) = used.get(index) {
                group.clip = clip;
            }
            groups.push(self.c.nodes.len());
            self.c.nodes.push(group);
        }
        Ok(())
    }

    pub fn apply_filter(
        &mut self,
        filter: &Filter,
        start: usize,
        place: Transform,
    ) -> Result<(), Error> {
        let effect = &filter.effect;
        if !effect.draws_source && effect.shadows.is_empty() {
            self.c.nodes.truncate(start);
            return Ok(());
        }
        self.steps += self.c.nodes[start..]
            .iter()
            .fold(1, |total, n| total + 1 + n.verb_count as usize);
        if self.steps > WORK_LIMIT {
            return error(format!(
                "more than {WORK_LIMIT} steps to measure what the filters change"
            ));
        }
        let (outline, painted) = self.content_box(start)?;
        let mut region = None;
        if !filter.chain.is_empty() {
            let Some(found) = self.filter_region(&filter.chain, outline) else {
                self.c.nodes.truncate(start);
                return Ok(());
            };
            region = Some(found);
        }
        let has_effect = effect.blur > 0.0 || !effect.shadows.is_empty();
        let mut clip = -1;
        if let Some(region) = region.filter(|r| has_effect && !r.contains(painted)) {
            clip = self.rectangle_clip(region, -1)?;
            self.insert_group(
                start,
                Node {
                    clip,
                    ..Node::group()
                },
            )?;
        }
        if has_effect {
            let index = self
                .c
                .effects
                .iter()
                .position(|known| known == effect)
                .unwrap_or(self.c.effects.len());
            if index == self.c.effects.len() {
                self.c.effects.push(effect.clone());
            }
            self.insert_group(
                start,
                Node {
                    effect: index as i32,
                    ..Node::group()
                },
            )?;
        }
        let farthest = effect
            .shadows
            .iter()
            .map(|s| {
                if s.inner {
                    0.0
                } else {
                    max(s.dx.abs(), s.dy.abs()) + 2.0 * s.blur
                }
            })
            .reduce(max)
            .unwrap_or(0.0);
        let reach = f64::from(max(effect.blur, farthest)) + f64::from(effect.blur);
        let reached = painted.inset(-reach, -reach);
        if has_effect {
            self.warn_about_large_area(effect, reached, region, place);
        }
        let Some(region) = region else { return Ok(()) };
        if region.contains(reached) {
            return Ok(());
        }
        let clip = if clip >= 0 {
            clip
        } else {
            self.rectangle_clip(region, -1)?
        };
        self.insert_group(
            start,
            Node {
                clip,
                ..Node::group()
            },
        )
    }

    fn warn_about_large_area(
        &mut self,
        effect: &Effect,
        painted: Rect,
        region: Option<Rect>,
        place: Transform,
    ) {
        let area = region.map_or(painted, |r| painted.intersection(r));
        if area.is_null() {
            return;
        }
        let size = f64::from(self.c.width * self.c.height);
        let view = f64::from(self.c.view_box[2] * self.c.view_box[3]);
        let fit = if size > 0.0 && view > 0.0 {
            size / view
        } else {
            1.0
        };
        let pixels = area.width() * area.height() * place.determinant().abs() * fit;
        let largest = effect.largest_area();
        if pixels > largest as f64 {
            self.warn(format!("an effect on more than {largest} pixels at the size of the drawing is drawn without the effect"));
        }
    }

    fn insert_group(&mut self, start: usize, group: Node) -> Result<(), Error> {
        self.spend()?;
        self.wrap(start, group);
        Ok(())
    }

    fn filter_region(&self, chain: &[usize], b: Rect) -> Option<Rect> {
        let boxed = self.chained(chain, "filterUnits") != Some("userSpaceOnUse");
        let side = |name: &str, fallback: &str, axis: usize, whole: f64| {
            let raw = self.chained(chain, name).unwrap_or(fallback);
            if boxed {
                box_fraction(raw).map(|v| v * whole)
            } else {
                self.length(raw, axis)
            }
        };
        let x = side("x", "-10%", 0, b.width())?;
        let y = side("y", "-10%", 1, b.height())?;
        let width = side("width", "120%", 0, b.width())?;
        let height = side("height", "120%", 1, b.height())?;
        (width > 0.0 && height > 0.0).then(|| {
            Rect::new(
                x + if boxed { b.min_x() } else { 0.0 },
                y + if boxed { b.min_y() } else { 0.0 },
                width,
                height,
            )
        })
    }
}
