//! Replay the R7 ledger from raw materials in slots 9 through 14 and first-fit crafting.
use super::*;
use records::number;

pub(super) const ITEMS: [&str; 15] = [
    "exa:utility/intake",
    "exa:craft/stone_hammer",
    "exa:utility/generator",
    "exa:tank",
    "exa:pipe",
    "exa:valve",
    "exa:utility/cable",
    "exa:pump",
    "exa:utility/purifier",
    "exa:wood",
    "exa:stone",
    "exa:iron_ore",
    "exa:copper_ore",
    "exa:furniture/toolbox",
    "exa:coal_ore",
];

// Planks and scrap occupy slots 0 and 2 before the intake and generator reuse them.
type Recipe = (&'static str, u64, u8, &'static [(usize, i32)]);
const BOARD: Recipe = ("plank_from_oak_log", 60, 0, &[(9, -1), (0, 4)]);
const TANK: Recipe = ("utility_tank", 180, 3, &[(11, -2), (0, -4), (3, 1)]);
const WIRE: Recipe = ("utility_cable", 81, 1, &[(12, -1), (6, 12)]);
pub(super) const JOBS: [Recipe; 15] = [
    BOARD,
    BOARD,
    BOARD,
    ("craft_stone_hammer", 120, 0, &[(10, -2), (0, -1), (1, 1)]),
    ("dismantle_toolbox", 90, 2, &[(13, -1), (0, 2), (2, 2)]),
    TANK,
    TANK,
    ("utility_pipe", 120, 2, &[(11, -2), (4, 8)]),
    ("utility_valve", 81, 2, &[(11, -1), (0, -1), (5, 1)]),
    WIRE,
    WIRE,
    (
        "utility_pump",
        162,
        3,
        &[(11, -1), (12, -1), (2, -1), (7, 1)],
    ),
    (
        "utility_generator",
        216,
        4,
        &[(11, -2), (12, -1), (0, -2), (2, -1), (2, 1)],
    ),
    ("utility_intake", 135, 3, &[(11, -1), (0, -2), (0, 1)]),
    ("utility_purifier", 162, 3, &[(11, -1), (10, -2), (8, 1)]),
];

// X, Z, hotbar slot, adjacent cables and preview face mask.
pub(super) const PLAN: [(i32, i32, usize, i8, u8); 15] = [
    (27, 40, 3, -1, 0),
    (29, 40, 7, 0, 0),
    (30, 40, 5, -1, 0),
    (31, 40, 4, -1, 0),
    (32, 40, 3, -1, 0),
    (27, 39, 0, 0, 0),
    (29, 39, 6, 0, 32),
    (32, 39, 8, 0, 0),
    (27, 38, 6, 0, 32),
    (28, 38, 6, 1, 1),
    (29, 38, 6, 2, 33),
    (30, 38, 6, 1, 1),
    (31, 38, 6, 1, 1),
    (32, 38, 6, 1, 33),
    (30, 37, 2, 1, 32),
];

fn slots(jobs: usize, count: usize) -> Value {
    let mut qty = [0_i32; 15];
    qty[9..].copy_from_slice(&[4, 4, 12, 4, 1, 1]);
    let mut wear = 40;
    for &(_, _, cost, changes) in &JOBS[..jobs] {
        wear -= cost;
        for &(slot, delta) in changes {
            qty[slot] += delta;
        }
    }
    for &(_, _, slot, _, _) in &PLAN[..count] {
        qty[slot] -= 1;
    }
    let mut rows = Vec::new();
    for (i, n) in qty.into_iter().enumerate() {
        if n != 0 {
            let item = match i {
                0 if jobs < 14 => "exa:plank",
                2 if jobs < 13 => "exa:craft/scrap",
                _ => ITEMS[i],
            };
            rows.push(json!([i, item, n, (i == 1).then_some(wear)]));
        }
    }
    Value::Array(rows)
}

// Draw each positive edge once. The last placement connects the generator.
fn leads(id: usize, count: usize) -> u8 {
    match id {
        7 | 14 => 32,
        9 | 11 => 32 + 2 * u8::from(count > id),
        10 | 13 => 2 * u8::from(count > id),
        12 => 2 * u8::from(count > id) + 16 * u8::from(count == 15),
        _ => 0,
    }
}

#[derive(Default)]
pub(super) struct Book {
    pub hammer: Option<String>,
    facts: Vec<Value>,
    previous: Option<(bool, u64, usize)>,
    geometry: u64,
}

impl Book {
    pub fn audit(&mut self, a: &Value, reopened: bool, shot: bool) -> Result<()> {
        let revision = number(a, "inventory")?;
        let count = usize::try_from(number(a, "count")?)?;
        ensure!(count <= 15 && revision <= 30);
        let jobs = if reopened {
            15
        } else {
            revision.min(15) as usize
        };
        if reopened {
            ensure!(revision == 0 && count == 15);
        }
        // Equipment and inventory updates may arrive separately. Charge only reported revisions.
        let spent = if reopened {
            15
        } else {
            revision.saturating_sub(15) as usize
        };
        ensure!(a["craft"]["xp"] == json!([2 * jobs.min(3), 0, 2 * jobs.saturating_sub(3)]));
        let state = (reopened, revision, count);
        let geometry = number(a, "geometry")?;
        if let Some((old, rev, n)) = self.previous {
            if old == reopened {
                ensure!((rev..=rev + 1).contains(&revision) && (n..=n + 1).contains(&count));
                ensure!(geometry >= self.geometry && (count == n || geometry > self.geometry));
            } else {
                ensure!(reopened && rev == 30);
            }
        } else {
            ensure!(!reopened && revision == 0);
        }
        let required = shot || self.previous != Some(state);
        self.previous = Some(state);
        self.geometry = geometry;
        if !required && a.get("slots").is_none() {
            ensure!(a.get("devices").is_none());
            return Ok(());
        }
        ensure!(a["slots"] == slots(jobs, spent), "inventory slot mismatch");
        ensure!(a["hammer_same"] == (jobs >= 4));
        if jobs >= 4 {
            let digest = a["hammer_sha256"]
                .as_str()
                .context("missing hammer digest")?;
            ensure!(
                digest.len() == 64 && digest.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
            );
            ensure!(self.hammer.get_or_insert_with(|| digest.into()).as_str() == digest);
        } else {
            ensure!(a.get("hammer_sha256") == Some(&Value::Null));
        }
        let devices = a["devices"].as_array().context("missing device snapshot")?;
        ensure!(devices.len() == count);
        for (i, d) in devices.iter().enumerate() {
            let (x, z, slot, _, _) = PLAN[i];
            let id = i + 1;
            ensure!(d["id"] == id && d["kind"] == ITEMS[slot] && d["origin"] == json!([x, 48, z]));
            ensure!(number(d, "revision")? > 0 && d["axis"] == 0 && d["enabled"] == false);
            ensure!(d["internal_energy_j"].as_f64() == Some(0.) && d["contents"] == json!([]));
            ensure!(d["stock"] == json!(matches!(id, 8 | 15).then_some(0)));
            ensure!(id != 3 || d["opening"].as_f64() == Some(1.));
            ensure!(d["faces"] == leads(id, count));
            let mut fixed = d.clone();
            let obj = fixed.as_object_mut().context("invalid device")?;
            let reading = obj.remove("reading").context("missing meter field")?;
            if !reading.is_null() {
                ensure!(reading["status"].as_str().is_some_and(|s| s.len() <= 1024));
                ensure!(reading["thermal"].is_null());
                for key in ["volume_m3", "flow_m3_s"] {
                    ensure!(reading[key].as_f64() == Some(0.));
                }
            }
            obj.remove("faces");
            if self.facts.len() == i {
                ensure!(!reopened);
                self.facts.push(fixed);
            } else {
                ensure!(
                    self.facts[i] == fixed,
                    "persistent state changed for device #{id}"
                );
            }
        }
        Ok(())
    }
}

#[test]
fn r7_checkpoint() {
    assert_eq!(JOBS.iter().map(|job| job.1).sum::<u64>(), 1788);
    assert_eq!(
        slots(15, 15),
        json!([
            [1, "exa:craft/stone_hammer", 1, 13],
            [4, "exa:pipe", 7, null],
            [6, "exa:utility/cable", 17, null],
            [9, "exa:wood", 1, null],
            [14, "exa:coal_ore", 1, null]
        ])
    );
}
