//! Embedded, validated structure definitions and reusable cuboid templates.
//! Plans depend only on seed/coordinates. Writes are clipped to the new column.
use super::ecology::{hash, surface, Biome};
use crate::voxel::town_layout::{BuildingUse, TownLayout};
use anyhow::{ensure, Context, Result};
use exa_protocol::*;
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

#[path = "loot.rs"]
mod loot;
const LOOT: &str = include_str!("../../assets/structures/loot.json");
const DEFINITIONS: &str = include_str!("../../assets/structures/definitions.json");
const TEMPLATES: &str = include_str!("../../assets/structures/templates.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Catalog {
    version: u32,
    placement: Placement,
    structures: Vec<Definition>,
    warehouse: Vec<loot::Anchor>,
    #[serde(skip)]
    templates: BTreeMap<String, Template>,
    #[serde(skip)]
    loot: loot::Loot,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Placement {
    spacing: i32,
    separation: i32,
    salt: u64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    id: String,
    weight: u32,
    biomes: Vec<Biome>,
    terrain_adaptation: Adaptation,
    max_slope: i32,
    max_distance_from_center: i32,
    pieces: Vec<Piece>,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Adaptation {
    Terrace,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Piece {
    id: String,
    #[serde(default)]
    containers: Vec<loot::Anchor>,
    offset: [i32; 2],
    rotation: u8,
    pool: Vec<Choice>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    template: String,
    weight: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Template {
    fills: Vec<Fill>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fill {
    from: [i32; 3],
    to: [i32; 3],
    block: String,
    #[serde(skip)]
    block_id: u8,
}

impl Catalog {
    fn parse(definitions: &str, templates: &str) -> Result<Self> {
        let mut c: Self =
            serde_json::from_str(definitions).context("structure definitions JSON")?;
        c.loot = loot::Loot::parse(LOOT)?;
        c.templates = serde_json::from_str(templates).context("structure templates JSON")?;
        ensure!(c.version == 1, "unsupported structure catalog version");
        let p = &c.placement;
        ensure!(
            (8..=128).contains(&p.spacing) && (4..p.spacing).contains(&p.separation),
            "invalid structure spacing/separation"
        );
        ensure!(
            !c.templates.is_empty() && c.templates.len() <= 128,
            "invalid template count"
        );
        for (name, t) in &mut c.templates {
            ensure!(
                !name.is_empty() && !t.fills.is_empty() && t.fills.len() <= 256,
                "invalid template {name}"
            );
            for f in &mut t.fills {
                ensure!(
                    (0..3).all(|i| f.from[i] <= f.to[i]),
                    "reversed fill in {name}"
                );
                ensure!(
                    [0, 2]
                        .into_iter()
                        .all(|i| f.from[i] >= -32 && f.to[i] <= 32)
                        && f.from[1] >= 0
                        && f.to[1] <= 24,
                    "template bounds exceeded: {name}"
                );
                f.block_id = BLOCK_IDS
                    .iter()
                    .position(|id| *id == f.block)
                    .with_context(|| format!("unknown block {} in {name}", f.block))?
                    as u8;
                // Only explicit anchors may emit stateful blocks.
                ensure!(
                    !container_block(f.block_id),
                    "storage blocks require container generation"
                );
            }
        }
        ensure!(
            !c.structures.is_empty() && c.structures.len() <= 32,
            "invalid structure count"
        );
        let mut ids = std::collections::BTreeSet::new();
        for d in &c.structures {
            ensure!(
                loot::valid_key(&d.id) && ids.insert(&d.id),
                "duplicate/empty structure ID"
            );
            ensure!(
                (1..=100).contains(&d.weight) && !d.biomes.is_empty(),
                "invalid structure weight/biomes"
            );
            ensure!((0..=12).contains(&d.max_slope), "invalid slope");
            let r = d.max_distance_from_center;
            ensure!(
                (8..=32).contains(&r) && r * 2 < (p.separation + 1) * 16,
                "structure footprints can overlap"
            );
            ensure!(
                !d.pieces.is_empty() && d.pieces.len() <= 64,
                "invalid piece count"
            );
            let mut pieces = std::collections::BTreeSet::new();
            for piece in &d.pieces {
                ensure!(
                    loot::valid_key(&piece.id) && pieces.insert(&piece.id),
                    "invalid or duplicate piece ID"
                );
                ensure!(
                    piece.rotation < 4 && piece.offset.iter().all(|v| (-r..=r).contains(v)),
                    "invalid piece transform"
                );
                ensure!(
                    !piece.pool.is_empty() && piece.pool.len() <= 32,
                    "invalid template pool"
                );
                for choice in &piece.pool {
                    ensure!((1..=100).contains(&choice.weight), "invalid pool weight");
                    let t = c
                        .templates
                        .get(&choice.template)
                        .context("unknown template reference")?;
                    for f in &t.fills {
                        for x in [f.from[0], f.to[0]] {
                            for z in [f.from[2], f.to[2]] {
                                let q = rotate([x, z], piece.rotation);
                                ensure!(
                                    (0..2).all(|i| (q[i] + piece.offset[i]).abs() <= r - 4),
                                    "piece outside flat footprint: {}",
                                    d.id
                                );
                            }
                        }
                    }
                }
            }
            c.validate_anchors(d)?;
        }
        for usage in [
            BuildingUse::Home,
            BuildingUse::Grocer,
            BuildingUse::Clinic,
            BuildingUse::Warehouse,
        ] {
            let name = usage.template();
            let template = c.templates.get(name).context("missing town template")?;
            let half = if matches!(usage, BuildingUse::Home | BuildingUse::Clinic) {
                5
            } else {
                6
            };
            ensure!(
                template.fills.iter().all(|f| f.from[0] >= -half
                    && f.to[0] <= half
                    && f.from[2] >= -5
                    && f.to[2] <= 6
                    && f.to[1] <= 10),
                "town template exceeds lot: {name}"
            );
            let anchors = c.town_anchors(usage).context("missing town room")?;
            ensure!(
                !anchors.is_empty() && anchors.len() <= 8,
                "invalid town storage"
            );
            let mut ids = std::collections::BTreeSet::new();
            let mut positions = std::collections::BTreeSet::new();
            for anchor in anchors {
                c.loot.check(anchor)?;
                let [x, y, z] = anchor.at;
                ensure!(
                    ids.insert(&anchor.id)
                        && positions.insert(anchor.at)
                        && y == 1
                        && template.block([x, y, z]) == Some(AIR)
                        && template
                            .block([x, 0, z])
                            .is_some_and(|b| !matches!(b, AIR | WATER) && furniture(b).is_none()),
                    "invalid town anchor in {name}"
                );
            }
        }
        Ok(c)
    }

    fn town_anchors(&self, usage: BuildingUse) -> Option<&[loot::Anchor]> {
        if usage == BuildingUse::Warehouse {
            return Some(&self.warehouse);
        }
        self.structures
            .iter()
            .find(|s| s.id == "village")?
            .pieces
            .iter()
            .find(|p| p.pool.len() == 1 && p.pool[0].template == usage.template())
            .map(|p| p.containers.as_slice())
    }
}

impl Template {
    fn block(&self, point: [i32; 3]) -> Option<u8> {
        self.fills
            .iter()
            .rev()
            .find(|f| (0..3).all(|i| (f.from[i]..=f.to[i]).contains(&point[i])))
            .map(|f| f.block_id)
    }
}
impl Catalog {
    // Check all alternatives in the common (unrotated) site frame. A different
    // piece must never paint over an anchor or its final supporting floor.
    fn validate_anchors(&self, d: &Definition) -> Result<()> {
        let mut occupied = std::collections::BTreeSet::new();
        for (index, piece) in d.pieces.iter().enumerate() {
            ensure!(piece.containers.len() <= 8, "too many anchors");
            let mut ids = std::collections::BTreeSet::new();
            for anchor in &piece.containers {
                self.loot.check(anchor)?;
                ensure!(ids.insert(&anchor.id), "duplicate anchor ID");
                let [x, y, z] = anchor.at;
                ensure!(
                    (-32..=32).contains(&x) && (-32..=32).contains(&z) && (1..=24).contains(&y),
                    "anchor outside template"
                );
                let [dx, dz] = rotate([x, z], piece.rotation);
                let sx = dx + piece.offset[0];
                let sz = dz + piece.offset[1];
                ensure!(
                    sx.abs().max(sz.abs()) <= d.max_distance_from_center - 4
                        && occupied.insert([sx, y, sz]),
                    "overlapping or out of bounds anchor"
                );
                for (other_index, other) in d.pieces.iter().enumerate() {
                    let [u, v] = rotate(
                        [sx - other.offset[0], sz - other.offset[1]],
                        4 - other.rotation,
                    );
                    for choice in &other.pool {
                        let block = |h| self.templates[&choice.template].block([u, h, v]);
                        if other.id == piece.id {
                            ensure!(
                                block(y) == Some(AIR)
                                    && block(y - 1).is_some_and(
                                        |b| !matches!(b, AIR | WATER) && furniture(b).is_none()
                                    ),
                                "anchor needs empty space over a floor in {}",
                                choice.template
                            );
                        } else {
                            ensure!(
                                // An earlier courtyard floor is overwritten by the room's
                                // own validated floor. Later fills may never change either cell.
                                block(y).is_none()
                                    && (other_index < index || block(y - 1).is_none()),
                                "anchor intersects {}",
                                other.id
                            );
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

pub(super) fn catalog() -> Result<&'static Catalog> {
    static CATALOG: OnceLock<std::result::Result<Catalog, String>> = OnceLock::new();
    CATALOG
        .get_or_init(|| Catalog::parse(DEFINITIONS, TEMPLATES).map_err(|e| format!("{e:#}")))
        .as_ref()
        .map_err(|e| anyhow::anyhow!("invalid embedded structures: {e}"))
}

fn rotate([x, z]: [i32; 2], turns: u8) -> [i32; 2] {
    match turns % 4 {
        0 => [x, z],
        1 => [-z, x],
        2 => [-x, -z],
        _ => [z, -x],
    }
}

struct Site<'a> {
    definition: &'a Definition,
    center: [i32; 2],
    ground: i32,
    entropy: u64,
}

impl Catalog {
    fn anchor(&self, seed: u64, region: [i32; 2]) -> ([i32; 2], u64) {
        let p = &self.placement;
        let h = hash(seed ^ p.salt, region[0], 0, region[1]);
        let range = (p.spacing - p.separation) as u64;
        (
            [
                (region[0] * p.spacing + (h % range) as i32) * 16 + 8,
                (region[1] * p.spacing + ((h >> 32) % range) as i32) * 16 + 8,
            ],
            h,
        )
    }

    pub(super) fn intersects(&self, seed: u64, [lo, hi]: [[i32; 2]; 2]) -> bool {
        // An existing terrace can reach 32 blocks beyond its placement cell.
        let span = self.placement.spacing * 16;
        let min = lo.map(|p| (p - 32).div_euclid(span));
        let max = hi.map(|p| (p + 32).div_euclid(span));
        (min[0]..=max[0]).any(|x| {
            (min[1]..=max[1]).any(|z| {
                self.site(seed, [x, z]).is_some_and(|s| {
                    let r = s.definition.max_distance_from_center;
                    (0..2).all(|i| s.center[i] + r >= lo[i] && s.center[i] - r <= hi[i])
                })
            })
        })
    }

    // All templates end at radius 20. The remaining four cells of
    // the terrace blend back into natural ground and allow road grading.
    pub(super) fn road_sites(
        &self,
        seed: u64,
        r: [i32; 2],
    ) -> Vec<crate::voxel::road_network::RoadSite> {
        use crate::voxel::road_network::{Gate, RoadSite, REGION};
        let span = self.placement.spacing * 16;
        let mut sites = Vec::new();
        let lo = r.map(|v| (v * REGION).div_euclid(span));
        let hi = r.map(|v| (v * REGION + REGION - 1).div_euclid(span));
        for x in lo[0]..=hi[0] {
            for z in lo[1]..=hi[1] {
                let Some(s) = self.site(seed, [x, z]) else {
                    continue;
                };
                if s.center.map(|v| v.div_euclid(REGION)) != r {
                    continue;
                }
                let turns = if s.definition.id == "castle" { 1 } else { 4 };
                let exits = (0..turns)
                    .map(|i| {
                        let outward @ [dx, dz] = rotate([0, 1], (s.entropy >> 48) as u8 % 4 + i);
                        Gate {
                            at: [s.center[0] + dx * 20, s.ground, s.center[1] + dz * 20],
                            outward,
                        }
                    })
                    .collect();
                sites.push(RoadSite {
                    center: s.center,
                    radius: 20,
                    exits,
                });
            }
        }
        sites
    }

    fn site(&self, seed: u64, region: [i32; 2]) -> Option<Site<'_>> {
        let (center, entropy) = self.anchor(seed, region);
        let s = surface(seed, center[0], center[1]);
        let eligible: Vec<_> = self
            .structures
            .iter()
            .filter(|d| d.biomes.contains(&s.biome))
            .collect();
        let total: u64 = eligible.iter().map(|d| u64::from(d.weight)).sum();
        if total == 0 {
            return None;
        }
        let mut roll = hash(entropy, 0, 1, 0) % total;
        let d = eligible.into_iter().find(|d| {
            if roll < u64::from(d.weight) {
                true
            } else {
                roll -= u64::from(d.weight);
                false
            }
        })?;
        let r = d.max_distance_from_center;
        if center
            .iter()
            .any(|&v| v - r < -WORLD_LIMIT || v + r >= WORLD_LIMIT)
        {
            return None;
        }
        // Sample the whole footprint, not just the anchor. Reject water, cliffs
        // and high sites before any writes. Every column makes the same decision.
        let mut heights = Vec::with_capacity(25);
        for dz in [-r, -r / 2, 0, r / 2, r] {
            for dx in [-r, -r / 2, 0, r / 2, r] {
                let s = surface(seed, center[0] + dx, center[1] + dz);
                if s.water || s.height < 25 || s.height > WORLD_HEIGHT - 28 {
                    return None;
                }
                heights.push(s.height);
            }
        }
        heights.sort_unstable();
        if heights[24] - heights[0] > d.max_slope {
            return None;
        }
        Some(Site {
            definition: d,
            center,
            ground: heights[12],
            entropy,
        })
    }
}

pub(super) fn apply_column(
    seed: u64,
    column: [i32; 2],
    blocks: &mut [u8],
    mut containers: Option<&mut Vec<ContainerSnapshot>>,
) -> Result<()> {
    let catalog = catalog()?;
    let p = &catalog.placement;
    // Radius <= 32 voxels; a one-region halo covers all crossing structures.
    let region = column.map(|v| v.div_euclid(p.spacing));
    let origin = column.map(|v| v * 16);
    for z in region[1] - 1..=region[1] + 1 {
        for x in region[0] - 1..=region[0] + 1 {
            let (a, _) = catalog.anchor(seed, [x, z]);
            if (0..2).any(|i| a[i] + 32 < origin[i] || a[i] - 32 > origin[i] + 15) {
                continue;
            }
            if let Some(site) = catalog.site(seed, [x, z]) {
                paint(
                    catalog,
                    seed,
                    &site,
                    origin,
                    blocks,
                    containers.as_deref_mut(),
                );
            }
        }
    }
    Ok(())
}

fn paint(
    c: &Catalog,
    seed: u64,
    site: &Site<'_>,
    origin: [i32; 2],
    blocks: &mut [u8],
    mut containers: Option<&mut Vec<ContainerSnapshot>>,
) {
    let d = site.definition;
    let r = d.max_distance_from_center;
    let [cx, cz] = site.center;
    let index = |x: i32, y: i32, z: i32| {
        (x - origin[0]) as usize + 16 * ((z - origin[1]) as usize + 16 * y as usize)
    };
    match d.terrain_adaptation {
        Adaptation::Terrace => {
            for z in origin[1].max(cz - r)..=(origin[1] + 15).min(cz + r) {
                for x in origin[0].max(cx - r)..=(origin[0] + 15).min(cx + r) {
                    let s = surface(seed, x, z);
                    let edge = (x - cx).abs().max((z - cz).abs());
                    let weight = ((r - edge) as f32 / 4.0).clamp(0.0, 1.0);
                    if weight == 0.0 {
                        continue;
                    }
                    let ground =
                        (s.height as f32 + (site.ground - s.height) as f32 * weight).round() as i32;
                    // Solid foundations seal shallow caves; deep caves are retained.
                    for y in (ground.min(s.height) - 6).max(1)..=ground {
                        blocks[index(x, y, z)] = if y < ground - 2 {
                            STONE
                        } else if y < ground {
                            DIRT
                        } else {
                            match s.biome {
                                Biome::Desert => SAND,
                                Biome::Snow => SNOW,
                                _ => GRASS,
                            }
                        };
                    }
                    for y in ground + 1..WORLD_HEIGHT {
                        blocks[index(x, y, z)] = AIR;
                    }
                }
            }
        }
    }
    let turn = (site.entropy >> 48) as u8 % 4;
    for (n, piece) in d.pieces.iter().enumerate() {
        let total: u64 = piece.pool.iter().map(|p| u64::from(p.weight)).sum();
        let mut roll = hash(site.entropy, n as i32, 2, 0) % total;
        let choice = piece.pool.iter().find(|p| {
            if roll < u64::from(p.weight) {
                true
            } else {
                roll -= u64::from(p.weight);
                false
            }
        });
        let Some(choice) = choice else {
            continue;
        };
        let offset = rotate(piece.offset, turn);
        paint_room(
            c,
            Room {
                origin: [cx + offset[0], site.ground, cz + offset[1]],
                turn: piece.rotation + turn,
                template: &choice.template,
                anchors: &piece.containers,
                structure: &d.id,
                piece: &piece.id,
                entropy: hash(seed, cx, site.ground, cz),
            },
            origin,
            blocks,
            containers.as_deref_mut(),
        );
    }
}

struct Room<'a> {
    origin: [i32; 3],
    turn: u8,
    template: &'a str,
    anchors: &'a [loot::Anchor],
    structure: &'a str,
    piece: &'a str,
    entropy: u64,
}

fn paint_room(
    c: &Catalog,
    room: Room<'_>,
    origin: [i32; 2],
    blocks: &mut [u8],
    mut containers: Option<&mut Vec<ContainerSnapshot>>,
) {
    let [cx, ground, cz] = room.origin;
    let turn = room.turn;
    let index = |x: i32, y: i32, z: i32| {
        (x - origin[0]) as usize + 16 * ((z - origin[1]) as usize + 16 * y as usize)
    };
    for f in &c.templates[room.template].fills {
        let block = rotate_block(f.block_id, turn);
        let a = rotate([f.from[0], f.from[2]], turn);
        let b = rotate([f.to[0], f.to[2]], turn);
        let lo = [cx + a[0].min(b[0]), cz + a[1].min(b[1])];
        let hi = [cx + a[0].max(b[0]), cz + a[1].max(b[1])];
        for z in lo[1].max(origin[1])..=hi[1].min(origin[1] + 15) {
            for x in lo[0].max(origin[0])..=hi[0].min(origin[0] + 15) {
                for y in ground + f.from[1]..=ground + f.to[1] {
                    blocks[index(x, y, z)] = block;
                }
            }
        }
    }
    for anchor in room.anchors {
        let [x, y, z] = anchor.at;
        let [dx, dz] = rotate([x, z], turn);
        let x = cx + dx;
        let z = cz + dz;
        if !(0..16).contains(&(x - origin[0])) || !(0..16).contains(&(z - origin[1])) {
            continue;
        }
        let y = ground + y;
        blocks[index(x, y, z)] = rotate_block(anchor.block, turn);
        if let Some(out) = &mut containers {
            let key = loot::keyed(room.entropy, [room.structure, room.piece, &anchor.id]);
            out.push(c.loot.roll(anchor, [x, y, z], key));
        }
    }
}

// Normalize line endings so Windows and Unix checkouts have the same identity.
pub(super) fn revision() -> u64 {
    static ID: OnceLock<u64> = OnceLock::new();
    *ID.get_or_init(|| {
        loot::keyed(
            0,
            [
                &DEFINITIONS.replace('\r', ""),
                &TEMPLATES.replace('\r', ""),
                &LOOT.replace('\r', ""),
            ],
        )
    })
}

pub(super) fn paint_town(
    seed: u64,
    column: [i32; 2],
    layout: &TownLayout,
    blocks: &mut [u8],
    mut containers: Option<&mut Vec<ContainerSnapshot>>,
) -> Result<()> {
    let catalog = catalog()?;
    let origin = column.map(|v| v * 16);
    let [ox, oz] = origin;
    // Limit foundations to six blocks under the graded surface. Deep caves
    // and all cells between the individual footprints remain untouched.
    let grade = |blocks: &mut [u8], x: i32, y: i32, z: i32, top: u8| {
        let i = (x - ox + 16 * (z - oz)) as usize;
        for h in (y - 6).max(1)..WORLD_HEIGHT {
            blocks[i + 256 * h as usize] = if h > y {
                AIR
            } else if h == y {
                top
            } else {
                STONE
            };
        }
    };
    // The planner orders roads by X then Z. Skip other strips and lots.
    let start = layout.roads.partition_point(|p| p[0] < ox);
    for &[x, y, z] in layout.roads[start..].iter().take_while(|p| p[0] < ox + 16) {
        if (oz..oz + 16).contains(&z) {
            grade(blocks, x, y, z, GRAVEL);
        }
    }
    for lot in &layout.lots {
        if (0..2).any(|i| lot.max[i] < origin[i] || lot.min[i] >= origin[i] + 16) {
            continue;
        }
        let [cx, y, cz] = lot.origin;
        for x in lot.min[0].max(ox)..=lot.max[0].min(ox + 15) {
            for z in lot.min[1].max(oz)..=lot.max[1].min(oz + 15) {
                grade(blocks, x, y, z, GRAVEL);
            }
        }
        let template = lot.usage.template();
        paint_room(
            catalog,
            Room {
                origin: lot.origin,
                turn: lot.rotation,
                template,
                anchors: catalog
                    .town_anchors(lot.usage)
                    .context("missing town anchors")?,
                structure: "town",
                piece: template,
                entropy: hash(seed, cx, y, cz),
            },
            origin,
            blocks,
            containers.as_deref_mut(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::{terrain::ensure_column, VoxelWorld};
    use exa_simulation::grid::Grid;

    fn sites(c: &Catalog) -> Vec<Site<'_>> {
        let mut found = BTreeMap::new();
        for z in -12..=12 {
            for x in -12..=12 {
                if let Some(site) = c.site(12345, [x, z]) {
                    let score = site
                        .center
                        .iter()
                        .map(|v| i64::from(*v).pow(2))
                        .sum::<i64>();
                    let key = (site.definition.id.clone(), site.center[0] < 0);
                    let entry = found.entry(key).or_insert((i64::MAX, None));
                    if score < entry.0 {
                        *entry = (score, Some(site));
                    }
                }
            }
        }
        assert_eq!(
            found.len(),
            4,
            "both structures must occur in positive and negative coordinates"
        );
        found.into_values().map(|(_, s)| s.unwrap()).collect()
    }
    fn columns(site: &Site<'_>) -> Vec<[i32; 2]> {
        let r = site.definition.max_distance_from_center;
        let [x, z] = site.center;
        ((z - r).div_euclid(16)..=(z + r).div_euclid(16))
            .flat_map(|z| ((x - r).div_euclid(16)..=(x + r).div_euclid(16)).map(move |x| [x, z]))
            .collect()
    }
    fn local(site: &Site<'_>, x: i32, y: i32, z: i32) -> [i32; 3] {
        let offset = rotate([x, z], (site.entropy >> 48) as u8 % 4);
        [
            site.center[0] + offset[0],
            site.ground + y,
            site.center[1] + offset[1],
        ]
    }
    #[test]
    fn definitions_reject_unknown_blocks_invalid_bounds_and_references() {
        Catalog::parse(DEFINITIONS, TEMPLATES).unwrap();
        for definitions in [
            DEFINITIONS.replace("game:furniture/cabinet_nx", "game:furniture/chair"),
            DEFINITIONS.replace("north_west", "north_east"),
            DEFINITIONS.replace("[-2,1,2]", "[2,1,0]"),
            DEFINITIONS.replace("[-2,1,2]", "[2147483647,1,2]"),
            DEFINITIONS.replace("\"table\": \"pantry\"", "\"table\": \"missing\""),
            DEFINITIONS.replace("\"rolls\": 4", "\"rolls\": 25"),
            DEFINITIONS.replace("\"rolls\": 4", "\"rolls\": 0"),
            DEFINITIONS.replace(
                "\"rolls\": 4 }",
                r#""rolls": 4 }, { "id":"second", "at":[-2,1,2], "table":"pantry", "rolls":1 }"#,
            ),
            DEFINITIONS.replace(
                "\"rolls\": 4 }",
                r#""rolls": 4 }, { "id":"pantry", "at":[-1,1,2], "table":"pantry", "rolls":1 }"#,
            ),
            DEFINITIONS.replace("\"offset\": [11,-11]", "\"offset\": [-11,-11]"),
            DEFINITIONS.replace("\"spacing\": 24", "\"spacing\": 8"),
            DEFINITIONS.replace("\"rotation\": 0", "\"rotation\": 4"),
            DEFINITIONS.replace("\"cottage\"", "\"missing\""),
            DEFINITIONS.replace("\"terrace\"", "\"beard_thin\""),
            DEFINITIONS.replace(
                "\"max_distance_from_center\": 24",
                "\"max_distance_from_center\": 8",
            ),
        ] {
            assert!(Catalog::parse(&definitions, TEMPLATES).is_err());
        }
        for templates in [
            TEMPLATES.replace("game:stone", "game:unknown"),
            TEMPLATES.replace("game:stone", "game:chest"),
            TEMPLATES.replace("game:furniture/table", "game:furniture/shelf"),
            TEMPLATES.replace("[20,0,1]", "[200,0,1]"),
        ] {
            assert!(Catalog::parse(DEFINITIONS, &templates).is_err());
        }
    }
    #[test]
    fn windows_porticoes_and_wall_walks_follow_authoritative_voxels() {
        for site in sites(catalog().unwrap()) {
            let mut grid = Grid::unknown();
            for col in columns(&site) {
                ensure_column(&mut grid, 12345, col).unwrap();
            }
            let cell = |x, y, z| local(&site, x, y, z);
            let passage = |x, y, z| {
                let [a, b, c] = cell(x, y, z);
                assert!(grid.solid([a, b - 1, c]));
                let feet = [a as f32 + 0.5, b as f32, c as f32 + 0.5];
                assert!(
                    !exa_simulation::overlaps(feet, &|p| grid.solid(p)),
                    "{feet:?}"
                );
            };
            let sight = |x, y, from, to| {
                let eye = |z| cell(x, y, z).map(|v| v as f32 + 0.5);
                exa_simulation::clear_line_grid(eye(from), eye(to), &grid)
            };
            if site.definition.id == "castle" {
                for x in -2..=2 {
                    for z in -1..=20 {
                        passage(x, 1, z);
                    }
                    assert!(sight(x, 9, -2, 2));
                }
                assert!(!sight(3, 9, -2, 2));
                for x in -13..=13 {
                    passage(x, 7, 17);
                    passage(x, 7, -17);
                }
                assert_eq!(grid.get(cell(0, 6, 19)), SANDSTONE);
            } else {
                for sign in [-1, 1] {
                    for center in [-11, 11] {
                        for dx in -1..=1 {
                            for z in 3..=10 {
                                passage(center + dx, 1, sign * z);
                            }
                            assert!(sight(center + dx, 2, sign * 13, sign * 17));
                        }
                        assert!(!sight(center + 3, 2, sign * 13, sign * 17));
                        assert_eq!(grid.get(cell(center + 2, 2, sign * 5)), PINE_WOOD);
                    }
                }
            }
        }
    }

    // A neighbour may still contain the old roof, or have been excavated.
    // Flood only within each new column: every piece of masonry and timber
    // must have a face-connected path to its own terrace.
    #[test]
    fn new_columns_do_not_need_support_from_unexplored_or_legacy_neighbours() {
        for site in sites(catalog().unwrap()) {
            for col in columns(&site) {
                let blocks = super::super::build_column(12345, col).unwrap();
                let mut pending = Vec::new();
                let mut unsupported = std::collections::HashSet::new();
                for x in 0..16 {
                    for z in 0..16 {
                        let wx = col[0] * 16 + x;
                        let wz = col[1] * 16 + z;
                        if (wx - site.center[0]).abs().max((wz - site.center[1]).abs()) > 20 {
                            continue;
                        }
                        for y in 0..=24 {
                            let i = x + 16 * (z + 16 * (site.ground + y));
                            if !matches!(blocks[i as usize], AIR | WATER) {
                                if y == 0 {
                                    pending.push([x, y, z]);
                                } else {
                                    unsupported.insert([x, y, z]);
                                }
                            }
                        }
                    }
                }
                while let Some(p) = pending.pop() {
                    for axis in 0..3 {
                        for offset in [-1, 1] {
                            let mut next = p;
                            next[axis] += offset;
                            if unsupported.remove(&next) {
                                pending.push(next);
                            }
                        }
                    }
                }
                assert!(
                    unsupported.is_empty(),
                    "{col:?} {:?}",
                    unsupported.iter().next()
                );
            }
        }
    }

    #[test]
    fn expedition_village_and_castle_density() {
        let catalog = catalog().unwrap();
        for seed in [12345, 17, 200, 91827] {
            let mut w = VoxelWorld::new(seed).unwrap();
            let initial = w.terrain.columns();
            let mut counts = [0; 2];
            let mut total = [0; 4];
            // Same 1536 m square as expedition_density, with 384 m regions.
            for x in -2..2 {
                for z in -2..2 {
                    let Some(site) = catalog.site(seed, [x, z]) else {
                        continue;
                    };
                    let village = site.definition.id == "village";
                    counts[usize::from(!village)] += 1;
                    for col in columns(&site) {
                        w.ensure_column(col).unwrap();
                    }
                    let mut containers = 0;
                    for (&[a, _, b], chest) in &w.containers {
                        if (a - site.center[0]).abs() > 24 || (b - site.center[1]).abs() > 24 {
                            continue;
                        }
                        containers += 1;
                        for item in &chest.items {
                            let index = [RATION, DRINK, BANDAGE, CROWBAR]
                                .iter()
                                .position(|s| *s == item.item_id)
                                .unwrap();
                            total[index] += item.quantity;
                        }
                    }
                    assert_eq!(containers, if village { 9 } else { 2 });
                    if village {
                        for (dx, dz, id, low) in [
                            (-9, 10, RATION, 1),
                            (-9, 13, RATION, 1),
                            (-13, 10, DRINK, 1),
                            (-13, 13, DRINK, 1),
                            (13, 10, BANDAGE, 2),
                            (13, 13, BANDAGE, 2),
                        ] {
                            let stock = &w.containers[&local(&site, dx, 1, dz)].items;
                            assert_eq!(stock.len(), 1);
                            assert_eq!(stock[0].item_id, id);
                            assert!((low..=low + 1).contains(&stock[0].quantity));
                        }
                    }
                }
            }
            w.audit_population("village/castle", &initial);
            println!("seed={seed} village/castle={counts:?} ration/water/bandage/tool={total:?}");
        }
    }

    #[test]
    fn village_road_reaches_every_stockpile_in_all_four_rotations() {
        let c = catalog().unwrap();
        let mut samples = BTreeMap::new();
        for z in -12..=12 {
            for x in -12..=12 {
                if let Some(site) = c.site(12345, [x, z]) {
                    if site.definition.id == "village" {
                        samples.entry((site.entropy >> 48) % 4).or_insert(site);
                    }
                }
            }
        }
        assert_eq!(samples.len(), 4);
        for site in samples.into_values() {
            let mut w = VoxelWorld::new(12345).unwrap();
            let before = w.containers.len();
            for col in columns(&site) {
                w.ensure_column(col).unwrap();
            }
            assert_eq!(w.containers.len(), before + 9);
            let grid = &w.terrain;
            let walk = |x, z| {
                let [a, y, b] = local(&site, x, 1, z);
                let feet = [a as f32 + 0.5, y as f32, b as f32 + 0.5];
                assert!(grid.solid([a, y - 1, b]));
                assert!(!exa_simulation::overlaps_grid(feet, grid), "{feet:?}");
                feet
            };
            // Follow the spur, then go around the well and up each porch.
            for (x, z) in (17..=20)
                .map(|z| (4, z))
                .chain((2..=4).map(|x| (x, 17)))
                .chain((14..=17).map(|z| (2, z)))
                .chain((0..=2).map(|x| (x, 14)))
                .chain((3..=14).map(|z| (0, z)))
                .chain((-3..=3).map(|x| (x, 3)))
            {
                walk(x, z);
                assert_eq!(grid.get(local(&site, x, 0, z)), GRAVEL);
            }
            for (x, z, dx, stock) in [
                (-11_i32, -9_i32, -2, None),
                (11, -9, -2, None),
                (-11, 10, 2, Some((RATION, 1..=2))),
                (-11, 10, -2, Some((DRINK, 1..=2))),
                (11, 10, 2, Some((BANDAGE, 2..=3))),
            ] {
                let side = x.signum();
                for i in 0..=3 {
                    walk(3 * side, i);
                }
                for i in 3..=11 {
                    walk(i * side, 0);
                }
                for i in 1..=z.abs() {
                    walk(x, i * z.signum());
                }
                let feet = walk(x, z);
                let pos = local(&site, x + dx, 1, z);
                assert_eq!(grid.get(pos), CHEST);
                assert!(exa_simulation::container_reachable(grid, feet, pos));
                let yaw = (pos[0] as f32 + 0.5 - feet[0]).atan2(feet[2] - pos[2] as f32 - 0.5);
                let pitch = (0.5 - exa_simulation::EYE_HEIGHT).atan2(2.0);
                assert_eq!(
                    exa_simulation::targeting::target_block(grid, feet, yaw, pitch)
                        .unwrap()
                        .position,
                    pos
                );
                let items = &w.containers[&pos].items;
                if let Some((id, range)) = stock {
                    assert_eq!(items.len(), 1);
                    assert!(range.contains(&items[0].quantity));
                    assert_eq!(items[0].item_id, id);
                } else if x > 0 {
                    assert_eq!(items.len(), 1);
                    assert!(matches!(items[0].item_id.as_str(), RATION | DRINK));
                } else {
                    assert!(items.len() <= 4);
                }
            }
        }
    }

    #[test]
    fn room_furniture_and_stock_rotate_with_their_buildings() {
        use FurnitureFacing::*;
        use FurnitureKind::*;
        let mut seen = std::collections::BTreeSet::new();
        let catalog = catalog().unwrap();
        for z in -12..=12 {
            for x in -12..=12 {
                let Some(site) = catalog.site(12345, [x, z]) else {
                    continue;
                };
                let turn = (site.entropy >> 48) as u8 % 4;
                if !seen.insert((&site.definition.id, turn)) {
                    continue;
                }
                let mut world = VoxelWorld::new(12345).unwrap();
                for col in columns(&site) {
                    world.ensure_column(col).unwrap();
                }
                let grid = &world.terrain;
                let cell = |x, z| local(&site, x, 1, z);
                let check = |x, z, kind: FurnitureKind, front: FurnitureFacing| {
                    let pos = cell(x, z);
                    let facing = front.rotated(turn);
                    assert_eq!(furniture(grid.get(pos)), Some((kind, facing)));
                    assert_eq!(world.containers.contains_key(&pos), kind.is_storage());
                    if kind.is_storage() {
                        let normal = facing.front_normal();
                        let feet = [
                            pos[0] as f32 + 0.5 + 2. * normal[0] as f32,
                            pos[1] as f32,
                            pos[2] as f32 + 0.5 + 2. * normal[2] as f32,
                        ];
                        assert!(
                            !exa_simulation::overlaps_grid(feet, grid),
                            "{kind:?} {feet:?}"
                        );
                        let yaw = (-(normal[0] as f32)).atan2(normal[2] as f32);
                        let h = if kind == Shelf {
                            0.68
                        } else if kind == Toolbox {
                            0.25
                        } else {
                            0.5
                        };
                        let pitch = (h - exa_simulation::EYE_HEIGHT).atan2(2.);
                        assert_eq!(
                            exa_simulation::targeted_container(grid, feet, yaw, pitch),
                            Some(pos),
                            "{kind:?} {turn}"
                        );
                        assert_eq!(world.containers[&pos].items.len(), 1);
                    }
                };
                if site.definition.id == "village" {
                    check(-9, -13, Cabinet, NegX);
                    check(-14, -11, Table, PosZ);
                    check(-14, -10, Chair, NegZ);
                    check(8, -9, Bed, PosX);
                    check(9, 10, Bed, PosX);
                    check(-9, 13, Shelf, NegZ);
                    check(-13, 13, Shelf, NegZ);
                    check(13, 13, MedicalCabinet, NegZ);
                    for (x, id) in [(-9, RATION), (-13, DRINK), (13, BANDAGE)] {
                        assert_eq!(world.containers[&cell(x, 13)].items[0].item_id, id);
                    }
                } else {
                    check(2, -9, Toolbox, PosZ);
                    check(4, -9, Shelf, PosZ);
                    let tool = &world.containers[&cell(2, -9)].items[0];
                    assert_eq!(tool.item_id, CROWBAR);
                    assert!(tool.instance.is_some());
                }
            }
        }
        assert_eq!(seen.len(), 8);
    }

    #[test]
    fn structure_sites_emit_fixture_and_have_accessible_interiors() {
        let c = catalog().unwrap();
        let mut fixtures = Vec::new();
        for site in sites(c) {
            let mut grid = Grid::unknown();
            for col in columns(&site) {
                ensure_column(&mut grid, 12345, col).unwrap();
            }
            let route: Vec<_> = if site.definition.id == "castle" {
                (-5..=20)
                    .map(|z| (0, z))
                    .chain((-15..=-13).map(|z| (-15, z)))
                    .collect()
            } else {
                (-11..=-4)
                    .map(|x| (x, 0))
                    .chain((-11..=0).map(|z| (-11, z)))
                    .collect()
            };
            for (x, z) in route {
                let feet = local(&site, x, 1, z);
                assert!(
                    !exa_simulation::overlaps(feet.map(|v| v as f32 + 0.5), &|p| grid.solid(p)),
                    "blocked path in {} at {feet:?}",
                    site.definition.id
                );
                assert!(grid.solid(local(&site, x, 0, z)), "path lacks foundation");
            }
            let building = if site.definition.id == "castle" {
                (6, 1, -5)
            } else {
                (-7, 1, -7)
            };
            assert!(grid.solid(local(&site, building.0, building.1, building.2)));
            assert!(grid
                .blocks
                .values()
                .flat_map(|b| b.iter())
                .all(|&b| valid_block(b)));
            let turn = (site.entropy >> 48) as u8 % 4;
            let camera = rotate([26, 32], turn);
            let (stand, target) = if site.definition.id == "castle" {
                (local(&site, 4, 1, 14), local(&site, 4, 2, 16))
            } else {
                (local(&site, -8, 1, -5), local(&site, -8, 2, -7))
            };
            assert!(grid.solid(target));
            let feet = [
                stand[0] as f32 + 0.5,
                stand[1] as f32,
                stand[2] as f32 + 0.5,
            ];
            let offset = [
                target[0] as f32 + 0.5 - feet[0],
                target[1] as f32 + 0.5 - feet[1] - exa_simulation::EYE_HEIGHT,
                target[2] as f32 + 0.5 - feet[2],
            ];
            let yaw = offset[0].atan2(-offset[2]);
            let pitch = offset[1].atan2(offset[0].hypot(offset[2]));
            assert_eq!(
                exa_simulation::targeting::target_block(&grid, feet, yaw, pitch)
                    .unwrap()
                    .position,
                target
            );
            assert!(!exa_simulation::overlaps(
                stand.map(|v| v as f32 + 0.5),
                &|p| grid.solid(p)
            ));
            let pantry = (site.definition.id == "village").then(|| {
                let position = local(&site, -13, 1, -9);
                let stand = local(&site, -11, 1, -9);
                assert_eq!(grid.get(position), CHEST);
                let feet = [
                    stand[0] as f32 + 0.5,
                    stand[1] as f32,
                    stand[2] as f32 + 0.5,
                ];
                assert!(!exa_simulation::overlaps_grid(feet, &grid));
                assert!(exa_simulation::container_reachable(&grid, feet, position));
                serde_json::json!({"position":position,"stand":stand})
            });
            let store = (site.definition.id == "castle").then(|| {
                serde_json::json!({
                    "stand":local(&site,2,1,-7), "toolbox":local(&site,2,1,-9)
                })
            });
            fixtures.push(serde_json::json!({"id":site.definition.id,"pantry":pantry,"store":store,
                "name":format!("{}-{}",site.definition.id,if site.center[0]<0 {"negative"} else {"positive"}),
                "center":site.center,"ground":site.ground,"edit_stand":stand,"edit_target":target,
                "x":site.center[0]+camera[0],"y":site.ground+29,"z":site.center[1]+camera[1],
                "yaw":-0.68+std::f32::consts::FRAC_PI_2*f32::from(turn),"pitch":-0.58}));
        }
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("structure-sites.json"),
            serde_json::to_vec_pretty(&fixtures).unwrap(),
        )
        .unwrap();
        println!(
            "STRUCTURE_SITES={}",
            serde_json::to_string(&fixtures).unwrap()
        );
    }
    #[test]
    fn structures_are_order_independent_and_preserve_saved_edits() {
        let guards = |world: &VoxelWorld| {
            let mut records = world.captured_entities().unwrap();
            records.retain(|n| n.network_id >= 0x8100_0000);
            records.sort_by_key(|n| n.network_id);
            records
        };
        for site in sites(catalog().unwrap()) {
            let columns = columns(&site);
            let mut a = VoxelWorld::new(12345).unwrap();
            let mut b = VoxelWorld::new(12345).unwrap();
            for &col in &columns {
                a.ensure_column(col).unwrap();
            }
            for &col in columns.iter().rev() {
                b.ensure_column(col).unwrap();
            }
            for &col in &columns {
                for y in (0..WORLD_HEIGHT).step_by(16) {
                    let o = [col[0] * 16, y, col[1] * 16];
                    assert_eq!(a.terrain.chunk(o), b.terrain.chunk(o));
                }
            }
            assert_eq!(a.containers, b.containers);
            assert_eq!(guards(&a), guards(&b));
            let edited = local(&site, 0, 0, 0);
            a.terrain.set(edited, BASALT);
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/structure-tests");
            std::fs::create_dir_all(&root).unwrap();
            let dir = tempfile::tempdir_in(root).unwrap();
            let path = dir.path().join("world3d.bin");
            a.save(&path).unwrap();
            let mut loaded = VoxelWorld::load(&path).unwrap();
            for &col in &columns {
                loaded.ensure_column(col).unwrap();
            }
            assert_eq!(a.terrain, loaded.terrain);
            assert_eq!(a.containers, loaded.containers);
            assert_eq!(guards(&a), guards(&loaded));
            assert_eq!(loaded.terrain.get(edited), BASALT);

            // A checkpoint halfway through exploration must not prevent the
            // remaining pieces from matching the original deterministic plan.
            // Explore only the first half. Unloading terrain and chests
            // from a full world would orphan live actors in the second half.
            let mut first = VoxelWorld::new(12345).unwrap();
            for &col in &columns[..columns.len() / 2] {
                first.ensure_column(col).unwrap();
            }
            if first
                .terrain
                .has_column([edited[0].div_euclid(16), edited[2].div_euclid(16)])
            {
                first.terrain.set(edited, BASALT);
            }
            let path = dir.path().join("partial.bin");
            first.save(&path).unwrap();
            let mut partial = VoxelWorld::load(&path).unwrap();
            for &col in &columns {
                partial.ensure_column(col).unwrap();
            }
            assert_eq!(partial.containers, b.containers);
            assert_eq!(guards(&partial), guards(&b));
            for &col in &columns[..columns.len() / 2] {
                for y in (0..WORLD_HEIGHT).step_by(16) {
                    let o = [col[0] * 16, y, col[1] * 16];
                    assert_eq!(partial.terrain.chunk(o), a.terrain.chunk(o));
                }
            }
            for &col in &columns[columns.len() / 2..] {
                for y in (0..WORLD_HEIGHT).step_by(16) {
                    let o = [col[0] * 16, y, col[1] * 16];
                    assert_eq!(partial.terrain.chunk(o), b.terrain.chunk(o));
                }
            }
        }
    }
    #[test]
    fn initial_exploration_preserves_pantry_when_adding_spawn_chest() {
        let position = [59, 29, 31];
        let w = VoxelWorld::new(200).unwrap();
        assert_eq!(w.terrain.get(position), CHEST);
        assert!(!w.containers[&position].items.is_empty());
        assert!(w
            .containers
            .values()
            .any(|c| c.position != position && c.items.is_empty()));
    }
    #[test]
    fn generation_rejects_water_cliffs_and_world_edges_and_is_seeded() {
        let c = catalog().unwrap();
        assert_ne!(c.anchor(1, [2, -3]), c.anchor(2, [2, -3]));
        let mut rejected = 0;
        for z in -5..=5 {
            for x in -5..=5 {
                if let Some(s) = c.site(12345, [x, z]) {
                    let p = surface(12345, s.center[0], s.center[1]);
                    assert!(!p.water);
                    assert!(s.definition.biomes.contains(&p.biome));
                } else {
                    rejected += 1;
                }
            }
        }
        assert!(rejected > 0);
        assert!(c.site(12345, [-100, -100]).is_none());
        assert!(c.site(12345, [100, 100]).is_none());
        let mut g = VoxelWorld::new(12345).unwrap().terrain;
        let before = g.clone();
        for z in 0..4 {
            for x in 0..4 {
                ensure_column(&mut g, 12345, [x, z]).unwrap();
            }
        }
        assert_eq!(g, before);
    }
}
