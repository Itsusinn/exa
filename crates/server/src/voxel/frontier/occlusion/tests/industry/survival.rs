use super::*;
use crate::voxel::test_fixture::residents::{room, roster, walk};
use survivors::patrol::Facts;

fn publish_patrol(w: &mut VoxelWorld) -> Facts {
    let column = [-2, -10];
    let (staged, anchor) = room(column, FurnitureKind::Toolbox);
    w.publish_residents(column, &staged, std::slice::from_ref(&anchor), None)
        .unwrap();
    let roster = roster(w);
    let id = roster.nearby([column])[0];
    let facts = roster.patrol(id).unwrap().facts();
    w.terrain.blocks.extend(staged.blocks);
    w.containers.insert(anchor.position, anchor);
    facts
}

#[test]
fn loading_checks_live_patrol_and_requires_a_roster_even_after_it_moves() {
    let (mut w, _rx) = world(GameMode::Survival);
    let f = publish_patrol(&mut w);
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
    let viewer = w.players[&1].character.body.position;
    walk(&mut w, f, FEET);
    w.players.get_mut(&1).unwrap().character.body.position = viewer;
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
