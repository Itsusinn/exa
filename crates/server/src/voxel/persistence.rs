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

// Check the decoded ID, after migrating old display names and stripping instance keys.
// The craft namespace was illegal even for unknown IDs in v17–26.
pub(super) fn validate_saved_id(id: &str, version: u32) -> Result<()> {
    anyhow::ensure!(
        version >= 27 || !id.starts_with("exa:craft/"),
        "unexpected crafting item in legacy world"
    );
    anyhow::ensure!(
        version >= 28 || !id.starts_with("exa:utility/"),
        "unexpected utility item in legacy world"
    );
    anyhow::ensure!(
        version >= 29 || !id.starts_with("exa:vehicle/"),
        "unexpected vehicle item in legacy world"
    );
    anyhow::ensure!(ItemRegistry::valid_saved_id(id), "invalid saved item ID");
    Ok(())
}

impl Player {
    pub(super) fn saved_data(&self, uuid: [u8; 16]) -> Result<PlayerData> {
        PlayerData::capture(
            uuid,
            self.name.clone(),
            self.body,
            self.hp,
            [self.yaw, self.pitch],
            &self.inventory,
        )
    }
}

impl VoxelWorld {
    /// Older manifests used display names in all three locations, including
    /// offline characters. Convert before backup, without touching the on-disk regions.
    pub(super) fn restore_item_ids(&mut self, version: u32) -> Result<()> {
        let registry = self.registry;
        let mut instances = crate::items::InstanceCheck::default();
        if self.mode == GameMode::Survival {
            self.survival.validate(
                self.saved_players.values(),
                self.clock,
                &mut instances,
                version,
            )?;
        }
        let mut restore = |key: &mut String, quantity: u32| -> Result<Option<ItemInstance>> {
            if version < 17 {
                anyhow::ensure!(
                    !key.is_empty() && key.len() <= 128,
                    "invalid legacy item name"
                );
                *key = registry.migrate_name(key);
            }
            if (17..23).contains(&version) && key == BANDAGE {
                *key = format!("{LEGACY_PREFIX}{BANDAGE}");
            }
            if (17..20).contains(&version) && registry.get(key).is_some_and(|d| d.effect.is_some())
            {
                *key = format!("{LEGACY_PREFIX}{key}");
            }
            if version == 17 && key == CROWBAR {
                // Only this v18 tool was a legal unknown v17 ID.
                *key = format!("{LEGACY_PREFIX}{key}");
            }
            let (id, instance) = crate::items::split_key(key)?;
            anyhow::ensure!(
                version >= 18 || instance.is_none(),
                "unexpected legacy instance"
            );
            validate_saved_id(id, version)?;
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
        // v1/v2 have no saved ground items. Their newly spawned supplies already use IDs.
        if version >= 3 {
            for item in &mut self.items {
                anyhow::ensure!(item.instance.is_none(), "unexpected inline instance");
                item.instance = restore(&mut item.item_id, 1)?;
            }
        }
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
            !self.players.values().any(|p| p.uuid == Some(uuid)),
            ProfileRejection::AlreadyOnline
        );
        anyhow::ensure!(
            self.saved_players.contains_key(&uuid)
                || self.saved_players.len() + self.players.len() < 10_000,
            "player storage capacity reached"
        );
        let restored = self
            .saved_players
            .get(&uuid)
            .map(|record| {
                Ok::<_, anyhow::Error>((record.restore()?, record.health, record.rotation))
            })
            .transpose()?;
        let saved_life = self.survival.lives.get(&uuid).copied();
        let life = saved_life.unwrap_or_default();
        let body = self
            .survival
            .bodies
            .get(&uuid)
            .map(|&needs| {
                let recovery = self
                    .survival
                    .recovery
                    .as_ref()
                    .and_then(|records| records.get(&uuid))
                    .context("missing recovery record")?;
                let thermal = self
                    .survival
                    .thermal
                    .as_ref()
                    .and_then(|records| records.get(&uuid))
                    .context("missing thermal record")?;
                let injuries = self
                    .survival
                    .injuries
                    .as_ref()
                    .and_then(|records| records.get(&uuid))
                    .context("missing injury record")?;
                let progression = self
                    .survival
                    .progression
                    .as_ref()
                    .and_then(|records| records.get(&uuid))
                    .context("missing progression record")?;
                Ok::<_, anyhow::Error>((needs, *recovery, *thermal, *injuries, progression.clone()))
            })
            .transpose()?;
        anyhow::ensure!(
            self.mode != GameMode::Survival
                || (restored.is_some() == body.is_some()
                    && restored.is_some() == saved_life.is_some()),
            "survival profile mismatch"
        );
        self.check_registration(id)?;
        let saved_position = restored.as_ref().and_then(|((body, _), health, _)| {
            (life.died_at.is_some()
                || (*health > 0.0 && self.position_available(body.position, id)))
            .then_some(body.position)
        });
        let position = saved_position
            .or_else(|| self.spawn_position(id))
            .context("no unoccupied spawn position")?;
        // Last fallible step. Reconnect only reads the existing binding.
        let starter = match (self.mode, saved_life) {
            (GameMode::Survival, Some(life)) => {
                self.check_returning_profile(uuid, life)?;
                None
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
                Some(self.starter(uuid)?)
            }
            (GameMode::Sandbox, _) => {
                anyhow::ensure!(
                    self.frontier.fleet.tool_owner(&uuid).is_none(),
                    "sandbox profile conflicts with vehicle tool"
                );
                None
            }
        };
        self.insert_player(id, tx, position);
        let p = self
            .players
            .get_mut(&id)
            .expect("just inserted this connection");
        p.uuid = Some(uuid);
        p.life = life;
        p.death_cause = self
            .survival
            .deaths
            .as_ref()
            .and_then(|d| d.get(&uuid))
            .map(|d| d.1);
        if let Some((needs, recovery, thermal, injuries, progression)) = body {
            p.progression = progression;
            p.injuries = injuries;
            p.needs = needs;
            p.recovery = recovery;
            p.thermal = thermal;
        }
        p.name = name;
        if let Some(((body, inventory), health, rotation)) = restored {
            p.inventory = inventory;
            p.yaw = rotation[0];
            p.pitch = rotation[1];
            p.hp = if life.died_at.is_some() {
                0
            } else if health > 0.0 {
                health as i32
            } else {
                100
            };
            if saved_position.is_some() {
                p.body = body;
            }
        } else {
            p.inventory.slots[0] = starter;
            if self.mode == GameMode::Survival {
                p.provision();
            }
        }
        Ok([p.yaw, p.pitch])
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
            clear(p.body.position)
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
            if let Some(uuid) = p.uuid {
                records.insert(uuid, p.saved_data(uuid)?);
            }
        }
        Ok(PlayerArchive {
            data_version: DATA_VERSION,
            players: records.into_values().collect(),
        })
    }

    #[cfg(test)]
    pub(super) fn write_player_checkpoint(&self, path: &Path) -> Result<String> {
        let folder = path.with_extension("players");
        std::fs::create_dir_all(&folder)?;
        let generation = uuid::Uuid::new_v4().to_string();
        player_data::write_new(
            &folder.join(format!("{generation}.rkyv")),
            &self.captured_players()?,
        )?;
        // World rename is the commit point. Interrupted writes leave an unused
        // immutable generation; the previous world still names its exact data.
        Ok(generation)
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
        self.items = items;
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
        w.items.push(GroundItem3d {
            instance: None,
            id: 70,
            position: [-40.5, 21.0, 115.5],
            item_id: "exa:stone".into(),
        });
        w.save(&path).unwrap();
        let restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.terrain, w.terrain);
        assert_eq!(restored.items, w.items);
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

    #[test]
    fn v6_height_upgrade_preserves_edits_and_backs_up_all_archives() {
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        let mut w = VoxelWorld::fixture(17);
        terrain::ensure_column(&mut w.terrain, 17, [-3, 7]).unwrap();
        // Build an actual old-format fixture with only old block IDs and two sections.
        for blocks in w.terrain.blocks.values_mut() {
            for b in std::sync::Arc::make_mut(blocks).make_raw() {
                if *b > CHEST {
                    *b = STONE;
                }
            }
        }
        w.terrain.set([-40, 20, 115], PLANK);
        w.npcs.clear();
        register(&mut w, 1, [8; 16], "Explorer");
        w.players.get_mut(&1).unwrap().hp = 61;
        w.save_v14_fixture(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let mut saved: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        saved.version = 6;
        saved.industry_archive = None;
        saved.size = [0, 32, 0];
        let generation = saved.chunk_archive.as_ref().unwrap();
        let cp = path
            .with_extension("chunks")
            .join(format!("{generation}.rkyv"));
        let mut chunks = crate::chunk_data::read(&cp).unwrap();
        chunks.data_version = 2;
        chunks.size = [0, 32, 0];
        for c in &mut chunks.chunks {
            c.data_version = 2;
            c.sections.retain(|s| s.y < 2);
        }
        std::fs::remove_file(&cp).unwrap();
        crate::chunk_data::write_new(&cp, &chunks).unwrap();
        let mut original = b"DNG3D001".to_vec();
        original.extend(saved.pre_calendar_fixture());
        std::fs::write(&path, &original).unwrap();
        let migrated = VoxelWorld::load(&path).unwrap();
        assert_eq!(migrated.terrain.get([-40, 20, 115]), PLANK);
        assert_eq!(migrated.terrain.get([-40, 127, 115]), AIR);
        assert_eq!(migrated.saved_players[&[8; 16]].health, 61.0);
        assert!(migrated.npcs.is_empty());
        assert_eq!(
            std::fs::read(path.with_extension("v6.bak")).unwrap(),
            original
        );
        for ext in ["chunks", "players", "entities"] {
            let source = path.with_extension(ext).join(format!("{generation}.rkyv"));
            let backup = dir
                .path()
                .join(format!("world3d.v6.bak.{ext}/{generation}.rkyv"));
            assert_eq!(
                std::fs::read(source).unwrap(),
                std::fs::read(backup).unwrap()
            );
        }
        migrated.save(&path).unwrap();
        assert_eq!(VoxelWorld::load(&path).unwrap().terrain, migrated.terrain);
        // A missing high section in a current region is corruption.
        let latest: Save = rmp_serde::from_slice(&std::fs::read(&path).unwrap()[8..]).unwrap();
        let cp = regions::region_path(&path, &latest.chunk_archive.unwrap(), [0, 0]);
        let mut archive = crate::chunk_data::read(&cp).unwrap();
        archive.chunks[0].sections.pop();
        assert!(archive.restore().is_err());
    }
    #[test]
    fn v5_migration_preserves_old_area_players_and_dead_monsters() {
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        let mut w = VoxelWorld::fixture(17);
        w.npcs.clear();
        register(&mut w, 1, [8; 16], "Old explorer");
        w.players.get_mut(&1).unwrap().hp = 63;
        w.save_v14_fixture(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let mut saved: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        saved.version = 5;
        saved.industry_archive = None;
        saved.size = WORLD_SIZE;
        saved.generated_columns = None;
        let generation = saved.chunk_archive.as_ref().unwrap();
        let cp = path
            .with_extension("chunks")
            .join(format!("{generation}.rkyv"));
        let ep = path
            .with_extension("entities")
            .join(format!("{generation}.rkyv"));
        let mut chunks = crate::chunk_data::read(&cp).unwrap();
        chunks.data_version = 1;
        chunks.size = WORLD_SIZE;
        for c in &mut chunks.chunks {
            c.data_version = 1;
            c.sections.retain(|s| s.y < 2);
        }
        let mut entities = crate::entity_data::read(&ep).unwrap();
        entities.data_version = 1;
        std::fs::remove_file(&cp).unwrap();
        std::fs::remove_file(&ep).unwrap();
        crate::chunk_data::write_new(&cp, &chunks).unwrap();
        crate::entity_data::write_new(&ep, &entities).unwrap();
        let mut original = b"DNG3D001".to_vec();
        original.extend(
            rmp_serde::to_vec(&(
                saved.version,
                saved.size,
                saved.seed,
                saved.blocks,
                saved.containers,
                saved.player_archive,
                saved.items,
                saved.chunk_archive,
                saved.entity_archive,
            ))
            .unwrap(),
        );
        std::fs::write(&path, &original).unwrap();
        let mut migrated = VoxelWorld::load(&path).unwrap();
        assert_eq!(
            std::fs::read(path.with_extension("v5.bak")).unwrap(),
            original
        );
        assert!(migrated.npcs.is_empty());
        assert_eq!(migrated.terrain, w.terrain);
        assert_eq!(migrated.saved_players[&[8; 16]].health, 63.0);
        terrain::ensure_column(&mut migrated.terrain, 17, [-1, 0]).unwrap();
        migrated.save(&path).unwrap();
        let restored = VoxelWorld::load(&path).unwrap();
        assert!(restored.terrain.has_column([-1, 0]));
        assert_eq!(restored.terrain.legacy_blocks(), w.terrain.legacy_blocks());
        assert!(cp.exists() && ep.exists());
        assert!(restored.npcs.is_empty());
    }
    fn register(w: &mut VoxelWorld, id: u32, uuid: [u8; 16], name: &str) {
        let (tx, _rx) = mpsc::channel(64);
        w.register_profile(id, uuid, name.into(), tx).unwrap();
    }

    #[test]
    fn utility_ids_are_rejected_for_every_v27_owner() {
        for (owner, id) in [
            "exa:utility/generator",
            "exa:utility/cable",
            "exa:utility/intake",
            "exa:utility/purifier",
        ]
        .into_iter()
        .enumerate()
        {
            let mut w = VoxelWorld::fixture(1);
            w.mode = GameMode::Survival;
            register(&mut w, 1, [1; 16], "builder");
            let item = InventoryEntry {
                item_id: id.into(),
                quantity: 1,
                instance: None,
            };
            match owner {
                0 => w.players.get_mut(&1).unwrap().inventory.slots[3] = Some(item),
                1 => w.containers.get_mut(&[26, 7, 30]).unwrap().items = vec![item],
                2 => w.items[0].item_id = id.into(),
                _ => {
                    let p = w.players.get_mut(&1).unwrap();
                    p.inventory.slots[3] = Some(item);
                    p.hurt(injury::Damage::OutOfWorld);
                    w.end_life(1);
                }
            }
            w.unregister_player(1);
            let err = w.restore_item_ids(27).unwrap_err();
            assert!(
                format!("{err:#}").contains("unexpected utility item"),
                "{id}: {err:#}"
            );
        }
    }

    #[test]
    fn vehicle_ids_are_reserved_until_v29_and_legacy_display_names_stay_inert() {
        for part in exa_model::vehicle::VehiclePart::ALL {
            let id = part.item_id();
            for version in 1..=28 {
                assert!(validate_saved_id(id, version).is_err());
                assert!(validate_saved_id(&format!("legacy:{id}"), version).is_ok());
            }
            validate_saved_id(id, 29).unwrap();
            let mut w = VoxelWorld::fixture(1);
            w.items[0].item_id = crate::items::archive_key(
                id,
                Some(ItemInstance {
                    uuid: [3; 16],
                    durability: 1,
                }),
            );
            assert!(w
                .restore_item_ids(28)
                .unwrap_err()
                .to_string()
                .contains("unexpected vehicle item"));
            w.items[0].item_id = id.into();
            w.restore_item_ids(16).unwrap();
            assert_eq!(w.items[0].item_id, format!("legacy:{id}"));
            assert!(w.registry.get(&w.items[0].item_id).is_none());
        }
    }

    #[test]
    fn utility_ids_never_promote_in_pre_v28_worlds() {
        for kind in EquipmentKind::ALL.into_iter().filter(|k| k.is_utility()) {
            let id = kind.item_id();
            for version in 1..=27 {
                assert!(validate_saved_id(id, version).is_err());
                assert!(validate_saved_id(&format!("legacy:{id}"), version).is_ok());
            }
            let mut w = VoxelWorld::fixture(1);
            w.items[0].item_id = id.into();
            assert!(w.restore_item_ids(27).is_err());
            w.items[0].item_id = crate::items::archive_key(
                id,
                Some(ItemInstance {
                    uuid: [1; 16],
                    durability: 1,
                }),
            );
            assert!(w
                .restore_item_ids(27)
                .unwrap_err()
                .to_string()
                .contains("unexpected utility item"));
            w.items[0].item_id = id.into();
            w.restore_item_ids(16).unwrap();
            assert_eq!(w.items[0].item_id, format!("legacy:{id}"));
            assert!(w.registry.get(&w.items[0].item_id).is_none());
        }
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
        assert_eq!(restored.players[&1].hp, 100);
        restored.tick();
        assert_eq!(restored.players[&1].hp, 96);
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
    fn v4_migration_backs_up_manifest_and_retains_both_archives() {
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        let mut w = VoxelWorld::fixture(42);
        register(&mut w, 1, [1; 16], "Legacy");
        w.save_v14_fixture(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let save: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        let generation = save.player_archive.clone().unwrap();
        // Eight-field fixture exactly matches the previous v4 manifest layout.
        let mut original = b"DNG3D001".to_vec();
        original.extend(
            rmp_serde::to_vec(&(
                4u32,
                WORLD_SIZE,
                save.seed,
                save.blocks,
                save.containers,
                save.player_archive,
                save.items,
                save.chunk_archive,
            ))
            .unwrap(),
        );
        std::fs::write(&path, &original).unwrap();
        let chunk_path = path
            .with_extension("chunks")
            .join(format!("{generation}.rkyv"));
        let player_path = path
            .with_extension("players")
            .join(format!("{generation}.rkyv"));
        let mut old = crate::chunk_data::read(&chunk_path).unwrap();
        old.data_version = 1;
        old.size = WORLD_SIZE;
        for c in &mut old.chunks {
            c.data_version = 1;
            c.sections.retain(|s| s.y < 2);
        }
        std::fs::remove_file(&chunk_path).unwrap();
        crate::chunk_data::write_new(&chunk_path, &old).unwrap();
        let chunks = std::fs::read(&chunk_path).unwrap();
        let players = std::fs::read(&player_path).unwrap();
        let loaded = VoxelWorld::load(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(
            std::fs::read(path.with_extension("v4.bak")).unwrap(),
            original
        );
        assert_eq!(
            loaded.npcs.len(),
            3,
            "legacy worlds initialize NPCs once during migration"
        );
        loaded.save(&path).unwrap();
        assert_eq!(std::fs::read(chunk_path).unwrap(), chunks);
        assert_eq!(std::fs::read(player_path).unwrap(), players);
        let upgraded = VoxelWorld::load(&path).unwrap();
        assert_eq!(upgraded.saved_players, loaded.saved_players);
        assert_eq!(upgraded.items, loaded.items);
        assert_eq!(upgraded.containers, loaded.containers);
        assert_eq!(upgraded.terrain.blocks, loaded.terrain.blocks);
        assert_eq!(
            upgraded.entity_checkpoint(&generation).unwrap(),
            loaded.entity_checkpoint(&generation).unwrap()
        );
        let blocked = dir.path().join("blocked.bin");
        // Same stem keeps the valid existing archives; a directory blocks backup.
        std::fs::write(&path, &original).unwrap();
        std::fs::rename(path.with_extension("v4.bak"), blocked).unwrap();
        std::fs::create_dir(path.with_extension("v4.bak")).unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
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
        p.body.position = [28.5, 8.0, 32.5];
        p.body.velocity = [0.0, -2.0, 0.0];
        p.body.grounded = false;
        p.hp = 73;
        p.yaw = 1.25;
        p.pitch = -0.4;
        p.inventory.slots[35] = Some(InventoryEntry {
            instance: None,
            item_id: FIELD_SUPPLIES.into(),
            quantity: 64,
        });
        p.inventory.selected = 8;
        let expected = p.saved_data([1; 16]).unwrap();
        w.items.clear();
        w.unregister_player(1);
        register(&mut w, 2, [2; 16], "Other");
        w.save(&path).unwrap();
        let mut restored = VoxelWorld::load(&path).unwrap();
        assert!(
            restored.items.is_empty(),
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
        w.players.get_mut(&1).unwrap().inventory.slots[0] = Some(InventoryEntry {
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
        w.players.get_mut(&1).unwrap().body.position = [26.5, 7.0, 32.0];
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
        w.items.clear();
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
        assert!(!before.items.is_empty());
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
        assert!(after.items.is_empty());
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

    #[test]
    fn v2_backup_and_blocked_position_preserve_inventory() {
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        let w = VoxelWorld::fixture(1);
        let mut bytes = b"DNG3D001".to_vec();
        bytes.extend(
            rmp_serde::to_vec(&(
                2u32,
                WORLD_SIZE,
                1u64,
                &w.terrain.legacy_blocks(),
                w.containers.values().collect::<Vec<_>>(),
            ))
            .unwrap(),
        );
        std::fs::write(&path, &bytes).unwrap();
        let mut world = VoxelWorld::load(&path).unwrap();
        assert_eq!(std::fs::read(path.with_extension("v2.bak")).unwrap(), bytes);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        register(&mut world, 1, [1; 16], "Player");
        world.players.get_mut(&1).unwrap().inventory.selected = 6;
        world.unregister_player(1);
        world.saved_players.get_mut(&[1; 16]).unwrap().pos = [0.0, 0.0, 0.0];
        register(&mut world, 2, [1; 16], "Renamed");
        assert_ne!(world.players[&2].body.position, [0.0, 0.0, 0.0]);
        assert_eq!(world.players[&2].inventory.selected, 6);
        world.save(&path).unwrap();
        assert!(VoxelWorld::load(&path).is_ok());
        assert_eq!(std::fs::read(path.with_extension("v2.bak")).unwrap(), bytes);
        let blocked = dir.path().join("blocked.bin");
        std::fs::write(&blocked, &bytes).unwrap();
        std::fs::create_dir(blocked.with_extension("v2.bak")).unwrap();
        assert!(VoxelWorld::load(&blocked).is_err());
        assert_eq!(std::fs::read(blocked).unwrap(), bytes);
    }

    #[test]
    fn v3_migration_keeps_players_chests_items_and_original_archive() {
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        let mut w = VoxelWorld::fixture(47);
        register(&mut w, 1, [3; 16], "Legacy");
        w.players.get_mut(&1).unwrap().inventory.selected = 8;
        w.containers
            .get_mut(&[26, 7, 30])
            .unwrap()
            .items
            .push(InventoryEntry {
                instance: None,
                item_id: "Supplies".into(),
                quantity: 99,
            });
        let generation = w.write_player_checkpoint(&path).unwrap();
        let player_path = path
            .with_extension("players")
            .join(format!("{generation}.rkyv"));
        let player_bytes = std::fs::read(&player_path).unwrap();
        let mut original = b"DNG3D001".to_vec();
        // Seven-field v3 fixture predates the chunk reference field.
        w.items[0].item_id = "Field supplies".into();
        original.extend(
            rmp_serde::to_vec(&(
                3u32,
                WORLD_SIZE,
                w.world_seed,
                &w.terrain.legacy_blocks(),
                w.containers.values().collect::<Vec<_>>(),
                Some(generation),
                Some(&w.items),
            ))
            .unwrap(),
        );
        std::fs::write(&path, &original).unwrap();
        let loaded = VoxelWorld::load(&path).unwrap();
        assert_eq!(loaded.terrain.blocks, w.terrain.blocks);
        w.containers.get_mut(&[26, 7, 30]).unwrap().items[0].item_id = "exa:supplies".into();
        w.items[0].item_id = FIELD_SUPPLIES.into();
        assert_eq!(loaded.containers, w.containers);
        assert_eq!(loaded.items, w.items);
        assert_eq!(loaded.saved_players[&[3; 16]].selected_item_slot, 8);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(
            std::fs::read(path.with_extension("v3.bak")).unwrap(),
            original
        );
        loaded.save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let save: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        assert_eq!(save.version, regions::WORLD_VERSION);
        assert!(save.blocks.is_empty() && save.containers.is_empty() && save.items.is_none());
        assert_eq!(save.player_archive, save.chunk_archive);
        let restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.terrain.blocks, loaded.terrain.blocks);
        assert_eq!(restored.containers, loaded.containers);
        assert_eq!(restored.items, loaded.items);
        assert_eq!(restored.saved_players, loaded.saved_players);
        assert_eq!(std::fs::read(player_path).unwrap(), player_bytes);
        let chunk_path = path
            .with_extension("chunks")
            .join(format!("{}.rkyv", save.chunk_archive.unwrap()));
        let chunk_bytes = std::fs::read(&chunk_path).unwrap();
        std::fs::remove_file(&chunk_path).unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        std::fs::write(&chunk_path, &chunk_bytes[..chunk_bytes.len() - 1]).unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}
