//! The GTK renderer choice, made before GTK opens the display.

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
        );
        assert_eq!(before, after);
    }
}
