//! CPU-only comparison. Neither host is started.
#[path = "compare/mod.rs"]
mod comparison;
use anyhow::{bail, ensure, Result};
use exa_render_scene::Package;
use std::path::Path;

fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let [dir, sha, gd, wg, mode, dest, extra @ ..] = args.as_slice() else {
        bail!("usage: compare PACKAGE SCENE_SHA256 GODOT_OUT WGPU_OUT|--godot-quality capture|no-readback|probe|window|window-check NEW_OUTPUT [--packed-terrain] [--b4-log STDOUT_LOG]");
    };
    if wg == "--godot-quality" {
        let profile = comparison::records::quality_mode(mode)?;
        ensure!(
            extra.is_empty() && Path::new(gd).join("../launch.json").is_file(),
            "expected single completed Godot launch"
        );
        let p = Package::open_expected(dir, sha)?;
        let root = Path::new(gd).join("../..");
        let run = comparison::records::parse(&std::fs::read_to_string(root.join("run.json"))?)?;
        comparison::records::fields(
            &run,
            &serde_json::json!({
                "passed":true,"paired":false,"order":[mode],"profile":comparison::records::PROFILE,
                "fingerprint":p.fingerprint(),"geometry_sha256":p.manifest().geometry_sha256,
                "adapter":comparison::records::result(Path::new(gd))?["graphics"]["adapter"]
            }),
        )?;
        ensure!(run.get("benchmark").is_none(), "benchmark not accepted");
        let out = comparison::output(Path::new(dest), &[Path::new(dir), &root])?;
        return comparison::verify(
            &p,
            Some(Path::new(gd)),
            None,
            profile,
            None,
            &out,
            Default::default(),
        );
    }
    let (layout, extra) = exa_render_wgpu::TerrainLayout::options(extra);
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
        layout,
    )
}
