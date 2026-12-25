use super::*;
use crate::voxel::test_fixture::residents::{publish, walk};

#[test]
fn sleeping_then_moving_resident_closes_only_the_current_lane() {
    let (mut w, _rx) = world();
    let facts = publish(&mut w, [-2, -10], FurnitureKind::Toolbox);
    let side = if facts.start[0] == facts.end[0] { 0 } else { 2 };
    let yaw = if side == 0 { -FRAC_PI_2 } else { 0. };
    let input = PlayerInput {
        pickup: true,
        ..swing(yaw)
    };
    let lane = |cell: [i32; 3]| {
        let center = [cell[0] as f32 + 0.5, 32., cell[2] as f32 + 0.5];
        let mut feet = center;
        let mut at = center;
        feet[side] += 0.9;
        at[side] -= 0.9;
        (feet, at)
    };
    let (feet, at) = lane(facts.start);
    w.players.get_mut(&1).unwrap().character.body.position = feet;
    bag(&mut w, at, stone(4));
    drop_item(&mut w, at, tool());
    let enemy = zombie(&mut w, 9, at);
    // No patrol step since publication.
    w.action(1, input);
    assert_eq!(w.npcs.npc(enemy).actor.hp, 30);
    assert!(!markers(&w)[0].reachable);
    assert!(!w.collect_remains(1));
    assert_eq!(w.players[&1].character.inventory.revision, 0);
    assert_eq!(w.ground.items_for_test().clone().len(), 1);
    assert!(!w.survival_dirty);
    w.npcs.clear();
    walk(&mut w, facts, FEET);
    let (other_feet, other_at) = lane(facts.end);
    w.players.get_mut(&1).unwrap().character.body.position = other_feet;
    bag(&mut w, other_at, stone(7));
    let second = zombie(&mut w, 10, other_at);
    assert!(markers(&w).iter().all(|m| !m.reachable));
    w.action(1, input);
    assert_eq!(w.npcs.npc(second).actor.hp, 30);
    assert_eq!(w.players[&1].character.inventory.revision, 0);
    w.tick += 12;
    w.players.get_mut(&1).unwrap().character.body.position = feet;
    let first = zombie(&mut w, 9, at);
    let shown = markers(&w);
    assert!(shown.iter().any(|m| m.id == 1 && m.reachable));
    assert!(shown.iter().any(|m| m.id == 2 && !m.reachable));
    w.action(1, input);
    assert_eq!(w.npcs.npc(first).actor.hp, 20);
    assert_eq!(w.players[&1].character.inventory.slots[0], Some(stone(4)));
    w.action(1, pick());
    assert_eq!(w.players[&1].character.inventory.slots[1], Some(tool()));
    assert!(w.ground.items_for_test().is_empty());
}
