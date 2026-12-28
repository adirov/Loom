use super::{VectorPaint, VectorPicture, VectorStroke, affine, path_bounds};
use crate::{Frame, geometry::Affine, list::Error, path::coordinate_count};
use loom_runtime::display::Join;

#[derive(Clone, Copy)]
struct Area {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
}

impl Area {
    fn new(frame: Frame, margin: f64) -> Self {
        let left = frame.x - margin;
        let top = frame.y - margin;
        Self {
            left,
            top,
            right: left + (frame.width + margin * 2.),
            bottom: top + (frame.height + margin * 2.),
        }
    }

    fn touches(&self, other: Self) -> bool {
        self.right >= other.left
            && self.left <= other.right
            && self.bottom >= other.top
            && self.top <= other.bottom
    }

    fn include(&mut self, other: Self) {
        self.left = self.left.min(other.left);
        self.top = self.top.min(other.top);
        self.right = self.right.max(other.right);
        self.bottom = self.bottom.max(other.bottom);
    }
}

#[derive(Default)]
pub(super) struct Areas {
    boxes: Vec<Area>,
    blocks: Vec<Area>,
    work: usize,
}

impl Areas {
    fn insert(&mut self, area: Area) -> bool {
        self.work = self.work.saturating_add(self.blocks.len() + 1);
        if self.work > 8_000_000 {
            return true;
        }
        for (block, chunk) in self.blocks.iter().zip(self.boxes.chunks(32)) {
            if block.touches(area) && chunk.iter().any(|item| item.touches(area)) {
                return true;
            }
        }
        if self.boxes.len().is_multiple_of(32) {
            self.blocks.push(area);
        } else if let Some(block) = self.blocks.last_mut() {
            block.include(area);
        }
        self.boxes.push(area);
        false
    }

    pub fn overlaps(
        &mut self,
        source: &VectorPicture<'_>,
        coordinates: &[f32],
        index: usize,
        transform: Affine,
        own: VectorStroke<'_>,
    ) -> Result<bool, Error> {
        self.boxes.clear();
        self.blocks.clear();
        self.visit(source, coordinates, index, transform, own)
    }

    fn visit(
        &mut self,
        source: &VectorPicture<'_>,
        coordinates: &[f32],
        index: usize,
        transform: Affine,
        own: VectorStroke<'_>,
    ) -> Result<bool, Error> {
        let n = source.nodes[index];
        if n.effect >= 0 {
            return Ok(true);
        }
        if n.is_group {
            let mut child = index + 1;
            while child < n.end as usize {
                let item = source.nodes[child];
                if self.visit(
                    source,
                    coordinates,
                    child,
                    affine(source, item.transform).then(transform),
                    own,
                )? {
                    return Ok(true);
                }
                child = item.end as usize;
            }
            return Ok(false);
        }
        let filled = n.fill != VectorPaint::None;
        if filled == n.is_stroked() {
            return Ok(filled);
        }
        let margin = if n.is_stroked() {
            let reach = if own.join.map_or(n.join == 0, |join| join == Join::Miter) {
                f64::from(n.miter).max(std::f64::consts::SQRT_2)
            } else {
                std::f64::consts::SQRT_2
            };
            own.width
                .unwrap_or(f64::from(n.stroke_width) * transform.magnitude())
                / 2.
                * reach
        } else {
            0.
        };
        let start = n.verb_start as usize;
        let verbs = &source.verbs[start..start + n.verb_count as usize];
        let point = n.point_start as usize;
        let points = coordinates
            .get(point..point + coordinate_count(verbs)?)
            .ok_or(Error::Index)?;
        Ok(path_bounds(verbs, points, transform, false)?
            .is_some_and(|frame| self.insert(Area::new(frame, margin))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blocks_keep_fractional_edges_and_degenerate_bounds() {
        let mut areas = Areas::default();
        let mut reference = Vec::new();
        let first = Area::new(
            Frame {
                x: 0.,
                y: 0.,
                width: 0.1,
                height: 1.,
            },
            0.,
        );
        let corner = Area::new(
            Frame {
                x: first.right,
                y: first.bottom,
                width: 0.,
                height: 0.,
            },
            0.,
        );
        let column = |i| {
            Area::new(
                Frame {
                    x: -100.,
                    y: 4. * f64::from(i),
                    width: 1.,
                    height: 1.,
                },
                0.,
            )
        };
        for area in [first].into_iter().chain((0..63).map(column)).chain([
            corner,
            corner,
            column(31),
            column(62),
        ]) {
            let hit = reference.iter().any(|&other| area.touches(other));
            assert_eq!(areas.insert(area), hit);
            if !hit {
                reference.push(area);
            }
        }
    }
}
