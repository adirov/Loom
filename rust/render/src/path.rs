use crate::{
    TableRange,
    geometry::Affine,
    list::{DisplayList, Error, Gradient},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathStyle {
    Fill {
        even_odd: bool,
    },
    Stroke {
        width: f32,
        miter: f32,
        cap: u32,
        join: u32,
        dash: TableRange,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Path {
    pub verbs: TableRange,
    pub coordinates: TableRange,
    pub transform: Affine,
    pub style: PathStyle,
    pub color: u32,
    pub gradient: Option<Gradient>,
}

impl Path {
    pub(crate) fn validate(self, list: &DisplayList<'_>, work: &mut usize) -> Result<bool, Error> {
        *work = work
            .checked_add(self.verbs.count as usize)
            .ok_or(Error::Limit)?;
        if *work > 1 << 20 {
            return Err(Error::Limit);
        }
        let verbs = self.verbs.slice(list.verbs).ok_or(Error::Index)?;
        let points = self
            .coordinates
            .slice(list.coordinates)
            .ok_or(Error::Index)?;
        let needed = coordinate_count(verbs)?;
        if needed != points.len() {
            return Err(Error::Index);
        }
        if !self.transform.is_finite() || !points.iter().all(|p| p.is_finite()) {
            return Ok(false);
        }
        match self.style {
            PathStyle::Fill { .. } => Ok(true),
            PathStyle::Stroke {
                width,
                miter,
                cap,
                join,
                dash,
            } => {
                if dash.count > 32 {
                    return Err(Error::Limit);
                }
                let lengths = dash.slice(list.dashes).ok_or(Error::Index)?;
                Ok(width.is_finite()
                    && width >= 0.
                    && miter.is_finite()
                    && cap <= 2
                    && join <= 2
                    && lengths.iter().all(|v| v.is_finite() && *v >= 0.))
            }
        }
    }
}

pub fn coordinate_count(verbs: &[u8]) -> Result<usize, Error> {
    let mut needed = 0;
    for verb in verbs {
        needed += match verb {
            0 | 1 => 2,
            2 => 4,
            3 => 6,
            4 => 0,
            _ => return Err(Error::Geometry),
        };
    }
    Ok(needed)
}
