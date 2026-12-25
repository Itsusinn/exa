//! F1c. Inspect a stopped F1b checkpoint without creating a world or advancing time.
//! EXA_UTILITY_RUN=<positive decimal run number>
//! cargo test -p exa-server --lib --jobs 2 voxel::utility_graphics::audit::stopped_station -- --ignored --exact --nocapture
mod aid;
mod package;

use super::*;
use crate::industry_data::{self, ExchangeLedger, UtilityLedger};
use anyhow::ensure;
use exa_model::progression::Skill;
use exa_process::power::Connection;
use exa_simulation::{
    equipment::{connected, ports},
    utility::water_connection,
};
use serde_json::{json, Value};
use std::{fs::File, time::SystemTime};
use UtilityInventory::{DrinkingWater, Fuel};

const L_PER_MOL: f64 = 0.01801528;
const LOADED: u64 = 240_000_000 + 960_000_000;
const BATCH: u64 = 11;
const AREA: f64 = std::f64::consts::PI * 0.9 * 0.9;

fn run_number(key: &str) -> Result<i64> {
    let n = key.parse::<i64>()?;
    ensure!(
        n > 0 && n.to_string() == key,
        "noncanonical EXA_UTILITY_RUN"
    );
    Ok(n)
}

// Check each parent before descending, including Windows junctions.
fn local(path: &Path, directory: bool) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(path).with_context(|| path.display().to_string())?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            m.file_attributes() & 0x400 == 0,
            "reparse point: {}",
            path.display()
        );
    }
    #[cfg(unix)]
    if !directory {
        use std::os::unix::fs::MetadataExt;
        ensure!(m.nlink() == 1, "unexpected link count");
    }
    ensure!(
        if directory { m.is_dir() } else { m.is_file() },
        "unexpected entry: {}",
        path.display()
    );
    Ok(m)
}

fn run_dir(key: &str) -> Result<PathBuf> {
    let mut dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    let n = run_number(key)?;
    for name in ["target", "r6-f1b-validation", &format!("run-{n}")] {
        dir.push(name);
        local(&dir, true)?;
    }
    for name in ["survival", "started"] {
        local(&dir.join(name), true)?;
    }
    for name in ["verified.txt", "copied.log", "started/timeline.jsonl"] {
        local(&dir.join(name), false)?;
    }
    ensure!(fs::read_to_string(dir.join("verified.txt"))?.trim() == key);
    let copy = fs::read_to_string(dir.join("copied.log"))?;
    let account = dir.join("survival").join("1.uuid");
    ensure!(
        copy.lines().count() == 13
            && copy
                .lines()
                .filter(|line| line.contains("world3d.frontier"))
                .count()
                == 1
            && copy
                .lines()
                .any(|line| line.ends_with(&format!(" 36 {}", account.display())))
    );
    Ok(dir)
}

fn stopped(save: &Path) -> Result<Vec<File>> {
    stopped_with_identity(save, "1.uuid")
}

fn stopped_with_identity(save: &Path, identity_name: &str) -> Result<Vec<File>> {
    lock_pair(save, "world3d.bin", &format!("{identity_name}.lock"))
}

fn lock_pair(save: &Path, world: &str, identity_lock: &str) -> Result<Vec<File>> {
    [format!("{world}.lock"), identity_lock.to_owned()]
        .map(|name| {
            let path = save.join(name);
            ensure!(local(&path, false)?.len() == 0);
            let mut options = fs::OpenOptions::new();
            options.read(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.share_mode(0);
            }
            let file = options.open(path)?;
            file.try_lock().context("checkpoint in use")?;
            Ok(file)
        })
        .into_iter()
        .collect()
}

type Snapshot = BTreeMap<PathBuf, (SystemTime, Vec<u8>)>;

fn bounded(path: &Path, limit: u64) -> Result<(SystemTime, Vec<u8>)> {
    use std::io::Read;
    let m = local(path, false)?;
    ensure!(m.len() <= limit, "file exceeds audit limit");
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == m.len(), "file size changed");
    Ok((m.modified()?, bytes))
}

// Compare every byte and timestamp, including the two empty locks held throughout.
// The F1b layout spans four regions, one index and four other archives.
fn snapshot(save: &Path) -> Result<Snapshot> {
    snapshot_with_identity(save, "1.uuid")
}

fn snapshot_with_identity(save: &Path, identity_name: &str) -> Result<Snapshot> {
    snapshot_files(
        save,
        "world3d.bin",
        identity_name,
        &format!("{identity_name}.lock"),
        36,
    )
}

fn snapshot_files(
    save: &Path,
    world_file: &str,
    identity_name: &str,
    identity_lock: &str,
    identity_size: u64,
) -> Result<Snapshot> {
    let world = save.join(world_file);
    let mut files = BTreeMap::new();
    let mut remaining = 128_u64 << 20;
    let mut dirs = BTreeSet::from(
        ["chunks", "players", "entities", "industry", "frontier"]
            .map(|ext| world.with_extension(ext)),
    );
    let world_lock = format!("{world_file}.lock");
    for entry in fs::read_dir(save)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .unwrap()
            .to_str()
            .context("invalid filename")?;
        if dirs.remove(&path) {
            local(&path, true)?;
            for child in fs::read_dir(&path)? {
                let f = child?.path();
                ensure!(f.extension().is_some_and(|x| x == "rkyv"));
                ensure!(files.len() < 13);
                let entry = bounded(&f, remaining.min(32 << 20))?;
                remaining -= entry.1.len() as u64;
                files.insert(f, entry);
            }
        } else if name == world_file || name == identity_name {
            let limit = if name == identity_name {
                identity_size
            } else {
                (1 << 20) - 1
            };
            files.insert(path.clone(), bounded(&path, limit)?);
        } else if name == world_lock.as_str() || name == identity_lock {
            let m = local(&path, false)?;
            ensure!(m.len() == 0);
            files.insert(path, (m.modified()?, Vec::new()));
        } else if name == ".cache" && identity_name == "client.uuid" {
            local(&path, true)?;
        } else {
            anyhow::bail!("unexpected checkpoint entry: {name}");
        }
    }
    ensure!(dirs.is_empty() && files.len() == 13);
    for name in [
        world_file,
        world_lock.as_str(),
        identity_name,
        identity_lock,
    ] {
        ensure!(files.contains_key(&save.join(name)));
    }
    Ok(files)
}

fn load(save: &Path) -> Result<(VoxelWorld, Uuid)> {
    load_with_identity(save, "1.uuid")
}

fn load_with_identity(save: &Path, identity_name: &str) -> Result<(VoxelWorld, Uuid)> {
    let path = save.join("world3d.bin");
    let identity = fs::read_to_string(save.join(identity_name))?;
    let uuid = Uuid::parse_str(&identity)?;
    ensure!(!uuid.is_nil() && uuid.to_string() == identity);
    let bytes = fs::read(&path)?;
    ensure!(
        bytes.starts_with(b"DNG3D001\xdc\x00\x10\x1d"),
        "expected stopped world v29"
    );
    let manifest: Save = rmp_serde::from_slice(&bytes[8..])?;
    // Guard even against a future loader which might migrate v29.
    ensure!(
        manifest.version == 29
            && regions::WORLD_VERSION == 29
            && manifest.mode == Some(GameMode::Survival)
            && manifest.seed == 12345
    );
    let key = manifest
        .industry_archive
        .context("missing industry generation")?;
    let id = Uuid::parse_str(&key)?;
    ensure!(!id.is_nil() && id.to_string() == key);
    ensure!(
        manifest.chunk_archive.as_ref() == Some(&key)
            && manifest.player_archive.as_ref() == Some(&key)
            && manifest.entity_archive.as_ref() == Some(&key)
            && manifest
                .frontier
                .as_ref()
                .is_some_and(|f| f.generation == key)
    );
    for ext in ["players", "entities", "industry", "frontier", "chunks"] {
        local(&path.with_extension(ext).join(format!("{key}.rkyv")), false)?;
    }
    let archive =
        industry_data::read(&path.with_extension("industry").join(format!("{key}.rkyv")))?;
    ensure!(archive.data_version == 8 && archive.generation == key && archive.next_id == 17);
    let w = VoxelWorld::load(&path)?;
    for region in [[-1, -1], [-1, 0], [0, -1], [0, 0]] {
        local(&regions::region_path(&path, &key, region), false)?;
    }
    ensure!(w.saved_players.len() == 1 && w.saved_players.contains_key(uuid.as_bytes()));
    ensure!(
        w.mode() == GameMode::Survival
            && w.ground.items_for_test().is_empty()
            && w.terrain.get(SOURCE) == WATER
    );
    ensure!(
        w.industry.next_equipment_id() == archive.next_id
            && w.industry.revision() == archive.revision
            && w.industry.ledger() == archive.ledger
    );
    let records = archive.restore(&w.terrain)?;
    ensure!(records.len() == 15 && records.iter().eq(w.terrain.equipment.iter()));
    println!(
        "world v29, industry v8 tick={} revision={} next_id={}",
        w.tick, archive.revision, archive.next_id
    );
    Ok((w, uuid))
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
enum Stage {
    Initial,
    #[serde(rename = "load-slot-9")]
    Wood,
    #[serde(rename = "load-slot-14")]
    Coal,
    NoLoad,
    #[serde(rename = "without-power-6")]
    Intake,
    #[serde(rename = "without-power-8")]
    Purifier,
    Unpowered,
    Powered,
    #[serde(rename = "control-3-false")]
    Close,
    #[serde(rename = "control-2-true")]
    Pump,
    ClosedValve,
    #[serde(rename = "control-3-true")]
    Open,
    Pumping,
    WireCut,
    Outage,
    Restored,
    GeneratorOff,
    Collected,
    #[serde(rename = "U")]
    Use,
    Pond,
    #[serde(rename = "H")]
    Drink,
    #[serde(rename = "K")]
    Claim,
    BeforeRestart,
    Reopened,
    Final,
}

#[derive(Deserialize)]
struct Observation {
    label: Stage,
    ms: u64,
    uuid: String,
    player_id: u32,
    generation: u64,
    life_generation: u32,
    profession: String,
    skills: Vec<Value>,
    hp: i32,
    body_position: String,
    elapsed_seconds: u64,
    food: u16,
    water: u16,
    claim_in: u16,
    needs_request: u64,
    needs_feedback: String,
    inventory_revision: u64,
    inventory_slots: Vec<Value>,
    selected_slot: u8,
    equipment_geometry_revision: u64,
    devices: BTreeMap<u64, Value>,
    left_l: f64,
    right_l: f64,
    fuel_mj: u64,
    produced: u64,
    stock: u64,
}

fn position(text: &str) -> Result<[f32; 3]> {
    let xyz = text
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .context("expected Godot Vector3")?;
    let v = xyz
        .split(',')
        .map(|s| s.trim().parse::<f32>())
        .collect::<Result<Vec<_>, _>>()?;
    v.try_into()
        .map_err(|_| anyhow::anyhow!("wrong position length"))
}

fn close(a: f64, b: f64, tolerance: f64) -> Result<()> {
    ensure!(
        (a - b).abs() < tolerance,
        "{a} vs {b} (tolerance {tolerance:e})"
    );
    Ok(())
}

fn character(w: &mut VoxelWorld, uuid: Uuid, events: &[Observation]) -> Result<Uuid> {
    use Skill::{Carpentry, FirstAid, Mechanics};
    use Stage::*;
    let raw = &w.saved_players[uuid.as_bytes()];
    let (body, bag) = raw.restore()?;
    ensure!(raw.uuid == *uuid.as_bytes() && raw.health == 100. && body.grounded);
    ensure!(bag.selected == 1 && bag.revision == 0);
    let _rx = join(w, uuid)?;
    let p = &w.players[&1];
    ensure!(
        p.profile.uuid == Some(*uuid.as_bytes())
            && p.character.hp == 100
            && !p.actions.flying
            && p.character.body.position == body.position
            && p.character.inventory == bag
    );
    ensure!(
        p.character.life.generation == 1
            && p.character.life.died_at.is_none()
            && p.character.progression.generation() == 1
            && p.character.progression.profession().is_none()
    );
    let xp = [Carpentry, FirstAid, Mechanics].map(|s| p.character.progression.experience(s));
    ensure!(xp == [6, 0, 24]);
    let tool = bag.slots[1]
        .as_ref()
        .and_then(|s| s.instance)
        .context("missing hammer")?;
    let hammer = Uuid::from_bytes(tool.uuid);
    ensure!(!hammer.is_nil() && hammer != uuid && tool.durability == 13);
    let view = w.needs_view(p);
    let now = w.clock.elapsed_seconds();
    let last = events.last().unwrap();
    let elapsed = now
        .checked_sub(last.elapsed_seconds)
        .context("clock rollback")?;
    // The snapshot is in whole seconds. Allow the last partial second and
    // one snapshot interval, bounding consumption at 5 cost units per tick.
    ensure!(elapsed <= 5);
    let cost = 5 * 30 * (elapsed + 2);
    ensure!(
        (view.food..=10000).contains(&last.food)
            && u64::from(last.food - view.food) <= cost.div_ceil(75)
    );
    ensure!(
        (view.water..=10000).contains(&last.water)
            && u64::from(last.water - view.water) <= cost.div_ceil(45)
    );
    let claimed = serde_json::to_value(needs::SavedNeeds::capture(
        p.character.needs,
        p.profile.cooldowns,
    ))?["claimed"]
        .as_u64()
        .context("missing claim clock")?;
    let remaining = (claimed + 1800 * 30)
        .checked_sub(w.clock.elapsed_ticks())
        .context("expired claim")?;
    ensure!(u64::from(view.claim_in) == remaining.div_ceil(30) && view.claim_in > 0);
    println!(
        "uuid={uuid} life={:?} xp={xp:?} hp={} position={:?} hammer={hammer} bag={bag:?}",
        p.character.life, p.character.hp, p.character.body.position
    );
    println!("clock={} ticks, needs={:?}, cooldown={}s, final observation t={} food={} water={} cooldown={}s",w.clock.elapsed_ticks(),p.character.needs,view.claim_in,last.elapsed_seconds,last.food,last.water,last.claim_in);
    let claim = events.iter().find(|e| e.label == Claim).unwrap();
    ensure!(claim.elapsed_seconds.abs_diff(claimed / 30) <= 2);
    for e in events {
        let s = e.label;
        ensure!(
            e.uuid == uuid.to_string()
                && e.player_id == 1
                && e.life_generation == 1
                && e.hp == 100
                && e.profession.is_empty()
        );
        ensure!(e.skills.len() == 3);
        for (i, name) in ["木工", "急救", "机械"].into_iter().enumerate() {
            ensure!(
                e.skills[i]["skill"] == name
                    && e.skills[i]["xp"] == xp[i]
                    && e.skills[i]["selected"] == false
            );
        }
        if s >= BeforeRestart {
            ensure!(distance(position(&e.body_position)?, body.position) < 0.01);
        }
        if s < Claim {
            ensure!(e.claim_in == 0);
        } else {
            ensure!(
                e.claim_in > 0
                    && (e.elapsed_seconds + u64::from(e.claim_in)).abs_diff(claimed / 30 + 1800)
                        <= 1
            );
        }
        let (request, feedback) = match s {
            Use | Pond => (1, "已使用 饮用水"),
            Drink => (2, "已从水面饮水"),
            Claim | BeforeRestart => (3, "已领取口粮和饮用水各一份、绷带两件"),
            _ => (0, ""),
        };
        ensure!(e.needs_request == request && e.needs_feedback.starts_with(feedback));
        slots(e, &bag, hammer).with_context(|| format!("{s:?} slots"))?;
    }
    Ok(hammer)
}

fn slots(e: &Observation, bag: &PlayerInventory, hammer: Uuid) -> Result<()> {
    use Stage::*;
    let s = e.label;
    let revision = match s {
        Initial | Reopened | Final => 0,
        Wood => 1,
        WireCut | Outage => 3,
        Restored | GeneratorOff => 4,
        Collected => 5,
        Use | Pond | Drink => 6,
        Claim | BeforeRestart => 7,
        _ => 2,
    };
    let selected = match s {
        Restored => 6,
        Use | Pond | Drink | Claim => 0,
        BeforeRestart | Reopened | Final => 1,
        _ => 2,
    };
    ensure!(
        e.inventory_revision == revision
            && e.selected_slot == selected
            && e.inventory_slots.len() == 36
            && bag.slots.len() == 36
    );
    for (i, cell) in e.inventory_slots.iter().enumerate() {
        let expected = match i {
            0 if s >= Collected => Some((
                "exa:drinking_water",
                if (Use..Claim).contains(&s) { 10 } else { 11 },
            )),
            1 => Some(("exa:craft/stone_hammer", 1)),
            2 if s >= Claim => Some(("exa:ration", 1)),
            3 if s >= Claim => Some(("exa:bandage", 2)),
            4 => Some(("exa:pipe", 7)),
            6 => Some((
                "exa:utility/cable",
                if matches!(s, WireCut | Outage) {
                    18
                } else {
                    17
                },
            )),
            9 if s == Initial => Some(("exa:wood", 1)),
            14 if s < Coal => Some(("exa:coal_ore", 1)),
            _ => None,
        };
        if let Some((item, n)) = expected {
            ensure!(
                cell["item_id"] == item && cell["quantity"] == n,
                "slot {i}: {cell}"
            );
            if i == 1 {
                ensure!(
                    cell["instance_id"] == hammer.simple().to_string()
                        && cell["durability"] == 13
                        && cell["durability_max"] == 40
                );
            } else {
                ensure!(cell.get("instance_id").is_none());
            }
        } else {
            ensure!(cell == &json!({}), "occupied slot {i}");
        }
        if s >= Claim {
            ensure!(
                bag.slots[i]
                    .as_ref()
                    .map(|a| (a.item_id.as_str(), a.quantity))
                    == expected
            );
            ensure!(bag.slots[i].as_ref().is_some_and(|a| a.instance.is_some()) == (i == 1));
        }
    }
    Ok(())
}

fn connections(w: &VoxelWorld) -> Result<()> {
    let grid = &w.terrain;
    let d = &grid.equipment;
    let budget = industry::power::budget(w).map_err(|err| anyhow::anyhow!("{err:?}"))?;
    for id in 1..5 {
        ensure!(connected(ports(&d[&id])[1], ports(&d[&(id + 1)])[0]));
    }
    for (id, tank, source) in [(6, 1, Some(SOURCE)), (8, 5, None)] {
        let link = water_connection(grid, d[&id].kind, d[&id].origin).unwrap();
        ensure!((link.tank_id, link.source) == (tank, source));
    }
    for (&id, a) in d {
        ensure!(
            a.valid()
                && a.reading.is_none()
                && !a.pump_reversed
                && !a.unit_enabled
                && a.axis == 0
                && a.opening == 1.
        );
        ensure!(
            a.enabled == matches!(id, 2 | 6 | 8)
                && a.thermal.is_none()
                && a.column_design.is_none()
        );
        if !matches!(id, 1 | 5) {
            ensure!(a.contents.is_empty() && a.internal_energy_j == 0.);
        }
        if !matches!(id, 1 | 3 | 4 | 5) {
            ensure!(budget.connection(id) == Some(Connection::Connected { grid_id: 7 }));
        }
        println!("#{id} {:?} {:?} size={:?} ends={:?} revision={} enabled={} utility={:?} contents={:?} U={} J",a.kind,a.origin,a.size(),a.pipe_ends,a.revision,a.enabled,a.utility,a.contents,a.internal_energy_j);
    }
    Ok(())
}

// Independent placement order from the ground stations, with the original
// feed at slot 12 replaced in place. Client kind numbers follow protocol 34.
fn devices(w: &VoxelWorld, e: &Observation) -> Result<()> {
    use EquipmentKind::{Cable, Generator, Pipe, Tank, Valve, WaterIntake, WaterPurifier};
    use Stage::*;
    let s = e.label;
    let cut = matches!(s, WireCut | Outage);
    let plan = [
        (Tank, 27, 40),
        (EquipmentKind::Pump, 29, 40),
        (Valve, 30, 40),
        (Pipe, 31, 40),
        (Tank, 32, 40),
        (WaterIntake, 27, 39),
        (Cable, 29, 39),
        (WaterPurifier, 32, 39),
        (Cable, 27, 38),
        (Cable, 28, 38),
        (Cable, 29, 38),
        (Cable, 30, 38),
        (Cable, 31, 38),
        (Cable, 32, 38),
        (Generator, 30, 37),
    ];
    ensure!(e.devices.len() == plan.len() - usize::from(cut));
    for (index, (kind, x, z)) in plan.into_iter().enumerate() {
        let original = index as u64 + 1;
        if original == 12 && cut {
            continue;
        }
        let id = if original == 12 && s >= Restored {
            16
        } else {
            original
        };
        let row = e
            .devices
            .get(&id)
            .with_context(|| format!("missing #{id}"))?;
        let enabled = match id {
            2 => s >= Pump,
            6 => s >= Intake,
            8 => s >= Purifier,
            15 => s == NoLoad || (Powered..GeneratorOff).contains(&s),
            _ => false,
        };
        let opening = if id == 3 && (Close..Open).contains(&s) {
            0.
        } else {
            1.
        };
        let origin = [x, Y, z];
        let size = kind.size();
        ensure!(
            row["id"] == id
                && row["kind"] == kind as u8
                && row["origin"] == json!(origin)
                && row["axis"] == 0
        );
        ensure!(row["diameter"] == size[0] && row["height"] == size[1]);
        ensure!(
            row["enabled"] == enabled
                && row["unit_enabled"] == false
                && row["opening"].as_f64() == Some(opening)
                && row["pump_reversed"] == false
        );
        let utility = match id {
            8 => json!({"drinking_water":e.stock}),
            15 => json!({"fuel_mj":e.fuel_mj}),
            _ => json!({}),
        };
        ensure!(row["utility"] == utility);
        let liters = match id {
            1 => e.left_l,
            5 => e.right_l,
            _ => 0.,
        };
        let contents = row["contents"].as_array().context("missing contents")?;
        let energy = row["internal_energy_j"]
            .as_f64()
            .context("missing internal energy")?;
        ensure!(
            row["empty"]
                == (liters == 0. && !(id == 8 && e.stock > 0 || id == 15 && e.fuel_mj > 0))
        );
        if liters == 0. {
            ensure!(contents.is_empty() && energy == 0.);
        } else {
            ensure!(
                liters > 0.
                    && contents.len() == 1
                    && contents[0]["material"] == "icheme:water"
                    && energy > 0.
            );
            close(
                contents[0]["moles"].as_f64().context("missing moles")? * L_PER_MOL,
                liters,
                1e-9,
            )?;
            if id == 1 {
                close(energy, liters * 83_600., 1e-5)?;
            }
        }
        if s >= GeneratorOff {
            let d = &w.terrain.equipment[&id];
            ensure!(
                d.kind == kind && d.origin == origin && d.size() == size && d.enabled == enabled
            );
            if s >= Collected || id != 8 {
                ensure!(row["revision"] == d.revision);
            }
            if kind == Tank {
                ensure!(d.contents.len() == 1 && d.contents[0].material == "icheme:water");
                close(
                    d.contents[0].moles,
                    contents[0]["moles"].as_f64().context("empty tank")?,
                    1e-8,
                )?;
                close(d.internal_energy_j, energy, 1e-5)?;
            }
        }
    }
    Ok(())
}

// Every powered dispatch admits a 10 L intake in this sub-capacity run.
// A single forward pump can spend at most 200 J per dispatch (4 L at 50 kPa).
// Together with 200 J intake and 300 J purification this fits the 800 J budget.
// Thus since the last closed-valve sample there are at most N pump ceil terms,
// even if the solver missed dispatches or the product store became full.
fn pump_margin(paid: u64, work: f64, steps: u64) -> Result<f64> {
    let margin = paid as f64 - work * 1000.;
    ensure!(
        work > 0. && steps > 0 && margin >= -1e-5 && margin < steps as f64 + 1e-5,
        "pump margin {margin} mJ for at most {steps} steps"
    );
    Ok(margin)
}

fn intake_steps(e: &Observation) -> Result<u64> {
    ensure!(e.produced <= 64 && e.left_l >= 0. && e.right_l >= 0.);
    let total = e.left_l + e.right_l + 0.5 * e.produced as f64;
    ensure!(total < AREA * 2800.);
    let n = (total / 10.).round() as u64;
    close(total, 10. * n as f64, 1e-8)?;
    Ok(n)
}

fn charges(e: &Observation, closed: u64) -> Result<UtilityLedger> {
    use Stage::*;
    let n = intake_steps(e)?;
    let loaded = match e.label {
        Initial => 0,
        Wood => 240_000_000,
        _ => LOADED,
    };
    let collected = if e.label >= Collected { BATCH } else { 0 };
    ensure!(e.stock <= 64 && e.produced == e.stock + collected);
    let intake_mj = n * 200_000;
    let purifier_mj = e.produced * 300_000;
    ensure!(e.fuel_mj <= loaded && loaded - e.fuel_mj >= intake_mj + purifier_mj);
    let pump_mj = loaded - e.fuel_mj - intake_mj - purifier_mj;
    let work = (e.right_l + 0.5 * e.produced as f64) * 50.;
    if work == 0. {
        ensure!(pump_mj == 0);
    } else {
        ensure!(e.label > ClosedValve && n > closed);
        pump_margin(pump_mj, work, n - closed)?;
    }
    Ok(UtilityLedger {
        fuel_loaded_mj: loaded,
        fuel_discarded_mj: 0,
        pump_mj,
        intake_mj,
        purifier_mj,
        produced: e.produced,
        collected,
    })
}

fn timeline(w: &VoxelWorld, events: &[Observation]) -> Result<()> {
    use Stage::*;
    let order = [
        Initial,
        Wood,
        Coal,
        NoLoad,
        Intake,
        Purifier,
        Unpowered,
        Powered,
        Close,
        Pump,
        ClosedValve,
        Open,
        Pumping,
        WireCut,
        Outage,
        Restored,
        GeneratorOff,
        Collected,
        Use,
        Pond,
        Drink,
        Claim,
        BeforeRestart,
        Reopened,
        Final,
    ];
    ensure!(events.iter().map(|e| e.label).eq(order));
    let mut closed = 0;
    let mut prev = &events[0];
    for e in events {
        let s = e.label;
        devices(w, e).with_context(|| format!("{s:?} device facts"))?;
        let d = &e.devices;
        let status = |id| d[&id]["reading"]["status"].as_str().unwrap_or_default();
        if s <= Unpowered {
            ensure!(intake_steps(e)? == 0);
        }
        if (Powered..=ClosedValve).contains(&s) {
            ensure!(e.left_l > 0. && e.right_l == 0. && e.stock == 0);
        }
        if s == ClosedValve {
            ensure!(e.left_l >= 1350. && e.left_l >= prev.left_l + 50. - 1e-8);
            closed = intake_steps(e)?;
        }
        charges(e, closed).with_context(|| format!("{s:?} input/output"))?;
        if matches!(s, Pumping | Restored) {
            ensure!(
                status(6) == "取水中"
                    && status(8) == "净水中"
                    && d[&2]["reading"]["flow_m3_s"]
                        .as_f64()
                        .is_some_and(|q| q > 0.),
                "Expected active intake, purification and positive flow"
            );
            ensure!(e.right_l > 1. && e.stock >= 4);
        }
        if matches!(s, WireCut | Outage | GeneratorOff | Reopened | Final) {
            for id in [2, 6, 8] {
                ensure!(
                    status(id).contains("供电不足")
                        || id == 8
                            && s == GeneratorOff
                            && e.stock == 64
                            && status(id).contains("库存已满"),
                    "Expected power shortage or full purifier inventory"
                );
            }
        }
        if s == WireCut {
            ensure!(e.stock < 64 && e.right_l > 0.5);
        }
        if s == Restored {
            ensure!(e.stock >= prev.stock + 2 && e.left_l + e.right_l > prev.left_l + prev.right_l);
        }
        if s == GeneratorOff {
            ensure!(e.fuel_mj > 0 && e.stock > BATCH && e.left_l > 0. && e.right_l > 0.);
        }
        if s != Initial {
            ensure!(
                e.ms > prev.ms && e.elapsed_seconds >= prev.elapsed_seconds && e.food <= prev.food
            );
            ensure!((e.generation != prev.generation) == (s == Reopened));
            ensure!((e.water > prev.water) == matches!(s, Use | Drink));
            if s == Drink {
                ensure!(e.inventory_slots == prev.inventory_slots);
            }
            if s == Outage {
                ensure!(e.elapsed_seconds >= prev.elapsed_seconds + 2);
            }
            if matches!(s, WireCut | Restored) {
                ensure!(e.equipment_geometry_revision > prev.equipment_geometry_revision);
            }
            if s > Coal {
                ensure!(e.fuel_mj <= prev.fuel_mj && e.produced >= prev.produced);
            }
            for (&id, row) in d {
                if id == 16 && s == Restored {
                    continue;
                }
                let old = &prev.devices[&id];
                let rev = |r: &Value| r["revision"].as_u64().context("missing device revision");
                let changed = old["enabled"] != row["enabled"]
                    || old["opening"] != row["opening"]
                    || matches!((id, s), (15, Wood | Coal) | (8, Collected));
                if changed {
                    ensure!(rev(row)? > rev(old)?);
                } else {
                    ensure!(rev(row)? == rev(old)?);
                }
                if s == Outage || s >= Collected && !(id == 8 && s == Collected) {
                    for key in ["contents", "internal_energy_j", "utility"] {
                        ensure!(old[key] == row[key], "{s:?} changed #{id} {key}");
                    }
                }
            }
        }
        println!(
            "{s:?} t={} L={:.9}/{:.9} fuel={} produced={} stock={} inv_rev={} water={} claim={}",
            e.elapsed_seconds,
            e.left_l,
            e.right_l,
            e.fuel_mj,
            e.produced,
            e.stock,
            e.inventory_revision,
            e.water,
            e.claim_in
        );
        prev = e;
    }
    Ok(())
}

fn balance(w: &VoxelWorld, l: &ExchangeLedger, last: &Observation, closed: u64) -> Result<()> {
    let d = &w.terrain.equipment;
    ensure!(l.valid_for(d.values()));
    let expected = charges(last, closed)?;
    ensure!(
        l.utility == expected,
        "wrong dispatch ledger: {:?}, expected {expected:?}",
        l.utility
    );
    ensure!(
        d[&15].utility == Some(Fuel(last.fuel_mj))
            && d[&8].utility == Some(DrinkingWater(last.stock as u32))
    );
    ensure!(
        l.hydro_injected_moles == [0.; 2]
            && l.hydro_drained_moles == [0.; 2]
            && l.hydro_injected_energy_j == 0.
            && l.hydro_drained_energy_j == 0.
            && l.heat_added_j == 0.
            && l.heat_removed_j == 0.
    );
    let steps = intake_steps(last)?;
    close(l.injected_moles * L_PER_MOL, steps as f64 * 10., 1e-8)?;
    close(
        l.drained_moles * L_PER_MOL,
        last.produced as f64 * 0.5,
        1e-8,
    )?;
    ensure!(l.injected_energy_j > 0. && l.drained_energy_j > 0.);
    let mut n = 0.;
    let mut energy = 0.;
    for id in [1, 5] {
        let tank = &d[&id];
        let mol = tank.contents[0].moles;
        let kg = mol * L_PER_MOL;
        let level = kg / 1000. / AREA;
        let potential = kg * 9.80665 * (f64::from(tank.origin[1]) + level / 2.);
        n += mol;
        energy += tank.internal_energy_j + potential;
        println!("#{id} {kg} L, h={level} m, PE={potential} J");
    }
    let dn = n + l.drained_moles - l.injected_moles;
    let de = energy + l.drained_energy_j - l.injected_energy_j - l.pump_work_j;
    close(dn, 0., 1e-8)?;
    close(de, 0., 1e-5)?;
    let transferred = (d[&5].contents[0].moles + l.drained_moles) * L_PER_MOL;
    close(l.pump_work_j, transferred * 50., 1e-6)?;
    let margin = pump_margin(expected.pump_mj, l.pump_work_j, steps - closed)?;
    println!("{l:#?}\nvalid_for=true; intake={steps}x10 L, pumped={transferred} L, margin={margin} mJ (<{}), total={energy} J; dn={dn:e} mol, de={de:e} J",steps-closed);
    Ok(())
}

#[test]
fn stopped_reader_rejects_legacy_before_world_load_or_backup() -> Result<()> {
    let temp = tempfile::tempdir_in(root()?)?;
    let run = temp.path().join("checkpoint");
    create(&run)?;
    let save = run.join("survival");
    let path = save.join("world3d.bin");
    regions::legacy_manifest(&path, 28);
    let bytes = fs::read(&path)?;
    let err = load(&save).err().context("accepted a legacy station")?;
    ensure!(err.to_string().contains("expected stopped world v29"));
    ensure!(fs::read(&path)? == bytes && !path.with_extension("v28.bak").try_exists()?);
    Ok(())
}

#[test]
fn strict_run_selection_and_per_dispatch_rounding() {
    for key in [
        "",
        "0",
        "-1",
        "+1",
        "01",
        "1 ",
        "../1",
        "1/2",
        "9223372036854775808",
    ] {
        assert!(run_number(key).is_err());
    }
    assert_eq!(run_number("31").unwrap(), 31);
    // Three 0.1 mJ demands cost 3 mJ, even though rounding their sum costs 1.
    assert!(pump_margin(3, 0.0003, 3).is_ok());
    assert!(pump_margin(4, 0.0003, 3).is_err());
    assert!(pump_margin(0, 0.0003, 3).is_err());
}

#[test]
#[ignore = "requires a complete stopped F1b graphics run selected by EXA_UTILITY_RUN"]
fn stopped_station() -> Result<()> {
    let run = run_dir(&std::env::var("EXA_UTILITY_RUN")?)?;
    let save = run.join("survival");
    let _locks = stopped(&save)?;
    let before = snapshot(&save)?;
    let text = fs::read_to_string(run.join("started/timeline.jsonl"))?;
    let mut events = text
        .lines()
        .map(serde_json::from_str::<Observation>)
        .collect::<Result<Vec<_>, _>>()?;
    let (mut w, uuid) = load(&save)?;
    connections(&w)?;
    timeline(&w, &events)?;
    let hammer = character(&mut w, uuid, &events)?;
    let closed = intake_steps(
        events
            .iter()
            .find(|e| e.label == Stage::ClosedValve)
            .unwrap(),
    )?;
    let last = events.last().unwrap();
    balance(&w, &w.industry.ledger(), last, closed)?;

    // Preserve total fuel and servings: valid_for alone cannot catch this.
    let mut wrong = w.industry.ledger();
    wrong.utility.pump_mj -= 1;
    wrong.utility.intake_mj += 1;
    ensure!(wrong.valid_for(w.terrain.equipment.values()));
    ensure!(balance(&w, &wrong, last, closed).is_err());
    let mut heat = w.industry.ledger();
    heat.drained_energy_j += 1.;
    ensure!(balance(&w, &heat, last, closed).is_err());
    let h = events.iter_mut().find(|e| e.label == Stage::Drink).unwrap();
    h.inventory_slots[0]["quantity"] = json!(11);
    ensure!(slots(h, &w.players[&1].character.inventory, hammer).is_err());
    ensure!(
        before == snapshot(&save)?
            && text == fs::read_to_string(run.join("started/timeline.jsonl"))?
    );
    println!(
        "F1C_AUDIT=PASS {} (13 files unchanged, 3 in-memory counterexamples rejected)",
        run.display()
    );
    Ok(())
}

#[test]
#[ignore = "requires one completed package source and two stopped package writes"]
fn packaged_station_archives_preserve_source_facts() -> Result<()> {
    package::verify()
}
