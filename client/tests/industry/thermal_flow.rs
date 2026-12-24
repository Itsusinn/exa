//! Build a separate thermal circuit for the native inspection panel.
use super::*;
use exa_server::process::{stored_energy_j, water_moles};
use std::{fs, path::PathBuf};

fn directory() -> PathBuf {
    let value = std::env::var("EXA_THERMAL_FLOW_RUN").unwrap();
    let id = value.parse::<i64>().unwrap();
    assert!(id > 0 && id.to_string() == value);
    let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target");
    assert!(target.symlink_metadata().unwrap().is_dir());
    target.join(format!("r10-thermal-flow-{id}"))
}

#[tokio::test]
#[ignore = "Seed a new EXA_THERMAL_FLOW_RUN over loopback with two peers"]
async fn prepare() {
    let dir = directory();
    fs::create_dir(&dir).unwrap();
    thermal_scenario(Some(&dir)).await;
    fs::File::create_new(dir.join("ready")).unwrap();
}

fn totals(w: &VoxelWorld, z: i32) -> (f64, f64) {
    let tanks = [-4, 3].map(|x| {
        w.terrain
            .equipment
            .values()
            .find(|e| e.origin == [x, 81, z])
            .unwrap()
    });
    for t in tanks {
        assert_eq!(t.kind, EquipmentKind::Tank);
        assert_eq!(t.contents.len(), 1);
        assert!(water_moles(t) > 0.);
    }
    let moles = tanks.map(water_moles).into_iter().sum::<f64>();
    assert!((moles - 6000. / 0.01801528).abs() < 1e-5);
    (moles, tanks.map(stored_energy_j).into_iter().sum())
}

fn verify(before: &VoxelWorld, after: &VoxelWorld) {
    let a = &before.terrain.equipment;
    let b = &after.terrain.equipment;
    assert_eq!(a.len(), 12);
    assert_eq!(b.len(), a.len());
    let mut counts = [0; 5];
    for (id, old) in a {
        let new = &b[id];
        let mut expected = old.clone();
        assert!(new.revision >= old.revision && new.reading.is_none());
        expected.revision = new.revision;
        match old.kind {
            EquipmentKind::HeatExchanger => {
                counts[0] += 1;
                assert!(new.revision >= old.revision + 2);
                expected.thermal = Some(ThermalSettings {
                    mode: HeatControlMode::OutletTemperature,
                    duty_fraction: 0.7,
                    target_temperature_k: 340.,
                });
            }
            EquipmentKind::Pump => {
                counts[1] += 1;
                assert!(!old.enabled && new.revision >= old.revision + 2);
            }
            EquipmentKind::Tank => {
                counts[2] += 1;
                assert_ne!(old.contents, new.contents);
                expected.contents.clone_from(&new.contents);
                expected.internal_energy_j = new.internal_energy_j;
            }
            EquipmentKind::Vessel => {
                counts[3] += 1;
                assert_eq!(old.contents.len(), 2);
                for name in ["icheme:n_butane", "icheme:n_pentane"] {
                    assert!(old
                        .contents
                        .iter()
                        .any(|m| m.material == name && m.moles == 1000.));
                }
            }
            EquipmentKind::Pipe => counts[4] += 1,
            _ => panic!("Unexpected device in thermal circuit"),
        }
        assert_eq!(&expected, new);
    }
    assert_eq!(counts, [1, 2, 4, 1, 4]);
    let mut ledger = before.industry_ledger().clone();
    let work = after.industry_ledger().pump_work_j - ledger.pump_work_j;
    assert!(work > 0.);
    ledger.pump_work_j = after.industry_ledger().pump_work_j;
    assert_eq!(&ledger, after.industry_ledger());
    let [hot, cold] = [16, 18].map(|z| {
        let (mass, energy) = totals(before, z);
        let (next, stored) = totals(after, z);
        assert!((next - mass).abs() < 1e-5);
        stored - energy
    });
    assert!(hot < 0. && cold > 0.);
    let residual = hot + cold - work;
    assert!(residual.abs() < 0.1, "Energy residual {residual} J");
    eprintln!("Both streams retain 6000 L. Energy changes {hot} J and {cold} J, pump work {work} J, residual {residual} J");
}

#[test]
#[ignore = "Audit after native thermal operation, shutdown and reopen"]
fn stopped() {
    let dir = directory();
    for p in [&dir, &dir.join("source"), &dir.join("live")] {
        assert!(p.symlink_metadata().unwrap().is_dir());
    }
    assert!(dir.join("reopened").symlink_metadata().unwrap().is_file());
    let _locks = ["world3d.bin.lock", "operator.uuid.lock"].map(|name| {
        let f = fs::File::open(dir.join("live").join(name)).unwrap();
        assert_eq!(f.metadata().unwrap().len(), 0);
        f.try_lock().unwrap();
        f
    });
    let source = VoxelWorld::load(&dir.join("source/world3d.bin")).unwrap();
    let live = VoxelWorld::load(&dir.join("live/world3d.bin")).unwrap();
    let identity = fs::read_to_string(dir.join("live/operator.uuid")).unwrap();
    assert!(!uuid::Uuid::parse_str(identity.trim()).unwrap().is_nil());
    let revisions = [[0, 81, 16], [-2, 81, 16], [-2, 81, 18]].map(|origin| {
        live.terrain
            .equipment
            .values()
            .find(|d| d.origin == origin)
            .unwrap()
            .revision
    });
    let [hx, a, b] = revisions;
    assert_eq!(
        fs::read_to_string(dir.join("reopened")).unwrap(),
        format!("{hx} {a} {b}\n")
    );
    verify(&source, &live);
}
