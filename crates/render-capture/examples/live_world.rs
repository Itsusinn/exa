//! One new world per process. The only way to request an audit is on the
//! same pipe, after the isolated job has exited. No save path argument.
use anyhow::{ensure, Context, Result};
use exa_protocol::{GameMode, AIR, PLANK, STONE};
use exa_render_replay::CAPTURE_SEED;
use exa_server::{player_data, voxel::VoxelWorld};
use serde_json::json;
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

fn ordinary(path: &Path) -> Result<()> {
    let m = path.symlink_metadata()?;
    ensure!(
        !m.is_symlink() && (m.is_dir() || m.is_file()),
        "unexpected link"
    );
    #[cfg(windows)]
    {
        use std::os::windows::{fs::MetadataExt, io::AsRawHandle};
        ensure!(m.file_attributes() & 0x400 == 0, "reparse point");
        if m.is_file() {
            // FILE_STANDARD_INFO (FileStandardInfo = 1). Stable MetadataExt
            // does not expose the Windows link count.
            #[repr(C)]
            #[derive(Default)]
            struct Standard {
                allocation: i64,
                end: i64,
                links: u32,
                delete: u8,
                directory: u8,
            }
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetFileInformationByHandleEx(
                    file: std::os::windows::io::RawHandle,
                    class: i32,
                    buffer: *mut Standard,
                    len: u32,
                ) -> i32;
            }
            let file = File::open(path)?;
            let mut info = Standard::default();
            // SAFETY: owned open handle and writable ABI-sized output.
            let ok = unsafe {
                GetFileInformationByHandleEx(
                    file.as_raw_handle(),
                    1,
                    &mut info,
                    size_of::<Standard>() as u32,
                )
            };
            ensure!(ok != 0 && info.links == 1, "unverified file or hard link");
        }
    }
    #[cfg(unix)]
    if m.is_file() {
        use std::os::unix::fs::MetadataExt;
        ensure!(m.nlink() == 1, "hard link");
    }
    Ok(())
}
fn create(tag: &str) -> Result<PathBuf> {
    ensure!(
        tag.len() == 32 && tag.bytes().all(|c| c.is_ascii_hexdigit()),
        "expected 32 hex digits"
    );
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    ordinary(&target)?;
    let root = target.join(format!("r10-live-{tag}"));
    fs::create_dir(&root)?;
    fs::create_dir(root.join("user"))?;
    Ok(root)
}
fn inspect(path: &Path, save: &Path) -> Result<()> {
    ordinary(path)?;
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            inspect(&entry?.path(), save)?;
        }
    } else if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("bin"))
        && path != save
    {
        let mut magic = [0; 8];
        use io::Read;
        ensure!(
            File::open(path)?.read(&mut magic)? != 8 || &magic != b"DNG3D001",
            "extra world"
        );
    }
    Ok(())
}
fn check(root: &Path, done: bool) -> Result<()> {
    let user = root.join("user");
    let path = user.join("world3d.bin");
    inspect(root, &path)?;
    let world = VoxelWorld::load(&path)?;
    let ticks = world.clock().elapsed_ticks();
    ensure!(
        world.world_seed == CAPTURE_SEED
            && world.mode() == GameMode::Sandbox
            && (ticks > 0) == done
            && world.player_count() == 0,
        "wrong world"
    );
    let mut reference = exa_render_capture::target_world()?;
    for x in [15, 16] {
        if done {
            reference.terrain.set([x, 108, 8], AIR);
        }
        ensure!(
            world.terrain.get([x, 108, 8]) == if done { AIR } else { PLANK }
                && world.terrain.get([x, 107, 8]) == STONE,
            "target or support mismatch"
        );
        let origin = [x / 16 * 16, 96, 0];
        ensure!(
            world.terrain.chunk(origin) == reference.terrain.chunk(origin),
            "unrelated edit in target section"
        );
    }
    let files = fs::read_dir(path.with_extension("players"))?.collect::<io::Result<Vec<_>>>()?;
    ensure!(files.len() == 1, "expected one player archive");
    let archive = player_data::read(&files[0].path())?;
    let identity = user.join("client.uuid");
    let mut player = None;
    if done {
        let [p] = archive.players.as_slice() else {
            anyhow::bail!("expected exactly one player")
        };
        let uuid = Uuid::parse_str(fs::read_to_string(identity)?.trim())?;
        let (_, inventory) = p.restore()?;
        let items = inventory.slots.iter().flatten().collect::<Vec<_>>();
        ensure!(
            p.uuid == *uuid.as_bytes()
                && items.len() == 1
                && items[0].item_id == "exa:plank"
                && items[0].quantity == 2,
            "inventory or UUID mismatch"
        );
        player = Some(uuid.to_string());
    } else {
        ensure!(
            !identity.try_exists()?
                && archive.players.is_empty()
                && world.terrain == reference.terrain,
            "dirty initial state"
        );
    }
    serde_json::to_writer_pretty(
        File::create_new(root.join(if done { "after.json" } else { "before.json" }))?,
        &json!({"seed":world.world_seed,"sandbox":true,"elapsed_ticks":ticks,"identity":player,"planks":if done{2}else{0},"sections_checked":2,
        "targets":[world.terrain.get([15,108,8]),world.terrain.get([16,108,8])],"supports":[world.terrain.get([15,107,8]),world.terrain.get([16,107,8])]}),
    )?;
    Ok(())
}
fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let [tag] = args.as_slice() else {
        anyhow::bail!("requires one new run ID")
    };
    let root = create(tag)?;
    exa_render_capture::target_world()?.save(&root.join("user/world3d.bin"))?;
    check(&root, false).context("preflight")?;
    println!("ready");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    ensure!(line.trim() == "audit", "job did not finish");
    check(&root, true).context("disk audit")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_fresh_directories() -> Result<()> {
        for tag in [
            "",
            "../save",
            r"C:\save",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa..",
        ] {
            assert!(create(tag).is_err());
        }
        let tag = Uuid::new_v4().simple().to_string();
        let root = create(&tag)?;
        assert!(create(&tag).is_err());
        let p = root.join("file");
        File::create_new(&p)?;
        fs::hard_link(&p, root.join("alias"))?;
        assert!(ordinary(&p).is_err());
        Ok(())
    }
}
