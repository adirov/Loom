use crate::{Document, Result, Tag};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default)]
pub struct Layout {
    pub columns: Option<usize>,
    pub frame_width: Option<usize>,
    pub frame_height: Option<usize>,
    pub margin: isize,
    pub spacing: isize,
}
#[derive(Debug)]
pub struct Clip {
    pub name: String,
    pub frames: Vec<i32>,
    pub fps: f32,
    pub holds: Vec<f64>,
    pub looping: bool,
}
#[derive(Debug)]
pub struct Sheet {
    pub image: String,
    pub width: usize,
    pub height: usize,
    pub frame_width: usize,
    pub frame_height: usize,
    pub columns: usize,
    pub margin: isize,
    pub spacing: isize,
    pub palette: Vec<u32>,
    pub indices: Vec<u8>,
    pub clips: Vec<Clip>,
}

impl Tag<'_> {
    fn sequence(&self) -> Vec<i32> {
        let mut sequence: Vec<_> = (self.from as i32..=self.to as i32).collect();
        if self.direction & 1 != 0 {
            sequence.reverse()
        }
        let turns = self.direction >= 2;
        let count = sequence.len();
        if self.repeats == 0 {
            if turns && count > 2 {
                for i in (1..count - 1).rev() {
                    sequence.push(sequence[i])
                }
            }
        } else {
            let skip = usize::from(turns && count > 1);
            for pass in 1..self.repeats {
                if sequence.len() + count - skip > 256 {
                    break;
                }
                for i in skip..count {
                    let source = if turns && pass % 2 == 1 {
                        count - 1 - i
                    } else {
                        i
                    };
                    sequence.push(sequence[source]);
                }
            }
        }
        sequence
    }
}
impl Document<'_> {
    fn clip(
        &self,
        name: String,
        frames: Vec<i32>,
        start: usize,
        end: usize,
        looping: bool,
    ) -> Clip {
        let sum: usize = self.frames[start..=end]
            .iter()
            .map(|f| f.duration as usize)
            .sum();
        let average = sum / (end - start + 1);
        let fps = if average > 0 {
            (1000.0 / average as f32).min(240.0)
        } else {
            10.0
        };
        let time = |i: i32| self.frames[i as usize].duration.max(1);
        let holds = if frames.iter().any(|&i| time(i) != time(frames[0])) {
            frames.iter().map(|&i| time(i) as f64 / 1000.0).collect()
        } else {
            Vec::new()
        };
        Clip {
            name,
            frames,
            fps,
            holds,
            looping,
        }
    }
    fn clips(&self) -> Result<Vec<Clip>> {
        if self.tags.is_empty() {
            let n = self.frames.len().min(256);
            let mut clip = self.clip("default".into(), (0..n as i32).collect(), 0, n - 1, true);
            if n == 1 {
                clip.fps = 0.0
            }
            return Ok(vec![clip]);
        }
        let mut clips = Vec::with_capacity(self.tags.len().min(64));
        let mut used = HashSet::new();
        for (index, tag) in self.tags.iter().enumerate() {
            let frames = tag.sequence();
            if frames.len() > 256 {
                return Err(format!(
                    "aseprite tag {} needs {} frames, limit 256",
                    tag.name,
                    frames.len()
                ));
            }
            if index >= 64 {
                continue;
            }
            let mut name = if tag.name.is_empty() {
                format!("clip{index}")
            } else {
                tag.name.to_owned()
            };
            if used.contains(&name) {
                let mut n = 2;
                while used.contains(&format!("{name}{n}")) {
                    n += 1
                }
                name.push_str(&n.to_string());
            }
            used.insert(name.clone());
            clips.push(self.clip(name, frames, tag.from, tag.to, tag.repeats == 0));
        }
        Ok(clips)
    }

    pub fn make_sprite_sheet(&self, image: &str, layout: Layout) -> Result<Sheet> {
        let fw = layout.frame_width.unwrap_or(self.width);
        let fh = layout.frame_height.unwrap_or(self.height);
        if !(1..=512).contains(&fw) || !(1..=512).contains(&fh) {
            return Err(format!(
                "aseprite frame [{fw}, {fh}] is too large for pixel art (limit 512)"
            ));
        }
        let columns = layout
            .columns
            .unwrap_or_else(|| (self.frames.len() as f64).sqrt().round() as usize);
        if columns == 0 {
            return Err("aseprite atlas needs at least one column".into());
        }
        let rows = self.frames.len().div_ceil(columns);
        let Layout {
            margin, spacing, ..
        } = layout;
        let dimension = |n: usize, size: usize| {
            let n = isize::try_from(n).ok()?;
            margin
                .checked_mul(2)?
                .checked_add(n.checked_mul(size as isize)?)?
                .checked_add((n - 1).checked_mul(spacing)?)
        };
        let width = dimension(columns, fw).ok_or("aseprite atlas size overflows")?;
        let height = dimension(rows, fh).ok_or("aseprite atlas size overflows")?;
        if width > 512 || height > 512 {
            return Err(format!(
                "aseprite atlas is {width} by {height}, pixel art is limited to 512"
            ));
        }
        let refused = || format!("aseprite atlas of {width} by {height} is refused");
        let width = usize::try_from(width).map_err(|_| refused())?;
        let height = usize::try_from(height).map_err(|_| refused())?;
        let mut outside = false;
        let mut indices = vec![0; width * height];
        let mut colors = HashMap::new();
        let mut cache = [(0u32, 0u8); 512];
        self.compose_frames(|frame, canvas| {
            let col = frame % columns;
            let row = frame / columns;
            let step = |n: usize, size: usize| {
                (n as isize)
                    .saturating_mul((size as isize).saturating_add(spacing))
                    .saturating_add(margin)
            };
            let (ox, oy) = (step(col, fw), step(row, fh));
            for (y, src) in canvas.chunks_exact(self.width).enumerate() {
                let start = (y as isize)
                    .saturating_add(oy)
                    .saturating_mul(width as isize)
                    .saturating_add(ox);
                for (x, &color) in src.iter().enumerate() {
                    if color & 255 == 0 {
                        continue;
                    }
                    let slot = &mut cache[(color.wrapping_mul(0x9e3779b1) >> 23) as usize];
                    if slot.0 != color {
                        let next = u8::try_from(colors.len() + 1).unwrap_or(u8::MAX);
                        *slot = (color, *colors.entry(color).or_insert(next));
                    }
                    let id = slot.1;
                    if id <= 60 && x < fw && y < fh {
                        let place = start.saturating_add(x as isize);
                        match usize::try_from(place).ok().and_then(|p| indices.get_mut(p)) {
                            Some(index) => *index = id,
                            None => outside = true,
                        }
                    }
                }
            }
        })?;
        if outside {
            return Err(format!("aseprite atlas of {width} by {height} is refused"));
        }
        if colors.len() > 60 {
            return Err(format!(
                "aseprite sprite has {} colours, limit 60 — flatten the art or reduce the palette",
                colors.len()
            ));
        }
        let mut palette = Vec::with_capacity(colors.len() + 1);
        palette.push(0);
        palette.extend(colors.keys());
        palette.sort_unstable();
        let mut remap = [0u8; 61];
        for (i, color) in palette.iter().enumerate().skip(1) {
            remap[usize::from(colors[color])] = i as u8
        }
        for v in &mut indices {
            *v = remap[*v as usize]
        }
        Ok(Sheet {
            image: image.into(),
            width,
            height,
            frame_width: fw,
            frame_height: fh,
            columns,
            margin,
            spacing,
            palette,
            indices,
            clips: self.clips()?,
        })
    }
}
