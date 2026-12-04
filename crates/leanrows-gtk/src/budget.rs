//! The Linux memory and scroll budget on X11 and on Wayland, and the median
//! rule it is judged by.
//!
//! A scroll jump is judged in two parts. The drawing work for the frame
//! that shows the target must fit in one 60 Hz frame, and the target must be
//! on screen within the backend's limit. The wall clock alone is not the
//! gate: it includes the wait for the next frame of the 60 Hz clock, so a
//! jump that moves nothing already reads about 16.7 ms.

/// PSS after first paint and `trim_heap`, and again after the jumps and
/// back at the top, with the Cairo renderer on X11.
pub const X11_PSS_BUDGET_BYTES: u64 = 25 * 1024 * 1024;

/// The same two PSS readings under a Wayland compositor. GTK draws the
/// title bar itself there (client-side decorations), and the compositor
/// shares the window's buffers with the process, so the limit is higher.
pub const WAYLAND_PSS_BUDGET_BYTES: u64 = 35 * 1024 * 1024;

/// The display a measurement ran on, from the GDK display type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayBackend {
    X11,
    Wayland,
}

impl DisplayBackend {
    /// The backend of a GDK display type name, such as `GdkWaylandDisplay`.
    #[must_use]
    pub fn from_display_type(name: &str) -> Option<Self> {
        match name {
            "GdkX11Display" => Some(Self::X11),
            "GdkWaylandDisplay" => Some(Self::Wayland),
            _ => None,
        }
    }

    /// The backend a CI job names: `x11` or `wayland`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "x11" => Some(Self::X11),
            "wayland" => Some(Self::Wayland),
            _ => None,
        }
    }

    /// The name in the measure JSON and in a CI job.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::X11 => "x11",
            Self::Wayland => "wayland",
        }
    }

    /// The PSS limit for the two readings.
    #[must_use]
    pub const fn pss_budget_bytes(self) -> u64 {
        match self {
            Self::X11 => X11_PSS_BUDGET_BYTES,
            Self::Wayland => WAYLAND_PSS_BUDGET_BYTES,
        }
    }

    /// The limit from a jump's request until its target is on screen.
    #[must_use]
    pub const fn on_screen_budget_micros(self) -> u64 {
        match self {
            Self::X11 => X11_ON_SCREEN_BUDGET_MICROS,
            Self::Wayland => WAYLAND_ON_SCREEN_BUDGET_MICROS,
        }
    }

    /// Whether the trim after the jumps must give back
    /// [`MIN_TRIM_RELEASE_BYTES`]. On Wayland it is printed but not gated:
    /// on the 10M-row fixture mutter 46.2 gave back 0.07 MiB and kwin
    /// 5.27.11 0.14 MiB, with and without the bundled icons.
    #[must_use]
    pub const fn gates_trim_after_jumps(self) -> bool {
        matches!(self, Self::X11)
    }
}

/// The drawing work for the frame that shows a jump's target (from the
/// frame clock's before-paint to its after-paint) must fit in one 60 Hz
/// frame. Kept in microseconds so the boundary is an exact integer.
pub const FRAME_WORK_BUDGET_MICROS: u64 = 16_600;

/// From the jump request until the target is on screen under Wayland: at
/// most one frame late on a 60 Hz clock, that is two frame periods.
pub const WAYLAND_ON_SCREEN_BUDGET_MICROS: u64 = 33_300;

/// The same under Xvfb. The time is counted in whole frames of the 60 Hz
/// clock, and a jump that shows its target in the second frame reads from
/// about 30 to 35 ms there, so 33.3 ms failed jumps that were on time. 41.6
/// ms is two and a half frame periods: a jump shown in the second frame
/// passes, and one that needs a third frame, three periods or about 50 ms,
/// fails.
pub const X11_ON_SCREEN_BUDGET_MICROS: u64 = 41_600;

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

/// Whether the median PSS of the runs is within `limit` bytes.
#[must_use]
pub fn pss_within_budget(runs: &[u64], limit: u64) -> bool {
    median(runs).is_some_and(|value| value <= limit)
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

/// Whether the median time until the target is on screen is within
/// `limit` microseconds, the backend's [`DisplayBackend::on_screen_budget_micros`].
#[must_use]
pub fn on_screen_within_budget(runs_micros: &[u64], limit: u64) -> bool {
    median(runs_micros).is_some_and(|value| value <= limit)
}

#[cfg(test)]
mod tests {
    use super::{
        DisplayBackend, FRAME_WORK_BUDGET_MICROS, MIN_TRIM_RELEASE_BYTES, RUNS_PER_FIXTURE,
        WAYLAND_ON_SCREEN_BUDGET_MICROS, WAYLAND_PSS_BUDGET_BYTES, X11_ON_SCREEN_BUDGET_MICROS,
        X11_PSS_BUDGET_BYTES, frame_work_within_budget, median, on_screen_within_budget,
        pss_within_budget, trim_released_memory,
    };

    #[test]
    fn the_budget_values_are_25_mib_16_6_ms_41_6_and_33_3_ms_and_5_runs() {
        assert_eq!(X11_PSS_BUDGET_BYTES, 26_214_400);
        assert_eq!(FRAME_WORK_BUDGET_MICROS, 16_600);
        assert_eq!(X11_ON_SCREEN_BUDGET_MICROS, 41_600);
        assert_eq!(WAYLAND_ON_SCREEN_BUDGET_MICROS, 33_300);
        assert_eq!(RUNS_PER_FIXTURE, 5);
        assert_eq!(MIN_TRIM_RELEASE_BYTES, 262_144);
        assert_eq!(WAYLAND_PSS_BUDGET_BYTES, 36_700_160);
    }

    #[test]
    fn each_backend_has_its_limit_and_trim_rule() {
        assert_eq!(DisplayBackend::X11.pss_budget_bytes(), 26_214_400);
        assert_eq!(DisplayBackend::Wayland.pss_budget_bytes(), 36_700_160);
        assert_eq!(DisplayBackend::X11.on_screen_budget_micros(), 41_600);
        assert_eq!(DisplayBackend::Wayland.on_screen_budget_micros(), 33_300);
        assert!(DisplayBackend::X11.gates_trim_after_jumps());
        assert!(!DisplayBackend::Wayland.gates_trim_after_jumps());
    }

    #[test]
    fn backends_are_named_by_gdk_type_and_by_job() {
        assert_eq!(
            DisplayBackend::from_display_type("GdkX11Display"),
            Some(DisplayBackend::X11)
        );
        assert_eq!(
            DisplayBackend::from_display_type("GdkWaylandDisplay"),
            Some(DisplayBackend::Wayland)
        );
        assert_eq!(
            DisplayBackend::from_display_type("GdkBroadwayDisplay"),
            None
        );
        for backend in [DisplayBackend::X11, DisplayBackend::Wayland] {
            assert_eq!(DisplayBackend::from_name(backend.as_str()), Some(backend));
        }
        assert_eq!(DisplayBackend::X11.as_str(), "x11");
        assert_eq!(DisplayBackend::Wayland.as_str(), "wayland");
        assert_eq!(DisplayBackend::from_name("X11"), None);
        assert_eq!(DisplayBackend::from_name(""), None);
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
        for at in [X11_PSS_BUDGET_BYTES, WAYLAND_PSS_BUDGET_BYTES] {
            assert!(pss_within_budget(&[at, at, at, u64::MAX, u64::MAX], at));
            assert!(!pss_within_budget(&[at + 1, at + 1, at + 1, 0, 0], at));
            assert!(!pss_within_budget(&[], at));
        }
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
    fn on_screen_passes_at_41_6_ms_on_x11_and_33_3_ms_on_wayland_and_fails_one_microsecond_over() {
        for (backend, at) in [
            (DisplayBackend::X11, 41_600),
            (DisplayBackend::Wayland, 33_300),
        ] {
            let limit = backend.on_screen_budget_micros();
            assert!(on_screen_within_budget(&[at, at, at, u64::MAX, 0], limit));
            assert!(!on_screen_within_budget(
                &[at + 1, at + 1, at + 1, 0, 0],
                limit
            ));
            assert!(!on_screen_within_budget(&[], limit));
        }
    }
}
