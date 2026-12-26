use super::{pair::*, *};
use exa_client_session::session::{CraftFailure, CraftPlan};

const HAMMER: &str = "exa:craft/stone_hammer";
const BED: &str = "exa:furniture/bed";
const SCRAP: &str = "exa:craft/scrap";
const REPAIR: &str = "exa:repair_crowbar_small";

impl Pair {
    fn preview(&self, recipe: &str, slot: Option<u8>) -> CraftPlan {
        self.alice
            .preflight_craft(&self.alice.craft_context().unwrap(), recipe, slot)
            .unwrap()
    }

    async fn begin(&mut self, plan: &CraftPlan) -> u64 {
        let view = self.owner().clone();
        let inventory = self.alice.model.inventory.clone();
        let id = self.alice.start_craft(plan).unwrap();
        assert_eq!(self.alice.start_craft(plan), Err(CraftFailure::Pending));
        assert_eq!(self.alice.craft_pending(), Some(id));
        assert_eq!(self.owner(), &view);
        self.until("start acknowledged", |p| p.alice.craft_pending().is_none())
            .await;
        event(self.owner(), id, id, CraftStatus::Success);
        let action = self.owner().active.as_ref().unwrap();
        assert_eq!(action.action_id, id);
        assert_eq!(action.total_ticks, plan.preview.duration_ticks);
        assert!((1..action.total_ticks).contains(&action.remaining_ticks));
        assert_eq!(self.owner().progression, view.progression);
        assert_eq!(self.alice.model.inventory, inventory);
        id
    }

    async fn complete(&mut self, recipe: &str, slot: Option<u8>, ticks: u16, skill: Skill) {
        let plan = self.preview(recipe, slot);
        assert_eq!(
            (
                plan.preview.duration_ticks,
                plan.preview.skill,
                plan.preview.success_experience
            ),
            (ticks, skill, 2)
        );
        let before = self.ticks().await;
        let id = self.begin(&plan).await;
        let initial = self.owner().active.as_ref().unwrap();
        assert_eq!(
            (initial.recipe_id.as_str(), initial.target_slot),
            (recipe, slot)
        );
        let mut remaining = initial.remaining_ticks;
        let first = remaining;
        let bag = self.alice.model.inventory.clone();
        let mut expected = self.owner().progression.clone();
        // No input, polling messages only. Multiple network frames may coalesce.
        self.until(recipe, |p| {
            let Some(active) = &p.owner().active else {
                return true;
            };
            assert_eq!(active.action_id, id);
            assert!(active.remaining_ticks <= remaining);
            remaining = active.remaining_ticks;
            assert_eq!(p.alice.model.inventory, bag);
            assert_eq!(p.owner().progression, expected);
            false
        })
        .await;
        assert!(remaining < first);
        assert!(self.ticks().await - before >= u64::from(ticks));
        event(self.owner(), id, id, CraftStatus::Success);
        assert!(expected.practice(skill, 2));
        assert_eq!(self.owner().progression, expected);
        assert_eq!(self.alice.model.inventory.revision, bag.revision + 1);
        assert_eq!(self.alice.start_craft(&plan), Err(CraftFailure::Stale));
        println!(
            "D3 {recipe} {ticks} ticks observed {first}..{remaining}, rev={} xp={:?}",
            bag.revision + 1,
            xp(self.owner())
        );
    }
}

fn instance(bag: &PlayerInventory, id: &str) -> ItemInstance {
    let mut items = bag.iter().filter(|i| i.item_id == id);
    let entry = items.next().unwrap();
    assert_eq!(entry.quantity, 1);
    assert!(items.next().is_none());
    entry.instance.unwrap()
}

fn wear(entry: &mut InventoryEntry, value: u32) {
    entry.instance.as_mut().unwrap().durability = value;
}

async fn bob_replays(p: &mut Pair, mut expected: PlayerInventory) {
    p.command(
        1,
        CraftAction::SelectProfession {
            profession: Profession::Mechanic,
        },
    )
    .await;
    event(p.other(), 1, 1, CraftStatus::Success);
    assert_eq!(xp(p.other()), [0, 0, 10]);
    p.command(
        2,
        CraftAction::SelectProfession {
            profession: Profession::Medic,
        },
    )
    .await;
    event(p.other(), 2, 2, CraftStatus::Rejected);
    assert_eq!(
        p.other().progression.profession(),
        Some(Profession::Mechanic)
    );
    assert_eq!(xp(p.other()), [0, 0, 10]);
    assert_eq!(p.state.inventory, expected);

    // A real movement input interrupts a valid job. Check the authoritative
    // input acknowledgement, action, inventory and XP together.
    p.command(3, start(PLANKS, None)).await;
    let origin = p.state.body.position;
    assert_eq!(p.other().active.as_ref().unwrap().total_ticks, 60);
    p.input(
        1,
        PlayerInput {
            forward: 1.,
            ..Default::default()
        },
    )
    .await;
    event(p.other(), 3, 3, CraftStatus::Interrupted);
    assert_ne!(p.state.body.position, origin);
    assert!(p.other().active.is_none());
    assert_eq!(p.state.inventory, expected);
    assert_eq!(xp(p.other()), [0, 0, 10]);
    p.until("grounded after move", |p| p.state.body.grounded)
        .await;
    p.command(4, start(REPAIR, Some(1))).await; // Slot 1 holds wood.
    event(p.other(), 4, 4, CraftStatus::Rejected);
    assert!(p.other().active.is_none());
    assert_eq!(p.state.inventory, expected);
    assert_eq!(xp(p.other()), [0, 0, 10]);

    p.command(5, start(PLANKS, None)).await;
    let first = p.other().active.as_ref().unwrap().remaining_ticks;
    p.request(5, 1, 0, start(PLANKS, None)).await;
    p.input(1, Default::default()).await;
    event(p.other(), 5, 5, CraftStatus::Success);
    assert!(p.other().active.as_ref().unwrap().remaining_ticks < first);
    let seq = p.state.seq;
    p.command(6, CraftAction::Cancel { action_id: 3 }).await;
    event(p.other(), 6, 6, CraftStatus::Rejected);
    assert_eq!(p.other().active.as_ref().unwrap().action_id, 5);
    p.until("older start completes after rejected cancel", |p| {
        assert_eq!(p.state.seq, seq);
        if let Some(job) = &p.other().active {
            assert_eq!(job.action_id, 5);
            assert_eq!(p.state.inventory, expected);
            assert_eq!(xp(p.other()), [0, 0, 10]);
            return false;
        }
        true
    })
    .await;
    event(p.other(), 6, 5, CraftStatus::Success);
    expected.revision = 1;
    expected.slots[1] = Some(stack(LOG, 1));
    expected.slots[4] = Some(stack(BOARD, 4));
    assert_eq!(p.state.inventory, expected);
    assert_eq!(xp(p.other()), [2, 0, 10]);
    println!(
        "D3 Bob seq={seq} first={first} watermark=6 result=5 xp={:?}",
        xp(p.other())
    );

    // A second log is available. Even a replay with the *current* revision
    // must not spend it. A fresh ID with the old revision must be rejected.
    for revision in [0, 1] {
        p.request(5, 1, revision, start(PLANKS, None)).await;
    }
    p.input(1, Default::default()).await;
    event(p.other(), 6, 5, CraftStatus::Success);
    assert!(p.other().active.is_none());
    p.request(7, 1, 0, start(PLANKS, None)).await;
    p.input(1, Default::default()).await;
    event(p.other(), 7, 7, CraftStatus::Rejected);
    assert!(p.other().active.is_none());
    assert_eq!(p.state.inventory, expected);
    assert_eq!(xp(p.other()), [2, 0, 10]);
}

#[tokio::test]
async fn private_settlement_interruption_replay_reconnect_and_restart() {
    tokio::time::timeout(Duration::from_secs(90), async {
        assert_eq!(TICKS_PER_SECOND, 30);
        let mut expected = bag([
            tool(CROWBAR, 20),
            stack(LOG, 2),
            stack(ROCK, 3),
            stack(BED, 1),
            stack(SCRAP, 1),
        ]);
        let bob = bag([
            tool(CROWBAR, 19),
            stack(LOG, 2),
            tool(HAMMER, 30),
            stack(SCRAP, 1),
        ]);
        let fixture = Fixture::new("chain", &expected, &bob);
        let mut p = fixture.connect().await;
        assert_eq!(p.alice.model.inventory, expected);
        assert_eq!(p.state.inventory, bob);
        let context = p.alice.craft_context().unwrap();
        assert_eq!(p.preview(PLANKS, None).preview.duration_ticks, 60);
        assert_eq!(
            p.alice.select_profession(&context, Profession::Carpenter),
            Ok(1)
        );
        assert_eq!(p.alice.craft_pending(), Some(1));
        p.until("profession acknowledged", |p| {
            p.alice.craft_pending().is_none()
        })
        .await;
        event(p.owner(), 1, 1, CraftStatus::Success);
        assert_eq!(xp(p.owner()), [10, 0, 0]);
        assert_eq!(p.owner().progression.level(Skill::Carpentry), 1);
        assert_eq!(p.alice.model.inventory, expected);
        let plan = p.preview(PLANKS, None);
        let action = p.begin(&plan).await;
        let context = p.alice.craft_context().unwrap();
        assert_eq!(p.alice.cancel_craft(&context, action), Ok(3));
        assert_eq!(p.alice.craft_pending(), Some(3));
        assert!(p.owner().active.is_some());
        p.until("cancel acknowledged", |p| p.alice.craft_pending().is_none())
            .await;
        event(p.owner(), 3, 3, CraftStatus::Interrupted);
        assert!(p.owner().active.is_none());
        bob_replays(&mut p, bob).await;
        let other = p.other().clone();
        let other_bag = p.state.inventory.clone();
        assert_eq!(p.alice.model.inventory, expected);
        assert_eq!(xp(p.owner()), [10, 0, 0]);
        event(p.owner(), 3, 3, CraftStatus::Interrupted);

        p.complete(PLANKS, None, 54, Skill::Carpentry).await;
        expected.slots[1] = Some(stack(LOG, 1));
        expected.slots[5] = Some(stack(BOARD, 4));
        expected.revision = 1;
        assert_eq!(p.alice.model.inventory, expected);
        p.complete("exa:craft_stone_hammer", None, 120, Skill::Mechanics)
            .await;
        let hammer = instance(&p.alice.model.inventory, HAMMER);
        assert_eq!(hammer.durability, 40);
        expected.slots[2] = Some(stack(ROCK, 1));
        expected.slots[5] = Some(stack(BOARD, 3));
        expected.slots[6] = Some(InventoryEntry {
            instance: Some(hammer),
            ..stack(HAMMER, 1)
        });
        expected.revision = 2;
        assert_eq!(p.alice.model.inventory, expected);
        p.complete(MAKE_KNIFE, None, 81, Skill::Carpentry).await;
        let knife = instance(&p.alice.model.inventory, KNIFE);
        assert_eq!(knife.durability, 24);
        let crowbar = instance(&expected, CROWBAR);
        for item in [knife, hammer] {
            assert_eq!(uuid::Uuid::from_bytes(item.uuid).get_version_num(), 4);
            assert_ne!(item.uuid, crowbar.uuid);
            assert!(other_bag
                .iter()
                .all(|i| i.instance.is_none_or(|old| old.uuid != item.uuid)));
        }
        assert_ne!(knife.uuid, hammer.uuid);
        expected.slots[2] = Some(InventoryEntry {
            instance: Some(knife),
            ..stack(KNIFE, 1)
        });
        expected.slots[5] = Some(stack(BOARD, 2));
        expected.revision = 3;
        assert_eq!(p.alice.model.inventory, expected);
        p.complete("exa:dismantle_bed", Some(3), 81, Skill::Carpentry)
            .await;
        wear(expected.slots[6].as_mut().unwrap(), 38);
        expected.slots[3] = Some(stack("exa:craft/cloth", 2));
        expected.slots[5] = Some(stack(BOARD, 8));
        expected.revision = 4;
        assert_eq!(p.alice.model.inventory, expected);
        let shelf = p.preview("exa:craft_shelf", None).preview;
        assert_eq!(
            (
                shelf.required_level,
                shelf.current_level,
                shelf.duration_ticks
            ),
            (1, 1, 135)
        );
        p.complete("exa:craft_bandage", None, 60, Skill::FirstAid)
            .await;
        wear(expected.slots[2].as_mut().unwrap(), 23);
        expected.slots[3] = Some(stack(BANDAGE, 1));
        expected.revision = 5;
        assert_eq!(p.alice.model.inventory, expected);
        p.complete(REPAIR, Some(0), 60, Skill::Mechanics).await;
        wear(expected.slots[0].as_mut().unwrap(), 28);
        wear(expected.slots[6].as_mut().unwrap(), 37);
        expected.slots[4] = None;
        expected.revision = 6;
        assert_eq!(p.alice.model.inventory, expected);
        assert_eq!(xp(p.owner()), [16, 2, 4]);
        assert_eq!(
            p.owner().progression.profession(),
            Some(Profession::Carpenter)
        );
        assert_eq!(p.other(), &other);
        assert_eq!(p.state.inventory, other_bag);
        let growth = p.owner().progression.clone();
        println!("D3 tools {hammer:?} {knife:?} {crowbar:?}");

        let stale = p.preview(PLANKS, None);
        p.begin(&stale).await;
        p.reconnect().await;
        assert_eq!(p.preview(PLANKS, None).preview, stale.preview);
        assert_eq!(p.alice.start_craft(&stale), Err(CraftFailure::Stale));
        assert_eq!(p.alice.craft_pending(), None);
        assert!(p.owner().active.is_none() && p.owner().result.is_none());
        assert_eq!(p.owner().request_id, 0);
        assert_eq!(p.owner().progression, growth);
        expected.revision = 0;
        assert_eq!(p.alice.model.inventory, expected);
        // Cross the abandoned deadline using actual shared clock syncs.
        let after = p.ticks().await + 54;
        p.until("past offline job deadline", |p| {
            p.alice.model.calendar.unwrap().1.elapsed_ticks() > after
        })
        .await;
        assert_eq!(p.alice.model.inventory, expected);
        assert_eq!(p.owner().progression, growth);
        assert_eq!(p.other(), &other);
        let prior_login = p.preview(PLANKS, None);
        p.shutdown().await;

        let mut reopened = fixture.connect().await;
        assert_eq!(reopened.preview(PLANKS, None).preview, prior_login.preview);
        assert_eq!(
            reopened.alice.start_craft(&prior_login),
            Err(CraftFailure::Stale)
        );
        assert_eq!(reopened.alice.craft_pending(), None);
        assert_eq!(reopened.alice.model.inventory, expected);
        let mut restored = other_bag;
        restored.revision = 0;
        assert_eq!(reopened.state.inventory, restored);
        for (view, progression) in [
            (reopened.owner(), growth),
            (reopened.other(), other.progression),
        ] {
            assert_eq!(view.progression, progression);
            assert_eq!(view.request_id, 0);
            assert!(view.active.is_none() && view.result.is_none());
        }
        println!(
            "D3 reopened Alice={:?} Bob={:?}",
            reopened.alice.model.inventory.iter().collect::<Vec<_>>(),
            reopened.state.inventory.iter().collect::<Vec<_>>()
        );
        reopened.shutdown().await;
    })
    .await
    .expect("crafting lifecycle timed out");
}
