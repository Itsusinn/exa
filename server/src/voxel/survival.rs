//! A profile survives death. Its current life and the public drops are committed together.
use super::*;
use crate::{items::InstanceCheck, player_data::PlayerData};
use exa_simulation::inventory::insert;

#[derive(Clone, Serialize, Deserialize)]
struct Bag {
    id: u64,
    position: [f32; 3],
    stacks: Vec<InventoryEntry>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct SurvivalArchive {
    pub(super) lives: BTreeMap<[u8; 16], CharacterLife>,
    last_id: u64,
    columns: BTreeMap<[i32; 2], Vec<Bag>>,
}

impl SurvivalArchive {
    pub(super) fn validate<'a>(
        &self,
        players: impl ExactSizeIterator<Item = &'a PlayerData>,
        clock: WorldClock,
        instances: &mut InstanceCheck,
    ) -> Result<()> {
        anyhow::ensure!(
            players.len() == self.lives.len(),
            "survival profile count mismatch"
        );
        for player in players {
            let life = self
                .lives
                .get(&player.uuid)
                .context("missing character life")?;
            anyhow::ensure!(
                life.generation > 0
                    && life.died_at.is_none_or(|at| at <= clock)
                    && (player.health == 0.0) == life.died_at.is_some()
                    && (life.died_at.is_none()
                        || (player.inventory.is_empty()
                            && valid_position(player.pos.map(|x| x as f32)))),
                "invalid character life or dead inventory"
            );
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
                    anyhow::ensure!(
                        ItemRegistry::valid_saved_id(&item.item_id)
                            && (1..=registry.stack_limit(&item.item_id)).contains(&item.quantity),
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
        for p in self.players.values() {
            if let Some(uuid) = p.uuid {
                archive.lives.insert(uuid, p.life);
            }
        }
        Some(archive)
    }

    pub(super) fn restore_survival(
        &mut self,
        version: u32,
        saved: Option<SurvivalArchive>,
    ) -> Result<()> {
        if self.mode == GameMode::Sandbox {
            return Ok(());
        }
        if version < 19 {
            for player in self.saved_players.values_mut() {
                // Before permanent death zero health meant pending automatic respawn.
                if player.health == 0.0 {
                    player.health = 100.0;
                }
                self.survival
                    .lives
                    .insert(player.uuid, CharacterLife::default());
            }
        } else {
            self.survival = saved.context("missing survival archive")?;
            anyhow::ensure!(
                self.survival
                    .columns
                    .keys()
                    .all(|&c| self.terrain.has_column(c)),
                "remains outside explored world"
            );
        }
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

    pub(super) fn starter(&self) -> Result<InventoryEntry> {
        let durability = self
            .registry
            .get(CROWBAR)
            .and_then(|d| d.durability_max)
            .context("missing starter tool durability")?;
        Ok(InventoryEntry {
            item_id: CROWBAR.into(),
            quantity: 1,
            instance: Some(ItemInstance {
                uuid: *uuid::Uuid::new_v4().as_bytes(),
                durability,
            }),
        })
    }

    pub(super) fn end_life(&mut self, id: u32) {
        let p = self.players.get_mut(&id).unwrap();
        if p.life_phase() == LifePhase::AwaitingSuccessor {
            return;
        }
        p.life.died_at = Some(self.clock);
        p.hp = 0;
        p.flying = false;
        p.inbox.clear();
        p.container_error.clear();
        p.open_container = None;
        p.body.velocity = [0.0; 3];
        if !valid_position(p.body.position) {
            // Out-of-bounds falls have no legal drop coordinate. Prefer the
            // last column, even if builders have occupied every spawn site.
            let [x, _, z] = p.body.position;
            let fallback = [x, 1.0, z];
            p.body.position =
                if valid_position(fallback) && self.terrain.has_column(column_at(fallback)) {
                    terrain::standing_position(&self.terrain, x.floor() as i32, z.floor() as i32)
                        .unwrap_or(fallback)
                } else {
                    self.spawn_sites.first().copied().unwrap_or([0.5, 1.0, 0.5])
                };
        }
        let position = p.body.position;
        let generation = p.life.generation;
        let stacks: Vec<_> = std::mem::take(&mut p.inventory)
            .slots
            .into_iter()
            .flatten()
            .collect();
        if !stacks.is_empty() {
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
    }

    pub(crate) fn new_character(&mut self, id: u32, generation: u32) {
        let Some(p) = self.players.get(&id) else {
            return;
        };
        if self.mode != GameMode::Survival
            || p.life_phase() != LifePhase::AwaitingSuccessor
            || p.life.generation != generation
        {
            return;
        }
        let Some(next) = generation.checked_add(1) else {
            return;
        };
        let Some(position) = self.spawn_position(id) else {
            self.players.get_mut(&id).unwrap().container_error =
                "出生点暂时被占用，请稍后重试。".into();
            return;
        };
        let Ok(starter) = self.starter() else {
            return;
        };
        let p = self.players.get_mut(&id).unwrap();
        p.life = CharacterLife {
            generation: next,
            died_at: None,
        };
        p.body = Body {
            position,
            grounded: true,
            ..Default::default()
        };
        p.hp = 100;
        p.yaw = 0.0;
        p.pitch = -0.1;
        p.attack_tick = 0;
        p.edit_after = 0;
        p.command_after = 0;
        p.container_error.clear();
        p.inventory.slots[0] = Some(starter);
        self.survival_dirty = true;
        self.note(format!("玩家 {id} 的第 {next} 代角色已进入世界。"));
    }

    fn can_collect(&self, pos: [f32; 3], bag: &Bag) -> bool {
        let b = bag.position;
        distance(pos, b) < 2.0
            && clear_line_grid(
                [pos[0], pos[1] + 0.5, pos[2]],
                [b[0], b[1] + 0.2, b[2]],
                &self.terrain,
            )
    }

    pub(super) fn survival_view(&self, p: &Player) -> Option<Box<SurvivalSnapshot>> {
        if self.mode != GameMode::Survival {
            return None;
        }
        let pos = p.body.position;
        let mut remains = Vec::new();
        for bag in self.survival.nearby(pos) {
            let reachable = p.hp > 0 && self.can_collect(pos, bag);
            let view = RemainsView {
                id: bag.id,
                position: bag.position,
                stacks: bag.stacks.len() as u8,
                reachable,
            };
            if remains.len() < 32 {
                remains.push(view);
            } else if reachable && !remains.iter().any(|b| b.reachable) {
                remains[31] = view;
            }
            if remains.len() == 32 && remains.iter().any(|b| b.reachable) {
                break;
            }
        }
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
            life: p.life,
            remains,
        }))
    }

    pub(super) fn collect_remains(&mut self, id: u32) -> bool {
        let p = &self.players[&id];
        if self.mode != GameMode::Survival || p.hp == 0 {
            return false;
        }
        let pos = p.body.position;
        let Some((column, bag_id)) = self
            .survival
            .nearby(pos)
            .find(|b| self.can_collect(pos, b))
            .map(|b| (column_at(b.position), b.id))
        else {
            return false;
        };
        let p = self.players.get_mut(&id).unwrap();
        let Ok(next) = inventory::next_revision(p.inventory.revision) else {
            return true;
        };
        let bags = self.survival.columns.get_mut(&column).unwrap();
        let bag = bags.iter_mut().find(|b| b.id == bag_id).unwrap();
        let mut moved = 0;
        bag.stacks.retain_mut(|item| {
            let n = insert(
                self.registry.stack_limit(&item.item_id),
                &mut p.inventory.slots,
                item,
            );
            item.quantity -= n;
            moved += n;
            item.quantity != 0
        });
        if moved == 0 {
            p.container_error = "背包已满，遗物仍留在原地。".into();
            return true;
        }
        p.inventory.revision = next;
        p.container_error.clear();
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
mod tests {
    use super::*;
    fn fixture() -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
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
    fn public_bag_respects_reach_visibility_space_and_instance_identity() {
        let (mut w, mut rx) = fixture();
        let p = w.players.get_mut(&1).unwrap();
        p.body.position = [28.5, 7.0, 32.5];
        p.inventory.slots[0]
            .as_mut()
            .unwrap()
            .instance
            .as_mut()
            .unwrap()
            .durability = 8;
        let tool = p.inventory.slots[0].clone().unwrap();
        let stack = |quantity| {
            Some(InventoryEntry {
                item_id: "exa:stone".into(),
                quantity,
                instance: None,
            })
        };
        p.inventory.slots[35] = stack(6);
        p.hp = 0;
        p.open_container = Some([26, 7, 30]);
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
        assert!(p.open_container.is_none() && p.inventory.is_empty() && p.inbox.is_empty());
        assert!(p.life.died_at.is_some());
        let mut seen = false;
        while let Ok(msg) = rx.try_recv() {
            if let ServerMessage::World3d(s) = msg {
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
        w.players.get_mut(&2).unwrap().body.position = [28.5, 7.0, 30.5];
        assert!(!w.collect_remains(2));
        w.players.get_mut(&2).unwrap().body.position = [28.5, 7.0, 30.8];
        w.terrain.set([28, 7, 31], STONE);
        assert!(!w.collect_remains(2));
        w.terrain.set([28, 7, 31], AIR);
        let bag = &mut w.players.get_mut(&2).unwrap().inventory;
        bag.slots.fill(stack(64));
        assert!(w.collect_remains(2));
        assert_eq!(w.players[&2].inventory.revision, 0);
        w.players.get_mut(&2).unwrap().inventory.slots[0] = stack(62);
        w.action(
            2,
            PlayerInput {
                pickup: true,
                ..Default::default()
            },
        );
        let left = &w.survival.columns[&[1, 2]][0].stacks;
        assert_eq!(left, &[tool.clone(), stack(4).unwrap()]);
        assert_eq!(w.players[&2].inventory.slots[0], stack(64));
        w.players.get_mut(&2).unwrap().inventory.slots.fill(None);
        assert!(w.collect_remains(2));
        assert!(!w.collect_remains(2));
        assert_eq!(w.players[&2].inventory.slots[0], Some(tool));
        assert_eq!(w.players[&2].inventory.slots[1], stack(4));
        assert_eq!(w.players[&2].inventory.revision, 2);
        assert!(w.survival.columns.is_empty());
    }

    #[test]
    fn death_survives_reconnect_and_new_life_requires_matching_confirmation() {
        let (mut w, _rx) = fixture();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/life-tests");
        std::fs::create_dir_all(&root).unwrap();
        let dir = tempfile::tempdir_in(root).unwrap();
        let path = dir.path().join("world.bin");
        let old = w.players[&1].inventory.clone();
        w.new_character(1, 1);
        assert_eq!(w.players[&1].inventory, old);
        w.players.get_mut(&1).unwrap().hp = 0;
        w.tick();
        let death = w.players[&1].life;
        let pos = w.players[&1].body.position;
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
        assert_eq!(w.players[&1].body.position, pos);
        assert_eq!(w.players[&1].last_seq, 0);
        w.unregister_player(1);
        w.save(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        let mut w = VoxelWorld::load(&path).unwrap();
        let (tx, _rx) = mpsc::channel(512);
        w.register_profile(3, [1; 16], "Alice2".into(), tx.clone())
            .unwrap();
        assert_eq!(w.players[&3].life, death);
        assert_eq!(w.players[&3].hp, 0);
        assert_eq!(w.players[&3].body.position, pos);
        assert_eq!(w.survival.nearby(pos).count(), 1);
        let sites = std::mem::take(&mut w.spawn_sites);
        w.new_character(3, 1);
        assert!(w.awaiting_successor(3));
        w.spawn_sites = sites;
        w.new_character(3, 2);
        assert!(w.awaiting_successor(3));
        w.new_character(3, 1);
        let new = w.players[&3].inventory.clone();
        assert_eq!(new.len(), 1);
        assert_ne!(new, old);
        w.new_character(3, 1);
        assert_eq!(w.players[&3].inventory, new);
        assert_eq!(w.players[&3].life.generation, 2);
        assert_eq!(w.players[&3].hp, 100);
        w.save(&path).unwrap();
        let mut reopened = VoxelWorld::load(&path).unwrap();
        reopened
            .register_profile(4, [1; 16], "Alice3".into(), tx)
            .unwrap();
        assert_eq!(reopened.players[&4].inventory, new);
        assert_eq!(reopened.players[&4].life.generation, 2);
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
