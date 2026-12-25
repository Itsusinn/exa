use super::*;
use crate::frontier_data::tests::{checkpoint, empty, populated, temp, with_vehicle};
use std::fs;

fn rejected(file: &File, c: Checkpoint<'_>) {
    let dir = temp();
    let path = dir.path().join("bad.rkyv");
    archive_io::write_new(&path, MAGIC, &serialize(file).unwrap()).unwrap();
    assert!(read(&path, c).is_err());
}

// Each mutation must fail both before creating a file and on an independently
// serialized, correctly checksummed file. Adjust counts to exercise duplicates.
fn bad(d: &Data, edit: impl FnOnce(&mut Data)) {
    let mut invalid = d.clone();
    edit(&mut invalid);
    let c = Checkpoint {
        counts: invalid.counts().unwrap(),
        ..checkpoint(d)
    };
    let dir = temp();
    let path = dir.path().join("unpublished.rkyv");
    assert!(write_new(&path, c, &invalid).is_err());
    assert!(!path.exists());
    rejected(&File::capture(c, &invalid), c);
}

#[test]
fn checksum_matches_adler32_reference_and_all_fields_fit_the_payload_cap() {
    assert_eq!(checksum(b"Wikipedia"), 0x11e60398u32.to_le_bytes());
    // Includes alignment padding before the top-level arrays and root.
    let max = std::mem::size_of::<ArchivedFile>()
        + 36
        + 4
        + 4 * 16
        + MAX_VEHICLES * (std::mem::size_of::<ArchivedCar>() + CARGO_SLOTS * MAX_ITEM_KEY)
        + MAX_ENTITIES * std::mem::size_of::<ArchivedResident>()
        + MAX_SCORES * std::mem::size_of::<ArchivedScore>();
    assert!(max <= MAX_PAYLOAD);
}

#[test]
fn missing_magic_length_checksum_and_truncation_never_fall_back_or_overwrite() {
    let dir = temp();
    let path = dir.path().join("immutable.rkyv");
    let d = empty();
    let c = checkpoint(&d);
    assert!(read(&path, c).is_err());
    write_new(&path, c, &d).unwrap();
    let original = fs::read(&path).unwrap();
    assert_eq!(&original[..8], b"DNGFRT01");
    assert!(write_new(&path, c, &d).is_err());
    assert_eq!(original, fs::read(&path).unwrap());
    for i in [0, 8, 16, original.len() - 1] {
        let mut bytes = original.clone();
        bytes[i] ^= 1;
        fs::write(&path, &bytes).unwrap();
        assert!(read(&path, c).is_err());
        assert!(write_new(&path, c, &d).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    for size in [0, 7, 15, 16, original.len() - 1] {
        fs::write(&path, &original[..size]).unwrap();
        assert!(read(&path, c).is_err());
    }
    fs::File::create(&path)
        .unwrap()
        .set_len(MAX_PAYLOAD as u64 + 17)
        .unwrap();
    assert!(read(&path, c)
        .unwrap_err()
        .to_string()
        .contains("too large"));
}

#[test]
fn checkpoint_identity_both_clocks_and_counts_are_mandatory() {
    let d = empty();
    let c = checkpoint(&d);
    let dir = temp();
    let path = dir.path().join("file.rkyv");
    write_new(&path, c, &d).unwrap();
    for wrong in [
        Checkpoint {
            generation: "77c0de01-1234-4abc-abcd-111111111112",
            ..c
        },
        Checkpoint {
            seed: c.seed + 1,
            ..c
        },
        Checkpoint {
            world_tick: c.world_tick + 1,
            ..c
        },
        Checkpoint {
            clock: super::super::tests::clock(1),
            ..c
        },
        Checkpoint {
            mode: GameMode::Sandbox,
            ..c
        },
        Checkpoint {
            counts: Counts {
                scores: 1,
                ..c.counts
            },
            ..c
        },
        Checkpoint {
            counts: Counts {
                vehicles: 1,
                ..c.counts
            },
            ..c
        },
        Checkpoint {
            counts: Counts {
                residents: 1,
                ..c.counts
            },
            ..c
        },
    ] {
        assert!(read(&path, wrong).is_err());
    }
    for wrong in [
        Checkpoint {
            generation: "77C0DE01-1234-4ABC-ABCD-111111111111",
            ..c
        },
        Checkpoint {
            generation: "00000000-0000-0000-0000-000000000000",
            ..c
        },
        Checkpoint {
            generation: "broken",
            ..c
        },
        Checkpoint {
            world_tick: u64::MAX,
            ..c
        },
        Checkpoint {
            clock: super::super::tests::clock(1),
            world_tick: 0,
            ..c
        },
        Checkpoint {
            counts: Counts {
                vehicles: u32::MAX,
                ..c.counts
            },
            ..c
        },
    ] {
        let target = dir.path().join("never.rkyv");
        assert!(write_new(&target, wrong, &d).is_err());
        assert!(!target.exists());
        assert!(read(&path, wrong).is_err());
    }
    bad(&d, |d| d.roster.seed += 1);
    bad(&d, |d| d.roster.as_of = 1);
    let (populated, _) = populated();
    let sandbox = Checkpoint {
        mode: GameMode::Sandbox,
        ..checkpoint(&populated)
    };
    let target = dir.path().join("sandbox.rkyv");
    assert!(write_new(&target, sandbox, &populated).is_err());
    assert!(!target.exists());
    rejected(&File::capture(sandbox, &populated), sandbox);
}

#[test]
fn v1_rejects_unknown_tags_missing_claim_fields_and_noncanonical_bytes() {
    let (d, _) = populated();
    let c = checkpoint(&d);
    let capture = || File::capture(c, &d);
    let mut file = capture();
    file.version = DATA_VERSION + 1;
    rejected(&file, c);
    let mut file = capture();
    file.mode = 255;
    rejected(&file, c);
    let mut file = capture();
    file.residents[0].faction = 99;
    rejected(&file, c);
    let mut file = capture();
    file.residents[0].stock_faction = 0;
    rejected(&file, c);
    let mut file = capture();
    for r in &mut file.residents {
        if let Notice::Active { quantity, .. } = &mut r.phase {
            *quantity = 0;
        }
    }
    rejected(&file, c);
    let mut file = capture();
    for r in &mut file.residents {
        if let Notice::Active {
            claim: Some(owner), ..
        } = &mut r.phase
        {
            owner.generation = 0;
        }
    }
    rejected(&file, c);
    let bytes = rkyv::to_bytes::<Error>(&capture()).unwrap();
    let archived = rkyv::access::<ArchivedFile, Error>(&bytes).unwrap();
    let offset =
        std::ptr::from_ref(&archived.residents[0].phase) as usize - bytes.as_ptr() as usize;
    let mut invalid = bytes.to_vec();
    invalid[offset] = 255;
    let mut extra = vec![0; 16];
    extra.extend_from_slice(&bytes);
    for mut raw in [invalid, extra, bytes[..bytes.len() - 8].to_vec(), vec![]] {
        let dir = temp();
        let path = dir.path().join("invalid.rkyv");
        raw.extend_from_slice(&checksum(&raw));
        archive_io::write_new(&path, MAGIC, &raw).unwrap();
        assert!(read(&path, c).is_err());
    }
}

#[test]
fn corrupted_vehicle_ids_cargo_tools_and_energy_are_rejected_in_both_directions() {
    let (d, _) = with_vehicle();
    bad(&d, |d| d.fleet.next_id = 9);
    bad(&d, |d| d.fleet.next_id = u64::MAX);
    bad(&d, |d| d.fleet.vehicles[0].revision = 0);
    bad(&d, |d| d.fleet.vehicles[0].id = 0);
    bad(&d, |d| d.fleet.vehicles[0].position[0] = f32::NAN);
    bad(&d, |d| d.fleet.vehicles[0].yaw = f32::INFINITY);
    bad(&d, |d| d.fleet.vehicles[0].assembly.cargo_box = None);
    bad(&d, |d| d.fleet.vehicles[0].assembly.engine = None);
    bad(&d, |d| d.fleet.vehicles[0].assembly.front_axle = Some(101));
    bad(&d, |d| d.fleet.vehicles[0].assembly.fuel_millijoules += 1);
    bad(&d, |d| d.energy = Energy::default());
    bad(&d, |d| {
        let mut copy = d.fleet.vehicles[0].clone();
        copy.assembly.fuel_millijoules = 0;
        copy.cargo[8] = None;
        d.fleet.vehicles.push(copy);
    });
    bad(&d, |d| {
        let slots = &mut d.fleet.vehicles[0].cargo;
        slots[2] = slots[8].clone();
    });
    bad(&d, |d| {
        d.fleet.vehicles[0].cargo[8].as_mut().unwrap().instance = None
    });
    bad(&d, |d| {
        d.fleet.vehicles[0].cargo[8]
            .as_mut()
            .unwrap()
            .instance
            .as_mut()
            .unwrap()
            .durability = 0
    });
    bad(&d, |d| {
        d.fleet.vehicles[0].cargo[0].as_mut().unwrap().item_id =
            format!("legacy:{}", "x".repeat(129))
    });
    bad(&d, |d| {
        d.fleet.vehicles[0].cargo[0].as_mut().unwrap().item_id = "legacy:".into()
    });
    bad(&d, |d| {
        d.fleet.vehicles[0].cargo[4].as_mut().unwrap().quantity = 65
    });
}

#[test]
fn conflicting_residents_and_invalid_historical_facts_are_rejected_in_both_directions() {
    let (d, _) = populated();
    bad(&d, |d| d.roster.scores.push(d.roster.scores[0]));
    bad(&d, |d| d.roster.residents.push(d.roster.residents[0]));
    bad(&d, |d| d.roster.scores.clear());
    bad(&d, |d| d.roster.scores[0].generation += 1);
    bad(&d, |d| d.roster.scores[0].road_crew = -3);
    bad(&d, |d| d.roster.scores[0].valley_aid = 3);
    bad(&d, |d| d.roster.residents[0].patrol.identity.uuid = [9; 16]);
    bad(&d, |d| {
        d.roster.residents[0].patrol.identity.network_id += 1
    });
    bad(&d, |d| d.roster.residents[0].patrol.identity.home[0] += 1);
    bad(&d, |d| d.roster.residents[0].patrol.wait_ticks = 60);
    bad(&d, |d| d.roster.residents[0].patrol.position[0] = f32::NAN);
    bad(&d, |d| d.roster.residents[0].patrol.end[2] = i32::MIN);
    bad(&d, |d| d.roster.residents[0].patrol.yaw = 4.);
    bad(&d, |d| d.roster.residents[0].stock.planks = u32::MAX);
    bad(&d, |d| d.roster.residents[0].revision = u64::MAX);
    bad(&d, |d| d.roster.residents[0].serial = 0);
    bad(&d, |d| d.roster.residents[0].tick = d.roster.as_of + 1);
    bad(&d, |d| d.roster.residents[0].created_at = u64::MAX);
    bad(&d, |d| d.roster.residents[0].revision = 1);
    bad(&d, |d| {
        d.fleet.vehicles[0].cargo[8]
            .as_mut()
            .unwrap()
            .instance
            .as_mut()
            .unwrap()
            .uuid = d.roster.residents[0].patrol.identity.uuid
    });
}

#[test]
fn bounded_vectors_are_checked_before_native_deserialization() {
    let d = empty();
    let c = checkpoint(&d);
    let mut large = File::capture(c, &d);
    large.scores = (0..=MAX_SCORES)
        .map(|_| Score {
            uuid: [8; 16],
            generation: 1,
            valley_aid: 0,
            road_crew: 0,
        })
        .collect();
    rejected(&large, c);
    assert!(Counts::checked(MAX_VEHICLES, MAX_ENTITIES, MAX_SCORES).is_ok());
    assert!(Counts::checked(MAX_VEHICLES + 1, 0, 0).is_err());
    assert!(Counts::checked(0, MAX_ENTITIES + 1, 0).is_err());
    assert!(Counts::checked(0, 0, MAX_SCORES + 1).is_err());
}
