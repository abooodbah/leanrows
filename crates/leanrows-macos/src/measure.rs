//! What `--measure-test` reports, and the scroll gate it is held to.
//!
//! Times are microseconds from the start of `main`, or from the jump for the
//! row-jump times. Memory is the process's physical footprint
//! (`phys_footprint`, the figure Activity Monitor shows as Memory), in bytes.

use std::fmt::Write as _;

/// The drawing work of one frame, in microseconds, as the GTK gate
/// (`leanrows-gtk/src/budget.rs`, `FRAME_WORK_BUDGET_MICROS`).
pub const FRAME_WORK_BUDGET_MICROS: u64 = 16_600;
/// From a jump to its rows on screen, in microseconds, as the GTK gate
/// (`ON_SCREEN_BUDGET_MICROS`).
pub const ON_SCREEN_BUDGET_MICROS: u64 = 33_300;

/// The physical footprint at each of the three points, in bytes: after the
/// first rows, after the index and a cache trim, and back at the top. It is
/// the Linux port's limit (`X11_PSS_BUDGET_BYTES` in
/// `leanrows-gtk/src/budget.rs`), on the macOS figure Activity Monitor shows
/// as Memory.
pub const FOOTPRINT_BUDGET_BYTES: u64 = 25 * 1024 * 1024;

/// The memory gate: the median run's footprint at most
/// [`FOOTPRINT_BUDGET_BYTES`] at each point, as the GTK gate judges PSS.
///
/// # Errors
///
/// Names the first point whose median is over the limit, or that has no
/// runs.
pub fn memory_gate(
    first_paint: &[u64],
    after_index: &[u64],
    back_at_top: &[u64],
) -> Result<(), String> {
    for (point, runs) in [
        ("after the first rows", first_paint),
        ("after the index and a trim", after_index),
        ("back at the top", back_at_top),
    ] {
        let mut values = runs.to_vec();
        match median(&mut values) {
            Some(value) if value <= FOOTPRINT_BUDGET_BYTES => {}
            Some(value) => {
                return Err(format!(
                    "the median footprint {point} is {value} bytes, over the \
                     {FOOTPRINT_BUDGET_BYTES}-byte budget"
                ));
            }
            None => return Err(format!("no footprint {point}")),
        }
    }
    Ok(())
}

/// One launch's measurements. `None` marks a point the launch never reached.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Measurement {
    pub rows: u64,
    pub data_columns: usize,
    /// The window was ordered on screen and drawn once.
    pub window_visible_us: Option<u64>,
    /// The first frame that drew text from the file.
    pub first_rows_us: Option<u64>,
    /// The row at the top of that frame.
    pub first_shown_row: Option<u64>,
    /// The worker reported the index complete.
    pub scan_complete_us: Option<u64>,
    pub footprint_first_paint: Option<u64>,
    /// After the index was complete and the caches were trimmed.
    pub footprint_after_index: Option<u64>,
    /// After jumping to the last row and back to the top.
    pub footprint_back_at_top: Option<u64>,
    /// The drawing work of the frame that showed the last rows.
    pub row_jump_draw_us: Option<u64>,
    /// From the jump to the frame that showed the last rows.
    pub row_jump_on_screen_us: Option<u64>,
    /// Frames drawn from the jump to that frame, that frame included.
    pub row_jump_frames: u32,
    /// Dark samples in the body at the end, back at the top: zero means no
    /// cell text was drawn.
    pub body_ink_samples: Option<u64>,
    /// Viewport requests sent for one stop: a jump to the last rows, when
    /// they are not cached, then three scrolls down at the end of the file
    /// in the same turn. The rows on screen do not change, so this is 1.
    pub nudge_requests: Option<u64>,
    pub error: Option<String>,
}

impl Measurement {
    /// One JSON line, schema `leanrows.macos-measure`.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut line = String::from("{\"schema\":\"leanrows.macos-measure\"");
        let _ = write!(
            line,
            ",\"rows\":{},\"data_columns\":{}",
            self.rows, self.data_columns
        );
        for (key, value) in [
            ("window_visible_us", self.window_visible_us),
            ("first_rows_us", self.first_rows_us),
            ("scan_complete_us", self.scan_complete_us),
            ("footprint_first_paint", self.footprint_first_paint),
            ("footprint_after_index", self.footprint_after_index),
            ("footprint_back_at_top", self.footprint_back_at_top),
            ("row_jump_draw_us", self.row_jump_draw_us),
            ("row_jump_on_screen_us", self.row_jump_on_screen_us),
            ("body_ink_samples", self.body_ink_samples),
            ("nudge_requests", self.nudge_requests),
            ("first_shown_row", self.first_shown_row),
        ] {
            match value {
                Some(value) => {
                    let _ = write!(line, ",\"{key}\":{value}");
                }
                None => {
                    let _ = write!(line, ",\"{key}\":null");
                }
            }
        }
        let _ = write!(line, ",\"row_jump_frames\":{}", self.row_jump_frames);
        match &self.error {
            Some(error) => {
                line.push_str(",\"error\":\"");
                for character in error.chars() {
                    match character {
                        '"' => line.push_str("\\\""),
                        '\\' => line.push_str("\\\\"),
                        c if c.is_control() => {
                            let _ = write!(line, "\\u{:04x}", u32::from(c));
                        }
                        c => line.push(c),
                    }
                }
                line.push('"');
            }
            None => line.push_str(",\"error\":null"),
        }
        line.push('}');
        line
    }
}

/// The scroll gate: the drawing work at most [`FRAME_WORK_BUDGET_MICROS`]
/// and the time to show on screen at most [`ON_SCREEN_BUDGET_MICROS`].
///
/// # Errors
///
/// Names the part of the gate that failed.
pub fn scroll_gate(draw_us: u64, on_screen_us: u64) -> Result<(), String> {
    if draw_us > FRAME_WORK_BUDGET_MICROS {
        return Err(format!(
            "row-jump drawing took {draw_us} us, over the {FRAME_WORK_BUDGET_MICROS} us budget"
        ));
    }
    if on_screen_us > ON_SCREEN_BUDGET_MICROS {
        return Err(format!(
            "row jump took {on_screen_us} us to show, over the {ON_SCREEN_BUDGET_MICROS} us budget"
        ));
    }
    Ok(())
}

/// The median of `values`: the lower middle value for an even count.
#[must_use]
pub fn median(values: &mut [u64]) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    Some(values[(values.len() - 1) / 2])
}

#[cfg(test)]
mod tests {
    use super::{FOOTPRINT_BUDGET_BYTES, Measurement, median, memory_gate, scroll_gate};

    #[test]
    fn a_measurement_is_one_json_line_with_nulls_for_missing_points() {
        let measurement = Measurement {
            rows: 10,
            data_columns: 2,
            window_visible_us: Some(120),
            error: Some("a \"quoted\"\nline".to_owned()),
            ..Measurement::default()
        };
        let line = measurement.to_json();
        assert!(!line.contains('\n'));
        assert!(line.starts_with("{\"schema\":\"leanrows.macos-measure\",\"rows\":10,"));
        assert!(line.contains("\"window_visible_us\":120,\"first_rows_us\":null"));
        assert!(line.contains("\"body_ink_samples\":null,\"nudge_requests\":null"));
        assert!(line.ends_with("\"error\":\"a \\\"quoted\\\"\\u000aline\"}"));
    }

    #[test]
    fn the_scroll_gate_has_two_parts_and_both_limits_pass() {
        assert_eq!(scroll_gate(16_600, 33_300), Ok(()));
        assert!(scroll_gate(16_601, 1).is_err_and(|e| e.contains("drawing")));
        assert!(scroll_gate(1, 33_301).is_err_and(|e| e.contains("to show")));
    }

    #[test]
    fn the_memory_gate_is_25_mib_at_each_point_on_the_median() {
        assert_eq!(FOOTPRINT_BUDGET_BYTES, 26_214_400);
        let at = FOOTPRINT_BUDGET_BYTES;
        let over = at + 1;
        let low = 1;
        // Three of five runs at the limit: the median is at it, and passes.
        let median_at = [at, at, at, u64::MAX, low];
        assert_eq!(memory_gate(&median_at, &median_at, &median_at), Ok(()));
        // One byte over in the median run of any point fails, naming it.
        let median_over = [over, over, over, low, low];
        assert!(
            memory_gate(&median_over, &median_at, &median_at)
                .is_err_and(|error| error.contains("after the first rows"))
        );
        assert!(
            memory_gate(&median_at, &median_over, &median_at)
                .is_err_and(|error| error.contains("after the index"))
        );
        assert!(
            memory_gate(&median_at, &median_at, &median_over)
                .is_err_and(|error| error.contains("back at the top"))
        );
        // No runs is no evidence.
        assert!(memory_gate(&[], &median_at, &median_at).is_err());
    }

    #[test]
    fn the_median_is_the_lower_middle_value() {
        assert_eq!(median(&mut [5, 1, 3]), Some(3));
        assert_eq!(median(&mut [4, 1, 3, 2]), Some(2));
        assert_eq!(median(&mut []), None);
    }
}
