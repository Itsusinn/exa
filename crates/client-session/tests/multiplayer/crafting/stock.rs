use super::{pair::*, *};
use exa_client_session::session::CraftFailure;
use exa_simulation::crafting::{CraftError, PracticeError};

#[tokio::test]
async fn one_shared_plank_makes_exactly_one_private_knife() {
    tokio::time::timeout(Duration::from_secs(45), async {
        let mut alice = bag([tool(CROWBAR, 21), stack(ROCK, 1), stack(BOARD, 1)]);
        let mut bob = bag([tool(CROWBAR, 22), stack(ROCK, 1)]);
        let fixture = Fixture::new("race", &alice, &bob);
        let mut p = fixture.connect().await;
        let position = fixture.chest.unwrap();
        let open = ContainerCommand::Open { position };
        p.alice.container(open.clone());
        p.write(ClientMessage::Container(1, open)).await;
        p.until("open spawn chest", |p| {
            assert!(
                p.state.container_error.is_empty(),
                "{}",
                p.state.container_error
            );
            assert!(
                p.alice.model.container_error.is_empty(),
                "{}",
                p.alice.model.container_error
            );
            p.alice.model.container.is_some() && p.state.container.is_some()
        })
        .await;
        let transfer = |revision, inventory_revision, slot, deposit| ContainerCommand::Transfer {
            position,
            revision,
            inventory_revision,
            slot,
            target: None,
            quantity: 1,
            deposit,
        };
        p.alice.container(transfer(0, 0, 2, true));
        p.until("both see deposit", |p| {
            p.alice.model.container.as_ref().unwrap().revision == 1
                && p.state.container.as_ref().unwrap().revision == 1
        })
        .await;
        alice.slots[2] = None;
        alice.revision = 1;
        assert_eq!(p.alice.model.inventory, alice);
        assert_eq!(p.state.inventory, bob);
        let ctx = p.alice.craft_context().unwrap();
        assert!(matches!(
            p.alice.preflight_craft(&ctx, MAKE_KNIFE, None),
            Err(CraftFailure::Practice(PracticeError::Craft(
                CraftError::MissingMaterial
            )))
        ));
        p.command(1, start(MAKE_KNIFE, None)).await;
        event(p.other(), 1, 1, CraftStatus::Rejected);
        assert!(p.other().active.is_none());
        assert_eq!(xp(p.other()), [0; 3]);
        assert_eq!(p.state.inventory, bob);
        assert_eq!(
            p.alice.model.container.as_ref(),
            p.state.container.as_deref()
        );
        assert_eq!(p.state.container.as_ref().unwrap().items, [stack(BOARD, 1)]);

        // Both clients act on revision 1, without waiting for the other result.
        p.alice.container(transfer(1, 1, 0, false));
        p.write(ClientMessage::Container(1, transfer(1, 0, 0, false)))
            .await;
        p.until("both transfer outcomes", |p| {
            (p.alice.model.inventory.revision == 2 || !p.alice.model.container_error.is_empty())
                && (p.state.inventory.revision == 1 || !p.state.container_error.is_empty())
        })
        .await;
        let won = p.alice.model.inventory.revision == 2;
        assert_ne!(won, p.state.inventory.revision == 1);
        for (winner, error) in [
            (won, &p.alice.model.container_error),
            (!won, &p.state.container_error),
        ] {
            assert_eq!(winner, error.is_empty());
            if !winner {
                assert!(error.contains("变化"), "Missing stale stock warning");
            }
        }
        assert_eq!(
            p.alice.model.container.as_ref(),
            p.state.container.as_deref()
        );
        let empty = p.alice.model.container.clone().unwrap();
        assert_eq!(empty.revision, 2);
        assert!(empty.items.is_empty());
        let winner = if won { &mut alice } else { &mut bob };
        winner.revision += 1;
        winner.slots[2] = Some(stack(BOARD, 1));
        assert_eq!(p.alice.model.inventory, alice);
        assert_eq!(p.state.inventory, bob);

        if won {
            let context = p.alice.craft_context().unwrap();
            let plan = p.alice.preflight_craft(&context, MAKE_KNIFE, None).unwrap();
            assert_eq!(p.alice.start_craft(&plan), Ok(1));
            p.until("Alice knife acknowledged", |p| {
                p.alice.craft_pending().is_none()
            })
            .await;
            assert_eq!(p.owner().active.as_ref().unwrap().total_ticks, 90);
            p.until("Alice knife finished", |p| p.owner().active.is_none())
                .await;
            event(p.owner(), 1, 1, CraftStatus::Success);
            event(p.other(), 1, 1, CraftStatus::Rejected);
        } else {
            p.command(2, start(MAKE_KNIFE, None)).await;
            assert_eq!(p.other().active.as_ref().unwrap().total_ticks, 90);
            p.until("Bob knife finished", |p| p.other().active.is_none())
                .await;
            event(p.other(), 2, 2, CraftStatus::Success);
            assert_eq!(p.owner().request_id, 0);
        }
        p.input(1, Default::default()).await;
        assert_eq!(p.alice.model.container.as_ref(), Some(&empty));
        assert_eq!(p.state.container.as_deref(), Some(&empty));
        let owner_bag = if won {
            &p.alice.model.inventory
        } else {
            &p.state.inventory
        };
        let knife = owner_bag.slots[1].as_ref().unwrap().instance.unwrap();
        assert_eq!(knife.durability, 24);
        assert_eq!(uuid::Uuid::from_bytes(knife.uuid).get_version_num(), 4);
        for original in [&alice, &bob] {
            assert_ne!(
                original.slots[0].as_ref().unwrap().instance.unwrap().uuid,
                knife.uuid
            );
        }
        let winner = if won { &mut alice } else { &mut bob };
        winner.revision += 1;
        winner.slots[2] = None;
        winner.slots[1] = Some(InventoryEntry {
            instance: Some(knife),
            ..stack(KNIFE, 1)
        });
        assert_eq!(p.alice.model.inventory, alice);
        assert_eq!(p.state.inventory, bob);
        assert_eq!(xp(p.owner()), [if won { 2 } else { 0 }, 0, 0]);
        assert_eq!(xp(p.other()), [if won { 0 } else { 2 }, 0, 0]);
        println!(
            "D3 race Alice won={won} knife={knife:?} revisions=({}, {})",
            alice.revision, bob.revision
        );
        p.shutdown().await;
    })
    .await
    .expect("shared craft stock timed out");
}

#[tokio::test]
async fn death_resets_practice_and_old_generation_cannot_choose_again() {
    tokio::time::timeout(Duration::from_secs(45), async {
        let fixture = Fixture::cold();
        let mut p = fixture.connect().await;
        let observer = p.alice.model.inventory.clone();
        assert_eq!(p.state.hp, 2);
        p.command(
            1,
            CraftAction::SelectProfession {
                profession: Profession::Carpenter,
            },
        )
        .await;
        event(p.other(), 1, 1, CraftStatus::Success);
        p.command(2, start(PLANKS, None)).await;
        assert_eq!(p.other().active.as_ref().unwrap().total_ticks, 54);
        p.until("first life earns XP", |p| p.other().active.is_none())
            .await;
        event(p.other(), 2, 2, CraftStatus::Success);
        assert_eq!(xp(p.other()), [12, 0, 0]);
        assert_eq!(p.state.inventory.slots[0], Some(stack(BOARD, 4)));
        p.until("hypothermia and public remains", |p| {
            p.state.hp == 0 && !p.alice.model.survival.as_ref().unwrap().remains.is_empty()
        })
        .await;
        assert_eq!(
            p.state.survival.as_ref().unwrap().death_cause,
            Some(DeathCause::Hypothermia)
        );
        assert!(p.state.inventory.is_empty());
        assert!(p.other().active.is_none() && p.other().result.is_none());
        assert_eq!(xp(p.other()), [12, 0, 0]);
        assert_eq!(
            p.other().progression.profession(),
            Some(Profession::Carpenter)
        );

        p.write(ClientMessage::NewCharacter { generation: 1 }).await;
        p.until("successor spawned", |p| {
            p.state.survival.as_ref().unwrap().life.generation == 2
        })
        .await;
        assert_eq!(p.state.hp, 100);
        let fresh = p.state.inventory.clone();
        assert_eq!(fresh.revision, 0);
        // Valid player, current bag revision, only the generation is obsolete.
        p.request(
            90,
            1,
            0,
            CraftAction::SelectProfession {
                profession: Profession::Mechanic,
            },
        )
        .await;
        p.request(91, 1, 0, start(PLANKS, None)).await;
        p.input(2, Default::default()).await;
        assert_eq!(p.other().progression, Progression::new(2).unwrap());
        assert_eq!(p.other().request_id, 0);
        assert!(p.other().active.is_none() && p.other().result.is_none());
        assert_eq!(p.state.inventory, fresh);
        p.request(
            1,
            2,
            0,
            CraftAction::SelectProfession {
                profession: Profession::Medic,
            },
        )
        .await;
        p.input(2, Default::default()).await;
        event(p.other(), 1, 1, CraftStatus::Success);
        assert_eq!(p.other().progression.profession(), Some(Profession::Medic));
        assert_eq!(xp(p.other()), [0, 10, 0]);
        assert_eq!(p.state.inventory, fresh);
        assert_eq!(p.owner().progression, Progression::new(1).unwrap());
        assert_eq!(p.alice.model.inventory, observer);
        println!(
            "D3 cold death Carpenter 12 -> generation 2 Medic {:?}, input barrier {}",
            xp(p.other()),
            p.state.seq
        );
        p.shutdown().await;
    })
    .await
    .expect("crafting succession timed out");
}
