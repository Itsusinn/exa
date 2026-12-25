//! Reuse the two-peer race and verify the new return path against the original terrain.
use super::*;
use exa_server::process::{stored_energy_j, water_moles};
use std::fs;

fn directory() -> std::path::PathBuf {
    circuit::directory("EXA_PIPE_RUN", "pipe")
}

#[tokio::test]
#[ignore = "Create a fresh rising circuit with an active pump for EXA_PIPE_RUN"]
async fn prepare() {
    let root = directory();
    fs::create_dir(&root).unwrap();
    pipe_scenario(Some(&root)).await;
    fs::File::create_new(root.join("ready")).unwrap();
}

fn totals(world: &VoxelWorld) -> (f64, f64) {
    let tanks: Vec<_> = world
        .terrain
        .equipment
        .values()
        .filter(|d| d.kind == EquipmentKind::Tank)
        .collect();
    assert_eq!(tanks.len(), 2);
    let moles = tanks.iter().map(|d| water_moles(d)).sum::<f64>();
    assert!((moles - 6500. / 0.01801528).abs() < 1e-5);
    (moles, tanks.iter().map(|d| stored_energy_j(d)).sum())
}

#[test]
#[ignore = "Audit both routes, shared rack, tank inventory and pump work after shutdown"]
fn stopped() {
    let root = directory();
    let _locks = circuit::stopped(&root);
    let before = VoxelWorld::load(&root.join("source/world3d.bin")).unwrap();
    let after = VoxelWorld::load(&root.join("live/world3d.bin")).unwrap();
    let a = &before.terrain.equipment;
    let b = &after.terrain.equipment;
    let old = |origin| {
        a.values()
            .find(|d| d.origin == origin && d.kind != EquipmentKind::PipeRack)
            .unwrap()
    };
    let anchor = |origin, port| {
        let tank = old(origin);
        assert_eq!(tank.kind, EquipmentKind::Tank);
        PipeAnchor {
            id: tank.id,
            revision: tank.revision,
            port,
        }
    };
    let start = anchor([-21, 81, 16], 0);
    let end = anchor([-10, 83, 16], 1);
    let grid = &before.terrain;
    let cells = exa_simulation::pipe_route::plan(grid, start, end).unwrap();
    let ends = exa_simulation::pipe_route::validate(grid, start, end, &cells).unwrap();
    assert_eq!(b.len(), a.len() + cells.len());
    assert!(ends.iter().any(|p| p[0] / 2 != p[1] / 2));
    for (&origin, &pair) in cells.iter().zip(&ends) {
        let mut found = b
            .values()
            .filter(|d| d.origin == origin && !a.contains_key(&d.id));
        let pipe = found.next().unwrap();
        assert!(found.next().is_none() && pipe.kind == EquipmentKind::Pipe);
        assert_eq!(pipe.pipe_ends, Some(pair));
    }
    let rack = a
        .values()
        .find(|d| d.kind == EquipmentKind::PipeRack)
        .unwrap();
    let pipe = old(rack.origin);
    assert_eq!(pipe.kind, EquipmentKind::Pipe);
    assert!(pipe.pipe_ends.unwrap().iter().all(|f| f / 2 != 1));
    for (id, device) in a {
        let mut expected = device.clone();
        let new = &b[id];
        assert!(new.revision >= device.revision);
        expected.revision = new.revision;
        match device.kind {
            EquipmentKind::Tank => {
                expected.contents.clone_from(&new.contents);
                expected.internal_energy_j = new.internal_energy_j;
            }
            EquipmentKind::Pump => {
                assert!(device.enabled && new.revision > device.revision);
                expected.enabled = false;
            }
            EquipmentKind::Pipe | EquipmentKind::PipeRack => {}
            _ => panic!("Unexpected device in rising circuit"),
        }
        assert_eq!(new, &expected);
    }
    let pump = old([-19, 81, 16]);
    circuit::revisions(&root, [pump.id, start.id, end.id].map(|id| b[&id].revision));
    let (initial_mass, initial_energy) = totals(&before);
    let (mass, energy) = totals(&after);
    assert!((mass - initial_mass).abs() < 1e-5);
    let mut ledger = before.industry_ledger().clone();
    let work = after.industry_ledger().pump_work_j - ledger.pump_work_j;
    ledger.pump_work_j = after.industry_ledger().pump_work_j;
    assert_eq!(after.industry_ledger(), &ledger);
    let residual = energy - initial_energy - work;
    assert!(
        work > 0. && residual.abs() < 0.1,
        "Pump work {work} J, residual {residual} J"
    );
    eprintln!("Retained {} devices, {} new pipes, shared rack, 6500 L, work {work} J, residual {residual} J",a.len(),cells.len());
}
