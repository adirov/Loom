use crate::attributes::Name;
use crate::build::Builder;
use crate::geometry::Transform;
use crate::shapes::is_shape;
use crate::style::{Style, keyword};
use crate::vector::{Clip, Node, Paint};
use crate::{Error, error, text};

fn is_url(raw: &str) -> bool {
    text::lowercased(raw).contains("url(")
}

fn url_reference(raw: &str) -> Option<&str> {
    let raw = text::trimmed(raw);
    if !text::starts_with(&text::lowercased(raw), "url(") {
        return None;
    }
    let inner = text::trimmed(raw.get(text::offset(raw, 4)..)?);
    if let Some((_, quote @ ("\"" | "'"))) = text::clusters(inner).next() {
        let q = quote.as_bytes()[0];
        let bytes = inner.as_bytes();
        let mut at = 1;
        while at < bytes.len() {
            let b = bytes[at];
            if b == b'\\' && at + 1 < bytes.len() {
                at += 2;
                continue;
            }
            if b == q {
                let rest = text::trimmed(&inner[at + 1..]);
                return text::starts_with(rest, ")").then_some(&inner[1..at]);
            }
            at += 1;
        }
        return None;
    }
    let close = text::find_char(inner, ')')?;
    Some(text::trimmed(inner.get(..close).unwrap_or("")))
}

impl<'a> Builder<'a> {
    pub fn reference(&mut self, raw: Option<&str>, kind: &str) -> Option<usize> {
        let reference = url_reference(raw?)?;
        if !text::starts_with(reference, "#") {
            self.warn("external references are ignored");
            return None;
        }
        let found = self
            .ids
            .get(text::drop_first(reference, 1))
            .copied()
            .filter(|&target| self.tree[target].name == kind);
        if found.is_none() && kind == "marker" {
            self.warn("missing marker reference");
        }
        found
    }

    pub fn clip_reference(&mut self, raw: Option<&str>) -> Result<i32, Error> {
        if let Some(shape) = raw.map(keyword)
            && !text::starts_with(&shape, "url(")
            && (text::contains_char(&shape, '(') || text::ends_with(&shape, "-box"))
        {
            self.warn(format!(
                "clip-path takes only url(#id); {} is ignored",
                text::prefix(&shape, 32)
            ));
        }
        let Some(target) = self.reference(raw, "clipPath") else {
            return Ok(-1);
        };
        let user_space =
            self.tree[target].attrs.get(Name::ClipPathUnits) != Some("objectBoundingBox");
        let key = self.paint_key(target, user_space);
        if let Some(&index) = self.clip_index.get(&key) {
            return Ok(index);
        }
        if self.expanding.contains(&target) {
            self.warn("a clip-path cycle is ignored");
            return Ok(-1);
        }
        if self.clip_depth >= self.limits.max_use_depth {
            return error(format!(
                "clip paths nested deeper than {}",
                self.limits.max_use_depth
            ));
        }
        self.expanding.insert(target);
        self.clip_depth += 1;
        let siblings = std::mem::take(&mut self.inner_clips);
        let index = self.new_clip(target, user_space);
        self.clip_depth -= 1;
        self.expanding.remove(&target);
        self.inner_clips = siblings;
        let (index, around) = index?;
        self.clip_index.insert(key, index);
        self.outer_clips.insert(index, around);
        Ok(index)
    }

    fn new_clip(&mut self, target: usize, user_space: bool) -> Result<(i32, Vec<i32>), Error> {
        let attrs = self.tree[target].attrs.clone();
        let own = self.transform(&attrs);
        let p = self.props(target);
        let mut around = self.clips(p.get(Name::ClipPath), own, true, Vec::new())?;
        let mut k = Clip {
            user_space,
            ..Clip::default()
        };
        k.transform = self.add_transform(own);
        k.start = self.c.clip_nodes.len() as i32;
        let base = self.inherited_style(target);
        let outer = self.viewport;
        if !user_space {
            self.viewport = (1.0, 1.0);
        }
        let children = self.tree[target].children.clone();
        let result = self
            .clip_shapes(&children, &base, Transform::IDENTITY, 0)
            .and_then(|()| {
                k.end = self.c.clip_nodes.len() as i32;
                if k.end - k.start == 1 {
                    let inner = std::mem::take(&mut self.inner_clips);
                    for (reference, transform) in &inner {
                        around = self.clips(
                            Some(reference),
                            transform.then(own),
                            user_space,
                            std::mem::take(&mut around),
                        )?;
                    }
                } else if !self.inner_clips.is_empty() {
                    self.warn("clip-path on one of several shapes in a clipPath is ignored");
                }
                self.add_clip(k)
            });
        self.viewport = outer;
        Ok((result?, around))
    }

    pub fn add_clip(&mut self, clip: Clip) -> Result<i32, Error> {
        if self.c.clips.len() >= self.limits.max_clips {
            return error(format!("more than {} clip paths", self.limits.max_clips));
        }
        self.c.clips.push(clip);
        Ok(self.c.clips.len() as i32 - 1)
    }

    fn clips(
        &mut self,
        reference: Option<&str>,
        moved: Transform,
        user_space: bool,
        mut list: Vec<i32>,
    ) -> Result<Vec<i32>, Error> {
        let index = self.clip_reference(reference)?;
        if index < 0 {
            return Ok(list);
        }
        let first = list.len();
        let outer = self.outer_clips.get(&index).map_or(&[][..], |o| o);
        if first + outer.len() >= self.limits.max_clips {
            return error(format!("more than {} clip paths", self.limits.max_clips));
        }
        list.extend_from_slice(outer);
        list.push(index);
        for slot in &mut list[first..] {
            let mut clip = self.c.clips[*slot as usize];
            if clip.user_space && (!moved.is_identity() || !user_space) {
                clip.user_space = user_space;
                clip.transform = self.add_transform(self.c.transform(clip.transform).then(moved));
                *slot = self.add_clip(clip)?;
            }
        }
        Ok(list)
    }

    fn clip_shapes(
        &mut self,
        list: &[usize],
        style: &Style,
        pending: Transform,
        depth: usize,
    ) -> Result<(), Error> {
        if depth >= 8 {
            return Ok(());
        }
        let saved = self.font_size;
        let result = list
            .iter()
            .try_for_each(|&e| self.clip_shape(e, style, pending, depth));
        self.font_size = saved;
        result
    }

    fn clip_shape(
        &mut self,
        e: usize,
        style: &Style,
        pending: Transform,
        depth: usize,
    ) -> Result<(), Error> {
        self.spend_visit(1)?;
        if !self.tree[e].is_for_english() {
            return Ok(());
        }
        let p = self.props(e);
        if self.reference(p.get(Name::Mask), "mask").is_some() {
            self.warn("a mask inside a clipPath is ignored");
        }
        if p.get(Name::Display)
            .is_some_and(|v| text::trimmed(v).eq_ignore_ascii_case("none"))
        {
            return Ok(());
        }
        let s = self.inherit(style, &p, false);
        self.font_size = s.font_size;
        let t = self.transform(&p).then(pending);
        let name = self.tree[e].name.clone();
        match name.as_ref() {
            name if is_shape(name) => {
                if !s.visible {
                    return Ok(());
                }
                let (verb_start, point_start) = (self.c.verbs.len(), self.c.points.len());
                self.shape(e, &p, false);
                if self.c.verbs.len() <= verb_start {
                    return Ok(());
                }
                self.spend()?;
                let n = Node {
                    end: self.c.clip_nodes.len() as i32 + 1,
                    transform: self.add_transform(t),
                    verb_start: verb_start as i32,
                    verb_count: (self.c.verbs.len() - verb_start) as i32,
                    point_start: point_start as i32,
                    even_odd: s.clip_even_odd,
                    stroke: Paint::None,
                    ..Node::default()
                };
                self.c.clip_nodes.push(n);
                if let Some(reference) = p.text(Name::ClipPath).filter(|r| is_url(r)) {
                    self.inner_clips.push((reference.clone(), t));
                }
            }
            "use" => {
                let attrs = self.tree[e].attrs.clone();
                let Some(href) = attrs
                    .get(Name::Href)
                    .or_else(|| attrs.get(Name::XlinkHref))
                    .filter(|h| text::starts_with(h, "#"))
                else {
                    return Ok(());
                };
                let Some(&target) = self.ids.get(text::drop_first(href, 1)) else {
                    return Ok(());
                };
                if self.expanding.contains(&target) {
                    self.warn("a <use> cycle is ignored");
                    return Ok(());
                }
                if self.use_depth >= self.limits.max_use_depth {
                    return error(format!(
                        "<use> nested deeper than {}",
                        self.limits.max_use_depth
                    ));
                }
                self.expanding.insert(target);
                self.use_depth += 1;
                let placed = self.use_placement(&p).then(t);
                if let Some(reference) = p.text(Name::ClipPath).filter(|r| is_url(r)) {
                    self.inner_clips.push((reference.clone(), placed));
                }
                let result = self.clip_shapes(&[target], &s, placed, depth + 1);
                self.expanding.remove(&target);
                self.use_depth -= 1;
                result?;
            }
            "g" => {
                self.warn("a <g> in a clipPath is drawn here, but browsers leave it out");
                let children = self.tree[e].children.clone();
                self.clip_shapes(&children, &s, t, depth + 1)?;
            }
            "text" => self.warn("text is not supported; convert it to paths"),
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{Limits, compile};

    fn clip_width(clip_path: &str) -> Option<f32> {
        let svg = format!(
            concat!(
                r#"<svg viewBox="0 0 10 10"><defs>"#,
                r#"<clipPath id="clip"><rect width="2" height="2"/></clipPath>"#,
                r#"<clipPath id="clip1"><rect width="5" height="5"/></clipPath>"#,
                r#"<clipPath id="clip)1"><rect width="7" height="7"/></clipPath>"#,
                r#"</defs><rect width="10" height="10" clip-path={}/></svg>"#
            ),
            clip_path
        );
        let vector = compile(&svg, &Limits::APP).unwrap().vector;
        let node = vector.nodes.iter().find(|n| !n.group).unwrap();
        if node.clip < 0 {
            return None;
        }
        let clip = &vector.clips[node.clip as usize];
        let clip_node = &vector.clip_nodes[clip.start as usize];
        let mut max_x = 0.0f32;
        vector.steps(clip_node, |_, points| {
            for pair in points.chunks_exact(2) {
                max_x = max_x.max(pair[0]);
            }
        });
        Some(max_x)
    }

    #[test]
    fn unclosed_and_mismatched_quotes_in_clip_url_are_rejected() {
        assert_eq!(clip_width(r##"'url("#clip1)'"##), None);
        assert_eq!(clip_width(r##"'url("#clip1&apos;)'"##), None);
        assert_eq!(clip_width(r##""url('#clip1&quot;)""##), None);
        assert_eq!(clip_width(r##""url('#clip1)""##), None);
        assert_eq!(clip_width(r##"'url("#clip1" extra)'"##), None);
        assert_eq!(clip_width(r##"'url(")'"##), None);
        assert_eq!(clip_width(r##"'url("#clip1"'"##), None);
        assert_eq!(clip_width(r##"'url("#clip1\")'"##), None);
        assert_eq!(clip_width(r##"'url("")'"##), None);
    }

    #[test]
    fn valid_quoted_clip_urls_resolve_including_parenthesis() {
        assert_eq!(clip_width(r##"'url("#clip1")'"##), Some(5.0));
        assert_eq!(clip_width(r##""url('#clip1')""##), Some(5.0));
        assert_eq!(clip_width(r##"'url(  "#clip1"  )'"##), Some(5.0));
        assert_eq!(clip_width(r##""url(#clip1)""##), Some(5.0));
        assert_eq!(clip_width(r##"'url("#clip)1")'"##), Some(7.0));
        assert_eq!(clip_width(r##""url('#clip)1')""##), Some(7.0));
    }
}
