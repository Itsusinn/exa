use super::{PageRequest, PrivateSnapshot, PublicScene, Selection};
use crate::voxel::{
    fleet::VehicleId,
    survivors::Identity,
    test_fixture::residents::{
        facts, join, login, plank_floor, record, request, restore, Peer, SEED,
    },
    *,
};
use exa_model::community::{Faction, Good, Stock};
use exa_protocol::{
    community::{Action, Panel, Request, Resident},
    vehicle::{Driver, VehicleAction, VehicleRequest, VehicleSnapshot, VehicleTarget},
};

mod lifecycle;
mod pages;
mod selection;
mod workshop;

fn resident(index: i32) -> u32 {
    Identity::for_home(SEED, [index, 0], Faction::ValleyAid)
        .unwrap()
        .network_id
}

// Synthetic floor and restored patrols. Move players explicitly; all views,
// claims, trades and receipts come from the live world command paths.
fn room(count: i32) -> (VoxelWorld, Peer) {
    room_for(count, [1; 16])
}

fn room_for(count: i32, uuid: [u8; 16]) -> (VoxelWorld, Peer) {
    let grid = plank_floor(-16..count.max(4) * 16, &[-16, 0, 16, 32, 48], 6);
    let mut w = VoxelWorld::with_map(SEED, grid).unwrap();
    w.mode = GameMode::Survival;
    w.spawn_sites = vec![[16., 7., 20.], [19., 7., 20.]];
    w.npcs.clear();
    w.ground.items_for_test_mut().clear();
    let residents = (0..count)
        .map(|i| record(Faction::ValleyAid, [(i * 16 + 8) as f32 + 0.5, 7., 8.5]))
        .collect();
    restore(&mut w, residents);
    let peer = join(&mut w, 1, uuid);
    (w, peer)
}

// D1c1 fixture only. These worlds have no zombies and at most one local car.
fn players(w: &VoxelWorld, active_only: bool) -> Vec<Actor3d> {
    w.players
        .iter()
        .filter(|(_, p)| !active_only || p.life_phase() != LifePhase::AwaitingSuccessor)
        .map(|(&id, p)| Actor3d {
            id,
            kind: 0,
            position: p.character.body.position,
            yaw: p.character.yaw,
            hp: p.character.hp,
            max_hp: 100,
        })
        .collect()
}

fn scene(w: &VoxelWorld, id: u32) -> PublicScene {
    let position = w.players[&id].character.body.position;
    let [x, z] = column_at(position);
    let columns = (x - VIEW_RADIUS..=x + VIEW_RADIUS)
        .flat_map(|a| (z - VIEW_RADIUS..=z + VIEW_RADIUS).map(move |b| [a, b]));
    let roster = w.frontier.roster.as_ref().unwrap();
    let residents = roster
        .nearby(columns)
        .into_iter()
        .map(|id| {
            let f = roster.patrol(id).unwrap().facts();
            Resident {
                id,
                faction: f.identity.faction as u8,
                position: f.position,
                yaw: f.yaw,
                greeting: roster.greeting(id, w.tick),
            }
        })
        .collect();
    let vehicles = w
        .frontier
        .fleet
        .get(VehicleId::new(1).unwrap())
        .map(|v| {
            let driver = v.driver.map(|player_id| Driver {
                player_id,
                yaw: w.players[&player_id].character.yaw,
                pitch: w.players[&player_id].character.pitch,
            });
            VehicleSnapshot::new(
                VehicleTarget {
                    id: v.id.get(),
                    revision: v.revision,
                },
                v.state.pose.position(),
                v.state.pose.yaw(),
                v.state.speed_mm_s(),
                v.assembly,
                driver,
            )
            .unwrap()
        })
        .into_iter()
        .collect();
    let actors = players(w, false);
    let scene = PublicScene::new(vehicles, residents).unwrap();
    scene.validate_for(position, &actors).unwrap();
    scene
}

fn validate(w: &VoxelWorld, id: u32, public: &PublicScene, decoded: &PrivateSnapshot) {
    decoded
        .validate_for(
            id,
            w.players[&id].character.life.generation,
            w.clock.elapsed_ticks(),
            public,
            w.registry,
        )
        .unwrap();
}

fn read(w: &mut VoxelWorld, id: u32) -> PrivateSnapshot {
    let public = scene(w, id);
    let frame = w.private_snapshot(id, &public).unwrap().unwrap();
    let bytes = rmp_serde::to_vec(&frame).unwrap();
    let decoded: PrivateSnapshot = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(frame, decoded);
    validate(w, id, &public, &decoded);
    frame
}

fn page(player_id: u32, request_id: u64, after: Option<u32>) -> PageRequest {
    PageRequest {
        player_id,
        generation: 1,
        request_id,
        after,
    }
}

fn seek(w: &mut VoxelWorld, request: PageRequest) -> PrivateSnapshot {
    let bytes = rmp_serde::to_vec(&request).unwrap();
    let id = request.player_id;
    w.tracking_request(id, rmp_serde::from_slice(&bytes).unwrap())
        .unwrap();
    let frame = read(w, id);
    assert!(frame.echoes(&request));
    frame
}

fn stack(item: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: item.into(),
        quantity,
        instance: None,
    }
}

fn supply(w: &mut VoxelWorld) {
    test_fixture::residents::supply(w, 1, Faction::ValleyAid);
}

fn command(w: &mut VoxelWorld, id: u32, action: Action, success: bool) {
    let request = request(w, id, action);
    w.community_command(id, request);
    let r = w.community_receipt(id).unwrap();
    assert!(r.matches(&request));
    assert_eq!(r.success, success, "Unexpected personal request outcome");
}

fn view(w: &mut VoxelWorld, id: u32, target: u32) -> Panel {
    let [x, y, z] = facts(w, target).position;
    let p = w.players.get_mut(&id).unwrap();
    p.character.body = Body {
        position: [x + 2.5, y, z],
        grounded: true,
        ..Default::default()
    };
    p.character.yaw = -std::f32::consts::FRAC_PI_2;
    p.character.pitch = 0.;
    command(w, id, Action::View { id: target }, true);
    w.community_panel(id).unwrap()
}

fn accept(w: &mut VoxelWorld, id: u32, target: u32) {
    let panel = view(w, id, target);
    command(
        w,
        id,
        Action::Accept {
            panel: panel.key,
            serial: panel.serial,
        },
        true,
    );
}

fn deliver(w: &mut VoxelWorld, target: u32) {
    let panel = view(w, 1, target);
    let revision = w.players[&1].character.inventory.revision;
    command(
        w,
        1,
        Action::Deliver {
            panel: panel.key,
            serial: panel.serial,
            expected_inventory_revision: revision,
        },
        true,
    );
}

fn vehicle(w: &mut VoxelWorld, id: u32, action: VehicleAction, success: bool) {
    let p = &w.players[&id];
    let request = VehicleRequest {
        player_id: id,
        generation: p.character.life.generation,
        request_id: w.vehicle_result(id).map_or(1, |r| r.request_id + 1),
        yaw: p.character.yaw,
        pitch: p.character.pitch,
        action,
    };
    w.vehicle_command(id, request);
    let reply = w.vehicle_result(id).unwrap();
    assert_eq!(reply.request_id, request.request_id);
    assert_eq!(reply.success, success, "{request:?} -> {reply:?}");
}
