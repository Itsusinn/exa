use super::*;
use crate::player_data::{self, PlayerArchive, PlayerData, DATA_VERSION};

#[derive(Debug)]
pub(crate) enum ProfileRejection {
    InvalidUuid,
    InvalidName,
    AlreadyOnline,
}

impl std::fmt::Display for ProfileRejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidUuid => "Invalid player UUID",
            Self::InvalidName => "Invalid player name",
            Self::AlreadyOnline => "Player UUID already online",
        })
    }
}

impl std::error::Error for ProfileRejection {}

pub(super) fn validate_saved_id(id: &str) -> Result<()> {
    anyhow::ensure!(ItemRegistry::valid_saved_id(id), "invalid saved item ID");
    Ok(())
}

impl Player {
    pub(super) fn saved_data(&self, uuid: [u8; 16]) -> Result<PlayerData> {
        PlayerData::capture(
            uuid,
            self.profile.name.clone(),
            self.character.body,
            self.character.hp,
            [self.character.yaw, self.character.pitch],
            &self.character.inventory,
        )
    }
}

impl VoxelWorld {
    pub(super) fn restore_item_ids(&mut self) -> Result<()> {
        let registry = self.registry;
        let mut instances = crate::items::InstanceCheck::default();
        if self.mode == GameMode::Survival {
            self.survival
                .validate(self.saved_players.values(), self.clock, &mut instances)?;
        }
        let mut restore = |key: &mut String, quantity: u32| -> Result<Option<ItemInstance>> {
            let (id, instance) = crate::items::split_key(key)?;
            validate_saved_id(id)?;
            instances.check(id, quantity, instance)?;
            if instance.is_some() {
                *key = id.to_owned();
            }
            Ok(instance)
        };
        for player in self.saved_players.values_mut() {
            for item in &mut player.inventory {
                let instance = restore(&mut item.id, item.count)?;
                anyhow::ensure!(
                    item.count <= registry.stack_limit(&item.id),
                    "oversized player stack"
                );
                if instance.is_some() {
                    item.id = crate::items::archive_key(&item.id, instance);
                }
            }
        }
        for chest in self.containers.values_mut() {
            for item in &mut chest.items {
                anyhow::ensure!(item.instance.is_none(), "unexpected inline instance");
                item.instance = restore(&mut item.item_id, item.quantity)?;
            }
        }
        self.ground.try_for_each_mut(|item| {
            anyhow::ensure!(item.instance.is_none(), "unexpected inline instance");
            item.instance = restore(&mut item.item_id, 1)?;
            Ok(())
        })?;
        self.restored_instances = instances;
        Ok(())
    }

    pub(super) fn captured_entities(&self) -> Result<Vec<crate::entity_data::EntityData>> {
        self.npcs
            .all()
            .iter()
            .map(|npc| {
                crate::entity_data::EntityData::capture(
                    npc.uuid,
                    &npc.actor,
                    npc.body,
                    npc.attack_tick,
                )
            })
            .collect()
    }

    #[cfg(test)]
    fn entity_checkpoint(&self, generation: &str) -> Result<crate::entity_data::EntityArchive> {
        crate::entity_data::EntityArchive::capture_columns(
            self.captured_entities()?,
            self.world_seed,
            generation.into(),
            self.tick,
            self.terrain.columns(),
        )
    }

    #[cfg(test)]
    pub(super) fn write_entity_checkpoint(&self, path: &Path, generation: &str) -> Result<()> {
        let archive = self.entity_checkpoint(generation)?;
        let folder = path.with_extension("entities");
        std::fs::create_dir_all(&folder)?;
        crate::entity_data::write_new(&folder.join(format!("{generation}.rkyv")), &archive)
    }

    pub(super) fn load_entity_checkpoint(&mut self, path: &Path, generation: &str) -> Result<()> {
        let archive = crate::entity_data::read(
            &path
                .with_extension("entities")
                .join(format!("{generation}.rkyv")),
        )?;
        anyhow::ensure!(
            archive.generation == generation
                && archive.seed == self.world_seed
                && archive.last_update == self.tick,
            "entity checkpoint identity mismatch"
        );
        anyhow::ensure!(
            archive
                .chunks
                .iter()
                .map(|c| c.position)
                .collect::<BTreeSet<_>>()
                == self.terrain.columns(),
            "entity/terrain column mismatch"
        );
        let mut npcs = npcs::Npcs::default();
        for entity in archive.chunks.into_iter().flat_map(|c| c.entities) {
            let (actor, body) = entity.restore(self.tick)?;
            npcs.spawn((Npc {
                uuid: entity.uuid,
                actor,
                body,
                attack_tick: entity.attack_tick,
            },));
        }
        self.npcs = npcs;
        Ok(())
    }

    // Rebuild only the facts that survive logout. The caller owns identity
    // checks, starter allocation, and publication of the new connection.
    pub(super) fn load_or_spawn_character(
        &self,
        id: u32,
        uuid: [u8; 16],
    ) -> Result<(player::Character, needs::Cooldowns)> {
        let restored = self
            .saved_players
            .get(&uuid)
            .map(|record| {
                Ok::<_, anyhow::Error>((record.restore()?, record.health, record.rotation))
            })
            .transpose()?;
        let saved_life = self.survival.lives.get(&uuid).copied();
        let life = saved_life.unwrap_or_default();
        let saved_needs = self.survival.bodies.get(&uuid).copied();
        anyhow::ensure!(
            self.mode != GameMode::Survival
                || (restored.is_some() == saved_needs.is_some()
                    && restored.is_some() == saved_life.is_some()),
            "survival profile mismatch"
        );
        anyhow::ensure!(life.generation > 0, "invalid character generation");
        let saved_position = restored.as_ref().and_then(|((body, _), health, _)| {
            (life.died_at.is_some()
                || (*health > 0.0 && self.position_available(body.position, id)))
            .then_some(body.position)
        });
        let position = saved_position
            .or_else(|| self.spawn_position(id))
            .context("no unoccupied spawn position")?;
        let mut character = if let Some(((body, inventory), health, [yaw, pitch])) = restored {
            let mut character = player::Character::spawn(life, inventory, position);
            character.yaw = yaw;
            character.pitch = pitch;
            if life.died_at.is_some() {
                character.hp = 0;
            } else if health > 0.0 {
                character.hp = health as i32;
            }
            if saved_position.is_some() {
                character.body = body;
            }
            character
        } else {
            player::Character::spawn(life, PlayerInventory::default(), position)
        };
        let mut cooldowns = needs::Cooldowns::default();
        if let Some(saved) = saved_needs {
            (character.needs, cooldowns) = saved.restore();
            character.recovery = *self
                .survival
                .recovery
                .as_ref()
                .and_then(|records| records.get(&uuid))
                .context("missing recovery record")?;
            character.thermal = *self
                .survival
                .thermal
                .as_ref()
                .and_then(|records| records.get(&uuid))
                .context("missing thermal record")?;
            character.injuries = *self
                .survival
                .injuries
                .as_ref()
                .and_then(|records| records.get(&uuid))
                .context("missing injury record")?;
            character.progression = self
                .survival
                .progression
                .as_ref()
                .and_then(|records| records.get(&uuid))
                .context("missing progression record")?
                .clone();
            character.death_cause = self
                .survival
                .deaths
                .as_ref()
                .and_then(|records| records.get(&uuid))
                .map(|d| d.1);
        }
        Ok((character, cooldowns))
    }

    fn position_available(&self, position: [f32; 3], exclude: u32) -> bool {
        valid_position(position)
            && !exa_simulation::overlaps_grid(position, &self.terrain)
            && self.actors_clear(position, exclude)
    }

    pub(super) fn actors_clear(&self, position: [f32; 3], exclude: u32) -> bool {
        const SPACING: f32 = 1.;
        let area = survivors::actor_bounds(position);
        let clear = |feet| {
            distance(feet, position) > SPACING && !area.overlaps(&survivors::actor_bounds(feet))
        };
        // nearby indexes X/Z only, including sleeping NPCs at any height.
        let range = SPACING.max(2. * exa_simulation::RADIUS);
        self.players.iter().all(|(&id, p)| {
            if id == exclude || p.life_phase() != LifePhase::Alive {
                return true;
            }
            if let Some(car) = self.frontier.fleet.driven_by(id) {
                // frontier_occupied includes the seat box. Apply spacing at
                // the seat, never at the driver's last pedestrian position.
                return distance(car.state.pose.driver_feet(), position) > SPACING;
            }
            clear(p.character.body.position)
        }) && self
            .npcs
            .nearby(position, range)
            .all(|(_, n)| n.actor.hp <= 0 || clear(n.body.position))
            && !self.frontier_occupied(position)
    }

    pub fn set_save_path(&mut self, path: std::path::PathBuf) {
        self.save_path = Some(path);
    }

    pub fn checkpoint(&self) -> Result<()> {
        if let Some(path) = &self.save_path {
            self.save(path)?;
        }
        Ok(())
    }

    pub(super) fn captured_players(&self) -> Result<PlayerArchive> {
        let mut records = self.saved_players.clone();
        for p in self.players.values() {
            if let Some(uuid) = p.profile.uuid {
                records.insert(uuid, p.saved_data(uuid)?);
            }
        }
        Ok(PlayerArchive {
            data_version: DATA_VERSION,
            players: records.into_values().collect(),
        })
    }

    pub(super) fn load_player_checkpoint(
        &mut self,
        path: &Path,
        generation: String,
        items: Vec<GroundItem3d>,
    ) -> Result<()> {
        let id =
            uuid::Uuid::parse_str(&generation).context("invalid player checkpoint reference")?;
        anyhow::ensure!(
            id.to_string() == generation,
            "noncanonical player checkpoint reference"
        );
        let archive = player_data::read(
            &path
                .with_extension("players")
                .join(format!("{generation}.rkyv")),
        )?;
        let mut ids = std::collections::HashSet::new();
        anyhow::ensure!(items.len() <= 100_000, "too many saved ground items");
        for item in &items {
            anyhow::ensure!(
                ids.insert(item.id)
                    && !item.item_id.is_empty()
                    && item.item_id.len() <= MAX_ITEM_KEY
                    && valid_position(item.position),
                "invalid saved ground item"
            );
        }
        self.saved_players = archive.players.into_iter().map(|p| (p.uuid, p)).collect();
        self.ground.replace_items(items);
        Ok(())
    }
}

/// The same exclusive world lock is used by standalone and embedded servers.
pub fn lock_world(path: &Path) -> Result<std::fs::File> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("bin.lock"))?;
    lock.try_lock().context("this world is already open")?;
    Ok(lock)
}

#[cfg(test)]
mod spawn_clearance;

#[cfg(test)]
mod tests {
    use super::*;

    fn directory() -> tempfile::TempDir {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/player-world-tests");
        std::fs::create_dir_all(&root).unwrap();
        tempfile::tempdir_in(root).unwrap()
    }

    #[test]
    fn signed_generated_columns_roundtrip_and_missing_column_is_not_regenerated() {
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        let mut w = VoxelWorld::fixture(17);
        terrain::ensure_column(&mut w.terrain, 17, [-3, 7]).unwrap();
        w.terrain.set([-40, 20, 115], PLANK);
        w.ground.items_for_test_mut().push(GroundItem3d {
            instance: None,
            id: 70,
            position: [-40.5, 21.0, 115.5],
            item_id: "exa:stone".into(),
        });
        w.save(&path).unwrap();
        let restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.terrain, w.terrain);
        assert_eq!(
            restored.ground.items_for_test().clone(),
            w.ground.items_for_test().clone()
        );
        assert!(!restored.terrain.has_column([-4, 7]));
        let bytes = std::fs::read(&path).unwrap();
        let saved: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        let archive_path = regions::region_path(&path, &saved.chunk_archive.unwrap(), [-1, 0]);
        let mut archive = crate::chunk_data::read(&archive_path).unwrap();
        archive.chunks.retain(|c| c.x_pos != -3 || c.z_pos != 7);
        std::fs::remove_file(&archive_path).unwrap();
        crate::chunk_data::write_new(&archive_path, &archive).unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    fn register(w: &mut VoxelWorld, id: u32, uuid: [u8; 16], name: &str) {
        let (tx, _rx) = mpsc::channel(64);
        w.register_profile(id, uuid, name.into(), tx).unwrap();
    }

    #[test]
    fn current_item_ids_are_validated_by_the_current_catalog() {
        assert!(validate_saved_id("exa:stone").is_ok());
        assert!(validate_saved_id("exa:vehicle/frame").is_ok());
        assert!(validate_saved_id("exa:missing/item").is_err());
        assert!(validate_saved_id("exa:craft/stone_knife").is_ok());
        assert!(validate_saved_id("Field supplies").is_err());
    }

    #[test]
    fn entities_restore_motion_health_identity_and_attack_cooldown() {
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        let mut w = VoxelWorld::fixture(12345);
        w.tick = 100;
        for handle in w.npcs.handles() {
            w.npcs.update(handle, |npc| {
                npc.actor.hp = 17;
                npc.actor.yaw = 1.25;
                npc.body.velocity = [0.5, -2.0, 0.25];
                npc.body.grounded = false;
                npc.attack_tick = 91;
            });
        }
        // A moved entity must be stored in its new chunk, not its spawn chunk.
        let moved = w.npcs.handles()[0];
        w.npcs
            .update(moved, |n| n.body.position = [49.5, 12.0, 17.5]);
        w.save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let save: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        let generation = save.entity_archive.unwrap();
        let mut restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.tick, 100);
        assert_eq!(
            restored.entity_checkpoint(&generation).unwrap(),
            w.entity_checkpoint(&generation).unwrap()
        );
        for npc in restored.npcs.all().iter() {
            assert_eq!(npc.actor.position, npc.body.position);
        }
        // Exercise combat after reload: cooldown must not restart or disappear.
        restored.npcs.clear();
        register(&mut restored, 1, [1; 16], "Player");
        restored.npcs.spawn((Npc {
            uuid: [5; 16],
            actor: Actor3d {
                id: 1 << 31,
                kind: 1,
                position: [28.5, 7.0, 31.2],
                yaw: 0.0,
                hp: 17,
                max_hp: 30,
            },
            body: Body {
                position: [28.5, 7.0, 31.2],
                grounded: true,
                ..Default::default()
            },
            attack_tick: 91,
        },));
        restored.save(&path).unwrap();
        let mut restored = VoxelWorld::load(&path).unwrap();
        let (tx, _rx) = mpsc::channel(64);
        restored
            .register_profile(1, [1; 16], "Player".into(), tx)
            .unwrap();
        restored.tick = 119;
        restored.tick();
        assert_eq!(restored.players[&1].character.hp, 100);
        restored.tick();
        assert_eq!(restored.players[&1].character.hp, 96);
        // Kill the restored zombie via normal melee and persist its absence.
        let attack = PlayerInput {
            attack: true,
            ..Default::default()
        };
        restored.action(1, attack);
        restored.tick += 12;
        restored.action(1, attack);
        assert!(restored.npcs.is_empty());
        restored.save(&path).unwrap();
        let empty = VoxelWorld::load(&path).unwrap();
        assert!(
            empty.npcs.is_empty(),
            "killed NPCs must not respawn on reload"
        );
        empty.save(&path).unwrap();
        assert!(VoxelWorld::load(&path).unwrap().npcs.is_empty());
    }

    #[test]
    fn missing_corrupt_or_mismatched_entities_never_regenerate_world() {
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        VoxelWorld::fixture(42).save(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        let mut save: Save = rmp_serde::from_slice(&original[8..]).unwrap();
        let generation = save.entity_archive.clone().unwrap();
        let archive_path = path
            .with_extension("entities")
            .join(format!("{generation}.rkyv"));
        let archive = crate::entity_data::read(&archive_path).unwrap();
        let bytes = std::fs::read(&archive_path).unwrap();
        std::fs::remove_file(&archive_path).unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        std::fs::write(&archive_path, &bytes[..bytes.len() - 1]).unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        for mismatch in 0..3 {
            let mut bad = archive.clone();
            match mismatch {
                0 => bad.generation = uuid::Uuid::new_v4().to_string(),
                1 => bad.seed += 1,
                _ => bad.last_update += 1,
            }
            std::fs::remove_file(&archive_path).unwrap();
            crate::entity_data::write_new(&archive_path, &bad).unwrap();
            assert!(VoxelWorld::load(&path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
        std::fs::write(&archive_path, bytes).unwrap();
        for reference in [None, Some(uuid::Uuid::new_v4().to_string())] {
            save.entity_archive = reference;
            let mut bad = b"DNG3D001".to_vec();
            bad.extend(rmp_serde::to_vec(&save).unwrap());
            std::fs::write(&path, &bad).unwrap();
            assert!(VoxelWorld::load(&path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bad);
        }
    }

    #[test]
    fn checkpoint_restores_uuid_slots_health_motion_and_camera_after_rename() {
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        let mut w = VoxelWorld::fixture(12345);
        w.npcs.clear();
        register(&mut w, 1, [1; 16], "Before");
        let p = w.players.get_mut(&1).unwrap();
        p.character.body.position = [28.5, 8.0, 32.5];
        p.character.body.velocity = [0.0, -2.0, 0.0];
        p.character.body.grounded = false;
        p.character.hp = 73;
        p.character.yaw = 1.25;
        p.character.pitch = -0.4;
        p.character.inventory.slots[35] = Some(InventoryEntry {
            instance: None,
            item_id: FIELD_SUPPLIES.into(),
            quantity: 64,
        });
        p.character.inventory.selected = 8;
        let expected = p.saved_data([1; 16]).unwrap();
        w.ground.items_for_test_mut().clear();
        w.unregister_player(1);
        register(&mut w, 2, [2; 16], "Other");
        w.save(&path).unwrap();
        let mut restored = VoxelWorld::load(&path).unwrap();
        assert!(
            restored.ground.items_for_test().is_empty(),
            "picked-up world items must not respawn"
        );
        register(&mut restored, 77, [1; 16], "After");
        let mut actual = restored.players[&77].saved_data([1; 16]).unwrap();
        assert_eq!(actual.name, "After");
        actual.name = "Before".into();
        assert_eq!(actual, expected);
        let (tx, _rx) = mpsc::channel(64);
        assert!(restored
            .register_profile(78, [1; 16], "Clone".into(), tx)
            .is_err());
        assert_eq!(restored.player_count(), 1);
        restored.save(&path).unwrap();
        assert_eq!(
            VoxelWorld::load(&path).unwrap().saved_players.len(),
            2,
            "offline players survive subsequent saves"
        );
    }

    #[test]
    fn interrupted_commit_never_mixes_chest_and_inventory_generations() {
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        let mut w = VoxelWorld::fixture(1);
        w.npcs.clear();
        register(&mut w, 1, [1; 16], "Player");
        w.players.get_mut(&1).unwrap().character.inventory.slots[0] = Some(InventoryEntry {
            instance: None,
            item_id: FIELD_SUPPLIES.into(),
            quantity: 5,
        });
        w.save(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        let generation = uuid::Uuid::new_v4().to_string();
        let entities_before = w.entity_checkpoint(&generation).unwrap();
        // Add an NPC only to the pending generation before a failed commit.
        w.npcs.spawn((Npc {
            uuid: [9; 16],
            actor: Actor3d {
                id: 1 << 31,
                kind: 1,
                position: [31.5, 7.0, 21.5],
                yaw: 0.0,
                hp: 20,
                max_hp: 30,
            },
            body: Body {
                position: [31.5, 7.0, 21.5],
                ..Default::default()
            },
            attack_tick: 0,
        },));
        let position = [26, 7, 30];
        w.players.get_mut(&1).unwrap().character.body.position = [26.5, 7.0, 32.0];
        w.container_command(1, ContainerCommand::Open { position });
        w.container_command(
            1,
            ContainerCommand::Transfer {
                position,
                revision: 0,
                inventory_revision: 0,
                slot: 0,
                target: None,
                quantity: 2,
                deposit: true,
            },
        );
        assert_eq!(w.containers[&position].items[0].quantity, 2);
        let old_block = w.terrain.get([1, 20, 3]);
        w.terrain.set([1, 20, 3], STONE);
        w.ground.items_for_test_mut().clear();
        std::fs::create_dir(path.with_extension("tmp")).unwrap();
        assert!(w.save(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let before = VoxelWorld::load(&path).unwrap();
        assert_eq!(
            before.entity_checkpoint(&generation).unwrap(),
            entities_before
        );
        assert_eq!(before.saved_players[&[1; 16]].inventory[0].count, 5);
        assert!(before.containers[&position].items.is_empty());
        assert_eq!(before.terrain.get([1, 20, 3]), old_block);
        assert!(!before.ground.items_for_test().is_empty());
        std::fs::remove_dir(path.with_extension("tmp")).unwrap();
        w.save(&path).unwrap();
        let after = VoxelWorld::load(&path).unwrap();
        assert_eq!(
            after.entity_checkpoint(&generation).unwrap(),
            w.entity_checkpoint(&generation).unwrap()
        );
        assert_eq!(after.saved_players[&[1; 16]].inventory[0].count, 3);
        assert_eq!(after.containers[&position].items[0].quantity, 2);
        assert_eq!(after.terrain.get([1, 20, 3]), STONE);
        assert!(after.ground.items_for_test().is_empty());
        let bytes = std::fs::read(&path).unwrap();
        let save: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        let archive = path
            .with_extension("players")
            .join(format!("{}.rkyv", save.player_archive.unwrap()));
        std::fs::write(&archive, b"broken").unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(std::fs::read(archive).unwrap(), b"broken");
    }
}
