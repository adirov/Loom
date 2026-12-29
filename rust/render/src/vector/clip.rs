use super::{
    Affine, Error, Frame, VectorPaint, VectorPicture, affine, coordinate_count, path_bounds, union_frame,
};

pub(super) enum Plan {
    Empty,
    Rect(Frame),
    Mask {
        placement: Affine,
        outlines: std::ops::Range<usize>,
        bounds: Frame,
    },
    Cut {
        outline: usize,
        placement: Affine,
        fill: usize,
        opacity: f64,
    },
}

pub(super) struct Clips<'a> {
    source: &'a VectorPicture<'a>,
    points: &'a [f32],
    remaining: usize,
}

impl<'a> Clips<'a> {
    pub fn new(source: &'a VectorPicture<'a>, points: &'a [f32]) -> Self {
        Self {
            source,
            points,
            remaining: 1 << 20,
        }
    }
    fn path(&mut self, index: usize, outline: bool) -> Result<(&'a [u8], &'a [f32]), Error> {
        let node = if outline {
            self.source.clip_nodes[index]
        } else {
            self.source.nodes[index]
        };
        let start = node.verb_start as usize;
        let count = node.verb_count as usize;
        self.remaining = self.remaining.checked_sub(count + 1).ok_or(Error::Limit)?;
        let verbs = self
            .source
            .verbs
            .get(start..start + count)
            .ok_or(Error::Index)?;
        let start = node.point_start as usize;
        let points = self
            .points
            .get(start..start + coordinate_count(verbs)?)
            .ok_or(Error::Index)?;
        Ok((verbs, points))
    }
    fn object(&mut self, index: usize, t: Affine, depth: usize) -> Result<Option<Frame>, Error> {
        if depth > crate::list::MAX_GROUP_DEPTH {
            return Err(Error::Limit);
        }
        let node = self.source.nodes[index];
        if !node.is_group {
            let (v, p) = self.path(index, false)?;
            return path_bounds(v, p, t, false);
        }
        self.remaining = self.remaining.checked_sub(1).ok_or(Error::Limit)?;
        let mut child = index + 1;
        let mut bounds = None;
        while child < node.end as usize {
            let next = self.source.nodes[child];
            let local = affine(self.source, next.transform).then(t);
            bounds = union_frame(bounds, self.object(child, local, depth + 1)?);
            child = (child + 1).max(next.end as usize);
        }
        Ok(bounds)
    }
    fn covers(
        &mut self,
        index: usize,
        outline: bool,
        t: Affine,
        area: Frame,
    ) -> Result<bool, Error> {
        if t.b != 0. || t.c != 0. {
            return Ok(false);
        }
        let (v, p) = self.path(index, outline)?;
        if v != [0, 1, 1, 1, 4] {
            return Ok(false);
        }
        let h = p[1] == p[3] && p[5] == p[7] && p[0] == p[6] && p[2] == p[4];
        let v_axis = p[0] == p[2] && p[4] == p[6] && p[1] == p[7] && p[3] == p[5];
        if !h && !v_axis {
            return Ok(false);
        }
        let Some(frame) = path_bounds(v, p, Affine::IDENTITY, true)? else {
            return Ok(false);
        };
        let outer = t.bounds(frame);
        Ok(outer.x - 0.01 <= area.x
            && outer.y - 0.01 <= area.y
            && outer.x + outer.width + 0.01 >= area.x + area.width
            && outer.y + outer.height + 0.01 >= area.y + area.height)
    }
    fn placement(&mut self, index: usize, target: Affine) -> Result<Option<Affine>, Error> {
        let clip = self.source.clips[self.source.nodes[index].clip as usize];
        if clip.start == clip.end {
            return Ok(None);
        }
        let mut placement = affine(self.source, clip.transform);
        if !clip.is_user_space {
            let Some(frame) = self.object(index, Affine::IDENTITY, 0)? else {
                return Ok(None);
            };
            if frame.width <= 0. || frame.height <= 0. {
                return Ok(None);
            }
            placement = placement.then(Affine {
                a: frame.width,
                d: frame.height,
                tx: frame.x,
                ty: frame.y,
                ..Affine::IDENTITY
            });
        }
        Ok(Some(placement.then(target)))
    }

    fn contains(&mut self, index: usize, placement: Affine, area: Frame) -> Result<bool, Error> {
        let clip = self.source.clips[self.source.nodes[index].clip as usize];
        for i in clip.start as usize..clip.end as usize {
            let at = affine(self.source, self.source.clip_nodes[i].transform).then(placement);
            if self.covers(i, true, at, area)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn covering_fill(
        &mut self,
        mut index: usize,
        mut at: Affine,
        area: Frame,
    ) -> Result<Option<(usize, f64)>, Error> {
        let mut node = self.source.nodes[index];
        let mut opacity = 1.;
        while node.is_group {
            if node.effect >= 0 { return Ok(None); }
            let mut child = None;
            let mut next = index + 1;
            while next < node.end as usize {
                self.remaining = self.remaining.checked_sub(1).ok_or(Error::Limit)?;
                let item = self.source.nodes[next];
                let empty = item.is_group && item.effect < 0 && item.end as usize == next + 1;
                let clipped = self.source.clips.get(item.clip as usize).is_some_and(|clip| clip.start == clip.end);
                if !empty && !clipped && child.replace(next).is_some() { return Ok(None); }
                next = item.end as usize;
            }
            let Some(only) = child else { return Ok(None) };
            index = only;
            opacity *= f64::from(node.opacity);
            node = self.source.nodes[index];
            at = affine(self.source, node.transform).then(at);
            if node.clip >= 0 {
                let Some(place) = self.placement(index, at)? else {
                    return Ok(None);
                };
                if !self.contains(index, place, area)? {
                    return Ok(None);
                }
            }
        }
        Ok((node.stroke == VectorPaint::None
            && node.fill != VectorPaint::None
            && self.covers(index, false, at, area)?)
            .then_some((index, opacity)))
    }

    pub fn plan(&mut self, index: usize, target: Affine, tinted: bool) -> Result<Plan, Error> {
        let Some(placement) = self.placement(index, target)? else {
            return Ok(Plan::Empty);
        };
        let clip = self.source.clips[self.source.nodes[index].clip as usize];
        let indices = clip.start as usize..clip.end as usize;
        let mut area = None;
        for i in indices.clone() {
            let at = affine(self.source, self.source.clip_nodes[i].transform).then(placement);
            let (verbs, points) = self.path(i, true)?;
            let frame = if clip.is_user_space {
                path_bounds(verbs, points, Affine::IDENTITY, true)?.map(|f| at.bounds(f))
            } else {
                path_bounds(verbs, points, at, false)?
            };
            area = union_frame(area, frame);
        }
        let Some(area) = area else {
            return Ok(Plan::Empty);
        };
        if area.width <= 0. || area.height <= 0. {
            return Ok(Plan::Empty);
        }
        let mask = Plan::Mask { placement, outlines: indices.clone(), bounds: area };
        let outline = indices.start;
        if indices.len() == 1
            && self.source.clip_nodes[outline].verb_count > 5
            && let Some((fill, opacity)) = self.covering_fill(index, target, area)?
        {
            if let VectorPaint::Gradient(g) = self.source.nodes[fill].fill
                && (!tinted
                    || self.source.gradients[g as usize]
                        .stops
                        .iter()
                        .any(|&(_, color)| color & 255 < 255))
            {
                return Ok(mask);
            }
            let placement =
                affine(self.source, self.source.clip_nodes[outline].transform).then(placement);
            return Ok(Plan::Cut {
                outline,
                placement,
                fill,
                opacity,
            });
        }
        if self.contains(index, placement, area)? {
            return Ok(Plan::Rect(area));
        }
        Ok(mask)
    }
}
