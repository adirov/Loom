#[derive(Clone, Copy, Debug)]
pub struct BaselineFont<'a> {
    pub name: &'a str,
    pub monospaced: bool,
    pub line_height: f64,
    pub cap_height: f64,
}

impl BaselineFont<'_> {
    pub fn default_spacing(self) -> f64 {
        (self.line_height * 0.12).floor()
    }

    pub fn lift(self, height: f64, spacing: f64, reference: Option<Self>) -> f64 {
        let Some(reference) = reference else {
            return 0.0;
        };
        if self.name.starts_with('.') || self.monospaced || self.cap_height <= 0.0 {
            return 0.0;
        }
        let reference_spacing = if spacing == (height * 0.12).floor() {
            reference.default_spacing()
        } else {
            spacing
        };
        let centre = reference.line_height
            - reference_spacing * 2.0
            - reference.cap_height / 2.0
            - (reference.line_height + reference_spacing) / 2.0;
        ((height + spacing) / 2.0 + centre + self.cap_height / 2.0).round()
            - (height - spacing * 2.0)
    }

    pub fn first(self, reference: Option<Self>) -> f64 {
        let spacing = self.default_spacing();
        self.line_height - spacing * 2.0 + self.lift(self.line_height, spacing, reference)
    }
}

pub fn visual_order<T: Copy + Into<isize>>(levels: &[T], order: &mut [usize]) {
    assert_eq!(levels.len(), order.len());
    for (i, slot) in order.iter_mut().enumerate() {
        *slot = i;
    }
    let mut level = levels.iter().copied().map(Into::<isize>::into).max().unwrap_or(0);
    while level > 0 {
        let next = levels.iter().copied().map(Into::<isize>::into).filter(|&n| n < level).max().unwrap_or(0).max(0);
        if (level - next) % 2 == 1 {
            let mut i = 0;
            while i < order.len() {
                if levels[order[i]].into() < level {
                    i += 1;
                    continue;
                }
                let start = i;
                while i < order.len() && levels[order[i]].into() >= level {
                    i += 1;
                }
                order[start..i].reverse();
            }
        }
        level = next;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LineGrid {
    height: f64,
    spacing: f64,
    lift: f64,
    fixed_baseline: Option<f64>,
}

impl LineGrid {
    pub fn new(height: f64, spacing: f64, lift: f64) -> Self {
        Self {
            height,
            spacing,
            lift,
            fixed_baseline: None,
        }
    }

    pub fn fixed_height(ascent: f64, descent: f64, height: f64) -> Self {
        Self::field_line(height, (height - (ascent + descent)) / 2.0 + ascent)
    }

    pub fn field_line(advance: f64, baseline: f64) -> Self {
        Self {
            height: advance,
            spacing: 0.0,
            lift: 0.0,
            fixed_baseline: Some(baseline),
        }
    }

    pub fn advance(self) -> f64 {
        self.height + self.spacing
    }

    pub fn baseline(self, index: usize) -> f64 {
        if let Some(first) = self.fixed_baseline {
            return ((index as f64 * self.height + first) * 2.0).round() / 2.0;
        }
        let before = if index == 0 {
            0.0
        } else {
            index as f64 * self.height + (index - 1) as f64 * self.spacing
        };
        (before + self.height - self.spacing * 2.0).floor()
            + if index == 0 { 0.0 } else { self.spacing }
            + self.lift
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FirstLineIndent {
    width: f64,
    right: f64,
}

impl FirstLineIndent {
    pub fn new(points: f64, room: f64, from_right: bool) -> Self {
        let width = points.min((room - 1.0).max(0.0));
        Self {
            width,
            right: if from_right { width } else { 0.0 },
        }
    }

    pub fn width(self) -> f64 {
        self.width
    }

    fn left(self) -> f64 {
        self.width - self.right
    }

    fn free(self, line: usize, available: f64) -> f64 {
        if line == 0 {
            available - self.right
        } else {
            available
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextAlignment {
    Start,
    Centre,
    End,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MeasuredLine {
    pub width: f64,
    pub right_to_left: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedLine {
    pub line: usize,
    pub x: f64,
    pub baseline: f64,
}

pub struct TextFlow<'a> {
    lines: &'a [MeasuredLine],
    grid: LineGrid,
    indent: FirstLineIndent,
    indent_first: bool,
    width: f64,
    height: f64,
}

impl<'a> TextFlow<'a> {
    pub fn measure(
        lines: &'a [MeasuredLine],
        grid: LineGrid,
        width: f64,
        indent: FirstLineIndent,
        indent_first: bool,
    ) -> Self {
        let mut widest = 0.0_f64;
        let mut height = 0.0;
        for (index, line) in lines.iter().enumerate() {
            let first = if indent_first && index == 0 {
                indent.width
            } else {
                0.0
            };
            widest = widest.max(width.min(width.min(line.width) + first));
            height += grid.advance();
        }
        Self {
            lines,
            grid,
            indent,
            indent_first,
            width: widest.ceil(),
            height: if lines.is_empty() {
                grid.advance()
            } else {
                height
            },
        }
    }

    pub fn size(&self) -> (f64, f64) {
        (self.width, self.height)
    }

    pub fn place(
        &self,
        alignment: TextAlignment,
        natural: bool,
    ) -> impl ExactSizeIterator<Item = PlacedLine> + '_ {
        self.lines.iter().enumerate().map(move |(i, line)| {
            let mut x = if self.indent_first && i == 0 {
                self.indent.left()
            } else {
                0.0
            };
            if (alignment != TextAlignment::Start || natural) && (!natural || line.right_to_left) {
                let free = self.indent.free(i, self.width - line.width - x);
                x += if alignment == TextAlignment::Centre {
                    free / 2.0
                } else {
                    free
                };
            }
            PlacedLine {
                line: i,
                x,
                baseline: self.grid.baseline(i),
            }
        })
    }
}
