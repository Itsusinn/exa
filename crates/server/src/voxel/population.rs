//! First exploration reserves the R4 zombie before optional survival residents.
mod residents;

use exa_model::population::zombie_id;
use exa_protocol::{
    container_block, valid_position, valid_voxel, ContainerSnapshot, AIR, BASALT, CHUNK_EDGE,
    PINE_WOOD, PLANK, STONE, WOOD,
};
use exa_simulation::{grid::Grid, overlaps_grid};

const DENSITY_PERCENT: u64 = 50;
const SPAWN_RADIUS: f32 = 18.0;
const MAX_ANCHORS: usize = 8;

impl super::VoxelWorld {
    // Only called with the final staged column. Feet are centred, so the
    // shared body fits horizontally in one voxel and spans two build cells.
    pub(super) fn can_populate(
        &self,
        candidate: &ZombieCandidate,
        generated: &[ContainerSnapshot],
    ) -> bool {
        use exa_simulation::{HEIGHT, RADIUS};
        let ZombieCandidate {
            network_id,
            uuid,
            position: p,
        } = *candidate;
        let overlaps = |q: [f32; 3]| {
            (p[0] - q[0]).abs() < 2. * RADIUS
                && (p[2] - q[2]).abs() < 2. * RADIUS
                && (p[1] - q[1]).abs() < HEIGHT
        };
        let [x, y, z] = p.map(|v| v.floor() as i32);
        self.npcs.accepts(network_id, uuid)
            && self.frontier.roster.as_ref().is_none_or(|roster| {
                self.npcs.len() as usize + roster.len() < crate::entity_data::MAX_ENTITIES
                    && !roster.taken(network_id, uuid)
            })
            && !self.frontier_occupied(p)
            && self.frontier.fleet.tool_owner(&uuid).is_none()
            && !self.saved_players.contains_key(&uuid)
            && !self.restored_instances.contains(&uuid)
            && !pending_tool(generated, uuid)
            && !self.players.iter().any(|(&id, player)| {
                id == network_id
                    || player.profile.uuid == Some(uuid)
                    || overlaps(player.character.body.position)
            })
            && !self
                .npcs
                .nearby(p, 2. * RADIUS)
                .any(|(_, n)| overlaps(n.body.position))
            && (y..=y + 1).all(|h| self.terrain.equipment.at_cell([x, h, z]).next().is_none())
    }
}

fn pending_tool(generated: &[ContainerSnapshot], uuid: [u8; 16]) -> bool {
    generated
        .iter()
        .flat_map(|chest| &chest.items)
        .any(|item| item.instance.is_some_and(|tool| tool.uuid == uuid))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ZombieCandidate {
    pub(super) position: [f32; 3],
    pub(super) uuid: [u8; 16],
    pub(super) network_id: u32,
}

#[cfg(test)]
fn slot(column: [i32; 2]) -> u32 {
    zombie_id(column).expect("valid test column")
}

// UUIDv8, variant 10. Byte 8 distinguishes generated tools (0x80),
// zombies (0x81) and residents (0x82). All seed and network bits survive.
fn actor_uuid(seed: u64, network_id: u32, tag: [u8; 3]) -> [u8; 16] {
    let mut uuid = [0; 16];
    let bytes = seed.to_be_bytes();
    uuid[..6].copy_from_slice(&bytes[..6]);
    uuid[6] = 0x80;
    uuid[7..10].copy_from_slice(&tag);
    uuid[10..12].copy_from_slice(&bytes[6..]);
    uuid[12..].copy_from_slice(&network_id.to_be_bytes());
    uuid
}

fn zombie_uuid(seed: u64, network_id: u32) -> [u8; 16] {
    actor_uuid(seed, network_id, [b'Z', 0x81, b'Z'])
}

pub(super) fn resident_uuid(seed: u64, network_id: u32) -> [u8; 16] {
    actor_uuid(seed, network_id, [b'S', 0x82, b'R'])
}

// SplitMix64 finalizer, independent of loot draws and runtime RNG.
fn draw(seed: u64, network_id: u32) -> u64 {
    let v = seed ^ u64::from(network_id).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let v = (v ^ (v >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let v = (v ^ (v >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    v ^ (v >> 31)
}

/// Pass only this commit's generated anchors, never the world's container
/// index. Chest voxels alone cannot distinguish player, spawn and R3 storage.
/// Skip until spawn is known. Before committing, recheck occupancy, imported
/// IDs (including arbitrary legacy UUIDs), spawn protection and entity budget.
pub(super) fn zombie_candidate(
    seed: u64,
    column: [i32; 2],
    staged: &Grid,
    generated: &[ContainerSnapshot],
    spawn: [f32; 3],
) -> Option<ZombieCandidate> {
    if generated.is_empty() || generated.len() > MAX_ANCHORS || !valid_position(spawn) {
        return None;
    }
    let network_id = zombie_id(column)?;
    let roll = draw(seed, network_id);
    if roll % 100 >= DENSITY_PERCENT || !staged.has_column(column) {
        return None;
    }

    // Bound work before sorting. Never truncate an unordered input.
    let mut anchors = [[0; 3]; MAX_ANCHORS];
    let anchors = &mut anchors[..generated.len()];
    for (p, anchor) in anchors.iter_mut().zip(generated) {
        let [x, y, z] = anchor.position;
        if !valid_voxel(anchor.position)
            || column_of(x, z) != column
            || !container_block(staged.get(anchor.position))
            || !matches!(staged.get([x, y - 1, z]), PLANK | PINE_WOOD)
        {
            return None;
        }
        *p = anchor.position;
    }
    anchors.sort_unstable();

    let start = ((roll >> 32) % 49) as i32;
    for &[x, y, z] in anchors.iter() {
        // Coprime stride visits the 7x7 square once. Excluding the inner
        // 3x3 leaves at most 40 probes per anchor, including failed probes.
        for i in 0..49 {
            let k = (start + i * 17) % 49;
            let (dx, dz) = (k % 7 - 3, k / 7 - 3);
            if dx.abs().max(dz.abs()) < 2 {
                continue;
            }
            let cell = [x + dx, y, z + dz];
            let position = feet(cell);
            let sx = position[0] - spawn[0];
            let sz = position[2] - spawn[2];
            if sx * sx + sz * sz >= SPAWN_RADIUS * SPAWN_RADIUS
                && room_to_move(staged, column, cell)
            {
                return Some(ZombieCandidate {
                    position,
                    uuid: zombie_uuid(seed, network_id),
                    network_id,
                });
            }
        }
    }
    None
}

fn column_of(x: i32, z: i32) -> [i32; 2] {
    [x, z].map(|v| v.div_euclid(CHUNK_EDGE))
}

fn feet([x, y, z]: [i32; 3]) -> [f32; 3] {
    [x as f32 + 0.5, y as f32, z as f32 + 0.5]
}

fn room_to_move(grid: &Grid, column: [i32; 2], [x, y, z]: [i32; 3]) -> bool {
    // R3 interiors have four clear blocks under the roof, five under
    // the keep's upper floor. Door lintels, roads and rooftops fail this.
    let clear = |x, z| {
        column_of(x, z) == column
            && matches!(grid.get([x, y - 1, z]), PLANK | PINE_WOOD)
            && grid.get([x, y, z]) == AIR
            && grid.get([x, y + 1, z]) == AIR
            && !overlaps_grid(feet([x, y, z]), grid)
    };
    if !clear(x, z) || grid.get([x, y + 2, z]) != AIR || grid.get([x, y + 3, z]) != AIR {
        return false;
    }
    let keep = match grid.get([x, y + 4, z]) {
        WOOD | PINE_WOOD | BASALT => false,
        AIR if grid.get([x, y + 5, z]) == PLANK => true,
        _ => return false,
    };

    // Stand in the middle of a long edge of an open 3x2 rectangle. This
    // leaves a bypass and three directions. In two rotations the keep's
    // anchors share only one interior row with this column. Along that
    // edge require five walkable cells against a continuous back wall,
    // well away from any opening. Never count the unknown side as clear.
    [(1, 0), (-1, 0), (0, 1), (0, -1)]
        .into_iter()
        .any(|(dx, dz)| {
            if keep && column_of(x - dx, z - dz) != column {
                return (-2..=2).all(|s| {
                    let (a, b) = (x + s * dz, z + s * dx);
                    clear(a, b)
                        && grid.get([a + dx, y, b + dz]) == STONE
                        && grid.get([a + dx, y + 1, b + dz]) == STONE
                });
            }
            clear(x + dx, z + dz)
                && [-1, 1].into_iter().all(|s| {
                    clear(x + s * dz, z + s * dx) && clear(x + dx + s * dz, z + dz + s * dx)
                })
        })
}

#[cfg(test)]
mod authority;

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::{
        column_at, Body, FurnitureFacing, FurnitureKind, PlayerInput, CHEST, GRAVEL, ICE,
        ROAD_STEP, WATER, WORLD_HEIGHT,
    };
    use exa_simulation::{distance, step_in_grid};

    const SPAWN: [f32; 3] = [28.5, 30., 32.5];
    const Y: i32 = 32;

    fn anchor(position: [i32; 3]) -> ContainerSnapshot {
        ContainerSnapshot {
            position,
            revision: 0,
            items: vec![],
        }
    }

    fn allow(column: [i32; 2]) -> u64 {
        (0..1000)
            .find(|&s| draw(s, slot(column)) % 100 < DENSITY_PERCENT)
            .unwrap()
    }

    fn blank(column: [i32; 2]) -> Grid {
        let [x, z] = column.map(|v| v * CHUNK_EDGE);
        let mut grid = Grid::unknown();
        for y in (0..WORLD_HEIGHT).step_by(16) {
            assert!(grid.apply_chunk([x, y, z], &[AIR; 4096]));
        }
        grid
    }

    fn room(column: [i32; 2]) -> (Grid, [ContainerSnapshot; 2]) {
        let [x, z] = column.map(|v| v * CHUNK_EDGE);
        let mut grid = blank(column);
        for i in x..x + 16 {
            for j in z..z + 16 {
                grid.set([i, Y - 1, j], PLANK);
                grid.set([i, Y + 4, j], WOOD);
            }
        }
        let anchors = [anchor([x + 5, Y, z + 5]), anchor([x + 10, Y, z + 10])];
        for a in &anchors {
            grid.set(a.position, CHEST);
        }
        (grid, anchors)
    }

    #[test]
    fn generated_uuids_retain_the_saved_seed_tags_and_network_ids() {
        use crate::voxel::survivors::Identity;
        use exa_model::community::Faction;
        let seed = 0x0123_4567_89ab_cdef;
        let home = [-1, 0];
        assert_eq!(
            zombie_uuid(seed, slot(home)),
            0x0123_4567_89ab_805a_815a_cdef_817f_f800u128.to_be_bytes()
        );
        for (faction, expected) in [
            (
                Faction::ValleyAid,
                0x0123_4567_89ab_8053_8252_cdef_827f_f800u128,
            ),
            (
                Faction::RoadCrew,
                0x0123_4567_89ab_8053_8252_cdef_837f_f800u128,
            ),
        ] {
            assert_eq!(
                Identity::for_home(seed, home, faction).unwrap().uuid,
                expected.to_be_bytes()
            );
        }
    }

    #[test]
    fn identities_encode_both_axes_and_the_full_seed() {
        for v in -2048..2048 {
            for column in [[v, -2048], [0, v], [2047, v], [v, 2047]] {
                let id = slot(column);
                assert_eq!(id >> 24, 0x81);
                assert_eq!(
                    [((id >> 12) & 4095) as i32 - 2048, (id & 4095) as i32 - 2048],
                    column
                );
                let uuid = zombie_uuid(u64::MAX, id);
                assert_eq!(&uuid[12..], &id.to_be_bytes());
                assert_eq!(uuid[6] >> 4, 8);
                assert_eq!(uuid[8], 0x81);
                assert_ne!(uuid, [0; 16]);
            }
        }
        for bit in 0..64 {
            assert_ne!(
                zombie_uuid(1 << bit, slot([0, 0])),
                zombie_uuid(0, slot([0, 0]))
            );
        }
        assert_eq!(slot([-2048, -2048]), 0x8100_0000);
        assert_eq!(slot([2047, 2047]), 0x81ff_ffff);
    }

    #[test]
    fn selection_ignores_order_inventory_and_neighbour_residency() {
        let columns = [[-2048, 2047], [2047, -2048], [-2, -1], [-1, -1]];
        let seed = (0..1000)
            .find(|&s| {
                columns
                    .iter()
                    .all(|&c| draw(s, slot(c)) % 100 < DENSITY_PERCENT)
            })
            .unwrap();
        let explore = |order: [[i32; 2]; 4]| {
            let mut map = Grid::unknown();
            let mut results = std::collections::BTreeMap::new();
            for c in order {
                let (grid, mut anchors) = room(c);
                let got = zombie_candidate(seed, c, &grid, &anchors, SPAWN).unwrap();
                assert_eq!(column_at(got.position), c);
                assert!(valid_position(got.position));
                assert!(!overlaps_grid(got.position, &grid));
                anchors.reverse();
                anchors[0].revision = u64::MAX;
                anchors[1].items.push(exa_protocol::InventoryEntry {
                    item_id: "exa:ration".into(),
                    quantity: 1,
                    instance: None,
                });
                map.blocks.extend(grid.blocks);
                assert_eq!(zombie_candidate(seed, c, &map, &anchors, SPAWN), Some(got));
                results.insert(c, got);
            }
            results
        };
        let mut reversed = columns;
        reversed.reverse();
        assert_eq!(explore(columns), explore(reversed));
    }

    #[test]
    fn only_complete_columns_with_current_structure_anchors_qualify() {
        let c = [-5, 5];
        let seed = allow(c);
        let (mut grid, anchors) = room(c);
        let pick =
            |map: &Grid, list: &[ContainerSnapshot]| zombie_candidate(seed, c, map, list, SPAWN);
        assert!(pick(&grid, &anchors).is_some());
        assert!(pick(&grid, &[]).is_none()); // Even with chests already in the map.
        assert!(pick(&grid, &vec![anchors[0].clone(); MAX_ANCHORS + 1]).is_none());
        for p in [
            [0, Y, 0],
            [i32::MIN, Y, i32::MAX],
            [-75, i32::MIN, 85],
            [-75, 128, 85],
        ] {
            assert!(pick(&grid, &[anchor(p)]).is_none());
        }
        for bad in [[-2049, 0], [0, 2048], [i32::MIN, i32::MAX]] {
            assert!(zombie_candidate(seed, bad, &grid, &anchors, SPAWN).is_none());
        }
        grid.set(anchors[0].position, AIR);
        assert!(pick(&grid, &anchors).is_none());
        grid.set(anchors[0].position, CHEST);
        grid.blocks.remove(&[-80, 112, 80]);
        assert!(pick(&grid, &anchors).is_none());
        assert!(pick(&Grid::unknown(), &anchors).is_none());
    }

    #[test]
    fn density_and_horizontal_spawn_protection_can_veto_a_room() {
        let c = [-5, 5];
        let (grid, anchors) = room(c);
        let seed = allow(c);
        let at = |spawn| zombie_candidate(seed, c, &grid, &anchors, spawn);
        let got = at(SPAWN).unwrap();
        let [x, _, z] = got.position;
        assert!(at([x, 100., z]).is_none());
        assert!(at([f32::NAN, 0., 0.]).is_none());
        assert_eq!(at([x + 18., 0., z]), Some(got));
        assert_ne!(at([x + 17.5, 0., z]), Some(got));
        let denied = (0..1000)
            .find(|&s| draw(s, slot(c)) % 100 >= DENSITY_PERCENT)
            .unwrap();
        assert!(zombie_candidate(denied, c, &grid, &anchors, SPAWN).is_none());
    }

    #[test]
    fn reject_bad_support_headroom_open_roofs_and_choke_points() {
        let c = [0, 0];
        let (mut grid, _) = room(c);
        let cell = [8, Y, 8];
        assert!(room_to_move(&grid, c, cell));
        for block in [
            WATER,
            ICE,
            AIR,
            CHEST,
            GRAVEL,
            ROAD_STEP,
            FurnitureKind::Table.block(FurnitureFacing::PosZ),
        ] {
            grid.set([8, Y - 1, 8], block);
            assert!(!room_to_move(&grid, c, cell));
        }
        grid.set([8, Y - 1, 8], PLANK);
        for dy in 0..=3 {
            for block in [STONE, WATER] {
                grid.set([8, Y + dy, 8], block);
                assert!(!room_to_move(&grid, c, cell));
            }
            grid.set([8, Y + dy, 8], AIR);
        }
        grid.set([8, Y + 4, 8], AIR);
        assert!(!room_to_move(&grid, c, cell));
        grid.set([8, Y + 4, 8], WOOD);
        for x in [7, 9] {
            for z in 0..16 {
                grid.set([x, Y, z], STONE);
            }
        }
        assert!(!room_to_move(&grid, c, cell));
    }

    #[test]
    fn clipped_keep_back_wall_supports_real_movement_in_each_rotation() {
        // R3 keep: relative to the terrace centre, the rear row is at
        // z=-9, wall at -10, shelf/toolbox at x=4/2. Seed 12345 has the
        // one-row cut in column [-25,12] with a centre at [-376,200].
        for turn in 0..4 {
            let at = |mut x: i32, mut z: i32| {
                for _ in 0..turn {
                    (x, z) = (-z, x);
                }
                [x - 376, 34, z + 200]
            };
            let anchors = [anchor(at(4, -9)), anchor(at(2, -9))];
            let c = column_at(feet(anchors[0].position));
            let mut grid = blank(c);
            for x in -5..=5 {
                for z in -10..=-8 {
                    let [a, y, b] = at(x, z);
                    grid.set([a, y - 1, b], PLANK);
                    grid.set([a, y + 5, b], PLANK);
                    if z == -10 {
                        grid.set([a, y, b], STONE);
                        grid.set([a, y + 1, b], STONE);
                    }
                }
            }
            for (a, kind) in anchors
                .iter()
                .zip([FurnitureKind::Shelf, FurnitureKind::Toolbox])
            {
                grid.set(a.position, kind.block(FurnitureFacing::PosZ.rotated(turn)));
            }
            let seed = if turn == 3 { 12345 } else { allow(c) };
            let got = zombie_candidate(seed, c, &grid, &anchors, SPAWN).unwrap();
            let mut moved = 0;
            for i in 0..4 {
                let mut body = Body {
                    position: got.position,
                    grounded: true,
                    ..Default::default()
                };
                for _ in 0..7 {
                    step_in_grid(
                        &mut body,
                        PlayerInput {
                            forward: 1.,
                            yaw: i as f32 * std::f32::consts::FRAC_PI_2,
                            ..Default::default()
                        },
                        &grid,
                        &[],
                    );
                }
                if distance(got.position, body.position) > 0.8 && body.grounded {
                    moved += 1;
                }
            }
            assert!(moved >= 2);
            if turn == 3 {
                assert_eq!(got.position, [-384.5, 34., 201.5]);
                grid.set(at(-1, -10), AIR);
                assert!(zombie_candidate(seed, c, &grid, &anchors, SPAWN).is_none());
            }
        }
    }
}
