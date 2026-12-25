//! Independent server audit of the closed v29 desktop runs. Never advance the clock.
use super::*;
use std::collections::BTreeMap;

struct Stopped {
    dir: PathBuf,
    world: VoxelWorld,
    _locks: Vec<fs::File>,
}

impl Stopped {
    fn read(key: &str, prefix: &str, keys: &[&str]) -> Result<Self> {
        Self::read_with_fleet(key, prefix, keys, 1)
    }

    fn read_with_fleet(key: &str, prefix: &str, keys: &[&str], vehicles: usize) -> Result<Self> {
        Self::open(Self::directory(key, prefix)?, "world.bin", keys, vehicles)
    }

    fn directory(key: &str, prefix: &str) -> Result<PathBuf> {
        let raw = std::env::var(key)?;
        let n = raw.parse::<i64>()?;
        ensure!(n > 0 && raw == n.to_string());
        let dir = target()?.join(format!("{prefix}-{n}"));
        ensure!(fs::symlink_metadata(&dir)?.is_dir());
        Ok(dir)
    }

    fn open(dir: PathBuf, world_file: &str, keys: &[&str], vehicles: usize) -> Result<Self> {
        ensure!(fs::symlink_metadata(&dir)?.is_dir());
        let mut locks = vec![];
        let lock_name = format!("{world_file}.lock");
        for name in std::iter::once(lock_name.as_str()).chain(keys.iter().copied()) {
            let path = dir.join(name);
            ensure!(fs::symlink_metadata(&path)?.is_file());
            let f = fs::File::open(path)?;
            ensure!(f.metadata()?.len() == 0);
            f.try_lock().context("Checkpoint in use")?;
            locks.push(f);
        }
        let path = dir.join(world_file);
        let bytes = fs::read(&path)?;
        ensure!(bytes.starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
        let m: Save = rmp_serde::from_slice(&bytes[8..])?;
        ensure!(
            m.version == 29
                && regions::WORLD_VERSION == 29
                && m.mode == Some(GameMode::Survival)
                && m.seed == SEED
        );
        let world = VoxelWorld::load(&path)?;
        ensure!(world.saved_players.len() == keys.len() && world.players.is_empty());
        ensure!(world.frontier.fleet.all().len() == vehicles && fs::read(&path)? == bytes);
        Ok(Self {
            dir,
            world,
            _locks: locks,
        })
    }

    fn bag(
        &self,
        id: [u8; 16],
        supplies: &[(&str, u32)],
        bandages: u32,
    ) -> Result<PlayerInventory> {
        let player = self
            .world
            .saved_players
            .get(&id)
            .context("Missing saved player")?;
        let (_, bag) = player.restore()?;
        let mut actual = BTreeMap::new();
        for item in bag.slots.iter().flatten() {
            *actual.entry(item.item_id.as_str()).or_insert(0u32) += item.quantity;
        }
        let mut expected = BTreeMap::from([
            ("exa:crowbar", 1),
            ("exa:ration", 2),
            ("exa:drinking_water", 2),
            ("exa:bandage", bandages),
        ]);
        expected.extend(supplies.iter().copied());
        expected.retain(|_, n| *n != 0);
        ensure!(actual == expected, "Saved inventory mismatch");
        Ok(bag)
    }

    fn car(&self, id: u64) -> Result<()> {
        let v = self
            .world
            .frontier
            .fleet
            .get(VehicleId::new(id).unwrap())
            .context("Missing pedal vehicle")?;
        ensure!(
            v.driver.is_none()
                && v.cargo.iter().all(Option::is_none)
                && v.assembly.fuel_millijoules() == 0
        );
        ensure!(
            VehicleSlot::ALL.map(|slot| v.assembly.durability(slot))
                == [Some(100), Some(100), Some(100), None, None]
        );
        ensure!(self.world.frontier.fleet.snapshot().next_id == id + 1);
        Ok(())
    }
}

#[test]
#[ignore = "Read only after a successful rescue_pair run"]
fn stopped_rescue() -> Result<()> {
    let mut save = Stopped::read_with_fleet(
        "EXA_RESCUE_RUN",
        "m9j-world",
        &["alice.uuid.lock", "bob.uuid.lock"],
        0,
    )?;
    let owner = identity(&save.dir, "alice.uuid")?;
    let helper = identity(&save.dir, "bob.uuid")?;
    ensure!(owner != helper);
    let [first, mut other]: [PlayerInventory; 2] =
        rmp_serde::from_slice(&fs::read(save.dir.join("inventory.mpk"))?)?;
    let w = &mut save.world;
    let _a = join(w, 1, owner);
    let _b = join(w, 2, helper);
    for (id, generation) in [(1, 2), (2, 1)] {
        let p = &w.players[&id];
        let s = w.survival_view(p).context("Missing survival view")?;
        ensure!(s.life.generation == generation && p.character.hp == 100);
        ensure!(s.life.died_at.is_none() && s.death_cause.is_none() && s.remains.is_empty());
    }
    let tool = w.players[&1].character.inventory.slots[0].clone();
    ensure!(tool != first.slots[0] && tool != other.slots[0]);
    ensure!(tool
        .as_ref()
        .is_some_and(|v| v.item_id == "exa:crowbar" && v.instance.is_some()));
    let mut expected = first.slots;
    expected[3] = expected[0].take();
    expected[0] = tool;
    for (slot, qty) in [(1, 3), (2, 4), (8, 4)] {
        expected[slot].as_mut().unwrap().quantity = qty;
    }
    other.slots[1].as_mut().unwrap().quantity += 1;
    ensure!(
        w.players[&1].character.inventory.slots == expected
            && w.players[&2].character.inventory.slots == other.slots
    );
    eprintln!("Restored generations 2 and 1, all 72 slots, both original tools and one new tool");
    Ok(())
}

#[test]
#[ignore = "Read only after a successful native_relief run"]
fn stopped_relief() -> Result<()> {
    let save = Stopped::read(
        "EXA_RELIEF_RUN",
        "m9h-world",
        &["trader.uuid.lock", "builder.uuid.lock"],
    )?;
    let visitor = identity(&save.dir, "trader.uuid")?;
    let driver = identity(&save.dir, "builder.uuid")?;
    ensure!(visitor != driver);
    save.bag(visitor, &[("exa:drinking_water", 0)], 4)?;
    save.bag(driver, &[], 2)?;
    let w = &save.world;
    let roster = w.frontier.roster.as_ref().context("Missing settlement")?;
    for (id, score) in [(visitor, 1), (driver, 0)] {
        let owner = roster.check_life(id, w.survival.lives[&id]).unwrap();
        ensure!(roster.pending(owner).next().is_none());
        let rep = roster
            .standing(owner)
            .context("Missing reputation")?
            .reputation;
        ensure!(rep.score(Faction::ValleyAid) == score && rep.score(Faction::RoadCrew) == 0);
    }
    let snap = roster.snapshot(w.clock, &w.survival.lives).unwrap();
    let [row] = snap.residents.as_slice() else {
        anyhow::bail!("Expected a single aid resident")
    };
    ensure!(row.serial == 1 && row.patrol.identity.network_id == resident(0));
    let stock = Stock::from_fields(row.faction_id, row.stock).unwrap();
    ensure!(stock.count(Good::Drink) == 2 && stock.count(Faction::ValleyAid.specialty()) == 6);
    let exa_model::relief::Phase::Waiting { ready_at } = row.phase else {
        anyhow::bail!("Claim still active")
    };
    ensure!(ready_at > snap.as_of && ready_at <= snap.as_of + 900);
    let car = w.frontier.fleet.all().next().unwrap();
    ensure!(
        car.id.get() == 1
            && car.driver.is_none()
            && car.state.speed_mm_s() == 0
            && car.revision > 8
    );
    ensure!(
        car.cargo[..8].iter().all(Option::is_none) && car.cargo[8] == Some(stack("exa:plank", 1))
    );
    ensure!(VehicleSlot::ALL.map(|s| car.assembly.durability(s)) == contest::MOUNTS);
    let pos = car.state.pose.position();
    ensure!(pos[0] == 16.5 && pos[1] == 7. && pos[2] < 16.3);
    eprintln!("Relief audit passed: two drinks delivered, six bandages in stock, only visitor gained reputation, cooldown until {ready_at}, parked at {pos:?}");
    Ok(())
}

#[test]
#[ignore = "Read only after a successful two-process cargo_race run"]
fn stopped_cargo() -> Result<()> {
    let save = Stopped::read(
        "EXA_CARGO_RUN",
        "m9g-world",
        &["alice.uuid.lock", "bob.uuid.lock"],
    )?;
    let live = save.dir.join("live");
    ensure!(fs::symlink_metadata(&live)?.is_dir());
    let alice = identity(&save.dir, "alice.uuid")?;
    let bob = identity(&save.dir, "bob.uuid")?;
    ensure!(alice != bob);
    let plank = [("exa:plank", 1)];
    let mut claims = 0;
    let mut drivers = 0;
    let car = save.world.frontier.fleet.all().next().unwrap();
    let pos = car.state.pose.position();
    ensure!(car.id.get() == 1 && save.world.frontier.fleet.snapshot().next_id == 2);
    ensure!(car.revision > 9 && car.driver.is_none() && car.state.speed_mm_s() == 0);
    ensure!(car.cargo.iter().all(Option::is_none) && car.assembly.fuel_millijoules() == 0);
    ensure!(
        pos[0] == contest::CAR[0] && pos[1] == contest::CAR[1] && pos[2] < contest::CAR[2] - 0.2
    );
    ensure!(VehicleSlot::ALL.map(|s| car.assembly.durability(s)) == contest::MOUNTS);
    for (name, id) in [("alice", alice), ("bob", bob)] {
        let dir = live.join(name);
        ensure!(fs::symlink_metadata(&dir)?.is_dir());
        let path = dir.join("report.json");
        let meta = fs::symlink_metadata(&path)?;
        ensure!(meta.is_file() && meta.len() <= 1024);
        let (player, won, boarded, driver, anchor, revision): (
            u32,
            bool,
            bool,
            u32,
            [f32; 3],
            u64,
        ) = serde_json::from_slice(&fs::read(path)?)?;
        ensure!(won == live.join(format!("{name}-won-plank")).try_exists()?);
        ensure!(revision == car.revision && anchor == pos && boarded == (player == driver));
        save.bag(id, if won { &plank } else { &[] }, 2)?;
        claims += usize::from(won);
        drivers += usize::from(boarded);
    }
    ensure!(claims == 1 && drivers == 1);
    let e = save.world.frontier.energy;
    ensure!(e.loaded_mj() == 0 && e.discarded_mj() == 0 && e.driven_mj() == 0);
    eprintln!(
        "Cargo audit passed: one plank issued, one driver, empty box, parked at {pos:?} v{}",
        car.revision
    );
    Ok(())
}

#[test]
#[ignore = "Read only after a successful native_workshop run"]
fn stopped_workshop() -> Result<()> {
    let save = Stopped::read(
        "EXA_WORKSHOP_RUN",
        "m9f-world",
        &["trader.uuid.lock", "builder.uuid.lock"],
    )?;
    let a = identity(&save.dir, "trader.uuid")?;
    let b = identity(&save.dir, "builder.uuid")?;
    ensure!(a != b);
    let w = &save.world;
    let roster = w
        .frontier
        .roster
        .as_ref()
        .context("Missing saved residents")?;
    let owner = |id| roster.check_life(id, w.survival.lives[&id]).unwrap();
    ensure!(
        roster.pending(owner(a)).eq((1..18).map(resident))
            && roster.pending(owner(b)).next().is_none()
    );
    save.bag(a, &[], 3)?;
    save.bag(
        b,
        &[
            ("exa:plank", 2),
            ("exa:vehicle/cargo_box", 1),
            ("exa:vehicle/engine", 1),
            ("exa:vehicle/axle", 1),
            ("exa:vehicle/frame", 1),
        ],
        2,
    )?;
    save.car(2)?;
    ensure!(w.frontier.fleet.all().next().unwrap().revision == 13);
    let e = w.frontier.energy;
    ensure!(e.loaded_mj() == 60_000_000 && e.discarded_mj() == 60_000_000 && e.driven_mj() == 0);
    eprintln!("Workshop audit passed: 17 private claims, exact bags, only vehicle 2 v13, fuel loaded and discarded 60000000 mJ");
    Ok(())
}

#[test]
#[ignore = "Read only after successful natural_crafting"]
fn stopped_practice() -> Result<()> {
    use exa_model::progression::Skill;
    let dir = Stopped::directory("EXA_PRACTICE_RUN", "m9o-world")?.join("survival");
    let mut save = Stopped::open(dir, "world3d.bin", &["1.uuid.lock"], 0)?;
    let raw = fs::read_to_string(save.dir.join("1.uuid"))?;
    let id = Uuid::parse_str(raw.strip_suffix('\n').context("Missing line feed")?)?;
    ensure!(raw == format!("{id}\n") && !id.is_nil());
    let bag = save.bag(
        *id.as_bytes(),
        &[
            ("exa:grass", 1),
            ("exa:dirt", 3),
            ("exa:stone", 1),
            ("exa:plank", 8),
            ("exa:craft/stone_knife", 1),
            ("exa:craft/stone_hammer", 1),
            ("exa:chest", 1),
            ("exa:furniture/shelf", 1),
        ],
        2,
    )?;
    let mut ids = std::collections::BTreeSet::new();
    for (key, wear) in [
        ("exa:crowbar", 60),
        ("exa:craft/stone_knife", 24),
        ("exa:craft/stone_hammer", 34),
    ] {
        let t = bag
            .slots
            .iter()
            .flatten()
            .find(|s| s.item_id == key)
            .and_then(|s| s.instance)
            .context("Missing saved tool")?;
        ensure!(t.uuid != [0; 16] && ids.insert(t.uuid) && t.durability == wear);
    }
    let w = &mut save.world;
    let _peer = join(w, 1, *id.as_bytes());
    let p = &w.players[&1];
    ensure!(
        p.character.progression.generation() == 1
            && p.character.progression.profession().is_none()
            && p.character.inventory.slots == bag.slots
    );
    ensure!(
        [Skill::Carpentry, Skill::FirstAid, Skill::Mechanics]
            .map(|s| p.character.progression.experience(s))
            == [24, 0, 2]
    );
    ensure!(p
        .character
        .body
        .position
        .into_iter()
        .zip([40.54, 19., 26.54])
        .all(|(a, b)| (a - b).abs() < 0.05));
    let recess = [40, 20, 25];
    ensure!(!w.containers.contains_key(&recess));
    for cell in (19..=31).map(|y| [40, y, 26]).chain([recess, [41, 20, 26]]) {
        ensure!(w.terrain.get(cell) == AIR, "Unexpected block at {cell:?}");
    }
    ensure!(w.terrain.solid([40, 20, 24]) && w.terrain.solid([40, 18, 26]));
    eprintln!("Natural crafting audit passed, 15 mined cells, no chest at recess, 3 tools, hammer 34/40, XP 24/0/2");
    Ok(())
}

#[test]
#[ignore = "Read only after a successful natural_provisions run"]
fn stopped_provisions() -> Result<()> {
    provisions(
        Stopped::directory("EXA_NEEDS_RUN", "m9p-world")?.join("survival"),
        false,
    )
}

#[test]
#[ignore = "Read only after a successful natural_first_aid run"]
fn stopped_aid() -> Result<()> {
    provisions(
        Stopped::directory("EXA_AID_RUN", "m9r-world")?.join("survival"),
        true,
    )
}

#[test]
#[ignore = "Read only after a successful natural_succession run"]
fn stopped_legacy() -> Result<()> {
    let dir = Stopped::directory("EXA_LEGACY_RUN", "m9s-world")?.join("survival");
    let mut save = Stopped::open(dir, "world3d.bin", &["1.uuid.lock"], 0)?;
    let raw = fs::read_to_string(save.dir.join("1.uuid"))?;
    let id = Uuid::parse_str(raw.strip_suffix('\n').context("Missing line feed")?)?;
    ensure!(raw == format!("{id}\n") && !id.is_nil());
    let bag = save.bag(
        *id.as_bytes(),
        &[
            ("exa:crowbar", 2),
            ("exa:ration", 4),
            ("exa:drinking_water", 4),
            ("exa:berries", 1),
        ],
        5,
    )?;
    let tools: Vec<_> = bag
        .slots
        .iter()
        .flatten()
        .filter(|v| v.item_id == "exa:crowbar")
        .filter_map(|v| v.instance)
        .collect();
    let [fresh, old] = tools.as_slice() else {
        anyhow::bail!("Expected two distinct crowbars")
    };
    ensure!(fresh.uuid != old.uuid && (1..=60).contains(&fresh.durability) && old.durability == 60);
    ensure!(bag.slots[0].as_ref().and_then(|s| s.instance) == Some(*fresh));
    let w = &mut save.world;
    let _peer = join(w, 1, *id.as_bytes());
    let p = &w.players[&1];
    let s = w.survival_view(p).context("Missing successor")?;
    ensure!(
        s.life.generation == 2 && p.character.hp > 0 && p.character.inventory.slots == bag.slots
    );
    ensure!(s.life.died_at.is_none() && s.death_cause.is_none() && s.remains.is_empty());
    ensure!(s.needs.claim_in > 0 && s.needs.request_id == 0);
    eprintln!(
        "Generation 2, HP {}, crowbar durability {} and {}, no nearby bag",
        p.character.hp, fresh.durability, old.durability
    );
    Ok(())
}

fn provisions(dir: std::path::PathBuf, treated: bool) -> Result<()> {
    let mut save = Stopped::open(dir, "world3d.bin", &["1.uuid.lock"], 0)?;
    let raw = fs::read_to_string(save.dir.join("1.uuid"))?;
    let id = Uuid::parse_str(raw.strip_suffix('\n').context("Missing line feed")?)?;
    ensure!(raw == format!("{id}\n") && !id.is_nil());
    let bandages = if treated { 3 } else { 4 };
    let bag = save.bag(*id.as_bytes(), &[("exa:berries", 1)], bandages)?;
    ensure!(bag.slots.iter().flatten().count() == 5);
    for (i, item) in [
        (0, "exa:crowbar"),
        (1, "exa:ration"),
        (2, "exa:drinking_water"),
        (3, "exa:berries"),
        (8, "exa:bandage"),
    ] {
        ensure!(bag.slots[i].as_ref().is_some_and(|s| s.item_id == item));
    }
    let w = &mut save.world;
    let _peer = join(w, 1, *id.as_bytes());
    let p = &w.players[&1];
    let n = w.needs_view(p);
    ensure!(p.character.life.generation == 1 && p.character.inventory.slots == bag.slots);
    ensure!(n.near_spawn && n.request_id == 0 && n.rest.is_none() && n.dressing.is_none());
    if treated {
        let leg = n.wounds[4];
        ensure!(leg.damage == 12 && leg.bandaged && leg.bleeding == 0);
        ensure!(n.wounds.iter().filter(|part| part.damage != 0).count() == 1);
        ensure!(p.character.hp > 0 && p.character.hp <= 97);
        eprintln!(
            "Treated leg: damage 12, no bleeding, HP {}, three bandages",
            p.character.hp
        );
    } else {
        ensure!(n.fatigue >= 2);
    }
    ensure!((1..=1800).contains(&n.claim_in) && (1..=300).contains(&n.forage_in));
    ensure!(n.food > 9900 && n.water > 9900);
    eprintln!(
        "Survival audit passed: 5 stacks, claim {} s, forage {} s, fatigue {}",
        n.claim_in, n.forage_in, n.fatigue
    );
    Ok(())
}

#[test]
#[ignore = "Read only after a successful cold_shelter run"]
fn stopped_shelter() -> Result<()> {
    ensure!(fs::symlink_metadata(target()?.join("m9q-world"))?.is_dir());
    let dir = Stopped::directory("EXA_SHELTER_RUN", "m9q-world/run")?.join("survival");
    let mut save = Stopped::open(dir, "world3d.bin", &["1.uuid.lock"], 0)?;
    let raw = fs::read_to_string(save.dir.join("1.uuid"))?;
    let id = Uuid::parse_str(&raw)?;
    ensure!(raw == id.to_string() && !id.is_nil());
    let bag = save.bag(*id.as_bytes(), &[("exa:plank", 1)], 2)?;
    let w = &mut save.world;
    let _peer = join(w, 1, *id.as_bytes());
    let p = &w.players[&1];
    let n = w.needs_view(p);
    ensure!(
        p.character.life.generation == 1
            && p.character.inventory.slots == bag.slots
            && p.character.hp == 82
    );
    ensure!(n.rest.is_none() && n.request_id == 0 && n.fatigue >= 3);
    ensure!((3500..3600).contains(&n.thermal.temperature));
    ensure!(w.terrain.get([28, 6, 32]) == SNOW);
    ensure!(w.terrain.get([28, 10, 31]) == PLANK && w.terrain.get([28, 10, 32]) == AIR);
    eprintln!(
        "Shelter audit passed: HP 82, temperature {}, fatigue {}, roof removed",
        n.thermal.temperature, n.fatigue
    );
    Ok(())
}

#[test]
#[ignore = "Read only after a successful survival_drive run"]
fn stopped_drive() -> Result<()> {
    let save = Stopped::read("EXA_DRIVE_RUN", "m9e-world", &["identity.uuid.lock"])?;
    let bytes = fs::read_to_string(save.dir.join("identity"))?;
    let id = Uuid::parse_str(bytes.strip_suffix('\n').context("Missing line feed")?)?;
    let bag = save.bag(
        *id.as_bytes(),
        &[
            ("exa:grass", 1),
            ("exa:dirt", 3),
            ("exa:basalt", 18),
            ("exa:plank", 2),
            ("exa:stone", 8),
            ("exa:iron_ore", 20),
            ("exa:craft/stone_hammer", 1),
        ],
        2,
    )?;
    ensure!(bag
        .slots
        .iter()
        .flatten()
        .any(|s| s.item_id == "exa:craft/stone_hammer"
            && s.instance.is_some_and(|i| i.durability == 31)));
    save.car(1)?;
    let w = &save.world;
    let pos = w.frontier.fleet.all().next().unwrap().state.pose.position();
    ensure!(pos[0] == 49.5 && pos[1] == 9. && pos[2] < 27.3);
    let e = w.frontier.energy;
    ensure!(e.loaded_mj() == 0 && e.discarded_mj() == 0 && e.driven_mj() == 0);
    eprintln!("Natural drive audit passed: complete inventory, hammer 31/40, pedal vehicle parked at {pos:?}, no fuel used");
    Ok(())
}

#[test]
#[ignore = "Read only after the two-client expiry run and restart"]
fn stopped_expiry() -> Result<()> {
    use exa_model::relief::{Phase, COOLDOWN_TICKS, DELIVERY_TICKS, OFFER_TICKS};
    let save = Stopped::read_with_fleet(
        "EXA_EXPIRY_RUN",
        "r10-expiry",
        &["owner.uuid.lock", "witness.uuid.lock"],
        0,
    )?;
    ensure!(fs::symlink_metadata(save.dir.join("reopened"))?.is_file());
    let owner = identity(&save.dir, "owner.uuid")?;
    let witness = identity(&save.dir, "witness.uuid")?;
    ensure!(owner != witness);
    let w = &save.world;
    let roster = w.frontier.roster.as_ref().context("Missing settlement")?;
    for (uuid, expected) in [(owner, -1), (witness, 0)] {
        save.bag(uuid, &[], 2)?;
        let life = w.survival.lives[&uuid];
        ensure!(life.generation == 1 && life.died_at.is_none());
        let character = roster.check_life(uuid, life).unwrap();
        ensure!(roster.pending(character).next().is_none());
        let rep = roster
            .standing(character)
            .context("Missing reputation")?
            .reputation;
        ensure!(rep.score(Faction::ValleyAid) == expected && rep.score(Faction::RoadCrew) == 0);
    }
    let snap = roster.snapshot(w.clock, &w.survival.lives).unwrap();
    let [row] = snap.residents.as_slice() else {
        anyhow::bail!("Expected one patrol")
    };
    let posted = DELIVERY_TICKS + COOLDOWN_TICKS;
    ensure!((posted..posted + OFFER_TICKS).contains(&snap.as_of));
    ensure!(row.patrol.identity.network_id == resident(0) && row.serial == 2 && row.revision == 5);
    let Phase::Active(request) = row.phase else {
        anyhow::bail!("Missing reissued notice")
    };
    ensure!(request.opened_at == posted && request.quantity.get() == 2 && request.claim.is_none());
    let stock = Stock::from_fields(row.faction_id, row.stock).unwrap();
    ensure!(stock.count(Good::Bandage) == 11 && stock.count(Good::Drink) == 0);
    eprintln!(
        "Expiry audit tick={} serial=2 posted={posted} scores=-1/0 bandages=11 drinks=0",
        snap.as_of
    );
    Ok(())
}
