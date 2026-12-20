mod acoustics;
mod assembly;
mod commands;
mod containers;
mod crafting;
#[cfg(test)]
mod crafting_peer_tests;
mod dialogue;
pub(crate) mod distant;
mod editing;
#[cfg(test)]
mod expedition_tests;
pub mod fleet;
mod frontier;
mod garage;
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
mod pipe_laying;
mod population;
mod recovery;
mod regions;
mod resident_tick;
pub use persistence::lock_world;
pub use regions::Checkpoint;
#[cfg(test)]
mod legacy_fixture;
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

struct Player {
    noise: npcs::Emitter,
    // Session-local continuity of this body, including sandbox lives with the same ID.
    sight_token: std::sync::Arc<()>,
    death_cause: Option<DeathCause>,
    life: CharacterLife,
    progression: Progression,
    needs: needs::Needs,
    recovery: recovery::Recovery,
    thermal: thermal::Thermal,
    exposure: thermal::Exposure,
    injuries: injury::Injuries,
    dressing: Option<injury::Dressing>,
    rest: Option<recovery::Rest>,
    needs_reply: (u64, String),
    craft_request_id: u64,
    craft_reply: Option<CraftResult>,
    craft_action: Option<crafting::Action>,
    distant: distant::View,
    sent_columns: BTreeSet<[i32; 2]>,
    industry_columns: BTreeSet<[i32; 2]>,
    industry_revision: Option<u64>,
    visible_devices: Vec<Equipment>,
    pipe_reply: Option<PipeRouteReply>,
    assembly_report: Option<AssemblyReport>,
    assembly_after: u64,
    unit_request: Option<(EquipmentCommand, Option<String>)>,
    utility_reply: Option<UtilityResult>,
    dialogue: Option<survivors::exchange::Session>,
    garage: garage::Session,
    uuid: Option<[u8; 16]>,
    name: String,
    body: Body,
    flying: bool,
    command_after: u64,
    teleport: Option<[f32; 3]>,
    command_log: Vec<LogEntry>,
    hp: i32,
    yaw: f32,
    pitch: f32,
    /* Keep both counters and the queue in the verified transition.
     * Origin Rust: last_seq: u32,
     * received: u32,
     * inbox: VecDeque<(u32, PlayerInput)>,
     */
    inputs: inputs::Inputs,
    tx: mpsc::Sender<ServerMessage>,
    distant_tx: Option<mpsc::Sender<ServerMessage>>,
    inventory: PlayerInventory,
    attack_tick: u64,
    open_container: Option<[i32; 3]>,
    edit_after: u64,
    container_error: String,
}
// Derived from authoritative facts. A lethal hit is resolved once at the
// end of the tick. Only survival waits for an explicit successor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LifePhase {
    Alive,
    Fatal,
    AwaitingSuccessor,
}

impl Player {
    fn life_phase(&self) -> LifePhase {
        if self.life.died_at.is_some() {
            LifePhase::AwaitingSuccessor
        } else if self.hp == 0 {
            LifePhase::Fatal
        } else {
            LifePhase::Alive
        }
    }

    // Both deduplication and the next lay use the very same acknowledged anchor.
    fn pipe_start(&self) -> Option<PipeAnchor> {
        self.pipe_reply.as_ref().and_then(|reply| reply.anchor)
    }
}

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
    items: Vec<GroundItem3d>,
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
    industry_revision: u64,
    // Invalidate speculative jobs even when reconnect precedes the next dispatch.
    industry_interrupted: bool,
    next_equipment_id: u64,
    industry_ledger: crate::industry_data::ExchangeLedger,
    assembly_structure: Vec<crate::assembly::Structure>,
}
impl VoxelWorld {
    /// Validate the embedded generation assets before accepting a session.
    pub fn validate_generation() -> Result<()> {
        crate::items::registry()?;
        crate::recipes::practice_table()?;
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
        world.items[0].position = spawn;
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
        Self::with_map(seed, legacy_fixture::generate(seed)).unwrap()
    }
    fn with_map(seed: u64, terrain: Grid) -> Result<Self> {
        Self::with_towns(seed, terrain, None)
    }
    fn with_towns(
        seed: u64,
        terrain: Grid,
        archive: Option<terrain::towns::Archive>,
    ) -> Result<Self> {
        let columns = terrain.columns();
        let towns = match archive {
            Some(saved) => terrain::towns::Towns::restore(seed, columns, saved)?,
            // Empty for a new world. In v1–24 every restored column predates towns.
            None => terrain::towns::Towns::new(seed, columns)?,
        };
        let spawn_sites = terrain::spawn_sites(&terrain);
        let containers = containers::empty_containers(&terrain);
        // Legacy saves without entity archives retain their original actors.
        // New worlds replace these positions with safe natural surfaces above.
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
            items: vec![GroundItem3d {
                instance: None,
                id: 1,
                position: [30.5, 7.0, 30.5],
                item_id: FIELD_SUPPLIES.into(),
            }],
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
            industry_revision: 0,
            industry_interrupted: false,
            industry_ledger: crate::industry_data::ExchangeLedger::default(),
            next_equipment_id: 1,
            assembly_structure: vec![],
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
    pub fn register_player(&mut self, id: u32, tx: mpsc::Sender<ServerMessage>) -> Result<()> {
        let position = self
            .spawn_position(id)
            .context("no unoccupied spawn position")?;
        self.register_at(id, tx, position)
    }
    fn register_at(
        &mut self,
        id: u32,
        tx: mpsc::Sender<ServerMessage>,
        position: [f32; 3],
    ) -> Result<()> {
        self.check_registration(id)?;
        self.insert_player(id, tx, position);
        Ok(())
    }

    fn check_registration(&mut self, id: u32) -> Result<()> {
        anyhow::ensure!(
            (1..(1 << 31)).contains(&id) && !self.players.contains_key(&id),
            "invalid or duplicate player ID"
        );
        anyhow::ensure!(self.players.len() < 16, "world is full");
        self.ensure_new_roster()
    }

    fn insert_player(&mut self, id: u32, tx: mpsc::Sender<ServerMessage>, position: [f32; 3]) {
        self.players.insert(
            id,
            Player {
                noise: Default::default(),
                sight_token: Default::default(),
                life: CharacterLife::default(),
                progression: Progression::new(1).expect("positive initial generation"),
                death_cause: None,
                needs: needs::Needs::new(1),
                recovery: recovery::Recovery::new(1),
                thermal: thermal::Thermal::new(1),
                exposure: Default::default(),
                injuries: injury::Injuries::new(1),
                dressing: None,
                rest: None,
                needs_reply: Default::default(),
                craft_request_id: 0,
                craft_reply: None,
                craft_action: None,
                distant: distant::View::default(),
                sent_columns: BTreeSet::new(),
                industry_columns: BTreeSet::new(),
                industry_revision: None,
                visible_devices: vec![],
                pipe_reply: None,
                assembly_report: None,
                assembly_after: 0,
                unit_request: None,
                utility_reply: None,
                dialogue: None,
                garage: Default::default(),
                uuid: None,
                name: String::new(),
                body: Body {
                    position,
                    grounded: true,
                    ..Default::default()
                },
                hp: 100,
                flying: false,
                command_after: 0,
                teleport: None,
                command_log: vec![],
                yaw: 0.0,
                pitch: -0.1,
                /* Establish the session invariant at registration.
                 * Origin Rust: last_seq: 0,
                 * received: 0,
                 * inbox: VecDeque::new(),
                 */
                inputs: inputs::new(),
                tx,
                distant_tx: None,
                inventory: PlayerInventory::default(),
                attack_tick: 0,
                open_container: None,
                edit_after: 0,
                container_error: String::new(),
            },
        );
    }
    pub fn unregister_player(&mut self, id: u32) {
        if let Some(p) = self.players.remove(&id) {
            if self.players.is_empty() {
                self.industry_interrupted = true;
            }
            if let Some(uuid) = p.uuid {
                match p.saved_data(uuid) {
                    Ok(data) => {
                        if self.mode == GameMode::Survival {
                            // Only the live body moves offline. Its standing
                            // and indexed deadlines stay in the world roster.
                            self.survival.record(uuid, &p);
                        }
                        self.saved_players.insert(uuid, data);
                    }
                    Err(e) => tracing::error!(error=%e, "cannot capture disconnected player"),
                }
            }
        }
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
        let discard = !current || p.life_phase() == LifePhase::AwaitingSuccessor;
        p.inputs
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
        if self.activity() == Activity::Paused {
            self.cool_saved_sections();
            return;
        }
        if let Err(error) = self.advance_calendar() {
            tracing::error!(%error, "world calendar transition rejected");
            return;
        }
        self.resume_teleports();
        self.stream_chunks();
        self.broadcast_terrain();
        self.broadcast_equipment();
        let mut actions = Vec::new();
        let mut occupants: Vec<_> = self
            .players
            .iter()
            .filter(|&(&id, p)| p.hp > 0 && self.frontier.fleet.driven_by(id).is_none())
            .map(|(&id, p)| (id, p.body.position))
            .collect();
        let mut ids: Vec<_> = self.players.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            let p = self.players.get_mut(&id).unwrap();
            if p.life_phase() == LifePhase::AwaitingSuccessor || p.hp == 0 {
                continue;
            }
            /* Publish the consumed sequence only after the movement step returns.
             * Origin Rust: let input = if let Some((seq, input)) = p.inbox.pop_front() {
             *     p.last_seq = seq;
             *     input
             * } else {
             *     PlayerInput {
             *         yaw: p.yaw,
             *         pitch: p.pitch,
             *         ..PlayerInput::default()
             *     }
             * };
             * p.yaw = input.yaw;
             * p.pitch = input.pitch;
             * exa_simulation::step_player_in_grid(
             *     &mut p.body,
             *     input,
             *     p.flying,
             *     &self.terrain,
             *     &obstacles,
             * );
             */
            let idle = PlayerInput {
                yaw: p.yaw,
                pitch: p.pitch,
                ..PlayerInput::default()
            };
            let obstacles = self.npcs.obstacles(id, p.body, &occupants);
            let before = p.body.position;
            let grounded = p.body.grounded;
            let mobility = if self.mode == GameMode::Survival {
                exa_simulation::Mobility::from_wounds(&p.injuries.wounds)
            } else {
                Default::default()
            };
            let input = p.inputs.execute(idle, |input| {
                p.yaw = input.yaw;
                p.pitch = input.pitch;
                pedestrians::step(
                    &mut p.body,
                    input,
                    p.flying,
                    &self.terrain,
                    &obstacles,
                    mobility,
                    &self.frontier,
                );
            });
            if p.body.position[1] < -2.0 {
                p.hurt(injury::Damage::OutOfWorld);
                continue;
            }
            if let Some(a) = occupants.iter_mut().find(|a| a.0 == id) {
                a.1 = p.body.position;
            }
            if self.mode == GameMode::Survival {
                let moved = distance(before, p.body.position) > 0.001;
                if p.needs.tick(moved) > 0 {
                    p.hurt(p.needs.damage_source());
                }
                if p.hp == 0 {
                    continue;
                }
                let jumped = grounded && input.jump && p.body.position[1] > before[1];
                p.exert(input, moved, jumped);
                p.regulate(&self.terrain, self.clock, moved);
                p.bleed();
            }
            if p.hp > 0 {
                p.footsteps(before, grounded, self.tick);
            }
            if p.hp > 0 && (input.attack || input.pickup) {
                actions.push((id, input));
            }
        }
        for (id, input) in actions {
            self.action(id, input);
        }
        self.step_npcs(&occupants);
        let mut dead: Vec<_> = self
            .players
            .iter()
            .filter(|(_, p)| p.life_phase() == LifePhase::Fatal)
            .map(|(&id, _)| id)
            .collect();
        dead.sort_unstable();
        for id in dead {
            let p = self.players.get_mut(&id).unwrap();
            p.sight_token = Default::default();
            p.noise = Default::default();
            p.teleport = None;
            self.cancel_pipe_start(id, "死亡或复活已取消铺管起点。");
            self.players.get_mut(&id).unwrap().open_container = None;
            if self.mode == GameMode::Survival {
                self.end_life(id);
                continue;
            }
            if let Some(position) = self.spawn_position(id) {
                let p = self.players.get_mut(&id).unwrap();
                p.body = Body {
                    position,
                    grounded: true,
                    ..Default::default()
                };
                p.hp = 100;
                p.death_cause = None;
                p.flying = false;
            }
        }
        self.step_residents();
        for (&id, p) in &mut self.players {
            if self.mode == GameMode::Survival && p.life_phase() == LifePhase::Alive {
                self.survival_dirty |= p.tick_crafting(self.registry, &mut self.restored_instances);
                self.survival_dirty |= p.advance_dressing();
                p.recover();
            }
            if p.open_container.is_some_and(|position| {
                !self.frontier.container_reachable(
                    self.mode,
                    id,
                    &self.terrain,
                    p.body.position,
                    position,
                )
            }) {
                p.open_container = None;
                p.container_error = "距离箱子过远或被遮挡，已关闭。".into();
            }
        }
        let mut actors: Vec<_> = self
            .players
            .iter()
            .filter(|(_, p)| p.life_phase() != LifePhase::AwaitingSuccessor)
            .map(|(&id, p)| Actor3d {
                id,
                kind: 0,
                position: p.body.position,
                yaw: p.yaw,
                hp: p.hp,
                max_hp: 100,
            })
            .collect();
        actors.sort_by_key(|a| a.id);
        let mut slow = Vec::new();
        let sync = self.clock.elapsed_ticks().is_multiple_of(TICKS_PER_SECOND);
        for (&id, p) in &self.players {
            if sync && p.tx.try_send(self.clock_sync()).is_err() {
                slow.push(id);
                continue;
            }
            if let Err(error) = p.tx.try_send(ServerMessage::World3d(Snapshot3d {
                survival: self.survival_view(p),
                /* Project the executed sequence from the verified FIFO.
                 * Origin Rust: seq: p.last_seq,
                 */
                seq: p.inputs.snapshot_seq(),
                body: p.body,
                flying: p.flying,
                actors: self.npcs.actors(p.body.position, &actors),
                items: self.items.clone(),
                hp: p.hp,
                inventory: p.inventory.clone(),
                log: self.player_log(p),
                container: p
                    .open_container
                    .and_then(|pos| self.containers.get(&pos).cloned())
                    .map(Box::new),
                container_error: p.container_error.clone(),
            })) {
                tracing::warn!(player_id=id,tick=self.tick,capacity=p.tx.capacity(),error=%error,"live snapshot queue unavailable; disconnecting peer");
                slow.push(id);
            }
        }
        for id in slow {
            self.unregister_player(id);
        }
    }
    fn action(&mut self, id: u32, input: PlayerInput) {
        let Some(p) = self.players.get(&id) else {
            return;
        };
        let pos = p.body.position;
        if input.pickup && !self.collect_remains(id) {
            if let Some(i) = self.items.iter().position(|item| {
                distance(item.position, pos) < 2.0
                    && clear_line_grid(
                        [pos[0], pos[1] + 0.5, pos[2]],
                        [item.position[0], item.position[1] + 0.2, item.position[2]],
                        &self.terrain,
                    )
            }) {
                self.pickup_item(id, i);
            }
        }
        let cooldown = if self.mode == GameMode::Survival {
            self.players[&id].melee_ticks()
        } else {
            12
        };
        if !input.attack || self.tick < self.players[&id].attack_tick + u64::from(cooldown) {
            return;
        }
        self.players.get_mut(&id).unwrap().attack_tick = self.tick;
        let eye = [pos[0], pos[1] + exa_simulation::EYE_HEIGHT, pos[2]];
        let direction = [
            input.yaw.sin() * input.pitch.cos(),
            input.pitch.sin(),
            -input.yaw.cos() * input.pitch.cos(),
        ];
        let target = self
            .npcs
            .nearby(pos, 2.8)
            .filter_map(|(handle, n)| {
                let center = [
                    n.body.position[0],
                    n.body.position[1] + 1.0,
                    n.body.position[2],
                ];
                let d = distance(eye, center);
                let dot = (0..3)
                    .map(|i| (center[i] - eye[i]) * direction[i])
                    .sum::<f32>()
                    / d.max(0.001);
                (d < 2.8 && dot > 0.65 && clear_line_grid(eye, center, &self.terrain))
                    .then_some((n.actor.id, d, handle))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
            .map(|a| a.2);
        if let Some(target) = target {
            let bag = &mut self.players.get_mut(&id).unwrap().inventory;
            let held = &mut bag.slots[usize::from(bag.selected)];
            if let Some(tool) = held.as_mut().filter(|i| i.item_id == CROWBAR) {
                let (Some(instance), Ok(next)) = (
                    tool.instance.as_mut(),
                    inventory::next_revision(bag.revision),
                ) else {
                    return;
                };
                let Some(remaining) = instance.durability.checked_sub(1) else {
                    return;
                };
                instance.durability = remaining;
                bag.revision = next;
                if remaining == 0 {
                    *held = None;
                    self.note(format!("玩家 {id} 的撬棍已损坏。"));
                }
            }
            if self.mode == GameMode::Survival {
                self.players.get_mut(&id).unwrap().recovery.hit();
            }
            self.npcs.update(target, |n| n.actor.hp -= 10);
            let killed = self.npcs.npc(target).actor.hp <= 0;
            if killed {
                self.npcs.despawn(target);
            }
            self.note(format!(
                "Player {id} hit a zombie for 10{}",
                if killed { " (defeated)." } else { "." }
            ));
        }
        // A committed swing makes noise even on a miss. Failed tool
        // transactions return above without publishing an impact.
        self.players.get_mut(&id).unwrap().swing(self.tick);
    }
    pub fn load(path: &Path) -> Result<Self> {
        Self::validate_generation()?;
        let bytes = std::fs::read(path).context("read 3D world")?;
        anyhow::ensure!(
            bytes.starts_with(b"DNG3D001"),
            "not a 3D save; legacy 2D saves are preserved and require explicit migration. Use a new EXA_SAVE_PATH"
        );
        let mut cursor = std::io::Cursor::new(&bytes[8..]);
        let saved: Save = rmp_serde::from_read(&mut cursor).context("decode 3D world")?;
        anyhow::ensure!(
            cursor.position() as usize == bytes.len() - 8,
            "trailing world manifest data"
        );
        anyhow::ensure!(
            matches!(saved.version, 1..=regions::WORLD_VERSION)
                && saved.size
                    == if saved.version >= 7 {
                        [0, WORLD_HEIGHT, 0]
                    } else if saved.version == 6 {
                        [0, 32, 0]
                    } else {
                        WORLD_SIZE
                    },
            "unsupported 3D save version/dimensions"
        );
        anyhow::ensure!(
            saved.version >= 5 || saved.entity_archive.is_none(),
            "unexpected entity reference in legacy world"
        );
        anyhow::ensure!(
            saved.version >= 8 || saved.industry_archive.is_none(),
            "unexpected industry reference in legacy world"
        );
        let (mode, clock) = match (saved.version, saved.mode, saved.clock) {
            (1..=15, None, None) => (GameMode::Sandbox, WorldClock::default()),
            (16..=regions::WORLD_VERSION, Some(mode), Some(clock)) => (mode, clock),
            _ => anyhow::bail!("missing or unexpected world mode/calendar"),
        };
        anyhow::ensure!(
            saved.survival.is_some() == (saved.version >= 19 && mode == GameMode::Survival),
            "missing or unexpected survival state"
        );
        anyhow::ensure!(
            saved.towns.is_some() == (saved.version >= 25)
                && saved.towns.as_ref().is_some_and(|t| t.roads.is_some()) == (saved.version >= 26),
            "missing or unexpected town archive"
        );
        anyhow::ensure!(
            saved.frontier.is_some() == (saved.version >= 29),
            "missing or unexpected frontier reference"
        );
        if saved.version >= 4 {
            anyhow::ensure!(
                saved.blocks.is_empty() && saved.containers.is_empty() && saved.items.is_none(),
                "flat data in chunk-based world"
            );
            let generation = saved.chunk_archive.context("missing chunk checkpoint")?;
            anyhow::ensure!(
                saved.player_archive.as_ref() == Some(&generation),
                "chunk/player checkpoint mismatch"
            );
            let id = uuid::Uuid::parse_str(&generation)?;
            anyhow::ensure!(
                id.to_string() == generation && (saved.version < 29 || !id.is_nil()),
                "invalid chunk checkpoint reference"
            );
            let (decoded, tick, checkpoints) = if saved.version >= 15 {
                if let Some(reference) = &saved.frontier {
                    anyhow::ensure!(
                        reference.generation == generation,
                        "frontier checkpoint mismatch"
                    );
                }
                regions::load(
                    path,
                    &generation,
                    saved.seed,
                    &bytes,
                    saved.frontier.is_some(),
                )?
            } else {
                let archive = crate::chunk_data::read(
                    &path
                        .with_extension("chunks")
                        .join(format!("{generation}.rkyv")),
                )?;
                anyhow::ensure!(
                    archive.generation == generation && archive.seed == saved.seed,
                    "chunk checkpoint identity mismatch"
                );
                anyhow::ensure!(
                    archive.data_version
                        == if saved.version >= 7 {
                            3
                        } else if saved.version == 6 {
                            2
                        } else {
                            1
                        },
                    "world/chunk version mismatch"
                );
                (
                    archive.restore()?,
                    archive.last_update,
                    regions::Checkpoints::default(),
                )
            };
            if saved.version >= 6 {
                let columns = saved
                    .generated_columns
                    .context("missing generated column manifest")?;
                anyhow::ensure!(
                    columns.len() == decoded.terrain.columns().len()
                        && columns.into_iter().collect::<BTreeSet<_>>()
                            == decoded.terrain.columns(),
                    "missing or unexpected generated columns"
                );
            }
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
            if saved.version >= 5 {
                anyhow::ensure!(
                    saved.entity_archive.as_ref() == Some(&generation),
                    "entity checkpoint mismatch"
                );
                world.load_entity_checkpoint(path, &generation)?;
            }
            if saved.version >= 8 {
                anyhow::ensure!(
                    saved.industry_archive.as_ref() == Some(&generation),
                    "industry checkpoint mismatch"
                );
                world.load_industry_checkpoint(path, &generation, saved.version)?;
            }
            world.restore_survival(saved.version, saved.survival)?;
            world.restore_item_ids(saved.version)?;
            if let Some(reference) = saved.frontier {
                world.load_frontier_checkpoint(path, reference)?;
            } else {
                world.restore_legacy_frontier(saved.version)?;
                containers::backup_version(path, &bytes, saved.version)?;
            }
            return Ok(world);
        }
        anyhow::ensure!(
            saved.chunk_archive.is_none(),
            "unexpected chunk reference in legacy world"
        );
        anyhow::ensure!(
            saved.blocks.len() == (64 * 32 * 64)
                && saved
                    .blocks
                    .iter()
                    .all(|b| *b <= if saved.version == 1 { PLANK } else { CHEST }),
            "invalid voxel data"
        );
        let mut world = Self::with_map(saved.seed, Grid::from_legacy(&saved.blocks))?;
        if saved.version == 1 {
            anyhow::ensure!(
                saved.containers.is_empty(),
                "v1 save contains unexpected container data"
            );
            world.add_migration_chest()?;
        } else {
            world.restore_containers(saved.containers)?;
        }
        if saved.version == 3 {
            world.load_player_checkpoint(
                path,
                saved.player_archive.context("missing player checkpoint")?,
                saved.items.context("missing saved ground items")?,
            )?;
        } else {
            anyhow::ensure!(
                saved.player_archive.is_none() && saved.items.is_none(),
                "unexpected player data in legacy world"
            );
        }
        world.restore_item_ids(saved.version)?;
        world.restore_legacy_frontier(saved.version)?;
        containers::backup_version(path, &bytes, saved.version)?;
        Ok(world)
    }
    #[cfg(test)]
    fn save_v14_fixture(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let player_archive = self.write_player_checkpoint(path)?;
        let mut items = self.items.clone();
        for item in &mut items {
            if item.item_id == FIELD_SUPPLIES {
                item.item_id = "Field supplies".into();
            }
        }
        let chunks = crate::chunk_data::ChunkArchive::capture(
            &self.terrain,
            &self.containers,
            &items,
            self.world_seed,
            player_archive.clone(),
            self.tick,
        )?;
        let folder = path.with_extension("chunks");
        std::fs::create_dir_all(&folder)?;
        crate::chunk_data::write_new(&folder.join(format!("{player_archive}.rkyv")), &chunks)?;
        self.write_entity_checkpoint(path, &player_archive)?;
        self.write_industry_checkpoint(path, &player_archive)?;
        let saved = Save {
            version: 14,
            frontier: None,
            towns: None,
            survival: None,
            mode: None,
            clock: None,
            size: [0, WORLD_HEIGHT, 0],
            generated_columns: Some(self.terrain.columns().into_iter().collect()),
            seed: self.world_seed,
            blocks: vec![],
            containers: vec![],
            chunk_archive: Some(player_archive.clone()),
            entity_archive: Some(player_archive.clone()),
            industry_archive: Some(player_archive.clone()),
            player_archive: Some(player_archive),
            items: None,
        };
        let mut data = b"DNG3D001".to_vec();
        data.extend(saved.pre_calendar_fixture());
        std::fs::write(path, data)?;
        Ok(())
    }
}
#[derive(Serialize, Deserialize)]
struct Save {
    version: u32,
    size: [i32; 3],
    seed: u64,
    blocks: Vec<u8>,
    #[serde(default)]
    containers: Vec<ContainerSnapshot>,
    #[serde(default)]
    player_archive: Option<String>,
    #[serde(default)]
    items: Option<Vec<GroundItem3d>>,
    #[serde(default)]
    chunk_archive: Option<String>,
    #[serde(default)]
    entity_archive: Option<String>,
    #[serde(default)]
    generated_columns: Option<Vec<[i32; 2]>>,
    #[serde(default)]
    industry_archive: Option<String>,
    #[serde(default)]
    mode: Option<GameMode>,
    #[serde(default)]
    clock: Option<WorldClock>,
    #[serde(default)]
    survival: Option<survival::SurvivalArchive>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    towns: Option<terrain::towns::Archive>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "frontier_reference"
    )]
    frontier: Option<FrontierReference>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FrontierReference {
    generation: String,
    counts: crate::frontier_data::Counts,
}

#[cfg(test)]
impl Save {
    // Exact outer layouts for fixtures derived from the flat and v14 worlds.
    // v3–5 and v15 already have independent tuple fixtures.
    fn pre_calendar_fixture(&self) -> Vec<u8> {
        let s = self;
        match s.version {
            1 => rmp_serde::to_vec(&(s.version, s.size, s.seed, &s.blocks)),
            2 => rmp_serde::to_vec(&(s.version, s.size, s.seed, &s.blocks, &s.containers)),
            6 | 7 => rmp_serde::to_vec(&(
                s.version,
                s.size,
                s.seed,
                &s.blocks,
                &s.containers,
                &s.player_archive,
                &s.items,
                &s.chunk_archive,
                &s.entity_archive,
                &s.generated_columns,
            )),
            8..=14 => rmp_serde::to_vec(&(
                s.version,
                s.size,
                s.seed,
                &s.blocks,
                &s.containers,
                &s.player_archive,
                &s.items,
                &s.chunk_archive,
                &s.entity_archive,
                &s.generated_columns,
                &s.industry_archive,
            )),
            _ => panic!("unsupported pre-calendar fixture"),
        }
        .unwrap()
    }
}

// A legacy record ends before this slot. Explicit nil is not a reference.
fn frontier_reference<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<FrontierReference>, D::Error> {
    FrontierReference::deserialize(d).map(Some)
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
        w.players.get_mut(&1).unwrap().hp = 8;
        w.players.get_mut(&1).unwrap().inventory.slots[0] = Some(InventoryEntry {
            instance: None,
            item_id: "exa:supplies".into(),
            quantity: 1,
        });
        w.tick = 29;
        w.tick();
        assert_eq!(
            w.players[&1].hp, 4,
            "enemy attack applies authoritative damage"
        );
        w.tick = 59;
        w.tick();
        assert_eq!(w.players[&1].hp, 100, "lethal damage respawns player");
        assert_eq!(
            w.players[&1].inventory.slots[0].as_ref().unwrap().quantity,
            1
        );
        assert!(!overlaps(w.players[&1].body.position, &|p| w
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
        w.players.get_mut(&1).unwrap().inventory.slots[0] = Some(InventoryEntry {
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
        assert_eq!(w.players[&1].inventory.revision, 0);
        w.tick += 12;
        w.action(1, attack);
        assert_eq!(w.npcs.npc(npc).actor.hp, 20);
        w.action(1, attack);
        assert_eq!(w.npcs.npc(npc).actor.hp, 20);
        let bag = &w.players[&1].inventory;
        assert_eq!(bag.revision, 1);
        assert_eq!(
            bag.slots[0].as_ref().unwrap().instance.unwrap().durability,
            1
        );
        w.tick += 12;
        w.action(1, attack);
        assert_eq!(w.players[&1].inventory.revision, 2);
        assert!(w.players[&1].inventory.slots[0].is_none());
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
        assert!(distance(w.players[&2].body.position, w.players[&3].body.position) > 1.0);
        w.items[0].position = w.players[&3].body.position;
        for _ in 0..2 {
            w.action(
                3,
                PlayerInput {
                    pickup: true,
                    ..Default::default()
                },
            );
        }
        assert!(w.items.is_empty());
        assert_eq!(w.players[&3].inventory.len(), 1);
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
        let stream = &mut w.players.get_mut(&1).unwrap().inputs;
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
        let stream = &w.players[&1].inputs;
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
            assert_eq!(p.inputs.inbox.len(), remaining);
            assert_eq!(p.inputs.received, u32::MAX);
            assert_eq!(p.inputs.last_seq, seq);
            assert_eq!(p.yaw, yaw);
            let mut snapshots = vec![];
            while let Ok(message) = rx.try_recv() {
                if let ServerMessage::World3d(s) = message {
                    snapshots.push((s.seq, s.body));
                }
            }
            assert_eq!(snapshots, [(seq, p.body)]);
        }
    }

    #[test]
    fn input_overflow_is_rejected_without_advancing_sequence_or_simulation() {
        let mut w = VoxelWorld::fixture(42);
        let (tx, _rx) = mpsc::channel(64);
        w.register_player(1, tx).unwrap();
        let start = w.players[&1].body;
        for seq in 1..=MAX_PENDING_INPUTS as u32 {
            w.input(1, seq, PlayerInput::default()).unwrap();
        }
        let next = MAX_PENDING_INPUTS as u32 + 1;
        let error = w.input(1, next, PlayerInput::default()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "client sends inputs faster than simulation"
        );
        assert_eq!(w.players[&1].body, start);
        assert_eq!(w.players[&1].inputs.last_seq, 0);
        assert_eq!(w.players[&1].inputs.received, next - 1);
        w.tick();
        assert_eq!(w.players[&1].inputs.last_seq, 1);
        w.input(1, next, PlayerInput::default()).unwrap();
        assert_eq!(w.players[&1].inputs.inbox.len(), MAX_PENDING_INPUTS);
    }

    #[test]
    fn server_consumes_at_most_one_input_per_tick_and_acks_execution() {
        let mut w = VoxelWorld::fixture(42);
        let (tx, mut rx) = mpsc::channel(64);
        w.register_player(1, tx).unwrap();
        let start = w.players[&1].body.position;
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
        assert_eq!(w.players[&1].inputs.last_seq, 0);
        w.tick();
        assert_eq!(w.players[&1].inputs.last_seq, 1);
        assert!(distance(start, w.players[&1].body.position) < 0.15);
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
