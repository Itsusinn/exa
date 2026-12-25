//! Real QUIC controls, conservative process updates and isolated graphical fixture.
use exa_client::network_client::{connect_endpoint, read_message, write_message};
use exa_client_core::voxel::Client3d;
use exa_protocol::*;
use exa_server::{
    industry_data::{ExchangeLedger, IndustryArchive},
    network::{make_server_endpoint, serve_endpoint},
    process,
    voxel::VoxelWorld,
};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::sync::{oneshot, Mutex};

#[path = "support/online.rs"]
mod online;

#[path = "../../server/tests/support/units_fixture.rs"]
mod units_fixture;

#[path = "industry/units.rs"]
mod native;

struct Peer {
    _endpoint: quinn::Endpoint,
    connection: quinn::Connection,
    send: quinn::SendStream,
    model: Arc<Mutex<Client3d>>,
    reader: tokio::task::JoinHandle<()>,
    sequence: Arc<AtomicU32>,
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.connection.close(0u32.into(), b"unit test complete");
        self.reader.abort();
    }
}
impl Peer {
    async fn connect(address: std::net::SocketAddr, cert: Vec<u8>, identity: u8) -> Self {
        let (endpoint, connection) = connect_endpoint(address, cert).await.unwrap();
        let source = online::Connection::new();
        let (mut send, mut receive) = connection.open_bi().await.unwrap();
        write_message(
            &mut send,
            &ClientMessage::Login {
                version: PROTOCOL_VERSION,
                player_name: format!("Units {identity}"),
                player_uuid: [identity; 16],
            },
        )
        .await
        .unwrap();
        let model = Arc::new(Mutex::new(Client3d::default()));
        let received = model.clone();
        let sequence = Arc::new(AtomicU32::new(0));
        let received_sequence = sequence.clone();
        let reader = tokio::spawn(async move {
            while let Ok(message) = read_message(&mut receive).await {
                if let ServerMessage::World3d(frame) = &message {
                    received_sequence.fetch_max(frame.snapshot.seq, Ordering::Relaxed);
                }
                online::receive(&mut *received.lock().await, source, message);
            }
        });
        let peer = Self {
            _endpoint: endpoint,
            connection,
            send,
            model,
            reader,
            sequence,
        };
        peer.wait(|m| m.ready).await;
        peer
    }
    async fn wait(&self, condition: impl Fn(&Client3d) -> bool) {
        let result = tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                if condition(&*self.model.lock().await) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        })
        .await;
        if result.is_err() {
            let model = self.model.lock().await;
            let readings: Vec<_> = model
                .terrain
                .equipment
                .values()
                .filter(|d| d.kind.is_process_unit())
                .map(|d| (d.id, d.unit_enabled, &d.reading))
                .collect();
            panic!(
                "unit timeout: position={:?}, error={}, units={readings:?}, log={:?}",
                model.body.position, model.container_error, model.log
            );
        }
    }
    async fn send(&mut self, message: ClientMessage) {
        write_message(&mut self.send, &message).await.unwrap();
    }
    async fn teleport(&mut self, p: [f32; 3]) {
        tokio::time::sleep(Duration::from_millis(550)).await;
        self.send(ClientMessage::Chat3d {
            text: format!("/tp {} {} {}", p[0], p[1], p[2]),
        })
        .await;
        self.wait(|m| {
            exa_simulation::distance(m.body.position, p) < 0.02 && m.terrain.nearby_known(p)
        })
        .await;
    }
    async fn toggle(&mut self, id: u64, enabled: bool, request_id: u64) -> ClientMessage {
        let (stance, target) = match id {
            1 => ([1.5, 81.0, 13.5], [1.5, 82.0, 16.5]),
            2 => ([9.5, 81.0, 13.5], [8.0, 83.0, 16.5]),
            21 => ([24.5, 81.0, 13.5], [24.5, 81.5, 16.5]),
            _ => unreachable!(),
        };
        self.teleport(stance).await;
        let model = self.model.lock().await;
        let (yaw, pitch) = aim(model.body.position, target);
        let command = ClientMessage::Equipment(
            0,
            EquipmentCommand::SetUnitEnabled {
                request_id,
                id,
                revision: model.terrain.equipment[&id].revision,
                yaw,
                pitch,
                enabled,
            },
        );
        drop(model);
        self.send(command.clone()).await;
        self.wait(|m| {
            m.terrain
                .equipment
                .get(&id)
                .is_some_and(|d| d.unit_enabled == enabled)
        })
        .await;
        command
    }
}
fn aim(body: [f32; 3], point: [f32; 3]) -> (f32, f32) {
    let dx = point[0] - body[0];
    let dy = point[1] - body[1] - 1.58;
    let dz = point[2] - body[2];
    (
        dx.atan2(-dz).rem_euclid(std::f32::consts::TAU),
        dy.atan2(dx.hypot(dz)),
    )
}
fn facts(d: &Equipment) -> Equipment {
    let mut d = d.clone();
    d.reading = None;
    d
}
fn moles(d: &Equipment) -> f64 {
    d.contents.iter().map(|c| c.moles).sum()
}
fn totals(devices: &BTreeMap<u64, Equipment>) -> (BTreeMap<String, f64>, f64) {
    let mut amounts = BTreeMap::new();
    for d in devices.values() {
        for c in &d.contents {
            *amounts.entry(c.material.clone()).or_default() += c.moles;
        }
    }
    (
        amounts,
        devices.values().map(process::stored_energy_j).sum(),
    )
}
fn close(a: f64, b: f64) {
    assert!(
        (a - b).abs() <= 1e-7 * a.abs().max(b.abs()).max(1.0),
        "{a} != {b}"
    );
}
fn seed_world(path: &Path) -> VoxelWorld {
    let mut world = VoxelWorld::new(12345).unwrap();
    for x in (-32..64).step_by(16) {
        for z in (-32..64).step_by(16) {
            for y in (0..WORLD_HEIGHT).step_by(16) {
                if !world.terrain.blocks.contains_key(&[x, y, z]) {
                    assert!(world.terrain.apply_chunk([x, y, z], &vec![AIR; 4096]));
                }
            }
        }
    }
    for x in -32..64 {
        for z in -32..64 {
            world.terrain.set([x, 80, z], STONE);
            for y in 81..110 {
                world.terrain.set([x, y, z], AIR);
            }
        }
    }
    let mut devices = units_fixture::fixture([0, 81, 16]);
    for (id, amounts, t) in [
        (1, [1500.0, 1500.0], 330.0),
        (3, [7000.0, 7000.0], 330.0),
        (4, [200.0, 200.0], 320.0),
        (5, [200.0, 200.0], 310.0),
        (20, [7000.0, 7000.0], 330.0),
        (22, [7000.0, 7000.0], 330.0),
        (23, [7000.0, 7000.0], 330.0),
    ] {
        process::charge(devices.get_mut(&id).unwrap(), amounts, t).unwrap();
    }
    process::fill_water(devices.get_mut(&6).unwrap(), 4000.0, 365.0).unwrap();
    process::fill_water(devices.get_mut(&8).unwrap(), 4000.0, 300.0).unwrap();
    let occupied: std::collections::BTreeSet<_> = devices
        .values()
        .flat_map(exa_simulation::equipment::occupied_cells)
        .collect();
    for d in devices.values().filter(|d| {
        matches!(
            d.kind,
            EquipmentKind::Tank | EquipmentKind::Vessel | EquipmentKind::Condenser
        )
    }) {
        for x in d.origin[0]..d.origin[0] + d.size()[0] {
            for z in d.origin[2]..d.origin[2] + d.size()[2] {
                let p = [x, d.origin[1] - 1, z];
                if !occupied.contains(&p) {
                    world.terrain.set(p, STONE);
                }
            }
        }
    }
    let mut ledger = ExchangeLedger::default();
    for d in devices.values().filter(|d| !d.is_empty()) {
        if d.kind == EquipmentKind::Tank {
            ledger.injected_moles += moles(d);
            ledger.injected_energy_j += process::stored_energy_j(d);
        } else {
            let n = exa_server::thermo::amounts_from_materials(&d.contents).unwrap();
            for (a, b) in ledger.hydro_injected_moles.iter_mut().zip(n) {
                *a += b;
            }
            ledger.hydro_injected_energy_j += process::stored_energy_j(d);
        }
    }
    world.save(path).unwrap();
    let archive_path = std::fs::read_dir(path.with_extension("industry"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let old = exa_server::industry_data::read(&archive_path).unwrap();
    world.terrain.equipment.replace(devices);
    let archive = IndustryArchive::capture(
        &world.terrain,
        old.seed,
        old.last_update,
        old.generation,
        1,
        1000,
        ledger,
    )
    .unwrap();
    // This is the sole empty archive of a freshly generated isolated test world.
    std::fs::remove_file(&archive_path).unwrap();
    exa_server::industry_data::write_new(&archive_path, &archive).unwrap();
    VoxelWorld::load(path).unwrap()
}

#[tokio::test]
async fn industrial_units_conserve_sync_and_emit_graphics_fixture() {
    tokio::time::timeout(Duration::from_secs(180), async {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/industry-units-quic")
            .join(uuid::Uuid::new_v4().to_string());
        let path = folder.join("world3d.bin");
        let world = seed_world(&path);
        let initial = totals(&world.terrain.equipment);
        let initial_product = moles(&world.terrain.equipment[&5]);
        let initial_tee = [
            moles(&world.terrain.equipment[&22]),
            moles(&world.terrain.equipment[&23]),
        ];
        let manager = Arc::new(Mutex::new(world));
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
            let _ = stopped.await;
        }));
        let mut a = Peer::connect(address, cert.clone(), 197).await;
        let mut b = Peer::connect(address, cert, 198).await;
        a.teleport([1.5, 81.0, 13.5]).await;
        b.teleport([2.5, 81.0, 13.5]).await;
        a.wait(|m| m.terrain.equipment.contains_key(&21)).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(totals(&manager.lock().await.terrain.equipment), initial);
        a.toggle(1, true, 1).await;
        let start = a.toggle(2, true, 2).await;
        a.wait(|m| {
            m.terrain
                .equipment
                .get(&5)
                .is_some_and(|d| moles(d) > initial_product + 1e-7)
        })
        .await;
        b.wait(|m| {
            m.terrain
                .equipment
                .get(&5)
                .is_some_and(|d| moles(d) > initial_product + 1e-7)
        })
        .await;
        // Inputs and the other player's snapshots still progress during real property work.
        b.send(ClientMessage::Input3d {
            generation: 0,
            seq: 1,
            input: PlayerInput::default(),
        })
        .await;
        b.wait(|_| b.sequence.load(Ordering::Relaxed) >= 1).await;
        let revision = a.model.lock().await.terrain.equipment[&2].revision;
        a.send(start.clone()).await;
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(
            a.model.lock().await.terrain.equipment[&2].revision,
            revision
        );
        a.toggle(1, false, 3).await;
        a.toggle(2, false, 4).await;
        // An earlier request cannot restart a stopped unit or duplicate a control transaction.
        a.send(start).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!manager.lock().await.terrain.equipment[&2].unit_enabled);
        a.toggle(21, true, 5).await;
        a.wait(|m| {
            [22, 23].into_iter().zip(initial_tee).all(|(id, before)| {
                m.terrain
                    .equipment
                    .get(&id)
                    .is_some_and(|d| moles(d) > before + 1e-7)
            })
        })
        .await;
        a.toggle(21, false, 6).await;
        let (saved, ledger) = {
            let w = manager.lock().await;
            let final_totals = totals(&w.terrain.equipment);
            assert_eq!(
                initial.0.keys().collect::<Vec<_>>(),
                final_totals.0.keys().collect::<Vec<_>>()
            );
            for (key, amount) in &initial.0 {
                close(*amount, final_totals.0[key]);
            }
            close(initial.1 + w.industry_ledger().pump_work_j, final_totals.1);
            assert_eq!(w.industry_ledger().heat_added_j, 0.0);
            assert_eq!(w.industry_ledger().heat_removed_j, 0.0);
            for id in [6, 7, 8, 9] {
                assert!(w.terrain.equipment[&id]
                    .contents
                    .iter()
                    .all(|c| c.material == process::WATER_MATERIAL));
            }
            for id in [1, 3, 4, 5, 20, 22, 23] {
                assert!(w.terrain.equipment[&id]
                    .contents
                    .iter()
                    .all(|c| c.material != process::WATER_MATERIAL));
            }
            w.save(&path).unwrap();
            (
                w.terrain.equipment.values().map(facts).collect::<Vec<_>>(),
                w.industry_ledger().clone(),
            )
        };
        drop(a);
        drop(b);
        let _ = stop.send(());
        task.await.unwrap().unwrap();
        let restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(
            restored
                .terrain
                .equipment
                .values()
                .map(facts)
                .collect::<Vec<_>>(),
            saved
        );
        assert_eq!(*restored.industry_ledger(), ledger);
        assert!(restored
            .terrain
            .equipment
            .values()
            .all(|d| d.reading.is_none()));
        // A fresh stopped fixture makes every graphical test repeatable.
        let graphics = folder.join("graphics/world3d.bin");
        let _ = seed_world(&graphics);
        std::fs::write(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/industry-units-fixture-path.txt"),
            graphics.to_string_lossy().replace('\\', "/"),
        )
        .unwrap();
        println!("INDUSTRY_UNITS_FIXTURE={}", graphics.display());
    })
    .await
    .expect("bounded process unit integration test");
}
