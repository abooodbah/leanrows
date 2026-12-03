//! Runs without the test harness, so the process has one thread, as `main`
//! does before GTK starts, and `configure_pre_gtk_env` may write the
//! environment.

use leanrows_linux_bootstrap::{RendererMode, RendererPolicy, configure_pre_gtk_env};

fn main() {
    match run() {
        Ok(summary) => println!("pre_gtk_env: {summary}"),
        Err(message) => {
            eprintln!("pre_gtk_env failed: {message}");
            std::process::exit(1);
        }
    }
}

fn user_value(key: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(key).filter(|value| !value.is_empty())
}

fn check(condition: bool, message: &str) -> Result<(), String> {
    if condition {
        Ok(())
    } else {
        Err(message.to_owned())
    }
}

fn run() -> Result<&'static str, String> {
    let user_set = user_value("GSK_RENDERER").is_some() || user_value("GDK_DEBUG").is_some();

    let gpu = configure_pre_gtk_env(RendererPolicy::Gpu);
    if !cfg!(target_os = "linux") {
        check(
            gpu.mode == RendererMode::NotApplicable && !gpu.applied,
            "off Linux the decision is not applicable and writes nothing",
        )?;
        let forced = configure_pre_gtk_env(RendererPolicy::ForceCairoNoGl);
        check(
            forced.mode == RendererMode::NotApplicable && !forced.applied,
            "off Linux the default policy writes nothing either",
        )?;
        return Ok("not Linux, nothing written");
    }
    if user_set {
        let forced = configure_pre_gtk_env(RendererPolicy::ForceCairoNoGl);
        check(
            forced.mode == RendererMode::UserOverride && !forced.applied,
            "a renderer the user set is kept",
        )?;
        return Ok("user variables kept");
    }

    check(
        gpu.mode == RendererMode::GtkDefault && !gpu.applied,
        "--gpu leaves the environment to GTK",
    )?;
    check(
        user_value("GSK_RENDERER").is_none() && user_value("GDK_DEBUG").is_none(),
        "--gpu wrote a renderer variable",
    )?;

    let forced = configure_pre_gtk_env(RendererPolicy::ForceCairoNoGl);
    check(
        forced.mode == RendererMode::CairoNoGl,
        "the default policy is Cairo without GL",
    )?;
    check(forced.applied, "one thread, so the environment is written")?;
    check(
        std::env::var_os("GSK_RENDERER").as_deref() == Some("cairo".as_ref()),
        "GSK_RENDERER is cairo",
    )?;
    check(
        std::env::var_os("GDK_DEBUG").as_deref() == Some("gl-disable,vulkan-disable".as_ref()),
        "GDK_DEBUG turns GL and Vulkan off",
    )?;

    let again = configure_pre_gtk_env(RendererPolicy::ForceCairoNoGl);
    check(
        again.mode == RendererMode::UserOverride && !again.applied,
        "a second call keeps the variables as they are",
    )?;
    Ok("Cairo without GL written")
}
