use crate::preview::{Rect, Size};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SheetGrid {
    pub width: i64,
    pub height: i64,
    columns: i64,
    cell_width: i64,
    cell_height: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SheetCell {
    pub width: i64,
    pub height: i64,
    pub label: Rect,
    pub picture: Rect,
}

impl SheetGrid {
    pub const PIXEL_BUDGET: i64 = 16_000_000;

    pub fn new(count: usize, widest: i64, tallest: i64) -> Option<Self> {
        let count = i64::try_from(count).ok()?;
        if count == 0 {
            return None;
        }
        let columns = if count == 4 { 2 } else { count.min(3) };
        let rows = (count - 1) / columns + 1;
        let cell_width = widest.clamp(290, 520);
        let cell_height = tallest.min(760);
        let height = rows.checked_mul(cell_height + 50)?.checked_add(12)?;
        height.checked_sub(40)?;
        Some(Self { width: columns * (cell_width + 16) + 16, height, columns, cell_width, cell_height })
    }

    pub fn layout(cells: &mut [SheetCell]) -> Option<Self> {
        let widest = cells.iter().map(|cell| cell.width).max()?;
        let tallest = cells.iter().map(|cell| cell.height).max()?;
        let grid = Self::new(cells.len(), widest, tallest)?;
        for (index, cell) in cells.iter_mut().enumerate() {
            cell.label = grid.label(index as i64);
            cell.picture = grid.picture(index as i64, Size::new(cell.width as f64, cell.height as f64));
        }
        Some(grid)
    }

    fn origin(&self, index: i64, inset: i64) -> Option<(i64, i64)> {
        if !(1..=3).contains(&self.columns) || !(290..=520).contains(&self.cell_width) {
            return None;
        }
        let x = 16 + index % self.columns * (self.cell_width + 16);
        let row = index / self.columns;
        let offset = row.checked_mul(self.cell_height.checked_add(50)?)?;
        Some((x, self.height.checked_sub(offset)?.checked_sub(inset)?))
    }

    pub fn label(&self, index: i64) -> Rect {
        let Some((x, y)) = self.origin(index, 31) else { return Rect::default() };
        Rect::new(x as f64, y as f64, self.cell_width as f64, 18.0)
    }

    pub fn picture(&self, index: i64, size: Size) -> Rect {
        let Some((x, top)) = self.origin(index, 40) else { return Rect::default() };
        let cell_width = self.cell_width as f64;
        let scale = (cell_width / size.width).min(self.cell_height as f64 / size.height).min(1.0);
        let width = size.width * scale;
        let height = size.height * scale;
        Rect::new(x as f64 + (cell_width - width) / 2.0, top as f64 - height, width, height)
    }

    pub fn top_down(&self, rect: Rect) -> Rect {
        Rect::new(rect.min_x(), self.height as f64 - rect.max_y(), rect.standard_width(), rect.standard_height())
    }

    pub fn fits(size: Size, scale: f64, used: i64) -> bool {
        let area = size.width * size.height * scale * scale;
        area.is_finite() && area > 0.0 && area <= Self::PIXEL_BUDGET.saturating_sub(used) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::{Rect, SheetGrid, Size};

    #[test]
    fn unrepresentable_sheet_positions_do_not_wrap() {
        assert!(SheetGrid::new(6, 1, i64::MIN / 2 - 50).is_none());
        let grid = SheetGrid::new(1, 1, 1).unwrap();
        assert_eq!(grid.label(i64::MAX), Rect::default());
        assert_eq!(grid.picture(i64::MIN, Size::new(1., 1.)), Rect::default());
        assert_eq!(SheetGrid::default().label(0), Rect::default());
    }

    #[test]
    fn flipped_pictures_use_the_standardized_size_like_cgrect() {
        let grid = SheetGrid::new(1, 1, -5).unwrap();
        let picture = grid.top_down(grid.picture(0, Size::new(1., -5.)));
        assert_eq!((picture.x, picture.y, picture.width, picture.height), (160.5, 35., 1., 5.));
    }
}
