use super::swift::{Rect, Size};
use loom_code_editor::sheet::SheetGrid;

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
    grid: SheetGrid,
    tiles: Vec<Pixels>,
}

impl SheetLayout {
    pub const PIXEL_BUDGET: i64 = SheetGrid::PIXEL_BUDGET;

    pub fn new(tiles: &[Pixels]) -> Option<Self> {
        let widest = tiles.iter().map(|t| t.width).max()?;
        let tallest = tiles.iter().map(|t| t.height).max()?;
        let grid = SheetGrid::new(tiles.len(), widest, tallest)?;
        Some(Self {
            width: grid.width,
            height: grid.height,
            grid,
            tiles: tiles.to_vec(),
        })
    }

    pub fn label(&self, index: usize) -> Rect {
        self.grid.label(index as i64)
    }

    pub fn picture(&self, index: usize) -> Rect {
        let tile = self.tiles[index];
        self.grid.picture(
            index as i64,
            Size::new(tile.width as f64, tile.height as f64),
        )
    }

    pub fn top_down_label(&self, index: usize) -> Rect {
        self.grid.top_down(self.label(index))
    }

    pub fn top_down_picture(&self, index: usize) -> Rect {
        self.grid.top_down(self.picture(index))
    }

    pub fn fits(size: Size, scale: f64, after: &[Pixels]) -> bool {
        SheetGrid::fits(size, scale, after.iter().map(Pixels::count).sum())
    }
}
