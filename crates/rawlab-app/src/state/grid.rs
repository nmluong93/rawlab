//! The Library grid's layout: cell size and how many columns fit.

/// Grid cell size in points, thumbnail plus the file name below it.
pub const GRID_CELL: (f32, f32) = (176.0, 196.0);

/// How many grid columns fit in `width` points (at least one).
pub fn grid_columns(width: f32, cell_width: f32) -> usize {
    if !(width.is_finite() && cell_width > 0.0) {
        return 1;
    }
    ((width / cell_width).floor() as usize).max(1)
}
