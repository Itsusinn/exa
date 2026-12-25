//! Reproducible R7 workshop checkpoint. Stage supplies and commissioned work only.
//! Both desktop clients must obtain their own panels, pages, receipts and vehicle changes.
use super::*;
use crate::voxel::fleet::Change;
use anyhow::ensure;
use exa_model::vehicle::{VehiclePart, VehicleSlot};
use exa_simulation::vehicle::VehiclePose;
use std::{fs, io::Write, path::PathBuf};
use uuid::Uuid;

mod audit;
mod contest;
mod drops;
mod expiry;
mod relief;
mod rescue;

const TRADER: [f32; 3] = [8.5, 7., 11.5];
const BUILDER: [f32; 3] = [16.5, 7., 19.5];
const PARK: [f32; 3] = [16.5, 7., 22.5];
const PARTS: [(&str, u32); 8] = [
    ("exa:vehicle/frame", 1),
    ("exa:vehicle/axle", 1),
    ("exa:vehicle/axle", 1),
    ("exa:vehicle/seat", 1),
    ("exa:vehicle/engine", 1),
    ("exa:vehicle/cargo_box", 1),
    ("exa:plank", 3),
    ("exa:craft/scrap", 1),
];

fn park(w: &mut VoxelWorld) {
    let fleet = &mut w.frontier.fleet;
    let id = fleet
        .create(
            VehiclePose::new(PARK, 0.).unwrap(),
            &w.terrain,
            &[TRADER, BUILDER],
        )
        .unwrap();
    assert_eq!(id.get(), 1);
    let v = fleet.get(id).unwrap();
    let mut assembly = v.assembly;
    assembly
        .install(
            v.service_context(),
            VehicleSlot::RearAxle,
            VehiclePart::Axle,
        )
        .unwrap();
    assert_eq!(assembly.impact(VehicleSlot::RearAxle, 3500).unwrap(), 15);
    fleet
        .replace(
            id,
            v.revision,
            Change::Service(assembly),
            &w.terrain,
            &[TRADER, BUILDER],
        )
        .unwrap();
}

fn run_number(key: &str) -> Result<i64> {
    let raw = std::env::var(key)?;
    let id = raw.parse::<i64>()?;
    ensure!(id > 0 && raw == id.to_string());
    Ok(id)
}

fn create_pair(dir: &Path, residents: i32, names: [&str; 2]) -> Result<(VoxelWorld, [Peer; 2])> {
    fs::create_dir(dir)?;
    let ids = [Uuid::new_v4(), Uuid::new_v4()];
    for (name, id) in names.into_iter().zip(ids) {
        write!(fs::File::create_new(dir.join(name))?, "{id}")?;
    }
    let (mut world, first) = room_for(residents, *ids[0].as_bytes());
    let second = join(&mut world, 2, *ids[1].as_bytes());
    Ok((world, [first, second]))
}

fn create(dir: &Path) -> Result<()> {
    let (mut w, _peers) = create_pair(dir, 18, ["trader.uuid", "builder.uuid"])?;
    for i in 1..18 {
        accept(&mut w, 1, resident(i));
    }
    let a = w.players.get_mut(&1).unwrap();
    a.character.body.position = TRADER;
    a.character.yaw = 0.;
    a.character.inventory.slots[9] = Some(stack("exa:plank", 3));
    let b = w.players.get_mut(&2).unwrap();
    b.character.body.position = BUILDER;
    b.character.yaw = 0.;
    b.character.pitch = -0.5;
    for (slot, (item, qty)) in b.character.inventory.slots[9..].iter_mut().zip(PARTS) {
        *slot = Some(stack(item, qty));
    }
    park(&mut w);
    w.save(&dir.join("world.bin"))?;
    Ok(())
}

fn identity(dir: &Path, name: &str) -> Result<[u8; 16]> {
    let text = fs::read_to_string(dir.join(name))?;
    let id = Uuid::parse_str(&text)?;
    ensure!(id.get_version_num() == 4 && id.to_string() == text);
    Ok(*id.as_bytes())
}

fn reopen(dir: &Path) -> Result<()> {
    let mut w = VoxelWorld::load(&dir.join("world.bin"))?;
    ensure!(w.mode == GameMode::Survival && w.saved_players.len() == 2);
    let _a = join(&mut w, 1, identity(dir, "trader.uuid")?);
    let _b = join(&mut w, 2, identity(dir, "builder.uuid")?);
    for (id, feet) in [(1, TRADER), (2, BUILDER)] {
        let p = &w.players[&id];
        ensure!(
            p.character.body.position == feet
                && p.character.life.generation == 1
                && p.character.inventory.revision == 0
        );
        let f = read(&mut w, id);
        ensure!(f.selection.is_none() && f.receipt.is_none() && f.vehicle_result.is_none());
    }
    ensure!(w.players[&1].character.inventory.slots[9] == Some(stack("exa:plank", 3)));
    for (s, (item, n)) in w.players[&2].character.inventory.slots[9..]
        .iter()
        .zip(PARTS)
    {
        ensure!(*s == Some(stack(item, n)));
    }
    let first = read(&mut w, 1).tracking;
    ensure!(first.total == 17 && first.rows.iter().map(|r| r.id).eq((1..=16).map(resident)));
    ensure!(first.next_after == Some(resident(16)));
    let tail = seek(&mut w, page(1, 1, first.next_after)).tracking;
    ensure!(
        tail.total == 17
            && tail.rows.len() == 1
            && tail.rows[0].id == resident(17)
            && tail.next_after.is_none()
    );
    ensure!(read(&mut w, 2).tracking.total == 0);
    ensure!(w.frontier.fleet.all().len() == 1);
    let car = w
        .frontier
        .fleet
        .get(VehicleId::new(1).unwrap())
        .context("Missing damaged vehicle")?;
    ensure!(car.state.pose.position() == PARK && car.revision == 2 && car.driver.is_none());
    ensure!(
        VehicleSlot::ALL.map(|slot| car.assembly.durability(slot))
            == [None, Some(85), None, None, None]
    );
    Ok(())
}

fn target() -> Result<PathBuf> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    ensure!(fs::symlink_metadata(&path)?.is_dir());
    Ok(path)
}

#[test]
fn workshop_roundtrip_preserves_supplies_claims_and_damage() -> Result<()> {
    let temp = tempfile::tempdir_in(target()?)?;
    let dir = temp.path().join("workshop");
    create(&dir)?;
    let before = fs::read(dir.join("world.bin"))?;
    ensure!(create(&dir).is_err());
    reopen(&dir)?;
    ensure!(before == fs::read(dir.join("world.bin"))?);
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_WORKSHOP_RUN for two isolated native clients"]
fn prepare_workshop() -> Result<()> {
    let id = run_number("EXA_WORKSHOP_RUN")?;
    let dir = target()?.join(format!("m9f-world-{id}"));
    create(&dir)?;
    reopen(&dir)?;
    eprintln!("Prepared workshop {id}: 18 residents, 17 claims, rear axle at 85");
    Ok(())
}
