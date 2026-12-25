//! Stage two independent sight lines to a parked pedal vehicle with a single plank.
use super::*;

const FEET: [[f32; 3]; 2] = [[14.75, 7., 16.5], [18.25, 7., 16.5]];
pub(super) const CAR: [f32; 3] = [16.5, 7., 16.5];
pub(super) const MOUNTS: [Option<u8>; 5] = [Some(100), Some(100), Some(100), None, Some(100)];

fn stage(dir: &Path) -> Result<()> {
    fs::create_dir(dir)?;
    let ids = [Uuid::new_v4(), Uuid::new_v4()];
    for (name, id) in ["alice.uuid", "bob.uuid"].into_iter().zip(ids) {
        write!(fs::File::create_new(dir.join(name))?, "{id}")?;
    }
    let (mut w, _a) = room_for(1, *ids[0].as_bytes());
    let _b = join(&mut w, 2, *ids[1].as_bytes());
    for (id, pos) in [1, 2].into_iter().zip(FEET) {
        let p = w.players.get_mut(&id).unwrap();
        p.character.body.position = pos;
        p.character.yaw = (CAR[0] - pos[0]).atan2(pos[2] - CAR[2]);
        p.character.pitch = -0.55;
    }
    let id = parked(&mut w, &FEET);
    let file = dir.join("world.bin");
    w.save(&file)?;
    let mut w = VoxelWorld::load(&file)?;
    ensure!(w.saved_players.len() == 2 && w.mode == GameMode::Survival);
    let _a = join(&mut w, 1, identity(dir, "alice.uuid")?);
    let _b = join(&mut w, 2, identity(dir, "bob.uuid")?);
    for (id, pos) in [1, 2].into_iter().zip(FEET) {
        let p = &w.players[&id];
        ensure!(p.character.body.position == pos && p.character.inventory.revision == 0);
        ensure!(!p
            .character
            .inventory
            .iter()
            .any(|e| e.item_id == "exa:plank"));
    }
    let v = w.frontier.fleet.get(id).context("Missing parked car")?;
    ensure!(
        id.get() == 1 && v.state.pose.position() == CAR && v.revision == 6 && v.driver.is_none()
    );
    for (operator, feet) in [1, 2].into_iter().zip(FEET) {
        let near = w
            .vehicle_neighbors(feet, operator, Some(id))
            .map_err(|_| anyhow::anyhow!("Missing access geometry"))?;
        let scene = near.view(&w.terrain);
        ensure!(
            scene.access(v.state.pose, feet).is_ok(),
            "Seat unreachable from {feet:?}"
        );
        ensure!(scene.access(v.state.pose, [15.5, 7., 19.5]).is_err());
    }
    ensure!(VehicleSlot::ALL.map(|s| v.assembly.durability(s)) == MOUNTS);
    ensure!(v.cargo[..8].iter().all(Option::is_none) && v.cargo[8] == Some(stack("exa:plank", 1)));
    Ok(())
}

pub(super) fn parked(w: &mut VoxelWorld, feet: &[[f32; 3]]) -> VehicleId {
    let fleet = &mut w.frontier.fleet;
    let id = fleet
        .create(VehiclePose::new(CAR, 0.).unwrap(), &w.terrain, feet)
        .unwrap();
    for slot in VehicleSlot::ALL {
        if slot == VehicleSlot::Engine {
            continue;
        }
        let v = fleet.get(id).unwrap();
        let mut assembly = v.assembly;
        assembly
            .install(v.service_context(), slot, slot.part())
            .unwrap();
        fleet
            .replace(id, v.revision, Change::Service(assembly), &w.terrain, feet)
            .unwrap();
    }
    let v = fleet.get(id).unwrap();
    fleet
        .replace(
            id,
            v.revision,
            Change::Deposit {
                slot: 8,
                item: stack("exa:plank", 1),
            },
            &w.terrain,
            feet,
        )
        .unwrap();
    id
}

#[test]
fn contest_starts_with_one_plank_and_two_empty_claims() -> Result<()> {
    let temp = tempfile::tempdir_in(target()?)?;
    let dir = temp.path().join("contest");
    stage(&dir)?;
    ensure!(stage(&dir).is_err());
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_CARGO_RUN for two independent clients"]
fn prepare_contest() -> Result<()> {
    let value = std::env::var("EXA_CARGO_RUN")?;
    let id = value.parse::<i64>()?;
    ensure!(id > 0 && value == id.to_string());
    stage(&target()?.join(format!("m9g-world-{id}")))?;
    eprintln!("Prepared cargo contest {id}: vehicle 1 v6, slot 9, one plank");
    Ok(())
}
