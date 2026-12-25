use super::*;
use crate::{
    entity_data::{self, EntityArchive},
    frontier_data::tests::{checkpoint, populated, with_vehicle},
    player_data::{self, PlayerArchive},
};
use exa_protocol::{
    Actor3d, Body, Equipment, EquipmentKind, InventoryEntry, ItemInstance, PlayerInventory, AIR,
    GRAVEL,
};
use std::fs;

const OWNER: [u8; 16] = [7; 16];
const TOOL: [u8; 16] = [3; 16];
const CLEAR: [f32; 3] = [2.5, 4., 2.5];

fn lives() -> BTreeMap<[u8; 16], CharacterLife> {
    BTreeMap::from([(
        OWNER,
        CharacterLife {
            generation: 5,
            died_at: None,
        },
    )])
}

fn player(uuid: [u8; 16], position: [f32; 3]) -> PlayerData {
    PlayerData::capture(
        uuid,
        "offline".into(),
        Body {
            position,
            ..Default::default()
        },
        100,
        [0.; 2],
        &PlayerInventory::default(),
    )
    .unwrap()
}

fn zombie(position: [f32; 3]) -> EntityData {
    EntityData::capture(
        [9; 16],
        &Actor3d {
            id: 1 << 31,
            kind: 1,
            position,
            yaw: 0.,
            hp: 30,
            max_hp: 30,
        },
        Body {
            position,
            ..Default::default()
        },
        0,
    )
    .unwrap()
}

fn knife(uuid: [u8; 16]) -> InventoryEntry {
    InventoryEntry {
        item_id: "exa:craft/stone_knife".into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid,
            durability: 17,
        }),
    }
}

fn reserve(index: &mut InstanceCheck, uuid: [u8; 16]) {
    let item = knife(uuid);
    index
        .check(&item.item_id, item.quantity, item.instance)
        .unwrap();
}

#[test]
fn three_real_archives_roundtrip_with_offline_owners_and_late_rejection() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c1c2b-validation/isolated");
    fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    let [frontier, profiles, zombies] =
        ["frontier", "players", "entities"].map(|p| dir.path().join(p));
    let (mut data, mut grid) = populated();
    for y in (16..exa_protocol::WORLD_HEIGHT).step_by(16) {
        assert!(grid.apply_chunk([0, y, 0], &[AIR; 4096]));
    }
    let c = checkpoint(&data);
    let mut lives = lives();
    let earlier = [5; 16];
    let mut second = data.fleet.vehicles[0].clone();
    second.id = 1;
    second.assembly.fuel_millijoules = 0;
    second.position = [4., 4., 11.];
    second.cargo[8] = None;
    second.cargo[1] = Some(knife(earlier));
    data.fleet.vehicles.insert(0, second);
    let mut bag = PlayerInventory::default();
    bag.slots[4] = Some(knife([6; 16]));
    let offline = PlayerData::capture(
        OWNER,
        "offline".into(),
        Body {
            position: data.fleet.vehicles[1].position,
            ..Default::default()
        },
        100,
        [0.; 2],
        &bag,
    )
    .unwrap();
    let dead = [8; 16];
    let mut retired = player(dead, data.roster.residents[0].patrol.position);
    retired.health = 0.;
    lives.insert(
        dead,
        CharacterLife {
            generation: 2,
            died_at: Some(c.clock),
        },
    );
    data.roster
        .scores
        .push(crate::voxel::survivors::roster::ScoreRecord {
            uuid: dead,
            generation: 2,
            valley_aid: 0,
            road_crew: 0,
        });
    let c = checkpoint(&data);
    player_data::write_new(
        &profiles,
        &PlayerArchive {
            data_version: player_data::DATA_VERSION,
            players: vec![offline, retired],
        },
    )
    .unwrap();
    let players = player_data::read(&profiles).unwrap().players;
    let archive = EntityArchive::capture_columns(
        vec![zombie(CLEAR)],
        c.seed,
        c.generation.into(),
        c.world_tick,
        grid.columns(),
    )
    .unwrap();
    entity_data::write_new(&zombies, &archive).unwrap();
    let mut entities: Vec<_> = entity_data::read(&zombies)
        .unwrap()
        .chunks
        .into_iter()
        .flat_map(|c| c.entities)
        .collect();
    let mut instances = InstanceCheck::default();
    for item in players.iter().flat_map(|p| &p.inventory) {
        let (id, instance) = crate::items::split_key(&item.id).unwrap();
        instances.check(id, item.count, instance).unwrap();
    }
    let facts = WorldFacts {
        terrain: &grid,
        lives: &lives,
        entities: &entities,
        instances: &mut instances,
    };
    facts.audit(c, &data, &players, &[[3.5, 4., 5.5]]).unwrap();
    let mut overlap = data.clone();
    overlap.fleet.vehicles[0].position = overlap.fleet.vehicles[1].position;
    assert!(facts
        .audit(c, &overlap, &players, &[])
        .unwrap_err()
        .to_string()
        .contains("Blocked(Vehicle)"));
    assert!(!instances.contains(&earlier) && !instances.contains(&TOOL));
    write_new(&frontier, c, &data).unwrap();
    let original = fs::read(&frontier).unwrap();
    assert_eq!(&original[..8], b"DNGFRT01");
    let mut wrong = c;
    wrong.generation = "77c0de01-1234-4abc-abcd-111111111112";
    assert!(read(&frontier, wrong).is_err());

    let last = data.roster.residents.last().unwrap().patrol;
    entities[0].pos = last.position.map(f64::from);
    let facts = WorldFacts {
        terrain: &grid,
        lives: &lives,
        entities: &entities,
        instances: &mut instances,
    };
    let error = facts
        .restore(c, read(&frontier, c).unwrap(), &players)
        .err()
        .unwrap();
    assert!(error.to_string().contains("Conflict"), "{error}");
    assert!(instances.contains(&[6; 16]));
    assert!(!instances.contains(&earlier) && !instances.contains(&TOOL));
    assert_eq!(fs::read(&frontier).unwrap(), original);

    entities[0] = zombie(CLEAR);
    let facts = WorldFacts {
        terrain: &grid,
        lives: &lives,
        entities: &entities,
        instances: &mut instances,
    };
    let restored = facts
        .restore(c, read(&frontier, c).unwrap(), &players)
        .unwrap();
    assert_eq!(restored.fleet.snapshot(), data.fleet);
    assert_eq!(
        restored.roster.unwrap().snapshot(c.clock, &lives).unwrap(),
        data.roster
    );
    for key in [earlier, TOOL, [6; 16]] {
        assert!(instances.contains(&key));
    }
    let mut other = InstanceCheck::default();
    reserve(&mut other, TOOL);
    assert!(other.register_fleet(&restored.fleet).is_err());
    assert!(other.contains(&TOOL) && !other.contains(&earlier));
}

#[test]
fn unfunded_offer_and_missing_resident_column_are_not_repaired() {
    let (mut data, mut grid) = populated();
    let c = checkpoint(&data);
    let players = [player(OWNER, CLEAR)];
    let audit = |data: &Data, terrain: &Grid| {
        WorldFacts {
            terrain,
            lives: &lives(),
            entities: &[],
            instances: &mut InstanceCheck::default(),
        }
        .audit(c, data, &players, &[])
    };
    let last = *data.roster.residents.last().unwrap();
    assert!(last.stock.scrap > 0);
    data.roster.residents.last_mut().unwrap().stock.scrap = 0;
    let error = audit(&data, &grid).unwrap_err();
    assert!(error.to_string().contains("Insufficient"), "{error}");
    *data.roster.residents.last_mut().unwrap() = last;
    audit(&data, &grid).unwrap();
    let [x, z] = last.patrol.identity.home.map(|v| v * 16);
    grid.blocks.remove(&[x, 0, z]).unwrap();
    assert!(audit(&data, &grid)
        .unwrap_err()
        .to_string()
        .contains("InvalidPatrol"));
}

#[test]
fn same_checkpoint_requires_complete_profiles_even_after_death_and_exact_counts() {
    let (d, grid) = populated();
    let c = checkpoint(&d);
    let lives = lives();
    let mut index = InstanceCheck::default();
    let facts = WorldFacts {
        terrain: &grid,
        lives: &lives,
        entities: &[],
        instances: &mut index,
    };
    let players = [player(OWNER, CLEAR)];
    facts.audit(c, &d, &players, &[]).unwrap();
    for bad in [
        vec![],
        vec![player([1; 16], CLEAR)],
        vec![players[0].clone(); 2],
    ] {
        assert!(facts.audit(c, &d, &bad, &[]).is_err());
    }
    let mut wrong = [c; 7];
    wrong[0].counts.vehicles += 1;
    wrong[1].counts.residents += 1;
    wrong[2].counts.scores += 1;
    wrong[3].seed += 1;
    wrong[4].clock.advance_tick();
    wrong[5].world_tick = 0;
    wrong[6].mode = GameMode::Sandbox;
    for checkpoint in wrong {
        assert!(facts.audit(checkpoint, &d, &players, &[]).is_err());
    }
    let mut forged = d.clone();
    forged.energy = Energy::default();
    assert!(facts
        .audit(c, &forged, &players, &[])
        .unwrap_err()
        .to_string()
        .contains("imbalance"));
    let mut missing = d.clone();
    missing.roster.scores.clear();
    missing.roster.residents.clear();
    assert!(facts
        .audit(checkpoint(&missing), &missing, &players, &[])
        .is_err());
    let mut dead = lives.clone();
    dead.get_mut(&OWNER).unwrap().died_at = Some(c.clock);
    let mut retired = players[0].clone();
    retired.health = 0.;
    let facts = WorldFacts {
        terrain: &grid,
        lives: &dead,
        entities: &[],
        instances: &mut index,
    };
    // The persisted claim is still active, so even a matching retired owner cannot fulfil it.
    assert!(facts.audit(c, &d, [&retired], &[]).is_err());
    let mut clean = d.clone();
    clean.roster.residents.clear();
    facts
        .audit(checkpoint(&clean), &clean, [&retired], &[])
        .unwrap();
    clean.roster.scores[0].generation += 1;
    assert!(facts
        .audit(checkpoint(&clean), &clean, [&retired], &[])
        .is_err());
}

#[test]
fn new_identities_cannot_alias_existing_tools_zombies_or_one_another() {
    let (d, grid) = populated();
    let c = checkpoint(&d);
    let lives = lives();
    let players = [player(OWNER, CLEAR)];
    let last = d.roster.residents.last().unwrap().patrol;
    let key = last.identity;
    let mut index = InstanceCheck::default();
    for uuid in [TOOL, key.uuid] {
        let mut taken = InstanceCheck::default();
        reserve(&mut taken, uuid);
        let facts = WorldFacts {
            terrain: &grid,
            lives: &lives,
            entities: &[],
            instances: &mut taken,
        };
        assert!(facts.audit(c, &d, &players, &[]).is_err());
        let z = EntityData {
            uuid,
            ..zombie(CLEAR)
        };
        let facts = WorldFacts {
            terrain: &grid,
            lives: &lives,
            entities: &[z],
            instances: &mut index,
        };
        assert!(facts.audit(c, &d, &players, &[]).is_err());
    }
    let z = EntityData {
        network_id: key.network_id,
        ..zombie(CLEAR)
    };
    let facts = WorldFacts {
        terrain: &grid,
        lives: &lives,
        entities: &[z],
        instances: &mut index,
    };
    assert!(facts.audit(c, &d, &players, &[]).is_err());
    // A legacy overlap between unrelated namespaces alone is not a new migration error.
    let z = EntityData {
        uuid: OWNER,
        ..zombie(CLEAR)
    };
    let facts = WorldFacts {
        terrain: &grid,
        lives: &lives,
        entities: &[z],
        instances: &mut index,
    };
    facts.audit(c, &d, &players, &[]).unwrap();
    for uuid in [OWNER, key.uuid] {
        let mut bad = d.clone();
        bad.fleet.vehicles[0].cargo[8] = Some(knife(uuid));
        assert!(facts.audit(c, &bad, &players, &[]).is_err());
    }
    let mut aliased = d.clone();
    let mut more = lives.clone();
    more.insert(key.uuid, CharacterLife::default());
    aliased
        .roster
        .scores
        .push(crate::voxel::survivors::roster::ScoreRecord {
            uuid: key.uuid,
            generation: 1,
            valley_aid: 0,
            road_crew: 0,
        });
    let other = player(key.uuid, CLEAR);
    assert!(WorldFacts {
        terrain: &grid,
        lives: &more,
        entities: &[],
        instances: &mut InstanceCheck::default()
    }
    .audit(checkpoint(&aliased), &aliased, [&players[0], &other], &[])
    .unwrap_err()
    .to_string()
    .contains("resident identity"));
    for position in [
        d.fleet.vehicles[0].position,
        last.position,
        [f32::NAN, 4., 0.],
    ] {
        assert!(facts.audit(c, &d, &players, &[position]).is_err());
    }
    let mut colliding = d.clone();
    let [x, _, z] = last.position;
    colliding.fleet.vehicles[0].position = [x, 32., z];
    colliding.fleet.vehicles[0].yaw = 0.;
    assert!(facts
        .audit(c, &colliding, &players, &[])
        .unwrap_err()
        .to_string()
        .contains("Conflict"));
}

#[test]
fn combined_entity_limit_includes_sleeping_zombies() {
    let (d, grid) = populated();
    let c = checkpoint(&d);
    let lives = lives();
    let players = [player(OWNER, CLEAR)];
    let mut index = InstanceCheck::default();
    let mut zombies: Vec<_> = (0..=MAX_ENTITIES - d.roster.residents.len())
        .map(|i| EntityData {
            network_id: (1 << 31) + i as u32,
            uuid: (i as u128 + 1).to_le_bytes(),
            ..zombie(CLEAR)
        })
        .collect();
    let mut check = |entities: &[EntityData]| {
        WorldFacts {
            terrain: &grid,
            lives: &lives,
            entities,
            instances: &mut index,
        }
        .audit(c, &d, &players, &[])
    };
    assert!(check(&zombies)
        .unwrap_err()
        .to_string()
        .contains("Capacity"));
    zombies.pop();
    check(&zombies).unwrap();
}

#[test]
fn sandbox_reserves_profiles_without_lives_and_checks_across_negative_seams() {
    let (mut d, mut grid) = with_vehicle();
    let c = Checkpoint {
        mode: GameMode::Sandbox,
        ..checkpoint(&d)
    };
    let mut floor = [AIR; 4096];
    floor[3 * 256..4 * 256].fill(GRAVEL);
    for x in [-32, -16] {
        assert!(grid.apply_chunk([x, 0, 0], &floor));
    }
    let car = &mut d.fleet.vehicles[0];
    car.position = [-16.75, 4., 8.5];
    car.yaw = 0.;
    let mut index = InstanceCheck::default();
    let players = [player(OWNER, car.position)];
    let seam = [-15.95, 4., 8.5];
    let empty = BTreeMap::new();
    let facts = WorldFacts {
        terrain: &grid,
        lives: &empty,
        entities: &[],
        instances: &mut index,
    };
    facts.audit(c, &d, &players, &[[-15.5, 4., 8.5]]).unwrap();
    assert!(facts.audit(c, &d, &players, &[seam]).is_err());
    assert!(facts.audit(c, &d, &[player(TOOL, CLEAR)], &[]).is_err());
    let facts = WorldFacts {
        terrain: &grid,
        lives: &empty,
        entities: &[zombie(seam)],
        instances: &mut index,
    };
    assert!(facts
        .audit(c, &d, &players, &[])
        .unwrap_err()
        .to_string()
        .contains("vehicle overlaps actor"));
    let facts = WorldFacts {
        terrain: &grid,
        lives: &lives(),
        entities: &[],
        instances: &mut index,
    };
    assert!(facts.audit(c, &d, &players, &[]).is_err());
    let facts = WorldFacts {
        terrain: &grid,
        lives: &empty,
        entities: &[],
        instances: &mut index,
    };
    assert!(facts.restore(c, d, &players).unwrap().roster.is_none());
    assert!(index.contains(&TOOL));
}

#[test]
fn complete_grid_requires_support_and_accounts_for_industrial_collision() {
    let (d, mut grid) = with_vehicle();
    let c = checkpoint(&d);
    let check = |terrain: &Grid| {
        WorldFacts {
            terrain,
            lives: &BTreeMap::new(),
            entities: &[],
            instances: &mut InstanceCheck::default(),
        }
        .audit(c, &d, [], &[])
    };
    check(&grid).unwrap();
    assert!(check(&Grid::unknown())
        .unwrap_err()
        .to_string()
        .contains("Unknown"));
    let mut unsupported = grid.clone();
    assert!(unsupported.apply_chunk([0; 3], &[AIR; 4096]));
    assert!(check(&unsupported)
        .unwrap_err()
        .to_string()
        .contains("Unsupported"));
    let kind = EquipmentKind::Cable;
    grid.equipment.insert(
        1,
        Equipment {
            id: 1,
            revision: 0,
            kind,
            origin: [8, 4, 8],
            axis: 0,
            contents: vec![],
            internal_energy_j: 0.,
            enabled: false,
            unit_enabled: false,
            utility: kind.initial_utility(),
            opening: 1.,
            pump_reversed: false,
            pipe_ends: None,
            tank_size: None,
            column_design: None,
            thermal: None,
            reading: None,
        },
    );
    assert!(check(&grid).unwrap_err().to_string().contains("Equipment"));
}
