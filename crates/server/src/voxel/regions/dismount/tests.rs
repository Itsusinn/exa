use super::*;
use crate::player_data::PlayerData;
use exa_simulation::vehicle::drive;
use test_fixture::driving::{
    block_exits, board, car, exit, gas, knife, loaded_car, login, world, A, B, PARK, TOOL,
};
use test_fixture::residents;

mod disconnect;
mod obstacles;
mod rejection;
mod reopen;

fn directory() -> tempfile::TempDir {
    crate::test_dir("r7-c3b1-validation/worlds")
}

fn board_next_to_resident(w: &mut VoxelWorld) -> survivors::Candidate {
    let column = [-3, -10];
    let (staged, anchor) = residents::room(column, FurnitureKind::MedicalCabinet);
    let position = anchor.position;
    let plan = survivors::FirstExploration {
        mode: w.mode,
        seed: w.world_seed,
        column,
        spawn: w.spawn_sites.first().copied(),
        ..residents::plan(&w.terrain, &staged, &anchor)
    };
    let site = plan.candidates()[0];
    residents::admit(w.frontier.roster.as_mut().unwrap(), &plan, site, w.clock);
    w.terrain.blocks.extend(staged.blocks);
    w.containers.insert(position, anchor);
    w.towns = terrain::towns::Towns::new(w.world_seed, w.terrain.columns()).unwrap();

    let [px, py, pz] = site.position();
    // Keep the car on the side away from the furniture.
    let (dx, yaw) = if px < position[0] as f32 + 0.5 {
        (-1.05, 0.)
    } else {
        (1.05, std::f32::consts::PI)
    };
    let id = car(w, [px + dx, py, pz], yaw);
    board(w, id, 1);
    let pose = w.frontier.fleet.get(id).unwrap().state.pose;
    let empty = exa_simulation::vehicle::Neighborhood {
        map: &w.terrain,
        actors: &[],
        vehicles: &[],
    };
    assert!(distance(empty.exit(pose).unwrap(), site.position()) < 0.001);
    site
}

fn seated() -> VoxelWorld {
    let mut w = world();
    drop(login(&mut w, 1, A));
    let id = car(&mut w, PARK, 0.);
    board(&mut w, id, 1);
    w
}

fn projected(frame: &Checkpoint, uuid: [u8; 16]) -> [f32; 3] {
    let record = frame
        .players
        .players
        .iter()
        .find(|p| p.uuid == uuid)
        .unwrap();
    let (body, _) = record.restore().unwrap();
    assert!(body.grounded);
    assert_eq!(body.velocity, [0.; 3]);
    assert!(frame.walking.contains(&body.position));
    body.position
}

fn profile(w: &VoxelWorld, id: u32) -> PlayerData {
    let p = &w.players[&id];
    p.saved_data(p.profile.uuid.unwrap()).unwrap()
}

fn prepare_driver(w: &mut VoxelWorld) -> [u8; 16] {
    let p = w.players.get_mut(&1).unwrap();
    let personal = p.character.inventory.slots[0]
        .as_ref()
        .unwrap()
        .instance
        .unwrap()
        .uuid;
    p.character.inventory.selected = 2;
    p.character.hp = 83;
    p.character.yaw = 0.7;
    p.character.pitch = -0.23;
    personal
}
