use super::*;

#[test]
fn mismatched_frame_unseated_body_dead_or_unregistered_driver_are_rejected() {
    let mut w = road(GameMode::Survival);
    let _a = login(&mut w, 1);
    let b = login(&mut w, 2);
    put(&mut w, 1, [10., 4., 6.]);
    let id = assemble(&mut w);
    board(&mut w, id);
    let frame = actors(&w, 1);
    assert_eq!(frame[1].id, 2);
    let good = roundtrip(&w, 1, &frame);
    drop(b);
    assert!(w.players[&2].connection.tx.is_closed());
    assert_eq!(roundtrip(&w, 1, &frame), good);
    assert!(w.public_scene(1, &frame[..1]).is_err());
    let mut duplicate = frame.clone();
    duplicate.push(frame[1].clone());
    assert!(w.public_scene(1, &duplicate).is_err());
    for mutate in [
        |a: &mut Actor3d| a.id = 3,
        |a: &mut Actor3d| a.kind = 1,
        |a: &mut Actor3d| a.position[1] += 0.01,
        |a: &mut Actor3d| a.yaw = 0.,
        |a: &mut Actor3d| a.hp = 0,
        |a: &mut Actor3d| a.hp -= 1,
    ] {
        let mut stale = frame.clone();
        mutate(&mut stale[1]);
        assert!(w.public_scene(1, &stale).is_err());
    }
    // A consistent actor/body pair is insufficient if both miss the seat.
    w.players.get_mut(&2).unwrap().character.body.position[0] += 0.01;
    assert!(w.public_scene(1, &actors(&w, 1)).is_err());
    put(&mut w, 2, frame[1].position);
    w.players.get_mut(&2).unwrap().character.pitch = 1.51;
    assert!(w.public_scene(1, &frame).is_err());
    w.players.get_mut(&2).unwrap().character.pitch = 0.75;
    w.players.get_mut(&2).unwrap().character.life.generation += 1;
    assert!(w.public_scene(1, &frame).is_err());
    w.players.get_mut(&2).unwrap().character.life.generation -= 1;
    assert_eq!(scene(&w, 1), good);
    w.players
        .get_mut(&2)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    assert_eq!(w.players[&2].life_phase(), LifePhase::Fatal);
    assert_eq!(w.frontier.fleet.driven_by(2).unwrap().id, id);
    assert!(w.public_scene(1, &actors(&w, 1)).is_err());
    change(&mut w, id, Change::Leave(2));
    put(&mut w, 2, [8., 4., 6.]);
    w.end_life(2);
    assert!(w.awaiting_successor(2));
    assert!(w.frontier.fleet.driven_by(2).is_none());
    let parked = scene(&w, 1);
    assert_eq!(parked.vehicle(id.get()).unwrap().driver, None);
    // Reinsert an invalid driver through Fleet after retirement, without
    // depending on how death or disconnection normally clears a seat.
    board(&mut w, id);
    assert_eq!(w.players[&2].character.body.position, frame[1].position);
    assert!(w.awaiting_successor(2));
    assert!(w.public_scene(1, &actors(&w, 1)).is_err());
    w.players.remove(&2).unwrap();
    assert!(w.frontier.fleet.driven_by(2).is_some());
    assert!(w.public_scene(1, &frame).is_err());
    assert!(w.public_scene(1, &actors(&w, 1)).is_err());
}

#[test]
fn sandbox_profile_cannot_be_a_public_driver() {
    let mut w = road(GameMode::Sandbox);
    let _a = login(&mut w, 1);
    let _b = login(&mut w, 2);
    put(&mut w, 1, [10., 4., 6.]);
    let id = assemble(&mut w);
    assert!(w.frontier.roster.is_none());
    assert_eq!(w.players[&2].profile.uuid, Some([2; 16]));
    assert_eq!(scene(&w, 1).vehicle(id.get()).unwrap().driver, None);
    board(&mut w, id);
    let frame = actors(&w, 1);
    assert_eq!(
        frame[1].position,
        w.frontier
            .fleet
            .driven_by(2)
            .unwrap()
            .state
            .pose
            .driver_feet()
    );
    assert!(w.public_scene(1, &frame).is_err());
}

#[test]
fn driver_health_cannot_exceed_the_live_range_even_with_a_matching_actor() {
    let mut w = road(GameMode::Survival);
    let _a = login(&mut w, 1);
    let _b = login(&mut w, 2);
    let id = assemble(&mut w);
    board(&mut w, id);
    for hp in [1, 100] {
        w.players.get_mut(&2).unwrap().character.hp = hp;
        assert!(scene(&w, 1).vehicle(id.get()).unwrap().driver.is_some());
    }
    w.players.get_mut(&2).unwrap().character.hp = 101;
    assert!(w.public_scene(1, &actors(&w, 1)).is_err());
}

#[test]
fn driver_with_stale_death_cause_is_rejected_before_retirement() {
    let mut w = road(GameMode::Survival);
    let _a = login(&mut w, 1);
    let _b = login(&mut w, 2);
    let id = assemble(&mut w);
    board(&mut w, id);
    let frame = actors(&w, 1);
    assert!(roundtrip(&w, 1, &frame)
        .vehicle(id.get())
        .unwrap()
        .driver
        .is_some());
    w.players.get_mut(&2).unwrap().character.death_cause = Some(DeathCause::OutOfWorld);
    assert_eq!(w.players[&2].life_phase(), LifePhase::Alive);
    assert!(w.public_scene(1, &frame).is_err());
}

#[test]
fn identical_public_bytes_for_different_cargo_and_profile_keys() {
    fn capture(n: u8) -> Vec<u8> {
        let mut w = road(GameMode::Survival);
        let (tx, _peer) = mpsc::channel(4);
        w.register_profile(1, [n; 16], format!("Owner{n}"), tx)
            .unwrap();
        let _driver = login(&mut w, 2);
        let id = assemble(&mut w);
        let item = InventoryEntry {
            item_id: "exa:craft/stone_knife".into(),
            quantity: 1,
            instance: Some(ItemInstance {
                uuid: [n + 1; 16],
                durability: u32::from(n),
            }),
        };
        change(
            &mut w,
            id,
            Change::Deposit {
                slot: 5,
                item: item.clone(),
            },
        );
        board(&mut w, id);
        let rows = scene(&w, 1);
        assert_eq!(rows.vehicles().len(), 1);
        assert_eq!(w.frontier.fleet.get(id).unwrap().cargo[5], Some(item));
        let named = rmp_serde::to_vec_named(&rows).unwrap();
        let fields: serde_json::Value = rmp_serde::from_slice(&named).unwrap();
        assert_eq!(fields[0][0].as_object().unwrap().len(), 7);
        assert_eq!(fields[0][0]["driver"].as_object().unwrap().len(), 3);
        assert_eq!(fields[0][0]["target"].as_object().unwrap().len(), 2);
        named
    }
    assert_eq!(capture(7), capture(17));
}
