//! The Linux memory and scroll budget on X11, and the median rule it is
//! judged by.
//!
//! A scroll jump is judged in two parts. The drawing work for the frame
//! that shows the target must fit in one 60 Hz frame, and the target must be
//! on screen at most one frame late. The wall clock alone is not the gate:
//! it includes the wait for the next frame of the 60 Hz clock, so a jump
//! that moves nothing already reads about 16.7 ms.

/// PSS after first paint and `trim_heap`, and again after the jumps and
/// back at the top, with the Cairo renderer on X11.
pub const X11_PSS_BUDGET_BYTES: u64 = 25 * 1024 * 1024;

/// The drawing work for the frame that shows a jump's target (from the
/// frame clock's before-paint to its after-paint) must fit in one 60 Hz
/// frame. Kept in microseconds so the boundary is an exact integer.
pub const FRAME_WORK_BUDGET_MICROS: u64 = 16_600;

/// From the jump request until the target is on screen: at most one frame
/// late on a 60 Hz clock, that is two frame periods.
pub const ON_SCREEN_BUDGET_MICROS: u64 = 33_300;

/// The least PSS a `trim_heap` call must give back, in the median run, for
/// the measurement to count as taken after a trim. Each PSS reading is
/// taken right before and right after the call.
pub const MIN_TRIM_RELEASE_BYTES: u64 = 256 * 1024;

/// Runs per fixture; the median of them must pass.
pub const RUNS_PER_FIXTURE: usize = 5;

/// The median of `values`: the middle value of an odd count, the lower of the
/// two middle values of an even count, `None` when empty.
#[must_use]
pub fn median(values: &[u64]) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted.get((sorted.len() - 1) / 2).copied()
}

/// Whether the median PSS of the runs is within the X11 budget.
#[must_use]
pub fn pss_within_budget(runs: &[u64]) -> bool {
    median(runs).is_some_and(|value| value <= X11_PSS_BUDGET_BYTES)
}

/// Whether the median run gave back at least [`MIN_TRIM_RELEASE_BYTES`]
/// between the PSS read before `trim_heap` and the one after it.
#[must_use]
pub fn trim_released_memory(before: &[u64], after: &[u64]) -> bool {
    if before.len() != after.len() {
        return false;
    }
    let released: Vec<u64> = before
        .iter()
        .zip(after)
        .map(|(before, after)| before.saturating_sub(*after))
        .collect();
    median(&released).is_some_and(|value| value >= MIN_TRIM_RELEASE_BYTES)
}

/// Whether the median drawing work of the runs fits in one frame.
#[must_use]
pub fn frame_work_within_budget(runs_micros: &[u64]) -> bool {
    median(runs_micros).is_some_and(|value| value <= FRAME_WORK_BUDGET_MICROS)
}

/// Whether the median time until the target is on screen is at most one
/// frame late.
#[must_use]
pub fn on_screen_within_budget(runs_micros: &[u64]) -> bool {
    median(runs_micros).is_some_and(|value| value <= ON_SCREEN_BUDGET_MICROS)
}

#[cfg(test)]
mod tests {
    use super::{
        FRAME_WORK_BUDGET_MICROS, MIN_TRIM_RELEASE_BYTES, ON_SCREEN_BUDGET_MICROS,
        RUNS_PER_FIXTURE, X11_PSS_BUDGET_BYTES, frame_work_within_budget, median,
        on_screen_within_budget, pss_within_budget, trim_released_memory,
    };

    #[test]
    fn the_budget_values_are_25_mib_16_6_ms_33_3_ms_and_5_runs() {
        assert_eq!(X11_PSS_BUDGET_BYTES, 26_214_400);
        assert_eq!(FRAME_WORK_BUDGET_MICROS, 16_600);
        assert_eq!(ON_SCREEN_BUDGET_MICROS, 33_300);
        assert_eq!(RUNS_PER_FIXTURE, 5);
        assert_eq!(MIN_TRIM_RELEASE_BYTES, 262_144);
    }

    #[test]
    fn a_trim_counts_from_256_kib_given_back_in_the_median_run() {
        let before = [20_000_000; 5];
        let at = before.map(|value| value - 262_144);
        let short = before.map(|value| value - 262_143);
        assert!(trim_released_memory(&before, &at));
        assert!(!trim_released_memory(&before, &short));
        // PSS that grew across the call gives back nothing.
        assert!(!trim_released_memory(
            &before,
            &before.map(|value| value + 4096)
        ));
        assert!(!trim_released_memory(&before, &at[..4]));
        assert!(!trim_released_memory(&[], &[]));
    }

    #[test]
    fn the_median_is_the_middle_run() {
        assert_eq!(median(&[5, 1, 4, 2, 3]), Some(3));
        assert_eq!(median(&[4, 1, 3, 2]), Some(2));
        assert_eq!(median(&[7]), Some(7));
        assert_eq!(median(&[]), None);
    }

    #[test]
    fn pss_passes_at_the_boundary_and_fails_one_byte_over() {
        let at = X11_PSS_BUDGET_BYTES;
        assert!(pss_within_budget(&[at, at, at, u64::MAX, u64::MAX]));
        assert!(!pss_within_budget(&[at + 1, at + 1, at + 1, 0, 0]));
        assert!(!pss_within_budget(&[]));
    }

    #[test]
    fn frame_work_passes_at_16_6_ms_and_fails_one_microsecond_over() {
        assert!(frame_work_within_budget(&[
            16_600,
            16_600,
            16_600,
            u64::MAX,
            0
        ]));
        assert!(!frame_work_within_budget(&[16_601, 16_601, 16_601, 0, 0]));
        assert!(!frame_work_within_budget(&[]));
    }

    #[test]
    fn on_screen_passes_at_33_3_ms_and_fails_one_microsecond_over() {
        assert!(on_screen_within_budget(&[
            33_300,
            33_300,
            33_300,
            u64::MAX,
            0
        ]));
        assert!(!on_screen_within_budget(&[33_301, 33_301, 33_301, 0, 0]));
        assert!(!on_screen_within_budget(&[]));
    }
}
