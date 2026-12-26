use super::*;
use exa_model::progression::{Profession, Skill};

mod interruptions;
mod lifecycle;
mod recipes;

const PLANKS: &str = "exa:plank_from_oak_log";
const KNIFE: &str = "exa:craft_stone_knife";
const REPAIR: &str = "exa:repair_crowbar_small";
const HAMMER: &str = "exa:craft/stone_hammer";
const SCRAP: &str = "exa:craft/scrap";
const WOOD_ID: &str = "exa:wood";
const PLANK_ID: &str = "exa:plank";
const STONE_ID: &str = "exa:stone";
type Receiver = mpsc::Receiver<ServerMessage>;

fn world() -> (VoxelWorld, Receiver) {
    let mut w = VoxelWorld::fixture(83);
    w.mode = GameMode::Survival;
    w.npcs.clear();
    w.ground.items_for_test_mut().clear();
    let (tx, rx) = mpsc::channel(1024);
    w.register_profile(1, [1; 16], "Alice".into(), tx).unwrap();
    // Discard all starter supplies. Each scenario chooses the entire carried inventory.
    w.players.get_mut(&1).unwrap().character.inventory = PlayerInventory::default();
    (w, rx)
}

fn stock(w: &mut VoxelWorld, entries: impl IntoIterator<Item = InventoryEntry>) {
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    for (i, entry) in entries.into_iter().enumerate() {
        w.restored_instances
            .check(&entry.item_id, entry.quantity, entry.instance)
            .unwrap();
        bag.slots[i] = Some(entry);
    }
}

fn stack(id: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: id.into(),
        quantity,
        instance: None,
    }
}

fn tool(id: &str, uuid: u8, durability: u32) -> InventoryEntry {
    InventoryEntry {
        instance: Some(ItemInstance {
            uuid: [uuid; 16],
            durability,
        }),
        ..stack(id, 1)
    }
}

fn advance(w: &mut VoxelWorld, rx: &mut Receiver, ticks: u16) {
    for _ in 0..ticks {
        w.tick();
        while rx.try_recv().is_ok() {}
    }
}

fn request(w: &VoxelWorld, id: u32, request_id: u64, action: CraftAction) -> CraftRequest {
    let p = &w.players[&id];
    CraftRequest {
        player_id: id,
        generation: p.character.life.generation,
        request_id,
        revision: p.character.inventory.revision,
        action,
    }
}

fn start(recipe: &str, target_slot: Option<u8>) -> CraftAction {
    CraftAction::Start {
        recipe_id: recipe.into(),
        target_slot,
    }
}

fn submit(w: &mut VoxelWorld, action: CraftAction) -> CraftResult {
    let id = w.craft_view(1).unwrap().request_id + 1;
    w.craft_request(1, request(w, 1, id, action));
    let event = w.craft_view(1).unwrap().result.unwrap();
    assert_eq!(event.request_id, id);
    event
}

fn begin(w: &mut VoxelWorld, recipe: &str, slot: Option<u8>) -> CraftActionView {
    let event = submit(w, start(recipe, slot));
    assert_eq!(
        event.status,
        CraftStatus::Success,
        "Unexpected crafting outcome"
    );
    let action = w.craft_view(1).unwrap().active.unwrap();
    assert_eq!(action.action_id, event.request_id);
    assert_eq!(action.recipe_id, recipe);
    assert_eq!(action.target_slot, slot);
    assert_eq!(action.remaining_ticks, action.total_ticks);
    action
}

fn last_tick(
    w: &mut VoxelWorld,
    rx: &mut Receiver,
    recipe: &str,
    slot: Option<u8>,
) -> CraftActionView {
    let before = facts(w);
    let action = begin(w, recipe, slot);
    assert_eq!(facts(w), before);
    advance(w, rx, action.total_ticks / 2);
    assert_eq!(facts(w), before);
    assert_eq!(
        w.craft_view(1).unwrap().active.unwrap().remaining_ticks,
        action.total_ticks.div_ceil(2)
    );
    advance(w, rx, action.total_ticks.div_ceil(2) - 1);
    assert_eq!(facts(w), before);
    assert_eq!(w.craft_view(1).unwrap().active.unwrap().remaining_ticks, 1);
    action
}

fn facts(w: &VoxelWorld) -> (PlayerInventory, Progression, usize, bool) {
    let p = &w.players[&1];
    (
        p.character.inventory.clone(),
        p.character.progression.clone(),
        w.restored_instances.registered_count(),
        w.survival_dirty,
    )
}

fn assert_ended(w: &VoxelWorld, id: u64, status: CraftStatus) {
    let view = w.craft_view(1).unwrap();
    assert!(view.active.is_none());
    let event = view.result.unwrap();
    assert_eq!(event.request_id, id);
    assert_eq!(event.status, status, "Unexpected crafting outcome");
}

#[test]
fn only_survival_profiles_have_requests_and_views() {
    for mode in [GameMode::Sandbox, GameMode::Survival] {
        let mut w = VoxelWorld::fixture(83);
        w.mode = mode;
        let (tx, _rx) = mpsc::channel(128);
        w.register_player(1, tx.clone()).unwrap();
        w.register_profile(2, [2; 16], "Bob".into(), tx).unwrap();
        for id in [1, 2, 3] {
            let req = CraftRequest {
                player_id: id,
                generation: 1,
                request_id: 1,
                revision: 0,
                action: CraftAction::SelectProfession {
                    profession: Profession::Medic,
                },
            };
            let allowed = mode == GameMode::Survival && id == 2;
            let initial = w.craft_view(id);
            assert_eq!(initial.is_some(), allowed);
            if let Some(view) = initial {
                assert_eq!(view.request_id, 0);
                assert!(view.active.is_none() && view.result.is_none());
            }
            w.craft_request(id, req);
            assert_eq!(w.craft_view(id).is_some(), allowed);
            if let Some(p) = w.players.get(&id) {
                assert_eq!(
                    p.character.progression.profession(),
                    allowed.then_some(Profession::Medic)
                );
                assert_eq!(p.actions.craft_reply.is_some(), allowed);
            }
        }
        assert_eq!(w.survival_dirty, mode == GameMode::Survival);
    }
}

#[test]
fn stale_or_wrong_owner_requests_do_not_replace_the_active_action() {
    let (mut w, mut rx) = world();
    stock(&mut w, [stack(WOOD_ID, 1)]);
    let before = facts(&w);
    let first = begin(&mut w, PLANKS, None);
    let cancel = CraftAction::Cancel {
        action_id: first.action_id,
    };
    let mut wrong = request(&w, 1, 2, cancel.clone());
    wrong.player_id = 2;
    w.craft_request(1, wrong);
    assert_eq!(w.craft_view(1).unwrap().request_id, 1);
    assert_eq!(
        submit(&mut w, cancel.clone()).status,
        CraftStatus::Interrupted
    );
    assert_ended(&w, 2, CraftStatus::Interrupted);
    let second = begin(&mut w, PLANKS, None);
    for action in [
        cancel,
        start(PLANKS, None),
        CraftAction::SelectProfession {
            profession: Profession::Carpenter,
        },
    ] {
        assert_eq!(submit(&mut w, action).status, CraftStatus::Rejected);
        assert_eq!(w.craft_view(1).unwrap().active.as_ref(), Some(&second));
        assert_eq!(facts(&w), before);
    }
    advance(&mut w, &mut rx, second.total_ticks);
    assert_ended(&w, second.action_id, CraftStatus::Success);
    assert_eq!(w.craft_view(1).unwrap().request_id, 6);
    let settled = facts(&w);
    assert_eq!(
        submit(
            &mut w,
            CraftAction::Cancel {
                action_id: second.action_id
            }
        )
        .status,
        CraftStatus::Rejected
    );
    assert_eq!(facts(&w), settled);
}

#[test]
fn completion_and_interruption_keep_the_rejected_request_watermark() {
    for interrupt in [false, true] {
        let (mut w, mut rx) = world();
        stock(&mut w, [stack(WOOD_ID, 2)]);
        last_tick(&mut w, &mut rx, PLANKS, None);
        let action = if interrupt {
            start(PLANKS, None)
        } else {
            CraftAction::Cancel { action_id: 5 }
        };
        assert_eq!(submit(&mut w, action).status, CraftStatus::Rejected);
        if interrupt {
            w.input(
                1,
                1,
                PlayerInput {
                    attack: true,
                    ..Default::default()
                },
            )
            .unwrap();
        }
        advance(&mut w, &mut rx, 1);
        assert_ended(
            &w,
            1,
            if interrupt {
                CraftStatus::Interrupted
            } else {
                CraftStatus::Success
            },
        );
        let after = w.craft_view(1).unwrap();
        assert_eq!(after.request_id, 2);
        w.craft_request(1, request(&w, 1, 2, start(PLANKS, None)));
        assert_eq!(w.craft_view(1).unwrap(), after);
    }
}

#[test]
fn stale_generation_and_out_of_order_ids_cannot_cancel_current_work() {
    let (mut w, _rx) = world();
    stock(&mut w, [stack(WOOD_ID, 1)]);
    w.craft_request(1, request(&w, 1, 9, start(PLANKS, None)));
    let before = w.craft_view(1).unwrap();
    assert_eq!(before.active.as_ref().unwrap().action_id, 9);
    let max = i64::MAX as u64;
    let cancel = request(&w, 1, max, CraftAction::Cancel { action_id: 9 });
    for (generation, request_id) in [(0, 10), (2, 10), (1, 0), (1, 8), (1, 9), (1, max + 1)] {
        w.craft_request(
            1,
            CraftRequest {
                generation,
                request_id,
                ..cancel.clone()
            },
        );
        assert_eq!(w.craft_view(1).unwrap(), before);
    }
    w.craft_request(
        1,
        CraftRequest {
            revision: 1,
            request_id: 10,
            ..cancel.clone()
        },
    );
    assert_eq!(w.craft_view(1).unwrap().active, before.active);
    w.craft_request(1, cancel);
    assert_ended(&w, max, CraftStatus::Interrupted);
}

#[test]
fn stale_inventory_revision_rejects_without_mutating_the_carried_snapshot() {
    let (mut w, _rx) = world();
    stock(&mut w, [stack(WOOD_ID, 1)]);
    let before = facts(&w);
    let mut r = request(&w, 1, 1, start(PLANKS, None));
    r.revision = 1;
    w.craft_request(1, r);
    assert_ended(&w, 1, CraftStatus::Rejected);
    w.craft_request(1, request(&w, 1, 1, start(PLANKS, None)));
    assert_ended(&w, 1, CraftStatus::Rejected);
    assert_eq!(facts(&w), before);
}

#[test]
fn revision_and_recipe_length_precede_busy_checks_and_cancel_is_immediate() {
    let (mut w, mut rx) = world();
    stock(&mut w, [stack(WOOD_ID, 1)]);
    let before = facts(&w);
    let active = begin(&mut w, PLANKS, None);
    let long = start(&"x".repeat(65), None);
    let mut stale = request(&w, 1, 2, long.clone());
    stale.revision += 1;
    w.craft_request(1, stale);
    let view = w.craft_view(1).unwrap();
    assert_eq!(view.request_id, 2);
    assert_eq!(view.result.unwrap().message, "背包已变化，请重试。");
    assert_eq!(submit(&mut w, long).message, "配方编号过长。");
    assert_eq!(
        submit(&mut w, start("unknown", None)).message,
        "已有制作正在进行。"
    );
    assert_eq!(w.craft_view(1).unwrap().active.as_ref(), Some(&active));

    let cancel = submit(
        &mut w,
        CraftAction::Cancel {
            action_id: active.action_id,
        },
    );
    assert_ended(&w, cancel.request_id, CraftStatus::Interrupted);
    let next = begin(&mut w, PLANKS, None);
    advance(&mut w, &mut rx, 1);
    let view = w.craft_view(1).unwrap();
    assert_eq!(view.active.unwrap().action_id, next.action_id);
    assert_eq!(view.result.unwrap().request_id, next.action_id);
    assert_eq!(facts(&w), before);
}

#[test]
fn survival_catalog_and_owner_snapshots_fit_the_wire_and_settle_together() {
    fn roundtrip(message: &ServerMessage) -> usize {
        let bytes = rmp_serde::to_vec(message).unwrap();
        assert!(bytes.len() <= exa_codec::frame::MAX_BODY);
        assert_eq!(
            &rmp_serde::from_slice::<ServerMessage>(&bytes).unwrap(),
            message
        );
        bytes.len()
    }

    let mut world = VoxelWorld::fixture(83);
    world.mode = GameMode::Survival;
    world.npcs.clear();
    world.ground.items_for_test_mut().clear();
    let table = crate::recipes::practice_table().unwrap();
    let catalog_bytes = roundtrip(&ServerMessage::RecipeCatalog(table.into()));
    let (tx, mut rx) = mpsc::channel(128);
    world
        .register_profile(1, [1; 16], "Alice".into(), tx)
        .unwrap();
    world.players.get_mut(&1).unwrap().character.inventory.slots[9] = Some(InventoryEntry {
        item_id: "exa:wood".into(),
        quantity: 1,
        instance: None,
    });
    let mut next = |world: &mut VoxelWorld| {
        world.tick();
        loop {
            let message = rx.try_recv().unwrap();
            if let ServerMessage::World3d(world_frame) = &message {
                let snapshot = &world_frame.snapshot;
                let bytes = roundtrip(&message);
                assert_eq!(snapshot.inventory, world.players[&1].character.inventory);
                return (
                    snapshot.survival.as_ref().unwrap().craft.clone().unwrap(),
                    bytes,
                );
            }
        }
    };
    let (idle, idle_bytes) = next(&mut world);
    assert_eq!(idle, world.craft_view(1).unwrap());
    assert!(idle.active.is_none());
    let revision = world.players[&1].character.inventory.revision;
    world.craft_request(
        1,
        CraftRequest {
            player_id: 1,
            generation: 1,
            request_id: 1,
            revision,
            action: CraftAction::Start {
                recipe_id: "exa:plank_from_oak_log".into(),
                target_slot: None,
            },
        },
    );
    let (busy, active_bytes) = next(&mut world);
    assert_eq!(busy, world.craft_view(1).unwrap());
    assert_eq!(world.players[&1].character.inventory.revision, revision);
    let remaining = busy.active.unwrap().remaining_ticks;
    assert_eq!(remaining, 59);
    world.craft_request(
        1,
        CraftRequest {
            player_id: 1,
            generation: 1,
            request_id: 2,
            revision,
            action: CraftAction::Cancel { action_id: 2 },
        },
    );
    for _ in 1..remaining {
        assert!(next(&mut world).0.active.is_some());
    }
    let (done, _) = next(&mut world);
    assert_eq!(done.request_id, 2);
    let result = done.result.unwrap();
    assert_eq!(
        (result.request_id, result.status),
        (1, CraftStatus::Success)
    );
    assert_eq!(done.progression.experience(Skill::Carpentry), 2);
    assert_eq!(world.players[&1].character.inventory.revision, revision + 1);
    world.players.get_mut(&1).unwrap().character.death_cause = Some(DeathCause::Combat);
    world.end_life(1);
    let (dead, dead_bytes) = next(&mut world);
    assert_eq!(dead.progression, done.progression);
    assert!(dead.active.is_none() && dead.result.is_none());
    println!("RecipeCatalog={catalog_bytes} World3d idle={idle_bytes} active={active_bytes} dead={dead_bytes} bytes");
}
