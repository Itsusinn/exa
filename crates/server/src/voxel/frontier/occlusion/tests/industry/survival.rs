use super::*;
use survivors::patrol::{Facts, Local};

// A deterministic indoor column, with the same toolbox and seed as the
// gathering test. Let publication pick the patrol, then aim across its start.
fn room(w: &mut VoxelWorld) -> Facts {
    let mut staged = Grid::unknown();
    for y in (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize) {
        assert!(staged.apply_chunk([-32, y, -160], &[AIR; 4096]));
    }
    for x in -32..-16 {
        for z in -160..-144 {
            staged.set([x, 31, z], PLANK);
            staged.set([x, 36, z], BASALT);
        }
    }
    let anchor = ContainerSnapshot {
        position: [-24, 32, -152],
        revision: 0,
        items: vec![],
    };
    staged.set(
        anchor.position,
        FurnitureKind::Toolbox.block(FurnitureFacing::PosZ),
    );
    let column = [-2, -10];
    w.publish_residents(column, &staged, std::slice::from_ref(&anchor), None)
        .unwrap();
    let roster = w.frontier.roster.as_ref().unwrap();
    let id = roster.nearby([column])[0];
    let facts = roster.patrol(id).unwrap().facts();
    w.terrain.blocks.extend(staged.blocks);
    w.containers.insert(anchor.position, anchor);
    facts
}

fn move_off_ray(w: &mut VoxelWorld, f: Facts) {
    let id = f.identity.network_id;
    let viewer = w.players[&1].character.body.position;
    w.players.get_mut(&1).unwrap().character.body.position = FEET;
    for _ in 0..150 {
        w.advance_calendar().unwrap();
        let local = Local {
            grid: &w.terrain,
            players: &[(1, FEET)],
            others: &[],
            vehicles: &[],
        };
        let roster = w.frontier.roster.as_mut().unwrap();
        roster.step(id, w.tick, &local).unwrap();
        let now = roster.patrol(id).unwrap().facts();
        if !now.outbound {
            assert_eq!(now.position.map(|x| x.floor() as i32), f.end);
            w.players.get_mut(&1).unwrap().character.body.position = viewer;
            return;
        }
    }
    panic!("resident did not reach the other end");
}

#[test]
fn loading_checks_live_patrol_and_requires_a_roster_even_after_it_moves() {
    let (mut w, _rx) = world(GameMode::Survival);
    let f = room(&mut w);
    let side = if f.start[0] == f.end[0] { 0 } else { 2 };
    let mut origin = f.start;
    let mut viewer = f.position;
    // The start is at least two cells from the toolbox. Stay in adjacent
    // air and put the generator perpendicular to the reserved patrol lane.
    origin[side] += 1;
    viewer[side] -= 1.25;
    assert_eq!(w.terrain.get(origin), AIR);
    w.players.get_mut(&1).unwrap().character.body.position = viewer;
    seed(&mut w, EquipmentKind::Generator, origin);
    hold(&mut w, "exa:wood", 2);
    let (yaw, pitch) = sight(&w, 1, origin.map(|x| x as f32 + 0.5));
    let generation = w.players[&1].character.life.generation;
    let load = |request_id| {
        EquipmentCommand::Utility(UtilityRequest {
            player_id: 1,
            generation,
            request_id,
            id: 1,
            revision: 0,
            yaw,
            pitch,
            action: UtilityAction::LoadFuel {
                slot: 0,
                expected_inventory_revision: 0,
            },
        })
    };
    w.take_survival_dirty();
    no_commit(&mut w, |w| w.equipment_command(1, load(1)));
    let denied = w.players[&1].actions.utility_reply.clone().unwrap();
    assert_eq!(denied.request_id, 1);
    assert!(!denied.success);
    assert!(denied.message == HIDDEN, "Wrong obstruction response");
    move_off_ray(&mut w, f);
    no_commit(&mut w, |w| w.equipment_command(1, load(1)));
    assert_eq!(w.players[&1].actions.utility_reply.as_ref(), Some(&denied));
    let roster = w.frontier.roster.take().unwrap();
    no_commit(&mut w, |w| w.equipment_command(1, load(2)));
    let missing = w.players[&1].actions.utility_reply.clone().unwrap();
    assert_eq!(missing.request_id, 2);
    assert!(!missing.success);
    assert!(missing.message == HIDDEN, "Wrong obstruction response");
    w.frontier.roster = Some(roster);
    w.take_survival_dirty();
    no_commit(&mut w, |w| w.equipment_command(1, load(2)));
    assert_eq!(w.players[&1].actions.utility_reply.as_ref(), Some(&missing));
    accept(&mut w, load(3));
    let reply = w.players[&1].actions.utility_reply.clone().unwrap();
    assert!(reply.success);
    assert_eq!(reply.request_id, 3);
    assert!(w.take_survival_dirty());
    let bag = &w.players[&1].character.inventory;
    assert_eq!(bag.revision, 1);
    assert_eq!(bag.slots[0].as_ref().unwrap().quantity, 1);
    let fuel = exa_model::utility::fuel_millijoules("exa:wood").unwrap();
    assert_eq!(
        w.terrain.equipment[&1].utility,
        Some(UtilityInventory::Fuel(fuel))
    );
    assert_eq!(w.industry.ledger().utility.fuel_loaded_mj, fuel);
    assert_eq!(w.terrain.equipment[&1].revision, 1);
    assert!(w.industry.ledger().valid_for(w.terrain.equipment.values()));
    w.tick += 6;
    no_commit(&mut w, |w| w.equipment_command(1, load(3)));
    assert_eq!(w.players[&1].actions.utility_reply.as_ref(), Some(&reply));
}
