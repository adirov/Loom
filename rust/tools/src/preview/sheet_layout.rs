use super::swift::{Rect, Size};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pixels {
    pub width: i64,
    pub height: i64,
}

impl Pixels {
    pub fn new(width: i64, height: i64) -> Self {
        Pixels { width, height }
    }
    pub fn count(&self) -> i64 {
        self.width * self.height
    }
}

#[derive(Clone, Debug)]
pub struct SheetLayout {
    pub width: i64,
    pub height: i64,
    columns: i64,
    cell: Pixels,
    tiles: Vec<Pixels>,
}

impl SheetLayout {
    pub const PIXEL_BUDGET: i64 = 16_000_000;

    pub fn new(tiles: &[Pixels]) -> Option<Self> {
        let widest = tiles.iter().map(|t| t.width).max()?;
        let tallest = tiles.iter().map(|t| t.height).max()?;
        let count = tiles.len() as i64;
        let columns = if count == 4 { 2 } else { count.min(3) };
        let cell = Pixels::new(290.max(520.min(widest)), 760.min(tallest));
        Some(SheetLayout {
            width: columns * (cell.width + 16) + 16,
            height: (count + columns - 1) / columns * (cell.height + 50) + 12,
            columns,
            cell,
            tiles: tiles.to_vec(),
        })
    }

    pub fn label(&self, index: usize) -> Rect {
        let (x, top) = self.origin(index);
        Rect::new(x as f64, (top - 31) as f64, self.cell.width as f64, 18.0)
    }

    pub fn picture(&self, index: usize) -> Rect {
        let (x, top) = self.origin(index);
        let tile = self.tiles[index];
        let (cell_width, cell_height) = (self.cell.width as f64, self.cell.height as f64);
        let scale = (cell_width / tile.width as f64).min(cell_height / tile.height as f64).min(1.0);
        let size = Size::new(tile.width as f64 * scale, tile.height as f64 * scale);
        Rect::new(x as f64 + (cell_width - size.width) / 2.0, (top - 40) as f64 - size.height, size.width, size.height)
    }

    pub fn top_down_label(&self, index: usize) -> Rect {
        self.flip(self.label(index))
    }

    pub fn top_down_picture(&self, index: usize) -> Rect {
        self.flip(self.picture(index))
    }

    fn flip(&self, rect: Rect) -> Rect {
        Rect::new(rect.min_x(), self.height as f64 - rect.max_y(), rect.width, rect.height)
    }

    fn origin(&self, index: usize) -> (i64, i64) {
        let index = index as i64;
        (16 + index % self.columns * (self.cell.width + 16), self.height - index / self.columns * (self.cell.height + 50))
    }

    pub fn fits(size: Size, scale: f64, after: &[Pixels]) -> bool {
        let area = size.width * size.height * scale * scale;
        area.is_finite() && area > 0.0 && area <= (Self::PIXEL_BUDGET - after.iter().map(Pixels::count).sum::<i64>()) as f64
    }
}
