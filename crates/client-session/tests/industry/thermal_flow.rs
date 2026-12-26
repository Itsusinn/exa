//! Build a separate thermal circuit for the native inspection panel.
use super::{
    checkpoint, circuit,
    geometry::construction_pad,
    peer::{start_pair, Peer},
};
use exa_protocol::*;
use exa_server::process::{stored_energy_j, water_moles};
use exa_server::voxel::VoxelWorld;
use std::{collections::BTreeMap, fs, path::PathBuf, time::Duration};

fn directory() -> PathBuf {
    circuit::directory("EXA_THERMAL_FLOW_RUN", "thermal-flow")
}

#[tokio::test]
#[ignore = "Seed a new EXA_THERMAL_FLOW_RUN over loopback with two peers"]
async fn prepare() {
    let dir = directory();
    fs::create_dir(&dir).unwrap();
    scenario(Some(&dir)).await;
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
    let (_locks, source, live) = checkpoint::stopped(&dir, false);
    let revisions = [[0, 81, 16], [-2, 81, 16], [-2, 81, 18]].map(|origin| {
        live.terrain
            .equipment
            .values()
            .find(|d| d.origin == origin)
            .unwrap()
            .revision
    });
    circuit::revisions(&dir, revisions);
    verify(&source, &live);
}

async fn set_pumps(peer: &mut Peer, ids: &BTreeMap<(i32, i32), u64>, enabled: bool) {
    for (z, stand_z) in [(16, 13.5), (18, 21.5)] {
        peer.thermal_teleport([-1.5, 81.0, stand_z]).await;
        peer.configure(ids[&(-2, z)], enabled, 1.0, false).await;
    }
}

pub(super) async fn scenario(native: Option<&std::path::Path>) {
    tokio::time::timeout(Duration::from_secs(150), async {
        let world = construction_pad(-10..12, 10..29, 92);
        let (manager, server, mut first, mut second) = start_pair(world, [93, 94]).await;
        first.thermal_teleport([0.5, 81.0, 13.5]).await;
        second.thermal_teleport([8.5, 81.0, 24.5]).await;
        for count in 1..=2 {
            first.thermal_kit(count).await;
        }
        let mut ids = BTreeMap::new();
        for z in [16, 18] {
            let stand_z = if z == 16 { 13.5 } else { 21.5 };
            for (x, kind) in [
                (-4, EquipmentKind::Tank),
                (-2, EquipmentKind::Pump),
                (-1, EquipmentKind::Pipe),
                (2, EquipmentKind::Pipe),
                (3, EquipmentKind::Tank),
            ] {
                first
                    .thermal_teleport([x as f32 + 0.5, 81.0, stand_z])
                    .await;
                first.place(kind, 0, [x, 80, z]).await;
                ids.insert((x, z), first.placed_id([x, 81, z]).await);
            }
        }
        first.thermal_teleport([0.5, 81.0, 13.5]).await;
        first
            .place(EquipmentKind::HeatExchanger, 0, [0, 80, 16])
            .await;
        first
            .wait(|m| {
                m.terrain
                    .equipment
                    .values()
                    .any(|e| e.kind == EquipmentKind::HeatExchanger)
            })
            .await;
        let hx = first.device_of_kind(EquipmentKind::HeatExchanger).await.id;
        first.thermal_teleport([-5.5, 81.0, 25.5]).await;
        first.place(EquipmentKind::Vessel, 0, [-6, 80, 22]).await;
        first.wait_for_devices(12).await;
        let vessel = first.device_of_kind(EquipmentKind::Vessel).await.id;
        second.wait_for_devices(12).await;
        for (z, temperature) in [(16, 350.0), (18, 295.0)] {
            let stand_z = if z == 16 { 13.5 } else { 21.5 };
            for (x, liters) in [(-4, 4000), (3, 2000)] {
                first
                    .thermal_teleport([x as f32 + 1.0, 81.0, stand_z])
                    .await;
                let id = ids[&(x, z)];
                let device = first.device(id).await;
                first.point_at(&device).await;
                first
                    .thermal_command(
                        &format!("/industry fill {id} {liters} {temperature}"),
                        |m| {
                            let tank = &m.terrain.equipment[&id];
                            tank.revision > device.revision
                                && (exa_server::process::water_moles(tank)
                                    - f64::from(liters) / 0.01801528)
                                    .abs()
                                    < 1e-5
                        },
                    )
                    .await;
            }
        }
        first.thermal_teleport([-5.0, 81.0, 25.5]).await;
        let device = first.device(vessel).await;
        first.point_at(&device).await;
        first
            .thermal_command(&format!("/industry charge {vessel} 1000 1000 320"), |m| {
                let charged = &m.terrain.equipment[&vessel];
                charged.revision > device.revision && charged.contents.len() == 2
            })
            .await;
        first
            .wait(|m| {
                m.terrain.equipment[&vessel]
                    .reading
                    .as_ref()
                    .and_then(|r| r.thermal.as_ref())
                    .is_some_and(|r| r.quality == ReadingQuality::Available)
            })
            .await;
        let mixture = first.device(vessel).await;
        let phase = mixture.reading.as_ref().unwrap().thermal.as_ref().unwrap();
        for i in 0..2 {
            assert!((phase.liquid_moles[i] + phase.vapor_moles[i] - 1000.0).abs() < 1e-5);
        }
        assert!(phase.vapor_fraction.is_some_and(|v| v > 0.0 && v < 1.0));
        first.thermal_teleport([0.5, 81.0, 13.5]).await;
        first
            .configure_thermal(
                hx,
                ThermalSettings {
                    mode: HeatControlMode::Manual,
                    duty_fraction: 0.75,
                    target_temperature_k: 330.0,
                },
            )
            .await;
        set_pumps(&mut first, &ids, true).await;
        for peer in [&first, &second] {
            peer.wait(|m| {
                m.terrain.equipment[&hx]
                    .reading
                    .as_ref()
                    .and_then(|r| r.thermal.as_ref())
                    .is_some_and(|r| r.heat_w.abs() > 1.0)
            })
            .await;
        }
        let sample_tick = {
            let model = first.model.lock().await;
            let reading = model.terrain.equipment[&hx]
                .reading
                .as_ref()
                .unwrap()
                .thermal
                .as_ref()
                .unwrap();
            assert_eq!(reading.quality, ReadingQuality::Available);
            assert!(reading
                .inlet_temperature_k
                .iter()
                .chain(&reading.outlet_temperature_k)
                .all(Option::is_some));
            assert!(reading.flow_m3_s.iter().all(|q| q.abs() > 1e-9));
            reading.sampled_at_tick
        };
        first
            .wait(|m| {
                m.terrain.equipment[&hx]
                    .reading
                    .as_ref()
                    .and_then(|r| r.thermal.as_ref())
                    .is_some_and(|r| r.sampled_at_tick > sample_tick)
            })
            .await;
        // Independent stream inventories remain fixed in spite of energy transfer.
        {
            let world = manager.lock().await;
            for z in [16, 18] {
                let n: f64 = [-4, 3]
                    .into_iter()
                    .map(|x| {
                        exa_server::process::water_moles(&world.terrain.equipment[&ids[&(x, z)]])
                    })
                    .sum();
                assert!((n - 6000.0 / 0.01801528).abs() < 1e-5);
            }
            assert_eq!(world.terrain.equipment[&vessel].contents, mixture.contents);
        }
        first.thermal_teleport([0.5, 81.0, 13.5]).await;
        first
            .configure_thermal(
                hx,
                ThermalSettings {
                    mode: HeatControlMode::OutletTemperature,
                    duty_fraction: 1.0,
                    target_temperature_k: 340.0,
                },
            )
            .await;
        let revision = first.model.lock().await.terrain.equipment[&hx].revision;
        second.thermal_teleport([1.5, 81.0, 13.5]).await;
        let device = second.device(hx).await;
        let (yaw, pitch) = second.point_at(&device).await;
        second
            .send(ClientMessage::Equipment(
                0,
                EquipmentCommand::ConfigureThermal {
                    id: hx,
                    revision: revision - 1,
                    yaw,
                    pitch,
                    settings: ThermalSettings::default(),
                },
            ))
            .await;
        second.wait(|m| !m.container_error.is_empty()).await;
        assert_eq!(
            manager.lock().await.terrain.equipment[&hx]
                .thermal
                .as_ref()
                .unwrap()
                .mode,
            HeatControlMode::OutletTemperature
        );
        second.thermal_teleport([8.5, 81.0, 24.5]).await;
        set_pumps(&mut first, &ids, false).await;
        first
            .wait(|m| {
                m.terrain.equipment[&hx]
                    .reading
                    .as_ref()
                    .and_then(|r| r.thermal.as_ref())
                    .is_some_and(|r| r.heat_w.abs() < 1e-9)
            })
            .await;
        assert_eq!(
            first.model.lock().await.terrain.equipment[&hx]
                .reading
                .as_ref()
                .unwrap()
                .thermal
                .as_ref()
                .unwrap()
                .quality,
            ReadingQuality::NoFlow
        );
        checkpoint::round_trip(&*manager.lock().await, native, checkpoint::Scenario::Single);

        drop(first);
        drop(second);
        server.shutdown().await;
    })
    .await
    .expect("industrial thermal scenario timed out");
}
