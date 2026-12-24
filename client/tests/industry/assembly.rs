//! Verify native pump reversal and tank placement against a stopped baseline.
use super::*;
use std::{fs, io::Write};

fn directory() -> std::path::PathBuf {
    circuit::directory("EXA_ASSEMBLY_RUN", "assembly")
}

#[tokio::test]
#[ignore = "Prepare two fresh exchanger checkpoints and separate operator identities"]
async fn prepare() {
    let dir = directory();
    fs::create_dir(&dir).unwrap();
    assembly_scenario(Some(&dir)).await;
    for name in ["inspector", "mechanic"] {
        write!(
            fs::File::create_new(dir.join(format!("live/{name}.uuid"))).unwrap(),
            "{}",
            uuid::Uuid::new_v4()
        )
        .unwrap();
    }
    fs::File::create_new(dir.join("ready")).unwrap();
}

#[test]
#[ignore = "Audit the restored four-tank report and the single new tank"]
fn stopped() {
    let dir = directory();
    let _locks = circuit::lock_files(
        &dir,
        [
            "world.bin.lock",
            "inspector.uuid.lock",
            "mechanic.uuid.lock",
        ],
    );
    let source = VoxelWorld::load(&dir.join("source/world.bin")).unwrap();
    let live = VoxelWorld::load(&dir.join("live/world.bin")).unwrap();
    assert_eq!(source.industry_ledger(), live.industry_ledger());
    let a = &source.terrain.equipment;
    let b = &live.terrain.equipment;
    assert_eq!(a.len(), 14);
    assert_eq!(b.len(), 15);
    for (id, old) in a {
        let mut expected = old.clone();
        if old.origin == [-3, 81, 16] {
            assert_eq!(old.kind, EquipmentKind::Pump);
            assert!(!old.pump_reversed && b[id].revision > old.revision + 1);
            expected.revision = b[id].revision;
        }
        assert_eq!(&expected, &b[id]);
    }
    let lookup = |origin| b.values().find(|d| d.origin == origin).unwrap();
    let hx = lookup([0, 81, 16]);
    let pump = lookup([-3, 81, 16]);
    let tank = lookup([8, 81, 27]);
    assert!(!a.contains_key(&tank.id) && tank.kind == EquipmentKind::Tank && tank.is_empty());
    assert_eq!(
        tank.tank_size,
        Some(TankSize {
            diameter: 4,
            height: 6
        })
    );
    assert_eq!(tank.size(), [4, 6, 4]);
    let report = exa_server::assembly::inspect(b, hx.id, 1);
    assert_eq!(report.status, AssemblyStatus::Complete);
    assert_eq!(report.lines[0].pump_id, Some(pump.id));
    circuit::revisions(&dir, [hx.revision, pump.revision, tank.revision]);
    eprintln!(
        "Restored inlet pump revision {}, new tank {}, four complete connections",
        pump.revision, tank.id
    );
}
