#[cfg(feature = "compiler")]
mod compiler;
use anyhow::{bail, Result};
use exa_render_scene::{Key, Package};
#[cfg(feature = "compiler")]
use std::path::Path;

fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let package = match args.as_slice() {
        [cmd, path] if cmd == "verify" => Package::open(path)?,
        [cmd, path, expected] if cmd == "verify" => Package::open_expected(path, expected)?,
        #[cfg(feature = "compiler")]
        [cmd, a2, a3, path] if cmd == "compile" => {
            compiler::compile(Path::new(a2), Path::new(a3), Path::new(path))?;
            Package::open(path)?
        }
        _ => bail!("verify DIR [SCENE_SHA256] | compile A2 A3 NEW_DIR (requires compiler feature)"),
    };
    let m = package.manifest();
    let mut batches = 0;
    let mut uploaded = 0;
    let mut released = 0;
    for f in &m.frames {
        for (i, b) in f.batches.iter().enumerate() {
            let c = &b.coverage;
            batches += 1;
            uploaded += b.upload_triangles;
            released += b.release.len();
            println!("{}.{i} {} gate={:?} level={:?} near={} guard={} roots={} area={} received={} installed={} stale={} staged={} upload={} visible={} fallback={} release={} triangles={}",f.tick,f.name,f.gate,c.level,c.near_current,c.guard_current,c.roots_covered,c.covered_columns,c.received,c.uploaded,c.outdated,c.staged,b.upload.len(),b.visible.len(),b.fallback.len(),b.release.len(),b.visible_triangles);
        }
        if (129..=132).contains(&f.tick) {
            for &id in &f.batches.last().unwrap().visible {
                let r = &m.resources[id];
                if matches!(
                    r.key,
                    Key::Near {
                        origin: [0 | 16, 96, 0],
                        ..
                    }
                ) {
                    println!(
                        "edit tick={} id={id} {:?} surfaces={:?} triangles={}",
                        f.tick,
                        r.key,
                        r.surfaces,
                        m.triangles(id).unwrap()
                    );
                }
            }
        }
    }
    println!("verified CPU only sha256={} frames={} batches={batches} uploads={} empty={} surfaces={} uploaded_triangles={uploaded} released={} close={} bytes={} geometry_sha256={}",package.fingerprint(),m.frames.len(),m.resources.len(),m.resources.iter().filter(|r|r.surfaces.is_empty()).count(),m.surfaces.len(),released,m.close.len(),m.geometry_bytes,m.geometry_sha256);
    Ok(())
}
