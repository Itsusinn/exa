use super::*;

#[test]
fn movement_intent_interrupts_without_consuming_inventory_or_experience() {
    for case in ["move", "blocked", "jump", "miss", "fall", "spawn", "cancel"] {
        let (mut w, mut rx) = world();
        stock(&mut w, [stack(WOOD_ID, 1)]);
        if case == "spawn" {
            w.players.get_mut(&1).unwrap().character.body.position = [31.5, 7., 32.5];
        }
        if case == "blocked" {
            for y in 7..=9 {
                w.terrain.set([28, y, 31], STONE);
            }
            // Let the collision controller establish its own contact offset.
            for seq in 1..=3 {
                w.input(
                    1,
                    seq,
                    PlayerInput {
                        forward: 1.,
                        ..Default::default()
                    },
                )
                .unwrap();
                advance(&mut w, &mut rx, 1);
            }
        }
        advance(&mut w, &mut rx, 1);
        let action = last_tick(&mut w, &mut rx, PLANKS, None);
        let before = facts(&w);
        let pos = w.players[&1].character.body.position;
        match case {
            "spawn" => w.chat(1, "/spawn".into()).unwrap(),
            "fall" => {
                w.terrain.set([28, 6, 32], AIR);
            }
            "cancel" => {
                let event = submit(
                    &mut w,
                    CraftAction::Cancel {
                        action_id: action.action_id,
                    },
                );
                assert_eq!(event.status, CraftStatus::Interrupted);
            }
            _ => w
                .input(
                    1,
                    if case == "blocked" { 4 } else { 1 },
                    PlayerInput {
                        strafe: if case == "move" { 1. } else { 0. },
                        forward: if case == "blocked" { 1. } else { 0. },
                        attack: case == "miss",
                        jump: case == "jump",
                        ..Default::default()
                    },
                )
                .unwrap(),
        }
        advance(&mut w, &mut rx, 1);
        assert_ended(
            &w,
            if case == "cancel" { 2 } else { 1 },
            CraftStatus::Interrupted,
        );
        assert_eq!(facts(&w), before, "{case}");
        let player = &w.players[&1];
        match case {
            "spawn" => {
                assert_ne!(player.character.body.position, pos);
                assert!(
                    distance(player.character.body.position, w.spawn_position(1).unwrap()) < 0.01
                );
            }
            "move" => assert!(player.character.body.position[0] > pos[0]),
            "blocked" => assert!(
                distance(pos, player.character.body.position) < 0.001,
                "{pos:?} -> {:?}",
                player.character.body.position
            ),
            "jump" => assert!(
                player.character.body.position[1] > pos[1] && !player.character.body.grounded
            ),
            "fall" => assert!(
                player.character.body.position[1] < pos[1] && !player.character.body.grounded
            ),
            "miss" => assert_eq!(player.actions.attack_tick, w.tick),
            _ => {}
        }
    }
}

#[test]
fn final_step_mining_pickup_transfer_and_move_keep_their_own_inventory_changes() {
    let chest = [26, 7, 30];
    let stone = [28, 8, 30];
    for case in ["mine", "pickup", "transfer", "move", "select"] {
        let (mut w, mut rx) = world();
        stock(&mut w, [stack(WOOD_ID, 1)]);
        // Ground rows must already exist when the craft's first frame is sent.
        if case == "pickup" {
            w.ground.items_for_test_mut().push(GroundItem3d {
                id: 1,
                position: w.players[&1].character.body.position,
                item_id: STONE_ID.into(),
                instance: None,
            });
        }
        if case == "mine" {
            w.terrain.set(stone, STONE);
        }
        if case == "transfer" {
            w.players.get_mut(&1).unwrap().character.body.position = [26.5, 7., 32.];
            w.container_command(1, ContainerCommand::Open { position: chest });
            assert_eq!(w.players[&1].actions.open_container, Some(chest));
        }
        last_tick(&mut w, &mut rx, PLANKS, None);
        let mut expected = w.players[&1].character.inventory.clone();
        let count = w.restored_instances.registered_count();
        match case {
            "mine" => {
                w.edit_block(
                    1,
                    BlockEdit {
                        target: stone,
                        expected: STONE,
                        yaw: 0.,
                        pitch: 0.,
                        place: false,
                        slot: 0,
                        inventory_revision: 0,
                    },
                );
                assert_eq!(w.terrain.get(stone), AIR);
                expected.slots[1] = Some(stack(STONE_ID, 1));
            }
            "pickup" => {
                w.input(
                    1,
                    1,
                    PlayerInput {
                        pickup: true,
                        ..Default::default()
                    },
                )
                .unwrap();
                expected.slots[1] = Some(stack(STONE_ID, 1));
            }
            "transfer" => {
                w.container_command(
                    1,
                    ContainerCommand::Transfer {
                        position: chest,
                        revision: 0,
                        inventory_revision: 0,
                        slot: 0,
                        target: None,
                        quantity: 1,
                        deposit: true,
                    },
                );
                assert_eq!(w.containers[&chest].revision, 1);
                assert_eq!(w.containers[&chest].items, vec![stack(WOOD_ID, 1)]);
                expected.slots[0] = None;
            }
            "move" => {
                w.inventory_command(
                    1,
                    InventoryCommand::Move {
                        from: 0,
                        to: 4,
                        quantity: 1,
                        revision: 0,
                    },
                );
                expected.slots.swap(0, 4);
            }
            "select" => {
                w.inventory_command(1, InventoryCommand::Select { slot: 5 });
                assert_eq!(w.players[&1].character.inventory.revision, 0);
                expected.selected = 5;
                expected.slots[0] = Some(stack(PLANK_ID, 4));
            }
            _ => unreachable!(),
        }
        advance(&mut w, &mut rx, 1);
        let success = case == "select";
        assert_ended(
            &w,
            1,
            if success {
                CraftStatus::Success
            } else {
                CraftStatus::Interrupted
            },
        );
        expected.revision = 1;
        assert_eq!(w.players[&1].character.inventory, expected, "{case}");
        assert_eq!(
            w.players[&1]
                .character
                .progression
                .experience(Skill::Carpentry),
            if success { 2 } else { 0 }
        );
        assert_eq!(w.restored_instances.registered_count(), count);
        assert_eq!(w.survival_dirty, success);
        assert!(w.ground.items_for_test().is_empty());
        if case == "transfer" {
            assert!(
                submit(&mut w, start(PLANKS, None)).message == "随身材料不足。",
                "Wrong material shortage at craft start"
            );
            assert_eq!(w.containers[&chest].items, vec![stack(WOOD_ID, 1)]);
        }
    }
}

#[test]
fn crafting_and_recovery_actions_are_mutually_exclusive_both_ways() {
    for bandage in [false, true] {
        let (mut w, mut rx) = world();
        stock(&mut w, [stack(WOOD_ID, 1), stack(BANDAGE, 1)]);
        w.players
            .get_mut(&1)
            .unwrap()
            .hurt(injury::Damage::Enemy(GameMode::Survival));
        assert!(w.players[&1].character.injuries.bleeding());
        let before = facts(&w);
        let needs = |w: &mut VoxelWorld, id, cancel| {
            let action = match (bandage, cancel) {
                (true, Some(action_id)) => NeedsAction::CancelBandage { action_id },
                (false, Some(action_id)) => NeedsAction::CancelRest { action_id },
                (true, None) => NeedsAction::Bandage {
                    part: BodyPart::LeftLeg,
                    slot: 1,
                    item_id: BANDAGE.into(),
                },
                (false, None) => NeedsAction::StartRest,
            };
            w.needs_request(
                1,
                NeedsRequest {
                    player_id: 1,
                    request_id: id,
                    generation: 1,
                    revision: 0,
                    action,
                },
            );
        };
        let recovering = |w: &VoxelWorld| {
            if bandage {
                w.players[&1].actions.dressing().is_some()
            } else {
                w.players[&1].actions.rest().is_some()
            }
        };
        needs(&mut w, 1, None);
        assert!(recovering(&w));
        let denied = submit(&mut w, start(PLANKS, None));
        assert_eq!(denied.status, CraftStatus::Rejected);
        assert!(
            denied.message.contains("短休或包扎"),
            "Missing recovery conflict"
        );
        assert!(recovering(&w) && w.craft_view(1).unwrap().active.is_none());
        needs(&mut w, 2, Some(1));
        assert!(!recovering(&w));
        let action = begin(&mut w, PLANKS, None);
        needs(&mut w, 3, None);
        assert!(!recovering(&w));
        assert!(
            w.players[&1].actions.needs_reply.1.contains("制作期间"),
            "Missing crafting conflict"
        );
        advance(&mut w, &mut rx, 1);
        assert_eq!(
            w.craft_view(1).unwrap().active.unwrap().remaining_ticks,
            action.total_ticks - 1
        );
        assert_eq!(
            submit(
                &mut w,
                CraftAction::Cancel {
                    action_id: action.action_id
                }
            )
            .status,
            CraftStatus::Interrupted
        );
        needs(&mut w, 4, None);
        assert!(recovering(&w));
        assert_eq!(facts(&w), before);
    }
}
