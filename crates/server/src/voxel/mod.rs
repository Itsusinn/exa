mod acoustics;
mod assembly;
mod commands;
mod containers;
mod crafting;
#[cfg(test)]
mod crafting_peer_tests;
mod delivery;
mod dialogue;
pub(crate) mod distant;
mod driving;
mod editing;
#[cfg(test)]
mod expedition_tests;
pub mod fleet;
mod frontier;
mod gameplay;
mod garage;
mod ground;
mod industrial_commit;
pub(crate) mod industrial_runtime;
mod industry;
mod injury;
mod inputs;
mod inventory;
mod navigation;
mod needs;
mod npcs;
mod ownership;
mod pedestrians;
mod persistence;
mod personal;
mod pipe_laying;
mod player;
mod population;
mod recovery;
mod regions;
mod resident_tick;
mod subsystems;
#[cfg(test)]
mod test_fixture;
mod tick;
mod versions;
pub use ground::GroundFrame;
pub use persistence::lock_world;
pub(crate) use persistence::ProfileRejection;
pub use regions::Checkpoint;
pub use terrain::InsufficientSpawnLand;
mod live;
#[cfg(test)]
mod loot_tests;
mod road_network;
mod road_route;
#[cfg(test)]
mod salvage_tests;
#[cfg(test)]
mod spawn_tests;
mod streaming;
mod survival;
pub mod survivors;
mod terrain;
pub(crate) mod terrain_budget;
mod thermal;
#[cfg(test)]
mod tool_instances;
mod town_layout;
mod utility;
#[cfg(test)]
mod utility_graphics;
#[cfg(test)]
mod zombie_tests;
use anyhow::{Context, Result};
use exa_model::progression::Progression;
use exa_protocol::*;
#[cfg(test)]
use exa_simulation::overlaps;
use exa_simulation::{clear_line, clear_line_grid, distance, grid::Grid};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};
use tokio::sync::mpsc;

use player::{LifePhase, Player};

#[derive(Debug, PartialEq, Eq)]
enum Activity {
    Paused,
    Online,
}

// The two ranges overlap. An enemy can approach and hit on the same tick.
#[derive(Debug, PartialEq, Eq)]
enum Pursuit {
    Idle,
    Approach,
    CloseIn,
    InReach,
}

impl Pursuit {
    fn at(distance: f32, visible: impl FnOnce() -> bool) -> Self {
        if distance >= 13.0 || !visible() {
            Self::Idle
        } else if distance >= 1.65 {
            Self::Approach
        } else if distance > 1.25 {
            Self::CloseIn
        } else {
            Self::InReach
        }
    }
}

struct Npc {
    uuid: [u8; 16],
    actor: Actor3d,
    body: Body,
    attack_tick: u64,
}

impl Npc {
    fn zombie(id: u32, uuid: [u8; 16], position: [f32; 3]) -> Self {
        Self {
            uuid,
            actor: Actor3d {
                id,
                kind: 1,
                position,
                yaw: 0.,
                hp: 30,
                max_hp: 30,
            },
            body: Body {
                position,
                grounded: true,
                ..Default::default()
            },
            attack_tick: 0,
        }
    }
}

pub struct VoxelWorld {
    pub world_seed: u64,
    pub(crate) registry: &'static ItemRegistry,
    mode: GameMode,
    survival: survival::SurvivalArchive,
    frontier: crate::frontier_data::Restored,
    survival_dirty: bool,
    clock: WorldClock,
    towns: std::sync::Arc<terrain::towns::Towns>,
    pub terrain: Grid,
    players: HashMap<u32, Player>,
    npcs: npcs::Npcs,
    ground: subsystems::GroundStore,
    log: Vec<LogEntry>,
    next_id: u32,
    tick: u64,
    dirty_chunks: BTreeSet<[i32; 3]>,
    distant: distant::State,
    containers: BTreeMap<[i32; 3], ContainerSnapshot>,
    // Live starter tools are UUIDv4. Generated UUIDv8 tools encode their
    // unique source voxel and draw, but imported IDs can be arbitrary.
    restored_instances: crate::items::InstanceCheck,
    // Pending commands cannot outlive a connection. Keep the last revision
    // of each demolished chest until the cell gets a new chest.
    retired_chests: BTreeMap<[i32; 3], u64>,
    saved_players: BTreeMap<[u8; 16], crate::player_data::PlayerData>,
    save_path: Option<std::path::PathBuf>,
    checkpoints: regions::Checkpoints,
    spawn_sites: Vec<[f32; 3]>,
    industry: subsystems::IndustryState,
    gameplay: std::sync::Arc<gameplay::GameplayRules>,
}
impl VoxelWorld {
    /// Validate the embedded generation assets before accepting a session.
    pub fn validate_generation() -> Result<()> {
        crate::items::registry()?;
        crate::recipes::practice_table()?;
        gameplay::rules()?;
        terrain::validate_structures()
    }
    /// Both hosts hold the world lock before selecting the new-world defaults.
    pub fn open_or_create(path: &Path, new_mode: GameMode) -> Result<Self> {
        let mut world = if path.try_exists()? {
            Self::load(path)?
        } else {
            Self::validate_generation()?;
            let mut world = Self::new(12345)?;
            world.mode = new_mode;
            world.ensure_new_roster()?;
            world
        };
        world.set_save_path(path.into());
        Ok(world)
    }

    pub fn mode(&self) -> GameMode {
        self.mode
    }
    pub fn clock(&self) -> WorldClock {
        self.clock
    }
    pub(crate) fn clock_sync(&self) -> ServerMessage {
        ServerMessage::ClockSync {
            mode: self.mode,
            clock: self.clock,
        }
    }

    pub fn new(seed: u64) -> Result<Self> {
        let mut world = Self::with_map(seed, Grid::unknown())?;
        terrain::generate(&mut world)?;
        world.npcs.clear();
        let spawn = *world.spawn_sites.first().context("no safe spawn surface")?;
        let mut initial_ground = world.ground.snapshot();
        initial_ground[0].position = spawn;
        world.ground.replace_items(initial_ground);
        // Keep the trail passable even before the initial chest is opened.
        let off_road = |p: &[f32; 3]| {
            let [x, y, z] = p.map(|v| v.floor() as i32);
            !matches!(world.terrain.get([x, y - 1, z]), GRAVEL | PLANK)
        };
        // Retain the initial empty chest, but place it on nearby natural ground.
        let chest = world
            .spawn_sites
            .iter()
            .copied()
            .filter(off_road)
            .find(|p| {
                let d = distance(*p, spawn);
                (2.0..=3.0).contains(&d)
                    && (p[1] - spawn[1]).abs() <= 1.0
                    && clear_line(
                        [spawn[0], spawn[1] + 1.58, spawn[2]],
                        [p[0], p[1] + 0.5, p[2]],
                        |p| world.terrain.solid(p),
                    )
            })
            .or_else(|| {
                world
                    .spawn_sites
                    .iter()
                    .copied()
                    .filter(off_road)
                    .filter(|p| distance(*p, spawn) >= 2.0)
                    .min_by(|a, b| distance(*a, spawn).total_cmp(&distance(*b, spawn)))
            });
        if let Some(position) = chest {
            let position = position.map(|v| v.floor() as i32);
            anyhow::ensure!(world.terrain.get(position) == AIR, "spawn chest conflict");
            world.terrain.set(position, CHEST);
            world.containers.insert(
                position,
                ContainerSnapshot {
                    position,
                    revision: 0,
                    items: vec![],
                },
            );
        }
        let mut positions = Vec::new();
        for p in world.spawn_sites.iter().copied() {
            if distance(p, spawn) < 18.0 || positions.iter().any(|q| distance(*q, p) < 4.0) {
                continue;
            }
            positions.push(p);
            if positions.len() == 3 {
                break;
            }
        }
        for (i, p) in positions.into_iter().enumerate() {
            world.npcs.spawn((Npc::zombie(
                (1 << 31) + i as u32,
                *uuid::Uuid::new_v4().as_bytes(),
                p,
            ),));
        }
        Ok(world)
    }
    #[cfg(test)]
    fn fixture(seed: u64) -> Self {
        Self::with_map(seed, test_fixture::generate(seed)).unwrap()
    }
    fn with_map(seed: u64, terrain: Grid) -> Result<Self> {
        Self::with_towns(seed, terrain, None)
    }
    fn with_towns(
        seed: u64,
        terrain: Grid,
        archive: Option<terrain::towns::Archive>,
    ) -> Result<Self> {
        let gameplay = gameplay::rules()?;
        let columns = terrain.columns();
        let towns = match archive {
            Some(saved) => terrain::towns::Towns::restore(seed, columns, saved)?,
            None => terrain::towns::Towns::new(seed, columns)?,
        };
        let spawn_sites = terrain::spawn_sites(&terrain);
        let containers = containers::empty_containers(&terrain);
        // Fixed test maps retain their initial actors. New worlds replace these positions with safe natural surfaces above.
        let mut npcs = npcs::Npcs::default();
        for (i, p) in [[31.5, 7.0, 21.5], [41.5, 7.0, 27.5], [19.5, 7.0, 42.5]]
            .into_iter()
            .enumerate()
        {
            npcs.spawn((Npc {
                uuid: *uuid::Uuid::new_v4().as_bytes(),
                actor: Actor3d {
                    id: (1 << 31) + i as u32,
                    kind: 1,
                    position: p,
                    yaw: 0.0,
                    hp: 30,
                    max_hp: 30,
                },
                body: Body {
                    position: p,
                    ..Default::default()
                },
                attack_tick: 0,
            },));
        }
        Ok(Self {
            registry: crate::items::registry()?,
            world_seed: seed,
            towns,
            mode: GameMode::Sandbox,
            survival: Default::default(),
            frontier: crate::frontier_data::Restored {
                fleet: Default::default(),
                roster: None,
                energy: Default::default(),
            },
            survival_dirty: false,
            clock: WorldClock::default(),
            terrain,
            players: HashMap::new(),
            npcs,
            ground: subsystems::GroundStore::with_items(vec![GroundItem3d {
                instance: None,
                id: 1,
                position: [30.5, 7.0, 30.5],
                item_id: gameplay.birth_ground_item.clone(),
            }]),
            log: vec![],
            next_id: 1,
            tick: 0,
            dirty_chunks: BTreeSet::new(),
            distant: distant::State::default(),
            containers,
            restored_instances: Default::default(),
            retired_chests: BTreeMap::new(),
            saved_players: BTreeMap::new(),
            save_path: None,
            checkpoints: regions::Checkpoints::default(),
            spawn_sites,
            industry: Default::default(),
            gameplay,
        })
    }
    fn activity(&self) -> Activity {
        if self.players.is_empty() {
            Activity::Paused
        } else {
            Activity::Online
        }
    }

    pub fn player_count(&self) -> usize {
        self.players.len()
    }
    pub fn allocate_player_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .filter(|id| *id < 1 << 31)
            .expect("player ID exhausted");
        id
    }
    fn spawn_position(&self, exclude: u32) -> Option<[f32; 3]> {
        self.spawn_sites
            .iter()
            .filter_map(|p| {
                terrain::standing_position(&self.terrain, p[0].floor() as i32, p[2].floor() as i32)
            })
            .find(|&position| self.actors_clear(position, exclude))
    }
    pub fn input(&mut self, id: u32, seq: u32, input: PlayerInput) -> Result<()> {
        self.receive_input(id, seq, input, true)
    }

    pub(crate) fn input_for_life(
        &mut self,
        id: u32,
        generation: u32,
        seq: u32,
        input: PlayerInput,
    ) -> Result<()> {
        // Old packets still occupy their ordered stream sequence. Only executed
        // inputs advance last_seq, so a discarded pickup cannot affect a successor.
        self.receive_input(id, seq, input, self.matches_life(id, generation))
    }

    fn receive_input(
        &mut self,
        id: u32,
        seq: u32,
        input: PlayerInput,
        current: bool,
    ) -> Result<()> {
        let p = self.players.get_mut(&id).context("unknown player")?;
        /* Leave float checks and diagnostic strings at the world boundary.
         * Origin Rust: anyhow::ensure!(input.valid(), "invalid movement input");
         * anyhow::ensure!(
         *     seq == p
         *         .received
         *         .checked_add(1)
         *         .context("input sequence exhausted")?,
         *     "out-of-order input"
         * );
         * anyhow::ensure!(
         *     p.inbox.len() < MAX_PENDING_INPUTS,
         *     "client sends inputs faster than simulation"
         * );
         * p.received = seq;
         * if p.life_phase() != LifePhase::AwaitingSuccessor {
         *     p.inbox.push_back((seq, input));
         * }
         * Ok(())
         */
        let discard = !current || p.life_phase() != LifePhase::Alive;
        p.connection
            .inputs
            .receive(seq, input, input.valid(), discard)
            .map_err(|reason| {
                anyhow::anyhow!(match reason {
                    inputs::Reject::Invalid => "invalid movement input",
                    inputs::Reject::Exhausted => "input sequence exhausted",
                    inputs::Reject::OutOfOrder => "out-of-order input",
                    inputs::Reject::Full => "client sends inputs faster than simulation",
                })
            })
    }
    pub fn chat(&mut self, id: u32, text: String) -> Result<()> {
        anyhow::ensure!(text.len() <= 512, "chat too long");
        if self.players.contains_key(&id) {
            let text = text.trim();
            if text.starts_with('/') {
                self.player_command(id, text);
            } else if !text.is_empty() {
                self.note(format!("Player {id}: {text}"));
            }
        }
        Ok(())
    }
    fn note(&mut self, text: String) {
        self.log.push(LogEntry {
            text,
            color: 0xBEC9B2,
            turn: self.tick,
        });
        if self.log.len() > 8 {
            self.log.remove(0);
        }
    }
    pub fn tick(&mut self) {
        if let Some(ids) = self.settle_tick() {
            self.send_frames(&ids, &self.player_actors());
        }
    }

    fn settle_tick(&mut self) -> Option<Vec<u32>> {
        tick::settle(self)
    }

    fn player_actors(&self) -> Vec<Actor3d> {
        let mut actors: Vec<_> = self
            .players
            .iter()
            .filter(|(_, p)| p.life_phase() != LifePhase::AwaitingSuccessor)
            .map(|(&id, p)| Actor3d {
                id,
                kind: 0,
                position: p.character.body.position,
                yaw: p.character.yaw,
                hp: p.character.hp,
                max_hp: 100,
            })
            .collect();
        actors.sort_by_key(|a| a.id);
        actors
    }
    fn commit_swing(&mut self, id: u32, target: Option<hecs::Entity>) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        if let Some((detail, broken)) =
            survival::commit_swing(player, &mut self.npcs, self.mode, self.tick, target)
        {
            if broken {
                self.note(format!("玩家 {id} 的撬棍已损坏。"));
            }
            self.note(format!("Player {id} {detail}"));
        }
    }

    pub fn load(path: &Path) -> Result<Self> {
        Self::validate_generation()?;
        let bytes = std::fs::read(path).context("read 3D world")?;
        anyhow::ensure!(
            bytes.starts_with(b"DNG3D001"),
            "not a 3D save; 2D saves are preserved and cannot be loaded here. Use a new EXA_SAVE_PATH"
        );
        let mut cursor = std::io::Cursor::new(&bytes[8..]);
        let saved: Save = rmp_serde::from_read(&mut cursor).context("decode 3D world")?;
        anyhow::ensure!(
            cursor.position() as usize == bytes.len() - 8,
            "trailing world manifest data"
        );
        anyhow::ensure!(
            saved.size == [0, WORLD_HEIGHT, 0],
            "unsupported 3D save dimensions"
        );
        anyhow::ensure!(
            saved.entity_archive.is_some() && saved.industry_archive.is_some(),
            "missing entity or industry checkpoint"
        );
        let mode = saved.mode.context("missing world mode")?;
        let clock = saved.clock.context("missing world calendar")?;
        anyhow::ensure!(
            saved.survival.is_some() == (mode == GameMode::Survival),
            "missing or unexpected survival state"
        );
        anyhow::ensure!(saved.towns.is_some(), "missing or unexpected town archive");
        let reference = saved.frontier.context("missing frontier reference")?;
        anyhow::ensure!(
            saved.blocks.is_empty() && saved.containers.is_empty() && saved.items.is_none(),
            "flat data in chunk-based world"
        );
        let generation = saved.chunk_archive.context("missing chunk checkpoint")?;
        anyhow::ensure!(
            saved.player_archive.as_ref() == Some(&generation)
                && saved.entity_archive.as_ref() == Some(&generation)
                && saved.industry_archive.as_ref() == Some(&generation),
            "checkpoint generation mismatch"
        );
        let id = uuid::Uuid::parse_str(&generation)?;
        anyhow::ensure!(
            id.to_string() == generation && !id.is_nil(),
            "invalid checkpoint reference"
        );
        anyhow::ensure!(
            reference.generation == generation,
            "frontier checkpoint mismatch"
        );
        let (decoded, tick, checkpoints) = regions::load(path, &generation, saved.seed, &bytes)?;
        let columns = saved
            .generated_columns
            .context("missing generated column manifest")?;
        anyhow::ensure!(
            columns.len() == decoded.terrain.columns().len()
                && columns.into_iter().collect::<BTreeSet<_>>() == decoded.terrain.columns(),
            "missing or unexpected generated columns"
        );
        let mut world = Self::with_towns(saved.seed, decoded.terrain, saved.towns)?;
        world.restore_containers(decoded.containers)?;
        world.load_player_checkpoint(path, generation.clone(), decoded.items)?;
        anyhow::ensure!(
            clock.elapsed_ticks() <= tick,
            "world calendar exceeds simulation tick"
        );
        world.clock = clock;
        world.mode = mode;
        world.tick = tick;
        world.checkpoints = checkpoints;
        world.load_entity_checkpoint(path, &generation)?;
        world.load_industry_checkpoint(path, &generation)?;
        world.restore_survival(saved.survival)?;
        world.restore_item_ids()?;
        world.load_frontier_checkpoint(path, reference)?;
        Ok(world)
    }
}
#[derive(Serialize, Deserialize)]
struct Save {
    #[serde(deserialize_with = "versions::world")]
    version: u32,
    size: [i32; 3],
    seed: u64,
    blocks: Vec<u8>,
    containers: Vec<ContainerSnapshot>,
    player_archive: Option<String>,
    items: Option<Vec<GroundItem3d>>,
    chunk_archive: Option<String>,
    entity_archive: Option<String>,
    generated_columns: Option<Vec<[i32; 2]>>,
    industry_archive: Option<String>,
    mode: Option<GameMode>,
    clock: Option<WorldClock>,
    survival: Option<survival::SurvivalArchive>,
    towns: Option<terrain::towns::Archive>,
    frontier: Option<FrontierReference>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FrontierReference {
    generation: String,
    counts: crate::frontier_data::Counts,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enemy_damage_respawns_player_without_losing_inventory() {
        let mut w = VoxelWorld::fixture(1);
        let (tx, mut rx) = mpsc::channel(64);
        w.register_player(1, tx).unwrap();
        while rx.try_recv().is_ok() {}
        w.npcs.clear();
        let position = [28.5, 7.0, 31.2];
        w.npcs.spawn((Npc {
            uuid: *uuid::Uuid::new_v4().as_bytes(),
            actor: Actor3d {
                id: 1 << 31,
                kind: 1,
                position,
                yaw: 0.0,
                hp: 30,
                max_hp: 30,
            },
            body: Body {
                position,
                grounded: true,
                ..Default::default()
            },
            attack_tick: 0,
        },));
        w.players.get_mut(&1).unwrap().character.hp = 8;
        w.players.get_mut(&1).unwrap().character.inventory.slots[0] = Some(InventoryEntry {
            instance: None,
            item_id: "exa:supplies".into(),
            quantity: 1,
        });
        w.tick = 29;
        w.tick();
        assert_eq!(
            w.players[&1].character.hp, 4,
            "enemy attack applies authoritative damage"
        );
        w.tick = 59;
        w.restart_inline_after_skip();
        w.tick();
        assert_eq!(
            w.players[&1].character.hp, 100,
            "lethal damage respawns player"
        );
        assert_eq!(
            w.players[&1].character.inventory.slots[0]
                .as_ref()
                .unwrap()
                .quantity,
            1
        );
        assert!(!overlaps(w.players[&1].character.body.position, &|p| w
            .terrain
            .solid(p)));
    }
    #[test]
    fn melee_requires_reach_facing_line_of_sight_and_cooldown() {
        let mut w = VoxelWorld::fixture(1);
        let (tx, _rx) = mpsc::channel(64);
        w.register_player(1, tx).unwrap();
        w.npcs.clear();
        let position = [28.5, 7.0, 30.9];
        let npc = w.npcs.spawn((Npc {
            uuid: *uuid::Uuid::new_v4().as_bytes(),
            actor: Actor3d {
                id: 1 << 31,
                kind: 1,
                position,
                yaw: 0.0,
                hp: 30,
                max_hp: 30,
            },
            body: Body {
                position,
                ..Default::default()
            },
            attack_tick: 0,
        },));
        let attack = PlayerInput {
            attack: true,
            ..Default::default()
        };
        w.players.get_mut(&1).unwrap().character.inventory.slots[0] = Some(InventoryEntry {
            item_id: CROWBAR.into(),
            quantity: 1,
            instance: Some(ItemInstance {
                uuid: [1; 16],
                durability: 2,
            }),
        });
        w.tick = 100;
        w.terrain.set([28, 8, 31], STONE);
        w.action(1, attack);
        assert_eq!(w.npcs.npc(npc).actor.hp, 30);
        w.terrain.set([28, 8, 31], AIR);
        w.tick += 12;
        w.action(
            1,
            PlayerInput {
                yaw: std::f32::consts::PI,
                ..attack
            },
        );
        assert_eq!(w.npcs.npc(npc).actor.hp, 30);
        assert_eq!(w.players[&1].character.inventory.revision, 0);
        w.tick += 12;
        w.action(1, attack);
        assert_eq!(w.npcs.npc(npc).actor.hp, 20);
        w.action(1, attack);
        assert_eq!(w.npcs.npc(npc).actor.hp, 20);
        let bag = &w.players[&1].character.inventory;
        assert_eq!(bag.revision, 1);
        assert_eq!(
            bag.slots[0].as_ref().unwrap().instance.unwrap().durability,
            1
        );
        w.tick += 12;
        w.action(1, attack);
        assert_eq!(w.players[&1].character.inventory.revision, 2);
        assert!(w.players[&1].character.inventory.slots[0].is_none());
        w.tick += 12;
        w.action(1, attack);
        assert!(!w.npcs.handles().contains(&npc));
    }
    #[test]
    fn pickup_is_authoritative_and_reconnect_uses_a_free_spawn() {
        let mut w = VoxelWorld::fixture(1);
        let (tx1, _rx1) = mpsc::channel(64);
        let (tx2, _rx2) = mpsc::channel(64);
        let (tx3, _rx3) = mpsc::channel(64);
        w.register_player(1, tx1).unwrap();
        w.register_player(2, tx2).unwrap();
        w.unregister_player(1);
        w.register_player(3, tx3).unwrap();
        assert!(
            distance(
                w.players[&2].character.body.position,
                w.players[&3].character.body.position
            ) > 1.0
        );
        w.ground.items_for_test_mut()[0].position = w.players[&3].character.body.position;
        for _ in 0..2 {
            w.action(
                3,
                PlayerInput {
                    pickup: true,
                    ..Default::default()
                },
            );
        }
        assert!(w.ground.items_for_test().is_empty());
        assert_eq!(w.players[&3].character.inventory.len(), 1);
    }
    #[test]
    fn pursuit_preserves_visibility_and_overlapping_attack_range() {
        assert_eq!(
            Pursuit::at(13.0, || panic!("outside vision")),
            Pursuit::Idle
        );
        assert_eq!(Pursuit::at(1.0, || false), Pursuit::Idle);
        assert_eq!(Pursuit::at(1.65, || true), Pursuit::Approach);
        assert_eq!(Pursuit::at(1.5, || true), Pursuit::CloseIn);
        assert_eq!(Pursuit::at(1.25, || true), Pursuit::InReach);
    }

    #[test]
    fn slow_clients_are_removed_without_blocking_the_tick() {
        let mut w = VoxelWorld::fixture(1);
        let (tx, _rx) = mpsc::channel(32);
        for seq in 0..32 {
            tx.try_send(ServerMessage::Pong { seq }).unwrap();
        }
        w.register_player(1, tx).unwrap();
        w.tick();
        assert_eq!(w.player_count(), 0);
    }
    #[test]
    fn save_roundtrip_rejects_legacy_without_touching_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("world.bin");
        let w = VoxelWorld::fixture(42);
        w.save(&path).unwrap();
        let loaded = VoxelWorld::load(&path).unwrap();
        assert_eq!(loaded.terrain.blocks, w.terrain.blocks);
        loaded.save(&path).unwrap();
        std::fs::write(&path, b"legacy").unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"legacy");
    }
    #[test]
    fn input_errors_and_snapshots_distinguish_reception_from_execution_at_u32_max() {
        let mut w = VoxelWorld::fixture(42);
        w.npcs.clear();
        let (tx, mut rx) = mpsc::channel(512);
        w.register_player(1, tx).unwrap();
        let first = PlayerInput {
            yaw: 0.5,
            forward: 1.,
            ..Default::default()
        };
        let last = PlayerInput {
            yaw: -0.75,
            strafe: -1.,
            ..Default::default()
        };
        let bad = PlayerInput {
            pitch: f32::NAN,
            ..first
        };
        assert_eq!(
            w.input(2, 0, bad).unwrap_err().to_string(),
            "unknown player"
        );
        let stream = &mut w.players.get_mut(&1).unwrap().connection.inputs;
        stream.received = u32::MAX - 2;
        stream.last_seq = stream.received;
        assert_eq!(
            w.input(1, u32::MAX, last).unwrap_err().to_string(),
            "out-of-order input"
        );
        w.input(1, u32::MAX - 1, first).unwrap();
        assert_eq!(
            w.input(1, u32::MAX - 1, last).unwrap_err().to_string(),
            "out-of-order input"
        );
        w.input(1, u32::MAX, last).unwrap();
        assert_eq!(
            w.input(1, 0, bad).unwrap_err().to_string(),
            "invalid movement input"
        );
        assert_eq!(
            w.input(1, 0, last).unwrap_err().to_string(),
            "input sequence exhausted"
        );
        let stream = &w.players[&1].connection.inputs;
        assert_eq!(stream.received, u32::MAX);
        assert_eq!(stream.last_seq, u32::MAX - 2);
        assert_eq!(stream.inbox, [(u32::MAX - 1, first), (u32::MAX, last)]);
        for (seq, yaw, remaining) in [
            (u32::MAX - 1, first.yaw, 1),
            (u32::MAX, last.yaw, 0),
            (u32::MAX, last.yaw, 0),
        ] {
            w.tick();
            let p = &w.players[&1];
            assert_eq!(p.connection.inputs.inbox.len(), remaining);
            assert_eq!(p.connection.inputs.received, u32::MAX);
            assert_eq!(p.connection.inputs.last_seq, seq);
            assert_eq!(p.character.yaw, yaw);
            let mut snapshots = vec![];
            while let Ok(message) = rx.try_recv() {
                if let ServerMessage::World3d(s) = message {
                    snapshots.push((s.snapshot.seq, s.snapshot.body));
                }
            }
            assert_eq!(snapshots, [(seq, p.character.body)]);
        }
    }

    #[test]
    fn input_overflow_is_rejected_without_advancing_sequence_or_simulation() {
        let mut w = VoxelWorld::fixture(42);
        let (tx, _rx) = mpsc::channel(64);
        w.register_player(1, tx).unwrap();
        let start = w.players[&1].character.body;
        for seq in 1..=MAX_PENDING_INPUTS as u32 {
            w.input(1, seq, PlayerInput::default()).unwrap();
        }
        let next = MAX_PENDING_INPUTS as u32 + 1;
        let error = w.input(1, next, PlayerInput::default()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "client sends inputs faster than simulation"
        );
        assert_eq!(w.players[&1].character.body, start);
        assert_eq!(w.players[&1].connection.inputs.last_seq, 0);
        assert_eq!(w.players[&1].connection.inputs.received, next - 1);
        w.tick();
        assert_eq!(w.players[&1].connection.inputs.last_seq, 1);
        w.input(1, next, PlayerInput::default()).unwrap();
        assert_eq!(
            w.players[&1].connection.inputs.inbox.len(),
            MAX_PENDING_INPUTS
        );
    }

    #[test]
    fn server_consumes_at_most_one_input_per_tick_and_acks_execution() {
        let mut w = VoxelWorld::fixture(42);
        let (tx, mut rx) = mpsc::channel(64);
        w.register_player(1, tx).unwrap();
        let start = w.players[&1].character.body.position;
        for seq in 1..=4 {
            w.input(
                1,
                seq,
                PlayerInput {
                    forward: 1.0,
                    ..Default::default()
                },
            )
            .unwrap();
        }
        assert_eq!(w.players[&1].connection.inputs.last_seq, 0);
        w.tick();
        assert_eq!(w.players[&1].connection.inputs.last_seq, 1);
        assert!(distance(start, w.players[&1].character.body.position) < 0.15);
        while rx.try_recv().is_ok() {}
        assert!(w
            .input(
                1,
                5,
                PlayerInput {
                    forward: 2.0,
                    ..Default::default()
                }
            )
            .is_err());
        assert!(w.input(1, 4, PlayerInput::default()).is_err());
    }
}
