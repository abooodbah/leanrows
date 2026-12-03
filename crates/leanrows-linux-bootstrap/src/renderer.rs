//! The GTK renderer choice, made before GTK opens the display.
//!
//! The app draws with Cairo and keeps GL and Vulkan off unless the user asks
//! for hardware drawing with `--gpu` or sets `GSK_RENDERER` or `GDK_DEBUG`
//! themselves. There is no automatic mode: on WSL it took the virtual `vgem`
//! render node for a GPU and used about 200 MiB.
//!
//! On X11 the Cairo default also sets `GSK_DEBUG=full-redraw`, unless the
//! user set `GSK_DEBUG`. Without it, a frame that redraws only the grid
//! (the toolbar, tabs and status strip around it unchanged) left an MIT-SHM
//! segment mapped for the life of the window under Xvfb, 2.5 MiB of PSS;
//! with it, no segment is mapped and each frame repaints the whole window.
//! Release builds of GTK 4.14.0 to 4.22.0 (the tags checked) read the flag;
//! 4.10 to 4.13 read it only in builds with debugging on.

use std::ffi::OsStr;
#[cfg(any(target_os = "linux", test))]
use std::ffi::OsString;
#[cfg(any(target_os = "linux", test))]
use std::path::Path;

/// The command-line flag that turns hardware drawing on.
pub const GPU_FLAG: &str = "--gpu";

/// What the application asks for, before the user's environment is read.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RendererPolicy {
    /// Cairo, with GL and Vulkan off. The default.
    #[default]
    ForceCairoNoGl,
    /// GTK's own choice, which may use the GPU (`--gpu`).
    Gpu,
}

impl RendererPolicy {
    /// Reads the policy from the program's arguments: `--gpu` anywhere
    /// before a `--` separator selects [`RendererPolicy::Gpu`].
    #[must_use]
    pub fn from_args<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        for arg in args {
            let arg = arg.as_ref();
            if arg == "--" {
                break;
            }
            if arg == GPU_FLAG {
                return Self::Gpu;
            }
        }
        Self::ForceCairoNoGl
    }
}

/// The renderer GTK will use.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RendererMode {
    /// `GSK_RENDERER=cairo` and `GDK_DEBUG=gl-disable,vulkan-disable`.
    CairoNoGl,
    /// `--gpu`: the environment is left alone and GTK chooses.
    GtkDefault,
    /// The user set `GSK_RENDERER` or `GDK_DEBUG`; both are left as they are.
    UserOverride,
    /// Not Linux: there is no GTK display to configure.
    NotApplicable,
}

impl RendererMode {
    /// A stable name for diagnostic output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CairoNoGl => "cairo-no-gl",
            Self::GtkDefault => "gtk-default",
            Self::UserOverride => "user-override",
            Self::NotApplicable => "not-applicable",
        }
    }
}

/// What [`configure_pre_gtk_env`] decided and did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RendererDecision {
    /// The renderer chosen.
    pub mode: RendererMode,
    /// Whether a `/dev/dri/renderD*` node exists. Reported for diagnosis
    /// only; it never changes `mode`.
    pub render_node_present: bool,
    /// Whether `GSK_RENDERER` and `GDK_DEBUG` were written. False when `mode`
    /// needs no write, and when the process already had more than one thread
    /// (writing the environment then is undefined behaviour).
    pub applied: bool,
    /// Whether `GSK_DEBUG=full-redraw` is part of the plan: `mode` is
    /// [`RendererMode::CairoNoGl`], the environment says GTK will open an
    /// X11 display, and the user did not set `GSK_DEBUG`. It is written only
    /// when `applied` is true.
    pub x11_full_redraw: bool,
}

/// Chooses the renderer and, for [`RendererMode::CairoNoGl`], writes
/// `GSK_RENDERER=cairo` and `GDK_DEBUG=gl-disable,vulkan-disable`, and on
/// X11 also `GSK_DEBUG=full-redraw`.
///
/// Call it first in `main`, before GTK, `GLib` or any other thread starts.
/// The environment is written only while the process has exactly one thread;
/// otherwise `applied` is false and nothing is written. A value the user set
/// for any of these variables is never overwritten.
#[must_use]
pub fn configure_pre_gtk_env(policy: RendererPolicy) -> RendererDecision {
    #[cfg(target_os = "linux")]
    {
        let mut decision =
            plan_decision(policy, Path::new("/dev/dri"), |key| std::env::var_os(key));
        if decision.mode == RendererMode::CairoNoGl && process_is_single_threaded() {
            write_cairo_env(decision.x11_full_redraw);
            decision.applied = true;
        }
        decision
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = policy;
        RendererDecision {
            mode: RendererMode::NotApplicable,
            render_node_present: false,
            applied: false,
            x11_full_redraw: false,
        }
    }
}

/// Whether GTK will open an X11 display, as far as the environment tells
/// before GTK starts: the first `GDK_BACKEND` entry is `x11`, or
/// `GDK_BACKEND` is unset, empty or `*` and `WAYLAND_DISPLAY` is unset or
/// empty.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn opens_x11<F>(get_env: &F) -> bool
where
    F: Fn(&str) -> Option<OsString>,
{
    let backend = get_env("GDK_BACKEND").unwrap_or_default();
    let backend = backend.to_string_lossy();
    let first = backend.split(',').next().unwrap_or_default();
    match first {
        "" | "*" => get_env("WAYLAND_DISPLAY").is_none_or(|value| value.is_empty()),
        other => other == "x11",
    }
}

/// Decides the renderer from the policy and the user's environment. `dri_dir`
/// is only listed for the diagnostic `render_node_present`.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn plan_decision<F>(
    policy: RendererPolicy,
    dri_dir: &Path,
    get_env: F,
) -> RendererDecision
where
    F: Fn(&str) -> Option<OsString>,
{
    let user_set = |key: &str| get_env(key).is_some_and(|value| !value.is_empty());
    let mode = if user_set("GSK_RENDERER") || user_set("GDK_DEBUG") {
        RendererMode::UserOverride
    } else {
        match policy {
            RendererPolicy::ForceCairoNoGl => RendererMode::CairoNoGl,
            RendererPolicy::Gpu => RendererMode::GtkDefault,
        }
    };
    let x11_full_redraw =
        mode == RendererMode::CairoNoGl && !user_set("GSK_DEBUG") && opens_x11(&get_env);
    RendererDecision {
        mode,
        render_node_present: has_render_node(dri_dir),
        applied: false,
        x11_full_redraw,
    }
}

#[cfg(any(target_os = "linux", test))]
fn has_render_node(dri_dir: &Path) -> bool {
    std::fs::read_dir(dri_dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("renderD"))
        })
    })
}

/// Whether the process has exactly one thread, from `/proc/self/task`.
#[cfg(target_os = "linux")]
fn process_is_single_threaded() -> bool {
    std::fs::read_dir("/proc/self/task").is_ok_and(|tasks| tasks.count() == 1)
}

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
fn write_cairo_env(x11_full_redraw: bool) {
    // SAFETY: `configure_pre_gtk_env` calls this only after
    // `process_is_single_threaded` saw exactly one thread, so no other thread
    // can read or write the environment at the same time. Only this thread
    // could start another, and it does not do so here.
    unsafe {
        std::env::set_var("GSK_RENDERER", "cairo");
        std::env::set_var("GDK_DEBUG", "gl-disable,vulkan-disable");
        if x11_full_redraw {
            std::env::set_var("GSK_DEBUG", "full-redraw");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    use super::{RendererMode, RendererPolicy, plan_decision};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> std::io::Result<Self> {
            let path = std::env::temp_dir()
                .join(format!("leanrows-renderer-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path)?;
            Ok(Self(path))
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), OsString::from(*value)))
            .collect();
        move |key| map.get(key).cloned()
    }

    #[test]
    fn the_policy_is_cairo_unless_gpu_comes_before_the_separator() {
        assert_eq!(RendererPolicy::default(), RendererPolicy::ForceCairoNoGl);
        let none: [&str; 0] = [];
        assert_eq!(
            RendererPolicy::from_args(none),
            RendererPolicy::ForceCairoNoGl
        );
        assert_eq!(
            RendererPolicy::from_args(["leanrows", "data.csv"]),
            RendererPolicy::ForceCairoNoGl
        );
        assert_eq!(
            RendererPolicy::from_args(["leanrows", "--gpu", "data.csv"]),
            RendererPolicy::Gpu
        );
        assert_eq!(
            RendererPolicy::from_args(["leanrows", "data.csv", "--gpu"]),
            RendererPolicy::Gpu
        );
        assert_eq!(
            RendererPolicy::from_args(["leanrows", "--", "--gpu"]),
            RendererPolicy::ForceCairoNoGl
        );
        assert_eq!(
            RendererPolicy::from_args(["leanrows", "--gpu=yes", "--GPU"]),
            RendererPolicy::ForceCairoNoGl
        );
    }

    /// No environment, a renderer the user set, and `--gpu`.
    #[test]
    fn the_policy_table_covers_no_env_a_user_renderer_and_gpu() {
        type Row = (
            RendererPolicy,
            &'static [(&'static str, &'static str)],
            RendererMode,
        );
        let missing = Path::new("/nonexistent/leanrows/dri");
        let table: [Row; 9] = [
            (RendererPolicy::ForceCairoNoGl, &[], RendererMode::CairoNoGl),
            (RendererPolicy::Gpu, &[], RendererMode::GtkDefault),
            (
                RendererPolicy::ForceCairoNoGl,
                &[("GSK_RENDERER", "ngl")],
                RendererMode::UserOverride,
            ),
            (
                RendererPolicy::Gpu,
                &[("GSK_RENDERER", "vulkan")],
                RendererMode::UserOverride,
            ),
            (
                RendererPolicy::ForceCairoNoGl,
                &[("GDK_DEBUG", "frames")],
                RendererMode::UserOverride,
            ),
            (
                RendererPolicy::ForceCairoNoGl,
                &[("GSK_RENDERER", "")],
                RendererMode::CairoNoGl,
            ),
            (
                RendererPolicy::ForceCairoNoGl,
                &[("GDK_DEBUG", "")],
                RendererMode::CairoNoGl,
            ),
            (
                RendererPolicy::ForceCairoNoGl,
                &[("LIBGL_ALWAYS_SOFTWARE", "0"), ("GALLIUM_DRIVER", "d3d12")],
                RendererMode::CairoNoGl,
            ),
            (
                RendererPolicy::Gpu,
                &[("LIBGL_ALWAYS_SOFTWARE", "1")],
                RendererMode::GtkDefault,
            ),
        ];
        for (policy, pairs, expected) in table {
            let decision = plan_decision(policy, missing, env(pairs));
            assert_eq!(decision.mode, expected, "{policy:?} {pairs:?}");
            assert!(!decision.applied, "planning never writes the environment");
            assert!(!decision.render_node_present);
        }
    }

    /// The WSL case: a `vgem` render node is present, and the renderer stays
    /// Cairo without GL. Only `--gpu` or the user's own variables change it.
    #[test]
    fn a_render_node_does_not_switch_the_renderer() -> std::io::Result<()> {
        let dri = TempDir::new("vgem")?;
        std::fs::write(dri.0.join("card0"), b"")?;
        std::fs::write(dri.0.join("renderD128"), b"")?;

        let forced = plan_decision(RendererPolicy::ForceCairoNoGl, &dri.0, env(&[]));
        assert_eq!(forced.mode, RendererMode::CairoNoGl);
        assert!(forced.render_node_present);

        let gpu = plan_decision(RendererPolicy::Gpu, &dri.0, env(&[]));
        assert_eq!(gpu.mode, RendererMode::GtkDefault);
        assert!(gpu.render_node_present);

        let empty = TempDir::new("no-render-node")?;
        std::fs::write(empty.0.join("card0"), b"")?;
        let no_node = plan_decision(RendererPolicy::ForceCairoNoGl, &empty.0, env(&[]));
        assert_eq!(no_node.mode, RendererMode::CairoNoGl);
        assert!(!no_node.render_node_present);
        Ok(())
    }

    /// `GSK_DEBUG=full-redraw` goes with Cairo on X11 only, and never over
    /// the user's own `GSK_DEBUG`. `DISPLAY=:99` is what `xvfb-run -a` sets
    /// first; `leanrows-wayland-0` is the socket the CI compositors open.
    #[test]
    fn full_redraw_is_planned_for_cairo_on_x11_without_a_user_gsk_debug() {
        type Row = (
            RendererPolicy,
            &'static [(&'static str, &'static str)],
            bool,
        );
        let cairo = RendererPolicy::ForceCairoNoGl;
        let missing = Path::new("/nonexistent/leanrows/dri");
        let table: [Row; 16] = [
            (cairo, &[], true),
            (cairo, &[("DISPLAY", ":99")], true),
            (
                cairo,
                &[("DISPLAY", ":0"), ("WAYLAND_DISPLAY", "leanrows-wayland-0")],
                false,
            ),
            (cairo, &[("WAYLAND_DISPLAY", "")], true),
            (
                cairo,
                &[
                    ("GDK_BACKEND", "x11"),
                    ("WAYLAND_DISPLAY", "leanrows-wayland-0"),
                ],
                true,
            ),
            (cairo, &[("GDK_BACKEND", "wayland")], false),
            (cairo, &[("GDK_BACKEND", "x11,wayland")], true),
            (
                cairo,
                &[
                    ("GDK_BACKEND", "wayland,x11"),
                    ("WAYLAND_DISPLAY", "leanrows-wayland-0"),
                ],
                false,
            ),
            (
                cairo,
                &[
                    ("GDK_BACKEND", "*"),
                    ("WAYLAND_DISPLAY", "leanrows-wayland-0"),
                ],
                false,
            ),
            (cairo, &[("GDK_BACKEND", "*")], true),
            (cairo, &[("GDK_BACKEND", "")], true),
            (cairo, &[("GSK_DEBUG", "renderer")], false),
            (cairo, &[("GSK_DEBUG", "")], true),
            (cairo, &[("GSK_RENDERER", "ngl")], false),
            (cairo, &[("GDK_DEBUG", "frames")], false),
            (RendererPolicy::Gpu, &[("DISPLAY", ":99")], false),
        ];
        for (policy, pairs, expected) in table {
            let decision = plan_decision(policy, missing, env(pairs));
            assert_eq!(decision.x11_full_redraw, expected, "{policy:?} {pairs:?}");
            assert!(!decision.applied, "planning never writes the environment");
        }
    }

    #[test]
    fn mode_names_are_stable() {
        assert_eq!(RendererMode::CairoNoGl.as_str(), "cairo-no-gl");
        assert_eq!(RendererMode::GtkDefault.as_str(), "gtk-default");
        assert_eq!(RendererMode::UserOverride.as_str(), "user-override");
        assert_eq!(RendererMode::NotApplicable.as_str(), "not-applicable");
    }

    /// The test harness runs tests on extra threads, so on Linux the
    /// environment must be left alone; elsewhere there is nothing to do.
    #[test]
    fn configure_writes_nothing_from_a_threaded_process() {
        let before = (
            std::env::var_os("GSK_RENDERER"),
            std::env::var_os("GDK_DEBUG"),
            std::env::var_os("GSK_DEBUG"),
        );
        let decision = super::configure_pre_gtk_env(RendererPolicy::ForceCairoNoGl);
        assert!(!decision.applied);
        if cfg!(target_os = "linux") {
            let expected = if before.0.as_ref().is_some_and(|v| !v.is_empty())
                || before.1.as_ref().is_some_and(|v| !v.is_empty())
            {
                RendererMode::UserOverride
            } else {
                RendererMode::CairoNoGl
            };
            assert_eq!(decision.mode, expected);
        } else {
            assert_eq!(decision.mode, RendererMode::NotApplicable);
        }
        let after = (
            std::env::var_os("GSK_RENDERER"),
            std::env::var_os("GDK_DEBUG"),
            std::env::var_os("GSK_DEBUG"),
        );
        assert_eq!(before, after);
    }
}
