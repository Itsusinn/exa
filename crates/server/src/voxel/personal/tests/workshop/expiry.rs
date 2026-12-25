//! Cross the fourth caravan and a claimed deadline on the same authority tick.
use super::*;
use exa_model::{
    relief::{COOLDOWN_TICKS, DELIVERY_TICKS},
    time::TICKS_PER_SECOND,
};

fn seed(dir: &Path) -> Result<()> {
    fs::create_dir(dir)?;
    let ids = [Uuid::new_v4(), Uuid::new_v4()];
    for (file, id) in ["owner.uuid", "witness.uuid"].into_iter().zip(ids) {
        write!(fs::File::create_new(dir.join(file))?, "{id}")?;
    }
    let (mut w, _a) = room_for(1, *ids[0].as_bytes());
    let _b = join(&mut w, 2, *ids[1].as_bytes());
    accept(&mut w, 1, resident(0));
    let a = w.players.get_mut(&1).unwrap();
    a.character.body.position = TRADER;
    a.character.yaw = 0.;
    w.players.get_mut(&2).unwrap().character.body.position = BUILDER;
    while w.clock.elapsed_ticks() < DELIVERY_TICKS - 12 * TICKS_PER_SECOND {
        w.advance_calendar()?;
    }
    let panel = w.community_panel(1).context("Missing owner quote")?;
    ensure!(panel.stock.bandages == 11 && panel.serial == 1);
    w.save(&dir.join("world.bin"))?;
    Ok(())
}

fn reopen(dir: &Path) -> Result<(VoxelWorld, [Peer; 2])> {
    let mut w = VoxelWorld::load(&dir.join("world.bin"))?;
    ensure!(w.mode == GameMode::Survival && w.saved_players.len() == 2);
    let peers = [
        join(&mut w, 1, identity(dir, "owner.uuid")?),
        join(&mut w, 2, identity(dir, "witness.uuid")?),
    ];
    for id in 1..=2 {
        let f = read(&mut w, id);
        ensure!(f.selection.is_none() && f.receipt.is_none() && f.tracking.request_id == 0);
        ensure!(f.tracking.total == u32::from(id == 1) && f.scores.valley_aid == 0);
    }
    ensure!(read(&mut w, 1).tracking.rows[0].deadline == DELIVERY_TICKS);
    Ok((w, peers))
}

#[test]
fn late_delivery_at_caravan_cannot_consume_goods_or_charge_twice() -> Result<()> {
    let temp = tempfile::tempdir_in(target()?)?;
    let dir = temp.path().join("expiry");
    seed(&dir)?;
    ensure!(seed(&dir).is_err());
    let (mut w, _peers) = reopen(&dir)?;
    while w.clock.elapsed_ticks() < DELIVERY_TICKS - 1 {
        w.advance_calendar()?;
    }
    let quote = view(&mut w, 1, resident(0));
    let bag = w.players[&1].character.inventory.clone();
    ensure!(quote.stock.bandages == 11 && quote.scores.valley_aid == 0);
    w.advance_calendar()?;
    for _ in 0..2 {
        command(
            &mut w,
            1,
            Action::Deliver {
                panel: quote.key,
                serial: quote.serial,
                expected_inventory_revision: bag.revision,
            },
            false,
        );
        ensure!(w.players[&1].character.inventory == bag);
        // The fourth caravan supplies one bandage and emergency aid consumes one.
        let fresh = view(&mut w, 1, resident(0));
        ensure!(
            fresh.stock.bandages == 11 && fresh.stock.drinks == 0 && fresh.scores.valley_aid == -1
        );
        ensure!(
            matches!(fresh.phase,exa_protocol::community::Phase::Waiting{ready_at} if ready_at == DELIVERY_TICKS+COOLDOWN_TICKS)
        );
        ensure!(read(&mut w, 1).tracking.total == 0 && read(&mut w, 2).scores.valley_aid == 0);
    }
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_EXPIRY_RUN and two isolated native clients"]
fn prepare_expiry() -> Result<()> {
    let value = std::env::var("EXA_EXPIRY_RUN")?;
    let id = value.parse::<i64>()?;
    ensure!(id > 0 && value == id.to_string());
    let dir = target()?.join(format!("r10-expiry-{id}"));
    seed(&dir)?;
    let (w, _peers) = reopen(&dir)?;
    eprintln!(
        "Expiry checkpoint {id} tick={} deadline={DELIVERY_TICKS}",
        w.clock.elapsed_ticks()
    );
    Ok(())
}
