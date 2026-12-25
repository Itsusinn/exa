//! Reuse the two-peer column scenario without updating the legacy fixture pointer.
use super::*;
use std::fs;
#[path = "../support/circuit.rs"]
mod circuit;

fn directory() -> std::path::PathBuf {
    circuit::directory("EXA_COLUMN_RUN", "column")
}

#[tokio::test]
#[ignore = "Prepare fresh native column checkpoints using two real QUIC peers"]
async fn prepare() {
    let dir = directory();
    fs::create_dir(&dir).unwrap();
    column_scenario(Some(&dir)).await;
    fs::File::create_new(dir.join("ready")).unwrap();
}

#[test]
#[ignore = "Read the isolated column archive after native restart"]
fn stopped() {
    let dir = directory();
    let _locks = circuit::stopped(&dir);
    let source = VoxelWorld::load(&dir.join("source/world3d.bin")).unwrap();
    let live = VoxelWorld::load(&dir.join("live/world3d.bin")).unwrap();
    let a = &source.terrain.equipment;
    let b = &live.terrain.equipment;
    assert_eq!(a.len(), 11);
    assert_eq!(b.len(), 12);
    assert_eq!(source.industry_ledger(), live.industry_ledger());
    for (id, old) in a {
        assert_eq!(&b[id], old);
    }
    let feed = a.values().find(|v| v.origin == [-5, 84, 16]).unwrap();
    assert_eq!(feed.kind, EquipmentKind::Vessel);
    assert_eq!(feed.contents.len(), 2);
    assert!(feed.contents.iter().all(|c| c.moles == 20.));
    let master = a.values().find(|v| v.origin == [0, 81, 16]).unwrap();
    assert_eq!(master.size(), [2, 6, 2]);
    let built = b.values().find(|v| v.origin == [12, 81, 16]).unwrap();
    assert_eq!(built.kind, EquipmentKind::Column);
    assert!(!a.contains_key(&built.id) && built.revision > master.revision && built.is_empty());
    assert_eq!(
        built.column_design,
        Some(ColumnDesign {
            diameter: 3,
            ..Default::default()
        })
    );
    assert_eq!(built.size(), [3, 8, 3]);
    circuit::revisions(&dir, [master.revision, feed.revision, built.revision]);
    eprintln!(
        "Column {} restored, existing tower and 40 mol of charged feed unchanged",
        built.id
    );
}
