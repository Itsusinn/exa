use crate::voxel::{
    survivors::roster::ResidentRecord,
    test_fixture::residents::{
        facts, login, plank_floor, record, request, restore, roster, stack, supply, Peer, SEED,
    },
    *,
};
use exa_model::community::{Faction, Good};
use exa_protocol::community::{Action, Holder, Panel, Phase, Request, Trade};
use exa_simulation::targeting::resident::Sight;

mod access;
mod lifecycle;
mod settlement;

const MEDIC: [f32; 3] = [-17.5, 15., -8.5];
const NEAR: [f32; 3] = [-15., 15., -8.5];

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

fn room(extra: Option<ResidentRecord>) -> (VoxelWorld, u32, Peer) {
    let map = plank_floor(-48..48, &[-16, 0], 14);
    let mut w = VoxelWorld::with_map(SEED, map).unwrap();
    w.spawn_sites = vec![[16., 15., -8.5], [19., 15., -8.5]];
    w.mode = GameMode::Survival;
    w.npcs.clear();
    w.ground.items_for_test_mut().clear();
    let first = record(Faction::ValleyAid, MEDIC);
    let id = first.patrol.identity.network_id;
    let mut residents = vec![first];
    residents.extend(extra);
    restore(&mut w, residents);
    let peer = login(&mut w, 1);
    face(&mut w, 1, NEAR, id);
    (w, id, peer)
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
