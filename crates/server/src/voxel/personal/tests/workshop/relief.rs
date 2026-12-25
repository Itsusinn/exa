//! One unclaimed aid request, no trade supplies and an independent vehicle observer.
use super::*;

const VISITOR: [f32; 3] = [8.5, 7., 11.5];
const DRIVER: [f32; 3] = [14.75, 7., 16.5];

fn prepare(dir: &Path) -> Result<()> {
    let (mut w, _peers) = create_pair(dir, 1, ["trader.uuid", "builder.uuid"])?;
    let a = w.players.get_mut(&1).unwrap();
    a.character.body.position = VISITOR;
    a.character.yaw = 0.;
    a.character.pitch = 0.;
    let b = w.players.get_mut(&2).unwrap();
    b.character.body.position = DRIVER;
    b.character.yaw = std::f32::consts::FRAC_PI_2;
    b.character.pitch = -0.55;
    let id = contest::parked(&mut w, &[VISITOR, DRIVER]);
    w.save(&dir.join("world.bin"))?;
    let mut w = VoxelWorld::load(&dir.join("world.bin"))?;
    ensure!(w.mode == GameMode::Survival && w.saved_players.len() == 2);
    let _a = join(&mut w, 1, identity(dir, "trader.uuid")?);
    let _b = join(&mut w, 2, identity(dir, "builder.uuid")?);
    for (player, pos) in [(1, VISITOR), (2, DRIVER)] {
        let p = &w.players[&player];
        ensure!(p.character.body.position == pos && p.character.inventory.revision == 0);
        ensure!(!p
            .character
            .inventory
            .iter()
            .any(|e| e.item_id == "exa:plank"));
        let f = read(&mut w, player);
        ensure!(f.selection.is_none() && f.tracking.total == 0 && f.scores.valley_aid == 0);
    }
    ensure!(w.frontier.fleet.get(id).unwrap().revision == 6);
    Ok(())
}

#[test]
fn relief_has_no_private_claim_or_trade_supplies() -> Result<()> {
    let root = tempfile::tempdir_in(target()?)?;
    prepare(&root.path().join("relief"))
}

#[test]
#[ignore = "Requires a new EXA_RELIEF_RUN and two native participants"]
fn prepare_relief() -> Result<()> {
    let id = run_number("EXA_RELIEF_RUN")?;
    prepare(&target()?.join(format!("m9h-world-{id}")))?;
    eprintln!("Prepared relief {id}: one patrol, one posted request and a parked car");
    Ok(())
}
