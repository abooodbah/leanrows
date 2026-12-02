#![deny(unsafe_code)]

//! Minimal pre-GTK Linux bootstrap crate isolating Edition 2024 `std::env::set_var`
//! calls and glibc `malloc_trim(0)` behind safe public entrypoints so `leanrows-core`
//! and `leanrows-app` can keep `#![forbid(unsafe_code)]`.

#[cfg(any(target_os = "linux", test))]
use std::ffi::OsString;
use std::fmt;
#[cfg(any(target_os = "linux", test))]
use std::fs::OpenOptions;
#[cfg(any(target_os = "linux", test))]
use std::path::Path;

/// Policy governing whether to force GTK's software Cairo path before display open.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RendererPolicy {
    /// Detect software-rendering signals before GTK loads Mesa/LLVM and apply
    /// `GSK_RENDERER=cairo` + `GDK_DEBUG=gl-disable,vulkan-disable` only when triggered.
    AutoSoftwareFallback,
    /// Unconditionally prefer `GSK_RENDERER=cairo` + `GDK_DEBUG=gl-disable,vulkan-disable`
    /// unless overridden by the caller's environment.
    ForceCairoNoGl,
}

/// Resulting renderer configuration state chosen by [`configure_pre_gtk_env`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RendererMode {
    /// Software fallback or forced Cairo-without-GL was applied to process env.
    CairoNoGl,
    /// Hardware DRM render node detected and no software signal active; GTK defaults kept.
    HardwareAuto,
    /// User already set `GSK_RENDERER` or `GDK_DEBUG`; environment left untouched.
    UserOverridePreserved,
    /// Non-Linux platform; GTK Linux bootstrap is not applicable.
    NotApplicable,
}

impl RendererMode {
    /// Stable lowercase identifier for diagnostic output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CairoNoGl => "CairoNoGl",
            Self::HardwareAuto => "HardwareAuto",
            Self::UserOverridePreserved => "UserOverridePreserved",
            Self::NotApplicable => "NotApplicable",
        }
    }
}

impl fmt::Display for RendererMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Reason why [`configure_pre_gtk_env`] chose its [`RendererMode`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SoftwareSignal {
    /// Hardware render device present and no software env override seen.
    None,
    /// `RendererPolicy::ForceCairoNoGl` was requested.
    ForcedPolicy,
    /// `LIBGL_ALWAYS_SOFTWARE` is `1` or `true`.
    LibglAlwaysSoftware,
    /// `GALLIUM_DRIVER` is `llvmpipe` or `softpipe`.
    GalliumSoftwareDriver,
    /// No readable `/dev/dri/renderD*` node was found.
    NoReadableRenderNode,
    /// Caller environment already set `GSK_RENDERER` or `GDK_DEBUG`.
    UserEnvPresent,
    /// Non-Linux target OS.
    NonLinux,
}

impl SoftwareSignal {
    /// Stable identifier for diagnostic output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::ForcedPolicy => "forced_policy",
            Self::LibglAlwaysSoftware => "libgl_always_software",
            Self::GalliumSoftwareDriver => "gallium_software_driver",
            Self::NoReadableRenderNode => "no_readable_render_node",
            Self::UserEnvPresent => "user_env_present",
            Self::NonLinux => "non_linux",
        }
    }
}

impl fmt::Display for SoftwareSignal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Decision returned by [`configure_pre_gtk_env`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RendererDecision {
    /// Effective mode selected for GTK startup.
    pub mode: RendererMode,
    /// Signal or policy that produced `mode`.
    pub signal: SoftwareSignal,
    /// Whether `GSK_RENDERER=cairo` should be / was written.
    pub set_gsk_renderer: bool,
    /// Whether `GDK_DEBUG=gl-disable,vulkan-disable` should be / was written.
    pub set_gdk_debug: bool,
}

impl RendererDecision {
    /// Returns `true` when GTK is configured for Cairo without GL/Vulkan probes.
    #[must_use]
    pub const fn is_cairo_no_gl(self) -> bool {
        matches!(self.mode, RendererMode::CairoNoGl)
    }
}

/// Inspects `policy`, software-rendering signals, and existing environment overrides,
/// applying `GSK_RENDERER=cairo` and `GDK_DEBUG=gl-disable,vulkan-disable` on Linux
/// before GTK opens the display or loads Mesa/LLVM.
///
/// Must be called as the first statement in `main()`, while the process is still
/// single-threaded and before initializing GTK, `GLib` worker threads, or X11/Wayland.
/// Never overwrites user-supplied `GSK_RENDERER` or `GDK_DEBUG` values.
#[must_use]
pub fn configure_pre_gtk_env(policy: RendererPolicy) -> RendererDecision {
    #[cfg(target_os = "linux")]
    {
        let decision = plan_decision(policy, Path::new("/dev/dri"), |key| std::env::var_os(key));
        apply_decision_env(decision);
        decision
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = policy;
        RendererDecision {
            mode: RendererMode::NotApplicable,
            signal: SoftwareSignal::NonLinux,
            set_gsk_renderer: false,
            set_gdk_debug: false,
        }
    }
}

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
fn apply_decision_env(decision: RendererDecision) {
    if !decision.set_gsk_renderer && !decision.set_gdk_debug {
        return;
    }
    // SAFETY: Caller invokes `configure_pre_gtk_env` as the first action in `main()`
    // before spawning any threads or calling `gtk_init` / `Application::run`.
    unsafe {
        if decision.set_gsk_renderer {
            std::env::set_var("GSK_RENDERER", "cairo");
        }
        if decision.set_gdk_debug {
            std::env::set_var("GDK_DEBUG", "gl-disable,vulkan-disable");
        }
    }
}

/// Returns freed heap arenas back to the OS via `malloc_trim(0)` on Linux GNU targets.
///
/// No-op on other targets.
pub fn trim_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // SAFETY: `malloc_trim(0)` is thread-safe in glibc and releases unused top/arena
        // pages without invalidating any live allocations.
        #[allow(unsafe_code)]
        unsafe {
            let _ = libc::malloc_trim(0);
        }
    }
}

#[cfg(any(target_os = "linux", test))]
fn has_nonempty_env<F>(get_env: &F, key: &str) -> bool
where
    F: Fn(&str) -> Option<OsString>,
{
    get_env(key).is_some_and(|value| !value.is_empty())
}

#[cfg(any(target_os = "linux", test))]
fn env_utf8_trimmed<F>(get_env: &F, key: &str) -> Option<String>
where
    F: Fn(&str) -> Option<OsString>,
{
    get_env(key)
        .and_then(|value| value.into_string().ok())
        .map(|s| s.trim().to_ascii_lowercase())
}

#[cfg(any(target_os = "linux", test))]
fn has_readable_render_node(dri_dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dri_dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let matches_prefix = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with("renderD"));
        if !matches_prefix {
            continue;
        }
        let mut opts = OpenOptions::new();
        opts.read(true);
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.custom_flags(libc::O_NONBLOCK);
        }
        if opts.open(entry.path()).is_ok() {
            return true;
        }
    }
    false
}

#[cfg(any(target_os = "linux", test))]
fn plan_decision<F>(policy: RendererPolicy, dri_dir: &Path, get_env: F) -> RendererDecision
where
    F: Fn(&str) -> Option<OsString>,
{
    if has_nonempty_env(&get_env, "GSK_RENDERER") || has_nonempty_env(&get_env, "GDK_DEBUG") {
        return RendererDecision {
            mode: RendererMode::UserOverridePreserved,
            signal: SoftwareSignal::UserEnvPresent,
            set_gsk_renderer: false,
            set_gdk_debug: false,
        };
    }

    match policy {
        RendererPolicy::ForceCairoNoGl => RendererDecision {
            mode: RendererMode::CairoNoGl,
            signal: SoftwareSignal::ForcedPolicy,
            set_gsk_renderer: true,
            set_gdk_debug: true,
        },
        RendererPolicy::AutoSoftwareFallback => {
            if let Some(val) = env_utf8_trimmed(&get_env, "LIBGL_ALWAYS_SOFTWARE")
                && (val == "1" || val == "true")
            {
                return RendererDecision {
                    mode: RendererMode::CairoNoGl,
                    signal: SoftwareSignal::LibglAlwaysSoftware,
                    set_gsk_renderer: true,
                    set_gdk_debug: true,
                };
            }

            if let Some(driver) = env_utf8_trimmed(&get_env, "GALLIUM_DRIVER")
                && (driver == "llvmpipe" || driver == "softpipe")
            {
                return RendererDecision {
                    mode: RendererMode::CairoNoGl,
                    signal: SoftwareSignal::GalliumSoftwareDriver,
                    set_gsk_renderer: true,
                    set_gdk_debug: true,
                };
            }

            if !has_readable_render_node(dri_dir) {
                return RendererDecision {
                    mode: RendererMode::CairoNoGl,
                    signal: SoftwareSignal::NoReadableRenderNode,
                    set_gsk_renderer: true,
                    set_gdk_debug: true,
                };
            }

            RendererDecision {
                mode: RendererMode::HardwareAuto,
                signal: SoftwareSignal::None,
                set_gsk_renderer: false,
                set_gdk_debug: false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::PathBuf;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(suffix: &str) -> Result<Self, std::io::Error> {
            let unique = format!("leanrows-bootstrap-test-{}-{suffix}", std::process::id());
            let dir = std::env::temp_dir().join(unique);
            if dir.exists() {
                std::fs::remove_dir_all(&dir)?;
            }
            std::fs::create_dir_all(&dir)?;
            Ok(Self(dir))
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn env_from(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), OsString::from(*v)))
            .collect();
        move |key: &str| map.get(key).cloned()
    }

    #[test]
    fn preserves_user_gsk_renderer_and_gdk_debug_verbatim() -> Result<(), Box<dyn std::error::Error>>
    {
        let dri = TempDirGuard::new("user-override")?;
        for env in [
            env_from(&[("GSK_RENDERER", "ngl")]),
            env_from(&[("GDK_DEBUG", "frames")]),
            env_from(&[("GSK_RENDERER", "vulkan"), ("GDK_DEBUG", "opengl")]),
        ] {
            for policy in [
                RendererPolicy::AutoSoftwareFallback,
                RendererPolicy::ForceCairoNoGl,
            ] {
                let d = plan_decision(policy, dri.path(), &env);
                assert_eq!(d.mode, RendererMode::UserOverridePreserved);
                assert_eq!(d.signal, SoftwareSignal::UserEnvPresent);
                assert!(!d.set_gsk_renderer);
                assert!(!d.set_gdk_debug);
                assert!(!d.is_cairo_no_gl());
            }
        }
        Ok(())
    }

    #[test]
    fn missing_or_empty_dri_triggers_cairo_nogl() -> Result<(), Box<dyn std::error::Error>> {
        let missing =
            std::env::temp_dir().join(format!("leanrows-missing-dri-{}", std::process::id()));
        let empty = TempDirGuard::new("empty-dri")?;
        std::fs::write(empty.path().join("card0"), b"stub")?;

        for path in [missing.as_path(), empty.path()] {
            let d = plan_decision(RendererPolicy::AutoSoftwareFallback, path, env_from(&[]));
            assert_eq!(d.mode, RendererMode::CairoNoGl);
            assert_eq!(d.signal, SoftwareSignal::NoReadableRenderNode);
            assert!(d.set_gsk_renderer);
            assert!(d.set_gdk_debug);
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_render_node_triggers_cairo_nogl() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::PermissionsExt as _;

        let dri = TempDirGuard::new("unreadable-dri")?;
        let node = dri.path().join("renderD128");
        std::fs::write(&node, b"")?;
        std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o000))?;
        let blocked_by_perms = std::fs::File::open(&node).is_err();

        let d = plan_decision(
            RendererPolicy::AutoSoftwareFallback,
            dri.path(),
            env_from(&[]),
        );
        let _ = std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o644));
        if blocked_by_perms {
            assert_eq!(d.mode, RendererMode::CairoNoGl);
            assert_eq!(d.signal, SoftwareSignal::NoReadableRenderNode);
        }
        Ok(())
    }

    #[test]
    fn readable_render_node_distinguishes_auto_vs_forced_policy()
    -> Result<(), Box<dyn std::error::Error>> {
        let dri = TempDirGuard::new("readable-dri")?;
        std::fs::write(dri.path().join("renderD128"), b"drm")?;

        let auto_decision = plan_decision(
            RendererPolicy::AutoSoftwareFallback,
            dri.path(),
            env_from(&[]),
        );
        assert_eq!(auto_decision.mode, RendererMode::HardwareAuto);
        assert_eq!(auto_decision.signal, SoftwareSignal::None);
        assert!(!auto_decision.set_gsk_renderer);
        assert!(!auto_decision.set_gdk_debug);

        let force_decision =
            plan_decision(RendererPolicy::ForceCairoNoGl, dri.path(), env_from(&[]));
        assert_eq!(force_decision.mode, RendererMode::CairoNoGl);
        assert_eq!(force_decision.signal, SoftwareSignal::ForcedPolicy);
        assert!(force_decision.set_gsk_renderer);
        assert!(force_decision.set_gdk_debug);
        Ok(())
    }

    #[test]
    fn software_env_signals_trigger_even_with_readable_render_node()
    -> Result<(), Box<dyn std::error::Error>> {
        let dri = TempDirGuard::new("sw-env-dri")?;
        std::fs::write(dri.path().join("renderD128"), b"drm")?;

        for pair in [
            ("LIBGL_ALWAYS_SOFTWARE", "1"),
            ("LIBGL_ALWAYS_SOFTWARE", "true"),
        ] {
            let d = plan_decision(
                RendererPolicy::AutoSoftwareFallback,
                dri.path(),
                env_from(&[pair]),
            );
            assert_eq!(d.mode, RendererMode::CairoNoGl);
            assert_eq!(d.signal, SoftwareSignal::LibglAlwaysSoftware);
        }

        for pair in [
            ("GALLIUM_DRIVER", "llvmpipe"),
            ("GALLIUM_DRIVER", "softpipe"),
        ] {
            let d = plan_decision(
                RendererPolicy::AutoSoftwareFallback,
                dri.path(),
                env_from(&[pair]),
            );
            assert_eq!(d.mode, RendererMode::CairoNoGl);
            assert_eq!(d.signal, SoftwareSignal::GalliumSoftwareDriver);
        }

        let d = plan_decision(
            RendererPolicy::AutoSoftwareFallback,
            dri.path(),
            env_from(&[
                ("GALLIUM_DRIVER", "radeonsi"),
                ("LIBGL_ALWAYS_SOFTWARE", "0"),
            ]),
        );
        assert_eq!(d.mode, RendererMode::HardwareAuto);
        assert_eq!(d.signal, SoftwareSignal::None);
        Ok(())
    }

    #[test]
    fn trim_heap_does_not_panic() {
        trim_heap();
    }
}
