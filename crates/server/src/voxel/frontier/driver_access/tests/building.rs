use super::*;
use exa_simulation::vehicle::{drive, Neighborhood};
use ContainerCommand::{Close, Open, Transfer};

const CHEST_POS: [i32; 3] = [-1, 16, -3];
const WALL: [i32; 3] = [-1, 16, -4];

#[test]
fn visible_chest_denies_only_the_driver_and_allows_close_and_inventory() {
    let (mut w, car, _rx) = world(CAR, 0.);
    let mut peer = login(&mut w, 2, [1., 15., -2.5]);
    hold(&mut w, "exa:wood", 2);
    w.terrain.set(CHEST_POS, CHEST);
    w.containers.insert(
        CHEST_POS,
        ContainerSnapshot {
            position: CHEST_POS,
            revision: 9,
            items: vec![InventoryEntry {
                item_id: RATION.into(),
                quantity: 3,
                instance: None,
            }],
        },
    );
    let open = Open {
        position: CHEST_POS,
    };
    let feet = w.players[&1].character.body.position;
    assert!(w
        .frontier
        .container_reachable(w.mode, 1, &w.terrain, feet, CHEST_POS));
    unchanged(&mut w, |w| {
        w.container_command(1, open.clone());
        assert_eq!(
            w.players[&1].actions.open_container, None,
            "driver opened the reachable chest"
        );
    });
    assert!(
        w.players[&1].actions.container_error == DENIED,
        "Wrong seated action rejection"
    );
    assert!(w.players[&2].actions.container_error.is_empty());
    assert!(peer.try_recv().is_err());

    // A previously opened panel cannot confer transfer authority.
    w.players.get_mut(&1).unwrap().actions.open_container = Some(CHEST_POS);
    let transfer = |deposit| Transfer {
        position: CHEST_POS,
        revision: 9,
        inventory_revision: 0,
        slot: 0,
        target: if deposit { None } else { Some(7) },
        quantity: 1,
        deposit,
    };
    for deposit in [true, false] {
        w.players
            .get_mut(&1)
            .unwrap()
            .actions
            .container_error
            .clear();
        unchanged(&mut w, |w| w.container_command(1, transfer(deposit)));
        assert!(
            w.players[&1].actions.container_error == DENIED,
            "Wrong seated action rejection"
        );
    }
    w.container_command(1, Close);
    assert_eq!(w.players[&1].actions.open_container, None);
    assert!(w.players[&1].actions.container_error.is_empty());
    w.inventory_command(
        1,
        InventoryCommand::Move {
            revision: 0,
            from: 0,
            to: 1,
            quantity: 1,
        },
    );
    w.inventory_command(1, InventoryCommand::Select { slot: 1 });
    let bag = &w.players[&1].character.inventory;
    assert_eq!((bag.revision, bag.selected), (1, 1));
    assert_eq!(bag.slots[1].as_ref().unwrap().quantity, 1);

    w.container_command(2, open.clone());
    w.container_command(2, transfer(false));
    assert_eq!(w.containers[&CHEST_POS].revision, 10);
    assert_eq!(
        w.players[&2].character.inventory.slots[7]
            .as_ref()
            .unwrap()
            .item_id,
        RATION
    );
    leave(&mut w, car, WALK);
    w.container_command(1, open);
    assert_eq!(w.players[&1].actions.open_container, Some(CHEST_POS));
    w.container_command(
        1,
        Transfer {
            position: CHEST_POS,
            revision: 10,
            inventory_revision: 1,
            slot: 1,
            target: None,
            quantity: 1,
            deposit: true,
        },
    );
    assert_eq!(w.containers[&CHEST_POS].revision, 11);
    assert!(w.players[&1].character.inventory.slots[1].is_none());
}

fn edit(w: &VoxelWorld, place: bool) -> BlockEdit {
    let (yaw, pitch) = aim(w, [-0.5, 16.5, -3.5]);
    let feet = w.players[&1].character.body.position;
    let hit = w
        .frontier
        .with_interaction(w.mode, 1, feet, |view| {
            view.target_block(&w.terrain, feet, yaw, pitch)
        })
        .flatten()
        .unwrap();
    assert_eq!((hit.position, hit.normal), (WALL, [0, 0, 1]));
    BlockEdit {
        target: WALL,
        expected: STONE,
        yaw,
        pitch,
        place,
        slot: 0,
        inventory_revision: 0,
    }
}

#[test]
fn driving_and_stationary_bindings_prevent_visible_mining_and_placement() {
    for place in [true, false] {
        let (mut w, car, _rx) = world(CAR, 0.);
        w.terrain.set(WALL, STONE);
        hold(&mut w, "exa:stone", 2);
        assert_eq!(w.registry.item_block("exa:stone"), Some(STONE));
        let p = w.players.get_mut(&1).unwrap();
        p.character.body.grounded = true;
        p.start_rest(1).unwrap();
        let command = edit(&w, place);
        unchanged(&mut w, |w| w.edit_block(1, command));
        assert!(
            w.players[&1].actions.container_error == DENIED,
            "Wrong seated action rejection"
        );
        w.players.get_mut(&1).unwrap().cancel_rest(1).unwrap();

        let v = w.frontier.fleet.get(car).unwrap();
        let near = Neighborhood {
            map: &w.terrain,
            actors: &[],
            vehicles: &[],
        };
        let step = drive::step(
            &near,
            v.state,
            v.assembly,
            PlayerInput {
                forward: 1.,
                ..Default::default()
            },
        )
        .unwrap();
        assert_ne!(step.state.speed_mm_s(), 0);
        change(&mut w, car, Change::Drive { driver: 1, step });
        let p = w.players.get_mut(&1).unwrap();
        p.character.body.position = step.state.pose.driver_feet();
        p.character.body.grounded = false;
        p.actions.container_error.clear();
        let command = edit(&w, place);
        unchanged(&mut w, |w| w.edit_block(1, command));
        assert!(
            w.players[&1].actions.container_error == DENIED,
            "Wrong seated action rejection"
        );

        leave(&mut w, car, WALK);
        w.edit_block(1, edit(&w, place));
        assert_eq!(
            w.terrain.get(if place { CHEST_POS } else { WALL }),
            if place { STONE } else { AIR }
        );
        assert_eq!(
            w.players[&1].character.inventory.slots[0]
                .as_ref()
                .unwrap()
                .quantity,
            if place { 1 } else { 3 }
        );
        assert_eq!(w.players[&1].actions.edit_after, w.tick + 6);
    }
}

#[test]
fn denied_edits_cannot_interrupt_dressing_or_crafting() {
    for dressing in [true, false] {
        let (mut w, car, _rx) = world(CAR, 0.);
        w.terrain.set(WALL, STONE);
        // Start on foot. Stage a residual action via Fleet without asking
        // the seated player to start an action that is already forbidden.
        leave(&mut w, car, WALK);
        if dressing {
            hold(&mut w, BANDAGE, 1);
            let p = w.players.get_mut(&1).unwrap();
            p.hurt(injury::Damage::Enemy(GameMode::Survival));
            p.start_dressing(1, 0, BodyPart::LeftLeg, 0, BANDAGE)
                .unwrap();
        } else {
            hold(&mut w, "exa:wood", 1);
            w.craft_request(
                1,
                CraftRequest {
                    player_id: 1,
                    generation: 1,
                    request_id: 1,
                    revision: 0,
                    action: CraftAction::Start {
                        recipe_id: "exa:plank_from_oak_log".into(),
                        target_slot: None,
                    },
                },
            );
        }
        board(&mut w, car);
        if dressing {
            assert!(w.players[&1].actions.dressing().is_some());
        } else {
            assert!(w.craft_view(1).unwrap().active.is_some());
        }
        unchanged(&mut w, |w| w.edit_block(1, edit(w, false)));
        assert!(
            w.players[&1].actions.container_error == DENIED,
            "Wrong seated action rejection"
        );
    }
}
