//! Standalone two-client fixture. Only ignored tests export a fresh
//! starting point or accept a checkpoint number from outside this process.

use super::*;
use anyhow::{ensure, Context, Result};
use exa_server::{
    industry_data::{self, ExchangeLedger},
    player_data,
};
use fixture::bag;
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

const MARKER: &str = "utility-peer.txt";
const NAMES: [&str; 2] = ["Alice", "Bob"];
const PAID: UtilityLedger = UtilityLedger {
    fuel_loaded_mj: 240_000_000,
    fuel_discarded_mj: 0,
    pump_mj: 0,
    intake_mj: 0,
    purifier_mj: 1_800_000,
    produced: 6,
    collected: 3,
};

fn uuid(s: &str) -> Result<Uuid> {
    let id = Uuid::parse_str(s)?;
    ensure!(
        id.to_string() == s && id.get_version_num() == 4,
        "expected canonical v4 UUID"
    );
    Ok(id)
}

fn peer_root(id: &str) -> Result<PathBuf> {
    uuid(id)?;
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    Ok(workspace
        .join("target")
        .join("r6-d2-validation")
        .join("quic")
        .join(id))
}

fn prepare() -> Result<(Fixture, String)> {
    let fixture = Fixture::new();
    let id = fixture
        .root
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    fs::write(
        fixture.root.join("bob.uuid"),
        Uuid::from_bytes(fixture.bob).to_string(),
    )?;
    fs::write(fixture.root.join(MARKER), &id)?;
    assert!(inspect(&id, false)?.is_none());
    Ok((fixture, id))
}

// Keep selection independent of the final slot contents. A hotbar selection
// is not an item transfer. Compare every slot, including instance metadata.
fn winners(bags: &[PlayerInventory; 2]) -> Result<[&'static str; 2]> {
    for loader in 0..2 {
        for collector in 0..2 {
            let mut expected = [bag(2), bag(3)];
            expected[loader].slots[0].as_mut().unwrap().quantity -= 1;
            expected[collector].slots[1] = stack(DRINK, 3);
            if expected.iter().zip(bags).all(|(a, b)| a.slots == b.slots) {
                return Ok([NAMES[loader], NAMES[collector]]);
            }
        }
    }
    anyhow::bail!("expected one wood debit and one 3-serving credit, got {bags:?}")
}

fn accounts(tank: &Equipment, ledger: &ExchangeLedger, paid: bool) -> Result<()> {
    let liters = if paid { 0.25 } else { 3.25 };
    ensure!(tank.contents.len() == 1 && tank.contents[0].material == process::WATER_MATERIAL);
    assert_water(tank, liters);
    // Include the changing free surface in the gravitational energy. The
    // purifier books removed water (and its energy) as an external transfer.
    let mut initial = tank.clone();
    initial.contents.clear();
    initial.internal_energy_j = 0.;
    let (injected_moles, injected_energy_j) =
        process::fill_water(&mut initial, 3.25, 293.15).unwrap();
    let remaining = process::stored_energy_j(tank);
    ensure!((injected_moles - ledger.drained_moles - process::water_moles(tank)).abs() < 1e-9);
    ensure!((injected_energy_j - ledger.drained_energy_j - remaining).abs() < 1e-6);
    ensure!((ledger.drained_moles * process::WATER_MOLAR_MASS_KG - (3.25 - liters)).abs() < 1e-10);
    // Only the two floating-point withdrawal totals above allow roundoff.
    let expected = ExchangeLedger {
        injected_moles,
        injected_energy_j,
        drained_moles: if paid { ledger.drained_moles } else { 0. },
        drained_energy_j: if paid { ledger.drained_energy_j } else { 0. },
        utility: if paid { PAID } else { UtilityLedger::default() },
        ..Default::default()
    };
    ensure!(*ledger == expected, "unexpected transfers: {ledger:?}");
    println!(
        "tank={liters} L internal={} J stored={remaining} J {ledger:?}",
        tank.internal_energy_j
    );
    Ok(())
}

fn inspect(id: &str, paid: bool) -> Result<Option<[&'static str; 2]>> {
    let path = peer_root(id)?;
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let root = path.canonicalize()?;
    ensure!(
        root == workspace
            .canonicalize()?
            .join(path.strip_prefix(workspace)?),
        "redirected fixture root"
    );
    ensure!(
        !root.join("utility-bridge.txt").try_exists()?,
        "E2a bridge fixture"
    );
    for name in [MARKER, "alice.uuid", "bob.uuid", "world.bin"] {
        let path = root.join(name);
        ensure!(
            path.is_file() && path.canonicalize()? == path,
            "missing or redirected {name}"
        );
    }
    ensure!(
        fs::read_to_string(root.join(MARKER))? == id,
        "wrong peer marker"
    );
    for extension in ["players", "industry", "chunks", "entities", "frontier"] {
        let dir = root.join(format!("world.{extension}"));
        ensure!(dir.canonicalize()? == dir);
        let mut count = 0;
        for file in fs::read_dir(dir)? {
            count += 1;
            let entry = file?;
            ensure!(
                entry.file_type()?.is_file()
                    && entry.path().extension().is_some_and(|e| e == "rkyv"),
                "expected regular checkpoint files"
            );
        }
        ensure!(
            extension == "chunks" || count == 1,
            "unexpected {extension} archive count"
        );
    }
    let alice = uuid(&fs::read_to_string(root.join("alice.uuid"))?)?;
    let bob = uuid(&fs::read_to_string(root.join("bob.uuid"))?)?;
    ensure!(alice != bob);
    let fixture = Fixture {
        root,
        bob: bob.into_bytes(),
    };
    let path = fixture.root.join("world.bin");
    // Standalone servers own an exclusive lock. D2's in-process server does
    // not create a lock file. Never create one (or a world) during inspection.
    let lock = path.with_extension("bin.lock");
    let _guard = if lock.try_exists()? {
        let file = fs::File::open(lock)?;
        file.try_lock_shared()
            .context("stop the standalone server first")?;
        Some(file)
    } else {
        None
    };
    // Reject legacy manifests *before* load can create a migration backup.
    // R7 writes a compact MessagePack array of 16 fields starting with v29.
    let manifest = fs::read(&path)?;
    ensure!(
        manifest.starts_with(b"DNG3D001\xdc\x00\x10\x1d"),
        "expected R7 world v29"
    );
    let world = VoxelWorld::load(&path)?;
    ensure!(world.mode() == GameMode::Survival);
    // Production load validated the generation and all its references. D2's
    // single-file rule excludes stale or ambiguous player/industry archives.
    let players = player_data::read(&fixture.archive("players"))?;
    let archive = industry_data::read(&fixture.archive("industry"))?;
    for ext in ["players", "entities", "industry", "frontier", "chunks"] {
        ensure!(path
            .with_extension(ext)
            .join(format!("{}.rkyv", archive.generation))
            .is_file());
    }
    let regions = world
        .terrain
        .columns()
        .into_iter()
        .map(|c| c.map(|v| v.div_euclid(16)))
        .collect::<std::collections::BTreeSet<_>>();
    ensure!(fs::read_dir(path.with_extension("chunks"))?.count() == regions.len() + 1);
    check_industry(&world, &archive, paid)?;
    ensure!(players.players.len() == 2);
    let player = |id: Uuid, name: &str, x| -> Result<PlayerInventory> {
        let p = players
            .players
            .iter()
            .find(|p| p.uuid == *id.as_bytes())
            .context("missing player")?;
        ensure!(p.name == name);
        if !paid {
            ensure!(p.pos == [x, 110., 33.5] && p.on_ground);
        }
        println!("{name}={id} inventory={:?}", p.inventory);
        Ok(p.restore()?.1)
    };
    let bags = [player(alice, "Alice", 31.5)?, player(bob, "Bob", 29.5)?];
    ensure!(
        fs::read(&path)? == manifest,
        "checkpoint changed during inspection"
    );
    if paid {
        let [loader, collector] = winners(&bags)?;
        println!("UTILITY_PEER_VERIFIED={id} loader={loader} collector={collector}");
        Ok(Some([loader, collector]))
    } else {
        ensure!(bags == [bag(2), bag(3)]);
        Ok(None)
    }
}

fn check_industry(
    world: &VoxelWorld,
    archive: &industry_data::IndustryArchive,
    paid: bool,
) -> Result<()> {
    let devices = &world.terrain.equipment;
    ensure!(archive.restore(&world.terrain)? == **devices);
    ensure!(devices.len() == 4 && archive.next_id == 5);
    ensure!(archive.ledger.valid_for(devices.values()));
    if !paid {
        ensure!(archive.revision == 4);
        for x in 28..=34 {
            for z in 29..=34 {
                ensure!(world.terrain.get([x, 109, z]) == STONE);
            }
        }
    }
    use EquipmentKind::{Cable, Generator, Tank, WaterPurifier};
    for (id, kind, x) in [
        (GENERATOR, Generator, 29),
        (2, Cable, 30),
        (PURIFIER, WaterPurifier, 31),
        (TANK, Tank, 32),
    ] {
        let d = devices.get(&id).context("missing device")?;
        ensure!(d.kind == kind && d.origin == [x, 110, 30] && d.axis == 0 && d.tank_size.is_none());
        ensure!(!d.enabled && !d.unit_enabled && !d.pump_reversed && d.opening == 1.);
        ensure!(paid || d.revision == id);
        ensure!(id == TANK || (d.contents.is_empty() && d.internal_energy_j == 0.));
    }
    let fuel = if paid { 238_200_000 } else { 0 };
    ensure!(devices[&GENERATOR].utility == Some(Fuel(fuel)));
    ensure!(devices[&PURIFIER].utility == Some(DrinkingWater(if paid { 3 } else { 0 })));
    accounts(&devices[&TANK], &archive.ledger, paid)?;
    println!(
        "generation={} fuel={fuel} mJ controls=off",
        archive.generation
    );
    Ok(())
}

#[test]
#[ignore = "export a new untouched two-client survival fixture for the standalone server"]
fn prepare_peer() -> Result<()> {
    let (_, id) = prepare()?;
    println!("UTILITY_PEER={id}");
    println!("UTILITY_PEER_ROOT={}", peer_root(&id)?.display());
    Ok(())
}

#[test]
#[ignore = "set EXA_UTILITY_PEER to the UUID printed by prepare_peer; stop the server first"]
fn verify_peer() -> Result<()> {
    assert!(inspect(&std::env::var("EXA_UTILITY_PEER")?, true)?.is_some());
    Ok(())
}

#[tokio::test]
async fn two_owner_races_survive_two_shutdowns() -> Result<()> {
    tokio::time::timeout(Duration::from_secs(45), async {
        let (fixture, id) = prepare()?;
        println!("UTILITY_PEER_REHEARSAL={id}");
        {
            let _lock = exa_server::voxel::lock_world(&fixture.root.join("world.bin"))?;
            let error = inspect(&id, false).unwrap_err();
            assert!(error
                .to_string()
                .contains("stop the standalone server first"));
        }
        let mut p = fixture.start().await;
        race(&mut p, GENERATOR, 101).await;
        let loader = NAMES[usize::from(p.reply().unwrap().success)];
        p.perform(PURIFIER, ON).await;
        p.perform(GENERATOR, ON).await;
        p.until("six paid doses", |p| paused(p, "原水不足")).await;
        assert_eq!(p.device(PURIFIER).utility, Some(DrinkingWater(6)));
        p.perform(GENERATOR, OFF).await;
        p.perform(PURIFIER, OFF).await;
        race(&mut p, PURIFIER, 102).await;
        let collector = NAMES[usize::from(p.reply().unwrap().success)];
        let mut bags = p.bags();
        p.shutdown().await;
        let receipts = Some([loader, collector]);
        assert_eq!(inspect(&id, true)?, receipts);
        let reopened = Pair::connect(&fixture).await;
        for bag in &mut bags {
            bag.revision = 0;
        }
        assert_eq!(reopened.bags(), bags);
        let tank = reopened.device(TANK).clone();
        reopened.shutdown().await;
        assert_eq!(inspect(&id, true)?, receipts);

        // Wrong gross transfers can balance perfectly. Alter only memory.
        let mut wrong = fixture.ledger();
        wrong.utility.fuel_loaded_mj += 1;
        wrong.utility.fuel_discarded_mj += 1;
        assert!(wrong.valid());
        assert!(accounts(&tank, &wrong, true).is_err());
        let mut wrong = fixture.ledger();
        wrong.drained_energy_j += 1.;
        assert!(accounts(&tank, &wrong, true).is_err());
        Ok(())
    })
    .await
    .expect("two-client checkpoint timeout")
}

#[test]
fn reject_extra_frontier_archive_during_peer_inspection() -> Result<()> {
    let (fixture, id) = prepare()?;
    let path = fixture.root.join("world.bin");
    let manifest = fs::read(&path)?;
    let file = fixture.archive("frontier");
    let extra = file.with_file_name(format!("{}.rkyv", Uuid::new_v4()));
    fs::copy(&file, &extra)?;
    assert!(inspect(&id, false)
        .unwrap_err()
        .to_string()
        .contains("unexpected frontier archive count"));
    assert_eq!(fs::read(&path)?, manifest);
    assert_eq!(fs::read(&file)?, fs::read(&extra)?);
    fs::remove_file(extra)?;
    assert!(inspect(&id, false)?.is_none());
    Ok(())
}

#[test]
fn reject_wrong_fixture_and_inventory() -> Result<()> {
    assert!(peer_root("../world.bin").is_err());
    let bridge = Fixture::new();
    let id = bridge
        .root
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    bridge.export_bridge();
    assert!(inspect(&id, true).unwrap_err().to_string().contains("E2a"));

    let missing = Uuid::new_v4().to_string();
    let root = peer_root(&missing)?;
    fs::create_dir(&root)?;
    fs::write(root.join(MARKER), &missing)?;
    for name in ["alice.uuid", "bob.uuid"] {
        fs::write(root.join(name), Uuid::new_v4().to_string())?;
    }
    assert!(inspect(&missing, true)
        .unwrap_err()
        .to_string()
        .contains("world.bin"));
    assert!(!root.join("world.bin").try_exists()?);
    let mut bags = [bag(1), bag(3)];
    bags[1].slots[1] = stack(DRINK, 3);
    assert_eq!(winners(&bags).unwrap(), ["Alice", "Bob"]);
    bags[1].slots[1] = stack(DRINK, 2);
    assert!(winners(&bags).is_err());
    bags[1].slots[1] = stack(DRINK, 3);
    bags[0].slots[1] = stack(DRINK, 3);
    assert!(winners(&bags).is_err());
    bags[0].slots[1] = None;
    bags[1].slots[0] = stack("exa:wood", 2);
    assert!(winners(&bags).is_err());
    Ok(())
}
