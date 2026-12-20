//! CPU-only comparison. Neither host is started.
#[path = "compare/mod.rs"]
mod comparison;
use anyhow::{bail, ensure, Result};
use exa_render_scene::Package;
use std::path::Path;

fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let [dir, sha, gd, wg, mode, dest, extra @ ..] = args.as_slice() else {
        bail!("usage: compare PACKAGE SCENE_SHA256 GODOT_OUT WGPU_OUT capture|no-readback|probe|window|window-check NEW_OUTPUT [--b4-log STDOUT_LOG]");
    };
    let b4_log = match extra {
        [] => None,
        [flag, file]
            if flag == "--b4-log" && matches!(mode.as_str(), "capture" | "no-readback") =>
        {
            Some(Path::new(file))
        }
        _ => bail!("unexpected arguments"),
    };
    ensure!(
        matches!(
            mode.as_str(),
            "capture" | "no-readback" | "probe" | "window" | "window-check"
        ),
        "invalid mode"
    );
    let p = Package::open_expected(dir, sha)?;
    let out = comparison::output(
        Path::new(dest),
        &[Path::new(dir), Path::new(gd), Path::new(wg)],
    )?;
    comparison::verify(
        &p,
        Some(Path::new(gd)),
        Some(Path::new(wg)),
        mode,
        b4_log,
        &out,
    )
}
