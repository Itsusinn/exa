use super::*;
use crate::voxel::{
    fleet::{ParkedVehicle, VehicleId, MAX_ID},
    survivors::{patrol::Local, roster::Action, FirstExploration},
};
use exa_model::{
    relief::{Character, Phase, DELIVERY_TICKS, SUPPLY_TICKS},
    utility::fuel_millijoules,
    vehicle::{AssemblyFields, ServiceContext, VehicleAssembly, VehicleSlot},
};
use exa_protocol::{
    ContainerSnapshot, FurnitureFacing, FurnitureKind, InventoryEntry, ItemInstance,
    PlayerInventory, AIR, BASALT, GRAVEL, PLANK, WORLD_HEIGHT,
};
use std::fs;

const SEED: u64 = 12345;
const PLAYER: [u8; 16] = [7; 16];
const TOOL: [u8; 16] = [3; 16];
const FREE: External<'static> = External {
    other_entities: 0,
    taken: &|_, _| false,
    occupied: &|_| false,
};
const GENERATION: &str = "77c0de01-1234-4abc-abcd-111111111111";

pub(super) fn temp() -> tempfile::TempDir {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c1c1-validation/isolated");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

pub(super) fn clock(n: u64) -> WorldClock {
    let mut time = WorldClock::default();
    for _ in 0..n {
        time.advance_tick();
    }
    time
}

pub(super) fn checkpoint(d: &Data) -> Checkpoint<'static> {
    Checkpoint {
        generation: GENERATION,
        seed: SEED,
        world_tick: 90000,
        clock: clock(d.roster.as_of),
        mode: GameMode::Survival,
        counts: d.counts().unwrap(),
    }
}

fn lives() -> BTreeMap<[u8; 16], CharacterLife> {
    BTreeMap::from([(
        PLAYER,
        CharacterLife {
            generation: 5,
            died_at: None,
        },
    )])
}

pub(super) fn empty() -> Data {
    Data {
        fleet: Fleet::default().snapshot(),
        roster: Snapshot {
            seed: SEED,
            as_of: 0,
            residents: vec![],
            scores: vec![],
        },
        energy: Energy::default(),
    }
}

// Use C2a's actual bag debit and discard confirmation, and A1's propulsion
// debit. The second fill survives impact damage and the checkpoint.
fn vehicle(energy: &mut Energy) -> ParkedVehicle {
    use exa_simulation::vehicle::service::{
        ItemChange, ServiceEffect, ServiceRequest, ServiceTarget, VehicleChange,
    };
    let mut assembly = VehicleAssembly::from_fields(AssemblyFields {
        front_axle: Some(23),
        rear_axle: Some(100),
        seat: Some(84),
        engine: Some(100),
        cargo_box: Some(100),
        fuel_millijoules: 0,
    })
    .unwrap();
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(InventoryEntry {
        item_id: "exa:plank".into(),
        quantity: 2,
        instance: None,
    });
    let registry = crate::items::registry().unwrap();
    let target = |assembly| ServiceTarget::Existing {
        assembly,
        context: ServiceContext {
            occupied: false,
            moving: false,
            cargo_nonempty: true,
        },
    };
    for debit in [19, 20] {
        let load = ServiceRequest::LoadFuel { source: 0 }
            .apply(registry, &bag, bag.revision, target(assembly))
            .unwrap();
        let ItemChange::Consumed { source: 0, item_id } = load.item else {
            panic!("missing fuel debit")
        };
        let VehicleChange::Replace(filled) = load.vehicle else {
            panic!("missing assembly")
        };
        let before = assembly.fuel_millijoules();
        let balance = filled.fuel_millijoules();
        *energy = energy
            .preview(Transfer::Load(&item_id), before, balance)
            .unwrap();
        bag = load.inventory;
        assembly = filled;
        assembly.consume_drive(debit).unwrap();
        let left = assembly.fuel_millijoules();
        *energy = energy
            .preview(Transfer::Drive(debit), balance, left)
            .unwrap();
        if debit == 19 {
            let discard = ServiceRequest::DiscardFuel {
                expected_millijoules: left,
            }
            .apply(registry, &bag, bag.revision, target(assembly))
            .unwrap();
            let ServiceEffect::Discarded { lost_millijoules } = discard.effect else {
                panic!("missing discard")
            };
            let VehicleChange::Replace(cleared) = discard.vehicle else {
                panic!("missing cleared assembly")
            };
            *energy = energy
                .preview(
                    Transfer::Discard(lost_millijoules),
                    left,
                    cleared.fuel_millijoules(),
                )
                .unwrap();
            assembly = cleared;
            bag = discard.inventory;
        }
    }
    assert!(bag.slots[0].is_none());
    for part in [VehicleSlot::Engine, VehicleSlot::CargoBox] {
        assembly.impact(part, 12_000).unwrap();
    }
    let mut cargo = std::array::from_fn(|_| None);
    cargo[0] = Some(InventoryEntry {
        item_id: crate::items::registry().unwrap().migrate_name("旧零件"),
        quantity: 7,
        instance: None,
    });
    cargo[4] = Some(InventoryEntry {
        item_id: "exa:old_opaque".into(),
        quantity: 2,
        instance: None,
    });
    cargo[8] = Some(InventoryEntry {
        item_id: "exa:craft/stone_knife".into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: TOOL,
            durability: 17,
        }),
    });
    ParkedVehicle {
        id: 9,
        revision: 21,
        position: [8.25, 4., 8.5],
        yaw: -0.25,
        assembly: assembly.fields(),
        cargo,
    }
}

pub(super) fn with_vehicle() -> (Data, Grid) {
    let mut grid = Grid::unknown();
    let mut blocks = [AIR; 4096];
    blocks[3 * 256..4 * 256].fill(GRAVEL);
    assert!(grid.apply_chunk([0, 0, 0], &blocks));
    let mut energy = Energy::default();
    let fleet = Fleet::restore(
        FleetSnapshot {
            next_id: MAX_ID + 1,
            vehicles: vec![vehicle(&mut energy)],
        },
        &grid,
        |_| false,
    )
    .unwrap();
    (
        Data {
            fleet: fleet.snapshot(),
            energy,
            ..empty()
        },
        grid,
    )
}

fn create(r: &mut Roster, grid: &mut Grid, home: [i32; 2], kind: FurnitureKind) -> u32 {
    let [x, z] = home.map(|v| v * 16);
    let mut staged = Grid::unknown();
    for y in (0..WORLD_HEIGHT).step_by(16) {
        assert!(staged.apply_chunk([x, y, z], &[AIR; 4096]));
    }
    for i in x..x + 16 {
        for j in z..z + 16 {
            staged.set([i, 31, j], PLANK);
            staged.set([i, 36, j], BASALT);
        }
    }
    let position = [x + 8, 32, z + 8];
    staged.set(position, kind.block(FurnitureFacing::PosZ));
    let plan = FirstExploration {
        mode: GameMode::Survival,
        seed: SEED,
        column: home,
        known: grid,
        staged: &staged,
        generated: &[ContainerSnapshot {
            position,
            revision: 0,
            items: vec![],
        }],
        spawn: Some([80., 32., 80.]),
        zombie: None,
    };
    let identity = plan.candidates()[0].identity();
    r.create(&plan, identity, clock(8), FREE).unwrap();
    grid.blocks.extend(staged.blocks);
    identity.network_id
}

pub(super) fn populated() -> (Data, Grid) {
    let (mut d, mut grid) = with_vehicle();
    let mut r = Roster::from_v28(SEED, clock(8), &lives()).unwrap();
    let first = create(&mut r, &mut grid, [-2, -2], FurnitureKind::MedicalCabinet);
    let second = create(&mut r, &mut grid, [2, -2], FurnitureKind::Toolbox);
    let active = create(&mut r, &mut grid, [-1, -2], FurnitureKind::MedicalCabinet);
    create(&mut r, &mut grid, [3, -2], FurnitureKind::Toolbox);
    let owner = Character::new(PLAYER, 5).unwrap();
    let now = clock(11);
    for (id, action) in [
        (first, Action::Accept(1)),
        (first, Action::Deliver(1)),
        (second, Action::Accept(1)),
        (second, Action::Deliver(1)),
        (active, Action::Accept(1)),
    ] {
        let panel = r.panel(now, id, owner).unwrap();
        let trial = r.prepare(now, owner, panel, action).unwrap();
        r.commit(now, owner, trial).unwrap();
    }
    let local = Local {
        grid: &grid,
        players: &[],
        others: &[],
        vehicles: &[],
    };
    for tick in 100..135 {
        r.step(first, tick, &local).unwrap();
    }
    let later = clock(11 + SUPPLY_TICKS);
    r.advance(later).unwrap();
    d.roster = r.snapshot(later, &lives()).unwrap();
    (d, grid)
}

fn roundtrip(dir: &Path, d: &Data, c: Checkpoint<'_>) -> Data {
    let path = dir.join(format!("{}.rkyv", c.generation));
    write_new(&path, c, d).unwrap();
    let loaded = read(&path, c).unwrap();
    fs::remove_file(&path).unwrap(); // no retained mapping or handle
    assert_eq!(&loaded, d);
    loaded
}

#[test]
fn empty_and_migrated_survival_keep_zero_energy_and_monotone_lives() {
    let dir = temp();
    let mut d = empty();
    let zero = roundtrip(dir.path(), &d, checkpoint(&d));
    assert_eq!(zero.energy, Energy::default());
    let time = clock(33);
    d.roster = Roster::from_v28(SEED, time, &lives())
        .unwrap()
        .snapshot(time, &lives())
        .unwrap();
    let c = checkpoint(&d);
    let saved = roundtrip(dir.path(), &d, c);
    let restored = saved
        .restore(c, &Grid::unknown(), &lives(), |_| false, FREE)
        .unwrap();
    assert_eq!(restored.energy, Energy::default());
    assert_eq!(
        restored.roster.unwrap().snapshot(time, &lives()).unwrap(),
        d.roster
    );
}

#[test]
fn sandbox_allows_damaged_vehicles_with_sparse_tools_and_legacy_keys() {
    let dir = temp();
    let (d, grid) = with_vehicle();
    let c = Checkpoint {
        mode: GameMode::Sandbox,
        ..checkpoint(&d)
    };
    let saved = roundtrip(dir.path(), &d, c);
    let world = saved
        .restore(c, &grid, &BTreeMap::new(), |_| false, FREE)
        .unwrap();
    assert!(world.roster.is_none());
    let id = VehicleId::new(9).unwrap();
    assert_eq!(world.fleet.tool_owner(&TOOL), Some(id));
    let v = world.fleet.get(id).unwrap();
    assert_eq!(v.driver, None);
    assert_eq!(v.state.speed_mm_s(), 0);
    assert!(
        v.cargo[0].as_ref().unwrap().item_id == "legacy:旧零件",
        "Legacy cargo identifier changed"
    );
    assert_eq!(world.fleet.snapshot(), d.fleet);
    let plank = u128::from(fuel_millijoules("exa:plank").unwrap());
    assert_eq!(world.energy.loaded_mj(), 2 * plank);
    assert_eq!(world.energy.driven_mj(), 39);
    assert_eq!(world.energy.discarded_mj(), plank - 19);
    assert_eq!(v.assembly.fields().engine, Some(0));
    assert_eq!(v.assembly.fields().cargo_box, Some(0));
}

#[test]
fn both_tanks_and_every_slot_contribute_to_the_checkpoint() {
    let dir = temp();
    let (mut d, grid) = with_vehicle();
    let mut combined = d.energy;
    let mut second = vehicle(&mut combined);
    second.id = 12;
    second.position[0] = 3.5;
    let longest = format!("legacy:{}", "x".repeat(128));
    for (i, slot) in second.cargo.iter_mut().enumerate() {
        *slot = Some(InventoryEntry {
            item_id: longest.clone(),
            quantity: i as u32 + 1,
            instance: None,
        });
    }
    d.fleet.vehicles.push(second);
    let c = checkpoint(&d);
    let path = dir.path().join("unbalanced.rkyv");
    assert!(write_new(&path, c, &d).is_err());
    assert!(!path.exists());
    d.energy = combined;
    let actual = roundtrip(dir.path(), &d, c)
        .restore(c, &grid, &BTreeMap::new(), |_| false, FREE)
        .unwrap();
    assert_eq!(actual.fleet.snapshot(), d.fleet);
}

#[test]
fn real_roster_and_fleet_roundtrip_then_settle_at_exact_offline_deadline() {
    let dir = temp();
    let (d, grid) = populated();
    let c = checkpoint(&d);
    assert_ne!(c.clock.elapsed_ticks(), c.world_tick);
    let s = d.roster.scores[0];
    assert_eq!((s.valley_aid, s.road_crew, s.generation), (1, 1, 5));
    assert!(d.roster.residents.iter().any(|r| r.patrol.wait_ticks > 0));
    assert!(d
        .roster
        .residents
        .iter()
        .any(|r| r.tick == 8 && matches!(r.phase, Phase::Active(_))));
    assert!(d
        .roster
        .residents
        .iter()
        .any(|r| matches!(r.phase, Phase::Waiting { .. })));
    let saved = roundtrip(dir.path(), &d, c);
    let world = saved.restore(c, &grid, &lives(), |_| false, FREE).unwrap();
    assert_eq!(world.fleet.snapshot(), d.fleet);
    let mut roster = world.roster.unwrap();
    assert_eq!(roster.snapshot(c.clock, &lives()).unwrap(), d.roster);
    let owner = Character::new(PLAYER, 5).unwrap();
    let deadline = 11 + DELIVERY_TICKS;
    roster.advance(clock(deadline - 1)).unwrap();
    assert_eq!(roster.pending(owner).count(), 1);
    roster.advance(clock(deadline)).unwrap();
    assert_eq!(roster.pending(owner).count(), 0);
    let settled = roster.snapshot(clock(deadline), &lives()).unwrap();
    assert_eq!(settled.scores[0].valley_aid, 0);
    assert_eq!(settled.scores[0].road_crew, 1);
}

#[test]
fn first_cooldown_rejects_a_one_tick_late_close_on_archive_write_and_read() {
    use exa_model::relief::{COOLDOWN_TICKS, OFFER_TICKS};

    let dir = temp();
    let mut roster = Roster::from_v28(SEED, clock(8), &lives()).unwrap();
    let id = create(
        &mut roster,
        &mut Grid::unknown(),
        [-2, -2],
        FurnitureKind::MedicalCabinet,
    );
    let owner = Character::new(PLAYER, 5).unwrap();
    let last = 8 + OFFER_TICKS - 1;
    let time = clock(last);
    let panel = roster.panel(time, id, owner).unwrap();
    let claim = roster
        .prepare(time, owner, panel, Action::Accept(1))
        .unwrap();
    roster.commit(time, owner, claim).unwrap();

    let due = last + DELIVERY_TICKS;
    let now = clock(due + 1);
    roster.advance(now).unwrap();
    let data = Data {
        roster: roster.snapshot(now, &lives()).unwrap(),
        ..empty()
    };
    let c = checkpoint(&data);
    let mut bad = roundtrip(dir.path(), &data, c);
    let row = &mut bad.roster.residents[0];
    assert_eq!(
        (row.created_at, row.tick, row.serial, row.revision),
        (8, due + 1, 1, 3)
    );
    let Phase::Waiting { ready_at } = &mut row.phase else {
        panic!("expected a settled claim")
    };
    assert_eq!(*ready_at, due + COOLDOWN_TICKS);
    *ready_at += 1;

    let output = dir.path().join("late-write.rkyv");
    let write_error = write_new(&output, c, &bad).err().map(|e| e.to_string());
    // Bypass only the writer's validation. Keep the generation and checksum valid.
    let input = dir.path().join("late-read.rkyv");
    archive_io::write_new(&input, MAGIC, &wire::encode(c, &bad).unwrap()).unwrap();
    let before = fs::read(&input).unwrap();
    assert!(before.starts_with(b"DNGFRT01"));
    let read_error = read(&input, c).err().map(|e| e.to_string());
    let expected = Some("resident ledger: Relief(InvalidState)");
    assert_eq!(
        (
            write_error.as_deref(),
            output.try_exists().unwrap(),
            read_error.as_deref(),
            fs::read(&input).unwrap() == before,
        ),
        (expected, false, expected, true),
        "write error, output exists, read error, input unchanged"
    );
}

#[test]
fn overdue_claim_waits_for_world_restore_and_unclaimed_supply_waits_for_access() {
    let dir = temp();
    let (mut d, grid) = populated();
    d.roster.as_of = 11 + DELIVERY_TICKS;
    let c = checkpoint(&d);
    let saved = roundtrip(dir.path(), &d, c);
    let sleeping = saved
        .roster
        .residents
        .iter()
        .find(|r| r.tick == 8)
        .unwrap()
        .patrol
        .identity
        .network_id;
    assert_eq!(saved.roster.scores[0].valley_aid, 1);
    let mut r = saved
        .restore(c, &grid, &lives(), |_| false, FREE)
        .unwrap()
        .roster
        .unwrap();
    let settled = r.snapshot(c.clock, &lives()).unwrap();
    assert_eq!(settled.scores[0].valley_aid, 0);
    assert!(settled
        .residents
        .iter()
        .any(|r| r.patrol.identity.network_id == sleeping && r.tick == 8));
    let panel = r
        .panel(c.clock, sleeping, Character::new(PLAYER, 5).unwrap())
        .unwrap();
    assert_eq!(panel.ledger.fields().tick, d.roster.as_of);
    assert!(panel.ledger.fields().serial > 1);
}

#[test]
fn world_restoration_requires_terrain_live_owner_complete_lives_and_external_reservations() {
    let (d, grid) = populated();
    let c = checkpoint(&d);
    let dir = temp();
    let saved = roundtrip(dir.path(), &d, c);
    let restore = |g: &Grid, l: &BTreeMap<_, _>, taken: bool, ext: External<'_>| {
        saved.clone().restore(c, g, l, |_| taken, ext)
    };
    assert!(restore(&Grid::unknown(), &lives(), false, FREE).is_err());
    assert!(restore(&grid, &BTreeMap::new(), false, FREE).is_err());
    let mut dead = lives();
    dead.get_mut(&PLAYER).unwrap().died_at = Some(c.clock);
    assert!(restore(&grid, &dead, false, FREE).is_err());
    assert!(restore(&grid, &lives(), true, FREE).is_err());
    assert!(restore(
        &grid,
        &lives(),
        false,
        External {
            occupied: &|_| true,
            ..FREE
        }
    )
    .is_err());
    assert!(restore(
        &grid,
        &lives(),
        false,
        External {
            taken: &|_, _| true,
            ..FREE
        }
    )
    .is_err());
    assert!(restore(
        &grid,
        &lives(),
        false,
        External {
            other_entities: MAX_ENTITIES,
            ..FREE
        }
    )
    .is_err());
    assert!(restore(&grid, &lives(), false, FREE).is_ok());
}
