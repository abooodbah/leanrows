//! Where a drawn cell's text lands, read from the grid's pixels: the checks
//! the right-to-left and CJK smoke asks of each cell. Kept free of GTK so
//! the rules are tested on every target; the app supplies the pixels and the
//! cell rectangles.

/// An RGBA image, 4 bytes a pixel, `stride` bytes a row.
#[derive(Clone, Copy, Debug)]
pub struct Pixels<'a> {
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    pub data: &'a [u8],
}

impl Pixels<'_> {
    fn at(&self, x: usize, y: usize) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let start = y.checked_mul(self.stride)?.checked_add(x.checked_mul(4)?)?;
        let pixel = self.data.get(start..start.checked_add(4)?)?;
        Some([pixel[0], pixel[1], pixel[2], pixel[3]])
    }
}

/// A cell, in image pixels. Its last column and last row hold the grid
/// lines, so the checks leave them out.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cell {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// The box around a cell's ink, inclusive, in image pixels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ink {
    pub left: usize,
    pub right: usize,
    pub top: usize,
    pub bottom: usize,
}

/// Which way a cell's text runs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    LeftToRight,
    RightToLeft,
}

/// A channel difference above this counts as ink.
pub const INK_THRESHOLD: u8 = 48;
/// How far a glyph may overhang the text box, in pixels.
pub const OVERHANG: usize = 2;

/// The cell's ink: pixels that differ from the cell's background, taken at
/// its top-left inner pixel, by more than [`INK_THRESHOLD`] in a channel.
#[must_use]
pub fn ink_bounds(pixels: &Pixels<'_>, cell: Cell) -> Option<Ink> {
    let background = pixels.at(cell.x, cell.y)?;
    let mut ink: Option<Ink> = None;
    for y in cell.y..cell.y + cell.height.saturating_sub(1) {
        for x in cell.x..cell.x + cell.width.saturating_sub(1) {
            let Some(pixel) = pixels.at(x, y) else {
                continue;
            };
            let differs = pixel
                .iter()
                .zip(background)
                .any(|(a, b)| a.abs_diff(b) > INK_THRESHOLD);
            if differs {
                ink = Some(match ink {
                    None => Ink {
                        left: x,
                        right: x,
                        top: y,
                        bottom: y,
                    },
                    Some(seen) => Ink {
                        left: seen.left.min(x),
                        right: seen.right.max(x),
                        top: seen.top.min(y),
                        bottom: seen.bottom.max(y),
                    },
                });
            }
        }
    }
    ink
}

/// Checks a cell with text: it has ink; the ink stays inside the text box
/// (the cell less `padding` on each side, give or take [`OVERHANG`]); the
/// cell's first and last pixel rows are clean, so no glyph is cut at the
/// top or bottom; and text that fits starts at its start edge: the left for
/// left-to-right text, the right for right-to-left text. Text that was
/// shortened with an ellipsis also starts at its start edge, and its other
/// end comes within [`ellipsis_gap`] of the other edge: Pango drops whole
/// characters, so the ellipsis can stop up to one character short.
///
/// # Errors
/// What is wrong with the cell.
pub fn check_text_cell(
    pixels: &Pixels<'_>,
    cell: Cell,
    padding: usize,
    direction: Direction,
    ellipsized: bool,
) -> Result<Ink, String> {
    let ink = ink_bounds(pixels, cell).ok_or_else(|| String::from("the cell shows no text"))?;
    let box_left = cell.x + padding;
    let box_right = (cell.x + cell.width).saturating_sub(padding + 1);
    if ink.left + OVERHANG < box_left || ink.right > box_right + OVERHANG {
        return Err(format!(
            "the text runs from x {} to {}, outside the text box {box_left} to {box_right}",
            ink.left, ink.right
        ));
    }
    let last_row = (cell.y + cell.height).saturating_sub(2);
    if ink.top <= cell.y || ink.bottom >= last_row {
        return Err(format!(
            "the text reaches the cell's edge rows (ink {} to {}, cell {} to {last_row})",
            ink.top, ink.bottom, cell.y
        ));
    }
    let starts_left = ink.left <= box_left + OVERHANG + 1;
    let ends_right = ink.right + OVERHANG + 1 >= box_right;
    let gap = ellipsis_gap(cell);
    let placed = match (ellipsized, direction) {
        (false, Direction::LeftToRight) => starts_left,
        (false, Direction::RightToLeft) => ends_right,
        (true, Direction::LeftToRight) => starts_left && ink.right + gap >= box_right,
        (true, Direction::RightToLeft) => ends_right && ink.left <= box_left + gap,
    };
    if !placed {
        return Err(format!(
            "{direction:?} text{} sits at x {} to {} in the text box {box_left} to {box_right}",
            if ellipsized { " with an ellipsis" } else { "" },
            ink.left,
            ink.right
        ));
    }
    Ok(ink)
}

/// How far short of the text box's far edge shortened text may stop: three
/// quarters of the row height, a little more than one character of the
/// grid's font, the widest a dropped character can be.
#[must_use]
pub const fn ellipsis_gap(cell: Cell) -> usize {
    cell.height * 3 / 4
}

/// Checks a cell with no text: no ink at all.
///
/// # Errors
/// Where ink was found.
pub fn check_empty_cell(pixels: &Pixels<'_>, cell: Cell) -> Result<(), String> {
    match ink_bounds(pixels, cell) {
        None => Ok(()),
        Some(ink) => Err(format!(
            "an empty cell holds ink from x {} to {}, y {} to {}",
            ink.left, ink.right, ink.top, ink.bottom
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::{Cell, Direction, Ink, Pixels, check_empty_cell, check_text_cell, ink_bounds};

    const WIDTH: usize = 40;
    const HEIGHT: usize = 20;
    const CELL: Cell = Cell {
        x: 0,
        y: 0,
        width: WIDTH,
        height: HEIGHT,
    };

    /// A white image with black ink over the given box, inclusive.
    fn image(ink: Option<(usize, usize, usize, usize)>) -> Vec<u8> {
        let mut data = vec![255_u8; WIDTH * HEIGHT * 4];
        if let Some((left, right, top, bottom)) = ink {
            for y in top..=bottom {
                for x in left..=right {
                    let at = (y * WIDTH + x) * 4;
                    data[at..at + 3].copy_from_slice(&[0, 0, 0]);
                }
            }
        }
        data
    }

    fn pixels(data: &[u8]) -> Pixels<'_> {
        Pixels {
            width: WIDTH,
            height: HEIGHT,
            stride: WIDTH * 4,
            data,
        }
    }

    #[test]
    fn ink_is_the_box_around_pixels_unlike_the_background() {
        let data = image(Some((7, 12, 5, 14)));
        assert_eq!(
            ink_bounds(&pixels(&data), CELL),
            Some(Ink {
                left: 7,
                right: 12,
                top: 5,
                bottom: 14
            })
        );
        // The last column and row hold the grid lines and are left out.
        let lines = image(Some((WIDTH - 1, WIDTH - 1, 0, HEIGHT - 1)));
        assert_eq!(ink_bounds(&pixels(&lines), CELL), None);
        // A faint difference is not ink.
        let mut faint = image(None);
        faint[(10 * WIDTH + 10) * 4] = 255 - super::INK_THRESHOLD;
        assert_eq!(ink_bounds(&pixels(&faint), CELL), None);
    }

    #[test]
    fn short_text_starts_at_its_own_edge() {
        let left = image(Some((6, 15, 5, 14)));
        let right = image(Some((22, 32, 5, 14)));
        let ltr = Direction::LeftToRight;
        let rtl = Direction::RightToLeft;
        assert!(check_text_cell(&pixels(&left), CELL, 6, ltr, false).is_ok());
        assert!(check_text_cell(&pixels(&right), CELL, 6, rtl, false).is_ok());
        assert!(check_text_cell(&pixels(&right), CELL, 6, ltr, false).is_err());
        assert!(check_text_cell(&pixels(&left), CELL, 6, rtl, false).is_err());
    }

    #[test]
    fn shortened_text_starts_at_its_edge_and_stops_within_a_character_of_the_other() {
        // The text box is x 6 to 33 and the gap allowed is 15.
        assert_eq!(super::ellipsis_gap(CELL), 15);
        let ltr = Direction::LeftToRight;
        let rtl = Direction::RightToLeft;
        let full = image(Some((6, 32, 5, 14)));
        assert!(check_text_cell(&pixels(&full), CELL, 6, ltr, true).is_ok());
        assert!(check_text_cell(&pixels(&full), CELL, 6, rtl, true).is_ok());
        // Stopping 15 short is one character; 16 short is more.
        let ltr_short = image(Some((6, 18, 5, 14)));
        let ltr_shorter = image(Some((6, 17, 5, 14)));
        assert!(check_text_cell(&pixels(&ltr_short), CELL, 6, ltr, true).is_ok());
        assert!(check_text_cell(&pixels(&ltr_shorter), CELL, 6, ltr, true).is_err());
        let rtl_short = image(Some((21, 33, 5, 14)));
        let rtl_shorter = image(Some((22, 33, 5, 14)));
        assert!(check_text_cell(&pixels(&rtl_short), CELL, 6, rtl, true).is_ok());
        assert!(check_text_cell(&pixels(&rtl_shorter), CELL, 6, rtl, true).is_err());
        // Shortened text anchored at the wrong edge fails.
        assert!(check_text_cell(&pixels(&rtl_short), CELL, 6, ltr, true).is_err());
        assert!(check_text_cell(&pixels(&ltr_short), CELL, 6, rtl, true).is_err());
    }

    #[test]
    fn text_outside_the_box_or_at_the_edge_rows_fails() {
        let ltr = Direction::LeftToRight;
        let spills = image(Some((1, 15, 5, 14)));
        assert!(check_text_cell(&pixels(&spills), CELL, 6, ltr, false).is_err());
        let cut_top = image(Some((6, 15, 0, 14)));
        assert!(check_text_cell(&pixels(&cut_top), CELL, 6, ltr, false).is_err());
        let cut_bottom = image(Some((6, 15, 5, HEIGHT - 2)));
        assert!(check_text_cell(&pixels(&cut_bottom), CELL, 6, ltr, false).is_err());
        let blank = image(None);
        assert!(check_text_cell(&pixels(&blank), CELL, 6, ltr, false).is_err());
    }

    #[test]
    fn an_empty_cell_has_no_ink() {
        assert!(check_empty_cell(&pixels(&image(None)), CELL).is_ok());
        let stray = image(Some((30, 31, 8, 9)));
        assert!(check_empty_cell(&pixels(&stray), CELL).is_err());
    }
}
