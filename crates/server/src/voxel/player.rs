//! Online player state. Only profile and character facts cross the archive boundary.
use super::*;

#[cfg(test)]
mod tests;

pub(super) struct Player {
    pub(super) profile: Profile,
    pub(super) character: Character,
    pub(super) connection: Connection,
    pub(super) actions: Actions,
    pub(super) view: Subscriptions,
}

/// Identity and UUID-scoped deadlines survive every character.
#[derive(Default)]
pub(super) struct Profile {
    pub(super) uuid: Option<[u8; 16]>,
    pub(super) name: String,
    pub(super) cooldowns: needs::Cooldowns,
}

/// Authoritative facts for the current generation, including a retired survivor.
pub(super) struct Character {
    pub(super) life: CharacterLife,
    pub(super) death_cause: Option<DeathCause>,
    pub(super) body: Body,
    pub(super) hp: i32,
    pub(super) yaw: f32,
    pub(super) pitch: f32,
    pub(super) inventory: PlayerInventory,
    pub(super) progression: Progression,
    pub(super) needs: needs::Needs,
    pub(super) recovery: recovery::Recovery,
    pub(super) thermal: thermal::Thermal,
    pub(super) injuries: injury::Injuries,
    pub(super) exposure: thermal::Exposure,
}

/// Stream watermarks and unversioned industrial request caches last until logout.
pub(super) struct Connection {
    // Keep both counters and the FIFO in the verified transition.
    pub(super) inputs: inputs::Inputs,
    pub(super) tx: mpsc::Sender<ServerMessage>,
    pub(super) disconnect: Option<tokio::sync::oneshot::Sender<()>>,
    pub(super) distant_tx: Option<mpsc::Sender<ServerMessage>>,
    pub(super) terrain_budget: Option<terrain_budget::TerrainBudget>,
    pub(super) pipe_reply: Option<PipeRouteReply>,
    pub(super) assembly_report: Option<AssemblyReport>,
    pub(super) assembly_after: u64,
    pub(super) unit_request: Option<(EquipmentCommand, Option<String>)>,
}

/// Rest, dressing, and crafting are mutually exclusive. Request watermarks
/// and replies remain independent of the currently running action.
pub(super) enum TimedAction {
    Rest(recovery::Rest),
    Dressing(injury::Dressing),
    Craft(crafting::Action),
}

/// Private operations belong to one connected incarnation of the character.
#[derive(Default)]
pub(super) struct Actions {
    pub(super) noise: npcs::Emitter,
    // Distinguish successive bodies even under the same sandbox player ID.
    pub(super) sight_token: std::sync::Arc<()>,
    pub(super) flying: bool,
    pub(super) teleport: Option<[f32; 3]>,
    pub(super) command_log: Vec<LogEntry>,
    pub(super) attack_tick: u64,
    pub(super) edit_after: u64,
    pub(super) command_after: u64,
    pub(super) open_container: Option<[i32; 3]>,
    pub(super) container_error: String,
    pub(super) timed: Option<TimedAction>,
    pub(super) needs_reply: (u64, String),
    pub(super) craft_request_id: u64,
    pub(super) craft_reply: Option<CraftResult>,
    pub(super) utility_reply: Option<UtilityResult>,
    pub(super) dialogue: Option<survivors::exchange::Session>,
    pub(super) garage: garage::Session,
    pub(super) tracking: Option<exa_protocol::frontier::private::PageRequest>,
}

impl Actions {
    /// Shared gate for vehicles, residents and utility devices. Each caller
    /// still owns its driver, reachability and request checks.
    pub(super) fn available_for_interaction(&self) -> bool {
        self.open_container.is_none() && self.timed.is_none()
    }

    pub(super) fn rest(&self) -> Option<&recovery::Rest> {
        match &self.timed {
            Some(TimedAction::Rest(rest)) => Some(rest),
            _ => None,
        }
    }

    pub(super) fn dressing(&self) -> Option<&injury::Dressing> {
        match &self.timed {
            Some(TimedAction::Dressing(dressing)) => Some(dressing),
            _ => None,
        }
    }

    pub(super) fn craft(&self) -> Option<&crafting::Action> {
        match &self.timed {
            Some(TimedAction::Craft(craft)) => Some(craft),
            _ => None,
        }
    }

    pub(super) fn interrupt_rest(&mut self) {
        if self.rest().is_some() {
            self.timed = None;
        }
    }
}

/// Successfully queued observations. Preserve across respawns for deltas and unloads.
#[derive(Default)]
pub(super) struct Subscriptions {
    pub(super) sent_columns: BTreeSet<[i32; 2]>,
    pub(super) near_waiting: bool,
    pub(super) equipment: industry::EquipmentSubscription,
    pub(super) ground_state: Option<exa_protocol::frontier::ground::GroundState>,
    pub(super) distant: distant::View,
}

// Derived from authoritative facts. A lethal hit is resolved once at the
// end of the tick. Only survival waits for an explicit successor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LifePhase {
    Alive,
    Fatal,
    AwaitingSuccessor,
}

impl Character {
    pub(super) fn spawn(
        life: CharacterLife,
        inventory: PlayerInventory,
        position: [f32; 3],
    ) -> Self {
        let generation = life.generation;
        Self {
            life,
            inventory,
            body: Self::standing(position),
            hp: 100,
            yaw: 0.,
            pitch: -0.1,
            death_cause: None,
            progression: Progression::new(generation).expect("validated generation"),
            needs: needs::Needs::new(generation),
            recovery: recovery::Recovery::new(generation),
            thermal: thermal::Thermal::new(generation),
            injuries: injury::Injuries::new(generation),
            exposure: Default::default(),
        }
    }

    fn standing(position: [f32; 3]) -> Body {
        Body {
            position,
            grounded: true,
            ..Default::default()
        }
    }
}

impl Connection {
    // Both deduplication and the next lay use the very same acknowledged anchor.
    pub(super) fn pipe_start(&self) -> Option<PipeAnchor> {
        self.pipe_reply.as_ref().and_then(|reply| reply.anchor)
    }

    fn new(tx: mpsc::Sender<ServerMessage>) -> Self {
        Self {
            inputs: inputs::new(),
            tx,
            disconnect: None,
            distant_tx: None,
            terrain_budget: None,
            pipe_reply: None,
            assembly_report: None,
            assembly_after: 0,
            unit_request: None,
        }
    }
}

impl Player {
    fn connect(profile: Profile, character: Character, tx: mpsc::Sender<ServerMessage>) -> Self {
        Self {
            profile,
            character,
            connection: Connection::new(tx),
            actions: Actions::default(),
            view: Subscriptions::default(),
        }
    }

    // Discard queued actions without acknowledging them.
    // The verified clear leaves both connection watermarks intact.
    fn end_actions(&mut self) {
        self.connection.inputs.end_life();
        self.interrupt_crafting("死亡打断制作。");
        self.actions = Actions {
            // Keep the terminal craft outcome for local queries on a retired
            // generation. The death snapshot omits it. Succession drops it.
            craft_request_id: self.actions.craft_request_id,
            craft_reply: self.actions.craft_reply.take(),
            // Sandbox respawns must not bypass rate limits.
            attack_tick: self.actions.attack_tick,
            edit_after: self.actions.edit_after,
            command_after: self.actions.command_after,
            ..Default::default()
        };
    }

    fn respawn_sandbox(&mut self, position: Option<[f32; 3]>) {
        self.end_actions();
        // A blocked spawn stays fatal. Preserve the inventory and camera.
        if let Some(position) = position {
            self.character.body = Character::standing(position);
            self.character.hp = 100;
            self.character.death_cause = None;
        }
    }

    pub(super) fn retire(&mut self, clock: WorldClock) -> ownership::Settlement {
        let settlement = ownership::end_life(
            &mut self.character.life,
            &mut self.character.inventory,
            clock,
        );
        if matches!(settlement, ownership::Settlement::AlreadyDead) {
            return settlement;
        }
        debug_assert!(self.character.death_cause.is_some());
        self.character.hp = 0;
        self.character.body.velocity = [0.; 3];
        self.end_actions();
        settlement
    }

    pub(super) fn start_successor(
        &mut self,
        position: [f32; 3],
        generation: u32,
        starter: ItemInstance,
        gameplay: &gameplay::GameplayRules,
    ) -> u32 {
        // The world already checked the successor gate before allocating this tool.
        let next = ownership::new_character(
            &mut self.character.life,
            &mut self.character.inventory,
            generation,
            starter,
        )
        .expect("same validated life and generation");
        let mut inventory = std::mem::take(&mut self.character.inventory);
        gameplay.provision(&mut inventory, true);
        self.character = Character::spawn(self.character.life, inventory, position);
        self.actions = Actions::default();
        next
    }

    pub(super) fn life_phase(&self) -> LifePhase {
        if self.character.life.died_at.is_some() {
            LifePhase::AwaitingSuccessor
        } else if self.character.hp == 0 {
            LifePhase::Fatal
        } else {
            LifePhase::Alive
        }
    }

    /// Common gate for private community and garage messages. The roster
    /// separately binds this login to the current survivor generation.
    pub(super) fn connected_survivor_uuid(&self, mode: GameMode) -> Option<[u8; 16]> {
        let login = self.profile.uuid?;
        (mode == GameMode::Survival
            && !self.connection.tx.is_closed()
            && self.character.hp > 0
            && self.life_phase() == LifePhase::Alive)
            .then_some(login)
    }

    /// Advance only the action that survived this step's hazards and interactions.
    /// A continuing action puts itself back. Completion and interruption leave it idle.
    pub(super) fn advance_timed_action(
        &mut self,
        registry: &ItemRegistry,
        instances: &mut crate::items::InstanceCheck,
    ) -> bool {
        match self.actions.timed.take() {
            Some(TimedAction::Craft(action)) => self.tick_crafting(action, registry, instances),
            Some(TimedAction::Dressing(action)) => self.advance_dressing(action),
            Some(TimedAction::Rest(action)) => {
                self.recover(action);
                false
            }
            None => false,
        }
    }

    pub(super) fn tick_vitals(
        &mut self,
        terrain: &Grid,
        clock: WorldClock,
        input: PlayerInput,
        moved: bool,
        jumped: bool,
    ) {
        if self.character.needs.tick(moved) > 0 {
            self.hurt(self.character.needs.damage_source());
        }
        if self.character.hp == 0 {
            return;
        }
        self.exert(input, moved, jumped);
        self.regulate(terrain, clock, moved);
        self.bleed();
    }
}

impl VoxelWorld {
    /// Inventory, container, terrain and equipment commands share one private
    /// error field. A successful command clears the previous diagnostic.
    pub(super) fn report_inventory_result(&mut self, id: u32, result: Result<()>) {
        if let Some(player) = self.players.get_mut(&id) {
            player.actions.container_error =
                result.err().map_or_else(String::new, |e| e.to_string());
        }
    }

    pub(super) fn next_edit_tick(&self) -> Result<u64> {
        self.tick.checked_add(6).context("操作时间已耗尽。")
    }

    pub(crate) fn matches_life(&self, id: u32, generation: u32) -> bool {
        self.players.get(&id).is_some_and(|p| {
            p.life_phase() == LifePhase::Alive
                && generation
                    == if self.mode == GameMode::Survival {
                        p.character.life.generation
                    } else {
                        0
                    }
        })
    }

    pub(super) fn end_life(&mut self, id: u32) {
        match self.mode {
            GameMode::Survival => {
                if !self.retire_survivor(id) {
                    return;
                }
            }
            GameMode::Sandbox => {
                let position = self.spawn_position(id);
                let Some(p) = self.players.get_mut(&id) else {
                    return;
                };
                if p.life_phase() != LifePhase::Fatal {
                    return;
                }
                p.respawn_sandbox(position);
            }
        }
        // A failed required reply can remove the player. Commit death first.
        self.cancel_pipe_start(id, "死亡或复活已取消铺管起点。");
    }

    pub fn register_player(&mut self, id: u32, tx: mpsc::Sender<ServerMessage>) -> Result<()> {
        let position = self
            .spawn_position(id)
            .context("no unoccupied spawn position")?;
        self.register_at(id, tx, position)
    }
    pub(super) fn register_at(
        &mut self,
        id: u32,
        tx: mpsc::Sender<ServerMessage>,
        position: [f32; 3],
    ) -> Result<()> {
        self.check_registration(id)?;
        self.players.insert(
            id,
            Player::connect(
                Profile::default(),
                Character::spawn(
                    CharacterLife::default(),
                    PlayerInventory::default(),
                    position,
                ),
                tx,
            ),
        );
        Ok(())
    }

    pub fn register_profile(
        &mut self,
        id: u32,
        uuid: [u8; 16],
        name: String,
        tx: mpsc::Sender<ServerMessage>,
    ) -> Result<[f32; 2]> {
        anyhow::ensure!(uuid != [0; 16], ProfileRejection::InvalidUuid);
        anyhow::ensure!(
            !name.trim().is_empty() && name.len() <= 128,
            ProfileRejection::InvalidName
        );
        anyhow::ensure!(
            !self.players.values().any(|p| p.profile.uuid == Some(uuid)),
            ProfileRejection::AlreadyOnline
        );
        anyhow::ensure!(
            self.saved_players.contains_key(&uuid)
                || self.saved_players.len() + self.players.len() < 10_000,
            "player storage capacity reached"
        );
        let (mut character, cooldowns) = self.load_or_spawn_character(id, uuid)?;
        self.check_registration(id)?;
        let profile = Profile {
            uuid: Some(uuid),
            name,
            cooldowns,
        };
        // Last fallible step. Reconnect only reads the existing binding.
        match (self.mode, self.survival.lives.get(&uuid).copied()) {
            (GameMode::Survival, Some(life)) => {
                self.check_returning_profile(uuid, life)?;
            }
            (GameMode::Survival, None) => {
                anyhow::ensure!(
                    !self.restored_instances.contains(&uuid)
                        && self.frontier.fleet.tool_owner(&uuid).is_none()
                        && !self
                            .frontier
                            .roster
                            .as_ref()
                            .context("missing survival roster")?
                            .taken(id, uuid),
                    "survival identity conflict"
                );
                character.inventory.slots[0] = Some(self.starter(uuid)?);
                self.gameplay.provision(&mut character.inventory, false);
            }
            (GameMode::Sandbox, _) => {
                anyhow::ensure!(
                    self.frontier.fleet.tool_owner(&uuid).is_none(),
                    "sandbox profile conflicts with vehicle tool"
                );
            }
        }
        let rotation = [character.yaw, character.pitch];
        self.players
            .insert(id, Player::connect(profile, character, tx));
        Ok(rotation)
    }

    fn check_registration(&mut self, id: u32) -> Result<()> {
        anyhow::ensure!(
            (1..(1 << 31)).contains(&id) && !self.players.contains_key(&id),
            "invalid or duplicate player ID"
        );
        anyhow::ensure!(self.players.len() < 16, "world is full");
        self.ensure_new_roster()
    }

    // Capture the last authoritative body before removing it. A failed
    // retirement must stay registered for the simulation to retry, even
    // when the frame failure has already stopped the transport.
    fn prepare_disconnect(&mut self, id: u32) -> Result<Option<crate::player_data::PlayerData>> {
        if let Some(parked) = self.park_disconnecting_driver(id)? {
            return Ok(Some(parked));
        }
        let Some(p) = self.players.get(&id) else {
            return Ok(None);
        };
        let Some(uuid) = p.profile.uuid else {
            return Ok(None);
        };
        anyhow::ensure!(
            self.mode != GameMode::Survival || p.life_phase() != LifePhase::Fatal,
            "pending survival death"
        );
        p.saved_data(uuid).map(Some)
    }

    pub fn unregister_player(&mut self, id: u32) {
        let record = match self.prepare_disconnect(id) {
            Ok(data) => data,
            Err(error) => {
                tracing::error!(player_id = id, %error, "player disconnect rejected");
                return;
            }
        };
        let Some(p) = self.players.remove(&id) else {
            return;
        };
        if self.players.is_empty() {
            self.industry.interrupt();
        }
        if let Some(data) = record {
            if self.mode == GameMode::Survival {
                // Only the live body moves offline. Its standing and indexed
                // deadlines stay in the world roster.
                self.survival.record(data.uuid, &p);
            }
            self.saved_players.insert(data.uuid, data);
        }
    }
}
