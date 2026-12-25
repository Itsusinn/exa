use super::*;
use exa_model::{community::Bundle, relief::Character};
use exa_simulation::barter;
use std::fs;

const CLINIC: u32 = 0x827e_c7f6;
const WEST: u32 = 0x837e_c7fc;

fn visit(w: &mut VoxelWorld, id: u32) -> Panel {
    let f = facts(w, id);
    let [x, y, z] = f.end;
    let feet = [x as f32 + 0.5, y as f32, z as f32 + 0.5];
    face(w, 1, feet, id);
    let p = &w.players[&1];
    let data = w.resident_local(id).unwrap();
    let local = data.local(&w.terrain);
    let hit = Sight::new(
        local.grid,
        f.position,
        local.players,
        local.others,
        local.vehicles,
    )
    .unwrap()
    .target_distance(1, p.character.yaw, p.character.pitch)
    .unwrap();
    println!(
        "seed={} resident={id:#x} at={:?} visitor={feet:?} yaw={} pitch={} hit={hit}",
        w.world_seed, f.position, p.character.yaw, p.character.pitch
    );
    open(w, 1, id)
}

fn count(bag: &PlayerInventory, good: Good) -> i64 {
    bag.iter()
        .filter(|e| e.item_id == good.item_id())
        .map(|e| i64::from(e.quantity))
        .sum()
}

// Check the preview against independent world facts, down to each good in
// the actual inventory and the resident ledger, after a public command.
fn exchange(w: &mut VoxelWorld, id: u32, view: Panel, offer: Option<Trade>) -> Panel {
    let before = w.players[&id].character.inventory.clone();
    let revision = before.revision;
    let (choice, action) = match offer {
        Some(o) => (barter::Choice::Trade(o.into()), trade(view, o, revision)),
        None => (
            barter::Choice::Deliver {
                serial: view.serial,
            },
            deliver(view, revision),
        ),
    };
    let tick = w.clock.elapsed_ticks();
    let (ledger, actor) = view.preview_at(tick).unwrap();
    let terms = barter::Request {
        choice,
        expected_revision: revision,
    }
    .preview(tick, ledger, actor, &before, w.registry)
    .unwrap();
    send(w, id, action, true);
    let fresh = panel(w, id);
    assert_ne!(view.key.token, fresh.key.token);
    assert_eq!(view.key.revision + 1, fresh.key.revision);
    let p = &w.players[&id];
    let after = &p.character.inventory;
    assert_eq!(after.revision, revision + 1);
    assert_eq!(after.slots[0], before.slots[0]);
    let owner = Character::new(p.profile.uuid.unwrap(), p.character.life.generation).unwrap();
    let real = w
        .frontier
        .roster
        .as_mut()
        .unwrap()
        .panel(w.clock, view.key.id, owner)
        .unwrap();
    assert_eq!(
        Panel::from_ledger(fresh.key, real.ledger, real.actor).unwrap(),
        fresh
    );
    for good in Good::ALL {
        let units = |b: Bundle| {
            if b.good == good {
                i64::from(b.quantity.get())
            } else {
                0
            }
        };
        let paid = units(terms.player_pays) - units(terms.player_receives);
        assert_eq!(count(&before, good) - count(after, good), paid);
        assert_eq!(
            i64::from(real.ledger.fields().stock.count(good))
                - i64::from(ledger.fields().stock.count(good)),
            paid
        );
    }
    println!("resident={:#x} visitor={id} action={action:?} bag={revision}->{} paid={:?} received={:?} stock={:?}->{:?} scores={:?}",view.key.id,after.revision,terms.player_pays,terms.player_receives,view.stock,fresh.stock,fresh.scores);
    fresh
}

#[test]
fn both_published_factions_trade_deliver_and_unlock_only_their_own_discount() {
    for (home, target, faction) in [
        ([-20, -10], CLINIC, Faction::ValleyAid),
        ([-20, -4], WEST, Faction::RoadCrew),
    ] {
        let mut w = VoxelWorld::new(SEED).unwrap();
        w.mode = GameMode::Survival;
        let _peer = login(&mut w, 1);
        assert!(!w.terrain.has_column(home));
        w.ensure_column(home).unwrap();
        assert_eq!(facts(&w, target).identity.faction, faction);
        supply(&mut w, 1, faction);
        let initial = count(&w.players[&1].character.inventory, faction.specialty());
        let first = visit(&mut w, target);
        let locked = trade(
            first,
            Trade::Trusted,
            w.players[&1].character.inventory.revision,
        );
        send(&mut w, 1, locked, false);
        assert!(
            w.community_receipt(1).unwrap().message.contains("信任"),
            "Missing trust requirement"
        );
        assert_eq!(panel(&mut w, 1), first);
        let posted = exchange(&mut w, 1, first, Some(Trade::Basic));
        send(&mut w, 1, accept(posted), true);
        let mine = panel(&mut w, 1);
        assert!(matches!(
            mine.phase,
            Phase::Active {
                holder: Holder::Mine { .. },
                ..
            }
        ));
        let paid = exchange(&mut w, 1, mine, None);
        let scores = paid.scores;
        assert_eq!(
            (scores.valley_aid, scores.road_crew),
            if target == CLINIC { (1, 0) } else { (0, 1) }
        );
        let discounted = exchange(&mut w, 1, paid, Some(Trade::Trusted));
        assert_eq!(discounted.scores, scores);
        assert_eq!(
            count(&w.players[&1].character.inventory, faction.specialty()),
            initial + 4
        );
    }
}

#[test]
fn real_town_v29_persists_bag_stocks_claim_and_standing_without_the_session() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c4b2-validation/worlds");
    fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    let path = dir.path().join("world3d.bin");
    let mut w = VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap();
    assert_eq!(w.world_seed, SEED);
    let _peer = login(&mut w, 1);
    for home in [[-20, -10], [-20, -4]] {
        assert!(!w.terrain.has_column(home));
        w.ensure_column(home).unwrap();
    }
    supply(&mut w, 1, Faction::ValleyAid);
    w.players.get_mut(&1).unwrap().character.inventory.slots[12] = Some(stack(Good::Ration, 2));
    let view = visit(&mut w, CLINIC);
    let posted = exchange(&mut w, 1, view, Some(Trade::Basic));
    send(&mut w, 1, accept(posted), true);
    let mine = panel(&mut w, 1);
    let paid = exchange(&mut w, 1, mine, None);
    let west = visit(&mut w, WEST);
    send(&mut w, 1, accept(west), true);
    let claim = panel(&mut w, 1);
    let bag = w.players[&1].character.inventory.clone();
    let snapshot = w.frontier_snapshot().unwrap();
    w.save(&path).unwrap();
    drop(w);
    let bytes = fs::read(&path).unwrap();
    assert!(bytes.starts_with(b"DNG3D001"));
    let manifest: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
    assert_eq!(manifest.version, 29);
    let mut w = VoxelWorld::open_or_create(&path, GameMode::Sandbox).unwrap();
    assert_eq!(w.mode, GameMode::Survival);
    assert_eq!(w.frontier_snapshot().unwrap(), snapshot);
    let _again = login(&mut w, 1);
    assert_eq!(w.players[&1].character.inventory.slots, bag.slots);
    assert_eq!(w.players[&1].character.inventory.selected, bag.selected);
    assert!(w.community_receipt(1).is_none() && w.community_panel(1).is_none());
    let owner = Character::new([1; 16], 1).unwrap();
    assert_eq!(roster(&w).pending(owner).collect::<Vec<_>>(), [WEST]);
    let fresh = visit(&mut w, WEST);
    assert_ne!(fresh.key.token, claim.key.token);
    assert_eq!(fresh.stock, claim.stock);
    assert_eq!(fresh.phase, claim.phase);
    assert_eq!(fresh.scores, paid.scores);
    let old = deliver(claim, w.players[&1].character.inventory.revision);
    send(&mut w, 1, old, false);
    let done = exchange(&mut w, 1, fresh, None);
    assert_eq!((done.scores.valley_aid, done.scores.road_crew), (1, 1));
    assert_eq!(roster(&w).pending(owner).count(), 0);
    assert_eq!(visit(&mut w, CLINIC).stock, paid.stock);
}

fn pair() -> (VoxelWorld, u32, [Peer; 2]) {
    let (mut w, target, one) = room(None);
    let two = login(&mut w, 2);
    face(&mut w, 2, [-20., 15., -8.5], target);
    for id in [1, 2] {
        supply(&mut w, id, Faction::ValleyAid);
    }
    (w, target, [one, two])
}

#[test]
fn last_unreserved_bandage_has_one_buyer_and_one_debit() {
    let (mut w, target, _peers) = pair();
    let mut a = open(&mut w, 1, target);
    let totals = |world: &VoxelWorld, view: Panel| {
        let stock = view.preview_at(view.tick).unwrap().0.fields().stock;
        Good::ALL.map(|good| {
            count(&world.players[&1].character.inventory, good)
                + count(&world.players[&2].character.inventory, good)
                + i64::from(stock.count(good))
        })
    };
    let initial = totals(&w, a);
    for _ in 0..5 {
        a = exchange(&mut w, 1, a, Some(Trade::Basic));
    }
    assert_eq!(a.stock.bandages, 3);
    let b = open(&mut w, 2, target);
    let second = trade(b, Trade::Basic, w.players[&2].character.inventory.revision);
    let winner = exchange(&mut w, 1, a, Some(Trade::Basic));
    assert_eq!(winner.stock.bandages, 2);
    send(&mut w, 2, second, false);
    assert!(
        w.community_receipt(2).unwrap().message.contains("失效"),
        "Missing expired trade warning"
    );
    let refreshed = panel(&mut w, 2);
    assert_eq!(refreshed.stock, winner.stock);
    send(&mut w, 2, trade(refreshed, Trade::Basic, 0), false);
    assert!(
        w.community_receipt(2).unwrap().message.contains("预留"),
        "Missing reservation warning"
    );
    assert_eq!(panel(&mut w, 1), winner);

    // The notice expires before the first supply. Race again, this time for
    // the very last item, with no outstanding reservation.
    while w.clock.elapsed_ticks() < exa_model::relief::OFFER_TICKS {
        w.advance_calendar().unwrap();
    }
    let released = panel(&mut w, 1);
    assert!(matches!(released.phase, Phase::Waiting { .. }));
    let last = exchange(&mut w, 1, released, Some(Trade::Basic));
    let contender = panel(&mut w, 2);
    assert_eq!(contender.stock.bandages, 1);
    let empty = exchange(&mut w, 2, contender, Some(Trade::Basic));
    assert_eq!(empty.stock.bandages, 0);
    let stale = trade(
        last,
        Trade::Basic,
        w.players[&1].character.inventory.revision,
    );
    send(&mut w, 1, stale, false);
    assert_eq!(panel(&mut w, 1).stock, empty.stock);
    assert_eq!(totals(&w, empty), initial);
}

#[test]
fn only_one_claimant_can_receive_payment_and_replay_cannot_pay_twice() {
    let (mut w, target, _peers) = pair();
    let a = open(&mut w, 1, target);
    assert!(w.community_receipt(2).is_none() && w.community_panel(2).is_none());
    let b = open(&mut w, 2, target);
    assert_ne!(a.key.token, b.key.token);
    send(&mut w, 2, accept(a), false);
    assert_eq!(panel(&mut w, 2), b);
    send(&mut w, 1, accept(a), true);
    send(&mut w, 2, accept(b), false);
    let other = panel(&mut w, 2);
    assert!(matches!(
        other.phase,
        Phase::Active {
            holder: Holder::Other { .. },
            ..
        }
    ));
    send(&mut w, 2, deliver(other, 0), false);
    assert!(
        w.community_receipt(2).unwrap().message.contains("他人"),
        "Missing competing claimant warning"
    );
    let mine = panel(&mut w, 1);
    let retry = request(&w, 1, deliver(mine, 0));
    let paid = exchange(&mut w, 1, mine, None);
    let bag = w.players[&1].character.inventory.clone();
    let receipt = w.community_receipt(1).cloned();
    w.community_command(1, retry);
    assert_eq!(w.community_receipt(1), receipt.as_ref());
    assert_eq!(panel(&mut w, 1), paid);
    send(&mut w, 1, deliver(mine, 1), false);
    assert_eq!(w.players[&1].character.inventory, bag);
    assert_eq!(panel(&mut w, 2).scores.valley_aid, 0);
}

#[test]
fn stale_inventory_revision_and_full_bag_leave_both_sides_unchanged() {
    let (mut w, target, _peer) = room(None);
    supply(&mut w, 1, Faction::ValleyAid);
    let first = open(&mut w, 1, target);
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    bag.revision += 1;
    send(&mut w, 1, trade(first, Trade::Basic, 0), false);
    assert!(
        w.community_receipt(1).unwrap().message.contains("背包"),
        "Missing inventory warning"
    );
    assert_eq!(panel(&mut w, 1), first);
    send(&mut w, 1, accept(first), true);
    let mine = panel(&mut w, 1);
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    bag.slots[1..].fill(Some(stack(Good::Plank, 1)));
    bag.slots[5] = Some(stack(Good::Drink, 3));
    bag.slots[7] = Some(stack(Good::Bandage, 63));
    bag.revision += 1;
    send(&mut w, 1, deliver(mine, 1), false);
    assert!(
        w.community_receipt(1).unwrap().message.contains("背包"),
        "Missing retry inventory warning"
    );
    send(&mut w, 1, deliver(mine, 2), false);
    assert!(
        w.community_receipt(1).unwrap().message.contains("空间"),
        "Missing inventory space warning"
    );
    assert_eq!(panel(&mut w, 1), mine);
}
