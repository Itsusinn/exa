//! Profile cooldowns survive succession. Only a living, connected player accrues costs.
use super::*;

mod actions;

const FULL: u16 = 10_000;
const MINUTE: u64 = TICKS_PER_SECOND * 60;
#[cfg(test)]
const CLAIM: u64 = MINUTE * 30;
#[cfg(test)]
const REGROW: u64 = MINUTE * 10;
const GRACE: u16 = MINUTE as u16;
const DAMAGE_INTERVAL: u16 = 5 * TICKS_PER_SECOND as u16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Cooldowns {
    claimed: Option<WorldClock>,
    foraged: Option<WorldClock>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Needs {
    generation: u32,
    food: u16,
    water: u16,
    food_cost: u8,
    water_cost: u8,
    damage_ticks: u16,
}

// Keep the original flat positional layout, including both UUID deadlines.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct SavedNeeds {
    generation: u32,
    food: u16,
    water: u16,
    food_cost: u8,
    water_cost: u8,
    damage_ticks: u16,
    claimed: Option<WorldClock>,
    foraged: Option<WorldClock>,
}

impl SavedNeeds {
    pub(super) fn capture(n: Needs, cooldowns: Cooldowns) -> Self {
        Self {
            generation: n.generation,
            food: n.food,
            water: n.water,
            food_cost: n.food_cost,
            water_cost: n.water_cost,
            damage_ticks: n.damage_ticks,
            claimed: cooldowns.claimed,
            foraged: cooldowns.foraged,
        }
    }

    pub(super) fn restore(self) -> (Needs, Cooldowns) {
        let needs = Needs {
            generation: self.generation,
            food: self.food,
            water: self.water,
            food_cost: self.food_cost,
            water_cost: self.water_cost,
            damage_ticks: self.damage_ticks,
        };
        (
            needs,
            Cooldowns {
                claimed: self.claimed,
                foraged: self.foraged,
            },
        )
    }

    pub(super) fn valid(self, life: CharacterLife, clock: WorldClock) -> bool {
        let (needs, cooldowns) = self.restore();
        needs.generation == life.generation
            && needs.food <= FULL
            && needs.water <= FULL
            && needs.food_cost < 75
            && needs.water_cost < 45
            && needs.damage_ticks < GRACE
            && (needs.starving() || needs.damage_ticks == 0)
            && cooldowns.claimed.is_none_or(|t| t <= clock)
            && cooldowns.foraged.is_none_or(|t| t <= clock)
    }
}

impl Needs {
    pub(super) fn new(generation: u32) -> Self {
        Self {
            generation,
            food: FULL,
            water: FULL,
            food_cost: 0,
            water_cost: 0,
            damage_ticks: 0,
        }
    }
    // One shared deadline. When both are empty, water wins the tie.
    pub(super) fn damage_source(self) -> injury::Damage {
        if self.water == 0 {
            injury::Damage::Dehydration
        } else {
            injury::Damage::Starvation
        }
    }

    pub(super) fn matches_death(self, cause: DeathCause) -> bool {
        self.starving()
            && self.damage_ticks == GRACE - DAMAGE_INTERVAL
            && matches!(
                (self.damage_source(), cause),
                (injury::Damage::Dehydration, DeathCause::Dehydration)
                    | (injury::Damage::Starvation, DeathCause::Starvation)
            )
    }

    fn starving(self) -> bool {
        self.food == 0 || self.water == 0
    }

    pub(super) fn nourished(self) -> bool {
        self.food > 6000 && self.water > 6000
    }

    // Idle costs four units per tick. Actual movement costs five.
    pub(super) fn tick(&mut self, moving: bool) -> i32 {
        let was_empty = self.starving();
        for (level, cost, period) in [
            (&mut self.food, &mut self.food_cost, 75),
            (&mut self.water, &mut self.water_cost, 45),
        ] {
            *cost += 4 + u8::from(moving);
            if *cost >= period {
                *cost -= period;
                *level = level.saturating_sub(1);
            }
        }
        if was_empty {
            self.damage_ticks += 1;
            if self.damage_ticks == GRACE {
                self.damage_ticks -= DAMAGE_INTERVAL;
                return 2;
            }
        }
        0
    }

    fn restore(&mut self, effect: UseEffect) -> Result<()> {
        let (level, amount) = match effect {
            UseEffect::Food(n) => (&mut self.food, n),
            UseEffect::Water(n) => (&mut self.water, n),
        };
        anyhow::ensure!(*level < FULL, "已经满了，无需使用。");
        *level = (*level + amount).min(FULL);
        if !self.starving() {
            self.damage_ticks = 0;
        }
        Ok(())
    }
}

fn remaining(now: WorldClock, last: Option<WorldClock>, interval: u64) -> u16 {
    last.map_or(0, |at| {
        interval
            .saturating_sub(now.elapsed_ticks().saturating_sub(at.elapsed_ticks()))
            .div_ceil(TICKS_PER_SECOND) as u16
    })
}

fn stack(id: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: id.into(),
        quantity,
        instance: None,
    }
}

impl VoxelWorld {
    fn in_claim_range(&self, p: &Player) -> bool {
        self.spawn_sites
            .first()
            .is_some_and(|&s| distance(s, p.character.body.position) <= self.gameplay.claim_radius)
    }

    fn claim_wait(&self, p: &Player) -> u16 {
        remaining(
            self.clock,
            p.profile.cooldowns.claimed,
            self.gameplay.claim_ticks,
        )
    }

    fn forage_wait(&self, p: &Player) -> u16 {
        remaining(
            self.clock,
            p.profile.cooldowns.foraged,
            self.gameplay.forage_player_ticks,
        )
    }

    pub(super) fn needs_view(&self, p: &Player) -> NeedsView {
        let n = p.character.needs;
        NeedsView {
            wounds: p.character.injuries.wounds,
            dressing: p.actions.dressing().map(|d| d.view),
            fatigue: p.character.recovery.fatigue(),
            melee_ticks: p.melee_ticks(),
            thermal: p.thermal_view(),
            rest: p.rest_view(),
            food: n.food,
            water: n.water,
            damage_in: if n.starving() {
                (GRACE - n.damage_ticks).div_ceil(TICKS_PER_SECOND as u16)
            } else {
                0
            },
            near_spawn: self.in_claim_range(p),
            claim_in: self.claim_wait(p),
            forage_in: self.forage_wait(p),
            request_id: p.actions.needs_reply.0,
            feedback: p.actions.needs_reply.1.clone(),
        }
    }

    pub(crate) fn needs_request(&mut self, id: u32, r: NeedsRequest) {
        if r.player_id != id
            || self.mode != GameMode::Survival
            || !self.matches_life(id, r.generation)
            || r.request_id <= self.players[&id].actions.needs_reply.0
            || r.request_id > i64::MAX as u64
        {
            return;
        }
        let request_id = r.request_id;
        // Accepted requests advance the watermark even when the action fails.
        let feedback = self.apply_needs(id, r).unwrap_or_else(|e| e.to_string());
        self.players.get_mut(&id).unwrap().actions.needs_reply = (request_id, feedback);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn world() -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
        let mut w = VoxelWorld::fixture(9);
        w.mode = GameMode::Survival;
        w.npcs.clear();
        let (tx, rx) = mpsc::channel(1024);
        for i in 1..=2 {
            w.register_profile(i, [i as u8; 16], "Player".into(), tx.clone())
                .unwrap();
        }
        (w, rx)
    }

    fn request(request_id: u64, revision: u64, action: NeedsAction) -> NeedsRequest {
        NeedsRequest {
            player_id: 1,
            generation: 1,
            request_id,
            revision,
            action,
        }
    }

    fn rejected(w: &mut VoxelWorld, r: NeedsRequest, feedback: &str) {
        let p = &w.players[&1];
        let bag = p.character.inventory.clone();
        let needs = p.character.needs;
        let cooldowns = p.profile.cooldowns;
        let patches = w.survival.patches.clone();
        let request_id = r.request_id;
        w.survival_dirty = false;
        w.needs_request(1, r);
        let p = &w.players[&1];
        assert_eq!(p.actions.needs_reply, (request_id, feedback.into()));
        assert_eq!(p.character.inventory, bag);
        assert_eq!(p.character.needs, needs);
        assert_eq!(p.profile.cooldowns, cooldowns);
        assert_eq!(w.survival.patches, patches);
        assert!(!w.survival_dirty);
    }

    #[test]
    fn drinking_rescues_at_the_revision_limit_but_still_requires_a_current_request() {
        let (mut w, _rx) = world();
        let limit = i64::MAX as u64;
        let p = w.players.get_mut(&1).unwrap();
        p.character.inventory.revision = limit;
        p.character.body.position = [28.5, 7., 32.5];
        p.character.needs.water = 0;
        p.character.needs.damage_ticks = GRACE - 1;
        let bag = p.character.inventory.clone();
        let target = [28, 8, 30];
        let drink = NeedsAction::Gather {
            target,
            expected: WATER,
            yaw: 0.,
            pitch: 0.,
        };

        // A stale revision takes precedence even when there is no surface.
        rejected(
            &mut w,
            request(1, limit - 1, drink.clone()),
            "背包已变化，请重试。",
        );
        w.terrain.set(target, WATER);
        for id in [1, limit + 1] {
            w.needs_request(1, request(id, limit, drink.clone()));
            assert_eq!(w.players[&1].actions.needs_reply.0, 1);
            assert_eq!(w.players[&1].character.needs.water, 0);
        }
        w.needs_request(1, request(limit, limit, drink));
        let p = &w.players[&1];
        assert_eq!(p.actions.needs_reply, (limit, "已从水面饮水。".into()));
        assert_eq!(p.character.needs, Needs::new(1));
        assert_eq!(p.character.inventory, bag);
        assert_eq!(p.profile.cooldowns, Cooldowns::default());
        assert!(w.survival.patches.is_empty());
        assert!(w.survival_dirty);
        assert_eq!(w.players[&2].actions.needs_reply, (0, String::new()));
    }

    #[test]
    fn exhausted_revision_rolls_back_food_and_claim_after_action_checks() {
        let (mut w, _rx) = world();
        let limit = i64::MAX as u64;
        let p = w.players.get_mut(&1).unwrap();
        p.character.inventory.revision = limit;
        let eat = NeedsAction::Use {
            slot: 1,
            item_id: RATION.into(),
        };
        rejected(
            &mut w,
            request(1, limit, eat.clone()),
            "已经满了，无需使用。",
        );
        let needs = &mut w.players.get_mut(&1).unwrap().character.needs;
        needs.food = 0;
        needs.damage_ticks = GRACE - 1;
        rejected(
            &mut w,
            request(2, limit, eat),
            "inventory revision exhausted",
        );
        rejected(
            &mut w,
            request(3, limit, NeedsAction::Claim),
            "inventory revision exhausted",
        );

        let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
        bag.slots.fill(Some(stack(RATION, 64)));
        bag.slots[0] = None;
        bag.slots[1] = None;
        rejected(
            &mut w,
            request(4, limit, NeedsAction::Claim),
            "背包空间不足。",
        );
    }

    #[test]
    fn negative_patch_is_only_pruned_and_replaced_on_successful_forage_retry() {
        let (mut w, _rx) = world();
        let target = [-1, 8, -9];
        assert!(w
            .terrain
            .apply_chunk(Grid::origin(target), &vec![AIR; CHUNK_EDGE.pow(3) as usize]));
        w.terrain.set(target, LEAVES);
        let gather = NeedsAction::Gather {
            target,
            expected: LEAVES,
            yaw: 0.,
            pitch: 0.,
        };
        let limit = i64::MAX as u64;
        let p = w.players.get_mut(&1).unwrap();
        p.character.body.position = [-0.5, 7., -6.5];
        p.character.inventory.revision = limit;
        p.profile.cooldowns.foraged = Some(w.clock);
        w.survival.patches.insert([0, 0], w.clock);
        w.survival.patches.insert([-1, -2], w.clock);
        for _ in 0..REGROW {
            w.clock.advance_tick();
        }
        rejected(
            &mut w,
            request(1, limit, gather.clone()),
            "inventory revision exhausted",
        );

        let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
        bag.revision = limit - 1;
        bag.slots.fill(Some(stack(RATION, 64)));
        rejected(
            &mut w,
            request(2, limit - 1, gather.clone()),
            "背包空间不足。",
        );
        w.players.get_mut(&1).unwrap().character.inventory.slots[3] = None;
        w.needs_request(1, request(2, limit - 1, gather.clone()));
        assert_eq!(w.players[&1].character.inventory.slots[3], None);
        w.needs_request(1, request(3, limit - 1, gather));
        let p = &w.players[&1];
        assert_eq!(p.character.inventory.revision, limit);
        assert_eq!(p.character.inventory.slots[3], Some(stack(BERRIES, 1)));
        assert_eq!(p.profile.cooldowns.foraged, Some(w.clock));
        assert_eq!(w.survival.patches, BTreeMap::from([([-1, -2], w.clock)]));
        assert!(w.survival_dirty);
    }

    #[test]
    fn needs_record_preserves_flat_v29_bytes_and_separate_profile_deadlines() {
        let mut clock = WorldClock::default();
        clock.advance_tick();
        let needs = Needs {
            generation: 7,
            food: 0,
            water: 6789,
            food_cost: 34,
            water_cost: 21,
            damage_ticks: 123,
        };
        let cooldowns = Cooldowns {
            claimed: Some(WorldClock::default()),
            foraged: Some(clock),
        };
        let original = rmp_serde::to_vec(&(
            7u32,
            0u16,
            6789u16,
            34u8,
            21u8,
            123u16,
            Some(WorldClock::default()),
            Some(clock),
        ))
        .unwrap();
        let archived: SavedNeeds = rmp_serde::from_slice(&original).unwrap();
        assert_eq!(archived.restore(), (needs, cooldowns));
        assert_eq!(
            rmp_serde::to_vec(&SavedNeeds::capture(needs, cooldowns)).unwrap(),
            original
        );
    }

    #[test]
    fn rest_checks_life_order_and_nutrition_without_skipping_time() {
        let (mut w, _rx) = world();
        let p = w.players.get_mut(&1).unwrap();
        p.character.hp = 90;
        p.character.needs.water = 6000;
        let start = |id| request(id, 0, NeedsAction::StartRest);
        let cancel = |id, action_id| request(id, 0, NeedsAction::CancelRest { action_id });
        w.needs_request(1, start(1));
        w.needs_request(1, start(2));
        w.chat(1, "hello".into()).unwrap();
        for _ in 0..151 {
            w.tick();
        }
        let p = &w.players[&1];
        assert_eq!(w.clock.elapsed_ticks(), 151);
        assert_eq!(p.character.hp, 90);
        assert!(p.character.needs.food < FULL && p.character.needs.water < 6000);
        let view = p.rest_view().unwrap();
        assert!(view.healing_blocked);
        assert_eq!(
            (view.action_id, view.remaining_seconds, view.heal_in),
            (1, 175, 5)
        );
        w.needs_request(1, cancel(3, 1));
        w.needs_request(1, start(4));
        w.needs_request(1, cancel(5, 1));
        w.needs_request(1, cancel(4, 4));
        w.needs_request(
            1,
            NeedsRequest {
                generation: 2,
                ..cancel(6, 4)
            },
        );
        assert_eq!(w.players[&1].rest_view().unwrap().action_id, 4);
        assert_eq!(w.players[&1].connection.inputs.last_seq, 0);
        w.chat(1, "/spawn".into()).unwrap();
        assert!(w.players[&1].actions.rest().is_none());
        w.tick();
        let p = w.players.get_mut(&1).unwrap();
        p.character.needs.water = FULL;
        p.character.needs.food = 6000;
        w.needs_request(1, start(6));
        w.tick();
        assert!(w.players[&1].rest_view().unwrap().healing_blocked);
        let p = w.players.get_mut(&1).unwrap();
        p.character.needs.food = 0;
        p.character.needs.damage_ticks = GRACE - 1;
        w.tick();
        assert_eq!(w.players[&1].character.hp, 88);
        assert!(w.players[&1].actions.rest().is_none());
        w.mode = GameMode::Sandbox;
        w.frontier.roster = None; // A sandbox has no survival roster.
        w.needs_request(1, start(7));
        let before = w.players[&1].character.recovery;
        w.tick();
        assert!(w.players[&1].actions.rest().is_none());
        assert_eq!(w.players[&1].character.recovery, before);
    }

    #[test]
    fn exploration_cost_grace_rescue_and_recurring_damage() {
        let mut n = Needs::new(1);
        let mut idle = n;
        for _ in 0..90000 {
            assert_eq!(n.tick(true), 0);
            idle.tick(false);
        }
        assert_eq!((n.food, n.water, idle.water), (4000, 0, 2000));
        for _ in 1..GRACE {
            assert_eq!(n.tick(false), 0);
        }
        let mut rescued = n;
        rescued.restore(UseEffect::Water(5000)).unwrap();
        assert_eq!(rescued.tick(false), 0);
        assert_eq!(rescued.damage_ticks, 0);
        assert_eq!(n.tick(false), 2);
        for _ in 1..DAMAGE_INTERVAL {
            assert_eq!(n.tick(false), 0);
        }
        assert_eq!(n.tick(false), 2);
        for _ in 90000..150000 {
            rescued.tick(true);
        }
        assert_eq!(rescued.food, 0);
        rescued.restore(UseEffect::Food(4500)).unwrap();
        assert_eq!(rescued.food, 4500);
    }

    #[test]
    fn consumption_checks_id_revision_fullness_and_replay_before_commit() {
        let (mut w, _rx) = world();
        let use_food = NeedsAction::Use {
            slot: 1,
            item_id: RATION.into(),
        };
        let original = w.players[&1].character.inventory.clone();
        w.needs_request(1, request(1, 0, use_food.clone()));
        w.players.get_mut(&1).unwrap().character.needs.food = 1250;
        w.needs_request(1, request(1, 0, use_food.clone()));
        w.needs_request(1, request(2, 1, use_food.clone()));
        w.needs_request(
            1,
            request(
                3,
                0,
                NeedsAction::Use {
                    slot: 2,
                    item_id: RATION.into(),
                },
            ),
        );
        assert_eq!(w.players[&1].character.inventory, original);
        assert_eq!(w.players[&1].character.needs.food, 1250);
        w.needs_request(1, request(4, 0, use_food.clone()));
        w.needs_request(1, request(5, 0, use_food.clone()));
        assert_eq!(
            w.players[&1].character.inventory.slots[1],
            Some(stack(RATION, 1))
        );
        assert_eq!(w.players[&1].character.needs.food, 5750);
        w.needs_request(1, request(6, 1, use_food));
        assert_eq!(w.players[&1].character.inventory.slots[1], None);
        assert_eq!(w.players[&1].character.needs.food, FULL);
        assert_eq!(w.players[&1].connection.inputs.last_seq, 0);
        w.mode = GameMode::Sandbox;
        w.frontier.roster = None; // A sandbox has no survival roster.
        let before = w.players[&1].character.needs;
        w.needs_request(1, request(7, 2, NeedsAction::Claim));
        w.tick();
        assert_eq!(w.players[&1].character.needs, before);
        assert!(w.survival_view(&w.players[&1]).is_none());
    }

    #[test]
    fn empty_meters_share_one_deadline_and_water_wins_ties() {
        for (food, water, cause) in [
            (0, FULL, DeathCause::Starvation),
            (FULL, 0, DeathCause::Dehydration),
            (0, 0, DeathCause::Dehydration),
        ] {
            let (mut w, _rx) = world();
            let p = w.players.get_mut(&1).unwrap();
            p.character.hp = 4;
            p.character.needs.food = food;
            p.character.needs.water = water;
            p.character.needs.damage_ticks = GRACE - 1;
            w.tick();
            assert_eq!(w.players[&1].character.hp, 2);
            assert_eq!(w.players[&1].character.death_cause, None);
            for _ in 0..DAMAGE_INTERVAL {
                w.tick();
            }
            let p = w.players.get_mut(&1).unwrap();
            p.hurt(injury::Damage::OutOfWorld);
            assert_eq!(p.character.death_cause, Some(cause));
            assert!(p.character.inventory.is_empty());
            assert_eq!(w.survival_view(&w.players[&2]).unwrap().remains.len(), 1);
            assert_eq!(w.survival_view(&w.players[&2]).unwrap().death_cause, None);
        }
    }

    #[test]
    fn emergency_is_atomic_personal_and_survives_lethal_depletion_and_succession() {
        let (mut w, _rx) = world();
        let p = w.players.get_mut(&1).unwrap();
        let original = p.character.inventory.clone();
        p.character.inventory.slots.fill(Some(stack(RATION, 64)));
        p.character.inventory.slots[0] = None;
        p.character.inventory.slots[1] = None; // Room for food and water, but no bandage.
        let before = p.character.inventory.clone();
        w.needs_request(1, request(1, 0, NeedsAction::Claim));
        assert_eq!(w.players[&1].character.inventory, before);
        assert_eq!(w.players[&1].profile.cooldowns.claimed, None);
        w.players.get_mut(&1).unwrap().character.inventory = original;
        for id in 1..=2 {
            w.needs_request(
                id,
                NeedsRequest {
                    player_id: id,
                    ..request(2, 0, NeedsAction::Claim)
                },
            );
            assert_eq!(
                w.players[&id].character.inventory.slots[2],
                Some(stack(DRINK, 3))
            );
            assert_eq!(
                w.players[&id].character.inventory.slots[8],
                Some(stack(BANDAGE, 4))
            );
        }
        let p = w.players.get_mut(&1).unwrap();
        p.character.hp = 2;
        p.character.needs.water = 0;
        p.character.needs.damage_ticks = GRACE - 1;
        w.tick();
        assert!(w.awaiting_successor(1));
        assert_eq!(w.survival_view(&w.players[&2]).unwrap().remains.len(), 1);
        let frozen = w.players[&1].character.needs;
        w.tick();
        assert_eq!(w.players[&1].character.needs, frozen);
        w.new_character(1, 1);
        assert_eq!(w.players[&1].character.needs.water, FULL);
        assert_eq!(w.players[&1].character.needs.damage_ticks, 0);
        assert!(!w.matches_life(1, 1));
        w.needs_request(1, request(3, 0, NeedsAction::Claim));
        assert_eq!(w.players[&1].actions.needs_reply.0, 0);
        let mut r = request(1, 0, NeedsAction::Claim);
        r.generation = 2;
        w.needs_request(1, r.clone());
        assert_eq!(
            w.players[&1].character.inventory.slots[1],
            Some(stack(RATION, 2))
        );
        for _ in 2..CLAIM {
            w.clock.advance_tick();
        }
        r.request_id = 2;
        w.needs_request(1, r);
        assert_eq!(
            w.players[&1].character.inventory.slots[1],
            Some(stack(RATION, 3))
        );
    }

    #[test]
    fn expedition_sustainable_without_loot() {
        // Isolate food/water costs from AI and movement. No starter provisions,
        // no town stock. Exercise the same server actions as H, K and U.
        for moving in [false, true] {
            let (mut w, _rx) = world();
            let p = w.players.get_mut(&1).unwrap();
            p.character.inventory.slots.fill(None);
            let sources = [
                ([28, 8, 30], WATER, 0.),
                ([30, 8, 32], LEAVES, std::f32::consts::FRAC_PI_2),
            ];
            if moving {
                p.character.body.position = [28.5, 7., 32.5];
                for (target, block, _) in sources {
                    w.terrain.set(target, block);
                }
            }
            let mut seq = 0;
            let mut send = |w: &mut VoxelWorld, action| {
                seq += 1;
                w.needs_request(
                    1,
                    request(seq, w.players[&1].character.inventory.revision, action),
                );
            };
            let period = if moving { REGROW } else { CLAIM };
            let mut low = [FULL; 2];
            for _ in 0..(180 * MINUTE / period) {
                for _ in 0..period {
                    w.clock.advance_tick();
                    assert_eq!(
                        w.players.get_mut(&1).unwrap().character.needs.tick(moving),
                        0
                    );
                }
                let n = w.players[&1].character.needs;
                low = [low[0].min(n.food), low[1].min(n.water)];
                if moving {
                    for (target, expected, yaw) in sources {
                        send(
                            &mut w,
                            NeedsAction::Gather {
                                target,
                                expected,
                                yaw,
                                pitch: 0.,
                            },
                        );
                    }
                } else {
                    send(&mut w, NeedsAction::Claim);
                    assert_eq!(w.needs_view(&w.players[&1]).claim_in, 1800);
                    let bag = w.players[&1].character.inventory.clone();
                    send(&mut w, NeedsAction::Claim);
                    assert_eq!(w.players[&1].character.inventory, bag);
                }
                let food = if moving { BERRIES } else { RATION };
                send(
                    &mut w,
                    NeedsAction::Use {
                        slot: 0,
                        item_id: food.into(),
                    },
                );
                if !moving {
                    send(
                        &mut w,
                        NeedsAction::Use {
                            slot: 1,
                            item_id: DRINK.into(),
                        },
                    );
                }
                let n = w.players[&1].character.needs;
                assert_eq!([n.food, n.water], [FULL; 2]);
            }
            assert_eq!(low, if moving { [8800, 8000] } else { [7120, 5200] });
            println!("180 min moving={moving} low={low:?}");
        }
    }

    #[test]
    fn water_and_harvest_recheck_first_surface_and_share_patch_across_replacement() {
        let (mut w, _rx) = world();
        let target = [28, 8, 30];
        for p in w.players.values_mut() {
            p.character.body.position = [28.5, 7., 32.5];
            p.character.needs.water = 200;
        }
        let gather = |expected| NeedsAction::Gather {
            target,
            expected,
            yaw: 0.,
            pitch: 0.,
        };
        w.terrain.set(target, WATER);
        w.terrain.set([28, 8, 31], STONE);
        w.needs_request(1, request(1, 0, gather(WATER)));
        w.terrain.set([28, 8, 31], AIR);
        w.needs_request(1, request(2, 0, gather(LEAVES)));
        w.players.get_mut(&1).unwrap().character.body.position[2] = 35.;
        w.needs_request(1, request(3, 0, gather(WATER)));
        assert_eq!(w.players[&1].character.needs.water, 200);
        w.players.get_mut(&1).unwrap().character.body.position[2] = 32.5;
        w.needs_request(1, request(4, 0, gather(WATER)));
        assert_eq!(w.players[&1].character.needs.water, FULL);
        assert_eq!(w.players[&1].character.inventory.revision, 0);
        w.terrain.set(target, LEAVES);
        w.needs_request(1, request(5, 0, gather(LEAVES)));
        assert_eq!(
            w.players[&1].character.inventory.slots[3],
            Some(stack(BERRIES, 1))
        );
        w.terrain.set(target, AIR);
        w.terrain.set(target, GRASS);
        w.needs_request(
            2,
            NeedsRequest {
                player_id: 2,
                ..request(1, 0, gather(GRASS))
            },
        );
        assert_eq!(w.players[&2].character.inventory.revision, 0);
        for _ in 0..REGROW {
            w.clock.advance_tick();
        }
        w.needs_request(
            2,
            NeedsRequest {
                player_id: 2,
                ..request(2, 0, gather(GRASS))
            },
        );
        assert_eq!(
            w.players[&2].character.inventory.slots[3],
            Some(stack(BERRIES, 1))
        );
    }

    #[test]
    fn offline_freezes_fractional_costs_and_bad_records_cannot_be_loaded() {
        let (mut w, _rx) = world();
        let dir = crate::test_dir("needs");
        let path = dir.path().join("world.bin");
        w.needs_request(1, request(1, 0, NeedsAction::Claim));
        w.tick();
        let before = w.players[&1].character.needs;
        assert!(before.food_cost > 0);
        let recovery = w.players[&1].character.recovery;
        w.needs_request(1, request(2, 1, NeedsAction::StartRest));
        assert!(w.players[&1].actions.rest().is_some());
        w.unregister_player(1);
        for _ in 0..30 {
            w.tick();
        }
        w.save(&path).unwrap();
        let mut loaded = VoxelWorld::load(&path).unwrap();
        let (tx, _rx) = mpsc::channel(512);
        loaded
            .register_profile(4, [1; 16], "again".into(), tx)
            .unwrap();
        assert_eq!(loaded.players[&4].character.needs, before);
        assert_eq!(loaded.players[&4].character.recovery, recovery);
        assert!(loaded.players[&4].actions.rest().is_none());
        assert_eq!(
            loaded.players[&4].character.inventory.slots[1],
            Some(stack(RATION, 3))
        );
        assert_eq!(loaded.players[&4].actions.needs_reply.0, 0);
        let bytes = std::fs::read(&path).unwrap();
        for bad in [
            None,
            Some(Needs {
                food: 10001,
                ..before
            }),
            Some(Needs {
                generation: 2,
                ..before
            }),
            Some(Needs {
                water_cost: 45,
                ..before
            }),
            Some(Needs {
                damage_ticks: 1,
                ..before
            }),
        ] {
            let mut manifest: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
            let bodies = &mut manifest.survival.as_mut().unwrap().bodies;
            bodies.remove(&[1; 16]);
            if let Some(n) = bad {
                bodies.insert(
                    [1; 16],
                    SavedNeeds::capture(n, loaded.players[&4].profile.cooldowns),
                );
            }
            let mut broken = bytes[..8].to_vec();
            broken.extend(rmp_serde::to_vec(&manifest).unwrap());
            std::fs::write(&path, &broken).unwrap();
            assert!(VoxelWorld::open_or_create(&path, GameMode::Sandbox).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), broken);
        }
    }
}
