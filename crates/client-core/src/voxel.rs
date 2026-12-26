mod crafting;
mod inputs;
pub mod online;
pub mod transfer;

use exa_protocol::*;
use exa_simulation::{grid::Grid, step_player_with_mobility, Mobility};
use std::collections::{BTreeSet, VecDeque};

/// Derived from the last authoritative welcome and snapshot. Readiness is
/// latched across later chunk unloads, death still blocks input while ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldPhase {
    AwaitWelcome,
    Loading,
    Playing,
    AwaitSuccessor,
}

pub struct Client3d {
    online: Option<Box<online::Online>>,
    pub survival: Option<Box<SurvivalSnapshot>>,
    pub item_registry: Option<ItemRegistry>,
    recipes: crafting::Catalog,
    pub calendar: Option<(GameMode, WorldClock)>,
    pub terrain: Grid,
    pub distant: crate::distant::DistantCache,
    pub revision: u64,
    pub equipment_revision: u64,
    pub equipment_geometry_revision: u64,
    pub pipe_reply: Option<PipeRouteReply>,
    pub assembly_reply: Option<AssemblyReport>,
    pub distillation_reply: Option<DistillationReply>,
    equipment_server_revision: u64,
    authoritative_body: Body,
    pub dirty_chunks: BTreeSet<[i32; 3]>,
    pub player_id: u32,
    pub spawn_rotation: [f32; 2],
    pub body: Body,
    pub flying: bool,
    pub actors: Vec<Actor3d>,
    pub items: Vec<GroundItem3d>,
    pub hp: i32,
    pub inventory: PlayerInventory,
    pub log: Vec<LogEntry>,
    pub container: Option<ContainerSnapshot>,
    pub container_error: String,
    pub ready: bool,
    pub pending: VecDeque<(u32, PlayerInput)>,
    next_seq: u32,
    last_ack: u32,
}
impl Default for Client3d {
    fn default() -> Self {
        /* Start a new input stream only when constructing a new session.
         * Origin Rust: <none; new executable code>
         */
        let (pending, next_seq, last_ack) = inputs::new();
        Self {
            online: None,
            survival: None,
            item_registry: None,
            recipes: crafting::Catalog::default(),
            calendar: None,
            terrain: Grid::unknown(),
            distant: crate::distant::DistantCache::default(),
            revision: 0,
            equipment_revision: 0,
            equipment_geometry_revision: 0,
            pipe_reply: None,
            assembly_reply: None,
            distillation_reply: None,
            equipment_server_revision: 0,
            authoritative_body: Body::default(),
            dirty_chunks: BTreeSet::new(),
            player_id: 0,
            spawn_rotation: [0.0, -0.1],
            body: Body::default(),
            flying: false,
            actors: vec![],
            items: vec![],
            hp: 100,
            inventory: PlayerInventory::default(),
            log: vec![],
            container: None,
            container_error: String::new(),
            ready: false,
            /* Use the verified session origin.
             * Origin Rust: pending: VecDeque::new(),
             * next_seq: 1,
             * last_ack: 0,
             */
            pending,
            next_seq,
            last_ack,
        }
    }
}
impl Client3d {
    fn dirty_section(&mut self, origin: [i32; 3]) {
        self.dirty_chunks.insert(origin);
        // Corner AO reads the full one-cell halo, including diagonal sections.
        for x in [-CHUNK_EDGE, 0, CHUNK_EDGE] {
            for y in [-CHUNK_EDGE, 0, CHUNK_EDGE] {
                for z in [-CHUNK_EDGE, 0, CHUNK_EDGE] {
                    let adjacent = [origin[0] + x, origin[1] + y, origin[2] + z];
                    if exa_protocol::valid_voxel(adjacent) {
                        self.dirty_chunks.insert(adjacent);
                    }
                }
            }
        }
    }
    fn dirty_distant_ao(terrain: &Grid, dirty_chunks: &mut BTreeSet<[i32; 3]>, [cx, cz]: [i32; 2]) {
        if terrain.blocks.is_empty() {
            return;
        }
        // The mesh builder samples fine previews only when the corresponding
        // authority section is missing. Include the vertical halo at a seam.
        for y in (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize) {
            if terrain.blocks.contains_key(&[cx, y, cz]) {
                continue;
            }
            for z in -1..=1 {
                for x in -1..=1 {
                    for dy in [-CHUNK_EDGE, 0, CHUNK_EDGE] {
                        let p = [cx + x * CHUNK_EDGE, y + dy, cz + z * CHUNK_EDGE];
                        if terrain.blocks.contains_key(&p) {
                            dirty_chunks.insert(p);
                        }
                    }
                }
            }
        }
    }

    /// Untagged legacy/offline messages cannot mutate a bound connection.
    pub fn apply(&mut self, message: ServerMessage) {
        if self.online.is_none() {
            self.apply_message(message);
        }
    }

    fn apply_message(&mut self, message: ServerMessage) {
        match message {
            ServerMessage::DistantView { epoch, center } => {
                self.distant
                    .view_with_fine_changes(epoch, center, |origin| {
                        Self::dirty_distant_ao(&self.terrain, &mut self.dirty_chunks, origin);
                    });
            }
            ServerMessage::DistantTile {
                epoch,
                key,
                revision,
                blocks,
            } => {
                if self.distant.insert(epoch, key, revision, blocks) && key.stride == 1 {
                    // Never add remote render-only blocks to the gameplay Grid.
                    Self::dirty_distant_ao(&self.terrain, &mut self.dirty_chunks, key.origin);
                }
            }
            ServerMessage::UnloadColumn { column } => {
                if !valid_column(column) {
                    return;
                }
                self.terrain.unload_column(column);
                let blocks = &self.terrain.blocks;
                if self
                    .terrain
                    .equipment
                    .retain_in_sections(|origin| blocks.contains_key(&origin))
                {
                    self.equipment_revision += 1;
                    self.equipment_geometry_revision += 1;
                }
                self.revision += 1;
                for y in (0..WORLD_HEIGHT).step_by(16) {
                    self.dirty_section([column[0] * 16, y, column[1] * 16]);
                }
            }
            ServerMessage::ItemCatalog(items) => {
                if self.player_id != 0 && self.calendar.is_some() && self.item_registry.is_none() {
                    if matches!(self.calendar, Some((GameMode::Survival, _)))
                        && self.survival.is_none()
                    {
                        self.recipes = crafting::Catalog::AwaitRecipes;
                    }
                    self.item_registry = Some(items);
                }
            }
            ServerMessage::RecipeCatalog(rows) => self.accept_recipes(rows),
            ServerMessage::ClockSync { mode, clock } => {
                if self.player_id != 0
                    && self
                        .calendar
                        .is_none_or(|(current, last)| current == mode && clock >= last)
                {
                    self.calendar = Some((mode, clock));
                }
            }
            ServerMessage::Welcome3d {
                player_id,
                rotation,
                ..
            } => {
                *self = Self::default();
                self.player_id = player_id;
                self.spawn_rotation = rotation;
            }
            ServerMessage::Chunk3d { origin, blocks } => {
                if self.terrain.apply_owned_chunk(origin, blocks) {
                    self.revision += 1;
                    self.dirty_section(origin);
                }
            }
            ServerMessage::EquipmentState { revision, devices } => {
                if revision < self.equipment_server_revision || devices.len() > MAX_EQUIPMENT {
                    return;
                }
                // Validate and stage the entire subscription before replacing any live facts.
                let mut next = std::collections::BTreeMap::new();
                for snapshot in devices {
                    let Ok(device) = Equipment::try_from(snapshot) else {
                        return;
                    };
                    if next.insert(device.id, device).is_some() {
                        return;
                    }
                }
                self.equipment_server_revision = revision;
                if *self.terrain.equipment != next {
                    // Runtime inventories and readings do not affect collision geometry.
                    // Replaying movement at each process update would introduce needless
                    // corrections while a stationary pipe simply transports water.
                    let geometry_changed = self.terrain.equipment.len() != next.len()
                        || next.iter().any(|(id, device)| {
                            self.terrain
                                .equipment
                                .get(id)
                                .is_none_or(|old| old.geometry() != device.geometry())
                        });
                    self.terrain.equipment.replace(next);
                    self.equipment_revision += 1;
                    if geometry_changed {
                        self.equipment_geometry_revision += 1;
                    }
                    if self.ready && geometry_changed {
                        self.replay_inputs();
                    }
                }
            }
            ServerMessage::PipeRouteReply(reply) if reply.valid() => {
                self.pipe_reply = Some(reply);
            }
            ServerMessage::AssemblyReport(report) if report.valid() => {
                self.assembly_reply = Some(report);
            }
            ServerMessage::Distillation(reply) if reply.valid() => {
                self.distillation_reply = Some(reply);
            }
            _ => {}
        }
    }

    /// Bare snapshots are a local offline state-update path.
    /// A live model must receive the full frame from its bound connection.
    pub fn apply_legacy_snapshot(&mut self, mut s: Snapshot3d) {
        if self.online.is_some() || s.seq < self.last_ack || !self.validate_survival(&mut s) {
            return;
        }
        /* Keep stale snapshots out of both the verified FIFO and the world update.
         * Origin Rust: if s.seq < self.last_ack {
         *     return;
         * }
         * if self.survival.as_ref().map(|v| v.life) != s.survival.as_ref().map(|v| v.life) {
         *     self.pending.clear();
         *     if self.ready {
         *         self.spawn_rotation = [0.0, -0.1];
         *     }
         * }
         * self.survival = s.survival;
         * self.last_ack = s.seq;
         * while self.pending.front().is_some_and(|(seq, _)| *seq <= s.seq) {
         *     self.pending.pop_front();
         * }
         */
        let changed = self.survival.as_ref().map(|v| v.life) != s.survival.as_ref().map(|v| v.life);
        if !inputs::acknowledge(&mut self.pending, &mut self.last_ack, s.seq, changed) {
            return;
        }
        if changed && self.ready {
            self.spawn_rotation = [0.0, -0.1];
        }
        self.items = std::mem::take(&mut s.items);
        self.publish_snapshot(s);
    }

    fn publish_snapshot(&mut self, s: Snapshot3d) {
        self.survival = s.survival;
        self.body = s.body;
        self.authoritative_body = s.body;
        self.flying = s.flying;
        self.actors = s.actors;
        self.hp = s.hp;
        self.inventory = s.inventory;
        self.log = s.log;
        self.container = s.container.map(|c| *c);
        self.container_error = s.container_error;
        self.ready =
            self.player_id != 0 && (self.ready || self.terrain.nearby_known(s.body.position));
        self.replay_inputs();
    }

    pub fn phase(&self) -> WorldPhase {
        match (self.ready, self.player_id, self.dead()) {
            (false, 0, _) => WorldPhase::AwaitWelcome,
            (false, _, _) => WorldPhase::Loading,
            (true, _, true) => WorldPhase::AwaitSuccessor,
            (true, _, false) => WorldPhase::Playing,
        }
    }

    pub fn dead(&self) -> bool {
        self.survival
            .as_ref()
            .is_some_and(|v| v.life.died_at.is_some())
    }

    pub fn item_label<'a>(&'a self, id: &'a str) -> &'a str {
        self.item_registry
            .as_ref()
            .map_or(id, |r| r.display_name(id))
    }

    fn mobility(&self) -> Mobility {
        self.survival
            .as_deref()
            .map(|s| Mobility::from_wounds(&s.needs.wounds))
            .unwrap_or_default()
    }

    fn replay_inputs(&mut self) {
        if self.online.is_some() {
            self.replay_online();
            return;
        }
        /* The replay loop takes the authoritative body as its initial state.
         * Origin Rust: self.body = self.authoritative_body;
         */
        let mobility = self.mobility();
        let obstacles: Vec<_> = self
            .actors
            .iter()
            .filter(|a| a.id != self.player_id)
            .map(|a| a.position)
            .collect();
        /* The verified traversal owns ordering. The world supplies collision queries and physics.
         * Origin Rust: for &(_, input) in &self.pending {
         *     if self.terrain.nearby_known(self.body.position) {
         *         step_player_in_grid(
         *             &mut self.body,
         *             input,
         *             self.flying,
         *             &self.terrain,
         *             &obstacles,
         *         );
         *     }
         * }
         */
        self.body = inputs::replay(
            &self.pending,
            self.authoritative_body,
            |body| self.terrain.nearby_known(body.position),
            |mut body, input| {
                step_player_with_mobility(
                    &mut body,
                    input,
                    self.flying,
                    &self.terrain,
                    &obstacles,
                    mobility,
                );
                body
            },
        );
    }
    pub fn input(
        &mut self,
        input: PlayerInput,
        send: impl FnOnce(ClientMessage) -> Result<(), String>,
    ) -> Result<(), String> {
        /* Keep prediction after the verified send and commit.
         * Origin Rust: if self.phase() != WorldPhase::Playing {
         *     return Err("Waiting for world data".into());
         * }
         * if self.pending.len() >= MAX_PENDING_INPUTS {
         *     return Err("Waiting for server input acknowledgement".into());
         * }
         * if !input.valid() || self.next_seq == u32::MAX {
         *     return Err("Input queue unavailable".into());
         * }
         * let seq = self.next_seq;
         * send(ClientMessage::Input3d { seq, input })?;
         * self.next_seq += 1;
         * self.pending.push_back((seq, input));
         */
        let playing = self.phase() == WorldPhase::Playing
            && self
                .online
                .as_deref()
                .is_none_or(online::Online::allows_input);
        let generation = self.survival.as_ref().map_or(0, |s| s.life.generation);
        inputs::submit(
            &mut self.pending,
            &mut self.next_seq,
            playing,
            input.valid(),
            input,
            |seq, input| {
                send(ClientMessage::Input3d {
                    generation,
                    seq,
                    input,
                })
            },
        )
        .map_err(|reason| match reason {
            inputs::Reject::Waiting => String::from("Waiting for world data"),
            inputs::Reject::Full => String::from("Waiting for server input acknowledgement"),
            inputs::Reject::Unavailable => String::from("Input queue unavailable"),
            inputs::Reject::Transport(error) => error,
        })?;
        if self.online.is_some() {
            self.predict_online(input);
            return Ok(());
        }
        let mobility = self.mobility();
        let obstacles: Vec<_> = self
            .actors
            .iter()
            .filter(|a| a.id != self.player_id)
            .map(|a| a.position)
            .collect();
        if self.terrain.nearby_known(self.body.position) {
            step_player_with_mobility(
                &mut self.body,
                input,
                self.flying,
                &self.terrain,
                &obstacles,
                mobility,
            );
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn render_only_tiles_never_make_unknown_gameplay_space_traversable() {
        use exa_protocol::*;
        let mut model = super::Client3d::default();
        model.apply(ServerMessage::DistantView {
            epoch: 1,
            center: [-1, 0],
        });
        model.apply(ServerMessage::DistantTile {
            epoch: 1,
            key: DistantTileKey {
                origin: [-16, 0],
                stride: 1,
            },
            revision: 1,
            blocks: vec![AIR; 32768],
        });
        assert_eq!(model.distant.tiles.len(), 1);
        assert!(model.terrain.blocks.is_empty());
        assert!(model.terrain.solid([-1, 20, 1]));
        model.apply(ServerMessage::Welcome3d {
            player_id: 1,
            seed: 0,
            rotation: [0.0; 2],
        });
        assert!(model.distant.tiles.is_empty());
        assert_eq!(model.distant.epoch, 0);
    }

    #[test]
    fn fine_previews_cannot_requeue_a_fully_known_near_column() {
        let mut model = Client3d::default();
        let key = DistantTileKey {
            origin: [-16, -16],
            stride: 1,
        };
        model.apply(ServerMessage::DistantView {
            epoch: 1,
            center: [0, 0],
        });
        let neighbors = [
            [-16, -16],
            [-32, -16],
            [0, -16],
            [-16, -32],
            [-16, 0],
            [0, 0],
        ];
        for [x, z] in neighbors.into_iter().chain([[16, -16]]) {
            for y in (0..WORLD_HEIGHT).step_by(16) {
                model.apply(ServerMessage::Chunk3d {
                    origin: [x, y, z],
                    blocks: vec![AIR; 4096],
                });
            }
        }
        model.dirty_chunks.clear();
        let coarse = DistantTileKey {
            origin: [-32, -32],
            stride: 2,
        };
        model.apply(ServerMessage::DistantTile {
            epoch: 1,
            key: coarse,
            revision: 1,
            blocks: vec![STONE; distant_tile_block_count(coarse).unwrap()],
        });
        assert!(model.distant.dirty.contains(&coarse));
        assert!(model.dirty_chunks.is_empty());
        model.apply(ServerMessage::DistantTile {
            epoch: 1,
            key,
            revision: 1,
            blocks: vec![STONE; 32768],
        });
        assert!(model.dirty_chunks.is_empty());
        // A missing section can contribute to the halo above/below as well.
        let missing = [-16, 32, -16];
        model.terrain.blocks.remove(&missing);
        model.apply(ServerMessage::DistantTile {
            epoch: 1,
            key,
            revision: 2,
            blocks: vec![DIRT; 32768],
        });
        assert_eq!(
            model.dirty_chunks,
            neighbors
                .into_iter()
                .flat_map(|[x, z]| [16, 32, 48].map(|y| [x, y, z]))
                .filter(|&origin| origin != missing)
                .collect()
        );
    }

    #[test]
    fn fine_tile_membership_changes_invalidate_near_ao_even_when_raw_is_cached() {
        use exa_protocol::*;
        let mut model = super::Client3d::default();
        let tile = DistantTileKey {
            origin: [0, 0],
            stride: 1,
        };
        let near = [16, 0, 0];
        model.apply(ServerMessage::Chunk3d {
            origin: near,
            blocks: vec![AIR; 4096],
        });
        model.apply(ServerMessage::DistantView {
            epoch: 1,
            center: [0, 0],
        });
        model.apply(ServerMessage::DistantTile {
            epoch: 1,
            key: tile,
            revision: 1,
            blocks: vec![STONE; 32768],
        });
        assert_eq!(model.distant.fine_block([15, 1, 1]), STONE);
        let mesh_revision = model.distant.tiles[&tile].mesh_revision;
        model.distant.dirty.clear();
        model.dirty_chunks.clear();
        for (epoch, center) in [(0, [10, 0]), (1, [10, 0]), (2, [2048, 0]), (2, [0, 0])] {
            model.apply(ServerMessage::DistantView { epoch, center });
            assert!(model.dirty_chunks.is_empty());
            assert!(model.distant.dirty.is_empty());
            assert_eq!(model.distant.fine_block([15, 1, 1]), STONE);
        }
        assert_eq!(model.distant.epoch, 2);
        model.apply(ServerMessage::DistantView {
            epoch: 3,
            center: [10, 0],
        });
        assert!(model.distant.tiles.contains_key(&tile));
        assert!(model.distant.dirty.is_empty());
        assert_eq!(model.distant.fine_block([15, 1, 1]), 255);
        assert_eq!(model.dirty_chunks, BTreeSet::from([near]));
        model.dirty_chunks.clear();
        model.apply(ServerMessage::DistantView {
            epoch: 2,
            center: [0, 0],
        });
        assert_eq!(model.distant.epoch, 3);
        assert!(model.dirty_chunks.is_empty());
        assert!(model.distant.dirty.is_empty());
        model.apply(ServerMessage::DistantView {
            epoch: 4,
            center: [0, 0],
        });
        assert_eq!(model.distant.tiles[&tile].mesh_revision, mesh_revision);
        assert_eq!(model.distant.dirty, BTreeSet::from([tile]));
        assert_eq!(model.distant.fine_block([15, 1, 1]), STONE);
        assert_eq!(model.dirty_chunks, BTreeSet::from([near]));
        assert_eq!(model.terrain.get([16, 1, 1]), AIR);
        assert!(model.terrain.solid([15, 1, 1]));
    }
    use super::*;
    #[test]
    fn process_updates_keep_prediction_but_geometry_changes_replay() {
        let mut m = model();
        m.authoritative_body = m.body;
        let mut device = EquipmentSnapshot {
            id: 8,
            revision: 0,
            kind: EquipmentKind::Tank,
            origin: [15, 1, 15],
            axis: 0,
            contents: vec![],
            internal_energy_j: 0.0,
            enabled: false,
            unit_enabled: false,
            utility: None,
            opening: 1.0,
            pump_reversed: false,
            thermal: None,
            pipe_ends: None,
            tank_size: None,
            column_design: None,
            reading: None,
        };
        m.apply(ServerMessage::EquipmentState {
            revision: 1,
            devices: vec![device.clone()],
        });
        m.body.position[0] += 0.25;
        let predicted = m.body;
        device.contents.push(MaterialAmount {
            material: "icheme:water".into(),
            moles: 100.0,
        });
        device.internal_energy_j = 1000.0;
        m.apply(ServerMessage::EquipmentState {
            revision: 2,
            devices: vec![device.clone()],
        });
        assert_eq!(m.body, predicted);
        assert_eq!(m.terrain.equipment[&8].contents, device.contents);
        device.origin[0] += 1;
        m.apply(ServerMessage::EquipmentState {
            revision: 3,
            devices: vec![device.clone()],
        });
        assert_eq!(m.body, m.authoritative_body);
        m.body.position[0] += 0.25;
        let geometry_revision = m.equipment_geometry_revision;
        device.tank_size = Some(TankSize {
            diameter: 4,
            height: 8,
        });
        m.apply(ServerMessage::EquipmentState {
            revision: 4,
            devices: vec![device],
        });
        assert_eq!(m.equipment_geometry_revision, geometry_revision + 1);
        assert_eq!(m.body, m.authoritative_body);
    }
    #[test]
    fn equipment_visibility_same_revision_unload_and_invalid_state() {
        let mut m = model();
        m.authoritative_body = m.body;
        let tank = EquipmentSnapshot {
            id: 7,
            revision: 0,
            kind: EquipmentKind::Tank,
            origin: [15, 1, 15],
            axis: 0,
            contents: vec![],
            internal_energy_j: 0.0,
            enabled: false,
            unit_enabled: false,
            utility: None,
            opening: 1.0,
            pump_reversed: false,
            thermal: None,
            pipe_ends: None,
            tank_size: None,
            column_design: None,
            reading: None,
        };
        m.apply(ServerMessage::EquipmentState {
            revision: 2,
            devices: vec![tank.clone()],
        });
        assert_eq!(m.terrain.equipment.len(), 1);
        // A spanning tank remains while one of its columns is still visible.
        let revisions = (m.equipment_revision, m.equipment_geometry_revision);
        m.apply(ServerMessage::UnloadColumn { column: [0, 0] });
        assert_eq!(m.terrain.equipment.len(), 1);
        assert_eq!(
            (m.equipment_revision, m.equipment_geometry_revision),
            revisions
        );
        m.apply(ServerMessage::EquipmentState {
            revision: 2,
            devices: vec![],
        });
        assert!(m.terrain.equipment.is_empty());
        m.apply(ServerMessage::EquipmentState {
            revision: 1,
            devices: vec![tank.clone()],
        });
        assert!(m.terrain.equipment.is_empty());
        m.apply(ServerMessage::EquipmentState {
            revision: 3,
            devices: vec![tank.clone(), tank.clone()],
        });
        assert!(m.terrain.equipment.is_empty());
        m.apply(ServerMessage::EquipmentState {
            revision: 3,
            devices: vec![tank],
        });
        let (records, geometry) = (m.equipment_revision, m.equipment_geometry_revision);
        for column in [[1, 0], [0, 1]] {
            m.apply(ServerMessage::UnloadColumn { column });
            assert_eq!(
                (m.equipment_revision, m.equipment_geometry_revision),
                (records, geometry)
            );
        }
        m.apply(ServerMessage::UnloadColumn { column: [1, 1] });
        assert!(m.terrain.equipment.is_empty());
        assert_eq!(
            (m.equipment_revision, m.equipment_geometry_revision),
            (records + 1, geometry + 1)
        );
        m.apply(ServerMessage::Welcome3d {
            player_id: 2,
            seed: 0,
            rotation: [0.0; 2],
        });
        assert_eq!(m.equipment_revision, 0);
        assert!(m.terrain.equipment.is_empty());
    }
    fn model() -> Client3d {
        let mut m = Client3d {
            ready: true,
            terrain: Grid::empty(),
            player_id: 1,
            ..Default::default()
        };
        for x in 0..64 {
            for z in 0..64 {
                m.terrain.set([x, 0, z], STONE);
            }
        }
        m.body = Body {
            position: [10.5, 1.0, 10.5],
            grounded: true,
            ..Default::default()
        };
        m
    }
    #[test]
    fn input_rejections_preserve_prediction_and_error_precedence_at_exhaustion() {
        let mut m = model();
        m.body.position = [24.5, 1., 24.5];
        let original = m.body;
        let bad = PlayerInput {
            yaw: f32::NAN,
            ..Default::default()
        };
        let input = PlayerInput {
            forward: 1.,
            jump: true,
            ..Default::default()
        };
        let forbidden = |_| panic!("rejected input reached the transport");
        m.ready = false;
        assert_eq!(
            m.input(bad, forbidden).unwrap_err(),
            "Waiting for world data"
        );
        m.ready = true;
        assert_eq!(
            m.input(bad, forbidden).unwrap_err(),
            "Input queue unavailable"
        );
        assert_eq!(m.next_seq, 1);
        m.next_seq = u32::MAX - 1;
        m.last_ack = m.next_seq - 1;
        assert_eq!(m.input(input, |msg| {
            assert!(matches!(msg, ClientMessage::Input3d {generation: 0, seq, input: p} if seq == u32::MAX - 1 && p == input));
            Err("transport closed".into())
        }).unwrap_err(), "transport closed");
        assert_eq!(m.body, original);
        assert_eq!(m.next_seq, u32::MAX - 1);
        assert!(m.pending.is_empty());
        m.input(input, |_| Ok(())).unwrap();
        let predicted = m.body;
        assert_ne!(original, predicted);
        assert_eq!(
            m.input(input, forbidden).unwrap_err(),
            "Input queue unavailable"
        );
        assert_eq!(m.next_seq, u32::MAX);
        assert_eq!(m.pending, [(u32::MAX - 1, input)]);
        assert_eq!(m.body, predicted);
    }

    #[test]
    fn prediction_and_replay_stop_at_shelf_front_inside_the_cell() {
        let mut m = model();
        let start = Body {
            position: [24.5, 1., 24.5],
            grounded: true,
            ..Default::default()
        };
        m.body = start;
        let shelf = exa_protocol::FurnitureKind::Shelf.block(exa_protocol::FurnitureFacing::PosZ);
        m.terrain.set([24, 1, 23], shelf);
        let input = PlayerInput {
            forward: 1.,
            ..Default::default()
        };
        for _ in 0..10 {
            m.input(input, |_| Ok(())).unwrap();
        }
        let predicted = m.body;
        assert!(
            (23.78..23.81).contains(&predicted.position[2]),
            "{predicted:?}"
        );
        m.apply_legacy_snapshot(Snapshot3d {
            survival: None,
            seq: 0,
            body: start,
            flying: false,
            actors: vec![],
            items: vec![],
            hp: 100,
            inventory: PlayerInventory::default(),
            log: vec![],
            container: None,
            container_error: String::new(),
        });
        assert_eq!(m.pending.len(), 10);
        assert_eq!(m.body, predicted);
        assert!(!exa_simulation::overlaps_grid(m.body.position, &m.terrain));
    }

    #[test]
    fn snapshot_replays_exact_suffix_and_preserves_existing_future_ack_behavior() {
        let mut m = model();
        let a = PlayerInput {
            forward: 1.,
            attack: true,
            ..Default::default()
        };
        let b = PlayerInput {
            strafe: -0.75,
            jump: true,
            pickup: true,
            ..Default::default()
        };
        let c = PlayerInput {
            yaw: 1.2,
            forward: -1.,
            sprint: true,
            ..Default::default()
        };
        for (i, p) in [a, b, c].into_iter().enumerate() {
            m.input(p, |msg| {
                assert!(matches!(msg, ClientMessage::Input3d {generation: 0, seq, input} if input == p && seq == i as u32 + 1));
                Ok(())
            }).unwrap();
        }
        let mut s = Snapshot3d {
            survival: None,
            seq: 1,
            body: Body {
                position: [24.5, 5., 24.5],
                ..Default::default()
            },
            flying: true,
            actors: vec![],
            items: vec![],
            hp: 95,
            inventory: PlayerInventory::default(),
            log: vec![],
            container: None,
            container_error: String::new(),
        };
        for x in [24.5, 26.5] {
            s.body.position[0] = x;
            s.hp -= 1;
            let mut expected = s.body;
            for input in [b, c] {
                exa_simulation::step_player_in_grid(&mut expected, input, true, &m.terrain, &[]);
            }
            assert_ne!(expected, s.body);
            m.apply_legacy_snapshot(s.clone());
            assert_eq!(m.hp, s.hp);
            assert_eq!(m.authoritative_body, s.body);
            assert_eq!(m.body, expected);
            assert_eq!(m.pending, [(2, b), (3, c)]);
        }
        let predicted = m.body;
        m.spawn_rotation = [1., 0.5];
        m.apply_legacy_snapshot(Snapshot3d {
            seq: 0,
            body: Body::default(),
            flying: false,
            hp: 0,
            survival: Some(Box::new(SurvivalSnapshot {
                utility: None,
                craft: None,
                life: CharacterLife::default(),
                death_cause: None,
                needs: NeedsView::default(),
                remains: vec![],
            })),
            ..s.clone()
        });
        assert!(m.survival.is_none() && m.flying);
        assert_eq!(m.spawn_rotation, [1., 0.5]);
        assert_eq!(m.hp, s.hp);
        assert_eq!(m.authoritative_body, s.body);
        assert_eq!(m.body, predicted);
        assert_eq!(m.pending, [(2, b), (3, c)]);
        assert_eq!((m.last_ack, m.next_seq), (1, 4));

        // This cannot originate from a correct peer. The client historically accepts it.
        s.seq = 10;
        m.apply_legacy_snapshot(s.clone());
        assert_eq!(m.body, s.body);
        assert!(m.pending.is_empty());
        m.input(a, |_| Ok(())).unwrap();
        assert_eq!((m.last_ack, m.next_seq), (10, 5));
        assert_eq!(m.pending, [(4, a)]);
        m.apply_legacy_snapshot(s);
        assert!(m.pending.is_empty());
    }

    #[test]
    fn unacknowledged_inputs_stop_at_server_capacity_and_resume_after_execution() {
        let mut m = model();
        let input = PlayerInput {
            forward: 1.0,
            ..Default::default()
        };
        let mut first_body = m.body;
        for seq in 1..=16 {
            m.input(input, |message| {
                assert!(matches!(message, ClientMessage::Input3d { seq: sent, .. } if sent == seq));
                Ok(())
            })
            .unwrap();
            if seq == 1 {
                first_body = m.body;
            }
        }
        let predicted = m.body;
        assert_eq!(
            m.input(
                PlayerInput {
                    pitch: f32::INFINITY,
                    ..input
                },
                |_| panic!("full window sent")
            )
            .unwrap_err(),
            "Waiting for server input acknowledgement"
        );
        for _ in 0..64 {
            assert!(m
                .input(input, |_| panic!("full window must not send"))
                .is_err());
            assert_eq!(m.body, predicted);
            assert_eq!(m.pending.len(), 16);
            assert_eq!(m.next_seq, 17);
        }
        let ack = Snapshot3d {
            survival: None,
            seq: 1,
            body: first_body,
            flying: false,
            actors: vec![],
            items: vec![],
            hp: 100,
            inventory: PlayerInventory::default(),
            log: vec![],
            container: None,
            container_error: String::new(),
        };
        m.apply_legacy_snapshot(ack.clone());
        assert_eq!(m.body, predicted);
        assert_eq!(m.pending.len(), 15);
        assert!(m.input(input, |_| Err("transport full".into())).is_err());
        assert_eq!(m.body, predicted);
        assert_eq!(m.next_seq, 17);
        m.input(input, |message| {
            assert!(matches!(message, ClientMessage::Input3d { seq: 17, .. }));
            Ok(())
        })
        .unwrap();
        // Repeated/stale snapshots cannot grant additional send capacity.
        m.apply_legacy_snapshot(ack.clone());
        m.apply_legacy_snapshot(Snapshot3d { seq: 0, ..ack });
        assert!(m
            .input(input, |_| panic!("duplicate ack released capacity"))
            .is_err());
        assert_eq!(m.pending.len(), 16);
    }

    #[test]
    fn life_transition_discards_pending_actions_without_reusing_input_sequence() {
        let mut m = model();
        let alive = CharacterLife::default();
        let dead = CharacterLife {
            died_at: Some(WorldClock::default()),
            ..alive
        };
        let next = CharacterLife {
            generation: 2,
            ..alive
        };
        let snapshot = |life: CharacterLife| Snapshot3d {
            survival: Some(Box::new(SurvivalSnapshot {
                utility: None,
                craft: None,
                death_cause: None,
                needs: NeedsView::default(),
                life,
                remains: vec![],
            })),
            seq: 0,
            body: Body {
                position: [25., 15., 25.],
                ..Default::default()
            },
            flying: false,
            actors: vec![],
            items: vec![],
            hp: if life.died_at.is_some() { 0 } else { 100 },
            inventory: PlayerInventory::default(),
            log: vec![],
            container: None,
            container_error: String::new(),
        };
        m.apply_legacy_snapshot(snapshot(alive));
        assert_eq!(m.phase(), WorldPhase::Playing);
        let input = PlayerInput {
            forward: 1.,
            pickup: true,
            ..Default::default()
        };
        m.input(input, |_| Ok(())).unwrap();
        let mut changed = snapshot(alive);
        let n = &mut changed.survival.as_mut().unwrap().needs;
        n.food = 5000;
        n.wounds[BodyPart::LeftLeg as usize].damage = 100;
        m.apply_legacy_snapshot(changed);
        assert_eq!(m.pending.len(), 1);
        assert!((m.body.velocity[2] + exa_simulation::SPEED * 0.70).abs() < 1e-6);
        m.apply_legacy_snapshot(snapshot(alive));
        assert_eq!(m.pending.len(), 1);
        assert_eq!(m.body.velocity[2], -exa_simulation::SPEED);
        m.apply_legacy_snapshot(snapshot(dead));
        assert_eq!(m.phase(), WorldPhase::AwaitSuccessor);
        assert!(m.pending.is_empty());
        assert_eq!(m.body.position, [25., 15., 25.]);
        assert!(m.input(input, |_| panic!("dead input sent")).is_err());
        m.apply_legacy_snapshot(snapshot(next));
        assert_eq!(m.phase(), WorldPhase::Playing);
        m.input(input, |msg| {
            assert!(matches!(
                msg,
                ClientMessage::Input3d {
                    generation: 2,
                    seq: 2,
                    ..
                }
            ));
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn authority_switches_flight_before_replay_and_unknown_teleport_waits_for_chunks() {
        let mut m = model();
        let input = PlayerInput {
            jump: true,
            sprint: true,
            ..Default::default()
        };
        m.input(input, |_| Ok(())).unwrap();
        let mut s = Snapshot3d {
            survival: None,
            seq: 0,
            body: Body {
                position: [24.0, 15.0, 24.0],
                ..Default::default()
            },
            flying: true,
            actors: vec![],
            items: vec![],
            hp: 100,
            inventory: PlayerInventory::default(),
            log: vec![],
            container: None,
            container_error: String::new(),
        };
        let mut expected = s.body;
        exa_simulation::step_player_in_grid(&mut expected, input, true, &m.terrain, &[]);
        m.apply_legacy_snapshot(s.clone());
        assert!(m.flying);
        assert_eq!(m.body, expected);
        assert_eq!(m.pending.len(), 1);
        s.body.position = [-500.0, 20.0, 500.0];
        m.apply_legacy_snapshot(s.clone());
        assert_eq!(
            m.body, s.body,
            "unknown destination must not resolve a body inside unknown solid cells"
        );
        m.input(input, |_| Ok(())).unwrap();
        assert_eq!(m.body, s.body);
        let c = column_at(s.body.position);
        for z in -1..=1 {
            for x in -1..=1 {
                for y in (0..WORLD_HEIGHT).step_by(16) {
                    m.apply(ServerMessage::Chunk3d {
                        origin: [(c[0] + x) * 16, y, (c[1] + z) * 16],
                        blocks: vec![AIR; 4096],
                    });
                }
            }
        }
        s.seq = 1;
        m.apply_legacy_snapshot(s.clone());
        assert!(m.body.position[1] > s.body.position[1]);
        assert_eq!(m.pending.len(), 1);
        s.seq = 2;
        s.flying = false;
        m.apply_legacy_snapshot(s);
        assert!(!m.flying);
        assert!(m.pending.is_empty());
    }

    #[test]
    fn failed_queue_does_not_predict_and_ack_replays_remaining_input() {
        let mut m = model();
        let old = m.body;
        let input = PlayerInput {
            forward: 1.0,
            ..Default::default()
        };
        assert!(m.input(input, |_| Err("full".into())).is_err());
        assert_eq!(m.body, old);
        assert!(m.pending.is_empty());
        m.input(input, |_| Ok(())).unwrap();
        let authoritative = m.body;
        m.input(input, |_| Ok(())).unwrap();
        let predicted = m.body;
        m.apply_legacy_snapshot(Snapshot3d {
            survival: None,
            flying: false,
            seq: 1,
            body: authoritative,
            actors: vec![],
            items: vec![],
            hp: 100,
            inventory: PlayerInventory::default(),
            log: vec![],
            container: None,
            container_error: String::new(),
        });
        assert_eq!(m.body, predicted);
        assert_eq!(m.pending.len(), 1);
    }
    #[test]
    fn unknown_space_blocks_prediction_and_bad_chunks_do_not_unlock_it() {
        let mut m = Client3d::default();
        let revision = m.revision;
        m.apply(ServerMessage::Chunk3d {
            origin: [-15, 0, 0],
            blocks: vec![AIR; 4096],
        });
        assert_eq!(m.revision, revision);
        assert!(m.terrain.solid([10, 10, 10]));
        assert!(!m.ready);
    }

    #[test]
    fn unload_removes_collision_data_and_meshes_and_new_session_discards_cache() {
        let mut m = model();
        m.apply(ServerMessage::Chunk3d {
            origin: [-16, 0, 0],
            blocks: vec![AIR; 4096],
        });
        assert!(!m.terrain.solid([-1, 1, 1]));
        m.dirty_chunks.clear();
        m.apply(ServerMessage::UnloadColumn { column: [-1, 0] });
        assert!(m.terrain.solid([-1, 1, 1]));
        assert!(m.dirty_chunks.contains(&[-16, 0, 0]));
        assert!(m.dirty_chunks.contains(&[0, 0, 0]));
        m.apply(ServerMessage::Welcome3d {
            player_id: 7,
            seed: 1,
            rotation: [0.0, 0.0],
        });
        assert!(m.terrain.blocks.is_empty());
        assert!(!m.ready);
    }

    #[test]
    fn changed_chunk_updates_collision_and_invalidates_only_the_ao_halo() {
        let mut m = model();
        m.terrain.set([15, 2, 8], STONE);
        let mut updated = m.terrain.clone();
        updated.set([15, 2, 8], AIR);
        m.apply(ServerMessage::Chunk3d {
            origin: [0, 0, 0],
            blocks: updated.chunk([0, 0, 0]),
        });
        assert!(!m.terrain.solid([15, 2, 8]));
        assert_eq!(m.dirty_chunks.len(), 18);
        assert!(m.dirty_chunks.contains(&[-16, 16, -16]));
        assert!(m.dirty_chunks.contains(&[16, 0, 16]));
        assert!(!m.dirty_chunks.contains(&[48, 0, 48]));
    }
}
