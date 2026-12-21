//! Opt-in two-window acceptance. Only the initial checkpoint is staged.
//! Supply GODOT_BIN and two distinct hidden host HWNDs (EXA_CRAFT_WID_1/2).
//! cargo test -p exa-server --lib --jobs 2 voxel::crafting_peer_tests::crafting_graphics -- --ignored --exact --nocapture
mod launch;
mod native;

use super::{expedition_tests::rows, *};
use exa_model::progression::{Profession, Skill};
use serde_json::{json, Value};
use std::fs;
use uuid::Uuid;

const HAMMER: &str = "exa:craft/stone_hammer";
const KNIFE: &str = "exa:craft/stone_knife";
const ROLES: [u8; 2] = [1, 2];

fn stack(item: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: item.into(),
        quantity,
        instance: None,
    }
}

fn tool(item: &str, durability: u32) -> InventoryEntry {
    InventoryEntry {
        instance: Some(ItemInstance {
            uuid: Uuid::new_v4().into_bytes(),
            durability,
        }),
        ..stack(item, 1)
    }
}

struct Fixture {
    chest: [i32; 3],
    feet: [f32; 3],
    original: VoxelWorld,
}

fn checkpoint(dir: &Path) -> Result<Fixture> {
    checkpoint_for(dir, ROLES.map(|i| [i; 16]))
}

fn checkpoint_for(dir: &Path, ids: [[u8; 16]; 2]) -> Result<Fixture> {
    let mut world = VoxelWorld::new(12345)?;
    world.mode = GameMode::Survival;
    let spawn = world.spawn_sites[0];
    let chest = *world
        .containers
        .iter()
        .find(|(pos, view)| {
            world.terrain.get(**pos) == CHEST
                && view.items.is_empty()
                && exa_simulation::container_reachable(&world.terrain, spawn, **pos)
        })
        .context("natural spawn chest")?
        .0;
    world
        .containers
        .get_mut(&chest)
        .unwrap()
        .items
        .push(stack("exa:stone", 1));
    let [x, y, z] = chest.map(|n| n as f32 + 0.5);
    let mut sites = world.spawn_sites.iter().copied().filter(|&[a, b, c]| {
        let (dx, dy, dz) = (x - a, y - b - exa_simulation::EYE_HEIGHT, z - c);
        !exa_simulation::overlaps_grid([a, b, c], &world.terrain)
            && dx.hypot(dz) > 1.0
            && exa_simulation::targeted_container(
                &world.terrain,
                [a, b, c],
                dx.atan2(-dz),
                dy.atan2(dx.hypot(dz)),
            ) == Some(chest)
    });
    let feet = sites.next().context("first approach")?;
    let second = sites
        .find(|&p| distance(p, feet) > 1.1 && distance(p, spawn) > 1.1)
        .context("second approach")?;
    // Keep this stationary scenario independent of intermittent NPC attacks.
    for p in [feet, second] {
        let [cx, cz] = column_at(p);
        for z in cz - VIEW_RADIUS..=cz + VIEW_RADIUS {
            for x in cx - VIEW_RADIUS..=cx + VIEW_RADIUS {
                world.ensure_column([x, z])?;
            }
        }
    }
    world.npcs.clear();
    let mut initial = Vec::new();
    let (tx, _rx) = mpsc::channel(128);
    for (role, position) in ROLES.into_iter().zip([feet, second]) {
        let uuid = ids[usize::from(role - 1)];
        fs::write(
            dir.join(format!("{role}.uuid")),
            Uuid::from_bytes(uuid).to_string(),
        )?;
        let id = u32::from(role);
        world.register_profile(id, uuid, format!("Craft{role}"), tx.clone())?;
        let p = world.players.get_mut(&id).unwrap();
        p.body.position = position;
        let mut bag = PlayerInventory::default();
        bag.slots[0] = Some(tool(HAMMER, 30));
        let count = if role == 1 { 4 } else { 2 };
        bag.slots[1] = Some(stack("exa:plank", count));
        bag.slots[2] = Some(stack("exa:craft/scrap", count));
        if role == 1 {
            // ~37.5 seconds of idle water and then the full 60 second grace.
            p.hp = 2;
            for _ in 0..89_000 {
                assert_eq!(p.needs.tick(true), 0);
            }
        } else {
            // Same item, same wear. Only the second UUID may change condition.
            bag.slots[3] = Some(tool(CROWBAR, 20));
            bag.slots[4] = Some(tool(CROWBAR, 20));
        }
        p.inventory = bag;
        initial.push(rows(&p.inventory));
    }
    let fixture = json!({"chest":chest, "initial":initial, "feet":[feet,second]});
    println!("Checkpoint ready at {chest:?}");
    fs::write(
        dir.join("fixture.json"),
        serde_json::to_vec_pretty(&fixture)?,
    )?;
    let path = dir.join("world3d.bin");
    world.save(&path)?;
    drop(world);
    Ok(Fixture {
        chest,
        feet,
        original: VoxelWorld::load(&path)?,
    })
}

// Decode the named projection of the already validated archive. This checks
// all bags without mutating the world or exposing private stacks to clients.
#[derive(Deserialize)]
struct Drops {
    last_id: u64,
    columns: BTreeMap<[i32; 2], Vec<DropBag>>,
}

#[derive(Deserialize)]
struct DropBag {
    id: u64,
    position: [f32; 3],
    stacks: Vec<InventoryEntry>,
}

fn read(dir: &Path, stage: &str, role: u8) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(
        dir.join(format!("{stage}-{role}.json")),
    )?)?)
}

fn assert_new(entry: &InventoryEntry, item: &str, wear: u32, tools: &mut BTreeSet<[u8; 16]>) {
    let instance = entry.instance.unwrap();
    assert_eq!(
        (entry.item_id.as_str(), entry.quantity, instance.durability),
        (item, 1, wear)
    );
    assert_eq!(Uuid::from_bytes(instance.uuid).get_version_num(), 4);
    assert!(tools.insert(instance.uuid));
}

#[derive(Deserialize, Debug)]
struct Sample {
    second: i64,
    remaining: i64,
    ticks: i64,
}

fn overlap(dir: &Path) -> Result<()> {
    // ClockSync precedes World3d every 30 ticks. Even allowing the previous
    // snapshot at that boundary, each action must cover this inner interval.
    let mut start = i64::MIN;
    let mut end = i64::MAX;
    for (role, ticks) in ROLES.into_iter().zip([135, 60]) {
        let samples: Vec<Sample> = serde_json::from_value(read(dir, "active", role)?)?;
        assert!(samples.len() >= 2);
        let mut earliest = i64::MIN;
        let mut latest = i64::MAX;
        for sample in &samples {
            assert_eq!(sample.ticks, ticks);
            assert!((1..=ticks).contains(&sample.remaining));
            let tick = sample.second * TICKS_PER_SECOND as i64;
            // Completion is at the sample's world tick plus remaining steps.
            earliest = earliest.max(tick - 1 + sample.remaining);
            latest = latest.min(tick + TICKS_PER_SECOND as i64 - 1 + sample.remaining);
        }
        assert!(earliest <= latest);
        start = start.max(latest - ticks + 1);
        end = end.min(earliest);
        println!(
            "ACTIVE role={role} samples={} finish={earliest}..={latest}",
            samples.len()
        );
    }
    assert!(start < end, "no proven overlap: [{start},{end})");
    println!("OVERLAP guaranteed world ticks [{start},{end})");
    Ok(())
}

fn audit(dir: &Path, fixture: &Fixture, phase: &str) -> Result<()> {
    audit_world(
        dir,
        fixture,
        phase,
        &dir.join("world3d.bin"),
        ROLES.map(|role| (format!("Craft{role}"), format!("{role}.uuid"), [role; 16])),
    )
}

fn audit_world(
    dir: &Path,
    fixture: &Fixture,
    phase: &str,
    path: &Path,
    profiles: [(String, String, [u8; 16]); 2],
) -> Result<()> {
    overlap(dir)?;
    let world = VoxelWorld::load(path)?;
    assert_eq!(world.mode(), GameMode::Survival);
    assert_eq!(world.world_seed, 12345);
    assert_eq!(world.saved_players.len(), 2);
    let survival = world.captured_survival().unwrap();
    let drops: Drops = rmp_serde::from_slice(&rmp_serde::to_vec_named(&survival)?)?;
    assert_eq!((drops.last_id, drops.columns.len()), (1, 1));
    let bags = &drops.columns[&column_at(fixture.feet)];
    assert_eq!(bags.len(), 1);
    let drop = &bags[0];
    assert_eq!(drop.id, 1);
    assert!(distance(drop.position, fixture.feet) < 0.1);
    for (pos, initial) in &fixture.original.containers {
        let now = &world.containers[pos];
        if *pos == fixture.chest {
            assert_eq!(initial.items, [stack("exa:stone", 1)]);
            assert_eq!((initial.revision, now.revision), (0, 1));
            assert_eq!(world.terrain.get(*pos), CHEST);
            assert!(now.items.is_empty());
        } else {
            assert_eq!(now, initial);
        }
    }
    let mut tools = BTreeSet::new();
    let mut originals = Vec::new();
    for (_, _, uuid) in &profiles {
        let (_, bag) = fixture.original.saved_players[uuid].restore()?;
        for instance in bag.iter().filter_map(|item| item.instance) {
            assert!(tools.insert(instance.uuid));
        }
        originals.push(bag);
    }
    let mut wins = 0;
    for (role, mut expected) in ROLES.into_iter().zip(originals) {
        let (name, file, uuid) = profiles[usize::from(role - 1)].clone();
        let identity = fs::read_to_string(dir.join(file))?;
        assert!(
            Uuid::parse_str(identity.trim())?.into_bytes() == uuid,
            "Identity mismatch at role {role}"
        );
        let profile = &world.saved_players[&uuid];
        assert_eq!(profile.name, name);
        let (_, bag) = profile.restore()?;
        let before_death = read(dir, "settled", role)?;
        let won = before_death["won"]
            .as_bool()
            .context("missing contest result")?;
        wins += usize::from(won);
        let maker = role == 1;
        let mut settled = bag.clone();
        if maker {
            settled = PlayerInventory::default();
            for (slot, item) in settled.slots.iter_mut().zip(&drop.stacks) {
                *slot = Some(item.clone());
            }
        }
        let mut next = if maker { 3 } else { 5 };
        if won {
            expected.slots[1].as_mut().unwrap().quantity -= 1;
            let knife = settled.slots[next].as_ref().unwrap();
            assert_new(knife, KNIFE, 24, &mut tools);
            expected.slots[next] = Some(knife.clone());
            next += 1;
        }
        let wear = |slot: &mut Option<InventoryEntry>, value| {
            slot.as_mut().unwrap().instance.as_mut().unwrap().durability = value;
        };
        wear(&mut expected.slots[0], if maker { 27 } else { 29 });
        expected.slots[2].as_mut().unwrap().quantity = 1;
        if maker {
            expected.slots[1].as_mut().unwrap().quantity -= 2;
            let bar = settled.slots[next].as_ref().unwrap();
            assert_new(bar, CROWBAR, 60, &mut tools);
            expected.slots[next] = Some(bar.clone());
        } else {
            wear(&mut expected.slots[4], 28);
        }
        assert!(
            settled.slots == expected.slots,
            "Settlement mismatch at role {role}"
        );
        let bonus = if won { 2 } else { 0 };
        let earned = if maker {
            [bonus, 0, 12]
        } else {
            [10 + bonus, 0, 2]
        };
        let settlement = json!({"slots":rows(&expected),"won":won,"xp":earned,
            "uuid":identity.trim(),"generation":1,"profession":if maker {"机械师"} else {"木匠"}});
        assert!(
            before_death == settlement,
            "Incorrect settlement report for role {role}"
        );
        if maker {
            let starter = bag.slots[0].as_ref().unwrap();
            assert_new(starter, CROWBAR, 60, &mut tools);
            let mut fresh = PlayerInventory::default();
            fresh.slots[0] = Some(starter.clone());
            fresh.slots[1] = Some(stack(RATION, 2));
            fresh.slots[2] = Some(stack(DRINK, 2));
            fresh.slots[8] = Some(stack(BANDAGE, 2));
            assert!(bag.slots == fresh.slots, "Incorrect successor inventory");
        }
        let gen = if maker { 2 } else { 1 };
        let life = survival.lives[&uuid];
        assert_eq!(life.generation, gen);
        assert!(life.died_at.is_none());
        let progress = &survival.progression.as_ref().unwrap()[&uuid];
        assert_eq!(progress.generation(), gen);
        assert_eq!(
            progress.profession(),
            Some(if maker {
                Profession::Medic
            } else {
                Profession::Carpenter
            })
        );
        let xp =
            [Skill::Carpentry, Skill::FirstAid, Skill::Mechanics].map(|s| progress.experience(s));
        assert_eq!(xp, if maker { [0, 10, 0] } else { earned });
        let observed = json!({"slots":rows(&bag),"uuid":identity.trim(),"generation":gen,
            "xp":xp,"profession":if maker {"医护员"} else {"木匠"},"bag":drop.id,"stacks":drop.stacks.len()});
        assert!(
            read(dir, "live", role)? == observed,
            "Incorrect live report for role {role}"
        );
        if phase == "reopen" {
            assert!(
                read(dir, phase, role)? == observed,
                "Incorrect restart report for role {role}"
            );
        }
        println!("Checked {phase} role {role} at generation {gen}, experience {xp:?}");
    }
    assert_eq!((wins, tools.len()), (1, 7));
    Ok(())
}

#[test]
#[ignore = "requires built server, installed extension and two hidden Windows host windows"]
fn crafting_graphics() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let base = root.join("target/r5-f3-validation");
    fs::create_dir_all(&base)?;
    let dir = base.join(Uuid::new_v4().to_string());
    fs::create_dir(&dir)?;
    println!("CRAFTING_EVIDENCE={}", dir.display());
    let fixture = checkpoint(&dir)?;
    for phase in ["live", "reopen"] {
        launch::run(root, &dir, phase)?;
        audit(&dir, &fixture, phase)?;
    }
    assert_ne!(
        fs::read(dir.join("live.der"))?,
        fs::read(dir.join("reopen.der"))?
    );
    println!("CRAFTING_PEER_AUDIT=PASS");
    Ok(())
}
