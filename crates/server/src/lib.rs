mod archive_io;
pub mod assembly;
pub mod chunk_data;
pub mod config;
pub mod entity_data;
pub mod frontier_data;
pub mod industry_data;
mod installation;
pub mod items;
pub mod network;
pub mod player_data;
pub mod recipes;
pub mod voxel;

// Keep existing host and client code on the original public module paths.
pub use exa_industry::{distillation, power, process, thermo};

#[cfg(test)]
fn test_dir(suite: &str) -> tempfile::TempDir {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(suite);
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}
