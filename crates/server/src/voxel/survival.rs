//! A profile survives death. Its current life and the public drops are committed together.
use super::*;
use crate::{items::InstanceCheck, player_data::PlayerData};

mod actions;
pub(crate) use actions::commit_swing;
mod driver_death;
#[cfg(test)]
mod utility_tests;

#[derive(Clone, Serialize, Deserialize)]
struct Bag {
    id: u64,
    position: [f32; 3],
    stacks: Vec<InventoryEntry>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct SurvivalArchive {
    #[serde(deserialize_with = "read_unique_profiles")]
    pub(super) lives: BTreeMap<[u8; 16], CharacterLife>,
    last_id: u64,
    columns: BTreeMap<[i32; 2], Vec<Bag>>,
    pub(super) bodies: BTreeMap<[u8; 16], needs::SavedNeeds>,
    pub(super) patches: BTreeMap<[i32; 2], WorldClock>,
    pub(super) recovery: Option<BTreeMap<[u8; 16], recovery::Recovery>>,
    pub(super) thermal: Option<BTreeMap<[u8; 16], thermal::Thermal>>,
    pub(super) injuries: Option<BTreeMap<[u8; 16], injury::Injuries>>,
    #[serde(deserialize_with = "read_profiles")]
    pub(super) deaths: Option<Deaths>,
    #[serde(deserialize_with = "read_profiles")]
    pub(super) progression: Option<Profiles<Progression>>,
}

type Profiles<T> = BTreeMap<[u8; 16], T>;
type Deaths = Profiles<(u32, DeathCause)>;

fn read_profiles<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<Profiles<T>>, D::Error> {
    read_unique_profiles(d).map(Some)
}

// The ordinary map decoder would silently keep the last generation for a repeated UUID.
fn read_unique_profiles<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Profiles<T>, D::Error> {
    struct ProfileVisitor<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for ProfileVisitor<T> {
        type Value = Profiles<T>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("one record per profile UUID")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> std::result::Result<Self::Value, M::Error> {
            let mut records = Profiles::new();
            while let Some((id, record)) = map.next_entry()? {
                if records.insert(id, record).is_some() {
                    return Err(serde::de::Error::custom("duplicate profile UUID"));
                }
            }
            Ok(records)
        }
    }
    d.deserialize_map(ProfileVisitor(std::marker::PhantomData))
}

impl SurvivalArchive {
    pub(super) fn record(&mut self, uuid: [u8; 16], p: &Player) {
        self.lives.insert(uuid, p.character.life);
        self.progression
            .get_or_insert_default()
            .insert(uuid, p.character.progression.clone());
        let deaths = self.deaths.get_or_insert_default();
        if let Some(cause) = p.character.death_cause {
            deaths.insert(uuid, (p.character.life.generation, cause));
        } else {
            deaths.remove(&uuid);
        }
        self.injuries
            .get_or_insert_default()
            .insert(uuid, p.character.injuries);
        self.thermal
            .get_or_insert_default()
            .insert(uuid, p.character.thermal);
        self.bodies.insert(
            uuid,
            needs::SavedNeeds::capture(p.character.needs, p.profile.cooldowns),
        );
        self.recovery
            .get_or_insert_default()
            .insert(uuid, p.character.recovery);
    }

    pub(super) fn validate<'a>(
        &self,
        players: impl ExactSizeIterator<Item = &'a PlayerData>,
        clock: WorldClock,
        instances: &mut InstanceCheck,
    ) -> Result<()> {
        let progression = self
            .progression
            .as_ref()
            .context("missing progression archive")?;
        let deaths = self.deaths.as_ref().context("missing death archive")?;
        anyhow::ensure!(
            deaths.len() == self.lives.values().filter(|l| l.died_at.is_some()).count(),
            "death count mismatch"
        );
        let injuries = self.injuries.as_ref().context("missing injury archive")?;
        let thermal = self.thermal.as_ref().context("missing thermal archive")?;
        let recovery = self.recovery.as_ref().context("missing recovery archive")?;
        anyhow::ensure!(
            players.len() == self.lives.len()
                && progression.len() == players.len()
                && self.bodies.len() == players.len()
                && injuries.len() == players.len()
                && thermal.len() == players.len()
                && recovery.len() == players.len()
                && self.patches.iter().all(|(&[x, z], &t)| t <= clock
                    && (-4096..4096).contains(&x)
                    && (-4096..4096).contains(&z)),
            "survival profile count mismatch"
        );
        for player in players {
            let life = self
                .lives
                .get(&player.uuid)
                .context("missing character life")?;
            anyhow::ensure!(
                progression
                    .get(&player.uuid)
                    .is_some_and(|p| p.generation() == life.generation),
                "missing or mismatched character progression"
            );
            anyhow::ensure!(
                self.bodies
                    .get(&player.uuid)
                    .is_some_and(|n| n.valid(*life, clock))
                    && injuries.get(&player.uuid).is_some_and(|i| i.valid(*life))
                    && thermal.get(&player.uuid).is_some_and(|t| t.valid(*life))
                    && recovery.get(&player.uuid).is_some_and(|r| r.valid(*life))
                    && deaths.get(&player.uuid).map(|d| d.0)
                        == life.died_at.map(|_| life.generation)
                    && life.generation > 0
                    && life.died_at.is_none_or(|at| at <= clock)
                    && (player.health == 0.0) == life.died_at.is_some()
                    && (life.died_at.is_none()
                        || (player.inventory.is_empty()
                            && valid_position(player.pos.map(|x| x as f32)))),
                "invalid character life or dead inventory"
            );
            if let Some((_, cause)) = deaths.get(&player.uuid) {
                let (body, _) = self.bodies[&player.uuid].restore();
                let wounds = injuries[&player.uuid];
                let consistent = match cause {
                    DeathCause::Unknown | DeathCause::OutOfWorld => true,
                    DeathCause::Combat | DeathCause::BloodLoss => wounds.bleeding(),
                    DeathCause::Hypothermia => thermal[&player.uuid].cold() == Cold::Severe,
                    DeathCause::Starvation | DeathCause::Dehydration => body.matches_death(*cause),
                };
                anyhow::ensure!(consistent, "death cause conflicts with final body state");
            }
        }
        let mut ids = BTreeSet::new();
        let registry = crate::items::registry()?;
        anyhow::ensure!(self.last_id < i64::MAX as u64, "invalid remains counter");
        for (&column, bags) in &self.columns {
            anyhow::ensure!(!bags.is_empty(), "empty remains column");
            for bag in bags {
                anyhow::ensure!(
                    (1..=self.last_id).contains(&bag.id)
                        && ids.insert(bag.id)
                        && valid_position(bag.position)
                        && column_at(bag.position) == column
                        && (1..=INVENTORY_SLOTS).contains(&bag.stacks.len()),
                    "invalid remains bag"
                );
                for item in &bag.stacks {
                    persistence::validate_saved_id(&item.item_id)?;
                    anyhow::ensure!(
                        (1..=registry.stack_limit(&item.item_id)).contains(&item.quantity),
                        "invalid remains item"
                    );
                    instances.check(&item.item_id, item.quantity, item.instance)?;
                }
            }
        }
        Ok(())
    }

    fn nearby(&self, position: [f32; 3]) -> impl Iterator<Item = &Bag> {
        let [x, z] = column_at(position);
        (x - 1..=x + 1)
            .flat_map(move |cx| (z - 1..=z + 1).map(move |cz| [cx, cz]))
            .filter_map(|c| self.columns.get(&c))
            .flatten()
            .filter(move |bag| distance(position, bag.position) <= 16.0)
    }
}

impl VoxelWorld {
    pub(super) fn captured_survival(&self) -> Option<SurvivalArchive> {
        if self.mode != GameMode::Survival {
            return None;
        }
        let mut archive = self.survival.clone();
        // Require all maps even before the first login.
        archive.progression.get_or_insert_default();
        archive.deaths.get_or_insert_default();
        archive.injuries.get_or_insert_default();
        archive.thermal.get_or_insert_default();
        archive.recovery.get_or_insert_default();
        for p in self.players.values() {
            if let Some(uuid) = p.profile.uuid {
                archive.record(uuid, p);
            }
        }
        Some(archive)
    }

    pub(super) fn restore_survival(&mut self, saved: Option<SurvivalArchive>) -> Result<()> {
        if self.mode == GameMode::Sandbox {
            return Ok(());
        }
        self.survival = saved.context("missing survival archive")?;
        anyhow::ensure!(
            self.survival
                .columns
                .keys()
                .all(|&c| self.terrain.has_column(c)),
            "remains outside explored world"
        );
        Ok(())
    }

    pub(crate) fn take_survival_dirty(&mut self) -> bool {
        std::mem::take(&mut self.survival_dirty)
    }

    pub(crate) fn awaiting_successor(&self, id: u32) -> bool {
        self.players
            .get(&id)
            .is_some_and(|p| p.life_phase() == LifePhase::AwaitingSuccessor)
    }

    /* Use the verified constructor for both first login and succession. Keep random identity and registry access outside it.
     * Origin Rust: pub(super) fn starter(&self) -> Result<InventoryEntry> {
     *     let durability = self
     *         .registry
     *         .get(CROWBAR)
     *         .and_then(|d| d.durability_max)
     *         .context("missing starter tool durability")?;
     *     Ok(InventoryEntry {
     *         item_id: CROWBAR.into(),
     *         quantity: 1,
     *         instance: Some(ItemInstance {
     *             uuid: *uuid::Uuid::new_v4().as_bytes(),
     *             durability,
     *         }),
     *     })
     * }
     */
    pub(super) fn starter(&mut self, uuid: [u8; 16]) -> Result<InventoryEntry> {
        self.starter_instance(Some(uuid), CharacterLife::default())
            .map(ownership::starter)
    }

    fn starter_instance(
        &mut self,
        profile: Option<[u8; 16]>,
        life: CharacterLife,
    ) -> Result<ItemInstance> {
        let durability = self
            .registry
            .get(CROWBAR)
            .and_then(|d| d.durability_max)
            .context("missing starter tool durability")?;
        let uuid = if let Some(profile) = profile {
            let roster = self
                .frontier
                .roster
                .as_mut()
                .context("missing survival roster")?;
            // The allocator registers its batch only on success. start_life
            // rejects residents, duplicate/living profiles and wrong successors
            // before changing any score. No session is published on failure.
            self.restored_instances
                .allocate_tool_uuids_then(1, |batch| {
                    let &[tool] = batch else {
                        return Err("missing allocated starter UUID");
                    };
                    // Resident IDs are in the high half. Zero probes only
                    // the UUID index and never denotes a session or actor.
                    if tool == profile
                        || roster.taken(0, tool)
                        || self.frontier.fleet.tool_owner(&tool).is_some()
                    {
                        return Err("starter UUID conflict");
                    }
                    roster.start_life(profile, life).map_err(|error| {
                        tracing::error!(?error, "survival life registration rejected");
                        "survival life registration rejected"
                    })?;
                    Ok(tool)
                })
                .map_err(anyhow::Error::msg)?
        } else {
            // Anonymous sessions have no persistent identity or reputation.
            self.restored_instances
                .allocate_tool_uuids(1)?
                .pop()
                .context("missing allocated starter UUID")?
        };
        Ok(ItemInstance { uuid, durability })
    }

    pub(super) fn retire_survivor(&mut self, id: u32) -> bool {
        let Some(p) = self.players.get(&id) else {
            return false;
        };
        if p.character.life.died_at.is_some() {
            return false;
        }
        let parking = match driver_death::prepare(self, id, p) {
            Ok(plan) => plan,
            Err(error) => {
                tracing::error!(id, %error, "driver death preflight rejected");
                return false;
            }
        };
        let Some(p) = self.players.get_mut(&id) else {
            return false;
        };
        // The verified transition below accepts every not-yet-retired life.
        // No other world mutation can intervene between the two commits.
        let drop_position =
            match driver_death::retire(&mut self.frontier, &self.terrain, self.clock, p, parking) {
                Ok(position) => position,
                Err(error) => {
                    tracing::error!(id, %error, "survival retirement rejected");
                    return false;
                }
            };
        /* Commit life and inventory before publishing any world effects.
         * Origin Rust: if p.life_phase() == LifePhase::AwaitingSuccessor {
         *     return;
         * }
         * p.life.died_at = Some(self.clock);
         */
        let settlement = p.retire(self.clock);
        if matches!(settlement, ownership::Settlement::AlreadyDead) {
            return false;
        }
        if !valid_position(p.character.body.position) {
            // Out-of-bounds falls have no legal drop coordinate. Prefer the
            // last column, even if builders have occupied every spawn site.
            let [x, _, z] = p.character.body.position;
            let fallback = [x, 1.0, z];
            p.character.body.position =
                if valid_position(fallback) && self.terrain.has_column(column_at(fallback)) {
                    terrain::standing_position(&self.terrain, x.floor() as i32, z.floor() as i32)
                        .unwrap_or(fallback)
                } else {
                    self.spawn_sites.first().copied().unwrap_or([0.5, 1.0, 0.5])
                };
        }
        let position = drop_position.unwrap_or(p.character.body.position);
        let generation = p.character.life.generation;
        /* Only publish a nonempty first settlement.
         * Origin Rust: let stacks: Vec<_> = std::mem::take(&mut p.inventory)
         *     .slots
         *     .into_iter()
         *     .flatten()
         *     .collect();
         * if !stacks.is_empty() {
         */
        if let ownership::Settlement::Drop(stacks) = settlement {
            self.survival.last_id += 1;
            self.survival
                .columns
                .entry(column_at(position))
                .or_default()
                .push(Bag {
                    id: self.survival.last_id,
                    position,
                    stacks,
                });
        }
        self.survival_dirty = true;
        self.note(format!("玩家 {id} 的第 {generation} 代角色已死亡。"));
        true
    }

    pub(crate) fn new_character(&mut self, id: u32, generation: u32) {
        let Some(p) = self.players.get(&id) else {
            return;
        };
        /* Use the same checked successor gate before querying spawn sites and generating a UUID.
         * Origin Rust: if self.mode != GameMode::Survival
         *     || p.life_phase() != LifePhase::AwaitingSuccessor
         *     || p.life.generation != generation
         * {
         *     return;
         * }
         * let Some(next) = generation.checked_add(1) else {
         *     return;
         * };
         */
        if self.mode != GameMode::Survival {
            return;
        }
        let Some(next) = ownership::successor(p.character.life, generation) else {
            return;
        };
        let profile = p.profile.uuid;
        let Some(position) = self.spawn_position(id) else {
            self.players.get_mut(&id).unwrap().actions.container_error =
                "出生点暂时被占用，请稍后重试。".into();
            return;
        };
        /* The verified commit constructs the crowbar from the instance.
         * Origin Rust: let Ok(starter) = self.starter() else {
         */
        let instance = match self.starter_instance(
            profile,
            CharacterLife {
                generation: next,
                died_at: None,
            },
        ) {
            Ok(instance) => instance,
            Err(error) => {
                tracing::error!(id, %error, "cannot start successor");
                return;
            }
        };
        let p = self
            .players
            .get_mut(&id)
            .expect("starter allocation cannot remove the player");
        /* Grant the starter in the verified generation commit.
         * Origin Rust: p.life = CharacterLife {
         *     generation: next,
         *     died_at: None,
         * };
         */
        let next = p.start_successor(position, generation, instance, &self.gameplay);
        /* The verified transition already installed the starter.
         * Origin Rust: p.inventory.slots[0] = Some(starter);
         */
        self.survival_dirty = true;
        self.note(format!("玩家 {id} 的第 {next} 代角色已进入世界。"));
    }

    #[cfg(test)]
    pub(super) fn survival_view(&self, p: &Player) -> Option<Box<SurvivalSnapshot>> {
        let id = self
            .players
            .iter()
            .find_map(|(&id, other)| std::ptr::eq(p, other).then_some(id))?;
        self.survival_view_for(id, p)
    }

    pub(super) fn survival_view_for(&self, id: u32, p: &Player) -> Option<Box<SurvivalSnapshot>> {
        if self.mode != GameMode::Survival {
            return None;
        }
        let mut remains = self.remains_view(id, p);
        // The water material is opaque. Float only the marker. Reach and
        // line of sight are always measured against the original location.
        for marker in &mut remains {
            let mut cell = marker.position.map(|x| x.floor() as i32);
            while cell[1] < WORLD_HEIGHT && self.terrain.get(cell) == WATER {
                cell[1] += 1;
                marker.position[1] = cell[1] as f32;
            }
        }
        Some(Box::new(SurvivalSnapshot {
            utility: p.actions.utility_reply.clone(),
            craft: p.craft_view().map(|mut view| {
                // Death retains progression, but ends the actionable UI and its feedback.
                if p.character.life.died_at.is_some() {
                    view.result = None;
                }
                view
            }),
            life: p.character.life,
            death_cause: p.character.death_cause,
            needs: self.needs_view(p),
            remains,
        }))
    }

    fn transfer_remains(&mut self, id: u32, column: [i32; 2], bag_id: u64) -> bool {
        let p = self.players.get_mut(&id).unwrap();
        /* Resolve definition limits in original order and verify all inserts and remaining stacks together.
         * Origin Rust: let Ok(next) = inventory::next_revision(p.inventory.revision) else {
         *     return true;
         * };
         * let bags = self.survival.columns.get_mut(&column).unwrap();
         * let bag = bags.iter_mut().find(|b| b.id == bag_id).unwrap();
         * let mut moved = 0;
         * bag.stacks.retain_mut(|item| {
         *     let n = insert(
         *         self.registry.stack_limit(&item.item_id),
         *         &mut p.inventory.slots,
         *         item,
         *     );
         *     item.quantity -= n;
         *     moved += n;
         *     item.quantity != 0
         * });
         */
        let bags = self.survival.columns.get_mut(&column).unwrap();
        let bag = bags.iter_mut().find(|b| b.id == bag_id).unwrap();
        let limits: Vec<_> = bag
            .stacks
            .iter()
            .map(|item| self.registry.stack_limit(&item.item_id))
            .collect();
        let Ok(moved) = ownership::collect(&mut p.character.inventory, &mut bag.stacks, &limits)
        else {
            return true;
        };
        if moved == 0 {
            p.actions.container_error = "背包已满，遗物仍留在原地。".into();
            return true;
        }
        /* The verified collection increments the revision only on a positive transfer.
         * Origin Rust: p.inventory.revision = next;
         */
        p.actions.container_error.clear();
        if bag.stacks.is_empty() {
            bags.retain(|b| b.id != bag_id);
            if bags.is_empty() {
                self.survival.columns.remove(&column);
            }
        }
        self.survival_dirty = true;
        self.note(format!("玩家 {id} 拾取了 {moved} 件遗物。"));
        true
    }
}

#[cfg(test)]
mod progression_tests;
#[cfg(test)]
#[cfg(test)]
mod tests {
    use super::*;
    // Two legacy scenarios set a non-initial generation directly. Seed
    // their complete matching profiles before exercising live transitions.
    fn seed_fixture_roster(w: &mut VoxelWorld) {
        let archive = w.captured_survival().unwrap();
        w.frontier.roster = Some(
            survivors::roster::Roster::from_current_lives(w.world_seed, w.clock, &archive.lives)
                .unwrap(),
        );
    }

    pub(super) fn fixture() -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
        let mut w = VoxelWorld::fixture(1);
        w.npcs.clear();
        w.mode = GameMode::Survival;
        let (tx, rx) = mpsc::channel(512);
        w.register_profile(1, [1; 16], "Alice".into(), tx.clone())
            .unwrap();
        w.register_profile(2, [2; 16], "Bob".into(), tx).unwrap();
        (w, rx)
    }

    #[test]
    fn empty_death_repeat_and_generation_exhaustion_never_issue_extra_starters() {
        let (mut w, _rx) = fixture();
        let p = w.players.get_mut(&1).unwrap();
        p.character.inventory.slots.fill(None);
        p.character.inventory.revision = 91;
        p.character.inventory.selected = 8;
        p.character.life.generation = u32::MAX - 1;
        p.character.progression = Progression::new(u32::MAX - 1).unwrap();
        seed_fixture_roster(&mut w);
        w.players
            .get_mut(&1)
            .unwrap()
            .hurt(injury::Damage::OutOfWorld);
        w.end_life(1);
        assert_eq!(
            w.players[&1].character.inventory,
            PlayerInventory::default()
        );
        assert!(w.survival.columns.is_empty());
        assert_eq!(w.survival.last_id, 0);
        assert!(w.take_survival_dirty());
        w.players
            .get_mut(&1)
            .unwrap()
            .hurt(injury::Damage::OutOfWorld);
        w.end_life(1);
        w.new_character(1, u32::MAX);
        assert!(!w.take_survival_dirty());
        assert!(w.awaiting_successor(1));
        w.new_character(1, u32::MAX - 1);
        let bag = w.players[&1].character.inventory.clone();
        assert_eq!(bag.len(), 4);
        let starter = bag.slots[0].clone().unwrap();
        assert_eq!(starter.item_id, CROWBAR);
        assert_eq!(starter.quantity, 1);
        assert!(starter.instance.is_some());
        assert_eq!(w.players[&1].character.life.generation, u32::MAX);
        assert_eq!(w.players[&1].character.progression.generation(), u32::MAX);
        w.new_character(1, u32::MAX - 1);
        assert_eq!(w.players[&1].character.inventory, bag);
        assert!(w
            .players
            .get_mut(&1)
            .unwrap()
            .character
            .progression
            .practice(exa_model::progression::Skill::Mechanics, 7));
        let final_progression = w.players[&1].character.progression.clone();
        w.players
            .get_mut(&1)
            .unwrap()
            .hurt(injury::Damage::OutOfWorld);
        w.end_life(1);
        let death = w.players[&1].character.life;
        assert!(w.take_survival_dirty());
        w.players
            .get_mut(&1)
            .unwrap()
            .hurt(injury::Damage::OutOfWorld);
        w.end_life(1);
        w.new_character(1, u32::MAX);
        assert_eq!(w.players[&1].character.life, death);
        assert_eq!(w.players[&1].character.progression, final_progression);
        assert!(w.players[&1].character.inventory.is_empty());
        assert!(!w.take_survival_dirty());
        assert_eq!(w.survival.last_id, 1);
        assert_eq!(
            w.survival.columns.values().next().unwrap()[0].stacks,
            [
                starter,
                bag.slots[1].clone().unwrap(),
                bag.slots[2].clone().unwrap(),
                bag.slots[8].clone().unwrap()
            ]
        );
    }

    #[test]
    fn mixed_remains_preserve_residue_order_and_limit_indices_after_removal() {
        let mut bag = PlayerInventory::default();
        let stack = |id: &str, quantity| InventoryEntry {
            item_id: id.into(),
            quantity,
            instance: None,
        };
        let tool = |n| InventoryEntry {
            item_id: CROWBAR.into(),
            quantity: 1,
            instance: Some(ItemInstance {
                uuid: [n; 16],
                durability: n.into(),
            }),
        };
        bag.slots.fill(Some(stack("full", 64)));
        bag.slots[2] = Some(stack("a", 1));
        bag.slots[3] = Some(stack("b", 4));
        let mut items = vec![tool(1), stack("a", 2), stack("b", 5), tool(2)];
        let limits = [1, 3, 5, 1];
        bag.revision = i64::MAX as u64;
        let before = items.clone();
        let original = bag.clone();
        assert!(ownership::collect(&mut bag, &mut items, &limits).is_err());
        assert_eq!(bag, original);
        assert_eq!(items, before);
        bag.revision = 0;
        assert_eq!(ownership::collect(&mut bag, &mut items, &limits), Ok(3));
        assert_eq!(items, [tool(1), stack("b", 4), tool(2)]);
        assert_eq!(bag.slots[2], Some(stack("a", 3)));
        assert_eq!(bag.slots[3], Some(stack("b", 5)));
        assert_eq!(bag.revision, 1);
        assert_eq!(ownership::collect(&mut bag, &mut items, &[1, 5, 1]), Ok(0));
        assert_eq!(items, [tool(1), stack("b", 4), tool(2)]);
        assert_eq!(bag.revision, 1);
    }

    #[test]
    fn public_bag_respects_reach_visibility_space_and_instance_identity() {
        let (mut w, mut rx) = fixture();
        let p = w.players.get_mut(&1).unwrap();
        p.character.body.position = [28.5, 7.0, 32.5];
        p.character.inventory.slots[0]
            .as_mut()
            .unwrap()
            .instance
            .as_mut()
            .unwrap()
            .durability = 8;
        let tool = p.character.inventory.slots[0].clone().unwrap();
        let stack = |quantity| {
            Some(InventoryEntry {
                item_id: "exa:stone".into(),
                quantity,
                instance: None,
            })
        };
        p.character.inventory.slots[1..].fill(None);
        p.character.inventory.slots[35] = stack(6);
        p.hurt(injury::Damage::OutOfWorld);
        p.actions.open_container = Some([26, 7, 30]);
        w.input(
            1,
            1,
            PlayerInput {
                pickup: true,
                ..Default::default()
            },
        )
        .unwrap();
        w.tick();
        let p = &w.players[&1];
        assert!(
            p.actions.open_container.is_none()
                && p.character.inventory.is_empty()
                && p.connection.inputs.inbox.is_empty()
        );
        assert!(p.character.life.died_at.is_some());
        let mut seen = false;
        while let Ok(msg) = rx.try_recv() {
            if let ServerMessage::World3d(world_frame) = msg {
                let s = world_frame.snapshot;
                assert!(s.actors.iter().all(|a| a.id != 1));
                seen = true;
            }
        }
        assert!(seen);
        assert!(w.take_survival_dirty());
        w.tick();
        assert!(!w.take_survival_dirty());
        w.terrain.set([28, 7, 32], WATER);
        assert_eq!(
            w.survival_view(&w.players[&1]).unwrap().remains[0].position[1],
            8.
        );
        assert_eq!(w.survival.columns[&[1, 2]][0].position[1], 7.);
        w.terrain.set([28, 7, 32], AIR);
        w.players.get_mut(&2).unwrap().character.body.position = [28.5, 7.0, 30.5];
        assert!(!w.collect_remains(2));
        w.players.get_mut(&2).unwrap().character.body.position = [28.5, 7.0, 30.8];
        w.terrain.set([28, 7, 31], STONE);
        assert!(!w.collect_remains(2));
        w.terrain.set([28, 7, 31], AIR);
        let bag = &mut w.players.get_mut(&2).unwrap().character.inventory;
        bag.slots.fill(stack(64));
        assert!(w.collect_remains(2));
        assert_eq!(w.players[&2].character.inventory.revision, 0);
        w.players.get_mut(&2).unwrap().character.inventory.slots[0] = stack(62);
        w.action(
            2,
            PlayerInput {
                pickup: true,
                ..Default::default()
            },
        );
        let left = &w.survival.columns[&[1, 2]][0].stacks;
        assert_eq!(left, &[tool.clone(), stack(4).unwrap()]);
        assert_eq!(w.players[&2].character.inventory.slots[0], stack(64));
        w.players
            .get_mut(&2)
            .unwrap()
            .character
            .inventory
            .slots
            .fill(None);
        assert!(w.collect_remains(2));
        assert!(!w.collect_remains(2));
        assert_eq!(w.players[&2].character.inventory.slots[0], Some(tool));
        assert_eq!(w.players[&2].character.inventory.slots[1], stack(4));
        assert_eq!(w.players[&2].character.inventory.revision, 2);
        assert!(w.survival.columns.is_empty());
    }

    #[test]
    fn input_ack_skips_discarded_and_waiting_actions_across_death() {
        let (mut w, mut rx) = fixture();
        w.unregister_player(2);
        let action = PlayerInput {
            pickup: true,
            yaw: 1.,
            ..Default::default()
        };
        w.input(1, 1, PlayerInput::default()).unwrap();
        w.input(1, 2, action).unwrap();
        w.tick();
        assert_eq!(w.players[&1].connection.inputs.inbox, [(2, action)]);
        let p = w.players.get_mut(&1).unwrap();
        p.character.hp = 4;
        p.hurt(injury::Damage::Enemy(GameMode::Survival));
        w.tick();
        assert!(w.awaiting_successor(1));
        assert_eq!(
            w.players[&1].character.death_cause,
            Some(DeathCause::Combat)
        );
        assert!(w.players[&1].connection.inputs.inbox.is_empty());
        assert!(w.input(1, 2, action).is_err());
        w.input(1, 3, action).unwrap();
        w.tick();
        let p = &w.players[&1];
        assert_eq!(p.connection.inputs.received, 3);
        assert_eq!(p.connection.inputs.last_seq, 1);
        assert!(p.connection.inputs.inbox.is_empty());
        w.new_character(1, 1);
        assert!(!w.awaiting_successor(1));
        // A delayed pickup consumes its stream number without reaching the successor.
        w.input_for_life(1, 1, 4, action).unwrap();
        assert_eq!(w.players[&1].connection.inputs.received, 4);
        assert_eq!(w.players[&1].connection.inputs.last_seq, 1);
        assert!(w.players[&1].connection.inputs.inbox.is_empty());
        let next = PlayerInput {
            yaw: -1.,
            ..Default::default()
        };
        w.input_for_life(1, 2, 5, next).unwrap();
        w.tick();
        assert_eq!(w.players[&1].character.yaw, next.yaw);
        assert!(w.players[&1].connection.inputs.inbox.is_empty());
        let mut acks = Vec::new();
        while let Ok(message) = rx.try_recv() {
            if let ServerMessage::World3d(world_frame) = message {
                let s = world_frame.snapshot;
                acks.push(s.seq);
            }
        }
        assert_eq!(acks, [1, 1, 1, 5]);
    }

    #[test]
    fn fall_precedes_metabolic_damage_and_drops_at_legal_position_once() {
        let (mut w, _rx) = fixture();
        let p = w.players.get_mut(&1).unwrap();
        p.character.body.position[1] = -3.;
        p.character.hp = 2;
        for _ in 0..91_799 {
            assert_eq!(p.character.needs.tick(true), 0);
        }
        let before = p.character.needs;
        w.tick();
        w.tick();
        let p = &w.players[&1];
        assert_eq!(p.character.death_cause, Some(DeathCause::OutOfWorld));
        assert_eq!(p.character.needs, before);
        assert!(valid_position(p.character.body.position));
        assert_eq!(w.survival.last_id, 1);
        assert_eq!(
            w.survival
                .nearby(p.character.body.position)
                .next()
                .unwrap()
                .position,
            p.character.body.position
        );
    }

    #[test]
    fn death_survives_reconnect_and_new_life_requires_matching_confirmation() {
        let (mut w, _rx) = fixture();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/life-tests");
        std::fs::create_dir_all(&root).unwrap();
        let dir = tempfile::tempdir_in(root).unwrap();
        let path = dir.path().join("world.bin");
        let old = w.players[&1].character.inventory.clone();
        w.new_character(1, 1);
        assert_eq!(w.players[&1].character.inventory, old);
        w.players
            .get_mut(&1)
            .unwrap()
            .hurt(injury::Damage::OutOfWorld);
        w.tick();
        let death = w.players[&1].character.life;
        let pos = w.players[&1].character.body.position;
        w.input(
            1,
            1,
            PlayerInput {
                forward: 1.,
                pickup: true,
                ..Default::default()
            },
        )
        .unwrap();
        w.tick();
        assert_eq!(w.players[&1].character.body.position, pos);
        assert_eq!(w.players[&1].connection.inputs.last_seq, 0);
        w.unregister_player(1);
        w.save(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        for variant in 0..5 {
            let mut save: Save = rmp_serde::from_slice(&original[8..]).unwrap();
            let records = &mut save.survival.as_mut().unwrap().deaths;
            match variant {
                0 => *records = None,
                1 => records.as_mut().unwrap().clear(),
                2 => records.as_mut().unwrap().get_mut(&[1; 16]).unwrap().0 += 1,
                3 => {
                    records
                        .as_mut()
                        .unwrap()
                        .insert([2; 16], (1, DeathCause::Combat));
                }
                4 => records.as_mut().unwrap().get_mut(&[1; 16]).unwrap().1 = DeathCause::BloodLoss,
                _ => unreachable!(),
            }
            let mut bytes = original[..8].to_vec();
            bytes.extend(rmp_serde::to_vec(&save).unwrap());
            std::fs::write(&path, &bytes).unwrap();
            assert!(VoxelWorld::load(&path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
        std::fs::write(&path, &original).unwrap();
        let mut w = VoxelWorld::load(&path).unwrap();
        let (tx, _rx) = mpsc::channel(512);
        w.register_profile(3, [1; 16], "Alice2".into(), tx.clone())
            .unwrap();
        assert_eq!(w.players[&3].character.life, death);
        assert_eq!(
            w.players[&3].character.death_cause,
            Some(DeathCause::OutOfWorld)
        );
        assert_eq!(w.players[&3].character.hp, 0);
        assert_eq!(w.players[&3].character.body.position, pos);
        assert_eq!(w.survival.nearby(pos).count(), 1);
        let sites = std::mem::take(&mut w.spawn_sites);
        w.new_character(3, 1);
        assert!(w.awaiting_successor(3));
        w.spawn_sites = sites;
        w.new_character(3, 2);
        assert!(w.awaiting_successor(3));
        w.new_character(3, 1);
        let new = w.players[&3].character.inventory.clone();
        assert_eq!(new.len(), 4);
        assert_ne!(new, old);
        w.new_character(3, 1);
        assert_eq!(w.players[&3].character.inventory, new);
        assert_eq!(w.players[&3].character.life.generation, 2);
        assert_eq!(w.players[&3].character.hp, 100);
        w.save(&path).unwrap();
        let mut reopened = VoxelWorld::load(&path).unwrap();
        reopened
            .register_profile(4, [1; 16], "Alice3".into(), tx)
            .unwrap();
        assert_eq!(reopened.players[&4].character.inventory, new);
        assert_eq!(reopened.players[&4].character.death_cause, None);
        assert_eq!(reopened.players[&4].character.life.generation, 2);
        // A reused tool UUID in the manifest must invalidate the whole checkpoint.
        let mut bytes = std::fs::read(&path).unwrap();
        assert_ne!(bytes, original);
        let mut manifest: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        manifest
            .survival
            .as_mut()
            .unwrap()
            .columns
            .values_mut()
            .next()
            .unwrap()[0]
            .stacks[0] = new.slots[0].clone().unwrap();
        bytes.truncate(8);
        bytes.extend(rmp_serde::to_vec(&manifest).unwrap());
        std::fs::write(&path, &bytes).unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}
