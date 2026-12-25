use crate::voxel::{
    survivors::{
        patrol::Facts,
        roster::{External, ResidentRecord, Roster, Snapshot},
        Identity,
    },
    *,
};
use exa_model::{
    community::{Faction, Good, Stock},
    relief::Relief,
};
use exa_protocol::community::{Action, Holder, Panel, Phase, Request, Trade};
use exa_simulation::targeting::resident::Sight;

mod access;
mod lifecycle;
mod settlement;

const SEED: u64 = 12345;
const MEDIC: [f32; 3] = [-17.5, 15., -8.5];
const NEAR: [f32; 3] = [-15., 15., -8.5];
type Peer = mpsc::Receiver<ServerMessage>;

fn login(w: &mut VoxelWorld, id: u32) -> Peer {
    let (tx, rx) = mpsc::channel(64);
    w.register_profile(id, [id as u8; 16], format!("Visitor{id}"), tx)
        .unwrap();
    rx
}

fn roster(w: &VoxelWorld) -> &Roster {
    w.frontier.roster.as_ref().unwrap()
}

fn facts(w: &VoxelWorld, id: u32) -> Facts {
    roster(w).patrol(id).unwrap().facts()
}

fn face(w: &mut VoxelWorld, id: u32, feet: [f32; 3], target: u32) {
    let [x, _, z] = facts(w, target).position;
    let p = w.players.get_mut(&id).unwrap();
    p.character.body = Body {
        position: feet,
        grounded: true,
        ..Default::default()
    };
    p.character.yaw = (x - feet[0]).atan2(feet[2] - z);
    p.character.pitch = 0.;
}

// Synthetic v29 facts for deterministic lines of sight and contested stock.
// No commands below use a forged Access or a detached inventory.
fn record(faction: Faction, position: [f32; 3]) -> ResidentRecord {
    let start = position.map(|v| v.floor() as i32);
    let mut end = start;
    end[2] += 1;
    let ledger = Relief::new(Stock::new(faction), 0).unwrap().fields();
    ResidentRecord {
        patrol: Facts {
            identity: Identity::for_home(SEED, column_at(position), faction).unwrap(),
            start,
            end,
            position,
            yaw: 0.,
            outbound: true,
            wait_ticks: 0,
        },
        faction_id: faction as u8,
        revision: 1,
        created_at: 0,
        tick: 0,
        serial: 1,
        stock: ledger.stock.fields(),
        phase: ledger.phase,
    }
}

fn room(extra: Option<ResidentRecord>) -> (VoxelWorld, u32, Peer) {
    let mut map = Grid::unknown();
    for x in (-48..48).step_by(16) {
        for z in [-16, 0] {
            for y in (0..WORLD_HEIGHT).step_by(16) {
                assert!(map.apply_chunk([x, y, z], &[AIR; 4096]));
            }
            for i in x..x + 16 {
                for k in z..z + 16 {
                    map.set([i, 14, k], PLANK);
                }
            }
        }
    }
    let mut w = VoxelWorld::with_map(SEED, map).unwrap();
    w.spawn_sites = vec![[16., 15., -8.5], [19., 15., -8.5]];
    w.mode = GameMode::Survival;
    w.npcs.clear();
    w.ground.items_for_test_mut().clear();
    let first = record(Faction::ValleyAid, MEDIC);
    let id = first.patrol.identity.network_id;
    let mut residents = vec![first];
    residents.extend(extra);
    w.frontier.roster = Some(
        Roster::restore(
            SEED,
            w.clock,
            &w.survival.lives,
            &Snapshot {
                seed: SEED,
                as_of: 0,
                residents,
                scores: vec![],
            },
            &w.terrain,
            External {
                other_entities: 0,
                taken: &|_, _| false,
                occupied: &|_| false,
            },
        )
        .unwrap(),
    );
    let peer = login(&mut w, 1);
    face(&mut w, 1, NEAR, id);
    (w, id, peer)
}

fn stack(good: Good, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: good.item_id().into(),
        quantity,
        instance: None,
    }
}

fn supply(w: &mut VoxelWorld, id: u32, faction: Faction) {
    let slots = &mut w.players.get_mut(&id).unwrap().character.inventory.slots;
    slots[9] = Some(stack(Good::Plank, 30));
    slots[10] = Some(stack(Good::Berries, 4));
    slots[11] = Some(stack(faction.relief(), 2));
}

fn request(w: &VoxelWorld, id: u32, action: Action) -> Request {
    let p = &w.players[&id];
    Request {
        player_id: id,
        generation: p.character.life.generation,
        request_id: w.community_receipt(id).map_or(1, |r| r.request_id + 1),
        yaw: p.character.yaw,
        pitch: p.character.pitch,
        action,
    }
}

fn run(w: &mut VoxelWorld, req: Request, success: bool) {
    let id = req.player_id;
    let before = w.players[&id].character.inventory.clone();
    let _ = w.take_survival_dirty();
    w.community_command(id, req);
    let r = w.community_receipt(id).unwrap();
    r.validate().unwrap();
    assert!(r.matches(&req));
    assert_eq!(r.success, success, "Unexpected dialogue request outcome");
    let changed = success && !matches!(req.action, Action::View { .. } | Action::Close { .. });
    assert_eq!(w.take_survival_dirty(), changed);
    if !changed || matches!(req.action, Action::Accept { .. }) {
        assert_eq!(w.players[&id].character.inventory, before);
    }
}

fn send(w: &mut VoxelWorld, id: u32, action: Action, success: bool) -> Request {
    let req = request(w, id, action);
    run(w, req, success);
    req
}

fn panel(w: &mut VoxelWorld, id: u32) -> Panel {
    let view = w.community_panel(id).unwrap();
    view.validate().unwrap();
    assert!(!w.take_survival_dirty());
    view
}

fn open(w: &mut VoxelWorld, id: u32, target: u32) -> Panel {
    send(w, id, Action::View { id: target }, true);
    let view = panel(w, id);
    assert_eq!(view.key.id, target);
    view
}

fn accept(view: Panel) -> Action {
    Action::Accept {
        panel: view.key,
        serial: view.serial,
    }
}

fn trade(view: Panel, offer: Trade, revision: u64) -> Action {
    Action::Trade {
        panel: view.key,
        offer,
        expected_inventory_revision: revision,
    }
}

fn deliver(view: Panel, revision: u64) -> Action {
    Action::Deliver {
        panel: view.key,
        serial: view.serial,
        expected_inventory_revision: revision,
    }
}
