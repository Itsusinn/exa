//! Inspect the buffer bindings and replay the resource ledger, without a graphics API.
use anyhow::{ensure, Context, Result};
use exa_render_scene::Package;
use std::collections::BTreeSet;

fn main() -> Result<()> {
    let dir = std::env::args_os()
        .nth(1)
        .context("pass the scene directory")?;
    let package = Package::open(dir)?;
    let m = package.manifest();
    let mut live = BTreeSet::new();
    let mut bytes = 0;
    for f in &m.frames {
        for b in &f.batches {
            for &id in &b.upload {
                for &sid in &m.resources[id].surfaces {
                    let p = package.planes(sid).context("unknown surface")?;
                    // Separate Float32x3, Float32x3, Float32x2, optional Float32x4/Float32x2, Uint32.
                    bytes += p.positions.len()
                        + p.normals.len()
                        + p.uv.len()
                        + p.colors.len()
                        + p.uv2.len()
                        + p.indices.len();
                }
                ensure!(live.insert(id));
            }
            // A real host must also call b.accepts with its own completed IDs before this point.
            ensure!(b.visible.iter().all(|id| live.contains(id)));
            for id in &b.release {
                ensure!(live.remove(id));
            }
        }
    }
    for id in &m.close {
        ensure!(live.remove(id));
    }
    ensure!(live.is_empty());
    println!("{} planned transfer bytes {bytes}", package.fingerprint());
    Ok(())
}
