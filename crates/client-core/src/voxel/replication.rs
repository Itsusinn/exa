//! Apply terrain and equipment after the connection has accepted the envelope.
//! Fine previews affect ambient occlusion only. Collision uses the resident grid.
use super::Client3d;
use exa_protocol::{
    valid_column, valid_voxel, DistantTileKey, Equipment, EquipmentSnapshot, CHUNK_EDGE,
    MAX_EQUIPMENT, WORLD_HEIGHT,
};
use exa_simulation::grid::Grid;
use std::collections::{BTreeMap, BTreeSet};

type Origin = [i32; 3];
const OFFSETS: [i32; 3] = [-CHUNK_EDGE, 0, CHUNK_EDGE];

impl Client3d {
    pub(super) fn apply_chunk(&mut self, origin: Origin, blocks: Vec<u8>) {
        if self.terrain.apply_owned_chunk(origin, blocks) {
            self.revision += 1;
            let [x, y, z] = origin;
            self.dirty_halo([x, z], y - CHUNK_EDGE, y + CHUNK_EDGE);
        }
    }

    pub(super) fn unload_column(&mut self, column: [i32; 2]) {
        if !valid_column(column) {
            return;
        }
        self.terrain.unload_column(column);
        let blocks = &self.terrain.blocks;
        if self
            .terrain
            .equipment
            .retain_in_sections(|p| blocks.contains_key(&p))
        {
            self.equipment_revision += 1;
            self.equipment_geometry_revision += 1;
        }
        self.revision += 1;
        self.dirty_halo(column.map(|v| v * CHUNK_EDGE), 0, WORLD_HEIGHT - CHUNK_EDGE);
    }

    // Include unloaded keys so the host releases their meshes. Visit the union
    // of the vertical halos once, including diagonals used by corner AO.
    fn dirty_halo(&mut self, [x, z]: [i32; 2], bottom: i32, top: i32) {
        for dx in OFFSETS {
            for dz in OFFSETS {
                for y in (bottom..=top).step_by(CHUNK_EDGE as usize) {
                    let p = [x + dx, y, z + dz];
                    if valid_voxel(p) {
                        self.dirty_chunks.insert(p);
                    }
                }
            }
        }
    }

    pub(super) fn apply_distant_view(&mut self, epoch: u64, center: [i32; 2]) {
        self.distant
            .view_with_fine_changes(epoch, center, |origin| {
                dirty_distant_ao(&self.terrain, &mut self.dirty_chunks, origin);
            });
    }

    pub(super) fn apply_distant_tile(
        &mut self,
        epoch: u64,
        key: DistantTileKey,
        revision: u64,
        blocks: Vec<u8>,
    ) {
        if self.distant.insert(epoch, key, revision, blocks) && key.stride == 1 {
            dirty_distant_ao(&self.terrain, &mut self.dirty_chunks, key.origin);
        }
    }

    pub(super) fn apply_equipment(&mut self, revision: u64, devices: Vec<EquipmentSnapshot>) {
        if revision < self.equipment_server_revision || devices.len() > MAX_EQUIPMENT {
            return;
        }
        let Some(next) = subscription(devices) else {
            return;
        };
        // A new revision may carry identical records. A change of subscribed
        // columns may also replace records without advancing the revision.
        self.equipment_server_revision = revision;
        if *self.terrain.equipment == next {
            return;
        }
        // Both maps are ordered by ID. Process readings and inventories do
        // not change collision geometry or invalidate local prediction.
        let current = &self.terrain.equipment;
        let geometry_changed = current.len() != next.len()
            || current
                .iter()
                .zip(&next)
                .any(|((a, old), (b, new))| a != b || old.geometry() != new.geometry());
        self.terrain.equipment.replace(next);
        self.equipment_revision += 1;
        if geometry_changed {
            self.equipment_geometry_revision += 1;
            if self.ready {
                self.replay_inputs();
            }
        }
    }
}

fn subscription(devices: Vec<EquipmentSnapshot>) -> Option<BTreeMap<u64, Equipment>> {
    let mut next = BTreeMap::new();
    for snapshot in devices {
        let device = Equipment::try_from(snapshot).ok()?;
        if next.insert(device.id, device).is_some() {
            return None;
        }
    }
    Some(next)
}

// Fine previews supply the halo only for missing authority sections. Adjacent
// resident sections may sample that halo above and below a vertical seam.
fn dirty_distant_ao(terrain: &Grid, dirty: &mut BTreeSet<Origin>, [x, z]: [i32; 2]) {
    if terrain.blocks.is_empty() {
        return;
    }
    for y in (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize) {
        if terrain.blocks.contains_key(&[x, y, z]) {
            continue;
        }
        for dx in OFFSETS {
            for dz in OFFSETS {
                for dy in OFFSETS {
                    let p = [x + dx, y + dy, z + dz];
                    if terrain.blocks.contains_key(&p) {
                        dirty.insert(p);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::{ServerMessage, AIR, WORLD_LIMIT};
    use exa_simulation::equipment::routed_pipe;

    #[test]
    fn unloading_an_entire_column_dirties_exactly_the_union_of_all_section_halos() {
        let edge = WORLD_LIMIT / CHUNK_EDGE;
        for column in [[-1, 0], [edge - 1, -edge], [-edge, 12], [0, edge - 1]] {
            let mut model = Client3d::default();
            let [x, z] = column.map(|v| v * CHUNK_EDGE);
            for y in (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize) {
                model.apply(ServerMessage::Chunk3d {
                    origin: [x, y, z],
                    blocks: vec![AIR; 4096],
                });
            }
            let expected = std::mem::take(&mut model.dirty_chunks);
            assert!(!expected.is_empty());
            let revision = model.revision;
            model.apply(ServerMessage::UnloadColumn { column });
            assert_eq!(model.dirty_chunks, expected);
            assert!(model.terrain.blocks.is_empty());
            assert_eq!(model.revision, revision + 1);
        }
    }

    #[test]
    fn failed_subscription_does_not_advance_the_revision_or_replace_live_geometry() {
        let mut model = Client3d::default();
        let pipe = |id| EquipmentSnapshot::from(routed_pipe([-1, 32, 0], [0, 1], id, 1));
        model.apply_equipment(9, vec![pipe(1)]);
        assert_eq!(model.terrain.equipment.len(), 1);
        let original = model.terrain.equipment.clone();
        for last in [pipe(2), pipe(0)] {
            model.apply_equipment(11, vec![pipe(2), last]);
            assert_eq!(model.equipment_server_revision, 9);
            assert_eq!(model.equipment_revision, 1);
            assert_eq!(model.equipment_geometry_revision, 1);
            assert_eq!(model.terrain.equipment, original);
        }
        model.apply_equipment(10, vec![pipe(1)]);
        assert_eq!(model.equipment_server_revision, 10);
        assert_eq!(model.equipment_revision, 1);
        model.apply_equipment(10, vec![pipe(2)]);
        assert!(model.terrain.equipment.contains_key(&2));
        assert_eq!(model.equipment_revision, 2);
        assert_eq!(model.equipment_geometry_revision, 2);
    }
}
